//! The memory write routes, judged against the Python routes themselves.
//!
//! The source has three layers that refuse a request — pydantic (422), the route's own
//! sentences (400 / 409 / 404), and SQLite — and each case in the fixture is one run of
//! the real coroutine, so a case that passes here is one where the port refuses for the
//! same reason at the same layer. Identity is compared as booleans (`same_id`,
//! `created_at_kept`): the ids are `secrets.token_hex(8)` and cannot match.
use super::*;
use std::path::PathBuf;

const SCHEMA: &str = "
    CREATE TABLE memories (
        memory_id TEXT PRIMARY KEY,
        name TEXT NOT NULL UNIQUE,
        type TEXT NOT NULL,
        description TEXT NOT NULL,
        body TEXT NOT NULL,
        source_task_id TEXT NOT NULL DEFAULT '',
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL
    );
    CREATE TABLE settings (
        key TEXT PRIMARY KEY,
        value TEXT NOT NULL,
        updated_at TEXT NOT NULL
    );
";

fn fixture() -> serde_json::Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join("memory_write.json");
    let text = std::fs::read_to_string(path).expect("fixtures/memory_write.json is readable");
    serde_json::from_str(&text).expect("fixture is JSON")
}

fn store() -> Store {
    let conn = rusqlite::Connection::open_in_memory().expect("in-memory database");
    conn.execute_batch(SCHEMA).expect("schema");
    Store { conn, path: None }
}

fn text_of(value: &serde_json::Value, key: &str) -> String {
    value
        .get(key)
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .to_string()
}

/// The notes a case starts from, saved through the same path the route uses.
fn seed(store: &Store, rows: &serde_json::Value) -> Vec<Memory> {
    rows.as_array()
        .expect("start")
        .iter()
        .map(|row| {
            store
                .create_memory(MemoryInput {
                    name: text_of(row, "name"),
                    kind: if row.get("type").is_some() {
                        text_of(row, "type")
                    } else {
                        "project".to_string()
                    },
                    description: text_of(row, "description"),
                    body: if row.get("body").is_some() {
                        text_of(row, "body")
                    } else {
                        "正文".to_string()
                    },
                })
                .expect("seeded note")
        })
        .collect()
}

/// The 200 filler notes the ceiling cases start from, in one statement each.
fn seed_filler(store: &Store, count: i64) {
    let now = "2026-12-11T04:00:00.000000+00:00";
    for index in 0..count {
        store
            .conn
            .execute(
                "INSERT INTO memories (memory_id, name, type, description, body,
                    source_task_id, created_at, updated_at)
                 VALUES (?1, ?2, 'project', ?3, '填充正文', '', ?4, ?4)",
                rusqlite::params![
                    format!("{index:016x}"),
                    format!("filler-{index:03}"),
                    format!("填充记忆 {index}"),
                    now
                ],
            )
            .expect("filler row");
    }
}

/// One stored note, reduced to the fields the fixture records.
fn row_json(memory: &Memory, fields: &[String]) -> serde_json::Value {
    let value = serde_json::to_value(memory).expect("memory serialises");
    let mut recorded = serde_json::Map::new();
    for field in fields {
        recorded.insert(field.clone(), value[field].clone());
    }
    serde_json::Value::Object(recorded)
}

/// The library after the case: a count, plus every row when it is small enough to
/// look at and the one row the case was about when it is not.
fn store_shape(store: &Store, fields: &[String], focus: Option<&str>) -> serde_json::Value {
    let stored = store.list_memories().expect("list");
    let mut shape = serde_json::Map::new();
    shape.insert("count".to_string(), serde_json::json!(stored.len() as i64));
    if stored.len() <= 6 {
        let rows: Vec<serde_json::Value> = stored
            .iter()
            .map(|memory| row_json(memory, fields))
            .collect();
        shape.insert("rows".to_string(), serde_json::Value::Array(rows));
    } else if let Some(focus) = focus {
        let found = stored.iter().find(|memory| memory.name == focus);
        shape.insert(
            "focus".to_string(),
            found
                .map(|memory| row_json(memory, fields))
                .unwrap_or(serde_json::Value::Null),
        );
    }
    serde_json::Value::Object(shape)
}

fn input_from(payload: &serde_json::Value) -> MemoryInput {
    MemoryInput {
        name: text_of(payload, "name"),
        kind: text_of(payload, "type"),
        description: text_of(payload, "description"),
        body: text_of(payload, "body"),
    }
}

/// `MemoryUpdateRequest` as the route sees it: a missing key and a null key are the
/// same thing (`exclude_unset` then drop the nulls), a present value is a value.
fn patch_from(payload: &serde_json::Value) -> MemoryPatch {
    let field = |key: &str| {
        payload
            .get(key)
            .and_then(serde_json::Value::as_str)
            .map(str::to_string)
    };
    MemoryPatch {
        name: field("name"),
        kind: field("type"),
        description: field("description"),
        body: field("body"),
    }
}

/// The field a 422 named, in the fixture's spelling (`type`, not `kind`).
fn refused_field(field: &'static str) -> serde_json::Value {
    serde_json::json!([field])
}

fn assert_refusal(label: &str, error: &MemoryWriteError, expected: &serde_json::Value) {
    assert_eq!(
        i64::from(error.status()),
        expected["status"].as_i64().unwrap_or(0),
        "{label}: status"
    );
    if error.status() == 422 {
        assert_eq!(
            refused_field(match error {
                MemoryWriteError::Invalid(field) => field,
                other => panic!("{label}: expected a 422, got {other:?}"),
            }),
            expected["fields"],
            "{label}: refused field"
        );
    } else {
        assert_eq!(
            error.detail(),
            expected["detail"].as_str().unwrap_or(""),
            "{label}: detail"
        );
    }
}

fn identity(memory: &Memory, before: Option<&Memory>) -> (Option<bool>, Option<bool>) {
    match before {
        None => (None, None),
        Some(before) => (
            Some(memory.memory_id == before.memory_id),
            Some(memory.created_at == before.created_at),
        ),
    }
}

#[test]
fn tool_upsert_preserves_identity_and_records_the_source_task() {
    let store = store();
    let first = store
        .upsert_memory(MemoryUpsert {
            name: "user-prefers-tabs".to_string(),
            kind: "user".to_string(),
            description: "User prefers tabs".to_string(),
            body: "Use tabs.".to_string(),
            source_task_id: "task-1".to_string(),
        })
        .expect("first save");
    assert_eq!(first.source_task_id, "task-1");
    let second = store
        .upsert_memory(MemoryUpsert {
            name: "user-prefers-tabs".to_string(),
            kind: "project".to_string(),
            description: "Updated line".to_string(),
            body: "Use tabs everywhere.".to_string(),
            source_task_id: "task-2".to_string(),
        })
        .expect("replace");
    assert_eq!(second.memory_id, first.memory_id);
    assert_eq!(second.created_at, first.created_at);
    assert_eq!(second.source_task_id, "task-2");
    assert_eq!(second.kind, "project");
    assert_eq!(second.description, "Updated line");
    assert_eq!(store.list_memories().expect("list").len(), 1);
}

#[test]
fn memory_writes_match_the_routes() {
    let data = fixture();
    let fields: Vec<String> = data["fields"]
        .as_array()
        .expect("fields")
        .iter()
        .map(|field| field.as_str().unwrap_or("").to_string())
        .collect();
    let mut checked = 0;
    for case in data["cases"].as_array().expect("cases") {
        let label = case["label"].as_str().unwrap_or("");
        let store = store();
        let seeded = seed(&store, &case["start"]);
        let filler = case["filler"].as_i64().unwrap_or(0);
        if filler > 0 {
            seed_filler(&store, filler);
        }
        let expected = &case["expected"];
        let focus = case["focus"].as_str();
        let payload = &case["payload"];

        match case["op"].as_str().unwrap_or("") {
            "create" => match store.create_memory(input_from(payload)) {
                Ok(memory) => {
                    assert!(
                        expected["ok"].as_bool().unwrap_or(false),
                        "{label}: unexpected success"
                    );
                    assert_eq!(
                        row_json(&memory, &fields),
                        expected["value"],
                        "{label}: response"
                    );
                    let (same_id, kept) = identity(&memory, seeded.first());
                    if let Some(expected_same) = expected["same_id_as_seeded"].as_bool() {
                        assert_eq!(same_id, Some(expected_same), "{label}: id kept");
                    }
                    if let Some(expected_kept) = expected["created_at_kept"].as_bool() {
                        assert_eq!(kept, Some(expected_kept), "{label}: created_at kept");
                    }
                }
                Err(error) => {
                    assert!(
                        !expected["ok"].as_bool().unwrap_or(true),
                        "{label}: unexpected refusal: {error}"
                    );
                    assert_refusal(label, &error, expected);
                }
            },
            "update" | "update_missing" => {
                let memory_id = if case["op"] == "update_missing" {
                    "missing-memory-id".to_string()
                } else {
                    seeded
                        .first()
                        .map(|current| current.memory_id.clone())
                        .expect("an update case starts from a note")
                };
                match store.update_memory(&memory_id, patch_from(payload)) {
                    Ok(memory) => {
                        assert!(
                            expected["ok"].as_bool().unwrap_or(false),
                            "{label}: unexpected success"
                        );
                        assert_eq!(
                            row_json(&memory, &fields),
                            expected["value"],
                            "{label}: response"
                        );
                        let (same_id, kept) = identity(&memory, seeded.first());
                        assert_eq!(same_id, Some(true), "{label}: id kept");
                        assert_eq!(kept, Some(true), "{label}: created_at kept");
                    }
                    Err(error) => {
                        assert!(
                            !expected["ok"].as_bool().unwrap_or(true),
                            "{label}: unexpected refusal: {error}"
                        );
                        assert_refusal(label, &error, expected);
                    }
                }
            }
            "delete" | "delete_missing" => {
                let memory_id = if case["op"] == "delete_missing" {
                    "missing-memory-id".to_string()
                } else {
                    seeded
                        .first()
                        .map(|current| current.memory_id.clone())
                        .expect("a delete case starts from a note")
                };
                for round in ["first", "second"] {
                    let outcome = match store.delete_memory(&memory_id) {
                        Ok(true) => serde_json::json!({
                            "ok": true, "status": 200, "deleted": true
                        }),
                        Ok(false) => serde_json::json!({
                            "ok": false, "status": 404, "detail": "Memory not found."
                        }),
                        Err(error) => panic!("{label}: delete failed: {error}"),
                    };
                    assert_eq!(outcome, expected[round], "{label}: {round} delete");
                }
            }
            "batch" => {
                let ids: Vec<String> = seeded
                    .iter()
                    .map(|memory| memory.memory_id.clone())
                    .collect();
                let requested: Vec<String> = match payload.get("body") {
                    Some(body) => body
                        .get("memory_ids")
                        .and_then(serde_json::Value::as_array)
                        .map(|ids| {
                            ids.iter()
                                .filter_map(serde_json::Value::as_str)
                                .map(str::to_string)
                                .collect()
                        })
                        .unwrap_or_default(),
                    None => {
                        let take = payload["take"].as_u64().unwrap_or(0) as usize;
                        let mut requested: Vec<String> = ids.iter().take(take).cloned().collect();
                        for extra in payload["extra"].as_array().unwrap_or(&Vec::new()) {
                            requested.push(extra.as_str().unwrap_or("").to_string());
                        }
                        requested
                    }
                };
                let deleted = store.delete_memories(&requested).expect("batch delete");
                assert_eq!(
                    expected["deleted"].as_u64(),
                    Some(deleted as u64),
                    "{label}: deleted count"
                );
            }
            "config" => {
                let enabled = match payload.get("enabled") {
                    None => true,
                    Some(serde_json::Value::Bool(flag)) => *flag,
                    // pydantic's lax mode: "no" and "yes" are booleans.
                    Some(serde_json::Value::String(text)) => !matches!(
                        text.to_ascii_lowercase().as_str(),
                        "0" | "off" | "f" | "false" | "n" | "no"
                    ),
                    Some(other) => panic!("{label}: unexpected enabled {other:?}"),
                };
                let auto_extract = payload
                    .get("auto_extract")
                    .and_then(serde_json::Value::as_bool)
                    .unwrap_or(true);
                let chars = match payload.get("max_prompt_chars") {
                    None => DEFAULT_MAX_PROMPT_CHARS,
                    Some(serde_json::Value::Number(number)) => number.as_i64().expect("integer"),
                    Some(serde_json::Value::String(text)) => text.parse().expect("integer"),
                    Some(other) => panic!("{label}: unexpected chars {other:?}"),
                };
                match store.set_memory_config(enabled, auto_extract, chars) {
                    Ok(config) => {
                        assert!(
                            expected["ok"].as_bool().unwrap_or(false),
                            "{label}: unexpected success"
                        );
                        let reloaded = serde_json::json!({
                            "enabled": config.enabled,
                            "auto_extract": config.auto_extract,
                            "max_prompt_chars": config.max_prompt_chars,
                            "source": config.source,
                        });
                        assert_eq!(reloaded, expected["reloaded"], "{label}: re-read");
                        assert_eq!(
                            config.total,
                            expected["response"]["total"].as_i64().unwrap_or(-1),
                            "{label}: total"
                        );
                        let stored: String = store
                            .conn
                            .query_row(
                                "SELECT value FROM settings WHERE key = 'memory_config'",
                                [],
                                |row| row.get(0),
                            )
                            .expect("settings row");
                        assert_eq!(stored, expected["stored"], "{label}: stored text");
                    }
                    Err(error) => {
                        assert!(
                            !expected["ok"].as_bool().unwrap_or(true),
                            "{label}: unexpected refusal: {error}"
                        );
                        assert_refusal(label, &error, expected);
                    }
                }
            }
            other => panic!("{label}: unknown op {other}"),
        }

        assert_eq!(
            store_shape(&store, &fields, focus),
            expected["store"],
            "{label}: library after the case"
        );
        checked += 1;
    }
    assert_eq!(checked, 49, "every fixture case ran");
}

/// The direction of the two conversions the page depends on, in isolation: a slug
/// keeps Chinese and folds everything else, and a stored 0 in the switches is read
/// as "unset" rather than as "no memories in the prompt".
#[test]
fn slug_and_prompt_floor_keep_their_source_shape() {
    assert_eq!(memory_slug("  Release Notes: v2!  "), "release-notes-v2");
    assert_eq!(memory_slug("项目偏好：用中文"), "项目偏好-用中文");
    assert_eq!(memory_slug("---abc---"), "abc");
    assert_eq!(memory_slug("---"), "");
    assert_eq!(memory_slug(&"a".repeat(60)), "a".repeat(MAX_NAME_CHARS));
    assert_eq!(one_line("  a \n b    c "), "a b c");
}
