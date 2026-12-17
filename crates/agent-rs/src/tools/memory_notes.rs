//! What a memory note is and how the library is ranked and rendered, from
//! `agent/tools/memory_notes.py`.
//!
//! The pure half of the memory tools: validation, the library ceiling, the
//! prompt index and the keyword search. Storage lives in `dao-rs` and the
//! in-memory fallback on `ToolEnv`.

use dao_rs::{Memory, memory_slug, one_line};
use pycompat::string_repr;
use serde_json::{Map, Value};

use crate::prompts::py_text_or_empty;

pub const MEMORY_TYPES: [&str; 4] = ["user", "feedback", "project", "reference"];
pub const SCOPES: [&str; 2] = ["persistent", "current_task"];
pub const MAX_NAME_CHARS: usize = 48;
pub const MAX_DESCRIPTION_CHARS: usize = 200;
pub const MAX_BODY_CHARS: usize = 4000;
pub const MAX_MEMORIES: usize = 200;
pub const DEFAULT_MAX_PROMPT_CHARS: usize = 4000;
pub const MAX_RESULT_CHARS: usize = 6000;
pub const MAX_LIMIT: usize = 10;
pub const DEFAULT_LIMIT: usize = 5;

/// Language that only means something inside the conversation it was said in.
pub const TEMPORARY_MARKERS: [&str; 12] = [
    "this session",
    "this conversation",
    "current task",
    "in this task",
    "for this task",
    "for now",
    "本次会话",
    "本次任务",
    "当前任务",
    "这次任务",
    "这次不要",
    "临时",
];

/// A note that passed `parse_record`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedMemory {
    pub name: String,
    /// Stored under the JSON/Python field name `type`.
    pub kind: String,
    pub description: String,
    pub body: String,
}

fn temporary_marker(description: &str, body: &str) -> String {
    let haystack = format!("{description} {body}").to_lowercase();
    TEMPORARY_MARKERS
        .iter()
        .find(|marker| haystack.contains(**marker))
        .copied()
        .unwrap_or("")
        .to_string()
}

/// `parse_record`: normalise one candidate, or return the refusal sentence.
pub fn parse_record(
    payload: &Map<String, Value>,
    require_scope: bool,
) -> Result<ParsedMemory, String> {
    let name = memory_slug(&py_text_or_empty(payload.get("name")));
    if name.is_empty() {
        return Err(
            "name is required: a short identifier with letters, digits or dashes.".to_string(),
        );
    }

    let raw_type = match payload.get("type") {
        Some(value) if crate::jsonutil::truthy(value) => Some(value),
        _ => payload.get("memory_type"),
    };
    let memory_type = py_text_or_empty(raw_type).trim().to_lowercase();
    if !MEMORY_TYPES.contains(&memory_type.as_str()) {
        let shown = if memory_type.is_empty() {
            "nothing".to_string()
        } else {
            memory_type.clone()
        };
        return Err(format!(
            "type must be one of {}; got {}.",
            MEMORY_TYPES.join(", "),
            string_repr(&shown)
        ));
    }

    let description = one_line(&py_text_or_empty(payload.get("description")));
    if description.is_empty() {
        return Err("description is required: one line saying what the memory is about.".into());
    }
    let description_len = description.chars().count();
    if description_len > MAX_DESCRIPTION_CHARS {
        return Err(format!(
            "description is {description_len} characters; an index line stays under \
             {MAX_DESCRIPTION_CHARS}."
        ));
    }

    let body = py_text_or_empty(payload.get("body")).trim().to_string();
    if body.is_empty() {
        return Err("body is required: the note itself, in the user's language.".to_string());
    }
    let body_len = body.chars().count();
    if body_len > MAX_BODY_CHARS {
        return Err(format!(
            "body is {body_len} characters; keep a memory under {MAX_BODY_CHARS} so recalling \
             it stays cheap."
        ));
    }

    if require_scope {
        let scope = py_text_or_empty(payload.get("scope"))
            .trim()
            .to_lowercase();
        if !SCOPES.contains(&scope.as_str()) {
            return Err("scope must be 'persistent' or 'current_task'.".to_string());
        }
        if scope != "persistent" {
            return Err(
                "only facts that still matter in a later session are stored. This one was \
                 scoped to the current task, so it was not saved - keep following it for the \
                 rest of this task, but do not treat it as a lasting rule."
                    .to_string(),
            );
        }
    }

    let temporary = temporary_marker(&description, &body);
    if !temporary.is_empty() {
        return Err(format!(
            "the phrase {} marks this as limited to the current conversation, and a memory \
             outlives it. Save the lasting part, or nothing.",
            string_repr(&temporary)
        ));
    }

    Ok(ParsedMemory {
        name,
        kind: memory_type,
        description,
        body,
    })
}

/// `should_store`: `None` when the body is new, otherwise why it would duplicate.
pub fn duplicate_reason(record: &ParsedMemory, existing: &[Memory]) -> Option<String> {
    existing
        .iter()
        .find(|item| item.body == record.body)
        .map(|item| {
            format!(
                "the same note is already stored as {}.",
                string_repr(&item.name)
            )
        })
}

fn truncate_chars(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

/// `render_memory_line`: one index line: type, name, and what it is about.
pub fn render_memory_line(record: &Memory) -> String {
    let description = truncate_chars(&one_line(&record.description), MAX_DESCRIPTION_CHARS);
    let kind = if record.kind.is_empty() {
        "user"
    } else {
        record.kind.as_str()
    };
    format!("- [{kind}] {}: {description}", record.name)
}

/// `render_memory_index`: as many lines as fit, plus how many did not.
pub fn render_memory_index(records: &[Memory], max_chars: usize) -> String {
    let named: Vec<&Memory> = records
        .iter()
        .filter(|record| !record.name.trim().is_empty())
        .collect();
    let mut lines: Vec<String> = Vec::new();
    let mut used = 0_usize;
    for (index, record) in named.iter().enumerate() {
        let line = render_memory_line(record);
        let line_len = line.chars().count();
        if used + line_len + 1 > max_chars {
            let remaining = named.len() - index;
            lines.push(format!(
                "- ({remaining} more memories are not shown; call memory_search with a \
                 keyword to find one.)"
            ));
            break;
        }
        lines.push(line);
        used += line_len + 1;
    }
    lines.join("\n")
}

fn search_terms(query: &str) -> Vec<String> {
    query
        .to_lowercase()
        .split(|character: char| {
            character.is_whitespace() || matches!(character, ',' | ';' | '/' | '|')
        })
        .filter(|term| !term.is_empty())
        .map(str::to_string)
        .collect()
}

/// `rank_memories`: name hits weigh more than description hits, which weigh
/// more than body hits; ties sort by name.
pub fn rank_memories(records: &[Memory], query: &str, limit: usize) -> Vec<Memory> {
    let terms = search_terms(query);
    let mut scored: Vec<(i64, Memory)> = Vec::new();
    for record in records {
        let name = record.name.to_lowercase();
        let description = record.description.to_lowercase();
        let body = record.body.to_lowercase();
        let mut score = if terms.is_empty() { 1 } else { 0 };
        for term in &terms {
            if name.contains(term) {
                score += 3;
            }
            if description.contains(term) {
                score += 2;
            }
            if body.contains(term) {
                score += 1;
            }
        }
        if score > 0 {
            scored.push((score, record.clone()));
        }
    }
    scored.sort_by(|left, right| {
        right
            .0
            .cmp(&left.0)
            .then_with(|| left.1.name.cmp(&right.1.name))
    });
    scored
        .into_iter()
        .take(limit.max(1))
        .map(|(_, record)| record)
        .collect()
}

/// A memory as the tool details carry it. The in-memory fallback has no
/// timestamps (the source's `InMemoryMemoryStore` has none either).
pub fn memory_to_value(record: &Memory, include_timestamps: bool) -> Value {
    let mut map = Map::new();
    map.insert("memory_id".to_string(), Value::String(record.memory_id.clone()));
    map.insert("name".to_string(), Value::String(record.name.clone()));
    map.insert("type".to_string(), Value::String(record.kind.clone()));
    map.insert(
        "description".to_string(),
        Value::String(record.description.clone()),
    );
    map.insert("body".to_string(), Value::String(record.body.clone()));
    map.insert(
        "source_task_id".to_string(),
        Value::String(record.source_task_id.clone()),
    );
    if include_timestamps {
        map.insert(
            "created_at".to_string(),
            Value::String(record.created_at.clone()),
        );
        map.insert(
            "updated_at".to_string(),
            Value::String(record.updated_at.clone()),
        );
    }
    Value::Object(map)
}
