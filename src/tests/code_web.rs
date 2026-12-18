//! 文件编辑区的网页页签（ADR-238）：地址规范化、标题兜底、无路径页签在
//! 换工作区时的保留，以及预览 / Markdown 链接进入网页页签的接线。

use crate::pages::code::web::{
    CodeWebTab, code_web_navigation_allowed, code_web_tab_key, code_web_tab_title,
    code_web_url_from_href, normalize_code_web_url,
};
use crate::*;

fn web_tab(url: &str, title: Option<&str>) -> CodeTab {
    CodeTab {
        key: code_web_tab_key(1),
        path: String::new(),
        saved: String::new(),
        content: CodeTabContent::Web(CodeWebTab {
            url: url.to_string(),
            title: title.map(str::to_string),
            view: None,
            loading: false,
            error: None,
        }),
        size: 0,
        pinned: false,
        open_mode: CodeOpenMode::Text,
        editor_subscription: None,
        read_only: false,
        checkpoint_view: false,
    }
}

#[test]
fn web_urls_accept_http_and_protocol_relative_links_only() {
    assert_eq!(
        normalize_code_web_url("https://gpui-kit.com/zh-CN/component/alert-dialog/").as_deref(),
        Some("https://gpui-kit.com/zh-CN/component/alert-dialog/")
    );
    assert_eq!(
        normalize_code_web_url("HTTP://Example.COM/guide").as_deref(),
        Some("http://example.com/guide")
    );
    assert_eq!(
        normalize_code_web_url("//gpui-kit.com/zh-CN/").as_deref(),
        Some("https://gpui-kit.com/zh-CN/")
    );
    assert_eq!(normalize_code_web_url("mailto:bot@example.com"), None);
    assert_eq!(normalize_code_web_url("javascript:alert(1)"), None);
    assert_eq!(normalize_code_web_url("file:///C:/notes.txt"), None);
    assert_eq!(
        normalize_code_web_url("https://gpui-kit.com/has space"),
        None
    );
    assert_eq!(normalize_code_web_url("  "), None);

    assert!(code_web_url_from_href("https://gpui-kit.com/").is_some());
    assert!(code_web_url_from_href("//gpui-kit.com/").is_some());
    assert_eq!(code_web_url_from_href("docs/other.html"), None);
    assert_eq!(code_web_url_from_href("mailto:bot@example.com"), None);
}

#[test]
fn web_tab_titles_fall_back_from_page_title_to_host_to_localized_label() {
    let titled = CodeWebTab {
        url: "https://gpui-kit.com/zh-CN/component/alert-dialog/".to_string(),
        title: Some("  Alert Dialog - GPUI Kit  ".to_string()),
        view: None,
        loading: false,
        error: None,
    };
    assert_eq!(
        code_web_tab_title(&titled, Lang::ZhCn),
        "Alert Dialog - GPUI Kit"
    );

    let untitled = CodeWebTab {
        title: None,
        ..titled
    };
    assert_eq!(code_web_tab_title(&untitled, Lang::ZhCn), "gpui-kit.com");

    let invalid = CodeWebTab {
        url: "not a url".to_string(),
        title: None,
        view: None,
        loading: false,
        error: None,
    };
    for lang in i18n::LOCALES {
        let label = tr(lang, "guiWebPage");
        assert!(
            !label.trim().is_empty() && label != "guiWebPage",
            "{} 缺网页页签兜底标题",
            lang.code()
        );
        assert_eq!(code_web_tab_title(&invalid, lang), label);
    }
}

#[test]
fn web_tabs_are_pathless_and_survive_workspace_retarget() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let tab = web_tab(
        "https://gpui-kit.com/zh-CN/component/alert-dialog/",
        Some("Alert Dialog"),
    );
    assert!(code_tab_is_web(&tab));
    assert!(!code_tab_is_untitled(&tab), "网页页签不是未命名文件页签");
    assert!(tab.path.is_empty(), "网页页签没有磁盘路径");
    assert_eq!(code_tab_file_name(&tab, Lang::ZhCn), "Alert Dialog");

    let mut code = CodeMode::default();
    code.tabs.push(tab);
    code.active_tab = Some(code_web_tab_key(1));
    code.retarget_tab_paths(root);
    assert_eq!(code.tabs[0].key, code_web_tab_key(1));
    assert_eq!(code.tabs[0].path, "");
    assert!(code_tab_is_web(&code.tabs[0]));
    assert_eq!(code.active_tab.as_deref(), Some("web:1"));
}

#[test]
fn web_navigation_allows_http_and_inline_documents_but_not_mailto_or_file() {
    assert!(code_web_navigation_allowed(
        "https://gpui-kit.com/zh-CN/component/alert-dialog/"
    ));
    assert!(code_web_navigation_allowed("http://example.com/"));
    assert!(code_web_navigation_allowed("about:blank"));
    assert!(code_web_navigation_allowed("data:text/html,hi"));
    assert!(code_web_navigation_allowed("blob:https://example.com/1"));
    assert!(!code_web_navigation_allowed("mailto:bot@example.com"));
    assert!(!code_web_navigation_allowed("file:///C:/notes.txt"));
    assert!(!code_web_navigation_allowed("javascript:alert(1)"));
    assert!(!code_web_navigation_allowed(""));
}

#[test]
fn web_links_use_editor_tabs_and_webview_navigation_hooks() {
    let doc = include_str!("../pages/code/doc_preview.rs");
    let open_with = include_str!("../pages/code/open_with.rs");
    let protocol = include_str!("../pages/code/preview_protocol.rs");
    let web = include_str!("../pages/code/web.rs");
    let editor = include_str!("../pages/code/editor.rs");

    assert!(
        doc.contains("code_web_url_from_href(href)")
            && doc.contains("open_code_web_tab(&url, window, cx)")
            && doc.contains("code_markdown_preview(cx.weak_entity(), &text)")
            && open_with.contains("code_markdown_preview(cx.weak_entity(), &text)"),
        "HTML / 实时预览 / Markdown 预览的链接都要交给编辑区的网页页签"
    );
    assert!(
        protocol.contains("code-live-preview-navigate")
            && !protocol.contains("href.slice(0, 2) === \"//\""),
        "实时预览的链接桥也不能把外部网址放给导航处理器"
    );
    assert!(
        web.contains("with_new_window_req_handler")
            && web.contains("NewWindowResponse::Deny")
            && web.contains("with_document_title_changed_handler")
            && web.contains("with_on_page_load_handler")
            && web.contains("CodeHtmlPreview::new_web"),
        "网页页签要挂窗口请求、标题与地址回调，并复用 WebView2 子窗口底座"
    );
    assert!(
        editor.contains("CodeTabContent::Web(web) => self.code_web_tab_body(theme, tab, web)"),
        "编辑区正文要渲染选中的网页页签"
    );
}

#[test]
fn web_tabs_show_globe_chrome_and_disable_file_only_menu_actions() {
    let tabs = include_str!("../pages/code/editor_tabs.rs");
    let crumbs = include_str!("../pages/code/breadcrumbs.rs");
    let chrome = include_str!("../pages/code/chrome.rs");
    let menu = include_str!("../pages/code/tab_menu.rs");

    assert!(
        tabs.contains("let is_web = code_tab_is_web(tab)") && tabs.contains("IconName::Globe"),
        "网页页签在标签栏使用地球图标"
    );
    assert!(
        crumbs.contains("CodeBreadcrumbKind::Web")
            && crumbs.contains("CodeTabContent::Web(web)")
            && crumbs.contains("IconName::Globe"),
        "网页页签的面包屑显示网址与网页模式"
    );
    assert!(
        chrome.contains("CodeTabContent::Web(web) => web.url.clone()"),
        "状态栏显示网页页签当前地址"
    );
    assert!(
        menu.contains("let untitled = state.untitled || state.web;")
            && menu.contains("let sub_untitled = state.untitled || state.web;"),
        "网页页签没有磁盘路径，复制 / 重开 / 定位等菜单项要置灰"
    );
}
