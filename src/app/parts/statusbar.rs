//! 状态栏条目（原版 ReaderStatusBarWidget 对应物）。
use super::*;

impl Session {
    // ---------------- 状态栏 ----------------

    pub fn update_status_bar(&self) {
        let show_num = Self::settings().show_line_num;
        let text = match (&self.state.book, self.state.lines.is_empty()) {
            (Some(book), false) => {
                let title = if self.state.chapter_title.is_empty() {
                    book.book_name.clone()
                } else {
                    self.state.chapter_title.clone()
                };
                if show_num {
                    // 原版状态栏：`行/总|当前行内容`（ReaderStatusBarWidget）。
                    let line_text = self
                        .state
                        .lines
                        .get(self.state.line.saturating_sub(1))
                        .cloned()
                        .unwrap_or_default();
                    format!(
                        "{}/{}|{}",
                        self.state.line,
                        self.state.lines.len(),
                        truncate(&line_text, 40)
                    )
                } else {
                    truncate(&format!("{}·{}", truncate(&book.book_name, 20), title), 60)
                }
            }
            (Some(book), true) => truncate(&book.book_name, 60),
            _ => "W-Reader".to_owned(),
        };
        let tooltip = match &self.state.book {
            Some(b) => format!(
                "{} | {} ({}/{})",
                b.book_name,
                self.state.chapter_title,
                self.state.chapter_idx + 1,
                self.state.toc.len()
            ),
            None => "W-Reader".to_owned(),
        };
        host::set_status_item(
            STATUS_ID,
            &StatusItem {
                text,
                tooltip: Some(truncate(&tooltip, 1000)),
                command: Some("chapter-list".into()),
            },
        );
    }

}
