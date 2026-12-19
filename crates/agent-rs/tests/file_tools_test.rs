//! The read-ledger and write-guard contract shared by `write_file` and
//! `edit_file`: a full read unlocks a replacement, an edit refreshes that stamp
//! only when the file had been read in full, and a change on disk between the
//! read and the write is refused as `file_changed`.

use std::fs;

use agent_rs::tools::{PermissionMode, ToolEnv, edit_file, read_file, write_file};
use serde_json::{Value, json};

fn env_with_file(name: &str, content: &str) -> (tempfile::TempDir, ToolEnv) {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::write(dir.path().join(name), content).expect("write fixture file");
    let env = ToolEnv::new(
        Some(dir.path().to_str().expect("utf8 workspace")),
        PermissionMode::DenyAll,
    );
    (dir, env)
}

fn details(outcome: &agent_rs::tools::ToolOutcome) -> &Value {
    &outcome.details
}

#[test]
fn write_file_refuses_a_file_changed_since_the_full_read() {
    let (dir, env) = env_with_file("notes.txt", "original\n");
    read_file::execute(&env, &json!({"file_path": "notes.txt"}));
    fs::write(dir.path().join("notes.txt"), "changed by another process\n")
        .expect("external write");

    let refused = write_file::execute(
        &env,
        &json!({"file_path": "notes.txt", "content": "mine\n"}),
    );
    assert_eq!(details(&refused)["reason"], "file_changed");
    assert_eq!(details(&refused)["success"], false);
    assert_eq!(
        fs::read_to_string(dir.path().join("notes.txt")).expect("read back"),
        "changed by another process\n"
    );

    read_file::execute(&env, &json!({"file_path": "notes.txt"}));
    let written = write_file::execute(
        &env,
        &json!({"file_path": "notes.txt", "content": "mine\n"}),
    );
    assert_eq!(details(&written)["success"], true);
    assert_eq!(
        fs::read_to_string(dir.path().join("notes.txt")).expect("read back"),
        "mine\n"
    );
}

#[test]
fn edit_after_a_full_read_keeps_the_write_unlocked() {
    let (dir, env) = env_with_file("notes.txt", "one\ntwo\n");
    read_file::execute(&env, &json!({"file_path": "notes.txt"}));
    let edited = edit_file::execute(
        &env,
        &json!({"file_path": "notes.txt", "old_string": "two", "new_string": "TWO"}),
    );
    assert_eq!(details(&edited)["success"], true);

    let written = write_file::execute(
        &env,
        &json!({"file_path": "notes.txt", "content": "rewritten\n"}),
    );
    assert_eq!(details(&written)["success"], true);
    assert_eq!(
        fs::read_to_string(dir.path().join("notes.txt")).expect("read back"),
        "rewritten\n"
    );
}

#[test]
fn edit_without_a_full_read_does_not_unlock_the_write() {
    let (_dir, env) = env_with_file("notes.txt", "one\ntwo\n");
    let edited = edit_file::execute(
        &env,
        &json!({"file_path": "notes.txt", "old_string": "two", "new_string": "TWO"}),
    );
    assert_eq!(details(&edited)["success"], true);

    let refused = write_file::execute(
        &env,
        &json!({"file_path": "notes.txt", "content": "rewritten\n"}),
    );
    assert_eq!(details(&refused)["reason"], "read_required");
    assert_eq!(details(&refused)["success"], false);
}
