//! `read_file`: read a text file as numbered lines, from `agent/tools/read_file/`.
//!
//! Kept from the source: workspace confinement, BOM / explicit-encoding
//! decoding, 1-based `offset`/`limit` windows, original line endings with
//! right-aligned `N\tline` rendering, the binary sniff and the full-read ledger
//! entry that later lets `write_file` overwrite or `delete_file` remove the
//! file, and the three-stage token budget check (`token_budget::check_text_for`).
//!
//! A `limit` read streams the file line by line and stops as soon as the range
//! is settled, so files larger than the 256 KiB full-read ceiling stay
//! readable (source `_read_slice`, ADR-284).

use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use serde_json::{Value, json};

use crate::text_encoding::{
    BINARY_SNIFF_BYTES, DEFAULT_ENCODING, IncrementalDecoder, canonical_encoding,
    decode_error_payload, detect_bom, encode_text, looks_binary, suggest_encodings,
};
use crate::token_budget::{MAX_BYTES_PER_TOKEN, resolve_max_tokens};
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

/// Move every complete line (`\r\n`, `\n` or `\r` ended) out of `buffer`,
/// keeping each line's own ending. A trailing `\r` waits for the next chunk
/// unless `at_eof`, because it may be the first half of `\r\n`.
fn take_complete_lines(buffer: &mut String, at_eof: bool) -> Vec<String> {
    let bytes = buffer.as_bytes();
    let mut lines = Vec::new();
    let mut start = 0_usize;
    let mut index = 0_usize;
    while index < bytes.len() {
        match bytes[index] {
            b'\r' => {
                if index + 1 < bytes.len() {
                    let end = if bytes[index + 1] == b'\n' {
                        index + 2
                    } else {
                        index + 1
                    };
                    lines.push(buffer[start..end].to_string());
                    start = end;
                    index = end;
                } else if at_eof {
                    lines.push(buffer[start..=index].to_string());
                    start = index + 1;
                    index += 1;
                } else {
                    break;
                }
            }
            b'\n' => {
                lines.push(buffer[start..=index].to_string());
                start = index + 1;
                index += 1;
            }
            _ => index += 1,
        }
    }
    if at_eof && start < buffer.len() {
        lines.push(buffer[start..].to_string());
        start = buffer.len();
    }
    if start > 0 {
        buffer.drain(..start);
    }
    lines
}

/// What one read produced, before formatting: selected lines, the line count
/// scanned (all lines unless `has_more`), whether another line exists, and the
/// encoded bytes of the selected lines.
struct ReadLines {
    lines: Vec<String>,
    total_lines: i64,
    has_more: bool,
    bytes_read: usize,
}

/// Stream decoded lines from `path` (source `_read_slice` / `_read_to_end`).
///
/// `count` is `None` for a whole-file read; `byte_limit` is then `None` too.
/// With a `limit`, iteration stops after `count` selected lines plus the one
/// look-ahead line that decides `has_more`, and a range whose encoded bytes
/// exceed `byte_limit` is refused with the source's error payload.
#[allow(clippy::too_many_arguments)]
fn read_lines(
    path: &Path,
    display: &str,
    encoding: &str,
    bom_len: usize,
    head: &[u8],
    start: usize,
    count: Option<usize>,
    byte_limit: Option<usize>,
) -> Result<ReadLines, Value> {
    let read_error = |error: std::io::Error| {
        error_payload(
            &format!("Cannot read file: {error}"),
            "io_error",
            Some(display),
            vec![],
        )
    };
    let mut reader = fs::File::open(path).map_err(read_error)?;
    if bom_len > 0 {
        reader
            .seek(SeekFrom::Start(bom_len as u64))
            .map_err(read_error)?;
    }
    let mut decoder = IncrementalDecoder::new(encoding);
    let mut buffer = String::new();
    let mut chunk = vec![0_u8; BINARY_SNIFF_BYTES];
    let mut lines: Vec<String> = Vec::new();
    let mut bytes_read = 0_usize;
    let mut line_no = 0_usize;
    let mut has_more = false;
    // CPython's `TextIOWrapper` decodes in 8 KiB buffers and reports the
    // invalid byte relative to the buffer that held it (after any BOM); a
    // trailing incomplete sequence at EOF reports 0. Mirror that so
    // `byte_offset` matches the source payload.
    let mut chunk_start = bom_len;
    loop {
        let read = match reader.read(&mut chunk) {
            Ok(0) => None,
            Ok(size) => Some(size),
            Err(error) => return Err(read_error(error)),
        };
        let at_eof = read.is_none();
        let decoded = match read {
            Some(size) => decoder
                .decode(&chunk[..size], &mut buffer)
                .map_err(|offset| offset.saturating_sub(chunk_start)),
            None => decoder.finish(&mut buffer).map_err(|_| 0),
        };
        if let Some(size) = read {
            chunk_start += size;
        }
        if let Err(offset) = decoded {
            return Err(decode_error_payload(encoding, offset, head, display));
        }
        let mut stopped = false;
        for line in take_complete_lines(&mut buffer, at_eof) {
            line_no += 1;
            if line_no < start {
                continue;
            }
            if let Some(count) = count
                && lines.len() >= count
            {
                has_more = true;
                stopped = true;
                break;
            }
            let size = encode_text(&line, encoding)
                .map(|encoded| encoded.len())
                .unwrap_or(line.len());
            if let Some(byte_limit) = byte_limit
                && bytes_read + size > byte_limit
            {
                return Err(json!({
                    "error": "Requested line range is too large to return in one call; narrow 'offset'/'limit' and try again.",
                    "byte_limit": byte_limit,
                }));
            }
            bytes_read += size;
            lines.push(line);
        }
        if stopped || at_eof {
            break;
        }
    }
    // The source checks after reading: a full read from line 1 accepts an empty
    // file, while a limited read treats even line 1 of an empty file as past the
    // end (`start > scanned`, with `scanned == 0`).
    if lines.is_empty() {
        let past_end = if count.is_some() {
            start > line_no
        } else {
            start > line_no.max(1)
        };
        if past_end {
            return Err(json!({
                "error": "Requested 'offset' is past the end of the file.",
                "offset": start,
                "total_lines": line_no,
                "path": display,
            }));
        }
    }
    Ok(ReadLines {
        lines,
        total_lines: line_no as i64,
        has_more,
        bytes_read,
    })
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
    // The source reads the 8 KiB head and checks BOM / binary / encoding before
    // it looks at the file size, so a huge binary or unknown-encoding file
    // reports that error rather than `file_too_large`.
    let head = match fs::File::open(&path).and_then(|mut file| {
        let mut head = vec![0_u8; BINARY_SNIFF_BYTES];
        let size = file.read(&mut head)?;
        head.truncate(size);
        Ok(head)
    }) {
        Ok(head) => head,
        Err(error) => {
            return fail(error_payload(
                &format!("Cannot read file: {error}"),
                "io_error",
                Some(&display),
                vec![],
            ));
        }
    };
    let bom_hit = detect_bom(&head);
    if bom_hit.is_none() && looks_binary(&head) {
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
    let (encoding, bom_len) = match bom_hit {
        Some((bom, bom_encoding)) => (bom_encoding.to_string(), bom.len()),
        None => {
            let trimmed = raw_encoding.unwrap_or(DEFAULT_ENCODING).trim();
            let requested = if trimmed.is_empty() {
                DEFAULT_ENCODING
            } else {
                trimmed
            };
            match canonical_encoding(requested) {
                Some(canonical) => (canonical, 0),
                None => {
                    return fail(json!({
                        "error": format!(
                            "Unknown encoding {}.",
                            pycompat::repr(&Value::String(requested.to_string()))
                        ),
                        "reason": "unknown_encoding",
                        "path": display,
                        "suggested_encodings": suggest_encodings(&head),
                    }));
                }
            }
        }
    };
    let bom = bom_hit.is_some();
    let budget = resolve_max_tokens(env.read_max_tokens());
    let slice_limit = limit.map(|_| {
        let budget_bytes = (budget.max(0) as u64).saturating_mul(MAX_BYTES_PER_TOKEN as u64);
        MAX_FILE_BYTES.min(budget_bytes) as usize
    });
    if limit.is_none() && metadata.len() > MAX_FILE_BYTES {
        return fail(json!({
            "error": "File is too large to read as a whole; request an explicit 'limit' or a narrower 'offset'.",
            "file_bytes": metadata.len(),
            "byte_limit": MAX_FILE_BYTES,
        }));
    }
    let read = match read_lines(
        &path,
        &display,
        &encoding,
        bom_len,
        &head,
        offset.max(1) as usize,
        limit.map(|count| count as usize),
        slice_limit,
    ) {
        Ok(read) => read,
        Err(payload) => return fail(payload),
    };
    let selected = read.lines;
    let has_more = read.has_more;
    let total_lines = read.total_lines;
    let bytes_read = read.bytes_read;
    let width = if selected.is_empty() {
        1
    } else {
        (offset.max(1) as usize + selected.len() - 1)
            .to_string()
            .len()
    };
    let mut content = String::new();
    for (position, raw_line) in selected.iter().enumerate() {
        let number = offset.max(1) as usize + position;
        let (body, ending) = split_ending(raw_line);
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
        offset.max(1) + returned_lines - 1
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
