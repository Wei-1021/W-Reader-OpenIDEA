//! 共享常量：storage 键、视图/弹窗 id、内置书源（include_str）、状态栏与帮助文案。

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

/// 工具栏 ❓ 帮助通知的正文。
pub const HELP_TEXT: &str = "W-Reader 快捷键：\n\
    Alt+7 搜索 · Alt+9 目录 · Alt+4 上一章 · Alt+6 下一章\n\
    Alt+8 上一行(页) · Alt+2 下一行(页) · Alt+= 加载本地文件\n\
    Alt+. 自定义书源规则 · Alt+0 加入/移出书架\n\
    阅读区：↑/↓ 或 PageUp/PageDown 翻行/翻章，点击行跳转。\n\
    工具栏：搜索 目录 听书 滚屏 字体± 上/下章 颜色 本地 设置 书源 书架 ★ 帮助 ℹ。\n\
    提示：听书(TTS)与部分 @js 书源脚本在 OpenIDEA 沙箱中不可用，详见 README。";

/// 原版 `ConstUtil.WREADER_DEFAULT_SITE_MAP_KEY`。
pub const DEFAULT_GROUP: &str = "Default";

