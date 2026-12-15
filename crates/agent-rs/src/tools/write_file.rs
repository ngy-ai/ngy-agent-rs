//! `write_file`: create or overwrite a file, from `agent/tools/write_file/`.
//!
//! Kept from the source: overwriting an existing file requires a full
//! (unlimited) read in this task run and the file must be unchanged since that
//! read, a successful write records the new stamp so a following write needs a
//! fresh read, line endings follow the dominant style of the file/content, and
//! the event details carry encoding/BOM/byte counts. The unified diff preview
//! (`gitDiff`) is not generated in this slice.

use std::fs;
use std::path::Path;

use serde_json::{Value, json};

use crate::tools::file_support::{
    decode_utf8, display_for, encode_text, file_stamp, ledger_key, normalize_encoding,
};
use crate::tools::{ToolEnv, ToolOutcome};

const READ_REQUIRED: &str = "The file already exists and has not been read in full, so writing it \
would destroy content you have not seen. Read it first (read_file without 'limit'), or use \
edit_file to change just a part of it.";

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

/// The terminator `text` uses most; `\n` when it uses none (`dominant_line_ending`).
fn dominant_line_ending(text: &str) -> &'static str {
    let crlf = text.matches("\r\n").count();
    let lf = text.matches('\n').count() - crlf;
    let cr = text.matches('\r').count() - crlf;
    let best = crlf.max(lf).max(cr);
    if best == 0 {
        return "\n";
    }
    if crlf == best {
        "\r\n"
    } else if lf == best {
        "\n"
    } else {
        "\r"
    }
}

/// Rewrite every terminator in `text` to `ending` (`apply_line_ending`).
fn apply_line_ending(text: &str, ending: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\r' {
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            out.push_str(ending);
        } else if ch == '\n' {
            out.push_str(ending);
        } else {
            out.push(ch);
        }
    }
    out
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
    let (encoding, _) = match normalize_encoding(raw_encoding) {
        Ok(value) => value,
        Err(error) => {
            return failure(
                &display,
                &error.message,
                error.reason.as_deref().unwrap_or("invalid_argument"),
                vec![("path", json!(display))],
            );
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
    if existing {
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
    }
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
    let (original_text, bom) = if existing {
        match fs::read(&path) {
            Ok(raw) => match decode_utf8(&raw) {
                Ok((text, bom)) => (Some(text), bom),
                Err(message) => {
                    return failure(
                        &display,
                        &message,
                        "decode_error",
                        vec![("file_path", json!(display))],
                    );
                }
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
        (None, false)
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
    let bytes = encode_text(&payload_text, bom);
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
    details.insert("encoding".to_string(), json!(encoding));
    details.insert("bom".to_string(), json!(bom));
    details.insert("created".to_string(), json!(!existing));
    details.insert("inserted_line_ending".to_string(), json!(ending));
    details.insert("bytes_written".to_string(), json!(bytes.len()));
    if let Some(original) = &original_text {
        details.insert(
            "content_changed".to_string(),
            json!(payload_text != *original),
        );
        details.insert("original_file".to_string(), json!(original));
    }
    ToolOutcome::with_event(
        format!("The file {display} has been {verb} successfully."),
        "file_write",
        format!("File write: {display}"),
        Value::Object(details),
    )
}

fn write_atomically(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| "file".to_string());
    let temp = parent.join(format!(".{file_name}.{}.tmp", uuid::Uuid::new_v4()));
    fs::write(&temp, bytes)?;
    match fs::rename(&temp, path) {
        Ok(()) => Ok(()),
        Err(error) => {
            let _ = fs::remove_file(&temp);
            Err(error)
        }
    }
}

/// Kept for tests that check `write_file`'s view of an existing file.
pub fn preview_existing(path: &Path) -> Option<String> {
    let bytes = fs::read(path).ok()?;
    decode_utf8(&bytes).ok().map(|(text, _)| text)
}
