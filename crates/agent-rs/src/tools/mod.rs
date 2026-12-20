//! The tool registry and permission gate, from `agent/tools/registry.py` and
//! `agent/tools/permissions.py`.
//!
//! One run registers the tools allowed for its agent/mode (intersected with the
//! tools this crate implements), gates each call by permission mode and dispatches
//! it. Models see OpenAI function schemas dumped from the source registry
//! (`fixtures/tool_schemas.json`), so parameter names and descriptions are byte-for-
//! byte what the Python registry advertised.
//!
//! Permission scope: the deny-list and remembered approvals are read from the
//! policy tables in the run's `Store` (ADR-209); `auto_approve` and `deny_all`
//! behave as in the source (including the `permission_decision` event every gated
//! call emits). `ask` prompts through the window's `PromptBroker` (ADR-210);
//! a run with no broker fails closed with the source's timeout denial.
//! Ordinary reads inside the workspace are not gated; credential-like paths are.

mod gate;
pub mod background;
pub mod code_interpreter;
pub mod computer_control;
pub mod computer_driver;
pub mod computer_observe;
pub mod computer_state;
pub mod mcp;
pub mod process_group;
pub mod pty;
pub mod delete_file;
pub mod edit_file;
pub mod exec_command;
pub mod file_patch;
pub mod file_support;
pub mod glob;
pub mod grep;
pub mod memory_notes;
pub mod memory_tools;
pub mod read_file;
pub mod skill_create;
pub mod subagent;
pub mod task_board;
pub mod task_tools;
pub mod team_port;
pub mod team_protocol;
pub mod team_send;
pub mod team_shutdown;
pub mod team_spawn;
pub mod team_status;
pub mod todo_write;
pub mod write_file;
pub mod write_stdin;
pub mod process_sessions;
pub mod ask_user_question;
pub mod vault_http;
pub mod web_browser;
pub mod web_fetch;
pub mod web_search;
pub mod workflow;

/// Tools this crate can execute, in the source registry's registration order.
pub const IMPLEMENTED_TOOLS: [&str; 32] = [
    "todo_write",
    "memory_search",
    "memory_save",
    "task_create",
    "task_update",
    "task_list",
    "task_get",
    "task_claim",
    "task_complete",
    "subagent",
    "workflow",
    "team_spawn",
    "team_send",
    "team_status",
    "team_shutdown",
    "code_interpreter",
    "glob",
    "grep",
    "web_search",
    "web_fetch",
    "web_browser",
    "vault_http",
    "read_file",
    "edit_file",
    "write_file",
    "delete_file",
    "exec_command",
    "write_stdin",
    "computer_observe",
    "computer_control",
    "ask_user_question",
    "skill_create",
];

const TOOL_SCHEMAS_JSON: &str = include_str!("../../fixtures/tool_schemas.json");

mod env;
mod registry;

pub use env::{PermissionMode, ReadStamp, ToolEnv, ToolError, ToolOutcome};
pub(crate) use registry::TeamBlueprint;
pub(crate) use registry::reshape_schema;
pub use registry::{ToolExecutor, ToolRegistry, is_implemented, run_implemented, schema_key_for};
