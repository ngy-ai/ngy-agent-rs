//! Rust port of the task-execution backend (`agent/agent_loop`, `agent/runtime`,
//! `agent/history`, `agent/provider` and the core tools).
//!
//! The window creates a task row with [`launch`] and then runs it on a background
//! thread with [`runner::run_prepared_task`]. `fixtures/` and `tests/` hold the
//! evidence captured from the Python implementation; see `DECISIONS.md` (ADR-100)
//! for the scope of this slice and every deliberate difference.

pub mod agents_md;
pub mod checkpoints;
pub mod context;
pub mod events;
pub mod file_access;
pub mod history;
pub mod jsonutil;
pub mod launch;
pub mod live;
pub mod loop_run;
pub mod memory_extract;
pub mod messages;
pub mod modes;
pub mod naming;
pub mod output_store;
pub mod prompt;
pub mod prompts;
pub mod provider;
pub mod purge;
pub mod rate_limit;
pub mod reasoning_translate;
pub mod recovery;
pub mod replay;
pub mod runner;
pub mod scheduling;
pub mod streaming;
pub mod subagent;
pub mod team;
pub mod task_stop;
pub mod text_encoding;
pub mod token_budget;
pub mod tokenizers;
pub mod tool_test;
pub mod tools;
pub mod transcript;
pub mod vault_store;
pub mod vision;
pub mod web_config;
pub mod web_encoding;
pub mod web_error;
pub mod web_http;
pub mod web_urls;
pub mod workflow;
