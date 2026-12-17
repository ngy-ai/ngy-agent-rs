//! 工作台壳层（默认首页）：底部状态栏、左下「工作台」开关、右侧停靠面板与配置入口。
//!
//! 默认进入任务台且不显示左侧导航，最右侧默认展开资源管理面板；状态栏左侧的
//! 工作台按钮显示或隐藏任务台的左侧会话列（会话列表），智能体按钮显隐任务面板
//! （任务列表与任务窗口）；状态栏右侧的配置按钮切到管理页（左侧导航 + 概览），
//! 再次点击回到任务台工作台；工具按钮在窗口最右侧挂起对应面板，再次点击隐藏。

use gpui_kit::assets::IconName;
use gpui_kit::component::Sizable as _;
use gpui_kit::Hsla;

use crate::pages::code::CodeView;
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
/// + 中间任务台最小宽度。会话列收起时不能再按默认 240 预留，否则三个面板
/// （智能体 / 文件编辑 / 资源管理）下智能体栏会被抬到 540 才停住，拖不到
/// 用户要求的 300 物理像素下限（ADR-188）。
pub(crate) fn workbench_left_reserved(session_width: f32, console_min: f32) -> f32 {
    session_width + console_min
}
pub(crate) const WORKBENCH_STATUS_BAR_HEIGHT: f32 = 26.;
/// 停靠面板左侧的文件列默认宽度（ADR-124）：打开文件时插在内容区与停靠
/// 面板之间，显示 / 编辑当前文件。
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
    let max = (window_width - right_reserved - mins.console)
        .max(WORKBENCH_SESSION_PANE_MIN_WIDTH);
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
    let max = (window_width
        - workbench_left_reserved(session_width, mins.console)
        - file_reserved)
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
    let max = (window_width
        - dock_width
        - workbench_left_reserved(session_width, mins.console))
        .max(mins.file);
    width.clamp(mins.file, max)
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

/// 停靠面板左侧的文件列是否出现：只在工作台（非管理页）里、停靠面板
/// 实际渲染了内容且当前有选中的文件页签时。
pub(crate) fn workbench_file_column_visible(
    management_view: bool,
    right_panel: Option<WorkbenchPanel>,
    dock_note: Option<&str>,
    active_tab: bool,
) -> bool {
    !management_view && right_panel.is_some() && dock_note.is_none() && active_tab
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

/// 状态栏右侧可打开的四个面板，图标与标题复用编程模式的同一套文案键。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum WorkbenchPanel {
    #[default]
    Explorer,
    Search,
    Source,
    Terminal,
}

impl WorkbenchPanel {
    pub(crate) fn id(self) -> &'static str {
        match self {
            WorkbenchPanel::Explorer => "status-panel-explorer",
            WorkbenchPanel::Search => "status-panel-search",
            WorkbenchPanel::Source => "status-panel-source",
            WorkbenchPanel::Terminal => "status-panel-terminal",
        }
    }

    pub(crate) fn icon(self) -> IconName {
        match self {
            WorkbenchPanel::Explorer => IconName::FolderOpen,
            WorkbenchPanel::Search => IconName::Search,
            WorkbenchPanel::Source => IconName::GitBranch,
            WorkbenchPanel::Terminal => IconName::SquareTerminal,
        }
    }

    pub(crate) fn label(self, lang: Lang) -> &'static str {
        tr(
            lang,
            match self {
                WorkbenchPanel::Explorer => "codeViewExplorer",
                WorkbenchPanel::Search => "codeViewSearch",
                WorkbenchPanel::Source => "codeViewSource",
                WorkbenchPanel::Terminal => "codeViewTerminal",
            },
        )
    }
}

/// 窗口壳层的视图状态：默认是工作台（任务台可见、右侧资源管理面板展开），
/// 配置入口切到管理页（左侧导航 + 当前页），工具入口在右侧挂面板。
pub(crate) struct WorkbenchState {
    /// 是否处于管理页（左侧导航 + 右侧页面）。默认 `false` 为任务台工作台。
    pub(crate) management_view: bool,
    /// 工作台里任务台左侧会话列（工作区 / 会话列表）是否显示；状态栏左侧工作台
    /// 按钮切换。
    pub(crate) session_pane_visible: bool,
    /// 工作台里任务台的任务面板（任务列表 + 任务窗口，合并面板）是否显示；状态栏
    /// 左侧智能体按钮切换。默认显示，打开任务台页面时保留状态。
    pub(crate) console_pane_visible: bool,
    /// 右侧挂载的面板；启动默认展开最右侧的资源管理面板，`None` 即收起。
    pub(crate) right_panel: Option<WorkbenchPanel>,
    /// 左侧会话列的宽度（ADR-136）：拖动它右侧的分隔线改写，夹取见
    /// `clamp_session_pane_width`；不写盘，关掉再开保留本次窗口里的宽度。
    pub(crate) session_pane_width: f32,
    /// 右侧停靠面板的宽度（ADR-118）：拖动它左侧的分隔线改写，夹取见
    /// `clamp_dock_width`；不写盘，关掉再开保留本次窗口里的宽度。
    pub(crate) dock_width: f32,
    /// 停靠面板左侧文件列的宽度（ADR-135）：拖动它左侧的分隔线改写，夹取见
    /// `clamp_file_column_width`；不写盘，关掉再开保留本次窗口里的宽度。
    pub(crate) file_column_width: f32,
    /// 打不开面板时的提示（例如没有工作区），显示在右侧面板区域。
    pub(crate) dock_note: Option<String>,
}

impl Default for WorkbenchState {
    fn default() -> Self {
        Self {
            management_view: false,
            session_pane_visible: true,
            console_pane_visible: true,
            right_panel: Some(WorkbenchPanel::Explorer),
            session_pane_width: SESSION_PANE_WIDTH,
            dock_width: WORKBENCH_DOCK_WIDTH,
            file_column_width: WORKBENCH_FILE_WIDTH,
            dock_note: None,
        }
    }
}

impl WorkbenchState {
    /// 配置按钮再点一次是否回到任务台工作台：只在管理页里成立，
    /// 工作台里点它是进入管理概览。
    pub(crate) fn config_click_returns_to_workbench(&self) -> bool {
        self.management_view
    }

    /// 状态栏右侧「智能体」按钮：显示或隐藏任务台的任务面板（任务列表与任务窗口）。
    pub(crate) fn toggle_console_pane(&mut self) {
        self.console_pane_visible = !self.console_pane_visible;
    }

    /// 会话行 / 菜单等入口选中会话时确保任务面板展开（ADR-162）：已经展开则不动。
    pub(crate) fn show_console_pane(&mut self) {
        self.console_pane_visible = true;
    }

    /// 任务台（主页）按钮落点：回到无侧栏的工作台视图，工作台区域的显隐
    /// 保留状态栏左侧工作台按钮当前的状态（隐藏后再次打开任务台不强制展开）。
    pub(crate) fn enter_task_home(&mut self) {
        self.management_view = false;
    }
}

fn status_bar_button(
    id: &'static str,
    icon: IconName,
    tooltip: &'static str,
    active: bool,
    active_color: Hsla,
    listener: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Button {
    // 26px 高的状态栏按工具栏用 small（24px）图标按钮；默认 medium 是 32px，
    // 会撑出状态栏并被窗口底边裁掉。激活态只换图标颜色，不铺填充块。
    let button = Button::new(id)
        .small()
        .compact()
        .ghost()
        .icon(icon)
        .tooltip(tooltip);
    let button = if active {
        button.text_color(active_color)
    } else {
        button
    };
    button.on_click(listener)
}

/// 工作区的显示名：名字为空时退回 id（会话列的 scoped 条也用同一约定）。页头要
/// 在会话列被收起时仍能说清「现在在哪个工作区」，两处不能各写一套回退规则。
pub(crate) fn workspace_display_name(workspace: &Workspace) -> &str {
    if workspace.name.is_empty() {
        &workspace.workspace_id
    } else {
        &workspace.name
    }
}

impl Shell {
    /// 进入任务台工作台：不显示左侧导航，保留工作台区域的显隐状态。
    pub(crate) fn enter_task_workbench(&mut self) {
        self.page = Page::Tasks;
        self.workbench.enter_task_home();
    }

    /// 状态栏最左侧任务台（主页）按钮：回到任务台首页，清掉工作区范围并
    /// 保留工作台区域显隐状态（与侧栏点「任务台」同一落点）。
    pub(crate) fn open_task_home(&mut self, cx: &mut Context<Self>) {
        self.page = Page::Tasks;
        self.workbench.enter_task_home();
        self.workspace_scope = None;
        self.sidebar_open = false;
        self.task_pane.tab = TaskTab::Detail;
        self.events_scroll = ScrollHandle::default();
        cx.notify();
    }

    /// 收起右侧面板并释放工作区代码上下文（只影响工作台停靠态，不碰整页编程模式）。
    fn suspend_workbench_dock(&mut self) {
        self.workbench.right_panel = None;
        self.workbench.dock_note = None;
        if !self.code.open {
            self.release_code_context();
        }
    }

    /// 状态栏右下角配置按钮：未进管理页时切到概览（左侧导航 + 右侧概览），
    /// 已在管理页时再次点击回到任务台工作台。
    pub(crate) fn toggle_management_overview(&mut self, cx: &mut Context<Self>) {
        if self.workbench.config_click_returns_to_workbench() {
            self.enter_task_workbench();
            cx.notify();
        } else {
            self.show_management_overview(cx);
        }
    }

    /// 切到管理页的概览（左侧导航 + 右侧概览）。
    pub(crate) fn show_management_overview(&mut self, cx: &mut Context<Self>) {
        self.suspend_workbench_dock();
        self.workbench.management_view = true;
        self.page = Page::Overview;
        cx.notify();
    }

    /// 状态栏左侧工作台按钮：显示或隐藏任务台的左侧会话列。
    pub(crate) fn toggle_workbench_session_pane(&mut self, cx: &mut Context<Self>) {
        if self.workbench.management_view {
            self.enter_task_workbench();
        } else {
            self.workbench.session_pane_visible = !self.workbench.session_pane_visible;
        }
        cx.notify();
    }

    /// 状态栏右侧「智能体」按钮：显示或隐藏任务台的任务面板（任务列表与任务窗口）。
    /// 管理页里点击先进回任务台工作台，保留面板当前显隐状态（与左侧工作台按钮同形）。
    pub(crate) fn toggle_workbench_console_pane(&mut self, cx: &mut Context<Self>) {
        if self.workbench.management_view {
            self.enter_task_workbench();
        } else {
            self.workbench.toggle_console_pane();
        }
        cx.notify();
    }

    /// 当前工作台面板应绑定的工作区：scope → 选中的分组 → 选中的会话 / 任务 → 第一个工作区。
    fn workbench_workspace(&self) -> Option<Workspace> {
        let by_id = |id: &str| {
            self.data
                .workspaces
                .iter()
                .find(|workspace| workspace.workspace_id == id)
                .cloned()
        };
        if let Some(id) = self.workspace_scope.as_deref()
            && let Some(workspace) = by_id(id)
        {
            return Some(workspace);
        }
        if let Some(id) = self.session_menu.active_workspace_id.as_deref()
            && let Some(workspace) = by_id(id)
        {
            return Some(workspace);
        }
        if let Some(session_id) = self.selected_session.as_deref()
            && let Some(workspace_id) = self
                .data
                .sessions
                .iter()
                .find(|session| session.session_id == session_id)
                .and_then(|session| session.workspace_id.as_deref())
            && let Some(workspace) = by_id(workspace_id)
        {
            return Some(workspace);
        }
        if let Some(task_id) = self.selected_task.as_deref()
            && let Some(workspace_id) = self
                .data
                .tasks
                .iter()
                .find(|task| task.task_id == task_id)
                .and_then(|task| task.session_id.as_deref())
                .and_then(|session_id| {
                    self.data
                        .sessions
                        .iter()
                        .find(|session| session.session_id == session_id)
                })
                .and_then(|session| session.workspace_id.as_deref())
            && let Some(workspace) = by_id(workspace_id)
        {
            return Some(workspace);
        }
        self.data.workspaces.first().cloned()
    }

    /// 页头用的当前工作区名（ADR-172）：与右侧资源管理面板共用
    /// `workbench_workspace` 的优先级，保证两处说的始终是同一个工作区。
    /// 会话列可能被状态栏按钮收起，那时页头是唯一还能看到工作区的地方。
    pub(crate) fn current_workspace_name(&self) -> Option<String> {
        self.workbench_workspace()
            .map(|workspace| workspace_display_name(&workspace).to_string())
    }

    /// 打开窗口时默认展开的右侧资源管理面板（ADR-128）：按当前任务台选中的工作区
    /// 备好文件树上下文，面板直接显示工作区内容；没有工作区或根路径打不开时把原因
    /// 写进 `dock_note`，由面板占位显示同一句提示。
    pub(crate) fn open_default_workbench_dock(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(workspace) = self.workbench_workspace() else {
            self.release_code_context();
            self.workbench.dock_note = Some(tr(self.lang, "workspaceListEmpty").to_string());
            cx.notify();
            return;
        };
        if let Err(error) =
            self.prepare_code_context(&workspace.workspace_id, false, false, window, cx)
        {
            self.workbench.dock_note = Some(error);
        } else {
            self.workbench.dock_note = None;
            // TEMP-VERIFY: 验收钩子，提交前删除
            if let Ok(path) = std::env::var("NGY_VERIFY_PREVIEW")
                && !path.is_empty()
            {
                self.open_code_file(&path, window, cx);
                self.set_code_doc_preview(&path, true, Some(window), cx);
            }
        }
        cx.notify();
    }

    /// 任务台里切换工作区 / 会话后，把右侧停靠面板的代码上下文跟到当前工作区。
    /// 只有根目录真的换了才换（同工作区切会话不重读），并按当前打开的面板
    /// 补上需要随根目录刷新的东西（版本控制的 git 状态、终端会话）；编辑区
    /// 页签跟着搬过去，不因换工作区关闭（ADR-185）。整页编程模式有自己的
    /// 工作区上下文，不在这里动。
    pub(crate) fn sync_workbench_workspace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.code.open {
            return;
        }
        let Some(panel) = self.workbench.right_panel else {
            return;
        };
        let Some(workspace) = self.workbench_workspace() else {
            return;
        };
        if self.code.root.is_some() && self.code.workspace_id == workspace.workspace_id {
            return;
        }
        match self.retarget_docked_code_workspace(&workspace.workspace_id, window, cx) {
            Ok(()) => {
                self.workbench.dock_note = None;
                match panel {
                    WorkbenchPanel::Source => self.refresh_code_git(cx),
                    WorkbenchPanel::Terminal => {
                        self.code.terminal_open = true;
                        if self.code.terminal.is_none() {
                            self.start_code_terminal(cx);
                        }
                    }
                    WorkbenchPanel::Explorer | WorkbenchPanel::Search => {}
                }
            }
            Err(error) => {
                // 新根打不开时保留旧上下文与编辑区，只把原因写进提示；切回
                // 能打开的工作区仍会正常换根。
                self.workbench.dock_note = Some(error);
            }
        }
        cx.notify();
    }

    /// 状态栏右侧工具按钮：打开对应面板，或再次点击收起。
    pub(crate) fn toggle_workbench_panel(
        &mut self,
        panel: WorkbenchPanel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.workbench.management_view {
            self.enter_task_workbench();
        }
        if self.workbench.right_panel == Some(panel) {
            self.workbench.right_panel = None;
            self.workbench.dock_note = None;
            cx.notify();
            return;
        }
        let Some(workspace) = self.workbench_workspace() else {
            self.release_code_context();
            self.workbench.right_panel = Some(panel);
            self.workbench.dock_note = Some(tr(self.lang, "workspaceListEmpty").to_string());
            cx.notify();
            return;
        };
        let need_prepare = self.code.open
            || self.code.root.is_none()
            || self.code.workspace_id != workspace.workspace_id;
        if need_prepare
            && let Err(error) = self.prepare_code_context(
                &workspace.workspace_id,
                false,
                false,
                window,
                cx,
            )
        {
            self.workbench.right_panel = Some(panel);
            self.workbench.dock_note = Some(error);
            cx.notify();
            return;
        }
        self.workbench.dock_note = None;
        self.workbench.right_panel = Some(panel);
        match panel {
            WorkbenchPanel::Explorer => self.code.view = CodeView::Explorer,
            WorkbenchPanel::Search => self.code.view = CodeView::Search,
            WorkbenchPanel::Source => {
                self.code.view = CodeView::Source;
                self.refresh_code_git(cx);
            }
            WorkbenchPanel::Terminal => {
                self.code.terminal_open = true;
                if self.code.terminal.is_none() {
                    self.start_code_terminal(cx);
                }
                if let Some(focus) = self.code.terminal_focus.clone() {
                    window.focus(&focus, cx);
                }
            }
        }
        cx.notify();
    }

    /// 窗口底部状态栏：左侧工作台开关，右侧工具面板按钮与配置入口。
    pub(crate) fn workbench_status_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let lang = self.lang;
        let management = self.workbench.management_view;
        let session_pane_active = !management && self.workbench.session_pane_visible;

        let home_target = weak.clone();
        let home_active = !management && self.page == Page::Tasks;
        let home_button = status_bar_button(
            "status-home",
            IconName::House,
            tr(lang, "menuTasks"),
            home_active,
            theme.primary,
            move |_, _, cx| {
                let target = home_target.clone();
                let _ = target.update(cx, |this, cx| {
                    this.open_task_home(cx);
                });
            },
        );

        let workbench_target = weak.clone();
        let workbench_button = status_bar_button(
            "status-workbench",
            IconName::LayoutDashboard,
            tr(lang, "navGroupWorkspace"),
            session_pane_active,
            theme.primary,
            move |_, _, cx| {
                let target = workbench_target.clone();
                let _ = target.update(cx, |this, cx| {
                    this.toggle_workbench_session_pane(cx);
                });
            },
        );

        let agents_target = weak.clone();
        let agents_button = status_bar_button(
            "status-agents",
            IconName::Sparkles,
            tr(lang, "menuAgents"),
            !management && self.workbench.console_pane_visible,
            theme.primary,
            move |_, _, cx| {
                let target = agents_target.clone();
                let _ = target.update(cx, |this, cx| {
                    this.toggle_workbench_console_pane(cx);
                });
            },
        );

        let mut right = h_flex().items_center().gap_1();
        for panel in [
            WorkbenchPanel::Explorer,
            WorkbenchPanel::Search,
            WorkbenchPanel::Source,
            WorkbenchPanel::Terminal,
        ] {
            let target = weak.clone();
            let active = !management && self.workbench.right_panel == Some(panel);
            right = right.child(status_bar_button(
                panel.id(),
                panel.icon(),
                panel.label(lang),
                active,
                theme.primary,
                move |_, window, cx| {
                    let target = target.clone();
                    let _ = target.update(cx, |this, cx| {
                        this.toggle_workbench_panel(panel, window, cx);
                    });
                },
            ));
        }
        let config_target = weak.clone();
        right = right.child(status_bar_button(
            "status-config",
            IconName::Settings,
            tr(lang, "menuOverview"),
            management,
            theme.primary,
            move |_, _, cx| {
                let target = config_target.clone();
                let _ = target.update(cx, |this, cx| {
                    this.toggle_management_overview(cx);
                });
            },
        ));

        h_flex()
            .w_full()
            .h(px(WORKBENCH_STATUS_BAR_HEIGHT))
            .flex_shrink_0()
            .items_center()
            .justify_between()
            .gap_2()
            .px_2()
            .border_t_1()
            .border_color(theme.status_bar_border)
            .bg(theme.status_bar)
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(
                h_flex()
                    .items_center()
                    .gap_1()
                    .child(home_button)
                    .child(workbench_button)
                    .child(agents_button),
            )
            .child(right)
            .into_any_element()
    }

    /// 会话列当前实际宽度：按当前窗口与右侧停靠面板 / 文件列夹一次。渲染
    /// 和拖动夹取都用这同一个值；`render` 还要拿它算中间任务台剩下的宽度。
    pub(crate) fn workbench_session_column_width(
        &self,
        viewport_width: f32,
        mins: WorkbenchMins,
    ) -> f32 {
        let right_reserved = self.session_pane_right_budget(viewport_width, mins);
        clamp_session_pane_width(
            self.workbench.session_pane_width,
            viewport_width,
            right_reserved,
            mins,
        )
    }

    /// 会话列右侧已经占用的固定列宽（停靠面板 + 文件列，按当前窗口夹一次）。
    /// 会话列拖动夹取时用它，跟随右侧两列当前的实际宽度（ADR-136）。
    pub(crate) fn session_pane_right_budget(
        &self,
        viewport_width: f32,
        mins: WorkbenchMins,
    ) -> f32 {
        let management_view = self.workbench.management_view;
        // 这里在求会话列自己的上限，会话列不属于「右侧固定列」，夹取时按 0 计：
        // 扣掉它会把上限再缩一圈，拖动会话列时反而先撞到自己的下限（ADR-188）。
        let file_reserved = self.workbench_file_column_reserved(viewport_width, 0., mins);
        let dock_width = if !management_view && self.workbench.right_panel.is_some() {
            clamp_dock_width(
                self.workbench.dock_width,
                viewport_width,
                0.,
                mins,
                file_reserved,
            )
        } else {
            0.
        };
        let file_visible = dock_width > 0.
            && workbench_file_column_visible(
                management_view,
                self.workbench.right_panel,
                self.workbench.dock_note.as_deref(),
                self.active_tab_ref().is_some(),
            );
        if file_visible {
            dock_width
                + clamp_file_column_width(
                    self.workbench.file_column_width,
                    viewport_width,
                    0.,
                    dock_width,
                    mins,
                )
        } else {
            dock_width
        }
    }

    /// 停靠态文件列当前实际占用的宽度（不可见时为 0）。文件列宽度先按停靠面板最窄
    /// 夹一次，剩下的宽度再交给 `clamp_dock_width` 从停靠面板上限里扣掉：文件列打开时
    /// 拖停靠分隔线，中间任务台仍保住 `mins.console`（ADR-146）。
    pub(crate) fn workbench_file_column_reserved(
        &self,
        viewport_width: f32,
        session_width: f32,
        mins: WorkbenchMins,
    ) -> f32 {
        if workbench_file_column_visible(
            self.workbench.management_view,
            self.workbench.right_panel,
            self.workbench.dock_note.as_deref(),
            self.active_tab_ref().is_some(),
        ) {
            clamp_file_column_width(
                self.workbench.file_column_width,
                viewport_width,
                session_width,
                mins.dock,
                mins,
            )
        } else {
            0.
        }
    }

    /// 停靠面板左侧的文件列（ADR-124）：宽度按当前窗口与停靠面板夹取，
    /// 内容复用 `code_editor_pane`（页签、文本编辑器、媒体预览与文件信息卡）；
    /// Ctrl+S / Ctrl+W 在这一列里同样生效，不依赖整页编程模式的 root 监听。
    pub(crate) fn workbench_file_column(
        &self,
        cx: &mut Context<Self>,
        viewport_width: f32,
        session_width: f32,
        dock_width: f32,
        mins: WorkbenchMins,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let width = clamp_file_column_width(
            self.workbench.file_column_width,
            viewport_width,
            session_width,
            dock_width,
            mins,
        );
        let key_target = cx.weak_entity();
        let drag_target: WeakEntity<Self> = cx.weak_entity();
        v_flex()
            .id("workbench-file-column")
            .relative()
            .w(px(width))
            .h_full()
            .min_h(px(0.))
            .min_w(px(0.))
            .flex_shrink_0()
            .bg(theme.background)
            .on_drag_move::<FileColumnDrag>(move |event, window, cx| {
                // 文件列的右边缘与停靠面板的左边缘相邻：容器右边缘减指针就是
                // 文件列的新宽度，左侧任务台由同一行的弹性正文吸收变化（ADR-135）。
                let width = clamp_file_column_width(
                    (event.bounds.right() - event.event.position.x).as_f32(),
                    viewport_width,
                    session_width,
                    dock_width,
                    mins,
                );
                let target = drag_target.clone();
                let _ = target.update(cx, |this, cx| {
                    if this.workbench.file_column_width != width {
                        this.workbench.file_column_width = width;
                        cx.notify();
                    }
                });
                window.refresh();
            })
            .on_key_down(move |event, _, app| {
                let modifiers = event.keystroke.modifiers;
                if !(modifiers.control || modifiers.platform) {
                    return;
                }
                let key = event.keystroke.key.to_ascii_lowercase();
                let target = key_target.clone();
                match key.as_str() {
                    "s" => {
                        let _ = target.update(app, |this, cx| this.save_active_code_tab(cx));
                    }
                    "w" => {
                        let _ = target.update(app, |this, cx| this.close_active_code_tab(cx));
                    }
                    _ => {}
                }
            })
            .child(self.code_editor_pane(cx, &theme))
            // 手柄排在正文之后，和停靠面板同形：分隔线由它画、悬停出可拖指示，
            // 拖动改写 `file_column_width`。
            .child(
                resize_handle::<FileColumnDrag, FileColumnDrag>(
                    "workbench-file-handle",
                    Axis::Horizontal,
                )
                .inside(HandleEdge::Leading)
                .on_drag(FileColumnDrag, |drag, _, _, cx| cx.new(|_| drag.clone())),
            )
            .into_any_element()
    }

    /// 右侧停靠面板：资源管理 / 搜索 / 版本控制 / 终端。
    ///
    /// 宽度来自 `workbench.dock_width`，渲染时再按当前窗口宽夹一次（窗口缩小时
    /// 停靠面板跟着让出空间，不必等下一次拖动）。左边缘挂着 `resize_handle`
    /// （ADR-118）：分隔线由它画，悬停出可拖指示，拖动由 `render.rs` 的
    /// `on_drag_move` 换算成宽度。
    pub(crate) fn workbench_dock(
        &self,
        cx: &mut Context<Self>,
        viewport_width: f32,
        session_width: f32,
        mins: WorkbenchMins,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let Some(panel) = self.workbench.right_panel else {
            return div().into_any_element();
        };
        let body: AnyElement = if let Some(note) = &self.workbench.dock_note {
            v_flex()
                .p_3()
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(note.clone()),
                )
                .into_any_element()
        } else {
            match panel {
                WorkbenchPanel::Explorer => self.code_explorer_panel(cx, &theme),
                WorkbenchPanel::Search => self.code_search_panel(cx, &theme),
                WorkbenchPanel::Source => self.code_source_panel(cx, &theme),
                WorkbenchPanel::Terminal => self.code_terminal_pane(cx, &theme),
            }
        };
        let file_reserved =
            self.workbench_file_column_reserved(viewport_width, session_width, mins);
        let width = clamp_dock_width(
            self.workbench.dock_width,
            viewport_width,
            session_width,
            mins,
            file_reserved,
        );
        v_flex()
            .id("workbench-dock")
            .relative()
            .w(px(width))
            .h_full()
            .min_h(px(0.))
            .flex_shrink_0()
            .bg(theme.background)
            .child(body)
            // 手柄排在正文之后：面板正文自己铺 `bg(theme.background)`，先画的手柄
            // 会被它的底色盖住（实拍里分隔线没出现）；绝对定位只管位置，不管层级。
            .child(
                resize_handle::<DockDrag, DockDrag>("workbench-dock-handle", Axis::Horizontal)
                    .inside(HandleEdge::Leading)
                    .on_drag(DockDrag, |drag, _, _, cx| cx.new(|_| drag.clone())),
            )
            .into_any_element()
    }
}
