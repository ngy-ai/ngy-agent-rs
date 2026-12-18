//! Task checkpoints: snapshot a workspace into a private git repository outside
//! it, one branch per task, so a finished task's file changes can be inspected
//! and undone (source: `agent/checkpoints/`).
//!
//! The repository is never the user's own `.git`: every command addresses an
//! explicit `--git-dir`/`--work-tree` pair. A checkpoint is an aid, never a gate:
//! the store records its own failures and lets the tool call it wrapped stand.

pub mod git;
pub mod layout;
pub mod records;
pub mod snapshot;
pub mod store;

pub use records::{
    Change, RevertResult, STATUS_ADDED, STATUS_DELETED, STATUS_MODIFIED, parse_name_status,
    parse_numstat, status_of,
};
pub use store::{CheckpointStore, Sides};
