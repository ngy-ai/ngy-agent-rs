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
