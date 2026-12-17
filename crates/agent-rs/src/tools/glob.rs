//! `glob`: find files by pattern, from `agent/tools/glob/`.
//!
//! Kept from the source: nothing is filtered out implicitly (no `.gitignore`, no
//! hidden-file skip), symlinked directories are not descended into, project files
//! rank ahead of generated trees and then newest first, and the result list is
//! bounded with a `truncated` flag. Pattern matching uses the `glob` crate's
//! matcher with `*` kept inside a path segment and `**` crossing segments.

use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use glob::{MatchOptions, Pattern};
use serde_json::{Value, json};
use walkdir::WalkDir;

use crate::file_access::{display_path, is_within};
use crate::tools::file_support::error_payload;
use crate::tools::{ToolEnv, ToolOutcome};

const MAX_RESULTS: usize = 1000;
const MAX_SCANNED: usize = 20_000;
const GENERATED_DIRS: [&str; 8] = [
    "node_modules",
    "dist",
    "build",
    "target",
    "vendor",
    "__pycache__",
    ".venv",
    "venv",
];

fn invalid(message: &str, argument: &str) -> ToolOutcome {
    ToolOutcome::from_payload(&error_payload(
        message,
        "invalid_argument",
        None,
        vec![("argument", json!(argument))],
    ))
}

fn is_generated(relative: &str) -> bool {
    relative
        .split('/')
        .any(|part| GENERATED_DIRS.contains(&part))
}

fn mtime_ns(path: &Path) -> u128 {
    std::fs::metadata(path)
        .ok()
        .and_then(|metadata| metadata.modified().ok())
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_nanos())
        .unwrap_or(0)
}

pub fn execute(env: &ToolEnv, arguments: &Value) -> ToolOutcome {
    let pattern = match arguments.get("pattern") {
        Some(Value::String(text)) if !text.trim().is_empty() => text.trim().to_string(),
        Some(Value::String(_)) => return invalid("'pattern' must not be empty.", "pattern"),
        Some(_) => return invalid("'pattern' must be a string.", "pattern"),
        None => return invalid("'pattern' must be a string.", "pattern"),
    };
    let raw_path = arguments
        .get("path")
        .and_then(Value::as_str)
        .filter(|text| !text.trim().is_empty())
        .unwrap_or(".");
    let (root, _) = match env.access.resolve_read_path(raw_path) {
        Ok(resolved) => resolved,
        Err(denied) => return ToolOutcome::from_payload(&denied.to_json()),
    };
    if !root.exists() {
        return ToolOutcome::from_payload(&error_payload(
            "Search path not found.",
            "path_not_found",
            Some(&display_path(&root, env.access.workspace.as_deref())),
            vec![],
        ));
    }
    if !root.is_dir() {
        return ToolOutcome::from_payload(&error_payload(
            "Search path is not a directory; pass a directory in 'path' (or drop it) and \
             describe the files with 'pattern'.",
            "not_a_directory",
            Some(&display_path(&root, env.access.workspace.as_deref())),
            vec![],
        ));
    }
    let matcher = match Pattern::new(&pattern) {
        Ok(matcher) => matcher,
        Err(_) => {
            // The source treats a malformed glob as matching nothing, not an error.
            return ToolOutcome::from_payload(&json!({
                "pattern": pattern,
                "path": raw_path,
                "filenames": Vec::<String>::new(),
                "num_files": 0,
                "duration_ms": 0,
                "truncated": false,
            }));
        }
    };
    let options = MatchOptions {
        case_sensitive: !cfg!(windows),
        require_literal_separator: true,
        require_literal_leading_dot: false,
    };
    let mut matches: Vec<(bool, u128, String, PathBuf)> = Vec::new();
    let mut scanned = 0_usize;
    let mut stopped_early = false;
    for entry in WalkDir::new(&root)
        .follow_links(false)
        .into_iter()
        .filter_map(Result::ok)
    {
        scanned += 1;
        if scanned > MAX_SCANNED {
            stopped_early = true;
            break;
        }
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        if !env.access.is_permitted(path, "read") {
            continue;
        }
        if !is_within(path, &root) {
            continue;
        }
        let Ok(relative) = path.strip_prefix(&root) else {
            continue;
        };
        let relative_text = relative.to_string_lossy().replace('\\', "/");
        let name = entry.file_name().to_string_lossy();
        let name_text = name.as_ref();
        if !(matcher.matches_with(&relative_text, options)
            || matcher.matches_with(name_text, options))
        {
            continue;
        }
        let display = display_path(path, env.access.workspace.as_deref().or(Some(&root)));
        matches.push((
            is_generated(&relative_text),
            mtime_ns(path),
            display,
            path.to_path_buf(),
        ));
    }
    matches.sort_by(|left, right| {
        left.0
            .cmp(&right.0)
            .then_with(|| right.1.cmp(&left.1))
            .then_with(|| left.2.cmp(&right.2))
    });
    let matched_count = matches.len();
    let truncated = stopped_early || matched_count > MAX_RESULTS;
    let filenames: Vec<String> = matches
        .into_iter()
        .take(MAX_RESULTS)
        .map(|(_, _, display, _)| display)
        .collect();
    let payload = json!({
        "pattern": pattern,
        "path": raw_path,
        "filenames": filenames,
        "num_files": filenames.len(),
        "duration_ms": 0,
        "truncated": truncated,
    });
    ToolOutcome::from_payload(&payload)
}
