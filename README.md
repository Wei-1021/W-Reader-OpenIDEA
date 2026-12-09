# W-Reader for OpenIDEA

JetBrains IDEA 插件 **W-Reader**（`com.wei.wreader`，原版 0.5.6）的 OpenIDEA 重写版。
Rust → WebAssembly（`wasm32-wasip2`），运行于 OpenIDEA 沙箱。

在 IDE 里沉浸式阅读网络小说：搜索书籍、多书源切换、自定义书源规则、书架、目录导航、
分页阅读、自动阅读、本地 TXT/EPUB 加载，全部通过右侧工具窗口 + 快捷键操作。

## 构建

```sh
# 一次性：安装 CLI 与 wasm target
cargo install --locked --git https://github.com/l0ng-ai/openidea ide-host --bin openidea-plugin
rustup target add wasm32-wasip2

# 单元测试（SDK mock host，无需网络）
cargo test

# 构建 dist/plugin.wasm 并按安装时的规则校验整个包
openidea-plugin build .

# 加载到 IDE（然后 设置 › 插件 › Reload）
openidea-plugin link .
```

依赖：`openidea-plugin` SDK（git tag `v0.1.59`，plugin API 1.21）、`scraper`（CSS 选择器）、
`jsonpath-rust`、`regex`、`serde_json`、`encoding_rs`（GBK/Big5 解码）、`zip` + `quick-xml`（EPUB）。

## 功能对照（原版 → OpenIDEA 版）

| 原版功能 | OpenIDEA 实现 | 说明 |
|---|---|---|
| 搜索小说（alt NUMPAD7） | `search` 命令 / **search 弹窗**（`web/search.html`） | 对齐原版 SearchDialog：书源分组 + 选择书源（`名称(id)`）+ 关键字搜索，左「搜索结果」右「章节列表」分栏；点书加载章节、**点章节即打开该章**（选书不落阅读状态） |
| 书源规则引擎 | `src/engine/mod.rs` | SiteBean JSON 原样兼容，内置 8 个书源自 `assets/default-site-rule.json` |
| 目录（alt NUMPAD9） | `chapter-list` 命令 / **toc 弹窗**（`web/toc.html`） | 当前章高亮并滚入视野；点章节即加载（停自动阅读）；「刷新目录」网络重抓、本地提示无需刷新；HTML 与 JSON API 双路径 |
| 上/下一章（alt NUMPAD4/6） | `prev-chapter` / `next-chapter` | 网络与本地统一 |
| 上/下一行（alt NUMPAD8/2） | `prev-page` / `next-page` | 每行 = 一页（`singleLineChars`，默认 30 字符，UTF-16 计数与原版一致） |
| 侧边栏阅读窗口 | 右侧工具窗口 HTML 视图（`src/app/page.html`） | **顶部图标工具栏**（与原版一致，从左到右）：搜索 · 目录 · 听书 · 滚屏 ｜ 字体缩小 · 字体放大 · 上一章 · 下一章 ｜ 改变文字颜色 · 加载本地文件 · 设置 · 自定义书源规则 · 书架 · 加入书架 ｜ 帮助 · 书籍信息；图标为 `assets/icon/*.svg` 构建时内联（中灰描边，明暗主题均可读），含切换态（滚屏 play/stop、书架 空心/实心 ★）。工具窗口**常驻阅读内容**（对齐原版）：搜索/目录/书架/本地配置/自定义书源均由工具栏按钮弹出模态弹窗。**侧边栏图标切换**（移植原版「主图标风格」设置）：原版以单选按钮（默认/浅色/镂空）经 `WReaderToolWindowFactory` 切换工具窗口图标；本版图标同源（`assets/icon/mainIcon*.svg`），设置页下拉选择后经三个视图 + `when` + `set_context` 即时换图——实现为三个 `[[contributes.views]]`（每图标一个视图）各带 `when` 子句测试上下文键 `plugin.wei1021.w-reader.icon`，插件按设置值经 `host::set_context` 写入并订阅 `settings-changed` 即时刷新；三个视图渲染同一阅读页 |
| 状态栏 widget | 状态栏项 `w-reader.line` | 当前行内容**恒显**：`showLineNum` 开时 `行/总 | 内容`（原版 ReaderStatusBarWidget 格式），关时 `<statusBarPrefix 模板> | 内容`（默认 `{book}·{chapter}`，占位符 {book} 书名 / {chapter} 章节 / {no} 章节号(当前/总)，纯文本原样显示）；点击弹菜单（对齐原版 `wreader.group.statusBar` 动作组四段结构，17 项；原版「隐藏/显示文字」已恢复为 `toggle-status-text`（**Ctrl+Alt+Minus** 切换：隐藏时只显示「W-Reader」，持久化），「听书/暂停听书/改变字体颜色」本版无对应仍省略；`open-settings`/`show-help` 为新增命令）。菜单 label 带与原版图标大致对应的 **Unicode 符号前缀**（⚙🌐📚⭐❓📖🔍📁📑👁▶⏮⏭↑↓A-/A+，👁 项随状态在「隐藏文字/显示文字」间切换）——平台菜单 API（`status-menu-action`）无 icon 字段，SVG 图标不可用 |
| 书架 + 阅读进度 | `open-shelf` 命令 / **shelf 弹窗**（`web/shelf.html`）+ `add-to-shelf` | 弹窗对齐原版 BookshelfPanel：`【书源】书名 - 作者 [进度]` 列表（仅书架项）+ 打开阅读/移出书架/刷新 + 共N本；移出经确认后**转为历史保留**（原版 removeFromShelf）；storage 持久化，重启恢复章节与行号；**阅读即入历史**（`in_shelf=false`），非书架历史按 `last_read_at` 裁至上限 50（对齐原版 `trimHistory`） |
| 自动阅读 | 视图内定时器 + `toggle-auto-read` | 每 `autoReadSeconds` 秒前进一行，章末按 `autoReadNextChapter` 自动翻章 |
| 自动滚屏 | `toggle-auto-scroll` | 页面侧 rAF 滚动，速度 `autoScrollSpeed`（% 可视区/秒，默认 20，0 = 停），到底自动停 |
| 加载本地 TXT/EPUB（alt ADD） | `load-local` 命令 / **load-local 弹窗**（`web/load-local.html`） | 先弹配置窗（对齐原版：文件编码 字符集/仅EPUB显示图片、TXT 章节正则、文本内容规则 + ? 帮助），OK 后 `pick_file` 选文件 → `fs.read:~` / `project.read` 读取；字符集/图片开关改动即存（`wreader:localcfg`，SDK 无设置写入 API）；TXT 按 charset（默认 GBK）解码 + 章节正则；EPUB 解 zip/OPF/NCX/nav，开图片时包内图内嵌 data URI |
| 自定义书源（alt DECIMAL） | `import-site-rules` / `export-site-rules` 命令 + **site-rules 弹窗**（`web/site-rules.html`） | 对齐原版 CustomSiteRuleDialogNew 独立窗口：左「分组列表」+ 添加/删除/重置，右 分组名称 + CodeMirror 代码编辑器（行号/JSON 高亮/纠错 lint/代码折叠/语法 ✓✗ 标记/撤销/Ctrl+F 搜索；绑定 IDE 快捷键 Ctrl+Alt+L 格式化、Ctrl+Shift+-/= 全部折叠/展开）+ 提示 + 规则教程/格式化/校验/保存；**分组存储**（`wreader:sites` v2：分组名 → 原始规则 JSON，`Default` 播种内置，selected 为生效分组，搜索弹窗分组下拉可切换）；校验对齐原版 `parseCustomSiteRule`（空串/`[`/`]` 括号 + 行列语法 + 逐元素 SiteBean），保存经「确定保存？」确认；**Legado 粘贴保存自动转换**为 SiteBean 数组；`export-site-rules` 复制生效分组 JSON |
| Legado 导入 | 同上（自动识别） | 纯数据变换：`{{key}}` 模板、`@css:`/JSONPath/Default 语法、`##正则##替换` 后缀；XPath/复杂 JS 警告跳过 |
| AI 生成书源 | 未实现 | 需自备 LLM Key + agent 循环，见下方「与原版的差异」 |
| 书籍信息 | `show-book-info` | 通知气泡 |
| 字体加/减 | `font-size-add` / `font-size-sub` | 10–40px，持久化 |
| 改变文字颜色 | 视图 `color{hex}` 消息 | 工具栏调色板选色，应用于正文与章节标题，持久化（`fontColor`） |
| 设置页 | `settings-{reading,tts,sites}.schema.json` 三个子页 | **拆分为三个子页**（API 1.3 多页设置）：**阅读**（【显示】字号/行高〔滑块〕、显示行号、状态栏前缀〔模板，`when` 仅在关闭行号时显示〕、单行最大字数〔输入框·限 10–500〕；【自动阅读与滚屏】间隔〔输入框·限 1–300〕、自动翻章、滚屏速率〔下拉·存枚举值、`enumOptions` 显原版文案〕；【界面】主图标风格〔**分段按钮**，`enumOptions` 各项带 SVG 图标预览〕）+ **听书（TTS）**（听书引擎下拉〔Edge/MiMo〕、Edge 音色〔23 项中文，`enumOptions` 显昵称〕/ MiMo 音色——两者经 `when` 按引擎条件显示；密钥区自动附页底）+ **书源与本地文件**（首选书源/明文 HTTP 主机/字符集/内容规则/TXT 章节正则）。控件与条件显示用 API 1.21（`engines ^1.21`）；滚屏速率改存枚举值（"20"），旧 label 值仍识别 |
| 快捷键 | plugin.toml `[[contributes.keymaps]]` | Ctrl+Alt+7/9/4/6/8/2、Ctrl+Alt+Equal/Period/0，可在按键映射中改；工具栏按钮的快捷键提示（`__KEY_<命令>__` 占位符）渲染时从清单注入，❓ 帮助通知的快捷键列表（`help_text()`，每行 3 项）同样由清单生成——改 keymaps 后重新 build 即跟随更新 |
| Tools 菜单 / 编辑器右键 | plugin.toml `menus` | 搜索、书架、目录、本地加载、导入书源、自动阅读 |
| 听书 TTS（Edge/MiMo） | **双引擎已实现** | 移植原版非流式分支：章标题+正文清洗后按 200 字自然边界切块，插件逐块合成（**Edge**：WebSocket + MP3，免费无密钥，中文音色 23 项；**MiMo**（默认）：HTTP API + PCM16，需 secrets 密钥），推 base64 给阅读页用 HTML5 Audio 顺序播放（格式嗅探）。**预取流水线**（对齐原版 `NonStreamTTSPlayer` 预合成队列）：播至 70% 提前请求下一块、缓冲连播消除块间停顿；**暂停/恢复**按钮（纯页面侧，原版 PauseTTSAction）；开始/播完通知；tooltip 显示播放进度。引擎与音色在设置 › 插件 › W-Reader › 听书页选择 |
| 编辑器提示气泡 / 代码注释块 | **无法实现** | 无 HintManager 等价物；注释块需写编辑器，可用 `editor.write` 但会改动用户文件，未做 |
| `<java>`/反射脚本规则、Janino | **无法实现** | WASM 内不能编译/反射 Java；识别后报「Java 脚本规则（\<java\>）暂不支持，请改用 @js:」 |
| `@js:` / `<js>` 脚本规则 | **已实现**（`src/engine/script.rs`） | boa 引擎（WASM 纯 Rust）+ Rhino 宿主垫片：DOM（`selectFirst`/`attr`/`text`/`html`）、`urlUtil.getFullURL`、`String.matches` 全匹配 polyfill；覆盖搜索/目录/正文 URL、`urlDataHandleRule`、批量章节 URL、`contentHandleRule`、两个分页脚本共 9 类调用点。已知差异：无 Rhino 5s 超时（死循环依赖宿主任务预算兜底） |
| 目录/正文分页（`nextListMainUrl`/`nextContentUrl`） | **已实现** | 脚本分页对齐原版 `loadNextListMain`/`NextContentLoadTask`（visited 防环、50 页上限）；**扩展**：非脚本的非空规则按「下一页链接 CSS 选择器」执行（Legado `nextTocUrl`/`nextContentUrl` 映射用） |

## 架构

```
plugin.toml            清单：19 命令、10 快捷键、阅读视图 ×3（图标切换的预设，
                       when 子句按上下文键显隐）、5 个弹窗（dialogs）、
                       状态栏、设置、能力声明
settings-reading.schema.json   设置子页「阅读」（声明式，无代码；1.21 控件）
settings-tts.schema.json       设置子页「听书（TTS）」
settings-sites.schema.json     设置子页「书源与本地文件」
assets/
  default-site-rule.json   内置 8 个书源（原版资源原样移植）
web/                  弹窗页面（package 静态文件，iframe 沙箱，无网络）
  common.css / common.js   共享样式与 openidea.postMessage 桥（ready 握手）
  vendor/codemirror.js     CodeMirror 6 单文件捆绑（书源规则编辑器；由
                           tools/codemirror 生成、已入库，见其 README）
  search.html        搜索小说弹窗（原版 SearchDialog，含书源分组下拉）
  toc.html           目录弹窗（原版 showBookDirectory）
  shelf.html         书架弹窗（原版 BookshelfPanel）
  load-local.html    加载本地文件配置弹窗（原版 LoadLocalFileAction）
  site-rules.html    自定义书源弹窗（原版 CustomSiteRuleDialogNew：分组列表 +
                     CodeMirror 代码编辑器 + 规则教程/格式化/校验/保存）
tools/codemirror/     CodeMirror 捆绑工具（package.json/entry.js/build.mjs，
                      仅升级 CodeMirror 时用 npm 重跑；node_modules 不入库）
src/
  lib.rs        Plugin + Views 入口（register_plugin!(WReader, views)）
  model.rs      SiteBean/BookInfo/ChapterInfo/Settings — serde 对齐原版 Gson JSON
  app/          阅读应用层（`impl Session` 按职责分片，分片在 `parts/` 子目录、
                `#[path]` 引入；子文件 `use super::*`
                继承 mod.rs 命名空间，跨文件内部方法 `pub(super)`）
    mod.rs      枢纽（~130 行）：Session 结构、子模块声明（#[path] 指向
                parts/）、consts/types/util 的 pub use 汇出
    parts/consts.rs  共享常量：storage 键、视图/弹窗 id、内置书源、文案
    parts/types.rs   持久化数据结构（PersistedState/SitesStore/ShelfEntry…）
    parts/persist.rs impl Session：storage 读写与迁移、设置、基础辅助
    parts/snapshot.rs impl Session：state_json/push_state/push_to
    parts/util.rs    自由函数（html_to_lines、book_key_of、now_secs…）
    parts/navigation.rs  翻章/翻行/行跳转/字号（含正文 nextContentUrl 分页循环）
    parts/search.rs   搜索、fetch_toc 目录抓取、选书提交 commit_pending_chapter
    parts/local.rs    本地 TXT/EPUB 选文件加载与重载
    parts/shelf.rs    书架加入/移出/打开（site_group 跨分组回查）
    parts/siterules.rs 书源分组：存储 v2 迁移、切换、校验/保存/删除/导出
    parts/statusbar.rs 状态栏条目
    parts/dialogs.rs  五弹窗 *_state_json 快照 + open_dialog
    parts/commands.rs run_command 分发（id 对齐 plugin.toml）
    parts/messages.rs handle_message 按 view id → 各 handle_*_op
    view.rs     Views trait 适配（视图 id 校验 + 事件路由）
    parts/tests.rs    单元测试（mod.rs `#[cfg(test)] #[path = "parts/tests.rs"] mod tests;`）
    page.html   阅读器 UI（常驻正文，无面板）：工具栏按钮发 {op:"dialog"} 打开弹窗
  engine/       SiteBean 规则引擎（mod.rs 为枢纽，`pub use` 汇出、外部路径不变）
    parts/search.rs   搜索 URL（buildSearchUrl）与搜索结果解析（HTML/JSON）
    parts/toc.rs      目录 URL 与章节列表解析（HTML/JSON 双路径 + 分页取页）
    parts/content.rs  正文提取/清洗/handleContent、文本工具（实体解码、UTF-16 切行）、
                contentRegexList 与 s/// 内容规则、下一页链接选择器
                （移植 SearchService/ContentParser/ContentFormatter）
    parts/eval.rs     求值原语：JSONPath、CSS 选择器拆解、标量格式化、request_for
    script.rs   @js:/<js> 脚本执行：boa 引擎 + Rhino 宿主垫片（DOM 句柄、
                urlUtil、String.matches polyfill、变量注入、数组结果）
    legado.rs   Legado→SiteBean 转换器（模板/选择器/Default 语法/正则后缀，
                XPath 与复杂 JS 警告降级）
    template.rs ${...} 模板引擎（含四则运算，移植 StringTemplateEngine）
    httpcfg.rs  请求配置串解析（单引号 JSON 容错，移植 HttpRequestConfigParser）
    urlutil.rs  相对 URL 补全（移植 UrlUtil.buildFullURL）
  loader/       内容加载（mod.rs 为枢纽，pub use 汇出）
    parts/http.rs     抓取执行：请求配置 → host::fetch → UA/超时 → 3 次重试
    parts/charset.rs  响应体解码与编码嗅探（BOM→头→meta→UTF-8→GBK）+ 其测试
    localfile.rs  TXT（charset 解码 + 章节正则）与 EPUB（zip→OPF→spine→NCX/nav，
                showLocalImg 时包内图内嵌 data URI）
docs/original-spec.md   原版源码逐字段规格（重写依据）
```

### 持久化（storage，五键）

| 键 | 内容 | 写入时机 |
|---|---|---|
| `wreader:state` | 书/目录/章节/行文本/段落下标(paraStarts)/字号/颜色/本地路径 | 开书、翻章、改字号 |
| `wreader:progress` | `{bookKey, chapterIdx, line}` | 行变化（自动阅读不重写整章） |
| `wreader:shelf` | 书架条目数组 | 加入/移出、进度同步 |
| `wreader:sites` | **分组存储 v2** `{groups:{分组名:规则JSON},selected}`；旧平铺数组加载时迁移合并进 `Default` | 分组保存/删除/切换时 |
| `wreader:localcfg` | 本地文件四项配置（charset/图片/章节正则/内容规则） | 弹窗改动即写、OK 时写；读取时缺失字段回落 IDE 设置 |

### 视图消息协议（页面 ↔ 插件）

消息按**来源 view id** 路由（三个预设阅读视图 `reader`/`reader-bleak`/`reader-hollow`
之一，或五个弹窗之一）。阅读页记录最近发来消息的视图，`push_state` 推给它而非写死主视图。

阅读页（三个预设视图任一）→ 插件：`ready` / `dialog{name}`（search/toc/shelf/load-local/site-rules
打开弹窗）/ `goto-line{n}` / `next-line{auto}` / `prev-line` / `next|prev-chapter` /
`font{dir,delta}` / `auto-read{on}` / `auto-scroll{on}` / `shelf-add` / `clear-status` /
`listen`（听书开始/停止切换）/ `tts-next`（请求合成下一块：播至 70% 预取或播完兜底）/
`tts-stop`（播放异常兜底）/ `tts-finished`（末块播完，会话结束并通知）/
`settings`（打开 IDE 设置）/
`color{hex}`（文字颜色，持久化）/ `help`（快捷键说明）/ `book-info`。

search 弹窗：`ready` / `group{key}`（切换生效书源分组）/ `search{site,keyword}` /
`select-book{index}`（只抓目录到 pending）/ `select-chapter{index}`（提交书 + 目录并打开该章）。
toc 弹窗：`ready` / `select{index}`（加载该章，停自动阅读）/ `refresh`（网络重抓，本地提示）。
shelf 弹窗：`ready` / `refresh` / `open{key}` / `remove{key}`（confirm 后转历史）。
load-local 弹窗：`ready` / `cfg{charset?,showLocalImg?}`（改动即持久化）/
`ok{charset,showLocalImg,regex,rules}`（保存 → `pick_file` → 加载）。
site-rules 弹窗：`ready` / `select{key}`（回显分组内容）/ `add`（宿主输入框问名，保存才入组）/
`delete{key}`（Default 保护 + confirm）/ `reset` / `format{name,content}`（pretty-print）/
`verify{name,content}`（只报结果）/ `save{name,content}`（校验 → 「确定保存？」→ 落盘，
Legado 自动转换并回显）/ `guide`（打开原版 Wiki）。

插件 → 页面：各自完整 `state` 快照（`post_view_message(view_id, …)`）；听书会话活动中
另推 `tts-audio{idx,total,data}`（base64 PCM16/24kHz/单声道/小端），阅读页组装 WAV 头
交 HTML5 Audio 播放；弹窗页加载先发
`ready` 握手，关闭产生 `closed` 事件。弹窗由 `host::reveal_view(id)` 打开（API 1.18
`[[contributes.dialogs]]`），页面用 `openidea.dialog.close()` 关闭。

### 权限

| 能力 | 用途 |
|---|---|
| `storage`（必需） | 书架、进度、自定义书源 |
| `net:ask` | HTTPS 书源：首次访问弹窗逐站授权 |
| `net:<host>` | 听书 MiMo API（api.xiaomimimo.com，HTTPS）+ Edge TTS（eastasia.api.speech.microsoft.com，wss） |
| `net.http:<host>` | 内置 4 个纯 HTTP 书源（xbiqugu/badaoge/lianjianxsw/yuedu） |
| `net.http:setting:customHttpHost` | 自定义明文 HTTP 书源：在设置里填主机并批准 |
| `fs.read:~` | 读取用户目录下的本地 TXT/EPUB |
| `project.read` | 读取项目内的书籍文件 |
| `editor.read` / `clipboard` | 预留（编辑器行显示 / 复制书源 JSON） |
| `events`（可选） | 订阅设置变更：侧边栏图标切换即时生效；被拒时降级为重启 IDE 后生效 |
| `secrets`（可选） | 听书 MiMo API Key：`[[contributes.secrets]]` 声明、OS keychain 存储，请求头 `{{secret:…}}` 占位由宿主展开，插件不可读明文 |

网络请求均在命令/视图事件中以 `begin_task` 包裹（预算 5s → 60s）；响应上限 16 MiB，
重定向逐跳校验能力。

## 与原版的差异（必读）

1. **TTS 听书：MiMo 与 Edge 双引擎已移植**：SDK 没有音频输出 API，播放改由
   **阅读页 webview 承担**（HTML5 Audio，格式嗅探 WAV/MP3/裸 PCM）。
   - **MiMo**（HTTP，默认引擎——已实机验证）：合成 PCM16（24kHz/单声道/小端，
     对齐原版 `PCMStreamPlayer` 约定——其 `BIG_ENDIAN` 常量值为 false），页面组装
     WAV 头播放。API Key 与原版同级安全：经平台 **secrets 机制**存 OS keychain
     （设置 › 插件 › W-Reader 的密码框），请求头以 `{{secret:mimo-api-key}}` 占位、
     宿主发送时展开——插件代码永不可读明文（原版存 PasswordSafe）。
   - **Edge**（WebSocket，免费无密钥）：移植原版 `tts/edge` 协议（eastasia 端点、
     UA/Origin 校验、speech.config + SSML、turn.start/turn.end、MP3 流），中文音色
     23 项（全量 300+ 超出设置 enum 上限，仅收录中文；默认引擎原版为 edge，本版
     暂以已验证的 mimo 为默认）。与原版差异：每块文本独立连接（原版一连接复用
     5 段）、时间戳用干净 UTC、SSML 内容做 XML 转义（原版未转义）。
   - 共同差异：无后台合成线程（WASM 单线程、宿主调用同步），改为**页面驱动的
     逐块流水线**（预取：播至 70% 请求下一块）；暂停/恢复已实现（原版
     PauseTTSAction）；**风格标签/语速音量/voicedesign/voiceclone/流式模式未移植**。
2. **`<java>` 脚本规则不可实现**：WASM 内不能编译/反射 Java（Janino/MethodExecutor），
   遇到 `<java>` 报明确错误引导改写为 `@js:`。`@js:`/`<js>` 已由 boa 引擎全量支持
   （见 `src/engine/script.rs`）；与原版 Rhino 的差异：无 5s 执行超时（死循环依赖宿主任务
   预算兜底）、Java 互操作仅提供常用 polyfill（`String.matches`、`urlUtil`）而非完整 LiveConnect。
3. **AI 生成书源未实现**：需要 LLM 密钥管理与完整 agent 循环，v1 未做。
   **Legado 导入已实现**（自动识别，见 `src/engine/legado.rs`）：XPath 与含 Legado 专用变量
   （`java.*`、`result`/`src` 等）的复杂 JS 规则会警告跳过；Default 语法尽力转 CSS，
   位置参数（`.1+`）与文本过滤降级警告。
4. **弹窗对齐原版，但由 SDK dialogs 承载**：搜索/目录/书架/加载本地配置/自定义书源五个交互均为
   模态弹窗（`[[contributes.dialogs]]` + `web/*.html`，API 1.18），布局与流程对照原版
   截图与源码实现。剩余差异：平台 Dialog 只有标题栏关闭（无 OK/Cancel 按钮行），各页
   在内容底部自绘 OK/Cancel 视觉对齐；原版「书源分组」在本版数据模型中只有一组
   （分组未实现，下拉固定 Default）；弹窗字段改动写 storage（`wreader:localcfg`），
   IDE 设置页值仅作首次默认。文件选择用 `pick_file`，移出书架确认用 `host::confirm`。
5. **正则引擎为 Rust `regex` 而非 Java 正则**：不支持 lookaround、backreference；
   内置书源的规则均兼容。Java 的 `\p{Zs}` 等写法请改写。
6. **切行按 UTF-16 code unit**（与 Java `String.length()` 一致），代理对不切半；
   过长段落切块**均衡分配**（k=⌈n/max⌉ 块、大小至多差 1）——原版等长切会在
   段尾留短尾块（40 字 → 30+10），各行字数差异过大，状态栏/高亮宽度跳变。
7. **显示行为**：原版侧边栏显示整章 HTML、状态栏显示单行；本版按**段落流式排版**
   —— `html_to_lines_ex` 记录段落起始行（`paraStarts`），段内行内回填、按容器
   宽度自然换行（宽侧栏不再右侧留白），段间留距；行导航/高亮/点击跳转仍按
   `singleLineChars` 逻辑行（高亮跨行连续），旧持久化数据回退按行块显示，
   状态栏 `showLineNum` 时显示 `行/总|当前行内容`。原版另有显示模式切换
   （`displayType`：侧边栏 ↔ 底部状态栏互斥，状态栏模式下底部单行为唯一阅读面，
   含点击弹出菜单与隐藏文字）；**本版未实现模式切换**——工具窗口恒为阅读面，
   状态栏项为进度指示 + 点击菜单（菜单已对齐原版动作组，见功能对照表）。
8. 书架历史条目上限 50（仅非 `in_shelf` 项按 `last_read_at` 裁剪）、`dataLoadType`
   恢复、进度写入时机（行变化即写 progress）与原版一致；
   分组书源已按原版实现（`wreader:sites` v2 分组存储，`Default` 播种内置、
   搜索弹窗分组下拉切换生效组），旧版平铺数组在加载时迁移合并进 `Default`；
   书架条目新增 `site_group` 字段按组回查书源（旧条目缺省回落 site_id），
   `unique_key` 仍固定用 `Default:` 前缀（组名不进 key，避免同书跨组重复条目）。
9. **分页扩展**：原版 `nextListMainUrl`/`nextContentUrl` 仅接受脚本；本版额外接受
   CSS 选择器（取首个匹配的 `href` 作为下一页），用于承载 Legado 的 `nextTocUrl`/
   `nextContentUrl` 映射。分页循环带 visited 防环与 50 页上限，页间无 1s 间隔
   （WASM 无 sleep，靠网络往返自然节流）。
10. **`contentHandleRule` 首次接入**：原版 `handleContent` 的脚本阶段此前被跳过，
    练剑小说（base64 正文）会乱码；现按原版顺序执行（脚本 → 格式化/`contentRegexList`）。
11. **侧边栏图标切换为移植原版「主图标风格」**：原版单选按钮（默认/浅色/镂空，
    `SettingConstants.ICON_STYLE_NAMES`）经 `WReaderIcons.getMainIcon` → `WReaderToolWindowFactory`
    切换工具窗口图标；本版以设置页下拉（选项文案同源）+ 三个 `[[contributes.views]]` 的 `when`
    子句 + `host::set_context` 上下文键实现即时切换（平台无单选控件，以下为下拉；详见功能对照表「侧边栏阅读窗口」行）。
    已知边界：切换后原工具窗口关闭、新窗口不自动打开（需点击侧边栏新按钮；
    插件代码从不 reveal 阅读视图，无竞态可言）；面板尺寸/钉住状态按窗口 id 各自记忆；
    `events` 能力被拒时改动需重启 IDE 生效；多窗口各自生效（每窗口的插件实例
    独立处理设置变更），未经多窗口实测。

## 测试

`cargo test` — 119 个单元测试，覆盖：模板引擎、HTTP 配置解析、URL 补全、
CSS/JSONPath 规则求值、正文清洗与切行、`s///` 规则、TXT 章节切分、GBK 解码、
EPUB 全链路（内存构造 zip → OPF → NCX → 章节，含 showLocalImg data URI 嵌入）、
状态机（搜索→开书→翻章→行导航→自动阅读翻章）、书架持久化与重启恢复、
视图渲染与消息协议、状态栏行内容、
**JS 脚本引擎**（变量注入/DOM 垫片/练剑 base64 解码/内置分页脚本/`String.matches`）、
**目录与正文分页**（CSS 选择器多页抓取）、**Legado 转换**（JSON API/HTML CSS/POST
搜索/Default 语法/正则后缀/XPath 警告）、**书架历史创建与 50 条裁剪**、
**五弹窗流程**（命令 reveal、搜索选书→点章节提交、目录点章停自动阅读/本地刷新、
书架仅列书架项/移出转历史/confirm、本地配置 cfg 即存 + ok 选文件加载）、
**自定义书源分组**（旧平铺存储迁移合并、弹窗增删选/校验/格式化/保存确认、
Legado 保存转换回显、搜索弹窗分组切换生效书源、跨分组回查书源与书架显示）、
**侧边栏图标切换**（激活/设置变更事件按设置写上下文键、非法值回落默认、
`push_state` 跟随活动阅读视图）。
全部经 SDK `MockHost`（能力校验、fetch 桩、storage、状态栏、设置、reveal、
view_messages、answer_next_prompt）运行。
`openidea-plugin build .` 负责 wasm 构建与整包校验（dist/plugin.wasm）。

## 目录

```
w-reader-openidea/
├── archive/                归档（未用图标、原版 pluginIcon.svg、旧打包 zip）
└── w-reader-plugin/        ← 本插件包（plugin.toml 在此）
    ├── plugin.toml / Cargo.toml
    ├── settings-reading.schema.json     设置子页 ×3（阅读/听书/书源与本地文件）
    ├── settings-tts.schema.json
    ├── settings-sites.schema.json
    ├── assets/
    │   ├── default-site-rule.json      内置 8 个书源
    │   └── icon/*.svg                  46 个 SVG（工具栏图标 + mainIcon 系列
    │                                   预设图标/插件图标明暗变体）
    ├── docs/
    │   ├── original-spec.md            原版规格说明（65 KB，逐字段）
    │   └── screenshots/*.png           功能截图
    ├── web/                            五个弹窗页面（common.css/js + 5 个 html）
    │   └── vendor/codemirror.js        CodeMirror 6 捆绑（书源规则编辑器，已入库）
    ├── tools/codemirror/               CodeMirror 捆绑工具（npm/esbuild，仅升级时用）
    ├── dist/plugin.wasm                构建产物（openidea-plugin build）
    └── src/                            Rust 源码 + page.html
```

原版 Java 源码不在本仓库内（分析依据见 `docs/original-spec.md`；
原版仓库 [Wei-1021/w-reader](https://github.com/Wei-1021/w-reader)）。
