//! The team runtime: persistent teammates, their inboxes and the shutdown
//! protocol, from `agent/agent_loop/team/`.
//!
//! - [`mailbox`] - how a message reaches an agent without entering another
//!   agent's context;
//! - [`teammate`] - what one teammate does (WORK, IDLE, resume, auto-claim);
//! - [`hub`] - who is on the team, what they sent, and how the run ends it;
//! - [`context`] - delivery into the lead's conversation between steps.

pub mod context;
pub mod hub;
mod hub_state;
pub mod mailbox;
pub mod teammate;

pub use context::inject_team_events;
pub use hub::{
    DEFAULT_CLOSE_SECONDS, DRAIN_POLL_SECONDS, EVENT_TEXT_LIMIT, TEAMMATE_EXCLUDED_TOOLS, TeamHub,
    is_excluded_from_teammate,
};
pub use mailbox::Mailbox;
pub use teammate::{
    DEFAULT_TEAMMATE_MAX_STEPS, IDLE_POLL_SECONDS, MAX_RESUMES_PER_TASK, TeammateRuntime,
    build_system_prompt,
};
