//! Subagent / workflow / team builders for the friendly view.

use super::super::describe::{
    Ctx, FIELD_ORDER, as_object, fill, first_line, get, is_object, section_text, text_of,
};
use super::super::{FriendlyEvent, Tone};
use super::view;
use serde_json::Value;

pub(super) fn build_subagent(ctx: &Ctx<'_>, data: &Value) -> FriendlyEvent {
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

pub(super) fn build_workflow(ctx: &Ctx<'_>, data: &Value) -> FriendlyEvent {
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

pub(super) fn build_team(ctx: &Ctx<'_>, data: &Value) -> FriendlyEvent {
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
