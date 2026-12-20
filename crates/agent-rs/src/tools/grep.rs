//! `grep`: search file contents, from `agent/tools/grep/`.
//!
//! Ported modes: `files_with_matches` (default), `content` (ripgrep-like
//! `path:line:text`, `path-line-text` for context and `--` between groups) and
//! `count`. Kept from the source: `.git`-style trees and generated folders are
//! skipped for content searches, binary files are ignored while a BOM picks
//! the codec and everything else falls back to UTF-8 with replacement,
//! candidates are visited newest first, and a page that came up empty carries
//! the source's "no matches" hint. Timeout budgets and the `type` alias table
//! are simplified.

use std::path::{Path, PathBuf};
use std::time::{Instant, UNIX_EPOCH};

use glob::{MatchOptions, Pattern};
use regex::{Regex, RegexBuilder};
use serde_json::{Value, json};
use walkdir::WalkDir;

use crate::file_access::display_path;
use crate::text_encoding::decode_search_text;
use crate::tools::file_support::error_payload;
use crate::tools::{ToolEnv, ToolOutcome};

const MAX_COLUMNS: usize = 500;
const MAX_FILE_BYTES: u64 = 8 * 1024 * 1024;
const DEFAULT_HEAD_LIMIT: i64 = 100;
const SKIPPED_DIRS: [&str; 8] = [
    ".git",
    ".hg",
    ".svn",
    "node_modules",
    "dist",
    "build",
    "target",
    "__pycache__",
];
const HINT: &str = "No matches found. Files excluded by .gitignore or by the tool's own skip \
list are not searched; widen 'path', 'glob' or 'type' (or point 'path' at a skipped directory).";

fn invalid(message: &str, argument: &str) -> ToolOutcome {
    ToolOutcome::from_payload(&error_payload(
        message,
        "invalid_argument",
        None,
        vec![("argument", json!(argument))],
    ))
}

struct SearchOptions {
    pattern: String,
    raw_path: String,
    glob: Option<Pattern>,
    extension: Option<String>,
    output_mode: String,
    line_numbers: bool,
    multiline: bool,
    before: usize,
    after: usize,
    limit: Option<usize>,
    offset: usize,
}

fn parse_options(arguments: &Value) -> Result<SearchOptions, ToolOutcome> {
    let pattern = match arguments.get("pattern") {
        Some(Value::String(text)) if !text.is_empty() => text.clone(),
        Some(Value::String(_)) => return Err(invalid("'pattern' must not be empty.", "pattern")),
        Some(_) => return Err(invalid("'pattern' must be a string.", "pattern")),
        None => return Err(invalid("'pattern' is required.", "pattern")),
    };
    let raw_path = arguments
        .get("path")
        .and_then(Value::as_str)
        .filter(|text| !text.trim().is_empty())
        .unwrap_or(".")
        .to_string();
    let glob = match arguments.get("glob").and_then(Value::as_str) {
        Some(text) if !text.trim().is_empty() => match Pattern::new(text) {
            Ok(pattern) => Some(pattern),
            Err(_) => None,
        },
        _ => None,
    };
    let extension = arguments
        .get("type")
        .and_then(Value::as_str)
        .map(|text| text.trim().trim_start_matches('.').to_lowercase())
        .filter(|text| !text.is_empty());
    let output_mode = arguments
        .get("output_mode")
        .and_then(Value::as_str)
        .unwrap_or("files_with_matches")
        .to_string();
    if !matches!(
        output_mode.as_str(),
        "files_with_matches" | "content" | "count"
    ) {
        return Err(ToolOutcome::from_payload(&error_payload(
            &format!(
                "Unknown output_mode '{output_mode}'; use files_with_matches, content or count."
            ),
            "invalid_argument",
            None,
            vec![("argument", json!("output_mode"))],
        )));
    }
    let line_numbers = arguments
        .get("line_numbers")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let multiline = arguments
        .get("multiline")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let case_insensitive = arguments
        .get("case_insensitive")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let context = arguments
        .get("context")
        .and_then(Value::as_i64)
        .unwrap_or(0)
        .max(0) as usize;
    let before = arguments
        .get("before_context")
        .and_then(Value::as_i64)
        .map(|value| value.max(0) as usize)
        .unwrap_or(context);
    let after = arguments
        .get("after_context")
        .and_then(Value::as_i64)
        .map(|value| value.max(0) as usize)
        .unwrap_or(context);
    let head_limit = arguments
        .get("head_limit")
        .and_then(Value::as_i64)
        .unwrap_or(DEFAULT_HEAD_LIMIT);
    let limit = if head_limit <= 0 {
        None
    } else {
        Some(head_limit as usize)
    };
    let offset = arguments
        .get("offset")
        .and_then(Value::as_i64)
        .unwrap_or(0)
        .max(0) as usize;
    let _ = case_insensitive;
    Ok(SearchOptions {
        pattern,
        raw_path,
        glob,
        extension,
        output_mode,
        line_numbers,
        multiline,
        before,
        after,
        limit,
        offset,
    })
}

fn mtime_ns(path: &Path) -> u128 {
    std::fs::metadata(path)
        .ok()
        .and_then(|metadata| metadata.modified().ok())
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_nanos())
        .unwrap_or(0)
}

fn clip(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= MAX_COLUMNS {
        return text.to_string();
    }
    let head: String = chars[..MAX_COLUMNS].iter().collect();
    format!("{head}...")
}

fn skipped_name(name: &str) -> bool {
    name.starts_with('.') || SKIPPED_DIRS.contains(&name)
}

fn type_matches(extension: &str, path: &Path) -> bool {
    let actual = path
        .extension()
        .map(|ext| ext.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    match extension {
        "py" => actual == "py" || actual == "pyi",
        "js" => matches!(actual.as_str(), "js" | "jsx" | "mjs" | "cjs"),
        "ts" => matches!(actual.as_str(), "ts" | "tsx"),
        "rust" => actual == "rs",
        "rs" => actual == "rs",
        "json" => actual == "json",
        "md" => matches!(actual.as_str(), "md" | "markdown"),
        "toml" => actual == "toml",
        "yaml" | "yml" => matches!(actual.as_str(), "yaml" | "yml"),
        other => actual == other,
    }
}

fn collect_candidates(
    root: &Path,
    env: &ToolEnv,
    options: &SearchOptions,
) -> Vec<(PathBuf, String)> {
    let match_options = MatchOptions {
        case_sensitive: !cfg!(windows),
        require_literal_separator: true,
        require_literal_leading_dot: false,
    };
    let mut candidates: Vec<(u128, String, PathBuf)> = Vec::new();
    let mut scanned = 0_usize;
    let relative_root = env.access.workspace.as_deref();
    for entry in WalkDir::new(root)
        .follow_links(false)
        .into_iter()
        .filter_entry(|entry| {
            if entry.depth() == 0 {
                return true;
            }
            let name = entry.file_name().to_string_lossy();
            !skipped_name(&name)
        })
        .filter_map(Result::ok)
    {
        scanned += 1;
        if scanned > 20_000 {
            break;
        }
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        if !env.access.is_permitted(path, "read") {
            continue;
        }
        let Ok(relative) = path.strip_prefix(root) else {
            continue;
        };
        let relative_text = relative.to_string_lossy().replace('\\', "/");
        let name = entry.file_name().to_string_lossy().to_string();
        if let Some(glob) = &options.glob {
            if !(glob.matches_with(&relative_text, match_options)
                || glob.matches_with(&name, match_options))
            {
                continue;
            }
        }
        if let Some(extension) = &options.extension {
            if !type_matches(extension, path) {
                continue;
            }
        }
        let display = display_path(path, relative_root.or(Some(root)));
        candidates.push((mtime_ns(path), display, path.to_path_buf()));
    }
    candidates.sort_by(|left, right| right.0.cmp(&left.0).then_with(|| left.1.cmp(&right.1)));
    candidates
        .into_iter()
        .map(|(_, display, path)| (path, display))
        .collect()
}

fn load_lines(path: &Path) -> Option<(String, Vec<String>)> {
    let metadata = std::fs::metadata(path).ok()?;
    if metadata.len() > MAX_FILE_BYTES {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    let text = decode_search_text(&bytes)?;
    let lines: Vec<String> = if text.is_empty() {
        Vec::new()
    } else {
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        let mut split: Vec<String> = normalized.split('\n').map(str::to_string).collect();
        if split.last().is_some_and(|last| last.is_empty()) {
            split.pop();
        }
        split
    };
    Some((text, lines))
}

fn render_content(
    display: &str,
    text: &str,
    lines: &[String],
    regex: &Regex,
    options: &SearchOptions,
) -> Vec<String> {
    if options.multiline {
        let offsets = line_offsets(text);
        return regex
            .find_iter(text)
            .map(|found| {
                let line = line_number_at(&offsets, found.start());
                format!("{display}:{line}:{}", clip(found.as_str().trim_end()))
            })
            .collect();
    }
    let matched: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| regex.is_match(line))
        .map(|(index, _)| index)
        .collect();
    if matched.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut last_printed: isize = -1;
    for &index in &matched {
        let start = index.saturating_sub(options.before);
        let end = (index + options.after).min(lines.len().saturating_sub(1));
        if (options.before > 0 || options.after > 0)
            && last_printed >= 0
            && start as isize > last_printed + 1
        {
            out.push("--".to_string());
        }
        let from = (start as isize).max(last_printed + 1) as usize;
        for cursor in from..=end {
            let is_match = matched.binary_search(&cursor).is_ok();
            let line = &lines[cursor];
            if !options.line_numbers {
                out.push(format!("{display}:{}", clip(line)));
            } else {
                let marker = if is_match { ':' } else { '-' };
                out.push(format!(
                    "{display}{marker}{}{marker}{}",
                    cursor + 1,
                    clip(line)
                ));
            }
        }
        last_printed = end as isize;
    }
    out
}

fn line_offsets(text: &str) -> Vec<usize> {
    let mut offsets = vec![0_usize];
    for (index, byte) in text.bytes().enumerate() {
        if byte == b'\n' {
            offsets.push(index + 1);
        }
    }
    offsets
}

fn line_number_at(offsets: &[usize], byte_index: usize) -> usize {
    match offsets.binary_search(&byte_index) {
        Ok(position) => position + 1,
        Err(position) => position,
    }
}

pub fn execute(env: &ToolEnv, arguments: &Value) -> ToolOutcome {
    let started = Instant::now();
    let options = match parse_options(arguments) {
        Ok(options) => options,
        Err(outcome) => return outcome,
    };
    let case_insensitive = arguments
        .get("case_insensitive")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let regex = match RegexBuilder::new(&options.pattern)
        .case_insensitive(case_insensitive)
        .build()
    {
        Ok(regex) => regex,
        Err(error) => {
            return ToolOutcome::from_payload(&error_payload(
                &format!("Invalid regular expression: {error}"),
                "invalid_pattern",
                None,
                vec![("pattern", json!(options.pattern))],
            ));
        }
    };
    let (root, _) = match env.access.resolve_read_path(&options.raw_path) {
        Ok(resolved) => resolved,
        Err(denied) => return ToolOutcome::from_payload(&denied.to_json()),
    };
    if !root.exists() {
        return ToolOutcome::from_payload(&error_payload(
            "Search path not found.",
            "path_not_found",
            Some(&options.raw_path),
            vec![],
        ));
    }
    let mut candidates: Vec<(PathBuf, String)> = if root.is_dir() {
        collect_candidates(&root, env, &options)
    } else {
        let display = display_path(&root, env.access.workspace.as_deref());
        vec![(root.clone(), display)]
    };
    candidates.sort_by(|left, right| {
        mtime_ns(&right.0)
            .cmp(&mtime_ns(&left.0))
            .then_with(|| left.1.cmp(&right.1))
    });
    let duration_ms = || started.elapsed().as_millis() as i64;
    match options.output_mode.as_str() {
        "files_with_matches" => {
            let mut found: Vec<String> = Vec::new();
            for (path, display) in &candidates {
                let Some((text, lines)) = load_lines(path) else {
                    continue;
                };
                let matched = if options.multiline {
                    regex.is_match(&text)
                } else {
                    lines.iter().any(|line| regex.is_match(line))
                };
                if matched {
                    found.push(display.clone());
                }
            }
            let total = found.len();
            let page: Vec<String> = found
                .into_iter()
                .skip(options.offset)
                .take(options.limit.unwrap_or(usize::MAX))
                .collect();
            let truncated = options
                .limit
                .map(|limit| total > options.offset + limit)
                .unwrap_or(false);
            let mut payload = json!({
                "mode": "files_with_matches",
                "filenames": page,
                "num_files": page.len(),
                "truncated": truncated,
                "duration_ms": duration_ms(),
            });
            if page.is_empty() {
                payload["hint"] = json!(HINT);
            }
            ToolOutcome::from_payload(&payload)
        }
        "count" => {
            let mut counts: Vec<(String, usize)> = Vec::new();
            for (path, display) in &candidates {
                let Some((text, lines)) = load_lines(path) else {
                    continue;
                };
                let count = if options.multiline {
                    regex.find_iter(&text).count()
                } else {
                    lines.iter().filter(|line| regex.is_match(line)).count()
                };
                if count > 0 {
                    counts.push((display.clone(), count));
                }
            }
            counts.sort_by(|left, right| right.1.cmp(&left.1).then_with(|| left.0.cmp(&right.0)));
            let total: usize = counts.iter().map(|(_, count)| count).sum();
            let total_files = counts.len();
            let page: Vec<(String, usize)> = counts
                .into_iter()
                .skip(options.offset)
                .take(options.limit.unwrap_or(usize::MAX))
                .collect();
            let content = page
                .iter()
                .map(|(display, count)| format!("{display}:{count}"))
                .collect::<Vec<_>>()
                .join("\n");
            let truncated = options
                .limit
                .map(|limit| total_files > options.offset + limit)
                .unwrap_or(false);
            let mut payload = json!({
                "mode": "count",
                "content": content,
                "num_files": page.len(),
                "num_matches": total,
                "truncated": truncated,
                "duration_ms": duration_ms(),
            });
            if page.is_empty() {
                payload["hint"] = json!(HINT);
            }
            ToolOutcome::from_payload(&payload)
        }
        _ => {
            let mut rendered: Vec<String> = Vec::new();
            let mut truncated = false;
            for (path, display) in &candidates {
                let Some((text, lines)) = load_lines(path) else {
                    continue;
                };
                let block = render_content(display, &text, &lines, &regex, &options);
                for line in block {
                    rendered.push(line);
                    if options
                        .limit
                        .is_some_and(|limit| rendered.len() > options.offset + limit)
                    {
                        truncated = true;
                        break;
                    }
                }
                if truncated {
                    break;
                }
            }
            let mut page: Vec<String> = rendered
                .into_iter()
                .skip(options.offset)
                .take(options.limit.unwrap_or(usize::MAX))
                .collect();
            while page.first().is_some_and(|line| line == "--") {
                page.remove(0);
            }
            let content = page.join("\n");
            let mut payload = json!({
                "mode": "content",
                "content": content,
                "num_lines": page.len(),
                "truncated": truncated,
                "duration_ms": duration_ms(),
            });
            if page.is_empty() {
                payload["hint"] = json!(HINT);
            }
            ToolOutcome::from_payload(&payload)
        }
    }
}
