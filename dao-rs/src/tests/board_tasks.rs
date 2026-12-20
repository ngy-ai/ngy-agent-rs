//! The task board's write half (`dao/board_tasks.py`): row order, the atomic
//! claim, the three-state owner patch and the board-id resolution.

use super::*;

const SCHEMA: &str = "
    CREATE TABLE sessions (
        session_id TEXT PRIMARY KEY,
        name TEXT NOT NULL DEFAULT '',
        workspace_id TEXT,
        created_at TEXT NOT NULL,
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
    INSERT INTO sessions VALUES
        ('in-workspace', 'Project', 'ws1', '2026-01-01T00:00:00+00:00', '2026-01-01T00:00:00+00:00'),
        ('loose', 'Loose', NULL, '2026-01-01T00:00:00+00:00', '2026-01-01T00:00:00+00:00');
";

fn store() -> Store {
    Store::from_dump(SCHEMA).expect("board schema")
}

#[test]
fn board_id_follows_the_workspace_or_stays_with_the_session() {
    let store = store();
    assert_eq!(
        store.resolve_board_id("in-workspace").unwrap(),
        "workspace:ws1"
    );
    assert_eq!(store.resolve_board_id("loose").unwrap(), "session:loose");
    assert_eq!(
        store.resolve_board_id("missing").unwrap(),
        "session:missing"
    );
    assert_eq!(store.resolve_board_id("").unwrap(), "");
}

#[test]
fn board_tasks_keep_creation_order_and_python_json_spacing() {
    let store = store();
    let board = "workspace:ws1";
    let first = store
        .create_board_task(board, "first", "tables first")
        .expect("create first");
    let second = store
        .create_board_task(board, "second", "")
        .expect("create second");
    assert!(first.task_id.starts_with("task_"));
    assert_eq!(first.task_id.len(), 13);
    assert!(
        first
            .task_id
            .chars()
            .skip(5)
            .all(|character| character.is_ascii_hexdigit())
    );
    assert_eq!(first.status, "pending");
    assert_eq!(first.owner, None);
    assert_eq!(first.blocked_by, Vec::<String>::new());

    let listed = store.list_board_tasks(board).expect("list");
    assert_eq!(
        listed
            .iter()
            .map(|task| task.subject.as_str())
            .collect::<Vec<_>>(),
        vec!["first", "second"]
    );

    let updated = store
        .update_board_task(
            board,
            &second.task_id,
            &BoardTaskPatch {
                blocked_by: Some(vec![first.task_id.clone(), "task_x".to_string()]),
                ..Default::default()
            },
        )
        .expect("update")
        .expect("row exists");
    assert_eq!(
        updated.blocked_by,
        vec![first.task_id.clone(), "task_x".to_string()]
    );
    let raw: String = store
        .conn
        .query_row(
            "SELECT blocked_by FROM board_tasks WHERE board_id = ?1 AND task_id = ?2",
            [board, &second.task_id],
            |row| row.get(0),
        )
        .expect("raw blocked_by");
    assert_eq!(raw, format!("[\"{}\", \"task_x\"]", first.task_id));

    let other_board = store
        .create_board_task("session:loose", "local", "")
        .expect("other board");
    assert_eq!(
        store.list_board_tasks("session:loose").unwrap(),
        vec![other_board]
    );
    assert_eq!(store.list_board_tasks("").unwrap(), Vec::<BoardTask>::new());
}

#[test]
fn claim_is_one_conditional_update_and_owner_is_three_state() {
    let store = store();
    let board = "workspace:ws1";
    let task = store
        .create_board_task(board, "claim me", "")
        .expect("create");
    let claimed = store
        .claim_board_task(board, &task.task_id, "session-1")
        .expect("claim")
        .expect("first claim wins");
    assert_eq!(claimed.status, "in_progress");
    assert_eq!(claimed.owner.as_deref(), Some("session-1"));
    assert!(
        store
            .claim_board_task(board, &task.task_id, "session-2")
            .expect("second claim")
            .is_none(),
        "second claim loses"
    );
    assert!(
        store
            .claim_board_task(board, "task_missing", "session-1")
            .unwrap()
            .is_none()
    );
    assert!(
        store
            .claim_board_task("", &task.task_id, "session-1")
            .unwrap()
            .is_none()
    );

    let cleared = store
        .update_board_task(
            board,
            &task.task_id,
            &BoardTaskPatch {
                status: Some("completed".to_string()),
                owner: Some(None),
                ..Default::default()
            },
        )
        .unwrap()
        .expect("cleared");
    assert_eq!(cleared.status, "completed");
    assert_eq!(cleared.owner, None);

    let untouched = store
        .update_board_task(
            board,
            &task.task_id,
            &BoardTaskPatch {
                status: Some("pending".to_string()),
                ..Default::default()
            },
        )
        .unwrap()
        .expect("status only");
    assert_eq!(untouched.status, "pending");
    assert_eq!(untouched.owner, None);
    assert!(
        store
            .update_board_task(board, "task_missing", &BoardTaskPatch::default())
            .unwrap()
            .is_none()
    );
}
