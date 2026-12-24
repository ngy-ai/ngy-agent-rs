//! 任务日志页的分页、过滤、搜索与展开 / 折叠（ADR-273）：默认折叠规则与
//! 接线扫描。

use dao_rs::EventMeta;

use crate::events::{is_loaded_agents_md_event, loaded_agents_md_root};
use crate::pages::tasks::event_log::default_event_collapsed;
use serde_json::json;

fn event(category: &str, collapsed: bool) -> EventMeta {
    EventMeta {
        event_id: "e1".to_string(),
        task_id: "task".to_string(),
        timestamp: "2026-01-01T00:00:00+00:00".to_string(),
        category: category.to_string(),
        title: "title".to_string(),
        source: "agent".to_string(),
        collapsed,
    }
}

#[test]
fn default_collapse_opens_live_llm_responses_only() {
    // While the task runs, its answers open on arrival.
    assert!(!default_event_collapsed(&event("llm_response", true), true));
    assert!(!default_event_collapsed(&event("LLM_RESPONSE", true), true));
    // Other categories stay folded while running.
    assert!(default_event_collapsed(&event("tool_call", true), true));
    assert!(default_event_collapsed(&event("llm_request", true), true));
    // Once settled, the stored flag decides.
    assert!(default_event_collapsed(&event("llm_response", true), false));
    assert!(!default_event_collapsed(
        &event("llm_response", false),
        false
    ));
    assert!(!default_event_collapsed(&event("tool_call", false), false));
}

#[test]
fn event_log_wiring_keeps_paging_filter_and_bulk_controls() {
    let log = include_str!("../pages/tasks/event_log.rs");
    for needle in [
        "pub(crate) const EVENT_PAGE_SIZE: usize = 30;",
        "list_events_paginated",
        "pub(crate) fn load_more_events",
        "pub(crate) fn append_events_page",
        "pub(crate) fn set_all_events_collapsed",
        "pub(crate) fn toggle_event_category",
        "pub(crate) fn select_all_event_categories",
        "pub(crate) fn clear_event_categories",
        "pub(crate) fn ensure_event_search_index",
        "pub(crate) fn on_event_filter_query_changed",
        "pub(crate) fn apply_event_filter_reset",
    ] {
        assert!(log.contains(needle), "event_log.rs missing {needle}");
    }
    let events = format!(
        "{}{}",
        include_str!("../pages/tasks/events.rs"),
        include_str!("../pages/tasks/event_toolbar.rs")
    );
    for needle in [
        "eventFilterAllCategories",
        "eventFilterSelectAll",
        "eventFilterClear",
        "eventFilterNoMatch",
        "eventsLoadMore",
        "eventsNoMore",
        "eventsCollapseAll",
        "eventsExpandAll",
        "event_filter_menu_open",
        "event_filter_search",
    ] {
        assert!(events.contains(needle), "events.rs missing {needle}");
    }
    let forms = include_str!("../forms/mod.rs");
    assert!(forms.contains("eventFilterSearch"));
    // The live refresh appends only when the event count grew, instead of
    // replacing the loaded page with the full log.
    let runtime = include_str!("../pages/tasks/runtime.rs");
    assert!(runtime.contains("store.event_count(&task_id)"));
    assert!(runtime.contains("self.append_events_page(&task_id)"));
    assert!(!runtime.contains("store.list_events(&task_id)"));
}

#[test]
fn event_text_tools_are_wired_to_the_friendly_view_and_modal() {
    let detail = format!(
        "{}{}",
        include_str!("../pages/tasks/event_detail.rs"),
        include_str!("../pages/tasks/event_detail_render.rs")
    );
    for needle in [
        "EventTextContext",
        "render_friendly_with",
        "event_text_block(",
    ] {
        assert!(detail.contains(needle), "event_detail.rs missing {needle}");
    }
    let text = include_str!("../pages/tasks/event_text.rs");
    for needle in [
        "TEXT_TRANSFORMS",
        "eventTextClean",
        "eventCleanTitle",
        "eventCleanHint",
        "eventCleanReset",
        "eventCleanFields",
        "eventCleanFieldCopy",
        "eventShowMore",
        "eventShowLess",
        "pub(crate) fn event_clean_modal",
        "pub(crate) fn event_text_block",
        "apply_event_text_transform",
        "open_event_clean",
        "pub(crate) fn transform_text",
        "pub(crate) fn is_long_text",
        "pub(crate) fn text_preview",
        "pub(crate) fn open_event_clean",
        "pub(crate) fn event_clean_apply",
        "pub(crate) fn event_clean_copy",
    ] {
        assert!(text.contains(needle), "event_text.rs missing {needle}");
    }
    let render = include_str!("../shell/render.rs");
    assert!(render.contains("self.event_clean_modal(cx)"));
}

#[test]
fn loaded_agents_md_root_only_matches_debug_loaded_agents_event() {
    assert!(is_loaded_agents_md_event("debug", "Loaded AGENTS.md"));
    assert!(is_loaded_agents_md_event("DEBUG", "  loaded agents.md  "));
    assert!(!is_loaded_agents_md_event("debug", "Recalled memories"));
    assert!(!is_loaded_agents_md_event("tool_call", "Loaded AGENTS.md"));

    assert_eq!(
        loaded_agents_md_root(&json!({"root": "AGENTS.md"})).as_deref(),
        Some("AGENTS.md")
    );
    assert_eq!(
        loaded_agents_md_root(&json!({"root": " sub/AGENTS.md "})).as_deref(),
        Some("sub/AGENTS.md")
    );

    let absolute = std::env::current_dir()
        .expect("cwd")
        .join("AGENTS.md")
        .to_string_lossy()
        .to_string();
    for data in [
        json!({"root": ""}),
        json!({"root": "   "}),
        json!({}),
        json!({"root": "../AGENTS.md"}),
        json!({"root": absolute}),
    ] {
        assert_eq!(loaded_agents_md_root(&data), None, "{data}");
    }
}

#[test]
fn loaded_agents_md_root_is_a_text_button_that_opens_the_task_workspace_file() {
    let render = include_str!("../pages/tasks/event_detail_render.rs");
    for needle in [
        "loaded_agents_md_root",
        "render_loaded_agents_md_link",
        "open_event_workspace_file",
        "Button::new",
        ".text()",
    ] {
        assert!(
            render.contains(needle),
            "event_detail_render.rs missing {needle}"
        );
    }
    let detail = include_str!("../pages/tasks/event_detail.rs");
    for needle in [
        "loaded_agents_md_root: loaded_agents_root.as_deref()",
        "pub(crate) fn open_event_workspace_file",
        "ensure_task_editor(&task_id, window, cx)",
        "open_code_file(path, window, cx)",
    ] {
        assert!(detail.contains(needle), "event_detail.rs missing {needle}");
    }
    let text = include_str!("../pages/tasks/event_text.rs");
    assert!(text.contains("pub(crate) loaded_agents_md_root: Option<&'a str>"));
    let diff = include_str!("../pages/code/task_diff.rs");
    assert!(diff.contains("pub(crate) fn ensure_task_editor"));
}
