//! The task-detail pane's display helpers and state reset, pinned against
//! `utils/contextUsage.js`, `utils/format.js`, and `selectTask` in `App.jsx`.

use crate::pages::tasks::detail::{detail_duration_ms, format_duration_ms, format_token_total};
use crate::pages::tasks::event_detail::{RawEditorFit, event_tabs, selected_event_tab_index};
use crate::*;

#[test]
fn token_totals_follow_format_token_total() {
    assert_eq!(format_token_total(0), "0");
    assert_eq!(format_token_total(999), "999");
    assert_eq!(format_token_total(1024), "1.0K");
    assert_eq!(format_token_total(1536), "1.5K");
    assert_eq!(format_token_total(1_048_576), "1.0M");
    assert_eq!(format_token_total(1_572_864), "1.5M");
    assert_eq!(format_token_total(-5), "0");
}

#[test]
fn durations_follow_format_duration_including_js_tie_rounding() {
    assert_eq!(format_duration_ms(0), "0.0s");
    assert_eq!(format_duration_ms(1250), "1.3s");
    assert_eq!(format_duration_ms(9999), "10.0s");
    assert_eq!(format_duration_ms(10_000), "10s");
    assert_eq!(format_duration_ms(59_999), "1m 00s");
    assert_eq!(format_duration_ms(60_000), "1m 00s");
    assert_eq!(format_duration_ms(125_000), "2m 05s");
    assert_eq!(format_duration_ms(3_600_000), "1h 00m");
    assert_eq!(format_duration_ms(5_400_000), "1h 30m");
}

#[test]
fn a_finished_turn_reads_the_backend_duration_while_a_running_one_counts_from_creation() {
    let task = Task {
        task_id: "t-1".to_string(),
        query: "q".to_string(),
        name: "q".to_string(),
        status: "success".to_string(),
        provider: "openai".to_string(),
        created_at: "2026-12-14T01:00:00+00:00".to_string(),
        updated_at: "2026-12-14T01:00:01+00:00".to_string(),
        session_id: Some("s-1".to_string()),
        model_id: None,
        agent_id: "build".to_string(),
        model_name: None,
        result: String::new(),
        event_count: 2,
    };
    let usage = dao_rs::TaskUsage {
        input_tokens: 1,
        output_tokens: 2,
        total_tokens: 3,
        duration_ms: 4321,
    };
    assert_eq!(detail_duration_ms(&task, &usage), 4321);
    let running = Task {
        status: "running".to_string(),
        ..task
    };
    // The stored duration is ignored; the missing-created_at case is 0.
    let now = chrono::Utc::now().to_rfc3339();
    let live = Task {
        created_at: now,
        ..running.clone()
    };
    assert!(detail_duration_ms(&live, &usage) < 1000);
    let unknown = Task {
        created_at: String::new(),
        ..running
    };
    assert_eq!(detail_duration_ms(&unknown, &usage), 0);
}

#[test]
fn switching_turns_resets_the_detail_view_but_keeps_the_todo_fold_preference() {
    let mut pane = TaskPaneState {
        tab: TaskTab::Events,
        ..TaskPaneState::default()
    };
    pane.usage.total_tokens = 99;
    pane.result = Some("answer".to_string());
    pane.todos = vec![serde_json::json!({"content": "x", "status": "pending"})];
    pane.board = vec![dao_rs::BoardTaskView {
        board_id: "session:s-1".to_string(),
        task_id: "a".to_string(),
        subject: "a".to_string(),
        description: String::new(),
        status: "pending".to_string(),
        owner: None,
        blocked_by: Vec::new(),
        created_at: String::new(),
        updated_at: String::new(),
        blocked_by_subjects: Vec::new(),
        incomplete_blockers: Vec::new(),
        ready: true,
        owner_name: String::new(),
    }];
    pane.prompt_open = false;
    pane.result_open = false;
    pane.result_view = TaskResultView::Source;
    pane.usage_open = true;
    pane.result_fullscreen = true;
    pane.result_copied = true;
    pane.todo_panel_open = false;
    pane.expand_task("task-a");
    pane.panel_fullscreen = true;

    pane.reset_for_task();
    assert_eq!(pane.tab, TaskTab::Detail);
    assert_eq!(pane.usage.total_tokens, 0);
    assert!(pane.result.is_none());
    assert!(pane.todos.is_empty());
    assert!(pane.board.is_empty());
    assert!(pane.prompt_open);
    assert!(pane.result_open);
    assert_eq!(pane.result_view, TaskResultView::Rendered);
    assert!(!pane.usage_open);
    assert!(!pane.result_fullscreen);
    assert!(!pane.result_copied);
    assert!(!pane.todo_panel_open);
    assert!(pane.expanded_task.is_none());
    assert!(!pane.panel_fullscreen);

    pane.clear();
    assert_eq!(pane.tab, TaskTab::Detail);
    assert!(!pane.todo_panel_open);
}

/// 合并任务台（ADR-121）：展开项是单槽位，展开别的任务就折叠前面的；列表标题的
/// 折叠按钮清空展开项并同时收起全屏层。
#[test]
fn expanding_a_turn_collapses_the_one_open_before() {
    let mut pane = TaskPaneState::default();
    assert!(pane.expanded_task.is_none());
    pane.expand_task("a");
    assert!(pane.is_task_expanded("a"));
    pane.expand_task("b");
    assert_eq!(pane.expanded_task.as_deref(), Some("b"));
    assert!(!pane.is_task_expanded("a"), "展开 b 时 a 必须折叠");

    pane.panel_fullscreen = true;
    pane.collapse_detail();
    assert!(pane.expanded_task.is_none());
    assert!(!pane.panel_fullscreen, "折叠详情时全屏层不能悬空");

    pane.expand_task("c");
    assert!(pane.is_task_expanded("c"));
    pane.collapse_detail();
    assert!(pane.expanded_task.is_none());
}

/// 任务面板标题栏（ADR-207）：两个页签由 gpui-kit 的 TabBar / Tab 提供，
/// 内联与全屏层各自用独立 id，切换时仍清掉详情 / 日志的滚动位置。
#[test]
fn task_panel_header_uses_the_gpui_kit_tabs() {
    let source = include_str!("../pages/tasks/events.rs");
    assert!(source.contains("use gpui_kit::component::tab::{Tab, TabBar};"));
    assert!(source.contains("TabBar::new(if scope == \"fullscreen\" {"));
    assert!(source.contains("\"task-fullscreen-tabs\""));
    assert!(source.contains("\"task-tabs\""));
    assert!(source.contains(".segmented()"));
    assert!(source.contains(".selected_index(selected_index)"));
    assert!(source.contains("tr(lang, \"taskDetailTitle\")"));
    assert!(source.contains("tr(lang, \"taskEventsTitle\")"));
    assert!(source.contains(".children(tabs.iter().map(|(_, label)| Tab::new().label(*label)))"));
    assert!(source.contains("this.events_scroll = ScrollHandle::default();"));
    assert!(source.contains("this.task_panel_scroll = ScrollHandle::default();"));
    assert!(!source.contains("fn console_tab("), "页签不能退回手写 div");
}

/// 任务详情的「提示词 / 结果」面板（ADR-255）：折叠容器交给 gpui-kit 的
/// Collapsible，标题与结果元信息行保持常显，正文走 `content` 槽并在展开时构造。
#[test]
fn task_prompt_and_result_panels_use_the_gpui_kit_collapsible() {
    let detail = include_str!("../pages/tasks/detail.rs");
    assert!(detail.contains("use gpui_kit::component::collapsible::Collapsible;"));
    let prompt = detail
        .split("fn task_prompt_panel(")
        .nth(1)
        .and_then(|tail| tail.split("pub(crate) fn task_agent_name(").next())
        .expect("task_prompt_panel source");
    assert!(prompt.contains("Collapsible::new()"));
    assert!(prompt.contains(".open(open)"));
    assert!(prompt.contains("collapsible_title("));
    assert!(
        prompt.contains("panel = panel.content(code_block(theme, &task.query, false));"),
        "提示词正文必须放进 Collapsible 的 content 槽"
    );
    let prompt_header = prompt.find("collapsible_title(").unwrap();
    let prompt_content = prompt.find("panel.content(").unwrap();
    assert!(
        prompt_header < prompt_content,
        "提示词标题是触发行，必须留在 content 之外"
    );

    let result = include_str!("../pages/tasks/result.rs");
    assert!(result.contains("use gpui_kit::component::collapsible::Collapsible;"));
    let panel = result
        .split("pub(crate) fn task_result_panel(")
        .nth(1)
        .and_then(|tail| tail.split("fn result_usage_chip(").next())
        .expect("task_result_panel source");
    assert!(panel.contains("Collapsible::new()"));
    assert!(panel.contains(".open(open)"));
    assert!(panel.contains(".child(header)"));
    assert!(panel.contains(".child(meta)"));
    assert!(
        panel.contains("panel = panel.content("),
        "结果正文必须放进 Collapsible 的 content 槽"
    );
    let header = panel.find(".child(header)").unwrap();
    let meta = panel.find(".child(meta)").unwrap();
    let content = panel.find("panel = panel.content(").unwrap();
    assert!(
        header < meta && meta < content,
        "标题行与用量 / 耗时元信息必须常显，结果正文才折叠"
    );
    assert!(
        panel.contains(".child(self.task_changes_panel(theme, weak))"),
        "查看变更列表仍独立于结果正文折叠"
    );
}

/// 任务列表 Accordion：红框里的任务项交给 gpui-kit 的 Accordion，单开；
/// 展开 / 折叠由组件 trigger 负责，详情 / 日志放进对应项的面板。
#[test]
fn task_list_uses_the_gpui_kit_accordion_for_turns() {
    let source = include_str!("../pages/tasks/task_list.rs");
    assert!(source.contains("use gpui_kit::component::accordion::Accordion;"));
    assert!(source.contains("Accordion::new(\"console-task-list\")"));
    assert!(source.contains(".multiple(false)"));
    assert!(source.contains(".small()"));
    assert!(source.contains(".h_auto()"));
    assert!(
        source.contains(".flex_none()"),
        "Accordion 不能被滚动列压扁：展开内容被裁掉，外层滚动条也不会出现"
    );
    assert!(source.contains(".on_toggle_click(move |open, window, cx| {"));
    assert!(source.contains("Some(task_id) if !this.task_pane.is_task_expanded(&task_id) => {"));
    assert!(source.contains("this.toggle_task_expanded(task_id, window, cx);"));
    assert!(
        source.contains("Some(_) => {}"),
        "点击展开面板内正文冒泡到 Accordion 根节点时不能折叠当前项"
    );
    assert!(source.contains("None => this.collapse_all_task_details(),"));
    assert!(source.contains("accordion = accordion.item(move |item| {"));
    assert!(source.contains(".title(title)"));
    assert!(source.contains(".open(expanded)"));
    assert!(source.contains("Some(detail) => item.child(detail),"));
    assert!(source.contains(".hover(move |style| style.bg(theme.accent))"));
    assert!(source.contains("style.bg(theme.sidebar_accent)"));
    assert!(
        !source.contains("task-expand-"),
        "任务项展开不能退回手写的展开按钮"
    );
    assert!(
        !source.contains("pub(crate) fn task_row("),
        "任务行应由 Accordion item 组装，而不是继续使用手写卡片"
    );
}

/// 展开在任务项里的详情 / 日志不应该再套一层边框（ADR-252）；长内容交给外层
/// 任务列表滚动，滚动条由任务台的 `Scrollbar::vertical(&self.tasks_scroll)` 画出。
#[test]
fn task_detail_panel_has_no_inner_border() {
    let source = include_str!("../pages/tasks/events.rs");
    let panel = source
        .split("pub(crate) fn task_detail_panel(")
        .nth(1)
        .and_then(|tail| tail.split("/// 面板标题栏").next())
        .expect("task_detail_panel source");
    assert!(
        !panel.contains(".border_1()") && !panel.contains(".border_color("),
        "任务详情 / 日志面板不能有边框"
    );
    assert!(
        panel.contains(".bg(theme.muted.opacity(0.15))"),
        "去边框后仍以浅底色区分展开区"
    );
    let tasks = include_str!("../pages/tasks/mod.rs");
    assert!(tasks.contains("Scrollbar::vertical(&self.tasks_scroll)"));
}

/// 事件明细页签（ADR-246）：深度思考只在事件带推理时出现，选中索引按过滤后的
/// 页签列表计算，避免 `TabBar` 指向不存在的页签。
#[test]
fn event_tabs_omit_reasoning_when_absent_and_map_the_selected_index() {
    let with_trace = event_tabs(true, Lang::ZhCn);
    let labels: Vec<&str> = with_trace.iter().map(|(_, label)| *label).collect();
    assert_eq!(labels, ["深度思考", "友好展示", "原始文本"]);
    assert_eq!(
        selected_event_tab_index(&with_trace, EventTab::Reasoning),
        0
    );
    assert_eq!(selected_event_tab_index(&with_trace, EventTab::Friendly), 1);
    assert_eq!(selected_event_tab_index(&with_trace, EventTab::Raw), 2);

    let without_trace = event_tabs(false, Lang::ZhCn);
    let labels: Vec<&str> = without_trace.iter().map(|(_, label)| *label).collect();
    assert_eq!(labels, ["友好展示", "原始文本"]);
    assert_eq!(
        selected_event_tab_index(&without_trace, EventTab::Friendly),
        0
    );
    assert_eq!(selected_event_tab_index(&without_trace, EventTab::Raw), 1);
    assert_eq!(
        selected_event_tab_index(&without_trace, EventTab::Reasoning),
        0
    );
}

/// 事件明细页签（ADR-246）：深度思考 / 友好展示 / 原始文本由 gpui-kit 的
/// `TabBar` Underline 提供，内联与全屏层各自用独立 id，翻译按钮仍留在行尾。
#[test]
fn event_detail_tabs_use_the_gpui_kit_underline_tabs() {
    let source = include_str!("../pages/tasks/event_detail.rs");
    assert!(source.contains("use gpui_kit::component::tab::{Tab, TabBar};"));
    assert!(
        source.contains("let tab_scope = if fullscreen { \"fullscreen\" } else { \"inline\" };")
    );
    assert!(source.contains("\"event-tabs-{tab_scope}-{}\""));
    assert!(source.contains(".underline()"));
    assert!(source.contains(".small()"));
    assert!(source.contains(".selected_index(selected_index)"));
    assert!(source.contains(".children(tabs.iter().map(|(_, label)| Tab::new().label(*label)))"));
    assert!(source.contains("this.select_event_tab(&event_id, tab, window, cx);"));
    assert!(source.contains("event-translation-toggle-{event_id}"));
    assert!(
        !source.contains("\"event-tab-"),
        "事件页签不能退回手写 Button"
    );
}

#[test]
fn inline_raw_editor_height_fills_red_box_for_long_text_and_wraps_short() {
    let line = 13. * 1.5;
    // 短内容：高度刚好包住显示行，即使日志视口剩余 400 高。
    let short = raw_editor_inline_height(3, 13., 400.);
    assert!((short - (3. * line + 18.)).abs() < 0.01);
    // 长内容：占满红框 400，由编辑器自己滚动。
    assert_eq!(raw_editor_inline_height(100, 13., 400.), 400.);
    // 红框很小时也严格贴合红框，不把编辑器底边撑到输入区后面。
    assert_eq!(raw_editor_inline_height(100, 13., 40.), 40.);
    // 显示行包含软换行与折叠后的行数，公式与独立窗口同口径。
    assert!((raw_editor_height_for_rows(15, 13., 450.) - (15. * line + 18.)).abs() < 0.01);
    assert_eq!(raw_editor_height_for_rows(25, 13., 450.), 450.);
}

#[test]
fn raw_editor_available_height_measures_red_box_between_editor_and_viewport_bottom() {
    let available = raw_editor_available_height(100., 700., 300., EVENT_RAW_BOTTOM_INSET)
        .expect("editor inside viewport");
    assert!((available - 395.).abs() < 0.01);
    // 编辑器滚到视口上方：从视口顶量起，红框就是整个视口减底边。
    let above = raw_editor_available_height(100., 700., 20., EVENT_RAW_BOTTOM_INSET)
        .expect("editor scrolled above viewport");
    assert!((above - 595.).abs() < 0.01);
    // 视口或编辑器还没量到、或编辑器完全在视口下方：返回 None 用兜底高度。
    assert_eq!(
        raw_editor_available_height(0., 0., 300., EVENT_RAW_BOTTOM_INSET),
        None
    );
    assert_eq!(
        raw_editor_available_height(100., 700., 0., EVENT_RAW_BOTTOM_INSET),
        None
    );
    assert_eq!(
        raw_editor_available_height(100., 700., 800., EVENT_RAW_BOTTOM_INSET),
        None
    );
}

#[test]
fn raw_editor_fit_records_measurement_without_redraw_loops() {
    let fit = RawEditorFit::default();
    assert_eq!(fit.available(), None);
    assert_eq!(fit.rows(), None);
    assert!(fit.record(100., 700., 300., 12));
    assert_eq!(fit.available(), Some(395.));
    assert_eq!(fit.rows(), Some(12));
    // 同一测量结果不再请求下一帧，避免 prepaint -> on_next_frame 循环。
    assert!(!fit.record(100., 700., 300., 12));
    // 滚动让编辑器上移，可用高度变大 -> 需要重画。
    assert!(fit.record(100., 700., 280., 12));
    assert_eq!(fit.available(), Some(415.));
    // 亚像素抖动不算变化。
    assert!(!fit.record(100., 700., 280.2, 12));
    // 还没量到行数时保留上一次有效值；视口未量到则清回 None。
    assert!(!fit.record(100., 700., 280., 0));
    assert_eq!(fit.rows(), Some(12));
    assert!(fit.record(0., 0., 280., 0));
    assert_eq!(fit.available(), None);
}

#[test]
fn inline_raw_editor_tracks_the_task_log_viewport() {
    let detail = format!(
        "{}{}",
        include_str!("../pages/tasks/event_detail.rs"),
        include_str!("../pages/tasks/event_detail_render.rs")
    );
    for needle in [
        "RawEditorFit",
        "raw_editor_inline_height",
        "raw_editor_available_height",
        "on_children_prepainted",
        "display_map().display_row_count()",
        "window.on_next_frame",
        "event_raw_fits",
    ] {
        assert!(detail.contains(needle), "raw editor fit missing {needle}");
    }
    let events = include_str!("../pages/tasks/events.rs");
    assert!(events.contains("self.task_console_body(theme, weak, task, &self.tasks_scroll)"));
    assert!(events.contains("&self.task_panel_scroll"));
    assert!(
        events.contains("self.event_detail(weak.clone(), theme, event, false, Some(viewport))")
    );
}

/// 事件卡只有标题行切换展开 / 折叠（ADR-223）：明细在标题行外，点页签、
/// 表格、原始文本编辑器或卡片空白处都不会命中标题行的点击区。
#[test]
fn only_the_event_card_header_toggles_the_detail() {
    let source = include_str!("../pages/tasks/events.rs");
    let card = source
        .split("pub(crate) fn event_card(")
        .nth(1)
        .and_then(|tail| tail.split("fn event_card_buttons").next())
        .expect("event_card source");
    assert!(card.contains("event-header-{event_id}"));
    assert!(card.contains(".w_full()"));
    assert!(
        card.contains("header.click(theme"),
        "标题行必须自己接展开 / 折叠点击"
    );
    assert!(
        !card.contains("card.click(theme"),
        "整张卡片不能挂点击切换，否则正文点击会误收起"
    );
    assert!(
        card.contains("header = header.child(self.event_card_buttons"),
        "展开后的全屏 / 新窗口按钮仍要在标题行内"
    );
    assert!(
        card.contains("card = card.child(self.event_detail"),
        "事件明细必须是卡片的子节点，而不是标题行点击区的一部分"
    );
}
