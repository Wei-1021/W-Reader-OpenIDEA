//! `@js:` / `<js></js>` 规则脚本执行（boa 引擎）+ Rhino 风格宿主垫片。
//!
//! 逐调用点对齐原版 `ScriptCodeUtil` + `RhinoJsEngine`：
//! - 变量注入与原版 `jsParams` 绑定同名（`key`/`page`/`content`/`bookInfo`…）；
//! - DOM 垫片提供 `bodyElement`/`prePageElement` 的 `selectFirst`/`attr`/
//!   `text`/`html`，以及 `urlUtil.getFullURL`（原版注入 `UrlUtil` 实例）；
//! - Rhino 的 Java 互操作以 polyfill 补齐（`String.prototype.matches` 全匹配语义）。
//!
//! 已知差异：原版 Rhino 有 5s 执行超时，boa 无公开中断接口；脚本死循环时
//! 依赖宿主 `begin_task` 预算兜底。`<java>`（Janino/反射）仍不支持。

use crate::engine::urlutil::build_full_url;
use boa_engine::{Context, JsResult, JsString, JsValue, NativeFunction, Source};
use ego_tree::NodeId;
use scraper::{ElementRef, Html, Selector};
use std::cell::RefCell;

// ---------------------------------------------------------------------------
// 入口：从规则配置提取并执行
// ---------------------------------------------------------------------------

/// 提取 `@js:` / `<js>…</js>` 中的 JS 源码；`<java>` 或非脚本返回 `None`。
/// `<java>` 由调用方用 [`is_java_config`] 单独识别并报错。
pub fn extract_js(config: &str) -> Option<&str> {
    let t = config.trim_start();
    if let Some(rest) = t.strip_prefix("@js:") {
        return Some(rest);
    }
    if t.starts_with("<js>") && t.ends_with("</js>") && t.len() >= 8 {
        return Some(&t[4..t.len() - 5]);
    }
    None
}

/// 是否为 `<java>…</java>` 配置（本引擎不支持，调用方应给出明确错误）。
pub fn is_java_config(config: &str) -> bool {
    let t = config.trim_start();
    t.starts_with("<java>") && t.ends_with("</java>")
}

/// 脚本执行中可用的变量。
pub enum Var {
    Str(String),
    Num(f64),
    /// 注入为 JS 对象字面量（JSON 是 JS 表达式的子集）。
    Json(serde_json::Value),
    /// `<body>`（或根元素）句柄；`html` 为 `None` 时注入 `null`。
    Body,
    Null,
}

/// 执行脚本，把完成值转成字符串（`undefined`/`null` → `""`）。
///
/// `html` 为当前页面源码：提供 `Var::Body` 时解析出 `<body>` 注入；
/// 否则 `Var::Body` 注入 `null`（对应原版 API 模式 `bodyElement=null`）。
pub fn eval_str(config: &str, vars: &[(&str, Var)], html: Option<&str>) -> Result<String, String> {
    match eval_value(config, vars, html)? {
        Out::Str(s) => Ok(s),
        Out::List(_) => Err("脚本应返回字符串，却返回了数组".into()),
    }
}

/// 执行脚本并要求结果为字符串数组（章节 URL 批量脚本，对应
/// `ScriptCodeUtil.getScriptCodeExeListResult`）。
pub fn eval_str_list(
    config: &str,
    vars: &[(&str, Var)],
    html: Option<&str>,
) -> Result<Vec<String>, String> {
    match eval_value(config, vars, html)? {
        Out::List(v) => Ok(v),
        Out::Str(_) => Err("脚本应返回 URL 数组".into()),
    }
}

enum Out {
    Str(String),
    List(Vec<String>),
}

// ---------------------------------------------------------------------------
// DOM 垫片状态（thread-local；WASM 单线程，eval 同步）
// ---------------------------------------------------------------------------

#[derive(Default)]
struct Arena {
    docs: Vec<Html>,
    /// 句柄 → (文档下标, 节点 id)。
    els: Vec<(u32, NodeId)>,
}

impl Arena {
    fn clear(&mut self) {
        self.docs.clear();
        self.els.clear();
    }

    fn add_doc(&mut self, html: &str) -> u32 {
        self.docs.push(Html::parse_document(html));
        (self.docs.len() - 1) as u32
    }

    /// 文档的 `<body>`（缺省回落根元素）句柄。
    fn body_handle(&mut self, doc: u32) -> f64 {
        let node = {
            let d = &self.docs[doc as usize];
            let body_sel = Selector::parse("body").expect("static selector");
            d.select(&body_sel)
                .next()
                .or_else(|| Some(d.root_element()))
                .map(|el| el.id())
                // root_element 不会失败；保守返回 0 号节点
                .unwrap_or_else(|| d.root_element().id())
        };
        self.push(doc, node)
    }

    fn push(&mut self, doc: u32, node: NodeId) -> f64 {
        self.els.push((doc, node));
        (self.els.len() - 1) as f64
    }

    fn resolve(&self, handle: f64) -> Option<(u32, NodeId)> {
        if !handle.is_finite() || handle < 0.0 {
            return None;
        }
        self.els.get(handle as usize).copied()
    }
}

thread_local! {
    static ARENA: RefCell<Arena> = RefCell::new(Arena::default());
}

/// 作用域守卫：eval 前装入 DOM，结束后无论如何清空。
struct ArenaGuard;

impl ArenaGuard {
    fn install(html: Option<&str>, want_dom: bool) -> Option<f64> {
        ARENA.with(|a| {
            let mut a = a.borrow_mut();
            a.clear();
            if !want_dom {
                return None;
            }
            let src = html?;
            let doc = a.add_doc(src);
            Some(a.body_handle(doc))
        })
    }
}

impl Drop for ArenaGuard {
    fn drop(&mut self) {
        ARENA.with(|a| a.borrow_mut().clear());
    }
}

// ---------------------------------------------------------------------------
// 原生函数（fn 指针 + thread-local，避免 GC 捕获问题）
// ---------------------------------------------------------------------------

fn arg_str(args: &[JsValue], i: usize, ctx: &mut Context) -> Result<String, String> {
    let v = args.get(i).ok_or_else(|| format!("缺少参数 {i}"))?;
    v.to_string(ctx)
        .map_err(|e| e.to_string())
        .map(|s| s.to_std_string_lossy())
}

fn arg_num(args: &[JsValue], i: usize) -> Result<f64, String> {
    args.get(i)
        .and_then(|v| v.as_number())
        .ok_or_else(|| format!("参数 {i} 不是数字"))
}

fn js_str(s: &str) -> JsValue {
    JsValue::from(JsString::from(s))
}

fn js_err(msg: impl std::fmt::Display) -> boa_engine::JsError {
    boa_engine::JsNativeError::error()
        .with_message(msg.to_string())
        .into()
}

/// `__selectFirst(handle, selector) -> handle | null`
fn native_select_first(
    _: &JsValue,
    args: &[JsValue],
    ctx: &mut Context,
) -> JsResult<JsValue> {
    let h = arg_num(args, 0).map_err(js_err)?;
    let sel_src = arg_str(args, 1, ctx).map_err(js_err)?;
    let selector = Selector::parse(&sel_src).map_err(|e| js_err(format!("非法选择器: {e}")))?;
    ARENA.with(|a| {
        let a = a.borrow();
        let Some((doc, node)) = a.resolve(h) else {
            return Ok(JsValue::null());
        };
        let Some(el) = a
            .docs
            .get(doc as usize)
            .and_then(|d| d.tree.get(node))
            .and_then(ElementRef::wrap)
        else {
            return Ok(JsValue::null());
        };
        let Some(first) = el.select(&selector).next() else {
            return Ok(JsValue::null());
        };
        let id = first.id();
        drop(a);
        let h2 = ARENA.with(|a| a.borrow_mut().push(doc, id));
        Ok(JsValue::from(h2))
    })
}

/// `__select(handle, selector) -> handle[]`
fn native_select(_: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let h = arg_num(args, 0).map_err(js_err)?;
    let sel_src = arg_str(args, 1, ctx).map_err(js_err)?;
    let selector = Selector::parse(&sel_src).map_err(|e| js_err(format!("非法选择器: {e}")))?;
    let ids: Vec<(u32, NodeId)> = ARENA.with(|a| {
        let a = a.borrow();
        let Some((doc, node)) = a.resolve(h) else {
            return Vec::new();
        };
        let Some(el) = a
            .docs
            .get(doc as usize)
            .and_then(|d| d.tree.get(node))
            .and_then(ElementRef::wrap)
        else {
            return Vec::new();
        };
        el.select(&selector).map(|e| (doc, e.id())).collect()
    });
    let mut handles = Vec::with_capacity(ids.len());
    ARENA.with(|a| {
        let mut a = a.borrow_mut();
        for (doc, id) in ids {
            handles.push(a.push(doc, id));
        }
    });
    let arr = boa_engine::object::builtins::JsArray::new(&mut *ctx)?;
    for hnd in handles {
        arr.push(JsValue::from(hnd), &mut *ctx)?;
    }
    Ok(arr.into())
}

/// `__attr(handle, name) -> string`（缺属性返回 `""`，对齐 Jsoup `attr`）
fn native_attr(_: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let h = arg_num(args, 0).map_err(js_err)?;
    let name = arg_str(args, 1, ctx).map_err(js_err)?;
    let out = ARENA.with(|a| {
        let a = a.borrow();
        a.resolve(h)
            .and_then(|(doc, node)| {
                a.docs
                    .get(doc as usize)
                    .and_then(|d| d.tree.get(node))
                    .and_then(ElementRef::wrap)
            })
            .and_then(|el| el.attr(&name).map(str::to_owned))
            .unwrap_or_default()
    });
    Ok(js_str(&out))
}

/// `__text(handle) -> string`（空白折叠，对齐 Jsoup `Element.text()`）
fn native_text(_: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let h = arg_num(args, 0).map_err(js_err)?;
    let _ = ctx;
    let out = ARENA.with(|a| {
        let a = a.borrow();
        a.resolve(h)
            .and_then(|(doc, node)| {
                a.docs
                    .get(doc as usize)
                    .and_then(|d| d.tree.get(node))
                    .and_then(ElementRef::wrap)
            })
            .map(|el| crate::engine::normalize_space(&el.text().collect::<String>()))
            .unwrap_or_default()
    });
    Ok(js_str(&out))
}

/// `__html(handle) -> string`（inner HTML，对齐 Jsoup `Element.html()`）
fn native_html(_: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let h = arg_num(args, 0).map_err(js_err)?;
    let _ = ctx;
    let out = ARENA.with(|a| {
        let a = a.borrow();
        a.resolve(h)
            .and_then(|(doc, node)| {
                a.docs
                    .get(doc as usize)
                    .and_then(|d| d.tree.get(node))
                    .and_then(ElementRef::wrap)
            })
            .map(|el| el.inner_html())
            .unwrap_or_default()
    });
    Ok(js_str(&out))
}

/// `__getFullURL(base, rel) -> string`
fn native_get_full_url(_: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let base = arg_str(args, 0, ctx).map_err(js_err)?;
    let rel = arg_str(args, 1, ctx).map_err(js_err)?;
    Ok(js_str(&build_full_url(&base, &rel)))
}

// ---------------------------------------------------------------------------
// JS 垫片（prelude）与变量注入
// ---------------------------------------------------------------------------

/// Rhino DOM/互操作 polyfill。`String.prototype.matches` 采用 Java 全匹配语义。
const PRELUDE: &str = r#"
function __El(h) { this.h = h; }
__El.prototype.selectFirst = function(s) { var r = __selectFirst(this.h, s); return r === null ? null : new __El(r); };
__El.prototype.select = function(s) { var a = __select(this.h, s); var o = []; for (var i = 0; i < a.length; i++) o.push(new __El(a[i])); return o; };
__El.prototype.attr = function(n) { return __attr(this.h, n); };
__El.prototype.text = function() { return __text(this.h); };
__El.prototype.html = function() { return __html(this.h); };
var urlUtil = { getFullURL: function(b, p) { return __getFullURL(b, p); } };
if (!String.prototype.matches) {
    String.prototype.matches = function(re) { return new RegExp("^(?:" + re + ")$").test(this); };
}
"#;

/// 变量注入为 `var name = <literal>;`。字符串/对象经 JSON 编码（合法 JS 字面量）。
fn var_literal(v: &Var, body_handle: Option<f64>) -> Result<String, String> {
    Ok(match v {
        Var::Str(s) => serde_json::to_string(s).map_err(|e| e.to_string())?,
        Var::Num(n) => n.to_string(),
        Var::Json(j) => serde_json::to_string(j).map_err(|e| e.to_string())?,
        Var::Null => "null".into(),
        Var::Body => match body_handle {
            Some(h) => format!("new __El({h})"),
            None => "null".into(),
        },
    })
}

// ---------------------------------------------------------------------------
// 执行核心
// ---------------------------------------------------------------------------

fn eval_value(config: &str, vars: &[(&str, Var)], html: Option<&str>) -> Result<Out, String> {
    if is_java_config(config) {
        return Err("Java 脚本规则（<java>）暂不支持，请改用 @js:".into());
    }
    let code = extract_js(config).ok_or_else(|| "不是 @js:/<js> 脚本规则".to_string())?;
    let want_dom = vars.iter().any(|(_, v)| matches!(v, Var::Body));
    let _guard = ArenaGuard::install(html, want_dom);
    // install 在 want_dom 时已把 `<body>` 压入句柄表（下标 0）。
    let body_handle = if want_dom {
        ARENA.with(|a| {
            let a = a.borrow();
            (!a.els.is_empty()).then_some(0.0)
        })
    } else {
        None
    };

    let mut src = String::with_capacity(code.len() + 512);
    src.push_str(PRELUDE);
    for (name, v) in vars {
        let lit = var_literal(v, body_handle)?;
        src.push_str(&format!("var {name} = {lit};\n"));
    }
    // 用户脚本直接追加：`Context::eval` 返回完成值（最后一条表达式语句），
    // 与 Rhino `evaluateString` 语义一致。
    src.push_str(code);

    let mut ctx = Context::default();
    ctx.register_global_callable(
        JsString::from("__selectFirst"),
        2,
        NativeFunction::from_fn_ptr(native_select_first),
    )
    .map_err(|e| e.to_string())?;
    ctx.register_global_callable(
        JsString::from("__select"),
        2,
        NativeFunction::from_fn_ptr(native_select),
    )
    .map_err(|e| e.to_string())?;
    ctx.register_global_callable(
        JsString::from("__attr"),
        2,
        NativeFunction::from_fn_ptr(native_attr),
    )
    .map_err(|e| e.to_string())?;
    ctx.register_global_callable(
        JsString::from("__text"),
        1,
        NativeFunction::from_fn_ptr(native_text),
    )
    .map_err(|e| e.to_string())?;
    ctx.register_global_callable(
        JsString::from("__html"),
        1,
        NativeFunction::from_fn_ptr(native_html),
    )
    .map_err(|e| e.to_string())?;
    ctx.register_global_callable(
        JsString::from("__getFullURL"),
        2,
        NativeFunction::from_fn_ptr(native_get_full_url),
    )
    .map_err(|e| e.to_string())?;

    let value = ctx
        .eval(Source::from_bytes(&src))
        .map_err(|e| format!("脚本执行失败: {e}"))?;

    if value.is_null_or_undefined() {
        return Ok(Out::Str(String::new()));
    }
    // 数组 → 字符串列表；其余 → ToString。
    if value.is_object() {
        if let Ok(Some(json)) = value.to_json(&mut ctx) {
            if let serde_json::Value::Array(arr) = json {
                let mut out = Vec::with_capacity(arr.len());
                for item in arr {
                    out.push(match item {
                        serde_json::Value::String(s) => s,
                        other => other.to_string(),
                    });
                }
                return Ok(Out::List(out));
            }
        }
    }
    let s = value
        .to_string(&mut ctx)
        .map_err(|e| format!("脚本结果转换失败: {e}"))?
        .to_std_string_lossy();
    Ok(Out::Str(s))
}

// ---------------------------------------------------------------------------
// 测试
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    /// 内置练剑小说的 contentHandleRule 原文（base64 解码）。
    const LIANJIAN_HANDLE: &str = r#"@js:var qsbs = {
    _keyStr: "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/=",
    bb: function (input) {
        var output = "";
        var chr1, chr2, chr3;
        var enc1, enc2, enc3, enc4;
        var i = 0;
        input = input.replace(/[^A-Za-z0-9\+\/\=]/g, "");
        while (i < input.length) {
            enc1 = this._keyStr.indexOf(input.charAt(i++));
            enc2 = this._keyStr.indexOf(input.charAt(i++));
            enc3 = this._keyStr.indexOf(input.charAt(i++));
            enc4 = this._keyStr.indexOf(input.charAt(i++));
            chr1 = (enc1 << 2) | (enc2 >> 4);
            chr2 = ((enc2 & 15) << 4) | (enc3 >> 2);
            chr3 = ((enc3 & 3) << 6) | enc4;
            output = output + String.fromCharCode(chr1);
            if (enc3 != 64) {
                output = output + String.fromCharCode(chr2)
            }
            if (enc4 != 64) {
                output = output + String.fromCharCode(chr3)
            }
        }
        output = qsbs._utf8_decode(output);
        return output
    },
    _utf8_decode: function (utftext) {
        var string = "";
        var i = 0;
        var c = c1 = c2 = 0;
        while (i < utftext.length) {
            c = utftext.charCodeAt(i);
            if (c < 128) {
                string += String.fromCharCode(c);
                i++
            } else if ((c > 191) && (c < 224)) {
                c2 = utftext.charCodeAt(i + 1);
                string += String.fromCharCode(((c & 31) << 6) | (c2 & 63));
                i += 2
            } else {
                c2 = utftext.charCodeAt(i + 1);
                c3 = utftext.charCodeAt(i + 2);
                string += String.fromCharCode(((c & 15) << 12) | ((c2 & 63) << 6) | (c3 & 63));
                i += 3
            }
        }
        return string
    }
}
function handle() {
    const regex = /document\.writeln\((qsbs.bb\(.+?\))\)/g;
    let match;
    let results = "";
    while ((match = regex.exec(content)) !== null) {
        results += eval(match[1]);
    }
    return results
}
(handle())"#;

    #[test]
    fn extract_js_forms() {
        assert_eq!(extract_js("@js:1+1"), Some("1+1"));
        assert_eq!(extract_js("<js>foo()</js>"), Some("foo()"));
        assert_eq!(extract_js("<java>x</java>"), None);
        assert_eq!(extract_js("https://x"), None);
        assert!(is_java_config("<java>x</java>"));
        assert!(!is_java_config("@js:x"));
    }

    #[test]
    fn eval_string_vars() {
        let out = eval_str("@js: key + '-' + page", &[("key", Var::Str("斗罗".into())), ("page", Var::Num(1.0))], None)
            .unwrap();
        assert_eq!(out, "斗罗-1");
    }

    #[test]
    fn eval_undefined_is_empty() {
        assert_eq!(eval_str("@js: undefined", &[], None).unwrap(), "");
        assert_eq!(eval_str("@js: null", &[], None).unwrap(), "");
    }

    #[test]
    fn eval_java_rejected() {
        let err = eval_str("<java>x</java>", &[], None).unwrap_err();
        assert!(err.contains("Java"), "{err}");
    }

    #[test]
    fn eval_json_object_injection() {
        let info = serde_json::json!({"bookId": "42", "bookName": "书"});
        let out = eval_str(
            "@js: bookInfo.bookId + bookInfo.bookName",
            &[("bookInfo", Var::Json(info))],
            None,
        )
        .unwrap();
        assert_eq!(out, "42书");
    }

    #[test]
    fn dom_select_first_and_attr() {
        let html = r#"<html><body><div id="list"><a href="/c/1.html">第一章</a></div></body></html>"#;
        let out = eval_str(
            "@js: bodyElement.selectFirst('#list a').attr('href')",
            &[("bodyElement", Var::Body)],
            Some(html),
        )
        .unwrap();
        assert_eq!(out, "/c/1.html");
    }

    #[test]
    fn dom_missing_element_is_null() {
        let html = r#"<html><body><p>x</p></body></html>"#;
        let out = eval_str(
            "@js: bodyElement.selectFirst('#nope') === null ? 'ok' : 'bad'",
            &[("bodyElement", Var::Body)],
            Some(html),
        )
        .unwrap();
        assert_eq!(out, "ok");
    }

    #[test]
    fn dom_null_without_html() {
        let out = eval_str(
            "@js: bodyElement === null ? 'null' : 'obj'",
            &[("bodyElement", Var::Body)],
            None,
        )
        .unwrap();
        assert_eq!(out, "null");
    }

    #[test]
    fn url_util_get_full_url() {
        let out = eval_str(
            "@js: urlUtil.getFullURL('http://a/b/c.html', '../d.html')",
            &[],
            None,
        )
        .unwrap();
        assert_eq!(out, "http://a/d.html");
    }

    #[test]
    fn string_matches_polyfill_is_full_match() {
        // Java String.matches = 全匹配；`_2.html` 不应被 `1\.html$` 子串规则误判。
        let out = eval_str(
            r#"@js: 'abc_2.html'.matches('.*_\\d+\\.html$') + '|' + 'abc.html'.matches('.*_\\d+\\.html$')"#,
            &[],
            None,
        )
        .unwrap();
        assert_eq!(out, "true|false");
    }

    #[test]
    fn lianjian_content_handle_decodes_base64() {
        // "你好" UTF-8 → base64 = 5L2g5aW9
        let content = r#"document.writeln(qsbs.bb('5L2g5aW9'));"#;
        let out = eval_str(
            LIANJIAN_HANDLE,
            &[("content", Var::Str(content.into()))],
            None,
        )
        .unwrap();
        assert_eq!(out, "你好");
    }

    #[test]
    fn eval_str_list_returns_array() {
        let out = eval_str_list("@js: ['http://a/1', 'http://a/2']", &[], None).unwrap();
        assert_eq!(out, vec!["http://a/1".to_string(), "http://a/2".to_string()]);
    }

    #[test]
    fn eval_str_list_rejects_scalar() {
        assert!(eval_str_list("@js: 'x'", &[], None).is_err());
    }

    #[test]
    fn next_content_url_script_lianjian() {
        // 内置练剑小说 nextContentUrl：loadingPage==1 返回 chapterUrl；
        // 第 2 页时从上一页 DOM 找 .bottem2 .next 且 href 形如 _N.html。
        let script = r#"@js:
function execute() {
    let nextElement = prePageElement.selectFirst('.bottem2 .next');
    if (nextElement == null) { return ""; }
    if (loadingPage == 1) {
        return chapterUrl;
    }
    let nextUrl = nextElement.attr("href");
    if (!nextUrl || nextUrl == '') { return ""; }
    let pattern = /_\d+\.html$/;
    let isNextPage = pattern.test(nextUrl);
    return isNextPage ? nextUrl : "";
}
(execute())"#;
        let page1 = r#"<html><body><div class="bottem2"><a class="next" href="/book/1_2.html">下一页</a></div></body></html>"#;
        let out = eval_str(
            script,
            &[
                ("chapterUrl", Var::Str("http://x/book/1.html".into())),
                ("loadingPage", Var::Num(1.0)),
                ("preContentUrl", Var::Str(String::new())),
                ("prePageContent", Var::Str(String::new())),
                ("prePageElement", Var::Body),
            ],
            Some(page1),
        )
        .unwrap();
        assert_eq!(out, "http://x/book/1.html");
    }

    #[test]
    fn next_toc_url_script_from_built_in() {
        // 内置练剑小说 nextListMainUrl 的核心分支：page_num 下的 .y 链接。
        // 选择器含 `"#`，raw string 用 `##` 定界符避免提前终止。
        let script = r##"@js:function execute() {
    let pageNumElement = bodyElement.selectFirst("#list .page_num");
    if (pageNumElement == null) { return ""; }
    let nextBtnElement = pageNumElement.selectFirst(".y");
    if (nextBtnElement == null) { return ""; }
    let pageSelectOptionLastElement = bodyElement.selectFirst("#list select option:nth-last-child(1)");
    let lastPageUrl = pageSelectOptionLastElement.attr("value");
    if (preUrl == lastPageUrl) { return ""; }
    return nextBtnElement.attr("href");
}
(execute())"##;
        let page = r#"<html><body><div id="list">
            <div class="page_num"><a class="y" href="/list_2.html">下一页</a></div>
            <select><option value="/list_1.html">1</option><option value="/list_3.html">3</option></select>
        </div></body></html>"#;
        let out = eval_str(
            script,
            &[
                ("baseUrl", Var::Str("http://x".into())),
                ("pageIndex", Var::Num(2.0)),
                ("preUrl", Var::Str("http://x/list_1.html".into())),
                ("bodyElementStr", Var::Str(page.into())),
                ("bodyElement", Var::Body),
            ],
            Some(page),
        )
        .unwrap();
        assert_eq!(out, "/list_2.html");
    }
}
