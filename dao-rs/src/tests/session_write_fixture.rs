//! `fixtures/session_write.json`: session rename and delete routes replayed
//! against the SQL in `session_write.rs`.

use super::*;
use crate::{MAX_SESSION_NAME_CHARS, SessionWriteError};
use std::path::PathBuf;

const SCHEMA: &str = "
    CREATE TABLE sessions (
        session_id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        workspace_id TEXT,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL
    );
    CREATE TABLE tasks (
        task_id TEXT PRIMARY KEY,
        query TEXT NOT NULL,
        name TEXT NOT NULL DEFAULT '',
        provider TEXT NOT NULL,
        status TEXT NOT NULL,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL,
        session_id TEXT,
        model_id TEXT,
        agent_id TEXT NOT NULL DEFAULT 'build',
        result TEXT
    );
    CREATE TABLE events (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        event_id TEXT UNIQUE NOT NULL,
        task_id TEXT NOT NULL REFERENCES tasks(task_id) ON DELETE CASCADE,
        timestamp TEXT NOT NULL,
        category TEXT NOT NULL,
        title TEXT NOT NULL,
        source TEXT NOT NULL,
        data TEXT NOT NULL,
        collapsed INTEGER NOT NULL DEFAULT 1
    );
    CREATE TABLE session_todos (
        session_id TEXT PRIMARY KEY,
        items TEXT NOT NULL,
        task_id TEXT NOT NULL DEFAULT '',
        updated_at TEXT NOT NULL
    );
";

fn fixture() -> serde_json::Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join("session_write.json");
    let text = std::fs::read_to_string(path).expect("session_write.json is readable");
    serde_json::from_str(&text).expect("session_write.json is valid JSON")
}

fn seeded_store(single: bool) -> Store {
    let conn = rusqlite::Connection::open_in_memory().expect("in-memory database");
    conn.execute_batch(SCHEMA).expect("schema");
    let store = Store { conn, path: None };
    let now = "2026-12-14T00:00:00+00:00";
    // The Python store bootstraps one default session; the fixture counts it.
    store
        .conn
        .execute(
            "INSERT INTO sessions (session_id, name, workspace_id, created_at, updated_at)
             VALUES ('s-default', 'Default', NULL, ?1, ?1)",
            [now],
        )
        .expect("default session");
    for (id, name) in [("s-seed", "Seed session"), ("s-other", "Other session")] {
        store
            .conn
            .execute(
                "INSERT INTO sessions (session_id, name, workspace_id, created_at, updated_at)
                 VALUES (?1, ?2, NULL, ?3, ?3)",
                rusqlite::params![id, name, now],
            )
            .expect("session");
        store
            .conn
            .execute(
                "INSERT INTO tasks (task_id, query, provider, status, created_at, updated_at, session_id)
                 VALUES (?1, 'turn', 'openai', 'success', ?2, ?2, ?3)",
                rusqlite::params![format!("t-{id}"), now, id],
            )
            .expect("task");
        store
            .conn
            .execute(
                "INSERT INTO events (event_id, task_id, timestamp, category, title, source, data)
                 VALUES (?1, ?2, ?3, 'user_message', 'title', 'web', '{}')",
                rusqlite::params![format!("e-{id}"), format!("t-{id}"), now],
            )
            .expect("event");
        store
            .conn
            .execute(
                "INSERT INTO session_todos (session_id, items, task_id, updated_at)
                 VALUES (?1, '[]', ?2, ?3)",
                rusqlite::params![id, format!("t-{id}"), now],
            )
            .expect("todos");
    }
    if single {
        store
            .conn
            .execute_batch(
                "DELETE FROM events WHERE task_id NOT IN (SELECT task_id FROM tasks WHERE session_id = 's-seed');
                 DELETE FROM tasks WHERE session_id != 's-seed';
                 DELETE FROM session_todos WHERE session_id != 's-seed';
                 DELETE FROM sessions WHERE session_id != 's-seed';",
            )
            .expect("trim to one");
    }
    store
}

fn counts(store: &Store, session_id: &str) -> serde_json::Value {
    let one = |sql: &str| -> i64 {
        store
            .conn
            .query_row(sql, [], |row| row.get(0))
            .expect("count")
    };
    let sessions = one("SELECT COUNT(*) FROM sessions");
    let tasks: i64 = store
        .conn
        .query_row(
            "SELECT COUNT(*) FROM tasks WHERE session_id = ?1",
            [session_id],
            |row| row.get(0),
        )
        .expect("count");
    let other_tasks: i64 = store
        .conn
        .query_row(
            "SELECT COUNT(*) FROM tasks WHERE session_id != ?1",
            [session_id],
            |row| row.get(0),
        )
        .expect("count");
    let events: i64 = store
        .conn
        .query_row(
            "SELECT COUNT(*) FROM events WHERE task_id IN (SELECT task_id FROM tasks WHERE session_id = ?1)",
            [session_id],
            |row| row.get(0),
        )
        .expect("count");
    let todos: i64 = store
        .conn
        .query_row(
            "SELECT COUNT(*) FROM session_todos WHERE session_id = ?1",
            [session_id],
            |row| row.get(0),
        )
        .expect("count");
    serde_json::json!({
        "sessions": sessions,
        "tasks_of_session": tasks,
        "other_tasks": other_tasks,
        "events_of_session": events,
        "todos_of_session": todos,
    })
}

#[test]
fn session_writes_match_the_routes() {
    let fixture = fixture();
    let cases = fixture["cases"].as_array().expect("cases");
    assert_eq!(cases.len(), 14);
    assert!(
        fixture["fields"]
            .as_array()
            .expect("fields")
            .contains(&serde_json::json!("session_id"))
    );
    for case in cases {
        let label = case["label"].as_str().expect("label");
        let op = case["op"].as_str().expect("op");
        let expected = &case["expected"];
        let target = case["target"].as_str().expect("target");
        let session_id = match target {
            "seed" => "s-seed",
            "other" => "s-other",
            _ => "missing-id",
        };
        let store = seeded_store(case["single"].as_bool().unwrap_or(false));
        assert_eq!(
            counts(&store, session_id),
            expected["before_counts"],
            "{label}: before counts"
        );
        let result: Result<Option<Session>, SessionWriteError> = match op {
            "rename" => {
                let raw = case["payload"]
                    .get("name")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("");
                store.rename_session(session_id, raw).map(Some)
            }
            "delete" => store.delete_session(session_id).map(|_| None),
            other => panic!("unknown op {other}"),
        };
        let expected_status = expected["status"].as_u64().expect("status") as u16;
        match expected_status {
            200 if op == "rename" => {
                let value = result.expect(label).expect("rename returns a session");
                let body = expected["value"].as_object().expect("value object");
                assert_eq!(value.session_id, session_id, "{label}: id");
                assert_eq!(value.name, body["name"].as_str().unwrap(), "{label}: name");
                assert_eq!(
                    value.workspace_id.as_deref(),
                    body["workspace_id"].as_str(),
                    "{label}: workspace"
                );
                assert_eq!(
                    value.task_count,
                    body["task_count"].as_i64().unwrap(),
                    "{label}: task count"
                );
                // The response model also has two preview strings; the Rust
                // `Session` does not carry them, and the fixture pins them empty.
                assert_eq!(body["query_preview"], "");
                assert_eq!(body["result_preview"], "");
                let stored = store
                    .raw_session_row(session_id)
                    .expect("row")
                    .expect("exists");
                let stored_expected = &expected["stored"];
                assert_eq!(
                    stored.0,
                    stored_expected["session_id"].as_str().unwrap(),
                    "{label}"
                );
                assert_eq!(
                    stored.1,
                    stored_expected["name"].as_str().unwrap(),
                    "{label}"
                );
                assert_eq!(
                    stored.2.as_deref(),
                    stored_expected["workspace_id"].as_str(),
                    "{label}"
                );
                let shipment = store
                    .get_session(session_id)
                    .expect("session")
                    .expect("exists");
                assert_eq!(
                    shipment.created_at, value.created_at,
                    "{label}: created kept"
                );
                assert_ne!(
                    shipment.updated_at, "2026-12-14T00:00:00+00:00",
                    "{label}: updated"
                );
            }
            200 => {
                assert!(
                    result.expect(label).is_none(),
                    "{label}: delete returns no row"
                );
            }
            422 => {
                let error = result.expect_err(label);
                assert_eq!(error.status(), 422, "{label}: status");
                let fields = expected["fields"].as_array().expect("fields");
                assert_eq!(fields, &vec![serde_json::json!("name")], "{label}: fields");
            }
            400 | 404 => {
                let error = result.expect_err(label);
                assert_eq!(error.status(), expected_status, "{label}: status");
                assert_eq!(
                    error.detail(),
                    expected["detail"].as_str().unwrap(),
                    "{label}: detail"
                );
            }
            other => panic!("unexpected status {other}"),
        }
        let stored_after = store.raw_session_row(session_id).expect("row");
        match &expected["stored"] {
            serde_json::Value::Null => assert!(stored_after.is_none(), "{label}: row gone"),
            _ => assert!(stored_after.is_some(), "{label}: row kept"),
        }
        assert_eq!(
            counts(&store, session_id),
            expected["after_counts"],
            "{label}: after counts"
        );
    }
}

#[test]
fn the_character_ceiling_counts_code_points() {
    let store = seeded_store(false);
    // 120 Chinese characters are 360 bytes but 120 code points: accepted.
    let name = "名".repeat(MAX_SESSION_NAME_CHARS);
    assert!(store.rename_session("s-seed", &name).is_ok());
    let too_long = format!("{name}x");
    let error = store
        .rename_session("s-seed", &too_long)
        .expect_err("too long");
    assert_eq!(error.status(), 422);
}
