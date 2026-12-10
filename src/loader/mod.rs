//! 基于 `host::fetch` 的 HTTP 层：执行请求配置、携带原版 UA、
//! 字符集解码（Jsoup 风格的 meta 嗅探 + 配置的回退 charset），
//! 以及沿用原版对瞬时流错误的 3 次重试（WASM 无 sleep，故省去间隔）。
//! 网络权限被拒时给出按协议区分的定向指引，并发 Warning 通知——HTTPS
//! 附「去授权」按钮（[`CMD_AUTHORIZE_HOST`]，命令上下文里探测请求触发
//! `net:ask` 弹窗），纯 HTTP 指向设置页的派生授权字段。
//!
//! 子模块：`http`（抓取与重试）、`charset`（响应体解码与编码嗅探）、
//! `localfile`（本地 TXT/EPUB）。

pub mod localfile;

// 抓取/解码分片放在 `parts/` 子目录下以作区分；`#[path]` 只改文件位置，
// 模块路径仍是 `loader::*`（外部经下方 `pub use` 汇出，路径不变）。
#[path = "parts/charset.rs"]
mod charset;
#[path = "parts/http.rs"]
mod http;

pub use http::{fetch_rule_text, fetch_text, CMD_AUTHORIZE_HOST};
