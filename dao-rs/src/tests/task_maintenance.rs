//! Task/session maintenance used by startup recovery, naming and retention.

use super::*;
use rusqlite::params;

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
        result TEXT,
        resume_count INTEGER NOT NULL DEFAULT 0
    );
    CREATE TABLE events (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        event_id TEXT UNIQUE NOT NULL,
        task_id TEXT NOT NULL,
        timestamp TEXT NOT NULL,
        category TEXT NOT NULL,
        title TEXT NOT NULL,
        source TEXT NOT NULL,
        data TEXT NOT NULL,
        collapsed INTEGER NOT NULL DEFAULT 1
    );
    CREATE TABLE models (
        model_id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        provider_id TEXT NOT NULL,
        supports_tool_calls INTEGER NOT NULL DEFAULT 1,
        supports_image_input INTEGER NOT NULL DEFAULT 0,
        thinking_mode INTEGER NOT NULL DEFAULT 0,
        max_input_tokens INTEGER NOT NULL DEFAULT 0,
        max_output_tokens INTEGER NOT NULL DEFAULT 0,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL
    );
";

fn store() -> Store {
    let conn = rusqlite::Connection::open_in_memory().expect("in-memory database");
    conn.execute_batch(SCHEMA).expect("schema");
    Store { conn, path: None }
}

#[allow(clippy::too_many_arguments)]
fn insert_task(store: &Store, task_id: &str, status: &str, created_at: &str, resume_count: i64) {
    store
        .conn
        .execute(
            "INSERT INTO tasks (task_id, query, name, provider, status, created_at, updated_at,
                 session_id, model_id, agent_id, result, resume_count)
             VALUES (?1, 'query', '', 'openai', ?2, ?3, ?3, 's-1', NULL, 'build', '', ?4)",
            params![task_id, status, created_at, resume_count],
        )
        .expect("insert task");
}

fn insert_event(store: &Store, task_id: &str, event_id: &str) {
    store
        .conn
        .execute(
            "INSERT INTO events (event_id, task_id, timestamp, category, title, source, data)
             VALUES (?1, ?2, '2026-01-01T00:00:00+00:00', 'debug', 'event', 'agent', '{}')",
            params![event_id, task_id],
        )
        .expect("insert event");
}

#[test]
fn unfinished_scan_and_resume_counter_follow_the_source() {
    let store = store();
    insert_task(
        &store,
        "t-running",
        "running",
        "2026-01-01T00:00:00+00:00",
        2,
    );
    insert_task(
        &store,
        "t-waiting",
        "waiting",
        "2026-01-02T00:00:00+00:00",
        0,
    );
    insert_task(
        &store,
        "t-success",
        "success",
        "2026-01-03T00:00:00+00:00",
        0,
    );
    insert_task(&store, "t-failed", "failed", "2026-01-04T00:00:00+00:00", 0);

    let rows = store.list_unfinished_tasks().expect("unfinished");
    let ids: Vec<String> = rows.iter().map(|row| row.task.task_id.clone()).collect();
    assert_eq!(ids, vec!["t-running", "t-waiting"]);
    assert_eq!(rows[0].resume_count, 2);

    assert_eq!(
        store.increase_resume_count("t-running").expect("increase"),
        3
    );
    assert_eq!(
        store.list_unfinished_tasks().expect("unfinished")[0].resume_count,
        3
    );
    store.reset_resume_count("t-running").expect("reset");
    assert_eq!(
        store.list_unfinished_tasks().expect("unfinished")[0].resume_count,
        0
    );
    assert_eq!(store.increase_resume_count("missing").expect("missing"), 0);
}

#[test]
fn task_and_session_renaming_updates_the_clock() {
    let store = store();
    store
        .conn
        .execute(
            "INSERT INTO sessions (session_id, name, created_at, updated_at)
             VALUES ('s-1', 'Old title', '2026-01-01T00:00:00+00:00', '2026-01-01T00:00:00+00:00')",
            [],
        )
        .expect("session");
    insert_task(&store, "t-1", "success", "2026-01-01T00:00:00+00:00", 0);

    assert!(
        store
            .update_task_name("t-1", "Short name")
            .expect("rename task")
    );
    let task = store.read_task("t-1").expect("read").expect("row");
    assert_eq!(task.name, "Short name");
    assert_ne!(task.updated_at, "2026-01-01T00:00:00+00:00");
    assert!(!store.update_task_name("missing", "x").expect("missing"));

    assert!(
        store
            .update_session_name("s-1", "New title")
            .expect("rename session")
    );
    let session = store.get_session("s-1").expect("read").expect("row");
    assert_eq!(session.name, "New title");
    assert_ne!(session.updated_at, "2026-01-01T00:00:00+00:00");
    assert!(!store.update_session_name("missing", "x").expect("missing"));
}

#[test]
fn retention_drops_expired_tasks_and_their_events() {
    let store = store();
    insert_task(&store, "old", "success", "2000-01-01T00:00:00+00:00", 0);
    insert_task(&store, "recent", "success", &stamp_now(), 0);
    insert_event(&store, "old", "e-old");
    insert_event(&store, "recent", "e-recent");

    assert_eq!(store.purge_expired_tasks(0).expect("disabled"), 0);
    assert_eq!(store.purge_expired_tasks(-3).expect("negative"), 0);
    assert_eq!(store.purge_expired_tasks(7).expect("purge"), 1);

    assert!(store.read_task("old").expect("read old").is_none());
    assert!(store.read_task("recent").expect("read recent").is_some());
    assert!(
        store
            .task_events_with_data("old")
            .expect("events old")
            .is_empty()
    );
    assert_eq!(
        store
            .task_events_with_data("recent")
            .expect("events recent")
            .len(),
        1
    );
}
