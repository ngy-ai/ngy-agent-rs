//! 任务台对照源 `TaskConsole` / `TaskDetailPage` 的收尾（ADR-355）。

use crate::*;

fn normalized(source: &str) -> String {
    source.replace("\r\n", "\n")
}

/// 从一个 `impl Shell` 方法签名切到它的收尾 `    }`。
fn function_source(source: &str, signature: &str) -> String {
    let source = normalized(source);
    let start = source
        .find(signature)
        .unwrap_or_else(|| panic!("missing {signature}"));
    let rest = &source[start..];
    let end = rest
        .find("\n    }\n")
        .map(|index| index + 6)
        .unwrap_or(rest.len());
    rest[..end].to_string()
}

#[test]
fn task_list_batch_delete_is_disabled_without_a_selection() {
    let title = include_str!("../pages/tasks/task_list_title.rs");
    let delete = title
        .split("Button::new(\"task-batch-delete\")")
        .nth(1)
        .and_then(|tail| tail.split(".into_any_element()").next())
        .expect("batch delete button");
    assert!(
        delete.contains(".disabled(self.selected_task_ids.is_empty())"),
        "批量删除按钮在未勾选时必须禁用，与源 disabled={{selectedCount === 0}} 一致"
    );
    let actions = include_str!("../pages/tasks/actions.rs");
    assert!(actions.contains("if !self.selected_task_ids.is_empty() {"));
}

#[test]
fn composer_send_gate_matches_source_limit_and_shortcut() {
    use crate::pages::tasks::composer::composer_prompt_state;

    let blank = composer_prompt_state(" \n\t ");
    assert!(blank.send_disabled);
    assert!(!blank.too_long);
    assert_eq!(blank.chars, 4);

    let limit = agent_rs::history::MAX_MESSAGE_CHARS;
    let at_limit = composer_prompt_state(&"a".repeat(limit));
    assert!(!at_limit.too_long);
    assert!(!at_limit.send_disabled);
    assert_eq!(at_limit.chars, limit);

    let over = composer_prompt_state(&"a".repeat(limit + 1));
    assert!(over.too_long);
    assert!(over.send_disabled);
    assert_eq!(over.chars, limit + 1);

    let composer = include_str!("../pages/tasks/composer.rs");
    for needle in [
        "composer_prompt_state(&self.composer_prompt(cx).0)",
        ".disabled(disabled)",
        "taskFormQueryTooLong",
        "agent_rs::history::MAX_MESSAGE_CHARS",
        "header_right = header_right.child(self.permission_dropdown(weak.clone()));",
        ".child(self.agent_dropdown(weak.clone()))",
    ] {
        assert!(composer.contains(needle), "composer.rs missing {needle}");
    }
    let runtime = include_str!("../pages/tasks/runtime.rs");
    assert!(runtime.contains("composer_prompt_state(&query).send_disabled"));

    let mention = include_str!("../pages/tasks/composer_mention.rs");
    for needle in [
        "pub(crate) fn handle_composer_key",
        "modifiers.control || modifiers.platform",
        "self.send_composer(window, cx);",
    ] {
        assert!(
            mention.contains(needle),
            "composer_mention.rs missing {needle}"
        );
    }
    for construct in [
        include_str!("../shell/construct.rs"),
        include_str!("../shell/construct_empty.rs"),
    ] {
        assert!(
            construct.contains("this.handle_composer_key(&event.keystroke, window, cx)"),
            "两个构造入口都要把 Ctrl/Cmd+Enter 交给输入区"
        );
    }
}

#[test]
fn agent_picker_uses_translated_names_and_offers_create_agent() {
    let pickers = include_str!("../pages/tasks/composer_pickers.rs");
    let agent = function_source(pickers, "pub(crate) fn agent_dropdown(");
    for needle in [
        "agent_display_name(agent, lang)",
        "agent_icon_name(agent_icon_key(agent))",
        "agentCreateOption",
        "navigate_to(Page::Agents)",
        "open_agent_create(window, cx)",
    ] {
        assert!(agent.contains(needle), "agent_dropdown missing {needle}");
    }
    let effective = function_source(pickers, "fn effective_agent_name(");
    assert!(
        effective.contains("agent_display_name(agent, self.lang)"),
        "收起按钮里的内置智能体也要走译名"
    );
}

#[test]
fn event_log_empty_state_and_footer_match_source() {
    for source in [
        include_str!("../pages/tasks/events.rs"),
        include_str!("../task_window.rs"),
    ] {
        assert!(source.contains("taskEventsNoRecords"));
        assert!(!source.contains("guiRoundNoEvents"));
    }
    let toolbar = include_str!("../pages/tasks/event_toolbar.rs");
    let footer = function_source(toolbar, "pub(crate) fn event_log_footer(");
    for needle in [
        "events-load-more",
        ".disabled(!has_more)",
        "eventsNoMore",
        "eventsLoadMore",
    ] {
        assert!(footer.contains(needle), "event_log_footer missing {needle}");
    }
}

#[test]
fn friendly_event_shows_source_empty_details_and_empty_scalar() {
    use crate::events::{FriendlyEvent, Section, SectionKind, Tone, build_friendly_event};
    use crate::pages::tasks::event_detail_render::friendly_has_body;

    let view = build_friendly_event(
        "generic",
        "Generic",
        &serde_json::json!({"description": ""}),
        Lang::En,
    );
    assert_eq!(view.fields.len(), 1);
    assert_eq!(view.fields[0].value, "—");

    let empty = FriendlyEvent {
        tone: Tone::Info,
        headline: "Headline".to_string(),
        fields: Vec::new(),
        sections: Vec::new(),
        empty_text: "This record has no details to show.".to_string(),
    };
    assert!(!friendly_has_body(&empty));

    let thinking = FriendlyEvent {
        sections: vec![Section {
            kind: SectionKind::Thinking,
            title: "Thinking".to_string(),
            text: "trace".to_string(),
            mono: false,
            meta: String::new(),
            rows: Vec::new(),
            items: Vec::new(),
        }],
        ..empty.clone()
    };
    assert!(
        !friendly_has_body(&thinking),
        "友好展示过滤深度思考；只剩思考时仍应显示 noDetails"
    );

    let text = FriendlyEvent {
        sections: vec![Section {
            kind: SectionKind::Text,
            title: "Result".to_string(),
            text: "done".to_string(),
            mono: false,
            meta: String::new(),
            rows: Vec::new(),
            items: Vec::new(),
        }],
        ..empty
    };
    assert!(friendly_has_body(&text));

    let render = include_str!("../pages/tasks/event_detail_render.rs");
    assert!(render.contains("friendly_has_body(view)"));
    assert!(render.contains("view.empty_text"));
}

#[test]
fn event_fullscreen_header_keeps_category_and_time() {
    let detail = include_str!("../pages/tasks/event_detail.rs");
    let header = function_source(detail, "pub(crate) fn event_fullscreen_modal(");
    for needle in [
        "event_category_badge(theme, &event.category)",
        "clock_of(&event.timestamp)",
        "event-fullscreen-close",
    ] {
        assert!(
            header.contains(needle),
            "event fullscreen header missing {needle}"
        );
    }
}
