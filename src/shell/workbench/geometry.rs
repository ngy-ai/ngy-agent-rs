//! 工作台三列（任务台 / 文件列 / 停靠面板）的宽度常量、夹取规则与可见性纯函数。

use super::WorkbenchPanel;
use crate::*;

pub(crate) const WORKBENCH_DOCK_WIDTH: f32 = 320.;
/// 右侧停靠面板（资源管理 / 搜索 / 版本控制 / 终端）最窄宽度：用户指定 300（屏幕物理
/// 像素，ADR-145/147）。与中间任务台、文件编辑列一样按窗口缩放因子折成逻辑像素后夹取。
pub(crate) const WORKBENCH_DOCK_MIN_WIDTH: f32 = 300.;
/// 拖动分隔线调整宽度时，中间任务台正文（会话列与停靠 / 文件列之间）要保住的最小
/// 宽度（用户指定 300，ADR-140/143/144）：停靠面板、文件列与会话列三处夹取共用。
/// 这是**屏幕物理像素**；gpui 的长度单位是逻辑像素，高 DPI 缩放下会被放大，所以夹取
/// 前要用 `workbench_mins` 按当前窗口缩放因子折回逻辑像素。
pub(crate) const WORKBENCH_CONSOLE_PANE_MIN_WIDTH: f32 = 300.;
/// 把物理像素下限折成 gpui 逻辑像素（ADR-143）；缩放因子非法时退回原值。
pub(crate) fn physical_min_logical(physical: f32, scale_factor: f32) -> f32 {
    if scale_factor > 0. {
        physical / scale_factor
    } else {
        physical
    }
}
/// 工作台三处面板（中间任务台 / 文件编辑列 / 右侧停靠面板）按当前窗口缩放因子折成的
/// 逻辑像素下限（ADR-147）：三者都按用户指定的 300 屏幕物理像素计。
#[derive(Clone, Copy, Debug)]
pub(crate) struct WorkbenchMins {
    pub(crate) console: f32,
    pub(crate) dock: f32,
    pub(crate) file: f32,
}
pub(crate) fn workbench_mins(scale_factor: f32) -> WorkbenchMins {
    WorkbenchMins {
        console: physical_min_logical(WORKBENCH_CONSOLE_PANE_MIN_WIDTH, scale_factor),
        dock: physical_min_logical(WORKBENCH_DOCK_MIN_WIDTH, scale_factor),
        file: physical_min_logical(WORKBENCH_FILE_MIN_WIDTH, scale_factor),
    }
}
/// 拖动停靠 / 文件列分隔线时，左侧已占用的逻辑宽度：会话列当前宽度（收起时为 0）
/// 加上中间任务台最小宽度。会话列收起时不能再按默认 240 预留，否则三个面板
/// （智能体 / 文件编辑 / 资源管理）下智能体栏会被抬到 540 才停住，拖不到
/// 用户要求的 300 物理像素下限（ADR-188）。
pub(crate) fn workbench_left_reserved(session_width: f32, console_min: f32) -> f32 {
    session_width + console_min
}
pub(crate) const WORKBENCH_STATUS_BAR_HEIGHT: f32 = 26.;
/// 文件列的历史默认宽度（ADR-124）：只留给夹取边界测试作固定宽度样本；
/// 正常打开文件列时已改成与智能体区 1:1 平分剩余空间（ADR-237）。
#[cfg(test)]
pub(crate) const WORKBENCH_FILE_WIDTH: f32 = 400.;
/// 文件列最窄宽度：用户指定 300（屏幕物理像素，ADR-147）：编辑器与预览卡片仍能读出
/// 几列字，按窗口缩放因子折成逻辑像素后夹取。
pub(crate) const WORKBENCH_FILE_MIN_WIDTH: f32 = 300.;
/// 左侧会话列最窄宽度（ADR-136）：分组头的折叠箭头、文件夹图标与添加按钮仍
/// 并排，标题 / 日期由省略号收尾。
pub(crate) const WORKBENCH_SESSION_PANE_MIN_WIDTH: f32 = 200.;

/// 把拖动会话列分隔线给出的宽度夹在「会话列最窄」与「右侧任务台保住最小宽度」
/// 之间。`right_reserved` 是右侧已占用的固定列（停靠面板 + 文件列），`mins` 是按窗口
/// 缩放因子折成逻辑像素的中间任务台下限。窗口窄到上限低于会话列最窄时保 200，与停靠
/// 面板「保面板最窄」的处理一致（ADR-118/140）。
pub(crate) fn clamp_session_pane_width(
    width: f32,
    window_width: f32,
    right_reserved: f32,
    mins: WorkbenchMins,
) -> f32 {
    let max = (window_width - right_reserved - mins.console).max(WORKBENCH_SESSION_PANE_MIN_WIDTH);
    width.clamp(WORKBENCH_SESSION_PANE_MIN_WIDTH, max)
}

/// 把拖动分隔线给出的停靠面板宽度夹在「面板最窄」与「左侧任务台保住最小宽度」之间。
/// `session_width` 是当前实际显示的会话列宽度（收起时为 0，ADR-188）；`file_reserved`
/// 是左侧文件列当前占用的宽度（不可见时为 0）：停靠面板与文件列同在一行，不扣掉它，
/// 文件列打开时拖停靠分隔线会把中间任务台压到 0（ADR-146）。窗口窄到上限低于面板最窄
/// 时保面板最窄，由窄窗自己的策略承担左侧压缩。
pub(crate) fn clamp_dock_width(
    width: f32,
    window_width: f32,
    session_width: f32,
    mins: WorkbenchMins,
    file_reserved: f32,
) -> f32 {
    let max = (window_width - workbench_left_reserved(session_width, mins.console) - file_reserved)
        .max(mins.dock);
    width.clamp(mins.dock, max)
}

/// 文件列宽度夹取：默认 400，窗口缩窄或停靠面板拉开时先让文件列收窄，
/// 直到左侧任务台保住「实际会话列宽度（收起时 0）+ 中间任务台最小宽度（300 物理
/// 像素，ADR-140/147/188）」或文件列最窄 300 物理像素（ADR-147）。
pub(crate) fn clamp_file_column_width(
    width: f32,
    window_width: f32,
    session_width: f32,
    dock_width: f32,
    mins: WorkbenchMins,
) -> f32 {
    let max = (window_width - dock_width - workbench_left_reserved(session_width, mins.console))
        .max(mins.file);
    width.clamp(mins.file, max)
}

/// 文件列的目标宽度（ADR-237）：`None` 是默认自动模式，与智能体区按 1:1 平分
/// 窗口扣掉左右固定面板后的剩余空间；`Some(width)` 是拖动或最大化后定下的宽度。
pub(crate) fn center_file_target(saved: Option<f32>, available: f32) -> f32 {
    match saved {
        Some(width) => width,
        None => available.max(0.) / 2.,
    }
}

/// 文件列实际宽度（ADR-237 / 124 / 147）：自动模式取剩余空间的一半，固定宽度沿用
/// 夹取，保证左侧智能体区仍有任务台最小宽度、文件列自身不小于最窄宽度。
pub(crate) fn center_file_pane_width(
    saved: Option<f32>,
    viewport_width: f32,
    session_width: f32,
    dock_width: f32,
    mins: WorkbenchMins,
) -> f32 {
    let available = viewport_width - session_width - dock_width;
    let desired = center_file_target(saved, available);
    clamp_file_column_width(desired, viewport_width, session_width, dock_width, mins)
}

/// 会话列 / 停靠面板拖动时给文件列预留的宽度（ADR-237）：自动 1:1 模式会随剩余
/// 空间缩到最窄，因此预留下限 `mins.file` 即可；固定宽度按停靠面板最窄夹一次后预留。
pub(crate) fn file_column_reserved_for_panels(
    saved: Option<f32>,
    viewport_width: f32,
    session_width: f32,
    dock_min: f32,
    mins: WorkbenchMins,
) -> f32 {
    match saved {
        None => mins.file,
        Some(width) => {
            clamp_file_column_width(width, viewport_width, session_width, dock_min, mins)
        }
    }
}

/// 窗口变宽（含右上角最大化）时重分中间两栏（ADR-237）：返回 `(智能体区, 文件编辑区)`。
/// `console_before` / `file_before` 是变化前的实际宽度，`available` 是新窗口扣掉左右
/// 固定面板后的剩余空间。两栏都不超过新剩余一半时各占一半；若某一栏本来就超过
/// 新剩余的一半，保持它的宽度不变，剩余空间全给另一栏。
pub(crate) fn rebalance_center_panes(
    console_before: f32,
    file_before: f32,
    available: f32,
    mins: WorkbenchMins,
) -> (f32, f32) {
    let available = available.max(0.);
    let half = available / 2.;
    let (console, file) = if console_before > half {
        (console_before, available - console_before)
    } else if file_before > half {
        (available - file_before, file_before)
    } else {
        (half, half)
    };
    // 正常窗口变宽不会触底；极端窄窗下各栏仍守自己的最窄宽度，由既有窄窗策略承担。
    (console.max(mins.console), file.max(mins.file))
}

/// 窗口变宽后要写回的文件列状态（ADR-237）：结果回到 1:1 均分时用 `None`（后续窗口
/// 变化继续自动平分），否则记录保持下来的具体宽度。
pub(crate) fn file_column_after_center_rebalance(
    console_before: f32,
    file_before: f32,
    available: f32,
    mins: WorkbenchMins,
) -> Option<f32> {
    let half = available.max(0.) / 2.;
    let (console, file) = rebalance_center_panes(console_before, file_before, available, mins);
    if (console - half).abs() < 0.5 && (file - half).abs() < 0.5 {
        None
    } else {
        Some(file)
    }
}

/// 任务台的「工作台」列是否出现（ADR-125）：它像右侧停靠面板一样独占窗口一列，
/// 只在工作台的任务台页面里、且状态栏左侧工作台按钮没有把它收起时渲染。
pub(crate) fn workbench_session_column_visible(
    management_view: bool,
    page: Page,
    session_pane_visible: bool,
) -> bool {
    !management_view && page == Page::Tasks && session_pane_visible
}

/// 任务台页头「智能体」是否与任务面板同显隐（ADR-161）：状态栏的智能体按钮
/// 收起合并面板时连页头一起收起，正文是整块空白，不再留一个孤零零的标题。
/// 管理页与其它页面的页头不归这个开关管。
pub(crate) fn workbench_task_heading_visible(
    management_view: bool,
    page: Page,
    console_pane_visible: bool,
) -> bool {
    !(page == Page::Tasks && !management_view && !console_pane_visible)
}

/// 停靠面板左侧的文件列是否出现：只在工作台（非管理页）里、停靠面板实际渲染了
/// 内容、当前有选中的文件页签，且状态栏的文件编辑区按钮没有把它收起时。
pub(crate) fn workbench_file_column_visible(
    management_view: bool,
    right_panel: Option<WorkbenchPanel>,
    dock_note: Option<&str>,
    active_tab: bool,
    file_pane_visible: bool,
) -> bool {
    !management_view
        && right_panel.is_some()
        && dock_note.is_none()
        && active_tab
        && file_pane_visible
}

/// 状态栏左侧文件编辑区按钮的下一次显隐：按实际可见性反相，而不是盲目翻转偏好。
/// 右侧面板全收起时文件列本就不可见，点一次应当是重新展开，不是把偏好改成隐藏。
pub(crate) fn next_file_pane_visible(
    management_view: bool,
    right_panel: Option<WorkbenchPanel>,
    dock_note: Option<&str>,
    active_tab: bool,
    file_pane_visible: bool,
) -> bool {
    !workbench_file_column_visible(
        management_view,
        right_panel,
        dock_note,
        active_tab,
        file_pane_visible,
    )
}

/// 拖动停靠分隔线时的拖拽载荷（`ResizeHandle::on_drag` 要一个 `T: Clone`），
/// 同时也是它生成的拖拽预览实体（`Render` 什么都不画）。
#[derive(Clone)]
pub(crate) struct DockDrag;

impl Render for DockDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// 拖动文件列左侧分隔线时的拖拽载荷（ADR-135）：与 `DockDrag` 分开，
/// 两种拖拽各自由所在的容器接收 `on_drag_move`，互不串台。
#[derive(Clone)]
pub(crate) struct FileColumnDrag;

impl Render for FileColumnDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// 拖动左侧会话列分隔线时的拖拽载荷（ADR-136）：与另外两种拖拽分开，
/// 各自由所在容器接收 `on_drag_move`，互不串台。
#[derive(Clone)]
pub(crate) struct SessionPaneDrag;

impl Render for SessionPaneDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}
