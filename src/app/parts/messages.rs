//! 视图/弹窗消息处理：handle_message 按来源分发到各 handle_*_op。
use super::*;

impl Session {
    // ---------------- 视图消息 ----------------

    /// 处理来自阅读页面的一条 JSON 消息。
    /// 处理来自视图/弹窗页面的一条 JSON 消息。`view` 是来源 id：
    /// `reader`（工具窗口）或六个弹窗
    /// （`search`/`toc`/`shelf`/`load-local`/`site-rules`/`tts-presets`）。
    pub fn handle_message(&mut self, raw: &str, ctx: &Invocation, view: &str) -> Result<(), Error> {
        self.load();
        let v: Value = serde_json::from_str(raw).map_err(|_| Error::Invalid("bad message".into()))?;
        let op = v.get("op").and_then(Value::as_str).unwrap_or_default().to_owned();
        match view {
            DIALOG_SEARCH => self.handle_search_op(&op, &v),
            DIALOG_TOC => self.handle_toc_op(&op, &v),
            DIALOG_SHELF => self.handle_shelf_op(&op, &v),
            DIALOG_LOCAL => self.handle_local_op(&op, &v, ctx),
            DIALOG_TTS_PRESETS => self.handle_tts_presets_op(&op, &v),
            DIALOG_SITE_RULES => self.handle_site_rules_op(&op, &v),
            _ => {
                // 阅读页消息都来自当前活动的视图（三个预设视图之一）：
                // 记录下来，`push_state` 把状态推给它而不是写死主视图。
                self.active_reader_view = Some(view.to_owned());
                self.handle_reader_op(&op, &v)
            }
        }
    }

    // ---------------- 阅读页（工具窗口）消息 ----------------

    pub(super) fn handle_reader_op(&mut self, op: &str, v: &Value) -> Result<(), Error> {
        let num = |k: &str| v.get(k).and_then(Value::as_u64).unwrap_or(0) as usize;
        let sval = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default().to_owned();
        // 每条消息都从干净的 status 开始；各分支负责写入错误。
        self.status.clear();

        match op {
            "ready" | "focus" => self.push_state(),
            // 工具栏按钮：打开四个原版弹窗之一。
            "dialog" => {
                let name = sval("name");
                match self.open_dialog(&name) {
                    Ok(()) => {}
                    Err(Error::Failed(msg)) => {
                        self.set_status(format!("error:{msg}"));
                        self.push_state();
                    }
                    Err(e) => return Err(e),
                }
            }
            "goto-line" => {
                self.goto_line(num("n"))?;
                self.push_state();
            }
            "next-line" => {
                let auto = v.get("auto").and_then(Value::as_bool).unwrap_or(false);
                // 到达末尾且不自动换章不算错误。
                let _ = self.next_line(auto);
                self.push_state();
            }
            "prev-line" => {
                let _ = self.prev_line();
                self.push_state();
            }
            "next-chapter" => {
                let r = self.next_chapter();
                if let Err(e) = r {
                    self.set_status(format!("error:{e}"));
                }
                self.push_state();
            }
            "prev-chapter" => {
                let r = self.prev_chapter();
                if let Err(e) = r {
                    self.set_status(format!("error:{e}"));
                }
                self.push_state();
            }
            "font" => {
                let dir = sval("dir");
                let delta = num("delta").max(1) as i32;
                self.adjust_font(if dir == "sub" { -delta } else { delta });
                self.push_state();
            }
            "auto-read" => {
                self.auto_read = v.get("on").and_then(Value::as_bool).unwrap_or(false);
                self.push_state();
            }
            "auto-scroll" => {
                self.auto_scroll = v.get("on").and_then(Value::as_bool).unwrap_or(false);
                self.push_state();
            }
            "shelf-add" => match self.toggle_shelf() {
                Ok(true) => {
                    self.set_status("已加入书架");
                    self.push_state();
                }
                Ok(false) => {
                    self.set_status("已移出书架");
                    self.push_state();
                }
                Err(e) => {
                    self.set_status(format!("error:{e}"));
                    self.push_state();
                }
            },
            "clear-status" => {
                self.status.clear();
                self.push_state();
            }
            // ---- 仅工具栏使用的 op（page.html 中的图标按钮） ----
            // 听书：开始/停止切换（原版 AudioReadingAction）；失败时
            // toggle_listen 内部写状态行并通知。
            "listen" => {
                self.toggle_listen();
                self.push_state();
            }
            // 页面播完一块请求下一块（末块时会话自然结束）。
            "tts-next" => {
                self.advance_tts();
                self.push_state();
            }
            // 页面侧播放异常兜底：结束会话。
            "tts-stop" => {
                self.stop_tts();
                self.push_state();
            }
            // 页面侧播放失败（自动播放拦截/解码错误等）：结束会话并给出具体原因。
            "tts-error" => {
                let reason = v.get("reason").and_then(Value::as_str).unwrap_or("播放失败");
                Self::notify_err(&format!("听书失败：{reason}"));
                self.set_status(format!("error:听书失败：{reason}"));
                self.stop_tts();
                self.push_state();
            }
            // 末块播完：结束会话并提示（原版「合成完成」通知语义）。
            "tts-finished" => {
                if self.tts.active {
                    self.stop_tts();
                    Self::notify_info("本章朗读完毕");
                }
                self.push_state();
            }
            "settings" => match host::open_settings(None) {
                Ok(()) => {}
                Err(e) => Self::notify_err(&format!("打开设置失败: {e}")),
            },
            "color" => {
                let hex = sval("hex");
                if hex.starts_with('#') && hex.len() == 7 && hex[1..].chars().all(|c| c.is_ascii_hexdigit()) {
                    self.state.font_color = Some(hex);
                    self.save_state();
                    self.set_status("文字颜色已更新");
                } else {
                    self.set_status("error:无效的颜色值");
                }
                self.push_state();
            }
            "help" => Self::notify_info(&help_text()),
            "book-info" => {
                let info = self.book_info_text();
                Self::notify_info(&info);
            }
            _ => {}
        }
        Ok(())
    }

    // ---------------- 搜索弹窗消息 ----------------

    pub(super) fn handle_search_op(&mut self, op: &str, v: &Value) -> Result<(), Error> {
        let num = |k: &str| v.get(k).and_then(Value::as_u64).unwrap_or(0) as usize;
        let sval = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default().to_owned();
        match op {
            "ready" => self.push_to(DIALOG_SEARCH, self.search_state_json()),
            // 切换书源分组（原版 siteGroupComboBox 监听：写 selected key
            // 并刷新书源下拉）。
            "group" => {
                let key = sval("key");
                self.search_status.clear();
                match self.switch_group(&key) {
                    Ok(()) => {}
                    Err(e) => {
                        Self::notify_err(&e);
                        self.search_status = format!("error:{e}");
                    }
                }
                self.push_to(DIALOG_SEARCH, self.search_state_json());
            }
            // 搜索：先清空结果与待选目录（原版 executeSearch 前 clear）。
            "search" => {
                let keyword = sval("keyword");
                let site = sval("site");
                self.search_results.clear();
                self.pending_toc.clear();
                self.pending_book_idx = 0;
                self.search_seq += 1;
                self.search_status.clear();
                match self.search(&keyword, &site) {
                    Ok(n) => self.search_status = format!("找到 {n} 本书"),
                    Err(e) => {
                        Self::notify_err(&e);
                        self.search_status = format!("error:{e}");
                    }
                }
                self.push_to(DIALOG_SEARCH, self.search_state_json());
            }
            // 选书：只抓取目录到 pending（原版 loadBookDirectory 不写缓存）。
            "select-book" => {
                let idx = num("index");
                self.pending_toc.clear();
                self.book_seq += 1;
                self.search_status.clear();
                let r = self
                    .search_results
                    .get(idx)
                    .cloned()
                    .ok_or_else(|| "搜索结果已失效，请重新搜索".to_owned())
                    .and_then(|book| self.fetch_toc(&book));
                match r {
                    Ok(toc) => self.pending_toc = toc,
                    Err(e) => {
                        Self::notify_err(&e);
                        self.search_status = format!("error:{e}");
                    }
                }
                self.push_to(DIALOG_SEARCH, self.search_state_json());
            }
            // 点章节：提交书 + 目录，打开该章（原版 handleChapterSelection）。
            "select-chapter" => {
                let idx = num("index");
                match self.commit_pending_chapter(idx) {
                    Ok(()) => {
                        self.search_status.clear();
                        self.push_state();
                    }
                    Err(e) => {
                        Self::notify_err(&e);
                        self.search_status = format!("error:{e}");
                    }
                }
                self.push_to(DIALOG_SEARCH, self.search_state_json());
            }
            _ => {}
        }
        Ok(())
    }

    // ---------------- 目录弹窗消息 ----------------

    pub(super) fn handle_toc_op(&mut self, op: &str, v: &Value) -> Result<(), Error> {
        let num = |k: &str| v.get(k).and_then(Value::as_u64).unwrap_or(0) as usize;
        match op {
            "ready" => self.push_to(DIALOG_TOC, self.toc_state_json()),
            // 点章节：加载正文；停自动阅读（原版 ChapterListAction 停定时器）。
            "select" => {
                let idx = num("index");
                self.auto_read = false;
                self.toc_status.clear();
                match self.open_chapter(idx) {
                    Ok(()) => self.push_state(),
                    Err(e) => {
                        Self::notify_err(&e);
                        self.toc_status = format!("error:{e}");
                    }
                }
                self.push_to(DIALOG_TOC, self.toc_state_json());
            }
            // 刷新目录：本地提示无需刷新；网络重抓目录但不重载正文。
            "refresh" => {
                if self.state.data_load_type == 2 {
                    Self::notify_info("本地文件目录无需刷新");
                    self.toc_status = "本地文件目录无需刷新".into();
                } else if self.state.book.is_none() {
                    Self::notify_err("未找到书籍信息，无法刷新");
                    self.toc_status = "error:未找到书籍信息，无法刷新".into();
                } else {
                    let book = self.state.book.clone().expect("checked");
                    match self.fetch_toc(&book) {
                        Ok(toc) => {
                            self.state.toc = toc;
                            if self.state.chapter_idx >= self.state.toc.len() {
                                self.state.chapter_idx = self.state.toc.len().saturating_sub(1);
                            }
                            self.save_state();
                            self.toc_status.clear();
                            self.push_state();
                        }
                        Err(e) => {
                            Self::notify_err(&e);
                            self.toc_status = format!("error:{e}");
                        }
                    }
                }
                self.push_to(DIALOG_TOC, self.toc_state_json());
            }
            _ => {}
        }
        Ok(())
    }

    // ---------------- 书架弹窗消息 ----------------

    pub(super) fn handle_shelf_op(&mut self, op: &str, v: &Value) -> Result<(), Error> {
        let sval = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default().to_owned();
        match op {
            "ready" | "refresh" => self.push_to(DIALOG_SHELF, self.shelf_state_json()),
            // 打开阅读：网络书重载目录、本地书重读文件（弹窗保持打开）。
            "open" => {
                let key = sval("key");
                self.shelf_status.clear();
                match self.open_shelf(&key) {
                    Ok(()) => self.push_state(),
                    Err(e) => {
                        Self::notify_err(&e);
                        self.shelf_status = format!("error:{e}");
                    }
                }
                self.push_to(DIALOG_SHELF, self.shelf_state_json());
            }
            // 移出书架：确认后转为历史条目（原版 removeFromShelf）。
            "remove" => {
                let key = sval("key");
                let name = self
                    .shelf
                    .iter()
                    .find(|s| s.unique_key == key)
                    .map(|s| s.book_name.clone())
                    .unwrap_or_default();
                match host::confirm(
                    "移出书架",
                    &format!("确定将《{name}》移出书架吗？阅读进度会保留在历史记录中。"),
                ) {
                    Ok(true) => {
                        if let Some(e) = self.shelf.iter_mut().find(|s| s.unique_key == key) {
                            e.in_shelf = false;
                            e.added_at = 0;
                        }
                        self.save_shelf();
                    }
                    Ok(false) => {}
                    Err(e) => Self::notify_err(&format!("{e}")),
                }
                self.push_to(DIALOG_SHELF, self.shelf_state_json());
            }
            _ => {}
        }
        Ok(())
    }

    // ---------------- 加载本地文件弹窗消息 ----------------

    pub(super) fn handle_local_op(&mut self, op: &str, v: &Value, ctx: &Invocation) -> Result<(), Error> {
        match op {
            "ready" => self.push_to(DIALOG_LOCAL, self.local_state_json()),
            // 字符集 / 显示图片改动即持久化（原版 action listener 即写 settings）。
            "cfg" => {
                let mut cfg = Self::local_cfg();
                if let Some(c) = v.get("charset").and_then(Value::as_str) {
                    cfg.charset = c.to_owned();
                }
                if let Some(b) = v.get("showLocalImg").and_then(Value::as_bool) {
                    cfg.show_local_img = b;
                }
                Self::save_local_cfg(&cfg);
                self.push_to(DIALOG_LOCAL, self.local_state_json());
            }
            // OK：四项一并保存 → 打开文件选择器并加载（原版 OK 语义）。
            "ok" => {
                let cfg = LocalCfg {
                    charset: v.get("charset").and_then(Value::as_str).unwrap_or_default().to_owned(),
                    show_local_img: v.get("showLocalImg").and_then(Value::as_bool).unwrap_or(false),
                    txt_chapter_regex: v
                        .get("regex")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                    content_rules: v.get("rules").and_then(Value::as_str).unwrap_or_default().to_owned(),
                };
                Self::save_local_cfg(&cfg);
                self.local_status.clear();
                match self.pick_and_load_local(ctx) {
                    Ok(()) => {
                        Self::notify_info("加载成功");
                        self.set_status("本地文件加载成功");
                        self.push_state();
                    }
                    Err(e) if e == "已取消" => {}
                    Err(e) => {
                        Self::notify_err(&e);
                        self.set_status(format!("error:{e}"));
                        self.push_state();
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    // ---------------- TTS 预设弹窗消息（原版 WReaderSettingForm.showVoiceDescPresetDialog） ----------------

    pub(super) fn handle_tts_presets_op(&mut self, op: &str, v: &Value) -> Result<(), Error> {
        match op {
            "ready" => self.push_to(DIALOG_TTS_PRESETS, self.tts_presets_state_json()),
            // 确定：文本区内容写为覆盖（弹窗文本区可编辑，预设可微调；设置页
            // 值不可程序化写入——SDK 设置接口只读）。text 为空 = 清除覆盖；
            // 无 text 键（旧协议/测试）按 idx 查预设全文。页面发送后自行关闭。
            "apply" => {
                let idx = v.get("idx").and_then(Value::as_u64).unwrap_or(u64::MAX) as usize;
                let (label, presets) = Self::tts_presets_for(&Self::mimo_style_mode());
                match v.get("text") {
                    Some(t) => {
                        let text = t.as_str().unwrap_or("").trim();
                        if text.is_empty() {
                            Self::save_tts_desc_override("");
                            Self::notify_info("覆盖内容为空，已清除预设覆盖");
                        } else {
                            Self::save_tts_desc_override(text);
                            match presets.get(idx) {
                                Some(p) => Self::notify_info(&format!("已应用预设「{}」（{}）", p.name, label)),
                                None => Self::notify_info("已应用文本覆盖"),
                            }
                        }
                    }
                    None => match presets.get(idx) {
                        Some(p) => {
                            Self::save_tts_desc_override(&p.text);
                            Self::notify_info(&format!("已应用预设「{}」（{}）", p.name, label));
                        }
                        None => Self::notify_err("未选择预设"),
                    },
                }
                self.push_to(DIALOG_TTS_PRESETS, self.tts_presets_state_json());
            }
            // 清除覆盖：恢复跟随设置页值。
            "clear" => {
                Self::save_tts_desc_override("");
                Self::notify_info("已清除预设覆盖，恢复跟随设置页");
                self.push_to(DIALOG_TTS_PRESETS, self.tts_presets_state_json());
            }
            _ => {}
        }
        Ok(())
    }

    // ---------------- 自定义书源弹窗消息（原版 CustomSiteRuleDialogNew） ----------------

    pub(super) fn handle_site_rules_op(&mut self, op: &str, v: &Value) -> Result<(), Error> {
        let sval = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default().to_owned();
        // 中性提示：notify + 灰色状态行；错误：notify + 红色状态行。
        let info = |s: &mut Self, msg: &str| {
            Self::notify_info(msg);
            s.site_rule_status = msg.to_owned();
        };
        let fail = |s: &mut Self, msg: &str| {
            Self::notify_err(msg);
            s.site_rule_status = format!("error:{msg}");
        };
        match op {
            "ready" => {
                let key = if self.sites_store.groups.contains_key(&self.sites_store.selected) {
                    self.sites_store.selected.clone()
                } else {
                    DEFAULT_GROUP.to_owned()
                };
                let content = self.group_json(&key).unwrap_or("").to_owned();
                self.site_rule_status.clear();
                let state = self.site_rules_state(&key, &content);
                self.push_to(DIALOG_SITE_RULES, state);
            }
            // 选组：加载该组原始 JSON（原版 loadSelectedGroup）。
            "select" => {
                let key = sval("key");
                self.site_rule_status.clear();
                match self.group_json(&key).filter(|c| !c.is_empty()) {
                    Some(content) => {
                        let content = content.replace("\r\n", "\n").replace('\r', "\n");
                        self.site_rule_seq += 1;
                        let state = self.site_rules_state(&key, &content);
                        self.push_to(DIALOG_SITE_RULES, state);
                    }
                    None => {
                        info(self, "分组不存在");
                        let state = self.site_rules_state("", "");
                        self.push_to(DIALOG_SITE_RULES, state);
                    }
                }
            }
            // 添加分组（原版 addNewGroup：宿主输入框问名；已存在则载入其内容，
            // 否则只准备空编辑器——保存时才真正入组）。
            "add" => {
                let input = match host::input("请输入分组名称：", None) {
                    Ok(x) => x,
                    Err(e) => {
                        fail(self, &format!("{e}"));
                        let state = self.site_rules_state("", "");
                        self.push_to(DIALOG_SITE_RULES, state);
                        return Ok(());
                    }
                };
                let Some(name) = input else {
                    // 取消：不改编辑器，只清状态行（序号不变 → 内容不被覆盖）。
                    self.site_rule_status.clear();
                    let state = self.site_rules_state("", "");
                    self.push_to(DIALOG_SITE_RULES, state);
                    return Ok(());
                };
                let name = name.trim().to_owned();
                if name.is_empty() {
                    self.site_rule_status.clear();
                    let state = self.site_rules_state("", "");
                    self.push_to(DIALOG_SITE_RULES, state);
                    return Ok(());
                }
                self.site_rule_status.clear();
                if let Some(content) = self.group_json(&name).filter(|c| !c.is_empty()).map(str::to_owned) {
                    // 已存在：原版提示后选中并加载其内容。
                    Self::notify_info(&format!("分组【{name}】已存在"));
                    self.site_rule_seq += 1;
                    let state = self.site_rules_state(&name, &content);
                    self.push_to(DIALOG_SITE_RULES, state);
                } else {
                    self.site_rule_seq += 1;
                    let state = self.site_rules_state(&name, "");
                    self.push_to(DIALOG_SITE_RULES, state);
                }
            }
            // 删除分组（原版 deleteSelectedGroup：Default 保护 + 确认对话框）。
            "delete" => {
                let key = sval("key");
                self.site_rule_status.clear();
                let exists = self.sites_store.groups.contains_key(&key);
                if key.trim().is_empty() {
                    info(self, "请选择分组");
                } else if key == DEFAULT_GROUP {
                    info(self, "默认分组不能删除");
                } else if !exists {
                    info(self, "分组不存在");
                } else {
                    match host::confirm("提示", &format!("确定要删除分组【{key}】吗？")) {
                        Ok(true) => {
                            let _ = self.delete_group(&key);
                            Self::notify_info("删除成功");
                            self.site_rule_seq += 1;
                            let state = self.site_rules_state("", "");
                            self.push_to(DIALOG_SITE_RULES, state);
                            return Ok(());
                        }
                        Ok(false) => {}
                        Err(e) => fail(self, &format!("{e}")),
                    }
                }
                let state = self.site_rules_state("", "");
                self.push_to(DIALOG_SITE_RULES, state);
            }
            // 重置：清空编辑器（原版 resetEditor）。
            "reset" => {
                self.site_rule_status.clear();
                self.site_rule_seq += 1;
                let state = self.site_rules_state("", "");
                self.push_to(DIALOG_SITE_RULES, state);
            }
            // 格式化：pretty-print（原版 PSI reformat，效果等价）。
            "format" => {
                let name = sval("name");
                let content = sval("content");
                if content.is_empty() {
                    info(self, "请输入自定义书源规则");
                } else {
                    match serde_json::from_str::<Value>(&content) {
                        Ok(val) => match serde_json::to_string_pretty(&val) {
                            Ok(pretty) => {
                                Self::notify_info("格式化成功");
                                self.site_rule_status = "格式化成功".to_owned();
                                self.site_rule_seq += 1;
                                let state = self.site_rules_state(&name, &pretty);
                                self.push_to(DIALOG_SITE_RULES, state);
                                return Ok(());
                            }
                            Err(e) => fail(self, &format!("格式化出错: {e}")),
                        },
                        Err(e) => fail(self, &format!("格式化出错: {e}")),
                    }
                }
                let state = self.site_rules_state(&name, &content);
                self.push_to(DIALOG_SITE_RULES, state);
            }
            // 校验（原版 verifyRule：只报结果，不落盘）。
            "verify" => {
                let content = sval("content");
                self.site_rule_status.clear();
                if content.is_empty() {
                    info(self, "请输入自定义书源规则");
                } else {
                    match Self::validate_site_rule(&content) {
                        Ok(sites) => info(self, &format!("校验通过（{} 个书源）", sites.len())),
                        Err(e) => fail(self, &e),
                    }
                }
                // 序号不变：页面只更新状态行，不碰编辑器文本。
                let state = self.site_rules_state(&sval("name"), &content);
                self.push_to(DIALOG_SITE_RULES, state);
            }
            // 保存（原版 saveRule：校验 → 确认 → 写组；Legado 自动转换）。
            "save" => {
                let name = sval("name");
                let content = sval("content");
                self.site_rule_status.clear();
                match self.save_group(&name, &content) {
                    Ok((n, converted)) => {
                        Self::notify_info("保存成功");
                        self.site_rule_status = format!("保存成功（{n} 个书源）");
                        self.site_rule_seq += 1;
                        // Legado 转换后回显规范化内容；普通保存 stored 即原文。
                        let stored = if converted {
                            self.group_json(name.trim()).unwrap_or(&content).to_owned()
                        } else {
                            content.trim().to_owned()
                        };
                        let state = self.site_rules_state(name.trim(), &stored);
                        self.push_to(DIALOG_SITE_RULES, state);
                    }
                    Err(e) if e == "已取消" => {
                        let state = self.site_rules_state(&name, &content);
                        self.push_to(DIALOG_SITE_RULES, state);
                    }
                    Err(e) => {
                        fail(self, &e);
                        let state = self.site_rules_state(&name, &content);
                        self.push_to(DIALOG_SITE_RULES, state);
                    }
                }
            }
            // 规则教程：打开原版 Wiki（原版 BrowserUtil.browse）。
            "guide" => {
                if let Err(e) = host::open_url(SITE_RULES_GUIDE_URL) {
                    fail(self, &format!("打开教程失败: {e}"));
                    let state = self.site_rules_state("", "");
                    self.push_to(DIALOG_SITE_RULES, state);
                }
            }
            _ => {}
        }
        Ok(())
    }
}
