//! One file per page. A page owns its drawing and its handlers; anything two
//! pages share lives in `ui/` or `forms/` instead.
//!
//! Most of these files hold nothing but `impl Shell` blocks, and an impl
//! contributes no name — so they are declared and not re-exported. The two that
//! do own free functions (`load_overview`, `load_skills`) re-export them, which
//! is what puts them in reach of `use crate::*`.

pub(crate) mod agents;
pub(crate) mod agents_modal;
pub(crate) mod appearance;
pub(crate) mod code;
pub(crate) mod config;
pub(crate) mod file_editors;
pub(crate) mod mcp;
pub(crate) mod mcp_modal;
pub(crate) mod mcp_probe_modal;
pub(crate) mod mcp_tool_test;
pub(crate) mod memories;
pub(crate) mod memories_modal;
pub(crate) mod models;
pub(crate) mod models_modal;
pub(crate) mod overview;
pub(crate) mod policies;
pub(crate) mod policies_deny;
pub(crate) mod providers;
pub(crate) mod providers_modal;
pub(crate) mod schedules;
pub(crate) mod schedules_modal;
pub(crate) mod skills;
pub(crate) mod skills_add;
pub(crate) mod skills_modal;
pub(crate) mod tasks;
pub(crate) mod tool_detail_modal;
pub(crate) mod tool_test;
pub(crate) mod tools;
pub(crate) mod tools_backends;
pub(crate) mod workspaces;

pub(crate) use agents::*;
pub(crate) use code::model::{
    CodeMediaKind, CodeOpenWith, CodePreviewKind, CodeTabCloseScope, GitChangeTone, GitTreeRow,
    absolute_code_path, code_ancestor_folders, code_drop_plan, code_editor_profile,
    code_format_bytes, code_git_branch_label, code_git_tree_rows, code_grammar_for_path,
    code_is_archive_path, code_media_kind_for_path, code_mime_for_path, code_preview_kind_for_path,
    code_search_groups, code_tab_close_targets, code_tab_dirty, code_tree_rows, git_change_tone,
    is_external_code_href, resolve_code_preview_path,
};
pub(crate) use code::open_with::{
    CodeOpenFamily, CodeOpenKind, CodeOpenMode, CodeOpenRule, code_default_open_mode_for_family,
    code_default_preview_mode,
};
pub(crate) use code::outside::*;
pub(crate) use code::untitled::*;
pub(crate) use code::web::{
    code_markdown_preview, code_tab_is_web, code_web_tab_title, code_web_url_from_href,
};
pub(crate) use code::{
    CodeMediaInfoTab, CodeMediaPhase, CodeMediaSession, CodeMode, CodePrompt, CodeTab,
    CodeTabContent, CodeTerminalSession, CodeView,
};
pub(crate) use config::*;
pub(crate) use file_editors::FileEditorForm;
pub(crate) use mcp_tool_test::{McpProbeState, McpToolTestState};
pub(crate) use overview::*;
pub(crate) use providers_modal::provider_view_snapshot;
pub(crate) use skills::*;
pub(crate) use skills_modal::skill_view_snapshot;
pub(crate) use tasks::composer_pickers::{ComposerSkillPickerState, composer_skill_picker_state};
pub(crate) use tasks::session_search::SessionSearchState;
pub(crate) use tasks::workspace_menu::{fill_group_menu, workspace_delete_question};
pub(crate) use tasks::{TaskChangesState, TaskRowLayout};
pub(crate) use tool_detail_modal::{tool_param_head, tool_schema_body};
pub(crate) use tools_backends::*;
