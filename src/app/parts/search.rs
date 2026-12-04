//! 搜索与开书（原版 SearchDialog/SearchService 对应物）：搜索 URL、
//! 目录抓取（fetch_toc）、选书提交（commit_pending_chapter）。
use super::*;

impl Session {
    // ---------------- 搜索 / 打开 ----------------

    /// 对应原版 `SearchDialog.buildSearchUrl`：URL 渲染 + HTML/API 分流 + 字段映射。
    pub fn search(&mut self, keyword: &str, site_id: &str) -> Result<usize, String> {
        let site = self
            .site(site_id)
            .cloned()
            .or_else(|| self.sites.first().cloned())
            .ok_or("没有可用书源")?;
        let keyword = keyword.trim();
        if keyword.is_empty() {
            return Err("请输入搜索关键字".into());
        }
        // 持有任务句柄可把本次调用的预算延长到 60 秒。
        let _task = host::begin_task(&format!("W-Reader: 搜索 {keyword}"), true);
        let rendered = if script::is_java_config(&site.search_rules.url) {
            return Err("搜索 URL 的 Java 脚本规则（<java>）暂不支持，请改用 @js:".into());
        } else if script::extract_js(&site.search_rules.url).is_some() {
            // 原版 executeSearchUrlScript 绑定 {key, page}（L471）。
            script::eval_str(
                &site.search_rules.url,
                &[
                    ("key", script::Var::Str(keyword.to_owned())),
                    ("page", script::Var::Num(1.0)),
                ],
                None,
            )?
        } else {
            engine::search_url(&site.search_rules.url, keyword)
        };
        let mut cfg = crate::engine::httpcfg::parse(&rendered);
        if !(cfg.url.starts_with("http://") || cfg.url.starts_with("https://")) {
            cfg.url = build_full_url(&site.base_url, &cfg.url);
        }
        let body = loader::fetch_text(&cfg)?;
        let results = if site.has_html {
            engine::parse_search_html(&body, &cfg.url, &site.search_rules, &site.book_info_rules)
        } else {
            engine::parse_search_json(&body, &site.search_rules, &site.book_info_rules)
        };
        drop(_task);
        if results.is_empty() {
            return Err("未找到相关书籍".into());
        }
        let n = results.len();
        self.search_results = results
            .into_iter()
            .map(|mut b| {
                b.site_id = site.id.clone();
                b
            })
            .collect();
        self.search_site = site.id.clone();
        // 搜索进度/结果数由搜索弹窗自己的 status 行展示，不写阅读页状态。
        Ok(n)
    }

    /// 打开一条搜索结果：加载其目录。
    pub fn open_book(&mut self, index: usize) -> Result<(), String> {
        let book = self
            .search_results
            .get(index)
            .cloned()
            .ok_or("搜索结果已失效，请重新搜索")?;
        self.open_book_object(book)
    }

    /// 抓取一本书的目录（含 nextListMainUrl 分页），不写阅读状态——
    /// 搜索弹窗选书、`open_book_object`、目录「刷新目录」共用。
    pub fn fetch_toc(&mut self, book: &BookInfo) -> Result<Vec<TocEntry>, String> {
        let site_id = if book.site_id.is_empty() {
            self.search_site.clone()
        } else {
            book.site_id.clone()
        };
        // 当前分组没有则跨分组回查（书可能属于未选中的分组）。
        let site = self
            .site(&site_id)
            .cloned()
            .or_else(|| self.find_site_any(&site_id))
            .ok_or("书源不存在")?;

        // 持有任务句柄可把本次调用的预算延长到 60 秒。
        let _task = host::begin_task(&format!("W-Reader: 加载目录 {}", book.book_name), true);
        let url = engine::toc_url(&site, book)?;
        let use_api =
            !site.list_main_rules.url.trim().is_empty() && !site.list_main_rules.url_data_rule.trim().is_empty();
        let body = loader::fetch_rule_text(
            if use_api { &site.list_main_rules.url } else { &url },
            &[("bookId", &book.book_id)],
        )?;
        let toc = if use_api {
            engine::parse_toc_json_with_book(&body, &site, book)
        } else {
            engine::parse_toc_html(&body, &url, &site.list_main_rules)
        };

        // nextListMainUrl 目录分页（原版 loadNextListMain：仅脚本触发，
        // pageIndex 从 2 起，逐页追加章节。扩展：非脚本规则按 CSS 选择器执行）。
        let mut toc = toc;
        let next_toc_rule = site.list_main_rules.next_list_main_url.trim();
        if crate::engine::script::is_java_config(next_toc_rule) {
            host::log(LogLevel::Warn, "nextListMainUrl 的 <java> 规则暂不支持，已跳过分页");
        } else if !next_toc_rule.is_empty() {
            let rules = &site.list_main_rules;
            let first_url = if use_api {
                engine::request_for(&rules.url, &[("bookId", &book.book_id)]).url
            } else {
                url.clone()
            };
            let mut prev_url = first_url.clone();
            let mut page_html = body.clone();
            let mut body_str = if use_api {
                body.clone()
            } else {
                engine::body_outer_html(&body)
            };
            let mut page_index = 2.0f64;
            let mut visited: std::collections::HashSet<String> = std::collections::HashSet::new();
            visited.insert(first_url);
            loop {
                let next = if crate::engine::script::extract_js(next_toc_rule).is_some() {
                    script::eval_str(
                        next_toc_rule,
                        &[
                            ("baseUrl", script::Var::Str(site.base_url.clone())),
                            ("pageIndex", script::Var::Num(page_index)),
                            ("preUrl", script::Var::Str(prev_url.clone())),
                            ("bodyElementStr", script::Var::Str(body_str.clone())),
                            ("bodyElement", script::Var::Body),
                        ],
                        Some(&page_html),
                    )
                } else {
                    Ok(engine::next_link_href(&page_html, next_toc_rule))
                };
                let next = match next {
                    Ok(s) => s.trim().to_owned(),
                    Err(e) => {
                        host::log(LogLevel::Warn, &format!("nextListMainUrl: {e}"));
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
                if !visited.insert(target.clone()) {
                    break;
                }
                let page = match loader::fetch_rule_text(&target, &[("bookId", &book.book_id)]) {
                    Ok(p) => p,
                    Err(e) => {
                        host::log(LogLevel::Warn, &format!("nextListMain fetch: {e}"));
                        break;
                    }
                };
                let more = if rules.use_next_list_main_api
                    && !rules.next_list_main_api_data_rule.trim().is_empty()
                {
                    engine::parse_toc_json_rule(&page, &site, book, &rules.next_list_main_api_data_rule)
                } else {
                    engine::parse_toc_html(&page, &target, rules)
                };
                if more.is_empty() {
                    break;
                }
                toc.extend(more);
                prev_url = target;
                body_str = if rules.use_next_list_main_api {
                    page.clone()
                } else {
                    engine::body_outer_html(&page)
                };
                page_html = page;
                page_index += 1.0;
                if page_index > 50.0 {
                    break;
                }
            }
        }
        drop(_task);
        if toc.is_empty() {
            return Err("目录为空（可能是规则失效或需要登录）".into());
        }
        Ok(toc)
    }

    /// 提交一本书到阅读状态并按存储进度打开（书架「打开阅读」等路径）。
    pub fn open_book_object(&mut self, book: BookInfo) -> Result<(), String> {
        let toc = self.fetch_toc(&book)?;
        let site_id = if book.site_id.is_empty() {
            self.search_site.clone()
        } else {
            book.site_id.clone()
        };
        self.state.book = Some(book);
        self.state.site_id = site_id;
        self.state.toc = toc;
        self.state.data_load_type = 1;
        self.local = None;
        self.state.local_path = None;
        self.save_state();
        // 从该书存储的进度开始，没有则从第一章开始。
        let key = book_key_of(self.state.book.as_ref());
        if let Some(item) = self.shelf.iter().find(|s| s.unique_key == key).cloned() {
            let idx = item.chapter_idx.min(self.state.toc.len() - 1);
            self.open_chapter(idx)?;
            let total = self.state.lines.len().max(1);
            self.state.line = item.line.clamp(1, total);
        } else {
            self.open_chapter(0)?;
        }
        Ok(())
    }

    /// 搜索弹窗点章节（原版 handleChapterSelection）：把选中书 + 已抓取的
    /// 目录提交为阅读状态，再打开**被点击的那一章**（行号归 1，不走书架进度）。
    pub fn commit_pending_chapter(&mut self, idx: usize) -> Result<(), String> {
        if self.pending_toc.is_empty() {
            return Err("请先选择小说加载章节列表".into());
        }
        if idx >= self.pending_toc.len() {
            return Err(format!("章节序号越界: {idx}"));
        }
        let book = self
            .search_results
            .get(self.pending_book_idx)
            .cloned()
            .ok_or("搜索结果已失效，请重新搜索")?;
        let site_id = if book.site_id.is_empty() {
            self.search_site.clone()
        } else {
            book.site_id.clone()
        };
        if self.site(&site_id).is_none() {
            return Err("书源不存在".into());
        }
        self.state.book = Some(book);
        self.state.site_id = site_id;
        // 克隆而非清空：弹窗右侧章节列表保持显示，且可继续点其他章节
        // （原版对话框点完章节不关闭、列表不消失）；下次打开弹窗时重置。
        self.state.toc = self.pending_toc.clone();
        self.state.data_load_type = 1;
        self.local = None;
        self.state.local_path = None;
        self.save_state();
        self.open_chapter(idx)?;
        Ok(())
    }

}
