//! 编辑器「打开方式」菜单：每种文件可用哪些读法、菜单挂在哪里，以及 MD 混合
//! 确实是左编辑器右预览（ADR-199）。

use crate::i18n::{self, Lang};
use crate::pages::code::model::CodePreviewKind;
use crate::pages::code::open_with::{
    CodeOpenFamily, CodeOpenMode, code_default_open_mode_for, code_default_preview_mode,
    code_open_mode_available, code_open_modes_for_path, code_set_default_open_mode,
};
use crate::{UiPrefs, ui_prefs_from_state, ui_prefs_state};
use std::collections::BTreeMap;

#[test]
fn open_modes_match_the_requested_file_types() {
    assert_eq!(
        code_open_modes_for_path("docs/page.html"),
        [
            CodeOpenMode::Text,
            CodeOpenMode::HtmlPreview,
            CodeOpenMode::LivePreview
        ]
    );
    assert_eq!(
        code_open_modes_for_path("docs/page.HTM"),
        [
            CodeOpenMode::Text,
            CodeOpenMode::HtmlPreview,
            CodeOpenMode::LivePreview
        ]
    );
    assert_eq!(
        code_open_modes_for_path("README.md"),
        [
            CodeOpenMode::Text,
            CodeOpenMode::MarkdownPreview,
            CodeOpenMode::MarkdownSplit
        ]
    );
    assert_eq!(
        code_open_modes_for_path("docs/guide.MARKDOWN"),
        [
            CodeOpenMode::Text,
            CodeOpenMode::MarkdownPreview,
            CodeOpenMode::MarkdownSplit
        ]
    );
    assert_eq!(
        code_open_modes_for_path("assets/icon.SVG"),
        [CodeOpenMode::Text, CodeOpenMode::ImageViewer]
    );
    assert_eq!(
        code_open_modes_for_path("src/main.rs"),
        [CodeOpenMode::Text]
    );
    assert_eq!(
        code_open_modes_for_path("src/page.mdx"),
        [CodeOpenMode::Text],
        "mdx 是 JSX，不套 Markdown 预览"
    );
}

#[test]
fn svg_stays_text_first_but_can_open_in_the_image_viewer() {
    assert_eq!(
        code_open_modes_for_path("icon.svg"),
        [CodeOpenMode::Text, CodeOpenMode::ImageViewer]
    );
    assert!(code_open_mode_available("icon.svg", CodeOpenMode::Text));
    assert!(code_open_mode_available(
        "icon.svg",
        CodeOpenMode::ImageViewer
    ));
    assert_eq!(code_default_preview_mode("icon.svg"), None);
}

#[test]
fn open_with_families_group_suffixes_and_show_their_scope() {
    assert_eq!(
        CodeOpenFamily::for_path("docs/page.HTML"),
        Some(CodeOpenFamily::Html)
    );
    assert_eq!(
        CodeOpenFamily::for_path("docs/page.htm"),
        Some(CodeOpenFamily::Html)
    );
    assert_eq!(
        CodeOpenFamily::for_path("README.md"),
        Some(CodeOpenFamily::Markdown)
    );
    assert_eq!(
        CodeOpenFamily::for_path("docs/guide.markdown"),
        Some(CodeOpenFamily::Markdown)
    );
    assert_eq!(
        CodeOpenFamily::for_path("assets/icon.SVG"),
        Some(CodeOpenFamily::Svg)
    );
    assert_eq!(CodeOpenFamily::for_path("src/main.rs"), None);
    assert_eq!(CodeOpenFamily::Html.pattern(), "*.{html,htm}");
    assert_eq!(CodeOpenFamily::Markdown.pattern(), "*.{md,markdown}");
    assert_eq!(CodeOpenFamily::Svg.pattern(), "*.svg");
}

#[test]
fn default_open_mode_is_per_family_and_falls_back_to_text() {
    let mut defaults = BTreeMap::new();
    assert_eq!(
        code_default_open_mode_for("assets/icon.svg", &defaults),
        CodeOpenMode::Text
    );
    assert!(code_set_default_open_mode(
        &mut defaults,
        "assets/icon.svg",
        CodeOpenMode::ImageViewer
    ));
    assert_eq!(
        code_default_open_mode_for("other/LOGO.SVG", &defaults),
        CodeOpenMode::ImageViewer
    );
    assert_eq!(
        code_default_open_mode_for("src/main.rs", &defaults),
        CodeOpenMode::Text
    );
    assert!(
        !code_set_default_open_mode(&mut defaults, "src/main.rs", CodeOpenMode::Text),
        "没有多种读法的文件不该写默认编辑器"
    );
    assert!(
        !code_set_default_open_mode(&mut defaults, "docs/page.html", CodeOpenMode::ImageViewer),
        "不属于该类别的读法必须拒绝"
    );
    assert!(code_set_default_open_mode(
        &mut defaults,
        "docs/page.html",
        CodeOpenMode::HtmlPreview
    ));
    assert_eq!(
        code_default_open_mode_for("docs/other.HTM", &defaults),
        CodeOpenMode::HtmlPreview
    );
    assert!(code_set_default_open_mode(
        &mut defaults,
        "README.md",
        CodeOpenMode::MarkdownSplit
    ));
    assert_eq!(
        code_default_open_mode_for("notes.markdown", &defaults),
        CodeOpenMode::MarkdownSplit
    );
}

#[test]
fn default_open_with_preferences_survive_ui_json_and_drop_bad_entries() {
    let prefs = UiPrefs {
        open_with: BTreeMap::from([
            (CodeOpenFamily::Html, CodeOpenMode::HtmlPreview),
            (CodeOpenFamily::Svg, CodeOpenMode::ImageViewer),
        ]),
        ..UiPrefs::fallback()
    };
    let text = ui_prefs_state(&prefs);
    assert!(
        text.contains("\"openWith\":{\"html\":\"html-preview\",\"svg\":\"image-viewer\"}"),
        "{text:?}"
    );
    assert_eq!(ui_prefs_from_state(&text), prefs);

    let parsed = ui_prefs_from_state(
        r#"{"openWith":{"svg":"image-viewer","html":"image-viewer","md":"bogus","pdf":"text","other":7}}"#,
    );
    assert_eq!(
        parsed.open_with,
        BTreeMap::from([(CodeOpenFamily::Svg, CodeOpenMode::ImageViewer)]),
        "不认识或对该类别不可用的值必须丢弃"
    );
    assert!(
        ui_prefs_from_state(r#"{"theme":"dark"}"#)
            .open_with
            .is_empty()
    );
    assert!(
        ui_prefs_from_state(r#"{"openWith":[]}"#)
            .open_with
            .is_empty()
    );
}

#[test]
fn only_full_preview_modes_map_to_a_document_preview_kind() {
    assert_eq!(
        CodeOpenMode::HtmlPreview.preview_kind(),
        Some(CodePreviewKind::Html)
    );
    assert_eq!(
        CodeOpenMode::LivePreview.preview_kind(),
        Some(CodePreviewKind::Html)
    );
    assert_eq!(
        CodeOpenMode::MarkdownPreview.preview_kind(),
        Some(CodePreviewKind::Markdown)
    );
    assert_eq!(CodeOpenMode::MarkdownSplit.preview_kind(), None);
    assert_eq!(CodeOpenMode::Text.preview_kind(), None);
    assert_eq!(CodeOpenMode::ImageViewer.preview_kind(), None);
    assert_eq!(
        code_default_preview_mode("page.html"),
        Some(CodeOpenMode::HtmlPreview)
    );
    assert_eq!(
        code_default_preview_mode("guide.md"),
        Some(CodeOpenMode::MarkdownPreview)
    );
}

#[test]
fn open_with_menu_lives_in_the_breadcrumb_row_and_old_top_toggle_is_gone() {
    let breadcrumbs = include_str!("../pages/code/breadcrumbs.rs");
    let editor = include_str!("../pages/code/editor.rs");
    let open_with = include_str!("../pages/code/open_with.rs");

    assert!(
        breadcrumbs.contains("code_open_with_control"),
        "面包屑行右端必须挂打开方式下拉"
    );
    assert!(
        !editor.contains("code_doc_preview_controls"),
        "页签条右端的源码 / 预览切换必须移除，不能与下拉重复"
    );
    assert!(
        open_with.contains("dropdown_menu_with_anchor(Anchor::TopRight"),
        "下拉要锚在面包屑行下方、右对齐"
    );
    assert!(
        open_with.contains(".checked(mode == current)"),
        "当前打开方式要在菜单里带勾"
    );
    assert!(
        open_with.contains("code-markdown-split")
            && open_with.contains("code_markdown_preview(cx.weak_entity(), &text)"),
        "MD 混合要画出分栏与可点链接的实时 Markdown 预览"
    );
    assert!(
        open_with.contains("code_svg_image_view(cx, theme, tab, editor)"),
        "SVG 的图片查看器从编辑器缓冲区渲染，未保存的修改也能看到"
    );
    let doc_preview = include_str!("../pages/code/doc_preview.rs");
    assert!(
        open_with.contains("open_code_html_preview_tab")
            && doc_preview.contains("open_html_preview_in_default_app"),
        "浏览器预览入口要把当前缓冲区写到临时文件并交给系统默认浏览器"
    );
    assert!(
        open_with.contains(".submenu(")
            && open_with.contains("codeOpenWithSetDefault")
            && open_with.contains(".checked(mode == default_mode)")
            && open_with.contains("save_ui_prefs(&self.ui_prefs())"),
        "打开方式菜单要带「为 *.xxx 设置默认编辑器」子菜单并写进 ui.json"
    );
    assert!(
        editor.contains("self.default_code_open_mode(path)")
            && editor.contains("ensure_code_html_preview(window, cx)"),
        "新打开的文本页签要按默认编辑器选初始方式，HTML 默认预览要建预览"
    );
    assert!(
        editor.contains("cx.subscribe(&editor")
            && editor.contains("InputEvent::Change")
            && editor.contains("self.code_text_body(cx, theme, tab, editor)"),
        "文本页签的打开方式由正文分派，编辑器变化要通知窗口重画"
    );
}

#[test]
fn open_with_labels_exist_in_every_language() {
    let langs = [
        Lang::En,
        Lang::ZhCn,
        Lang::ZhTw,
        Lang::Fr,
        Lang::De,
        Lang::Ru,
    ];
    let keys = [
        "codeOpenWith",
        "codeOpenWithHtmlPreview",
        "codeOpenWithMarkdownPreview",
        "codeOpenWithMarkdownSplit",
        "codeOpenWithSetDefault",
        "codeTabOpenWithText",
        "codeTabOpenWithImage",
        "codeEditorPreviewTab",
    ];
    for lang in langs {
        for key in keys {
            assert!(i18n::has_key(lang, key), "{lang:?} 缺打开方式键 {key}");
        }
    }
    assert_eq!(
        i18n::trf(Lang::ZhCn, "codeOpenWithSetDefault", &["*.svg"]),
        "为「*.svg」设置默认编辑器"
    );
    assert_eq!(
        i18n::trf(Lang::En, "codeOpenWithSetDefault", &["*.{html,htm}"]),
        "Set default editor for \"*.{html,htm}\""
    );
    assert_eq!(
        i18n::tr(Lang::ZhCn, "codeEditorPreviewTab"),
        "在浏览器中打开"
    );
    assert_eq!(
        i18n::tr(Lang::En, "codeEditorPreviewTab"),
        "Open in browser"
    );
}
