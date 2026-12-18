//! The team a run's ``team_*`` tools talk to, from `agent/tools/team_port.py`.
//!
//! The tools cannot own threads or a provider; the runtime is injected as this
//! small port. `None` is the offline team: every action is refused with the
//! reason ``offline``, and a status read answers with an empty team.

use serde_json::Value;

use crate::tools::team_protocol::{LEAD, TeamError};

pub const OFFLINE_TEXT: &str = "the team runtime is not available in this run; no teammate can be started or messaged from here";

pub trait TeamPort: Send + Sync {
    fn spawn(
        &self,
        name: &str,
        role: &str,
        prompt: &str,
        task_id: &str,
    ) -> Result<String, TeamError>;

    fn send(&self, sender: &str, to: &str, content: &str) -> Result<String, TeamError>;

    fn roster(&self) -> Vec<Value>;

    fn drain(&self, timeout: f64) -> Vec<Value>;

    fn shutdown(&self, name: &str) -> Result<String, TeamError>;
}

/// Who a call is recorded as: the lead's own name when nobody said otherwise.
pub fn sender_of(sender: &str) -> String {
    let text = sender.trim();
    if text.is_empty() {
        LEAD.to_string()
    } else {
        text.to_string()
    }
}
