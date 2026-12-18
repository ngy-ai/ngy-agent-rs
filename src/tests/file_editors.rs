//! 文件编辑器配置页（ADR-229）：侧栏入口、与打开方式菜单共用同一份
//! `ui.json` 偏好，以及修改后在本次运行和下次启动都能按默认值打开文件。

use std::collections::BTreeMap;

use crate::i18n::{self, Lang};
use crate::pages::code::open_with::{
    CodeOpenFamily, CodeOpenKind, CodeOpenMode, CodeOpenRule, CodeOpenSuffixError,
    code_default_open_mode_for, code_default_open_mode_for_path_with,
    code_open_modes_for_path_with, code_preview_kind_for_path_with,
    code_set_default_open_mode_for_family, code_set_default_open_mode_with,
    normalize_code_open_suffix, validate_code_open_suffix,
};
use crate::{NAV_GROUPS, Page, UiPrefs, ui_prefs_from_state, ui_prefs_state};
use crate::pages::code::model::CodePreviewKind;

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
    let render = include_str!("../shell/render.rs");
    let open_with = include_str!("../pages/code/open_with.rs");
    let editor = include_str!("../pages/code/editor.rs");
    let doc_preview = include_str!("../pages/code/doc_preview.rs");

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
    assert!(
        page.contains("file_editors_header_actions")
            && page.contains("guiFileEditorsAdd")
            && page.contains("open_file_editor_form")
            && page.contains("file_editor_modal")
            && page.contains("CodeOpenKind::ALL")
            && page.contains("set_code_open_suffix_mode")
            && page.contains("remove_code_open_suffix"),
        "配置页要有标题栏添加按钮、添加模态层与自定义行的编辑 / 移除"
    );
    assert!(
        chrome.contains("Page::FileEditors => Some(self.file_editors_header_actions(cx))")
            && render.contains("if self.file_editor_form.is_some()")
            && render.contains("file_editor_modal"),
        "壳层要把添加按钮放到标题栏右端并把模态层挂到窗口根"
    );
    assert!(
        doc_preview.contains("self.code_path_preview_kind(&tab.path)")
            && doc_preview.contains("self.code_path_preview_kind(&path)"),
        "自定义 HTML / Markdown 后缀的预览要按规则放行"
    );
    assert!(
        open_with.contains("code_open_modes_for_path_with")
            && open_with.contains("code_default_open_mode_for_path_with")
            && open_with.contains("code_open_pattern"),
        "打开方式菜单与默认打开都要读取自定义后缀规则"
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
        "guiFileEditorsActions",
        "guiFileEditorsAdd",
        "guiFileEditorAddTitle",
        "guiFileEditorSuffixPlaceholder",
        "guiFileEditorKindHtml",
        "guiFileEditorKindMarkdown",
        "guiFileEditorKindSvg",
        "guiFileEditorKindText",
        "guiFileEditorsHint",
        "guiFileEditorSuffixErrorEmpty",
        "guiFileEditorSuffixErrorInvalid",
        "guiFileEditorSuffixErrorBuiltin",
        "guiFileEditorSuffixErrorDuplicate",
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
    for kind in CodeOpenKind::ALL {
        for lang in i18n::LOCALES {
            assert!(
                i18n::has_key(lang, kind.label_key()),
                "{} 缺 {} 的类型名",
                lang.code(),
                kind.saved()
            );
        }
        assert_eq!(CodeOpenKind::from_saved(kind.saved()), Some(kind));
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

#[test]
fn custom_suffixes_are_normalized_and_validated() {
    assert_eq!(
        normalize_code_open_suffix("*.Tpl"),
        Some("tpl".to_string())
    );
    assert_eq!(
        normalize_code_open_suffix(" .mdx "),
        Some("mdx".to_string())
    );
    assert_eq!(
        normalize_code_open_suffix("c++"),
        Some("c++".to_string())
    );
    for invalid in ["", "   ", "*", "*.", "a b", "a.b", "a/b", "a\\b", "x*"] {
        assert_eq!(normalize_code_open_suffix(invalid), None, "{invalid:?}");
    }

    let mut suffixes = BTreeMap::new();
    assert_eq!(
        validate_code_open_suffix("   ", &suffixes),
        Err(CodeOpenSuffixError::Empty)
    );
    assert_eq!(
        validate_code_open_suffix("bad suffix", &suffixes),
        Err(CodeOpenSuffixError::Invalid)
    );
    for builtin in ["html", "HTM", "*.md", "markdown", "svg"] {
        assert_eq!(
            validate_code_open_suffix(builtin, &suffixes),
            Err(CodeOpenSuffixError::Builtin),
            "{builtin} 已由内置行覆盖"
        );
    }
    suffixes.insert(
        "tpl".to_string(),
        CodeOpenRule::new(CodeOpenKind::Html, CodeOpenMode::HtmlPreview).unwrap(),
    );
    assert_eq!(
        validate_code_open_suffix("*.TPL", &suffixes),
        Err(CodeOpenSuffixError::Duplicate)
    );
    assert_eq!(
        validate_code_open_suffix("*.mdx", &suffixes),
        Ok("mdx".to_string())
    );
    assert!(
        CodeOpenRule::new(CodeOpenKind::Svg, CodeOpenMode::HtmlPreview).is_none(),
        "不属于该类别的编辑器不能建规则"
    );
}

#[test]
fn custom_suffix_rules_drive_open_modes_and_survive_restart() {
    let mut defaults = BTreeMap::new();
    let mut suffixes = BTreeMap::new();
    suffixes.insert(
        "tpl".to_string(),
        CodeOpenRule::new(CodeOpenKind::Html, CodeOpenMode::HtmlPreview).unwrap(),
    );
    suffixes.insert(
        "mdx".to_string(),
        CodeOpenRule::new(CodeOpenKind::Markdown, CodeOpenMode::MarkdownSplit).unwrap(),
    );
    suffixes.insert(
        "svgx".to_string(),
        CodeOpenRule::new(CodeOpenKind::Svg, CodeOpenMode::ImageViewer).unwrap(),
    );
    suffixes.insert(
        "note".to_string(),
        CodeOpenRule::new(CodeOpenKind::Text, CodeOpenMode::Text).unwrap(),
    );

    assert_eq!(
        code_default_open_mode_for_path_with("templates/page.TPL", &defaults, &suffixes),
        CodeOpenMode::HtmlPreview
    );
    assert_eq!(
        code_open_modes_for_path_with("templates/page.tpl", &suffixes),
        &[
            CodeOpenMode::Text,
            CodeOpenMode::HtmlPreview,
            CodeOpenMode::LivePreview
        ][..]
    );
    assert_eq!(
        code_preview_kind_for_path_with("templates/page.tpl", &suffixes),
        Some(CodePreviewKind::Html)
    );
    assert_eq!(
        code_default_open_mode_for_path_with("C:\\tmp\\page.tpl", &defaults, &suffixes),
        CodeOpenMode::HtmlPreview,
        "Windows 反斜杠路径也要命中后缀规则"
    );
    assert_eq!(
        code_default_open_mode_for_path_with("docs/guide.mdx", &defaults, &suffixes),
        CodeOpenMode::MarkdownSplit
    );
    assert_eq!(
        code_preview_kind_for_path_with("docs/guide.mdx", &suffixes),
        Some(CodePreviewKind::Markdown)
    );
    assert_eq!(
        code_open_modes_for_path_with("assets/icon.svgx", &suffixes),
        &[CodeOpenMode::Text, CodeOpenMode::ImageViewer][..]
    );
    assert_eq!(
        code_default_open_mode_for_path_with("notes/draft.note", &defaults, &suffixes),
        CodeOpenMode::Text
    );
    assert_eq!(
        code_open_modes_for_path_with("notes/draft.note", &suffixes).len(),
        1,
        "文本类型只有文本编辑器"
    );
    assert_eq!(
        code_default_open_mode_for_path_with("src/main.rs", &defaults, &suffixes),
        CodeOpenMode::Text
    );

    // 面包屑子菜单给自定义后缀改默认时写规则，不碰内置类别的默认值。
    assert!(code_set_default_open_mode_with(
        &mut defaults,
        &mut suffixes,
        "templates/page.tpl",
        CodeOpenMode::LivePreview
    ));
    assert_eq!(suffixes["tpl"].mode, CodeOpenMode::LivePreview);
    assert!(defaults.is_empty());
    assert!(
        !code_set_default_open_mode_with(
            &mut defaults,
            &mut suffixes,
            "templates/page.tpl",
            CodeOpenMode::MarkdownPreview
        ),
        "不属于 HTML 类型的方式必须被拒绝"
    );

    // 写进 ui.json 再读回来：本次运行与下次启动都按同一份规则打开文件。
    let prefs = UiPrefs {
        open_with_suffixes: suffixes,
        ..UiPrefs::fallback()
    };
    let state = ui_prefs_state(&prefs);
    assert!(
        state.contains(
            "\"openWithSuffixes\":{\"*.mdx\":{\"kind\":\"markdown\",\"mode\":\"markdown-split\"}"
        ),
        "{state:?}"
    );
    let reloaded = ui_prefs_from_state(&state);
    assert_eq!(reloaded.open_with_suffixes, prefs.open_with_suffixes);
    assert_eq!(
        code_default_open_mode_for_path_with(
            "templates/page.tpl",
            &reloaded.open_with,
            &reloaded.open_with_suffixes
        ),
        CodeOpenMode::LivePreview
    );
    assert_eq!(
        code_default_open_mode_for_path_with(
            "docs/guide.mdx",
            &reloaded.open_with,
            &reloaded.open_with_suffixes
        ),
        CodeOpenMode::MarkdownSplit
    );
}

#[test]
fn bad_custom_suffix_entries_in_ui_json_are_dropped() {
    let parsed = ui_prefs_from_state(
        r#"{
          "openWithSuffixes": {
            "*.tpl": {"kind":"html","mode":"html-preview"},
            "*.html": {"kind":"html","mode":"html-preview"},
            "*.bad.key": {"kind":"html","mode":"html-preview"},
            "*.foo": {"kind":"markdown","mode":"image-viewer"},
            "*.bar": {"kind":"unknown","mode":"text"},
            "*.baz": "text",
            "*.qux": {"kind":"text","mode":"nope"}
          }
        }"#,
    );
    assert_eq!(
        parsed.open_with_suffixes,
        BTreeMap::from([(
            "tpl".to_string(),
            CodeOpenRule::new(CodeOpenKind::Html, CodeOpenMode::HtmlPreview).unwrap()
        )]),
        "内置后缀、坏键、未知类型 / 方式都必须丢掉"
    );
    assert!(
        ui_prefs_from_state(r#"{"openWithSuffixes":[]}"#)
            .open_with_suffixes
            .is_empty()
    );
}
