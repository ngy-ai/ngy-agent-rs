//! Output fitting for a fetched page, from `agent/tools/web_fetch/render.py`.

use std::path::Path;

use serde_json::{Map, Value, json};

use crate::output_store::{
    format_count, new_stem, path_text, persist_text, preview, preview_chars,
};
use crate::token_budget::check_text_for;
use crate::tools::web_fetch::limits::PERSIST_PREFIX;

fn persist_text_file(text: &str, directory: Option<&Path>) -> (Option<String>, Option<String>) {
    let Some(directory) = directory else {
        return (None, Some("this run has no scratch directory".to_string()));
    };
    let name = format!("{}.md", new_stem(PERSIST_PREFIX));
    match persist_text(directory, &name, &text.replace('\0', "\u{FFFD}")) {
        Ok(path) => (Some(path_text(&path)), None),
        Err(error) => (None, Some(error.to_string())),
    }
}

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
            "The complete text is saved at {path}; read it back in slices with read_file (offset/limit; the N<TAB> prefixes are line numbers)."
        ),
        None => format!(
            "It could not be saved ({}), so only this preview is available - narrow the request, for example by fetching a section of the site.",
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

pub fn save_binary(
    body: &[u8],
    directory: Option<&Path>,
    media_type: &str,
) -> (Option<String>, Option<String>) {
    crate::output_store::save_binary(body, directory, media_type)
}
