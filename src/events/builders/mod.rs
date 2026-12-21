//! Per-event builders for the friendly view, plus the public entry points.

mod llm;

use super::describe::{
    Ctx, FIELD_ORDER, as_object, fill, first_line, get, is_object, number_of, section_blocks,
    section_text, text_of,
};
use super::dict::dictionary_for;
use super::{BlockItem, Field, FriendlyEvent, Section, SectionKind, Tone};
use llm::{build_llm_request, build_llm_response};
use serde_json::Value;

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

fn build_tool_call(ctx: &Ctx<'_>, data: &Value) -> FriendlyEvent {
    let (mut fields, mut sections) =
        ctx.describe(data, &["arguments"], &["step", "name", "tool_call_id"]);
    let args = get(data, "arguments");
    match args {
        Some(args)
            if is_object(args)
                && !as_object(Some(args))
                    .map(|map| map.is_empty())
                    .unwrap_or(true) =>
        {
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
    let failed = get(data, "is_error")
        .and_then(Value::as_bool)
        .unwrap_or(false);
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
    if let Some(parsed) = parsed.filter(|parsed| {
        is_object(parsed) && !parsed.as_object().map(|map| map.is_empty()).unwrap_or(true)
    }) {
        let (more_fields, more_sections) = ctx.describe(&parsed, &["token_budget"], &FIELD_ORDER);
        fields.extend(more_fields);
        sections.extend(more_sections);
    } else if let Some(result) = get(data, "result")
        && !result.is_null()
        && !text_of(result).is_empty()
    {
        sections.push(section_text(ctx.text("sectionResult"), text_of(result)));
    }
    let name = get(data, "name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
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

fn build_computer(ctx: &Ctx<'_>, data: &Value) -> FriendlyEvent {
    let (fields, sections) = ctx.describe(data, &[], &FIELD_ORDER);
    let failed = get(data, "success").and_then(Value::as_bool) == Some(false);
    let headline = if failed {
        ctx.text("computerFailed")
    } else {
        ctx.text("computer")
    };
    view(
        if failed { Tone::Danger } else { Tone::Success },
        headline,
        fields,
        sections,
    )
}

fn build_error(ctx: &Ctx<'_>, data: &Value) -> FriendlyEvent {
    let (fields, sections) =
        ctx.describe(data, &[], &["step", "name", "type", "endpoint", "error"]);
    let error_label = ctx.label("error");
    let headline = get(data, "error")
        .and_then(Value::as_str)
        .and_then(|text| text.lines().next())
        .map(str::to_string)
        .unwrap_or_else(|| ctx.text("error"));
    view(
        Tone::Danger,
        headline,
        fields
            .into_iter()
            .filter(|field| field.label != error_label)
            .collect(),
        sections,
    )
}

fn build_permission_request(ctx: &Ctx<'_>, data: &Value) -> FriendlyEvent {
    let (fields, sections) = ctx.describe(
        data,
        &["request_id"],
        &["kind", "target", "scopes", "timeout_seconds", "summary"],
    );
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
    view(
        Tone::Warning,
        ctx.text("permissionDecision"),
        fields,
        sections,
    )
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
                        format!(
                            "{}{}{}",
                            ctx.label("options"),
                            ctx.text("labelSeparator"),
                            options.join(" / ")
                        )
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
            number_of(get(data, "question_count"))
                .unwrap_or(count as i64)
                .to_string(),
        )],
    );
    view(Tone::Warning, headline, fields, sections)
}

fn build_user_answer(ctx: &Ctx<'_>, data: &Value) -> FriendlyEvent {
    let (fields, sections) =
        ctx.describe(data, &[], &["status", "answered_count", "question_count"]);
    view(Tone::Success, ctx.text("userAnswer"), fields, sections)
}

fn build_generic(ctx: &Ctx<'_>, data: &Value, tone: Option<Tone>) -> FriendlyEvent {
    let (fields, sections) = ctx.describe(data, &[], &FIELD_ORDER);
    view(tone.unwrap_or(Tone::Info), String::new(), fields, sections)
}

fn build_subagent(ctx: &Ctx<'_>, data: &Value) -> FriendlyEvent {
    let phase = get(data, "phase")
        .and_then(Value::as_str)
        .unwrap_or("started")
        .to_string();
    let failed = phase == "failed" || get(data, "is_error").and_then(Value::as_bool) == Some(true);
    let (mut fields, mut sections) = ctx.describe(
        data,
        &["prompt", "result", "arguments", "subagent_id"],
        &[
            "phase",
            "steps_used",
            "tool_calls",
            "duration_ms",
            "step",
            "name",
        ],
    );
    if let Some(prompt) = get(data, "prompt").filter(|value| !text_of(value).is_empty()) {
        sections.push(section_text(
            ctx.text("sectionSubagentBrief"),
            text_of(prompt),
        ));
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
        "tool" => fill(
            &ctx.text("subagentTool"),
            &[(
                "name",
                text_of(&get(data, "name").cloned().unwrap_or(Value::Null)),
            )],
        ),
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
    let kind = get(data, "type")
        .and_then(Value::as_str)
        .unwrap_or("agent")
        .to_string();
    let status = get(data, "status")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let failed = status == "failed" || get(data, "is_error").and_then(Value::as_bool) == Some(true);
    let (fields, mut sections) = ctx.describe(
        data,
        &["type", "run_id", "workflow", "message", "error"],
        &[
            "phase",
            "label",
            "status",
            "agents",
            "tokens",
            "resume",
            "output_file",
        ],
    );
    for (key, title_key) in [
        ("message", "sectionWorkflowMessage"),
        ("error", "sectionWorkflowError"),
    ] {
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
            let template = if resume {
                "workflowResumed"
            } else {
                "workflowStarted"
            };
            fill(&ctx.text(template), &[("workflow", workflow)])
        }
        "phase" => fill(
            &ctx.text("workflowPhase"),
            &[(
                "phase",
                text_of(&get(data, "phase").cloned().unwrap_or(Value::Null)),
            )],
        ),
        "agent" => {
            let template = if status == "cached" {
                "workflowAgentCached"
            } else {
                "workflowAgent"
            };
            fill(
                &ctx.text(template),
                &[(
                    "label",
                    text_of(&get(data, "label").cloned().unwrap_or(Value::Null)),
                )],
            )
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

fn build_team(ctx: &Ctx<'_>, data: &Value) -> FriendlyEvent {
    let phase = get(data, "phase").map(text_of).unwrap_or_default();
    let teammate = get(data, "teammate")
        .or_else(|| get(data, "from"))
        .filter(|value| !text_of(value).is_empty())
        .map(text_of)
        .unwrap_or_else(|| ctx.text("empty"));
    let kind = get(data, "type").map(text_of).unwrap_or_default();
    let failed = get(data, "is_error").and_then(Value::as_bool) == Some(true) || kind == "error";
    let (mut fields, mut sections) = ctx.describe(
        data,
        &[
            "phase",
            "teammate",
            "from",
            "to",
            "type",
            "brief",
            "content",
            "result",
            "arguments",
            "is_error",
        ],
        &["role", "task_id", "step", "name", "request_id"],
    );
    if let Some(brief) = get(data, "brief").filter(|value| !text_of(value).is_empty()) {
        sections.push(section_text(ctx.text("sectionTeamBrief"), text_of(brief)));
    }
    if let Some(args) = get(data, "arguments").filter(|value| {
        is_object(value)
            && as_object(Some(*value))
                .map(|map| !map.is_empty())
                .unwrap_or(false)
    }) {
        let (more_fields, more_sections) = ctx.describe(args, &[], &FIELD_ORDER);
        fields.extend(more_fields);
        sections.extend(more_sections);
    }
    if let Some(result) =
        get(data, "result").filter(|value| !value.is_null() && !text_of(value).is_empty())
    {
        sections.push(section_text(ctx.text("sectionTeamReport"), text_of(result)));
    }
    if let Some(content) = get(data, "content").filter(|value| !text_of(value).is_empty()) {
        let title = if kind == "result" {
            ctx.text("sectionTeamReport")
        } else {
            ctx.text("sectionTeamMessage")
        };
        sections.push(section_text(title, text_of(content)));
    }
    let (headline, tone) = match phase.as_str() {
        "spawned" => (
            fill(&ctx.text("teamSpawned"), &[("name", teammate)]),
            Tone::Info,
        ),
        "tool" => {
            let tool = get(data, "name")
                .map(text_of)
                .filter(|text| !text.is_empty())
                .unwrap_or_else(|| ctx.text("empty"));
            let template = if failed {
                ctx.text("teamToolFailed")
            } else {
                ctx.text("teamTool")
            };
            (
                fill(&template, &[("tool", tool)]),
                if failed { Tone::Danger } else { Tone::Success },
            )
        }
        "stopped" => (
            fill(&ctx.text("teamStopped"), &[("name", teammate)]),
            Tone::Info,
        ),
        "closed" => (ctx.text("teamClosed"), Tone::Info),
        _ => {
            let kind_label = ctx
                .value_label("type", &kind)
                .filter(|label| !label.is_empty())
                .unwrap_or_else(|| ctx.text("sectionTeamMessage"));
            let from = get(data, "from")
                .filter(|value| !text_of(value).is_empty())
                .map(text_of)
                .unwrap_or_else(|| ctx.text("empty"));
            let to = get(data, "to")
                .filter(|value| !text_of(value).is_empty())
                .map(text_of)
                .unwrap_or_else(|| ctx.text("empty"));
            let tone = if failed {
                Tone::Danger
            } else if kind == "result" {
                Tone::Success
            } else {
                Tone::Info
            };
            (
                fill(
                    &ctx.text("teamMessage"),
                    &[("kind", kind_label), ("from", from), ("to", to)],
                ),
                tone,
            )
        }
    };
    view(tone, headline, fields, sections)
}

fn build_debug(
    ctx: &Ctx<'_>,
    event_title: &str,
    data: &Value,
    lang: crate::i18n::Lang,
) -> FriendlyEvent {
    if event_title.to_lowercase().contains("start task execution") {
        return build_start_task(ctx, data);
    }
    if event_title.trim().eq_ignore_ascii_case("Task finished") {
        return build_task_finished(ctx, data, lang);
    }
    build_generic(ctx, data, Some(Tone::Info))
}

/// `Task finished` carries a single `result`: show it directly instead of
/// laying out a key-value table. An empty result (missing, null or whitespace)
/// reads as the localized "none" rather than falling back to the event title;
/// any other fields, if they ever appear, still go through `describe`.
fn build_task_finished(ctx: &Ctx<'_>, data: &Value, lang: crate::i18n::Lang) -> FriendlyEvent {
    let (fields, sections) = ctx.describe(data, &["result"], &FIELD_ORDER);
    let result = match get(data, "result") {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Null) | None => String::new(),
        Some(other) => text_of(other),
    };
    let headline = if result.trim().is_empty() {
        crate::i18n::tr(lang, "guiEventNoResult").to_string()
    } else {
        result
    };
    view(Tone::Info, headline, fields, sections)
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
        "team" => build_team(&ctx, data),
        "error" => build_error(&ctx, data),
        "file_write" => build_file_event(&ctx, data, "write"),
        "file_edit" => build_file_event(&ctx, data, "edit"),
        "file_delete" => build_file_event(&ctx, data, "delete"),
        "exec" => build_exec(&ctx, data),
        "computer" => build_computer(&ctx, data),
        "permission_request" => build_permission_request(&ctx, data),
        "permission_decision" => build_permission_decision(&ctx, data),
        "user_question" => build_user_question(&ctx, data),
        "user_answer" => build_user_answer(&ctx, data),
        "debug" => build_debug(&ctx, title, data, lang),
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
