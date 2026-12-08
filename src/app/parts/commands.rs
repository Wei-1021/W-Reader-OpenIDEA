//! 命令分发（plugin.toml 的 [[contributes.commands]] → Session 方法）。
use super::*;

impl Session {
    // ---------------- 命令 ----------------

    pub fn run_command(&mut self, id: &str, _ctx: &Invocation, _arg: Option<&str>) -> Result<Option<String>, Error> {
        self.load();
        match id {
            // 四个原版弹窗：推状态 + reveal（打开后由弹窗页自行握手/交互）。
            "search" => self.open_dialog(DIALOG_SEARCH).map(|_| None),
            "open-shelf" => self.open_dialog(DIALOG_SHELF).map(|_| None),
            "chapter-list" => self.open_dialog(DIALOG_TOC).map(|_| None),
            "load-local" => self.open_dialog(DIALOG_LOCAL).map(|_| None),
            "prev-chapter" => {
                let r = self.prev_chapter();
                self.nav(r)
            }
            "next-chapter" => {
                let r = self.next_chapter();
                self.nav(r)
            }
            "prev-page" => {
                let r = self.prev_line();
                self.nav(r)
            }
            "next-page" => {
                let r = self.next_line(false);
                self.nav(r)
            }
            "add-to-shelf" => {
                let r = self.toggle_shelf();
                self.push_state();
                match r {
                    Ok(true) => {
                        Self::notify_info("已加入书架");
                        Ok(None)
                    }
                    Ok(false) => {
                        Self::notify_info("已移出书架");
                        Ok(None)
                    }
                    Err(e) => Err(Error::Failed(e)),
                }
            }
            // 自定义书源：打开编辑弹窗（原版 CustomSiteRuleAction → 独立窗口）。
            "import-site-rules" => self.open_dialog(DIALOG_SITE_RULES).map(|_| None),
            "export-site-rules" => {
                // 复制当前生效分组的原始规则 JSON。
                let (key, raw) = self.export_selected_group();
                match host::copy_to_clipboard(&raw) {
                    Ok(()) => {
                        Self::notify_info(&format!("已复制分组【{key}】的规则到剪贴板"));
                        Ok(None)
                    }
                    Err(e) => Err(Error::Failed(format!("复制失败: {e}"))),
                }
            }
            "show-book-info" => {
                let info = self.book_info_text();
                Self::notify_info(&info);
                Ok(None)
            }
            "toggle-auto-read" => {
                self.auto_read = !self.auto_read;
                self.push_state();
                Ok(None)
            }
            "toggle-auto-scroll" => {
                self.auto_scroll = !self.auto_scroll;
                self.push_state();
                Ok(None)
            }
            // 原版 HideOrShowTextAction：隐藏/显示状态栏内容文字（Ctrl+Alt+Minus）。
            // 持久化（原版 cacheService.setHideText）并立即刷新状态栏与菜单 label。
            "toggle-status-text" => {
                self.state.hide_status_text = !self.state.hide_status_text;
                self.save_state();
                self.update_status_bar();
                Ok(None)
            }
            "font-size-add" => {
                self.adjust_font(1);
                self.push_state();
                Ok(None)
            }
            "font-size-sub" => {
                self.adjust_font(-1);
                self.push_state();
                Ok(None)
            }
            // 状态栏菜单用（原版 SettingAction/HelpAction；工具栏按钮也对应这两项）。
            "open-settings" => match host::open_settings(None) {
                Ok(()) => Ok(None),
                Err(e) => Err(Error::Failed(format!("打开设置失败: {e}"))),
            },
            "show-help" => {
                Self::notify_info(&help_text());
                Ok(None)
            }
            _ => Err(Error::NotFound(format!("command {id}"))),
        }
    }

    pub(super) fn nav(&mut self, r: Result<(), String>) -> Result<Option<String>, Error> {
        match r {
            Ok(()) => {
                self.push_state();
                Ok(None)
            }
            Err(e) => Err(Error::Failed(e)),
        }
    }

    /// `show-book-info` 通知的正文（工具栏 ℹ 也复用它）。
    pub(super) fn book_info_text(&self) -> String {
        match &self.state.book {
            None => "尚未打开书籍".to_owned(),
            Some(b) => format!(
                "《{}》\n作者: {}\n书源: {}\n地址: {}\n简介: {}\n进度: {} 章，当前 {}/{}，行 {}/{}",
                b.book_name,
                if b.book_author.is_empty() { "未知" } else { &b.book_author },
                if self.state.site_id.is_empty() { "本地文件" } else { &self.state.site_id },
                if b.book_url.is_empty() { "-" } else { &b.book_url },
                truncate(&b.book_desc, 500),
                self.state.toc.len(),
                self.state.chapter_idx + 1,
                self.state.toc.len(),
                self.state.line,
                self.state.lines.len(),
            ),
        }
    }

}
