# W-Reader（JetBrains IDEA 插件）功能与规则引擎规格说明

> 依据源码：[Wei-1021/w-reader](https://github.com/Wei-1021/w-reader) 的 `src/main/java/com/wei/wreader`（插件 id `com.wei.wreader`，version **0.5.6**，vendor Wei1021）
> 本文用于把该插件重写为 OpenIDEA（Rust/WASM）插件，因此**规则引擎部分按字段级精度描述**，并单列「不可移植项」。
> 源码包结构：`action`（命令）、`reader`（阅读状态机）、`search`（搜索/目录）、`content`（解析/格式化）、`model`（SiteBean/Settings）、`service`（持久化服务）、`ui`（对话框/工具窗口）、`widget`（状态栏）、`tts`（听书）、`agent`（AI 生成书源 / Legado 转换）、`util`（http/script/data/comm/yml/file）。

---

## 0. 架构总览与持久化

### 0.1 运行时组件

| 组件 | 类 | 级别 | 职责 |
|---|---|---|---|
| 阅读协调器 | `reader.ReaderOrchestrator` | Project `@Service` | 唯一门面：初始化设置/书源/缓存，转发章节导航、TTS、自动阅读、滚屏、字体、进度保存 |
| 章节导航 | `reader.ChapterNavigator` | 普通对象 | 目录弹窗、上/下章、远程内容加载、本地 TXT/EPUB 加载、本章下一页分页 |
| 搜索服务 | `search.SearchService` | 普通对象（每次 new） | 搜索、目录加载、下一页目录、远程章节内容（全部走 IntelliJ `Task.Backgroundable` 后台线程） |
| 内容解析 | `content.ContentParser` / `ContentFormatter` / `HtmlContentRenderer` | 静态工具 | HTML/JSON 章节抽取、正则清洗、纯文本化、渲染 HTML |
| 规则应用 | `util.data.ContentRuleApplier` | 静态工具 | 本地文件 `s/正则/替换/标志` 规则 |
| 书源服务 | `service.SiteRuleService` | APP `PersistentStateComponent` | 自定义书源分组、原始 JSON 字符串、选中分组 key |
| 缓存服务 | `service.CacheService` | APP `PersistentStateComponent` | 设置 + 当前书/章/书源/字体/滚动位置（全部内存态 + XML 落盘） |
| 状态服务 | `service.AppStateService` | APP（非持久） | ReaderState / SiteSelectionState / FontState 三块内存状态，读写锁保护 |
| 配置服务 | `service.AppConfigService` | APP | 读取 classpath `config.yml`（默认设置、允许扩展名、语言注释符、内置 siteList） |
| 书架 | `service.BookshelfService` | APP `PersistentStateComponent` | 书架 + 阅读历史，`uniqueKey = siteGroupKey:siteId:bookId` |
| 凭证 | `service.CredentialService` | 单例 | IntelliJ **PasswordSafe** 存 MiMo API Key / LLM Key、BaseUrl、Model |

### 0.2 持久化文件（重写时需对应到 storage 键值存储）

| 文件 | 归属 | 内容 |
|---|---|---|
| `w-reader-cache.xml` | `CacheService` | `Settings` 对象、字体（family/size/color/bold）、当前书/章、章节目录三列表、选中书源、`editorMessageVerticalScrollValue`、`isHideText` |
| `w-reader-custom-site-rule.xml` | `SiteRuleService` | `customSiteRuleGroupMap: Map<String,List<SiteBean>>`、`customSiteRuleOriginalStrMap: Map<String,String>`、`selectedCustomSiteRuleKey`、`tempSelectedCustomSiteRuleKey` |
| `w-reader-bookshelf.xml` | `BookshelfService` | `List<BookshelfItem>`，非书架条目上限 **50**（`MAX_HISTORY_SIZE`） |
| `<project>/.idea/w-reader/w-reader-custom-rule-temp.json` | `CustomSiteRuleDialogNew` | 自定义书源编辑临时文件（`TEMP_DIR=".idea/w-reader"`，`TEMP_FILE_NAME`），启动时创建 |
| classpath `config.yml` | `AppConfigService` | 默认设置与内置书源 |

> `SiteRuleService.selectedCustomSiteRuleKey` 的默认值为常量 `ConstUtil.WREADER_DEFAULT_SITE_MAP_KEY = "Default"`。

---

## 1. 功能清单

### 1.1 命令 / 动作（plugin.xml `<actions>`）

所有 action 继承 `action.BaseAction`：`actionPerformed` 里取 `Project`、`CacheService`、`Settings`（为空则回落 `config.yml` 默认）、`ReaderOrchestrator.getInstance(project)`；`getActionUpdateThread() = EDT`。

| action id | 类 | 文本 | 默认快捷键 | 行为 |
|---|---|---|---|---|
| `wreader.WReaderSetting` | `SettingAction` | 设置 | — | `ShowSettingsUtil` 打开 Tools 下的 `wreader.WReaderSettingForm` |
| `wreader.SearchBookName` | `SearchBookNameAction` | 搜索 | **alt NUMPAD7** | 打开 `search.SearchDialog`（单窗口：书源分组 + 书源 + 关键字 + 书列表 + 章节目录） |
| `wreader.ChapterListAction` | `ChapterListAction` | 目录 | **alt NUMPAD9** | `orchestrator.showBookDirectory` → `ChapterNavigator.showBookDirectory` 弹目录 `JBList`（含「刷新目录」按钮）；选中章节后停自动阅读/TTS、重置滚动、加载内容 |
| `wreader.PrevChapterAction` | `PrevChapterAction` | 上一章 | **alt NUMPAD4** | 停定时器与 TTS、滚动归零 → `orchestrator.prevPageChapter` → 刷新内容 + 触发本章下一页加载 |
| `wreader.NextChapterAction` | `NextChapterAction` | 下一章 | **alt NUMPAD6** | 同上，方向相反 |
| `wreader.PrevLineAction` | `PrevLineAction` | 上一行 | **alt NUMPAD8** | `ReaderStatusBarWidget.prevLine`（状态栏模式行号 -1） |
| `wreader.NextLineAction` | `NextLineAction` | 下一行 | **alt NUMPAD2** | `ReaderStatusBarWidget.nextLine`（行号 +1） |
| `wreader.FontSizeSubAction` | `FontSizeSubAction` | 字体缩小 | — | `FontManager.fontSizeSub()`（最小 1）并刷新内容 |
| `wreader.FontSizeAddAction` | `FontSizeAddAction` | 字体放大 | — | `FontManager.fontSizeAdd()` 并刷新内容 |
| `wreader.ChangeFontColorAction` | `ChangeFontColorAction` | 改变字体颜色 | — | `JColorChooser` 选色 → `cacheService.setFontColorHex` |
| `wreader.LoadLocalFileAction` | `LoadLocalFileAction` | 加载本地文件 | **alt ADD** | 弹「加载本地文件」面板：字符集下拉、`showLocalImg`(仅EPUB)、TXT 章节正则（默认 `ConstUtil.TEXT_FILE_DIR_REGEX`）、文本内容规则文本区（`?` 帮助）；确认后 `FileChooser.chooseFile` 选文件 → `orchestrator.loadLocalFile(regex, contentRules)` |
| `wreader.EditorMessageAction` | `EditorMessageAction` | 编辑器提示消息 | **alt NUMPAD0** | 用 `HintManager.showInformationHint` 在光标处弹 HTML 阅读气泡（尺寸取 `editorHintWidth/Height`），恢复上次滚动位置，点击图片开 `ImagePreviewer` |
| `wreader.CommentBlockAction` | `CommentBlockAction` | 代码注释块 | **alt DIVIDE** | 在光标处插入按当前文件扩展名注释符包裹的整章文本块（`WriteCommandAction`，按 caret 列缩进；注释符查 `config.yml → language`） |
| `wreader.HelpAction` | `HelpAction` | 帮助 | — | 载入 `resources/html/help.html` 用 `JEditorPane` 弹窗展示 |
| `wreader.HideTextAction` | `HideOrShowTextAction` | 隐藏/显示文字 | **alt SUBTRACT** | 切换 `cacheService.isHideText`，状态栏文字清空/恢复 |
| `wreader.AutoReadAction` | `AutoReadAction` | 自动阅读 | — | `orchestrator.autoReadNextLine()` 开/关定时器 |
| `wreader.AutoScrollAction` | `AutoScrollAction` | 自动滚屏 | — | `orchestrator.toggleAutoScroll()`；`update()` 里按 `isScrolling()` 切换图标 |
| `wreader.AudioReadingAction` | `AudioReadingAction` | 听书 | **alt NUMPAD3** | `orchestrator.ttsChapterContent()`（拼 `章标题。\n + 正文`） |
| `wreader.PauseTTSAction` | `PauseTTSAction` | 暂停听书 | — | 在 pause/resume 间切换，随状态切图标 |
| `wreader.ShowBookInfoAction` | `ShowBookInfoAction` | 书籍信息 | — | 弹 HTML 信息框（书名/作者/书源/书源网址/简介；本地模式无书源两行） |
| `wreader.BookshelfAction` | `BookshelfAction` | 书架 | — | 弹 500×500 对话框承载 `ui.BookshelfPanel` |
| `wreader.AddToShelfAction` | `AddToShelfAction` | 加入书架 | — | 已在书架→确认移出；否则 `BookshelfService.addToShelf`（保存书源分组/书源id/书id/进度） |
| `wreader.CustomSiteRuleAction` | `CustomSiteRuleAction` | 自定义书源规则(Beta) | **alt DECIMAL** | 打开 `ui.CustomSiteRuleDialogNew`（分组列表 + 编辑器 + 校验/格式化/规则教程/确定） |
| `wreader.AiGenerateSiteRuleAction` | `AiGenerateSiteRuleAction` | AI生成书源规则 | **alt NUMPAD5** | 打开 `ui.AgentSiteRuleDialog`（LLM baseUrl/apiKey/model/网站URL/模式 + 聊天气泡 + 规则编辑器 + 复制/导入） |
| `wreader.LegadoConvertAction` | `LegadoConvertAction` | 导入Legado书源 | **（plugin.xml 中已注释，未注册）** | `ui.LegadoConvertDialog` + `agent.legado.LegadoConverterAgent` |

**动作组**：`wreader.group.WReader`（Tools 菜单首位，popup）、`wreader.group.editorPopupMenu`（编辑器右键首位）、`wreader.group.toolMenu`、`wreader.group.toolWindowBar`（侧边栏工具栏）、`wreader.group.statusBar`（状态栏点击弹出）。

**扩展点**：`postStartupActivity wreader.StartupFactory`（顺序 first：旧缓存迁移、建临时书源文件、按 `displayType` 注册/移除工具窗口、注册状态栏管理器）、`postStartupActivity wreader.AgentInitializer`、5 个 `applicationService`、`projectService AgentService`、`applicationConfigurable parentId=tools id=wreader.WReaderSettingForm displayName=W-Reader`、`statusBarWidgetFactory wreader.WReaderStatusBar`。

### 1.2 侧边栏工具窗口（displayType=1，默认）

- `factory.WReaderToolWindowFactory`：`ToolWindowAnchor.RIGHT`、`ToolWindowType.SLIDING`（Undock，失焦自动隐藏）、图标 `WReaderIcons.getMainIcon`；`setEnabled(project)` 按 `displayType==1` 注册或 `setAvailable(false)+remove()`。
- `ui.WReaderToolWindow`：`readerPanel/contentPanel/contentTextPane(JTextPane, text-html)/contentScrollPane/menuToolBarPanel`；鼠标点击可取 HTML 标签；主题切换监听 `EditorColorsManager`；`updateContentText()` 用 `HtmlContentRenderer.buildCustomStyleContent` 或 `buildOriginalStyleContent`（`useContentOriginalStyle=true` 时）。
- 阅读区整章 HTML 显示 + 滚动条；`ReaderOrchestrator.registerFocusListener` 在主窗口失焦时 `toolWindow.hide()`（仅 SLIDING 模式生效）。

### 1.3 状态栏（displayType=2）

- `factory.WReaderStatusBarFactory` 创建 `widget.ReaderStatusBarWidget`（`CustomStatusBarWidget`，id `wreader.WReaderStatusBarWidget`），仅当 `displayType==2` 可用。
- 显示**单行**文本：`chapterContentList[lastReadLineNum-1]`；`showLineNum=true` 时前缀 `行号/总行数|`；图标为 WReader 主图标；tooltip = `书名|章节标题`；点击弹 `wreader.group.statusBar` 动作组。
- 静态方法承担状态机入口：`update / hide / hideText / showText / prevLine / nextLine / prevChapter / nextChapter / updateFont`。
- `widget.WReaderStatusBarWidget`（`EditorBasedStatusBarPopup`）为**旧实现，未被工厂引用**，重写可忽略。

### 1.4 设置页（`ui.WReaderSettingForm`，implements `Configurable`）

分区：`general`（通用）、`Status Bar Font`（状态栏字体）、`Audio Manage`（音频）。字段见 §4；`apply()` 末尾会 `new WReaderToolWindowFactory().setEnabled(project)`、`new ReaderStatusBarManager().setEnabled(project)`、`ReaderStatusBarWidget.updateFont(project)` 以即时生效。

### 1.5 书架（`ui.BookshelfPanel` + `service.BookshelfService`）

- 列表项渲染含书名/作者/章节进度；按钮：打开、移出书架、状态标签。
- `openBookFromShelf`：按 `siteGroupKey`+`siteId` 在自定义分组或 `json/default-site-rule.json` 中回查 `SiteBean`（找不到弹「无法打开书架书籍」）→ `prepareBookContext`（写 selected/temp 书与书源、恢复 `dataLoadType`）→ `loadBookDirectory` → `loadChapterContent(targetChapterIndex)` → `chapterInfo.setLastReadLineNum(item.getLastReadLineNum())`。
- 进度写入时机：`CacheService.setSelectedChapterInfo` 与 `setEditorMessageVerticalScrollValue` 内部都会 `syncReadingProgressToBookshelf()`；另有 `ReaderOrchestrator.saveReadingProgress()`。

### 1.6 搜索 / 目录 / 翻页（`search.SearchDialog` + `search.SearchService`）

- `SearchDialog.showSearchDialog(BookDirectoryListener)`：左上「书源分组」`siteGroupComboBox`（来自 `CustomSiteUtil.getCustomSiteKeyGroupList()` + Default）、书源 `siteListComboBox`、关键字输入、搜索按钮、左下操作提示；左下书列表 `JBList<String> bookList`、右侧章节目录 `JBList<String> chapterJBList`。
- 搜索：`buildSearchUrl`（见 §2.3）→ `new SearchTask(fullUrl, site).queue()` → `SearchService.searchBookListSync`（按 `hasHtml` 分流 HTML/JSON）→ `parseSearchResults` 用 `bookInfoRules` 字段名映射成 `BookInfo`。
- 选书 → `loadBookDirectory`（写 `tempSelectedSiteBean` 之外的只读回调）→ 选章节 → 写 `tempSelectedBookInfo`、`chapterList/chapterUrlList`、`selectedChapterInfo`，拉起内容加载。
- 翻页：状态栏/侧边栏共用 `ChapterNavigator.prevPageChapter/nextPageChapter`（网络/本地两套）；章节切换后 `resetChapterLineNum` 把行号重置为 1。

### 1.7 自动阅读 / 自动滚屏

- `reader.AutoReadController`（单例）：`autoReadNextLine()` 是**开关**——已有 executor 先 shutdown 返回；否则 `Executors.newSingleThreadScheduledExecutor().scheduleAtFixedRate(task, t, t, ms)`，`t = autoReadTime*1000`（≤0 回落 5s）。任务：若 `lastReadLineNum < chapterContentList.size()` → `ReaderStatusBarWidget.nextLine`，否则滚动归零 + `nextChapter`。
- `reader.AutoScrollController`（单例）：`startAutoScroll()` 要求 `autoScrollSpeed != 0`；按 `1000/fps` 定时，EDT 内取侧边栏 `JBScrollPane` 竖向滚动条，步长 `max(1, speed%/100 * visibleAmount / fps)`；到底（阈值 5px）自动停止；鼠标 `mouseEntered` 暂停、`mouseExited` 恢复；`speed==0` 或滚动条丢失时自动停。

### 1.8 听书（`tts.TtsService`，见 §5）

入口：`AudioReadingAction` / `PauseTTSAction` / `ChapterListAction` 与翻章时的 `stopTTS`。`TtsService` 持 `currentEngine/currentEngineType/userStopped/batchThread`，再次触发同引擎会切换（`toggleOrClearPreviousPlayback`）。

### 1.9 本地 TXT / EPUB（`ChapterNavigator.loadLocalFile`）

- 允许扩展名来自 `config.yml → allowFileExtension = [txt, epub]`。
- **TXT**：`BufferedReader` 按 `settings.charset` 逐行读；每行先 `ContentRuleApplier.applyRules(line, contentRules)`；用章节正则（默认 `ConstUtil.TEXT_FILE_DIR_REGEX`）匹配切章；行尾追加 `"<br>"`；章节标题 = 匹配行本身；书名 = 文件名。`chapterIndex==0` 时整本书作为 1 章。
- **EPUB**：`io.documentnode.epub4j` 读取（传 charset），`EpubReaderComplete.readEpub` 遍历 spine 得 `{title, content}`，`StringUtil.extractBodyContent` 取 body；`showLocalImg` 时把 `image/*` 资源抽出到 `java.io.tmpdir/WReader/images/`（不支持的格式转 JPG），`StringUtil.replaceImageLinks` 改写 `img src` 为 `file:///...`；元数据写入 `BookInfo`（titles/descriptions/authors）。
- 加载成功后 `settings.dataLoadType = 2 (LOCAL)`，弹「加载成功」；失败弹「章节匹配出现异常」。

### 1.10 自定义书源 / AI 生成 / Legado 导入

- **`ui.CustomSiteRuleDialogNew`**：左侧 `JBList groupList` + 增/删/重置；右侧分组名输入、编辑区（按 `customSiteRuleTextAreaType` 在 `JTextArea` 与 IDEA 代码编辑器间切换，格式化复用 PSI `CodeStyleManager.reformat` + `ReformatCode` 快捷键）、底部「规则教程/格式化/校验/确定」。校验走 `verifyRule()`（JSON 数组 → `SiteBean`）。
- **AI 生成（v2，当前使用）**：`ui.AgentSiteRuleDialog` 输入 LLM `baseUrl/apiKey/model/网站URL/aiMode`，调 `agent.v2.runtime.AgentService.startAgent`（project service，`AgentRunner/AgentLoop/ToolRegistry`，OpenAI 兼容 `OpenAiCompatibleLlmClient`）。工具集：`fetch_page`、`search_website`、`extract_html_elements`、`parse_json_path`、`validate_site_rule`、`complete_rule`；系统提示 `SiteRuleSystemPrompt`；回调 `onMessage/onToolCall/onToolResult/onComplete(siteRuleJson)/onError`，完成后可复制或导入。LLM 凭证存 PasswordSafe（`W-Reader.LlmApiKey/LlmBaseUrl/LlmModel`）。另有 v1 实现（`agent.v1.SiteRuleAgent`、`CLIAgentRunner`、`WebsiteExplorer`）与 `ui.AiGenerateSiteRuleDialog`/`ui.AgentV2SiteRuleDialog` 遗留界面。
- **Legado 导入（未在 UI 注册）**：`agent.legado.LegadoToSiteBeanConverter` 把 Legado JSON（`bookSourceUrl/bookSourceName/searchUrl/ruleSearch/ruleBookInfo/ruleToc/ruleContent`）转成 `SiteBean`：`{{key}}` 模板变量替换、`##替换##正则###` 语法、`@back:/@front:` 保留、XPath/JSONPath/JS 判别（`isJsonPathRule/isXPath/isJsCode`）、`detectJsonApi` 决定 `hasHtml`，输出 `ConversionResult{siteBeans, warnings, errors}`。

### 1.11 编辑器阅读模式

- **编辑器提示消息**（`EditorMessageAction`，见 1.1）：`HintManager` 气泡 + `JBScrollPane`，关闭时把滚动条值写 `cacheService.editorMessageVerticalScrollValue`。
- **代码注释块**（`CommentBlockAction`，见 1.1）：把 `chapterContentList` 逐行以 `注释行符 + " " + 内容` 插入当前文件。
- **编辑器横幅**（`displayType=3`）：`action.EditorBannerMessageAction implements EditorNotificationProvider`，**未在 plugin.xml 注册 action 或 notification provider，等同未上线**；`displayType=4`（控制台终端）**无任何实现**（仅 `ChapterListAction` 里有一个空分支）。

---

## 2. 书源规则引擎（重点）

### 2.1 SiteBean JSON 完整字段结构

根对象 `model.SiteBean`（Gson 反序列化，缺字段=null/false）：

| 字段 | 类型 | 含义 | 是否被引擎使用 |
|---|---|---|---|
| `enabled` | boolean | 是否启用 | **未参与过滤**（书源列表不按它筛选），仅 Legado 转换写入 |
| `id` | string | 站点 id（惯例=域名） | 用作书架 `siteId`、诊断；空则报「书源信息异常」 |
| `name` | string | 站点名 | UI 展示 |
| `baseUrl` | string | 站点根（必须含 `http(s)://`） | 目录/章节相对 URL 补全基准 |
| `header` | string | 请求头（JSON 字符串） | **未被任何请求读取**（`SiteBean.getHeader()` 仅在 Legado 转换/缓存迁移中赋值）；实际请求头走 URL 配置串的 `header` 字段 |
| `hasHtml` | boolean | 站点主数据形态 | 搜索分流；目录 URL 模板渲染条件（见 2.3） |
| `searchRules` | object | 搜索规则 | §2.1.1 |
| `listMainRules` | object | 目录规则 | §2.1.2 |
| `chapterRules` | object | 章节规则 | §2.1.3 |
| `bookInfoRules` | object | 书籍信息字段名映射 | §2.1.4 |

#### 2.1.1 `searchRules`（`model.SearchRules`）

| 字段 | 类型 | 含义 |
|---|---|---|
| `url` | string | 搜索 URL **或** HTTP 请求配置 JSON 串 **或** 脚本（`@js:`/`<js></js>`/`<java>`） |
| `dataBookListRule` | string | JSONPath，非空即按 JSON API 搜索（结果必须是可迭代列表） |
| `bookListElementName` | string | 结果列表项的 Jsoup 选择器（相对整个 document） |
| `bookListUrlElement` | string | 项内链接选择器，支持 `@front:`/`@back:` 拼接段；空则默认 `a` |
| `bookListTitleElement` | string | 项内标题选择器，取 `.text()` |

#### 2.1.2 `listMainRules`（`model.ListMainRules`）

| 字段 | 类型 | 含义 |
|---|---|---|
| `url` | string | 目录 URL 模板（`${bookId}`）或脚本；**空 = 复用搜索结果的书籍链接作为目录页** |
| `urlDataRule` | string | 目录 JSONPath（如 `$.data.list[*]`）；与 `url` 同时非空 → 走 API |
| `itemIdField` | string | 列表项 id 字段名（平铺 key） |
| `itemTitleField` | string | 列表项标题字段名 |
| `itemUrlField` | string | 列表项 URL 字段名（可空，空则走 `urlDataHandleRule` 或 `chapterRules.url` 模板） |
| `urlDataHandleRule` | string | 脚本：由 `(paramMap, itemJson, itemId)` 生成章节 URL |
| `listMainElementName` | string | HTML 目录项选择器 |
| `urlElement` | string | 项内链接选择器，空则默认 `a` |
| `titleElement` | string | 项内标题选择器，**空则取整个项的 `.text()`** |
| `nextListMainUrl` | string | 下一页目录（脚本，返回 URL；返回空串=结束） |
| `useNextListMainApi` | boolean | 下一页按 JSON API 解析 |
| `nextListMainApiDataRule` | string | 下一页目录的 JSONPath |

#### 2.1.3 `chapterRules`（`model.ChapterRules`）

| 字段 | 类型 | 含义 |
|---|---|---|
| `url` | string | 章节 URL 模板（`${bookId}`、`${itemId}`）或脚本；用于目录阶段生成章节链接 |
| `urlDataRule` | string | 正文 JSONPath；与 `url` 同时非空 → 正文按 API 抓取 |
| `contentHandleRule` | string | 正文二次处理脚本（JS/Java），入参全局 `content`，返回处理后的正文 |
| `useContentOriginalStyle` | boolean | 是否抽取原网页 `<style>` 复用 |
| `replaceContentOriginalRegex` | string | 原样式正则替换：`styleText.replaceAll(replaceContentOriginalRegex, ".font-wreader")`，随后再剥掉 HTML 标签 |
| `contentElementName` | string | 正文容器 Jsoup 选择器 |
| `nextContentUrl` | string | 本章下一页（脚本，返回 URL；`""`=结束） |
| `useNextContentApi` | boolean | 下一页按 JSON API 解析 |
| `nextContentApiDataRule` | string | 下一页正文 JSONPath |
| `contentRegexList` | string[] | 每项 `正则@replace:替换内容`，按顺序 `replaceAll` |

#### 2.1.4 `bookInfoRules`（`model.BookInfoRules`）

`bookIdField / bookNameField / bookUrlField / bookAuthorField / bookDescField / bookImgUrlField` —— 全部是**搜索结果 JSON 对象里的 key 名**。HTML 搜索时仅写入 `bookUrlField`、`bookNameField` 两个 key；JSON 搜索时按这 6 个 key 从返回对象取值（缺失→`""`）。

> `model.BookSiteInfo` 是 0.1.0 之前的**扁平旧结构**（`searchUrl/searchDataBookListRule/.../isHtml` 等 30 个字段），只在 `CacheMigrationUtil.convertBookSiteInfo()` 里用于老配置迁移；新引擎不再使用。

### 2.2 真实示例条目（摘自 `resources/json/default-site-rule.json`）

**(a) HTML 站点（含 `contentRegexList` 与 POST 搜索配置串的写法见 (c)）**

```json
{
  "enabled": true,
  "id": "xbiqugu.net",
  "name": "书香小说",
  "baseUrl": "http://www.xbiqugu.net",
  "header": "",
  "searchRules": {
    "url": "http://www.xbiqugu.net/modules/article/waps.php?searchkey=${key}",
    "dataBookListRule": "",
    "bookListElementName": ".grid tr:not(:first-child)",
    "bookListUrlElement": ":nth-child(1) > a",
    "bookListTitleElement": ":nth-child(1) > a"
  },
  "listMainRules": {
    "url": "", "urlDataRule": "", "itemIdField": "", "itemTitleField": "",
    "itemUrlField": "", "urlDataHandleRule": "",
    "listMainElementName": "#list dl dd", "urlElement": "a", "titleElement": "a",
    "nextListMainUrl": "", "useNextListMainApi": false, "nextListMainApiDataRule": ""
  },
  "chapterRules": {
    "url": "", "urlDataRule": "", "contentHandleRule": "",
    "useContentOriginalStyle": false, "replaceContentOriginalRegex": "",
    "contentElementName": "#content", "nextContentUrl": "",
    "useNextContentApi": false, "nextContentApiDataRule": "",
    "contentRegexList": [
      "<br\\s*/+>@replace:",
      "<\\s*div\\s[^>]*?id\\s*=\\s*\"content_tip\"\\s*>[\\s\\S]*?<\\/\\s*div\\s*>@replace:"
    ]
  },
  "bookInfoRules": {
    "bookIdField": "book_id", "bookNameField": "even", "bookUrlField": "bookUrl",
    "bookAuthorField": "bookAuthor", "bookDescField": "bookDesc", "bookImgUrlField": "bookImgUrl"
  },
  "hasHtml": true
}
```

**(b) JSON API 站点（`hasHtml:false`，全链路 JSONPath）**

```json
{
  "enabled": true, "id": "www.ihuaben.com", "name": "话本小说",
  "baseUrl": "https://www.ihuaben.com", "header": "",
  "searchRules": {
    "url": "https://www.ihuaben.com/app/search?indexName=book&keyword=${key}&page=${page}&pageSize=50",
    "dataBookListRule": "$.pageUtil.pageList[*]",
    "bookListElementName": "", "bookListUrlElement": "", "bookListTitleElement": ""
  },
  "listMainRules": {
    "url": "https://cdncn.ihuaben.com/cdn/chapters/${bookId}/000",
    "urlDataRule": "$.modelData.chapters[*]",
    "itemIdField": "chapterId", "itemTitleField": "title",
    "listMainElementName": "", "urlElement": "", "titleElement": "",
    "nextListMainUrl": "", "useNextListMainApi": false, "nextListMainApiDataRule": ""
  },
  "chapterRules": {
    "url": "https://cdncn.ihuaben.com/cdn/chapter/${bookId}/${itemId}/000",
    "urlDataRule": "$.modelData.content", "contentHandleRule": "",
    "useContentOriginalStyle": false, "replaceContentOriginalRegex": "",
    "contentElementName": "", "nextContentUrl": "",
    "useNextContentApi": false, "nextContentApiDataRule": "", "contentRegexList": null
  },
  "bookInfoRules": {
    "bookIdField": "bookid", "bookNameField": "bookname", "bookUrlField": "bookUrl",
    "bookAuthorField": "authorname", "bookDescField": "bookinfo", "bookImgUrlField": "bookpic"
  },
  "hasHtml": false
}
```

**(c) POST 搜索配置串**（`searchRules.url` 是单引号 JSON，来自 `default-site-rule.json` badaoge.org）：

```json
"url": "{'url':'http://www.badaoge.org/modules/article/search.php','method':'POST','queryParams':{},'bodyParams':{'searchkey':'${key}'},'header':{}}"
```

**(d) JS 脚本规则**（同文件，`nextListMainUrl` / `nextContentUrl` / `contentHandleRule` 三种用法，节选）：

```json
"nextListMainUrl": "@js:function execute() {\n    let nextUrl = \"\";\n    let muluBtnElement = bodyElement.selectFirst(\"#list .btn-mulu\");\n    ...\n    return (!nextUrl || nextUrl == \"\") ? \"\" : urlUtil.getFullURL(baseUrl, nextUrl);\n}\n(execute())"
```

```json
"nextContentUrl": "@js:\nfunction execute() {\n    let nextElement = prePageElement.selectFirst('.bottem2 .next');\n    if (nextElement == null) return \"\";\n    if (loadingPage == 1) return chapterUrl;\n    ...\n    return isNextPage ? nextUrl : \"\";\n}\n(execute())"
```

> 脚本统一以「定义 `execute()`（或任意函数）+ 末尾 `(execute())` 表达式」返回值；`contentHandleRule` 的 JS 示例为完整 base64 解码器（`@js:` 开头，脚本最后一个表达式即返回值）。

### 2.3 规则求值流程

#### 2.3.1 搜索 URL 拼接

入口有两处，逻辑**不同**（重写时以 `SearchDialog.buildSearchUrl` 为准，它是实际 UI 链路）：

1. `SearchDialog.buildSearchUrl(template, keyword)`：
   - `template.contains("${")` → `StringTemplateEngine.render(template, {key: keyword, page: 1})`
   - 否则 → `template.replace("{keyword}", keyword)`
2. `SearchService.buildSearchUrl(template, keyword, baseUrl)`（旧/备用）：
   - 是脚本 → 执行脚本（JS 全局 `{key, page:1}`；Java 签名 `execute(String,String)`）
   - `contains("{keyword}") || contains("{key}")` → `startsWith("http") ? replace("{keyword}",kw) : baseUrl + replace("{keyword}",kw)`（注意：`{key}` 单花括号不会被替换，`$` 版本靠上一支处理）
   - 否则 → `StringTemplateEngine.render(template, {key, page:1})`

**模板变量**（`StringTemplateEngine`，占位符正则 `\$\{([^}]+)}`）：

| 变量 | 取值时机 |
|---|---|
| `${key}` | 搜索关键词 |
| `${page}` | 搜索页码，**固定为 1** |
| `${bookId}` | 目录 URL（`listMainRules.url`）、章节 URL 模板（仅当 `!hasHtml` 时渲染目录模板） |
| `${itemId}` | 章节 URL 模板（目录项 id） |

`${表达式}` 若含 `+ - * / ( )` 则按**四则表达式**求值（自研栈式计算器，`BigDecimalUtil` 保证精度，变量未定义抛 `IllegalArgumentException("变量 x 未在变量映射中定义")`，结果整数化返回 long，否则 double）。例：`${(page-1)*10}`。

#### 2.3.2 目录 URL（`SearchService.buildListMainUrl`）

1. `listMainRules.url` 是脚本 → 执行：签名按代码是否含 `com.wei.wreader.model.BookInfo` 选择 `execute(BookInfo)` 或 `execute(String bookId)`；JS 全局 `{bookInfo}`。
2. `url` 非空 **且 `siteBean.hasHtml == false`** → `StringTemplateEngine.render(url, {bookId})`。
3. 否则用搜索结果的 `bookInfo.bookUrl`：若它不以 `http` 开头且不是合法 JSON → `searchRules.getUrl() + bookUrl`（把搜索 URL 当前缀，历史遗留行为）；否则原样返回。
4. 实际请求章节时再 `buildFullChapterUrl(suffix, baseUrl)` = 已含 `http(s)://` 或 `file://` 原样，否则 `baseUrl + suffix`。

**API/HTML 分流（与 hasHtml 无关）**：`useApi = listMainRules.url 非空 && urlDataRule 非空`。

- **API 目录**（`loadDirectoryViaApi`）：`HttpUtil.commonRequest(url)`（支持 GET/POST 配置）+ 固定 UA → `JsonPath.read(result, urlDataRule)` 得 `ArrayList<Map<String,Object>>` → 对每项取 `itemIdField`、`itemTitleField`；URL 生成优先级：
  1. `itemUrlField` 有值且非空 → `UrlUtil.buildFullURL(baseUrl, itemUrl.trim())`
  2. 否则 `urlDataHandleRule` 脚本（Java：`execute(Map paramMap, Map itemJson, String itemId)`；JS 全局 `paramMap`(含 `dataJsonStr`、`menuListJsonStr`) + `itemMap` + `itemId`）
  3. 否则 `chapterRules.url` 模板 `render({bookId, itemId})`
  - 若 `chapterRules.url` 是脚本 → 先只收集 id/index，最后批量执行脚本：Java `execute(Map paramMap, List indexList, String bookId, List itemIdList)` 返回 `List<String>`；JS 全局 `{result(=dataJsonStr), bookInfo, itemIndexList, itemIdList, paramMap}`。
- **HTML 目录**（`loadDirectoryViaHtml`）：`Jsoup.connect(url).header(UA).get()` → `body.select(listMainElementName)`；每项 `select(urlElement 默认 "a").first().attr("href")` → `UrlUtil.buildFullURL(document.location(), href)`；标题 = `titleElement` 非空则 `select(titleElement).first().text()`，否则 `element.text()`；标题为空的项被跳过。

#### 2.3.3 下一页目录（`SearchService.loadNextListMain`）

前置条件：`nextListMainUrl` 非空 **且是脚本配置**，否则直接返回。循环（后台线程，进度条显示「正在加载第 N 页」）：

1. 脚本取下一页 URL，Java 签名 `execute(String baseUrl, Integer pageIndex, String previousUrl, String bodyStr, Element bodyElement)`；JS 全局 `{baseUrl, pageIndex, preUrl, bodyElementStr, bodyElement}`。`pageIndex` 从 2 开始递增；**返回空串即结束**。
2. `useNextListMainApi` → JSON API：`JsonPath.read(result, nextListMainApiDataRule)`，同样按 `itemIdField/itemTitleField`，URL 用 `itemUrlField` 或 `urlDataHandleRule`（此路径 JS 全局为 `result`/`itemMap`/`itemId`）；否则 HTML：同 2.3.2 的 HTML 解析。
3. 每页 `Thread.sleep(1000)`；本页无章节也结束。
4. 完成后一次性把 `chapterNames/chapterUrls` 追加到回调（目录弹窗与搜索窗都会增量 append）。

#### 2.3.4 章节正文

`ContentParser.shouldUseApiMethod(rules) = chapterRules.url 非空 && urlDataRule 非空`。

- **API**（`loadContentViaApi`）：`HttpUtil.commonRequest(url)` + UA → 200 则 `JsonPath.read(jsonString, urlDataRule).toString()`。
- **HTML**（`loadContentViaHtml`）：`Jsoup.connect(url).header(UA).get()` → `body.select(contentElementName)`；对每个匹配元素，若 `tag` 非空标签且 `html()` 去空白非空，则拼 `<tag>html</tag>`；同时返回 `elements.text()`、`bodyElement`、（`useContentOriginalStyle` 时）从 `head` 抽出的 `<style>`：每个 `<style>` 内容先 `replaceAll(replaceContentOriginalRegex, ".font-wreader")` 再 `replaceAll("<[^>]+>", "")`。
- **处理管道**（`ContentParser.handleContent` → `formatAndApplyRegex`）：
  1. `contentHandleRule` 是脚本才执行（见 2.7）
  2. `content.replaceAll("\n", "<br/>")`、`replaceAll("\t", "&nbsp;&nbsp;&nbsp;&nbsp;")`
  3. 依次对 `contentRegexList` 每项：`split("@replace:")` → `[0]` 为正则、`[1]`（缺省 `""`）为替换串 → `String.replaceAll(regex, replacement)`（正则为 Java 正则，替换串支持 `$1`）
- 之后在 `SearchService/ChapterNavigator` 中拼 `<h3 style="text-align:center;...;color:当前字体色">章节标题</h3>` 前缀，再 `ContentFormatter.processChapterContentText` 得到**纯文本** `chapterContentStr`：`<[^>]+>` → 全角空格 `　` → `StringUtils.normalizeSpace` → `StringEscapeUtils.unescapeHtml4`。
- `useContentOriginalStyle=true` 时侧边栏改走 `HtmlContentRenderer.buildOriginalStyleContent`（包一层 `class="font-wreader"` + `StringUtil.buildFullHtml(书名, 原样式, 内容)`；实际调用处把原样式参数传成了字体色值，属源码遗留问题）。

#### 2.3.5 本章下一页（`ChapterNavigator.NextContentLoadTask`）

前置：`chapterRules.nextContentUrl` 非空**且是脚本**。循环（进度「正在加载第 N 页」，每页间隔 1000ms）：

1. 脚本返回下一页 URL，Java 签名 `execute(String chapterUrl, int pageCount, String previousUrl, String previousContent)`；JS 全局 `{chapterUrl, loadingPage, preContentUrl, prePageContent, prePageElement}`。**空串=结束**（惯例：`loadingPage==1` 时返回 `chapterUrl` 表示先抓当前页，之后返回真正的下一页）。
2. `UrlUtil.buildFullURL(baseUrl, url)` 补全后请求：
   - `useNextContentApi` → `HttpUtil.commonRequest` + `JsonPath.read(result, nextContentApiDataRule)` 强转 String
   - 否则 `Jsoup.connect` → `body.select(contentElementName)` 拼标签（同 2.3.4）
   - 结果统一 `ContentParser.formatAndApplyRegex(content, chapterRules)`
3. 全部累加到 `StringBuilder`，结束后再 `handleContent`（脚本 + 正则）→ 拼标题 h3 → 剥标签成纯文本 → `splitStringByMaxCharList(text, singleLineChars)` 重建 `chapterContentList` → `updateContentText`。

#### 2.3.6 CSS 选择器语法与取值方式

- 选择器引擎是 **Jsoup**（CSS3 子集）：标签/`#id`/`.class`/`[attr]`/`[attr=v]`/`:nth-child()`/`:nth-of-type()`/`:not()`/`:first-child`/`~`、`>`、空格组合器/`:matches(regex)` 等均可用（示例中出现 `.grid tr:not(:first-child)`、`:nth-child(1) > a`、`#list dl dt:nth-of-type(2)~dd`、`a[rel=next]`）。
- **不支持** Legado 风格的 `@text`/`@html`/`@href`/`@src` 伪属性，也**没有**选择器内联取值语法。取值方式固定：
  - URL：`element.select(选择器).first().attr("href")`
  - 标题/文本：`element.select(选择器).first().text()`；`titleElement` 为空时退化为整个列表项的 `.text()`
  - 下一页脚本里可自由 `element.selectFirst(...)`、`.attr("href")`、`.html()`、`.text()`
- **`@front:` / `@back:` 拼接**：仅作用于 `searchRules.bookListUrlElement`。实现：按 `@` 分割 → 第 0 段是选择器，之后 `startsWith("front:")` 的段作为前缀、`startsWith("back:")` 的段作为后缀（常量 `CSS_QUERY_FRONT_FLAG="front:"`、`CSS_QUERY_BACK_FLAG="back:"`），最终 `UrlUtil.buildFullURL(document.location(), front + href + back)`。其他选择器字段不解析 `@` 分段。
- `listMainRules.urlElement` 为空时默认 `"a"`；`searchRules.bookListUrlElement` 为空时默认 `"a"`。

#### 2.3.7 JSONPath 抽取（Jayway `com.jayway.jsonpath.JsonPath`）

仓库中实际用到的语法子集：

| 用法 | 示例 |
|---|---|
| 根 + 属性链 | `$.data.content`、`$.content`、`$.ChapterContent`、`$.modelData.content`、`$.data.chapterInfo.content` |
| 根 + 数组通配 | `$.data[*]`、`$.result.list[*]`、`$.pageUtil.pageList[*]`、`$.modelData.chapters[*]`、`$.data.list[*]`、`$.chapterlist[*]`、`$.items[*]` |
| 下标 | `$[index].contUrlSuffix`（通过 `StringUtil.jsonPathRead` 动态拼接） |

- 目录路径要求返回 `List<Map<String,Object>>`（元素按 `itemIdField` 等**平铺 key** 取值，不支持嵌套路径作为字段名）。
- 正文路径返回任意标量/对象，取 `.toString()`；`NextContentLoadTask` 里还强制 `(String) readJson`（非字符串会 ClassCast）。
- 还支持 Jayway 完整能力（过滤器 `$.list[?(@.id==1)]`、递归 `..` 等）——但内置书源未用到；重写时实现「`.` 链 + `[*]` + `[n]` + 可选过滤器」即可覆盖现有规则。

#### 2.3.8 HTTP 请求配置（`util.http.HttpRequestConfigParser` + `HttpUtil`）

`HttpRequestConfigParser(config)`：先把 `config` 当 Gson `JsonObject` 解析；**失败则整串当 URL，method=GET，query/body/header 全空**；成功则：

| 键 | 类型 | 说明 |
|---|---|---|
| `url` | string | 必填（缺 `url`/`method` 会抛 NPE，源码未防御） |
| `method` | string | `GET` / `POST`（其它值 `HttpUtil.commonRequest` 抛 `RuntimeException("不支持的请求方法")`） |
| `queryParams` | map | 拼到 query（GET 与 POST 都会追加到 URL，**不做 URL 编码**，直接 `k=v&`） |
| `bodyParams` | map | 仅 POST：`UrlEncodedFormEntity(formParams, "UTF-8")`（**表单编码，不支持 JSON body**） |
| `header` | map | 逐条 `setHeader` |

支持单引号 JSON（Gson 容许）。示例见 2.2(c)。

`HttpUtil.requestHtml(url, method, queryParams, bodyParams, headers)`（HTML 搜索走这条）：Jsoup `Connection`，`timeout=10000`、`ignoreContentType(true)`、`ignoreHttpErrors(true)`、UA=`ConstUtil.HEADER_USER_AGENT`、`Accept-Encoding: identity`；POST 用 `connection.data(bodyParams)`；状态码 ≥400 抛 `IOException`；对 `EOFException`/`Unexpected end of ZLIB`/`Connection reset`/`Read timed out` 最多重试 **3 次**（延迟 `1000*attempt` ms）。

统一 UA 常量：`Mozilla/5.0 (Windows NT 10.0; Win64; x64) ... Chrome/89.0.4389.128 Safari/537.36`。

#### 2.3.9 页内/章节 URL 补全 `util.comm.UrlUtil`

- 静态 `buildFullURL(baseUrl, relativePath)`：含 `http://`/`https://`/`file://` 直接返回；`/` 开头 → `URI.resolve`；否则把 path 与 relativePath 用 `Paths.normalize` 拼接再 resolve（`./`、`../` 归一化，反斜杠换 `/`）。
- 实例方法 `getFullURL`（注入给 JS 的 `urlUtil` 对象）逻辑相同，非法 base 抛 `RuntimeException`。

### 2.4 正文处理语义速查

| 规则字段 | 执行时机 | 支持的写法 | 返回约定 |
|---|---|---|---|
| `contentHandleRule` | 抽出正文后、`\n→<br/>` 前 | `@js:code`、`<js>code</js>`、新式 `<java><package_import>…</package_import><code>…</code></java>`、旧式 `<java>完整类名.方法名(参数, …)</java>` | 字符串（旧式走 `StringTemplateEngine.render` 把 `${content}` 换成正文，再 `MethodExecutor` 反射调静态方法） |
| `urlDataHandleRule` | 目录项缺 `itemUrlField` 时 | 同上脚本三类 | 章节 URL 字符串 |
| `nextListMainUrl` | 目录首屏完成后 | 必须是脚本 | 下一页 URL，`""`=结束 |
| `nextContentUrl` | 章节首屏完成后 | 必须是脚本 | 下一页 URL，`""`=结束 |
| `searchRules.url` / `listMainRules.url` / `chapterRules.url` | 构 URL 时 | 模板 或 脚本 | URL 字符串 |
| `contentRegexList[]` | 正文 `\n→<br/>`、`\t→&nbsp;` 之后 | `正则@replace:替换` | — |
| 本地 `localFileContentRules` | TXT 逐行 / EPUB 每章 | `s/正则/替换/标志`，多条用换行或 `|||` | — |

**`contentRegexList` 示例**（内置书源）：`"<br\\s*/+>@replace:"`（把 `<br/>`、`<br>` 全删）、`"<p\\s*>\\s*</p>@replace:"`（删空段落）、删 `#content_tip` 广告块的整段正则。

**`ContentRuleApplier`（本地文件替换规则）格式**：`s/正则/替换/标志` 或 `s|正则|替换|标志`（第 2 个字符是分隔符，支持 `\` 转义分隔符）；标志 `g`=replaceAll、`i`=CASE_INSENSITIVE（无 `g` 则 replaceFirst）；多条规则按换行或 `|||` 分割；`applyRulesPerLine` 按 `<br>` 分行逐行应用。帮助文本 `ConstUtil.CONTENT_RULE_HELP`。

### 2.5 脚本系统（JS 与 Java）

**判定**（`util.comm.ScriptCodeUtil.isJavaCodeConfig`）：以 `<java>`…`</java>` 包裹、或以 `<js>` 开头 `</js>` 结尾、或以 `@js:` 开头，即视为脚本配置。`isOldJavaCodeConfig`：`<java>` 且**不含** `<code>` → 旧式反射调用。

**JS 引擎：`util.script.RhinoJsEngine`（Mozilla Rhino）**

- 每次执行 `Context.enter()` + `VERSION_ES6` + `setInterpretedMode(false)`（编译模式）；`sandboxMode=false`（默认），因此**可以 `importPackage`/访问 Java 类**；沙箱模式才 `ClassShutter` 拒绝所有 Java 类并删除 `eval/load/loadClass/quit/print`。
- 绑定：`Context.javaToJS(value)` 注入全局变量；返回值自动转换：`Boolean/Number/String` 原样、`NativeArray`→`Object[]`、`NativeObject`→`Map<String,Object>`、`Wrapper`→unwrap 后 toString、其它→`toString()`。
- 超时：`Executors.newSingleThreadExecutor` + `future.get(timeout)`，默认 **5000ms**，超时返回 `JsResult.error("Execution timed out after …")`。
- 错误格式含 message/source/line/column/script stack。
- `util.script.JsEngineExecutor` 是另一套更完整的 Rhino 封装（编译缓存、指令观察器超时、严格模式），**当前主链路未使用**。

**Java 脚本：**

- 新式：`util.comm.DynamicCodeExecutor` 用 **Janino `SimpleCompiler`** 把 `<package_import>…</package_import>` + `<code>…</code>` 拼成 `public class DynamicCode { … }` 动态编译，按 `methodName`（默认 `execute`）反射调用。
- 旧式：`util.comm.MethodExecutor` 解析 `<java>FQCN.method(a, b, c)</java>`，参数按 `", "` 分割，类型推断（`\d+`→Integer、`\d+\.\d+`→Double、true/false→Boolean、其它→String），反射调静态方法。

**脚本全局变量表（重写时必须逐条提供等价宿主对象）**

| 规则字段 | JS 注入全局 | Java 方法签名 |
|---|---|---|
| `searchRules.url` | `key`, `page`(=1)，外加自动注入 `urlUtil` | `execute(String key, String page)` |
| `listMainRules.url` | `bookInfo`（`BookInfo` 对象：`getBookId/getBookName/getBookUrl/…`） | `execute(String bookId)` 或含 `BookInfo` 字样时 `execute(BookInfo)` |
| `chapterRules.url`（批量生成章节链接） | `result`(目录响应原文), `bookInfo`, `itemIndexList`, `itemIdList`, `paramMap` | `execute(Map paramMap, List indexList, String bookId, List itemIdList)` → `List<String>` |
| `listMainRules.urlDataHandleRule` | 第一路径：`paramMap`(`dataJsonStr`/`menuListJsonStr`) + `itemMap` + `itemId`；下一页路径：`result` + `itemMap` + `itemId` | `execute(Map paramMap, Map itemJson, String itemId)` |
| `listMainRules.nextListMainUrl` | `baseUrl`, `pageIndex`(从2起), `preUrl`, `bodyElementStr`, `bodyElement`(Jsoup `Element`) | `execute(String baseUrl, Integer pageIndex, String previousUrl, String bodyStr, Element bodyElement)` |
| `chapterRules.contentHandleRule` | `content` | 新式 `execute(String content)`；旧式模板 `${content}` + 反射 |
| `chapterRules.nextContentUrl` | `chapterUrl`, `loadingPage`, `preContentUrl`, `prePageContent`, `prePageElement` | `execute(String chapterUrl, int pageCount, String previousUrl, String previousContent)` |
| （所有 JS） | `urlUtil` = `new UrlUtil()`（`getFullURL(baseUrl, rel)`） | — |

### 2.6 书源加载与分组（`SiteRuleService` / `CustomSiteUtil` / `ReaderOrchestrator.initializeSiteInfo`）

1. `selectedCustomSiteRuleKey` 为空 → 读内置 `json/default-site-rule.json`。
2. 等于 `"Default"` → 若 `customSiteRuleGroupMap` 非空则用该分组，否则回落内置 JSON。
3. 其它 → `CustomSiteUtil.getSiteMap().get(key)`，缺失回落内置 JSON。
4. 用 `cacheService.selectedBookSiteIndex`（默认 0，越界归 0）选中 `SiteBean`，写入 `selectedSiteBean/selectedBookInfoRules/selectedChapterRules` 与 `AppStateService.SiteSelectionState`。
5. 搜索时写 `tempSelectedSiteBean/tempSelectedBookSiteIndex`（临时选中，确认章节时才落正式缓存）。

### 2.7 求值流程图（文字版）

```
搜索: SearchDialog → buildSearchUrl(${key}/${page}=1 | {keyword} | 脚本)
      → hasHtml? searchBookListHtml(Jsoup+选择器+@front/@back) : searchBookListApi(HttpUtil+JsonPath)
      → parseSearchResults(bookInfoRules 字段映射) → BookInfo[]
目录: buildListMainUrl(脚本 | ${bookId}模板(!hasHtml) | bookUrl 兜底)
      → (url&&urlDataRule)? JSON: JsonPath → itemId/title/url(字段|脚本|${bookId}/${itemId}模板)
                    : HTML: body.select(listMainElementName) → href/text
      → nextListMainUrl 脚本循环追加（1s/页）
正文: (chapterRules.url&&urlDataRule)? JsonPath : Jsoup.select(contentElementName)
      → contentHandleRule 脚本 → \n→<br/> \t→&nbsp; → contentRegexList 逐条 replaceAll
      → 拼 <h3>标题</h3> → 剥标签得 chapterContentStr → splitStringByMaxCharList(singleLineChars) → 行列表
      → nextContentUrl 脚本循环追加（1s/页，同样走上述清洗）
```

---

## 3. 阅读器状态机

### 3.1 状态存储

**持久（`CacheService` → `w-reader-cache.xml`）**

| 字段 | 类型 | 含义 |
|---|---|---|
| `settings` | `Settings` | 见 §4 |
| `fontFamily/fontSize/fontColorHex/fontBold` | String/int/String/boolean | 正文字体（`fontBold` 默认 `true`） |
| `selectedBookInfo` / `tempSelectedBookInfo` | `BookInfo` | 当前书 / 临时书 |
| `selectedChapterInfo` | `ChapterInfo` | 当前章（含行号） |
| `chapterList` / `chapterUrlList` / `chapterContentList` | `List<String>` | 章名 / 章 URL / 本地模式每章正文 |
| `selectedSiteBean` / `tempSelectedSiteBean` | `SiteBean` | 当前书源 / 临时书源 |
| `selectedBookInfoRules` / `selectedChapterRules` | 规则对象 | 快照 |
| `selectedBookSiteIndex` / `tempSelectedBookSiteIndex` | Integer | 书源下标 |
| `editorMessageVerticalScrollValue` | int | 编辑器提示气泡滚动位置 |
| `isHideText` | boolean | 状态栏隐藏文字 |

**内存（`AppStateService`，非持久）**：`ReaderState{currentBook, currentChapter, currentChapterIndex, chapterNames, chapterUrls, chapterContents, scrollBarValue, switchNextChapterSuccess, autoReadLastReadLineNum}`、`SiteSelectionState{selectedSiteIndex, selectedSiteBean, tempSelectedSiteBean, 四类规则, selectSiteGroupName, siteBeanList}`、`FontState{fontFamily="Source Han Sans SC Normal", fontSize=16, fontColorHex="#cccccc"}`。

**`ChapterInfo`（阅读进度核心）**：`chapterUrl`、`chapterTitle`、`chapterContent`（HTML，已剥 `<style>`）、`chapterContentStr`（纯文本）、`selectedChapterIndex`、**`lastReadLineNum`（当前行，1 起）**、`prevReadLineNum`、`nextReadLineNum`、`chapterContentList`（切好的行数组）。
初始值：`initEmptyChapterInfo()` → last=1, prev=1, next=2；`initChapterInfo(...)` 重置 1/1/2 并按 `singleLineChars` 重切行。

### 3.2 分页逻辑（关键结论）

- **按固定字符数切行，不按可视宽度/行数分页**：`util.data.StringUtil.splitStringByMaxChars(str, maxChars)` = 等长 `substring` 切片（`length/maxChars` 上取整），`maxChars = settings.singleLineChars`（默认 **30**）。
- `chapterContentList` 即“页列表”，**每行 = 一页**（状态栏一次显示一行）。
- 侧边栏模式显示**整章 HTML**（滚动条分页，`scrollBarValue` 记录）；状态栏模式按行号分页；编辑器提示模式按气泡滚动位置。
- 行号更新：`ReaderStatusBarWidget.updateChapterLineNum` **新建** `ChapterInfo` 拷贝并写 `lastReadLineNum=newLineNum`、`prev=max(1,new-1)`、`next=oldLineNum`，再 `setSelectedChapterInfo`（顺带触发书架进度同步）。
- 越界保护：`prevLine` 在 `last<=1` 时不动；`nextLine` 在 `last>=size` 时不动（**不自动翻章**，自动阅读定时器负责翻章）。
- 翻章：`resetChapterLineNum` 重切行 + last=1/prev=1/next=2。
- `showLineNum=true` 时状态栏显示 `lastReadLineNum/total|内容`。

### 3.3 状态转移（网络模式）

```
[空] --搜索选书--> tempSelectedBookInfo + loadBookDirectory
    --选章节--> selectedChapterInfo(index,title,url) + chapterList/chapterUrlList
    --加载内容--> ContentLoadTask → initChapterInfo(html,text,index,singleLineChars)
上/下一章: PrevChapterAction/NextChapterAction → executorServiceShutdown + stopTTS + 滚动归零
    → ChapterNavigator.prev/nextPageChapter → (dataLoadType==NETWORK?远程:本地)
    → 回调 resetChapterLineNum → 若 bodyElement 非空 → loadThisChapterNextContent(nextContentUrl 脚本)
上/下一行: ReaderStatusBarWidget.prev/nextLine（仅状态栏模式有效入口）
本地: dataLoadType=LOCAL 时翻章直接取 chapterContentList[index]
```

`dataLoadType`：`1=NETWORK`（默认）、`2=LOCAL`；目录弹窗、翻章、书架恢复都按它分流。

### 3.4 进度保存与恢复

- **保存**：`BookshelfService.saveReadingProgress(bookInfo, siteBean, siteGroupKey, chapterInfo, scrollBarValue, totalChapters, dataLoadType)` → `BookshelfItem{uniqueKey=siteGroupKey:siteId:bookId, chapterIndex, chapterTitle, scrollBarValue, lastReadLineNum, totalChapters, dataLoadType, addedAt, lastReadAt, inShelf, 元数据}`；`siteId` 空则 `"local"`，`siteGroupKey` 空则 `"Default"`；`bookId` 依次取 `bookId → bookUrl → bookName`。非书架历史超过 50 条按 `lastReadAt` 最旧淘汰。
- **触发点**：每次 `setSelectedChapterInfo`、`setEditorMessageVerticalScrollValue`（`CacheService` 内部 `syncReadingProgressToBookshelf`），以及 `ReaderOrchestrator.saveReadingProgress()`。
- **恢复**：书架打开 → 回查书源 → 恢复 `dataLoadType` → 重新加载目录 → 按 `chapterIndex` 取章 → `chapterInfo.setLastReadLineNum(item.getLastReadLineNum())`（气泡模式还会恢复 `scrollBarValue`）。
- `AppStateService.ReaderState.scrollBarValue` / `autoReadLastReadLineNum` 为运行时辅助（自动阅读记录上次行号）。

### 3.5 定时器

- 自动阅读：单线程 `ScheduledExecutorService`，周期 = `autoReadTime` 秒（float，允许小数；≤0 回落 5s）；任务末尾若已到最后一行 → 滚动归零 + 自动翻章。
- 自动滚屏：单线程 `ScheduledExecutorService`，周期 `1000/fps`；步长随可见高度与速度百分比计算；鼠标悬停暂停；到底自停；`autoScrollSpeed==0` 视为关闭，`startAutoScroll` 直接拒绝。

---

## 4. 设置项（`model.Settings` + `ui.WReaderSettingForm` + `util.SettingConstants` + `config.yml`）

持久位置：`Settings` 对象整体存于 `CacheService`（`w-reader-cache.xml`）；`apply()` 写回 `cacheService.setSettings(settings)`。

| 键（Settings 字段） | 类型 | 默认值（config.yml） | 取值范围/说明 |
|---|---|---|---|
| `singleLineChars` | int | **30** | 单行最大字数（分页切行长度）；输入框仅数字 |
| `showLineNum` | boolean | **false** | 状态栏显示 `行/总|` |
| `displayType` | int | **1** | 1=侧边栏（UI 仅提供 1/2 单选）、2=底部状态栏、3=编辑器横幅（未上线）、4=控制台终端（未实现） |
| `dataLoadType` | int | **1** | 1=网络、2=本地（随本地文件加载/书架恢复切换） |
| `charset` | String | **"GBK"** | 分组下拉（`CharsetGroupComboBox`），本地 TXT/EPUB 解码 |
| `autoReadTime` | float | **5** | 自动阅读间隔秒（允许小数，`DecimalDocumentFilter`） |
| `autoScrollSpeed` | Integer | **20** | 选项 `{0,5,10,15,20,30,50,80,100}`（%可见区/秒），0=关闭 |
| `autoScrollFps` | Integer | **60** | 选项 `{15,24,30,60}` |
| `showLocalImg` | boolean | **false**（config.yml 无此项） | 仅 EPUB 抽图显示 |
| `localFileContentRules` | String | **""** | 本地替换规则 `s/正则/替换/标志`，多条换行或 `|||` |
| `mainIconStyle` | int | **1** | 1=默认、2=浅色、3=镂空（`ICON_STYLE_NAMES`） |
| `editorHintWidth` | int | **350** | 编辑器提示气泡宽；选项 `{100,200,250,300,350,400,450,500,600,700,800}` |
| `editorHintHeight` | int | **200** | 选项 `{100,150,200,250,300,350,400,450,500,600,700,800}` |
| `customSiteRuleTextAreaType` | int | **1** | 1=IDEA 代码编辑器（常量 `CUSTOM_SITE_RULE_TEXT_AREA_TYPE_EDITOR`）、2=普通文本框（注意 `Settings` 字段注释与常量定义相反，以常量/config.yml 为准） |
| `ttsEngine` | String | **null → "edge"** | `TtsEngineEnum.EDGE("edge")` / `MIMO("mimo")` |
| `mimoApiKey` | String | 无 | **不存 Settings**，存 PasswordSafe（`W-Reader.MimoApiKey`） |
| `mimoModelType` | String | **null → `mimo-v2.5-tts`** | `mimo-v2.5-tts` / `mimo-v2.5-tts-voicedesign` / `mimo-v2.5-tts-voiceclone`（不支持） |
| `mimoVoiceDescription` | String | "" | VoiceDesign 音色描述 / 自然语言风格指令 |
| `voiceRole` | String | **"晓晓"** | Edge=音色昵称（`VoiceRole` 枚举 + `EdgeTTS-Role-Style.json`）；MiMo=保存 `Voice.getValue()` |
| `audioTimeout` | int | **30** | 听书超时秒 |
| `rate` | Float | **1.0** | 语速 `{0.25,0.5,0.75,1.0,1.25,1.5,2.0,3.0}` |
| `volume` | Integer | **100** | 音量 `{0,10,…,100}` |
| `audioStyle` | String | **"默认"** | Edge/MiMo 音频风格标签 |
| `mimoStyleControlType` | int | **0（未设，自动推断）** | 1=音频标签控制、2=自然语言控制；`<=0` 时：`mimoVoiceDescription` 非空→2，否则→1 |
| `mimoStreamMode` | boolean | **true** | true=流式、false=非流式（仅 MiMo） |

**不在 Settings、但属于“设置”的持久项（`CacheService`）**：`fontFamily`（空/`JetBrains Mono`→ `ConstUtil.DEFAULT_FONT_FAMILY`）、`fontSize`（0→**14** `DEFAULT_FONT_SIZE`）、`fontColorHex`（空→当前 IDE 前景色 / `DEFAULT_FONT_COLOR_HEX=#FFFFFF`）、`fontBold`（默认 **true**）、`isHideText`、`editorMessageVerticalScrollValue`。

**`SettingConstants` 其它常量**：`AUTO_READ_TIME_DEFAULT=5f`、`AUTO_SCROLL_SPEED_DEFAULT=20`、`AUTO_SCROLL_FPS_DEFAULT=60`、`ICON_STYLE_*`、`RATE_OPTIONS`、`VOLUME_OPTIONS`、`VOICE_DESC_PRESETS`（7 条音色描述）、`VOICE_STYLE_PRESETS`（15 条风格指令）、预设对话框尺寸 550×350、`BORDER_TITLE_*`、联系方式 HTML。

**`config.yml` 附加配置**：`allowFileExtension: [txt, epub]`；`language`（按扩展名给 `commentStart/commentEnd/commentLine`：java/kt/js/html/xml/css/py/cpp/php/rs/go/yaml/yml）；`siteList`（与 `default-site-rule.json` 等价的内置书源 YAML 版，含 10+ 站点）；`version: 0.5.6`。

---

## 5. TTS（`tts/`）

### 5.1 引擎选择

`TtsService.speakChapterContent(text)`：`settings.ttsEngine == "mimo"` → MiMo 分支，否则 Edge 分支。朗读文本 = `chapterTitle + "。\n" + chapterContentStr`（`ReaderOrchestrator.ttsChapterContent`）。文本先 `cleanTextForTTS` 去特殊字符，按标点切块（`MAX_CHUNK_LENGTH = 1000` 字/批）。

### 5.2 Edge TTS（`tts.edge.EdgeTTS`）

- **传输：WebSocket** — `org.java_websocket.client.WebSocketClient` 连 `wss://eastasia.api.speech.microsoft.com/cognitiveservices/websocket/v1`（Origin `https://speech.microsoft.com`，Edge UA）。
- 流程：`synthesize(text)` → 文本队列（单段 ≤ **500** 字 `MAX_TEXT_LENGTH`，按标点 `findLastPunctuation` 切）→ `sendVoiceFormat()` / `sendSSMLMsg()`（`SSMLPayload`，含 `VoiceRole/VoiceStyle/VoiceFormat`、rate、volume）→ 收二进制帧，`turn.start`/`turn.end` 标记边界 → `PipedInputStream` → **`javazoom.jl.player.advanced.AdvancedPlayer`（JLayer MP3 解码）→ 系统声卡**。
- 连接复用上限 `MAX_WS_CONNECTIONS = 5`，超出重建连接；连接超时可配 `connectionTimeoutMillis`（默认 30000，由 `resolveConnectionTimeoutMillis` 用 `audioTimeout` 推导）。
- 音色/风格：`VoiceRole` 枚举 + `resources/json/EdgeTTS-Role-Style.json`（`VoiceRoleStyle` 读取）、`VoiceStyle`；`TtsService.configureEdgeTTS` 把 `voiceRole/rate(+0%)/volume(+0%)/audioStyle` 写入。
- 暂停/恢复：`isPaused` 标志（`pause/resume`），播放线程轮询。

### 5.3 MiMo TTS（`tts.mimo.*`）

- **传输：普通 HTTP POST**（`HttpURLConnection`）到 `https://api.xiaomimimo.com/v1/chat/completions`（`MimoTTSConfig.DEFAULT_BASE_URL + DEFAULT_SUFFIX_URL`），`Content-Type: application/json`，带 `Authorization: Bearer <apiKey>`。
- **流式**（`StreamTTSPlayer`）：读 SSE/分块响应，取 `choices[0].message.audio.data`（base64）→ 解码 PCM → `PCMStreamPlayer`（`javax.sound.sampled.SourceDataLine`）边收边播；带 `audioQueue`、`END_MARKER`、进度回调 `onSynthesizeStart/Progress/onChunkPlayed`。
- **非流式**（`NonStreamTTSPlayer`）：整段请求 → `choices[0].message.audio.data` base64 → MP3 字节 → **JLayer `AdvancedPlayer`** 播放（`MP3FilePlayer`），先切块预合成（`PREFETCH_QUEUE_SIZE` 预取）。
- 模型：`MimoModel.PRESET`（`mimo-v2.5-tts`，风格标签/自然语言风格指令）、`VOICE_DESIGN`（`-voicedesign`，音色描述）、`VOICE_CLONE`（`-voiceclone`，直接「暂未支持」）。
- 风格控制：`mimoStyleControlType==2` 时把 `mimoVoiceDescription` 当作 `audioStyle` 传入；`applyStyleTag` 在正文里插风格标签。
- API Key 由 `CredentialService` 从 PasswordSafe 读取，未配置则通知「请先在设置中配置 MiMo TTS API Key」。

### 5.4 暂停/停止/状态

`TtsService.stopTTS/pauseTTS/resumeTTS/isPaused/isPlaying` 维护 `currentEngine`（`EdgeTtsEngineWrapper` / `MimoTtsEngineWrapper` 实现 `TtsEngine` 接口 `synthesize/start/stop/dispose/isPlaying/pause/resume/isPaused/setOnComplete/setOnError`），失败走 IntelliJ `Notification`（`notifyFailure`）。

### 5.5 WASM 沙箱可移植性结论

| 依赖 | 结论 |
|---|---|
| Edge TTS 的 **wss:// WebSocket** | **不可移植**（`net.fetch` 仅 HTTP(S)；无 WebSocket API）→ Edge 引擎在 OpenIDEA 中**无法实现** |
| JLayer MP3 解码 + `javax.sound` 声卡输出 | **不可移植**（WASM 无音频设备、无 `javax.sound`）→ 需改为「合成后存文件/交给宿主播放」或直接砍掉 |
| MiMo 的 HTTP POST + base64 音频 | **网络请求可移植**（net.fetch），但**播放不可移植**；可选降级：只做「合成并保存 MP3」或调用宿主提供的播放能力（若 OpenIDEA 没有，则标记为无法实现） |
| `SourceDataLine` PCM 流播 | 不可移植 |
| PasswordSafe 存 API Key | 改 storage 键值存储（无安全存储，需在文档中注明明文风险） |
| 文本切块、风格控制、模型选择等纯逻辑 | **可移植**（Rust 直接重写） |

---

## 6. 不可移植项清单（IntelliJ / JVM → OpenIDEA）

### 6.1 IntelliJ 平台依赖

| 原实现 | 依赖点 | OpenIDEA（Rust WASM）替代 / 结论 |
|---|---|---|
| 侧边栏阅读窗口 | `ToolWindowManager`/`ToolWindowFactory`/`ToolWindowType.SLIDING`/`ContentFactory` | **可替代**：HTML 工具窗口视图（`WReaderToolWindow` 的 JTextPane HTML 渲染 → 视图内 HTML/CSS 渲染） |
| 状态栏一行文字 + 点击弹菜单 | `StatusBarWidgetFactory`/`CustomStatusBarWidget`/`JBPopupFactory` | **可替代**：状态栏项（单行文本 + 点击展开命令列表） |
| 设置页 | `Configurable`/`applicationConfigurable`/`ShowSettingsUtil`/`.form` 界面设计器 | **可替代**：settings schema（声明式字段），`apply` 语义要自己实现（源码里 apply 里还重建工具窗口/状态栏） |
| 文件选择器 | `FileChooser.chooseFile`/`VirtualFile` | **可替代**：`pick_file`（拿到字节后本地解析；`file://` URL 路径不可用，EPUB 抽图需内存/blob） |
| 后台任务与进度 | `Task.Backgroundable`/`ProgressIndicator`/`checkCanceled`/`ApplicationManager.invokeLater` | **可替代**：async/await + 取消令牌；所有 UI 回调需显式回主线程 |
| 对话框/提示 | `Messages.showXxxDialog`、`MessageDialogUtil`、`HintManager.showInformationHint`（编辑器气泡）、`JColorChooser`、`JBList/JBScrollPane/JBSplitter`、`DialogBuilder` | **部分可替代**：普通弹窗/输入框/颜色选择可用 HTML 对话框；**编辑器内 HintManager 气泡、按光标定位的 inlay 提示无法实现**（除非 OpenIDEA 提供编辑器装饰 API） |
| 代码注释块插入 | `WriteCommandAction`、`Document.insertString`、`CaretModel`、`config.yml` 注释符 | **看 OpenIDEA 是否暴露编辑器写入/光标 API**；否则降级为「复制到剪贴板」或标记无法实现 |
| 编辑器横幅通知 | `EditorNotificationProvider`（源码已存在但未注册） | **无法实现**（除非有编辑器顶部通知 API），保持“未上线” |
| 自定义书源编辑器 | IDEA 代码编辑器（行号/高亮/折叠）+ PSI `CodeStyleManager.reformat` + `ReformatCode` 快捷键 | **降级**：多行输入框 + 自写 JSON 格式化（PSI 格式化不可移植） |
| 主题/图标 | `EditorColorsManager` 主题监听、`AllIcons`、`WReaderIcons`、SVG 资源 | **可替代**：随宿主主题的 CSS 变量 + 内置 SVG/PNG 图标 |
| 持久化 | `PersistentStateComponent` + XML（`XmlSerializerUtil`） | **可替代**：storage 键值存储（建议按 `settings` / `siteRules` / `bookshelf` / `cache` 四个 key 存 JSON） |
| 凭证 | `PasswordSafe` | **降级**：storage 明文 + 风险提示 |
| 通知中心 | `Notifications`/`NotificationType` | **可替代**：宿主 toast/状态栏消息 |
| 窗口焦点失焦隐藏 | `WindowManager.getFrame` + `WindowAdapter` | **无法实现**（HTML 视图无失焦事件）→ 需改为手动开关 |
| 消息总线主题监听 | `MessageBus TOPIC` | 改为宿主事件订阅或轮询 |
| 旧缓存迁移 | `CacheMigrationUtil`（BookSiteInfo→SiteBean） | 无需迁移（新实现直接用 SiteBean） |

### 6.2 JVM / 第三方库依赖

| 依赖 | 用途 | OpenIDEA 结论 |
|---|---|---|
| **Mozilla Rhino**（`org.mozilla.javascript`） | 所有 `@js:` / `<js>` 脚本规则；**可调用 Java 对象**（`Element`、`BookInfo`、`urlUtil`、`java.lang.System.currentTimeMillis()`） | 需换 WASM 内 JS 引擎（QuickJS/boa 等）。**纯 JS 语法可移植；`java.*` 调用不可移植**，必须提供宿主 shim：`urlUtil.getFullURL`、`element.selectFirst/select/attr/html/text`、`bookInfo.getXxx()`、`Date`、`String/RegExp` 标准库。老规则里的 Java 互操作需要逐一映射或判定不兼容 |
| **Janino 动态编译**（`org.codehaus.janino.SimpleCompiler`） | `<java><package_import>…<code>…` 脚本规则 | **无法实现**（WASM 内不能编译 Java）→ 只能：识别后提示「Java 规则不支持，请改写为 JS」，或提供 JS 等价重写 |
| **反射调用**（`MethodExecutor`，`<java>类.方法(参数)`） | 旧式 `contentHandleRule`（如 `AESDecryption.aesBase64DecodeToTransStr(...)`、`StringUtil.base64Decode(...)`） | **无法实现** → 这些内置书源规则必须改成 JS 实现（base64 解码 JS 可写；AES 见下） |
| **AES**（`javax.crypto`，`AES/CBC/NoPadding`，`EncryptUtils.md5`） | 部分书源正文解密（读书阁 `contentHandleRule`）、书旗目录 sign MD5 | **可移植但需重写**：Rust `aes`/`cbc`/`md5` crate + 明确 key/iv/padding 规则；只能作为**硬编码白名单能力**暴露给规则（不可能开放任意 Java） |
| **Apache HttpClient**（`HttpClients`/`HttpPost`/`UrlEncodedFormEntity`） | API 类请求（目录/正文/下一页） | **可替代**：`net.fetch`（注意：仅 HTTP(S)、仅 GET/POST、表单编码需自行实现、无自定义 SSL/重试策略 → 重试要自己写） |
| **Jsoup** | HTML 解析与 CSS 选择器 | **可替代**：Rust `scraper`/`ego-tree`（CSS 选择器子集）。需核对 Jsoup 特有语法（`:not(:first-child)`、`:nth-of-type(2)~dd`、`:matches()`）在所选库中的支持度 |
| **Gson / Jackson** | JSON 解析、请求配置串 | 可替代 `serde_json` |
| **Jayway JsonPath** | JSONPath 规则 | 可替代 `jsonpath-rust` 等，但需覆盖 `$.a[*]`、`$[n]`、过滤器 |
| **snakeyaml** | 读 `config.yml` | 可替代 `serde_yaml`/`yaml-rust`（或把 config.yml 预编译进代码） |
| **epub4j**（`io.documentnode.epub4j`） | EPUB 解析（spine/metadata/resources） | **可移植但需重写**：Rust `zip` + 自写 OPF/NCX/nav 解析；注意 epub4j 的容错行为差异 |
| **commons-io / ImageIO / 临时目录** | EPUB 抽图、格式转换（`convertImgToJPG`）、图片尺寸读取 | 文件系统不可用 → 抽图改为**内存中读字节 + blob URL**；格式转换能力受限（WebP/BMP 等需 crate 支持） |
| **commons-lang3 / commons-text** | `normalizeSpace`、`unescapeHtml4`、`StringUtils` | 需自实现（HTML entity 解码可用 `html-escape` 类 crate；注意 `unescapeHtml4` 语义） |
| **JLayer（javazoom）** | Edge/MiMo MP3 解码播放 | **不可移植**（无音频输出）；若只做「下载音频」，MP3 解码可选 `minimp3`/`symphonia` |
| **java-WebSocket** | Edge TTS | **不可移植**（无 WebSocket、无 wss） |
| **`javax.sound`（SourceDataLine/AudioSystem）** | PCM/MP3 播放 | **不可移植** |
| **`Thread.sleep` / `ScheduledExecutorService`** | 自动阅读、滚屏、分页间隔 1s | 可替代：JS `setTimeout/setInterval` 或 Rust async timer；**注意 WASM 单线程**，所有“后台线程”要改成异步 |
| **Swing 事件线程（EDT）模型** | `SwingUtilities.invokeLater`、`invokeLater` 回调 | 改为宿主主线程调度约定 |
| **`java.io.File` / `java.io.tmpdir` / `VirtualFile`** | 本地文件、EPUB 临时图、自定义书源临时 JSON（`.idea/w-reader/…`） | 本地文件只能 `pick_file` 一次性读入；**写临时文件不可用** → 自定义书源直接存 storage |
| **`Charset`（GBK 等）解码** | 本地 TXT/EPUB | **可移植**：`encoding_rs`（必须保留 GBK/GB18030/Big5 等选项） |
| **正则语义差异** | `contentRegexList`、TXT 章节正则、`ContentRuleApplier` 均为 **Java 正则**（`(?m)`、`(?s)`、`\p{Zs}`、`[0-9０-９]`、lookahead 等） | 需选支持 Java 正则语法的 Rust crate（如 `regex` + 语法差异适配，`\p{Zs}` 与内联 flag 支持情况要核对）；**这是规则兼容性的高风险点** |
| **字符串切片语义** | `splitStringByMaxChars` 按 `String.length()`（UTF-16 code unit）切 | Rust 按 `char`/byte 切会导致行数不同 → 需按 UTF-16 code unit 或明确按 char 重定义 |

### 6.3 结论摘要

- **可直接移植**：SiteBean 数据结构、模板引擎（`${}` + 四则运算）、CSS/JSONPath/正则抽取流程、`@replace:` 规则、`s///` 规则、分页行切分、状态机与进度（书架）、设置项、TXT 加载、Legado→SiteBean 转换（纯数据变换）、AI 生成书源的**协议层**（OpenAI 兼容 HTTP + 工具调用循环）。
- **需要替代**：HTML 渲染窗口→HTML 视图；Swing 对话框→宿主弹窗/输入框；持久化 XML→storage；文件选择→`pick_file`；后台线程→async；JS 引擎→WASM JS 引擎 + 宿主 shim；HTML 解析→Rust CSS 选择器库；JSONPath/正则→Rust 等价实现；密码→storage。
- **无法实现**：Edge TTS（WebSocket + 本地声卡播放）、任何 TTS 播放（无音频输出）、`<java>` 动态编译与反射规则、编辑器内 HintManager 气泡、代码注释块写入编辑器（取决于宿主编辑器 API）、编辑器横幅通知、失焦自动隐藏、IDEA 代码编辑器/PSI 格式化、PasswordSafe 级安全存储。
