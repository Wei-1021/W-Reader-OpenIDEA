//! `Session` 持久化 / 设置 / 基础辅助：storage 六键读写与旧格式迁移、
//! 设置项访问、站点与通知等基础方法（原版 CacheService 对应物）。

use super::*;

impl Session {
    // ---------------- 持久化 ----------------

    pub fn load(&mut self) {
        if self.loaded {
            return;
        }
        self.loaded = true;
        let (store, migrated) = Self::load_sites_store();
        self.sites_store = store;
        if migrated {
            self.save_sites();
        }
        self.refresh_sites();

        self.shelf = host::storage::get(K_SHELF)
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str::<Vec<ShelfEntry>>(&raw).ok())
            .unwrap_or_default();

        self.state = host::storage::get(K_STATE)
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str::<PersistedState>(&raw).ok())
            .unwrap_or_default();

        if let Some(p) = host::storage::get(K_PROGRESS)
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str::<Progress>(&raw).ok())
        {
            if p.book_key == book_key_of(self.state.book.as_ref()) && p.chapter_idx == self.state.chapter_idx {
                self.state.line = p.line.max(1);
            }
        }
        if self.state.font_size <= 0 {
            self.state.font_size = Self::setting_i64("fontSize", 16) as i32;
        }
        // 记住的本地书：重新加载其内容（路径可能已失效）。
        if self.state.data_load_type == 2
            && let Some(path) = self.state.local_path.clone()
            && let Err(e) = self.reload_local(&path)
        {
            host::log(LogLevel::Warn, &format!("restore local book: {e}"));
        }
    }

    pub fn save_state(&self) {
        match serde_json::to_string(&self.state) {
            Ok(raw) => {
                if let Err(e) = host::storage::set(K_STATE, &raw) {
                    host::log(LogLevel::Warn, &format!("save state: {e}"));
                }
            }
            Err(e) => host::log(LogLevel::Warn, &format!("serialize state: {e}")),
        }
    }

    pub fn save_progress(&mut self) {
        let p = Progress {
            book_key: book_key_of(self.state.book.as_ref()),
            chapter_idx: self.state.chapter_idx,
            line: self.state.line,
        };
        if let Ok(raw) = serde_json::to_string(&p) {
            let _ = host::storage::set(K_PROGRESS, &raw);
        }
        self.sync_shelf_progress();
        self.save_shelf();
    }

    pub fn save_shelf(&mut self) {
        self.trim_history();
        if let Ok(raw) = serde_json::to_string(&self.shelf) {
            let _ = host::storage::set(K_SHELF, &raw);
        }
    }

    /// 非书架（历史）条目上限 50：按 `last_read_at` 升序裁掉最旧的
    /// （原版 `BookshelfService.trimHistory`，书架项本身不计数）。
    pub fn trim_history(&mut self) {
        const MAX_HISTORY: usize = 50;
        let mut non_shelf: Vec<usize> = self
            .shelf
            .iter()
            .enumerate()
            .filter(|(_, e)| !e.in_shelf)
            .map(|(i, _)| i)
            .collect();
        if non_shelf.len() <= MAX_HISTORY {
            return;
        }
        non_shelf.sort_by_key(|&i| self.shelf[i].last_read_at);
        let excess = non_shelf.len() - MAX_HISTORY;
        // 从下标大的先删，避免前面删除导致错位。
        for &i in non_shelf.iter().take(excess).rev() {
            self.shelf.remove(i);
        }
    }

    pub fn save_sites(&self) {
        match serde_json::to_string(&self.sites_store) {
            Ok(raw) => {
                if let Err(e) = host::storage::set(K_SITES, &raw) {
                    host::log(LogLevel::Warn, &format!("save sites: {e}"));
                }
            }
            Err(e) => host::log(LogLevel::Warn, &format!("serialize sites: {e}")),
        }
    }

    /// 读取分组存储；兼容旧版平铺 `Vec<SiteBean>`（迁移合并进 `Default`，
    /// 等价于旧的「内置 ∪ 自定义（按 id 覆盖）」生效列表）。
    pub fn load_sites_store() -> (SitesStore, bool) {
        let Some(raw) = host::storage::get(K_SITES).ok().flatten() else {
            return (SitesStore::seeded(), false);
        };
        if let Ok(mut st) = serde_json::from_str::<SitesStore>(&raw) {
            if st.groups.is_empty() {
                st = SitesStore::seeded();
            }
            if st.selected.trim().is_empty() || !st.groups.contains_key(&st.selected) {
                st.selected = DEFAULT_GROUP.to_owned();
            }
            return (st, false);
        }
        if let Ok(old) = serde_json::from_str::<Vec<SiteBean>>(&raw) {
            let mut merged: Vec<SiteBean> = serde_json::from_str(BUILTIN_SITES).unwrap_or_default();
            for c in old {
                if let Some(pos) = merged.iter().position(|b| b.id == c.id) {
                    merged[pos] = c;
                } else {
                    merged.push(c);
                }
            }
            let mut groups = std::collections::BTreeMap::new();
            groups.insert(
                DEFAULT_GROUP.to_owned(),
                serde_json::to_string_pretty(&merged).unwrap_or_else(|_| BUILTIN_SITES.to_owned()),
            );
            host::log(LogLevel::Info, "wreader:sites 迁移为分组格式（并入 Default）");
            return (SitesStore { groups, selected: DEFAULT_GROUP.to_owned() }, true);
        }
        (SitesStore::seeded(), false)
    }

    /// 按当前选中分组刷新生效书源；解析失败回落 `Default`，再回落内置。
    pub fn refresh_sites(&mut self) {
        let parse = |json: &str| serde_json::from_str::<Vec<SiteBean>>(json).ok();
        let from_selected = self
            .sites_store
            .groups
            .get(&self.sites_store.selected)
            .and_then(|j| parse(j));
        let from_default = self.sites_store.groups.get(DEFAULT_GROUP).and_then(|j| parse(j));
        self.sites = from_selected
            .or(from_default)
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| serde_json::from_str(BUILTIN_SITES).unwrap_or_default());
    }

    /// 分组名列表（`Default` 置顶）。
    pub fn group_names(&self) -> Vec<String> {
        self.sites_store.group_names()
    }

    /// 某分组的原始规则 JSON。
    pub fn group_json(&self, key: &str) -> Option<&str> {
        self.sites_store.groups.get(key).map(String::as_str)
    }

    /// 切换生效分组（原版 SearchDialog 书源分组下拉：写
    /// selectedCustomSiteRuleKey 并刷新书源列表）。
    pub fn switch_group(&mut self, key: &str) -> Result<(), String> {
        if !self.sites_store.groups.contains_key(key) {
            return Err("分组不存在".into());
        }
        self.sites_store.selected = key.to_owned();
        if self.site(&self.search_site).is_none() {
            self.search_site.clear();
        }
        self.save_sites();
        self.refresh_sites();
        Ok(())
    }

    /// 跨分组按 id 查书源（书架/阅读中的书可能属于未选中的分组）。
    pub fn find_site_any(&self, id: &str) -> Option<SiteBean> {
        if id.is_empty() {
            return None;
        }
        for json in self.sites_store.groups.values() {
            if let Ok(list) = serde_json::from_str::<Vec<SiteBean>>(json)
                && let Some(s) = list.iter().find(|s| s.id == id)
            {
                return Some(s.clone());
            }
        }
        None
    }

    /// 生效的本地文件配置：storage 优先，缺失字段回落到 IDE 设置
    /// （原版弹窗直接读写 settings；SDK 无设置写入 API）。
    pub fn local_cfg() -> LocalCfg {
        let stored = host::storage::get(K_LOCALCFG)
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str::<LocalCfg>(&raw).ok());
        match stored {
            Some(mut c) => {
                if c.charset.trim().is_empty() {
                    c.charset = host::setting_string("charset").unwrap_or_else(|| "GBK".into());
                }
                c
            }
            None => LocalCfg {
                charset: host::setting_string("charset").unwrap_or_else(|| "GBK".into()),
                show_local_img: false,
                txt_chapter_regex: host::setting_string("txtChapterRegex").unwrap_or_default(),
                content_rules: host::setting_string("localContentRules").unwrap_or_default(),
            },
        }
    }

    pub fn save_local_cfg(cfg: &LocalCfg) {
        match serde_json::to_string(cfg) {
            Ok(raw) => {
                if let Err(e) = host::storage::set(K_LOCALCFG, &raw) {
                    host::log(LogLevel::Warn, &format!("save localcfg: {e}"));
                }
            }
            Err(e) => host::log(LogLevel::Warn, &format!("serialize localcfg: {e}")),
        }
    }

    /// 预设覆盖文本（wreader:ttsdesc）：去首尾空白后非空 = 覆盖生效。
    /// 预设弹窗不能写设置页值（SDK 设置接口只读），选中预设独立存此处，
    /// `mimo_description` 优先于设置页值读取。
    pub fn tts_desc_override() -> String {
        host::storage::get(K_TTS_DESC)
            .ok()
            .flatten()
            .map(|s| s.trim().to_owned())
            .unwrap_or_default()
    }

    /// 写入/清除预设覆盖（空文本 = 清除，恢复跟随设置页值）。
    pub fn save_tts_desc_override(text: &str) {
        if let Err(e) = host::storage::set(K_TTS_DESC, text) {
            host::log(LogLevel::Warn, &format!("save ttsdesc: {e}"));
        }
    }

    pub fn sync_shelf_progress(&mut self) {
        let key = book_key_of(self.state.book.as_ref());
        if key.is_empty() {
            return;
        }
        if let Some(item) = self.shelf.iter_mut().find(|s| s.unique_key == key) {
            item.chapter_idx = self.state.chapter_idx;
            item.chapter_title = self.state.chapter_title.clone();
            item.line = self.state.line;
            item.total_chapters = self.state.toc.len();
            item.last_read_at = now_secs();
        } else {
            // 阅读即入历史（in_shelf=false），与原版 saveReadingProgress 一致；
            // 「加入书架」再翻转为 true。
            let book = self.state.book.clone().expect("key non-empty implies book");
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
                in_shelf: false,
            });
        }
    }

    // ---------------- 设置 ----------------

    pub fn settings() -> Settings {
        Settings {
            single_line_chars: Self::setting_i64("singleLineChars", 30).clamp(10, 500) as usize,
            show_line_num: host::setting_bool("showLineNum").unwrap_or(false),
            display_type: 1,
            data_load_type: 1,
            charset: host::setting_string("charset").unwrap_or_else(|| "GBK".into()),
            auto_read_time: host::setting_number("autoReadSeconds").unwrap_or(5.0).clamp(1.0, 300.0),
            auto_read_next_chapter: host::setting_bool("autoReadNextChapter").unwrap_or(true),
            font_size: Self::setting_i64("fontSize", 16) as i32,
            line_height: host::setting_number("lineHeight").unwrap_or(1.8).clamp(1.0, 3.0),
            // 下拉存枚举值（"20"；API 1.21 enumOptions 显示原版文案标签）；
            // 旧 label 值（"20%/s (适中)"）仍识别；不在选项集内的回落 20%/s (适中)。
            auto_scroll_speed: host::setting_string("autoScrollSpeed")
                .and_then(|v| {
                    v.parse().ok().or_else(|| AUTO_SCROLL_SPEEDS.iter().find(|(l, _)| *l == v).map(|(_, val)| *val))
                })
                .filter(|v| AUTO_SCROLL_SPEEDS.iter().any(|(_, val)| val == v))
                .unwrap_or(20),
            status_bar_prefix: host::setting_string("statusBarPrefix")
                .unwrap_or_else(|| "{book}·{chapter}".into()),
        }
    }

    pub fn setting_i64(key: &str, default: i64) -> i64 {
        host::setting_number(key).map(|n| n as i64).unwrap_or(default)
    }

    pub fn font_size(&self) -> i32 {
        if self.state.font_size > 0 {
            self.state.font_size
        } else {
            Self::setting_i64("fontSize", 16) as i32
        }
    }

    pub fn single_line_chars(&self) -> usize {
        Self::setting_i64("singleLineChars", 30).clamp(10, 500) as usize
    }

    // ---------------- 辅助 ----------------

    pub fn site(&self, id: &str) -> Option<&SiteBean> {
        self.sites.iter().find(|s| s.id == id)
    }

    pub fn current_site(&self) -> Option<SiteBean> {
        // 阅读中的书可能来自未选中的分组：先当前分组，再跨分组回查。
        self.site(&self.state.site_id)
            .cloned()
            .or_else(|| self.find_site_any(&self.state.site_id))
    }

    pub fn book(&self) -> Option<&BookInfo> {
        self.state.book.as_ref()
    }

    pub fn notify_err(e: &str) {
        host::notify(NotificationLevel::Error, "W-Reader", e);
    }

    pub fn notify_info(e: &str) {
        host::notify(NotificationLevel::Info, "W-Reader", e);
    }

    pub fn set_status(&mut self, status: impl Into<String>) {
        self.status = status.into();
    }

}
