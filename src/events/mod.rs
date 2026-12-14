//! The friendly task-log view: `friendlyEvent.js` ported.
//!
//! The raw payload is written for debugging; this module turns one event into
//! the `{tone, headline, fields, sections}` a non-programmer can read, with the
//! per-locale vocabulary from `dict/` (the source's `events/dictionary/*.js`,
//! converted to JSON verbatim so a wording change stays a one-file edit).
//!
//! The reasoning trace is the friendly view's `thinking` section read on its
//! own (`buildReasoningView`): `None` is what lets the caller hide the tab
//! instead of opening it onto an empty panel.

mod dict;

use dict::{Dictionary, dictionary_for};

use serde_json::Value;

/// How the headline colors itself: the source's `info/success/danger/warning`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tone {
    Info,
    Success,
    Danger,
    Warning,
}

/// One row of the summary table.
#[derive(Debug, Clone)]
pub(crate) struct Field {
    pub(crate) label: String,
    pub(crate) value: String,
    pub(crate) mono: bool,
}

/// One block under the summary table.
#[derive(Debug, Clone)]
pub(crate) struct Section {
    pub(crate) kind: SectionKind,
    pub(crate) title: String,
    pub(crate) text: String,
    /// Raw-ish content (stdout, JSON dumps) keeps the bordered line-split
    /// block; prose (a query, the model's answer) renders as a paragraph.
    pub(crate) mono: bool,
    /// A right-aligned remark on the section's title line (the trace's line
    /// count is the only user so far).
    pub(crate) meta: String,
    pub(crate) rows: Vec<Field>,
    pub(crate) items: Vec<BlockItem>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SectionKind {
    Text,
    Entries,
    Blocks,
    Thinking,
}

/// One titled sub-block (a message, a tool call, a question).
#[derive(Debug, Clone)]
pub(crate) struct BlockItem {
    pub(crate) title: String,
    pub(crate) meta: String,
    pub(crate) text: String,
}

/// The whole view for one event.
#[derive(Debug, Clone)]
pub(crate) struct FriendlyEvent {
    pub(crate) tone: Tone,
    pub(crate) headline: String,
    pub(crate) fields: Vec<Field>,
    pub(crate) sections: Vec<Section>,
    pub(crate) empty_text: String,
}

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
const FIELD_ORDER: [&str; 36] = [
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

fn is_object(value: &Value) -> bool {
    matches!(value, Value::Object(_))
}

fn text_of(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

fn first_line(value: &Value, limit: usize) -> String {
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
fn fill(template: &str, params: &[(&str, String)]) -> String {
    let mut out = template.to_string();
    for (name, value) in params {
        out = out.replace(&format!("{{{name}}}"), value);
    }
    out
}

struct Ctx<'a> {
    dict: &'a Dictionary,
}

impl Ctx<'_> {
    fn label(&self, key: &str) -> String {
        self.dict
            .fields
            .get(key)
            .cloned()
            .unwrap_or_else(|| humanize(key))
    }

    fn text(&self, key: &str) -> String {
        self.dict.text.get(key).cloned().unwrap_or_default()
    }

    fn value_label(&self, key: &str, value: &str) -> Option<String> {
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
            Value::Array(items) => fill(&self.text("listItem"), &[("count", items.len().to_string())]),
            Value::Object(map) => fill(&self.text("objectItem"), &[("count", map.len().to_string())]),
            Value::String(text) => {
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

    fn field(&self, key: &str, value: &Value) -> Field {
        Field {
            label: self.label(key),
            value: self.format_scalar(key, value),
            mono: MONO_KEYS.contains(&key),
        }
    }

    fn object_rows(&self, value: &Value) -> Vec<Field> {
        let Value::Object(map) = value else {
            return Vec::new();
        };
        map.iter()
            .filter(|(key, _)| !TRACE_KEYS.contains(&key.as_str()) && !RAW_KEYS.contains(&key.as_str()))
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
    fn describe(&self, data: &Value, skip: &[&str], order: &[&str]) -> (Vec<Field>, Vec<Section>) {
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

fn humanize(key: &str) -> String {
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

fn get<'a>(data: &'a Value, key: &str) -> Option<&'a Value> {
    data.get(key)
}

fn member<'a>(data: &'a Value, keys: &[&str]) -> Option<&'a Value> {
    keys.iter().find_map(|key| data.get(*key))
}

fn as_object(value: Option<&Value>) -> Option<&serde_json::Map<String, Value>> {
    value.and_then(Value::as_object)
}

fn number_of(value: Option<&Value>) -> Option<i64> {
    value.and_then(Value::as_i64)
}

// ------------------------------------------------------------- payload readers

fn request_messages<'a>(ctx: &Ctx<'_>, data: &'a Value) -> Vec<&'a Value> {
    let raw = member(data, &["raw_request", "request_payload"]);
    let Some(messages) = as_object(raw).and_then(|raw| raw.get("messages")).and_then(Value::as_array)
    else {
        return Vec::new();
    };
    let _ = ctx;
    messages.iter().collect()
}

fn request_tools(ctx: &Ctx<'_>, data: &Value) -> Vec<ToolSpec> {
    let raw = member(data, &["raw_request", "request_payload"]);
    let Some(tools) = as_object(raw).and_then(|raw| raw.get("tools")).and_then(Value::as_array)
    else {
        return Vec::new();
    };
    let _ = ctx;
    tools
        .iter()
        .filter_map(|tool| {
            let shaped = as_object(Some(tool.get("function").unwrap_or(tool)))?;
            let name = shaped.get("name").and_then(Value::as_str)?;
            let description = shaped.get("description").and_then(Value::as_str).unwrap_or("");
            Some(ToolSpec {
                name: name.to_string(),
                description: description.to_string(),
            })
        })
        .collect()
}

struct ToolSpec {
    name: String,
    description: String,
}

struct ToolCall {
    name: String,
    args: String,
}

fn tool_calls_of(ctx: &Ctx<'_>, message: Option<&Value>) -> Vec<ToolCall> {
    let Some(calls) = message.and_then(|message| message.get("tool_calls")).and_then(Value::as_array)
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
            let args = shaped.get("arguments").cloned().unwrap_or(Value::Object(Default::default()));
            let args_text = match &args {
                Value::String(text) => text.clone(),
                other => pretty_json(other),
            };
            let _ = ctx;
            ToolCall { name, args: args_text }
        })
        .collect()
}

fn response_message(data: &Value) -> Option<&Value> {
    let raw = member(data, &["raw_response", "response_payload", "response"])?;
    let raw = as_object(Some(raw))?;
    let choice = raw.get("choices")?.as_array()?.first()?;
    choice.get("message")
}

fn response_usage(data: &Value) -> Option<&serde_json::Map<String, Value>> {
    let raw = member(data, &["raw_response", "response_payload", "response"])?;
    as_object(Some(raw))?.get("usage").and_then(Value::as_object)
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
pub(crate) fn response_thinking(data: &Value) -> String {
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

fn message_content_text(ctx: &Ctx<'_>, content: Option<&Value>) -> String {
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

fn role_text(ctx: &Ctx<'_>, role: Option<&Value>) -> String {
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

// ------------------------------------------------------------------- builders

fn build_start_task(ctx: &Ctx<'_>, data: &Value) -> FriendlyEvent {
    let (fields, sections) = ctx.describe(
        data,
        &[],
        &[
            "provider",
            "model",
            "model_id",
            "agent_id",
            "mode",
            "max_steps",
            "history_messages",
            "base_dir",
            "session_id",
            "stream",
            "supports_tool_calls",
            "thinking_mode",
            "max_output_tokens",
        ],
    );
    let headline = match data.get("model").and_then(Value::as_str) {
        Some(model) if !model.is_empty() => {
            fill(&ctx.text("startTask"), &[("model", model.to_string())])
        }
        _ => ctx.text("startTaskNoModel"),
    };
    view(Tone::Info, headline, fields, sections)
}

fn build_llm_request(ctx: &Ctx<'_>, data: &Value) -> FriendlyEvent {
    let messages = request_messages(ctx, data);
    let tools = request_tools(ctx, data);
    let mut fields = Vec::new();
    for key in ["step", "model", "provider"] {
        if let Some(value) = get(data, key)
            && !value.is_null()
        {
            fields.push(ctx.field(key, value));
        }
    }
    let message_count = number_of(get(data, "message_count"))
        .unwrap_or(messages.len() as i64);
    if message_count != 0 {
        fields.push(ctx.field("message_count", &Value::from(message_count)));
    }
    let tool_count = number_of(get(data, "tool_count")).unwrap_or(tools.len() as i64);
    if tool_count != 0 {
        fields.push(ctx.field("tool_count", &Value::from(tool_count)));
    }
    if let Some(value) = get(data, "tool_choice")
        && !value.is_null()
    {
        fields.push(ctx.field("tool_choice", value));
    }

    let mut sections = Vec::new();
    if !messages.is_empty() {
        let items = messages
            .iter()
            .enumerate()
            .map(|(index, message)| {
                let calls = tool_calls_of(ctx, Some(message));
                BlockItem {
                    title: fill(
                        &ctx.text("messageTitle"),
                        &[
                            ("index", (index + 1).to_string()),
                            ("role", role_text(ctx, message.get("role"))),
                        ],
                    ),
                    meta: if calls.is_empty() {
                        String::new()
                    } else {
                        let names = calls
                            .iter()
                            .map(|call| call.name.clone())
                            .collect::<Vec<_>>()
                            .join(", ");
                        fill(&ctx.text("messageToolMeta"), &[("tools", names)])
                    },
                    text: message_content_text(ctx, message.get("content")),
                }
            })
            .collect();
        sections.push(section_blocks(ctx.text("sectionMessages"), items));
    }
    if !tools.is_empty() {
        let rows = tools
            .iter()
            .enumerate()
            .map(|(index, tool)| Field {
                label: format!("{}. {}", index + 1, tool.name),
                value: tool.description.clone(),
                mono: false,
            })
            .collect();
        sections.push(section_entries(ctx.text("sectionTools"), rows));
    }

    let headline = match number_of(get(data, "step")) {
        Some(step) => fill(
            &ctx.text("llmRequest"),
            &[("step", step.to_string()), ("count", message_count.to_string())],
        ),
        None => fill(&ctx.text("llmRequestNoStep"), &[("count", message_count.to_string())]),
    };
    view(Tone::Info, headline, fields, sections)
}

fn build_llm_response(ctx: &Ctx<'_>, data: &Value) -> FriendlyEvent {
    let message = response_message(data);
    let calls = tool_calls_of(ctx, message);
    let mut fields = Vec::new();
    for key in ["step", "model", "finish_reason"] {
        if let Some(value) = get(data, key)
            && !value.is_null()
        {
            fields.push(ctx.field(key, value));
        }
    }
    let call_count = number_of(get(data, "tool_call_count")).unwrap_or(calls.len() as i64);
    if call_count != 0 {
        fields.push(ctx.field("tool_call_count", &Value::from(call_count)));
    }
    if let Some(stream) = get(data, "stream")
        && !stream.is_null()
    {
        fields.push(ctx.field("stream", stream));
    }
    for (key, unit) in [("first_token_ms", "first"), ("duration_ms", "duration")] {
        if let Some(value) = number_of(get(data, key)) {
            fields.push(Field {
                label: ctx.label(key),
                value: format!("{value} ms"),
                mono: false,
            });
            let _ = unit;
        }
    }

    let mut sections = Vec::new();
    // Reasoning first: it is what the model thought before producing the answer.
    let thinking = response_thinking(data);
    if !thinking.is_empty() {
        let lines = thinking.split('\n').count().to_string();
        let meta = fill(&ctx.text("thinkingMeta"), &[("lines", lines)]);
        sections.push(Section {
        mono: false,
            kind: SectionKind::Thinking,
            title: ctx.text("sectionThinking"),
            text: thinking,
            meta,
            rows: Vec::new(),
            items: Vec::new(),
        });
    }
    let content = get(data, "content").or_else(|| message.and_then(|message| message.get("content")));
    let content_text = message_content_text(ctx, content);
    if !content_text.is_empty() && content_text != ctx.text("emptyMessage") {
        sections.push(Section {
        mono: false,
            kind: SectionKind::Text,
            title: ctx.text("sectionContent"),
            text: content_text,
            rows: Vec::new(),
            items: Vec::new(),
            meta: String::new(),
        });
    }
    if !calls.is_empty() {
        let items = calls
            .iter()
            .enumerate()
            .map(|(index, call)| BlockItem {
                title: format!("{}. {}", index + 1, call.name),
                meta: String::new(),
                text: call.args.clone(),
            })
            .collect();
        sections.push(section_blocks(ctx.text("sectionToolCalls"), items));
    }
    if let Some(usage) = response_usage(data) {
        let rows = ctx.object_rows(&Value::Object(usage.clone()));
        sections.push(section_entries(ctx.text("sectionUsage"), rows));
    }

    let headline = if !calls.is_empty() {
        if let Some(step) = number_of(get(data, "step")) {
            fill(
                &ctx.text("llmResponseTools"),
                &[("step", step.to_string()), ("count", calls.len().to_string())],
            )
        } else {
            fill(&ctx.text("llmResponseNoStep"), &[])
        }
    } else if let Some(step) = number_of(get(data, "step")) {
        fill(&ctx.text("llmResponse"), &[("step", step.to_string())])
    } else {
        ctx.text("llmResponseNoStep")
    };
    view(Tone::Info, headline, fields, sections)
}

fn section_blocks(title: String, items: Vec<BlockItem>) -> Section {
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

fn section_entries(title: String, rows: Vec<Field>) -> Section {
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

fn section_text(title: String, text: String) -> Section {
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

fn build_tool_call(ctx: &Ctx<'_>, data: &Value) -> FriendlyEvent {
    let (mut fields, mut sections) = ctx.describe(data, &["arguments"], &["step", "name", "tool_call_id"]);
    let args = get(data, "arguments");
    match args {
        Some(args) if is_object(args) && !as_object(Some(args)).map(|map| map.is_empty()).unwrap_or(true) => {
            let (more_fields, more_sections) = ctx.describe(args, &[], &FIELD_ORDER);
            fields.extend(more_fields);
            sections.extend(more_sections);
        }
        Some(Value::String(text)) if !text.trim().is_empty() => {
            sections.push(section_text(ctx.text("sectionArguments"), text.clone()));
        }
        _ => {}
    }
    let name = get(data, "name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let headline = match number_of(get(data, "step")) {
        Some(step) => fill(
            &ctx.text("toolCall"),
            &[("step", step.to_string()), ("name", name)],
        ),
        None => fill(&ctx.text("toolCallNoStep"), &[("name", name)]),
    };
    view(Tone::Info, headline, fields, sections)
}

fn build_tool_result(ctx: &Ctx<'_>, data: &Value) -> FriendlyEvent {
    let failed = get(data, "is_error").and_then(Value::as_bool).unwrap_or(false);
    let skip: Vec<&str> = if failed {
        vec!["result"]
    } else {
        vec!["result", "is_error"]
    };
    let (mut fields, mut sections) = ctx.describe(data, &skip, &FIELD_ORDER);
    let parsed = get(data, "result")
        .and_then(Value::as_str)
        .and_then(|text| {
            let trimmed = text.trim();
            if trimmed.starts_with('{') || trimmed.starts_with('[') {
                serde_json::from_str::<Value>(trimmed).ok()
            } else {
                None
            }
        });
    if let Some(parsed) = parsed.filter(|parsed| is_object(parsed) && !parsed.as_object().map(|map| map.is_empty()).unwrap_or(true)) {
        let (more_fields, more_sections) = ctx.describe(&parsed, &["token_budget"], &FIELD_ORDER);
        fields.extend(more_fields);
        sections.extend(more_sections);
    } else if let Some(result) = get(data, "result")
        && !result.is_null()
        && !text_of(result).is_empty()
    {
        sections.push(section_text(ctx.text("sectionResult"), text_of(result)));
    }
    let name = get(data, "name").and_then(Value::as_str).unwrap_or("").to_string();
    let headline = if failed {
        fill(&ctx.text("toolResultFail"), &[("name", name)])
    } else {
        fill(&ctx.text("toolResultOk"), &[("name", name)])
    };
    view(
        if failed { Tone::Danger } else { Tone::Success },
        headline,
        fields,
        sections,
    )
}

fn build_exec(ctx: &Ctx<'_>, data: &Value) -> FriendlyEvent {
    let (fields, sections) = ctx.describe(data, &[], &FIELD_ORDER);
    let failed = get(data, "success").and_then(Value::as_bool) == Some(false);
    let command = get(data, "command")
        .and_then(Value::as_str)
        .unwrap_or("")
        .lines()
        .next()
        .unwrap_or("")
        .trim()
        .to_string();
    let template = match (failed, command.is_empty()) {
        (true, false) => "execFailedWithCommand",
        (true, true) => "execFailed",
        (false, false) => "execWithCommand",
        (false, true) => "exec",
    };
    let shown = if command.chars().count() > 48 {
        let cut: String = command.chars().take(48).collect();
        format!("{cut}…")
    } else {
        command
    };
    let headline = if shown.is_empty() {
        ctx.text(template)
    } else {
        fill(&ctx.text(template), &[("command", shown)])
    };
    view(
        if failed { Tone::Danger } else { Tone::Success },
        headline,
        fields,
        sections,
    )
}

fn build_file_event(ctx: &Ctx<'_>, data: &Value, kind: &str) -> FriendlyEvent {
    let path = get(data, "file_path")
        .or_else(|| get(data, "path"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let failed = get(data, "success").and_then(Value::as_bool) == Some(false);
    let (ok_key, failed_key) = match kind {
        "edit" => ("fileEdit", "fileEditFailed"),
        "delete" => ("fileDelete", "fileDeleteFailed"),
        _ => ("fileWrite", "fileWriteFailed"),
    };
    let template = if failed { failed_key } else { ok_key };
    let headline = fill(&ctx.text(template), &[("path", path.clone())]);
    let (fields, sections) = ctx.describe(data, &[], &FIELD_ORDER);
    let headline = if path.is_empty() {
        ctx.text("generic")
    } else {
        headline
    };
    view(
        if failed { Tone::Danger } else { Tone::Success },
        headline,
        fields,
        sections,
    )
}

fn build_error(ctx: &Ctx<'_>, data: &Value) -> FriendlyEvent {
    let (fields, sections) = ctx.describe(data, &[], &["step", "name", "type", "endpoint", "error"]);
    let error_label = ctx.label("error");
    let headline = get(data, "error")
        .and_then(Value::as_str)
        .and_then(|text| text.lines().next())
        .map(str::to_string)
        .unwrap_or_else(|| ctx.text("error"));
    view(
        Tone::Danger,
        headline,
        fields.into_iter().filter(|field| field.label != error_label).collect(),
        sections,
    )
}

fn build_permission_request(ctx: &Ctx<'_>, data: &Value) -> FriendlyEvent {
    let (fields, sections) = ctx.describe(data, &["request_id"], &["kind", "target", "scopes", "timeout_seconds", "summary"]);
    let tool = get(data, "tool")
        .or_else(|| get(data, "name"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let headline = if tool.is_empty() {
        ctx.text("permissionRequest")
    } else {
        format!("{}：{tool}", ctx.text("permissionRequest"))
    };
    view(Tone::Warning, headline, fields, sections)
}

fn build_permission_decision(ctx: &Ctx<'_>, data: &Value) -> FriendlyEvent {
    let (fields, sections) = ctx.describe(data, &[], &["kind", "target", "scope", "reason"]);
    view(Tone::Warning, ctx.text("permissionDecision"), fields, sections)
}

fn build_user_question(ctx: &Ctx<'_>, data: &Value) -> FriendlyEvent {
    let questions = get(data, "questions")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut fields = Vec::new();
    if !questions.is_empty() {
        fields.push(ctx.field("question_count", &Value::from(questions.len())));
    }
    let mut sections = Vec::new();
    if !questions.is_empty() {
        let items = questions
            .iter()
            .enumerate()
            .map(|(index, question)| {
                let options = question
                    .get("options")
                    .and_then(Value::as_array)
                    .map(|options| {
                        options
                            .iter()
                            .filter_map(|option| {
                                if is_object(option) {
                                    option
                                        .get("label")
                                        .or_else(|| option.get("value"))
                                        .and_then(Value::as_str)
                                        .map(str::to_string)
                                } else if let Value::String(text) = option {
                                    Some(text.clone())
                                } else {
                                    None
                                }
                            })
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                let title = question
                    .get("question")
                    .or_else(|| question.get("header"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                BlockItem {
                    title: format!("{}. {}", index + 1, title),
                    meta: if options.is_empty() {
                        String::new()
                    } else {
                        format!("{}{}{}", ctx.label("options"), ctx.text("labelSeparator"), options.join(" / "))
                    },
                    text: String::new(),
                }
            })
            .collect();
        sections.push(section_blocks(ctx.text("sectionQuestions"), items));
    }
    let count = questions.len();
    let headline = fill(
        &ctx.text("userQuestion"),
        &[(
            "count",
            number_of(get(data, "question_count")).unwrap_or(count as i64).to_string(),
        )],
    );
    view(Tone::Warning, headline, fields, sections)
}

fn build_user_answer(ctx: &Ctx<'_>, data: &Value) -> FriendlyEvent {
    let (fields, sections) = ctx.describe(data, &[], &["status", "answered_count", "question_count"]);
    view(Tone::Success, ctx.text("userAnswer"), fields, sections)
}

fn build_generic(ctx: &Ctx<'_>, data: &Value, tone: Option<Tone>) -> FriendlyEvent {
    let (fields, sections) = ctx.describe(data, &[], &FIELD_ORDER);
    view(tone.unwrap_or(Tone::Info), String::new(), fields, sections)
}

fn build_subagent(ctx: &Ctx<'_>, data: &Value) -> FriendlyEvent {
    let phase = get(data, "phase").and_then(Value::as_str).unwrap_or("started").to_string();
    let failed = phase == "failed" || get(data, "is_error").and_then(Value::as_bool) == Some(true);
    let (mut fields, mut sections) = ctx.describe(
        data,
        &["prompt", "result", "arguments", "subagent_id"],
        &["phase", "steps_used", "tool_calls", "duration_ms", "step", "name"],
    );
    if let Some(prompt) = get(data, "prompt").filter(|value| !text_of(value).is_empty()) {
        sections.push(section_text(ctx.text("sectionSubagentBrief"), text_of(prompt)));
    }
    if let Some(args) = get(data, "arguments").filter(|value| is_object(value)) {
        let (more_fields, more_sections) = ctx.describe(args, &[], &FIELD_ORDER);
        fields.extend(more_fields);
        sections.extend(more_sections);
    }
    if let Some(result) = get(data, "result").filter(|value| !text_of(value).is_empty()) {
        let title = if phase == "tool" {
            ctx.text("sectionResult")
        } else {
            ctx.text("sectionSubagentReport")
        };
        sections.push(section_text(title, text_of(result)));
    }
    let brief = first_line(&get(data, "prompt").cloned().unwrap_or(Value::Null), 60);
    let headline = match phase.as_str() {
        "tool" => fill(&ctx.text("subagentTool"), &[("name", text_of(&get(data, "name").cloned().unwrap_or(Value::Null)))]),
        "done" => ctx.text("subagentDone"),
        "failed" => ctx.text("subagentFailed"),
        _ => {
            if brief.is_empty() {
                ctx.text("subagentStartedNoBrief")
            } else {
                fill(&ctx.text("subagentStarted"), &[("prompt", brief)])
            }
        }
    };
    let tone = if failed {
        Tone::Danger
    } else if phase == "done" {
        Tone::Success
    } else {
        Tone::Info
    };
    view(tone, headline, fields, sections)
}

fn build_workflow(ctx: &Ctx<'_>, data: &Value) -> FriendlyEvent {
    let kind = get(data, "type").and_then(Value::as_str).unwrap_or("agent").to_string();
    let status = get(data, "status").and_then(Value::as_str).unwrap_or("").to_string();
    let failed = status == "failed" || get(data, "is_error").and_then(Value::as_bool) == Some(true);
    let (fields, mut sections) = ctx.describe(
        data,
        &["type", "run_id", "workflow", "message", "error"],
        &["phase", "label", "status", "agents", "tokens", "resume", "output_file"],
    );
    for (key, title_key) in [("message", "sectionWorkflowMessage"), ("error", "sectionWorkflowError")] {
        if let Some(value) = get(data, key).filter(|value| !text_of(value).is_empty()) {
            sections.push(section_text(ctx.text(title_key), text_of(value)));
        }
    }
    let workflow = get(data, "workflow")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let workflow = if workflow.is_empty() {
        ctx.text("empty")
    } else {
        workflow
    };
    let headline = match kind.as_str() {
        "started" => {
            let resume = get(data, "resume").and_then(Value::as_bool) == Some(true);
            let template = if resume { "workflowResumed" } else { "workflowStarted" };
            fill(&ctx.text(template), &[("workflow", workflow)])
        }
        "phase" => fill(
            &ctx.text("workflowPhase"),
            &[("phase", text_of(&get(data, "phase").cloned().unwrap_or(Value::Null)))],
        ),
        "agent" => {
            let template = if status == "cached" {
                "workflowAgentCached"
            } else {
                "workflowAgent"
            };
            fill(&ctx.text(template), &[("label", text_of(&get(data, "label").cloned().unwrap_or(Value::Null)))])
        }
        "log" => {
            let line = first_line(&get(data, "message").cloned().unwrap_or(Value::Null), 80);
            if line.is_empty() {
                ctx.text("workflowLog")
            } else {
                line
            }
        }
        _ if status == "completed" => ctx.text("workflowFinished"),
        _ if status == "stopped" => ctx.text("workflowStopped"),
        _ => ctx.text("workflowFailed"),
    };
    let tone = if failed {
        Tone::Danger
    } else if status == "completed" {
        Tone::Success
    } else {
        Tone::Info
    };
    view(tone, headline, fields, sections)
}

fn build_debug(ctx: &Ctx<'_>, event_title: &str, data: &Value) -> FriendlyEvent {
    if event_title.to_lowercase().contains("start task execution") {
        return build_start_task(ctx, data);
    }
    build_generic(ctx, data, Some(Tone::Info))
}

fn default_tone(data: &Value) -> Tone {
    if get(data, "is_error").and_then(Value::as_bool) == Some(true)
        || get(data, "success").and_then(Value::as_bool) == Some(false)
    {
        return Tone::Danger;
    }
    if get(data, "success").and_then(Value::as_bool) == Some(true)
        || get(data, "status").and_then(Value::as_str) == Some("success")
    {
        return Tone::Success;
    }
    Tone::Info
}

fn view(tone: Tone, headline: String, fields: Vec<Field>, sections: Vec<Section>) -> FriendlyEvent {
    FriendlyEvent {
        tone,
        headline,
        fields,
        sections,
        empty_text: String::new(),
    }
}

/// `buildFriendlyEvent`: one event in, the readable view out.
pub(crate) fn build_friendly_event(
    category: &str,
    title: &str,
    data: &Value,
    lang: crate::i18n::Lang,
) -> FriendlyEvent {
    let ctx = Ctx {
        dict: dictionary_for(lang),
    };
    let category = category.to_lowercase();
    let mut built = match category.as_str() {
        "llm_request" => build_llm_request(&ctx, data),
        "llm_response" => build_llm_response(&ctx, data),
        "tool_call" => build_tool_call(&ctx, data),
        "tool_result" => build_tool_result(&ctx, data),
        "workflow" => build_workflow(&ctx, data),
        "subagent" => build_subagent(&ctx, data),
        "error" => build_error(&ctx, data),
        "file_write" => build_file_event(&ctx, data, "write"),
        "file_edit" => build_file_event(&ctx, data, "edit"),
        "file_delete" => build_file_event(&ctx, data, "delete"),
        "exec" => build_exec(&ctx, data),
        "permission_request" => build_permission_request(&ctx, data),
        "permission_decision" => build_permission_decision(&ctx, data),
        "user_question" => build_user_question(&ctx, data),
        "user_answer" => build_user_answer(&ctx, data),
        "debug" => build_debug(&ctx, title, data),
        _ => build_generic(&ctx, data, Some(default_tone(data))),
    };

    let headline = if built.headline.is_empty() {
        if title.is_empty() {
            ctx.text("generic")
        } else {
            title.to_string()
        }
    } else {
        built.headline
    };
    built.headline = headline;
    built.empty_text = ctx.text("noDetails");
    built.fields.retain(|field| !field.value.is_empty());
    built.sections.retain(|section| match section.kind {
        SectionKind::Text | SectionKind::Thinking => !section.text.is_empty(),
        SectionKind::Entries => !section.rows.is_empty(),
        SectionKind::Blocks => !section.items.is_empty(),
    });
    built
}

/// `buildReasoningView`: the thinking section on its own, or `None` when the
/// turn has no trace.
pub(crate) fn build_reasoning_view(
    category: &str,
    title: &str,
    data: &Value,
    lang: crate::i18n::Lang,
) -> Option<Section> {
    let view = build_friendly_event(category, title, data, lang);
    view.sections
        .into_iter()
        .find(|section| section.kind == SectionKind::Thinking)
}
