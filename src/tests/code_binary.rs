//! 二进制 / 非 UTF-8 文件的文件信息卡（ADR-201）：事实行、文案与接入点。

use crate::i18n::{self, Lang};
use crate::pages::code::file_kind::code_binary_facts;

#[test]
fn binary_card_facts_cover_size_type_and_path() {
    assert_eq!(
        code_binary_facts("libEGL.dll", 2048),
        vec![
            ("codeMediaInfoBytes", "2.0 KB".to_string()),
            ("codeBlockedType", "application/x-msdownload".to_string()),
            ("codeMediaInfoPath", "libEGL.dll".to_string()),
        ]
    );
    let unknown = code_binary_facts("blob.data", 12);
    assert_eq!(unknown[0].1, "12 B");
    assert_eq!(unknown[1].1, "application/octet-stream");
}

#[test]
fn binary_tabs_render_the_information_card_instead_of_lossy_text() {
    let editor = include_str!("../pages/code/editor.rs");
    let preview = include_str!("../pages/code/preview.rs");
    let chrome = include_str!("../pages/code/chrome.rs");
    let breadcrumbs = include_str!("../pages/code/breadcrumbs.rs");
    let tab_menu = include_str!("../pages/code/tab_menu.rs");

    assert!(
        editor.contains("if file.binary") && editor.contains("content: CodeTabContent::Binary"),
        "打开路径必须把二进制 / 非 UTF-8 文件放进信息卡页签，而不是创建编辑器"
    );
    assert!(
        editor.contains("CodeTabContent::Binary => self.code_binary_view(cx, theme, tab)"),
        "编辑区正文要分派到二进制信息卡"
    );
    assert!(
        tab_menu.contains("self.code.tabs[index].content = CodeTabContent::Binary"),
        "以文本方式重开二进制文件也不能塞回编辑器"
    );
    assert!(
        preview.contains("pub(crate) fn code_binary_view")
            && preview.contains("code_binary_facts(&tab.path, tab.size)")
            && preview.contains("tr(lang, \"codeBinaryUnsupported\")")
            && preview.contains("tr(lang, \"codeBinaryInfoTitle\")")
            && !preview.contains("from_utf8_lossy"),
        "信息卡要显示文件事实与说明，且不在窗口侧有损解码"
    );
    assert!(
        chrome.contains("CodeTabContent::Binary => tr(lang, \"codeFileBinary\")")
            && breadcrumbs.contains("CodeTabContent::Binary => tr(lang, \"codeFileBinary\")"),
        "状态栏与面包屑要标明二进制，而不是继续显示「纯文本」"
    );
}

#[test]
fn binary_card_keys_exist_in_every_language() {
    let langs = [
        Lang::En,
        Lang::ZhCn,
        Lang::ZhTw,
        Lang::Fr,
        Lang::De,
        Lang::Ru,
    ];
    let keys = [
        "codeFileBinary",
        "codeBinaryUnsupported",
        "codeBinaryInfoTitle",
        "codeBinaryOpenSystem",
    ];
    for lang in langs {
        for key in keys {
            assert!(i18n::has_key(lang, key), "{lang:?} 缺二进制信息卡键 {key}");
        }
    }
}
