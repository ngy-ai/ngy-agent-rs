//! 工作台壳层：默认首页、状态栏按钮与右侧面板的纯状态约定。

use crate::*;

#[test]
fn workbench_starts_on_the_task_pane_without_sidebar() {
    let state = WorkbenchState::default();
    assert!(!state.management_view, "默认是任务台工作台而不是管理页");
    assert!(state.session_pane_visible, "默认显示任务台的会话列");
    assert_eq!(state.right_panel, None, "默认不展开右侧面板");
    assert_eq!(state.dock_note, None);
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
fn home_button_returns_to_task_workbench_with_session_pane() {
    let mut state = WorkbenchState {
        management_view: true,
        session_pane_visible: false,
        ..WorkbenchState::default()
    };
    state.enter_task_home();
    assert!(!state.management_view, "主页按钮应从管理页回到任务台工作台");
    assert!(
        state.session_pane_visible,
        "主页按钮打开任务台时应展开左侧会话列"
    );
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
