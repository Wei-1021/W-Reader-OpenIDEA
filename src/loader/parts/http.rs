//! 抓取执行：请求配置 → `host::fetch` → 状态/瞬时错误重试 → 解码。

use super::charset::decode_body;
use crate::engine;
use crate::engine::httpcfg::{self, RequestConfig};
use openidea_plugin::host;
use openidea_plugin::{HttpRequest, HttpResponse};

/// 瞬时失败（EOF / 流截断 / 连接重置）时的重试次数，对齐
/// `HttpUtil.requestHtml` 的重试循环，但去掉 sleep（WASM 没有 sleep）。
const MAX_ATTEMPTS: u32 = 3;

/// 执行 `cfg`，把响应体解码成文本返回。
pub fn fetch_text(cfg: &RequestConfig) -> Result<String, String> {
    let response = fetch_once(cfg)?;
    if response.status >= 400 {
        return Err(format!("HTTP {}", response.status));
    }
    Ok(decode_body(&response, cfg))
}

/// 执行书源规则的 URL/请求配置（模板已渲染完毕）。
pub fn fetch_rule_text(config_str: &str, vars: &[(&str, &str)]) -> Result<String, String> {
    let cfg = engine::request_for(config_str, vars);
    fetch_text(&cfg)
}

fn fetch_once(cfg: &RequestConfig) -> Result<HttpResponse, String> {
    let url = httpcfg::with_query(&cfg.url, &cfg.query);
    let is_post = cfg.method.eq_ignore_ascii_case("POST");
    if !is_post && !cfg.method.eq_ignore_ascii_case("GET") {
        return Err(format!("不支持的请求方法: {}", cfg.method));
    }
    let mut req = if is_post {
        HttpRequest::post(&url, httpcfg::form_body(&cfg.body)).header(
            "Content-Type",
            "application/x-www-form-urlencoded; charset=UTF-8",
        )
    } else {
        HttpRequest::get(&url)
    };
    req = req
        .header("User-Agent", engine::USER_AGENT)
        .header("Accept-Encoding", "identity");
    for (k, v) in &cfg.header {
        req = req.header(k, v);
    }
    req.timeout_ms = Some(15_000);

    let mut last_err = String::new();
    for attempt in 0..MAX_ATTEMPTS {
        if attempt > 0 {
            // 没有 sleep 可用；在调用预算内只能依赖宿主自身的节奏，然后直接进入下一次尝试。
        }
        match host::fetch(&req) {
            Ok(resp) => {
                // 原版在读流时遇到 EOF/ZLIB/reset 会重试；宿主一次性返回完整 body，
                // 因此只有「状态码 OK 但 body 为空」才疑似读取被截断。
                if resp.status < 500 || resp.body.is_empty() {
                    return Ok(resp);
                }
                last_err = format!("HTTP {}", resp.status);
            }
            Err(e) => {
                let msg = e.to_string();
                if msg.contains("denied") || msg.contains("permission") {
                    return Err(format!(
                        "网络权限被拒绝（{msg}）。请在 设置 › 插件 › W-Reader 中授予相应网络能力后重试。"
                    ));
                }
                if msg.contains("cancel") {
                    return Err("请求已取消".into());
                }
                last_err = msg;
            }
        }
    }
    Err(format!("请求失败（已重试 {MAX_ATTEMPTS} 次）: {last_err}"))
}
