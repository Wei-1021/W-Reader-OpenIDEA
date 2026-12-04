//! 目录：URL 拼接（SearchService.buildListMainUrl）与章节列表解析
//!（HTML/JSON 双路径 + nextListMainUrl 分页取页）。
use super::*;

// ---------------------------------------------------------------------------
// 目录
// ---------------------------------------------------------------------------

/// `SearchService.buildListMainUrl`：脚本规则 → API 站点用模板 →
/// 否则用搜索结果里的书籍 URL。
pub fn toc_url(site: &SiteBean, book: &BookInfo) -> Result<String, String> {
    let rules = &site.list_main_rules;
    if crate::engine::script::is_java_config(&rules.url) {
        return Err("目录 URL 的 Java 脚本规则（<java>）暂不支持，请改用 @js:".into());
    }
    if crate::engine::script::extract_js(&rules.url).is_some() {
        // 原版 JS 绑定 `bookInfo` 对象（buildListMainUrl L217）。
        let info = serde_json::json!({
            "bookId": book.book_id,
            "bookName": book.book_name,
            "bookUrl": book.book_url,
            "bookAuthor": book.book_author,
            "bookDesc": book.book_desc,
            "bookImgUrl": book.book_img_url,
        });
        let out = crate::engine::script::eval_str(
            &rules.url,
            &[("bookInfo", crate::engine::script::Var::Json(info))],
            None,
        )?;
        return Ok(build_full_url(&site.base_url, out.trim()));
    }
    if !rules.url.trim().is_empty() && !site.has_html {
        let mut vars: HashMap<&str, Value> = HashMap::new();
        vars.insert("bookId", Value::Str(book.book_id.clone()));
        return Ok(template::render(&rules.url, &vars));
    }
    let book_url = book.book_url.trim();
    if book_url.starts_with("http://") || book_url.starts_with("https://") || looks_like_json(book_url) {
        return Ok(book_url.to_owned());
    }
    if book_url.is_empty() {
        return Err("书籍链接为空".into());
    }
    Ok(build_full_url(&site.base_url, book_url))
}

/// `loadDirectoryViaHtml`（HTML 站点的目录解析）
pub fn parse_toc_html(html: &str, location: &str, rules: &ListMainRules) -> Vec<TocEntry> {
    let doc = Html::parse_document(html);
    let list_sel = match parse_selector(&rules.list_main_element_name) {
        Some(s) => s,
        None => return Vec::new(),
    };
    let url_sel = parse_selector(&if rules.url_element.trim().is_empty() {
        "a"
    } else {
        &rules.url_element
    });
    let title_sel = parse_selector(&rules.title_element);

    let mut out = Vec::new();
    for item in doc.select(&list_sel) {
        let url = match &url_sel {
            Some(sel) => item
                .select(sel)
                .next()
                .and_then(|a| a.attr("href").map(str::to_owned))
                .map(|href| build_full_url(location, &href))
                .unwrap_or_default(),
            None => String::new(),
        };
        let title = match &title_sel {
            Some(sel) => item
                .select(sel)
                .next()
                .map(|t| normalize_space(&t.text().collect::<String>()))
                .unwrap_or_default(),
            None => normalize_space(&item.text().collect::<String>()),
        };
        if !title.is_empty() {
            out.push(TocEntry { title, url });
        }
    }
    out
}

/// `loadDirectoryViaApi` + `processDirectoryItems` + `buildItemUrl`
/// （API 站点的目录解析）。
pub fn parse_toc_json(body: &str, site: &SiteBean) -> Vec<TocEntry> {
    let rules = &site.list_main_rules;
    let array = match json_path(&rules.url_data_rule, body) {
        Some(v) => v,
        None => return Vec::new(),
    };
    let items = match array {
        Json::Array(a) => a,
        other => vec![other],
    };
    let mut out = Vec::new();
    for item in items {
        let obj = match item.as_object() {
            Some(o) => o,
            None => continue,
        };
        let get = |f: &str| {
            if f.is_empty() {
                String::new()
            } else {
                obj.get(f).map(json_scalar).unwrap_or_default()
            }
        };
        let title = get(&rules.item_title_field);
        if title.is_empty() {
            continue;
        }
        let item_id = get(&rules.item_id_field);
        let url = if !rules.item_url_field.is_empty() {
            let raw = get(&rules.item_url_field);
            if raw.trim().is_empty() {
                String::new()
            } else {
                build_full_url(&site.base_url, raw.trim())
            }
        } else if is_script(&rules.url_data_handle_rule) {
            String::new()
        } else if !site.chapter_rules.url.trim().is_empty() && !is_script(&site.chapter_rules.url) {
            let mut vars: HashMap<&str, Value> = HashMap::new();
            vars.insert("bookId", Value::Str(String::new())); // 由调用方经 toc_url_book 填充
            vars.insert("itemId", Value::Str(item_id));
            template::render(&site.chapter_rules.url, &vars)
        } else {
            String::new()
        };
        out.push(TocEntry { title, url });
    }
    out
}

/// 同 [`parse_toc_json`]，但章节 URL 模板中填入真实的 `bookId`，
/// 并支持 `urlDataHandleRule` 单条脚本与 `chapterRules.url` 批量脚本
/// （原版 `processDirectoryItems` + `executeChapterUrlScript`）。
pub fn parse_toc_json_with_book(body: &str, site: &SiteBean, book: &BookInfo) -> Vec<TocEntry> {
    parse_toc_json_rule(body, site, book, &site.list_main_rules.url_data_rule)
}

/// 指定 JSONPath 提取目录数组（分页 API 页用 `nextListMainApiDataRule`）。
pub fn parse_toc_json_rule(
    body: &str,
    site: &SiteBean,
    book: &BookInfo,
    data_rule: &str,
) -> Vec<TocEntry> {
    let rules = &site.list_main_rules;
    let array = match json_path(data_rule, body) {
        Some(v) => v,
        None => return Vec::new(),
    };
    let items = match array {
        Json::Array(a) => a,
        other => vec![other],
    };

    // 第一遍：提取标题与 itemId（批量脚本需要先收集全部条目）。
    let mut keep: Vec<&Json> = Vec::new();
    let mut titles: Vec<String> = Vec::new();
    let mut item_ids: Vec<String> = Vec::new();
    for item in &items {
        let Some(obj) = item.as_object() else { continue };
        let get = |f: &str| {
            if f.is_empty() {
                String::new()
            } else {
                obj.get(f).map(json_scalar).unwrap_or_default()
            }
        };
        let title = get(&rules.item_title_field);
        if title.is_empty() {
            continue;
        }
        keep.push(item);
        titles.push(title);
        item_ids.push(get(&rules.item_id_field));
    }

    // chapterRules.url 为脚本：批量执行一次，返回与条目等长的 URL 数组。
    if crate::engine::script::extract_js(&site.chapter_rules.url).is_some()
        && !site.chapter_rules.url.trim().is_empty()
    {
        let info = serde_json::json!({
            "bookId": book.book_id,
            "bookName": book.book_name,
            "bookUrl": book.book_url,
            "bookAuthor": book.book_author,
            "bookDesc": book.book_desc,
            "bookImgUrl": book.book_img_url,
        });
        let index_list: Vec<usize> = (0..titles.len()).collect();
        let vars = [
            ("result", crate::engine::script::Var::Str(body.to_owned())),
            ("bookInfo", crate::engine::script::Var::Json(info)),
            (
                "itemIndexList",
                crate::engine::script::Var::Json(serde_json::json!(index_list)),
            ),
            (
                "itemIdList",
                crate::engine::script::Var::Json(serde_json::json!(item_ids)),
            ),
        ];
        match crate::engine::script::eval_str_list(&site.chapter_rules.url, &vars, None) {
            Ok(urls) if urls.len() == titles.len() => {
                return titles
                    .into_iter()
                    .zip(urls)
                    .map(|(title, url)| TocEntry {
                        title,
                        url: build_full_url(&site.base_url, url.trim()),
                    })
                    .collect();
            }
            Ok(_) | Err(_) => {
                // 数量不匹配或执行失败：回退到逐条逻辑（原版保留模板结果）。
            }
        }
    }

    // 第二遍：逐条解析 URL。
    let mut out = Vec::new();
    for (title, item) in titles.into_iter().zip(keep) {
        let obj = match item.as_object() {
            Some(o) => o,
            None => continue,
        };
        let get = |f: &str| {
            if f.is_empty() {
                String::new()
            } else {
                obj.get(f).map(json_scalar).unwrap_or_default()
            }
        };
        let item_id = get(&rules.item_id_field);
        let url = if !rules.item_url_field.is_empty() {
            let raw = get(&rules.item_url_field);
            if raw.trim().is_empty() {
                String::new()
            } else {
                build_full_url(&site.base_url, raw.trim())
            }
        } else if crate::engine::script::extract_js(&rules.url_data_handle_rule).is_some() {
            // 原版 next-page API 绑定 {result, itemMap, itemId}（requestNextListMainApi L877）。
            let vars = [
                ("result", crate::engine::script::Var::Str(body.to_owned())),
                ("itemMap", crate::engine::script::Var::Json(item.clone())),
                ("itemId", crate::engine::script::Var::Str(item_id.clone())),
            ];
            match crate::engine::script::eval_str(&rules.url_data_handle_rule, &vars, None) {
                Ok(u) if !u.trim().is_empty() => build_full_url(&site.base_url, u.trim()),
                _ => String::new(),
            }
        } else if crate::engine::script::is_java_config(&rules.url_data_handle_rule) {
            String::new()
        } else if !site.chapter_rules.url.trim().is_empty()
            && !is_script(&site.chapter_rules.url)
        {
            let mut vars: HashMap<&str, Value> = HashMap::new();
            vars.insert("bookId", Value::Str(book.book_id.clone()));
            vars.insert("itemId", Value::Str(item_id));
            template::render(&site.chapter_rules.url, &vars)
        } else {
            String::new()
        };
        out.push(TocEntry { title, url });
    }
    out
}

