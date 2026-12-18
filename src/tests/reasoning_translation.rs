//! 任务深度思考翻译的窗口侧纯规则（ADR-234）：界面六档语言都是可翻译
//! locale、译文作用域跟着任务与语言走、点击结束后的提示句按延后 / 成功 / 无内容优先。

use crate::pages::tasks::translation::{
    TranslationNoticeLevel, translation_finish_notice_key, translation_notice_level,
    translation_scope_matches,
};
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

/// 翻译按钮从事件日志工具栏移到任务面板标题栏（ADR-250）：位于全屏按钮左侧，
/// 有事件时在两个页签都显示；内联与全屏层用各自的 scope 区分 ElementId。
#[test]
fn translation_button_sits_in_the_task_panel_header_before_fullscreen() {
    let events = include_str!("../pages/tasks/events.rs");
    let header = events
        .split("fn task_panel_header(")
        .nth(1)
        .and_then(|tail| tail.split("fn task_console_body(").next())
        .expect("task_panel_header source");
    let translate_at = header
        .find("self.reasoning_translation_button(weak.clone(), scope)")
        .expect("标题栏必须渲染翻译按钮");
    let fullscreen_at = header
        .find("{scope}-task-fullscreen")
        .expect("非全屏标题栏保留全屏按钮");
    assert!(translate_at < fullscreen_at, "翻译按钮要排在全屏按钮左侧");
    assert!(
        header.contains(".child(div().flex_1().min_w(px(0.)))"),
        "去掉标题栏提示槽后仍要用弹性占位把按钮组推到行尾"
    );
    assert!(
        !header.contains("reasoning_translation_alert")
            && !header.contains("reasoning_translation_notice"),
        "翻译状态提示不再留在标题栏"
    );
    assert!(events.contains("self.task_panel_header(weak.clone(), \"inline\")"));
    assert!(events.contains("self.task_panel_header(weak.clone(), \"fullscreen\")"));

    let body = events
        .split("fn task_console_body(")
        .nth(1)
        .and_then(|tail| tail.split("fn task_console_tabs(").next())
        .expect("task_console_body source");
    assert!(
        !body.contains("reasoning_translation_toolbar"),
        "日志正文顶部不再保留旧的翻译工具栏"
    );

    let translation = include_str!("../pages/tasks/translation.rs");
    assert!(translation.contains("\"{scope}-task-translate-reasoning\""));
    assert!(translation.contains(".disabled(translating)"));
    assert!(translation.contains("IconName::Languages"));
    assert!(translation.contains("this.translate_selected_reasoning(cx);"));
}

#[test]
fn translation_notice_alert_uses_variant_for_state() {
    assert_eq!(
        translation_notice_level("eventsTranslateStarted"),
        TranslationNoticeLevel::Info
    );
    assert_eq!(
        translation_notice_level("eventsTranslateWorking"),
        TranslationNoticeLevel::Info
    );
    assert_eq!(
        translation_notice_level("eventsTranslateDone"),
        TranslationNoticeLevel::Success
    );
    assert_eq!(
        translation_notice_level("eventsTranslateEmpty"),
        TranslationNoticeLevel::Info
    );
    assert_eq!(
        translation_notice_level("eventsTranslateDeferred"),
        TranslationNoticeLevel::Warning
    );
}

/// 点击翻译后的提示信息用 gpui-kit Alert 放在内容区顶部（ADR-253）：
/// 内联面板在标题栏之下、待办 / 任务详情之上；全屏层在标题栏之下、
/// 可滚动正文之外，滚到日志末尾时仍能看到；两层用各自 scope 防 ElementId 串扰。
#[test]
fn translation_notice_alert_sits_at_the_top_of_the_panel_content() {
    let events = include_str!("../pages/tasks/events.rs");
    let panel = events
        .split("pub(crate) fn task_detail_panel(")
        .nth(1)
        .and_then(|tail| tail.split("/// 面板标题栏").next())
        .expect("task_detail_panel source");
    let header_at = panel
        .find("self.task_panel_header(weak.clone(), \"inline\")")
        .expect("内联标题栏");
    let alert_at = panel
        .find("self.reasoning_translation_alert(\"inline\")")
        .expect("内联内容顶部必须渲染翻译 Alert");
    let todo_at = panel.find("self.todo_panel(").expect("待办面板");
    assert!(
        header_at < alert_at && alert_at < todo_at,
        "翻译提示要位于标题栏之下、内容顶部"
    );

    let fullscreen = events
        .split("pub(crate) fn task_panel_fullscreen_modal(")
        .nth(1)
        .and_then(|tail| tail.split("pub(crate) fn event_card(").next())
        .expect("fullscreen source");
    let alert_at = fullscreen
        .find("self.reasoning_translation_alert(\"fullscreen\")")
        .expect("全屏内容顶部必须渲染翻译 Alert");
    let body_at = fullscreen
        .find("\"task-panel-fullscreen-body\"")
        .expect("全屏滚动正文");
    assert!(
        alert_at < body_at,
        "全屏翻译提示放在可滚动正文之外、标题栏之下"
    );

    let translation = include_str!("../pages/tasks/translation.rs");
    assert!(translation.contains("use gpui_kit::component::alert::Alert;"));
    assert!(translation.contains("Alert::info(id, message)"));
    assert!(translation.contains("Alert::success(id, message)"));
    assert!(translation.contains("Alert::warning(id, message)"));
    assert!(translation.contains("alert.small().into_any_element()"));
    assert!(translation.contains("\"{scope}-task-translate-reasoning-alert\""));
    assert!(!translation.contains("fn reasoning_translation_notice"));
}
