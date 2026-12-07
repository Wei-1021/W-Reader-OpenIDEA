//! 本地 TXT/EPUB：选文件加载、按路径重载（原版 ChapterNavigator.loadLocalFile）。
use super::*;

impl Session {
    // ---------------- 本地文件 ----------------

    /// 对应原版 `LoadLocalFileAction`：选择 → 读取 → 解析 TXT/EPUB。
    pub fn pick_and_load_local(&mut self, _ctx: &Invocation) -> Result<(), String> {
        let dialog = openidea_plugin::FileDialog {
            save: false,
            name: None,
            filters: vec![openidea_plugin::FileFilter {
                name: "Novel files".into(),
                extensions: vec!["txt".into(), "epub".into()],
            }],
        };
        let path = host::pick_file("选择文本文件", &dialog)
            .map_err(|e| e.to_string())?
            .ok_or("已取消")?;
        self.load_local_path(&path)
    }

    pub fn load_local_path(&mut self, path: &str) -> Result<(), String> {
        let bytes = read_local_bytes(path)?;
        let local = parse_local(&bytes, path)?;
        if local.toc.is_empty() {
            return Err("章节匹配出现异常（可调整 TXT 章节正则）".into());
        }
        let single = self.single_line_chars();
        let mut book = local.book.clone();
        if book.book_name.is_empty() {
            book.book_name = file_name(path);
        }
        if book.book_desc.is_empty() {
            book.book_desc = book.book_name.clone();
        }
        self.state.book = Some(book);
        self.state.site_id = String::new();
        self.state.toc = local.toc.clone();
        self.state.data_load_type = 2;
        self.state.local_path = Some(path.to_owned());
        self.state.chapter_idx = 0;
        self.state.chapter_title = local.toc.first().map(|t| t.title.clone()).unwrap_or_default();
        let (lines, paras) = local
            .contents
            .first()
            .map(|c| html_to_lines_ex(c, single))
            .unwrap_or_default();
        self.state.lines = lines;
        self.state.para_starts = paras;
        self.state.line = 1;
        self.local = Some(local);
        self.save_state();
        self.save_progress();
        Ok(())
    }

    pub(super) fn reload_local(&mut self, path: &str) -> Result<(), String> {
        let bytes = read_local_bytes(path)?;
        self.local = Some(parse_local(&bytes, path)?);
        Ok(())
    }

}
