//! 响应体解码：BOM → Content-Type 头 → HTML meta 嗅探 → UTF-8 → GBK 兜底。

use crate::engine::httpcfg::RequestConfig;
use openidea_plugin::HttpResponse;

/// 解码响应体：声明的 charset → HTML meta 嗅探 → UTF-8 → GBK 兜底
/// （GBK 即原版默认的 `charset` 设置）。
pub(super) fn decode_body(resp: &HttpResponse, cfg: &RequestConfig) -> String {
    // BOM 优先。
    let body = &resp.body;
    if body.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(&body[3..]).into_owned();
    }
    if let Some(charset) = header_charset(resp) {
        return crate::loader::localfile::decode(body, &charset);
    }
    let looks_html = cfg.header.iter().any(|(k, _)| k.eq_ignore_ascii_case("accept"))
        || body.iter().take(1024).any(|b| *b == b'<');
    if looks_html {
        if let Some(charset) = sniff_meta_charset(body) {
            return crate::loader::localfile::decode(body, &charset);
        }
    }
    // 是合法 UTF-8 就直接用，否则回退到配置的/默认的 GBK。
    match std::str::from_utf8(body) {
        Ok(s) => s.to_owned(),
        Err(_) => crate::loader::localfile::decode(body, "GBK"),
    }
}

fn header_charset(resp: &HttpResponse) -> Option<String> {
    for (k, v) in &resp.headers {
        if k.eq_ignore_ascii_case("content-type") {
            for part in v.split(';') {
                let part = part.trim();
                if let Some(cs) = part.strip_prefix("charset=") {
                    return Some(cs.trim().trim_matches('"').to_owned());
                }
            }
        }
    }
    None
}

/// 在前 4 KiB 内查找 `<meta charset="...">` /
/// `<meta http-equiv content-type ... charset=...>`，仿 Jsoup 的编码探测。
fn sniff_meta_charset(body: &[u8]) -> Option<String> {
    let head: String = body
        .iter()
        .take(4096)
        .map(|b| *b as u8 as char) // 仅按字节做近似 ASCII 扫描，多字节序列字节原样保留
        .collect();
    let lower = head.to_ascii_lowercase();
    let i = lower.find("<meta")?;
    let tag_end = lower[i..].find('>').map(|e| i + e).unwrap_or(lower.len());
    let tag = &head[i..tag_end];
    let tag_lower = lower[i..tag_end].to_owned();
    let p = tag_lower.find("charset=")?;
    let rest = &tag[p + 8..];
    let rest = rest.trim_start_matches(['"', '\'']);
    let end = rest
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
        .unwrap_or(rest.len());
    let cs = rest[..end].trim();
    if cs.is_empty() {
        None
    } else {
        Some(cs.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meta_charset_sniffed() {
        let html = "<html><head><meta charset=\"GBK\"><title>x</title></head></html>";
        assert_eq!(sniff_meta_charset(html.as_bytes()).as_deref(), Some("GBK"));
        let html2 = "<meta http-equiv=\"Content-Type\" content=\"text/html; charset=gb2312\">";
        assert_eq!(sniff_meta_charset(html2.as_bytes()).as_deref(), Some("gb2312"));
        assert_eq!(sniff_meta_charset("<p>plain</p>".as_bytes()), None);
    }

    #[test]
    fn invalid_utf8_falls_back_to_gbk() {
        let (bytes, _, _) = encoding_rs::GBK.encode("第一章");
        let resp = HttpResponse { status: 200, headers: vec![], body: bytes.to_vec() };
        let cfg = RequestConfig::default();
        assert_eq!(decode_body(&resp, &cfg), "第一章");
    }

    #[test]
    fn declared_charset_header_wins() {
        let (bytes, _, _) = encoding_rs::GBK.encode("测试");
        let resp = HttpResponse {
            status: 200,
            headers: vec![("Content-Type".into(), "text/html; charset=GBK".into())],
            body: bytes.to_vec(),
        };
        assert_eq!(decode_body(&resp, &RequestConfig::default()), "测试");
    }

    #[test]
    fn utf8_body_passes_through() {
        let resp = HttpResponse { status: 200, headers: vec![], body: "中文内容".as_bytes().to_vec() };
        assert_eq!(decode_body(&resp, &RequestConfig::default()), "中文内容");
    }
}
