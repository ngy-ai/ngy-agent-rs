//! Markdown rendering and output fitting for search results, from
//! `agent/tools/web_search/render.py`.

use std::path::Path;

use serde_json::{Map, Value, json};

use crate::output_store::{
    format_count, new_stem, path_text, persist_text, preview, preview_chars,
};
use crate::token_budget::check_text_for;
use crate::tools::web_search::hits::SearchHit;
use crate::tools::web_search::limits::PERSIST_PREFIX;

pub const NO_RESULTS_TEXT: &str =
    "No search results found. Try a different or shorter query; do not repeat the same search.";
pub const FILTERED_OUT_TEXT: &str = "Every result was removed by the domain filter. Widen 'allowed_domains', narrow 'blocked_domains', or drop the filter and search again.";
pub const CITATION_REMINDER: &str =
    "Cite the sources you use: give each claim a Markdown link to the result it came from.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rendered {
    pub content: String,
    pub hits: Vec<SearchHit>,
    pub dropped: usize,
}

impl Rendered {
    pub fn truncated(&self) -> bool {
        self.dropped > 0
    }
}

fn block(hit: &SearchHit, index: usize) -> String {
    let line = format!("{index}. [{}]({})", hit.title, hit.url);
    if hit.snippet.is_empty() {
        line
    } else {
        format!("{line}\n   {}", hit.snippet)
    }
}

fn header(query: &str, provider: &str, count: usize) -> String {
    format!("Search results for \"{query}\" via {provider} ({count} shown):")
}

fn compose(query: &str, provider: &str, hits: &[SearchHit], dropped: usize) -> String {
    let mut lines = vec![header(query, provider, hits.len())];
    for (index, hit) in hits.iter().enumerate() {
        lines.push(block(hit, index + 1));
    }
    if dropped > 0 {
        lines.push(format!(
            "\n[... {dropped} more result(s) were dropped to stay within context_max_characters]"
        ));
    }
    lines.push(String::new());
    lines.push(CITATION_REMINDER.to_string());
    lines.join("\n")
}

pub fn render_results(
    query: &str,
    provider: &str,
    hits: &[SearchHit],
    max_characters: i64,
) -> Rendered {
    let max_characters = max_characters.max(0) as usize;
    let mut kept: Vec<SearchHit> = Vec::new();
    let mut length =
        header(query, provider, 0).chars().count() + CITATION_REMINDER.chars().count() + 8;
    for hit in hits {
        let block = block(hit, kept.len() + 1);
        let block_length = block.chars().count();
        if !kept.is_empty() && length + block_length > max_characters {
            break;
        }
        kept.push(hit.clone());
        length += block_length + 1;
    }
    let mut dropped = hits.len() - kept.len();
    loop {
        let content = compose(query, provider, &kept, dropped);
        if content.chars().count() <= max_characters || kept.len() <= 1 {
            return Rendered {
                content,
                hits: kept,
                dropped,
            };
        }
        kept.pop();
        dropped += 1;
    }
}

fn persist(text: &str, directory: Option<&Path>) -> (Option<String>, Option<String>) {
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
    let (path, error) = persist(text, directory);
    let where_text = match &path {
        Some(path) => format!(
            "The complete list is saved at {path}; read it back with read_file (the N<TAB> prefixes are line numbers)."
        ),
        None => format!(
            "It could not be saved ({}), so only this preview is available.",
            error.unwrap_or_default()
        ),
    };
    let headline = format!(
        "The result list is larger than one tool result returns ({} characters, about {} tokens). {where_text}",
        format_count(text.chars().count()),
        format_count(report.tokens.max(0) as usize)
    );
    let preview = preview(text, preview_chars(max_tokens));
    out.insert(
        "content".to_string(),
        json!(format!("{headline}\n\n--- preview ---\n{preview}")),
    );
    out.insert("content_truncated".to_string(), json!(true));
    out.insert(
        "persisted_path".to_string(),
        path.map(Value::String).unwrap_or(Value::Null),
    );
    out.insert("original_tokens".to_string(), json!(report.tokens));
    out
}
