//! LLM request / response builders for the friendly view.

use super::super::describe::{
    Ctx, fill, get, message_content_text, number_of, request_messages, request_tools,
    response_message, response_thinking, response_usage, role_text, section_blocks,
    section_entries, tool_calls_of,
};
use super::super::{BlockItem, Field, FriendlyEvent, Section, SectionKind, Tone};
use super::view;
use serde_json::Value;

pub(super) fn build_llm_request(ctx: &Ctx<'_>, data: &Value) -> FriendlyEvent {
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
    let message_count = number_of(get(data, "message_count")).unwrap_or(messages.len() as i64);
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
            &[
                ("step", step.to_string()),
                ("count", message_count.to_string()),
            ],
        ),
        None => fill(
            &ctx.text("llmRequestNoStep"),
            &[("count", message_count.to_string())],
        ),
    };
    view(Tone::Info, headline, fields, sections)
}

pub(super) fn build_llm_response(ctx: &Ctx<'_>, data: &Value) -> FriendlyEvent {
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
    let content =
        get(data, "content").or_else(|| message.and_then(|message| message.get("content")));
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
                &[
                    ("step", step.to_string()),
                    ("count", calls.len().to_string()),
                ],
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
