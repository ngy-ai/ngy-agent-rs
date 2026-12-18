//! `subagent`: delegate one self-contained task to a fresh conversation, from
//! `agent/tools/subagent/`.
//!
//! The tool package owns the contract: validate the brief and hand it to the
//! run's nested-loop runner. A run with no runner bound (a library call, the
//! CLI, a test) says so instead of raising - the model then continues itself.

use serde_json::{Map, Value};

use crate::subagent::SubagentRunner;
use crate::tools::{ToolError, ToolOutcome};

pub const SUBAGENT_TOOL_NAME: &str = "subagent";
pub const NO_RUNNER_TEXT: &str = "The subagent tool is not available in this run (no subagent runner is bound). Continue the task yourself without delegating.";

/// Python's `bool(value)` for JSON-shaped arguments, used by `str(prompt or "")`.
fn is_falsy(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Bool(flag) => !*flag,
        Value::Number(number) => number.as_f64() == Some(0.0),
        Value::String(text) => text.is_empty(),
        Value::Array(items) => items.is_empty(),
        Value::Object(map) => map.is_empty(),
    }
}

/// Python's call-time keyword check for `def subagent(prompt: object = None)`:
/// unexpected keywords win over the missing argument, in argument order.
fn call_type_error(arguments: &Map<String, Value>) -> Option<String> {
    for key in arguments.keys() {
        if key != "prompt" {
            return Some(format!(
                "make_subagent_tool.<locals>.subagent() got an unexpected keyword argument {}",
                pycompat::string_repr(key)
            ));
        }
    }
    None
}

/// `subagent_impl`: validate the brief and return the runner's report.
pub fn subagent_impl(
    prompt: &Value,
    runner: Option<&dyn SubagentRunner>,
) -> Result<String, ToolError> {
    let text = if is_falsy(prompt) {
        String::new()
    } else {
        pycompat::str_of(prompt)
    };
    let text = text.trim().to_string();
    if text.is_empty() {
        return Err(ToolError::with_reason(
            "The 'prompt' argument is required and cannot be blank.",
            "invalid_argument",
        ));
    }
    let Some(runner) = runner else {
        return Ok(NO_RUNNER_TEXT.to_string());
    };
    Ok(runner.run(&text))
}

pub fn execute(
    arguments: &Map<String, Value>,
    runner: Option<&dyn SubagentRunner>,
) -> Result<ToolOutcome, ToolError> {
    if let Some(message) = call_type_error(arguments) {
        return Err(ToolError::new(message));
    }
    let prompt = arguments.get("prompt").unwrap_or(&Value::Null);
    let report = subagent_impl(prompt, runner)?;
    Ok(ToolOutcome {
        model_text: report,
        event_category: None,
        event_title: String::new(),
        details: Value::Null,
        images: Vec::new(),
    })
}
