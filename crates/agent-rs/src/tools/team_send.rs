//! ``team_send``: one message to a teammate or to the coordinator, from
//! `agent/tools/team_send/`.
//!
//! Messages are mailbox records, not tool results: the recipient reads them
//! between its own steps.

use serde_json::{Map, Value, json};

use crate::tools::team_port::{OFFLINE_TEXT, TeamPort, sender_of};
use crate::tools::team_protocol::{
    TeamError, argument_text, check_keywords, run_team_action, success_outcome, validate_content,
};
use crate::tools::{ToolError, ToolOutcome};

pub const TEAM_SEND_TOOL_NAME: &str = "team_send";

pub fn execute(
    arguments: &Map<String, Value>,
    team: Option<&dyn TeamPort>,
    team_sender: &str,
) -> Result<ToolOutcome, ToolError> {
    check_keywords(
        arguments,
        &["to", "content"],
        "make_team_send.<locals>.team_send()",
    )?;
    Ok(run_team_action(|| {
        let recipient = argument_text(arguments.get("to"));
        let content = validate_content(arguments.get("content"))?;
        let sender = sender_of(team_sender);
        let Some(team) = team else {
            return Err(TeamError::with_reason(OFFLINE_TEXT, "offline"));
        };
        let message = team.send(&sender, &recipient, &content)?;
        let mut details = Map::new();
        details.insert("to".to_string(), json!(recipient));
        details.insert("sender".to_string(), json!(sender));
        Ok(success_outcome(message, details))
    }))
}
