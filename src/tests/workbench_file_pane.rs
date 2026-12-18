//! 状态栏左侧文件编辑区按钮与停靠态文件列的显隐约定（ADR-230）。

use crate::*;

/// 状态栏左侧文件编辑区按钮（ADR-230）：默认展开，点一次收起、再点恢复；
/// 打开文件页签时自动展开（与 ADR-162 会话展开同形），开关不碰会话列与智能体面板。
#[test]
fn file_pane_button_toggles_the_file_column_and_open_reveals_it() {
    let mut state = WorkbenchState::default();
    assert!(state.file_pane_visible, "默认显示文件编辑区");
    state.file_pane_visible = next_file_pane_visible(
        false,
        state.right_panel,
        state.dock_note.as_deref(),
        true,
        state.file_pane_visible,
    );
    assert!(!state.file_pane_visible, "点一次收起文件编辑区");
    assert!(
        state.session_pane_visible && state.console_pane_visible,
        "文件编辑区开关不碰会话列与智能体面板"
    );
    assert!(
        !workbench_file_column_visible(
            false,
            Some(WorkbenchPanel::Explorer),
            None,
            true,
            state.file_pane_visible,
        ),
        "收起后即使还有活动页签也不显示文件列"
    );
    state.file_pane_visible = next_file_pane_visible(
        false,
        state.right_panel,
        state.dock_note.as_deref(),
        true,
        state.file_pane_visible,
    );
    assert!(state.file_pane_visible, "再点一次恢复文件编辑区");
    assert!(workbench_file_column_visible(
        false,
        Some(WorkbenchPanel::Explorer),
        None,
        true,
        state.file_pane_visible,
    ));
    state.file_pane_visible = false;
    state.show_file_pane();
    assert!(state.file_pane_visible, "打开文件时自动展开文件编辑区");
    state.show_file_pane();
    assert!(state.file_pane_visible, "已展开时重复调用保持展开");
    assert!(
        next_file_pane_visible(
            false,
            Some(WorkbenchPanel::Explorer),
            None,
            false,
            true
        ),
        "没有活动页签时点按钮应当进入显示（随后打开未命名页签），不能把偏好翻成隐藏"
    );
    let mut dock_closed = WorkbenchState {
        right_panel: None,
        ..WorkbenchState::default()
    };
    let next = next_file_pane_visible(
        false,
        dock_closed.right_panel,
        dock_closed.dock_note.as_deref(),
        true,
        dock_closed.file_pane_visible,
    );
    assert!(
        next,
        "右侧面板全收起时，点文件编辑区按钮应当重新展开而不是把偏好翻成隐藏"
    );
    dock_closed.file_pane_visible = next;
    assert!(
        dock_closed.needs_dock_for_file_pane(),
        "重新展开文件编辑区时应顺带重开资源管理面板"
    );
}

/// 文件列住在停靠行里（ADR-124）：右侧面板全收起时点显示文件编辑区，要顺带把
/// 资源管理面板重新打开，否则没有位置挂文件列。
#[test]
fn showing_file_pane_reopens_the_dock_only_when_needed() {
    let mut state = WorkbenchState {
        right_panel: None,
        ..WorkbenchState::default()
    };
    assert!(
        state.needs_dock_for_file_pane(),
        "没有右侧面板时，点击显示文件编辑区要重开停靠面板来挂文件列"
    );
    state.right_panel = Some(WorkbenchPanel::Explorer);
    assert!(
        !state.needs_dock_for_file_pane(),
        "右侧面板已经开着时保持原面板"
    );
    state.right_panel = None;
    state.file_pane_visible = false;
    assert!(
        !state.needs_dock_for_file_pane(),
        "文件编辑区被收起时不需要停靠面板"
    );
}

/// 状态栏左侧顺序（ADR-203 / ADR-230）：文件编辑区按钮在智能体与配置之间，
/// 图标与六语 tooltip 齐全。
#[test]
fn file_pane_button_sits_between_agents_and_config_with_a_localized_tooltip() {
    let source = include_str!("../shell/workbench.rs");
    let agents = source.find("\"status-agents\"").expect("智能体按钮");
    let file = source.find("\"status-file-pane\"").expect("文件编辑区按钮");
    let config = source.find("\"status-config\"").expect("配置按钮");
    assert!(
        agents < file && file < config,
        "状态栏左侧顺序必须是 智能体 → 文件编辑区 → 配置"
    );
    let bar = source
        .find("pub(crate) fn workbench_status_bar")
        .expect("状态栏方法");
    let bar = &source[bar..];
    let agents_child = bar.find(".child(agents_button)").expect("智能体按钮入列");
    let file_child = bar.find(".child(file_button)").expect("文件编辑区按钮入列");
    let config_child = bar.find(".child(config_button)").expect("配置按钮入列");
    assert!(
        agents_child < file_child && file_child < config_child,
        "左侧容器必须按 智能体 → 文件编辑区 → 配置 渲染"
    );
    assert!(
        source.contains("IconName::FileText"),
        "文件编辑区按钮使用文件图标"
    );
    for lang in i18n::LOCALES {
        let label = tr(lang, "guiFileEditorPane");
        assert!(
            !label.trim().is_empty() && label != "guiFileEditorPane",
            "{} 缺文件编辑区 tooltip",
            lang.code()
        );
    }
}

/// 打开文件（编辑器 / 归档 / 任务变更）必须自动展开文件编辑区，HTML 预览的可见性
/// 也要跟随开关，否则收起文件列后原生 WebView2 会留在屏幕上。
#[test]
fn opening_files_reveals_the_file_pane_and_hiding_it_hides_html_preview() {
    for (file, source) in [
        (
            "pages/code/editor.rs",
            include_str!("../pages/code/editor.rs"),
        ),
        (
            "pages/code/archive.rs",
            include_str!("../pages/code/archive.rs"),
        ),
        (
            "pages/code/task_diff.rs",
            include_str!("../pages/code/task_diff.rs"),
        ),
    ] {
        assert!(
            source.contains("show_workbench_file_pane()"),
            "{file} 打开文件页签时必须自动展开停靠文件列"
        );
    }
    let preview = include_str!("../pages/code/doc_preview.rs");
    assert!(
        preview.contains("self.workbench.file_pane_visible"),
        "HTML 预览的可见性要跟随文件编辑区开关，收起时藏起 WebView2"
    );
}
