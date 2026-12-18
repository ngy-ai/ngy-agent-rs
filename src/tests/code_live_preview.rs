//! 资源管理器「⋯」菜单与 Live Preview（ADR-219）：菜单项、协议放行、打开方式
//! 接入与文件监视重载的接线。

use crate::i18n::{self, Lang};
use crate::pages::code::live_preview::{is_live_preview_url, live_preview_protocol_response};
use crate::pages::code::model::CodePreviewKind;
use crate::pages::code::open_with::{CodeOpenMode, code_open_mode_available};
use crate::pages::code::preview_protocol::{live_preview_navigate_href, preview_navigate_href};

#[test]
fn explorer_header_uses_an_ellipsis_menu_for_refresh_and_live_preview() {
    let explorer = include_str!("../pages/code/explorer.rs");
    assert!(
        explorer.contains("Button::new(\"code-explorer-more\")"),
        "资源管理器页头右端改为「⋯」按钮"
    );
    assert!(
        explorer.contains("IconName::Ellipsis")
            && explorer.contains(".dropdown_menu_with_anchor(Anchor::TopRight"),
        "「⋯」按钮要锚出下拉菜单"
    );
    assert!(
        explorer.contains("tr(lang, \"codeRefresh\")")
            && explorer.contains("IconName::RefreshCw")
            && explorer.contains("this.refresh_code_tree(cx)"),
        "菜单第一项保留原来的刷新动作"
    );
    assert!(
        explorer.contains("tr(lang, \"codeLivePreview\")")
            && explorer.contains("IconName::Globe")
            && explorer.contains("this.start_code_live_preview(window, cx)"),
        "菜单第二项是 Live Preview，并调用实时预览入口"
    );
    assert!(
        !explorer.contains("Button::new(\"code-explorer-refresh\")"),
        "原来的刷新图标按钮不能继续留在页头"
    );
}

#[test]
fn live_preview_labels_exist_in_every_language() {
    let langs = [
        Lang::En,
        Lang::ZhCn,
        Lang::ZhTw,
        Lang::Fr,
        Lang::De,
        Lang::Ru,
    ];
    let keys = [
        "codeExplorerMore",
        "codeLivePreview",
        "codeLivePreviewNoHtml",
        "codeLivePreviewFailed",
        "codeLivePreviewWorkspaceOnly",
    ];
    for lang in langs {
        for key in keys {
            assert!(i18n::has_key(lang, key), "{lang:?} 缺实时预览键 {key}");
        }
    }
}

#[test]
fn live_preview_is_an_html_open_mode_that_maps_to_the_html_preview() {
    assert!(code_open_mode_available(
        "docs/page.html",
        CodeOpenMode::LivePreview
    ));
    assert!(code_open_mode_available(
        "docs/page.HTM",
        CodeOpenMode::LivePreview
    ));
    assert!(!code_open_mode_available(
        "src/main.rs",
        CodeOpenMode::LivePreview
    ));
    assert_eq!(CodeOpenMode::LivePreview.label_key(), "codeLivePreview");
    assert_eq!(
        CodeOpenMode::LivePreview.preview_kind(),
        Some(CodePreviewKind::Html)
    );
    assert_eq!(CodeOpenMode::LivePreview.saved(), "live-preview");
    assert_eq!(
        CodeOpenMode::from_saved("live-preview"),
        Some(CodeOpenMode::LivePreview)
    );
}

#[test]
fn live_preview_uses_the_custom_protocol_and_own_origin_only() {
    assert_eq!(code_rs::LIVE_PREVIEW_PROTOCOL, "ngylive");
    assert!(is_live_preview_url("http://ngylive.localhost"));
    assert!(is_live_preview_url("http://ngylive.localhost/"));
    assert!(is_live_preview_url(
        "http://ngylive.localhost/docs/page.html"
    ));
    assert!(
        !is_live_preview_url("http://ngylive.localhost.evil/page.html"),
        "只放行自定义协议自己的源，不能放行前缀相似的域名"
    );
    assert!(!is_live_preview_url("http://127.0.0.1/page.html"));
}

#[test]
fn live_preview_wires_watcher_reload_and_preview_body() {
    let doc = include_str!("../pages/code/doc_preview.rs");
    let protocol = include_str!("../pages/code/preview_protocol.rs");
    let live = include_str!("../pages/code/live_preview.rs");
    let open_with = include_str!("../pages/code/open_with.rs");
    let editor = include_str!("../pages/code/editor.rs");
    let tab_menu = include_str!("../pages/code/tab_menu.rs");

    assert!(
        doc.contains("LIVE_PREVIEW_PROTOCOL")
            && doc.contains("live_preview_protocol_response")
            && doc.contains("code_live_preview_body"),
        "WebView2 要注册 ngylive 协议并分派实时预览正文"
    );
    assert!(
        protocol.contains("http://ngylive.localhost")
            && protocol.contains("code-live-preview-navigate"),
        "实时预览页面也要由链接桥拦截相对链接并单独上报"
    );
    assert!(
        doc.contains("live_preview_navigate_href")
            && doc.contains("navigate_code_live_preview")
            && live.contains("pub(crate) fn navigate_code_live_preview(")
            && live.contains("self.enter_code_live_preview(&target, &root, window, cx)"),
        "实时预览里的 HTML 链接要交回编辑器继续以实时预览打开"
    );
    assert!(
        doc.contains("code_live_preview_body(theme, tab, &text)")
            && live.contains("set_buffer")
            && live.contains("sync_code_live_preview_editor_buffer")
            && live.contains("preview.live_revision() != current")
            && editor.contains("sync_code_live_preview_editor_buffer")
            && tab_menu.contains("sync_code_live_preview_editor_buffer"),
        "实时预览要叠加编辑器未保存文本，并在编辑器或磁盘版本变化时重载"
    );
    assert!(
        live.contains("LivePreviewWatch::start")
            && live.contains("preview.reload(current)")
            && live.contains("LIVE_PREVIEW_RELOAD_INTERVAL")
            && live.contains("stop_code_live_preview_if_unused"),
        "实时预览要启动文件监视器、定时重载并在不用时停掉"
    );
    assert!(
        live.contains("pub(crate) fn start_code_live_preview_file(")
            && live.contains("self.enter_code_live_preview(&entry, &root, window, cx)")
            && live.contains("self.enter_code_live_preview(path, &root, window, cx)")
            && live.contains("code_preview_kind_for_path(path) != Some(CodePreviewKind::Html)"),
        "HTML 右键菜单直接预览被点的文件，并与「⋯」菜单共用打开 / 切模式过程"
    );
    assert!(
        open_with.contains("CodeOpenMode::LivePreview")
            && open_with.contains("ensure_code_live_preview_watch"),
        "打开方式切到实时预览也要启动监视器"
    );
}

#[test]
fn live_preview_reload_url_bumps_live_query_and_keeps_subpage() {
    use crate::pages::code::doc_preview::live_preview_reload_url;

    assert_eq!(
        live_preview_reload_url("http://ngylive.localhost/index.html", 1),
        "http://ngylive.localhost/index.html?live=1"
    );
    assert_eq!(
        live_preview_reload_url("http://ngylive.localhost/second.html?x=1&live=2", 3),
        "http://ngylive.localhost/second.html?x=1&live=3",
        "重载保留子页面与已有查询参数，只替换 live 参数"
    );
    assert_eq!(
        live_preview_reload_url("http://ngylive.localhost/index.html?live=9", 10),
        "http://ngylive.localhost/index.html?live=10"
    );
}

#[test]
fn protocol_response_maps_status_headers_and_location() {
    let base = std::env::temp_dir().join(format!(
        "ngy-live-preview-protocol-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let root = base.join("ws");
    std::fs::create_dir_all(root.join("docs")).unwrap();
    std::fs::write(root.join("index.html"), "<h1>live</h1>").unwrap();
    std::fs::write(root.join("docs/index.html"), "<h1>docs</h1>").unwrap();

    let state = code_rs::LivePreviewState::new();
    assert_eq!(
        live_preview_protocol_response(&state, "/index.html").status(),
        404,
        "没有工作区根时协议只能 404"
    );
    state.set_root(Some(root));

    let home = live_preview_protocol_response(&state, "/index.html");
    assert_eq!(home.status(), 200);
    assert_eq!(home.headers()["content-type"], "text/html; charset=utf-8");
    assert_eq!(home.headers()["cache-control"], "no-store");
    assert_eq!(home.body().as_ref(), b"<h1>live</h1>");

    state.set_buffer("index.html", "<h1>editor buffer</h1>");
    let buffered = live_preview_protocol_response(&state, "/index.html");
    assert_eq!(buffered.status(), 200);
    assert_eq!(buffered.headers()["content-type"], "text/html; charset=utf-8");
    assert_eq!(buffered.headers()["cache-control"], "no-store");
    assert_eq!(buffered.body().as_ref(), b"<h1>editor buffer</h1>");
    state.set_buffer("docs/index.html", "<h1>docs buffer</h1>");
    assert_eq!(
        live_preview_protocol_response(&state, "/docs/")
            .body()
            .as_ref(),
        b"<h1>docs buffer</h1>"
    );
    state.remove_buffer("index.html");
    assert_eq!(
        live_preview_protocol_response(&state, "/index.html")
            .body()
            .as_ref(),
        b"<h1>live</h1>"
    );

    let redirect = live_preview_protocol_response(&state, "/docs");
    assert_eq!(redirect.status(), 302);
    assert_eq!(redirect.headers()["location"], "/docs/");
    assert_eq!(
        live_preview_protocol_response(&state, "/../secret.txt").status(),
        403
    );
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn live_preview_link_messages_are_separate_from_html_preview() {
    assert_eq!(
        live_preview_navigate_href(
            r#"{"type":"code-live-preview-navigate","href":"next.html"}"#
        )
        .as_deref(),
        Some("next.html")
    );
    assert_eq!(
        live_preview_navigate_href(
            r#"{"type":"code-live-preview-navigate","href":"  "}"#
        ),
        None
    );
    assert_eq!(
        live_preview_navigate_href(r#"{"type":"code-preview-navigate","href":"next.html"}"#),
        None,
        "受限 HTML 预览的消息不能当成实时预览链接"
    );
    assert_eq!(
        preview_navigate_href(r#"{"type":"code-live-preview-navigate","href":"next.html"}"#),
        None,
        "实时预览的消息不能当成受限 HTML 预览链接"
    );
}
