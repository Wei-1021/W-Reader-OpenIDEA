use super::*;
use openidea_plugin::mock::MockHost;

/// 字节串字面量不能含非 ASCII 字符，改走 str。
fn b(s: &str) -> Vec<u8> {
    s.as_bytes().to_vec()
}

/// mock 中的网络访问都需要显式授予宿主能力；`secrets` 供听书密钥占位符展开。
const NET_CAPS: &[&str] = &["storage", "net:*", "net.http:*", "project.read", "secrets"];

fn session() -> (MockHost, Session) {
    let host = MockHost::install().with_capabilities(NET_CAPS);
    let mut s = Session::default();
    s.load();
    (host, s)
}

#[test]
fn loads_builtin_sites() {
    let (_h, s) = session();
    assert_eq!(s.sites.len(), 8, "eight built-in sites");
    assert!(s.sites.iter().any(|x| x.id == "xbiqugu.net"));
}

#[test]
fn save_group_and_export_selected() {
    let (h, mut s) = session();
    h.answer_next_prompt(Some(&["ok"]));
    let (n, converted) = s
        .save_group(
            "自定义",
            r#"[{"id":"my.site","name":"我的书源","baseUrl":"https://my.site","hasHtml":true}]"#,
        )
        .unwrap();
    assert_eq!(n, 1);
    assert!(!converted, "普通规则原文保存");
    // 保存不切生效分组（原版 saveRule 不写 selected）；switch 后才可见。
    assert!(s.site("my.site").is_none());
    s.switch_group("自定义").unwrap();
    assert!(s.site("my.site").is_some());
    assert!(h.storage().contains_key(K_SITES));
    let (key, exported) = s.export_selected_group();
    assert_eq!(key, "自定义");
    assert!(exported.contains("my.site"));
    // 非法规则被拒绝（原版 parseCustomSiteRule 的括号/空串检查）。
    assert!(Session::validate_site_rule("").is_err());
    assert!(Session::validate_site_rule("not json").is_err());
    assert!(Session::validate_site_rule(r#"{"a":1}"#).is_err());
    // 对齐原版：元素只做类型转换，不查 id/baseUrl。
    assert!(Session::validate_site_rule(r#"[{"name":"no id"}]"#).is_ok());
    // 语法错误带行/列。
    let err = Session::validate_site_rule("[\n  {\"a\": }]").unwrap_err();
    assert!(err.contains("规则校验失败") && err.contains("Line"), "{err}");
}

#[test]
fn search_parses_html_results_and_opens_toc() {
    let (h, mut s) = session();
    h.on_fetch(|req| {
        let url = req.url.clone();
        let body: Vec<u8> = if url.contains("searchkey") {
            // 首行是表头，会被规则的 `:not(:first-child)` 跳过。
            b(r#"<html><body><div class="grid">
                  <table><tr><th>书名</th></tr>
                  <tr><td><a href="/book/1.html">完美世界</a></td></tr>
                  <tr><td><a href="/book/2.html">斗罗大陆</a></td></tr></table>
                </div></body></html>"#)
        } else if url.contains("/book/1.html") {
            b(r#"<body><div id="list"><dl>
                    <dd><a href="/0001.html">第一章</a></dd>
                    <dd><a href="/0002.html">第二章</a></dd>
                </dl></div></body>"#)
        } else {
            b(r#"<body><div id="content"><p>正文内容第一段</p></div></body>"#)
        };
        Ok(openidea_plugin::HttpResponse { status: 200, headers: vec![], body })
    });

    let n = s.search("完美世界", "xbiqugu.net").unwrap();
    assert_eq!(n, 2);
    assert_eq!(s.search_results[0].book_name, "完美世界");

    s.open_book(0).unwrap();
    assert_eq!(s.state.toc.len(), 2);
    assert_eq!(s.state.chapter_idx, 0);
    assert!(!s.state.lines.is_empty(), "chapter lines loaded");
    assert!(s.state.lines.join("").contains("正文内容第一段"));
    assert_eq!(s.state.para_starts.first(), Some(&0), "段落起始下标已随开章记录");

    // 下一章 / 上一章。
    s.next_chapter().unwrap();
    assert_eq!(s.state.chapter_idx, 1);
    assert!(s.prev_chapter().is_ok());
    assert!(s.prev_chapter().is_err(), "already at first chapter");
}

#[test]
fn line_navigation_and_auto_read_switches_chapter() {
    let (h, mut s) = session();
    h.on_fetch(|req| {
        let body: Vec<u8> = if req.url.contains("/book/1.html") {
            b(r#"<body><div id="list"><dl>
                    <dd><a href="/0001.html">第一章</a></dd>
                    <dd><a href="/0002.html">第二章</a></dd></dl></div></body>"#)
        } else {
            b(r#"<body><div id="content"><p>一二三四五</p></div></body>"#)
        };
        Ok(openidea_plugin::HttpResponse { status: 200, headers: vec![], body })
    });

    s.state.book = Some(BookInfo {
        book_id: "1".into(),
        book_url: "http://x/book/1.html".into(),
        ..Default::default()
    });
    s.state.site_id = "xbiqugu.net".into();
    s.state.toc = vec![
        TocEntry { title: "第一章".into(), url: "http://x/c/1".into() },
        TocEntry { title: "第二章".into(), url: "http://x/c/2".into() },
    ];
    s.open_chapter(0).unwrap();
    let total = s.state.lines.len();
    assert!(total > 0);

    s.goto_line(total).unwrap();
    // 手动下一行到末尾只钳制（不换章）。
    s.next_line(false).unwrap();
    assert_eq!(s.state.chapter_idx, 0);
    // 自动下一行会换章。
    s.next_line(true).unwrap();
    assert_eq!(s.state.chapter_idx, 1, "auto-read advanced the chapter");
    assert_eq!(s.state.line, 1);
    // 起始处的上一行只钳制。
    s.prev_line().unwrap();
    assert_eq!(s.state.line, 1);
}

#[test]
fn shelf_toggle_persists_and_restores() {
    let (h, mut s) = session();
    s.state.book = Some(BookInfo { book_id: "b1".into(), book_name: "书".into(), ..Default::default() });
    s.state.toc = vec![TocEntry { title: "章".into(), url: "http://x".into() }];
    assert!(s.toggle_shelf().unwrap(), "added");
    assert_eq!(s.shelf.len(), 1);
    assert!(!s.toggle_shelf().unwrap(), "removed");
    // 移出后条目转为历史保留（原版 removeFromShelf：inShelf=false，进度留历史）。
    assert_eq!(s.shelf.len(), 1, "entry kept as history");
    assert!(!s.shelf[0].in_shelf);

    // 重新加入后，新开的会话能看到它。
    s.toggle_shelf().unwrap();
    let mut s2 = Session::default();
    s2.load();
    assert_eq!(s2.shelf.len(), 1, "shelf restored from storage");
    assert!(s2.shelf[0].in_shelf, "still on the shelf after restart");
    assert!(h.storage().contains_key(K_SHELF));
}

#[test]
fn status_bar_and_state_json() {
    let (h, mut s) = session();
    s.state.book = Some(BookInfo { book_name: "完美世界".into(), ..Default::default() });
    s.state.chapter_title = "第一章".into();
    s.state.lines = vec!["a".into(), "b".into()];
    s.state.line = 2;
    s.update_status_bar();
    let items = h.status_items();
    let item = items.get(STATUS_ID).expect("status item set");
    // 行号关（默认）：书名·章节|当前行内容（内容恒显）。
    assert_eq!(item.text, "完美世界·第一章 | b", "{}", item.text);

    let v = s.state_json();
    assert_eq!(v["op"], "state");
    assert_eq!(v["line"], 2);
    assert!(v["sites"].as_array().unwrap().len() >= 8);
    assert!(v["fontSize"].as_i64().unwrap() > 0);
    // 段落起始下标随状态推送（阅读页流式排版用）。
    assert!(v.get("paraStarts").is_some_and(|p| p.is_array()), "paraStarts pushed");
}

#[test]
fn status_bar_menu_matches_original_group() {
    let (h, s) = session();
    s.update_status_bar();
    // 对齐原版 wreader.group.statusBar 四段结构：18 动作 + 3 分隔线
    // （原版 HideTextAction 已恢复为 toggle-status-text；「🎙 TTS 预设」为
    // 本版新增项——原版状态栏组没有；听书/暂停/字体颜色为工具栏按钮不入菜单）。
    let menu = h.status_menu(STATUS_ID);
    assert_eq!(menu.len(), 21, "18 actions + 3 separators");
    assert_eq!(menu.iter().filter(|e| matches!(e, StatusMenuEntry::Separator)).count(), 3);
    // 动作顺序与命令 id 逐段一致。
    let commands: Vec<&str> = menu
        .iter()
        .filter_map(|e| match e {
            StatusMenuEntry::Action { command, .. } => Some(command.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        commands,
        vec![
            "open-settings", "import-site-rules", "tts-presets", "open-shelf", "add-to-shelf", "show-help", "show-book-info",
            "search", "load-local", "chapter-list", "toggle-status-text", "toggle-auto-read",
            "prev-chapter", "next-chapter", "prev-page", "next-page",
            "font-size-sub", "font-size-add",
        ]
    );
    // 标签 = Unicode 符号前缀（平台菜单 API 无 icon 字段）+ 原版 action text。
    let labels: Vec<&str> = menu
        .iter()
        .filter_map(|e| match e {
            StatusMenuEntry::Action { label, .. } => Some(label.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(labels[0], "⚙ 设置");
    assert_eq!(labels[2], "🎙 TTS 预设");
    assert_eq!(labels[6], "📖 书籍信息");
    // 未隐藏时第 11 项（index 10）为「隐藏文字」（动态 label，原版 HideTextAction）。
    assert_eq!(labels[10], "👁 隐藏文字");
    assert_eq!(labels[17], "A+ 字体放大");
    // 符号前缀完整：前 16 项（七+五+四）以符号字符开头，字体两项以 A- / A+ 开头。
    assert!(
        labels[..16].iter().all(|l| !l.chars().next().unwrap().is_alphanumeric()),
        "{labels:?}"
    );
    assert!(labels[16].starts_with("A-") && labels[17].starts_with("A+"), "{labels:?}");
    // command 保留作菜单设置失败时的点击兜底。
    assert_eq!(h.status_items().get(STATUS_ID).expect("item").command.as_deref(), Some("chapter-list"));
}

#[test]
fn help_text_follows_manifest_keymaps() {
    let text = help_text();
    assert!(text.starts_with("W-Reader 快捷键："), "{text}");
    // 清单声明的每个快捷键都出现在帮助正文里（跟随清单，非硬编码）。
    let hints = keymap_hints(MANIFEST);
    assert!(!hints.is_empty(), "manifest declares keymaps");
    for (_, key) in &hints {
        assert!(text.contains(key.as_str()), "missing {key} in help text");
    }
    // 固定文案保留；排版（分隔符/每行项数）可自由调整，不断言行数。
    assert!(text.contains("阅读区：") && text.contains("工具栏："), "{text}");
}

#[test]
fn html_to_lines_preserves_paragraphs_and_chunks_long_ones() {
    let lines = html_to_lines("<p>第一段</p><p>第二段<br>换行了</p>", 30);
    assert_eq!(lines, vec!["第一段", "第二段", "换行了"]);
    let long = "字".repeat(70);
    let lines = html_to_lines(&format!("<p>{long}</p>"), 30);
    // 均衡切：70 字 → 3 块 24/23/23（原版等长切为 30/30/10）。
    assert_eq!(lines.len(), 3, "70 chars → 3 balanced chunks");
    assert_eq!(lines[0].chars().count(), 24);
    assert_eq!(lines[1].chars().count(), 23);
    // 实体被解码，标签消失。
    let lines = html_to_lines("<p>a &amp; b &lt;c&gt;</p>", 30);
    assert_eq!(lines, vec!["a & b <c>"]);
}

#[test]
fn html_to_lines_ex_marks_paragraph_starts() {
    // 每个非空段落的首行入表（含 0）——阅读页据此分段流式排版。
    let (lines, starts) = html_to_lines_ex("<p>第一段</p><p>第二段</p>", 30);
    assert_eq!(lines, vec!["第一段", "第二段"]);
    assert_eq!(starts, vec![0, 1]);
    // 长段切块只在段首记一次；后续块并入同一段。
    let long = "字".repeat(70);
    let (lines, starts) = html_to_lines_ex(&format!("<p>{long}</p><p>尾段</p>"), 30);
    assert_eq!(lines.len(), 4, "24/23/23 + 尾段");
    assert_eq!(starts, vec![0, 3]);
    // 旧接口行为不变。
    assert_eq!(html_to_lines("<p>a</p>", 30), vec!["a"]);
}

#[test]
fn restore_progress_after_restart() {
    let (h, mut s) = session();
    s.state.book = Some(BookInfo { book_id: "p1".into(), site_id: "site".into(), ..Default::default() });
    s.state.toc = vec![
        TocEntry { title: "一".into(), url: "u1".into() },
        TocEntry { title: "二".into(), url: "u2".into() },
    ];
    s.state.chapter_idx = 1;
    s.state.line = 7;
    s.save_state();
    s.save_progress();

    let mut s2 = Session::default();
    s2.load();
    assert_eq!(s2.state.chapter_idx, 1, "chapter restored");
    assert_eq!(s2.state.line, 7, "line restored");
    let _ = h;
}

#[test]
fn commands_reject_unknown_ids() {
    let (h, mut s) = session();
    let ctx = h.invocation();
    assert!(matches!(s.run_command("nope", &ctx, None), Err(Error::NotFound(_))));
    // 不需要书籍的命令也返回干净的失败而不是 panic。
    assert!(s.run_command("next-chapter", &ctx, None).is_err());
}

#[test]
fn fetch_denied_https_offers_authorize_button() {
    let (h, mut s) = session();
    // 模拟宿主拒绝未授权的 HTTPS 主机（真实环境即新书源首访或重定向目标）。
    h.on_fetch(|_req| Err(Error::Denied("net:www.custom-book.example".into())));
    let err = s.search("测试", "xbiqugu.net").unwrap_err();
    assert!(err.contains("www.custom-book.example") && err.contains("去授权") && err.contains("网络授权"), "{err}");
    // 被拒通知附「去授权」按钮，参数为被拒主机（命令上下文里探测触发 net:ask 弹窗）。
    let n = h
        .notifications_with_actions()
        .into_iter()
        .find(|a| a.actions.iter().any(|x| x.command == "authorize-net-host"))
        .expect("被拒通知应带授权按钮");
    assert_eq!(n.actions[0].argument.as_deref(), Some("www.custom-book.example"));
    assert!(n.notification.body.contains("一直允许"), "{}", n.notification.body);
}

#[test]
fn fetch_denied_http_points_to_setting_without_button() {
    let (h, mut s) = session();
    h.on_fetch(|_req| Err(Error::Denied("net.http:www.http-book.example".into())));
    let err = s.search("测试", "xbiqugu.net").unwrap_err();
    assert!(err.contains("www.http-book.example") && err.contains("HTTP 授权位"), "{err}");
    assert!(h.notifications().iter().any(|n| n.body.contains("HTTP 授权位")));
    // 纯 HTTP 永远不走 net:ask（平台语义），通知不应带授权按钮。
    assert!(h.notifications_with_actions().is_empty());
}

#[test]
fn authorize_host_command_probes_and_reports() {
    let (h, mut s) = session();
    let ctx = h.invocation();
    // 非法参数直接拒绝（命令也可能被从命令面板手动触发）。
    assert!(s.run_command("authorize-net-host", &ctx, None).is_err());
    assert!(s.run_command("authorize-net-host", &ctx, Some("  ")).is_err());
    assert!(s.run_command("authorize-net-host", &ctx, Some("bad host")).is_err());
    assert!(s.run_command("authorize-net-host", &ctx, Some("https://x.com")).is_err());

    // 探测请求指向 https://<主机>/ 且带原版 UA；权限门过后提示重试，
    // 并说明「这次允许」与「一直允许」的差别。
    h.on_fetch(|_req| Ok(openidea_plugin::HttpResponse { status: 404, headers: vec![], body: vec![] }));
    s.run_command("authorize-net-host", &ctx, Some("www.probe.example")).unwrap();
    let reqs = h.requests();
    let probe = reqs.last().expect("探测请求应被记录");
    assert_eq!(probe.url, "https://www.probe.example/");
    assert!(probe.headers.iter().any(|(k, v)| k.eq_ignore_ascii_case("user-agent") && v == engine::USER_AGENT));
    assert!(h.notifications().iter().any(|n| n.body.contains("www.probe.example") && n.body.contains("一直允许")));

    // 用户在对话框点「拒绝」→ 探测再被拒 → 提示未授予并给设置页替代方案。
    h.on_fetch(|_req| Err(Error::Denied("net:www.probe.example".into())));
    let before = h.notifications().len();
    s.run_command("authorize-net-host", &ctx, Some("www.probe.example")).unwrap();
    assert!(h.notifications()[before..].iter().any(|n| n.body.contains("授权未通过")));
}

#[test]
fn view_messages_drive_the_session() {
    let (h, mut s) = session();
    let ctx = h.invocation();
    // ready 在没有书的情况下也推送状态。
    s.handle_message(r#"{"op":"ready"}"#, &ctx, VIEW).unwrap();
    assert!(h.view_messages().iter().any(|(v, m)| v == VIEW && m.contains("\"op\":\"state\"")));

    // 字号调整会在下一次推送中体现。
    s.handle_message(r#"{"op":"font","dir":"add","delta":2}"#, &ctx, VIEW).unwrap();
    let last = h.view_messages().pop().unwrap().1;
    assert!(last.contains("\"fontSize\""), "{last}");

    // 工具栏「书架」按钮 → 打开书架弹窗（reveal + 状态推送）。
    s.handle_message(r#"{"op":"dialog","name":"shelf"}"#, &ctx, VIEW).unwrap();
    assert!(h.revealed_views().iter().any(|v| v == DIALOG_SHELF));
    assert!(h.view_messages().iter().any(|(v, m)| v == DIALOG_SHELF && m.contains("\"op\":\"state\"")));
}

/// 侧边栏图标切换后活动阅读视图会变：`push_state` 推给最近发来消息的
/// 视图（而非写死主视图）；未收到过阅读页消息时回落主视图。
#[test]
fn push_state_follows_the_active_reader_view() {
    let (h, mut s) = session();
    let ctx = h.invocation();
    // 主视图的消息：推送目标就是主视图。
    s.handle_message(r#"{"op":"ready"}"#, &ctx, VIEW).unwrap();
    assert_eq!(h.view_messages().last().unwrap().0, VIEW);
    // reader-bleak 的消息：后续推送跟随该视图。
    s.handle_message(r#"{"op":"font","dir":"add","delta":1}"#, &ctx, VIEW_BLEAK).unwrap();
    assert_eq!(h.view_messages().last().unwrap().0, VIEW_BLEAK);
    // 切到 reader-hollow：推送目标随之切换。
    s.handle_message(r#"{"op":"ready"}"#, &ctx, VIEW_HOLLOW).unwrap();
    assert_eq!(h.view_messages().last().unwrap().0, VIEW_HOLLOW);
    // 弹窗消息不改变阅读视图的记录。
    s.handle_message(r#"{"op":"ready"}"#, &ctx, DIALOG_SHELF).unwrap();
    s.handle_message(r#"{"op":"font","dir":"add","delta":1}"#, &ctx, VIEW_HOLLOW).unwrap();
    assert_eq!(h.view_messages().last().unwrap().0, VIEW_HOLLOW);
}

#[test]
fn toolbar_ops_color_and_book_info() {
    let (h, mut s) = session();
    let ctx = h.invocation();

    // 取色器：合法的 hex 会持久化并出现在推送的状态里。
    // （用 r## 是因为 JSON 里含 hex 值的 `"#`。）
    s.handle_message(r##"{"op":"color","hex":"#a1b2c3"}"##, &ctx, VIEW).unwrap();
    assert_eq!(s.state.font_color.as_deref(), Some("#a1b2c3"));
    let last = h.view_messages().pop().unwrap().1;
    assert!(last.contains("\"fontColor\":\"#a1b2c3\""), "{last}");
    // 被拒绝的值不会改动颜色（并报错）。
    s.handle_message(r#"{"op":"color","hex":"javascript:alert(1)"}"#, &ctx, VIEW).unwrap();
    assert_eq!(s.state.font_color.as_deref(), Some("#a1b2c3"));
    let last = h.view_messages().pop().unwrap().1;
    assert!(last.contains("\"op\":\"state\"") && last.contains("error:"), "{last}");

    // 没有书时查询书籍信息也能干净地报错。
    s.handle_message(r#"{"op":"book-info"}"#, &ctx, VIEW).unwrap();
    assert!(h.notifications().iter().any(|n| n.body.contains("尚未打开书籍")));

    // settings 会打开 IDE 设置页（mock 会记录）。
    s.handle_message(r#"{"op":"settings"}"#, &ctx, VIEW).unwrap();
    assert_eq!(h.opened_settings().len(), 1);

    // listen 无内容可读（未打开书籍）：报「听书失败」，会话不开始，不 panic。
    s.handle_message(r#"{"op":"listen"}"#, &ctx, VIEW).unwrap();
    assert!(h.notifications().iter().any(|n| n.body.contains("听书失败")));
    let last = h.view_messages().pop().unwrap().1;
    assert!(last.contains("error:") && last.contains("\"active\":false"), "{last}");
    // 有内容但未配置密钥（secrets）：引导去 设置 › 插件 配置。
    s.state.lines = vec!["正文".into()];
    s.handle_message(r#"{"op":"listen"}"#, &ctx, VIEW).unwrap();
    assert!(h.notifications().iter().any(|n| n.body.contains("请先在 设置 › 插件 › W-Reader › 密钥 中配置")));
    assert!(!s.tts.active);
}

/// 听书（MiMo TTS）会话：开始 → 逐块合成推送 → 播完/翻章/再点停止。
#[test]
fn tts_session_lifecycle() {
    let (h, mut s) = session();
    let ctx = h.invocation();
    // 密钥经 secrets 机制配置（OS keychain）：插件代码只见 {{secret:…}} 占位符。
    h.set_secret("mimo-api-key", "test-key");
    h.on_fetch(|req| {
        let body: Vec<u8> = if req.url.contains("xiaomimimo") {
            // 宿主发送前已把占位符展开为真实密钥。
            assert!(
                req.headers.iter().any(|(k, v)| k == "api-key" && v == "test-key"),
                "api-key header should carry the expanded secret"
            );
            // base64("pcm-bytes") == "cGNtLWJ5dGVz"
            b(r#"{"id":"x","model":"mimo-v2.5-tts","choices":[{"message":{"audio":{"data":"cGNtLWJ5dGVz","format":"pcm16"}}}]}"#)
        } else {
            b(r#"<body><div id="content"><p>正文</p></div></body>"#)
        };
        Ok(openidea_plugin::HttpResponse { status: 200, headers: vec![], body })
    });
    s.state.book = Some(BookInfo { book_id: "1".into(), book_name: "书".into(), ..Default::default() });
    s.state.toc = vec![
        TocEntry { title: "第一章".into(), url: "http://x/c/1".into() },
        TocEntry { title: "第二章".into(), url: "http://x/c/2".into() },
    ];
    s.state.chapter_title = "第一章".into();
    s.state.lines = vec!["他走进山谷。".into()];

    // 开始听书：单块文本 → 首块即全部，合成并推送音频。
    s.handle_message(r#"{"op":"listen"}"#, &ctx, VIEW).unwrap();
    assert!(s.tts.active, "listen starts a session");
    assert_eq!(s.tts.chunks.len(), 1);
    assert!(h.view_messages().iter().any(|(v, m)| v == VIEW && m.contains("tts-audio") && m.contains("cGNtLWJ5dGVz")));
    assert_eq!(s.state_json()["tts"]["active"], true);
    assert_eq!(s.state_json()["tts"]["total"], 1);

    // 页面播完请求下一块：只有一块 → 会话自然结束。
    s.handle_message(r#"{"op":"tts-next"}"#, &ctx, VIEW).unwrap();
    assert!(!s.tts.active, "single chunk finishes the session");

    // 多块文本：逐块推进；再点听书 = 停止（原版 toggle 语义）。
    // 清掉章标题，450 字纯文本按 200 切三块（带标题时「。」会先在标题处切一刀）。
    s.state.chapter_title = String::new();
    s.state.lines = vec!["字".repeat(450)];
    s.handle_message(r#"{"op":"listen"}"#, &ctx, VIEW).unwrap();
    assert!(s.tts.active);
    assert_eq!(s.tts.chunks.len(), 3, "450 字按 200 切三块");
    s.handle_message(r#"{"op":"tts-next"}"#, &ctx, VIEW).unwrap();
    assert!(s.tts.active && s.tts.idx == 1, "advanced to chunk 2");
    s.handle_message(r#"{"op":"listen"}"#, &ctx, VIEW).unwrap();
    assert!(!s.tts.active, "listen again toggles it off");
    // 会话结束后的迟到 tts-next 被忽略。
    s.handle_message(r#"{"op":"tts-next"}"#, &ctx, VIEW).unwrap();
    assert!(!s.tts.active);
}

/// 页面侧播放失败上报（自动播放拦截/解码错误）：可见提示 + 会话结束。
#[test]
fn tts_error_reports_reason_and_stops() {
    let (h, mut s) = session();
    let ctx = h.invocation();
    h.set_secret("mimo-api-key", "k");
    h.on_fetch(|req| {
        let body: Vec<u8> = if req.url.contains("xiaomimimo") {
            b(r#"{"choices":[{"message":{"audio":{"data":"cGNt"}}}]}"#)
        } else {
            b(r#"<body><div id="content"><p>正文</p></div></body>"#)
        };
        Ok(openidea_plugin::HttpResponse { status: 200, headers: vec![], body })
    });
    s.state.lines = vec!["正文".into()];
    s.handle_message(r#"{"op":"listen"}"#, &ctx, VIEW).unwrap();
    assert!(s.tts.active);

    s.handle_message(r#"{"op":"tts-error","reason":"浏览器自动播放策略拦截了声音"}"#, &ctx, VIEW).unwrap();
    assert!(!s.tts.active, "playback failure ends the session");
    assert!(s.status.starts_with("error:"), "{}", s.status);
    assert!(h.notifications().iter().any(|n| n.body.contains("浏览器自动播放策略拦截了声音")));
}

/// Edge 引擎发送路径：连接参数（UA/Origin/X-ConnectionId）与
/// speech.config / SSML 两帧内容。mock 的 drain 即时返回空 → 空转保护
/// 触发、会话报错结束（真实宿主 drain 阻塞等消息，不会走到这里）。
#[test]
fn tts_edge_sends_config_and_ssml_frames() {
    let (h, mut s) = session();
    let ctx = h.invocation();
    h.set_setting("ttsEngine", r#""edge""#);
    h.set_setting("edgeVoice", r#""zh-CN-YunxiNeural""#);
    // 阶段 2B：风格/语速/音量设置注入 SSML。
    h.set_setting("edgeStyle", r#""cheerful""#);
    h.set_setting("rate", r#""1.5""#);
    h.set_setting("volume", r#""80""#);
    s.state.lines = vec!["云希朗读测试。".into()];

    s.handle_message(r#"{"op":"listen"}"#, &ctx, VIEW).unwrap();
    assert!(!s.tts.active, "空转保护后会话结束");
    assert!(s.status.starts_with("error:"), "{}", s.status);

    let sockets = h.websockets();
    assert_eq!(sockets.len(), 1, "每块一条连接");
    let ws = &sockets[0];
    assert!(ws.request.url.starts_with("wss://eastasia.api.speech.microsoft.com/"), "{}", ws.request.url);
    assert!(ws.request.url.contains("X-ConnectionId="), "{}", ws.request.url);
    assert!(ws.request.headers.iter().any(|(k, v)| k == "User-Agent" && v.contains("Edg/")));
    assert!(ws.request.headers.iter().any(|(k, v)| k == "Origin" && v == "https://speech.microsoft.com"));
    // 第一帧 speech.config（声明 MP3 输出格式），第二帧 SSML（音色与文本）。
    let config = String::from_utf8_lossy(&ws.sent[0]);
    assert!(config.contains("Path:speech.config"), "{config}");
    assert!(config.contains("audio-24khz-48kbitrate-mono-mp3"), "{config}");
    let ssml = String::from_utf8_lossy(&ws.sent[1]);
    assert!(ssml.contains("Path:ssml"), "{ssml}");
    assert!(ssml.contains("<voice name='zh-CN-YunxiNeural'>"), "{ssml}");
    assert!(ssml.contains("style='cheerful'"), "{ssml}");
    assert!(ssml.contains("rate='1.5' volume='80'"), "{ssml}");
    assert!(ssml.contains(">云希朗读测试。</prosody>"), "{ssml}");
}

/// Edge 收帧循环：turn.start 忽略、音频帧负载拼接、turn.end 完成；
/// 合成完成前连接关闭则报错。
#[test]
fn tts_edge_drain_collects_audio_until_turn_end() {
    let (h, _s) = session();
    let connect = || {
        openidea_plugin::host::WebSocket::connect(
            &openidea_plugin::host::invoking_project().expect("mock project"),
            &openidea_plugin::host::WebSocketRequest {
                url: "wss://eastasia.api.speech.microsoft.com/test".into(),
                headers: vec![],
                subprotocol: String::new(),
            },
        )
        .unwrap()
    };

    let ws = connect();
    h.push_websocket_message(ws.id(), b"{\"path\":\"turn.start\"}").unwrap();
    h.push_websocket_message(ws.id(), b"X-RequestId:x\r\nPath:audio\r\n\r\n\xFF\xFB first").unwrap();
    h.push_websocket_message(ws.id(), b"X-RequestId:x\r\nPath:audio\r\n\r\n\xFF\xFB second").unwrap();
    h.push_websocket_message(ws.id(), b"{\"path\":\"turn.end\"}").unwrap();
    let audio = Session::drain_edge_audio(&ws).unwrap();
    assert_eq!(audio, b"\xFF\xFB first\xFF\xFB second");

    // turn.end 前连接关闭：报错而非返回半截音频。
    let ws2 = connect();
    h.close_websocket(ws2.id()).unwrap();
    assert!(Session::drain_edge_audio(&ws2).is_err());
}

/// 引擎与 Edge 音色设置读取：默认 mimo（已验证引擎）、非法值回落。
#[test]
fn tts_engine_and_edge_voice_settings() {
    let host = MockHost::install();
    assert_eq!(Session::tts_engine(), "mimo", "未设置回落 mimo");
    host.set_setting("ttsEngine", r#""edge""#);
    assert_eq!(Session::tts_engine(), "edge");
    host.set_setting("ttsEngine", r#""未知引擎""#);
    assert_eq!(Session::tts_engine(), "mimo", "非法值回落");
    assert_eq!(Session::edge_voice(), "zh-CN-XiaoxiaoNeural", "未设置回落晓晓");
    host.set_setting("edgeVoice", r#""zh-CN-YunyangNeural""#);
    assert_eq!(Session::edge_voice(), "zh-CN-YunyangNeural");
    host.set_setting("edgeVoice", r#""en-US-JennyNeural""#);
    assert_eq!(Session::edge_voice(), "zh-CN-XiaoxiaoNeural", "非中文音色表回落");
}

/// 风格/语速/音量与 MiMo 风格设置的读取：默认值与非法值回落。
#[test]
fn tts_style_settings_readers() {
    let host = MockHost::install();
    // Edge 风格。
    assert_eq!(Session::edge_style(), "default", "未设置回落 default");
    host.set_setting("edgeStyle", r#""cheerful""#);
    assert_eq!(Session::edge_style(), "cheerful");
    host.set_setting("edgeStyle", r#""不存在的风格""#);
    assert_eq!(Session::edge_style(), "default", "非法风格回落");
    // 语速/音量。
    assert_eq!(Session::tts_rate(), "1.0", "未设置回落 1.0");
    host.set_setting("rate", r#""1.5""#);
    assert_eq!(Session::tts_rate(), "1.5");
    host.set_setting("rate", r#""4.0""#);
    assert_eq!(Session::tts_rate(), "1.0", "越界语速回落");
    assert_eq!(Session::tts_volume(), "100", "未设置回落 100");
    host.set_setting("volume", r#""80""#);
    assert_eq!(Session::tts_volume(), "80");
    host.set_setting("volume", r#""101""#);
    assert_eq!(Session::tts_volume(), "100", "越界音量回落");
    // MiMo 声音风格方式/标签/描述。
    assert_eq!(Session::mimo_style_mode(), "tag", "未设置回落音频标签");
    host.set_setting("mimoStyleMode", r#""natural""#);
    assert_eq!(Session::mimo_style_mode(), "natural");
    host.set_setting("mimoStyleMode", r#""design""#);
    assert_eq!(Session::mimo_style_mode(), "design");
    host.set_setting("mimoStyleMode", r#""乱写""#);
    assert_eq!(Session::mimo_style_mode(), "tag", "非法方式回落");
    assert_eq!(Session::mimo_style(), "默认", "未设置回落默认");
    host.set_setting("mimoStyle", r#""开心""#);
    assert_eq!(Session::mimo_style(), "开心");
    host.set_setting("mimoStyle", r#""乱写的标签""#);
    assert_eq!(Session::mimo_style(), "默认", "非法标签回落");
    assert_eq!(Session::mimo_description(), "", "未设置为空");
    host.set_setting("mimoVoiceDescription", r#""  用温柔的语气朗读 ""#);
    assert_eq!(Session::mimo_description(), "用温柔的语气朗读", "去首尾空白");
}

/// MiMo 风格端到端：音频标签包裹 / 自然语言指令 user 消息 / VoiceDesign
/// 请求体形态（按 `requests()` 记录的请求体断言；方式单选 `mimoStyleMode`）。
#[test]
fn tts_mimo_style_applied_to_request() {
    let (h, mut s) = session();
    let ctx = h.invocation();
    h.set_secret("mimo-api-key", "k");
    h.on_fetch(|_req| {
        Ok(openidea_plugin::HttpResponse {
            status: 200,
            headers: vec![],
            body: b(r#"{"choices":[{"message":{"audio":{"data":"cGNt"}}}]}"#),
        })
    });
    s.state.lines = vec!["正文内容。".into()];
    let body_of = |host: &MockHost| -> serde_json::Value {
        let reqs = host.requests();
        let req = reqs.last().expect("有合成请求");
        serde_json::from_slice(req.body.as_deref().unwrap_or(&[])).expect("请求体是 JSON")
    };

    // 音频标签方式 + 标签 开心：正文前缀 (开心)。
    h.set_setting("mimoStyleMode", r#""tag""#);
    h.set_setting("mimoStyle", r#""开心""#);
    s.handle_message(r#"{"op":"listen"}"#, &ctx, VIEW).unwrap();
    let body = body_of(&h);
    assert_eq!(body["model"], "mimo-v2.5-tts");
    assert_eq!(body["messages"][0]["content"], "(开心)正文内容。");
    s.handle_message(r#"{"op":"tts-next"}"#, &ctx, VIEW).unwrap(); // 单块 → 会话结束

    // 自然语言控制：指令在 user 消息、正文不包裹。
    h.set_setting("mimoStyleMode", r#""natural""#);
    h.set_setting("mimoVoiceDescription", r#""用温柔的语气朗读""#);
    s.handle_message(r#"{"op":"listen"}"#, &ctx, VIEW).unwrap();
    let body = body_of(&h);
    assert_eq!(body["messages"][0]["role"], "user");
    assert_eq!(body["messages"][0]["content"], "用温柔的语气朗读");
    assert_eq!(body["messages"][1]["role"], "assistant");
    assert_eq!(body["messages"][1]["content"], "正文内容。");
    s.handle_message(r#"{"op":"tts-next"}"#, &ctx, VIEW).unwrap();

    // 音色设计方式：模型切换 + 描述作 user 消息 + audio 不带 voice。
    h.set_setting("mimoStyleMode", r#""design""#);
    s.handle_message(r#"{"op":"listen"}"#, &ctx, VIEW).unwrap();
    let body = body_of(&h);
    assert_eq!(body["model"], "mimo-v2.5-tts-voicedesign");
    assert_eq!(body["messages"][0]["role"], "user");
    assert_eq!(body["messages"][0]["content"], "用温柔的语气朗读");
    assert_eq!(body["messages"][1]["content"], "正文内容。");
    assert!(body["audio"].get("voice").is_none(), "voicedesign 不带 voice 参数");
}

/// VoiceDesign 模型要求音色描述：描述为空启动即报错提示；填写后正常合成。
#[test]
fn tts_voicedesign_requires_description() {
    let (h, mut s) = session();
    let ctx = h.invocation();
    h.set_secret("mimo-api-key", "k");
    h.set_setting("mimoStyleMode", r#""design""#);
    s.state.lines = vec!["正文".into()];

    // 描述为空 → 启动失败，提示填写描述（不发合成请求）。
    s.handle_message(r#"{"op":"listen"}"#, &ctx, VIEW).unwrap();
    assert!(!s.tts.active, "描述为空不开始会话");
    assert!(h.notifications().iter().any(|n| n.body.contains("音色描述")));
    assert!(!h.requests().iter().any(|r| r.url.contains("xiaomimimo")), "未发起合成请求");

    // 填写描述 → 正常合成。
    h.set_setting("mimoVoiceDescription", r#""年轻女性，声音温柔甜美""#);
    h.on_fetch(|_req| {
        Ok(openidea_plugin::HttpResponse {
            status: 200,
            headers: vec![],
            body: b(r#"{"choices":[{"message":{"audio":{"data":"cGNt"}}}]}"#),
        })
    });
    s.handle_message(r#"{"op":"listen"}"#, &ctx, VIEW).unwrap();
    assert!(s.tts.active, "填写描述后正常合成");
}

/// TTS 预设弹窗：命令打开 + 快照按方式分组/含当前生效与覆盖来源 +
/// apply 写覆盖（优先于设置页值）+ clear 恢复跟随设置页。
#[test]
fn tts_presets_dialog_flow() {
    let (h, mut s) = session();
    let ctx = h.invocation();
    h.set_secret("mimo-api-key", "k");

    // 默认（tag 方式）→ 风格指令组；命令打开弹窗并 reveal。
    s.run_command("tts-presets", &ctx, None).unwrap();
    assert!(h.revealed_views().iter().any(|v| v == DIALOG_TTS_PRESETS));
    let last_state = || h.view_messages().last().map(|(_, m)| m.clone()).unwrap_or_default();
    assert!(last_state().contains("风格指令") && last_state().contains("幼儿园教师"), "{}", last_state());

    // 应用预设 0（幼儿园教师）→ 覆盖生效，设置页值被忽略。
    let first_style = Session::tts_presets_for("tag").1[0].text.clone();
    s.handle_message(r#"{"op":"apply","idx":0}"#, &ctx, DIALOG_TTS_PRESETS).unwrap();
    assert_eq!(Session::mimo_description(), first_style);
    h.set_setting("mimoVoiceDescription", r#""设置页值""#);
    assert_eq!(Session::mimo_description(), first_style, "覆盖优先于设置页");
    // 覆盖来源在快照里是枚举值 "preset"（页面的「预设覆盖」徽标是页面侧文案）。
    assert!(last_state().contains("preset"), "{}", last_state());

    // 清除覆盖 → 恢复跟随设置页值。
    s.handle_message(r#"{"op":"clear"}"#, &ctx, DIALOG_TTS_PRESETS).unwrap();
    assert_eq!(Session::mimo_description(), "设置页值");

    // design 方式 → 音色描述组（预设名单随方式切换；「江湖女侠」仅在风格指令组）。
    h.set_setting("mimoStyleMode", r#""design""#);
    s.handle_message(r#"{"op":"ready"}"#, &ctx, DIALOG_TTS_PRESETS).unwrap();
    let st = last_state();
    assert!(st.contains("音色描述") && st.contains("磁性男声"), "{st}");
    assert!(!st.contains("江湖女侠"), "design 方式不应含风格指令组：{st}");
}

/// 音色设计缺描述时，听书失败通知附「选择预设」按钮（命令打开预设弹窗）。
#[test]
fn tts_design_empty_offers_preset_button() {
    let (h, mut s) = session();
    let ctx = h.invocation();
    h.set_secret("mimo-api-key", "k");
    h.set_setting("mimoStyleMode", r#""design""#);
    s.state.lines = vec!["正文".into()];
    s.handle_message(r#"{"op":"listen"}"#, &ctx, VIEW).unwrap();
    let n = h
        .notifications_with_actions()
        .into_iter()
        .find(|a| a.actions.iter().any(|x| x.command == "tts-presets"))
        .expect("失败通知应带选择预设按钮");
    assert!(n.notification.body.contains("音色描述"), "{}", n.notification.body);
    // 按钮点击等价于命令：打开预设弹窗。
    s.run_command("tts-presets", &ctx, None).unwrap();
    assert!(h.revealed_views().iter().any(|v| v == DIALOG_TTS_PRESETS));
}

/// view::handle 的准入名单包含新弹窗：tts-presets 的消息不被 NotFound 拒收
/// （其余测试直接走 `handle_message`，抓不到真实派发层的名单校验）。
#[test]
fn view_handle_accepts_tts_presets_dialog() {
    let (h, mut s) = session();
    let ctx = h.invocation();
    let evt = openidea_plugin::views::ViewEvent::Message(r#"{"op":"ready"}"#.to_owned());
    assert!(crate::app::view::handle(&mut s, DIALOG_TTS_PRESETS, evt, &ctx).is_ok());
}

/// apply 携带 text（弹窗文本区可编辑）：按文本写覆盖；空文本 = 清除；
/// idx 仅用于通知里的预设名（旧协议无 text 键时按 idx 查全文——
/// `tts_presets_dialog_flow` 覆盖该路径）。
#[test]
fn tts_presets_apply_text_override() {
    let (h, mut s) = session();
    let ctx = h.invocation();
    h.set_setting("mimoStyleMode", r#""natural""#);
    // 选中预设并修改文本：覆盖为修改后的文本。
    s.handle_message(r#"{"op":"apply","idx":0,"text":"自定义修改后的指令文本"}"#, &ctx, DIALOG_TTS_PRESETS).unwrap();
    assert_eq!(Session::mimo_description(), "自定义修改后的指令文本");
    assert_eq!(Session::mimo_desc_source(), "preset");
    // 文本清空后确定 = 清除覆盖（回落下拉/描述文本）。
    h.set_setting("mimoVoiceDescription", r#""描述文本""#);
    s.handle_message(r#"{"op":"apply","idx":0,"text":"  "}"#, &ctx, DIALOG_TTS_PRESETS).unwrap();
    assert!(Session::tts_desc_override().is_empty());
    assert_eq!(Session::mimo_description(), "描述文本");
}

/// 描述三级解析：弹窗覆盖 > 下拉预设 > 描述文本；「自定义」/非法值/
/// 跨组选名落到下一档；tag 方式不查下拉。
#[test]
fn tts_description_resolution_tiers() {
    let (host, _s) = session();
    // 默认全空 → 空（来源=设置页档）。
    assert_eq!(Session::mimo_description(), "");
    assert_eq!(Session::mimo_desc_source(), "settings");
    // 描述文本生效。
    host.set_setting("mimoVoiceDescription", r#""用温柔的语气朗读""#);
    assert_eq!(Session::mimo_description(), "用温柔的语气朗读");
    // natural 方式 + 风格指令下拉：下拉优先于描述文本。
    host.set_setting("mimoStyleMode", r#""natural""#);
    host.set_setting("mimoStylePreset", r#""电台深夜DJ""#);
    let night = Session::tts_presets_for("natural").1.iter()
        .find(|p| p.name == "电台深夜DJ").expect("电台深夜DJ 在风格指令组").text.clone();
    assert_eq!(Session::mimo_description(), night, "下拉预设优先于描述文本");
    assert_eq!(Session::mimo_desc_source(), "dropdown");
    // 弹窗覆盖优先于下拉。
    Session::save_tts_desc_override("弹窗覆盖文本");
    assert_eq!(Session::mimo_description(), "弹窗覆盖文本");
    assert_eq!(Session::mimo_desc_source(), "preset");
    // 清除覆盖 → 回落下拉。
    Session::save_tts_desc_override("");
    assert_eq!(Session::mimo_description(), night);
    // 「自定义」/非法值（预设改名）→ 落到描述文本。
    host.set_setting("mimoStylePreset", r#""自定义""#);
    assert_eq!(Session::mimo_description(), "用温柔的语气朗读");
    host.set_setting("mimoStylePreset", r#""改名的预设""#);
    assert_eq!(Session::mimo_description(), "用温柔的语气朗读", "非法下拉值落空");
    // design 方式查音色描述组：选风格指令组的名字查无 → 落描述文本。
    host.set_setting("mimoStyleMode", r#""design""#);
    host.set_setting("mimoDescPreset", r#""江湖女侠""#);
    assert_eq!(Session::mimo_description(), "用温柔的语气朗读");
    host.set_setting("mimoDescPreset", r#""磁性男声 - 适合悬疑/历史""#);
    let magnetic = Session::tts_presets_for("design").1.iter()
        .find(|p| p.name == "磁性男声 - 适合悬疑/历史").expect("磁性男声在音色描述组").text.clone();
    assert_eq!(Session::mimo_description(), magnetic);
    // tag 方式不使用描述：不查下拉。
    host.set_setting("mimoStyleMode", r#""tag""#);
    assert_eq!(Session::mimo_description(), "用温柔的语气朗读");
    assert_eq!(Session::mimo_desc_source(), "settings");
}

/// 多段开始合成通知 + 末块播完的会话结束通知（阶段 2A 交互完善）。
#[test]
fn tts_start_and_finished_notifications() {
    let (h, mut s) = session();
    let ctx = h.invocation();
    h.set_secret("mimo-api-key", "k");
    h.on_fetch(|req| {
        let body: Vec<u8> = if req.url.contains("xiaomimimo") {
            b(r#"{"choices":[{"message":{"audio":{"data":"cGNt"}}}]}"#)
        } else {
            b(r#"<body><div id="content"><p>正文</p></div></body>"#)
        };
        Ok(openidea_plugin::HttpResponse { status: 200, headers: vec![], body })
    });
    s.state.lines = vec!["字".repeat(450)]; // 450 字 → 3 段

    s.handle_message(r#"{"op":"listen"}"#, &ctx, VIEW).unwrap();
    assert!(s.tts.active);
    assert!(h.notifications().iter().any(|n| n.body.contains("开始合成（共 3 段）")));

    // 页面播完末块：会话结束 + 「本章朗读完毕」通知。
    s.handle_message(r#"{"op":"tts-finished"}"#, &ctx, VIEW).unwrap();
    assert!(!s.tts.active);
    assert!(h.notifications().iter().any(|n| n.body.contains("本章朗读完毕")));
    // 会话已结束后的重复 tts-finished：不再通知。
    let before = h.notifications().len();
    s.handle_message(r#"{"op":"tts-finished"}"#, &ctx, VIEW).unwrap();
    assert_eq!(h.notifications().len(), before);
}

/// 听书失败路径与翻章停播：首块合成失败不残留活动会话；翻章自动停止。
#[test]
fn tts_stops_on_error_and_chapter_change() {
    let (h, mut s) = session();
    let ctx = h.invocation();
    h.set_secret("mimo-api-key", "k");
    h.on_fetch(|req| {
        let body: Vec<u8> = if req.url.contains("xiaomimimo") {
            // 首块合成即失败（HTTP 500）。
            b(r#"{"error":"boom"}"#)
        } else {
            b(r#"<body><div id="content"><p>正文</p></div></body>"#)
        };
        // 500 状态码走 resp.status 分支。
        Ok(openidea_plugin::HttpResponse { status: 500, headers: vec![], body })
    });
    s.state.book = Some(BookInfo { book_id: "1".into(), book_name: "书".into(), ..Default::default() });
    s.state.site_id = "xbiqugu.net".into();
    s.state.toc = vec![
        TocEntry { title: "第一章".into(), url: "http://x/c/1".into() },
        TocEntry { title: "第二章".into(), url: "http://x/c/2".into() },
    ];
    s.state.lines = vec!["正文内容".into()];

    s.handle_message(r#"{"op":"listen"}"#, &ctx, VIEW).unwrap();
    assert!(!s.tts.active, "failed synthesis leaves no session");
    assert!(s.status.starts_with("error:"), "{}", s.status);

    // 成功路径 + 翻章停播（原版 stopTTS 语义）。
    h.on_fetch(|req| {
        let body: Vec<u8> = if req.url.contains("xiaomimimo") {
            b(r#"{"choices":[{"message":{"audio":{"data":"cGNt"}}}]}"#)
        } else {
            b(r#"<body><div id="content"><p>第二章正文</p></div></body>"#)
        };
        Ok(openidea_plugin::HttpResponse { status: 200, headers: vec![], body })
    });
    s.handle_message(r#"{"op":"listen"}"#, &ctx, VIEW).unwrap();
    assert!(s.tts.active);
    s.next_chapter().unwrap();
    assert_eq!(s.state.chapter_idx, 1);
    assert!(!s.tts.active, "chapter change stops TTS");
}

#[test]
fn in_shelf_flag_reflects_the_current_book() {
    let (h, mut s) = session();
    s.state.book = Some(BookInfo { book_id: "b1".into(), book_name: "书".into(), ..Default::default() });
    assert_eq!(s.state_json()["inShelf"], false);
    s.toggle_shelf().unwrap();
    assert_eq!(s.state_json()["inShelf"], true);
    let _ = h;
}

#[test]
fn reading_creates_history_entry() {
    let (h, mut s) = session();
    h.on_fetch(|req| {
        let body: Vec<u8> = if req.url.contains("/c/1") {
            b(r#"<body><div id="content"><p>正文</p></div></body>"#).to_vec()
        } else {
            b(r#"<body><div id="list"><dl>
                <dd><a href="/0001.html">第一章</a></dd></dl></div></body>"#).to_vec()
        };
        Ok(openidea_plugin::HttpResponse { status: 200, headers: vec![], body })
    });
    s.state.book = Some(BookInfo {
        book_id: "h1".into(),
        book_url: "http://x/book/1.html".into(),
        book_name: "历史书".into(),
        ..Default::default()
    });
    s.state.site_id = "xbiqugu.net".into();
    s.state.toc = vec![TocEntry { title: "第一章".into(), url: "http://x/c/1".into() }];
    s.open_chapter(0).unwrap();
    // 阅读即产生 in_shelf=false 的历史条目。
    assert_eq!(s.shelf.len(), 1);
    assert!(!s.shelf[0].in_shelf);
    assert_eq!(s.state_json()["inShelf"], false);
    // toggle → 翻转为书架项（不新增条目）。
    assert!(s.toggle_shelf().unwrap());
    assert_eq!(s.shelf.len(), 1);
    assert!(s.shelf[0].in_shelf);
    // 再 toggle → 移出：条目转为历史保留（原版 removeFromShelf 只翻 inShelf）。
    assert!(!s.toggle_shelf().unwrap());
    assert_eq!(s.shelf.len(), 1, "entry kept as history");
    assert!(!s.shelf[0].in_shelf);
}

#[test]
fn history_trimmed_to_50() {
    let (h, mut s) = session();
    // 60 条历史（in_shelf=false）+ 1 条书架项。
    for i in 0..60 {
        s.shelf.push(ShelfEntry {
            unique_key: format!("k{i}"),
            book_name: format!("b{i}"),
            last_read_at: 1000 + i,
            in_shelf: false,
            ..Default::default()
        });
    }
    s.shelf.push(ShelfEntry {
        unique_key: "shelf1".into(),
        in_shelf: true,
        last_read_at: 1,
        ..Default::default()
    });
    s.save_shelf();
    let non_shelf = s.shelf.iter().filter(|e| !e.in_shelf).count();
    assert_eq!(non_shelf, 50, "history capped at 50");
    assert_eq!(s.shelf.iter().filter(|e| e.in_shelf).count(), 1, "shelf item kept");
    // 最旧的（last_read_at 最小）被裁掉，最新保留。
    assert!(s.shelf.iter().any(|e| e.unique_key == "k59"));
    assert!(!s.shelf.iter().any(|e| e.unique_key == "k0"));
    let _ = h;
}

/// 当前行内容**无论是否开启行号显示都展示**：关行号时 `书名·章节|内容`，
/// 开行号时 `行/总|内容`。
#[test]
fn status_bar_shows_line_content_regardless_of_show_line_num() {
    let (h, mut s) = session();
    s.state.book = Some(BookInfo { book_name: "完美世界".into(), ..Default::default() });
    s.state.chapter_title = "第一章".into();
    s.state.lines = vec!["第一行内容".into(), "第二行内容".into()];
    s.state.line = 2;
    // 行号关（默认）：书名·章节|当前行内容。
    s.update_status_bar();
    let text = h.status_items().get(STATUS_ID).expect("status item").text.clone();
    assert_eq!(text, "完美世界·第一章 | 第二行内容", "got: {text}");
    // 行号开：行/总|当前行内容。
    h.set_setting("showLineNum", "true");
    s.update_status_bar();
    let items = h.status_items();
    let item = items.get(STATUS_ID).expect("status item");
    assert!(item.text.contains("2/2 | 第二行内容"), "got: {}", item.text);
}

/// statusBarPrefix 模板（仅行号关时生效）：占位符 {book}/{chapter}/{no} 替换为
/// 书名/章节标题/章节号（当前/总）；纯文本原样显示。
#[test]
fn status_bar_prefix_template() {
    let (h, mut s) = session();
    s.state.book = Some(BookInfo { book_name: "完美世界".into(), ..Default::default() });
    s.state.chapter_title = "第一章".into();
    s.state.lines = vec!["a".into(), "b".into()];
    s.state.line = 2;
    s.state.chapter_idx = 1;
    s.state.toc = vec![TocEntry::default(); 2];
    let text = |h: &MockHost| h.status_items().get(STATUS_ID).expect("status item").text.clone();
    // 默认模板：书名·章节。
    s.update_status_bar();
    assert_eq!(text(&h), "完美世界·第一章 | b");
    // 仅章节占位符。
    h.set_setting("statusBarPrefix", r#""{chapter}""#);
    s.update_status_bar();
    assert_eq!(text(&h), "第一章 | b");
    // 章节号占位符 + 纯文本组合。
    h.set_setting("statusBarPrefix", r#""第{no}章 阅读中""#);
    s.update_status_bar();
    assert_eq!(text(&h), "第2/2章 阅读中 | b");
    // 纯文本（无占位符）原样显示。
    h.set_setting("statusBarPrefix", r#""阅读中""#);
    s.update_status_bar();
    assert_eq!(text(&h), "阅读中 | b");
    // 行号开时模板不生效：行/总 | 内容。
    h.set_setting("showLineNum", "true");
    s.update_status_bar();
    assert_eq!(text(&h), "2/2 | b");
}

#[test]
fn toggle_status_text_hides_and_shows_content() {
    let (h, mut s) = session();
    let ctx = h.invocation();
    h.set_setting("showLineNum", "true");
    s.state.book = Some(BookInfo { book_name: "完美世界".into(), ..Default::default() });
    s.state.chapter_title = "第一章".into();
    s.state.lines = vec!["第一行内容".into(), "第二行内容".into()];
    s.state.line = 2;
    s.update_status_bar();
    // 显示时：含行号与内容。
    assert!(h.status_items().get(STATUS_ID).expect("item").text.contains("2/2 | 第二行内容"));

    // 按一次 → 隐藏：状态栏只显示「W-Reader」，并持久化（原版 cacheService.setHideText）。
    s.run_command("toggle-status-text", &ctx, None).unwrap();
    assert!(s.state.hide_status_text, "flag 翻转为隐藏");
    assert_eq!(h.status_items().get(STATUS_ID).expect("item").text, "W-Reader");
    let storage = h.storage();
    let raw = storage.get(K_STATE).expect("state persisted");
    assert!(raw.contains("\"hide_status_text\":true"), "隐藏态已持久化: {raw}");

    // 再按一次 → 显示：恢复行号/内容。
    s.run_command("toggle-status-text", &ctx, None).unwrap();
    assert!(!s.state.hide_status_text, "flag 翻转回显示");
    assert!(h.status_items().get(STATUS_ID).expect("item").text.contains("2/2 | 第二行内容"));
}

#[test]
fn save_group_legado_auto_converted() {
    let (h, mut s) = session();
    h.answer_next_prompt(Some(&["ok"]));
    let (n, converted) = s
        .save_group(
            "Legado组",
            r#"{
              "bookSourceUrl": "https://legado.example.com",
              "bookSourceName": "Legado示例",
              "searchUrl": "https://legado.example.com/s?q={{key}}",
              "ruleSearch": {"bookList": "@css:.list li", "name": "@css:a"},
              "ruleToc": {"chapterList": "@css:#c li", "chapterName": "a", "chapterUrl": "a"},
              "ruleContent": {"content": "@css:#content"}
            }"#,
        )
        .unwrap();
    assert_eq!(n, 1);
    assert!(converted, "Legado 输入存转换后的 SiteBean 数组");
    // 分组内容是可再校验的 SiteBean 数组，不是 Legado 原文。
    let stored = s.group_json("Legado组").expect("stored");
    assert!(stored.trim_start().starts_with('['), "{stored}");
    Session::validate_site_rule(stored).expect("stored revalidates");
    s.switch_group("Legado组").unwrap();
    let site = s.site("legado.example.com").expect("converted site");
    assert_eq!(site.name, "Legado示例");
    assert!(site.search_rules.url.contains("${key}"));
    assert_eq!(site.search_rules.book_list_element_name, ".list li");
    assert!(h.storage().contains_key(K_SITES));
}

#[test]
fn content_pagination_follows_next_link_selector() {
    let (h, mut s) = session();
    h.on_fetch(|req| {
        let body: Vec<u8> = if req.url.contains("page2") {
            b(r#"<html><body><div id="content"><p>第二页内容</p></div>
                <a rel="next" href="http://x/end.html">next</a></body></html>"#).to_vec()
        } else if req.url.contains("end.html") {
            b(r#"<html><body><div id="content"><p>尾页内容</p></div></body></html>"#).to_vec()
        } else if req.url.contains("/c/1") {
            b(r#"<html><body><div id="content"><p>第一页内容</p></div>
                <a rel="next" href="http://x/c/1_page2.html">next</a></body></html>"#).to_vec()
        } else {
            b(r#"<html><body><p>search</p></body></html>"#).to_vec()
        };
        Ok(openidea_plugin::HttpResponse { status: 200, headers: vec![], body })
    });

    // 注入一个使用 CSS 选择器分页的自定义书源（含 `"#`，raw string 用 ## 定界）。
    let rule = r##"{
      "id": "page.site", "name": "分页站", "baseUrl": "http://x", "hasHtml": true,
      "searchRules": {"url": "http://x/s?k=${key}", "bookListElementName": "p"},
      "listMainRules": {},
      "chapterRules": {"contentElementName": "#content", "nextContentUrl": "a[rel=next]"}
    }"##;
    // 注入分组并切为生效（等价于弹窗保存 + 搜索弹窗选组）。
    s.sites_store.groups.insert("t".into(), format!("[{rule}]"));
    s.sites_store.selected = "t".into();
    s.refresh_sites();
    s.state.site_id = "page.site".into();
    s.state.book = Some(BookInfo { book_id: "1".into(), book_url: "http://x/c/1".into(), ..Default::default() });
    s.state.toc = vec![TocEntry { title: "第一章".into(), url: "http://x/c/1".into() }];
    s.open_chapter(0).unwrap();
    let text = s.state.lines.join("");
    assert!(text.contains("第一页内容"), "got: {text}");
    assert!(text.contains("第二页内容"), "pagination must fetch page 2: {text}");
    assert!(text.contains("尾页内容"), "pagination must fetch page 3: {text}");
}

// ---------------- 弹窗（对齐原版 SearchDialog / 目录 / 书架 / 加载本地） ----------------

#[test]
fn dialog_commands_reveal_dialogs() {
    let (h, mut s) = session();
    let ctx = h.invocation();

    // 搜索 / 书架 / 加载本地：直接 reveal 并推送各自的初始状态。
    s.run_command("search", &ctx, None).unwrap();
    s.run_command("open-shelf", &ctx, None).unwrap();
    s.run_command("load-local", &ctx, None).unwrap();
    let revealed = h.revealed_views();
    assert!(revealed.iter().any(|v| v == DIALOG_SEARCH), "{revealed:?}");
    assert!(revealed.iter().any(|v| v == DIALOG_SHELF), "{revealed:?}");
    assert!(revealed.iter().any(|v| v == DIALOG_LOCAL), "{revealed:?}");
    for d in [DIALOG_SEARCH, DIALOG_SHELF, DIALOG_LOCAL] {
        assert!(
            h.view_messages().iter().any(|(v, m)| v == d && m.contains("\"op\":\"state\"")),
            "initial state pushed to {d}"
        );
    }

    // 目录弹窗：无书时拒绝（原版 showBookDirectory 的错误分支）。
    assert!(matches!(s.run_command("chapter-list", &ctx, None), Err(Error::Failed(_))));
    s.state.toc = vec![TocEntry { title: "第一章".into(), url: "u".into() }];
    s.run_command("chapter-list", &ctx, None).unwrap();
    assert!(h.revealed_views().iter().any(|v| v == DIALOG_TOC));
    assert!(h.view_messages().iter().any(|(v, m)| v == DIALOG_TOC && m.contains("第一章")));
}

#[test]
fn search_dialog_select_book_then_chapter() {
    let (h, mut s) = session();
    let ctx = h.invocation();
    h.on_fetch(|req| {
        let url = req.url.clone();
        let body: Vec<u8> = if url.contains("searchkey") {
            b(r#"<html><body><div class="grid">
                  <table><tr><th>书名</th></tr>
                  <tr><td><a href="/book/1.html">完美世界</a></td></tr>
                  <tr><td><a href="/book/2.html">斗罗大陆</a></td></tr></table>
                </div></body></html>"#)
        } else if url.contains("/book/1.html") {
            b(r#"<body><div id="list"><dl>
                    <dd><a href="/0001.html">第一章</a></dd>
                    <dd><a href="/0002.html">第二章</a></dd>
                </dl></div></body>"#)
        } else {
            b(r#"<body><div id="content"><p>正文内容第一段</p></div></body>"#)
        };
        Ok(openidea_plugin::HttpResponse { status: 200, headers: vec![], body })
    });

    // 搜索 → 结果进入弹窗状态。
    s.handle_message(
        r#"{"op":"search","site":"xbiqugu.net","keyword":"完美世界"}"#,
        &ctx,
        DIALOG_SEARCH,
    )
    .unwrap();
    assert_eq!(s.search_results.len(), 2);
    let last = h
        .view_messages()
        .iter()
        .rev()
        .find(|(v, _)| v == DIALOG_SEARCH)
        .expect("search push")
        .1
        .clone();
    assert!(last.contains("完美世界") && last.contains("找到 2 本书"), "{last}");

    // 选书：只抓目录到 pending，不改阅读状态（原版 loadBookDirectory 语义）。
    s.handle_message(r#"{"op":"select-book","index":0}"#, &ctx, DIALOG_SEARCH).unwrap();
    assert_eq!(s.pending_toc.len(), 2);
    assert!(s.state.book.is_none(), "选书不提交阅读状态");

    // 点章节：提交书 + 目录，打开被点击的那一章。
    s.handle_message(r#"{"op":"select-chapter","index":1}"#, &ctx, DIALOG_SEARCH).unwrap();
    assert_eq!(s.state.chapter_idx, 1, "打开被点击的第二章");
    assert!(s.state.lines.join("").contains("正文内容第一段"));
    assert_eq!(s.state.toc.len(), 2, "目录已提交");
    // pending 保留：弹窗章节列表不消失，可继续点其他章节。
    assert_eq!(s.pending_toc.len(), 2);
    s.handle_message(r#"{"op":"select-chapter","index":0}"#, &ctx, DIALOG_SEARCH).unwrap();
    assert_eq!(s.state.chapter_idx, 0, "同一弹窗内可再点另一章");
    // 阅读页同步收到状态。
    assert!(h.view_messages().iter().any(|(v, m)| v == VIEW && m.contains("\"op\":\"state\"")));
}

#[test]
fn toc_dialog_select_stops_auto_read_and_local_refresh() {
    let (h, mut s) = session();
    let ctx = h.invocation();
    // 本地书（直接注入内存中的本地内容）。
    s.state.book = Some(BookInfo { book_id: "l1".into(), book_name: "本地书".into(), ..Default::default() });
    s.state.data_load_type = 2;
    s.state.toc = vec![
        TocEntry { title: "一".into(), url: String::new() },
        TocEntry { title: "二".into(), url: String::new() },
    ];
    s.local = Some(LocalBook {
        book: BookInfo::default(),
        toc: s.state.toc.clone(),
        contents: vec!["<p>内容一</p>".into(), "<p>内容二</p>".into()],
    });
    s.state.chapter_idx = 0;
    s.auto_read = true;

    // 点章节：加载正文 + 停自动阅读（原版 ChapterListAction 停定时器）。
    s.handle_message(r#"{"op":"select","index":1}"#, &ctx, DIALOG_TOC).unwrap();
    assert_eq!(s.state.chapter_idx, 1);
    assert!(s.state.lines.join("").contains("内容二"));
    assert!(!s.auto_read, "目录点击停止自动阅读");
    assert!(h.view_messages().iter().any(|(v, m)| v == VIEW && m.contains("\"op\":\"state\"")));

    // 本地目录刷新：提示无需刷新（原版 Messages.showInfoMessage）。
    s.handle_message(r#"{"op":"refresh"}"#, &ctx, DIALOG_TOC).unwrap();
    let last = h
        .view_messages()
        .iter()
        .rev()
        .find(|(v, _)| v == DIALOG_TOC)
        .expect("toc push")
        .1
        .clone();
    assert!(last.contains("本地文件目录无需刷新"), "{last}");
    assert!(h.notifications().iter().any(|n| n.body.contains("本地文件目录无需刷新")));
}

#[test]
fn shelf_dialog_lists_only_shelf_and_remove_keeps_history() {
    let (h, mut s) = session();
    let ctx = h.invocation();
    s.shelf.push(ShelfEntry {
        unique_key: "k1".into(),
        book_name: "书A".into(),
        in_shelf: true,
        added_at: 5,
        ..Default::default()
    });
    s.shelf.push(ShelfEntry {
        unique_key: "k2".into(),
        book_name: "历史书B".into(),
        in_shelf: false,
        added_at: 6,
        ..Default::default()
    });

    // ready：只列书架项（原版 getShelfItems 过滤 inShelf），历史不出现。
    s.handle_message(r#"{"op":"ready"}"#, &ctx, DIALOG_SHELF).unwrap();
    let last = h
        .view_messages()
        .iter()
        .rev()
        .find(|(v, _)| v == DIALOG_SHELF)
        .expect("shelf push")
        .1
        .clone();
    assert!(last.contains("书A"), "{last}");
    assert!(!last.contains("历史书B"), "历史条目不进书架弹窗: {last}");

    // 移出：确认后条目转为历史（原版 removeFromShelf 只翻 inShelf）。
    h.answer_next_prompt(Some(&["ok"]));
    s.handle_message(r#"{"op":"remove","key":"k1"}"#, &ctx, DIALOG_SHELF).unwrap();
    assert_eq!(s.shelf.len(), 2, "条目保留为历史");
    let k1 = s.shelf.iter().find(|e| e.unique_key == "k1").expect("k1 kept");
    assert!(!k1.in_shelf);
    let last = h
        .view_messages()
        .iter()
        .rev()
        .find(|(v, _)| v == DIALOG_SHELF)
        .expect("shelf push")
        .1
        .clone();
    assert!(!last.contains("书A"), "移出后不在书架列表: {last}");

    // 取消确认则不动。
    h.answer_next_prompt(None);
    s.shelf[0].in_shelf = true;
    s.handle_message(r#"{"op":"remove","key":"k1"}"#, &ctx, DIALOG_SHELF).unwrap();
    assert!(s.shelf.iter().find(|e| e.unique_key == "k1").unwrap().in_shelf);
}

/// 自动滚屏速率下拉存枚举值（API 1.21 enumOptions 显示原版文案标签）：
/// `Session::settings()` 按值解析；旧 label 值仍识别（迁移兼容）；
/// 未设置或非法值回落 20%/s (适中)。
#[test]
fn auto_scroll_speed_maps_dropdown_value() {
    let host = MockHost::install();
    assert_eq!(Session::settings().auto_scroll_speed, 20, "未设置回落适中");
    host.set_setting("autoScrollSpeed", r#""10""#);
    assert_eq!(Session::settings().auto_scroll_speed, 10);
    host.set_setting("autoScrollSpeed", r#""0""#);
    assert_eq!(Session::settings().auto_scroll_speed, 0);
    // 旧 label 值（枚举化之前存的下拉文案）仍识别。
    host.set_setting("autoScrollSpeed", r#""10%/s (慢速)""#);
    assert_eq!(Session::settings().auto_scroll_speed, 10);
    // 不在选项集内的值回落默认。
    host.set_setting("autoScrollSpeed", r#""7""#);
    assert_eq!(Session::settings().auto_scroll_speed, 20);
}

#[test]
fn load_local_dialog_cfg_persists_and_ok_loads() {
    let host = MockHost::install().with_capabilities(&["storage", "fs.read:/books"]);
    let mut s = Session::default();
    s.load();
    let ctx = host.invocation();

    // ready：默认配置（charset 回落到 IDE 设置 GBK）。
    s.handle_message(r#"{"op":"ready"}"#, &ctx, DIALOG_LOCAL).unwrap();
    let last = host
        .view_messages()
        .iter()
        .rev()
        .find(|(v, _)| v == DIALOG_LOCAL)
        .expect("local push")
        .1
        .clone();
    assert!(last.contains(r#""charset":"GBK""#), "{last}");

    // cfg：字符集改动即持久化（原版 action listener 即写 settings）。
    s.handle_message(r#"{"op":"cfg","charset":"UTF-8"}"#, &ctx, DIALOG_LOCAL).unwrap();
    assert_eq!(Session::local_cfg().charset, "UTF-8");
    assert!(host.storage().contains_key(K_LOCALCFG));

    // ok：四项一并保存 → 选文件 → 加载。
    host.add_external_file(
        "/books/novel.txt",
        "第一章开始\n正文一\n第二章再来\n正文二\n",
    );
    host.answer_next_prompt(Some(&["/books/novel.txt"]));
    s.handle_message(
        r#"{"op":"ok","charset":"UTF-8","showLocalImg":true,"regex":"","rules":"s/广告//g"}"#,
        &ctx,
        DIALOG_LOCAL,
    )
    .unwrap();
    let cfg = Session::local_cfg();
    assert!(cfg.show_local_img, "showLocalImg persisted");
    assert_eq!(cfg.content_rules, "s/广告//g", "rules persisted");
    assert_eq!(cfg.charset, "UTF-8");
    assert!(s.state.book.is_some(), "本地书已打开");
    assert_eq!(s.state.data_load_type, 2);
    assert!(s.state.toc.len() >= 2, "按章节正则切章: {:?}", s.state.toc);
    assert!(host.notifications().iter().any(|n| n.body.contains("加载成功")));
}

// ---------------- 自定义书源分组（原版 CustomSiteRuleDialogNew） ----------------

/// 取推给某弹窗的最后一条 state 并解析。
fn last_dialog_state(h: &MockHost, dialog: &str) -> Value {
    let raw = h
        .view_messages()
        .iter()
        .rev()
        .find(|(v, _)| v == dialog)
        .unwrap_or_else(|| panic!("no push to {dialog}"))
        .1
        .clone();
    serde_json::from_str(&raw).expect("state json")
}

#[test]
fn sites_store_migrates_flat_array() {
    let host = MockHost::install().with_capabilities(&["storage"]);
    // 旧版格式：平铺 Vec<SiteBean>（内置 ∪ 自定义按 id 覆盖的生效列表）。
    host::storage::set(
        K_SITES,
        r#"[{"id":"old.site","name":"旧自定义","baseUrl":"https://old.site","hasHtml":true}]"#,
    )
    .unwrap();
    let mut s = Session::default();
    s.load();
    // 迁移进 Default 且与内置合并（保持旧语义），生效书源两者皆有。
    let stored = s.group_json(DEFAULT_GROUP).expect("default group");
    assert!(stored.contains("old.site") && stored.contains("xbiqugu.net"), "merged");
    assert!(s.site("old.site").is_some());
    assert!(s.site("xbiqugu.net").is_some());
    assert_eq!(s.sites_store.selected, DEFAULT_GROUP);
    // 迁移已回写 v2 分组格式。
    let storage = host.storage();
    let raw = storage.get(K_SITES).expect("persisted");
    assert!(raw.contains("\"groups\""), "v2 format: {raw}");
}

#[test]
fn site_rules_dialog_lifecycle() {
    let (h, mut s) = session();
    let ctx = h.invocation();

    // ready：预选生效分组并回显其原始内容（原版 loadGroupList）。
    s.handle_message(r#"{"op":"ready"}"#, &ctx, DIALOG_SITE_RULES).unwrap();
    let st = last_dialog_state(&h, DIALOG_SITE_RULES);
    assert_eq!(st["selected"], DEFAULT_GROUP);
    assert!(st["content"].as_str().unwrap().contains("xbiqugu.net"));
    assert_eq!(st["contentSeq"], 0);

    // 添加：输入新组名 → 只准备空编辑器，未保存不入组（原版 addNewGroup）。
    h.answer_next_prompt(Some(&["书源2"]));
    s.handle_message(r#"{"op":"add"}"#, &ctx, DIALOG_SITE_RULES).unwrap();
    let st = last_dialog_state(&h, DIALOG_SITE_RULES);
    assert_eq!(st["name"], "书源2");
    assert_eq!(st["content"], "");
    assert_eq!(st["contentSeq"], 1, "编辑器被重置");
    assert_eq!(st["groups"], json!(["Default"]), "保存前不入组");

    // 重复添加已存在的组：提示并载入其内容。
    h.answer_next_prompt(Some(&["Default"]));
    s.handle_message(r#"{"op":"add"}"#, &ctx, DIALOG_SITE_RULES).unwrap();
    assert!(h.notifications().iter().any(|n| n.body.contains("分组【Default】已存在")));
    let st = last_dialog_state(&h, DIALOG_SITE_RULES);
    assert!(st["content"].as_str().unwrap().contains("xbiqugu.net"));

    // 校验空内容 → 中性提示。
    s.handle_message(r#"{"op":"verify","name":"书源2","content":""}"#, &ctx, DIALOG_SITE_RULES).unwrap();
    let st = last_dialog_state(&h, DIALOG_SITE_RULES);
    assert!(st["status"].as_str().unwrap().contains("请输入自定义书源规则"));

    // 保存（校验 → 确认）→ 入组；selected 不变（原版 saveRule 不写 selected）。
    h.answer_next_prompt(Some(&["ok"]));
    s.handle_message(
        r#"{"op":"save","name":"书源2","content":"[{\"id\":\"s2.site\",\"name\":\"二\",\"baseUrl\":\"https://s2.site\"}]"}"#,
        &ctx,
        DIALOG_SITE_RULES,
    )
    .unwrap();
    assert!(s.group_json("书源2").is_some());
    assert_eq!(s.sites_store.selected, DEFAULT_GROUP, "保存不切生效分组");
    let st = last_dialog_state(&h, DIALOG_SITE_RULES);
    let groups = st["groups"].as_array().unwrap();
    assert!(groups.iter().any(|g| g == "书源2"), "列表出现新组");
    assert_eq!(st["contentSeq"], 3, "保存回显递增序号（add×2 已用掉 1、2）");

    // 选组：回显该组内容。
    s.handle_message(r#"{"op":"select","key":"书源2"}"#, &ctx, DIALOG_SITE_RULES).unwrap();
    let st = last_dialog_state(&h, DIALOG_SITE_RULES);
    assert_eq!(st["name"], "书源2");
    assert!(st["content"].as_str().unwrap().contains("s2.site"));
    assert_eq!(st["contentSeq"], 4);

    // 格式化：压缩 JSON → pretty-print。
    s.handle_message(
        r#"{"op":"format","name":"x","content":"[{\"a\":1}]"}"#,
        &ctx,
        DIALOG_SITE_RULES,
    )
    .unwrap();
    let st = last_dialog_state(&h, DIALOG_SITE_RULES);
    assert!(st["content"].as_str().unwrap().contains('\n'), "pretty: {}", st["content"]);

    // Default 不可删（原版保护）。
    s.handle_message(r#"{"op":"delete","key":"Default"}"#, &ctx, DIALOG_SITE_RULES).unwrap();
    assert!(h.notifications().iter().any(|n| n.body.contains("默认分组不能删除")));
    assert!(s.group_json(DEFAULT_GROUP).is_some());

    // 确认删除 → 出组。
    h.answer_next_prompt(Some(&["ok"]));
    s.handle_message(r#"{"op":"delete","key":"书源2"}"#, &ctx, DIALOG_SITE_RULES).unwrap();
    assert!(s.group_json("书源2").is_none());
    assert!(h.notifications().iter().any(|n| n.body.contains("删除成功")));

    // 取消确认 → 保留。
    s.sites_store.groups.insert("keep".into(), "[]".into());
    h.answer_next_prompt(None);
    s.handle_message(r#"{"op":"delete","key":"keep"}"#, &ctx, DIALOG_SITE_RULES).unwrap();
    assert!(s.group_json("keep").is_some());

    // 重置 → 清空编辑器（seq 递增）。
    let seq_before = last_dialog_state(&h, DIALOG_SITE_RULES)["contentSeq"].as_u64().unwrap();
    s.handle_message(r#"{"op":"reset"}"#, &ctx, DIALOG_SITE_RULES).unwrap();
    let st = last_dialog_state(&h, DIALOG_SITE_RULES);
    assert_eq!(st["name"], "");
    assert_eq!(st["content"], "");
    assert!(st["contentSeq"].as_u64().unwrap() > seq_before);

    // 规则教程打开原版 Wiki。
    s.handle_message(r#"{"op":"guide"}"#, &ctx, DIALOG_SITE_RULES).unwrap();
}

#[test]
fn search_dialog_group_combo_switches_sites() {
    let (h, mut s) = session();
    let ctx = h.invocation();
    // 一个只含单一书源的分组。
    s.sites_store
        .groups
        .insert("小组".into(), r#"[{"id":"only.site","name":"唯一","baseUrl":"https://only.site","hasHtml":true}]"#.into());
    s.save_sites();

    s.handle_message(r#"{"op":"ready"}"#, &ctx, DIALOG_SEARCH).unwrap();
    let st = last_dialog_state(&h, DIALOG_SEARCH);
    assert_eq!(st["groups"], json!(["Default", "小组"]));
    assert_eq!(st["selected"], DEFAULT_GROUP);

    // 切组（原版 siteGroupComboBox 监听）→ 生效书源整体切换。
    s.handle_message(r#"{"op":"group","key":"小组"}"#, &ctx, DIALOG_SEARCH).unwrap();
    assert_eq!(s.sites_store.selected, "小组");
    assert!(s.site("only.site").is_some());
    assert!(s.site("xbiqugu.net").is_none(), "Default 书源不再生效");
    let st = last_dialog_state(&h, DIALOG_SEARCH);
    assert_eq!(st["site"], "only.site", "下拉预选随分组回落到首个");

    // 切回 Default。
    s.handle_message(r#"{"op":"group","key":"Default"}"#, &ctx, DIALOG_SEARCH).unwrap();
    assert!(s.site("xbiqugu.net").is_some());

    // 不存在的分组 → 错误状态。
    s.handle_message(r#"{"op":"group","key":"nope"}"#, &ctx, DIALOG_SEARCH).unwrap();
    let st = last_dialog_state(&h, DIALOG_SEARCH);
    assert!(st["status"].as_str().unwrap().contains("error:"));
}

#[test]
fn site_lookup_across_groups_and_shelf_display() {
    let (h, mut s) = session();
    s.sites_store.groups.insert(
        "g2".into(),
        r#"[{"id":"g2.site","name":"G2","baseUrl":"https://g2.site","hasHtml":true}]"#.into(),
    );

    // 当前分组没有 → 跨分组找到；activate 切到该组。
    assert!(s.site("g2.site").is_none());
    assert!(s.find_site_any("g2.site").is_some());
    assert!(s.activate_site_group("g2.site"));
    assert_eq!(s.sites_store.selected, "g2");
    assert!(s.site("g2.site").is_some());
    assert!(!s.activate_site_group("nope.site"), "不存在的书源");

    // 书架条目按 site_group 显示【分组】（原版 formatDisplayText）。
    s.shelf.push(ShelfEntry {
        unique_key: "k".into(),
        site_group: "g2".into(),
        site_id: "g2.site".into(),
        book_name: "B".into(),
        in_shelf: true,
        ..Default::default()
    });
    let v = s.shelf_state_json();
    assert_eq!(v["items"][0]["site"], "g2");
    let _ = h;
}
