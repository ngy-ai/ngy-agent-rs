//! Turn a driver snapshot into text a model can read, from
//! `agent/tools/computer_state.py`.
//!
//! A window accessibility tree is large, so it is rendered as one line per
//! node and passed through the same output budget the shell tool uses. When it
//! still does not fit, the full tree is written next to the run's scratch
//! output and the model gets a preview plus the path.

use std::path::Path;

use serde_json::{Map, Value, json};

use crate::jsonutil::{dumps, dumps_pretty};
use crate::output_store::{PREVIEW_CHARS, ensure_dir, new_stem, persist_text, preview};
use crate::token_budget::check_text_for;

pub const MAX_STATE_NODES: usize = 400;
pub const MAX_DEPTH: usize = 12;
pub const MAX_NAME_CHARS: usize = 80;
pub const MAX_VALUE_CHARS: usize = 120;
pub const MAX_ITEM_CHARS: usize = 120;

const ROLE_KEYS: [&str; 6] = [
    "role",
    "control_type",
    "controlType",
    "type",
    "class_name",
    "class",
];
const NAME_KEYS: [&str; 5] = ["name", "title", "label", "automation_id", "automationId"];
const TOKEN_KEYS: [&str; 3] = ["element_token", "elementToken", "token"];
const VALUE_KEYS: [&str; 2] = ["value", "text"];
const BOUNDS_KEYS: [&str; 4] = ["bounds", "frame", "rect", "rectangle"];
const CHILDREN_KEYS: [&str; 4] = ["children", "nodes", "elements", "items"];

const ITEM_KEYS: [&str; 9] = [
    "pid",
    "name",
    "title",
    "app",
    "window_id",
    "id",
    "aumid",
    "visible",
    "focused",
];

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StateStats {
    pub nodes: usize,
    pub truncated: bool,
    pub structured: bool,
}

fn first<'a>(node: &'a Value, keys: &[&str]) -> Option<&'a Value> {
    let Value::Object(map) = node else {
        return None;
    };
    for key in keys {
        if let Some(value) = map.get(*key) {
            if !value.is_null() {
                return Some(value);
            }
        }
    }
    None
}

fn text_of(value: Option<&Value>, limit: usize) -> String {
    let Some(value) = value else {
        return String::new();
    };
    if value.is_null() {
        return String::new();
    }
    let raw = pycompat::str_of(value);
    let collapsed = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() <= limit {
        return collapsed;
    }
    let head: String = collapsed.chars().take(limit.saturating_sub(3)).collect();
    format!("{head}...")
}

fn number_value(value: &Value) -> Option<f64> {
    match value {
        Value::Number(number) => number.as_f64(),
        // Python's bool is an int subclass, so `True:g` prints 1.
        Value::Bool(true) => Some(1.0),
        Value::Bool(false) => Some(0.0),
        _ => None,
    }
}

/// Python's `format(value, "g")` with the default precision of 6.
fn format_g(value: f64) -> String {
    if value.is_nan() {
        return "nan".to_string();
    }
    if value.is_infinite() {
        return if value > 0.0 { "inf" } else { "-inf" }.to_string();
    }
    if value == 0.0 {
        return "0".to_string();
    }
    let abs = value.abs();
    let exponent = abs.log10().floor() as i32;
    if exponent < -4 || exponent >= 6 {
        let formatted = format!("{value:.5e}");
        let (mantissa, power) = formatted.split_once('e').unwrap_or((&formatted, "0"));
        let mantissa = mantissa.trim_end_matches('0').trim_end_matches('.');
        let power: i32 = power.parse().unwrap_or(0);
        let sign = if power < 0 { '-' } else { '+' };
        format!("{mantissa}e{sign}{:02}", power.abs())
    } else {
        let decimals = (5 - exponent).max(0) as usize;
        let formatted = format!("{value:.decimals$}");
        formatted
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_string()
    }
}

fn format_bounds(value: Option<&Value>) -> String {
    let Some(value) = value else {
        return String::new();
    };
    match value {
        Value::Object(map) => {
            let x = map
                .get("x")
                .or_else(|| map.get("left"))
                .and_then(number_value);
            let y = map
                .get("y")
                .or_else(|| map.get("top"))
                .and_then(number_value);
            let width = map
                .get("width")
                .or_else(|| map.get("w"))
                .and_then(number_value);
            let height = map
                .get("height")
                .or_else(|| map.get("h"))
                .and_then(number_value);
            match (x, y, width, height) {
                (Some(x), Some(y), Some(width), Some(height)) => format!(
                    "@{},{} {}x{}",
                    format_g(x),
                    format_g(y),
                    format_g(width),
                    format_g(height)
                ),
                _ => String::new(),
            }
        }
        Value::Array(items) if items.len() == 4 => {
            let numbers: Option<Vec<f64>> = items.iter().map(number_value).collect();
            match numbers {
                Some(numbers) => format!(
                    "@{},{} {}x{}",
                    format_g(numbers[0]),
                    format_g(numbers[1]),
                    format_g(numbers[2]),
                    format_g(numbers[3])
                ),
                None => String::new(),
            }
        }
        _ => String::new(),
    }
}

fn looks_like_node(value: &Value) -> bool {
    let Value::Object(map) = value else {
        return false;
    };
    ROLE_KEYS
        .iter()
        .chain(NAME_KEYS.iter())
        .chain(TOKEN_KEYS.iter())
        .chain(CHILDREN_KEYS.iter())
        .any(|key| map.contains_key(*key))
}

fn as_node_list(value: Option<&Value>) -> Vec<Value> {
    match value {
        Some(Value::Array(items)) => items.clone(),
        Some(value) if looks_like_node(value) => vec![value.clone()],
        _ => Vec::new(),
    }
}

fn find_roots(payload: &Value) -> Vec<Value> {
    let Some(map) = payload.as_object() else {
        return Vec::new();
    };
    for key in [
        "tree",
        "root",
        "state",
        "accessibility_tree",
        "accessibilityTree",
    ] {
        let nodes = as_node_list(map.get(key));
        if !nodes.is_empty() {
            return nodes;
        }
    }
    for key in ["elements", "nodes", "items", "children"] {
        let nodes = as_node_list(map.get(key));
        if !nodes.is_empty() {
            return nodes;
        }
    }
    if looks_like_node(payload) {
        return vec![payload.clone()];
    }
    Vec::new()
}

fn find_items(payload: &Value) -> Vec<Value> {
    match payload {
        Value::Array(items) => items.clone(),
        Value::Object(map) => {
            for key in ["apps", "windows", "items", "results", "result", "children"] {
                if let Some(Value::Array(items)) = map.get(key) {
                    return items.clone();
                }
            }
            Vec::new()
        }
        _ => Vec::new(),
    }
}

fn walk_node(node: &Value, depth: usize, lines: &mut Vec<String>, counter: &mut usize) {
    if *counter >= MAX_STATE_NODES {
        return;
    }
    let Value::Object(map) = node else {
        let line = text_of(Some(node), MAX_ITEM_CHARS);
        if !line.is_empty() {
            lines.push(format!("{}- {line}", "  ".repeat(depth)));
            *counter += 1;
        }
        return;
    };

    *counter += 1;
    let mut role = text_of(first(node, &ROLE_KEYS), 40);
    if role.is_empty() {
        role = "node".to_string();
    }
    let name = text_of(first(node, &NAME_KEYS), MAX_NAME_CHARS);
    let token = text_of(first(node, &TOKEN_KEYS), 80);
    let value = text_of(first(node, &VALUE_KEYS), MAX_VALUE_CHARS);
    let bounds = format_bounds(first(node, &BOUNDS_KEYS));

    let mut parts = vec![format!("{}- {role}", "  ".repeat(depth))];
    if !name.is_empty() {
        parts.push(format!("\"{name}\""));
    }
    if !token.is_empty() {
        parts.push(format!("[{token}]"));
    }
    if !value.is_empty() {
        parts.push(format!("value=\"{value}\""));
    }
    if !bounds.is_empty() {
        parts.push(bounds);
    }
    if map.get("enabled") == Some(&Value::Bool(false)) {
        parts.push("disabled".to_string());
    }
    if map.get("focused") == Some(&Value::Bool(true)) {
        parts.push("focused".to_string());
    }
    if map.get("selected") == Some(&Value::Bool(true)) {
        parts.push("selected".to_string());
    }
    lines.push(parts.join(" "));

    if depth >= MAX_DEPTH {
        if let Some(children) = first(node, &CHILDREN_KEYS) {
            if crate::jsonutil::truthy(children) {
                lines.push(format!(
                    "{}- ... deeper nodes omitted",
                    "  ".repeat(depth + 1)
                ));
            }
        }
        return;
    }

    let children = first(node, &CHILDREN_KEYS);
    match children {
        Some(Value::Array(items)) => {
            for child in items {
                walk_node(child, depth + 1, lines, counter);
            }
        }
        Some(child) if looks_like_node(child) => {
            walk_node(child, depth + 1, lines, counter);
        }
        _ => {}
    }
}

/// Render a window snapshot as indented lines plus a small stats record.
pub fn compact_window_state(payload: &Value) -> (String, StateStats) {
    let owned;
    let payload = if payload.is_object() {
        payload
    } else {
        owned = json!({"items": payload});
        &owned
    };
    let roots = find_roots(payload);
    let mut stats = StateStats {
        nodes: 0,
        truncated: false,
        structured: !roots.is_empty(),
    };
    if roots.is_empty() {
        return (preview(&dumps_pretty(payload), PREVIEW_CHARS), stats);
    }

    let mut lines = Vec::new();
    let mut counter = 0_usize;
    for root in &roots {
        walk_node(root, 0, &mut lines, &mut counter);
    }
    stats.nodes = counter;
    stats.truncated = counter >= MAX_STATE_NODES;
    if stats.truncated {
        lines.push(format!(
            "... node limit reached ({MAX_STATE_NODES}); full tree saved alongside this result"
        ));
    }
    (lines.join("\n"), stats)
}

fn persist(directory: &Path, name: &str, text: &str) -> Option<String> {
    let directory = directory.join("computer");
    persist_text(&directory, name, text)
        .ok()
        .map(|path| path.to_string_lossy().into_owned())
}

/// Model-facing text for a snapshot, persisting the full tree when needed.
pub fn render_state(
    payload: &Value,
    header: &str,
    max_tokens: i64,
    output_directory: Option<&Path>,
    provider: &str,
    model: &str,
) -> (String, Map<String, Value>) {
    let (tree_text, stats) = compact_window_state(payload);
    let full_text = if header.is_empty() {
        tree_text
    } else {
        format!("{header}\n{tree_text}")
    };
    let check = check_text_for(&full_text, max_tokens, provider, model);
    let mut details = Map::new();
    details.insert("state_nodes".to_string(), json!(stats.nodes));
    details.insert("state_tokens".to_string(), json!(check.tokens));
    details.insert("state_truncated".to_string(), json!(stats.truncated));

    let over_budget = !check.ok;
    let mut text = full_text.clone();
    if over_budget {
        details.insert("state_truncated".to_string(), json!(true));
        text = preview(&full_text, PREVIEW_CHARS);
    }

    if (over_budget || stats.truncated) && output_directory.is_some() {
        let directory = output_directory.expect("checked above");
        let stamp = new_stem("computer-state-");
        if let Some(path) = persist(directory, &format!("{stamp}.json"), &dumps_pretty(payload)) {
            details.insert("state_json".to_string(), json!(path));
        }
        if over_budget {
            if let Some(path) = persist(directory, &format!("{stamp}.txt"), &full_text) {
                details.insert("state_file".to_string(), json!(path));
            }
        }
    }
    (text, details)
}

fn render_item(item: &Value) -> String {
    let Value::Object(map) = item else {
        return format!("- {}", text_of(Some(item), MAX_ITEM_CHARS));
    };
    let mut parts: Vec<String> = Vec::new();
    for key in ITEM_KEYS {
        let Some(value) = map.get(key) else {
            continue;
        };
        if value.is_null() || value == &Value::String(String::new()) || value == &Value::Bool(false)
        {
            continue;
        }
        if value == &Value::Bool(true) {
            parts.push(key.to_string());
        } else {
            parts.push(format!("{key}={}", text_of(Some(value), 80)));
        }
    }
    if parts.is_empty() {
        parts.push(text_of(Some(&Value::String(dumps(item))), MAX_ITEM_CHARS));
    }
    format!("- {}", parts.join(" "))
}

/// Model-facing text for `list_apps` / `list_windows` style answers.
pub fn render_listing(
    payload: &Value,
    header: &str,
    max_tokens: i64,
    provider: &str,
    model: &str,
) -> (String, Map<String, Value>) {
    let items = find_items(payload);
    let mut details = Map::new();
    let body = if items.is_empty() {
        details.insert("listing_items".to_string(), json!(0));
        details.insert("listing_truncated".to_string(), json!(false));
        dumps_pretty(payload)
    } else {
        let mut lines = vec![format!("{} item(s):", items.len())];
        for item in items.iter().take(200) {
            lines.push(render_item(item));
        }
        if items.len() > 200 {
            lines.push(format!("... {} more item(s) omitted", items.len() - 200));
        }
        details.insert("listing_items".to_string(), json!(items.len()));
        details.insert("listing_truncated".to_string(), json!(items.len() > 200));
        lines.join("\n")
    };

    let mut text = if header.is_empty() {
        body
    } else {
        format!("{header}\n{body}")
    };
    let check = check_text_for(&text, max_tokens, provider, model);
    details.insert("listing_tokens".to_string(), json!(check.tokens));
    if !check.ok {
        details.insert("listing_truncated".to_string(), json!(true));
        text = preview(&text, PREVIEW_CHARS);
    }
    (text, details)
}

/// A fresh PNG path under the run's scratch directory, or `None`.
pub fn screenshot_path(output_directory: Option<&Path>, prefix: &str) -> Option<String> {
    let directory = output_directory?.join("computer");
    ensure_dir(&directory).ok()?;
    Some(
        directory
            .join(format!("{}.png", new_stem(prefix)))
            .to_string_lossy()
            .into_owned(),
    )
}
