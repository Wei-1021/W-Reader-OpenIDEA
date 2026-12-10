//! 弹窗状态构建与打开：*_state_json 快照 + open_dialog（reveal 前推送）。
use super::*;

impl Session {
    // ---------------- 弹窗状态 ----------------

    /// 搜索弹窗预选书源：上次使用 → 设置的 defaultSite → 当前分组第一个
    /// （都不存在于当前分组时回落第一个，保证下拉始终有有效值）。
    pub(super) fn effective_site_id(&self) -> String {
        let prefer = if self.search_site.is_empty() {
            host::setting_string("defaultSite").unwrap_or_default()
        } else {
            self.search_site.clone()
        };
        if self.site(&prefer).is_some() {
            prefer
        } else {
            self.sites.first().map(|s| s.id.clone()).unwrap_or_default()
        }
    }

    /// 搜索弹窗状态（原版 SearchDialog 顶栏 + 左右两列表）。
    pub(super) fn search_state_json(&self) -> Value {
        json!({
            "op": "state",
            "groups": self.group_names(),
            "selected": self.sites_store.selected,
            "sites": self.sites.iter().map(|s| json!({"id": s.id, "name": s.name})).collect::<Vec<_>>(),
            "site": self.effective_site_id(),
            "results": self.search_results.iter().map(|b| json!({
                "name": b.book_name, "author": b.book_author
            })).collect::<Vec<_>>(),
            "chapters": self.pending_toc.iter().map(|t| &t.title).collect::<Vec<_>>(),
            "status": self.search_status,
            "searchSeq": self.search_seq,
            "bookSeq": self.book_seq,
        })
    }

    /// 目录弹窗状态。
    pub(super) fn toc_state_json(&self) -> Value {
        json!({
            "op": "state",
            "toc": self.state.toc.iter().map(|t| &t.title).collect::<Vec<_>>(),
            "chapterIdx": self.state.chapter_idx,
            "dataLoadType": self.state.data_load_type,
            "status": self.toc_status,
        })
    }

    /// 书架弹窗状态：仅书架项（原版 getShelfItems 过滤 inShelf），按加入时间倒序。
    pub(super) fn shelf_state_json(&self) -> Value {
        let mut items: Vec<&ShelfEntry> = self.shelf.iter().filter(|e| e.in_shelf).collect();
        items.sort_by_key(|e| std::cmp::Reverse(e.added_at));
        json!({
            "op": "state",
            "items": items.iter().map(|e| json!({
                "key": e.unique_key,
                // 原版 formatDisplayText 显示【siteGroupKey】；旧条目无分组时回落 site_id。
                "site": if !e.site_group.is_empty() { &e.site_group } else { &e.site_id },
                "name": e.book_name,
                "author": e.book_author,
                "chapter": e.chapter_title,
            })).collect::<Vec<_>>(),
            "count": items.len(),
            "status": self.shelf_status,
        })
    }

    /// 加载本地文件弹窗状态（四项配置的生效值）。
    pub(super) fn local_state_json(&self) -> Value {
        let cfg = Self::local_cfg();
        json!({
            "op": "state",
            "charset": cfg.charset,
            "showLocalImg": cfg.show_local_img,
            "regex": if cfg.txt_chapter_regex.trim().is_empty() {
                localfile::DEFAULT_TXT_CHAPTER_REGEX.to_owned()
            } else { cfg.txt_chapter_regex },
            "rules": cfg.content_rules,
            "status": self.local_status,
        })
    }

    /// TTS 预设弹窗状态（原版 showVoiceDescPresetDialog：预设名单 + 当前
    /// 生效文本 + 覆盖来源）。预设组按声音风格方式切换（design→音色描述，
    /// 其余→风格指令）。
    pub(super) fn tts_presets_state_json(&self) -> Value {
        let mode = Self::mimo_style_mode();
        let (label, presets) = Self::tts_presets_for(&mode);
        json!({
            "op": "state",
            "mode": mode,
            "label": label,
            "presets": presets.iter().map(|p| json!({"name": p.name, "text": p.text})).collect::<Vec<_>>(),
            "current": Self::mimo_description(),
            "source": Self::mimo_desc_source(),
        })
    }

    /// 自定义书源弹窗状态。`contentSeq` 变化时页面整体替换 name/content
    /// （选组/新增/重置/格式化/保存回显），纯状态类推送（校验等）序号不变
    /// → 页面不会覆盖正在编辑的文本。
    pub(super) fn site_rules_state(&self, name: &str, content: &str) -> Value {
        json!({
            "op": "state",
            "groups": self.group_names(),
            "selected": self.sites_store.selected,
            "name": name,
            "content": content,
            "contentSeq": self.site_rule_seq,
            "status": self.site_rule_status,
        })
    }

    /// 打开一个弹窗：先推送其状态，再 `reveal_view`（重复 reveal 已打开的
    /// 弹窗是空操作，状态仍会刷新）。
    pub(super) fn open_dialog(&mut self, name: &str) -> Result<(), Error> {
        let state = match name {
            DIALOG_SEARCH => {
                self.pending_toc.clear();
                self.search_state_json()
            }
            DIALOG_TOC => {
                if self.state.toc.is_empty() {
                    return Err(Error::Failed("尚未打开书籍".into()));
                }
                self.toc_state_json()
            }
            DIALOG_SHELF => self.shelf_state_json(),
            DIALOG_LOCAL => self.local_state_json(),
            DIALOG_TTS_PRESETS => self.tts_presets_state_json(),
            DIALOG_SITE_RULES => {
                // 打开即加载当前生效分组（原版 loadGroupList 预选 selected 并加载）。
                let key = if self.sites_store.groups.contains_key(&self.sites_store.selected) {
                    self.sites_store.selected.clone()
                } else {
                    DEFAULT_GROUP.to_owned()
                };
                let content = self.group_json(&key).unwrap_or("").to_owned();
                self.site_rules_state(&key, &content)
            }
            _ => return Err(Error::NotFound(format!("dialog {name}"))),
        };
        self.push_to(name, state);
        host::reveal_view(name)?;
        Ok(())
    }

}
