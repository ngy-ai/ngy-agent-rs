//! 编辑器「打开方式」菜单：每种文件可用哪些读法、菜单挂在哪里，以及 MD 混合
//! 确实是左编辑器右预览（ADR-199）。

use crate::i18n::{self, Lang};
use crate::pages::code::model::{CodeOpenWith, CodePreviewKind};
use crate::pages::code::open_with::{
    code_default_preview_mode, code_open_mode_available, code_open_modes_for_path, CodeOpenMode,
};

#[test]
fn open_modes_match_the_requested_file_types() {
    assert_eq!(
        code_open_modes_for_path("docs/page.html"),
        [CodeOpenMode::Text, CodeOpenMode::HtmlPreview]
    );
    assert_eq!(
        code_open_modes_for_path("docs/page.HTM"),
        [CodeOpenMode::Text, CodeOpenMode::HtmlPreview]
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
    assert!(CodeOpenWith::Image.available("icon.svg", true));
    assert!(!CodeOpenWith::Media.available("icon.svg", true));
    assert_eq!(code_default_preview_mode("icon.svg"), None);
}

#[test]
fn only_full_preview_modes_map_to_a_document_preview_kind() {
    assert_eq!(
        CodeOpenMode::HtmlPreview.preview_kind(),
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
            && open_with.contains("markdown_view(theme, &text, false)"),
        "MD 混合要画出分栏与实时 Markdown 预览"
    );
    assert!(
        open_with.contains("code_svg_image_view(cx, theme, tab, editor)"),
        "SVG 的图片查看器从编辑器缓冲区渲染，未保存的修改也能看到"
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
        "codeTabOpenWithText",
        "codeTabOpenWithImage",
        "codeEditorPreviewTab",
    ];
    for lang in langs {
        for key in keys {
            assert!(i18n::has_key(lang, key), "{lang:?} 缺打开方式键 {key}");
        }
    }
}
