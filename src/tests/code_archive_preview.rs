//! 归档条目探测 / 十六进制预览与文档预览的路径、协议、桥接（从 `code.rs` 拆出）。

use crate::pages::code::archive::{clamp_code_archive_preview_height, code_archive_hex_dump};
use crate::pages::code::doc_preview::{
    preview_document_url, preview_navigate_href, preview_navigation_allowed,
    preview_protocol_response,
};
use crate::pages::code::live_preview::is_live_preview_url;
use crate::pages::code::model::{
    CodePreviewKind, code_is_archive_path, code_preview_kind_for_path, is_external_code_href,
    resolve_code_preview_path,
};

#[test]
fn archive_suffixes_and_hex_dump_are_local_decisions() {
    assert!(code_is_archive_path("resources.pak"));
    assert!(code_is_archive_path(r"E:\elo\resources\APP.ASAR"));
    assert!(!code_is_archive_path("notes.pak.txt"));
    assert!(!code_is_archive_path("archive.pak/readme"));
    assert!(!code_is_archive_path("resources.pakx"));

    let dump = code_archive_hex_dump(b"AB\x00");
    assert!(dump.starts_with("00000000  41 42 00 "), "{dump:?}");
    assert!(dump.trim_end().ends_with("|AB.|"), "{dump:?}");
}

#[test]
fn archive_tabs_are_probed_before_text_and_rendered_as_a_list() {
    let editor = include_str!("../pages/code/editor.rs");
    let probe = editor
        .find("archive_rs::open")
        .expect("编辑区必须在读文本之前探测 pak / asar 字节");
    let text = editor
        .find("match code_read(&root, path)")
        .expect("文本打开路径仍在");
    assert!(probe < text, "归档探测必须先于文本读取");

    let archive = include_str!("../pages/code/archive.rs");
    let preview = include_str!("../pages/code/archive/preview.rs");
    let rows = include_str!("../pages/code/archive_rows.rs");
    assert!(archive.contains("uniform_list("), "条目列表必须只画可见行");
    assert!(
        archive.contains("archive_rs::read_entry"),
        "预览按偏移读取条目"
    );
    assert!(
        preview.contains("codeArchivePreviewBinary"),
        "二进制条目有十六进制提示"
    );
    assert!(
        rows.contains("code_archive_hex_dump"),
        "二进制预览有本地十六进制渲染"
    );
}

#[test]
fn archive_preview_split_height_clamps_between_both_panels() {
    // 指针在 y=300、下方可用区到 500：预览 200，仍在 96..404 之内。
    assert_eq!(clamp_code_archive_preview_height(500. - 300., 500.), 200.);
    // 拖到顶 / 拖到底都会被下限与「列表至少 96」挡住。
    assert_eq!(clamp_code_archive_preview_height(10., 500.), 96.);
    assert_eq!(clamp_code_archive_preview_height(9999., 500.), 404.);
    // 可用高度不足两个下限时，先保预览下限，范围仍有效。
    assert_eq!(clamp_code_archive_preview_height(220., 150.), 96.);
    assert_eq!(clamp_code_archive_preview_height(10., 150.), 96.);
}

#[test]
fn archive_split_wires_a_vertical_drag_handle_into_tab_state() {
    let archive = include_str!("../pages/code/archive.rs");
    let preview = include_str!("../pages/code/archive/preview.rs");
    for needle in [
        "preview_height: ARCHIVE_PREVIEW_HEIGHT",
        "on_drag_move::<CodeArchiveDrag>",
        "event.bounds.bottom() - event.event.position.y",
    ] {
        assert!(archive.contains(needle), "归档上下分栏缺少 {needle}");
    }
    for needle in [
        "resize_handle::<CodeArchiveDrag, CodeArchiveDrag>",
        "Axis::Vertical",
        "view.preview_height.max(ARCHIVE_PREVIEW_MIN_HEIGHT)",
    ] {
        assert!(preview.contains(needle), "归档上下分栏缺少 {needle}");
    }
    assert!(
        !archive.contains(".h(px(ARCHIVE_PREVIEW_HEIGHT))"),
        "预览高度必须来自页签状态，不能再写死常量"
    );
}

#[test]
fn code_doc_preview_kind_matches_the_web_console_filters() {
    assert_eq!(
        code_preview_kind_for_path("docs/guide.md"),
        Some(CodePreviewKind::Markdown)
    );
    assert_eq!(
        code_preview_kind_for_path("docs/guide.MARKDOWN"),
        Some(CodePreviewKind::Markdown)
    );
    assert_eq!(
        code_preview_kind_for_path("docs/page.html"),
        Some(CodePreviewKind::Html)
    );
    assert_eq!(
        code_preview_kind_for_path("docs/page.HTM"),
        Some(CodePreviewKind::Html)
    );
    // `.mdx` 是 JSX、`.vue` 不是独立 HTML 文档，都不进预览（ADR-147）。
    assert_eq!(code_preview_kind_for_path("src/page.mdx"), None);
    assert_eq!(code_preview_kind_for_path("src/App.vue"), None);
    assert_eq!(code_preview_kind_for_path("README"), None);
    assert_eq!(code_preview_kind_for_path("md"), None);
}

#[test]
fn is_external_code_href_matches_the_web_console() {
    assert!(is_external_code_href("https://example.com/a"));
    assert!(is_external_code_href("HTTP://EXAMPLE.COM"));
    assert!(is_external_code_href("mailto:bot@example.com"));
    assert!(is_external_code_href("javascript:void(0)"));
    assert!(is_external_code_href("//cdn.example.com/x.js"));
    assert!(!is_external_code_href("docs/other.html"));
    assert!(!is_external_code_href("../other.html"));
    assert!(!is_external_code_href("#section"));
    assert!(!is_external_code_href(""));
}

#[test]
fn resolve_code_preview_path_follows_the_previewed_directory() {
    assert_eq!(
        resolve_code_preview_path("docs/guide.html", "next.html").as_deref(),
        Some("docs/next.html")
    );
    assert_eq!(
        resolve_code_preview_path("docs/guide.html", "../assets/x.html").as_deref(),
        Some("assets/x.html")
    );
    assert_eq!(
        resolve_code_preview_path("docs/guide.html", "/root.html").as_deref(),
        Some("root.html")
    );
    assert_eq!(
        resolve_code_preview_path("docs/guide.html", "dir/./a.html").as_deref(),
        Some("docs/dir/a.html")
    );
    assert_eq!(
        resolve_code_preview_path("docs/guide.html", "a.html#section").as_deref(),
        Some("docs/a.html")
    );
    assert_eq!(
        resolve_code_preview_path("docs/guide.html", "a.html?x=1#y").as_deref(),
        Some("docs/a.html")
    );
    assert_eq!(
        resolve_code_preview_path("docs/guide.html", "my%20doc.html").as_deref(),
        Some("docs/my doc.html")
    );
    // 坏掉的百分号转义退回原串（源里的 catch），不让一次解坏编码吃掉点击。
    assert_eq!(
        resolve_code_preview_path("docs/guide.html", "%zz.html").as_deref(),
        Some("docs/%zz.html")
    );
    assert_eq!(
        resolve_code_preview_path("docs/guide.html", "%E0%A4%A.html").as_deref(),
        Some("docs/%E0%A4%A.html")
    );
    // 走出工作区根、片段与外部链接都不产出路径。
    assert_eq!(
        resolve_code_preview_path("docs/guide.html", "../../outside.html"),
        None
    );
    assert_eq!(
        resolve_code_preview_path("guide.html", "../outside.html"),
        None
    );
    assert_eq!(
        resolve_code_preview_path("docs/guide.html", "#section"),
        None
    );
    assert_eq!(
        resolve_code_preview_path("docs/guide.html", "https://example.com"),
        None
    );
    assert_eq!(resolve_code_preview_path("docs/guide.html", ""), None);
}

#[test]
fn preview_bridge_accepts_only_navigate_messages() {
    assert_eq!(
        preview_navigate_href(r#"{"type":"code-preview-navigate","href":"next.html"}"#).as_deref(),
        Some("next.html")
    );
    assert_eq!(
        preview_navigate_href(r#"{"type":"code-preview-navigate","href":"  "}"#),
        None
    );
    assert_eq!(
        preview_navigate_href(r#"{"type":"something-else","href":"next.html"}"#),
        None
    );
    assert_eq!(preview_navigate_href("not json"), None);
}

#[test]
fn preview_uses_custom_protocol_instead_of_navigate_to_string() {
    assert_eq!(
        preview_document_url(0),
        "http://ngypreview.localhost/index.html?rev=0"
    );
    assert_ne!(preview_document_url(1), preview_document_url(2));
    assert!(preview_navigation_allowed(&preview_document_url(0)));
    assert!(preview_navigation_allowed("about:blank"));
    assert!(preview_navigation_allowed(
        "http://ngylive.localhost/index.html"
    ));
    assert!(is_live_preview_url(
        "http://ngylive.localhost/docs/index.html"
    ));
    assert!(!is_live_preview_url(
        "http://ngylive.localhost.evil/index.html"
    ));
}

#[test]
fn preview_protocol_serves_html_larger_than_navigate_to_string_limit() {
    let html = format!("<!doctype html><p>{}</p>", "a".repeat(3 * 1024 * 1024));
    let response = preview_protocol_response("/index.html", &html);
    assert_eq!(response.status(), 200);
    assert_eq!(
        response.headers()["content-type"],
        "text/html; charset=utf-8"
    );
    assert_eq!(response.body().len(), html.len());
    assert_eq!(
        preview_protocol_response("/favicon.ico", &html).status(),
        404
    );
}

#[test]
fn code_doc_preview_keys_exist_in_every_language() {
    use crate::i18n::{self, Lang};
    let langs = [
        Lang::En,
        Lang::ZhCn,
        Lang::ZhTw,
        Lang::Fr,
        Lang::De,
        Lang::Ru,
    ];
    let keys = [
        "codeEditorSource",
        "codeEditorPreview",
        "codeEditorPreviewTab",
        "codeEditorViewAria",
        "codeLoading",
        "codeFileOpenFailed",
        "codeOutsideTitle",
        "codeOutsideMessage",
        "codeOutsideRemember",
        "codeOutsideOpen",
    ];
    for lang in langs {
        for key in keys {
            assert!(i18n::has_key(lang, key), "{lang:?} 缺预览键 {key}");
        }
    }
}
