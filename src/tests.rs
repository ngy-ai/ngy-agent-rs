//! The window's tests, one file per page or concern.
//!
//! They were inline in `src/main.rs` until it crossed the size rule; the
//! modules themselves are unchanged, and each still starts with
//! `use super::*`, which here reaches this file's `use crate::*`.

mod source;

mod agents_workspaces;
mod check;
mod code_ai_column;
mod code_archive;
mod code_archive_preview;
mod code_binary;
mod code_breadcrumbs;
mod code_chrome;
mod code_drop;
mod code_drop_flow;
mod code_editor_tabs;
mod code_live_preview;
mod code_media;
mod code_model;
mod code_open_with;
mod code_open_with_palette;
mod code_session_picker;
mod code_shortcuts;
mod code_tabs_model;
mod code_untitled;
mod code_web;
mod code_workspace_switch;
mod composer_context;
mod composer_draft;
mod deny_and_paging;
mod env_file;
mod event_badges;
mod event_filter;
mod event_friendly;
mod event_log;
mod event_window;
mod explorer_menu;
mod file_editors;
mod icons;
mod image_view;
mod layout;
mod markdown;
mod material_icons;
mod mcp_tool_test;
mod media_player;
mod package;
mod reasoning_translation;
mod result_window;
mod runtime_services;
mod schedules;
mod search_manager;
mod search_memory;
mod search_skill;
mod session_dates;
mod session_menu;
mod session_search;
mod shell;
mod skills_add;
mod task_changes;
mod task_detail;
mod task_prompt;
mod task_row_menu;
mod tasks_runtime;
mod text_transforms;
mod tool_test;
mod tools;
mod workbench;
mod workbench_layout;
mod workbench_file_pane;
mod workspace_form;
mod workspace_menu;
