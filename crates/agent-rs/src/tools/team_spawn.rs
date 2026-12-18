//! ``team_spawn``: start one persistent teammate, from
//! `agent/tools/team_spawn/`.
//!
//! The teammate's own tool calls pass through the permission gate, so the
//! spawn itself has nothing to confirm.

use serde_json::{Map, Value, json};

use crate::tools::team_port::{OFFLINE_TEXT, TeamPort};
use crate::tools::team_protocol::{
    TeamError, argument_text, check_keywords, run_team_action, success_outcome, validate_name,
    validate_prompt, validate_role,
};
use crate::tools::{ToolError, ToolOutcome};

pub const TEAM_SPAWN_TOOL_NAME: &str = "team_spawn";

pub fn execute(
    arguments: &Map<String, Value>,
    team: Option<&dyn TeamPort>,
) -> Result<ToolOutcome, ToolError> {
    check_keywords(
        arguments,
        &["name", "role", "prompt", "task_id"],
        "make_team_spawn.<locals>.team_spawn()",
    )?;
    Ok(run_team_action(|| {
        let name = validate_name(arguments.get("name"))?;
        let role = validate_role(arguments.get("role"))?;
        let prompt = validate_prompt(arguments.get("prompt"))?;
        let wanted = argument_text(arguments.get("task_id"));
        let Some(team) = team else {
            return Err(TeamError::with_reason(OFFLINE_TEXT, "offline"));
        };
        let message = team.spawn(&name, &role, &prompt, &wanted)?;
        let mut details = Map::new();
        details.insert("name".to_string(), json!(name));
        details.insert(
            "task_id".to_string(),
            if wanted.is_empty() {
                Value::Null
            } else {
                json!(wanted)
            },
        );
        Ok(success_outcome(message, details))
    }))
}
