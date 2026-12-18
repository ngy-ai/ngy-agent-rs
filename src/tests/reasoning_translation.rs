//! 任务深度思考翻译的窗口侧纯规则（ADR-234）：界面六档语言都是可翻译
//! locale、译文作用域跟着任务与语言走、点击结束后的提示句按延后 / 成功 / 无内容优先。

use crate::pages::tasks::translation::{translation_finish_notice_key, translation_scope_matches};
use crate::*;

#[test]
fn every_console_language_is_a_supported_translation_locale() {
    for lang in i18n::LOCALES {
        assert!(
            agent_rs::reasoning_translate::is_supported_locale(lang.code()),
            "{} is not a translation locale",
            lang.code()
        );
    }
    assert_eq!(
        agent_rs::reasoning_translate::language_for("zh-CN"),
        Some("Simplified Chinese")
    );
    assert_eq!(
        agent_rs::reasoning_translate::language_for("zh-TW"),
        Some("Traditional Chinese")
    );
    assert_eq!(
        agent_rs::reasoning_translate::language_for("en"),
        Some("English")
    );
}

#[test]
fn translations_only_show_for_the_selected_task_and_language() {
    assert!(translation_scope_matches(
        Some("t-1"),
        "t-1",
        "zh-CN",
        "zh-CN"
    ));
    // 切任务或切语言后旧译文不能顶在新日志上。
    assert!(!translation_scope_matches(
        Some("t-2"),
        "t-1",
        "zh-CN",
        "zh-CN"
    ));
    assert!(!translation_scope_matches(
        Some("t-1"),
        "t-1",
        "zh-CN",
        "en"
    ));
    assert!(!translation_scope_matches(None, "t-1", "zh-CN", "zh-CN"));
}

#[test]
fn manual_finish_notice_prefers_deferred_over_done_and_empty() {
    assert_eq!(
        translation_finish_notice_key(0, 2),
        "eventsTranslateDeferred"
    );
    assert_eq!(
        translation_finish_notice_key(3, 1),
        "eventsTranslateDeferred"
    );
    assert_eq!(translation_finish_notice_key(2, 0), "eventsTranslateDone");
    assert_eq!(translation_finish_notice_key(0, 0), "eventsTranslateEmpty");
}
