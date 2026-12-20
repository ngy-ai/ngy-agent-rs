//! Turning the rendered page into what the model reads, from
//! `agent/tools/web_browser/render.py`.
//!
//! Two bounds apply, in this order: the 50,000-character cap (visible in the
//! text itself via `[truncated]`), then the run's output token budget, which
//! persists the page and leaves a preview plus the path.

use std::path::Path;

use serde_json::{Map, Value, json};

use crate::output_store::{
    format_count, new_stem, path_text, persist_text, preview, preview_chars,
};
use crate::token_budget::check_text_for;

use super::EMPTY_PAGE_TEXT;
use super::limits::{MAX_CONTENT_CHARS, PERSIST_PREFIX, TRUNCATION_MARKER};

/// Cut `text` at [`MAX_CONTENT_CHARS`]; returns `(text, capped)`.
pub fn clamp(text: &str) -> (String, bool) {
    if text.chars().count() <= MAX_CONTENT_CHARS {
        return (text.to_string(), false);
    }
    let marker = format!("\n{TRUNCATION_MARKER}");
    let keep = MAX_CONTENT_CHARS - marker.chars().count();
    let mut out: String = text.chars().take(keep).collect();
    out.push_str(&marker);
    (out, true)
}

fn persist_text_file(text: &str, directory: Option<&Path>) -> (Option<String>, Option<String>) {
    let Some(directory) = directory else {
        return (None, Some("this run has no scratch directory".to_string()));
    };
    let name = format!("{}.txt", new_stem(PERSIST_PREFIX));
    match persist_text(directory, &name, &text.replace('\0', "\u{FFFD}")) {
        Ok(path) => (Some(path_text(&path)), None),
        Err(error) => (None, Some(error.to_string())),
    }
}

/// The `content` fields of the tool result for `text`.
pub fn fit_content(
    text: &str,
    max_tokens: i64,
    directory: Option<&Path>,
    provider: &str,
    model: &str,
) -> Map<String, Value> {
    let report = check_text_for(text, max_tokens, provider, model);
    let mut out = Map::new();
    if report.ok {
        out.insert("content".to_string(), json!(text));
        out.insert("content_truncated".to_string(), json!(false));
        out.insert("persisted_path".to_string(), Value::Null);
        out.insert("original_tokens".to_string(), json!(report.tokens));
        return out;
    }
    let (path, error) = persist_text_file(text, directory);
    let where_text = match &path {
        Some(path) => format!(
            "The complete text is saved at {path}; read it back in slices with \
read_file (offset/limit; the N<TAB> prefixes are line numbers)."
        ),
        None => format!(
            "It could not be saved ({}), so only this preview is available - \
open a narrower page, or use web_fetch for the same text in slices.",
            error.unwrap_or_default()
        ),
    };
    let headline = format!(
        "The page is larger than one tool result returns ({} characters, about {} tokens). {where_text}",
        format_count(text.chars().count()),
        format_count(report.tokens.max(0) as usize)
    );
    let body = preview(text, preview_chars(max_tokens));
    out.insert(
        "content".to_string(),
        json!(format!("{headline}\n\n--- preview ---\n{body}")),
    );
    out.insert("content_truncated".to_string(), json!(true));
    out.insert(
        "persisted_path".to_string(),
        path.map(Value::String).unwrap_or(Value::Null),
    );
    out.insert("original_tokens".to_string(), json!(report.tokens));
    out
}

/// The `content` half of the result: the character cap, then the token budget.
pub fn text_fields(
    text: &str,
    max_tokens: i64,
    directory: Option<&Path>,
    provider: &str,
    model: &str,
) -> Map<String, Value> {
    let mut out = Map::new();
    if text.trim().is_empty() {
        out.insert("content".to_string(), json!(EMPTY_PAGE_TEXT));
        out.insert("truncated".to_string(), json!(false));
        out.insert("content_truncated".to_string(), json!(false));
        out.insert("persisted_path".to_string(), Value::Null);
        return out;
    }
    let (capped_text, capped) = clamp(text);
    out.insert("truncated".to_string(), json!(capped));
    for (key, value) in fit_content(&capped_text, max_tokens, directory, provider, model) {
        out.insert(key, value);
    }
    out
}
