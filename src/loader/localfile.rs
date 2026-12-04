//! 本地 TXT / EPUB 加载 —— 移植自 `ChapterNavigator.loadLocalFile`
//! （`loadFileTypeTxt` / `loadFileTypeEpub` / `EpubReaderComplete`）。
//!
//! `pick_file` 给我们的是绝对路径；字节通过宿主的 `fs` 接口读取
//! （能力 `fs.read:~` 覆盖主目录下的文件）。之后全是纯内存解析。

use crate::engine;
use crate::model::{BookInfo, TocEntry};
use encoding_rs::Encoding;

/// `ConstUtil.TEXT_FILE_DIR_REGEX` —— TXT 默认的章节标题匹配正则。
pub const DEFAULT_TXT_CHAPTER_REGEX: &str =
    r"(?m)^[ \t\u{3000}]*(?:第[^\r\n]{1,9}[章节卷集部篇回][ \t\u{3000}]*[^\r\n]*|[0-9０-９]+[.．][ \t\u{3000}]*\S[^\r\n]*)[ \t\u{3000}]*$";

/// 已加载的本地书：目录 + 各章内容。
#[derive(Debug, Default, Clone)]
pub struct LocalBook {
    pub book: BookInfo,
    pub toc: Vec<TocEntry>,
    /// 章节正文（类 HTML 文本：TXT 按行以 `<br>` 连接，EPUB 为 body 的 HTML）
    /// —— 与网络路径进入 `html_to_text` 之前的形态一致。
    pub contents: Vec<String>,
}

/// 用配置的 charset 解码 `bytes`；标签不认识时依次回退 UTF-8、GBK（原版默认）。
/// `decode` 会先嗅探 BOM，因此 UTF-8/UTF-16 的 BOM 优先于传入的标签。
pub fn decode(bytes: &[u8], charset: &str) -> String {
    let label = charset.trim();
    let encoding = Encoding::for_label(label.as_bytes()).unwrap_or_else(|| {
        // Java 的 charset 名，encoding_rs 按标签认不出来时的别名映射。
        match label.to_ascii_uppercase().as_str() {
            "GBK" | "GB2312" | "CP936" => encoding_rs::GBK,
            "GB18030" => encoding_rs::GB18030,
            "BIG5" | "BIG5-HKSCS" => encoding_rs::BIG5,
            "UTF-16" | "UTF16" => encoding_rs::UTF_16LE,
            "UTF-16LE" => encoding_rs::UTF_16LE,
            "UTF-16BE" => encoding_rs::UTF_16BE,
            _ => encoding_rs::UTF_8,
        }
    });
    let (text, _, _) = encoding.decode(bytes);
    text.into_owned()
}

/// `loadFileTypeTxt`：逐行处理、按行应用内容规则，章节标题正则切分全书；
/// 每行末尾补 `<br>`。
pub fn load_txt(text: &str, chapter_regex: &str, content_rules: &str) -> Result<LocalBook, String> {
    let regex_src = if chapter_regex.trim().is_empty() { DEFAULT_TXT_CHAPTER_REGEX } else { chapter_regex };
    let re = regex::Regex::new(regex_src).map_err(|e| format!("章节正则无效: {e}"))?;

    let mut chapter_titles: Vec<String> = Vec::new();
    let mut chapter_contents: Vec<String> = Vec::new();
    let mut builder = String::new();
    let mut matched = 0usize;

    for line in text.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        let line = if content_rules.trim().is_empty() {
            line.to_owned()
        } else {
            engine::apply_content_rules(line, content_rules)
        };
        if re.is_match(&line) {
            matched += 1;
            if !chapter_titles.is_empty() {
                chapter_contents.push(std::mem::take(&mut builder));
            }
            chapter_titles.push(line.clone());
        }
        builder.push_str(&line);
        builder.push_str("<br>");
    }
    if matched == 0 {
        // 原版此处会重置成一个空白章节，没匹配到标题时会丢掉整本书——这里改为保留内容。
        chapter_titles.push(String::new());
    }
    chapter_contents.push(builder);

    Ok(LocalBook {
        book: BookInfo::default(),
        toc: chapter_titles.into_iter().map(|title| TocEntry { title, url: String::new() }).collect(),
        contents: chapter_contents,
    })
}

/// `loadFileTypeEpub`：spine 顺序 + NCX/nav 标题 + 抽取 body。
/// `show_img` 对应原版 `settings.showLocalImg`：把包内图片改写为 data URI
/// （沙箱 iframe 无法读 `file://`，只能内嵌；单图上限 512 KiB）。
pub fn load_epub(bytes: &[u8], content_rules: &str, show_img: bool) -> Result<LocalBook, String> {
    let cursor = std::io::Cursor::new(bytes);
    let mut zip = zip::ZipArchive::new(cursor).map_err(|e| format!("EPUB 打开失败: {e}"))?;

    // 1. container.xml → OPF 路径
    let container = read_zip_string(&mut zip, "META-INF/container.xml")?;
    let opf_path = extract_attr(&container, "full-path").ok_or("container.xml 缺少 rootfile")?;

    // 2. OPF：manifest + spine + 元数据
    let opf = read_zip_string(&mut zip, &opf_path)?;
    let opf_dir = parent_dir(&opf_path);
    let title = extract_tag_text(&opf, "title").unwrap_or_default();
    let author = extract_tag_text(&opf, "creator").unwrap_or_default();
    let desc = extract_tag_text(&opf, "description").unwrap_or_default();

    let manifest = parse_manifest(&opf); // id → href
    let spine_ids = parse_spine(&opf); // [idref]
    if spine_ids.is_empty() {
        return Err("EPUB spine 为空".into());
    }

    // 3. 目录：href → 标题（先 NCX，再 EPUB3 nav）
    let toc_titles = load_toc_titles(&mut zip, &opf, &manifest, &opf_dir);

    let mut book = BookInfo {
        book_name: if title.is_empty() { "EPUB".into() } else { title },
        book_author: author,
        book_desc: desc,
        ..Default::default()
    };
    book.book_id = format!("epub:{}", book.book_name);

    let mut toc = Vec::new();
    let mut contents = Vec::new();
    for idref in &spine_ids {
        let Some(href) = manifest.get(idref.as_str()) else { continue };
        let path = join_path(&opf_dir, href);
        let raw = match read_zip_string(&mut zip, &path) {
            Ok(s) => s,
            Err(_) => continue,
        };
        let body = extract_body(&raw);
        let body = if content_rules.trim().is_empty() {
            body
        } else {
            engine::apply_content_rules(&body, content_rules)
        };
        // 显示图片在内容规则之后嵌入，避免规则正则碰到 base64 载荷。
        let body = if show_img { embed_images(&mut zip, &body, &path) } else { body };
        let stem = file_stem(href);
        let chapter_title = toc_titles
            .get(href as &str)
            .cloned()
            .or_else(|| toc_titles.get(&path).cloned())
            .unwrap_or_else(|| stem.clone());
        toc.push(TocEntry { title: chapter_title, url: path.clone() });
        contents.push(body);
    }
    if toc.is_empty() {
        return Err("EPUB 未解析出任何章节".into());
    }
    book.book_name = book.book_name.trim().to_owned();
    Ok(LocalBook { book, toc, contents })
}

// ---------------------------------------------------------------------------
// ZIP + XML 辅助函数
// ---------------------------------------------------------------------------

fn read_zip_string<R: std::io::Read + std::io::Seek>(zip: &mut zip::ZipArchive<R>, name: &str) -> Result<String, String> {
    let buf = read_zip_bytes(zip, name)?;
    Ok(decode(&buf, "UTF-8"))
}

/// 读包内文件的原始字节；名字大小写不敏感兜底（同 `read_zip_string`）。
fn read_zip_bytes<R: std::io::Read + std::io::Seek>(
    zip: &mut zip::ZipArchive<R>,
    name: &str,
) -> Result<Vec<u8>, String> {
    // EPUB 内路径用 `/` 存储，但有些生成工具大小写不一致——先精确匹配，
    // 再不区分大小写兜底（打开文件前先解析出真实名字）。
    let resolved = if zip.index_for_name(name).is_some() {
        name.to_owned()
    } else {
        let lower = name.to_lowercase();
        zip.file_names()
            .find(|n| n.to_lowercase() == lower)
            .map(str::to_owned)
            .ok_or_else(|| format!("EPUB 内缺少文件: {name}"))?
    };
    let mut file = zip.by_name(&resolved).map_err(|_| format!("EPUB 内缺少文件: {name}"))?;
    let mut buf = Vec::new();
    std::io::Read::read_to_end(&mut file, &mut buf).map_err(|e| e.to_string())?;
    Ok(buf)
}

/// 单张内嵌图片的上限（超过则不嵌入，避免状态推送过大）。
const MAX_IMAGE_BYTES: usize = 512 * 1024;

/// 把章节 HTML 里指向包内文件的 `<img src>` 改写为 `data:` URI；
/// 远程/已有 data URI 原样保留，缺失或超限的图片直接移除。
fn embed_images<R: std::io::Read + std::io::Seek>(
    zip: &mut zip::ZipArchive<R>,
    body: &str,
    chapter_path: &str,
) -> String {
    let re = regex::Regex::new(r#"(?is)<img\b([^>]*?)src\s*=\s*["']([^"']+)["']([^>]*?)>"#).expect("static");
    let dir = parent_dir(chapter_path);
    re.replace_all(body, |caps: &regex::Captures<'_>| {
        let src = &caps[2];
        // 远程与 data: 不处理：远程在沙箱 iframe 不可达，最终由 html_to_lines 丢弃。
        if src.starts_with("data:") || src.starts_with("http:") || src.starts_with("https:") {
            return caps[0].to_owned();
        }
        // 去掉查询串/锚点再按相对路径解析。
        let clean = src.split(['?', '#']).next().unwrap_or(src);
        let path = join_path(&dir, clean);
        let bytes = match read_zip_bytes(zip, &path) {
            Ok(b) if b.len() <= MAX_IMAGE_BYTES => b,
            _ => return String::new(),
        };
        let Some(mime) = image_mime(&path) else { return String::new() };
        format!(
            "<img{}src=\"data:{mime};base64,{}\"{}>",
            &caps[1],
            base64_encode(&bytes),
            &caps[3]
        )
    })
    .into_owned()
}

/// 按扩展名给出图片 MIME；不认识的格式返回 `None`（不嵌入）。
fn image_mime(path: &str) -> Option<&'static str> {
    let ext = path.rsplit('.').next()?.to_ascii_lowercase();
    Some(match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "svg" => "image/svg+xml",
        _ => return None,
    })
}

/// 最小 base64 编码（标准字母表 + `=` 填充），避免引入新依赖。
fn base64_encode(data: &[u8]) -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        out.push(T[(n >> 18 & 63) as usize] as char);
        out.push(T[(n >> 12 & 63) as usize] as char);
        out.push(if chunk.len() > 1 { T[(n >> 6 & 63) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { T[(n & 63) as usize] as char } else { '=' });
    }
    out
}

fn extract_attr(xml: &str, attr: &str) -> Option<String> {
    let mut reader = quick_xml::Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    use quick_xml::events::Event;
    // quick-xml 在结尾返回 Ok(Event::Eof)——必须显式 break。
    while let Ok(ev) = reader.read_event() {
        match ev {
            Event::Eof => break,
            Event::Empty(e) | Event::Start(e) => {
                for a in e.attributes().flatten() {
                    if a.key.as_ref() == attr.as_bytes() {
                        return Some(String::from_utf8_lossy(&a.value).into_owned());
                    }
                }
            }
            _ => {}
        }
    }
    None
}

fn extract_tag_text(xml: &str, tag: &str) -> Option<String> {
    let mut reader = quick_xml::Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    use quick_xml::events::Event;
    // 按 local name 匹配：OPF 元数据带前缀（`dc:title`）。
    let matches = |name: &[u8]| {
        let local = name.rsplit(|&b| b == b':').next().unwrap_or(name);
        local == tag.as_bytes()
    };
    let mut depth = 0u32;
    let mut out = String::new();
    while let Ok(ev) = reader.read_event() {
        match ev {
            Event::Eof => break,
            Event::Start(e) if matches(e.name().as_ref()) => depth += 1,
            Event::End(e) if matches(e.name().as_ref()) => {
                if depth > 0 {
                    depth -= 1;
                    if depth == 0 && !out.trim().is_empty() {
                        return Some(out.trim().to_owned());
                    }
                    if depth == 0 {
                        out.clear();
                    }
                }
            }
            Event::Text(t) if depth > 0 => out.push_str(&t.unescape().unwrap_or_default()),
            _ => {}
        }
    }
    None
}

/// OPF manifest 中的 `<item id="x" href="y"/>`。
fn parse_manifest(opf: &str) -> std::collections::HashMap<String, String> {
    let mut map = std::collections::HashMap::new();
    let mut reader = quick_xml::Reader::from_str(opf);
    use quick_xml::events::Event;
    while let Ok(ev) = reader.read_event() {
        match ev {
            Event::Eof => break,
            Event::Empty(e) | Event::Start(e) => {
                if e.name().as_ref() != b"item" {
                    continue;
                }
                let mut id = None;
                let mut href = None;
                for a in e.attributes().flatten() {
                    match a.key.as_ref() {
                        b"id" => id = Some(String::from_utf8_lossy(&a.value).into_owned()),
                        b"href" => href = Some(String::from_utf8_lossy(&a.value).into_owned()),
                        _ => {}
                    }
                }
                if let (Some(id), Some(href)) = (id, href) {
                    map.insert(id, href);
                }
            }
            _ => {}
        }
    }
    map
}

/// spine 的阅读顺序：`<itemref idref="x"/>`。
fn parse_spine(opf: &str) -> Vec<String> {
    let mut ids = Vec::new();
    let mut reader = quick_xml::Reader::from_str(opf);
    use quick_xml::events::Event;
    while let Ok(ev) = reader.read_event() {
        match ev {
            Event::Eof => break,
            Event::Empty(e) | Event::Start(e) => {
                if e.name().as_ref() != b"itemref" {
                    continue;
                }
                for a in e.attributes().flatten() {
                    if a.key.as_ref() == b"idref" {
                        ids.push(String::from_utf8_lossy(&a.value).into_owned());
                    }
                }
            }
            _ => {}
        }
    }
    ids
}

/// 从 NCX（`toc.ncx`）或 EPUB3 `nav` 文档取 href → 标题。
fn load_toc_titles<R: std::io::Read + std::io::Seek>(
    zip: &mut zip::ZipArchive<R>,
    opf: &str,
    manifest: &std::collections::HashMap<String, String>,
    opf_dir: &str,
) -> std::collections::HashMap<String, String> {
    let mut titles = std::collections::HashMap::new();

    // NCX：spine 的 toc 属性，或 manifest 里任何 media-type 为 ncx 的条目。
    let ncx_href = opf
        .split("toc=\"")
        .nth(1)
        .and_then(|s| s.split('"').next())
        .and_then(|toc_id| manifest.get(toc_id).cloned())
        .or_else(|| {
            manifest
                .values()
                .find(|h| h.ends_with(".ncx") || h.ends_with(".NCX"))
                .cloned()
        });
    if let Some(href) = ncx_href {
        let path = join_path(opf_dir, &href);
        if let Ok(ncx) = read_zip_string(zip, &path) {
            let ncx_dir = parent_dir(&path);
            parse_ncx(&ncx, &ncx_dir, &mut titles);
        }
    }

    // EPUB3 nav：manifest 里 href 以 .xhtml/.html 结尾且带 properties="nav" 的条目
    // ——为兜底起见，把所有 html 条目都试一遍。
    for href in manifest.values() {
        if !href.ends_with(".xhtml") && !href.ends_with(".html") {
            continue;
        }
        let path = join_path(opf_dir, href);
        if let Ok(nav) = read_zip_string(zip, &path) {
            if nav.contains("epub:type=\"toc\"") || nav.contains("properties=\"nav\"") || href.contains("nav") {
                parse_nav(&nav, &parent_dir(&path), &mut titles);
            }
        }
    }
    titles
}

/// NCX 的 `<navPoint>` 块：`<text>title</text>` + `<content src="..."/>`。
fn parse_ncx(ncx: &str, base_dir: &str, out: &mut std::collections::HashMap<String, String>) {
    let mut reader = quick_xml::Reader::from_str(ncx);
    use quick_xml::events::Event;
    let mut title: Option<String> = None;
    let mut src: Option<String> = None;
    let mut in_text = false;
    while let Ok(ev) = reader.read_event() {
        match ev {
            Event::Eof => break,
            // `<content src="..."/>` 是 Empty 事件，`<content ...>` 是 Start 事件。
            Event::Start(e) | Event::Empty(e) => match e.name().as_ref() {
                b"text" => in_text = true,
                b"content" => {
                    for a in e.attributes().flatten() {
                        if a.key.as_ref() == b"src" {
                            src = Some(String::from_utf8_lossy(&a.value).into_owned());
                        }
                    }
                }
                _ => {}
            },
            Event::End(e) => match e.name().as_ref() {
                b"text" => in_text = false,
                b"navPoint" => {
                    if let (Some(t), Some(s)) = (title.take(), src.take()) {
                        out.insert(s, t);
                    }
                }
                _ => {}
            },
            Event::Text(t) if in_text => {
                let text = t.unescape().unwrap_or_default();
                if title.is_none() {
                    title = Some(text.into_owned());
                }
            }
            _ => {}
        }
    }
    let _ = base_dir;
}

/// EPUB3 nav 的 `<a href="x">title</a>` 配对。
fn parse_nav(nav: &str, base_dir: &str, out: &mut std::collections::HashMap<String, String>) {
    let mut reader = quick_xml::Reader::from_str(nav);
    use quick_xml::events::Event;
    let mut href: Option<String> = None;
    let mut text = String::new();
    while let Ok(ev) = reader.read_event() {
        match ev {
            Event::Eof => break,
            Event::Start(e) if e.name().as_ref() == b"a" => {
                for a in e.attributes().flatten() {
                    if a.key.as_ref() == b"href" {
                        href = Some(String::from_utf8_lossy(&a.value).into_owned());
                    }
                }
                text.clear();
            }
            Event::Text(t) if href.is_some() => text.push_str(&t.unescape().unwrap_or_default()),
            Event::End(e) if e.name().as_ref() == b"a" => {
                if let Some(h) = href.take() {
                    let key = join_path(base_dir, &h);
                    if !text.trim().is_empty() {
                        out.entry(key).or_insert_with(|| text.trim().to_owned());
                    }
                }
                text.clear();
            }
            _ => {}
        }
    }
}

/// `<body>…</body>` 内部内容；缺失时返回整个文档。
fn extract_body(html: &str) -> String {
    // 不区分大小写的字节级搜索：`to_lowercase()` 可能改变字节长度
    // （例如 İ），会让原始字节上的偏移失效。
    fn find_ci(hay: &[u8], needle: &[u8]) -> Option<usize> {
        hay.windows(needle.len()).position(|w| w.eq_ignore_ascii_case(needle))
    }
    let bytes = html.as_bytes();
    let Some(start) = find_ci(bytes, b"<body") else { return html.to_owned() };
    let after_tag = find_ci(&bytes[start..], b">").map(|i| start + i + 1);
    let Some(content_start) = after_tag else { return html.to_owned() };
    // `</body>` —— 从尾部倒着找。
    let end = bytes[content_start..]
        .windows(7)
        .rev()
        .position(|w| w.eq_ignore_ascii_case(b"</body>"))
        .map(|i| bytes.len() - content_start - i);
    match end {
        Some(e) => html[content_start..content_start + e].to_owned(),
        None => html[content_start..].to_owned(),
    }
}

fn parent_dir(path: &str) -> String {
    match path.rfind('/') {
        Some(i) => path[..i].to_owned(),
        None => String::new(),
    }
}

fn join_path(dir: &str, href: &str) -> String {
    let href = href.split('#').next().unwrap_or(href);
    let href = href.split('?').next().unwrap_or(href);
    if href.starts_with('/') {
        return href.trim_start_matches('/').to_owned();
    }
    if dir.is_empty() {
        return href.to_owned();
    }
    let mut segments: Vec<&str> = dir.split('/').filter(|s| !s.is_empty()).collect();
    for seg in href.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            s => segments.push(s),
        }
    }
    segments.join("/")
}

fn file_stem(href: &str) -> String {
    let name = href.rsplit('/').next().unwrap_or(href);
    name.split('.').next().unwrap_or(name).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn txt_splits_on_default_chapter_regex() {
        let text = "书名\n作者\n第一章 初见\n内容一\n内容二\n第二章 重逢\n内容三\n";
        let book = load_txt(text, "", "").unwrap();
        assert_eq!(book.toc.len(), 2);
        assert_eq!(book.toc[0].title, "第一章 初见");
        assert!(book.contents[0].contains("内容一"));
        assert!(book.contents[1].contains("内容三"));
        assert!(book.contents[0].ends_with("<br>"));
    }

    #[test]
    fn txt_without_headings_keeps_whole_book() {
        let book = load_txt("hello\nworld", "", "").unwrap();
        assert_eq!(book.toc.len(), 1);
        assert!(book.contents[0].contains("hello"));
        assert!(book.contents[0].contains("world"));
    }

    #[test]
    fn txt_applies_content_rules_per_line() {
        let book = load_txt("广告A\n第一章\n正文", "", "s/广告A//g").unwrap();
        assert!(!book.contents[0].contains("广告A"));
        assert!(book.contents[0].contains("正文"));
    }

    #[test]
    fn gbk_decoding() {
        let (bytes, _, _) = encoding_rs::GBK.encode("第一章 测试内容");
        assert_eq!(decode(&bytes, "GBK"), "第一章 测试内容");
        assert_eq!(decode(&bytes, "gb2312"), "第一章 测试内容");
    }

    #[test]
    fn utf8_with_bom() {
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice("内容".as_bytes());
        assert_eq!(decode(&bytes, "UTF-8"), "内容");
    }

    /// 在内存里构造一个最小但合法的 EPUB：container → OPF → ncx → 2 章。
    fn build_epub() -> Vec<u8> {
        let mut cursor: std::io::Cursor<Vec<u8>> = std::io::Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut cursor);
            let opts: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default();
            zip.start_file("META-INF/container.xml", opts).unwrap();
            zip.write_all(
                r#"<?xml version="1.0"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
  <rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles>
</container>"#
                    .as_bytes(),
            )
            .unwrap();
            zip.start_file("OEBPS/content.opf", opts).unwrap();
            zip.write_all(
                r#"<?xml version="1.0"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
    <dc:title>测试书</dc:title>
    <dc:creator>测试作者</dc:creator>
    <dc:description>简介</dc:description>
  </metadata>
  <manifest>
    <item id="ncx" href="toc.ncx" media-type="application/x-dtbncx+xml"/>
    <item id="c1" href="ch1.xhtml"/>
    <item id="c2" href="ch2.xhtml"/>
  </manifest>
  <spine toc="ncx">
    <itemref idref="c1"/>
    <itemref idref="c2"/>
  </spine>
</package>"#
                    .as_bytes(),
            )
            .unwrap();
            zip.start_file("OEBPS/toc.ncx", opts).unwrap();
            zip.write_all(
                r#"<?xml version="1.0"?>
<ncx xmlns="http://www.daisy.org/z3986/2005/ncx/" version="2005-1">
  <navMap>
    <navPoint id="n1"><navLabel><text>第一章</text></navLabel><content src="ch1.xhtml"/></navPoint>
    <navPoint id="n2"><navLabel><text>第二章</text></navLabel><content src="ch2.xhtml"/></navPoint>
  </navMap>
</ncx>"#
                    .as_bytes(),
            )
            .unwrap();
            zip.start_file("OEBPS/ch1.xhtml", opts).unwrap();
            zip.write_all(
                r#"<?xml version="1.0"?><html><body><p>章节一正文</p><img src="img/pic.png" alt="插图"/></body></html>"#
                    .as_bytes(),
            )
            .unwrap();
            zip.start_file("OEBPS/ch2.xhtml", opts).unwrap();
            zip.write_all(r#"<?xml version="1.0"?><html><body><p>章节二正文</p></body></html>"#.as_bytes())
                .unwrap();
            // 1×1 红色 PNG（showLocalImg 测试用）。
            zip.start_file("OEBPS/img/pic.png", opts).unwrap();
            zip.write_all(&[
                0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
                0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
                0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x08, 0xD7, 0x63, 0xF8, 0xCF, 0xC0, 0x00,
                0x00, 0x03, 0x01, 0x01, 0x00, 0x18, 0xDD, 0x8D, 0xB0, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E,
                0x44, 0xAE, 0x42, 0x60, 0x82,
            ])
            .unwrap();
            zip.finish().unwrap();
        }
        cursor.into_inner()
    }

    #[test]
    fn epub_reads_spine_titles_and_content() {
        let bytes = build_epub();
        let book = load_epub(&bytes, "", false).unwrap();
        assert_eq!(book.book.book_name, "测试书");
        assert_eq!(book.book.book_author, "测试作者");
        assert_eq!(book.toc.len(), 2);
        assert_eq!(book.toc[0].title, "第一章");
        assert_eq!(book.toc[1].title, "第二章");
        assert!(book.contents[0].contains("章节一正文"));
        assert!(book.contents[1].contains("章节二正文"));
    }

    #[test]
    fn epub_content_rules_apply() {
        let bytes = build_epub();
        let book = load_epub(&bytes, "s/章节一/改写/g", false).unwrap();
        assert!(book.contents[0].contains("改写"));
    }

    #[test]
    fn epub_show_img_embeds_data_uri() {
        let bytes = build_epub();
        // 默认（showLocalImg=false）保留原 <img> 标签，由 html_to_lines 剥离。
        let off = load_epub(&bytes, "", false).unwrap();
        assert!(off.contents[0].contains(r#"<img src="img/pic.png""#));
        assert!(!off.contents[0].contains("data:image"));
        // 开启后改写为 data URI（沙箱无法读 file://，只能内嵌）。
        let on = load_epub(&bytes, "", true).unwrap();
        assert!(
            on.contents[0].contains(r#"src="data:image/png;base64,"#),
            "img src rewritten: {}",
            on.contents[0]
        );
        // html_to_lines 把 data URI 图片抽成 ⟦img⟧ 行。
        let lines = crate::app::html_to_lines(&on.contents[0], 30);
        assert!(lines.iter().any(|l| l.starts_with("⟦img⟧data:image/png;base64,")), "{lines:?}");
        // base64 可解回原始 PNG 头。
        if let Some(line) = lines.iter().find(|l| l.starts_with("⟦img⟧")) {
            assert!(line.contains("iVBORw0KGgo"), "PNG base64 magic");
        }
    }

    #[test]
    fn path_join_handles_parent_refs() {
        assert_eq!(join_path("OEBPS/text", "../img/a.png"), "OEBPS/img/a.png");
        assert_eq!(join_path("OEBPS", "ch1.xhtml"), "OEBPS/ch1.xhtml");
        assert_eq!(join_path("", "ch1.xhtml"), "ch1.xhtml");
    }
}
