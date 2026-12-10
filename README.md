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
| 侧边栏阅读窗口 | 右侧工具窗口 HTML 视图（`src/app/page.html`） | **顶部图标工具栏**（与原版一致，从左到右）：搜索 · 目录 · 听书 · **TTS 预设** · 滚屏 ｜ 字体缩小 · 字体放大 · 上一章 · 下一章 ｜ 改变文字颜色 · 加载本地文件 · 设置 · 自定义书源规则 · 书架 · 加入书架 ｜ 帮助 · 书籍信息；图标为 `assets/icon/*.svg` 构建时内联（中灰描边，明暗主题均可读），含切换态（滚屏 play/stop、书架 空心/实心 ★）。右键正文区弹**自定义快捷菜单**（听书/TTS 预设/搜索/目录/设置——平台无视图右键菜单 API，页面 HTML 实现，各项与工具栏同语义）。工具窗口**常驻阅读内容**（对齐原版）：搜索/目录/书架/本地配置/自定义书源均由工具栏按钮弹出模态弹窗。**侧边栏图标切换**（移植原版「主图标风格」设置）：原版以单选按钮（默认/浅色/镂空）经 `WReaderToolWindowFactory` 切换工具窗口图标；本版图标同源（`assets/icon/mainIcon*.svg`），设置页下拉选择后经三个视图 + `when` + `set_context` 即时换图——实现为三个 `[[contributes.views]]`（每图标一个视图）各带 `when` 子句测试上下文键 `plugin.wei1021.w-reader.icon`，插件按设置值经 `host::set_context` 写入并订阅 `settings-changed` 即时刷新；三个视图渲染同一阅读页 |
| 状态栏 widget | 状态栏项 `w-reader.line` | 当前行内容**恒显**：`showLineNum` 开时 `行/总 | 内容`（原版 ReaderStatusBarWidget 格式），关时 `<statusBarPrefix 模板> | 内容`（默认 `{book}·{chapter}`，占位符 {book} 书名 / {chapter} 章节 / {no} 章节号(当前/总)，纯文本原样显示）；点击弹菜单（对齐原版 `wreader.group.statusBar` 动作组四段结构，18 项——本版新增「🎙 TTS 预设」，原版动作组没有；原版「隐藏/显示文字」已恢复为 `toggle-status-text`（**Ctrl+Alt+Minus** 切换：隐藏时只显示「W-Reader」，持久化）；「听书/暂停听书」为工具栏按钮、「改变字体颜色」有工具栏取色，均不入菜单）。菜单 label 带与原版图标大致对应的 **Unicode 符号前缀**（⚙🌐🎙📚⭐❓📖🔍📁📑👁▶⏮⏭↑↓A-/A+，👁 项随状态在「隐藏文字/显示文字」间切换）——平台菜单 API（`status-menu-action`）无 icon 字段，SVG 图标不可用 |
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
| 设置页 | `settings-{reading,tts,sites,net}.schema.json` 四个子页 | **拆分为四个子页**（API 1.3 多页设置）：**阅读**（【显示】字号/行高〔滑块〕、显示行号、状态栏前缀〔模板，`when` 仅在关闭行号时显示〕、单行最大字数〔输入框·限 10–500〕；【自动阅读与滚屏】间隔〔输入框·限 1–300〕、自动翻章、滚屏速率〔下拉·存枚举值、`enumOptions` 显原版文案〕；【界面】主图标风格〔**分段按钮**，`enumOptions` 各项带 SVG 图标预览〕）+ **听书（TTS）**（听书引擎下拉〔Edge/MiMo〕、Edge 音色〔23 项中文，`enumOptions` 显昵称〕/ MiMo 音色——两者经 `when` 按引擎条件显示；密钥区自动附页底）+ **书源与本地文件**（首选书源/字符集/内容规则/TXT 章节正则）+ **网络授权**（**HTTP 授权位**×10/**HTTPS 授权位**×4——设置派生网络授权：填主机并应用即批准、每槽一个主机、改值即失效旧授权；HTTPS 另有被拒通知「去授权」按钮的不限量弹窗台账）。控件与条件显示用 API 1.21（`engines ^1.21`）；滚屏速率改存枚举值（"20"），旧 label 值仍识别 |
| 快捷键 | plugin.toml `[[contributes.keymaps]]` | Ctrl+Alt+7/9/4/6/8/2、Ctrl+Alt+Equal/Period/0，可在按键映射中改；工具栏按钮的快捷键提示（`__KEY_<命令>__` 占位符）渲染时从清单注入，❓ 帮助通知的快捷键列表（`help_text()`，每行 3 项）同样由清单生成——改 keymaps 后重新 build 即跟随更新 |
| Tools 菜单 / 编辑器右键 | plugin.toml `menus` | 搜索、书架、目录、本地加载、导入书源、自动阅读 |
| 听书 TTS（Edge/MiMo） | **双引擎已实现** | 移植原版非流式分支：章标题+正文清洗后按 200 字自然边界切块，插件逐块合成（**Edge**：WebSocket + MP3，免费无密钥，中文音色 23 项；**MiMo**（默认）：HTTP API + PCM16，需 secrets 密钥），推 base64 给阅读页用 HTML5 Audio 顺序播放（格式嗅探）。**预取流水线**（对齐原版 `NonStreamTTSPlayer` 预合成队列）：播至 70% 提前请求下一块、缓冲连播消除块间停顿；**暂停/恢复**按钮（纯页面侧，原版 PauseTTSAction）；开始/播完通知；tooltip 显示播放进度。引擎与音色在设置 › 插件 › W-Reader › 听书页选择；**风格/语速/音量（Edge）与风格标签/自然语言指令/音色设计（MiMo）也在该页配置**（阶段 2B，详见「与原版的差异」） |
| TTS 音色/描述预设 | 设置页预设下拉 / `tts-presets` 命令 / 音色设计缺描述时通知「选择预设」 | 设置页内嵌两个下拉（`mimoStylePreset` 风格指令 / `mimoDescPreset` 音色描述，按声音风格方式互斥显示，仅名字无预览，选中即生效）；预设弹窗（`web/tts-presets.html`）右侧为可编辑文本区（点击预设填充、可微调）：确定后写覆盖位 `wreader:ttsdesc`（空文本=清除），「清除覆盖」回落。描述解析三级：**弹窗覆盖 > 下拉预设 > 描述文本**（预设数据 `assets/tts-presets.json`，风格指令/音色描述各 15 条） |
| 编辑器提示气泡 / 代码注释块 | **无法实现** | 无 HintManager 等价物；注释块需写编辑器，可用 `editor.write` 但会改动用户文件，未做 |
| `<java>`/反射脚本规则、Janino | **无法实现** | WASM 内不能编译/反射 Java；识别后报「Java 脚本规则（\<java\>）暂不支持，请改用 @js:」 |
| `@js:` / `<js>` 脚本规则 | **已实现**（`src/engine/script.rs`） | boa 引擎（WASM 纯 Rust）+ Rhino 宿主垫片：DOM（`selectFirst`/`attr`/`text`/`html`）、`urlUtil.getFullURL`、`String.matches` 全匹配 polyfill；覆盖搜索/目录/正文 URL、`urlDataHandleRule`、批量章节 URL、`contentHandleRule`、两个分页脚本共 9 类调用点。已知差异：无 Rhino 5s 超时（死循环依赖宿主任务预算兜底） |
| 目录/正文分页（`nextListMainUrl`/`nextContentUrl`） | **已实现** | 脚本分页对齐原版 `loadNextListMain`/`NextContentLoadTask`（visited 防环、50 页上限）；**扩展**：非脚本的非空规则按「下一页链接 CSS 选择器」执行（Legado `nextTocUrl`/`nextContentUrl` 映射用） |

## 架构

```
plugin.toml            清单：21 命令、10 快捷键、阅读视图 ×3（图标切换的预设，
                       when 子句按上下文键显隐）、6 个弹窗（dialogs）、
                       状态栏、设置、能力声明
settings-reading.schema.json   设置子页「阅读」（声明式，无代码；1.21 控件）
settings-tts.schema.json       设置子页「听书（TTS）」（引擎/音色/风格/语速音量/音色设计）
settings-sites.schema.json     设置子页「书源与本地文件」
settings-net.schema.json       设置子页「网络授权」（HTTP/HTTPS 自助授权位）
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
    parts/dialogs.rs  六弹窗 *_state_json 快照 + open_dialog
    parts/commands.rs run_command 分发（id 对齐 plugin.toml）
    parts/messages.rs handle_message 按 view id → 各 handle_*_op
    view.rs     Views trait 适配（视图 id 校验 + 事件路由）
    parts/tests.rs    单元测试（mod.rs `#[cfg(test)] #[path = "parts/tests.rs"] mod tests;`）
    page.html   阅读器 UI（常驻正文，无面板）：工具栏按钮/右键快捷菜单发 {op:"dialog"} 打开弹窗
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

### 持久化（storage，六键）

| 键 | 内容 | 写入时机 |
|---|---|---|
| `wreader:state` | 书/目录/章节/行文本/段落下标(paraStarts)/字号/颜色/本地路径 | 开书、翻章、改字号 |
| `wreader:progress` | `{bookKey, chapterIdx, line}` | 行变化（自动阅读不重写整章） |
| `wreader:shelf` | 书架条目数组 | 加入/移出、进度同步 |
| `wreader:sites` | **分组存储 v2** `{groups:{分组名:规则JSON},selected}`；旧平铺数组加载时迁移合并进 `Default` | 分组保存/删除/切换时 |
| `wreader:localcfg` | 本地文件四项配置（charset/图片/章节正则/内容规则） | 弹窗改动即写、OK 时写；读取时缺失字段回落 IDE 设置 |
| `wreader:ttsdesc` | TTS 预设覆盖文本（预设弹窗选择结果） | 弹窗「确定」写、清除覆盖置空；`mimo_description` 优先于设置页值读取 |

### 视图消息协议（页面 ↔ 插件）

消息按**来源 view id** 路由（三个预设阅读视图 `reader`/`reader-bleak`/`reader-hollow`
之一，或六个弹窗之一）。阅读页记录最近发来消息的视图，`push_state` 推给它而非写死主视图。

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
tts-presets 弹窗：`ready` / `apply{idx}`（选中预设文本写覆盖 `wreader:ttsdesc`）/
`clear`（清除覆盖，恢复跟随设置页值）。

插件 → 页面：各自完整 `state` 快照（`post_view_message(view_id, …)`）；听书会话活动中
另推 `tts-audio{idx,total,data}`（base64 PCM16/24kHz/单声道/小端），阅读页组装 WAV 头
交 HTML5 Audio 播放；弹窗页加载先发
`ready` 握手，关闭产生 `closed` 事件。弹窗由 `host::reveal_view(id)` 打开（API 1.18
`[[contributes.dialogs]]`），页面用 `openidea.dialog.close()` 关闭。

### 权限

| 能力 | 用途 |
|---|---|
| `storage`（必需） | 书架、进度、自定义书源 |
| `net:ask` | HTTPS 书源授权弹窗台账：每主机「一直允许」**不限量**（设置 › 插件中可见可撤销）。**仅用户主动上下文弹窗**——命令与非 webview 消息的视图操作；webview postMessage 被平台视为无人值守，直接 denied |
| `net.http:<host>` | 内置纯 HTTP 书源（xbiqugu/badaoge/lianjianxsw/yuedu）及书香的运行时重定向镜像 ibiqugu——内置域名属产品默认值，静态声明、开箱即用 |
| `net:<host>` | 内置 4 个 HTTPS 书源域名（笔阅读器 kpkpo/tttxtt 双域、话本小说 ihuaben/cdncn 双域、幻梦 huanmengacg、小原 min-yuan）+ 听书 MiMo API（api.xiaomimimo.com）+ Edge TTS（eastasia.api.speech.microsoft.com，wss）——TTS 服务域为固定端点必须静态声明（合成发生在 webview 上下文，`net:ask` 弹不了窗） |
| `net.http:setting:customHttpHost` ×10 | HTTP 自助授权位（「网络授权」子页）：自定义纯 HTTP 书源主机，应用值即批准——HTTP 唯一的运行时入口；每槽一个主机、改值即失效旧授权 |
| `net:setting:customHttpsHost` ×4 | HTTPS 自助授权位：同上——webview 上下文里 `net:ask` 不弹窗时的设置派生入口（HTTPS 另有列表批量弹窗授权，槽位是便捷入口） |
| `fs.read:~` | 读取用户目录下的本地 TXT/EPUB |
| `project.read` | 读取项目内的书籍文件 |
| `editor.read` / `clipboard` | 预留（编辑器行显示 / 复制书源 JSON） |
| `events`（可选） | 订阅设置变更：侧边栏图标切换即时生效；被拒时降级为重启 IDE 后生效 |
| `secrets`（可选） | 听书 MiMo API Key：`[[contributes.secrets]]` 声明、OS keychain 存储，请求头 `{{secret:…}}` 占位由宿主展开，插件不可读明文 |

网络请求均在命令/视图事件中以 `begin_task` 包裹（预算 5s → 60s）；响应上限 16 MiB，
重定向逐跳校验能力。

**授权模型（内置书源静态声明 + 自定义书源用户自助）**：内置书源域名（5 个 HTTP
含书香的重定向镜像 ibiqugu、4 个 HTTPS 书源的 6 个域名）在清单静态声明、开箱即用。
自定义书源：**HTTPS** 走被拒通知的**「去授权」按钮**（`authorize-net-host` 命令在
命令上下文——`net:ask` 唯一能弹窗的上下文——发探测请求触发授权对话框，选「一直
允许」即永久记入台账、数量不限；跨域重定向链自动逐跳弹窗），或在**「网络授权」
子页 HTTPS 授权位**填主机；**纯 HTTP 单主机**填 **HTTP 授权位**（`customHttpHost`
×10 / `customHttpsHost`×4：设置中应用值时批准、**任意上下文生效**，但每槽仅一个
主机、改值即失效旧授权）。

**纯 HTTP 没有运行时授权路径**（平台明确 `net:ask` 不覆盖 HTTP）：多个自定义
HTTP 主机或跨域重定向链（授权位跷跷板——改填新主机即失效旧授权）无法在运行时
完成授权，只能由开发者在清单静态声明（需重新构建）；内置书源域名已由声明覆盖，
不受此限。

**被拒指引**：抓取遇 `Error::Denied` 不重试，按协议给定向指引并发 Warning 通知
（含**重定向目标判定**：被拒主机 ≠ 原请求主机时点明「这是重定向目标」）。
HTTPS 被拒附「去授权」按钮 + 列表批量授权入口说明；HTTP 被拒文案讲明平台限制
与可行替代。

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
     PauseTTSAction）。
   - **风格控制（阶段 2B）已移植**：Edge 风格（38 项）/语速（8 档）/音量（11 档）
     经常量表校验后注入 SSML；MiMo 声音风格方式**单选三态**（`mimoStyleMode`）——
     **音频标签**（48 个风格标签，正文前缀 `(风格)`，已带标签字符不重复包裹）、
     **自然语言指令**（指令作 user 消息、正文不包裹）、**音色设计 VoiceDesign**
     （文本描述合成音色、请求不带 voice 参数；描述为空启动即提示填写）。设置页
     以 `when` 链式互斥——风格标签与描述/指令字段**不会同时出现**（方式驱动
     音色/风格标签/描述的显示）；原版 `mimoModelType`+`mimoStyleControlType`
     两字段与「自动推断」在此合并/移除（自动推断要求两字段同显，与互斥冲突）。
     预设文案见附录「TTS 预设文案」。**未移植**：voiceclone（原版自己标
     「暂未支持」）、流式模式 `mimoStreamMode`（webview 增量播放需
     MediaSource 级改造，逐块流水线+预取已有连播体验）。
2. **`<java>` 脚本规则不可实现**：WASM 内不能编译/反射 Java（Janino/MethodExecutor），
   遇到 `<java>` 报明确错误引导改写为 `@js:`。`@js:`/`<js>` 已由 boa 引擎全量支持
   （见 `src/engine/script.rs`）；与原版 Rhino 的差异：无 5s 执行超时（死循环依赖宿主任务
   预算兜底）、Java 互操作仅提供常用 polyfill（`String.matches`、`urlUtil`）而非完整 LiveConnect。
3. **AI 生成书源未实现**：需要 LLM 密钥管理与完整 agent 循环，v1 未做。
   **Legado 导入已实现**（自动识别，见 `src/engine/legado.rs`）：XPath 与含 Legado 专用变量
   （`java.*`、`result`/`src` 等）的复杂 JS 规则会警告跳过；Default 语法尽力转 CSS，
   位置参数（`.1+`）与文本过滤降级警告。
4. **弹窗对齐原版，但由 SDK dialogs 承载**：搜索/目录/书架/加载本地配置/自定义书源/TTS 预设
   六个交互均为模态弹窗（`[[contributes.dialogs]]` + `web/*.html`，API 1.18），布局与流程
   对照原版截图与源码实现。剩余差异：平台 Dialog 只有标题栏关闭（无 OK/Cancel 按钮行），各页
   在内容底部自绘 OK/Cancel 视觉对齐；原版「书源分组」在本版数据模型中只有一组
   （分组未实现，下拉固定 Default）；弹窗字段改动写 storage（`wreader:localcfg`），
   IDE 设置页值仅作首次默认。文件选择用 `pick_file`，移出书架确认用 `host::confirm`。
   **TTS 预设**是原版设置表单内「预设」按钮的独立弹窗化（入口：命令面板
   `W-Reader: TTS 预设`，或音色设计缺描述时听书失败通知的「选择预设」按钮）：
   确定后预设文本写覆盖位 `wreader:ttsdesc`（设置页值不可程序化写入——SDK 设置
   接口只读）。另因设置页无按钮控件，预设以内嵌枚举下拉呈现（`mimoStylePreset`
   风格指令 / `mimoDescPreset` 音色描述，按声音风格方式互斥显示、仅名字无全文
   预览）；原版「点击预设→填充输入框」的交互在弹窗内完成——弹窗右侧为可编辑
   文本区（填充后可微调再确定；设置页输入框平台不可程序化填充）。描述解析
   三级：**弹窗覆盖 > 下拉预设 > 描述文本**，「清除覆盖」回落下一档。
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

## 附录：TTS 预设文案

设置 › 插件 › W-Reader › 听书页的「音色描述 / 风格指令」有三种填入方式（解析
优先级：**弹窗覆盖 > 下拉预设 > 描述文本**）：① 预设下拉（风格指令/音色描述
两个字段，按声音风格方式互斥显示，仅名字，选中即生效）；② **「TTS 预设」弹窗**（命令面板
`W-Reader: TTS 预设`，或音色设计模式缺描述时听书失败通知的「选择预设」按钮）——
点击预设填充到可编辑文本区（可微调），确定后写覆盖位 `wreader:ttsdesc`；
③ 描述字段自由文本（多行）。预设文案随包
（`assets/tts-presets.json`），全文如下（原版 `SettingConstants` 内置预设）：

### 风格指令预设（预置音色 + 自然语言控制，15 条）

| 预设 | 文案 |
|---|---|
| 幼儿园教师 | 语气夸张且富有表演感，语速偏慢但抑扬顿挫鲜明，频繁使用升调和反问语气吸引注意力，带有鼓励与夸赞的情绪底色，声音明亮温暖。 |
| 温柔大姐姐 | 声音温暖明亮，像午后窗边晒着太阳织毛衣的大姐姐，语调柔和，带着包容和耐心，每句话都让人觉得被照顾着。 |
| 江湖女侠 | 声音干脆利落，像荒野客栈里拔剑饮酒的女子，语速果断不拖沓，字句间透着洒脱和豪气，又藏着几分不羁的柔情。 |
| 乡间慈祥祖母 | 方言感轻微、语调平缓朴实，说话语气像在唠家常，间歇有叹息声和短促笑声，节奏不紧不慢，尾音常自然下沉，带有岁月沉淀的平和感。 |
| 少年音 | 声音清朗少年感，语速可快可慢，语调富有变化，充满朝气，适合阅读玄幻修仙小说 |
| 邻家少年 | 声音青涩透亮，像放学路上踩着落叶跟你聊天的同桌，语气随意自然，偶尔冒出一点俏皮和小得意，满是青春的气息。 |
| 神秘占卜师 | 声音低缓而富有穿透力，像深夜摇曳烛光后慢慢翻开塔罗牌的人，语速不疾不徐，每个字都像藏着天机，耐人寻味。 |
| 热血解说员 | 声音高亢激昂，像世界杯决赛最后十秒的现场解说，节奏极快，气息饱满，越说越兴奋，听着就让人肾上腺素飙升。 |
| 电竞赛事解说 | 语速极快且情绪高涨，爆发力强，常有突然拔高的激动喊叫，信息密度大，换气声明显，节奏随"战况"急促起伏，带有强烈的紧迫感。 |
| 沧桑老前辈 | 声音低沉沙哑一点，像个历经沧桑的老前辈在讲述传奇人物。语气里带点由衷的敬佩，娓娓道来。 |
| 江南说书人 | 声音清亮圆润，像苏州茶馆里拍响醒木的老先生，字正腔圆中带着几分悠然闲适，抑扬顿挫间把故事讲得活灵活现。 |
| 说书先生 | 嗓音浑厚沧桑，咬字清晰有力，句尾常有拖音与留白，善于在关键处突然压低声音制造悬念，整体节奏张弛有度。 |
| 冷面导师 | 声音清冷克制，像深夜实验室里对着论文逐行批注的教授，语气平静而精准，不带多余情绪，但每个断句都透着不容置疑的权威感。 |
| 电台深夜DJ | 声音慵懒而富有磁性，像凌晨两点城市电台里缓缓开口的人，语调平缓舒展，带着一点若有若无的倦意，让人不自觉放松下来。 |
| 纪录片旁白 | 声线干净沉稳，低频丰富，语速均匀从容，强调词时气息加重而非音量提高，留白较多，整体庄重而不沉闷，带有知识感与敬畏感。 |

### 音色描述预设（VoiceDesign 音色设计，15 条）

| 预设 | 文案 |
|---|---|
| 温柔女声 - 适合言情/治愈 | 年轻女性，声音温柔甜美，语速适中偏慢，语调柔和亲切，像在耳边轻声细语，适合阅读温馨治愈的故事 |
| 知性女声 - 适合文学/散文 | 青年女性，声音清亮知性，语速适中，语调优雅从容，像专业播音员，适合阅读文学名著或散文诗歌 |
| 活泼少女 - 适合校园/奇幻 | 年轻女性，声音清脆活泼，语速稍快，语调明快上扬，充满青春活力，适合阅读校园青春或奇幻冒险故事 |
| 俏皮女声 - 适合喜剧/轻小说 | 年轻女性，声音灵动俏皮，语速轻快，语调活泼有趣，带点小幽默，适合阅读轻松搞笑的故事 |
| 年轻女性 - ASMR耳语风格 | 年轻女性，ASMR耳语风格，气息声占比极高，几乎完全用气声发声，语速极慢，吐字轻到若有若无，偶有嘴唇触碰的细微声音，情绪平静舒缓，适合助眠放松场景。 |
| 中年女性 - 幼儿园教师风格 | 中年女性，幼儿园教师风格，语气夸张且富有表演感，语速偏慢但抑扬顿挫鲜明，频繁使用升调和反问语气吸引注意力，带有鼓励与夸赞的情绪底色，声音明亮温暖。 |
| 老年女性 - 乡间慈祥祖母风格 | 老年女性，乡间慈祥祖母风格，方言感轻微、语调平缓朴实，说话语气像在唠家常，间歇有叹息声和短促笑声，节奏不紧不慢，尾音常自然下沉，带有岁月沉淀的平和感。 |
| 少年音 - 适合玄幻/修仙 | 青年男性，声音清朗少年感，语速可快可慢，语调富有变化，充满朝气，适合阅读玄幻修仙小说 |
| 磁性男声 - 适合悬疑/历史 | 中年男性，声音低沉磁性，语速沉稳有力，语调沉着冷静，像深夜电台主播，适合阅读悬疑推理或历史故事 |
| 年轻男性 - 纪录片旁白风格 | 年轻男性，纪录片旁白（自然探索类）风格，声线干净沉稳，低频丰富，语速均匀从容，强调词时气息加重而非音量提高，留白较多，整体庄重而不沉闷，带有知识感与敬畏感。 |
| 年轻男性 - 赛事解说风格 | 年轻男性，电子竞技赛事解说风格，语速极快且情绪高涨，爆发力强，常有突然拔高的激动喊叫，信息密度大，换气声明显，节奏随"战况"急促起伏，带有强烈的紧迫感。 |
| 中年男性 - 菜市场商贩风格 | 中年男性，菜市场商贩风格，嗓门大、中气十足，语速快且密集，句尾常上扬带吆喝感，热情洋溢，带有烟火气和市井幽默，偶尔自言自语式插话，整体嘈杂热闹。 |
| 沉稳大叔 - 适合武侠/军事 | 中年男性，声音浑厚沉稳，语速平稳，语调刚毅有力，像说书先生，适合阅读武侠小说或军事题材 |
| 老年叙事 - 适合传记/历史 | 老年男性，声音沧桑醇厚，语速缓慢，语调平和深远，像老爷爷讲故事，适合阅读传记或历史小说 |
| 老年男性 - 评书/说书先生风格 | 老年男性，评书/说书先生风格，嗓音浑厚沧桑，咬字清晰有力，句尾常有拖音与留白，善于在关键处突然压低声音制造悬念，整体节奏张弛有度。 |

## 测试

`cargo test` — 159 个单元测试，覆盖：模板引擎、HTTP 配置解析、URL 补全、
CSS/JSONPath 规则求值、正文清洗与切行、`s///` 规则、TXT 章节切分、GBK 解码、
EPUB 全链路（内存构造 zip → OPF → NCX → 章节，含 showLocalImg data URI 嵌入）、
状态机（搜索→开书→翻章→行导航→自动阅读翻章）、书架持久化与重启恢复、
视图渲染与消息协议、状态栏行内容、
**JS 脚本引擎**（变量注入/DOM 垫片/练剑 base64 解码/内置分页脚本/`String.matches`）、
**目录与正文分页**（CSS 选择器多页抓取）、**Legado 转换**（JSON API/HTML CSS/POST
搜索/Default 语法/正则后缀/XPath 警告）、**书架历史创建与 50 条裁剪**、
**六弹窗流程**（命令 reveal、搜索选书→点章节提交、目录点章停自动阅读/本地刷新、
书架仅列书架项/移出转历史/confirm、本地配置 cfg 即存 + ok 选文件加载、
TTS 预设按方式分组 + apply 写覆盖/clear 恢复跟随）、
**自定义书源分组**（旧平铺存储迁移合并、弹窗增删选/校验/格式化/保存确认、
Legado 保存转换回显、搜索弹窗分组切换生效书源、跨分组回查书源与书架显示）、
**侧边栏图标切换**（激活/设置变更事件按设置写上下文键、非法值回落默认、
`push_state` 跟随活动阅读视图）、**网络权限被拒定向指引**（HTTPS 指引 + 「去授权」
按钮通知、纯 HTTP 指向授权位、`authorize-net-host` 探测命令与参数校验）、
**TTS 风格控制**（Edge 风格/语速/音量 SSML 注入与设置回落、MiMo 标签包裹/
自然语言 user 消息/VoiceDesign 请求形态、声音风格方式回落、voicedesign
描述校验）。
全部经 SDK `MockHost`（能力校验、fetch 桩、storage、状态栏、设置、reveal、
view_messages、answer_next_prompt）运行。
`openidea-plugin build .` 负责 wasm 构建与整包校验（dist/plugin.wasm）。

## 目录

```
w-reader-openidea/
├── archive/                归档（未用图标、原版 pluginIcon.svg、旧打包 zip）
└── w-reader-plugin/        ← 本插件包（plugin.toml 在此）
    ├── plugin.toml / Cargo.toml
    ├── settings-reading.schema.json     设置子页 ×4（阅读/听书/书源与本地文件/网络授权）
    ├── settings-tts.schema.json
    ├── settings-sites.schema.json
    ├── settings-net.schema.json
    ├── assets/
    │   ├── default-site-rule.json      内置 8 个书源
    │   └── icon/*.svg                  47 个 SVG（工具栏图标 + mainIcon 系列
    │                                   预设图标/插件图标明暗变体）
    ├── docs/
    │   ├── original-spec.md            原版规格说明（65 KB，逐字段）
    │   └── screenshots/*.png           功能截图
    ├── web/                            六个弹窗页面（common.css/js + 6 个 html）
    │   └── vendor/codemirror.js        CodeMirror 6 捆绑（书源规则编辑器，已入库）
    ├── tools/codemirror/               CodeMirror 捆绑工具（npm/esbuild，仅升级时用）
    ├── dist/plugin.wasm                构建产物（openidea-plugin build）
    └── src/                            Rust 源码 + page.html
```

原版 Java 源码不在本仓库内（分析依据见 `docs/original-spec.md`；
原版仓库 [Wei-1021/w-reader](https://github.com/Wei-1021/w-reader)）。
