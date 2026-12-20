//! Narrowing the task log: `web-admin/src/events/eventFilter.js` ported.
//!
//! The category filter and the text query are both answered from the page
//! already loaded. The search index reads the payload the friendly view reads
//! and skips the raw dumps the raw viewer shows on demand, so a huge provider
//! payload does not dominate the match rate.

use std::collections::{HashMap, HashSet};

use dao_rs::EventMeta;
use serde_json::Value;

/// How a run unfolds, not alphabetical order: a menu built from one task should
/// read like its log. Categories missing from this list are appended sorted.
const CATEGORY_ORDER: [&str; 18] = [
    "llm_request",
    "llm_response",
    "tool_call",
    "tool_result",
    "workflow",
    "subagent",
    "team",
    "file_edit",
    "file_write",
    "file_delete",
    "exec",
    "computer",
    "permission_request",
    "permission_decision",
    "user_question",
    "user_answer",
    "debug",
    "error",
];

/// Payloads kept only for the raw viewer; they are the provider's own JSON and
/// would dominate both the index and the match rate.
const RAW_PAYLOAD_KEYS: [&str; 6] = [
    "raw_request",
    "raw_response",
    "request_payload",
    "response_payload",
    "request",
    "tools",
];

/// One tool result can carry a whole file; indexing past this is a memory cost
/// the search box never pays back.
const MAX_INDEX_CHARS: usize = 200_000;

/// One category present in the loaded page, with how many events carry it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EventCategoryCount {
    pub(crate) category: String,
    pub(crate) count: usize,
}

pub(crate) fn normalize_category(category: &str) -> String {
    let normalized = category.trim().to_lowercase();
    if normalized.is_empty() {
        "unknown".to_string()
    } else {
        normalized
    }
}

pub(crate) fn normalize_query(query: &str) -> String {
    query.trim().to_lowercase()
}

fn collect_text(value: &Value, parts: &mut Vec<String>) {
    match value {
        Value::Null => {}
        Value::String(text) => parts.push(text.clone()),
        Value::Number(number) => parts.push(number.to_string()),
        Value::Bool(flag) => parts.push(if *flag { "true" } else { "false" }.to_string()),
        Value::Array(items) => {
            for item in items {
                collect_text(item, parts);
            }
        }
        Value::Object(map) => {
            for (key, item) in map {
                if RAW_PAYLOAD_KEYS.contains(&key.as_str()) {
                    continue;
                }
                parts.push(key.clone());
                collect_text(item, parts);
            }
        }
    }
}

/// JavaScript's `String.prototype.slice(0, n)` counts UTF-16 code units.
fn truncate_utf16(text: &str, max_units: usize) -> String {
    let mut units = 0_usize;
    let mut out = String::new();
    for character in text.chars() {
        let width = character.len_utf16();
        if units + width > max_units {
            break;
        }
        out.push(character);
        units += width;
    }
    out
}

/// One lowercase haystack per event: title, normalized category and the
/// payload's keys and values (raw payload dumps skipped).
pub(crate) fn build_event_search_text(
    title: &str,
    category: &str,
    data: Option<&Value>,
) -> String {
    let mut parts = vec![title.to_string(), normalize_category(category)];
    if let Some(data) = data {
        collect_text(data, &mut parts);
    }
    let joined = parts.join(" ").to_lowercase();
    truncate_utf16(&joined, MAX_INDEX_CHARS)
}

/// The event types present in `events`, in log order for known categories and
/// alphabetically after them.
pub(crate) fn collect_event_categories(events: &[EventMeta]) -> Vec<EventCategoryCount> {
    let mut counts: Vec<(String, usize)> = Vec::new();
    for event in events {
        let category = normalize_category(&event.category);
        if let Some(existing) = counts.iter_mut().find(|(name, _)| *name == category) {
            existing.1 += 1;
        } else {
            counts.push((category, 1));
        }
    }
    counts.sort_by(|left, right| {
        let left_rank = CATEGORY_ORDER
            .iter()
            .position(|name| *name == left.0)
            .unwrap_or(CATEGORY_ORDER.len());
        let right_rank = CATEGORY_ORDER
            .iter()
            .position(|name| *name == right.0)
            .unwrap_or(CATEGORY_ORDER.len());
        left_rank
            .cmp(&right_rank)
            .then_with(|| left.0.cmp(&right.0))
    });
    counts
        .into_iter()
        .map(|(category, count)| EventCategoryCount { category, count })
        .collect()
}

/// The events left after applying `selected` categories (empty = every type)
/// and `query` (empty = no text narrowing), in the original log order.
pub(crate) fn filter_events<'a>(
    events: &'a [EventMeta],
    selected: &HashSet<String>,
    query: &str,
    index: &HashMap<String, String>,
) -> Vec<&'a EventMeta> {
    let needle = normalize_query(query);
    if selected.is_empty() && needle.is_empty() {
        return events.iter().collect();
    }
    events
        .iter()
        .filter(|event| {
            if !selected.is_empty()
                && !selected.contains(&normalize_category(&event.category))
            {
                return false;
            }
            if needle.is_empty() {
                return true;
            }
            let haystack = index.get(&event.event_id).cloned().unwrap_or_else(|| {
                build_event_search_text(&event.title, &event.category, None)
            });
            haystack.contains(&needle)
        })
        .collect()
}
