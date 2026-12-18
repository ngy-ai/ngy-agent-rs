//! Keeping one run inside the budgets the model and disk impose, from
//! `agent/agent_loop/compaction.py`.
//!
//! Order matters: snip the message count, then (before each request) shrink
//! consumed results and fit unread ones, and only when that cannot reach the
//! limit summarize the old history. Right after a tool batch, move oversized
//! results to files.

use std::collections::HashSet;
use std::sync::Arc;

use serde_json::Value;

use crate::events::EventEmitter;
use crate::provider::ChatProvider;
use crate::team::{TeamHub, inject_team_events};
use crate::tools::background::{BackgroundTasks, inject_background_results};

pub mod compact_history;
pub mod micro_compact;
pub mod result_budget;
pub mod snip_compact;
pub mod todo_reminder;

pub use compact_history::{CompactSummary, compact_history};
pub use micro_compact::{ContextSummary, estimate_chars, mark_seen, prepare_context};
pub use result_budget::{ResultBudgetSummary, apply_result_budget};
pub use snip_compact::{SnipSummary, apply_snip_compact};
pub use todo_reminder::{REMINDER_TEXT, TodoReminder, append_to_last_tool_message};

/// Runs the compaction steps of one run in their fixed order.
pub struct ContextCompactor {
    base_dir: Option<String>,
    emitter: EventEmitter,
    user_query: String,
    provider: Arc<dyn ChatProvider>,
    background: Option<Arc<BackgroundTasks>>,
    team: Option<TeamHub>,
}

impl ContextCompactor {
    pub fn new(
        base_dir: Option<String>,
        emitter: EventEmitter,
        user_query: String,
        provider: Arc<dyn ChatProvider>,
        background: Option<Arc<BackgroundTasks>>,
        team: Option<TeamHub>,
    ) -> Self {
        Self {
            base_dir,
            emitter,
            user_query,
            provider,
            background,
            team,
        }
    }

    /// Prepare `messages` for the request of `step`; returns the history
    /// summary report when the model-written step ran.
    pub fn before_request(
        &self,
        messages: &mut Vec<Value>,
        seen: &mut HashSet<String>,
        step: usize,
    ) -> Option<CompactSummary> {
        apply_snip_compact(
            messages,
            None,
            self.base_dir.as_deref(),
            &self.emitter,
            step,
        );
        inject_background_results(
            messages,
            self.background.as_deref(),
            &self.emitter,
            step,
        );
        inject_team_events(messages, self.team.as_ref(), &self.emitter, step);
        let max_input_tokens = self.provider.config().max_input_tokens.max(0);
        let context = prepare_context(
            messages,
            seen,
            self.base_dir.as_deref(),
            &self.emitter,
            step,
            None,
            max_input_tokens,
        );
        if !context.still_over {
            return None;
        }
        Some(compact_history(
            messages,
            &self.user_query,
            self.provider.as_ref(),
            self.base_dir.as_deref(),
            &self.emitter,
            step,
            context.context_limit,
            None,
            None,
        ))
    }

    /// Bound only the tool results just appended to `messages`.
    pub fn after_tool_batch(
        &self,
        messages: &mut [Value],
        batch_start: usize,
        step: usize,
    ) -> ResultBudgetSummary {
        apply_result_budget(
            messages,
            batch_start,
            self.base_dir.as_deref(),
            &self.emitter,
            step,
            None,
            None,
        )
    }
}
