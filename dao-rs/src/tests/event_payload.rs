//! The detail panel's payload: `getRawEventPayload` + `safeStringify` from
//! `EventDetail.jsx`, ported as `event_payload`. The extraction precedence is
//! key *presence*, not truthiness — a `null` answer still beats the raw one.

use crate::{Store, event_payload};

/// The precedence each category picks, and that a `null` value still wins.
#[test]
fn each_category_picks_the_same_key_the_source_does() {
    // llm_request: raw_request first, then request_payload.
    let request = r#"{"raw_request": {"a": 1}, "request_payload": {"a": 2}}"#;
    assert_eq!(event_payload("llm_request", request), "{\n  \"a\": 1\n}");
    let request = r#"{"request_payload": {"a": 2}}"#;
    assert_eq!(event_payload("llm_request", request), "{\n  \"a\": 2\n}");

    // llm_response: response first, then raw_response, then response_payload.
    let response =
        r#"{"response": {"a": 1}, "raw_response": {"a": 2}, "response_payload": {"a": 3}}"#;
    assert_eq!(event_payload("llm_response", response), "{\n  \"a\": 1\n}");
    let response = r#"{"raw_response": {"a": 2}, "response_payload": {"a": 3}}"#;
    assert_eq!(event_payload("llm_response", response), "{\n  \"a\": 2\n}");
    let response = r#"{"response_payload": {"a": 3}}"#;
    assert_eq!(event_payload("llm_response", response), "{\n  \"a\": 3\n}");

    // A key present with `null` is still the one chosen.
    let response = r#"{"response": null, "raw_response": {"a": 2}}"#;
    assert_eq!(event_payload("llm_response", response), "null");
}

/// Any other category shows the whole object; the extraction never runs.
#[test]
fn other_categories_keep_the_whole_object() {
    let tool = r#"{"name": "exec_command", "ok": true}"#;
    assert_eq!(
        event_payload("tool_call", tool),
        "{\n  \"name\": \"exec_command\",\n  \"ok\": true\n}"
    );
    // The category comparison is case-insensitive and ignores casing of the key list.
    assert_eq!(
        event_payload("LLM_REQUEST", r#"{"raw_request": {"x": 1}}"#),
        "{\n  \"x\": 1\n}"
    );
}

/// Data that is not JSON is shown as it is, not pretty-printed (the source's
/// `safeStringify` returns the string when it cannot parse).
#[test]
fn unparsable_data_is_shown_verbatim() {
    assert_eq!(event_payload("tool_call", "not json"), "not json");
}

/// `safeStringify` parses a string payload once more: encoded JSON becomes
/// pretty JSON, while a plain string stays unquoted.
#[test]
fn string_payloads_follow_safe_stringify() {
    let encoded = r#"{"raw_request": "{\"a\": 1}"}"#;
    assert_eq!(event_payload("llm_request", encoded), "{\n  \"a\": 1\n}");
    let plain = r#"{"raw_request": "not json"}"#;
    assert_eq!(event_payload("llm_request", plain), "not json");
    // The whole `data` column can be a JSON string literal too.
    assert_eq!(
        event_payload("tool_call", "\"{\\\"a\\\": 1}\""),
        "{\n  \"a\": 1\n}"
    );
    assert_eq!(event_payload("tool_call", "\"plain\""), "plain");
}

/// Reading one event's `data` column on demand, and `None` for a missing id.
#[test]
fn get_event_data_reads_the_one_payload() {
    let directory = std::env::temp_dir().join(format!("ngy-event-data-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).expect("temp dir");
    let path = directory.join("monitor_tasks.db");
    let store = Store::open(&path).expect("write connection");
    store
        .conn
        .execute_batch(
            "CREATE TABLE events (
                event_id TEXT PRIMARY KEY, task_id TEXT NOT NULL, timestamp TEXT NOT NULL,
                category TEXT NOT NULL, title TEXT NOT NULL, source TEXT NOT NULL,
                data TEXT NOT NULL, collapsed INTEGER NOT NULL DEFAULT 1
             );
             INSERT INTO events VALUES ('e1', 't1', '2026-12-14T00:00:00Z', 'tool_call',
                'ran', 'tool', '{\"ok\": true}', 1);",
        )
        .expect("schema and row");
    assert_eq!(
        store.get_event_data("e1").expect("read").as_deref(),
        Some(r#"{"ok": true}"#)
    );
    assert_eq!(store.get_event_data("missing").expect("read"), None);
    drop(store);
    let _ = std::fs::remove_dir_all(&directory);
}
