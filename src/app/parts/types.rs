//! 会话与持久化数据结构（serde 形态对齐原版 Gson JSON）。
//!
//! 不 `use super::*`（叶模块，避免与 mod.rs 的 `pub use types::*` 成环），
//! 依赖一律显式导入。

use super::consts::{BUILTIN_SITES, DEFAULT_GROUP};
use crate::model::{BookInfo, TocEntry};
use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// 持久化数据结构
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PersistedState {
    pub book: Option<BookInfo>,
    pub site_id: String,
    pub toc: Vec<TocEntry>,
    pub chapter_idx: usize,
    pub chapter_title: String,
    pub lines: Vec<String>,
    /// 段落起始行下标（含 0，`html_to_lines_ex` 产出；阅读页据此分段流式
    /// 排版）。旧持久化数据缺省为空 → 回退按行块显示。
    #[serde(default)]
    pub para_starts: Vec<u32>,
    pub line: usize,
    /// 1 = 网络，2 = 本地
    pub data_load_type: u8,
    pub local_path: Option<String>,
    pub font_size: i32,
    /// 正文文字颜色（`#rrggbb`），来自工具栏取色器。
    #[serde(default)]
    pub font_color: Option<String>,
    /// 状态栏隐藏内容文字（原版 HideOrShowTextAction 的 cacheService.isHideText）：
    /// true 时状态栏只显示「W-Reader」，隐藏行号/内容；Ctrl+Alt+Minus 切换。
    /// 旧持久化数据缺省 false（显示）。
    #[serde(default)]
    pub hide_status_text: bool,
}

impl Default for PersistedState {
    fn default() -> Self {
        Self {
            book: None,
            site_id: String::new(),
            toc: Vec::new(),
            chapter_idx: 0,
            chapter_title: String::new(),
            lines: Vec::new(),
            para_starts: Vec::new(),
            line: 1,
            data_load_type: 1,
            local_path: None,
            font_size: 0,
            font_color: None,
            hide_status_text: false,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Progress {
    pub book_key: String,
    pub chapter_idx: usize,
    pub line: usize,
}

/// 听书（TTS）会话：运行时状态，不持久化（原版 `TtsService` 的对应物）。
/// `book_key + chapter_idx` 记录开始朗读时的章节；翻章时 `open_chapter`
/// 主动停止会话，页面侧的迟到 `tts-next` 以 `active` 为准被忽略。
#[derive(Clone, Debug, Default)]
pub struct TtsSession {
    /// 会话是否活动（页面据此显示听书按钮状态与是否继续播放）。
    pub active: bool,
    /// 清洗切块后的朗读文本段（每段 ≤ `engine::TTS_CHUNK_CHARS` 字）。
    pub chunks: Vec<String>,
    /// 当前已合成、页面正在播放的段下标。
    pub idx: usize,
    pub book_key: String,
    pub chapter_idx: usize,
}

/// 「加载本地文件」弹窗的四项配置（原版直接写 settings；SDK 无设置写入
/// API，改存 storage，读取时逐字段回落到 IDE 设置）。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct LocalCfg {
    #[serde(default)]
    pub charset: String,
    #[serde(default)]
    pub show_local_img: bool,
    #[serde(default)]
    pub txt_chapter_regex: String,
    #[serde(default)]
    pub content_rules: String,
}

/// 自定义书源分组存储（原版 `SiteRuleService` 两个 Map 的对应物），
/// storage 键 `wreader:sites`。
/// - `groups`：分组名 → 原始 JSON 数组字符串（编辑器内容，
///   对应原版 `customSiteRuleOriginalStrMap`）；`Default` 恒在，
///   内容为内置书源（原版从 `default-site-rule.json` 播种）。
/// - `selected`：当前生效分组（原版 `selectedCustomSiteRuleKey`，
///   由搜索弹窗的「书源分组」下拉切换）。
/// TTS 预设文案条目：预设名 + 全文（数据在 `assets/tts-presets.json`，
/// 原版 `SettingConstants.VOICE_STYLE_PRESETS`/`VOICE_DESC_PRESETS`）。
#[derive(Clone, Debug, Deserialize)]
pub struct TtsPreset {
    pub name: String,
    pub text: String,
}

/// TTS 预设文案分组：style = 风格指令预设、desc = 音色描述预设
/// （原版设置表单按模型切换两组，本版按声音风格方式切换）。
#[derive(Clone, Debug, Deserialize)]
pub struct TtsPresets {
    pub style: Vec<TtsPreset>,
    pub desc: Vec<TtsPreset>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SitesStore {
    #[serde(default)]
    pub groups: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    pub selected: String,
}

impl Default for SitesStore {
    fn default() -> Self {
        Self::seeded()
    }
}

impl SitesStore {
    /// 首次使用：`Default` 分组播种内置书源（原版 getSiteMap 的空表播种）。
    pub fn seeded() -> Self {
        let mut groups = std::collections::BTreeMap::new();
        groups.insert(DEFAULT_GROUP.to_owned(), BUILTIN_SITES.to_owned());
        Self { groups, selected: DEFAULT_GROUP.to_owned() }
    }

    /// 分组名列表：`Default` 置顶，其余按名称排序。
    pub fn group_names(&self) -> Vec<String> {
        let mut names = vec![DEFAULT_GROUP.to_owned()];
        names.extend(self.groups.keys().filter(|k| k.as_str() != DEFAULT_GROUP).cloned());
        names
    }
}


/// 书架 / 历史记录的一行（对应原版 `service.BookshelfService.BookshelfItem`）。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ShelfEntry {
    #[serde(default)]
    pub unique_key: String,
    /// 保存时所在的书源分组（原版 siteGroupKey；打开时按分组回查书源）。
    #[serde(default)]
    pub site_group: String,
    #[serde(default)]
    pub site_id: String,
    #[serde(default)]
    pub book_id: String,
    #[serde(default)]
    pub book_name: String,
    #[serde(default)]
    pub book_author: String,
    #[serde(default)]
    pub book_url: String,
    #[serde(default)]
    pub book_desc: String,
    #[serde(default)]
    pub chapter_idx: usize,
    #[serde(default)]
    pub chapter_title: String,
    #[serde(default)]
    pub line: usize,
    #[serde(default)]
    pub total_chapters: usize,
    #[serde(default)]
    pub data_load_type: u8,
    #[serde(default)]
    pub local_path: Option<String>,
    #[serde(default)]
    pub added_at: i64,
    #[serde(default)]
    pub last_read_at: i64,
    #[serde(default)]
    pub in_shelf: bool,
}
