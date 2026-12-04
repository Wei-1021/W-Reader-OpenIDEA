//! 书架：加入/移出、打开条目（原版 BookshelfService/BookshelfPanel 对应物），
//! 含按 site_group 跨分组回查并切换生效分组。
use super::*;

impl Session {
    // ---------------- 书架 ----------------

    pub fn toggle_shelf(&mut self) -> Result<bool, String> {
        let book = self.state.book.clone().ok_or("尚未打开书籍")?;
        let key = book_key_of(Some(&book));
        if let Some(pos) = self.shelf.iter().position(|s| s.unique_key == key) {
            if self.shelf[pos].in_shelf {
                // 已在书架 → 移出；条目转为历史保留（原版 removeFromShelf：
                // inShelf=false，阅读进度留在历史记录中）。
                self.shelf[pos].in_shelf = false;
                self.shelf[pos].added_at = 0;
                self.save_shelf();
                return Ok(false);
            }
            // 仅在历史中 → 翻转为书架项。
            self.shelf[pos].in_shelf = true;
            self.shelf[pos].added_at = now_secs();
            self.shelf[pos].last_read_at = now_secs();
            if self.shelf[pos].site_group.is_empty() && self.shelf[pos].data_load_type != 2 {
                self.shelf[pos].site_group = self.sites_store.selected.clone();
            }
            self.save_shelf();
            return Ok(true);
        }
        self.shelf.push(ShelfEntry {
            unique_key: key,
            site_group: if self.state.data_load_type == 2 {
                String::new()
            } else {
                self.sites_store.selected.clone()
            },
            site_id: self.state.site_id.clone(),
            book_id: book.book_id.clone(),
            book_name: book.book_name.clone(),
            book_author: book.book_author.clone(),
            book_url: book.book_url.clone(),
            book_desc: book.book_desc.clone(),
            chapter_idx: self.state.chapter_idx,
            chapter_title: self.state.chapter_title.clone(),
            line: self.state.line,
            total_chapters: self.state.toc.len(),
            data_load_type: self.state.data_load_type,
            local_path: self.state.local_path.clone(),
            added_at: now_secs(),
            last_read_at: now_secs(),
            in_shelf: true,
        });
        self.save_shelf();
        Ok(true)
    }

    /// 打开书架条目（网络书重载目录；本地书重新读取文件）。
    pub fn open_shelf(&mut self, key: &str) -> Result<(), String> {
        let item = self
            .shelf
            .iter()
            .find(|s| s.unique_key == key)
            .cloned()
            .ok_or("书架条目不存在")?;
        if item.data_load_type == 2 {
            let path = item.local_path.clone().ok_or("本地文件路径缺失")?;
            self.load_local_path(&path)?;
            let idx = item.chapter_idx.min(self.state.toc.len().saturating_sub(1));
            self.open_chapter(idx)?;
            let total = self.state.lines.len().max(1);
            self.state.line = item.line.clamp(1, total);
        } else {
            // 原版 findSiteBean → applySiteBean：按保存时的分组回查书源并把
            // 该分组切为生效；找不到给原版文案。
            if !self.activate_site_group(&item.site_id) {
                return Err(format!(
                    "未找到《{}》保存时使用的书源。请恢复对应书源规则后再打开。",
                    item.book_name
                ));
            }
            let book = BookInfo {
                book_id: item.book_id.clone(),
                book_name: item.book_name.clone(),
                book_url: item.book_url.clone(),
                book_author: item.book_author.clone(),
                book_desc: item.book_desc.clone(),
                book_img_url: String::new(),
                site_id: item.site_id.clone(),
            };
            self.search_site = item.site_id.clone();
            self.open_book_object(book)?;
        }
        Ok(())
    }

    /// 找到包含 `site_id` 的分组并切换为生效分组；已在当前分组则直接 true。
    pub(super) fn activate_site_group(&mut self, site_id: &str) -> bool {
        if site_id.is_empty() {
            return false;
        }
        if self.site(site_id).is_some() {
            return true;
        }
        let found = self
            .sites_store
            .groups
            .iter()
            .find(|(_, json)| {
                serde_json::from_str::<Vec<SiteBean>>(json).is_ok_and(|list| list.iter().any(|s| s.id == site_id))
            })
            .map(|(name, _)| name.clone());
        match found {
            Some(name) => {
                self.sites_store.selected = name;
                self.save_sites();
                self.refresh_sites();
                true
            }
            None => false,
        }
    }

}
