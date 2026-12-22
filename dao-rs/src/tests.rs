//! The fixture tests, one file per dumped fixture.
//!
//! They were inline in `lib.rs`; the blocks themselves are unchanged.
//! `use crate::*` is what their own `use super::*` reaches.

use crate::*;

mod agent_write_fixture;
mod backup;
mod board_tasks;
mod console_fixture;
mod data_version;
mod event_pagination;
mod event_payload;
mod legacy_policy_import;
mod llm_write_fixture;
mod mcp_selection_fixture;
mod mcp_write_fixture;
mod memory_write_fixture;
mod overview_fixture;
mod policy_storage;
mod policy_storage_fixture;
mod schedule_fixture;
mod schedule_run_fixture;
mod schedule_write_fixture;
mod schema_fixture;
mod session_event_search;
mod session_write_fixture;
mod settings_fixture;
mod settings_write_fixture;
mod skill_fixture;
mod skills_roots_write_fixture;
mod task_detail_fixture;
mod task_maintenance;
mod translations;
mod web_backend_fixture;
mod workspace_unique_root;
mod workspace_write_fixture;
