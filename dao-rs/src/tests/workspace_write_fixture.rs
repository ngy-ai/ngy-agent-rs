//! `fixtures/workspace_write.json`: the workspace create, update and delete
//! routes, replayed.
//!
//! The two facts a reading of the schema would get wrong are here: the length
//! check runs before the strip (`"  "` stores `""`), and a delete unbinds the
//! sessions and drops the project's board even when the row it was asked about is
//! already gone.

use super::*;
use crate::workspaces::{WorkspaceInput, WorkspacePatch, WorkspaceWriteError};
use std::path::PathBuf;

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

const STAMP: &str = "2026-12-12T00:00:00.000000+00:00";

fn fixture() -> serde_json::Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join("workspace_write.json");
    let text = std::fs::read_to_string(path).expect("fixtures/workspace_write.json is readable");
    serde_json::from_str(&text).expect("fixture is JSON")
}

fn store() -> Store {
    let conn = rusqlite::Connection::open_in_memory().expect("in-memory database");
    conn.execute_batch(SCHEMA).expect("schema");
    Store { conn, path: None }
}

/// The row every case starts from, plus the session and the two task boards the
/// delete has to separate: one belongs to this workspace, one does not.
fn seed(store: &Store) -> Workspace {
    let workspace = store
        .create_workspace(WorkspaceInput {
            name: "Seed".to_string(),
            root_path: "E:/seed".to_string(),
        })
        .expect("the seed workspace is valid");
    store
        .conn
        .execute(
            "INSERT INTO sessions (session_id, name, workspace_id, created_at, updated_at)
             VALUES ('s-seed', 'Seed session', ?1, ?2, ?2)",
            rusqlite::params![workspace.workspace_id, STAMP],
        )
        .expect("seed session");
    for (board_id, task_id) in [
        (format!("workspace:{}", workspace.workspace_id), "t1"),
        (format!("workspace:{}", workspace.workspace_id), "t2"),
        ("session:elsewhere".to_string(), "t1"),
    ] {
        store
            .conn
            .execute(
                "INSERT INTO board_tasks (board_id, task_id, subject, status, created_at, updated_at)
                 VALUES (?1, ?2, 'subj', 'todo', ?3, ?3)",
                rusqlite::params![board_id, task_id, STAMP],
            )
            .expect("seed board task");
    }
    workspace
}

/// The create body as the schema reads it: both fields are required strings.
fn input_from(payload: &serde_json::Value) -> Result<WorkspaceInput, WorkspaceWriteError> {
    let field = |key: &'static str| match payload.get(key) {
        Some(serde_json::Value::String(text)) => Ok(text.clone()),
        _ => Err(WorkspaceWriteError::Invalid(key)),
    };
    Ok(WorkspaceInput {
        name: field("name")?,
        root_path: field("root_path")?,
    })
}

/// The update body: absent and `null` are the same here, and only a string may
/// carry a value.
fn patch_from(payload: &serde_json::Value) -> Result<WorkspacePatch, WorkspaceWriteError> {
    let field = |key: &'static str| -> Result<Option<String>, WorkspaceWriteError> {
        match payload.get(key) {
            None | Some(serde_json::Value::Null) => Ok(None),
            Some(serde_json::Value::String(text)) => Ok(Some(text.clone())),
            Some(_) => Err(WorkspaceWriteError::Invalid(key)),
        }
    };
    Ok(WorkspacePatch {
        name: field("name")?,
        root_path: field("root_path")?,
    })
}

fn stored_row(store: &Store, workspace_id: &str, generated: bool) -> Option<serde_json::Value> {
    store
        .conn
        .prepare("SELECT name, root_path FROM workspaces WHERE workspace_id = ?1")
        .expect("statement")
        .query_row([workspace_id], |row| {
            Ok(serde_json::json!({
                "workspace_id": if generated { "<generated>" } else { "<target>" },
                "name": row.get::<_, String>(0)?,
                "root_path": row.get::<_, String>(1)?,
            }))
        })
        .ok()
}

fn stamps(store: &Store, workspace_id: &str) -> Option<(String, String)> {
    store
        .conn
        .query_row(
            "SELECT created_at, updated_at FROM workspaces WHERE workspace_id = ?1",
            [workspace_id],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        )
        .ok()
}

/// The response body a page would see, with the clock masked.
fn response_json(workspace: &Workspace, generated: bool) -> serde_json::Value {
    serde_json::json!({
        "workspace_id": if generated { "<generated>" } else { "<target>" },
        "name": workspace.name,
        "root_path": workspace.root_path,
        "created_at": "<stamp>",
        "updated_at": "<stamp>",
        "session_count": workspace.session_count,
    })
}

/// What the delete did to the rows around the workspace: the session's binding
/// and the two counters that tell "its board went" apart from "all boards went".
fn cascade(store: &Store, seed_id: &str) -> (Option<String>, i64, i64) {
    let session: Option<String> = store
        .conn
        .query_row(
            "SELECT workspace_id FROM sessions WHERE session_id = 's-seed'",
            [],
            |row| row.get(0),
        )
        .expect("the seed session is never deleted");
    let session = match session {
        // The seed id is `uuid4()`; the fixture records "still bound to the row
        // this case is about" as `<target>`.
        Some(id) if id == seed_id => Some("<target>".to_string()),
        other => other,
    };
    let board: i64 = store
        .conn
        .query_row("SELECT COUNT(*) FROM board_tasks", [], |row| row.get(0))
        .expect("count");
    let other: i64 = store
        .conn
        .query_row(
            "SELECT COUNT(*) FROM board_tasks WHERE board_id = 'session:elsewhere'",
            [],
            |row| row.get(0),
        )
        .expect("count");
    (session, board, other)
}

fn assert_refusal(label: &str, error: &WorkspaceWriteError, expected: &serde_json::Value) {
    assert_eq!(
        i64::from(error.status()),
        expected["status"].as_i64().unwrap_or(0),
        "{label}: status, error: {error}"
    );
    match error {
        WorkspaceWriteError::Invalid(field) => assert_eq!(
            serde_json::json!([field]),
            expected["fields"],
            "{label}: refused field"
        ),
        other => {
            if let Some(detail) = expected["detail"].as_str() {
                assert_eq!(other.detail(), detail, "{label}: detail");
            }
        }
    }
}

#[test]
fn workspace_writes_match_the_routes() {
    let data = fixture();
    let mut checked = 0;
    for case in data["cases"].as_array().expect("cases") {
        let label = case["label"].as_str().unwrap_or("");
        let store = store();
        let seeded = seed(&store);
        let expected = &case["expected"];
        let payload = &case["payload"];
        let target = case["target"].as_str().unwrap_or("");

        let workspace_id = match target {
            "seed" => seeded.workspace_id.clone(),
            "missing" => "11111111-2222-4333-8444-555555555555".to_string(),
            _ => String::new(),
        };
        let before = stamps(&store, &workspace_id);

        let outcome: Result<Option<Workspace>, WorkspaceWriteError> = match case["op"].as_str() {
            Some("create") => input_from(payload)
                .and_then(|input| store.create_workspace(input))
                .map(Some),
            Some("update") => patch_from(payload)
                .and_then(|patch| store.update_workspace(&workspace_id, patch))
                .map(Some),
            Some("delete") => store.delete_workspace(&workspace_id).map(|()| None),
            other => panic!("{label}: unknown op {other:?}"),
        };

        match outcome {
            Ok(workspace) => {
                assert_eq!(
                    expected["status"].as_i64(),
                    Some(200),
                    "{label}: unexpected success"
                );
                if let Some(workspace) = workspace {
                    let generated = expected["workspace_id_generated"]
                        .as_bool()
                        .unwrap_or(false);
                    assert_eq!(
                        response_json(&workspace, generated),
                        expected["value"],
                        "{label}: response"
                    );
                    assert_eq!(
                        stored_row(&store, &workspace.workspace_id, generated),
                        Some(expected["stored"].clone()),
                        "{label}: stored row"
                    );
                    let after = stamps(&store, &workspace.workspace_id).expect("stamps");
                    if let Some(kept) = expected["created_at_kept"].as_bool() {
                        assert_eq!(
                            after.0 == before.as_ref().expect("before").0,
                            kept,
                            "{label}: created_at kept"
                        );
                    }
                    if let Some(changed) = expected["updated_at_changed"].as_bool() {
                        assert_eq!(
                            after.1 != before.as_ref().expect("before").1,
                            changed,
                            "{label}: updated_at changed"
                        );
                    }
                } else {
                    assert_eq!(
                        expected["stored"],
                        serde_json::Value::Null,
                        "{label}: row gone"
                    );
                    // The cascade, on both sides of the board: this workspace's
                    // rows are gone, the other board's row is not.
                    let (session, board, other) = cascade(&store, &seeded.workspace_id);
                    assert_eq!(
                        serde_json::to_value(&session).unwrap(),
                        expected["session_workspace_id"],
                        "{label}: session binding"
                    );
                    assert_eq!(
                        serde_json::json!(board),
                        expected["board_rows"],
                        "{label}: board rows"
                    );
                    assert_eq!(
                        serde_json::json!(other),
                        expected["other_board_rows"],
                        "{label}: the other board"
                    );
                    let second = store
                        .delete_workspace(&workspace_id)
                        .expect_err("the row is gone");
                    assert_eq!(
                        i64::from(second.status()),
                        expected["second_status"].as_i64().unwrap_or(0),
                        "{label}: second delete"
                    );
                }
            }
            Err(error) => {
                assert!(
                    expected["status"].as_i64() != Some(200),
                    "{label}: unexpected refusal: {error}"
                );
                assert_refusal(label, &error, expected);
                // A refusal that is not a delete writes nothing; the two deletes
                // are the exception, and their cascades are checked above.
                if case["op"] != "delete" {
                    if let Some(wanted) = expected["stored"].as_object() {
                        let stored = stored_row(&store, &workspace_id, false).expect("row kept");
                        assert_eq!(
                            stored,
                            serde_json::Value::Object(wanted.clone()),
                            "{label}: stored row"
                        );
                    }
                } else {
                    let (session, board, other) = cascade(&store, &seeded.workspace_id);
                    assert_eq!(
                        serde_json::to_value(&session).unwrap(),
                        expected["session_workspace_id"],
                        "{label}: session binding after a 404"
                    );
                    assert_eq!(
                        serde_json::json!(board),
                        expected["board_rows"],
                        "{label}: board rows after a 404"
                    );
                    assert_eq!(
                        serde_json::json!(other),
                        expected["other_board_rows"],
                        "{label}: the other board"
                    );
                }
            }
        }
        checked += 1;
    }
    assert_eq!(checked, data["cases"].as_array().expect("cases").len());
    assert!(checked >= 20, "every case ran: {checked}");
}

/// A name of only whitespace passes `min_length` and is stored as `""`. The page
/// trims before sending, so this is about the route, not the form.
#[test]
fn a_blank_name_is_still_a_name() {
    let store = store();
    let created = store
        .create_workspace(WorkspaceInput {
            name: "   ".to_string(),
            root_path: "E:/a".to_string(),
        })
        .expect("the schema has no rule against it");
    assert_eq!(created.name, "");
    assert_eq!(created.root_path, "E:/a");
}
