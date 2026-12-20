//! `write_file`: create or overwrite a file, from `agent/tools/write_file/`.
//!
//! Kept from the source: overwriting an existing file requires a full
//! (unlimited) read in this task run and the file must be unchanged since that
//! read, a successful write records the new stamp so a following write needs a
//! fresh read, line endings follow the dominant style of the file/content, and
//! the event details carry encoding/BOM/byte counts and the whole-file
//! `gitDiff` preview.

use std::fs;
use std::path::Path;

use serde_json::{Value, json};

use crate::text_encoding::{
    DEFAULT_ENCODING, TextEncodingError, canonical_encoding, decode_file_bytes, encode_text,
};
use crate::tools::file_patch::{
    apply_line_ending, dominant_line_ending, split_lines, whole_file_diff,
};
use crate::tools::file_support::{display_for, file_stamp, ledger_key, write_atomically};
use crate::tools::{ToolEnv, ToolOutcome};

const READ_REQUIRED: &str = "The file already exists and has not been read in full, so writing it \
would destroy content you have not seen. Read it first (read_file without 'limit'), or use \
edit_file to change just a part of it.";
const FILE_CHANGED: &str =
    "The file changed on disk after it was read; read it again before overwriting it.";

fn failure(display: &str, message: &str, reason: &str, extra: Vec<(&str, Value)>) -> ToolOutcome {
    let mut details = serde_json::Map::new();
    details.insert("success".to_string(), json!(false));
    details.insert("error".to_string(), json!(message));
    details.insert("reason".to_string(), json!(reason));
    for (key, value) in extra {
        details.insert(key.to_string(), value);
    }
    let details = Value::Object(details);
    let title = format!("File write failed: {display}");
    ToolOutcome::with_event(format!("Error: {message}"), "file_write", title, details)
}

fn encoding_failure(display: &str, error: &TextEncodingError) -> ToolOutcome {
    let mut details = serde_json::Map::new();
    details.insert("success".to_string(), json!(false));
    for (key, value) in error.to_dict() {
        details.insert(key, value);
    }
    ToolOutcome::with_event(
        format!("Error: {}", error.message),
        "file_write",
        format!("File write failed: {display}"),
        Value::Object(details),
    )
}

pub fn execute(env: &ToolEnv, arguments: &Value) -> ToolOutcome {
    let raw_path = match arguments.get("file_path") {
        Some(Value::String(text)) if !text.trim().is_empty() => text.clone(),
        Some(_) | None => {
            return failure(
                "",
                "'file_path' must be a non-empty string.",
                "invalid_argument",
                vec![("argument", json!("file_path"))],
            );
        }
    };
    let content = match arguments.get("content") {
        Some(Value::String(text)) => text.clone(),
        _ => {
            return failure(
                &raw_path,
                "'content' must be a string.",
                "invalid_argument",
                vec![("argument", json!("content"))],
            );
        }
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
                "file_write",
                format!("File write denied: {raw_path}"),
                details,
            );
        }
    };
    let display = display_for(&env.access, &path);
    let raw_encoding = match arguments.get("encoding") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => Some(text.as_str()),
        Some(_) => {
            return failure(
                &display,
                "'encoding' must be a string.",
                "invalid_argument",
                vec![("path", json!(display))],
            );
        }
    };
    let requested_encoding = match raw_encoding {
        None => DEFAULT_ENCODING.to_string(),
        Some(text) => {
            let trimmed = text.trim();
            let requested = if trimmed.is_empty() {
                DEFAULT_ENCODING
            } else {
                trimmed
            };
            match canonical_encoding(requested) {
                Some(canonical) => canonical,
                None => {
                    return failure(
                        &display,
                        &format!(
                            "Unknown encoding {}.",
                            pycompat::repr(&Value::String(requested.to_string()))
                        ),
                        "unknown_encoding",
                        vec![("path", json!(display))],
                    );
                }
            }
        }
    };
    let existing = path.exists();
    if existing && !path.is_file() {
        return failure(
            &display,
            "Path is not a regular file (directories and special files are not supported).",
            "not_a_file",
            vec![("file_path", json!(display))],
        );
    }
    let stamp_before = if existing {
        let key = ledger_key(&path);
        let Some(stamp) = file_stamp(&path) else {
            return failure(
                &display,
                READ_REQUIRED,
                "read_required",
                vec![("file_path", json!(display))],
            );
        };
        match env.recorded_read(&key) {
            None => {
                return failure(
                    &display,
                    READ_REQUIRED,
                    "read_required",
                    vec![("file_path", json!(display))],
                );
            }
            Some(recorded) if recorded != stamp => {
                return failure(
                    &display,
                    FILE_CHANGED,
                    "file_changed",
                    vec![("file_path", json!(display))],
                );
            }
            Some(_) => Some(stamp),
        }
    } else {
        None
    };
    let parent = path.parent();
    if !existing {
        if let Some(parent) = parent {
            if !parent.as_os_str().is_empty() && !parent.is_dir() {
                return failure(
                    &display,
                    "The parent directory does not exist; create it first (for example with \
                     code_interpreter: os.makedirs(path, exist_ok=True)).",
                    "parent_missing",
                    vec![
                        ("file_path", json!(display)),
                        ("parent", json!(parent.to_string_lossy().replace('\\', "/"))),
                    ],
                );
            }
        }
    }
    let (original_text, bom_bytes, write_encoding) = if existing {
        match fs::read(&path) {
            Ok(raw) => match decode_file_bytes(&raw, Some(&requested_encoding)) {
                Ok(decoded) => (Some(decoded.text), decoded.bom, decoded.encoding),
                Err(error) => return encoding_failure(&raw_path, &error),
            },
            Err(error) => {
                return failure(
                    &display,
                    &format!("Cannot read file: {error}"),
                    "read_failed",
                    vec![("file_path", json!(display))],
                );
            }
        }
    } else {
        (None, Vec::new(), requested_encoding.clone())
    };
    let ending = if let Some(text) = &original_text {
        dominant_line_ending(text)
    } else {
        dominant_line_ending(&content)
    };
    let payload_text = if original_text.is_some() {
        apply_line_ending(&content, ending)
    } else {
        content.clone()
    };
    if let Some(before) = stamp_before
        && file_stamp(&path) != Some(before)
    {
        return failure(
            &display,
            FILE_CHANGED,
            "file_changed",
            vec![("file_path", json!(display))],
        );
    }
    let mut bytes = bom_bytes.clone();
    match encode_text(&payload_text, &write_encoding) {
        Ok(body) => bytes.extend_from_slice(&body),
        Err(error) => return encoding_failure(&raw_path, &error),
    }
    if let Err(error) = write_atomically(&path, &bytes) {
        return failure(
            &display,
            &format!("Cannot write file: {error}"),
            "write_failed",
            vec![("path", json!(display))],
        );
    }
    if let Some(stamp) = file_stamp(&path) {
        env.record_read(&ledger_key(&path), stamp);
    }
    let verb = if existing { "replaced" } else { "created" };
    let mut details = serde_json::Map::new();
    details.insert("success".to_string(), json!(true));
    details.insert("file_path".to_string(), json!(display));
    details.insert("encoding".to_string(), json!(write_encoding));
    details.insert("bom".to_string(), json!(!bom_bytes.is_empty()));
    details.insert("created".to_string(), json!(!existing));
    details.insert("inserted_line_ending".to_string(), json!(ending));
    details.insert("bytes_written".to_string(), json!(bytes.len()));
    if requested_encoding != write_encoding {
        details.insert("requested_encoding".to_string(), json!(requested_encoding));
    }
    if let Some(original) = &original_text {
        details.insert(
            "content_changed".to_string(),
            json!(payload_text != *original),
        );
        details.insert("original_file".to_string(), json!(original));
        let old_lines = split_lines(original);
        let new_lines = split_lines(&payload_text);
        details.insert(
            "gitDiff".to_string(),
            json!(whole_file_diff(&display, &old_lines, &new_lines)),
        );
    }
    ToolOutcome::with_event(
        format!("The file {display} has been {verb} successfully."),
        "file_write",
        format!("File write: {display}"),
        Value::Object(details),
    )
}

/// Kept for tests that check `write_file`'s view of an existing file.
pub fn preview_existing(path: &Path) -> Option<String> {
    let bytes = fs::read(path).ok()?;
    decode_file_bytes(&bytes, None).ok().map(|decoded| decoded.text)
}
