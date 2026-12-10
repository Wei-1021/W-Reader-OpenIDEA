//! OpenIDEA 版 W-Reader：沉浸式小说阅读器。
//!
//! 由 JetBrains IDEA 插件 `W-Reader`（Java，`com.wei.wreader`）移植到
//! 沙箱化 OpenIDEA 插件平台（Rust → wasm32-wasip2）。
//!
//! 按职责分层，各模块对应原版的包：
//! - [`model`] —— SiteBean / BookInfo / Settings（serde，沿用原版 JSON 形态）
//! - [`engine`] —— 规则引擎：搜索 / 目录 / 内容规则求值（SearchService、
//!   ContentParser、ContentFormatter）
//! - [`engine::template`] —— `${...}` 模板引擎（StringTemplateEngine）
//! - [`engine::httpcfg`] —— 请求配置字符串（HttpRequestConfigParser）
//! - [`engine::urlutil`] —— 相对 URL 解析（UrlUtil）
//! - [`engine::script`] —— `@js:`/`<js>` 脚本执行（Rhino 兼容垫片）
//! - [`engine::legado`] —— Legado→SiteBean 转换（保存书源分组时自动识别）
//! - [`loader`] —— host::fetch + UA、字符集解码、重试（HttpUtil）
//! - [`loader::localfile`] —— TXT/EPUB 加载（ChapterNavigator.loadLocalFile）
//! - [`app`] —— 阅读状态机 + 持久化（ReaderOrchestrator /
//!   CacheService / BookshelfService）
//! - [`app::view`] + `page.html` —— 阅读器工具窗口视图（WReaderToolWindow）

pub mod app;
pub mod engine;
pub mod loader;
pub mod model;

use openidea_plugin::views::{View, ViewEvent, Viewport, Views};
use openidea_plugin::{Error, Event, EventKind, Invocation, Plugin, register_plugin};
use openidea_plugin::host;
use app::Session;

/// 插件状态：阅读会话（书源、书籍、行、书架），以及所有必须在
/// `host::storage` 空闲回收后仍要保留的数据。
#[derive(Default)]
pub struct WReader {
    session: Session,
}

impl Plugin for WReader {
    fn activate(&mut self, _ctx: &openidea_plugin::Context) -> Result<(), Error> {
        self.session.load();
        self.session.update_status_bar();
        apply_icon_context();
        // 订阅设置变更：用户在设置页改图标后即时切换侧边栏按钮。
        // 需要 `events` 能力；被拒绝时静默降级——图标仍在激活时按当前
        // 设置生效，只是改动要重启 IDE 才反映。
        // 注：settings-changed 只在「应用设置」提交时触发、下拉选中即改
        // 不触发——「选中预设自动开弹窗」因此按用户要求移除，勿再尝试。
        let _ = host::subscribe(EventKind::SettingsChanged);
        Ok(())
    }

    fn run_command(&mut self, id: &str, ctx: &Invocation, arg: Option<&str>) -> Result<Option<String>, Error> {
        self.session.run_command(id, ctx, arg)
    }

    fn handle_events(&mut self, events: &[Event], _ctx: &Invocation) {
        // settings-changed 的负载恒为空数组（runtimeUi.tsx 把原始负载丢弃
        // 后重发 value:[]，含插件加载时的订阅通知），不解析；直接重读图标
        // 设置重写上下文键（同值时宿主侧是幂等的 no-op）。
        if events
            .iter()
            .any(|e| matches!(e, Event::Other { kind, .. } if kind == "settings-changed"))
        {
            apply_icon_context();
        }
    }
}

/// 把设置页的图标选择写入上下文键 `plugin.<插件id>.icon`：`plugin.toml`
/// 的三个阅读视图各带 `when` 子句测试该键，客户端据此显隐对应的工具
/// 窗口（侧边栏按钮）。设置缺失或不在 [`app::ICON_CHOICES`] 内时回落
/// [`app::ICON_DEFAULT`]——否则三个 `when` 都不成立，侧边栏一个按钮都不显示。
fn apply_icon_context() {
    let choice = host::setting_string(app::SETTING_ICON)
        .filter(|c| app::ICON_CHOICES.contains(&c.as_str()))
        .unwrap_or_else(|| app::ICON_DEFAULT.to_owned());
    let _ = host::set_context(app::CONTEXT_ICON, choice);
}

impl Views for WReader {
    fn render(&mut self, view: &str, _viewport: Option<Viewport>, _ctx: &Invocation) -> Result<View, Error> {
        self.session.load();
        app::view::render_view(&self.session, view, None)
    }

    fn handle(&mut self, view: &str, event: ViewEvent, ctx: &Invocation) -> Result<(), Error> {
        self.session.load();
        app::view::handle(&mut self.session, view, event, ctx)
    }
}

register_plugin!(WReader, views);

// MockHost 只在非 wasm 目标存在（SDK `#[cfg(not(target_arch = "wasm32"))]`），
// 测试仅面向宿主编译——wasm 目标的 --all-targets 检查因此跳过测试模块。
#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use openidea_plugin::mock::MockHost;
    use openidea_plugin::ContextValue;

    #[test]
    fn plugin_renders_and_runs_commands() {
        let host = MockHost::install().with_capabilities(&["storage", "events", "net:*", "net.http:*"]);
        let mut p = WReader::default();
        p.activate(&openidea_plugin::Context {
            plugin_id: "w-reader".into(),
            plugin_version: "0.1.0".into(),
            api_version: "1.19".into(),
            capabilities: vec!["storage".into()],
        })
        .unwrap();

        // 视图渲染内嵌的初始状态。
        let view = p.render(app::VIEW, None, &host.invocation()).unwrap();
        let openidea_plugin::views::Body::Html(page) = view.body else { panic!("html body") };
        assert!(page.contains(r#""op":"state""#));

        // 一次命令往返会更新状态栏。
        p.run_command("font-size-add", &host.invocation(), None).unwrap();
        assert!(host.status_items().contains_key("w-reader.line"));
    }

    /// 侧边栏图标切换：激活与设置变更事件都按设置页的值重写上下文键，
    /// 非法值回落默认（三个视图的 `when` 子句据此显隐）。
    #[test]
    fn icon_context_follows_setting() {
        let host = MockHost::install().with_capabilities(&["storage", "events"]);
        host.set_setting(app::SETTING_ICON, r#""浅色""#);
        let mut p = WReader::default();
        p.activate(&host.context("wei1021.w-reader")).unwrap();

        let icon = || match host.context_keys().get(app::CONTEXT_ICON) {
            Some(ContextValue::Text(v)) => v.clone(),
            other => panic!("icon context missing or not text: {other:?}"),
        };
        // 激活即按当前设置写入上下文键。
        assert_eq!(icon(), "浅色");
        // 订阅了设置变更事件。
        assert!(host.subscriptions().contains(&EventKind::SettingsChanged));

        let settings_changed =
            || Event::Other { kind: "settings-changed".into(), data: "[]".into() };
        // 设置变更事件 → 重写上下文键。
        host.set_setting(app::SETTING_ICON, r#""默认""#);
        p.handle_events(&[settings_changed()], &host.invocation());
        assert_eq!(icon(), "默认");
        // 非法值 → 回落默认图标。
        host.set_setting(app::SETTING_ICON, r#""不存在的图标""#);
        p.handle_events(&[settings_changed()], &host.invocation());
        assert_eq!(icon(), app::ICON_DEFAULT);
        // 设置被清除 → 同样回落默认。
        host.set_setting(app::SETTING_ICON, "null");
        p.handle_events(&[settings_changed()], &host.invocation());
        assert_eq!(icon(), app::ICON_DEFAULT);
    }

}
