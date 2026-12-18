//! Delivering team events into the lead's conversation, from
//! `agent/agent_loop/team_context.py`.
//!
//! Between two steps, append one `user` message carrying what arrived since the
//! last turn. A team event is a message, not a tool result: nothing ties it to
//! a tool call, so it never reuses a call id.

use serde_json::{Value, json};

use crate::events::EventEmitter;
use crate::team::TeamHub;
use crate::tools::team_protocol::format_events;

/// Append one message with everything the team sent; returns how many events.
pub fn inject_team_events(
    messages: &mut Vec<Value>,
    team: Option<&TeamHub>,
    emitter: &EventEmitter,
    step: usize,
) -> usize {
    let Some(team) = team else {
        return 0;
    };
    let events = team.drain(0.0);
    if events.is_empty() {
        return 0;
    }
    let content = format_events(&events);
    messages.push(json!({"role": "user", "content": content}));
    let summaries: Vec<Value> = events
        .iter()
        .map(|event| {
            json!({
                "from": event.get("from").cloned().unwrap_or(Value::Null),
                "to": event.get("to").cloned().unwrap_or(Value::Null),
                "type": event.get("type").cloned().unwrap_or(Value::Null),
            })
        })
        .collect();
    emitter.debug(
        "Team events delivered",
        json!({
            "step": step,
            "count": events.len(),
            "events": summaries,
        }),
    );
    events.len()
}
