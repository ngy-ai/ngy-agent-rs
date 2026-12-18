//! `workflow`: run a saved orchestration through one call, from
//! `agent/tools/workflow/`.
//!
//! The model picks a name from the host registry and passes arguments; it cannot
//! submit code or metadata. The call blocks until the script finishes and
//! returns one JSON result carrying the run id, so a later call can resume from
//! the journal. `permission` stays `none`: a workflow's sub-agents have no
//! tools, so there is nothing here for the permission gate to approve - the
//! model is choosing an orchestration, not reaching the machine.

use serde_json::{Map, Value};

use crate::tools::{ToolError, ToolOutcome};
use crate::workflow::{WorkflowError, WorkflowRuntime};

pub const WORKFLOW_TOOL_NAME: &str = "workflow";
pub const NO_RUNNER_TEXT: &str = "The workflow tool is not available in this run (no workflow runtime is bound). Continue the task yourself without running a saved workflow.";

/// `(name, args, resume_from_run_id) -> payload`. `None` means this run cannot
/// run a workflow.
pub trait WorkflowToolRunner: Send + Sync {
    fn run_workflow(
        &self,
        name: &str,
        args: Option<&Map<String, Value>>,
        resume_from_run_id: Option<&str>,
    ) -> Result<Value, WorkflowError>;
}

impl WorkflowToolRunner for WorkflowRuntime {
    fn run_workflow(
        &self,
        name: &str,
        args: Option<&Map<String, Value>>,
        resume_from_run_id: Option<&str>,
    ) -> Result<Value, WorkflowError> {
        let args_value = args.map(|map| Value::Object(map.clone()));
        WorkflowRuntime::run(self, name, args_value.as_ref(), resume_from_run_id)
    }
}

/// `workflow_impl`: validate the selection and return the runner's payload as
/// Python `json.dumps(payload, ensure_ascii=False, default=str)` text.
pub fn workflow_impl(
    name: &Value,
    args: &Value,
    resume_from_run_id: &Value,
    runner: Option<&dyn WorkflowToolRunner>,
) -> Result<String, ToolError> {
    let Some(name) = name.as_str() else {
        return Err(ToolError::with_reason(
            "The 'name' argument is required and cannot be blank.",
            "invalid_argument",
        ));
    };
    let name = name.trim();
    if name.is_empty() {
        return Err(ToolError::with_reason(
            "The 'name' argument is required and cannot be blank.",
            "invalid_argument",
        ));
    }
    if !args.is_null() && !args.is_object() {
        return Err(ToolError::with_reason(
            "The 'args' argument must be an object.",
            "invalid_argument",
        ));
    }
    let resume = if resume_from_run_id.is_null() {
        None
    } else {
        let Some(text) = resume_from_run_id.as_str() else {
            return Err(ToolError::with_reason(
                "The 'resume_from_run_id' argument must be a string.",
                "invalid_argument",
            ));
        };
        let text = text.trim();
        if text.is_empty() { None } else { Some(text) }
    };
    let Some(runner) = runner else {
        return Ok(NO_RUNNER_TEXT.to_string());
    };
    let payload = runner
        .run_workflow(name, args.as_object(), resume)
        .map_err(|error| ToolError::with_reason(error.message, &error.reason))?;
    Ok(crate::jsonutil::dumps(&payload))
}

/// `make_workflow_tool`: the closure's keyword check plus [`workflow_impl`].
pub fn execute(
    arguments: &Map<String, Value>,
    runner: Option<&dyn WorkflowToolRunner>,
) -> Result<ToolOutcome, ToolError> {
    for key in arguments.keys() {
        if !matches!(key.as_str(), "name" | "args" | "resume_from_run_id") {
            return Err(ToolError::new(format!(
                "make_workflow_tool.<locals>.workflow() got an unexpected keyword argument {}",
                pycompat::string_repr(key)
            )));
        }
    }
    let text = workflow_impl(
        arguments.get("name").unwrap_or(&Value::Null),
        arguments.get("args").unwrap_or(&Value::Null),
        arguments.get("resume_from_run_id").unwrap_or(&Value::Null),
        runner,
    )?;
    Ok(ToolOutcome {
        model_text: text,
        event_category: None,
        event_title: String::new(),
        details: Value::Null,
        images: Vec::new(),
    })
}
