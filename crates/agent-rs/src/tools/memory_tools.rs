//! The two memory tools, `memory_search` and `memory_save`, from
//! `agent/tools/memory_search/` and `agent/tools/memory_save/`.
//!
//! The run reads and writes either the database library (`Store`) or, when no
//! store is bound (the one-shot tool tester and library callers), the
//! in-memory list on [`ToolEnv`], matching the source's `InMemoryMemoryStore`.

use dao_rs::{Memory, MemoryUpsert};
use pycompat::string_repr;
use serde_json::{Map, Value, json};

use crate::prompts::py_text_or_empty;
use crate::tools::memory_notes::{
    DEFAULT_LIMIT, MAX_LIMIT, MAX_MEMORIES, MAX_RESULT_CHARS, ParsedMemory, duplicate_reason,
    memory_to_value, parse_record, rank_memories,
};
use crate::tools::{ToolEnv, ToolOutcome};

const DISABLED_TEXT: &str =
    "Memory is disabled for this deployment: nothing is stored and nothing can be recalled. \
     Answer from this conversation instead.";
const DISABLED_ERROR: &str = "memory is disabled for this deployment.";

/// Python `int(value)` for the subset of JSON that can reach a tool argument.
fn py_int(value: Option<&Value>) -> Option<i64> {
    match value? {
        Value::Null => None,
        Value::Bool(flag) => Some(i64::from(*flag)),
        Value::Number(number) => number
            .as_i64()
            .or_else(|| number.as_f64().map(|float| float.trunc() as i64)),
        Value::String(text) => text.trim().parse::<i64>().ok(),
        _ => None,
    }
}

fn memory_enabled(env: &ToolEnv) -> bool {
    env.memory_enabled
}

/// `MemoryBook.snapshot`: a read failure degrades to an empty library; a
/// disabled deployment never exposes its rows.
fn snapshot(env: &ToolEnv) -> Vec<Memory> {
    if !memory_enabled(env) {
        return Vec::new();
    }
    match &env.store {
        Some(store) => store
            .lock()
            .ok()
            .and_then(|store| store.list_memories().ok())
            .unwrap_or_default(),
        None => env
            .memories
            .lock()
            .map(|records| records.clone())
            .unwrap_or_default(),
    }
}

fn outcome(model_text: String, details: Value) -> ToolOutcome {
    ToolOutcome {
        model_text,
        event_category: None,
        event_title: String::new(),
        details,
        images: Vec::new(),
    }
}

fn disabled_search() -> ToolOutcome {
    outcome(
        DISABLED_TEXT.to_string(),
        json!({"success": false, "reason": "disabled", "matches": 0}),
    )
}

fn disabled_save() -> ToolOutcome {
    outcome(
        format!(
            "Error: {DISABLED_ERROR} The note was not saved; do not try again in this run. \
             Write it down in your answer instead if it matters to the user."
        ),
        json!({"success": false, "reason": "disabled", "error": DISABLED_ERROR}),
    )
}

fn render_note(record: &Memory) -> String {
    let kind = if record.kind.is_empty() {
        "user"
    } else {
        record.kind.as_str()
    };
    let mut parts = vec![format!("### [{kind}] {}", record.name)];
    let description = record.description.trim();
    if !description.is_empty() {
        parts.push(description.to_string());
    }
    let body = record.body.trim();
    if !body.is_empty() {
        parts.push(body.to_string());
    }
    parts.join("\n")
}

pub fn search(env: &ToolEnv, arguments: &Map<String, Value>) -> ToolOutcome {
    if !memory_enabled(env) {
        return disabled_search();
    }
    let text = py_text_or_empty(arguments.get("query"))
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if text.is_empty() {
        return outcome(
            "Error: query is required: pass a few keywords, such as a topic, a tool name or a \
             file name."
                .to_string(),
            json!({"success": false, "reason": "invalid_argument", "matches": 0}),
        );
    }
    let requested = py_int(arguments.get("limit"))
        .map(|value| value.clamp(1, MAX_LIMIT as i64) as usize)
        .unwrap_or(DEFAULT_LIMIT);

    let records = snapshot(env);
    let total = records.len();
    let found = rank_memories(&records, &text, requested);
    if found.is_empty() {
        if total == 0 {
            return outcome(
                "No memories have been stored yet.".to_string(),
                json!({"success": true, "query": text, "matches": 0, "total": 0}),
            );
        }
        return outcome(
            format!(
                "No stored memory matches {}. The library holds {total} note(s); try a single \
                 keyword such as a tool name, a module name or a topic.",
                string_repr(&text)
            ),
            json!({"success": true, "query": text, "matches": 0, "total": total}),
        );
    }

    let mut blocks: Vec<String> = Vec::new();
    let mut used = 0_usize;
    for record in &found {
        let block = render_note(record);
        let block_len = block.chars().count();
        if used + block_len + 2 > MAX_RESULT_CHARS {
            blocks.push(format!(
                "### ({} further match(es) not shown: the result is capped. Narrow the query \
                 if you need them.)",
                found.len() - blocks.len()
            ));
            break;
        }
        blocks.push(block);
        used += block_len + 2;
    }

    let header = format!(
        "{} of {total} stored memory note(s) match {}:",
        found.len(),
        string_repr(&text)
    );
    let mut text_out = header;
    for block in &blocks {
        text_out.push_str("\n\n");
        text_out.push_str(block);
    }
    let names: Vec<String> = found.iter().map(|record| record.name.clone()).collect();
    outcome(
        text_out,
        json!({
            "success": true,
            "query": text,
            "matches": found.len(),
            "total": total,
            "names": names,
        }),
    )
}

fn save_to_store(env: &ToolEnv, record: &ParsedMemory) -> Result<Memory, String> {
    if let Some(store) = &env.store {
        let store = store
            .lock()
            .map_err(|error| format!("Lock poisoned: {error}"))?;
        return store
            .upsert_memory(MemoryUpsert {
                name: record.name.clone(),
                kind: record.kind.clone(),
                description: record.description.clone(),
                body: record.body.clone(),
                source_task_id: env.task_id.clone(),
            })
            .map_err(|error| error.to_string());
    }

    let mut records = env
        .memories
        .lock()
        .map_err(|error| format!("Lock poisoned: {error}"))?;
    let stored = Memory {
        memory_id: record.name.clone(),
        name: record.name.clone(),
        kind: record.kind.clone(),
        description: record.description.clone(),
        body: record.body.clone(),
        source_task_id: env.task_id.clone(),
        created_at: String::new(),
        updated_at: String::new(),
    };
    if let Some(existing) = records.iter_mut().find(|item| item.name == record.name) {
        *existing = stored.clone();
    } else {
        records.push(stored.clone());
    }
    Ok(stored)
}

pub fn save(env: &ToolEnv, arguments: &Map<String, Value>) -> ToolOutcome {
    let normalized = match parse_record(arguments, true) {
        Ok(record) => record,
        Err(message) => {
            return outcome(
                format!("Error: {message}"),
                json!({"success": false, "reason": "invalid_argument", "error": message}),
            );
        }
    };

    let existing = snapshot(env);
    if let Some(why) = duplicate_reason(&normalized, &existing) {
        return outcome(
            format!("Nothing saved: {why}"),
            json!({
                "success": true,
                "saved": false,
                "reason": "duplicate",
                "name": normalized.name,
            }),
        );
    }
    let replaced = existing
        .iter()
        .any(|item| item.name == normalized.name);

    if !memory_enabled(env) {
        return disabled_save();
    }
    if existing.len() >= MAX_MEMORIES && !replaced {
        let message = format!(
            "the memory library already holds {MAX_MEMORIES} notes; delete an obsolete one \
             from the Memory page before adding another."
        );
        return outcome(
            format!("Error: memory is full: {message}"),
            json!({"success": false, "reason": "full", "error": message}),
        );
    }

    let stored = match save_to_store(env, &normalized) {
        Ok(stored) => stored,
        Err(error) => {
            return outcome(
                format!("Error: the memory could not be saved: {error}"),
                json!({"success": false, "reason": "store_error", "error": error}),
            );
        }
    };
    let verb = if replaced { "Replaced" } else { "Saved" };
    outcome(
        format!(
            "{verb} memory {} ({}): {}\nIt is now in the index every later session sees in \
             this workspace.",
            string_repr(&stored.name),
            stored.kind,
            stored.description
        ),
        json!({
            "success": true,
            "saved": true,
            "replaced": replaced,
            "memory": memory_to_value(&stored, env.store.is_some()),
        }),
    )
}
