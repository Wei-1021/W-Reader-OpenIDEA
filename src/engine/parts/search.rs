//! 搜索：URL 拼接（SearchDialog.buildSearchUrl）与搜索结果解析。
use super::*;

// ---------------------------------------------------------------------------
// 搜索
// ---------------------------------------------------------------------------

/// `SearchDialog.buildSearchUrl`：`${...}` 模板优先，否则用旧版 `{keyword}`
/// 占位符。这里只做纯替换 —— 相对结果由调用方以站点 base URL 为根补全
/// （比旧版的字符串拼接更合理，旧版会拼出 `//` 开头的路径）。
pub fn search_url(template: &str, keyword: &str) -> String {
    if template.contains("${") {
        let mut vars: HashMap<&str, Value> = HashMap::new();
        vars.insert("key", Value::Str(keyword.to_owned()));
        vars.insert("page", Value::Num(1.0));
        template::render(template, &vars)
    } else if template.contains("{keyword}") {
        template.replace("{keyword}", keyword)
    } else if template.contains("{key}") {
        template.replace("{key}", keyword)
    } else {
        template.to_owned()
    }
}

/// 从 HTML 搜索页提取书籍结果（`searchBookListHtml`）。
/// `info` 指定结果对象的字段名（原版先把数据写进一个 JsonObject 再取）；
/// 这里直接按字段映射，效果等价。
pub fn parse_search_html(html: &str, location: &str, rules: &SearchRules, _info: &BookInfoRules) -> Vec<BookInfo> {
    let doc = Html::parse_document(html);
    let list_sel = match parse_selector(&rules.book_list_element_name) {
        Some(s) => s,
        None => return Vec::new(),
    };
    let url_sel = parse_selector(&first_selector_segment(&rules.book_list_url_element, "a"));
    let title_sel = parse_selector(&rules.book_list_title_element);
    let (front, back) = split_front_back(&rules.book_list_url_element);

    let mut books = Vec::new();
    for item in doc.select(&list_sel) {
        let mut book = BookInfo::default();
        if let Some(sel) = &url_sel
            && let Some(a) = item.select(sel).next()
        {
            let href = a.attr("href").unwrap_or_default();
            book.book_url = build_full_url(location, &format!("{front}{href}{back}"));
        }
        if let Some(sel) = &title_sel
            && let Some(t) = item.select(sel).next()
        {
            book.book_name = normalize_space(&t.text().collect::<String>());
        }
        if !book.book_name.is_empty() {
            books.push(book);
        }
    }
    books
}

/// 从 JSON API 搜索响应提取书籍结果（`searchBookListApi` +
/// `parseSearchResults`）：先套用 `dataBookListRule`，再映射字段名。
pub fn parse_search_json(body: &str, rules: &SearchRules, info: &BookInfoRules) -> Vec<BookInfo> {
    let mut books = Vec::new();
    let array = if rules.data_book_list_rule.trim().is_empty() {
        match serde_json::from_str::<Json>(body) {
            Ok(v) => v,
            Err(_) => return books,
        }
    } else {
        match json_path(&rules.data_book_list_rule, body) {
            Some(v) => v,
            None => return books,
        }
    };
    let items = match array {
        Json::Array(a) => a,
        other => vec![other],
    };
    for item in items {
        let obj = match item.as_object() {
            Some(o) => o,
            None => continue,
        };
        let get = |field: &str| -> String {
            if field.is_empty() {
                return String::new();
            }
            obj.get(field).map(json_scalar).unwrap_or_default()
        };
        books.push(BookInfo {
            book_id: get(&info.book_id_field),
            book_name: get(&info.book_name_field),
            book_url: get(&info.book_url_field),
            book_author: get(&info.book_author_field),
            book_desc: get(&info.book_desc_field),
            book_img_url: get(&info.book_img_url_field),
            site_id: String::new(),
        });
    }
    books
}

/// 用 `bookInfoRules` 映射 JSON 搜索结果对象（当 HTML 路径产出的已是
/// 带键对象数组时使用）。
pub fn map_search_objects(array: &Json, info: &BookInfoRules) -> Vec<BookInfo> {
    let items = match array {
        Json::Array(a) => a.clone(),
        other => vec![other.clone()],
    };
    items
        .into_iter()
        .filter_map(|item| {
            let obj = item.as_object()?;
            let get = |f: &str| obj.get(f).map(json_scalar).unwrap_or_default();
            Some(BookInfo {
                book_id: get(&info.book_id_field),
                book_name: get(&info.book_name_field),
                book_url: get(&info.book_url_field),
                book_author: get(&info.book_author_field),
                book_desc: get(&info.book_desc_field),
                book_img_url: get(&info.book_img_url_field),
                site_id: String::new(),
            })
        })
        .collect()
}

