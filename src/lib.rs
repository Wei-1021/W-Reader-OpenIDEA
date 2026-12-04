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
use openidea_plugin::{Error, Invocation, Plugin, register_plugin};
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
        Ok(())
    }

    fn run_command(&mut self, id: &str, ctx: &Invocation, arg: Option<&str>) -> Result<Option<String>, Error> {
        self.session.run_command(id, ctx, arg)
    }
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

    #[test]
    fn plugin_renders_and_runs_commands() {
        let host = MockHost::install().with_capabilities(&["storage", "net:*", "net.http:*"]);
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
}
