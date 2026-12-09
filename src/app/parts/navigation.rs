//! 导航：翻章 / 翻行 / 行跳转与字号（原版 ChapterNavigator 与
//! 状态栏导航入口的对应物，含正文 nextContentUrl 分页循环）。
use super::*;

impl Session {
    // ---------------- 导航 ----------------

    /// 加载第 `idx` 章（网络抓取或本地内容）。
    pub fn open_chapter(&mut self, idx: usize) -> Result<(), String> {
        if self.state.book.is_none() {
            return Err("尚未打开书籍".into());
        }
        if idx >= self.state.toc.len() {
            return Err(format!("章节序号越界: {idx}"));
        }
        let entry = self.state.toc[idx].clone();
        let single = self.single_line_chars();

        if self.state.data_load_type == 2 {
            let raw = self
                .local
                .as_ref()
                .ok_or_else(|| "本地书籍未加载，请重新打开".to_string())?
                .contents
                .get(idx)
                .cloned()
                .ok_or_else(|| "本地章节缺失".to_string())?;
            let (lines, paras) = html_to_lines_ex(&raw, single);
            self.state.chapter_idx = idx;
            self.state.chapter_title = entry.title;
            self.state.lines = lines;
            self.state.para_starts = paras;
            self.state.line = 1;
        } else {
            let site = self
                .current_site()
                .ok_or_else(|| "书源不存在（可能已被移除）".to_string())?;
            if entry.url.is_empty() {
                return Err("章节链接为空".into());
            }
            // 持有任务句柄可把本次调用的预算延长到 60 秒。
            let _task = host::begin_task(&format!("W-Reader: {}", entry.title), true);
            let mut page_html = loader::fetch_rule_text(&entry.url, &[])?;
            let rules = &site.chapter_rules;
            let mut content = if engine::content_is_api(rules) {
                engine::parse_content_json(&page_html, rules)
            } else {
                engine::parse_content_html(&page_html, rules)
            };

            // nextContentUrl 分页（原版 NextContentLoadTask：仅脚本触发，
            // loadingPage 从 1 起，脚本常在 loadingPage==1 返回 chapterUrl 表示
            // 「第 1 页即章节页」——我们已有第一页内容，跳过重复抓取。
            // 扩展：非脚本的非空规则按「下一页链接 CSS 选择器」执行（Legado 映射）。
            let next_rule = rules.next_content_url.trim();
            if crate::engine::script::is_java_config(next_rule) {
                host::log(LogLevel::Warn, "nextContentUrl 的 <java> 规则暂不支持，已跳过分页");
            } else if !next_rule.is_empty() {
                let chapter_url = entry.url.clone();
                let mut acc = String::new();
                let mut prev_url = String::new();
                let mut prev_body = engine::body_inner_html(&page_html);
                let mut loading_page = 1.0f64;
                let mut visited: std::collections::HashSet<String> =
                    std::collections::HashSet::new();
                visited.insert(chapter_url.clone());
                loop {
                    let next = if crate::engine::script::extract_js(next_rule).is_some() {
                        script::eval_str(
                            next_rule,
                            &[
                                ("chapterUrl", script::Var::Str(chapter_url.clone())),
                                ("loadingPage", script::Var::Num(loading_page)),
                                ("preContentUrl", script::Var::Str(prev_url.clone())),
                                ("prePageContent", script::Var::Str(prev_body.clone())),
                                ("prePageElement", script::Var::Body),
                            ],
                            Some(&page_html),
                        )
                    } else {
                        // 非脚本：CSS 选择器取下一页链接。
                        Ok(engine::next_link_href(&page_html, next_rule))
                    };
                    let next = match next {
                        Ok(s) => s.trim().to_owned(),
                        Err(e) => {
                            // 脚本异常：保留已积累内容，停止分页（原版任务失败保留首屏）。
                            host::log(LogLevel::Warn, &format!("nextContentUrl: {e}"));
                            break;
                        }
                    };
                    if next.is_empty() {
                        break;
                    }
                    let target = if next.starts_with('{') || next.starts_with('\'') {
                        next.clone()
                    } else {
                        build_full_url(&site.base_url, &next)
                    };
                    // loadingPage==1 且指向章节 URL：第一页已在 content 中，不重复抓取。
                    if loading_page == 1.0 && target == chapter_url {
                        prev_url = chapter_url.clone();
                        loading_page += 1.0;
                        continue;
                    }
                    if !visited.insert(target.clone()) {
                        break;
                    }
                    let page = match loader::fetch_rule_text(&target, &[]) {
                        Ok(p) => p,
                        Err(e) => {
                            host::log(LogLevel::Warn, &format!("nextContent fetch: {e}"));
                            break;
                        }
                    };
                    let piece = if rules.use_next_content_api
                        && !rules.next_content_api_data_rule.trim().is_empty()
                    {
                        engine::parse_content_json_api(&page, &rules.next_content_api_data_rule)
                    } else {
                        engine::parse_content_html(&page, rules)
                    };
                    acc.push_str(&piece);
                    prev_body = engine::body_inner_html(&page);
                    page_html = page;
                    prev_url = target;
                    loading_page += 1.0;
                    if loading_page > 50.0 {
                        break;
                    }
                }
                content.push_str(&acc);
            }

            let cleaned = engine::handle_content(&content, rules)?;
            let (lines, paras) = html_to_lines_ex(&cleaned, single);
            if lines.is_empty() {
                return Err("章节内容为空（可能是反爬或规则失效）".into());
            }
            self.state.chapter_idx = idx;
            self.state.chapter_title = entry.title;
            self.state.lines = lines;
            self.state.para_starts = paras;
            self.state.line = 1;
        }
        // 翻章即停听书（原版 ChapterListAction / Prev/NextChapterAction
        // 的 stopTTS 语义）；失败的翻章不会走到这里。
        self.stop_tts();
        self.save_state();
        self.save_progress();
        Ok(())
    }

    pub fn next_chapter(&mut self) -> Result<(), String> {
        let idx = self.state.chapter_idx + 1;
        if idx >= self.state.toc.len() {
            return Err("已经是最后一章".into());
        }
        self.open_chapter(idx)
    }

    pub fn prev_chapter(&mut self) -> Result<(), String> {
        if self.state.chapter_idx == 0 {
            return Err("已经是第一章".into());
        }
        self.open_chapter(self.state.chapter_idx - 1)
    }

    /// 下移一行；`auto` 表示由自动阅读定时器触发——在章末且设置允许时
    /// 会自动切换到下一章。
    pub fn next_line(&mut self, auto: bool) -> Result<(), String> {
        let total = self.state.lines.len();
        if total == 0 {
            return Err("没有可阅读的内容".into());
        }
        if self.state.line < total {
            self.state.line += 1;
            self.save_progress();
            return Ok(());
        }
        if auto && Self::settings().auto_read_next_chapter && self.state.chapter_idx + 1 < self.state.toc.len() {
            self.open_chapter(self.state.chapter_idx + 1)?;
            return Ok(());
        }
        if auto {
            self.auto_read = false;
        }
        Ok(()) // 与原版 nextLine 一致：末尾钳制不报错
    }

    pub fn prev_line(&mut self) -> Result<(), String> {
        if self.state.line > 1 {
            self.state.line -= 1;
            self.save_progress();
        }
        Ok(())
    }

    pub fn goto_line(&mut self, n: usize) -> Result<(), String> {
        let total = self.state.lines.len();
        if total == 0 {
            return Err("没有可阅读的内容".into());
        }
        self.state.line = n.clamp(1, total);
        self.save_progress();
        Ok(())
    }

    pub fn adjust_font(&mut self, delta: i32) {
        let next = (self.font_size() + delta).clamp(10, 40);
        self.state.font_size = next;
        self.save_state();
    }

}
