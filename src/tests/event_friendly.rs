//! `Task finished` 的友好展示：单字段 result 直接展示，空结果显示本地化「无」。

use crate::events::{Tone, build_friendly_event};
use crate::i18n::Lang;
use serde_json::json;

#[test]
fn task_finished_empty_result_shows_none_and_no_table() {
    for data in [
        json!({"result": ""}),
        json!({"result": null}),
        json!({"result": "  \n\t"}),
        json!({}),
    ] {
        let view = build_friendly_event("debug", "Task finished", &data, Lang::ZhCn);
        assert_eq!(view.headline, "无");
        assert!(view.fields.is_empty(), "单字段 result 不应该再套用两列表格");
        assert!(view.sections.is_empty());
        assert_eq!(view.tone, Tone::Info);
    }

    let view = build_friendly_event("debug", "Task finished", &json!({"result": ""}), Lang::En);
    assert_eq!(view.headline, "None");
}

#[test]
fn task_finished_result_is_shown_directly_without_table() {
    let view = build_friendly_event(
        "debug",
        "Task finished",
        &json!({"result": "全部完成"}),
        Lang::ZhCn,
    );
    assert_eq!(view.headline, "全部完成");
    assert!(view.fields.is_empty());
    assert!(view.sections.is_empty());

    // 运行时可能附带 trace 字段，但它们本来就不进入友好展示。
    let data = json!({
        "result": "ok",
        "trace_id": "t",
        "span_id": "s",
        "parent_span_id": "p",
    });
    let view = build_friendly_event("debug", "Task finished", &data, Lang::ZhCn);
    assert_eq!(view.headline, "ok");
    assert!(view.fields.is_empty());
    assert!(view.sections.is_empty());
}

#[test]
fn task_finished_title_match_is_case_insensitive() {
    for title in ["Task finished", "task finished", "TASK FINISHED"] {
        let view = build_friendly_event("debug", title, &json!({"result": ""}), Lang::ZhCn);
        assert_eq!(view.headline, "无");
        assert!(view.fields.is_empty());
    }
}

#[test]
fn task_finished_with_extra_fields_keeps_them_below_the_result() {
    let data = json!({"result": "ok", "duration_ms": 12});
    let view = build_friendly_event("debug", "Task finished", &data, Lang::En);
    assert_eq!(view.headline, "ok");
    assert_eq!(view.fields.len(), 1);
    assert_eq!(view.fields[0].label, "Duration");
    assert_eq!(view.fields[0].value, "12");
}

#[test]
fn other_debug_events_keep_the_generic_table() {
    let view = build_friendly_event(
        "debug",
        "ReAct finished",
        &json!({"result": "done"}),
        Lang::En,
    );
    assert_eq!(view.headline, "ReAct finished");
    assert_eq!(view.fields.len(), 1);
    assert_eq!(view.fields[0].label, "Result");
    assert_eq!(view.fields[0].value, "done");
}

#[test]
fn team_events_use_team_headlines_and_report_sections() {
    let view = build_friendly_event(
        "team",
        "Teammate tool: bob",
        &json!({
            "teammate": "bob",
            "phase": "tool",
            "step": 1,
            "name": "read_file",
            "arguments": {"file_path": "notes.txt"},
            "result": "ok",
            "is_error": false,
        }),
        Lang::En,
    );
    assert_eq!(view.tone, Tone::Success);
    assert_eq!(view.headline, "Teammate used read_file");
    assert!(
        view.fields
            .iter()
            .any(|field| field.label == "Step" && field.value == "1")
    );
    assert!(
        view.fields
            .iter()
            .any(|field| field.label == "File" && field.value == "notes.txt")
    );
    assert!(
        view.sections
            .iter()
            .any(|section| { section.title == "Teammate report" && section.text == "ok" })
    );
    assert!(!view.fields.iter().any(|field| field.label == "Phase"));

    let spawn = build_friendly_event(
        "team",
        "Teammate started: bob",
        &json!({"teammate": "bob", "phase": "spawned", "role": "reader", "brief": "Read it."}),
        Lang::ZhCn,
    );
    assert_eq!(spawn.headline, "队友已启动：bob");
    assert!(
        spawn.sections.iter().any(|section| {
            section.title == "交给队友的简报" && section.text == "Read it."
        })
    );

    let stopped = build_friendly_event(
        "team",
        "Team closed",
        &json!({"phase": "closed", "teammates": ["bob"], "still_running": []}),
        Lang::En,
    );
    assert_eq!(stopped.headline, "Team closed");
    assert_eq!(stopped.tone, Tone::Info);
}

#[test]
fn team_messages_show_typed_headlines_and_error_tone() {
    let result = build_friendly_event(
        "team",
        "Team message: bob -> lead",
        &json!({
            "from": "bob",
            "to": "lead",
            "type": "result",
            "content": "Auth is refactored.",
        }),
        Lang::En,
    );
    assert_eq!(result.tone, Tone::Success);
    assert_eq!(result.headline, "Report: bob → lead");
    assert!(result.sections.iter().any(|section| {
        section.title == "Teammate report" && section.text == "Auth is refactored."
    }));

    let error = build_friendly_event(
        "team",
        "Team message: bob -> lead",
        &json!({
            "from": "bob",
            "to": "lead",
            "type": "error",
            "content": "LLMCallError: down",
        }),
        Lang::En,
    );
    assert_eq!(error.tone, Tone::Danger);
    assert_eq!(error.headline, "Error: bob → lead");
    assert!(error.sections.iter().any(|section| {
        section.title == "Team message" && section.text == "LLMCallError: down"
    }));
}

#[test]
fn computer_events_use_the_desktop_headline_and_failure_tone() {
    let ok = build_friendly_event(
        "computer",
        "Computer: list_apps",
        &json!({"success": true, "action": "list_apps", "listing_items": 2}),
        Lang::ZhCn,
    );
    assert_eq!(ok.tone, Tone::Success);
    assert_eq!(ok.headline, "在电脑上执行了操作");

    let failed = build_friendly_event(
        "computer",
        "Computer action failed: click",
        &json!({"success": false, "action": "click", "code": "background_unavailable"}),
        Lang::En,
    );
    assert_eq!(failed.tone, Tone::Danger);
    assert_eq!(failed.headline, "The desktop action failed");
}
