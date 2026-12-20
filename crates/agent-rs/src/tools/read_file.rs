//! `read_file`: read a text file as numbered lines, from `agent/tools/read_file/`.
//!
//! Kept from the source: workspace confinement, BOM / explicit-encoding
//! decoding, 1-based `offset`/`limit` windows, original line endings with
//! right-aligned `N\tline` rendering, the binary sniff and the full-read ledger
//! entry that later lets `write_file` overwrite or `delete_file` remove the
//! file, and the three-stage token budget check (`token_budget::check_text_for`).

use std::fs;

use serde_json::{Value, json};

use crate::text_encoding::{
    BINARY_SNIFF_BYTES, DEFAULT_ENCODING, canonical_encoding, decode_file_bytes, detect_bom,
    encode_text, error_payload_with_path, looks_binary, suggest_encodings,
};
use crate::tools::file_support::{display_for, error_payload, file_stamp, ledger_key};
use crate::tools::{ToolEnv, ToolOutcome};

const MAX_FILE_BYTES: u64 = 256 * 1024;

fn fail(payload: Value) -> ToolOutcome {
    ToolOutcome::from_payload(&payload)
}

fn invalid(message: String, argument: &str) -> ToolOutcome {
    fail(error_payload(
        &message,
        "invalid_argument",
        None,
        vec![("argument", json!(argument))],
    ))
}

/// Python `int(value)` for the subset accepted in JSON arguments: numbers and
/// numeric strings (whitespace allowed); floats truncate toward zero.
fn coerce_int(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => number
            .as_i64()
            .or_else(|| number.as_f64().map(|float| float as i64)),
        Value::String(text) => text.trim().parse::<i64>().ok(),
        Value::Bool(flag) => Some(i64::from(*flag)),
        _ => None,
    }
}

/// Split text on `\r\n`, `\n` and `\r`, keeping each line's own ending.
fn split_lines_keepends(text: &str) -> Vec<&str> {
    let mut lines = Vec::new();
    let bytes = text.as_bytes();
    let mut start = 0_usize;
    let mut index = 0_usize;
    while index < bytes.len() {
        match bytes[index] {
            b'\r' => {
                let end = if bytes.get(index + 1) == Some(&b'\n') {
                    index + 2
                } else {
                    index + 1
                };
                lines.push(&text[start..end]);
                start = end;
                index = end;
            }
            b'\n' => {
                lines.push(&text[start..=index]);
                start = index + 1;
                index += 1;
            }
            _ => index += 1,
        }
    }
    if start < text.len() {
        lines.push(&text[start..]);
    }
    lines
}

fn split_ending(line: &str) -> (&str, &str) {
    if let Some(body) = line.strip_suffix("\r\n") {
        (body, "\r\n")
    } else if let Some(body) = line.strip_suffix('\n') {
        (body, "\n")
    } else if let Some(body) = line.strip_suffix('\r') {
        (body, "\r")
    } else {
        (line, "")
    }
}

pub fn execute(env: &ToolEnv, arguments: &Value) -> ToolOutcome {
    let raw_path = match arguments.get("file_path") {
        Some(Value::String(text)) => text.clone(),
        Some(_) => return invalid("'file_path' must be a string.".to_string(), "file_path"),
        None => return invalid("'file_path' is required.".to_string(), "file_path"),
    };
    if raw_path.trim().is_empty() {
        return invalid("'file_path' must not be empty.".to_string(), "file_path");
    }
    let raw_offset = arguments.get("offset");
    let raw_limit = arguments.get("limit");
    let offset = match raw_offset {
        None | Some(Value::Null) => 1_i64,
        Some(value) => match coerce_int(value) {
            Some(number) => number.max(1),
            None => return invalid("'offset' must be an integer.".to_string(), "offset"),
        },
    };
    let limit = match raw_limit {
        None | Some(Value::Null) => None,
        Some(value) => match coerce_int(value) {
            Some(number) if number > 0 => Some(number),
            Some(_) => None,
            None => return invalid("'limit' must be an integer.".to_string(), "limit"),
        },
    };

    let (path, _root) = match env.access.resolve_read_path(&raw_path) {
        Ok(resolved) => resolved,
        Err(denied) => return fail(denied.to_json()),
    };
    let display = display_for(&env.access, &path);
    let metadata = match fs::metadata(&path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return fail(error_payload(
                "File not found.",
                "file_not_found",
                Some(&display),
                vec![],
            ));
        }
        Err(error) => {
            return fail(error_payload(
                &format!("Cannot stat file: {error}"),
                "io_error",
                Some(&display),
                vec![],
            ));
        }
    };
    if !metadata.is_file() {
        return fail(error_payload(
            "Path is not a regular file (directories and special files are not supported).",
            "not_a_file",
            Some(&display),
            vec![],
        ));
    }
    if metadata.len() > MAX_FILE_BYTES {
        return fail(error_payload(
            "File is too large to read as a whole; request an explicit 'limit' or a narrower 'offset'.",
            "file_too_large",
            None,
            vec![
                ("file_bytes", json!(metadata.len())),
                ("byte_limit", json!(MAX_FILE_BYTES)),
            ],
        ));
    }
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) => {
            return fail(error_payload(
                &format!("Cannot read file: {error}"),
                "io_error",
                Some(&display),
                vec![],
            ));
        }
    };
    let head = &bytes[..bytes.len().min(BINARY_SNIFF_BYTES)];
    let bom_hit = detect_bom(head);
    if bom_hit.is_none() && looks_binary(head) {
        return fail(error_payload(
            "File looks binary; only text files can be read.",
            "binary_file",
            Some(&display),
            vec![],
        ));
    }
    let raw_encoding = match arguments.get("encoding") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => Some(text.as_str()),
        Some(_) => {
            if bom_hit.is_some() {
                None
            } else {
                return fail(error_payload(
                    "'encoding' must be a string.",
                    "invalid_argument",
                    Some(&display),
                    vec![],
                ));
            }
        }
    };
    let requested = match bom_hit {
        Some(_) => None,
        None => {
            let trimmed = raw_encoding.unwrap_or(DEFAULT_ENCODING).trim();
            let requested = if trimmed.is_empty() {
                DEFAULT_ENCODING
            } else {
                trimmed
            };
            if canonical_encoding(requested).is_none() {
                return fail(json!({
                    "error": format!(
                        "Unknown encoding {}.",
                        pycompat::repr(&Value::String(requested.to_string()))
                    ),
                    "reason": "unknown_encoding",
                    "path": display,
                    "suggested_encodings": suggest_encodings(head),
                }));
            }
            Some(requested.to_string())
        }
    };
    let decoded = match decode_file_bytes(&bytes, requested.as_deref()) {
        Ok(decoded) => decoded,
        Err(error) => {
            let mut payload = error_payload_with_path(&error, &display);
            if let Some(map) = payload.as_object_mut() {
                map.insert(
                    "suggested_encodings".to_string(),
                    Value::Array(suggest_encodings(head)),
                );
            }
            return fail(payload);
        }
    };
    let bom = decoded.has_bom();
    let encoding = decoded.encoding;
    let text = decoded.text;
    let lines = split_lines_keepends(&text);
    let total_lines = lines.len() as i64;
    let start_index = (offset - 1).max(0) as usize;
    if lines.is_empty() {
        if start_index > 0 {
            return fail(json!({
                "error": "Requested 'offset' is past the end of the file.",
                "offset": offset,
                "total_lines": total_lines,
                "path": display,
            }));
        }
    } else if start_index >= lines.len() {
        return fail(json!({
            "error": "Requested 'offset' is past the end of the file.",
            "offset": offset,
            "total_lines": total_lines,
            "path": display,
        }));
    }
    let end_index = match limit {
        Some(count) => (start_index + count as usize).min(lines.len()),
        None => lines.len(),
    };
    let selected = &lines[start_index..end_index];
    let has_more = end_index < lines.len();
    let width = if selected.is_empty() {
        1
    } else {
        (start_index + selected.len()).to_string().len()
    };
    let mut content = String::new();
    let mut bytes_read = 0_usize;
    for (position, raw_line) in selected.iter().enumerate() {
        let number = start_index + position + 1;
        let (body, ending) = split_ending(raw_line);
        bytes_read += encode_text(raw_line, &encoding)
            .map(|encoded| encoded.len())
            .unwrap_or(raw_line.len());
        content.push_str(&format!("{number:>width$}\t{body}{ending}"));
    }
    let returned_lines = selected.len() as i64;
    let total_for_payload = if has_more {
        Value::Null
    } else {
        json!(total_lines)
    };
    let end_line = if returned_lines == 0 {
        offset
    } else {
        start_index as i64 + returned_lines
    };
    let report = crate::token_budget::check_text_for(
        &content,
        env.read_max_tokens(),
        &env.provider,
        &env.model,
    );
    if !report.ok {
        let mut payload = json!({
            "error": "Requested line range exceeds the output token budget; narrow 'offset'/'limit'.",
            "path": display,
        });
        if let (Some(map), Some(fields)) =
            (payload.as_object_mut(), report.to_json().as_object())
        {
            for (key, value) in fields {
                map.insert(key.clone(), value.clone());
            }
        }
        return fail(payload);
    }
    let budget = report.to_json();
    if limit.is_none() && offset == 1 {
        if let Some(stamp) = file_stamp(&path) {
            env.record_read(&ledger_key(&path), stamp);
        }
    }
    let payload = json!({
        "path": display,
        "encoding": encoding,
        "bom": bom,
        "start_line": offset,
        "end_line": end_line,
        "returned_lines": returned_lines,
        "total_lines": total_for_payload,
        "truncated": has_more && limit.is_some(),
        "file_bytes_read": bytes_read,
        "token_budget": budget,
        "content": content,
    });
    ToolOutcome::from_payload(&payload)
}
