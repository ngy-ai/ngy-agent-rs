//! The task detail pane's readings, replayed against an in-memory database:
//! `task_usage`, `task_result`, `session_board`, and `clear_session_todos` —
//! the same shapes `routes/task_detail.py` and the task panel answered with.

use super::*;
use crate::{BoardTaskView, TaskUsage, elapsed_ms};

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
        provider TEXT NOT NULL,
        status TEXT NOT NULL,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL,
        session_id TEXT
    );
    CREATE TABLE events (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        event_id TEXT UNIQUE NOT NULL,
        task_id TEXT NOT NULL,
        timestamp TEXT NOT NULL,
        category TEXT NOT NULL,
        title TEXT NOT NULL,
        source TEXT NOT NULL,
        data TEXT NOT NULL
    );
    CREATE TABLE session_todos (
        session_id TEXT PRIMARY KEY,
        items TEXT NOT NULL,
        task_id TEXT NOT NULL DEFAULT '',
        updated_at TEXT NOT NULL
    );
    CREATE TABLE board_tasks (
        board_id TEXT NOT NULL,
        task_id TEXT NOT NULL,
        subject TEXT NOT NULL,
        description TEXT NOT NULL DEFAULT '',
        status TEXT NOT NULL,
        owner TEXT,
        blocked_by TEXT NOT NULL DEFAULT '[]',
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL,
        PRIMARY KEY (board_id, task_id)
    );
";

fn store() -> Store {
    let conn = rusqlite::Connection::open_in_memory().expect("in-memory database");
    conn.execute_batch(SCHEMA).expect("schema");
    Store { conn, path: None }
}

fn insert_event(store: &Store, id: &str, task_id: &str, category: &str, data: &str) {
    store
        .conn
        .execute(
            "INSERT INTO events (event_id, task_id, timestamp, category, title, source, data)
             VALUES (?1, ?2, '2026-12-14T01:00:00+00:00', ?3, 'title', 'agent', ?4)",
            rusqlite::params![id, task_id, category, data],
        )
        .expect("event row");
}

fn seed_task(store: &Store) {
    store
        .conn
        .execute(
            "INSERT INTO tasks (task_id, query, provider, status, created_at, updated_at, session_id)
             VALUES ('t-1', 'hello', 'openai', 'success',
                     '2026-12-14T01:00:00.000000+00:00',
                     '2026-12-14T01:00:01.250000+00:00', 's-1')",
            [],
        )
        .expect("task row");
}

#[test]
fn usage_sums_every_response_and_measures_the_wall_clock() {
    let store = store();
    seed_task(&store);
    insert_event(
        &store,
        "e-1",
        "t-1",
        "llm_response",
        r#"{"raw_response":{"usage":{"prompt_tokens":100,"completion_tokens":50}}}"#,
    );
    insert_event(
        &store,
        "e-2",
        "t-1",
        "llm_response",
        r#"{"raw_response":{"usage":{"input_tokens":20,"output_tokens":5}}}"#,
    );
    // A compaction summary carries no usage block and contributes nothing.
    insert_event(
        &store,
        "e-3",
        "t-1",
        "llm_response",
        r#"{"raw_response":{}}"#,
    );
    // Usage on some other category is not part of the turn's cost.
    insert_event(
        &store,
        "e-4",
        "t-1",
        "llm_request",
        r#"{"usage":{"prompt_tokens":999}}"#,
    );

    let usage: TaskUsage = store.task_usage("t-1").expect("read").expect("row");
    assert_eq!(usage.input_tokens, 120);
    assert_eq!(usage.output_tokens, 55);
    assert_eq!(usage.total_tokens, 175);
    assert_eq!(usage.duration_ms, 1250);
    assert!(store.task_usage("missing").expect("read").is_none());
}

#[test]
fn elapsed_time_never_goes_negative_and_accepts_a_space_separator() {
    assert_eq!(
        elapsed_ms("2026-12-14T01:00:00+00:00", "2026-12-14T01:00:02+00:00"),
        2000
    );
    assert_eq!(
        elapsed_ms("2026-12-14 01:00:00", "2026-12-14 01:00:00.5"),
        500
    );
    assert_eq!(
        elapsed_ms("2026-12-14T01:00:02+00:00", "2026-12-14T01:00:00+00:00"),
        0
    );
    assert_eq!(elapsed_ms("not a time", "2026-12-14T01:00:00+00:00"), 0);
    assert_eq!(elapsed_ms("", "2026-12-14T01:00:00+00:00"), 0);
}

#[test]
fn the_result_is_the_newest_debug_result_that_is_not_null() {
    let store = store();
    seed_task(&store);
    insert_event(&store, "e-1", "t-1", "debug", r#"{"result":"first"}"#);
    insert_event(&store, "e-2", "t-1", "debug", r#"{"result":null}"#);
    insert_event(&store, "e-3", "t-1", "debug", "not json");
    insert_event(&store, "e-4", "t-1", "debug", r#"{"other":1}"#);
    assert_eq!(
        store.task_result("t-1").expect("read").as_deref(),
        Some("first")
    );

    insert_event(
        &store,
        "e-5",
        "t-1",
        "debug",
        r#"{"result":[1,"two",{"k":true}]}"#,
    );
    assert_eq!(
        store.task_result("t-1").expect("read").as_deref(),
        Some(r#"[1, "two", {"k": true}]"#)
    );
    assert_eq!(store.task_result("no-task").expect("read"), None);
}

#[test]
fn the_board_resolves_workspace_and_session_boards_with_derived_state() {
    let store = store();
    store
        .conn
        .execute_batch(
            "INSERT INTO workspaces (workspace_id, name, root_path, created_at, updated_at)
             VALUES ('ws-1', 'Demo', 'E:/demo', '2026-12-14T00:00:00+00:00', '2026-12-14T00:00:00+00:00');
             INSERT INTO sessions (session_id, name, workspace_id, created_at, updated_at)
             VALUES ('s-main', 'Main', 'ws-1', '2026-12-14T00:00:00+00:00', '2026-12-14T00:00:00+00:00'),
                    ('s-owner', 'Owner', 'ws-1', '2026-12-14T00:00:00+00:00', '2026-12-14T00:00:00+00:00'),
                    ('s-solo', 'Solo', NULL, '2026-12-14T00:00:00+00:00', '2026-12-14T00:00:00+00:00');
             INSERT INTO board_tasks (board_id, task_id, subject, description, status, owner, blocked_by, created_at, updated_at)
             VALUES ('workspace:ws-1', 'a', 'first', 'd1', 'pending', NULL, '[\"b\",\"ghost\"]', '1', '1'),
                    ('workspace:ws-1', 'b', 'second', 'd2', 'in_progress', 's-owner', '[]', '1', '1'),
                    ('workspace:ws-1', 'c', 'third', 'd3', 'pending', NULL, '[]', '1', '1'),
                    ('workspace:ws-1', 'd', 'done', 'd4', 'completed', 's-owner', '[]', '1', '1'),
                    ('workspace:ws-1', 'e', 'owned', 'd5', 'pending', 's-main', '[\"d\"]', '1', '1'),
                    ('workspace:ws-1', 'f', 'broken', 'd6', 'pending', NULL, 'not json', '1', '1'),
                    ('session:s-solo', 'solo', 'alone', '', 'pending', NULL, '[]', '1', '1');",
        )
        .expect("seed board");

    let board: Vec<BoardTaskView> = store.session_board(Some("s-main")).expect("board");
    assert_eq!(board.len(), 6);
    assert_eq!(board[0].task_id, "a");
    assert_eq!(board[0].blocked_by_subjects, vec!["second", "ghost"]);
    assert_eq!(board[0].incomplete_blockers, vec!["b", "ghost"]);
    assert!(!board[0].ready);
    assert_eq!(board[1].owner_name, "Owner");
    assert!(!board[1].ready);
    assert!(board[2].ready);
    assert_eq!(board[3].owner_name, "Owner");
    assert!(!board[3].ready);
    assert_eq!(board[4].incomplete_blockers, Vec::<String>::new());
    assert!(!board[4].ready);
    assert_eq!(board[4].owner_name, "Main");
    assert_eq!(board[5].blocked_by, Vec::<String>::new());
    assert!(board[5].ready);

    let solo = store.session_board(Some("s-solo")).expect("board");
    assert_eq!(solo.len(), 1);
    assert_eq!(solo[0].subject, "alone");
    assert!(store.session_board(None).expect("board").is_empty());
    assert!(
        store
            .session_board(Some("missing"))
            .expect("board")
            .is_empty()
    );
}

#[test]
fn clearing_todos_reports_whether_there_was_a_plan() {
    let store = store();
    store
        .set_session_todos(
            "s-1",
            "t-1",
            &serde_json::json!([{"content":"x","status":"pending"}]),
        )
        .expect("seed");
    assert_eq!(store.session_todos("s-1").expect("read").len(), 1);
    assert!(store.clear_session_todos("s-1").expect("clear"));
    assert!(store.session_todos("s-1").expect("read").is_empty());
    assert!(!store.clear_session_todos("s-1").expect("clear"));
    assert!(!store.clear_session_todos("").expect("clear"));
}
