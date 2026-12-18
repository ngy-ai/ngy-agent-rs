//! ``team_status``: the roster plus the events the team sent since the last
//! call, from `agent/tools/team_status/`.

use serde_json::{Map, Value, json};

use crate::tools::team_port::TeamPort;
use crate::tools::team_protocol::{
    check_keywords, error_outcome, format_events, render_roster, success_outcome,
    validate_wait_seconds,
};
use crate::tools::{ToolError, ToolOutcome};

pub const TEAM_STATUS_TOOL_NAME: &str = "team_status";

pub fn execute(
    arguments: &Map<String, Value>,
    team: Option<&dyn TeamPort>,
) -> Result<ToolOutcome, ToolError> {
    check_keywords(
        arguments,
        &["wait_seconds"],
        "make_team_status.<locals>.team_status()",
    )?;
    let seconds = match validate_wait_seconds(arguments.get("wait_seconds")) {
        Ok(seconds) => seconds,
        Err(error) => return Ok(error_outcome(&error)),
    };
    let (events, roster) = match team {
        Some(team) => {
            let events = team.drain(seconds);
            let roster = team.roster();
            (events, roster)
        }
        None => (Vec::new(), Vec::new()),
    };
    let model_text = format!("{}\n\n{}", render_roster(&roster), format_events(&events));
    let mut details = Map::new();
    details.insert("roster".to_string(), Value::Array(roster));
    details.insert("events".to_string(), Value::Array(events));
    details.insert("wait_seconds".to_string(), json!(seconds));
    Ok(success_outcome(model_text, details))
}
