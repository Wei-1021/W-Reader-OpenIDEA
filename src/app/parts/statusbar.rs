//! 状态栏条目（原版 ReaderStatusBarWidget 对应物）。点击弹菜单，
//! 对齐原版 `wreader.group.statusBar` 动作组（SDK `set_status_item_menu`，API 1.14）。
use super::*;

impl Session {
    // ---------------- 状态栏 ----------------

    pub fn update_status_bar(&self) {
        let settings = Self::settings();
        let show_num = settings.show_line_num;
        let mut text = match (&self.state.book, self.state.lines.is_empty()) {
            (Some(book), false) => {
                let title = if self.state.chapter_title.is_empty() {
                    book.book_name.clone()
                } else {
                    self.state.chapter_title.clone()
                };
                let line_text = self
                    .state
                    .lines
                    .get(self.state.line.saturating_sub(1))
                    .cloned()
                    .unwrap_or_default();
                if show_num {
                    // 原版状态栏：`行/总|当前行内容`（ReaderStatusBarWidget）。
                    format!(
                        "{}/{} | {}",
                        self.state.line,
                        self.state.lines.len(),
                        truncate(&line_text, 40)
                    )
                } else {
                    // 前缀由 statusBarPrefix 模板渲染：占位符 {book} 书名 / {chapter}
                    // 章节标题 / {no} 章节号（当前/总）；纯文本原样显示。内容恒显。
                    let no = format!("{}/{}", self.state.chapter_idx + 1, self.state.toc.len());
                    let prefix = settings
                        .status_bar_prefix
                        .replace("{book}", &truncate(&book.book_name, 10))
                        .replace("{chapter}", &truncate(&title, 10))
                        .replace("{no}", &no);
                    format!("{} | {}", prefix, truncate(&line_text, 40))
                }
            }
            (Some(book), true) => truncate(&book.book_name, 60),
            _ => "W-Reader".to_owned(),
        };
        // 隐藏内容文字时（原版 HideOrShowTextAction，Ctrl+Alt+Minus 切换）只显示「W-Reader」。
        if self.state.hide_status_text {
            text = "W-Reader".to_owned();
        }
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
        let item = StatusItem {
            text,
            tooltip: Some(truncate(&tooltip, 1000)),
            // 菜单非空时宿主忽略 command；仅菜单设置失败时作为点击兜底。
            command: Some("chapter-list".into()),
        };
        if let Err(e) = host::set_status_item_menu(STATUS_ID, &item, &self.status_bar_menu()) {
            host::log(LogLevel::Warn, &format!("status bar menu: {e}"));
            host::set_status_item(STATUS_ID, &item);
        }
    }

    /// 状态栏点击菜单：对齐原版 `wreader.group.statusBar` 动作组的四段结构
    /// （plugin.xml），动作文案取原版 action text。原版「听书、暂停听书」
    /// 本版为阅读页工具栏按钮（不入本菜单）；「改变字体颜色」有工具栏取色
    /// 按钮；「🎙 TTS 预设」为本版新增项（原版状态栏组没有，按用户要求加入，
    /// 打开 TTS 预设弹窗）。「隐藏/显示文字」（原版 HideTextAction）本版已
    /// 实现（Ctrl+Alt+Minus），label 随当前状态在「隐藏文字/显示文字」间切换。
    /// 原版动作图标（AllIcons / WReaderIcons SVG）无法用于本平台菜单 API——
    /// `status-menu-action` 只有文本字段（wit/host.wit，锁定版与最新版均无
    /// icon），故 label 以与原版图标大致对应的 Unicode 符号作前缀。
    fn status_bar_menu(&self) -> Vec<StatusMenuEntry> {
        vec![
            // 第一段：设置 / 书源 / 书架 / 帮助 / 信息
            StatusMenuEntry::action("⚙ 设置", "open-settings"),
            StatusMenuEntry::action("🌐 自定义书源规则(Beta)", "import-site-rules"),
            StatusMenuEntry::action("🎙 TTS 预设", "tts-presets"),
            StatusMenuEntry::action("📚 书架", "open-shelf"),
            StatusMenuEntry::action("⭐ 加入书架", "add-to-shelf"),
            StatusMenuEntry::action("❓ 帮助", "show-help"),
            StatusMenuEntry::action("📖 书籍信息", "show-book-info"),
            StatusMenuEntry::Separator,
            // 第二段：搜索 / 本地 / 目录 / 自动阅读
            StatusMenuEntry::action("🔍 搜索", "search"),
            StatusMenuEntry::action("📁 加载本地文件", "load-local"),
            StatusMenuEntry::action("📑 目录", "chapter-list"),
            // 原版 HideTextAction（眼睛图标）：label 随状态切换。
            StatusMenuEntry::action(
                if self.state.hide_status_text {
                    "👁 显示文字"
                } else {
                    "👁 隐藏文字"
                },
                "toggle-status-text",
            ),
            StatusMenuEntry::action("▶ 自动阅读", "toggle-auto-read"),
            StatusMenuEntry::Separator,
            // 第三段：章 / 行导航
            StatusMenuEntry::action("⏮ 上一章", "prev-chapter"),
            StatusMenuEntry::action("⏭ 下一章", "next-chapter"),
            StatusMenuEntry::action("↑ 上一行", "prev-page"),
            StatusMenuEntry::action("↓ 下一行", "next-page"),
            StatusMenuEntry::Separator,
            // 第四段：字体
            StatusMenuEntry::action("A- 字体缩小", "font-size-sub"),
            StatusMenuEntry::action("A+ 字体放大", "font-size-add"),
        ]
    }

}
