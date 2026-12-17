//! Pure helpers of the task prompt dialogs, split from `prompt.rs` so both
//! files stay under the size rule (ADR-210/211).

use serde_json::Value;

use crate::*;

/// Sentinel for the free-form row; it is never a label the model sent.
pub(crate) const QUESTION_OTHER: &str = "__other__";

/// Build the answers a `QuestionPrompt` submit sends. Kept pure so the mapping
/// rule (picked label first, then the trimmed note) is testable without a window.
pub(crate) fn question_answers(
    questions: &[agent_rs::prompts::Question],
    selected: &HashMap<String, String>,
    notes: &HashMap<String, String>,
) -> Vec<(String, Vec<String>)> {
    questions
        .iter()
        .map(|question| {
            let mut list = Vec::new();
            if let Some(picked) = selected.get(&question.id)
                && picked != QUESTION_OTHER
            {
                list.push(picked.clone());
            }
            if let Some(note) = notes.get(&question.id) {
                let note = note.trim();
                if !note.is_empty() {
                    list.push(note.to_string());
                }
            }
            (question.id.clone(), list)
        })
        .collect()
}

pub(crate) fn prompt_primary_button(theme: &Theme, label: &str) -> Div {
    action_button(theme, label, false)
        .bg(theme.primary)
        .border_color(theme.primary)
        .text_color(theme.primary_foreground)
}

pub(crate) fn prompt_text(theme: &Theme, text: &str) -> Div {
    let mut block = v_flex()
        .w_full()
        .min_w(px(0.))
        .gap_0()
        .p_2()
        .rounded_md()
        .border_1()
        .border_color(theme.border)
        .bg(theme.muted);
    for line in text.split('\n') {
        let shown = if line.is_empty() { " " } else { line };
        block = block.child(
            div()
                .text_xs()
                .min_w(px(0.))
                .whitespace_normal()
                .child(shown.to_string()),
        );
    }
    block
}

pub(crate) fn radio_circle(theme: &Theme, selected: bool) -> Div {
    let ring = div()
        .size(px(14.))
        .flex_shrink_0()
        .rounded_full()
        .border_1()
        .border_color(if selected {
            theme.primary
        } else {
            theme.border
        })
        .flex()
        .items_center()
        .justify_center();
    if selected {
        ring.child(div().size(px(6.)).rounded_full().bg(theme.primary))
    } else {
        ring
    }
}

pub(crate) fn detail_label(key: &str) -> &str {
    match key {
        "command" => "command",
        "description" => "description",
        "code" => "code",
        "content" => "content",
        "content_bytes" => "content_bytes",
        "old_string" => "old_string",
        "new_string" => "new_string",
        "reason" => "reason",
        "gitDiff" => "diff",
        "match_count" => "matches",
        "encoding" => "encoding",
        "action" => "action",
        "pid" => "pid",
        "window_id" => "window",
        "element_token" => "element",
        "text" => "text",
        "key" => "key",
        "keys" => "keys",
        "delivery_mode" => "delivery",
        "purpose" => "purpose",
        "url" => "url",
        "method" => "method",
        "vault_auth_key" => "vault key",
        "auth_scheme" => "auth",
        "auth_header_name" => "header",
        "content_type" => "content type",
        other => other,
    }
}

pub(crate) fn detail_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        Value::Bool(flag) => (if *flag { "true" } else { "false" }).to_string(),
        Value::Null => String::new(),
        Value::Array(items) => items.iter().map(detail_text).collect::<Vec<_>>().join(","),
        Value::Object(_) => serde_json::to_string(value).unwrap_or_default(),
    }
}
