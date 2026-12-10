//! 抓取执行：请求配置 → `host::fetch` → 状态/瞬时错误重试 → 解码。
//! 网络权限被拒时给出按协议区分的定向指引，并发通知（HTTPS 附「去授权」
//! 按钮，指向 [`CMD_AUTHORIZE_HOST`] 命令触发的 `net:ask` 授权弹窗）。

use super::charset::decode_body;
use crate::engine;
use crate::engine::httpcfg::{self, RequestConfig};
use openidea_plugin::host;
use openidea_plugin::{Error, HttpRequest, HttpResponse, NotificationAction, NotificationLevel};

/// 瞬时失败（EOF / 流截断 / 连接重置）时的重试次数，对齐
/// `HttpUtil.requestHtml` 的重试循环，但去掉 sleep（WASM 没有 sleep）。
const MAX_ATTEMPTS: u32 = 3;

/// 权限被拒通知里「去授权」按钮指向的命令 id（`plugin.toml` 的
/// `[[contributes.commands]]` 同步声明，`app/parts/commands.rs` 分发）。
/// 拒绝通知在 loader 层构造，常量就近放在这里；app 层经
/// `crate::loader::CMD_AUTHORIZE_HOST` 复用。
pub const CMD_AUTHORIZE_HOST: &str = "authorize-net-host";

/// 解析被拒能力串：`net:<host>`（HTTPS）/ `net.http:<host>`（纯 HTTP），
/// 返回 `(是否https, 主机)`；非网络能力（如 `secrets`）返回 `None`。
/// 被拒能力由宿主按**实际连接目标**计算——重定向跳到未授权主机时，
/// denied 命名的是重定向目标，据此指引才正确。
fn parse_denied_net(cap: &str) -> Option<(bool, &str)> {
    if let Some(hostname) = cap.strip_prefix("net.http:") {
        Some((false, hostname))
    } else if let Some(hostname) = cap.strip_prefix("net:") {
        Some((true, hostname))
    } else {
        None
    }
}

/// 从 URL 提取主机名（去掉协议、路径/查询/片段、userinfo 与端口），
/// 供被拒指引判断「重定向目标」用。
fn url_hostname(url: &str) -> Option<&str> {
    let rest = url.split_once("://")?.1;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let authority = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = match authority.split_once(':') {
        Some((h, port)) if !port.is_empty() && port.chars().all(|c| c.is_ascii_digit()) => h,
        _ => authority,
    };
    if host.is_empty() {
        None
    } else {
        Some(host)
    }
}

/// 权限被拒的定向指引文本。HTTPS 站点给两条路径：① 通知里的「去授权」
/// 按钮——命令在用户主动上下文执行，探测请求可触发 `net:ask` 授权弹窗
/// （webview 消息上下文被平台视为无人值守，不弹窗；「一直允许」台账
/// 不限量）；② 设置子页「网络授权」HTTPS 授权位填主机（`net:setting:`
/// 派生授权，任意上下文生效）。纯 HTTP 站点永远不走 `net:ask`（平台
/// 语义）：单个主机只能走 HTTP 授权位，多主机/跨域重定向链只能由
/// 清单静态声明。
///
/// `requested` 是本次请求的 URL 主机：与被拒主机不同即为**跨域重定向**。
/// 纯 HTTP 下要讲清「设置字段一次一个主机、改值即失效旧授权」的跷跷板
/// 限制（重定向源↔目标来回改是填不完的），HTTPS 下提示链上其它主机
/// 可能逐一弹窗。
fn denied_text(https: bool, hostname: &str, requested: Option<&str>) -> String {
    let requested_host = requested.unwrap_or("");
    let redirect = !requested_host.is_empty() && !requested_host.eq_ignore_ascii_case(hostname);
    if https {
        let mut text = format!(
            "网络权限被拒绝：书籍网站 {hostname}（HTTPS）未获授权。\n\
             点击通知中的「去授权」按钮，在弹出的授权对话框中选择「一直允许」（该主机\n\
             被永久记住、数量不限）；或在 设置 › 插件 › W-Reader ›「网络授权」任一\n\
             HTTPS 授权位填入 {hostname} 并应用。"
        );
        if redirect {
            text.push_str(&format!(
                "\n注意：{hostname} 是本次请求（原请求 {requested_host}）的重定向目标；\
                 重定向链上的其它主机在重试时可能逐一弹出授权框——分别选「一直允许」即可。"
            ));
        }
        text
    } else if redirect {
        format!(
            "网络权限被拒绝：{hostname} 是本次请求（原请求 {requested_host}）的重定向目标。\n\
             平台对纯 HTTP 没有运行时授权路径：HTTP 授权位一次只能授权一个主机\n\
             （改填其它主机后旧授权即失效）——跨域重定向无法靠来回改设置完成\n\
             授权链，只能由开发者在插件清单静态声明（需重新构建）。"
        )
    } else {
        format!(
            "网络权限被拒绝：书籍网站 {hostname} 是纯 HTTP 主机，平台对明文 HTTP 没有\n\
             运行时授权路径（net:ask 不覆盖 HTTP）。单个主机可在 设置 › 插件 › W-Reader ›\
             「网络授权」任一 HTTP 授权位填入并应用批准（每槽一个主机）；多个 HTTP\n\
             主机或跨域重定向链只能由开发者在插件清单静态声明（需重新构建）。"
        )
    }
}

/// 发出被拒通知（Warning 级）：HTTPS 附「去授权」按钮，纯 HTTP 只给
/// 文字指引（没有可点的授权流程）。
fn notify_denied(https: bool, hostname: &str) {
    let title = "W-Reader";
    if https {
        // 按钮命令未声明时宿主会拒绝整个通知调用；此处忽略失败，
        // Err 文本里的指引仍然可达。
        let _ = host::notify_with_actions(
            NotificationLevel::Warning,
            title,
            &format!(
                "书籍网站 {hostname} 未获授权。点击「去授权」将触发授权对话框，请选择「一直允许」\n\
                 （该主机被永久记住）；也可在「网络授权」子页任一 HTTPS 授权位填入并应用。"
            ),
            &[NotificationAction::new("去授权", CMD_AUTHORIZE_HOST).argument(hostname)],
        );
    } else {
        host::notify(
            NotificationLevel::Warning,
            title,
            &format!(
                "书籍网站 {hostname} 是纯 HTTP 主机：平台对明文 HTTP 没有运行时授权路径。\n\
                 单个主机可在「网络授权」子页任一 HTTP 授权位填入并应用；多个 HTTP 主机或\n\
                 跨域重定向链只能由开发者在清单静态声明。"
            ),
        );
    }
}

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
                // 缺能力不是瞬时错误：立即返回不重试，并给定向指引 + 授权入口。
                if let Error::Denied(cap) = &e {
                    let (https, hostname) = match parse_denied_net(cap) {
                        Some(x) => x,
                        None => {
                            return Err(format!(
                                "网络权限被拒绝（{cap}）。请在 设置 › 插件 › W-Reader 中查看权限。"
                            ));
                        }
                    };
                    notify_denied(https, hostname);
                    return Err(denied_text(https, hostname, url_hostname(&url)));
                }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_denied_net_splits_scheme_and_host() {
        assert_eq!(parse_denied_net("net:www.book.example"), Some((true, "www.book.example")));
        assert_eq!(parse_denied_net("net.http:www.book.example"), Some((false, "www.book.example")));
        // 非网络能力（听书密钥等）不走书籍网站指引。
        assert_eq!(parse_denied_net("secrets"), None);
        assert_eq!(parse_denied_net("storage"), None);
    }

    #[test]
    fn denied_text_gives_actionable_paths() {
        let https = denied_text(true, "www.x.com", None);
        assert!(https.contains("www.x.com") && https.contains("去授权") && https.contains("网络授权"), "{https}");
        let http = denied_text(false, "www.y.com", None);
        assert!(http.contains("www.y.com") && http.contains("HTTP 授权位") && http.contains("网络授权"), "{http}");
        // 纯 HTTP 没有运行时授权弹窗，不应引导用户去点按钮。
        assert!(!http.contains("去授权"), "{http}");
    }

    #[test]
    fn url_hostname_extracts_authority() {
        assert_eq!(url_hostname("http://www.x.com/a?b=1#c"), Some("www.x.com"));
        assert_eq!(url_hostname("https://y.com:8080/p"), Some("y.com"));
        assert_eq!(url_hostname("http://u:p@z.com/"), Some("z.com"));
        assert_eq!(url_hostname("notaurl"), None);
        assert_eq!(url_hostname("https://"), None);
    }

    #[test]
    fn denied_text_flags_redirect_targets() {
        // 纯 HTTP 跨域重定向（书香→ibiqugu 镜像）：讲清「一次一个主机、
        // 改值即失效旧授权」的跷跷板限制，避免用户来回改设置。
        let t = denied_text(false, "www.ibiqugu.net", Some("www.xbiqugu.net"));
        assert!(t.contains("重定向目标") && t.contains("www.ibiqugu.net") && t.contains("www.xbiqugu.net"), "{t}");
        // 同主机（非重定向）：不应把用户引向「重定向目标」文案。
        let t2 = denied_text(false, "www.x.com", Some("www.x.com"));
        assert!(!t2.contains("重定向目标"), "{t2}");
        // HTTPS 跨域重定向：提示链上其它主机可能逐一弹窗。
        let t3 = denied_text(true, "cdn.example.com", Some("www.example.com"));
        assert!(t3.contains("重定向目标") && t3.contains("去授权"), "{t3}");
        // 无请求 URL：按普通文案处理。
        let t4 = denied_text(true, "www.x.com", None);
        assert!(!t4.contains("重定向"), "{t4}");
    }
}
