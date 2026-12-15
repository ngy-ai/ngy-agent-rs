//! The tool catalog, mirroring `agent/tools/catalog.py`.
//!
//! Tools are built in code (`_BUILDERS` in the Python catalog) — there is no
//! table — so a port that wants to show them has to carry a copy. This file is
//! **generated**: `fixtures/dump_tools.py` records what the real registry answers
//! and `fixtures/gen_catalog.py` writes it out. Editing it by hand would only
//! break the test that compares it back to that fixture.
//!
//! It is a directory rather than one file for the reason the size rule gives: 32
//! tools are 1200 lines, and nobody reads a table that long. One file per category,
//! with `TOOLS` in registry order here — the split follows how the page groups them,
//! so a tool moves no further than its own category.
//!
//! ADR-015 said `TOOL_NAMES` would become a real catalog once the tools page
//! arrived. This is that catalog.
//!
//! Both descriptions are carried because the page searches both: `description` is
//! the registry's English text, `description_zh` its translation (ADR-046). The
//! `agent_ids` list is `GET /api/tools`'s own join — ids, not names.
//!
//! Each argument carries its name, type, description, required flag, starting
//! value and allowed values: the detail view uses the first four, while the test
//! form (`initialValues` / `ParameterInput`) uses the last two (ADR-101). The
//! starting value is already the form string `initialValues` produces, not the
//! raw schema value, so the window does not repeat JavaScript's coercion rules.
//!
//! `ToolSpec.permission` is also what the test route keys on: a non-`none` tool
//! is confirmed by the window before its test runs, because a test bypasses the
//! runtime's permission broker.

use crate::Agent;

/// One argument of a tool's schema, as `normalizeParameters` (`AgentDetail.jsx`)
/// normalizes it — the shape the detail view prints and the test form edits.
pub struct ToolParam {
    pub name: &'static str,
    /// The schema's `type`. A list is joined with `" | "`, a missing one is `"any"`:
    /// both fallbacks are `normalizeParameters`' own. Neither occurs in the registry
    /// (all 115 arguments write one type), so they are kept for the rule, not for a
    /// row.
    pub ty: &'static str,
    /// Whether the schema lists this argument under `required`; the detail view
    /// prints a badge for it and `buildArguments` refuses an empty value.
    pub required: bool,
    /// The schema's own text, English. No argument in the registry has a `zh-CN`
    /// translation, so this is the only language there is to show.
    pub description: &'static str,
    /// The schema's `default` as the form string `initialValues` starts from
    /// (`"true"`, `"navigate"`, JSON for an object default), `None` when the schema
    /// has no default or its default is `null`.
    pub default_value: Option<&'static str>,
    /// The schema's `enum` values as strings (`normalizeParameters` maps every
    /// value through `String`); empty when the schema declares no `enum`.
    pub options: &'static [&'static str],
}

/// One tool as the admin page shows it.
pub struct ToolSpec {
    pub name: &'static str,
    /// The registry's own text, English. The page shows it when the language
    /// toggle is on, and always searches it.
    pub description: &'static str,
    /// The `zh-CN` translation, empty when the tool carries none. Shown by default
    /// and searched alongside the English text — both languages, always.
    pub description_zh: &'static str,
    /// `none` / `read` / `write` / `exec` / `computer` / `vault`.
    pub permission: &'static str,
    /// Answers a confirmation dialog may offer; empty when the tool never asks.
    pub scopes: &'static [&'static str],
    /// `file` / `network` / `shell` / `computer` / `compute` / `interaction` /
    /// `task` / `other`. The page groups by this, in this order.
    pub category: &'static str,
    pub has_preview: bool,
    /// Implementing file in the Python tree.
    pub source: &'static str,
    /// `parameters.properties`, in the order the schema declares them. One list for
    /// two readers: the blacklist form's argument picker offers the names
    /// (`Object.keys(...)` in `DenyListManager.jsx`, ADR-047) and the detail view
    /// prints the rest of each argument (ADR-048). Two parallel lists would be one
    /// more place for a name and its type to disagree.
    pub params: &'static [ToolParam],
    /// `parameters` itself, printed when a tool declares a schema but no properties:
    /// `ToolDetailBody` shows the raw JSON in that case. `None` is the other branch —
    /// no schema at all, which the view answers with "该工具没有参数".
    pub empty_schema_json: Option<&'static str>,
    /// Ids of the agents whose configuration enables this tool — the join
    /// `GET /api/tools` performs, with `tool_names == None` meaning all of them.
    pub agent_ids: &'static [&'static str],
}

impl ToolSpec {
    /// The list page's arity column. Derived rather than stored: a count that
    /// travels beside the names can disagree with them, and the names are what the
    /// blacklist form offers.
    pub fn parameter_count(&self) -> usize {
        self.params.len()
    }

    /// `ToolRow`'s rule from `ToolManager.jsx`: the translation replaces the
    /// English description unless the toggle asks for English — never a mix. A
    /// tool without a translation falls back to the English text either way.
    pub fn shown_description(&self, show_english: bool) -> &'static str {
        if show_english || self.description_zh.is_empty() {
            self.description
        } else {
            self.description_zh
        }
    }

    /// `_agent_uses` from `routes/tool_api.py`: `tool_names == None` is every
    /// registered tool; an explicit list is exactly that list, so an empty one
    /// means no tools.
    pub fn enabled_by(&self, agent: &Agent) -> bool {
        match &agent.tool_names {
            None => true,
            Some(names) => names.iter().any(|name| name == self.name),
        }
    }
}

mod compute;
mod computer;
mod file;
mod interaction;
mod network;
mod other;
mod shell;
mod task;

/// Every registered tool, in registry order.
pub static TOOLS: [ToolSpec; 32] = [
    task::TODO_WRITE,
    other::MEMORY_SEARCH,
    other::MEMORY_SAVE,
    task::TASK_CREATE,
    task::TASK_UPDATE,
    task::TASK_LIST,
    task::TASK_GET,
    task::TASK_CLAIM,
    task::TASK_COMPLETE,
    other::SUBAGENT,
    task::WORKFLOW,
    task::TEAM_SPAWN,
    task::TEAM_SEND,
    task::TEAM_STATUS,
    task::TEAM_SHUTDOWN,
    compute::CODE_INTERPRETER,
    file::GLOB,
    file::GREP,
    network::WEB_SEARCH,
    network::WEB_FETCH,
    network::WEB_BROWSER,
    network::VAULT_HTTP,
    file::READ_FILE,
    file::EDIT_FILE,
    file::WRITE_FILE,
    file::DELETE_FILE,
    shell::EXEC_COMMAND,
    shell::WRITE_STDIN,
    computer::COMPUTER_OBSERVE,
    computer::COMPUTER_CONTROL,
    interaction::ASK_USER_QUESTION,
    file::SKILL_CREATE,
];

pub fn tool_count() -> usize {
    TOOLS.len()
}
