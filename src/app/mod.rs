//! 阅读会话：状态机、持久化、命令与视图消息处理。在 OpenIDEA 宿主 API 上
//! 重写原版 `ReaderOrchestrator` + `SearchService` + `CacheService` +
//! `BookshelfService` 的组合。
//!
//! 持久化键（storage 能力）：
//! - `wreader:state`    — 书 / 目录 / 章节 / 行文本 / 字号 / 颜色
//!                        （书-章节-字号-颜色变化时写入）
//! - `wreader:progress` — `{bookKey, chapterIdx, line}`（行变化时写入，
//!                        这样自动翻行不会重写整章内容）
//! - `wreader:shelf`    — 书架条目
//! - `wreader:sites`    — 书源分组存储（`SitesStore` v2：分组名 → 规则 JSON）
//! - `wreader:localcfg` — 加载本地弹窗四项配置
//!
//! 文件布局（分片统一放在 `parts/` 子目录、经 `#[path]` 引入——只改文件
//! 位置、模块路径仍是 `app::*`）：
//! - 本文件：枢纽——`Session` 结构、子模块声明与 `pub use` 汇出
//! - `parts/consts` — 共享常量（storage 键、视图/弹窗 id、内置书源、文案）
//! - `parts/types` — 持久化数据结构（PersistedState / SitesStore / ShelfEntry…）
//! - `parts/persist` — impl Session：storage 读写与迁移、设置、基础辅助
//! - `parts/snapshot` — impl Session：`state_json` / `push_state` / `push_to`
//! - `parts/util` — 自由函数（`html_to_lines`、`book_key_of` 等）
//! - `parts/navigation` — 翻章 / 翻行 / 行跳转 / 字号（含正文分页循环）
//! - `parts/search` — 搜索、目录抓取（`fetch_toc`）、选书提交
//! - `parts/local` — 本地 TXT/EPUB 选文件加载与重载
//! - `parts/shelf` — 书架加入 / 移出 / 打开（跨分组回查书源）
//! - `parts/siterules` — 自定义书源分组（存储迁移、校验 / 保存 / 切换 / 导出）
//! - `parts/statusbar` — 状态栏条目
//! - `parts/tts` — 听书（TTS）会话：MiMo 合成调度与播放协议
//! - `parts/dialogs` — 六个弹窗的状态快照与 `open_dialog`
//! - `parts/commands` — `run_command` 分发
//! - `parts/messages` — 视图 / 弹窗消息（`handle_message` → 各 `handle_*_op`）
//! - `view` — 视图适配（`Views` trait 事件 → Session）
//! - `parts/tests` — 单元测试（`#[cfg(test)]`）
//!
//! 约定：`impl Session` 分片以 `use super::*` 继承本模块命名空间、跨文件
//! 内部方法 `pub(super)`；`consts`/`types`/`util` 为叶模块（显式导入、
//! 不反向 glob），经 `pub use` 汇出供全树与 `crate::app::*` 路径使用。

pub mod view;

use crate::engine;
use crate::loader::localfile::{self, LocalBook};
use crate::model::{BookInfo, Settings, SiteBean, TocEntry};
use crate::loader;
use crate::engine::script;
use crate::engine::urlutil::build_full_url;
use openidea_plugin::host;
use openidea_plugin::{Error, Invocation, LogLevel, NotificationLevel, StatusItem, StatusMenuEntry};
use serde_json::{Value, json};


// ---------------------------------------------------------------------------
// 会话
// ---------------------------------------------------------------------------

#[derive(Default)]
pub struct Session {
    /// 当前生效分组解析出的书源（原版 SearchDialog 的 siteBeanList）。
    pub sites: Vec<SiteBean>,
    /// 自定义书源分组存储（v2；旧版平铺数组在 load 时迁移进 Default）。
    pub sites_store: SitesStore,
    pub shelf: Vec<ShelfEntry>,
    pub state: PersistedState,
    /// 最近一次搜索结果（搜索弹窗按下标寻址）。
    pub search_results: Vec<BookInfo>,
    pub search_site: String,
    /// 搜索弹窗选中书籍后加载的目录（点章节才提交到阅读状态，原版语义）。
    pub pending_toc: Vec<TocEntry>,
    pub pending_book_idx: usize,
    /// 搜索/书次序号：页面据此重置本地选中行。
    search_seq: u64,
    book_seq: u64,
    pub auto_read: bool,
    pub auto_scroll: bool,
    /// 听书（TTS）会话（原版 TtsService；运行时状态，不持久化）。
    pub tts: TtsSession,
    /// 已加载的本地书（仅驻留内存；恢复时从 `local_path` 重新读取）。
    local: Option<LocalBook>,
    /// 最近一次发来消息的阅读视图 id：图标切换后活动视图会变（三个预设
    /// 视图见 [`consts::READER_VIEWS`]），`push_state` 据此推送状态。
    /// 仅运行时状态，不持久化——视图打开时的 `ready` 消息会重新记录。
    active_reader_view: Option<String>,
    /// 最近一次推送给阅读页的状态文本（错误等）。
    status: String,
    /// 各弹窗的状态行文本。
    search_status: String,
    toc_status: String,
    shelf_status: String,
    local_status: String,
    /// 自定义书源弹窗：编辑器内容序号（变化时页面整体替换 name/content）与状态行。
    site_rule_seq: u64,
    site_rule_status: String,
    loaded: bool,
}


// 分片汇出：子文件的 `use super::*` 与 crate 内路径（crate::app::VIEW 等）
// 都经这里取得 consts / types / util 的公开项。
pub use consts::*;
pub use types::*;
pub use util::*;

// 子模块：`impl Session` 按职责分片，文件统一放在 `parts/` 子目录下以作
// 区分（`#[path]` 只改文件位置，模块路径仍是 `app::*`）。各文件
// `use super::*` 继承本模块命名空间，跨文件内部方法以 `pub(super)` 可见。
// 前五个为共享叶/实现分片（consts/types/util 经上方 `pub use` 汇出）。
#[path = "parts/consts.rs"]
mod consts;
#[path = "parts/persist.rs"]
mod persist;
#[path = "parts/snapshot.rs"]
mod snapshot;
#[path = "parts/types.rs"]
mod types;
#[path = "parts/util.rs"]
mod util;
#[path = "parts/commands.rs"]
mod commands;
#[path = "parts/dialogs.rs"]
mod dialogs;
#[path = "parts/local.rs"]
mod local;
#[path = "parts/messages.rs"]
mod messages;
#[path = "parts/navigation.rs"]
mod navigation;
#[path = "parts/search.rs"]
mod search;
#[path = "parts/shelf.rs"]
mod shelf;
#[path = "parts/siterules.rs"]
mod siterules;
#[path = "parts/statusbar.rs"]
mod statusbar;
#[path = "parts/tts.rs"]
mod tts;

// MockHost 仅非 wasm 目标可用，测试只为宿主编译（同 lib.rs 说明）。
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "parts/tests.rs"]
mod tests;
