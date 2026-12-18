//! 文件编辑器配置页（ADR-229）：侧栏入口、与打开方式菜单共用同一份
//! `ui.json` 偏好，以及修改后在本次运行和下次启动都能按默认值打开文件。

use std::collections::BTreeMap;

use crate::i18n::{self, Lang};
use crate::pages::code::open_with::{
    CodeOpenFamily, CodeOpenMode, code_default_open_mode_for, code_set_default_open_mode_for_family,
};
use crate::{NAV_GROUPS, Page, UiPrefs, ui_prefs_from_state, ui_prefs_state};

#[test]
fn file_editor_page_sits_in_the_system_group_after_appearance() {
    let (_, pages) = NAV_GROUPS
        .iter()
        .find(|(group, _)| *group == "navGroupSystem")
        .expect("系统分组必须在侧栏里");
    let appearance = pages
        .iter()
        .position(|&page| page == Page::Appearance)
        .expect("外观与语言在系统分组里");
    let file_editors = pages
        .iter()
        .position(|&page| page == Page::FileEditors)
        .expect("文件编辑器配置在系统分组里");
    assert_eq!(file_editors, appearance + 1, "入口要排在「外观与语言」后面");
    assert_eq!(pages.len(), file_editors + 1, "新入口应是系统分组的最后一项");
    assert_eq!(Page::FileEditors.label(Lang::ZhCn), "文件编辑器配置");
    assert_eq!(Page::FileEditors.id(), "page-file-editors");
}

#[test]
fn defaults_from_the_page_apply_in_session_and_survive_restart() {
    let mut defaults = BTreeMap::new();
    assert!(code_set_default_open_mode_for_family(
        &mut defaults,
        CodeOpenFamily::Html,
        CodeOpenMode::LivePreview
    ));
    assert!(code_set_default_open_mode_for_family(
        &mut defaults,
        CodeOpenFamily::Markdown,
        CodeOpenMode::MarkdownSplit
    ));
    assert!(code_set_default_open_mode_for_family(
        &mut defaults,
        CodeOpenFamily::Svg,
        CodeOpenMode::ImageViewer
    ));
    assert!(
        !code_set_default_open_mode_for_family(
            &mut defaults,
            CodeOpenFamily::Svg,
            CodeOpenMode::MarkdownPreview
        ),
        "不属于该类别的编辑方式必须被拒绝"
    );

    // 本次运行：同类别里的每个后缀都立刻读到刚设置的默认值。
    assert_eq!(
        code_default_open_mode_for("docs/page.HTM", &defaults),
        CodeOpenMode::LivePreview
    );
    assert_eq!(
        code_default_open_mode_for("README.markdown", &defaults),
        CodeOpenMode::MarkdownSplit
    );
    assert_eq!(
        code_default_open_mode_for("assets/logo.SVG", &defaults),
        CodeOpenMode::ImageViewer
    );
    assert_eq!(
        code_default_open_mode_for("src/main.rs", &defaults),
        CodeOpenMode::Text,
        "没有多种读法的文件仍按文本打开"
    );

    // 下次启动：经过 ui.json 写读后仍按同一份偏好打开文件。
    let prefs = UiPrefs {
        open_with: defaults,
        ..UiPrefs::fallback()
    };
    let reloaded = ui_prefs_from_state(&ui_prefs_state(&prefs));
    assert_eq!(reloaded.open_with, prefs.open_with);
    assert_eq!(
        code_default_open_mode_for("docs/page.html", &reloaded.open_with),
        CodeOpenMode::LivePreview
    );
    assert_eq!(
        code_default_open_mode_for("docs/guide.md", &reloaded.open_with),
        CodeOpenMode::MarkdownSplit
    );
    assert_eq!(
        code_default_open_mode_for("assets/icon.svg", &reloaded.open_with),
        CodeOpenMode::ImageViewer
    );
}

#[test]
fn file_editor_page_uses_the_shared_defaults_and_persists_each_pick() {
    let page = include_str!("../pages/file_editors.rs");
    let chrome = include_str!("../shell/chrome.rs");
    let open_with = include_str!("../pages/code/open_with.rs");
    let editor = include_str!("../pages/code/editor.rs");

    assert!(
        page.contains("CodeOpenFamily::ALL")
            && page.contains("code_default_open_mode_for_family")
            && page.contains("dropdown_button(")
            && page.contains("remember_code_default_open_mode(family, mode, cx)"),
        "配置页要逐类列出后缀并用下拉修改默认编辑器"
    );
    assert!(
        page.contains("family.pattern()") && page.contains("family.label_key()"),
        "每一行必须显示 *.xxx 后缀范围与文件类型"
    );
    assert!(
        open_with.contains("save_ui_prefs(&self.ui_prefs())")
            && open_with.contains("remember_code_default_open_mode"),
        "默认值写入内存后必须同时写盘"
    );
    assert!(
        editor.contains("self.default_code_open_mode(path)")
            && editor.contains("open_mode,"),
        "新打开的文本页签要按记住的默认值选初始方式"
    );
    assert!(
        chrome.contains("Page::FileEditors => self.file_editors_page(cx)"),
        "壳层必须把新页面接到侧栏导航"
    );
}

#[test]
fn file_editor_labels_exist_in_every_language() {
    let keys = [
        "guiFileEditorConfig",
        "guiSummaryFileEditors",
        "guiFileEditorsSuffix",
        "guiFileEditorsKind",
        "guiFileEditorsDefault",
        "guiFileEditorKindHtml",
        "guiFileEditorKindMarkdown",
        "guiFileEditorKindSvg",
        "guiFileEditorsHint",
    ];
    for lang in i18n::LOCALES {
        for key in keys {
            assert!(i18n::has_key(lang, key), "{} 缺 {key}", lang.code());
        }
    }
    for family in CodeOpenFamily::ALL {
        assert!(
            i18n::has_key(Lang::En, family.label_key()),
            "{:?} 的类型名缺英文译文",
            family
        );
        assert!(!family.pattern().is_empty());
    }
    assert_eq!(
        i18n::tr(Lang::ZhCn, "guiFileEditorConfig"),
        "文件编辑器配置"
    );
    assert_eq!(
        i18n::tr(Lang::En, "guiFileEditorConfig"),
        "File editor defaults"
    );
}
