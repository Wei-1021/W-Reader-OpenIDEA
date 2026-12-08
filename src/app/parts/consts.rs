//! 共享常量：storage 键、视图/弹窗 id、内置书源（include_str）、状态栏与帮助文案。
//!
//! 叶模块（显式导入、不反向 glob）；帮助文案的快捷键段由清单生成，
//! 解析函数来自兄弟叶模块 [`super::util`]。

use super::util::{keymap_hints, MANIFEST};

/// 插件清单中声明的工具窗口视图 id。
pub const VIEW: &str = "reader";

pub const K_STATE: &str = "wreader:state";
pub const K_PROGRESS: &str = "wreader:progress";
pub const K_SHELF: &str = "wreader:shelf";
pub const K_SITES: &str = "wreader:sites";
pub const K_LOCALCFG: &str = "wreader:localcfg";

/// 弹窗视图 id（`plugin.toml` 的 `[[contributes.dialogs]]`）。
pub const DIALOG_SEARCH: &str = "search";
pub const DIALOG_TOC: &str = "toc";
pub const DIALOG_SHELF: &str = "shelf";
pub const DIALOG_LOCAL: &str = "load-local";
pub const DIALOG_SITE_RULES: &str = "site-rules";

/// 原版 CustomSiteRuleDialogNew.GUIDE_URL（规则教程 Wiki，percent-encoded）。
pub const SITE_RULES_GUIDE_URL: &str = "https://gitee.com/weizhanjie/w-reader/wikis/%E8%87%AA%E5%AE%9A%E4%B9%89%E4%B9%A6%E6%BA%90/%E8%87%AA%E5%AE%9A%E4%B9%89%E4%B9%A6%E6%BA%90%E8%A7%84%E5%88%99%E8%AF%B4%E6%98%8E";

/// 插件内置的书源规则（对应原版的
/// `resources/json/default-site-rule.json`）。
pub const BUILTIN_SITES: &str = include_str!("../../../assets/default-site-rule.json");

/// 状态栏条目 id（在 plugin.toml 中声明）。
pub const STATUS_ID: &str = "w-reader.line";

/// 帮助通知里的命令 → 中文标签（对齐原版 action text / 工具栏按钮名）。
const HELP_LABELS: &[(&str, &str)] = &[
    ("search", "搜索"),
    ("chapter-list", "目录"),
    ("prev-chapter", "上一章"),
    ("next-chapter", "下一章"),
    ("prev-page", "上一行(页)"),
    ("next-page", "下一行(页)"),
    ("load-local", "加载本地文件"),
    ("import-site-rules", "自定义书源规则"),
    ("add-to-shelf", "加入/移出书架"),
    ("toggle-status-text", "隐藏/显示状态栏文字"),
];

/// 工具栏 ❓ 帮助通知的正文。快捷键段由清单 `[[contributes.keymaps]]`
/// 声明生成（每行 3 项，跟随 plugin.toml 的 keymap 调整），其余为固定文案。
pub fn help_text() -> String {
    let mut items: Vec<String> = Vec::new();
    for (cmd, key) in keymap_hints(MANIFEST) {
        let label: &str = HELP_LABELS
            .iter()
            .find(|entry| entry.0 == cmd.as_str())
            .map(|entry| entry.1)
            .unwrap_or(cmd.as_str());
        items.push(format!("{key} {label}"));
    }
    let mut shortcut_lines: Vec<String> = Vec::new();
    if items.is_empty() {
        shortcut_lines.push("（清单未声明快捷键）".to_owned());
    } else {
        for chunk in items.chunks(3) {
            shortcut_lines.push(chunk.join(" \n "));
        }
    }
    format!(
        "W-Reader 快捷键：\n{}\n阅读区：↑/↓ 或 PageUp/PageDown 翻行/翻章，点击行跳转。\n工具栏：搜索 目录 听书 滚屏 字体± 上/下章 颜色 本地 设置 书源 书架 ★ 帮助 ℹ。",
        shortcut_lines.join("\n")
    )
}

/// 原版 `ConstUtil.WREADER_DEFAULT_SITE_MAP_KEY`。
pub const DEFAULT_GROUP: &str = "Default";

