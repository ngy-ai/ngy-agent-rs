//! 侧栏品牌头的副标题（`appSubtitle`）：桌面端不再叫「Web 控制台」（ADR-333）。

use crate::i18n::{self, Lang};

/// 用户截图红框里的副标题改为「管理控制台」；六份语言包统一去掉 Web 口径，
/// 键名与 `chrome.rs` 的接线保持不变。
#[test]
fn the_brand_subtitle_says_admin_console_in_every_language() {
    assert_eq!(i18n::tr(Lang::ZhCn, "appSubtitle"), "管理控制台");
    assert_eq!(i18n::tr(Lang::ZhTw, "appSubtitle"), "管理主控台");
    assert_eq!(i18n::tr(Lang::En, "appSubtitle"), "Admin Console");
    assert_eq!(
        i18n::tr(Lang::Fr, "appSubtitle"),
        "Console d'administration"
    );
    assert_eq!(i18n::tr(Lang::De, "appSubtitle"), "Verwaltungskonsole");
    assert_eq!(i18n::tr(Lang::Ru, "appSubtitle"), "Консоль управления");
    for lang in i18n::LOCALES {
        let text = i18n::tr(lang, "appSubtitle");
        assert!(
            !text.to_lowercase().contains("web")
                && !text.contains("網頁")
                && !text.contains("Веб"),
            "{} 的副标题仍带 Web 口径：{text}",
            lang.code()
        );
    }
}

/// 壳层品牌头必须继续从 `appSubtitle` 取文案，不能写死或改回旧键。
#[test]
fn the_sidebar_header_reads_the_subtitle_key() {
    let chrome = crate::tests::source::FILES
        .iter()
        .find(|(name, _)| *name == "shell/chrome.rs")
        .map(|(_, text)| *text)
        .expect("source table has shell/chrome.rs");
    assert!(chrome.contains(r#"tr(lang, "appSubtitle")"#));
}
