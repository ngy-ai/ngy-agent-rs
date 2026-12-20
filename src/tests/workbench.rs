//! 工作台壳层：默认首页、状态栏按钮与右侧面板的纯状态约定。

use crate::pages::tasks::{folded_workspaces_for, kept_workspace_for_restore};
use crate::*;

#[test]
fn workbench_starts_on_the_task_pane_without_sidebar() {
    let state = WorkbenchState::default();
    assert!(!state.management_view, "默认是任务台工作台而不是管理页");
    assert!(state.session_pane_visible, "默认显示任务台的会话列");
    assert!(state.console_pane_visible, "默认显示任务台的任务面板");
    assert!(state.file_pane_visible, "默认显示停靠态的文件编辑区");
    assert_eq!(
        state.right_panel,
        Some(WorkbenchPanel::Explorer),
        "默认展开最右侧的资源管理面板"
    );
    assert_eq!(
        state.session_pane_width, SESSION_PANE_WIDTH,
        "会话列默认 240（ADR-136）"
    );
    assert_eq!(state.dock_width, WORKBENCH_DOCK_WIDTH, "停靠面板默认 320");
    assert_eq!(
        state.file_column_width, None,
        "文件列默认自动与智能体区按 1:1 平分剩余空间（ADR-237）"
    );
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

/// 状态栏左侧智能体按钮（ADR-122）：切换任务台的任务面板显隐，切走再回任务台保留状态。
#[test]
fn agents_button_toggles_console_pane_and_keeps_state_across_task_entries() {
    let mut state = WorkbenchState::default();
    state.toggle_console_pane();
    assert!(!state.console_pane_visible, "点一次收起任务面板");
    state.toggle_console_pane();
    assert!(state.console_pane_visible, "再点一次重新打开任务面板");
    state.toggle_console_pane();
    for management in [false, true] {
        let mut state = WorkbenchState {
            management_view: management,
            console_pane_visible: false,
            ..WorkbenchState::default()
        };
        state.enter_task_home();
        assert!(!state.management_view, "回到任务台工作台");
        assert!(
            !state.console_pane_visible,
            "打开任务台页面时保留任务面板的显隐状态"
        );
        assert!(state.session_pane_visible, "任务面板的开关不碰会话列");
    }
}

/// 任务台页头随智能体按钮的面板开关一起显隐（ADR-161）：只在任务台工作台里
/// 跟着收起，管理页与其它页面的页头不受影响。
#[test]
fn task_heading_hides_only_with_the_workbench_console_pane() {
    assert!(workbench_task_heading_visible(false, Page::Tasks, true));
    assert!(!workbench_task_heading_visible(false, Page::Tasks, false));
    assert!(workbench_task_heading_visible(true, Page::Tasks, false));
    assert!(workbench_task_heading_visible(
        false,
        Page::Workspaces,
        false
    ));
}

/// 工作区在页头 / scoped 条里的显示名（ADR-172）：空名字退回 id，非空取名字。
/// 两处共用同一个纯函数，会话列收起后页头仍能报出当前工作区。
#[test]
fn workspace_display_name_falls_back_to_the_id_only_when_empty() {
    let workspace = |name: &str| dao_rs::Workspace {
        workspace_id: "ngy-llm-audit".to_string(),
        name: name.to_string(),
        root_path: String::new(),
        created_at: String::new(),
        updated_at: String::new(),
        session_count: 0,
    };
    assert_eq!(workspace_display_name(&workspace("llm audit")), "llm audit");
    assert_eq!(
        workspace_display_name(&workspace("")),
        "ngy-llm-audit",
        "名字为空时退回 id，不能让页头出现一行空白"
    );
}

/// 点会话选中入口会确保任务面板展开（ADR-162），重复调用保持原样。
#[test]
fn selecting_a_session_reveals_the_console_pane() {
    let mut state = WorkbenchState {
        console_pane_visible: false,
        ..WorkbenchState::default()
    };
    state.show_console_pane();
    assert!(state.console_pane_visible);
    state.show_console_pane();
    assert!(state.console_pane_visible, "已展开时重复调用不应又收起");
}

/// 工作台列（ADR-125）：像右侧终端一样独占窗口一列，只在工作台的任务台页面里
/// 且状态栏左侧工作台按钮未收起时出现；管理页与其他页面不挂这一列。
#[test]
fn session_column_shows_only_as_a_task_page_workbench_dock() {
    assert!(workbench_session_column_visible(false, Page::Tasks, true));
    assert!(!workbench_session_column_visible(false, Page::Tasks, false));
    assert!(!workbench_session_column_visible(
        false,
        Page::Workspaces,
        true
    ));
    assert!(!workbench_session_column_visible(true, Page::Tasks, true));
}

/// 文件列（ADR-124 / ADR-230）：只有在工作台里、停靠面板实际有内容、选中了文件页签，
/// 且状态栏文件编辑区按钮没有把它收起时才出现；管理页 / 空工作区提示 / 没有文件页签
/// 都不画这一列。
#[test]
fn file_column_shows_only_with_a_live_dock_panel_and_an_active_tab() {
    assert!(workbench_file_column_visible(
        false,
        Some(WorkbenchPanel::Explorer),
        None,
        true,
        true,
    ));
    assert!(!workbench_file_column_visible(
        false, None, None, true, true,
    ));
    assert!(!workbench_file_column_visible(
        true,
        Some(WorkbenchPanel::Explorer),
        None,
        true,
        true,
    ));
    assert!(!workbench_file_column_visible(
        false,
        Some(WorkbenchPanel::Explorer),
        Some("工作区不存在"),
        true,
        true,
    ));
    assert!(!workbench_file_column_visible(
        false,
        Some(WorkbenchPanel::Search),
        None,
        false,
        true,
    ));
    assert!(
        !workbench_file_column_visible(false, Some(WorkbenchPanel::Explorer), None, true, false,),
        "状态栏按钮收起文件编辑区后，活动页签仍在也不画文件列"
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
            assert!(
                !label.trim().is_empty(),
                "{:?} 在 {} 缺标签",
                panel,
                lang.code()
            );
        }
    }
}

/// 启动恢复的折叠规则（ADR-170）：会话在工作区里，只留它那一组展开；会话在「任务」组
/// （没有工作区），所有工作区都折起——否则恢复出来的会话会被埋在一堆展开的组里。
#[test]
fn restoring_a_session_folds_every_other_workspace_group() {
    let workspaces = ["alpha", "beta", "gamma"].map(|id| dao_rs::Workspace {
        workspace_id: id.to_string(),
        name: id.to_string(),
        root_path: String::new(),
        created_at: String::new(),
        updated_at: String::new(),
        session_count: 0,
    });
    assert_eq!(
        folded_workspaces_for(&workspaces, Some("beta")),
        vec!["alpha".to_string(), "gamma".to_string()],
        "β 组留着展开，其余工作区折起"
    );
    assert_eq!(
        folded_workspaces_for(&workspaces, None),
        vec!["alpha".to_string(), "beta".to_string(), "gamma".to_string()],
        "「任务」组的会话没有工作区，就折叠所有工作区"
    );
    assert_eq!(
        folded_workspaces_for(&workspaces, Some("deleted")),
        vec!["alpha".to_string(), "beta".to_string(), "gamma".to_string()],
        "记住的工作区已经不在库里时不能意外展开某个组"
    );
    assert!(
        folded_workspaces_for(&[], Some("beta")).is_empty(),
        "库里没有工作区时没有可折的组"
    );
}

/// 「如果是任务，就折叠所有工作区」的两种读法（ADR-170）：会话在「任务」组没有
/// 工作区；关闭时展开着任务详情也一样，不能因为会话有工作区就留一组展开。
#[test]
fn an_open_task_folds_all_workspace_groups() {
    assert_eq!(
        kept_workspace_for_restore(Some("beta"), false),
        Some("beta"),
        "只打开会话时留所属工作区展开"
    );
    assert_eq!(
        kept_workspace_for_restore(Some("beta"), true),
        None,
        "任务详情开着时所有工作区都折起"
    );
    assert_eq!(kept_workspace_for_restore(None, false), None);
    assert_eq!(kept_workspace_for_restore(None, true), None);
}

/// 新建工作区后的滚动定位（ADR-171/248）：其它组都折起时，每个前序工作区在滚动容器里
/// 只占组头一行；列标题、回执、列头与搜索框固定在滚动容器之外。
#[test]
fn new_workspace_header_child_index_counts_folded_groups() {
    use crate::pages::tasks::workspace_header_child_index;

    let workspaces = ["alpha", "beta", "gamma"].map(|id| dao_rs::Workspace {
        workspace_id: id.to_string(),
        name: id.to_string(),
        root_path: String::new(),
        created_at: String::new(),
        updated_at: String::new(),
        session_count: 0,
    });
    assert_eq!(
        workspace_header_child_index(&workspaces, "alpha"),
        Some(0),
        "第一个工作区的组头就是滚动区的第一项"
    );
    assert_eq!(
        workspace_header_child_index(&workspaces, "gamma"),
        Some(2),
        "新建的工作区排在最后，前面两个折起的组各占一行"
    );
    assert_eq!(workspace_header_child_index(&workspaces, "gone"), None);
    assert_eq!(workspace_header_child_index(&[], "alpha"), None);
}
