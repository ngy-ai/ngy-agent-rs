//! Data shaping and payload readers for the friendly view.

use super::dict::Dictionary;
use super::{BlockItem, Field, Section, SectionKind};
use serde_json::Value;

const TRACE_KEYS: [&str; 3] = ["trace_id", "span_id", "parent_span_id"];
const RAW_KEYS: [&str; 6] = [
    "raw_request",
    "raw_response",
    "request_payload",
    "response_payload",
    "request",
    "tools",
];
const LONG_TEXT_KEYS: [&str; 10] = [
    "content", "text", "stdout", "stderr", "output", "query", "prompt", "error", "message", "body",
];
const MONO_KEYS: [&str; 12] = [
    "path",
    "file_path",
    "command",
    "base_dir",
    "session_id",
    "task_id",
    "request_id",
    "tool_call_id",
    "model_id",
    "agent_id",
    "encoding",
    "output_file",
];
pub(super) const FIELD_ORDER: [&str; 36] = [
    "step",
    "name",
    "action",
    "path",
    "file_path",
    "command",
    "model",
    "provider",
    "mode",
    "status",
    "success",
    "is_error",
    "kind",
    "target",
    "scope",
    "reason",
    "exit_code",
    "start_line",
    "end_line",
    "returned_lines",
    "total_lines",
    "truncated",
    "file_bytes_read",
    "bytes_written",
    "created",
    "finish_reason",
    "message_count",
    "tool_count",
    "tool_call_count",
    "tool_choice",
    "history_messages",
    "max_steps",
    "max_output_tokens",
    "thinking_mode",
    "supports_tool_calls",
    "stream",
];

pub(super) fn is_object(value: &Value) -> bool {
    matches!(value, Value::Object(_))
}

pub(super) fn text_of(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

pub(super) fn first_line(value: &Value, limit: usize) -> String {
    let text = text_of(value);
    let line = text.trim().lines().next().unwrap_or("").trim();
    if line.is_empty() {
        return String::new();
    }
    if line.chars().count() > limit {
        let cut: String = line.chars().take(limit).collect();
        format!("{cut}…")
    } else {
        line.to_string()
    }
}

/// `fillTemplate`: `{name}` slots, unknown names kept visible.
pub(super) fn fill(template: &str, params: &[(&str, String)]) -> String {
    let mut out = template.to_string();
    for (name, value) in params {
        out = out.replace(&format!("{{{name}}}"), value);
    }
    out
}

pub(super) struct Ctx<'a> {
    pub(super) dict: &'a Dictionary,
}

impl Ctx<'_> {
    pub(super) fn label(&self, key: &str) -> String {
        self.dict
            .fields
            .get(key)
            .cloned()
            .unwrap_or_else(|| humanize(key))
    }

    pub(super) fn text(&self, key: &str) -> String {
        self.dict.text.get(key).cloned().unwrap_or_default()
    }

    pub(super) fn value_label(&self, key: &str, value: &str) -> Option<String> {
        self.dict
            .values
            .get(key)
            .and_then(|table| table.get(value))
            .cloned()
    }

    fn format_scalar(&self, key: &str, value: &Value) -> String {
        match value {
            Value::Null => self.text("empty"),
            Value::Bool(flag) => {
                if *flag {
                    self.text("yes")
                } else {
                    self.text("no")
                }
            }
            Value::Number(number) => {
                if key.contains("bytes") {
                    format_bytes(number.as_f64().unwrap_or(0.0))
                } else if number.as_f64() == Some(0.0) && key == "max_output_tokens" {
                    self.text("unlimited")
                } else {
                    number.to_string()
                }
            }
            Value::Array(items) => fill(
                &self.text("listItem"),
                &[("count", items.len().to_string())],
            ),
            Value::Object(map) => fill(
                &self.text("objectItem"),
                &[("count", map.len().to_string())],
            ),
            Value::String(text) => {
                if text.is_empty() {
                    return self.text("empty");
                }
                if let Some(mapped) = self.value_label(key, text) {
                    return mapped;
                }
                const LIMIT: usize = 160;
                if text.chars().count() > LIMIT {
                    let cut: String = text.chars().take(LIMIT).collect();
                    format!("{cut}…")
                } else {
                    text.clone()
                }
            }
        }
    }

    pub(super) fn field(&self, key: &str, value: &Value) -> Field {
        Field {
            label: self.label(key),
            value: self.format_scalar(key, value),
            mono: MONO_KEYS.contains(&key),
        }
    }

    pub(super) fn object_rows(&self, value: &Value) -> Vec<Field> {
        let Value::Object(map) = value else {
            return Vec::new();
        };
        map.iter()
            .filter(|(key, _)| {
                !TRACE_KEYS.contains(&key.as_str()) && !RAW_KEYS.contains(&key.as_str())
            })
            .map(|(key, item)| {
                let value_text = if is_object(item) || matches!(item, Value::Array(_)) {
                    pretty_json(item)
                } else {
                    self.format_scalar(key, item)
                };
                Field {
                    label: self.label(key),
                    value: value_text,
                    mono: MONO_KEYS.contains(&key.as_str()),
                }
            })
            .collect()
    }

    /// `describeData`: short values become summary rows, long text becomes a
    /// block, objects become their own entries table. Order first, then
    /// whatever the payload carries that the order did not name.
    pub(super) fn describe(
        &self,
        data: &Value,
        skip: &[&str],
        order: &[&str],
    ) -> (Vec<Field>, Vec<Section>) {
        let Value::Object(map) = data else {
            return (Vec::new(), Vec::new());
        };
        let mut fields = Vec::new();
        let mut sections = Vec::new();
        let mut seen: Vec<String> = Vec::new();
        // The order's keys go first; whatever the payload carries beyond them
        // follows in stored order. One pass, no second look at a key.
        let mut keys: Vec<String> = order
            .iter()
            .filter(|key| map.contains_key(**key))
            .map(|key| key.to_string())
            .collect();
        for key in map.keys() {
            if !keys.contains(key) {
                keys.push(key.clone());
            }
        }
        for key in keys {
            let Some(value) = map.get(&key) else { continue };
            let key = key.as_str();
            if seen.iter().any(|visited| visited == key) || skip.contains(&key) {
                continue;
            }
            if TRACE_KEYS.contains(&key) || RAW_KEYS.contains(&key) {
                continue;
            }
            seen.push(key.to_string());

            if is_object(value) {
                let rows = self.object_rows(value);
                if !rows.is_empty() {
                    sections.push(section_entries(self.label(key), rows));
                }
                continue;
            }

            if let Value::Array(items) = value {
                if items.is_empty() {
                    continue;
                }
                let scalars_only = items
                    .iter()
                    .all(|item| !is_object(item) && !matches!(item, Value::Array(_)));
                if scalars_only {
                    let joined = items
                        .iter()
                        .map(|item| self.format_scalar(key, item))
                        .collect::<Vec<_>>()
                        .join(&self.text("listSeparator"));
                    if joined.chars().count() <= 60 {
                        fields.push(Field {
                            label: self.label(key),
                            value: joined,
                            mono: false,
                        });
                        continue;
                    }
                }
                let text = if scalars_only {
                    items
                        .iter()
                        .map(|item| self.format_scalar(key, item))
                        .collect::<Vec<_>>()
                        .join("\n")
                } else {
                    pretty_json(value)
                };
                sections.push(section_text(self.label(key), text));
                continue;
            }

            if let Value::String(text) = value
                && LONG_TEXT_KEYS.contains(&key)
                && !text.is_empty()
            {
                sections.push(section_text(self.label(key), text.clone()));
                continue;
            }

            fields.push(self.field(key, value));
        }
        (fields, sections)
    }
}

pub(super) fn humanize(key: &str) -> String {
    key.replace('_', " ")
        .split(' ')
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn format_bytes(size: f64) -> String {
    if size < 1024.0 {
        format!("{} B", size as i64)
    } else if size < 1024.0 * 1024.0 {
        format!("{:.1} KB", size / 1024.0)
    } else {
        format!("{:.1} MB", size / (1024.0 * 1024.0))
    }
}

fn pretty_json(value: &Value) -> String {
    serde_json::to_string_pretty(value).unwrap_or_else(|_| value.to_string())
}

pub(super) fn get<'a>(data: &'a Value, key: &str) -> Option<&'a Value> {
    data.get(key)
}

fn member<'a>(data: &'a Value, keys: &[&str]) -> Option<&'a Value> {
    keys.iter().find_map(|key| data.get(*key))
}

pub(super) fn as_object(value: Option<&Value>) -> Option<&serde_json::Map<String, Value>> {
    value.and_then(Value::as_object)
}

pub(super) fn number_of(value: Option<&Value>) -> Option<i64> {
    value.and_then(Value::as_i64)
}

// ------------------------------------------------------------- payload readers

pub(super) fn request_messages<'a>(ctx: &Ctx<'_>, data: &'a Value) -> Vec<&'a Value> {
    let raw = member(data, &["raw_request", "request_payload"]);
    let Some(messages) = as_object(raw)
        .and_then(|raw| raw.get("messages"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    let _ = ctx;
    messages.iter().collect()
}

pub(super) fn request_tools(ctx: &Ctx<'_>, data: &Value) -> Vec<ToolSpec> {
    let raw = member(data, &["raw_request", "request_payload"]);
    let Some(tools) = as_object(raw)
        .and_then(|raw| raw.get("tools"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    let _ = ctx;
    tools
        .iter()
        .filter_map(|tool| {
            let shaped = as_object(Some(tool.get("function").unwrap_or(tool)))?;
            let name = shaped.get("name").and_then(Value::as_str)?;
            let description = shaped
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or("");
            Some(ToolSpec {
                name: name.to_string(),
                description: description.to_string(),
            })
        })
        .collect()
}

pub(super) struct ToolSpec {
    pub(super) name: String,
    pub(super) description: String,
}

pub(super) struct ToolCall {
    pub(super) name: String,
    pub(super) args: String,
}

pub(super) fn tool_calls_of(ctx: &Ctx<'_>, message: Option<&Value>) -> Vec<ToolCall> {
    let Some(calls) = message
        .and_then(|message| message.get("tool_calls"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    calls
        .iter()
        .map(|call| {
            let shaped = call.get("function").unwrap_or(call);
            let name = shaped
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let args = shaped
                .get("arguments")
                .cloned()
                .unwrap_or(Value::Object(Default::default()));
            let args_text = match &args {
                Value::String(text) => text.clone(),
                other => pretty_json(other),
            };
            let _ = ctx;
            ToolCall {
                name,
                args: args_text,
            }
        })
        .collect()
}

pub(super) fn response_message(data: &Value) -> Option<&Value> {
    let raw = member(data, &["raw_response", "response_payload", "response"])?;
    let raw = as_object(Some(raw))?;
    let choice = raw.get("choices")?.as_array()?.first()?;
    choice.get("message")
}

pub(super) fn response_usage(data: &Value) -> Option<&serde_json::Map<String, Value>> {
    let raw = member(data, &["raw_response", "response_payload", "response"])?;
    as_object(Some(raw))?
        .get("usage")
        .and_then(Value::as_object)
}

fn thinking_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Array(items) => items
            .iter()
            .map(thinking_text)
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n"),
        _ => {
            if let Some(text) = value.get("text").and_then(Value::as_str) {
                text.to_string()
            } else if let Some(text) = value.get("thinking").and_then(Value::as_str) {
                text.to_string()
            } else {
                String::new()
            }
        }
    }
}

/// All known spellings of the reasoning field folded into one string
/// (`responseThinking`): the event's own `reasoning` first, then the message's.
pub(super) fn response_thinking(data: &Value) -> String {
    let explicit = data.get("reasoning").map(thinking_text).unwrap_or_default();
    if !explicit.trim().is_empty() {
        return explicit.trim().to_string();
    }
    let Some(message) = response_message(data) else {
        return String::new();
    };
    ["reasoning", "reasoning_content", "thinking"]
        .iter()
        .filter_map(|key| message.get(*key).map(thinking_text))
        .filter(|text| !text.trim().is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
        .trim()
        .to_string()
}

pub(super) fn message_content_text(ctx: &Ctx<'_>, content: Option<&Value>) -> String {
    let Some(content) = content else {
        return ctx.text("emptyMessage");
    };
    match content {
        Value::Null => ctx.text("emptyMessage"),
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts
            .iter()
            .map(|part| match part {
                Value::String(text) => text.clone(),
                other => {
                    let text = other.get("text").and_then(Value::as_str);
                    match text {
                        Some(text) => text.to_string(),
                        None => {
                            let kind = other.get("type").and_then(Value::as_str);
                            if matches!(kind, Some("image_url") | Some("image")) {
                                ctx.text("imagePlaceholder")
                            } else {
                                pretty_json(other)
                            }
                        }
                    }
                }
            })
            .collect::<Vec<_>>()
            .join("\n"),
        other => pretty_json(other),
    }
}

pub(super) fn role_text(ctx: &Ctx<'_>, role: Option<&Value>) -> String {
    let normalized = role.and_then(Value::as_str).unwrap_or("").to_lowercase();
    let key = match normalized.as_str() {
        "system" => "roleSystem",
        "user" => "roleUser",
        "assistant" => "roleAssistant",
        "tool" => "roleTool",
        "developer" => "roleDeveloper",
        _ => "roleUnknown",
    };
    ctx.text(key)
}

pub(super) fn section_blocks(title: String, items: Vec<BlockItem>) -> Section {
    Section {
        mono: false,
        kind: SectionKind::Blocks,
        title,
        text: String::new(),
        rows: Vec::new(),
        items,
        meta: String::new(),
    }
}

pub(super) fn section_entries(title: String, rows: Vec<Field>) -> Section {
    Section {
        mono: false,
        kind: SectionKind::Entries,
        title,
        text: String::new(),
        rows,
        items: Vec::new(),
        meta: String::new(),
    }
}

pub(super) fn section_text(title: String, text: String) -> Section {
    Section {
        mono: true,
        kind: SectionKind::Text,
        title,
        text,
        rows: Vec::new(),
        items: Vec::new(),
        meta: String::new(),
    }
}
