//! 自由函数：展示流水线（html→行文本）、本地文件读取、清单解析与通用小工具。
//!
//! 叶模块（不 `use super::*`，避免与 mod.rs 的 `pub use util::*` 成环）。

use super::Session;
use crate::engine;
use crate::loader::localfile::{self, LocalBook};
use crate::model::{BookInfo, BookshelfItem};
use openidea_plugin::host;

/// 展示流水线：抽出 data URI 图片行 → 块级/`<br>` 边界转为换行 → 去掉标签 →
/// 解码实体 → 把过长段落按 `max_chars` 切块（每块 = 阅读页的一行；块大小
/// 均衡至多差 1，原版 `splitStringByMaxChars` 为等长切留短尾块）。
pub fn html_to_lines(html: &str, max_chars: usize) -> Vec<String> {
    html_to_lines_ex(html, max_chars).0
}

/// 同 [`html_to_lines`]，另返回**段落起始行下标**（含 0）——阅读页据此把
/// 连续行归组为段落：段内以行内流式排版按容器宽度自然换行（宽侧栏不再
/// 右侧留白），段间保留间距。空数组表示旧版数据（回退按行块显示）。
pub fn html_to_lines_ex(html: &str, max_chars: usize) -> (Vec<String>, Vec<u32>) {
    // EPUB「显示图片」嵌入的 <img src="data:image/..."> 单独成行
    // （`⟦img⟧` 前缀），阅读页据此渲染 <img>；其余标签仍被剥离。
    let img = regex::Regex::new(r#"(?is)<img[^>]*src\s*=\s*["'](data:image/[^"']+)["'][^>]*>"#).expect("static");
    let html = img.replace_all(html, "\n⟦img⟧$1\n");
    let br = regex::Regex::new(r"(?i)<br\s*/?>").expect("static");
    let block = regex::Regex::new(r"(?i)</(p|div|h[1-6]|li|tr|blockquote|section|article)>").expect("static");
    let tags = regex::Regex::new(r"<[^>]+>").expect("static");
    let step1 = br.replace_all(&html, "\n");
    let step2 = block.replace_all(&step1, "\n");
    let step3 = tags.replace_all(&step2, "");
    let text = engine::unescape_html(&step3);

    let mut lines = Vec::new();
    let mut para_starts = Vec::new();
    for para in text.split('\n') {
        let para = para.trim();
        if para.is_empty() {
            continue;
        }
        // 每个非空段落（含独立图片行）的首个行下标记为段首。
        para_starts.push(lines.len() as u32);
        // 图片行整行保留，不按 singleLineChars 切块。
        if para.starts_with("⟦img⟧") {
            lines.push(para.to_owned());
            continue;
        }
        if para.encode_utf16().count() <= max_chars {
            lines.push(para.to_owned());
        } else {
            lines.extend(engine::split_lines(para, max_chars));
        }
    }
    (lines, para_starts)
}

/// 按扩展名解析本地文件字节（TXT 需要用配置的字符集解码）。
pub fn parse_local(bytes: &[u8], path: &str) -> Result<LocalBook, String> {
    let ext = path.rsplit(['.', '\\', '/']).next().unwrap_or("").to_ascii_lowercase();
    let cfg = Session::local_cfg();
    if ext == "epub" {
        localfile::load_epub(bytes, &cfg.content_rules, cfg.show_local_img)
    } else {
        let text = localfile::decode(bytes, &cfg.charset);
        localfile::load_txt(&text, &cfg.txt_chapter_regex, &cfg.content_rules)
    }
}

pub fn read_local_bytes(path: &str) -> Result<Vec<u8>, String> {
    match host::fs::read_bytes(path) {
        Ok(b) => Ok(b),
        Err(fs_err) => {
            // 项目内文件改由 project.read 权限覆盖。
            if let Ok(projects) = host::projects() {
                for p in &projects {
                    if let Ok(b) = p.read_bytes(path) {
                        return Ok(b);
                    }
                }
            }
            // OpenIDEA 的 fs 能力没有运行时授权弹窗（不像 net:ask）：
            // 目录必须预先在 plugin.toml 中声明，这里把目录名报出来。
            let dir = std::path::Path::new(path)
                .parent()
                .map(|d| d.display().to_string())
                .unwrap_or_else(|| path.to_owned());
            Err(format!(
                "读取文件失败: {fs_err}\n该目录未在插件清单中声明读取权限（OpenIDEA 的文件授权是静态的，无运行时弹窗）。\
                 修复：在 plugin.toml 的 [capabilities] optional 中加入 'fs.read:{dir}'，\
                 重新 openidea-plugin build && link 并批准该能力；或把文件放到用户目录(~)下 / 项目内。"
            ))
        }
    }
}

pub fn book_key_of(book: Option<&BookInfo>) -> String {
    match book {
        None => String::new(),
        Some(b) => {
            let id = if !b.book_id.is_empty() {
                b.book_id.clone()
            } else if !b.book_url.is_empty() {
                b.book_url.clone()
            } else {
                b.book_name.clone()
            };
            BookshelfItem::unique_key("Default", &b.site_id, &id)
        }
    }
}

pub fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub fn file_name(path: &str) -> String {
    path.rsplit(['/', '\\']).next().unwrap_or(path).to_owned()
}

/// 按字符边界截断到最多 `max` 个字符（宿主对状态栏文本有字节上限，
/// 需要留足余量）。
pub fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_owned();
    }
    let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

// ---------------------------------------------------------------------------
// 清单解析（工具栏快捷键提示与帮助通知文案的数据源）
// ---------------------------------------------------------------------------

/// 插件清单（编译期内嵌）：快捷键提示与帮助文案跟随 plugin.toml 的
/// keymaps 声明，改清单后重新 build 即生效。
pub const MANIFEST: &str = include_str!("../../../plugin.toml");

/// 解析清单 `[[contributes.keymaps]]` 声明的 `(command, key)` 对。
/// 只认 keymaps 块内的行——`[[contributes.menus]]` 等块也有 command 行，
/// 遇到任何 `[[...]]` 段头即重置状态。
pub fn keymap_hints(manifest: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut in_keymaps = false;
    let mut command: Option<String> = None;
    for line in manifest.lines() {
        let t = line.trim();
        if t.starts_with("[[") {
            in_keymaps = t == "[[contributes.keymaps]]";
            command = None;
            continue;
        }
        if !in_keymaps {
            continue;
        }
        if let Some(v) = toml_string(t, "command") {
            command = Some(v);
        } else if let Some(k) = toml_string(t, "key") {
            if let Some(c) = command.take() {
                out.push((c, k));
            }
        }
    }
    out
}

/// 取 `field = "value"` 行的双引号字符串值。
fn toml_string(line: &str, field: &str) -> Option<String> {
    let rest = line.strip_prefix(field)?.trim_start();
    let rest = rest.strip_prefix('=')?.trim_start();
    let rest = rest.strip_prefix('"')?;
    Some(rest.split('"').next()?.to_owned())
}
