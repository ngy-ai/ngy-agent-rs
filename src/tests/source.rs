//! The window's own source, for the three tests that have to read code instead of
//! calling it.
//!
//! They used to `include_str!("main.rs")`, because every page lived in that one
//! file. Now they read the tree: what they check ("a hue never carries the words",
//! "a click always has a hover state", "every key the shell asks for exists") is a
//! property of every file that draws, not of one. The tests are skipped by file
//! name, so a new page is covered the moment it is added to this list — which is
//! also the one place a new file has to be declared twice.
//!
//! Test files are deliberately absent: they contain the same method names in
//! assertions, and scanning them would find the needle in the haystack that looks
//! for it.

pub(crate) const FILES: [(&str, &str); 107] = [
    ("main.rs", include_str!("../main.rs")),
    ("assets.rs", include_str!("../assets.rs")),
    ("dialogs.rs", include_str!("../dialogs.rs")),
    ("event_window.rs", include_str!("../event_window.rs")),
    ("task_window.rs", include_str!("../task_window.rs")),
    ("result_window.rs", include_str!("../result_window.rs")),
    ("markdown.rs", include_str!("../markdown.rs")),
    ("prelude.rs", include_str!("../prelude.rs")),
    ("types.rs", include_str!("../types.rs")),
    ("prefs.rs", include_str!("../prefs.rs")),
    ("layout.rs", include_str!("../layout.rs")),
    ("i18n.rs", include_str!("../i18n.rs")),
    ("events/mod.rs", include_str!("../events/mod.rs")),
    ("events/describe.rs", include_str!("../events/describe.rs")),
    (
        "events/builders/mod.rs",
        include_str!("../events/builders/mod.rs"),
    ),
    (
        "events/builders/llm.rs",
        include_str!("../events/builders/llm.rs"),
    ),
    ("events/dict.rs", include_str!("../events/dict.rs")),
    ("ui/mod.rs", include_str!("../ui/mod.rs")),
    ("ui/agents.rs", include_str!("../ui/agents.rs")),
    ("ui/cards.rs", include_str!("../ui/cards.rs")),
    ("ui/event_badges.rs", include_str!("../ui/event_badges.rs")),
    ("ui/markdown.rs", include_str!("../ui/markdown.rs")),
    ("ui/tables.rs", include_str!("../ui/tables.rs")),
    ("ui/tools.rs", include_str!("../ui/tools.rs")),
    ("ui/tool_test.rs", include_str!("../ui/tool_test.rs")),
    ("ui/permissions.rs", include_str!("../ui/permissions.rs")),
    ("search/mod.rs", include_str!("../search/mod.rs")),
    ("search/managers.rs", include_str!("../search/managers.rs")),
    (
        "search/permissions.rs",
        include_str!("../search/permissions.rs"),
    ),
    ("forms/mod.rs", include_str!("../forms/mod.rs")),
    ("forms/deny.rs", include_str!("../forms/deny.rs")),
    (
        "forms/permission.rs",
        include_str!("../forms/permission.rs"),
    ),
    ("forms/memory.rs", include_str!("../forms/memory.rs")),
    ("forms/mcp.rs", include_str!("../forms/mcp.rs")),
    ("forms/providers.rs", include_str!("../forms/providers.rs")),
    ("forms/schedule.rs", include_str!("../forms/schedule.rs")),
    (
        "forms/schedule_cron.rs",
        include_str!("../forms/schedule_cron.rs"),
    ),
    ("forms/agent.rs", include_str!("../forms/agent.rs")),
    (
        "forms/agent_items.rs",
        include_str!("../forms/agent_items.rs"),
    ),
    ("pages/mod.rs", include_str!("../pages/mod.rs")),
    ("pages/overview.rs", include_str!("../pages/overview.rs")),
    ("pages/code/mod.rs", include_str!("../pages/code/mod.rs")),
    ("pages/code/page.rs", include_str!("../pages/code/page.rs")),
    (
        "pages/code/modals.rs",
        include_str!("../pages/code/modals.rs"),
    ),
    (
        "pages/code/model.rs",
        include_str!("../pages/code/model.rs"),
    ),
    (
        "pages/code/explorer.rs",
        include_str!("../pages/code/explorer.rs"),
    ),
    (
        "pages/code/explorer_menu.rs",
        include_str!("../pages/code/explorer_menu.rs"),
    ),
    (
        "pages/code/open_with/palette.rs",
        include_str!("../pages/code/open_with/palette.rs"),
    ),
    (
        "pages/code/live_preview.rs",
        include_str!("../pages/code/live_preview.rs"),
    ),
    (
        "pages/code/search.rs",
        include_str!("../pages/code/search.rs"),
    ),
    (
        "pages/code/source.rs",
        include_str!("../pages/code/source.rs"),
    ),
    (
        "pages/code/editor.rs",
        include_str!("../pages/code/editor.rs"),
    ),
    (
        "pages/code/editor_close.rs",
        include_str!("../pages/code/editor_close.rs"),
    ),
    (
        "pages/code/editor_tabs.rs",
        include_str!("../pages/code/editor_tabs.rs"),
    ),
    (
        "pages/code/tab_menu.rs",
        include_str!("../pages/code/tab_menu.rs"),
    ),
    (
        "pages/code/task_diff.rs",
        include_str!("../pages/code/task_diff.rs"),
    ),
    (
        "pages/code/untitled.rs",
        include_str!("../pages/code/untitled.rs"),
    ),
    ("pages/code/web.rs", include_str!("../pages/code/web.rs")),
    (
        "pages/code/terminal.rs",
        include_str!("../pages/code/terminal.rs"),
    ),
    ("pages/tasks/mod.rs", include_str!("../pages/tasks/mod.rs")),
    (
        "pages/tasks/session_search.rs",
        include_str!("../pages/tasks/session_search.rs"),
    ),
    (
        "pages/tasks/changes.rs",
        include_str!("../pages/tasks/changes.rs"),
    ),
    (
        "pages/tasks/session_menu.rs",
        include_str!("../pages/tasks/session_menu.rs"),
    ),
    (
        "pages/tasks/sessions.rs",
        include_str!("../pages/tasks/sessions.rs"),
    ),
    (
        "pages/tasks/task_list.rs",
        include_str!("../pages/tasks/task_list.rs"),
    ),
    (
        "pages/tasks/composer.rs",
        include_str!("../pages/tasks/composer.rs"),
    ),
    (
        "pages/tasks/composer_rich.rs",
        include_str!("../pages/tasks/composer_rich.rs"),
    ),
    (
        "pages/tasks/composer_rich_ui.rs",
        include_str!("../pages/tasks/composer_rich_ui.rs"),
    ),
    (
        "pages/tasks/events.rs",
        include_str!("../pages/tasks/events.rs"),
    ),
    (
        "pages/tasks/event_detail.rs",
        include_str!("../pages/tasks/event_detail.rs"),
    ),
    (
        "pages/tasks/event_detail_render.rs",
        include_str!("../pages/tasks/event_detail_render.rs"),
    ),
    (
        "pages/tasks/detail.rs",
        include_str!("../pages/tasks/detail.rs"),
    ),
    (
        "pages/tasks/panels.rs",
        include_str!("../pages/tasks/panels.rs"),
    ),
    (
        "pages/tasks/result.rs",
        include_str!("../pages/tasks/result.rs"),
    ),
    (
        "pages/tasks/actions.rs",
        include_str!("../pages/tasks/actions.rs"),
    ),
    (
        "pages/tasks/runtime.rs",
        include_str!("../pages/tasks/runtime.rs"),
    ),
    ("pages/tools.rs", include_str!("../pages/tools.rs")),
    (
        "pages/tools_backends.rs",
        include_str!("../pages/tools_backends.rs"),
    ),
    ("pages/tool_test.rs", include_str!("../pages/tool_test.rs")),
    (
        "pages/tool_detail_modal.rs",
        include_str!("../pages/tool_detail_modal.rs"),
    ),
    ("pages/skills.rs", include_str!("../pages/skills.rs")),
    (
        "pages/skills_add.rs",
        include_str!("../pages/skills_add.rs"),
    ),
    (
        "pages/skills_modal.rs",
        include_str!("../pages/skills_modal.rs"),
    ),
    ("pages/policies.rs", include_str!("../pages/policies.rs")),
    (
        "pages/policies_deny.rs",
        include_str!("../pages/policies_deny.rs"),
    ),
    ("pages/config.rs", include_str!("../pages/config.rs")),
    (
        "pages/file_editors.rs",
        include_str!("../pages/file_editors.rs"),
    ),
    ("pages/memories.rs", include_str!("../pages/memories.rs")),
    (
        "pages/memories_modal.rs",
        include_str!("../pages/memories_modal.rs"),
    ),
    ("pages/schedules.rs", include_str!("../pages/schedules.rs")),
    (
        "pages/schedules_modal.rs",
        include_str!("../pages/schedules_modal.rs"),
    ),
    ("pages/agents.rs", include_str!("../pages/agents.rs")),
    (
        "pages/agents_modal.rs",
        include_str!("../pages/agents_modal.rs"),
    ),
    ("pages/providers.rs", include_str!("../pages/providers.rs")),
    (
        "pages/providers_modal.rs",
        include_str!("../pages/providers_modal.rs"),
    ),
    ("pages/models.rs", include_str!("../pages/models.rs")),
    (
        "pages/models_modal.rs",
        include_str!("../pages/models_modal.rs"),
    ),
    ("pages/mcp.rs", include_str!("../pages/mcp.rs")),
    ("pages/mcp_modal.rs", include_str!("../pages/mcp_modal.rs")),
    (
        "pages/mcp_probe_modal.rs",
        include_str!("../pages/mcp_probe_modal.rs"),
    ),
    (
        "pages/mcp_tool_test.rs",
        include_str!("../pages/mcp_tool_test.rs"),
    ),
    ("shell/mod.rs", include_str!("../shell/mod.rs")),
    ("shell/construct.rs", include_str!("../shell/construct.rs")),
    ("shell/render.rs", include_str!("../shell/render.rs")),
    ("shell/chrome.rs", include_str!("../shell/chrome.rs")),
    ("shell/workbench.rs", include_str!("../shell/workbench.rs")),
    ("update.rs", include_str!("../update.rs")),
];
