//! 站点规则引擎：搜索 / 目录 / 章节正文的提取，
//! 逐字段移植自 `SearchService`、`ContentParser` 和 `ContentFormatter`
//! （见 docs/original-spec.md §2）。
//!
//! 全部是对已抓取响应体的纯函数，无需网络即可单元测试；
//! 网络抓取在 `loader/http.rs`。
//!
//! 子模块（本文件以 `pub use` 汇出，外部路径 `engine::foo` 不变）：
//! `search`（搜索 URL/结果）、`toc`（目录）、`content`（正文与文本工具、
//! s/// 规则）、`eval`（JSONPath/选择器等求值原语）、`tts`（MiMo 听书的
//! 请求构造/响应解析与朗读文本预处理）、`edge_tts`（Edge TTS 听书的
//! WebSocket 消息构造/帧解析/中文音色表）；其余
//! `script`/`legado`/`template`/`httpcfg`/`urlutil` 为独立子系统。

pub mod httpcfg;
pub mod legado;
pub mod script;
pub mod template;
pub mod urlutil;

use crate::engine::httpcfg::RequestConfig;
use crate::model::{BookInfo, BookInfoRules, ChapterRules, ListMainRules, SearchRules, SiteBean, TocEntry};
use crate::engine::template::Value;
use crate::engine::urlutil::build_full_url;
use jsonpath_rust::JsonPath;
use regex::Regex;
use scraper::{Html, Selector};
use serde_json::Value as Json;
use std::collections::HashMap;

/// `bookListUrlElement` 各 `@` 分段里的拼接标志（`ConstUtil.CSS_QUERY_*`）。
const FRONT_FLAG: &str = "front:";
const BACK_FLAG: &str = "back:";
/// 对应 `ConstUtil.SPLIT_REGEX_REPLACE_FLAG`
const REPLACE_FLAG: &str = "@replace:";
/// 对应 `ConstUtil.HEADER_USER_AGENT`
pub const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/89.0.4389.128 Safari/537.36";

/// 判断规则字段是否为本引擎无法执行的脚本（`@js:` / `<js>` / `<java>`）。
pub fn is_script(config: &str) -> bool {
    let t = config.trim_start();
    t.starts_with("@js:") || (t.starts_with("<js>") && t.ends_with("</js>")) || (t.starts_with("<java>") && t.ends_with("</java>"))
}


// 规则求值分片放在 `parts/` 子目录下以作区分；`#[path]` 只改文件位置，
// 模块路径仍是 `engine::*`（外部经下方 `pub use` 汇出，路径不变）。
#[path = "parts/content.rs"]
mod content;
#[path = "parts/eval.rs"]
mod eval;
#[path = "parts/search.rs"]
mod search;
#[path = "parts/toc.rs"]
mod toc;
#[path = "parts/tts.rs"]
mod tts;
#[path = "parts/edge_tts.rs"]
mod edge_tts;

pub use content::*;
pub use eval::*;
pub use search::*;
pub use toc::*;
pub use tts::*;
pub use edge_tts::*;
#[cfg(test)]
mod tests {
    use super::*;

    const RULE: &str = include_str!("../../assets/default-site-rule.json");

    fn sites() -> Vec<SiteBean> {
        serde_json::from_str(RULE).expect("builtin rules parse")
    }

    #[test]
    fn builtin_rules_parse() {
        let sites = sites();
        assert_eq!(sites.len(), 8);
        assert!(sites.iter().all(|s| !s.id.is_empty() && !s.base_url.is_empty()));
    }

    #[test]
    fn search_url_template_key() {
        let url = search_url("http://www.xbiqugu.net/modules/article/waps.php?searchkey=${key}", "完美世界");
        assert_eq!(url, "http://www.xbiqugu.net/modules/article/waps.php?searchkey=完美世界");
    }

    #[test]
    fn search_url_legacy_keyword() {
        // 纯替换；结果的相对路径由调用方按 base URL 补全。
        assert_eq!(search_url("/search?keyword={keyword}", "斗罗"), "/search?keyword=斗罗");
        assert_eq!(
            build_full_url("http://a/b/", &search_url("/search?keyword={keyword}", "斗罗")),
            "http://a/search?keyword=斗罗"
        );
    }

    #[test]
    fn search_url_api_with_page() {
        let url = search_url(
            "https://www.ihuaben.com/app/search?indexName=book&keyword=${key}&page=${page}&pageSize=50",
            "测试",
        );
        assert_eq!(url, "https://www.ihuaben.com/app/search?indexName=book&keyword=测试&page=1&pageSize=50");
    }

    #[test]
    fn html_search_extracts_title_and_url() {
        // 规则用 `:not(:first-child)` 跳过表头行，与站点实际结构一致。
        let html = r#"
            <html><body><div class="grid">
              <table><tr><th>书名</th></tr>
              <tr><td><a href="/book/1.html">书名一</a></td></tr>
              <tr><td><a href="/book/2.html">书名二</a></td></tr>
            </div></body></html>"#;
        let rules = SearchRules {
            book_list_element_name: ".grid tr:not(:first-child)".into(),
            book_list_url_element: ":nth-child(1) > a".into(),
            book_list_title_element: ":nth-child(1) > a".into(),
            ..Default::default()
        };
        let info = BookInfoRules {
            book_url_field: "bookUrl".into(),
            book_name_field: "bookName".into(),
            ..Default::default()
        };
        let books = parse_search_html(html, "http://www.xbiqugu.net/modules/article/waps.php", &rules, &info);
        assert_eq!(books.len(), 2);
        assert_eq!(books[0].book_name, "书名一");
        assert_eq!(books[0].book_url, "http://www.xbiqugu.net/book/1.html");
    }

    #[test]
    fn json_search_maps_fields() {
        let body = r#"{"pageUtil":{"pageList":[{"bookid":"1","bookname":"话本","authorname":"某作者","bookUrl":"/b/1"}]}}"#;
        let rules = SearchRules {
            data_book_list_rule: "$.pageUtil.pageList[*]".into(),
            ..Default::default()
        };
        let info = BookInfoRules {
            book_id_field: "bookid".into(),
            book_name_field: "bookname".into(),
            book_url_field: "bookUrl".into(),
            book_author_field: "authorname".into(),
            ..Default::default()
        };
        let books = parse_search_json(body, &rules, &info);
        assert_eq!(books.len(), 1);
        assert_eq!(books[0].book_id, "1");
        assert_eq!(books[0].book_name, "话本");
        assert_eq!(books[0].book_author, "某作者");
    }

    #[test]
    fn toc_html_skips_empty_titles() {
        let html = r#"<body><div id="list"><dl>
            <dd><a href="/0001.html">第一章 开始</a></dd>
            <dd><a href="/0002.html">  </a></dd>
            <dd><a href="/0003.html">第二章 结束</a></dd>
        </dl></div></body>"#;
        let rules = ListMainRules {
            list_main_element_name: "#list dl dd".into(),
            url_element: "a".into(),
            title_element: "a".into(),
            ..Default::default()
        };
        let toc = parse_toc_html(html, "http://www.xbiqugu.net/book/1.html", &rules);
        assert_eq!(toc.len(), 2);
        assert_eq!(toc[0].title, "第一章 开始");
        assert_eq!(toc[0].url, "http://www.xbiqugu.net/0001.html");
        assert_eq!(toc[1].title, "第二章 结束");
    }

    #[test]
    fn toc_json_builds_chapter_urls_from_template() {
        let site: SiteBean = serde_json::from_str(
            r#"{
              "id":"ihuaben","baseUrl":"https://www.ihuaben.com","hasHtml":false,
              "listMainRules":{"url":"https://cdncn.ihuaben.com/cdn/chapters/${bookId}/000",
                "urlDataRule":"$.modelData.chapters[*]","itemIdField":"chapterId","itemTitleField":"title"},
              "chapterRules":{"url":"https://cdncn.ihuaben.com/cdn/chapter/${bookId}/${itemId}/000",
                "urlDataRule":"$.modelData.content"}
            }"#,
        )
        .unwrap();
        let body = r#"{"modelData":{"chapters":[{"chapterId":"c1","title":"第1章"},{"chapterId":"c2","title":"第2章"}]}}"#;
        let book = BookInfo { book_id: "b9".into(), ..Default::default() };
        let toc = parse_toc_json_with_book(body, &site, &book);
        assert_eq!(toc.len(), 2);
        assert_eq!(toc[0].url, "https://cdncn.ihuaben.com/cdn/chapter/b9/c1/000");
    }

    #[test]
    fn toc_json_uses_item_url_field_when_present() {
        let site: SiteBean = serde_json::from_str(
            r#"{"id":"x","baseUrl":"http://a.com","hasHtml":false,
              "listMainRules":{"url":"http://a.com/toc","urlDataRule":"$.list[*]",
                "itemIdField":"id","itemTitleField":"name","itemUrlField":"path"}}"#,
        )
        .unwrap();
        let book = BookInfo { book_id: "b".into(), ..Default::default() };
        let toc = parse_toc_json_with_book(
            r#"{"list":[{"id":"1","name":"章一","path":"/c/1.html"}]}"#,
            &site,
            &book,
        );
        assert_eq!(toc[0].url, "http://a.com/c/1.html");
    }

    #[test]
    fn toc_json_url_data_handle_script() {
        // itemUrlField 缺失时用 urlDataHandleRule 脚本拼 URL（原版 next-page 绑定）。
        let site: SiteBean = serde_json::from_str(
            r#"{"id":"s","baseUrl":"http://a.com","hasHtml":false,
              "listMainRules":{"url":"http://a.com/toc","urlDataRule":"$.list[*]",
                "itemIdField":"id","itemTitleField":"name",
                "urlDataHandleRule":"@js: 'http://a.com/c/' + itemMap.id + '.html'"},
              "chapterRules":{}}"#,
        )
        .unwrap();
        let book = BookInfo { book_id: "b".into(), ..Default::default() };
        let toc = parse_toc_json_with_book(r#"{"list":[{"id":"7","name":"章一"}]}"#, &site, &book);
        assert_eq!(toc[0].url, "http://a.com/c/7.html");
    }

    #[test]
    fn toc_json_batch_chapter_url_script() {
        // chapterRules.url 为脚本：一次执行返回全部 URL（executeChapterUrlScript）。
        let site: SiteBean = serde_json::from_str(
            r#"{"id":"s","baseUrl":"http://a.com","hasHtml":false,
              "listMainRules":{"url":"http://a.com/toc","urlDataRule":"$.list[*]",
                "itemIdField":"id","itemTitleField":"name"},
              "chapterRules":{"url":"@js: itemIdList.map(function(id){ return 'http://a.com/c/' + id; })"}}"#,
        )
        .unwrap();
        let book = BookInfo { book_id: "b".into(), ..Default::default() };
        let toc = parse_toc_json_with_book(
            r#"{"list":[{"id":"1","name":"一"},{"id":"2","name":"二"}]}"#,
            &site,
            &book,
        );
        assert_eq!(toc.len(), 2);
        assert_eq!(toc[0].url, "http://a.com/c/1");
        assert_eq!(toc[1].url, "http://a.com/c/2");
    }

    #[test]
    fn content_html_wraps_containers() {
        let rules = ChapterRules {
            content_element_name: "#content".into(),
            ..Default::default()
        };
        let html = r#"<body><div id="content"><p>第一段</p><p>第二段</p></div><div id="other">x</div></body>"#;
        let out = parse_content_html(html, &rules);
        assert!(out.starts_with("<div>"), "{out}");
        assert!(out.contains("<p>第一段</p>"), "{out}");
        assert!(!out.contains("其他"), "{out}");
        assert!(!out.contains("id=\"content\""), "inner html must not keep attrs: {out}");
    }

    #[test]
    fn content_json_path() {
        let rules = ChapterRules {
            url: "http://x".into(),
            url_data_rule: "$.modelData.content".into(),
            ..Default::default()
        };
        assert!(content_is_api(&rules));
        assert_eq!(parse_content_json(r#"{"modelData":{"content":"正文内容"}}"#, &rules), "正文内容");
    }

    #[test]
    fn clean_content_applies_regex_list_in_order() {
        let rules = ChapterRules {
            content_regex_list: vec![
                "<br\\s*/+>@replace:".into(),
                "<\\s*div\\s[^>]*?id\\s*=\\s*\"content_tip\"\\s*>[\\s\\S]*?<\\/\\s*div\\s*>@replace:".into(),
            ],
            ..Default::default()
        };
        let input = "aa<br/>bb<div id=\"content_tip\">广告</div>cc";
        let out = clean_content(input, &rules);
        assert_eq!(out, "aabbcc");
    }

    #[test]
    fn html_to_text_strips_tags_and_unescapes() {
        let text = html_to_text("<h3>标题</h3><p>正文&nbsp;一 &amp; 二</p>");
        assert!(text.contains('标'), "{text}");
        assert!(!text.contains('<'), "{text}");
        assert!(text.contains('一'), "{text}");
        assert!(text.contains('&'), "unescape &amp; → &: {text}");
    }

    #[test]
    fn split_lines_matches_utf16_semantics() {
        // 均衡切：10 字 / 每块至多 4 → 3 块 4+3+3（原版等长切为 4+4+2）。
        let lines = split_lines("abcdefghij", 4);
        assert_eq!(lines, vec!["abcd", "efg", "hij"]);
        // 代理对（emoji）按 2 个 UTF-16 码元计，与 Java length() 一致。
        let lines = split_lines("a😀b", 2);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0], "a😀");
    }

    /// 块大小均衡：40 字 / 每块至多 30 → 20+20（原版等长切为 30+10，
    /// 行字数差异过大会让状态栏/高亮宽度跳变）。
    #[test]
    fn split_lines_balances_chunk_sizes() {
        let lines = split_lines(&"字".repeat(40), 30);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].chars().count(), 20);
        assert_eq!(lines[1].chars().count(), 20);
        // 70 字 / 30 → 3 块 24+23+23：任意两块差 ≤ 1。
        let lines = split_lines(&"字".repeat(70), 30);
        assert_eq!(lines.len(), 3);
        let sizes: Vec<usize> = lines.iter().map(|l| l.chars().count()).collect();
        assert!(sizes.windows(2).all(|w| (w[0] as i64 - w[1] as i64).abs() <= 1), "{sizes:?}");
        // 每块都不超 max_chars（+1 代理对余量）。
        assert!(sizes.iter().all(|&s| s <= 31), "{sizes:?}");
    }

    #[test]
    fn content_rules_s_format() {
        assert_eq!(apply_content_rules("aXbXc", "s/X/-/g"), "a-b-c");
        assert_eq!(apply_content_rules("abc", "s/b/-/"), "a-c");
        assert_eq!(apply_content_rules("abc", "s/b/-/i"), "a-c");
        // 多条规则按换行分隔（三个分隔符 = regex/repl/flags）。
        assert_eq!(apply_content_rules("a1b", "s/1/一/\ns/b/二/"), "a一二");
        // 只有两个分隔符 → 原版会清空 `replacement`（即删除）。
        assert_eq!(apply_content_rules("a1b", "s/1/二"), "ab");
        // 转义的分隔符。
        assert_eq!(apply_content_rules("a/b", "s/\\//-/g"), "a-b");
        // 非法正则被跳过，不会中断整个规则串。
        assert_eq!(apply_content_rules("abc", "s/[/-/g"), "abc");
    }

    #[test]
    fn front_back_flags_join_url() {
        let rules = SearchRules {
            book_list_element_name: "li".into(),
            book_list_url_element: "a@front:https://m.example.com@back:/info.html".into(),
            book_list_title_element: "a".into(),
            ..Default::default()
        };
        let info = BookInfoRules { book_url_field: "u".into(), book_name_field: "n".into(), ..Default::default() };
        let books = parse_search_html("<body><li><a href='/x/1'>书</a></li></body>", "http://desktop.example.com/s", &rules, &info);
        assert_eq!(books[0].book_url, "https://m.example.com/x/1/info.html");
    }

    #[test]
    fn toc_url_prefers_template_for_api_sites() {
        let site: SiteBean = serde_json::from_str(
            r#"{"id":"a","baseUrl":"https://x.com","hasHtml":false,
              "listMainRules":{"url":"https://api/x/${bookId}","urlDataRule":"$.c[*]"}}"#,
        )
        .unwrap();
        let book = BookInfo { book_id: "42".into(), book_url: "https://x.com/b/42".into(), ..Default::default() };
        assert_eq!(toc_url(&site, &book).unwrap(), "https://api/x/42");
    }

    #[test]
    fn toc_url_html_site_uses_book_url() {
        let site: SiteBean = serde_json::from_str(r#"{"id":"a","baseUrl":"http://a.com","hasHtml":true}"#).unwrap();
        let book = BookInfo { book_url: "http://a.com/book/1.html".into(), ..Default::default() };
        assert_eq!(toc_url(&site, &book).unwrap(), "http://a.com/book/1.html");
    }

    #[test]
    fn script_detection() {
        assert!(is_script("@js:function execute(){}"));
        assert!(is_script("<js>x</js>"));
        assert!(is_script("<java>a.b.C()</java>"));
        assert!(!is_script("http://x/${key}"));
        assert!(!is_script(""));
    }
}
