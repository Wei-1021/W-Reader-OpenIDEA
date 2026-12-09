//! 从原版插件 `model/` 包移植的数据模型。
//!
//! 字段名与嵌套结构严格对齐原版 Gson JSON，因此内置的
//! `default-site-rule.json` 与用户导出的规则都能原样加载。

use serde::{Deserialize, Serialize};

/// 书源规则的根对象（对应原版 `model.SiteBean`）。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SiteBean {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub base_url: String,
    /// 原版格式中存在但引擎从不读取；保留它以保证序列化往返一致。
    #[serde(default)]
    pub header: String,
    #[serde(default)]
    pub search_rules: SearchRules,
    #[serde(default)]
    pub list_main_rules: ListMainRules,
    #[serde(default)]
    pub chapter_rules: ChapterRules,
    #[serde(default)]
    pub book_info_rules: BookInfoRules,
    #[serde(default)]
    pub has_html: bool,
}

/// 对应原版 `model.SearchRules`（搜索规则）。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchRules {
    /// 搜索 URL 模板、HTTP 请求配置 JSON 串或脚本。
    #[serde(default)]
    pub url: String,
    /// JSONPath；非空时搜索改走 JSON API 路径。
    #[serde(default)]
    pub data_book_list_rule: String,
    #[serde(default)]
    pub book_list_element_name: String,
    /// 条目链接选择器，按 `@` 拆分为 `front:` / `back:` 两段。
    #[serde(default)]
    pub book_list_url_element: String,
    #[serde(default)]
    pub book_list_title_element: String,
}

/// 对应原版 `model.ListMainRules`（目录列表规则）。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListMainRules {
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub url_data_rule: String,
    #[serde(default)]
    pub item_id_field: String,
    #[serde(default)]
    pub item_title_field: String,
    #[serde(default)]
    pub item_url_field: String,
    #[serde(default)]
    pub url_data_handle_rule: String,
    #[serde(default)]
    pub list_main_element_name: String,
    #[serde(default)]
    pub url_element: String,
    #[serde(default)]
    pub title_element: String,
    #[serde(default)]
    pub next_list_main_url: String,
    #[serde(default)]
    pub use_next_list_main_api: bool,
    #[serde(default)]
    pub next_list_main_api_data_rule: String,
}

/// 对应原版 `model.ChapterRules`（章节规则）。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChapterRules {
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub url_data_rule: String,
    #[serde(default)]
    pub content_handle_rule: String,
    #[serde(default)]
    pub use_content_original_style: bool,
    #[serde(default)]
    pub replace_content_original_regex: String,
    #[serde(default)]
    pub content_element_name: String,
    #[serde(default)]
    pub next_content_url: String,
    #[serde(default)]
    pub use_next_content_api: bool,
    #[serde(default)]
    pub next_content_api_data_rule: String,
    /// 每项形如 `regex@replace:replacement`，按顺序应用。原版 JSON 在
    /// “无规则”时写 `null`（Gson 映射为 null），此处同样接受。
    #[serde(default, deserialize_with = "null_vec")]
    pub content_regex_list: Vec<String>,
}

/// 对应原版 `model.BookInfoRules`——搜索结果对象内部的键名。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BookInfoRules {
    #[serde(default)]
    pub book_id_field: String,
    #[serde(default)]
    pub book_name_field: String,
    #[serde(default)]
    pub book_url_field: String,
    #[serde(default)]
    pub book_author_field: String,
    #[serde(default)]
    pub book_desc_field: String,
    #[serde(default)]
    pub book_img_url_field: String,
}

/// 对应原版 `model.BookInfo`（书籍信息）。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BookInfo {
    #[serde(default)]
    pub book_id: String,
    #[serde(default)]
    pub book_name: String,
    #[serde(default)]
    pub book_url: String,
    #[serde(default)]
    pub book_author: String,
    #[serde(default)]
    pub book_desc: String,
    #[serde(default)]
    pub book_img_url: String,
    /// 拥有本书的站点 id（原版 JSON 中没有，仅运行时使用）。
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub site_id: String,
}

/// 对应原版 `model.ChapterInfo`——阅读进度的核心。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChapterInfo {
    #[serde(default)]
    pub chapter_url: String,
    #[serde(default)]
    pub chapter_title: String,
    /// 处理后的章节 HTML。
    #[serde(default)]
    pub chapter_content: String,
    /// 整章的纯文本。
    #[serde(default)]
    pub chapter_content_str: String,
    #[serde(default)]
    pub selected_chapter_index: usize,
    /// 当前行号，从 1 开始（每行即一页）。
    #[serde(default = "one")]
    pub last_read_line_num: usize,
    #[serde(default = "one")]
    pub prev_read_line_num: usize,
    #[serde(default = "two")]
    pub next_read_line_num: usize,
}

fn one() -> usize {
    1
}
fn two() -> usize {
    2
}

/// `null` → 空列表（Gson 把显式 JSON null 当作“无规则”）。
fn null_vec<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    Ok(Option::<Vec<String>>::deserialize(d)?.unwrap_or_default())
}

impl ChapterInfo {
    /// 把行号重置到章节开头。
    pub fn reset_line_num(&mut self) {
        self.last_read_line_num = 1;
        self.prev_read_line_num = 1;
        self.next_read_line_num = 2;
    }
}

/// 对应原版 `service.BookshelfService.BookshelfItem`（书架条目）。
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BookshelfItem {
    /// 格式 `<group>:<siteId>:<bookId>`
    #[serde(default)]
    pub unique_key: String,
    #[serde(default)]
    pub site_group_key: String,
    #[serde(default)]
    pub site_id: String,
    #[serde(default)]
    pub book_id: String,
    #[serde(default)]
    pub book_name: String,
    #[serde(default)]
    pub book_author: String,
    #[serde(default)]
    pub book_url: String,
    #[serde(default)]
    pub book_desc: String,
    #[serde(default)]
    pub chapter_index: usize,
    #[serde(default)]
    pub chapter_title: String,
    #[serde(default)]
    pub scroll_bar_value: i64,
    #[serde(default = "one")]
    pub last_read_line_num: usize,
    #[serde(default)]
    pub total_chapters: usize,
    /// 1 = 网络，2 = 本地（`model.DataLoadType`）
    #[serde(default = "network")]
    pub data_load_type: u8,
    #[serde(default)]
    pub added_at: i64,
    #[serde(default)]
    pub last_read_at: i64,
    #[serde(default)]
    pub in_shelf: bool,
}

fn network() -> u8 {
    1
}

impl BookshelfItem {
    pub fn unique_key(group: &str, site_id: &str, book_id: &str) -> String {
        let group = if group.is_empty() { "Default" } else { group };
        let site = if site_id.is_empty() { "local" } else { site_id };
        format!("{group}:{site}:{book_id}")
    }
}

/// 对应原版 `model.Settings`——OpenIDEA 移植版在设置 schema 中保留的
/// 子集；面向用户的默认值见 `settings.schema.json`。
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    /// 每行字符数；一行即一页（`singleLineChars`）。
    #[serde(default = "default_single_line_chars")]
    pub single_line_chars: usize,
    #[serde(default)]
    pub show_line_num: bool,
    /// 1 = 侧边栏视图（本移植版唯一支持的模式）。
    #[serde(default = "default_display_type")]
    pub display_type: u8,
    /// 1 = 网络，2 = 本地。
    #[serde(default = "network")]
    pub data_load_type: u8,
    /// 本地 TXT/EPUB 解码使用的字符集。
    #[serde(default = "default_charset")]
    pub charset: String,
    /// 自动阅读间隔（秒，可为小数）。
    #[serde(default = "default_auto_read_time")]
    pub auto_read_time: f64,
    #[serde(default = "default_true")]
    pub auto_read_next_chapter: bool,
    #[serde(default = "default_font_size")]
    pub font_size: i32,
    #[serde(default = "default_line_height")]
    pub line_height: f64,
    /// 自动滚屏速度（每秒滚动视口的百分比，0 = 不动）。
    #[serde(default = "default_auto_scroll_speed")]
    pub auto_scroll_speed: u32,
    /// 不显示行号时状态栏 `|` 前缀的模板（占位符 `{book}`/`{chapter}`/`{no}`）；
    /// 纯文本原样显示。仅影响 `showLineNum` 关时的前缀部分。
    #[serde(default = "default_status_bar_prefix")]
    pub status_bar_prefix: String,
}

fn default_single_line_chars() -> usize {
    30
}
fn default_display_type() -> u8 {
    1
}
fn default_charset() -> String {
    "GBK".into()
}
fn default_auto_read_time() -> f64 {
    5.0
}
fn default_true() -> bool {
    true
}
fn default_font_size() -> i32 {
    16
}
fn default_line_height() -> f64 {
    1.8
}
fn default_auto_scroll_speed() -> u32 {
    20
}
fn default_status_bar_prefix() -> String {
    "{book}·{chapter}".into()
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            single_line_chars: default_single_line_chars(),
            show_line_num: false,
            display_type: default_display_type(),
            data_load_type: 1,
            charset: default_charset(),
            auto_read_time: default_auto_read_time(),
            auto_read_next_chapter: true,
            font_size: default_font_size(),
            line_height: default_line_height(),
            auto_scroll_speed: default_auto_scroll_speed(),
            status_bar_prefix: default_status_bar_prefix(),
        }
    }
}

/// 已加载目录中的一条章节条目。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TocEntry {
    pub title: String,
    pub url: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn site_bean_round_trips_builtin_rule() {
        let json = r##"{
            "enabled": true,
            "id": "xbiqugu.net",
            "name": "书香小说",
            "baseUrl": "http://www.xbiqugu.net",
            "header": "",
            "searchRules": {
                "url": "http://www.xbiqugu.net/modules/article/waps.php?searchkey=${key}",
                "dataBookListRule": "",
                "bookListElementName": ".grid tr:not(:first-child)",
                "bookListUrlElement": ":nth-child(1) > a",
                "bookListTitleElement": ":nth-child(1) > a"
            },
            "listMainRules": {
                "url": "", "urlDataRule": "", "itemIdField": "", "itemTitleField": "",
                "itemUrlField": "", "urlDataHandleRule": "",
                "listMainElementName": "#list dl dd", "urlElement": "a", "titleElement": "a",
                "nextListMainUrl": "", "useNextListMainApi": false, "nextListMainApiDataRule": ""
            },
            "chapterRules": {
                "url": "", "urlDataRule": "", "contentHandleRule": "",
                "useContentOriginalStyle": false, "replaceContentOriginalRegex": "",
                "contentElementName": "#content", "nextContentUrl": "",
                "useNextContentApi": false, "nextContentApiDataRule": "",
                "contentRegexList": ["<br\\s*/+>@replace:"]
            },
            "bookInfoRules": {
                "bookIdField": "book_id", "bookNameField": "even", "bookUrlField": "bookUrl",
                "bookAuthorField": "bookAuthor", "bookDescField": "bookDesc", "bookImgUrlField": "bookImgUrl"
            },
            "hasHtml": true
        }"##;
        let site: SiteBean = serde_json::from_str(json).unwrap();
        assert_eq!(site.id, "xbiqugu.net");
        assert!(site.has_html);
        assert_eq!(site.chapter_rules.content_regex_list.len(), 1);
        assert_eq!(site.search_rules.book_list_element_name, ".grid tr:not(:first-child)");
        let back = serde_json::to_string(&site).unwrap();
        let again: SiteBean = serde_json::from_str(&back).unwrap();
        assert_eq!(again.base_url, site.base_url);
    }

    #[test]
    fn missing_fields_default_like_gson_null() {
        let site: SiteBean = serde_json::from_str(r#"{"id":"x","hasHtml":false}"#).unwrap();
        assert_eq!(site.name, "");
        assert_eq!(site.chapter_rules.content_element_name, "");
        assert!(!site.has_html);
    }

    #[test]
    fn shelf_key_follows_original_format() {
        assert_eq!(BookshelfItem::unique_key("", "", "b1"), "Default:local:b1");
        assert_eq!(BookshelfItem::unique_key("Default", "site", "b1"), "Default:site:b1");
    }

    #[test]
    fn settings_defaults_match_config_yml() {
        let s = Settings::default();
        assert_eq!(s.single_line_chars, 30);
        assert_eq!(s.charset, "GBK");
        assert!((s.auto_read_time - 5.0).abs() < f64::EPSILON);
        assert_eq!(s.display_type, 1);
        assert_eq!(s.data_load_type, 1);
    }

    #[test]
    fn chapter_line_reset() {
        let mut c = ChapterInfo {
            last_read_line_num: 9,
            prev_read_line_num: 8,
            next_read_line_num: 10,
            ..Default::default()
        };
        c.reset_line_num();
        assert_eq!((c.last_read_line_num, c.next_read_line_num), (1, 2));
    }
}
