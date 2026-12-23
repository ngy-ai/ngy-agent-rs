//! 概览页（ADR-341）：会话卡片文案回退与源 `OverviewPage.jsx` 的入口接线。

use crate::*;

fn session(name: &str) -> Session {
    Session {
        session_id: "s-1".to_string(),
        name: name.to_string(),
        workspace_id: None,
        created_at: "2026-12-23T08:00:00+00:00".to_string(),
        updated_at: "2026-12-23T09:00:00+00:00".to_string(),
        task_count: 2,
    }
}

fn previews(query: &str, results: &[&str]) -> Previews {
    Previews {
        queries: if query.is_empty() {
            Vec::new()
        } else {
            vec![query.to_string()]
        },
        results: results.iter().map(|result| result.to_string()).collect(),
    }
}

#[test]
fn session_card_title_falls_back_like_the_source() {
    let preview = previews("整理日志", &[]);
    assert_eq!(
        session_card_title(&session("周报"), Some(&preview), Lang::ZhCn),
        "周报"
    );
    assert_eq!(
        session_card_title(&session(""), Some(&preview), Lang::ZhCn),
        "整理日志"
    );
    assert_eq!(session_card_title(&session(""), None, Lang::ZhCn), "未分组");
    assert_eq!(
        session_card_title(&session(""), Some(&previews("", &["结果"])), Lang::En),
        "Ungrouped"
    );
}

#[test]
fn session_card_preview_falls_back_query_then_result_then_empty_text() {
    assert_eq!(
        session_card_preview(Some(&previews("查日志", &["结果"])), Lang::ZhCn),
        "查日志"
    );
    assert_eq!(
        session_card_preview(Some(&previews("", &["执行结果"])), Lang::ZhCn),
        "执行结果"
    );
    assert_eq!(
        session_card_preview(Some(&previews("", &[])), Lang::ZhCn),
        "暂无任务摘要"
    );
    assert_eq!(session_card_preview(None, Lang::ZhCn), "暂无任务摘要");

    // `shorten` 按字符数截到 90 并补省略号。
    let long = "很长的查询".repeat(40);
    let cut = session_card_preview(Some(&previews(&long, &[])), Lang::ZhCn);
    assert!(cut.chars().count() <= 91, "{}", cut.chars().count());
    assert!(cut.ends_with('…'));
}

#[test]
fn overview_page_is_wired_to_the_source_entries() {
    let overview = include_str!("../pages/overview.rs");
    for needle in [
        "overviewWorkspacesManage",
        "overviewWorkspacesCreate",
        "overviewGlobalTasksViewAll",
        "overviewWorkspacesHint",
        "overviewGlobalTasksHint",
        "overviewWorkspacesEmpty",
        "overviewGlobalTasksEmpty",
        "overviewGlobalTasks",
        "navigate_to(page)",
        "Page::Tasks",
        "Page::Agents",
        "Page::Tools",
        "Page::Models",
        "Page::Providers",
        "Page::Workspaces",
        "open_code_mode",
        "open_global_session",
    ] {
        assert!(overview.contains(needle), "overview.rs 缺 {needle}");
    }

    let cards = include_str!("../ui/overview_cards.rs");
    for needle in [
        "overviewGlobalTasksCount",
        "overviewGlobalTasksOpenSession",
        "overviewGlobalTasksUngrouped",
        "overviewGlobalTasksNoPreview",
        "open_workspace",
        "open_code_mode",
        "stop_propagation",
    ] {
        assert!(cards.contains(needle), "ui/overview_cards.rs 缺 {needle}");
    }
}
