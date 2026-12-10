//! `Session` 状态快照与推送：`state_json`（阅读页）与 `push_to`（六弹窗）。

use super::*;

impl Session {
    // ---------------- 推送到视图 ----------------

    /// 推送给阅读页面的完整状态快照。
    pub fn state_json(&self) -> Value {
        let s = Self::settings();
        let in_shelf = self
            .state
            .book
            .as_ref()
            .map(|b| {
                let key = book_key_of(Some(b));
                self.shelf
                    .iter()
                    .any(|e| e.unique_key == key && e.in_shelf)
            })
            .unwrap_or(false);
        json!({
            "op": "state",
            "sites": self.sites.iter().map(|s| json!({"id": s.id, "name": s.name})).collect::<Vec<_>>(),
            "site": self.effective_site_id(),
            "searchResults": self.search_results.iter().map(|b| json!({
                "name": b.book_name, "author": b.book_author, "desc": b.book_desc
            })).collect::<Vec<_>>(),
            "book": self.state.book.as_ref().map(|b| json!({
                "name": b.book_name, "author": b.book_author, "desc": b.book_desc, "url": b.book_url
            })),
            "toc": self.state.toc.iter().map(|t| &t.title).collect::<Vec<_>>(),
            "chapterIdx": self.state.chapter_idx,
            "chapterTitle": self.state.chapter_title,
            "lines": self.state.lines,
            "paraStarts": self.state.para_starts,
            "line": self.state.line,
            "fontSize": self.font_size(),
            "fontColor": self.state.font_color,
            "lineHeight": s.line_height,
            "showLineNum": s.show_line_num,
            "autoRead": self.auto_read,
            "autoReadSeconds": s.auto_read_time,
            "autoScroll": self.auto_scroll,
            "autoScrollSpeed": s.auto_scroll_speed,
            "inShelf": in_shelf,
            "shelf": self.shelf.iter().map(|e| json!({
                "key": e.unique_key, "name": e.book_name, "author": e.book_author,
                "chapter": e.chapter_title, "inShelf": e.in_shelf,
                "progress": format!("{}/{}", e.chapter_idx + 1, e.total_chapters.max(1))
            })).collect::<Vec<_>>(),
            "dataLoadType": self.state.data_load_type,
            // 听书会话状态：页面据此点亮听书按钮、决定是否停掉本地播放。
            "tts": json!({
                "active": self.tts.active,
                "idx": self.tts.idx,
                "total": self.tts.chunks.len(),
            }),
            "status": self.status,
        })
    }

    pub fn push_state(&self) {
        let raw = self.state_json().to_string().replace('<', "\\u003c");
        // 推给最近活动的阅读视图（还没收到过阅读页消息时回落主视图）。
        let target = self.active_reader_view.as_deref().unwrap_or(VIEW);
        if let Err(e) = host::post_view_message(target, &raw) {
            host::log(LogLevel::Debug, &format!("push to view: {e}"));
        }
        self.update_status_bar();
    }

    /// 推送状态到指定弹窗（弹窗页与工具窗口同用 postMessage 协议）。
    pub fn push_to(&self, dialog: &str, v: Value) {
        let raw = v.to_string().replace('<', "\\u003c");
        if let Err(e) = host::post_view_message(dialog, &raw) {
            host::log(LogLevel::Debug, &format!("push to {dialog}: {e}"));
        }
    }

}
