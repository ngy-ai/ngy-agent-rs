//! A workspace root path may belong to one workspace only (user requirement
//! 2026-12-17, ADR-176). Creation and edits are checked; renaming a workspace
//! without touching its root path must still be allowed.

use super::*;
use crate::workspaces::{WorkspaceInput, WorkspacePatch, WorkspaceWriteError};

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
";

fn store() -> Store {
    let conn = rusqlite::Connection::open_in_memory().expect("in-memory database");
    conn.execute_batch(SCHEMA).expect("schema");
    Store { conn, path: None }
}

fn workspace(name: &str, root_path: &str) -> WorkspaceInput {
    WorkspaceInput {
        name: name.to_string(),
        root_path: root_path.to_string(),
    }
}

fn count(store: &Store) -> i64 {
    store
        .conn
        .query_row("SELECT COUNT(*) FROM workspaces", [], |row| row.get(0))
        .expect("count")
}

#[test]
fn creating_a_duplicate_root_is_refused() {
    let store = store();
    store
        .create_workspace(workspace("one", "E:/projects/a"))
        .expect("first root is free");

    let error = store
        .create_workspace(workspace("two", "  E:/projects/a  "))
        .expect_err("the trimmed root is already used");
    assert!(matches!(error, WorkspaceWriteError::DuplicateRoot));
    assert_eq!(error.status(), 409);
    assert_eq!(error.detail(), "该空间根路径已存在。");
    assert_eq!(count(&store), 1);
}

#[test]
fn windows_spellings_of_the_same_folder_collide() {
    let store = store();
    store
        .create_workspace(workspace("one", r"E:\Projects\a"))
        .expect("first root is free");
    let error = store
        .create_workspace(workspace("two", "e:/projects/a/"))
        .expect_err("same folder in another spelling");
    assert!(matches!(error, WorkspaceWriteError::DuplicateRoot));
    assert_eq!(count(&store), 1);
}

#[test]
fn different_roots_can_be_created() {
    let store = store();
    store
        .create_workspace(workspace("one", "E:/projects/a"))
        .expect("first root");
    store
        .create_workspace(workspace("two", "E:/projects/b"))
        .expect("second root");
    assert_eq!(count(&store), 2);
}

#[test]
fn updating_to_another_workspaces_root_is_refused() {
    let store = store();
    let first = store
        .create_workspace(workspace("one", "E:/projects/a"))
        .expect("first root");
    let second = store
        .create_workspace(workspace("two", "E:/projects/b"))
        .expect("second root");

    let error = store
        .update_workspace(
            &second.workspace_id,
            WorkspacePatch {
                name: None,
                root_path: Some("E:/projects/a".to_string()),
            },
        )
        .expect_err("root belongs to the first workspace");
    assert!(matches!(error, WorkspaceWriteError::DuplicateRoot));
    assert_eq!(
        store
            .get_workspace(&second.workspace_id)
            .expect("lookup")
            .expect("row exists")
            .root_path,
        "E:/projects/b"
    );
    assert_eq!(
        store
            .get_workspace(&first.workspace_id)
            .expect("lookup")
            .expect("row exists")
            .root_path,
        "E:/projects/a"
    );
}

#[test]
fn keeping_or_renaming_with_its_own_root_is_allowed() {
    let store = store();
    let first = store
        .create_workspace(workspace("one", "E:/projects/a"))
        .expect("first root");
    store
        .update_workspace(
            &first.workspace_id,
            WorkspacePatch {
                name: Some("renamed".to_string()),
                root_path: Some("E:/projects/a".to_string()),
            },
        )
        .expect("its own root is not a duplicate");
    store
        .update_workspace(
            &first.workspace_id,
            WorkspacePatch {
                name: Some("renamed again".to_string()),
                root_path: None,
            },
        )
        .expect("a name-only patch does not touch the root");
    assert_eq!(count(&store), 1);
}
