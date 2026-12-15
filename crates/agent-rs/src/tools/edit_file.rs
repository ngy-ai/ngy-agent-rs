//! `edit_file`: exact-string replacement, from `agent/tools/edit_file/`.
//!
//! Matches the source's triple of refusals - empty `old_string`, zero matches and
//! ambiguous matches without `replace_all` - and its success wording/event.

use std::fs;

use serde_json::{Value, json};

use crate::tools::file_support::{
    decode_utf8, display_for, encode_text, ledger_key, normalize_encoding,
};
use crate::tools::{ToolEnv, ToolOutcome};

/// The terminator `text` uses most; `\n` when it uses none.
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
        "file_edit",
        format!("File edit failed: {display}"),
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
    let old_string = match arguments.get("old_string") {
        Some(Value::String(text)) => text.clone(),
        Some(_) => {
            return failure(
                &raw_path,
                "'old_string' must be a string.",
                "invalid_argument",
                vec![("argument", json!("old_string"))],
            );
        }
        None => {
            return failure(
                &raw_path,
                "'old_string' is required.",
                "invalid_argument",
                vec![("argument", json!("old_string"))],
            );
        }
    };
    if old_string.is_empty() {
        return failure(
            &raw_path,
            "'old_string' must not be empty.",
            "empty_old_string",
            vec![],
        );
    }
    let new_string = match arguments.get("new_string") {
        Some(Value::String(text)) => text.clone(),
        None | Some(Value::Null) => String::new(),
        Some(_) => {
            return failure(
                &raw_path,
                "'new_string' must be a string.",
                "invalid_argument",
                vec![("argument", json!("new_string"))],
            );
        }
    };
    let replace_all = arguments
        .get("replace_all")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let (encoding, _) = match normalize_encoding(arguments.get("encoding").and_then(Value::as_str))
    {
        Ok(value) => value,
        Err(error) => {
            return failure(
                &raw_path,
                &error.message,
                error.reason.as_deref().unwrap_or("invalid_argument"),
                vec![],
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
                "file_edit",
                format!("File edit denied: {raw_path}"),
                details,
            );
        }
    };
    let display = display_for(&env.access, &path);
    if !path.is_file() {
        let message = if path.exists() {
            "The target path is not a regular file."
        } else {
            "File not found."
        };
        let reason = if path.exists() {
            "not_a_file"
        } else {
            "file_not_found"
        };
        return failure(
            &display,
            message,
            reason,
            vec![("file_path", json!(display))],
        );
    }
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) => {
            return failure(
                &display,
                &format!("Cannot read file: {error}"),
                "io_error",
                vec![("file_path", json!(display))],
            );
        }
    };
    let (text, bom) = match decode_utf8(&bytes) {
        Ok(value) => value,
        Err(message) => {
            return failure(
                &display,
                &message,
                "decode_error",
                vec![("file_path", json!(display))],
            );
        }
    };
    let match_count = text.matches(&old_string).count();
    if match_count == 0 {
        return failure(
            &display,
            "'old_string' was not found; read the file again and copy the exact text, including \
             surrounding context.",
            "no_match",
            vec![
                ("file_path", json!(display)),
                ("match_count", json!(0)),
                ("encoding", json!(encoding)),
            ],
        );
    }
    if match_count > 1 && !replace_all {
        return failure(
            &display,
            &format!(
                "'old_string' matches {match_count} times; provide more surrounding context to \
                 make it unique, or pass replace_all=true to replace every occurrence."
            ),
            "multiple_matches",
            vec![
                ("file_path", json!(display)),
                ("match_count", json!(match_count)),
                ("encoding", json!(encoding)),
            ],
        );
    }
    let updated = if replace_all {
        text.replace(&old_string, &new_string)
    } else {
        text.replacen(&old_string, &new_string, 1)
    };
    if let Err(error) = fs::write(&path, encode_text(&updated, bom)) {
        return failure(
            &display,
            &format!("Cannot write file: {error}"),
            "io_error",
            vec![("file_path", json!(display))],
        );
    }
    let ending = dominant_line_ending(&text);
    // The content changed under the ledger's stamp; the next write needs a fresh read.
    let _ = ledger_key(&path);
    let details = json!({
        "success": true,
        "file_path": display,
        "bom": bom,
        "encoding": encoding,
        "inserted_line_ending": ending,
        "match_count": match_count,
        "new_string": new_string,
        "old_string": old_string,
        "original_file": text,
        "replace_all": replace_all,
    });
    ToolOutcome::with_event(
        format!("The file {display} has been updated successfully."),
        "file_edit",
        format!("File edit: {display}"),
        details,
    )
}
