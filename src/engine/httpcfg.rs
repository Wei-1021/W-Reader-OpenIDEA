//! 移植自 `util.http.HttpRequestConfigParser`：规则的 `url` 字段既可能是
//! 普通 URL，也可能是携带 method / query / body / headers 的 JSON 配置串
//! （Gson 容忍单引号）。凡解析不出 JSON 的内容，一律原样当作 GET 的 URL，
//! 与原版行为完全一致。

use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq)]
pub struct RequestConfig {
    pub url: String,
    pub method: String,
    pub query: BTreeMap<String, String>,
    pub body: BTreeMap<String, String>,
    pub header: BTreeMap<String, String>,
}

impl Default for RequestConfig {
    fn default() -> Self {
        Self {
            url: String::new(),
            method: "GET".into(),
            query: BTreeMap::new(),
            body: BTreeMap::new(),
            header: BTreeMap::new(),
        }
    }
}

/// 按 `HttpRequestConfigParser` 的方式解析 `config`。
pub fn parse(config: &str) -> RequestConfig {
    let mut cfg = RequestConfig::default();
    match parse_json_lenient(config) {
        Some(obj) if obj.get("url").and_then(Value::as_str).is_some() => {
            cfg.url = obj["url"].as_str().unwrap_or_default().to_owned();
            cfg.method = obj
                .get("method")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .unwrap_or_else(|| "GET".into());
            if let Some(m) = obj.get("queryParams") {
                str_map(m, &mut cfg.query);
            }
            if let Some(m) = obj.get("bodyParams") {
                str_map(m, &mut cfg.body);
            }
            if let Some(m) = obj.get("header") {
                str_map(m, &mut cfg.header);
            }
            cfg
        }
        // 不是 JSON（或缺 url）：整串即 URL，GET，无附加项 ——
        // 对应原版 `validJson == false` 分支。
        _ => {
            cfg.url = config.to_owned();
            cfg
        }
    }
}

fn str_map(v: &Value, out: &mut BTreeMap<String, String>) {
    if let Some(obj) = v.as_object() {
        for (k, val) in obj {
            let s = match val {
                Value::String(s) => s.clone(),
                Value::Number(n) => n.to_string(),
                Value::Bool(b) => b.to_string(),
                _ => continue,
            };
            out.insert(k.clone(), s);
        }
    }
}

/// 具备 Gson 宽容度的 JSON：允许用单引号作字符串分隔符。
pub fn parse_json_lenient_pub(s: &str) -> Option<Value> {
    parse_json_lenient(s)
}

fn parse_json_lenient(s: &str) -> Option<Value> {
    if let Ok(v) = serde_json::from_str::<Value>(s) {
        return Some(v);
    }
    let converted = single_to_double_quotes(s);
    serde_json::from_str::<Value>(&converted).ok()
}

/// 把 `'...'` 字符串字面量改写为 `"..."`。规则配置里单引号只作分隔符
/// （内部没有转义引号），与内置规则中 Gson 的用法一致。
fn single_to_double_quotes(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_string = false;
    let mut quote = '"';
    for ch in s.chars() {
        if in_string {
            if ch == quote {
                in_string = false;
                out.push('"');
            } else if ch == '"' && quote == '\'' {
                // 单引号字符串内部出现的双引号：保留为字符串内容。
                out.push_str("\\\"");
            } else {
                out.push(ch);
            }
        } else if ch == '\'' || ch == '"' {
            in_string = true;
            quote = ch;
            out.push('"');
        } else {
            out.push(ch);
        }
    }
    out
}

/// 把 `query` 参数拼接到 `url` 后面，不做二次编码（原版同样不编码），
/// 返回最终 URL。
pub fn with_query(url: &str, query: &BTreeMap<String, String>) -> String {
    if query.is_empty() {
        return url.to_owned();
    }
    let mut out = url.to_owned();
    out.push(if url.contains('?') { '&' } else { '?' });
    let mut first = true;
    for (k, v) in query {
        if !first {
            out.push('&');
        }
        first = false;
        out.push_str(k);
        out.push('=');
        out.push_str(v);
    }
    out
}

/// `application/x-www-form-urlencoded` 请求体（原版用
/// `UrlEncodedFormEntity(..., "UTF-8")`）。
pub fn form_body(params: &BTreeMap<String, String>) -> Vec<u8> {
    let mut out = String::new();
    let mut first = true;
    for (k, v) in params {
        if !first {
            out.push('&');
        }
        first = false;
        out.push_str(&percent_encode(k));
        out.push('=');
        out.push_str(&percent_encode(v));
    }
    out.into_bytes()
}

fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_url_is_get() {
        let c = parse("http://www.xbiqugu.net/modules/article/waps.php?searchkey=${key}");
        assert_eq!(c.method, "GET");
        assert!(c.query.is_empty());
        assert!(c.url.starts_with("http"));
    }

    #[test]
    fn single_quoted_post_config() {
        let c = parse("{'url':'http://www.badaoge.org/modules/article/search.php','method':'POST','queryParams':{},'bodyParams':{'searchkey':'${key}'},'header':{}}");
        assert_eq!(c.method, "POST");
        assert_eq!(c.url, "http://www.badaoge.org/modules/article/search.php");
        assert_eq!(c.body.get("searchkey").map(String::as_str), Some("${key}"));
    }

    #[test]
    fn double_quoted_config_with_query_and_headers() {
        let c = parse(r#"{"url":"http://x/s","method":"GET","queryParams":{"q":"1"},"header":{"Host":"x"}}"#);
        assert_eq!(c.query.get("q").map(String::as_str), Some("1"));
        assert_eq!(c.header.get("Host").map(String::as_str), Some("x"));
    }

    #[test]
    fn query_appending_respects_existing_query() {
        let mut q = BTreeMap::new();
        q.insert("a".into(), "1".into());
        assert_eq!(with_query("http://x", &q), "http://x?a=1");
        assert_eq!(with_query("http://x?p=0", &q), "http://x?p=0&a=1");
    }

    #[test]
    fn form_body_is_urlencoded() {
        let mut p = BTreeMap::new();
        p.insert("searchkey".into(), "斗罗大陆".into());
        let body = String::from_utf8(form_body(&p)).unwrap();
        assert!(body.starts_with("searchkey="));
        assert!(body.contains('%'), "non-ASCII must be percent-encoded: {body}");
    }

    #[test]
    fn garbage_falls_back_to_whole_string_url() {
        let c = parse("not json at all");
        assert_eq!(c.url, "not json at all");
        assert_eq!(c.method, "GET");
    }
}
