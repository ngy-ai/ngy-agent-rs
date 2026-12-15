//! `delete_file`: remove a file after a confirmed full read, from
//! `agent/tools/delete_file/`.

use std::fs;

use serde_json::{Value, json};

use crate::tools::file_support::{display_for, file_stamp, ledger_key};
use crate::tools::{ToolEnv, ToolOutcome};

const READ_REQUIRED: &str = "The file has not been read in full in this task, so deleting it would \
destroy content you have not seen. Read it first (read_file without 'limit'), then delete it.";

fn failure(display: &str, message: &str, reason: &str, extra: Vec<(&str, Value)>) -> ToolOutcome {
    let mut details = serde_json::Map::new();
    details.insert("success".to_string(), json!(false));
    details.insert("error".to_string(), json!(message));
    details.insert("reason".to_string(), json!(reason));
    for (key, value) in extra {
        details.insert(key.to_string(), value);
    }
    ToolOutcome::with_event(
        format!("Error: {message}"),
        "file_delete",
        format!("File delete failed: {display}"),
        Value::Object(details),
    )
}

pub fn execute(env: &ToolEnv, arguments: &Value) -> ToolOutcome {
    let raw_path = match arguments.get("file_path") {
        Some(Value::String(text)) if !text.trim().is_empty() => text.clone(),
        Some(Value::String(_)) => {
            return failure(
                "",
                "'file_path' must not be empty.",
                "invalid_argument",
                vec![],
            );
        }
        Some(_) => {
            return failure(
                "",
                "'file_path' must be a string.",
                "invalid_argument",
                vec![],
            );
        }
        None => return failure("", "'file_path' is required.", "invalid_argument", vec![]),
    };
    let (path, _) = match env.access.resolve_write_path(&raw_path) {
        Ok(resolved) => resolved,
        Err(denied) => {
            let details = json!({
                "success": false,
                "error": denied.message,
                "path": denied.path,
                "reason": denied.reason,
            });
            return ToolOutcome::with_event(
                format!("Error: {}", denied.message),
                "file_delete",
                format!("File delete denied: {raw_path}"),
                details,
            );
        }
    };
    let display = display_for(&env.access, &path);
    if !path.exists() {
        return failure(
            &display,
            "The file does not exist. Use glob to locate it, or check the path.",
            "not_found",
            vec![("file_path", json!(display))],
        );
    }
    if !path.is_file() {
        return failure(
            &display,
            "Path is not a regular file; delete_file removes one file and refuses directories. \
             Remove a tree with code_interpreter (for example shutil.rmtree(path, \
             ignore_errors=True)).",
            "not_a_file",
            vec![("file_path", json!(display))],
        );
    }
    let key = ledger_key(&path);
    let unchanged = file_stamp(&path)
        .map(|stamp| env.has_full_read(&key, stamp))
        .unwrap_or(false);
    if !unchanged {
        return failure(
            &display,
            READ_REQUIRED,
            "read_required",
            vec![("file_path", json!(display))],
        );
    }
    let file_bytes = fs::metadata(&path)
        .map(|metadata| metadata.len())
        .unwrap_or(0);
    if let Err(error) = fs::remove_file(&path) {
        return failure(
            &display,
            &format!("Cannot delete file: {error}"),
            "io_error",
            vec![("file_path", json!(display))],
        );
    }
    let details = json!({
        "success": true,
        "file_path": display,
        "file_bytes": file_bytes,
        "content_verified": true,
    });
    ToolOutcome::with_event(
        format!("The file {display} has been deleted successfully."),
        "file_delete",
        format!("File delete: {display}"),
        details,
    )
}
