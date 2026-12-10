//! 共享常量：storage 键、视图/弹窗 id、内置书源（include_str）、状态栏与帮助文案。
//!
//! 叶模块（显式导入、不反向 glob）；帮助文案的快捷键段由清单生成，
//! 解析函数来自兄弟叶模块 [`super::util`]。

use super::util::{keymap_hints, MANIFEST};

/// 插件清单中声明的工具窗口视图 id。
pub const VIEW: &str = "reader";

/// 阅读工具窗口的另外两个预设视图 id：侧边栏图标切换功能为每个预设图标
/// 声明一个视图（`plugin.toml` 的三个 `[[contributes.views]]`），各自的
/// `when` 子句测试上下文键 `plugin.<插件id>.icon` 决定显示哪一个。
/// 三个视图渲染同一阅读页（`render_view`/`handle` 对它们一视同仁）。
pub const VIEW_BLEAK: &str = "reader-bleak";
pub const VIEW_HOLLOW: &str = "reader-hollow";

/// 全部阅读视图 id：`render`/`handle` 的准入判断与消息路由用。
pub const READER_VIEWS: [&str; 3] = [VIEW, VIEW_BLEAK, VIEW_HOLLOW];

/// 设置页的图标选择键（`settings.schema.json` 的 `icon` 属性，
/// `enum` 值与 [`ICON_CHOICES`] 一致）。
pub const SETTING_ICON: &str = "icon";

/// [`openidea_plugin::host::set_context`] 写入的上下文键；客户端全名为
/// `plugin.<插件id>.icon`，`plugin.toml` 的视图 `when` 子句测试它。
pub const CONTEXT_ICON: &str = "icon";

/// 预设图标选项：设置页下拉、`when` 子句比较值、上下文键值三者一致
/// （对齐原版 `SettingConstants.ICON_STYLE_NAMES`）。
pub const ICON_CHOICES: [&str; 3] = ["默认", "浅色", "镂空"];

/// 自动滚屏速率：旧 label → 每秒视口百分比（对齐原版
/// `SettingConstants.AUTO_SCROLL_SPEED_LABELS/OPTIONS`）。设置页现存枚举
/// 值（"20"，API 1.21 `enumOptions` 显示 label 文案），`Session::settings()`
/// 优先按值解析、再按旧 label 识别（迁移兼容）。
pub const AUTO_SCROLL_SPEEDS: [(&str, u32); 9] = [
    ("0 (关闭)", 0),
    ("5%/s (极慢)", 5),
    ("10%/s (慢速)", 10),
    ("15%/s (较慢)", 15),
    ("20%/s (适中)", 20),
    ("30%/s (较快)", 30),
    ("50%/s (快速)", 50),
    ("80%/s (很快)", 80),
    ("100%/s (极快)", 100),
];

/// 设置缺失或非法时回落的默认图标。
pub const ICON_DEFAULT: &str = "默认";

pub const K_STATE: &str = "wreader:state";
pub const K_PROGRESS: &str = "wreader:progress";
pub const K_SHELF: &str = "wreader:shelf";
pub const K_SITES: &str = "wreader:sites";
pub const K_LOCALCFG: &str = "wreader:localcfg";
/// TTS 预设覆盖文本：预设弹窗的选择结果（去首尾空白后非空 = 覆盖生效，
/// 空 = 跟随设置页值）。插件不能程序化写设置页值（SDK 设置接口只读），
/// 故覆盖独立存放，`mimo_description` 优先于设置页值读取。
pub const K_TTS_DESC: &str = "wreader:ttsdesc";

/// 弹窗视图 id（`plugin.toml` 的 `[[contributes.dialogs]]`）。
pub const DIALOG_SEARCH: &str = "search";
pub const DIALOG_TOC: &str = "toc";
pub const DIALOG_SHELF: &str = "shelf";
pub const DIALOG_LOCAL: &str = "load-local";
pub const DIALOG_SITE_RULES: &str = "site-rules";
pub const DIALOG_TTS_PRESETS: &str = "tts-presets";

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
        "W-Reader 快捷键：\n{}\n阅读区：↑/↓ 或 PageUp/PageDown 翻行/翻章，点击行跳转。\n工具栏：搜索 目录 听书 TTS预设 滚屏 字体± 上/下章 颜色 本地 设置 书源 书架 ★ 帮助 ℹ。\n右键正文区弹快捷菜单（听书/TTS 预设/搜索/目录/设置）。",
        shortcut_lines.join("\n")
    )
}

/// 原版 `ConstUtil.WREADER_DEFAULT_SITE_MAP_KEY`。
pub const DEFAULT_GROUP: &str = "Default";

