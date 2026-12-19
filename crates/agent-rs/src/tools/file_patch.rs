//! Unified-diff construction shared by `edit_file` and `write_file`, from
//! `agent/tools/file_patch.py` and `agent/tools/edit_file/diff.py`.
//!
//! A hunk always reports whole lines, and `gitDiff` keeps the carriage return
//! so CRLF files still apply; `structured_patch` strips the terminator because
//! it is display-only.

use serde_json::{Map, Value};

pub const CONTEXT_LINES: i64 = 3;

/// Split text on `\r\n`, `\n` and `\r`, keeping each line's terminator.
pub fn split_lines(text: &str) -> Vec<String> {
    if text.is_empty() {
        return Vec::new();
    }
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
                lines.push(text[start..end].to_string());
                start = end;
                index = end;
            }
            b'\n' => {
                lines.push(text[start..=index].to_string());
                start = index + 1;
                index += 1;
            }
            _ => index += 1,
        }
    }
    if start < text.len() {
        lines.push(text[start..].to_string());
    }
    lines
}

pub fn offsets_from_lines(lines: &[String]) -> Vec<usize> {
    let mut offsets = Vec::with_capacity(lines.len());
    let mut cursor = 0_usize;
    for line in lines {
        offsets.push(cursor);
        cursor += line.len();
    }
    offsets
}

/// Index of the line containing byte offset `position` (0-based).
pub fn line_index(offsets: &[usize], position: usize) -> i64 {
    if offsets.is_empty() {
        return 0;
    }
    let index = offsets.partition_point(|offset| *offset <= position);
    index.saturating_sub(1) as i64
}

/// The terminator `text` uses most; `\n` when it uses none.
pub fn dominant_line_ending(text: &str) -> &'static str {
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

/// Rewrite every terminator in `text` to `ending`.
pub fn apply_line_ending(text: &str, ending: &str) -> String {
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

fn strip_line_ending(line: &str) -> &str {
    if let Some(body) = line.strip_suffix("\r\n") {
        body
    } else if let Some(body) = line.strip_suffix('\n') {
        body
    } else if let Some(body) = line.strip_suffix('\r') {
        body
    } else {
        line
    }
}

fn render_row(prefix: &str, line: &str, keep_cr: bool) -> String {
    let content = if keep_cr {
        line.strip_suffix('\n').unwrap_or(line)
    } else {
        strip_line_ending(line)
    };
    format!("{prefix}{content}")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineGroup {
    pub old_first: i64,
    pub old_last: i64,
    pub new_first: i64,
    pub new_last: i64,
}

fn line_span(offsets: &[usize], start: usize, end: usize) -> (i64, i64) {
    if offsets.is_empty() {
        return (0, -1);
    }
    let first = line_index(offsets, start);
    if end <= start {
        return (first, first - 1);
    }
    (first, line_index(offsets, end - 1).max(first))
}

/// One item per group of matches that covers distinct whole lines.
pub fn collapsed_groups(
    spans: &[usize],
    old_length: usize,
    inserted_length: usize,
    old_offsets: &[usize],
    new_offsets: &[usize],
) -> Vec<LineGroup> {
    let mut groups: Vec<LineGroup> = Vec::new();
    for (index, start) in spans.iter().copied().enumerate() {
        let delta = index as i64 * (inserted_length as i64 - old_length as i64);
        let (o_first, o_last) = line_span(old_offsets, start, start + old_length);
        let new_start = start as i64 + delta;
        let (n_first, n_last) = if new_start < 0 {
            (0, -1)
        } else {
            line_span(
                new_offsets,
                new_start as usize,
                (new_start as usize).saturating_add(inserted_length),
            )
        };

        if let Some(last) = groups.last_mut()
            && o_first <= last.old_last
        {
            last.old_last = last.old_last.max(o_last);
            last.new_first = last.new_first.min(n_first);
            last.new_last = last.new_last.max(n_last);
            continue;
        }
        groups.push(LineGroup {
            old_first: o_first,
            old_last: o_last,
            new_first: n_first,
            new_last: n_last,
        });
    }
    groups
}

/// Merge items whose context windows touch so `gitDiff` stays applicable.
pub fn merge_by_context(items: &[LineGroup], last_line: i64) -> Vec<Vec<LineGroup>> {
    let mut merged: Vec<Vec<LineGroup>> = Vec::new();
    let mut current: Vec<LineGroup> = Vec::new();
    let mut group_end = 0_i64;

    for item in items {
        let start = (item.old_first - CONTEXT_LINES).max(0);
        let end = (item.old_last + CONTEXT_LINES).min(last_line);
        if !current.is_empty() && start <= group_end + 1 {
            current.push(*item);
            group_end = group_end.max(end);
            continue;
        }
        if !current.is_empty() {
            merged.push(std::mem::take(&mut current));
        }
        current.push(*item);
        group_end = end;
    }
    if !current.is_empty() {
        merged.push(current);
    }
    merged
}

pub fn build_hunks(
    hunk_groups: &[Vec<LineGroup>],
    old_lines: &[String],
    new_lines: &[String],
    keep_cr: bool,
) -> Vec<Value> {
    let last_old_line = old_lines.len() as i64 - 1;
    let mut line_delta = 0_i64;
    let mut hunks = Vec::new();

    for items in hunk_groups {
        let Some(first) = items.first() else {
            continue;
        };
        let old_first = first.old_first;
        let old_last = items.last().map(|item| item.old_last).unwrap_or(old_first);
        let before = CONTEXT_LINES.min(old_first);
        let after = CONTEXT_LINES.min((last_old_line - old_last).max(0));

        let mut rows = Vec::new();
        let mut index = old_first - before;
        while index < old_first {
            if let Some(line) = old_lines.get(index as usize) {
                rows.push(render_row(" ", line, keep_cr));
            }
            index += 1;
        }

        let mut cursor = old_first;
        for item in items {
            while cursor < item.old_first {
                if let Some(line) = old_lines.get(cursor as usize) {
                    rows.push(render_row(" ", line, keep_cr));
                }
                cursor += 1;
            }
            let mut old_index = item.old_first;
            while old_index <= item.old_last {
                if let Some(line) = old_lines.get(old_index as usize) {
                    rows.push(render_row("-", line, keep_cr));
                }
                old_index += 1;
            }
            if item.new_last >= item.new_first {
                let mut new_index = item.new_first;
                while new_index <= item.new_last {
                    if let Some(line) = new_lines.get(new_index as usize) {
                        rows.push(render_row("+", line, keep_cr));
                    }
                    new_index += 1;
                }
            }
            cursor = item.old_last + 1;
        }

        let mut tail = old_last + 1;
        while tail <= old_last + after {
            if let Some(line) = old_lines.get(tail as usize) {
                rows.push(render_row(" ", line, keep_cr));
            }
            tail += 1;
        }

        let old_count = (old_last + after) - (old_first - before) + 1;
        let change: i64 = items
            .iter()
            .map(|item| {
                (item.new_last - item.new_first + 1).max(0) - (item.old_last - item.old_first + 1)
            })
            .sum();
        let new_count = old_count + change;

        let mut hunk = Map::new();
        hunk.insert(
            "oldStart".to_string(),
            Value::Number((old_first - before + 1).into()),
        );
        hunk.insert("oldLines".to_string(), Value::Number(old_count.into()));
        hunk.insert(
            "newStart".to_string(),
            Value::Number((old_first - before + 1 + line_delta).into()),
        );
        hunk.insert("newLines".to_string(), Value::Number(new_count.into()));
        hunk.insert(
            "lines".to_string(),
            Value::Array(rows.into_iter().map(Value::String).collect()),
        );
        hunks.push(Value::Object(hunk));
        line_delta += new_count - old_count;
    }
    hunks
}

pub fn build_git_diff(display: &str, hunks: &[Value]) -> String {
    if hunks.is_empty() {
        return String::new();
    }
    let mut parts = vec![
        format!("diff --git a/{display} b/{display}"),
        format!("--- a/{display}"),
        format!("+++ b/{display}"),
    ];
    for hunk in hunks {
        let old_start = hunk["oldStart"].as_i64().unwrap_or(0);
        let old_lines = hunk["oldLines"].as_i64().unwrap_or(0);
        let new_start = hunk["newStart"].as_i64().unwrap_or(0);
        let new_lines = hunk["newLines"].as_i64().unwrap_or(0);
        parts.push(format!(
            "@@ -{old_start},{old_lines} +{new_start},{new_lines} @@"
        ));
        if let Some(lines) = hunk["lines"].as_array() {
            parts.extend(
                lines
                    .iter()
                    .filter_map(|line| line.as_str())
                    .map(str::to_string),
            );
        }
    }
    format!("{}\n", parts.join("\n"))
}

pub fn whole_file_hunk(old_line_count: usize, new_line_count: usize) -> LineGroup {
    LineGroup {
        old_first: 0,
        old_last: old_line_count as i64 - 1,
        new_first: 0,
        new_last: new_line_count as i64 - 1,
    }
}

/// Whole-file patch used by `write_file` for an existing target.
pub fn whole_file_diff(display: &str, old_lines: &[String], new_lines: &[String]) -> String {
    let groups = vec![vec![whole_file_hunk(old_lines.len(), new_lines.len())]];
    let hunks = build_hunks(&groups, old_lines, new_lines, true);
    build_git_diff(display, &hunks)
}

/// `edit_file`'s structured patch: one hunk per match group, without CR.
pub fn edit_structured_patch(
    groups: &[LineGroup],
    old_lines: &[String],
    new_lines: &[String],
) -> Vec<Value> {
    let hunk_groups: Vec<Vec<LineGroup>> = groups.iter().map(|group| vec![*group]).collect();
    build_hunks(&hunk_groups, old_lines, new_lines, false)
}

/// `edit_file`'s unified diff, with touching groups merged and CR preserved.
pub fn edit_git_diff(
    display: &str,
    groups: &[LineGroup],
    old_lines: &[String],
    new_lines: &[String],
) -> String {
    let last_line = (old_lines.len() as i64 - 1).max(0);
    let merged = merge_by_context(groups, last_line);
    let hunks = build_hunks(&merged, old_lines, new_lines, true);
    build_git_diff(display, &hunks)
}
