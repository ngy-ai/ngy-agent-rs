//! `edit_file`: exact-string replacement at the byte level, from
//! `agent/tools/edit_file/`.
//!
//! The pipeline is split into a side-effect-free preparation step (read, match,
//! splice, diff) and the write, so the confirmation dialog can show the exact
//! `gitDiff` before the user decides. Untouched bytes survive, inserted text
//! adopts the file's dominant line ending, and a file changed on disk after it
//! was read is refused.

use std::fs;
use std::path::PathBuf;

use serde_json::{Map, Value, json};

use crate::text_encoding::{TextEncodingError, decode_file_bytes, encode_text};
use crate::tools::file_patch::{
    apply_line_ending, collapsed_groups, dominant_line_ending, edit_git_diff,
    edit_structured_patch, offsets_from_lines, split_lines,
};
use crate::tools::file_support::{display_for, file_stamp, ledger_key, write_atomically};
use crate::tools::{ReadStamp, ToolEnv, ToolOutcome};

const FILE_CHANGED: &str =
    "The file changed on disk after it was read; read it again before editing.";

fn failure(display: &str, message: &str, reason: &str, extra: Vec<(&str, Value)>) -> ToolOutcome {
    let mut details = Map::new();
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

fn encoding_failure(display: &str, error: &TextEncodingError) -> ToolOutcome {
    let mut details = Map::new();
    details.insert("success".to_string(), json!(false));
    for (key, value) in error.to_dict() {
        details.insert(key, value);
    }
    ToolOutcome::with_event(
        format!("Error: {}", error.message),
        "file_edit",
        format!("File edit failed: {display}"),
        Value::Object(details),
    )
}

/// Replace only the matched byte ranges, copying every other byte verbatim
/// (`agent/tools/edit_file/replace.py::splice_bytes`). Rewriting the whole
/// file through decode/encode would alter untouched bytes on encodings whose
/// pair is not a bijection (ADR 0002).
fn splice_bytes(
    raw: &[u8],
    text: &str,
    bom: &[u8],
    encoding: &str,
    spans: &[usize],
    old_string: &str,
    inserted: &str,
    display: &str,
) -> Result<Vec<u8>, ToolOutcome> {
    let body = &raw[bom.len()..];
    let old_bytes =
        encode_text(old_string, encoding).map_err(|error| encoding_failure(display, &error))?;
    let new_bytes =
        encode_text(inserted, encoding).map_err(|error| encoding_failure(display, &error))?;
    let mut parts: Vec<&[u8]> = Vec::new();
    let mut byte_cursor = 0_usize;
    let mut char_cursor = 0_usize;
    for start in spans {
        let prefix = encode_text(&text[char_cursor..*start], encoding)
            .map_err(|error| encoding_failure(display, &error))?;
        let byte_start = byte_cursor + prefix.len();
        let byte_end = byte_start + old_bytes.len();
        if body.get(byte_start..byte_end) != Some(old_bytes.as_slice()) {
            return Err(failure(
                display,
                &format!(
                    "The bytes behind 'old_string' do not match a canonical {encoding} sequence, \
                     so this edit cannot be applied byte-for-byte. Rewrite the file as UTF-8 first."
                ),
                "encoding_mismatch",
                vec![
                    ("file_path", json!(display)),
                    ("encoding", json!(encoding)),
                ],
            ));
        }
        parts.push(&body[byte_cursor..byte_start]);
        parts.push(&new_bytes);
        byte_cursor = byte_end;
        char_cursor = start + old_string.len();
    }
    parts.push(&body[byte_cursor..]);
    let mut out = Vec::with_capacity(bom.len() + body.len() + new_bytes.len());
    out.extend_from_slice(bom);
    for part in parts {
        out.extend_from_slice(part);
    }
    Ok(out)
}

struct PreparedEdit {
    path: PathBuf,
    display: String,
    before: ReadStamp,
    encoding: String,
    bom: bool,
    inserted_line_ending: &'static str,
    match_count: usize,
    original_text: String,
    updated_bytes: Vec<u8>,
    git_diff: String,
    structured_patch: Vec<Value>,
}

/// Do everything except the write. Errors are returned as the tool outcome the
/// caller would show, so the preview can simply ignore them.
fn prepare_edit(env: &ToolEnv, arguments: &Value) -> Result<PreparedEdit, ToolOutcome> {
    let raw_path = match arguments.get("file_path") {
        Some(Value::String(text)) if !text.trim().is_empty() => text.clone(),
        Some(Value::String(_)) => {
            return Err(failure(
                "",
                "'file_path' must be a non-empty string.",
                "invalid_argument",
                vec![("argument", json!("file_path"))],
            ));
        }
        Some(other) => {
            return Err(failure(
                &pycompat::str_of(other),
                "'file_path' must be a non-empty string.",
                "invalid_argument",
                vec![("argument", json!("file_path"))],
            ));
        }
        None => {
            return Err(failure(
                "",
                "'file_path' must be a non-empty string.",
                "invalid_argument",
                vec![("argument", json!("file_path"))],
            ));
        }
    };
    let old_string = match arguments.get("old_string") {
        Some(Value::String(text)) => text.clone(),
        Some(_) => {
            return Err(failure(
                &raw_path,
                "'old_string' must be a string.",
                "invalid_argument",
                vec![("argument", json!("old_string"))],
            ));
        }
        None => {
            return Err(failure(
                &raw_path,
                "'old_string' is required.",
                "invalid_argument",
                vec![("argument", json!("old_string"))],
            ));
        }
    };
    if old_string.is_empty() {
        return Err(failure(
            &raw_path,
            "'old_string' must not be empty.",
            "empty_old_string",
            vec![],
        ));
    }
    let new_string = match arguments.get("new_string") {
        None => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(_) => {
            return Err(failure(
                &raw_path,
                "'new_string' must be a string.",
                "invalid_argument",
                vec![("argument", json!("new_string"))],
            ));
        }
    };
    if old_string == new_string {
        return Err(failure(
            &raw_path,
            "'old_string' and 'new_string' are identical; there is nothing to change.",
            "identical_strings",
            vec![],
        ));
    }
    let replace_all = match arguments.get("replace_all") {
        None => false,
        Some(Value::Bool(flag)) => *flag,
        Some(_) => {
            return Err(failure(
                &raw_path,
                "'replace_all' must be a boolean.",
                "invalid_argument",
                vec![("argument", json!("replace_all"))],
            ));
        }
    };
    let raw_encoding = match arguments.get("encoding") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => Some(text.as_str()),
        Some(_) => {
            return Err(failure(
                &raw_path,
                "'encoding' must be a string.",
                "invalid_argument",
                vec![("argument", json!("encoding"))],
            ));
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
            return Err(ToolOutcome::with_event(
                format!("Error: {}", denied.message),
                "file_edit",
                format!("File edit denied: {raw_path}"),
                details,
            ));
        }
    };
    let display = display_for(&env.access, &path);
    if !path.exists() {
        let mut extra = vec![("file_path", json!(display))];
        if raw_path != raw_path.trim() {
            extra.push((
                "hint",
                json!(format!(
                    "The path carries surrounding whitespace; retry with {}.",
                    pycompat::repr(&Value::String(raw_path.trim().to_string()))
                )),
            ));
        }
        return Err(failure(
            &display,
            "File not found.",
            "file_not_found",
            extra,
        ));
    }
    if !path.is_file() {
        return Err(failure(
            &display,
            "Path is not a regular file (directories and special files are not supported).",
            "not_a_file",
            vec![("file_path", json!(display))],
        ));
    }
    let before = match file_stamp(&path) {
        Some(stamp) => stamp,
        None => {
            return Err(failure(
                &display,
                "Cannot read file: file has no metadata.",
                "read_failed",
                vec![("file_path", json!(display))],
            ));
        }
    };
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) => {
            return Err(failure(
                &display,
                &format!("Cannot read file: {error}"),
                "read_failed",
                vec![("file_path", json!(display))],
            ));
        }
    };
    let decoded = match decode_file_bytes(&bytes, raw_encoding) {
        Ok(decoded) => decoded,
        Err(error) => return Err(encoding_failure(&raw_path, &error)),
    };
    let bom = decoded.has_bom();
    let encoding = decoded.encoding;
    let bom_bytes = decoded.bom;
    let text = decoded.text;

    let all_spans: Vec<usize> = text
        .match_indices(&old_string)
        .map(|(offset, _)| offset)
        .collect();
    let match_count = all_spans.len();
    if match_count == 0 {
        return Err(failure(
            &display,
            "'old_string' was not found; read the file again and copy the exact text, including \
             surrounding context.",
            "no_match",
            vec![
                ("file_path", json!(display)),
                ("match_count", json!(0)),
                ("encoding", json!(encoding)),
            ],
        ));
    }
    if match_count > 1 && !replace_all {
        return Err(failure(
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
        ));
    }
    let spans: Vec<usize> = if replace_all {
        all_spans
    } else {
        vec![all_spans[0]]
    };

    let inserted_line_ending = dominant_line_ending(&text);
    let inserted = apply_line_ending(&new_string, inserted_line_ending);
    let mut updated_text = String::with_capacity(text.len() + inserted.len());
    let mut cursor = 0_usize;
    for start in &spans {
        updated_text.push_str(&text[cursor..*start]);
        updated_text.push_str(&inserted);
        cursor = start + old_string.len();
    }
    updated_text.push_str(&text[cursor..]);
    let updated_bytes = splice_bytes(
        &bytes,
        &text,
        &bom_bytes,
        &encoding,
        &spans,
        &old_string,
        &inserted,
        &display,
    )?;
    match decode_file_bytes(&updated_bytes, Some(&encoding)) {
        Ok(check) if check.text == updated_text => {}
        _ => {
            return Err(failure(
                &display,
                "The byte-level write does not reproduce the expected text; refusing to write.",
                "encoding_mismatch",
                vec![
                    ("file_path", json!(display)),
                    ("encoding", json!(encoding)),
                ],
            ));
        }
    }

    let old_lines = split_lines(&text);
    let new_lines = split_lines(&updated_text);
    let old_offsets = offsets_from_lines(&old_lines);
    let new_offsets = offsets_from_lines(&new_lines);
    let groups = collapsed_groups(
        &spans,
        old_string.len(),
        inserted.len(),
        &old_offsets,
        &new_offsets,
    );
    let git_diff = edit_git_diff(&display, &groups, &old_lines, &new_lines);
    let structured_patch = edit_structured_patch(&groups, &old_lines, &new_lines);

    Ok(PreparedEdit {
        path,
        display,
        before,
        encoding,
        bom,
        inserted_line_ending,
        match_count,
        original_text: text,
        updated_bytes,
        git_diff,
        structured_patch,
    })
}

/// The confirmation dialog's preview: the diff the edit will produce, without
/// writing anything. A failed preview is not a gate; the tool reports the real
/// error after the user allows it.
pub fn build_preview(env: &ToolEnv, arguments: &Map<String, Value>) -> Map<String, Value> {
    let value = Value::Object(arguments.clone());
    match prepare_edit(env, &value) {
        Ok(prepared) => {
            let mut preview = Map::new();
            preview.insert("gitDiff".to_string(), json!(prepared.git_diff));
            preview.insert("match_count".to_string(), json!(prepared.match_count));
            preview.insert("encoding".to_string(), json!(prepared.encoding));
            preview
        }
        Err(_) => Map::new(),
    }
}

pub fn execute(env: &ToolEnv, arguments: &Value) -> ToolOutcome {
    let prepared = match prepare_edit(env, arguments) {
        Ok(prepared) => prepared,
        Err(outcome) => return outcome,
    };
    commit_edit(env, prepared, arguments)
}

fn commit_edit(env: &ToolEnv, prepared: PreparedEdit, arguments: &Value) -> ToolOutcome {
    if file_stamp(&prepared.path) != Some(prepared.before) {
        return failure(
            &prepared.display,
            FILE_CHANGED,
            "file_changed",
            vec![("file_path", json!(prepared.display))],
        );
    }

    let key = ledger_key(&prepared.path);
    let had_read = env.has_full_read(&key, prepared.before);
    if let Err(error) = write_atomically(&prepared.path, &prepared.updated_bytes) {
        return failure(
            &prepared.display,
            &format!("Cannot write file: {error}"),
            "write_failed",
            vec![("path", json!(prepared.display))],
        );
    }
    if had_read && let Some(stamp) = file_stamp(&prepared.path) {
        env.record_read(&key, stamp);
    }

    let old_string = arguments
        .get("old_string")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let new_string = arguments
        .get("new_string")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let replace_all = arguments
        .get("replace_all")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    let mut details = Map::new();
    details.insert("success".to_string(), json!(true));
    details.insert("file_path".to_string(), json!(prepared.display));
    details.insert("encoding".to_string(), json!(prepared.encoding));
    details.insert("bom".to_string(), json!(prepared.bom));
    details.insert("old_string".to_string(), json!(old_string));
    details.insert("new_string".to_string(), json!(new_string));
    details.insert(
        "inserted_line_ending".to_string(),
        json!(prepared.inserted_line_ending),
    );
    details.insert("replace_all".to_string(), json!(replace_all));
    details.insert("match_count".to_string(), json!(prepared.match_count));
    details.insert("original_file".to_string(), json!(prepared.original_text));
    details.insert(
        "structured_patch".to_string(),
        Value::Array(prepared.structured_patch),
    );
    details.insert("gitDiff".to_string(), json!(prepared.git_diff));

    ToolOutcome::with_event(
        format!(
            "The file {} has been updated successfully.",
            prepared.display
        ),
        "file_edit",
        format!("File edit: {}", prepared.display),
        Value::Object(details),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_changed_after_preparation_is_refused() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("notes.txt");
        fs::write(&path, "alpha\n").expect("write file");
        let env = ToolEnv::new(
            Some(dir.path().to_str().expect("utf8 workspace")),
            crate::tools::PermissionMode::DenyAll,
        );
        let arguments = json!({
            "file_path": "notes.txt",
            "old_string": "alpha",
            "new_string": "beta",
        });
        let prepared = prepare_edit(&env, &arguments).expect("prepare");
        fs::write(&path, "changed on disk\n").expect("external write");

        let outcome = commit_edit(&env, prepared, &arguments);
        assert_eq!(outcome.details["reason"], "file_changed");
        assert_eq!(outcome.details["success"], false);
        assert_eq!(
            fs::read_to_string(&path).expect("read back"),
            "changed on disk\n"
        );
    }
}
