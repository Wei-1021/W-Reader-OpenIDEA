//! 阅读器工具窗口视图（`[[contributes.views]]`；侧边栏图标切换功能声明了
//! `reader` / `reader-bleak` / `reader-hollow` 三个预设视图，渲染同一页面）。
//!
//! 一个沙箱 HTML 页面常驻阅读内容（工具栏 + 正文），通过
//! `openidea.postMessage` / `openidea.onMessage` 与插件通信
//! （JSON op 由 [`crate::app::Session::handle_message`] 按 view id 分发）。
//! 搜索/目录/书架/加载本地配置是四个模态弹窗（`web/*.html`，
//! `[[contributes.dialogs]]`），工具栏按钮发 `{op:"dialog"}` 由插件 reveal。
//! 插件在任何状态变化时推送完整的 `state` 快照。
//!
//! 顶部图标工具栏对应原版 IDEA 侧边栏工具栏；图标在构建时从
//! `assets/icon` 内联注入（`__ICON_*__` 占位符），快捷键提示渲染时
//! 从清单 keymaps 注入（`__KEY_<命令>__` 占位符，解析在 `util::keymap_hints`）。

use crate::app::{
    DIALOG_LOCAL, DIALOG_SEARCH, DIALOG_SHELF, DIALOG_SITE_RULES, DIALOG_TOC, DIALOG_TTS_PRESETS, MANIFEST,
    READER_VIEWS, Session, keymap_hints,
};
use openidea_plugin::views::{Body, View, ViewEvent, Viewport};
use openidea_plugin::{Error, Invocation};

/// 页面本体；`__START__` 替换为初始状态 JSON，`__ICON_*__` 替换为
/// `assets/icon` 里的 SVG 标记，`__KEY_<命令>__` 替换为 plugin.toml
/// `[[contributes.keymaps]]` 声明的实际快捷键（含括号与前导空格）。
const PAGE: &str = include_str!("page.html");

/// `(占位符, svg 路径)` —— 顺序与原版工具栏一致。
const ICONS: &[(&str, &str)] = &[
    ("__ICON_SEARCH__", include_str!("../../assets/icon/search.svg")),
    ("__ICON_TOC__", include_str!("../../assets/icon/toc.svg")),
    ("__ICON_LISTEN__", include_str!("../../assets/icon/listen_book.svg")),
    ("__ICON_TTS_PAUSE__", include_str!("../../assets/icon/audio_pause.svg")),
    ("__ICON_TTS_PLAY__", include_str!("../../assets/icon/audio_reading_play.svg")),
    ("__ICON_TTS_PRESETS__", include_str!("../../assets/icon/tts_presets.svg")),
    ("__ICON_SCROLL_PLAY__", include_str!("../../assets/icon/auto_scroll_play.svg")),
    ("__ICON_SCROLL_STOP__", include_str!("../../assets/icon/auto_scroll_stop.svg")),
    ("__ICON_FONT_SUB__", include_str!("../../assets/icon/font_sub.svg")),
    ("__ICON_FONT_ADD__", include_str!("../../assets/icon/font_add.svg")),
    ("__ICON_PREV__", include_str!("../../assets/icon/prev_chapter.svg")),
    ("__ICON_NEXT__", include_str!("../../assets/icon/next_chapter.svg")),
    ("__ICON_COLORS__", include_str!("../../assets/icon/colors.svg")),
    ("__ICON_FOLDER__", include_str!("../../assets/icon/folder.svg")),
    ("__ICON_SETTINGS__", include_str!("../../assets/icon/settings.svg")),
    ("__ICON_CUSTOM_SITE__", include_str!("../../assets/icon/custom_site.svg")),
    ("__ICON_BOOKSHELF__", include_str!("../../assets/icon/bookshelf.svg")),
    ("__ICON_ADD_SHELF__", include_str!("../../assets/icon/add_to_shelf.svg")),
    ("__ICON_IN_SHELF__", include_str!("../../assets/icon/in_shelf.svg")),
    ("__ICON_HELP__", include_str!("../../assets/icon/help.svg")),
    ("__ICON_INFO__", include_str!("../../assets/icon/book_info.svg")),
];

/// 清掉未匹配到快捷键声明的残留 `__KEY_xxx__` 占位符（命令的 keymap 被
/// 从清单移除时提示自然消失，而不是把占位符原样露给页面）。
fn strip_key_placeholders(page: &str) -> String {
    let mut out = String::with_capacity(page.len());
    let mut rest = page;
    while let Some(i) = rest.find("__KEY_") {
        out.push_str(&rest[..i]);
        rest = &rest[i + "__KEY_".len()..];
        match rest.find("__") {
            Some(j) => rest = &rest[j + 2..],
            None => {
                out.push_str("__KEY_");
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// 按当前会话状态生成页面。
pub fn render(session: &Session) -> View {
    let start = session.state_json().to_string().replace('<', "\\u003c");
    let mut page = PAGE.replacen(r#""__START__""#, &start, 1);
    for (placeholder, svg) in ICONS {
        page = page.replace(placeholder, svg);
    }
    // 快捷键提示：注入清单声明的实际键位，跟随 plugin.toml 的 keymaps 调整。
    for (cmd, key) in keymap_hints(MANIFEST) {
        page = page.replace(&format!("__KEY_{cmd}__"), &format!(" ({key})"));
    }
    page = strip_key_placeholders(&page);
    View::new(Body::Html(page)).status(&status_text(session))
}

fn status_text(session: &Session) -> String {
    let s = &session.state;
    match &s.book {
        None => "未打开书籍 — 搜索或加载本地文件开始阅读".to_owned(),
        Some(b) => format!(
            "{} · {} · {}/{} 行 {}",
            b.book_name,
            s.chapter_title,
            s.chapter_idx + 1,
            s.toc.len().max(1),
            s.line
        ),
    }
}

/// 把视图/弹窗事件派发进会话。`WReader` 委托到这里。
/// `view` 是事件来源 id：`reader` 工具窗口或六个弹窗之一，其余拒绝。
pub fn handle(session: &mut Session, view: &str, event: ViewEvent, ctx: &Invocation) -> Result<(), Error> {
    if !READER_VIEWS.contains(&view)
        && view != DIALOG_SEARCH
        && view != DIALOG_TOC
        && view != DIALOG_SHELF
        && view != DIALOG_LOCAL
        && view != DIALOG_SITE_RULES
        && view != DIALOG_TTS_PRESETS
    {
        return Err(Error::NotFound(view.into()));
    }
    match event {
        ViewEvent::Message(text) => session.handle_message(&text, ctx, view),
        ViewEvent::Button(id) => {
            // 工具栏按钮对应页面同样暴露的那些命令。
            session.run_command(&id, ctx, None).map(|_| ())
        }
        _ => Ok(()),
    }
}

/// 供 `crate::WReader` 使用的 `Views` 实现粘合层。三个预设阅读视图
/// （[`READER_VIEWS`]，侧边栏图标切换）渲染同一页面。
pub fn render_view(session: &Session, view: &str, _viewport: Option<Viewport>) -> Result<View, Error> {
    if !READER_VIEWS.contains(&view) {
        return Err(Error::NotFound(view.into()));
    }
    Ok(render(session))
}

// MockHost 仅非 wasm 目标可用，测试只为宿主编译（同 lib.rs 说明）。
#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    // 仅在测试中引用：主代码只经 READER_VIEWS 使用这些常量。
    use crate::app::{VIEW, VIEW_BLEAK, VIEW_HOLLOW};
    use openidea_plugin::mock::MockHost;

    #[test]
    fn render_embeds_state_and_icons() {
        let host = MockHost::install().with_capabilities(&["storage"]);
        let mut s = Session::default();
        s.load();
        let view = render_view(&s, VIEW, None).unwrap();
        let Body::Html(page) = view.body else { panic!("html body") };
        assert!(page.contains(r#""op":"state""#), "start state injected");
        assert!(!page.contains(r#""__START__""#), "placeholder consumed");
        // 每个工具栏图标占位符都要替换成真正的 SVG 标记。
        for (placeholder, _) in ICONS {
            assert!(!page.contains(placeholder), "{placeholder} not injected");
        }
        assert!(page.contains("<svg"), "svg icons inlined");
        // 快捷键提示从清单注入：无残留占位符，搜索按钮显示清单声明的键位。
        assert!(!page.contains("__KEY_"), "key placeholders consumed");
        if let Some((_, key)) = keymap_hints(MANIFEST).into_iter().find(|(c, _)| c == "search") {
            assert!(page.contains(&format!("搜索 ({key})")), "search tooltip shows {key}");
        }
        // 图标切换的另外两个预设视图渲染同一页面。
        for v in [VIEW_BLEAK, VIEW_HOLLOW] {
            let alt = render_view(&s, v, None).unwrap();
            assert!(matches!(alt.body, Body::Html(_)), "{v} renders the reader page");
        }
        assert!(render_view(&s, "other", None).is_err());
        let _ = host;
    }

    #[test]
    fn keymap_hints_reads_only_keymap_blocks() {
        let hints = keymap_hints(
            r#"[[contributes.keymaps]]
command = "search"
key = "Ctrl+Alt+7"

[[contributes.keymaps]]
command = "chapter-list"
key = "Alt+9"

[[contributes.menus]]
menu = "tools"
command = "search"
"#,
        );
        // menus 块里的 command 行不得混入；块内 key 缺失时不成对。
        assert_eq!(
            hints,
            vec![
                ("search".to_owned(), "Ctrl+Alt+7".to_owned()),
                ("chapter-list".to_owned(), "Alt+9".to_owned()),
            ]
        );
    }

    #[test]
    fn strip_key_placeholders_removes_unmatched() {
        assert_eq!(strip_key_placeholders("a__KEY_gone__b"), "ab");
        assert_eq!(strip_key_placeholders("a (Ctrl+Alt+7)b"), "a (Ctrl+Alt+7)b");
        assert_eq!(strip_key_placeholders("trailing __KEY_"), "trailing __KEY_");
    }

    #[test]
    fn button_events_route_to_commands() {
        let host = MockHost::install().with_capabilities(&["storage", "net:*", "net.http:*"]);
        let mut s = Session::default();
        s.load();
        let ctx = host.invocation();
        // font-size-add 是一个没有前置条件的命令。
        handle(&mut s, VIEW, ViewEvent::Button("font-size-add".into()), &ctx).unwrap();
        assert!(s.font_size() > 0);
        // 未知按钮以 NotFound 冒出。
        assert!(matches!(
            handle(&mut s, VIEW, ViewEvent::Button("nope".into()), &ctx),
            Err(Error::NotFound(_))
        ));
    }

    #[test]
    fn message_events_reach_the_session() {
        let host = MockHost::install().with_capabilities(&["storage"]);
        let mut s = Session::default();
        s.load();
        let ctx = host.invocation();
        // 阅读页的 dialog op 打开书架弹窗。
        handle(
            &mut s,
            VIEW,
            ViewEvent::Message(r#"{"op":"dialog","name":"shelf"}"#.into()),
            &ctx,
        )
        .unwrap();
        assert!(host.revealed_views().iter().any(|v| v == DIALOG_SHELF));
        // 垃圾数据被判为 invalid，而不是崩溃。
        assert!(handle(&mut s, VIEW, ViewEvent::Message("not json".into()), &ctx).is_err());
        // 未知视图 id 拒绝。
        assert!(matches!(
            handle(&mut s, "nope", ViewEvent::Message("{}".into()), &ctx),
            Err(Error::NotFound(_))
        ));
    }
}
