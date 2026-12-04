//! 求值原语：JSONPath、CSS 选择器拆解、标量格式化与请求配置入口
//!（被 search/toc/content 复用的底层工具）。
use super::*;

// ---------------------------------------------------------------------------
// 公共辅助函数
// ---------------------------------------------------------------------------

/// Jayway 子集 JSONPath：`$.a.b`、`[*]`、`[n]`、`$` —— 对内置规则足够用
/// （docs/original-spec.md §2.3.7）。
///
/// jsonpath-rust 的 `find` 总是返回匹配数组；Jayway 对*确定*路径返回值本身、
/// 对*不确定*路径（`[*]`、过滤器）返回列表。因此这里按此规则解包确定路径的
/// 单个匹配。无匹配或路径非法返回 `None`（原版会抛异常，调用方按空处理）。
pub fn json_path(path: &str, body: &str) -> Option<Json> {
    let data: Json = serde_json::from_str(body).ok()?;
    let compiled = JsonPath::try_from(path).ok()?;
    let found = compiled.find(&data);
    match found {
        Json::Null => None,
        Json::Array(items) => {
            let indefinite = path.contains("[*]") || path.contains("[?(") || path.contains("[..");
            if indefinite {
                Some(Json::Array(items))
            } else {
                match items.len() {
                    0 => None,
                    1 => Some(items.into_iter().next().expect("len checked")),
                    _ => Some(Json::Array(items)),
                }
            }
        }
        other => Some(other),
    }
}

pub fn parse_selector(sel: &str) -> Option<Selector> {
    let sel = sel.trim();
    if sel.is_empty() {
        return None;
    }
    Selector::parse(sel).ok()
}

/// 以 `@` 分段，第一段是选择器，其余段携带 front/back 拼接信息。
pub(super) fn first_selector_segment(rule: &str, default: &str) -> String {
    let rule = rule.trim();
    if rule.is_empty() {
        return default.to_owned();
    }
    rule.split('@').next().unwrap_or(default).to_owned()
}

pub(super) fn split_front_back(rule: &str) -> (String, String) {
    let mut front = String::new();
    let mut back = String::new();
    for segment in rule.split('@').skip(1) {
        if let Some(rest) = segment.strip_prefix(FRONT_FLAG) {
            front.push_str(rest);
        } else if let Some(rest) = segment.strip_prefix(BACK_FLAG) {
            back.push_str(rest);
        }
    }
    (front, back)
}

pub(super) fn json_scalar(v: &Json) -> String {
    match v {
        Json::String(s) => s.clone(),
        Json::Number(n) => n.to_string(),
        Json::Bool(b) => b.to_string(),
        Json::Null => String::new(),
        other => other.to_string(),
    }
}

pub(super) fn looks_like_json(s: &str) -> bool {
    let t = s.trim_start();
    (t.starts_with('[') || t.starts_with('{')) && serde_json::from_str::<Json>(s).is_ok()
}

pub(super) fn is_void_element(name: &str) -> bool {
    matches!(
        name,
        "area" | "base" | "br" | "col" | "embed" | "hr" | "img" | "input" | "link" | "meta" | "param" | "source" | "track" | "wbr"
    )
}

/// 为规则 URL 构造 `HttpRequestConfig`，构造前先把模板变量代入配置串。
pub fn request_for(config_str: &str, vars: &[(&str, &str)]) -> RequestConfig {
    let mut rendered = config_str.to_owned();
    if !vars.is_empty() {
        let map: HashMap<&str, Value> = vars.iter().map(|(k, v)| (*k, Value::Str((*v).to_owned()))).collect();
        rendered = template::render(&rendered, &map);
    }
    httpcfg::parse(&rendered)
}

