//! 正文：提取 / 清洗 / handleContent / 文本工具（html→文本、实体解码、
//! UTF-16 切行）与 s/// 内容规则（ContentParser/ContentFormatter 对应物）。
use super::*;

// ---------------------------------------------------------------------------
// 章节正文
// ---------------------------------------------------------------------------

/// `ContentParser.shouldUseApiMethod`（是否走 API 取正文）
pub fn content_is_api(rules: &ChapterRules) -> bool {
    !rules.url.trim().is_empty() && !rules.url_data_rule.trim().is_empty()
}

/// `ContentParser.handleContent`：先执行 `contentHandleRule` 脚本
/// （`processContentByRule`），再走 [`clean_content`]（归一化 + contentRegexList）。
/// 非脚本、非 `<java>` 的 handle 规则按原版直接透传（不执行）。
pub fn handle_content(content: &str, rules: &ChapterRules) -> Result<String, String> {
    let mut out = content.to_owned();
    let rule = rules.content_handle_rule.trim();
    if !rule.is_empty() {
        if crate::engine::script::is_java_config(rule) {
            return Err("正文处理的 Java 脚本规则（<java>）暂不支持，请改用 @js:".into());
        }
        if crate::engine::script::extract_js(rule).is_some() {
            out = crate::engine::script::eval_str(
                rule,
                &[("content", crate::engine::script::Var::Str(out))],
                None,
            )?;
        }
    }
    Ok(clean_content(&out, rules))
}

/// 提取页面 `<body>` 的 outer HTML（Jsoup `body.toString()`）；无 body 时返回原文。
pub fn body_outer_html(page: &str) -> String {
    let doc = Html::parse_document(page);
    let sel = match Selector::parse("body") {
        Ok(s) => s,
        Err(_) => return page.to_owned(),
    };
    doc.select(&sel)
        .next()
        .map(|b| b.html())
        .unwrap_or_else(|| page.to_owned())
}

/// 提取页面 `<body>` 的 inner HTML（Jsoup `body.html()`）；无 body 时返回原文。
pub fn body_inner_html(page: &str) -> String {
    let doc = Html::parse_document(page);
    let sel = match Selector::parse("body") {
        Ok(s) => s,
        Err(_) => return page.to_owned(),
    };
    doc.select(&sel)
        .next()
        .map(|b| b.inner_html())
        .unwrap_or_else(|| page.to_owned())
}

/// 分页「下一页链接」提取（引擎扩展：非脚本的 nextListMainUrl/nextContentUrl
/// 视为 CSS 选择器，取首个匹配的 `href`；无匹配返回 `""` 表示分页结束）。
pub fn next_link_href(page: &str, selector: &str) -> String {
    let Some(sel) = parse_selector(selector) else {
        return String::new();
    };
    let doc = Html::parse_document(page);
    doc.select(&sel)
        .next()
        .and_then(|el| el.attr("href").map(str::to_owned))
        .unwrap_or_default()
}

/// `ContentParser.loadContentViaHtml`：选出正文容器，并把每个非空、非 void
/// 元素重新包成 `<tag>inner</tag>`。
pub fn parse_content_html(html: &str, rules: &ChapterRules) -> String {
    let doc = Html::parse_document(html);
    let sel = match parse_selector(&rules.content_element_name) {
        Some(s) => s,
        None => return String::new(),
    };
    let mut out = String::new();
    for el in doc.select(&sel) {
        let name = el.value().name().to_owned();
        if is_void_element(&name) {
            continue;
        }
        let inner = el.inner_html();
        if inner.trim().is_empty() {
            continue;
        }
        out.push_str(&format!("<{name}>{inner}</{name}>"));
    }
    out
}

/// `ContentParser.loadContentViaApi`（JSON 取正文）
pub fn parse_content_json(body: &str, rules: &ChapterRules) -> String {
    json_path(&rules.url_data_rule, body).map(|v| json_scalar(&v)).unwrap_or_default()
}

/// 分页下一页的 JSON 提取（`nextContentApiDataRule`，原版
/// `requestNextPageContent` 的 useNextContentApi 分支）。
pub fn parse_content_json_api(body: &str, rule: &str) -> String {
    json_path(rule, body).map(|v| json_scalar(&v)).unwrap_or_default()
}

/// `ContentParser.handleContent` 去掉脚本阶段的部分：先归一化 `\n`/`\t`，
/// 再按顺序执行 `contentRegexList`。
pub fn clean_content(content: &str, rules: &ChapterRules) -> String {
    let mut out = content.replace('\n', "<br/>").replace('\t', "&nbsp;&nbsp;&nbsp;&nbsp;");
    for entry in &rules.content_regex_list {
        let (regex, replacement) = match entry.split_once(REPLACE_FLAG) {
            Some((r, rep)) => (r, rep),
            None => (entry.as_str(), ""),
        };
        let re = match Regex::new(regex) {
            Ok(r) => r,
            Err(_) => continue,
        };
        out = re.replace_all(&out, replacement).into_owned();
    }
    out
}

/// `ContentFormatter.processChapterContentText`：标签 → 分隔符、压缩空白、
/// 解 HTML 实体 → 得到供切行的纯文本。
pub fn html_to_text(html: &str) -> String {
    let tags = Regex::new(r"<[^>]+>").expect("static regex");
    let stripped = tags.replace_all(html, "　");
    let collapsed = normalize_space(&stripped);
    unescape_html(&collapsed)
}

/// `StringUtils.normalizeSpace`（Apache）：去首尾并把连续空白折叠成一个
/// ASCII 空格。Java 的 `Character.isWhitespace` 与 Rust 的
/// `char::is_whitespace` 在 NBSP 上判定不同，这里按 Java 的字符集对齐。
pub fn normalize_space(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut pending_ws = false;
    for ch in s.chars() {
        if java_is_whitespace(ch) {
            pending_ws = true;
        } else {
            if pending_ws && !out.is_empty() {
                out.push(' ');
            }
            pending_ws = false;
            out.push(ch);
        }
    }
    out
}

pub(super) fn java_is_whitespace(c: char) -> bool {
    matches!(c,
        '\t' | '\n' | '\u{000B}' | '\u{000C}' | '\r' | ' '
        | '\u{001C}'..='\u{001F}'
        | '\u{0085}' | '\u{2028}' | '\u{2029}'
        | '\u{1680}' | '\u{2000}'..='\u{2006}' | '\u{2008}'..='\u{200A}'
        | '\u{205F}' | '\u{3000}')
}

/// `StringEscapeUtils.unescapeHtml4`，只覆盖小说站实际会输出的实体。
pub fn unescape_html(s: &str) -> String {
    if !s.contains('&') {
        return s.to_owned();
    }
    let re = Regex::new(r"&(#[xX]?[0-9a-fA-F]+|[a-zA-Z][a-zA-Z0-9]*);").expect("static regex");
    re.replace_all(s, |caps: &regex::Captures| {
        let body = &caps[1];
        if let Some(hex) = body.strip_prefix('#') {
            let code = if let Some(h) = hex.strip_prefix(['x', 'X']) {
                u32::from_str_radix(h, 16).ok()
            } else {
                hex.parse().ok()
            };
            return code
                .and_then(char::from_u32)
                .map(String::from)
                .unwrap_or_else(|| caps[0].to_owned());
        }
        match body {
            "amp" => "&".into(),
            "lt" => "<".into(),
            "gt" => ">".into(),
            "quot" => "\"".into(),
            "apos" => "'".into(),
            "nbsp" => "\u{00A0}".into(),
            "mdash" => "—".into(),
            "ndash" => "–".into(),
            "hellip" => "…".into(),
            "middot" => "·".into(),
            "copy" => "©".into(),
            "reg" => "®".into(),
            "trade" => "™".into(),
            "deg" => "°".into(),
            "times" => "×".into(),
            "divide" => "÷".into(),
            "plusmn" => "±".into(),
            "ldquo" => "“".into(),
            "rdquo" => "”".into(),
            "lsquo" => "‘".into(),
            "rsquo" => "’".into(),
            "bull" => "•".into(),
            _ => caps[0].to_owned(),
        }
    })
    .into_owned()
}

/// 过长段落切块（原版 `StringUtil.splitStringByMaxChars` 的均衡化改进）：
/// 按 UTF-16 码元（Java `String.length()`）计数，每块至多 `max_chars`，但
/// **块大小均衡** —— 原版等长切会在段尾留一个很短的尾块（如 40 字 → 30+10），
/// 各行字数差异过大；此处按 k=⌈n/max⌉ 块均分，大小至多差 1（40 → 20+20）。
/// 代理对绝不会被切成两半 —— 而是该块多带一个码元（Java 会产出孤立代理项，
/// Rust 字符串存不了）。
pub fn split_lines(text: &str, max_chars: usize) -> Vec<String> {
    if text.is_empty() || max_chars == 0 {
        return Vec::new();
    }
    let utf16: Vec<u16> = text.encode_utf16().collect();
    let n = utf16.len();
    let k = n.div_ceil(max_chars);
    let base = n / k; // 基础块大小；前 `extra` 块多带一个码元
    let extra = n % k;
    let mut lines = Vec::new();
    let mut start = 0;
    for i in 0..k {
        // 代理对扩块会从前一块挪走码元：按剩余量收口，末尾不超界。
        let remaining = n - start;
        if remaining == 0 {
            break;
        }
        let size = if i < extra { base + 1 } else { base }.min(remaining);
        let mut end = start + size;
        // 不要切断代理对：块向后多扩一个码元。
        if end < n
            && (0xDC00..=0xDFFF).contains(&utf16[end])
            && (0xD800..=0xDBFF).contains(&utf16[end - 1])
        {
            end += 1;
        }
        lines.push(match String::from_utf16(&utf16[start..end]) {
            Ok(s) => s,
            Err(_) => String::from_utf16_lossy(&utf16[start..end]),
        });
        start = end;
    }
    lines
}

// ---------------------------------------------------------------------------
// 本地替换规则（`ContentRuleApplier`）：`s/regex/repl/flags`
// ---------------------------------------------------------------------------

/// 执行 `s/regex/replacement/flags` 规则（按换行或 `|||` 分隔多条），
/// 与 `ContentRuleApplier.applyRules` 行为一致。
pub fn apply_content_rules(text: &str, rules_str: &str) -> String {
    if text.is_empty() || rules_str.trim().is_empty() {
        return text.to_owned();
    }
    let mut result = text.to_owned();
    for part in rules_str.split(['\n', '\r']).flat_map(|p| p.split("|||")) {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        if let Some(rule) = parse_s_rule(part) {
            let (re, replacement, global) = rule;
            result = if global {
                re.replace_all(&result, replacement).into_owned()
            } else {
                re.replace(&result, replacement).into_owned()
            };
        }
    }
    result
}

/// 解析 `s<delim>regex<delim>replacement<delim>flags`，分隔符支持转义；
/// 规则格式错误或正则编译失败时返回 `None`。
pub(super) fn parse_s_rule(rule: &str) -> Option<(Regex, String, bool)> {
    let chars: Vec<char> = rule.chars().collect();
    if chars.len() < 4 || chars[0] != 's' {
        return None;
    }
    let delim = chars[1];
    let second = find_unescaped(&chars, delim, 2)?;
    let third = find_unescaped(&chars, delim, second + 1);
    let (regex, replacement, flags) = match third {
        Some(t) => (
            chars[2..second].iter().collect::<String>(),
            chars[second + 1..t].iter().collect::<String>(),
            chars[t + 1..].iter().collect::<String>(),
        ),
        None => (chars[2..second].iter().collect::<String>(), String::new(), String::new()),
    };
    let unescape = |s: String| s.replace(&format!("\\{delim}"), &delim.to_string());
    let regex = unescape(regex);
    let replacement = unescape(replacement);
    let global = flags.contains('g');
    let case_insensitive = flags.contains('i');
    let mut builder = Regex::new(&regex).ok()?;
    if case_insensitive {
        builder = Regex::new(&format!("(?i){regex}")).ok()?;
    }
    Some((builder, replacement, global))
}

pub(super) fn find_unescaped(chars: &[char], delim: char, from: usize) -> Option<usize> {
    let mut i = from;
    while i < chars.len() {
        if chars[i] == '\\' && i + 1 < chars.len() {
            i += 2;
            continue;
        }
        if chars[i] == delim {
            return Some(i);
        }
        i += 1;
    }
    None
}

