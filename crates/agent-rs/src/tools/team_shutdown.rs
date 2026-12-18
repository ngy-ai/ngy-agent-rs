//! ``team_shutdown``: the lead's half of the typed shutdown handshake, from
//! `agent/tools/team_shutdown/`.

use serde_json::{Map, Value, json};

use crate::tools::team_port::{OFFLINE_TEXT, TeamPort};
use crate::tools::team_protocol::{
    TeamError, check_keywords, run_team_action, success_outcome, validate_name,
};
use crate::tools::{ToolError, ToolOutcome};

pub const TEAM_SHUTDOWN_TOOL_NAME: &str = "team_shutdown";

pub fn execute(
    arguments: &Map<String, Value>,
    team: Option<&dyn TeamPort>,
) -> Result<ToolOutcome, ToolError> {
    check_keywords(
        arguments,
        &["name"],
        "make_team_shutdown.<locals>.team_shutdown()",
    )?;
    Ok(run_team_action(|| {
        let teammate = validate_name(arguments.get("name"))?;
        let Some(team) = team else {
            return Err(TeamError::with_reason(OFFLINE_TEXT, "offline"));
        };
        let message = team.shutdown(&teammate)?;
        let mut details = Map::new();
        details.insert("name".to_string(), json!(teammate));
        Ok(success_outcome(message, details))
    }))
}
