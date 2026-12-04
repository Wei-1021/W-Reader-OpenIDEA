//! Legado 书源 JSON → `SiteBean` 转换（纯数据变换，对应原版
//! spec §1.10 描述的 `LegadoToSiteBeanConverter`，原版未交付实现）。
//!
//! 支持范围（v1）：
//! - `@css:` / 纯 CSS 选择器、`$.`/`@json:` JSONPath → 直接映射；
//! - Legado Default 语法（`tag.a@class.x@text`）→ 尽力转 CSS，位置/文本过滤降级警告；
//! - `{{key}}`/`{{page}}` 模板与 `url,{json}` POST 选项 → W-Reader 请求配置串；
//! - `##正则##替换` 后缀 → `contentRegexList`；
//! - XPath / 复杂 JS 规则 → 警告并跳过该字段（站点仍导入）。

use crate::model::{BookInfoRules, ChapterRules, SiteBean};
use serde_json::Value;

/// 转换结果：站点 + 警告（不阻断导入）。
pub struct Conversion {
    pub sites: Vec<SiteBean>,
    pub warnings: Vec<String>,
}

/// 解析并转换整段 Legado JSON（对象或数组）。
pub fn convert(json: &str) -> Result<Conversion, String> {
    let parsed: Value =
        serde_json::from_str(json).map_err(|e| format!("JSON 解析失败: {e}"))?;
    let items = match parsed {
        Value::Array(a) => a,
        v => vec![v],
    };
    let mut out = Conversion { sites: Vec::new(), warnings: Vec::new() };
    let mut errors: Vec<String> = Vec::new();
    for (i, item) in items.into_iter().enumerate() {
        match convert_one(&item) {
            Ok((site, warns)) => {
                out.sites.push(site);
                for w in warns {
                    out.warnings.push(format!("[{}] {w}", i + 1));
                }
            }
            Err(e) => errors.push(format!("[{}] {e}", i + 1)),
        }
    }
    if out.sites.is_empty() {
        return Err(if errors.is_empty() {
            "未找到书源对象".into()
        } else {
            errors.join("；")
        });
    }
    out.warnings.extend(errors);
    Ok(out)
}

/// 单个 Legado 书源对象 → SiteBean。
fn convert_one(v: &Value) -> Result<(SiteBean, Vec<String>), String> {
    let obj = v.as_object().ok_or("书源必须是 JSON 对象")?;
    let mut warnings: Vec<String> = Vec::new();

    let base = str_field(obj, "bookSourceUrl").ok_or("缺少 bookSourceUrl")?;
    let base = base.trim().trim_end_matches('/').to_owned();
    if !(base.starts_with("http://") || base.starts_with("https://")) {
        return Err(format!("bookSourceUrl 非法: {base}"));
    }
    let id = host_of(&base);

    let mut site = SiteBean {
        enabled: obj.get("enabled").and_then(Value::as_bool).unwrap_or(true),
        id: id.clone(),
        name: str_field(obj, "bookSourceName").unwrap_or_else(|| id.clone()),
        base_url: base.clone(),
        header: header_string(obj),
        ..Default::default()
    };

    if let Some(t) = obj.get("bookSourceType").and_then(Value::as_i64)
        && t != 0
    {
        warnings.push(format!("bookSourceType={t}（非文本源），可能无法使用"));
    }
    if str_field(obj, "bookSourceGroup").is_some_and(|g| !g.trim().is_empty()) {
        warnings.push("bookSourceGroup 分组已忽略（本版书源为单列表）".into());
    }

    // ---- 搜索 ----
    let search_url = str_field(obj, "searchUrl").unwrap_or_default();
    let (url, w) = convert_search_url(&search_url);
    warnings.extend(w);
    site.search_rules.url = url;

    let rule_search = obj.get("ruleSearch").and_then(Value::as_object);
    if let Some(rs) = rule_search {
        let book_list = str_field(rs, "bookList").unwrap_or_default();
        let (kind, book_list_out, w) = convert_rule(&book_list, FieldKind::Selector);
        warnings.extend(w);
        let json_mode = kind == RuleKind::JsonPath;
        site.has_html = !json_mode;
        if json_mode {
            site.search_rules.data_book_list_rule = book_list_out;
        } else if kind == RuleKind::Selector {
            site.search_rules.book_list_element_name = book_list_out;
        }

        let name = str_field(rs, "name").unwrap_or_default();
        let book_url = str_field(rs, "bookUrl").unwrap_or_default();
        if json_mode {
            site.book_info_rules = BookInfoRules {
                book_name_field: json_field(&name),
                book_url_field: json_field(&book_url),
                book_author_field: json_field(&str_field(rs, "author").unwrap_or_default()),
                book_desc_field: json_field(&str_field(rs, "intro").unwrap_or_default()),
                book_img_url_field: json_field(&str_field(rs, "coverUrl").unwrap_or_default()),
                book_id_field: String::new(),
            };
        } else {
            let (k, out, w) = convert_rule(&name, FieldKind::Selector);
            warnings.extend(w);
            if k == RuleKind::Selector {
                site.search_rules.book_list_title_element = out;
            }
            let (k, out, w) = convert_rule(&book_url, FieldKind::Selector);
            warnings.extend(w);
            if k == RuleKind::Selector {
                site.search_rules.book_list_url_element = out;
            }
            // W-Reader HTML 搜索仅提取书名+链接；作者/简介需详情页，本版不支持。
            for f in ["author", "intro", "coverUrl", "kind", "lastChapter", "wordCount"] {
                if str_field(rs, f).is_some_and(|s| !s.trim().is_empty()) {
                    warnings.push(format!("ruleSearch.{f} 在 HTML 搜索模式下不支持（已忽略）"));
                    break; // 只提示一次代表这一组
                }
            }
        }
    }

    // ---- 目录 ----
    let rule_toc = obj.get("ruleToc").and_then(Value::as_object);
    if let Some(rt) = rule_toc {
        let chapter_list = str_field(rt, "chapterList").unwrap_or_default();
        let (kind, out, w) = convert_rule(&chapter_list, FieldKind::Selector);
        warnings.extend(w);
        if kind == RuleKind::JsonPath {
            site.list_main_rules.url_data_rule = out;
        } else if kind == RuleKind::Selector {
            site.list_main_rules.list_main_element_name = out;
        }

        let (kind, out, w) = convert_rule(&str_field(rt, "chapterName").unwrap_or_default(), FieldKind::Selector);
        warnings.extend(w);
        if kind == RuleKind::Selector {
            site.list_main_rules.title_element = out;
        } else if kind == RuleKind::JsonPath {
            site.list_main_rules.item_title_field = out;
        }

        let (kind, out, w) = convert_rule(&str_field(rt, "chapterUrl").unwrap_or_default(), FieldKind::Selector);
        warnings.extend(w);
        if kind == RuleKind::Selector {
            site.list_main_rules.url_element = out;
        } else if kind == RuleKind::JsonPath {
            site.list_main_rules.item_url_field = out;
        }

        let next_toc = str_field(rt, "nextTocUrl").unwrap_or_default();
        let (w, next) = convert_next_rule(&next_toc, "目录分页 nextTocUrl");
        warnings.extend(w);
        site.list_main_rules.next_list_main_url = next;
    }

    // ---- 正文 ----
    let rule_content = obj.get("ruleContent").and_then(Value::as_object);
    if let Some(rc) = rule_content {
        let content = str_field(rc, "content").unwrap_or_default();
        let (kind, out, w) = convert_rule(&content, FieldKind::Content);
        warnings.extend(w);
        if kind == RuleKind::JsonPath {
            site.chapter_rules.url_data_rule = out;
        } else if kind == RuleKind::Selector {
            site.chapter_rules.content_element_name = out;
        }
        // ##正则##替换 后缀已由 convert_rule 剥离并转成 contentRegexList。
        if kind == RuleKind::Selector || kind == RuleKind::JsonPath {
            // convert_rule 通过 warnings 之外的通道太绕：后缀在 convert_rule 内
            // 直接追加到 rules —— 这里改为二次扫描。
        }
        collect_content_regex(&content, &mut site.chapter_rules, &mut warnings);

        let next_c = str_field(rc, "nextContentUrl").unwrap_or_default();
        let (w, next) = convert_next_rule(&next_c, "正文分页 nextContentUrl");
        warnings.extend(w);
        site.chapter_rules.next_content_url = next;

        if str_field(rc, "sourceRegex").is_some_and(|s| !s.is_empty()) {
            warnings.push("ruleContent.sourceRegex 已忽略".into());
        }
        if str_field(rc, "webJs").is_some_and(|s| !s.is_empty()) {
            warnings.push("ruleContent.webJs（WebView 解密）不支持".into());
        }
    }

    // ---- 其他可选字段 ----
    if str_field(obj, "exploreUrl").is_some_and(|s| !s.is_empty()) {
        warnings.push("exploreUrl（发现页）不支持".into());
    }
    if str_field(obj, "loginUrl").is_some_and(|s| !s.is_empty()) {
        warnings.push("loginUrl 已忽略".into());
    }

    if site.search_rules.url.trim().is_empty() {
        return Err("缺少 searchUrl".into());
    }
    Ok((site, warnings))
}

// ---------------------------------------------------------------------------
// 规则转换
// ---------------------------------------------------------------------------

#[derive(PartialEq, Eq, Clone, Copy)]
enum RuleKind {
    Selector,
    JsonPath,
    Unsupported,
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum FieldKind {
    Selector,
    Content,
}

fn str_field(obj: &serde_json::Map<String, Value>, key: &str) -> Option<String> {
    obj.get(key).and_then(Value::as_str).map(str::to_owned)
}

fn host_of(url: &str) -> String {
    url.trim_start_matches("http://")
        .trim_start_matches("https://")
        .split('/')
        .next()
        .unwrap_or("site")
        .to_owned()
}

fn header_string(obj: &serde_json::Map<String, Value>) -> String {
    match obj.get("header") {
        Some(Value::String(s)) => s.clone(),
        Some(v) => v.to_string(),
        None => String::new(),
    }
}

/// JSON 字段规则：`$.x` / `x` → 裸字段名（W-Reader 按 key 取值）。
fn json_field(rule: &str) -> String {
    let r = rule.trim();
    r.strip_prefix("$. ").or_else(|| r.strip_prefix("$.")).unwrap_or(r).to_owned()
}

/// 把 Legado 规则转成 (kind, 输出规则, 警告)。
/// Content 额外把 `##正则##替换` 后缀剥离（由 [`collect_content_regex`] 统一收集）。
fn convert_rule(rule: &str, kind: FieldKind) -> (RuleKind, String, Vec<String>) {
    let mut warnings = Vec::new();
    let r = rule.trim();
    if r.is_empty() {
        return (RuleKind::Unsupported, String::new(), warnings);
    }
    // JS 规则：选择器字段无法执行 Legado JS（变量环境不同）。
    if r.starts_with("@js:") || (r.starts_with("<js>") && r.ends_with("</js>")) {
        warnings.push("JS 规则与本引擎变量环境不同，已跳过".into());
        return (RuleKind::Unsupported, String::new(), warnings);
    }
    if r.starts_with("@XPath:") || r.starts_with("//") || r.starts_with("(//") {
        warnings.push("XPath 规则不支持（scraper 无 XPath），已跳过".into());
        return (RuleKind::Unsupported, String::new(), warnings);
    }
    // JSONPath
    if r.starts_with("$.") || r.starts_with("$[") || r.starts_with("@json:") {
        let out = r.trim_start_matches("@json:").to_owned();
        return (RuleKind::JsonPath, out, warnings);
    }
    // @css: 前缀
    if let Some(css) = r.strip_prefix("@css:") {
        let css = strip_regex_suffix(css, kind, &mut warnings);
        return (RuleKind::Selector, css.trim().to_owned(), warnings);
    }
    // Default 语法（含 tag./class./id. 分段）
    if looks_like_default(r) {
        match default_to_css(r) {
            Ok((sel, w)) => {
                warnings.extend(w);
                let sel = strip_regex_suffix(&sel, kind, &mut warnings);
                return (RuleKind::Selector, sel.to_owned(), warnings);
            }
            Err(e) => {
                warnings.push(e);
                return (RuleKind::Unsupported, String::new(), warnings);
            }
        }
    }
    // 纯 CSS / 纯字段名兜底
    let out = strip_regex_suffix(r, kind, &mut warnings);
    (RuleKind::Selector, out.trim().to_owned(), warnings)
}

fn looks_like_default(r: &str) -> bool {
    r.split('@').any(|seg| {
        let first = seg.split('.').next().unwrap_or("");
        matches!(first, "tag" | "class" | "id" | "text" | "children")
    }) && !r.contains(' ') // 纯 CSS 带空格组合器，不误判
}

/// Default 语法 → CSS（尽力）：按 `@` 分段链成后代选择器。
/// 位置段（纯数字）丢弃——W-Reader 取首个匹配，与位置 0 等价；
/// 末段访问器（text/href/…）丢弃——由目标字段语义决定取值方式。
fn default_to_css(r: &str) -> Result<(String, Vec<String>), String> {
    let mut warnings = Vec::new();
    let mut out: Vec<String> = Vec::new();
    let segs: Vec<&str> = r.split('@').collect();
    for (i, seg) in segs.iter().enumerate() {
        let is_last = i == segs.len() - 1;
        // 末段是访问器 → 丢弃
        if is_last && matches!(*seg, "text" | "ownText" | "textNodes" | "href" | "src" | "html" | "all") {
            continue;
        }
        let parts: Vec<&str> = seg.split('.').collect();
        let Some(ty) = parts.first() else { continue };
        let pos = parts.last().copied().filter(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()));
        let name = if pos.is_some() && parts.len() >= 2 {
            parts[1..parts.len() - 1].join(".")
        } else {
            parts[1..].join(".")
        };
        let piece = match *ty {
            "tag" if !name.is_empty() => name,
            "class" if !name.is_empty() => format!(".{}", name.replace('.', ".")),
            "id" if !name.is_empty() => format!("#{}", name),
            "children" => "*".to_owned(),
            "text" if name.is_empty() => continue, // 裸 text 段当访问器
            "text" => {
                warnings.push(format!("文本过滤 text.{name} 不支持，已忽略该段"));
                continue;
            }
            _ => {
                warnings.push(format!("无法转换的 Default 段: {seg}"));
                continue;
            }
        };
        if let Some(p) = pos
            && p != "0"
        {
            warnings.push(format!("位置 .{p} 已忽略（仅支持首个匹配）"));
        }
        out.push(piece);
    }
    if out.is_empty() {
        return Err(format!("Default 规则转换结果为空: {r}"));
    }
    Ok((out.join(" "), warnings))
}

/// 剥离 `##正则##替换`（及 OnlyOne 的 `###` 尾巴）后缀。
/// 替换对本身由 [`collect_content_regex`] 从原规则二次扫描收集。
fn strip_regex_suffix<'a>(rule: &'a str, kind: FieldKind, warnings: &mut Vec<String>) -> &'a str {
    if let Some(idx) = rule.find("##") {
        let (base, suffix) = rule.split_at(idx);
        let inner = suffix.trim_start_matches("##");
        if let Some((re, _rep)) = inner.split_once("##") {
            if !re.is_empty() && kind == FieldKind::Content {
                return base; // 由 collect_content_regex 收集
            }
            if !re.is_empty() {
                warnings.push(format!("非正文规则上的 ##替换 后缀已忽略: {suffix}"));
            }
        } else {
            warnings.push(format!("无法解析的正则后缀: {suffix}"));
        }
        return base;
    }
    rule
}

/// 二次扫描 content 规则，把 `##正则##替换` 转成 contentRegexList 条目。
fn collect_content_regex(rule: &str, rules: &mut ChapterRules, warnings: &mut Vec<String>) {
    let r = rule.trim();
    // 取第一个 ## 后缀组（base##re##rep[/###]）。
    let Some(idx) = r.find("##") else { return };
    let suffix = &r[idx..];
    let inner = suffix.trim_start_matches("##");
    match inner.split_once("##") {
        Some((re, rep)) => {
            let rep = rep.trim_end_matches('#');
            if !re.is_empty() {
                rules
                    .content_regex_list
                    .push(format!("{re}@replace:{rep}"));
            }
        }
        None => warnings.push(format!("无法解析的正文正则后缀: {suffix}")),
    }
}

/// 分页规则（nextTocUrl / nextContentUrl）：CSS → 选择器（引擎扩展：
/// 非脚本的分页规则按「下一页链接选择器」执行）；JS → 原样保留并警告。
fn convert_next_rule(rule: &str, label: &str) -> (Vec<String>, String) {
    let mut warnings = Vec::new();
    let r = rule.trim();
    if r.is_empty() {
        return (warnings, String::new());
    }
    if r.starts_with("@js:") || (r.starts_with("<js>") && r.ends_with("</js>")) {
        warnings.push(format!(
            "{label}: JS 分页规则已保留，但变量环境与 Legado 不同，可能无法工作"
        ));
        return (warnings, r.to_owned());
    }
    if r.starts_with("@XPath:") || r.starts_with("//") {
        warnings.push(format!("{label}: XPath 分页规则不支持，已跳过"));
        return (warnings, String::new());
    }
    if r.starts_with("http://") || r.starts_with("https://") {
        warnings.push(format!("{label}: 固定 URL 分页不支持，已跳过"));
        return (warnings, String::new());
    }
    // CSS 选择器（含 @css: 前缀与 @href 访问器）
    let sel = r.strip_prefix("@css:").unwrap_or(r);
    let sel = match sel.rsplit_once('@') {
        Some((base, acc)) if matches!(acc, "href" | "src" | "text") => base,
        _ => sel,
    };
    if crate::engine::parse_selector(sel).is_none() {
        warnings.push(format!("{label}: 无法识别的分页规则，已跳过: {r}"));
        return (warnings, String::new());
    }
    (warnings, sel.trim().to_owned())
}

/// `searchUrl` → W-Reader 搜索 URL/配置串。
fn convert_search_url(raw: &str) -> (String, Vec<String>) {
    let mut warnings = Vec::new();
    let raw = raw.trim();
    if raw.is_empty() {
        return (String::new(), warnings);
    }
    if raw.starts_with("@js:") || (raw.starts_with("<js>") && raw.ends_with("</js>")) {
        return (raw.to_owned(), warnings);
    }

    // 拆出 `,{...}` 选项块（POST 等）。
    let (url_part, options) = match split_url_options(raw) {
        Some((u, o)) => (u, Some(o)),
        None => (raw, None),
    };

    // {{key}}/{{page}} → ${key}/${page}；其余 {{expr}} → 转 @js 拼接。
    let (converted, w) = template_convert(url_part);
    warnings.extend(w);
    let mut converted = converted;

    if let Some(opts) = options {
        match convert_options(opts, &converted) {
            Ok(cfg) => converted = cfg,
            Err(e) => warnings.push(format!("searchUrl 选项解析失败（按普通 GET 处理）: {e}")),
        }
    }
    (converted, warnings)
}

/// 在第一个 `,{` 处拆分 URL 与选项 JSON（Legado `url,{...}` 形态）。
fn split_url_options(s: &str) -> Option<(&str, &str)> {
    let idx = s.find(",{")?;
    Some((&s[..idx], &s[idx + 1..]))
}

/// `{{key}}`/`{{page}}`/算术 → `${...}`；其他表达式 → `@js:` 字符串拼接。
fn template_convert(url: &str) -> (String, Vec<String>) {
    let mut warnings = Vec::new();
    if !url.contains("{{") {
        return (url.to_owned(), warnings);
    }
    let mut simple = String::new();
    let mut complex = false;
    let mut rest = url;
    while let Some(start) = rest.find("{{") {
        simple.push_str(&rest[..start]);
        let Some(end) = rest[start + 2..].find("}}") else {
            warnings.push("searchUrl 含未闭合的 {{".into());
            return (url.to_owned(), warnings);
        };
        let expr = rest[start + 2..start + 2 + end].trim();
        rest = &rest[start + 2 + end + 2..];
        match expr {
            "key" => simple.push_str("${key}"),
            "page" => simple.push_str("${page}"),
            _ if expr.chars().all(|c| {
                c.is_ascii_alphanumeric() || matches!(c, '_' | '+' | '-' | '*' | '/' | '(' | ')' | '.' | ' ')
            }) && expr.contains(['+', '-', '*', '/', '(']) =>
            {
                simple.push_str(&format!("${{{expr}}}"))
            }
            _ => {
                complex = true;
                break;
            }
        }
    }
    if complex {
        warnings.push(
            "searchUrl 含复杂 JS 表达式，已转为 @js 脚本（依赖 java.* 时可能失败）".into(),
        );
        return (to_js_concat(url), warnings);
    }
    simple.push_str(rest);
    (simple, warnings)
}

/// 把含 `{{expr}}` 的 URL 转成 `@js: "lit" + (expr) + "lit" …`。
fn to_js_concat(url: &str) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut rest = url;
    let mut lit = String::new();
    while let Some(start) = rest.find("{{") {
        lit.push_str(&rest[..start]);
        let end = rest[start + 2..].find("}}").map(|e| start + 2 + e).unwrap_or(rest.len());
        let expr = &rest[start + 2..end];
        if !lit.is_empty() {
            parts.push(format!("\"{}\"", lit.replace('\\', "\\\\").replace('"', "\\\"")));
            lit.clear();
        }
        parts.push(format!("({expr})"));
        rest = &rest[(end + 2).min(rest.len())..];
    }
    lit.push_str(rest);
    if !lit.is_empty() {
        parts.push(format!("\"{}\"", lit.replace('\\', "\\\\").replace('"', "\\\"")));
    }
    format!("@js: {}", parts.join(" + "))
}

/// Legado 选项 JSON → W-Reader 请求配置串。
fn convert_options(opts: &str, url: &str) -> Result<String, String> {
    let v: Value = crate::engine::httpcfg::parse_json_lenient_pub(opts)
        .ok_or("选项不是合法 JSON")?;
    let obj = v.as_object().ok_or("选项必须是对象")?;
    let method = obj.get("method").and_then(Value::as_str).unwrap_or("GET").to_uppercase();
    let mut out = serde_json::Map::new();
    out.insert("url".into(), Value::String(url.to_owned()));
    out.insert("method".into(), Value::String(method.clone()));

    if let Some(headers) = obj.get("headers").and_then(Value::as_object) {
        let h: serde_json::Map<String, Value> = headers
            .iter()
            .map(|(k, v)| (k.clone(), Value::String(v.to_string().trim_matches('"').to_owned())))
            .collect();
        out.insert("header".into(), Value::Object(h));
    }
    if let Some(body) = obj.get("body").and_then(Value::as_str) {
        // `k=v&k2=v2` → bodyParams（{{key}}/{{page}} 在此替换为 ${...}）。
        let mut params = serde_json::Map::new();
        for pair in body.split('&').filter(|s| !s.is_empty()) {
            if let Some((k, val)) = pair.split_once('=') {
                let val = val.replace("{{key}}", "${key}").replace("{{page}}", "${page}");
                params.insert(k.to_owned(), Value::String(val));
            }
        }
        out.insert("bodyParams".into(), Value::Object(params));
    }
    if obj.get("webView").and_then(Value::as_bool) == Some(true) {
        return Err("webView 选项不支持".into());
    }
    // 单引号容错由 httpcfg 负责；这里输出标准双引号 JSON。
    Ok(serde_json::Value::Object(out).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn convert_json_api_source() {
        let raw = r#"{
          "bookSourceUrl": "https://api.example.com",
          "bookSourceName": "示例API",
          "enabled": true,
          "searchUrl": "https://api.example.com/search?q={{key}}&page={{page}}",
          "ruleSearch": {
            "bookList": "$.data.list[*]",
            "name": "$.name",
            "author": "$.author",
            "bookUrl": "$.url"
          },
          "ruleToc": {
            "chapterList": "$.chapters[*]",
            "chapterName": "$.title",
            "chapterUrl": "$.url"
          },
          "ruleContent": {
            "content": "$.content"
          }
        }"#;
        let c = convert(raw).unwrap();
        assert_eq!(c.sites.len(), 1);
        let s = &c.sites[0];
        assert_eq!(s.id, "api.example.com");
        assert_eq!(s.name, "示例API");
        assert!(!s.has_html, "JSONPath 源 → hasHtml=false");
        assert!(s.search_rules.data_book_list_rule.contains("$.data.list"));
        assert_eq!(s.search_rules.url, "https://api.example.com/search?q=${key}&page=${page}");
        assert_eq!(s.book_info_rules.book_name_field, "name");
        assert_eq!(s.list_main_rules.url_data_rule, "$.chapters[*]");
        assert_eq!(s.chapter_rules.url_data_rule, "$.content");
    }

    #[test]
    fn convert_html_css_source() {
        let raw = r#"{
          "bookSourceUrl": "http://www.example.com/",
          "bookSourceName": "示例HTML",
          "searchUrl": "http://www.example.com/s?kw={{key}}",
          "ruleSearch": {
            "bookList": "@css:.book-list li",
            "name": "@css:.title a",
            "bookUrl": "@css:.title a"
          },
          "ruleToc": {
            "chapterList": "@css:#chapter li",
            "chapterName": "a",
            "chapterUrl": "a",
            "nextTocUrl": "@css:a[rel=next]@href"
          },
          "ruleContent": {
            "content": "@css:#content"
          }
        }"#;
        let c = convert(raw).unwrap();
        let s = &c.sites[0];
        assert!(s.has_html, "CSS 源 → hasHtml=true");
        assert_eq!(s.search_rules.book_list_element_name, ".book-list li");
        assert_eq!(s.search_rules.book_list_title_element, ".title a");
        assert_eq!(s.list_main_rules.list_main_element_name, "#chapter li");
        assert_eq!(s.list_main_rules.next_list_main_url, "a[rel=next]", "剥 @css: 与 @href");
        assert_eq!(s.chapter_rules.content_element_name, "#content");
    }

    #[test]
    fn convert_post_search_url() {
        let raw = r#"{
          "bookSourceUrl": "http://post.example.com",
          "bookSourceName": "P",
          "searchUrl": "http://post.example.com/search,{\"method\":\"POST\",\"body\":\"kw={{key}}&page={{page}}\"}",
          "ruleSearch": {"bookList": "@css li", "name": "a"}
        }"#;
        let c = convert(raw).unwrap();
        let url = &c.sites[0].search_rules.url;
        let cfg = crate::engine::httpcfg::parse(url);
        assert_eq!(cfg.method, "POST");
        assert_eq!(cfg.url, "http://post.example.com/search");
        assert_eq!(cfg.body.get("kw").map(String::as_str), Some("${key}"));
    }

    #[test]
    fn convert_default_syntax() {
        let raw = r#"{
          "bookSourceUrl": "http://d.example.com",
          "bookSourceName": "D",
          "searchUrl": "http://d.example.com/s?k={{key}}",
          "ruleSearch": {
            "bookList": "class.list@tag.li",
            "name": "tag.a@text",
            "bookUrl": "tag.a@href"
          },
          "ruleToc": {
            "chapterList": "tag.dd",
            "chapterName": "tag.a@text",
            "chapterUrl": "tag.a@href"
          },
          "ruleContent": {"content": "id.content@text"}
        }"#;
        let c = convert(raw).unwrap();
        let s = &c.sites[0];
        assert_eq!(s.search_rules.book_list_element_name, ".list li");
        assert_eq!(s.search_rules.book_list_title_element, "a");
        assert_eq!(s.list_main_rules.list_main_element_name, "dd");
        assert_eq!(s.chapter_rules.content_element_name, "#content");
    }

    #[test]
    fn xpath_and_js_rules_warn() {
        let raw = r#"{
          "bookSourceUrl": "http://x.example.com",
          "bookSourceName": "X",
          "searchUrl": "http://x.example.com/s?k={{key}}",
          "ruleSearch": {
            "bookList": "//div[@class='list']/li",
            "name": "@js: result.name"
          },
          "ruleToc": {"chapterList": "@css:#c li", "chapterName": "a", "chapterUrl": "a"},
          "ruleContent": {"content": "@css:#content"}
        }"#;
        let c = convert(raw).unwrap();
        assert!(c.warnings.iter().any(|w| w.contains("XPath")), "{:?}", c.warnings);
        assert!(c.warnings.iter().any(|w| w.contains("JS 规则")), "{:?}", c.warnings);
        assert_eq!(c.sites.len(), 1, "站点仍然导入");
    }

    #[test]
    fn content_regex_suffix_converted() {
        let raw = r#"{
          "bookSourceUrl": "http://r.example.com",
          "bookSourceName": "R",
          "searchUrl": "http://r.example.com/s?k={{key}}",
          "ruleSearch": {"bookList": "@css li", "name": "a"},
          "ruleToc": {"chapterList": "@css li", "chapterName": "a", "chapterUrl": "a"},
          "ruleContent": {"content": "@css:#content##<br\\s*/+>##"}
        }"#;
        let c = convert(raw).unwrap();
        let list = &c.sites[0].chapter_rules.content_regex_list;
        assert_eq!(list.len(), 1, "{list:?}");
        assert!(list[0].starts_with("<br"), "{list:?}");
        assert!(list[0].contains("@replace:"), "{list:?}");
    }

    #[test]
    fn reject_non_http_source() {
        let err = convert(r#"{"bookSourceUrl": "ftp://x", "searchUrl": "http://a/s"}"#);
        assert!(err.is_err());
    }
}
