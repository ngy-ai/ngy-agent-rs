//! The console's write paths, replayed against an in-memory database:
//! `create_session`, `delete_task`, `fork_session_through_task`, and
//! `session_context_usage` — the same shapes the Python routes answered with.

use super::*;
use crate::{ContextUsage, ForkResult};

const SCHEMA: &str = "
    CREATE TABLE workspaces (
        workspace_id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        root_path TEXT NOT NULL,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL
    );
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

/// One workspace row, so `create_session` can validate against it.
fn seed_workspace(store: &Store) -> String {
    store
        .conn
        .execute(
            "INSERT INTO workspaces (workspace_id, name, root_path, created_at, updated_at)
             VALUES ('ws-1', 'Demo', 'E:/projects/demo', '2026-12-14T00:00:00+00:00', '2026-12-14T00:00:00+00:00')",
            [],
        )
        .expect("workspace row");
    "ws-1".to_string()
}

/// Two turns in one session, the second carrying a usage block in its last
/// llm_response event — the shape the meter reads.
fn seed_session(store: &Store) -> (String, String, String) {
    seed_workspace(store);
    store
        .conn
        .execute(
            "INSERT INTO sessions (session_id, name, created_at, updated_at, workspace_id)
             VALUES ('s-1', 'Demo session', '2026-12-14T01:00:00+00:00', '2026-12-14T02:00:00+00:00', 'ws-1')",
            [],
        )
        .expect("session row");
    for (task_id, minute, status) in [
        ("t-1", "01:01:00", "success"),
        ("t-2", "01:02:00", "success"),
    ] {
        store
            .conn
            .execute(
                "INSERT INTO tasks (task_id, query, provider, status, created_at, updated_at, session_id, model_id, agent_id)
                 VALUES (?1, ?2, 'openai', ?3, ?4, ?4, 's-1', 'm-1', 'build')",
                rusqlite::params![task_id, format!("turn {task_id}"), status, format!("2026-12-14T{minute}+00:00")],
            )
            .expect("task row");
    }
    store
        .conn
        .execute(
            "INSERT INTO events (event_id, task_id, timestamp, category, title, source, data)
             VALUES ('e-1', 't-2', '2026-12-14T01:02:10+00:00', 'llm_response', 'answered', 'agent',
                     '{\"raw_response\": {\"usage\": {\"prompt_tokens\": 100, \"completion_tokens\": 50}}}')",
            [],
        )
        .expect("event row");
    store
        .conn
        .execute(
            "INSERT INTO models (model_id, name, provider_id, max_input_tokens, created_at, updated_at)
             VALUES ('m-1', 'Demo model', 'p-1', 256000, '2026-12-14T00:00:00+00:00', '2026-12-14T00:00:00+00:00')",
            [],
        )
        .expect("model row");
    ("s-1".to_string(), "t-1".to_string(), "t-2".to_string())
}

#[test]
fn a_session_is_created_with_the_time_as_its_default_name() {
    let store = store();
    seed_workspace(&store);
    let session = store.create_session(None, Some("ws-1")).expect("create");
    assert_eq!(session.workspace_id.as_deref(), Some("ws-1"));
    assert_eq!(session.task_count, 0);
    // `default_session_name`: `YYYY-MM-DD HH:MM:SS` in local time.
    assert!(
        session
            .name
            .chars()
            .take(4)
            .all(|character| character.is_ascii_digit()),
        "name looks like a timestamp: {}",
        session.name
    );
}

#[test]
fn an_explicit_name_survives_and_an_unknown_workspace_is_refused() {
    let store = store();
    seed_workspace(&store);
    let session = store
        .create_session(Some("  Named  "), None)
        .expect("create");
    assert_eq!(session.name, "Named");
    let error = store
        .create_session(None, Some("no-such-ws"))
        .expect_err("refused");
    assert!(
        error.to_string().contains("workspace not found"),
        "unexpected error: {error}"
    );
}

#[test]
fn a_deleted_turn_takes_its_events_and_reports_whether_it_existed() {
    let store = store();
    let (_, _, turn) = seed_session(&store);
    assert!(store.delete_task(&turn).expect("delete"));
    let events: i64 = store
        .conn
        .query_row(
            "SELECT COUNT(*) FROM events WHERE task_id = ?1",
            [turn],
            |row| row.get(0),
        )
        .expect("count");
    assert_eq!(events, 0);
    assert!(!store.delete_task("no-such-task").expect("delete"));
}

#[test]
fn a_fork_copies_the_turn_and_everything_before_it_into_a_new_session() {
    let store = store();
    let (_, first, branch) = seed_session(&store);
    let fork: ForkResult = store
        .fork_session_through_task(&branch)
        .expect("fork")
        .expect("fork result");
    assert_eq!(fork.source_session_id, "s-1");
    assert_eq!(fork.source_task_id, branch);
    assert_eq!(fork.copied_task_count, 2);
    assert_ne!(fork.session_id, "s-1");
    assert_ne!(fork.task_id, branch);
    // The new session reads like the turns it branched from, and the original
    // keeps its own turns untouched.
    let copied = store.list_tasks(Some(&fork.session_id)).expect("tasks");
    assert_eq!(copied.len(), 2);
    assert_eq!(copied[0].query, format!("turn {first}"));
    let original = store.list_tasks(Some("s-1")).expect("tasks");
    assert_eq!(original.len(), 2);
}

#[test]
fn an_in_flight_turn_is_not_forked_and_a_missing_one_returns_none() {
    let store = store();
    let (_, first, _) = seed_session(&store);
    store
        .conn
        .execute(
            "UPDATE tasks SET status = 'running' WHERE task_id = 't-1'",
            [],
        )
        .expect("set running");
    assert!(
        store
            .fork_session_through_task(&first)
            .expect("fork")
            .is_none()
    );
    assert!(
        store
            .fork_session_through_task("no-such-task")
            .expect("fork")
            .is_none()
    );
}

#[test]
fn the_context_reading_takes_the_newest_turn_that_reported_usage() {
    let store = store();
    let (_, _, _) = seed_session(&store);
    let usage: ContextUsage = store
        .session_context_usage("s-1", Some("m-1"))
        .expect("read")
        .expect("reading");
    assert_eq!(usage.used_tokens, 150);
    assert_eq!(usage.max_tokens, 256000);
    assert_eq!(usage.limit_source, "model");
    assert_eq!(usage.model_name, "Demo model");
    assert_eq!(usage.percent, 0.1);
}

#[test]
fn a_model_without_a_declared_window_falls_back_to_the_loop_budget() {
    let store = store();
    let (_, _, _) = seed_session(&store);
    store
        .conn
        .execute(
            "UPDATE models SET max_input_tokens = 0 WHERE model_id = 'm-1'",
            [],
        )
        .expect("clear window");
    let usage = store
        .session_context_usage("s-1", Some("m-1"))
        .expect("read")
        .expect("reading");
    assert_eq!(usage.limit_source, "loop");
    assert_eq!(usage.max_tokens, 200_000 / 4);
}

#[test]
fn a_session_without_any_recorded_usage_has_no_reading() {
    let store = store();
    seed_workspace(&store);
    store
        .conn
        .execute(
            "INSERT INTO sessions (session_id, name, created_at, updated_at)
             VALUES ('s-empty', 'Empty', '2026-12-14T01:00:00+00:00', '2026-12-14T01:00:00+00:00')",
            [],
        )
        .expect("session row");
    assert!(
        store
            .session_context_usage("s-empty", None)
            .expect("read")
            .is_none()
    );
}
