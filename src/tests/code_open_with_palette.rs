//! 资源管理器右键「打开方式…」命令面板（ADR-289）：Command 组件接线、
//! 当前勾选、文件可用读法与六语文案。

use std::collections::BTreeMap;

use crate::i18n::{self, Lang};
use crate::pages::code::open_with::palette::code_open_mode_icon;
use crate::pages::code::open_with::{
    CodeOpenKind, CodeOpenMode, CodeOpenRule, code_open_modes_for_path,
    code_open_modes_for_path_with, code_open_with_checked_mode,
};
use gpui_kit::assets::IconName;

#[test]
fn checked_mode_prefers_the_open_tab_then_the_default_then_the_first() {
    let html = [
        CodeOpenMode::Text,
        CodeOpenMode::HtmlPreview,
        CodeOpenMode::LivePreview,
    ];
    assert_eq!(
        code_open_with_checked_mode(
            Some(CodeOpenMode::LivePreview),
            CodeOpenMode::HtmlPreview,
            &html
        ),
        Some(CodeOpenMode::LivePreview),
        "已打开的页签用当前读法"
    );
    assert_eq!(
        code_open_with_checked_mode(None, CodeOpenMode::HtmlPreview, &html),
        Some(CodeOpenMode::HtmlPreview),
        "未打开的文件用该类别的默认编辑器"
    );
    assert_eq!(
        code_open_with_checked_mode(
            Some(CodeOpenMode::ImageViewer),
            CodeOpenMode::HtmlPreview,
            &html
        ),
        Some(CodeOpenMode::HtmlPreview),
        "页签读法不在可用列表里时退回默认值"
    );
    assert_eq!(
        code_open_with_checked_mode(None, CodeOpenMode::ImageViewer, &html),
        Some(CodeOpenMode::Text),
        "默认值也不可用时退回第一个可用方式"
    );
    assert_eq!(
        code_open_with_checked_mode(None, CodeOpenMode::Text, &[]),
        None
    );
}

#[test]
fn palette_modes_match_the_file_and_custom_suffix_rules() {
    let none = BTreeMap::new();
    assert_eq!(
        code_open_modes_for_path_with("docs/page.html", &none),
        [
            CodeOpenMode::Text,
            CodeOpenMode::HtmlPreview,
            CodeOpenMode::LivePreview,
        ]
    );
    assert_eq!(
        code_open_modes_for_path_with("README.md", &none),
        [
            CodeOpenMode::Text,
            CodeOpenMode::MarkdownPreview,
            CodeOpenMode::MarkdownSplit,
        ]
    );
    assert_eq!(
        code_open_modes_for_path_with("assets/icon.svg", &none),
        [CodeOpenMode::Text, CodeOpenMode::ImageViewer]
    );
    assert_eq!(
        code_open_modes_for_path_with("src/main.rs", &none),
        [CodeOpenMode::Text]
    );

    let suffixes = BTreeMap::from([(
        "tpl".to_string(),
        CodeOpenRule::new(CodeOpenKind::Html, CodeOpenMode::HtmlPreview).expect("valid rule"),
    )]);
    assert_eq!(
        code_open_modes_for_path_with("templates/page.tpl", &suffixes),
        [
            CodeOpenMode::Text,
            CodeOpenMode::HtmlPreview,
            CodeOpenMode::LivePreview,
        ],
        "自定义 HTML 后缀也要在命令面板里列出三种读法"
    );
    assert_eq!(
        code_open_modes_for_path("templates/page.tpl"),
        [CodeOpenMode::Text]
    );
}

#[test]
fn palette_icons_cover_every_open_mode() {
    assert_eq!(code_open_mode_icon(CodeOpenMode::Text), IconName::FileText);
    assert_eq!(
        code_open_mode_icon(CodeOpenMode::HtmlPreview),
        IconName::Eye
    );
    assert_eq!(
        code_open_mode_icon(CodeOpenMode::LivePreview),
        IconName::Globe
    );
    assert_eq!(
        code_open_mode_icon(CodeOpenMode::MarkdownPreview),
        IconName::Eye
    );
    assert_eq!(
        code_open_mode_icon(CodeOpenMode::MarkdownSplit),
        IconName::Columns2
    );
    assert_eq!(
        code_open_mode_icon(CodeOpenMode::ImageViewer),
        IconName::Image
    );
}

#[test]
fn open_with_palette_uses_gpui_command_inside_a_dialog() {
    let palette = include_str!("../pages/code/open_with/palette.rs");
    assert!(
        palette.contains("gpui_kit::component::command::{Command, CommandItem, CommandState}"),
        "命令面板必须使用 gpui-kit 的 Command 组件"
    );
    assert!(
        palette.contains("window.open_dialog(cx, move |dialog, window, cx|")
            && palette.contains(".close_button(false)")
            && palette.contains(".p_0()"),
        "Command 要放在根对话框层里，并关掉多余的对话框边距和关闭按钮"
    );
    assert!(
        palette.contains("Command::new(&content_state)")
            && palette.contains(".items(items)")
            && palette.contains(".on_confirm(move |index, window, cx|"),
        "Command 要列出编辑器并处理确认"
    );
    assert!(
        palette.contains(".checked(checked == Some(*mode))")
            && palette.contains("code_open_with_checked_mode"),
        "当前 / 默认编辑器要在命令面板里带勾"
    );
    assert!(
        palette.contains("state.update(cx, |state, cx| state.focus(window, cx))"),
        "命令面板打开后焦点要落在搜索框上"
    );
    assert!(
        palette.contains("window.close_dialog(cx)")
            && palette.contains("this.open_code_file(&path, window, cx)")
            && palette.contains("this.set_code_open_mode(&path, mode, window, cx)"),
        "选中编辑器后要关闭面板、打开 / 激活文件并切到所选读法"
    );
    assert!(
        palette.contains(".placeholder(close_placeholder.clone())")
            && palette.contains(".aria_label(close_aria.clone())")
            && palette.contains(".empty(move |_, _, cx|"),
        "搜索框占位、无障碍名称与空态都要接上本地化文案"
    );
    assert!(
        palette.contains("this.finish_code_open_with_palette(cx)"),
        "面板关闭后要清掉模态标记"
    );
}

#[test]
fn open_with_palette_hides_native_webview_while_open() {
    let palette = include_str!("../pages/code/open_with/palette.rs");
    let doc_preview = include_str!("../pages/code/doc_preview.rs");
    let explorer_menu = include_str!("../pages/code/explorer_menu.rs");
    assert!(
        palette.contains("self.code.open_with_palette_open = true;"),
        "打开命令面板时要把原生子窗口让位标记置位"
    );
    assert!(
        doc_preview.contains("|| self.code.open_with_palette_open"),
        "窗口级模态判断要包含命令面板，HTML / 实时预览的 WebView2 才会让位"
    );
    assert!(
        explorer_menu.contains("this.open_code_open_with_palette(&target_path, window, cx)"),
        "资源管理器右键菜单要打开同一个命令面板"
    );
}

#[test]
fn open_with_palette_labels_exist_in_every_language() {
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
        "codeMenuOpenWith",
        "codeOpenWithSearch",
        "codeOpenWithEmpty",
        "codeTabOpenWithText",
        "codeOpenWithHtmlPreview",
        "codeLivePreview",
        "codeOpenWithMarkdownPreview",
        "codeOpenWithMarkdownSplit",
        "codeTabOpenWithImage",
    ];
    for lang in langs {
        for key in keys {
            assert!(
                i18n::has_key(lang, key),
                "{lang:?} 缺打开方式命令面板键 {key}"
            );
        }
        for mode in [
            CodeOpenMode::Text,
            CodeOpenMode::HtmlPreview,
            CodeOpenMode::LivePreview,
            CodeOpenMode::MarkdownPreview,
            CodeOpenMode::MarkdownSplit,
            CodeOpenMode::ImageViewer,
        ] {
            assert!(
                i18n::has_key(lang, mode.label_key()),
                "{lang:?} 缺编辑器文案 {}",
                mode.label_key()
            );
        }
    }
    assert_eq!(i18n::tr(Lang::ZhCn, "codeMenuOpenWith"), "打开方式…");
    assert_eq!(i18n::tr(Lang::En, "codeMenuOpenWith"), "Open with…");
    assert_eq!(i18n::tr(Lang::ZhCn, "codeOpenWithSearch"), "搜索编辑器…");
    assert_eq!(i18n::tr(Lang::En, "codeOpenWithSearch"), "Search editors…");
    assert_eq!(
        i18n::tr(Lang::ZhCn, "codeOpenWithEmpty"),
        "没有匹配的编辑器"
    );
    assert_eq!(
        i18n::tr(Lang::En, "codeOpenWithEmpty"),
        "No matching editors"
    );
}
