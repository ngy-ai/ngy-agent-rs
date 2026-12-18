//! 工作台壳层：默认首页、状态栏按钮与右侧面板的纯状态约定。

use crate::*;
use crate::pages::tasks::{folded_workspaces_for, kept_workspace_for_restore};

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

/// 拖动分隔线的宽度夹取（ADR-118/140/143/144/147/188）：设计窗下两侧都留得下，最小窗下保
/// 面板下限；任务台 / 文件列 / 停靠面板三个下限都按屏幕物理像素 300 经窗口缩放因子折成
/// 逻辑像素（125% 下 240）。
#[test]
fn dock_width_clamps_between_panel_min_and_left_console_floor() {
    assert_eq!(
        WORKBENCH_CONSOLE_PANE_MIN_WIDTH,
        300.,
        "中间任务台拖动时的最小宽度是用户指定的 300 物理像素（ADR-144）"
    );
    assert_eq!(
        WORKBENCH_DOCK_MIN_WIDTH,
        300.,
        "停靠面板最窄宽度是用户指定的 300 物理像素（ADR-147）"
    );
    assert_eq!(
        WORKBENCH_FILE_MIN_WIDTH,
        300.,
        "文件编辑列最窄宽度是用户指定的 300 物理像素（ADR-147）"
    );
    let hundred = workbench_mins(1.);
    assert_eq!(
        (hundred.console, hundred.dock, hundred.file),
        (300., 300., 300.),
        "100% 缩放下 300 物理像素就是 300 逻辑像素"
    );
    let mins = workbench_mins(1.25);
    assert_eq!(
        (mins.console, mins.dock, mins.file),
        (240., 240., 240.),
        "125% 缩放下 300 物理像素折成 240 逻辑像素"
    );
    assert_eq!(
        clamp_dock_width(
            WORKBENCH_DOCK_WIDTH,
            WINDOW_SIZE.0,
            SESSION_PANE_WIDTH,
            mins,
            0.,
        ),
        WORKBENCH_DOCK_WIDTH,
        "默认 320 左右都放得下，不该被夹"
    );
    assert_eq!(
        clamp_dock_width(100., WINDOW_SIZE.0, SESSION_PANE_WIDTH, mins, 0.),
        mins.dock,
        "125% 下往左拖到头停在停靠面板最窄 240 逻辑像素（300 物理像素）"
    );
    assert_eq!(
        clamp_dock_width(100., WINDOW_SIZE.0, SESSION_PANE_WIDTH, hundred, 0.),
        300.,
        "100% 下往左拖到头停在停靠面板最窄 300 逻辑像素"
    );
    assert_eq!(
        clamp_dock_width(900., WINDOW_SIZE.0, SESSION_PANE_WIDTH, mins, 0.),
        WINDOW_SIZE.0 - workbench_left_reserved(SESSION_PANE_WIDTH, mins.console),
        "往右拖到头给左侧会话列与中间任务台最小宽度留出空间"
    );
    assert_eq!(
        clamp_dock_width(
            900.,
            WINDOW_SIZE.0,
            SESSION_PANE_WIDTH,
            mins,
            WORKBENCH_FILE_WIDTH,
        ),
        WINDOW_SIZE.0
            - workbench_left_reserved(SESSION_PANE_WIDTH, mins.console)
            - WORKBENCH_FILE_WIDTH,
        "文件列打开时停靠上限还要扣掉文件列宽度"
    );
    assert_eq!(
        WINDOW_SIZE.0
            - workbench_left_reserved(SESSION_PANE_WIDTH, mins.console)
            - WORKBENCH_FILE_WIDTH,
        400.,
        "1280 窗带 400 文件列时停靠最多 400，中间任务台仍保住 240 逻辑像素（300 物理像素）"
    );
    assert_eq!(
        workbench_left_reserved(SESSION_PANE_WIDTH, mins.console),
        SESSION_PANE_WIDTH + 240.,
        "左侧下限是会话列 + 240 逻辑下限，不能被改掉一项"
    );
    assert_eq!(
        clamp_dock_width(360., WINDOW_SIZE.0, SESSION_PANE_WIDTH, mins, 0.),
        360.,
        "范围内的宽度原样保留"
    );
    assert_eq!(
        clamp_dock_width(560., NARROW_MIN_WIDTH, SESSION_PANE_WIDTH, mins, 0.),
        NARROW_MIN_WIDTH - workbench_left_reserved(SESSION_PANE_WIDTH, mins.console),
        "最小窗 1009 下上限 529，拖过头时停在 529"
    );
    // 三个面板（智能体 / 文件编辑 / 资源管理）且会话列收起（ADR-188）：左侧下限只剩
    // 智能体栏自己的 240 逻辑像素，不能按收起的会话列 240 再预留一次。
    assert_eq!(
        clamp_dock_width(2000., WINDOW_SIZE.0, 0., mins, 0.),
        WINDOW_SIZE.0 - workbench_left_reserved(0., mins.console),
        "会话列收起时停靠上限只扣智能体栏下限"
    );
    assert_eq!(
        WINDOW_SIZE.0 - workbench_left_reserved(0., mins.console),
        1040.,
        "1280 窗会话列收起时停靠最多 1040，智能体栏正好停在 240 逻辑像素（300 物理像素）"
    );
}

/// 任务行在「智能体」面板变窄时收起元信息组（状态 / 时间 / 模型 / 智能体），
/// 只留标题与「⋯」；点开行首展开箭头后再在标题下一行显示（ADR-151）。
#[test]
fn task_row_hides_meta_only_when_the_console_is_too_narrow() {
    let padding = NARROW_PAGE_PADDING;
    assert_eq!(
        task_column_side_padding(PAGE_PADDING),
        18.,
        "宽窗任务列左右留白 18（原 36 的一半，ADR-190）"
    );
    assert_eq!(
        task_column_side_padding(NARROW_PAGE_PADDING),
        14.,
        "窄窗任务列左右留白 14（原 28 的一半）"
    );
    let chrome = (task_column_side_padding(padding) + 8.) * 2. + 2.;
    // 默认 1280 窗：会话列 240 + 停靠面板 320 后中间任务台 720，标题与元信息同行。
    let console = WINDOW_SIZE.0 - SESSION_PANE_WIDTH - WORKBENCH_DOCK_WIDTH;
    assert!(
        task_row_inline_meta(console, padding),
        "720 宽的任务台要能单行放下标题与整组元信息"
    );
    // 固定 400 文件列打开后只剩 320（ADR-237 默认平分下是 360）：同样放不下，元信息收起。
    let console_with_file = console - WORKBENCH_FILE_WIDTH;
    assert!(
        !task_row_inline_meta(console_with_file, padding),
        "320 宽的任务台必须收起元信息组，不能把标题挤没"
    );
    assert!(
        !task_row_inline_meta(520., padding),
        "接近截图的中等宽度（内容区 446）也要收起"
    );
    // 边界：内容区刚好 500 是内联的最后一档。
    let boundary = TASK_ROW_INLINE_META_MIN_WIDTH + chrome;
    assert_eq!(task_row_content_width(boundary, padding), TASK_ROW_INLINE_META_MIN_WIDTH);
    assert!(task_row_inline_meta(boundary, padding));
    assert!(!task_row_inline_meta(boundary - 1., padding));
    assert_eq!(
        task_row_content_width(20., padding),
        0.,
        "窄到扣完留白是负数时夹到 0"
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
    assert!(workbench_task_heading_visible(
        false,
        Page::Tasks,
        true
    ));
    assert!(!workbench_task_heading_visible(
        false,
        Page::Tasks,
        false
    ));
    assert!(workbench_task_heading_visible(
        true,
        Page::Tasks,
        false
    ));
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
    assert!(workbench_session_column_visible(
        false,
        Page::Tasks,
        true
    ));
    assert!(!workbench_session_column_visible(
        false,
        Page::Tasks,
        false
    ));
    assert!(!workbench_session_column_visible(
        false,
        Page::Workspaces,
        true
    ));
    assert!(!workbench_session_column_visible(
        true,
        Page::Tasks,
        true
    ));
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
        false,
        None,
        None,
        true,
        true,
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
        !workbench_file_column_visible(
            false,
            Some(WorkbenchPanel::Explorer),
            None,
            true,
            false,
        ),
        "状态栏按钮收起文件编辑区后，活动页签仍在也不画文件列"
    );
}

/// 中间两栏（智能体区 / 文件编辑区）默认 1:1；窗口变宽（含右上角最大化）时左右固定
/// 面板宽度不变，剩余空间各占一半；原本已超过新剩余一半的那一栏保持宽度，其余给另一栏
/// （ADR-237）。
#[test]
fn center_panes_default_to_one_to_one_and_rebalance_on_window_grow() {
    let mins = workbench_mins(1.25);

    // 默认 1280 窗：会话列 240 + 资源管理 320 后剩 720，智能体与文件各 360。
    let file = center_file_pane_width(
        None,
        WINDOW_SIZE.0,
        SESSION_PANE_WIDTH,
        WORKBENCH_DOCK_WIDTH,
        mins,
    );
    assert_eq!(file, 360., "默认文件列为剩余空间的一半");
    assert_eq!(
        WINDOW_SIZE.0 - SESSION_PANE_WIDTH - WORKBENCH_DOCK_WIDTH - file,
        360.,
        "默认智能体区也是剩余空间的一半，两栏 1:1"
    );
    assert_eq!(
        center_file_target(None, 720.),
        360.,
        "自动模式直接取可用空间的一半"
    );
    assert_eq!(
        center_file_target(Some(420.), 720.),
        420.,
        "手动宽度不再自动平分"
    );
    // 会话列收起时，两栏平分更宽的剩余空间。
    assert_eq!(
        center_file_pane_width(None, WINDOW_SIZE.0, 0., WORKBENCH_DOCK_WIDTH, mins),
        480.,
        "会话列收起后剩余 960，两栏各 480"
    );

    // 最大化：旧 360 / 360 都不超过新一半（新剩余 1360、一半 680），各拿 680。
    let available = 1920. - SESSION_PANE_WIDTH - WORKBENCH_DOCK_WIDTH;
    assert_eq!(available, 1360.);
    let (console, file) = rebalance_center_panes(360., 360., available, mins);
    assert_eq!(
        (console, file),
        (680., 680.),
        "最大化后两栏各占新剩余的一半"
    );
    assert_eq!(
        file_column_after_center_rebalance(360., 360., available, mins),
        None,
        "均分结果回到自动 1:1，后续窗口变化继续平分"
    );

    // 文件编辑区本来超过新剩余一半（旧 240 / 480，新剩余 840、一半 420）：
    // 保持 480 不变，智能体拿余下 360。
    let (console, file) = rebalance_center_panes(240., 480., 840., mins);
    assert_eq!(
        (console, file),
        (360., 480.),
        "文件编辑区超半时保持宽度不变"
    );
    assert_eq!(
        file_column_after_center_rebalance(240., 480., 840., mins),
        Some(480.),
        "不等分结果保留文件列的具体宽度"
    );

    // 智能体区本来超过新剩余一半（旧 480 / 240，新剩余 840、一半 420）：
    // 智能体保持 480，文件拿余下 360。
    let (console, file) = rebalance_center_panes(480., 240., 840., mins);
    assert_eq!((console, file), (480., 360.), "智能体区超半时保持宽度不变");
    assert_eq!(
        file_column_after_center_rebalance(480., 240., 840., mins),
        Some(360.),
        "文件列记下另一个栏拿到的剩余宽度"
    );

    // 原来略超旧一半、但未超过新剩余一半（旧 320 / 400 -> 新剩 840、一半 420）：
    // 按最大化后的新剩余均分，不把原本的 400 保留成固定值。
    assert_eq!(
        rebalance_center_panes(320., 400., 840., mins),
        (420., 420.),
        "未超过新剩余一半时各占一半"
    );
    assert_eq!(
        file_column_after_center_rebalance(320., 400., 840., mins),
        None
    );
    // 恰好等于一半也算没有超过：均分。
    assert_eq!(rebalance_center_panes(360., 360., 720., mins), (360., 360.));
    assert_eq!(
        file_column_after_center_rebalance(360., 360., 720., mins),
        None
    );
    // 极端窄窗下仍保各自下限。
    assert_eq!(
        rebalance_center_panes(100., 100., 200., mins),
        (mins.console, mins.file)
    );
}

/// 自动 1:1 模式下文件列会随剩余空间一起缩到最窄，会话列 / 停靠面板拖动时只预留
/// 它的最窄宽度；手动固定宽度仍按实际宽度预留（ADR-237 / 146 / 188）。
#[test]
fn auto_file_column_reserves_only_its_minimum_when_dragging_fixed_panels() {
    let mins = workbench_mins(1.25);
    assert_eq!(
        file_column_reserved_for_panels(None, WINDOW_SIZE.0, SESSION_PANE_WIDTH, mins.dock, mins),
        mins.file,
        "自动文件列按最窄 240（300 物理像素）预留"
    );
    assert_eq!(
        file_column_reserved_for_panels(
            Some(WORKBENCH_FILE_WIDTH),
            WINDOW_SIZE.0,
            SESSION_PANE_WIDTH,
            mins.dock,
            mins,
        ),
        WORKBENCH_FILE_WIDTH,
        "手动固定 400 时沿用原来的预留宽度"
    );
    // 默认 1280 窗、自动 1:1：会话列上限 = 1280 - 停靠 320 - 文件最窄 240 - 智能体最窄 240 = 480。
    let right_reserved = WORKBENCH_DOCK_WIDTH + mins.file;
    assert_eq!(
        clamp_session_pane_width(2000., WINDOW_SIZE.0, right_reserved, mins),
        480.,
        "自动 1:1 下会话列最多拉到两栏各自触底的位置"
    );
    // 停靠面板同样可拉到两栏触底：1280 - 会话列 240 - 两栏最窄 240*2 = 560。
    assert_eq!(
        clamp_dock_width(2000., WINDOW_SIZE.0, SESSION_PANE_WIDTH, mins, mins.file),
        560.,
        "自动 1:1 下停靠面板最多拉到两栏各自触底的位置"
    );
}

/// 窗口变宽回调必须接到重分配；变窄仍由渲染夹取（ADR-237）。
#[test]
fn window_grow_rebalances_center_panes_and_shrink_keeps_clamping() {
    let prefs = include_str!("../prefs.rs");
    assert!(
        prefs.contains("if width > last_width"),
        "只有窗口变宽（含最大化）才触发重分配"
    );
    assert!(
        prefs
            .contains("rebalance_workbench_center_panes(last_width, width, window.scale_factor())"),
        "窗口 bounds 回调要调用中间两栏重分配"
    );
    let workbench = include_str!("../shell/workbench.rs");
    assert!(
        workbench.contains("file_column_after_center_rebalance("),
        "重分配结果要写回文件列状态"
    );
}

/// 文件列宽度（ADR-124/140/143/144/147）：默认 400；窗口缩小或停靠面板拉宽时先收窄
/// 文件列，左侧任务台始终保住会话列 + 中间任务台 300 物理像素（125% 下 240 逻辑像素），
/// 文件列最窄 300 物理像素（125% 下 240 逻辑像素）。
#[test]
fn file_column_width_clamps_to_leave_room_for_the_task_pane() {
    let mins = workbench_mins(1.25);
    assert_eq!(
        clamp_file_column_width(
            WORKBENCH_FILE_WIDTH,
            WINDOW_SIZE.0,
            SESSION_PANE_WIDTH,
            WORKBENCH_DOCK_WIDTH,
            mins,
        ),
        WORKBENCH_FILE_WIDTH,
        "1280 默认停靠 320 下文件列默认 400 放得下"
    );
    assert_eq!(
        clamp_file_column_width(
            WORKBENCH_FILE_WIDTH,
            WINDOW_SIZE.0,
            SESSION_PANE_WIDTH,
            448.,
            mins,
        ),
        352.,
        "停靠面板 448 时文件列收到 352 以保住左侧下限"
    );
    assert_eq!(
        clamp_file_column_width(
            WORKBENCH_FILE_WIDTH,
            NARROW_MIN_WIDTH,
            SESSION_PANE_WIDTH,
            mins.dock,
            mins,
        ),
        289.,
        "最小窗 1009 停靠 240 下文件列收到 289"
    );
    assert_eq!(
        clamp_file_column_width(
            WORKBENCH_FILE_WIDTH,
            800.,
            SESSION_PANE_WIDTH,
            mins.dock,
            mins,
        ),
        mins.file,
        "窗口再小也不把文件列压到 240 逻辑像素（300 物理像素）以下"
    );
    assert_eq!(
        clamp_file_column_width(
            100.,
            WINDOW_SIZE.0,
            SESSION_PANE_WIDTH,
            WORKBENCH_DOCK_WIDTH,
            workbench_mins(1.),
        ),
        300.,
        "100% 缩放下文件列最窄 300 逻辑像素"
    );
    // 会话列收起后，文件列可以继续往左拉，智能体栏停在 240 逻辑像素而不是 480。
    assert_eq!(
        clamp_file_column_width(900., WINDOW_SIZE.0, 0., WORKBENCH_DOCK_WIDTH, mins),
        WINDOW_SIZE.0 - workbench_left_reserved(0., mins.console) - WORKBENCH_DOCK_WIDTH,
        "会话列收起时文件列上限只扣智能体栏下限"
    );
    assert_eq!(
        WINDOW_SIZE.0 - workbench_left_reserved(0., mins.console) - WORKBENCH_DOCK_WIDTH,
        720.,
        "1280 窗 + 默认停靠 320 时文件列最多 720，智能体栏停在 240 逻辑像素（300 物理像素）"
    );
    let file = clamp_file_column_width(900., WINDOW_SIZE.0, 0., WORKBENCH_DOCK_WIDTH, mins);
    assert_eq!(
        WINDOW_SIZE.0 - file - WORKBENCH_DOCK_WIDTH,
        mins.console,
        "三个面板、会话列收起时，灰线拖到头后左侧智能体栏正好是 300 物理像素"
    );
    let file = clamp_file_column_width(
        900.,
        WINDOW_SIZE.0,
        0.,
        WORKBENCH_DOCK_WIDTH,
        workbench_mins(1.),
    );
    assert_eq!(
        WINDOW_SIZE.0 - file - WORKBENCH_DOCK_WIDTH,
        300.,
        "100% 缩放下灰线拖到头，智能体栏停在 300 逻辑像素"
    );
}

/// 会话列宽度夹取（ADR-136/140/143/144/147）：设计窗下默认 240 原样保留；往左拖停在 200，
/// 往右拖给中间任务台保住 300 物理像素（125% 下 240 逻辑像素；有停靠面板 / 文件列
/// 时还扣掉它们宽度）；窗口窄到上限不足 200 时保会话列 200。
#[test]
fn session_pane_width_clamps_to_its_min_and_keeps_room_for_the_task_console() {
    let mins = workbench_mins(1.25);
    let right_reserved = clamp_dock_width(WORKBENCH_DOCK_WIDTH, WINDOW_SIZE.0, 0., mins, 0.);
    assert_eq!(right_reserved, 320., "默认停靠面板 320 原样保留");
    assert_eq!(
        clamp_session_pane_width(SESSION_PANE_WIDTH, WINDOW_SIZE.0, right_reserved, mins),
        SESSION_PANE_WIDTH,
        "默认 240 在范围内原样保留"
    );
    assert_eq!(
        clamp_session_pane_width(80., WINDOW_SIZE.0, right_reserved, mins),
        WORKBENCH_SESSION_PANE_MIN_WIDTH,
        "往左拖到头停在会话列最窄 200"
    );
    assert_eq!(
        clamp_session_pane_width(750., WINDOW_SIZE.0, right_reserved, mins),
        WINDOW_SIZE.0 - right_reserved - 240.,
        "往右拖到头给任务台正文留出 300 物理像素（240 逻辑像素）"
    );
    assert_eq!(
        WINDOW_SIZE.0 - right_reserved - 240.,
        720.,
        "1280 窗默认停靠 320 下会话列最多拉到 720"
    );
    assert_eq!(
        clamp_session_pane_width(
            750.,
            WINDOW_SIZE.0,
            right_reserved + WORKBENCH_FILE_WIDTH,
            mins,
        ),
        320.,
        "停靠 320 + 文件列 400 时会话列最多 320"
    );
    assert_eq!(
        clamp_session_pane_width(300., 600., mins.dock, mins),
        WORKBENCH_SESSION_PANE_MIN_WIDTH,
        "窗口窄到上限（600 − 240 − 240 = 120）低于会话列下限时保 200"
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

/// 新建工作区后的滚动定位（ADR-171）：其它组都折起时，每个前序工作区在滚动容器里
/// 只占组头一行；列标题、列头（与可选复制回执）排在组头之前。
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
        workspace_header_child_index(&workspaces, "alpha", false),
        Some(2),
        "第一个工作区的组头紧跟列标题与列头"
    );
    assert_eq!(
        workspace_header_child_index(&workspaces, "gamma", false),
        Some(4),
        "新建的工作区排在最后，前面两个折起的组各占一行"
    );
    assert_eq!(
        workspace_header_child_index(&workspaces, "gamma", true),
        Some(5),
        "复制回执也在列标题与列头之间占一行"
    );
    assert_eq!(workspace_header_child_index(&workspaces, "gone", false), None);
    assert_eq!(workspace_header_child_index(&[], "alpha", false), None);
}
