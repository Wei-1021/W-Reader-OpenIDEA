//! 移植自 `util.comm.UrlUtil`：以 base URL 为基准补全相对 href。

/// `relative` 已带 scheme 时原样返回，否则相对 `base` 解析
/// （根相对路径、`./`、`../` 都会归一化）。
pub fn build_full_url(base: &str, relative: &str) -> String {
    let rel = relative.trim();
    if rel.contains("http://") || rel.contains("https://") || rel.starts_with("file://") {
        return rel.to_owned();
    }
    if rel.is_empty() {
        return base.to_owned();
    }
    let Some((scheme_host, base_path)) = split_base(base) else {
        return rel.to_owned();
    };
    if rel.starts_with('/') {
        return format!("{scheme_host}{rel}");
    }
    // 拼接 `base_path + rel` 并处理 `.` 与 `..`，类似 Paths.normalize。
    let joined = join_paths(&base_path, rel);
    format!("{scheme_host}{joined}")
}

/// `http://host:port` + `base` 的目录部分（由 `/a/b/c.html` 得 `/a/b`）。
fn split_base(base: &str) -> Option<(&str, String)> {
    let idx = base.find("://")?;
    let rest = &base[idx + 3..];
    let path_start = rest.find('/').map(|i| idx + 3 + i).unwrap_or(base.len());
    let scheme_host = &base[..path_start];
    let path = if path_start == base.len() {
        "/".to_owned()
    } else {
        base[path_start..].to_owned()
    };
    // 去掉文件名一段：相对链接的基准是其所在目录。
    let dir = match path.rfind('/') {
        Some(i) => path[..=i].to_owned(),
        None => "/".to_owned(),
    };
    Some((scheme_host, dir))
}

fn join_paths(dir: &str, rel: &str) -> String {
    let mut segments: Vec<&str> = Vec::new();
    for seg in dir.trim_start_matches('/').split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        segments.push(seg);
    }
    // `dir` 以 `/` 结尾，说明是目录：先保留它的全部分段，
    // 再叠加相对部分。
    let mut rel_segments = rel.split('/');
    for seg in rel_segments.by_ref() {
        match seg {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            s => segments.push(s),
        }
    }
    let mut out = String::from("/");
    out.push_str(&segments.join("/"));
    // 相对路径以 `/` 结尾时保留尾部斜杠。
    if rel.ends_with('/') && !out.ends_with('/') {
        out.push('/');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absolute_passthrough() {
        assert_eq!(
            build_full_url("http://a/x/", "http://b/c"),
            "http://b/c"
        );
        assert_eq!(build_full_url("http://a/", "https://b/c"), "https://b/c");
    }

    #[test]
    fn root_relative() {
        assert_eq!(
            build_full_url("http://www.xbiqugu.net/book/1.html", "/book/2.html"),
            "http://www.xbiqugu.net/book/2.html"
        );
    }

    #[test]
    fn sibling_relative() {
        assert_eq!(
            build_full_url("http://a/b/c.html", "d.html"),
            "http://a/b/d.html"
        );
    }

    #[test]
    fn parent_relative() {
        assert_eq!(
            build_full_url("http://a/b/c/d.html", "../e.html"),
            "http://a/b/e.html"
        );
    }

    #[test]
    fn dot_slash_relative() {
        assert_eq!(
            build_full_url("http://a/b/c.html", "./d.html"),
            "http://a/b/d.html"
        );
    }

    #[test]
    fn base_without_path() {
        assert_eq!(build_full_url("http://a", "b/c"), "http://a/b/c");
    }

    #[test]
    fn empty_relative_returns_base() {
        assert_eq!(build_full_url("http://a/b/", ""), "http://a/b/");
    }
}
