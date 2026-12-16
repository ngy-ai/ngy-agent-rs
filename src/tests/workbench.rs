//! 工作台壳层：默认首页、状态栏按钮与右侧面板的纯状态约定。

use crate::*;

#[test]
fn workbench_starts_on_the_task_pane_without_sidebar() {
    let state = WorkbenchState::default();
    assert!(!state.management_view, "默认是任务台工作台而不是管理页");
    assert!(state.session_pane_visible, "默认显示任务台的会话列");
    assert_eq!(state.right_panel, None, "默认不展开右侧面板");
    assert_eq!(state.dock_width, WORKBENCH_DOCK_WIDTH, "停靠面板默认 320");
    assert_eq!(state.dock_note, None);
}

/// 拖动分隔线的宽度夹取（ADR-118）：设计窗下两侧都留得下，最小窗下保面板下限。
#[test]
fn dock_width_clamps_between_panel_min_and_left_console_floor() {
    assert_eq!(
        clamp_dock_width(WORKBENCH_DOCK_WIDTH, WINDOW_SIZE.0),
        WORKBENCH_DOCK_WIDTH,
        "默认 320 左右都放得下，不该被夹"
    );
    assert_eq!(
        clamp_dock_width(100., WINDOW_SIZE.0),
        WORKBENCH_DOCK_MIN_WIDTH,
        "往左拖到头停在面板最窄 240"
    );
    assert_eq!(
        clamp_dock_width(900., WINDOW_SIZE.0),
        WINDOW_SIZE.0 - WORKBENCH_DOCK_LEFT_MIN_WIDTH,
        "往右拖到头给左侧任务台留出两列固定列 + 日志列下限 + 留白"
    );
    assert_eq!(
        WORKBENCH_DOCK_LEFT_MIN_WIDTH,
        SESSION_PANE_WIDTH + TASK_PANE_WIDTH + TASK_LOG_PANE_WIDTH_MIN + NARROW_PAGE_PADDING * 2.,
        "左侧下限的组成部分不能被改掉一项"
    );
    assert_eq!(clamp_dock_width(360., WINDOW_SIZE.0), 360., "范围内的宽度原样保留");
    assert_eq!(
        clamp_dock_width(400., NARROW_MIN_WIDTH),
        WORKBENCH_DOCK_MIN_WIDTH,
        "最小窗 1009 下上限只剩 177，低于面板下限时保面板 240"
    );
}

/// 状态栏配置按钮：工作台里点进管理概览，管理页里再点回任务台工作台。
#[test]
fn config_button_returns_to_workbench_only_when_already_in_management() {
    let mut state = WorkbenchState::default();
    assert!(
        !state.config_click_returns_to_workbench(),
        "工作台里点配置按钮应进管理概览，而不是回到工作台"
    );
    state.management_view = true;
    assert!(
        state.config_click_returns_to_workbench(),
        "管理页里再点配置按钮应回到任务台工作台"
    );
}

#[test]
fn home_button_returns_to_task_workbench_and_keeps_session_pane_state() {
    for visible in [false, true] {
        let mut state = WorkbenchState {
            management_view: true,
            session_pane_visible: visible,
            ..WorkbenchState::default()
        };
        state.enter_task_home();
        assert!(!state.management_view, "主页按钮应从管理页回到任务台工作台");
        assert_eq!(
            state.session_pane_visible, visible,
            "主页按钮打开任务台时应保留工作台区域的显隐状态"
        );
    }
}

#[test]
fn every_dock_panel_has_a_unique_button_and_localized_label() {
    let panels = [
        WorkbenchPanel::Explorer,
        WorkbenchPanel::Search,
        WorkbenchPanel::Source,
        WorkbenchPanel::Terminal,
    ];
    let ids: std::collections::HashSet<&str> = panels.iter().map(|panel| panel.id()).collect();
    assert_eq!(ids.len(), panels.len());
    for panel in panels {
        for lang in i18n::LOCALES {
            let label = panel.label(lang);
            assert!(!label.trim().is_empty(), "{:?} 在 {} 缺标签", panel, lang.code());
        }
    }
}
