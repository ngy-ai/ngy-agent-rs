//! 工作台壳层的视图状态、状态栏入口动作与当前工作区解析。

use super::WorkbenchPanel;
use crate::*;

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
    /// 工作台里停靠态的文件编辑区（文件列）是否显示；状态栏左侧文件编辑区按钮
    /// 切换。默认显示；隐藏时保留页签与未保存内容，打开文件时自动展开。
    pub(crate) file_pane_visible: bool,
    /// 右侧挂载的面板；启动默认展开最右侧的资源管理面板，`None` 即收起。
    pub(crate) right_panel: Option<WorkbenchPanel>,
    /// 左侧会话列的宽度（ADR-136）：拖动它右侧的分隔线改写，夹取见
    /// `clamp_session_pane_width`；不写盘，关掉再开保留本次窗口里的宽度。
    pub(crate) session_pane_width: f32,
    /// 右侧停靠面板的宽度（ADR-118）：拖动它左侧的分隔线改写，夹取见
    /// `clamp_dock_width`；不写盘，关掉再开保留本次窗口里的宽度。
    pub(crate) dock_width: f32,
    /// 停靠面板左侧文件列的宽度（ADR-135 / ADR-237）：`None` 表示默认与智能体区
    /// 按 1:1 平分剩余空间；拖动分隔线或窗口最大化后的非均分结果写入 `Some(width)`。
    /// 隐藏文件列时保留它，再显示时恢复；不写盘，关掉再开保留本次窗口里的宽度。
    pub(crate) file_column_width: Option<f32>,
    /// 打不开面板时的提示（例如没有工作区），显示在右侧面板区域。
    pub(crate) dock_note: Option<String>,
}

impl Default for WorkbenchState {
    fn default() -> Self {
        Self {
            management_view: false,
            session_pane_visible: true,
            console_pane_visible: true,
            file_pane_visible: true,
            right_panel: Some(WorkbenchPanel::Explorer),
            session_pane_width: SESSION_PANE_WIDTH,
            dock_width: WORKBENCH_DOCK_WIDTH,
            file_column_width: None,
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

    /// 状态栏左侧「智能体」按钮：显示或隐藏任务台的任务面板（任务列表与任务窗口）。
    pub(crate) fn toggle_console_pane(&mut self) {
        self.console_pane_visible = !self.console_pane_visible;
    }

    /// 会话行 / 菜单等入口选中会话时确保任务面板展开（ADR-162）：已经展开则不动。
    pub(crate) fn show_console_pane(&mut self) {
        self.console_pane_visible = true;
    }

    /// 打开或切到文件页签时确保文件编辑区展开：已经展开则不动。
    pub(crate) fn show_file_pane(&mut self) {
        self.file_pane_visible = true;
    }

    /// 点「显示文件编辑区」时是否需要顺带展开资源管理面板：文件列住在停靠行里
    /// （ADR-124），右侧面板全收起时没有位置挂文件列，得先把它重新打开。没有
    /// 活动页签时也会开一个未命名空白页签（ADR-232），所以不再以有页签为前提。
    pub(crate) fn needs_dock_for_file_pane(&self) -> bool {
        self.file_pane_visible && self.right_panel.is_none()
    }

    /// 任务台（主页）按钮落点：回到无侧栏的工作台视图，工作台区域的显隐
    /// 保留状态栏左侧工作台按钮当前的状态（隐藏后再次打开任务台不强制展开）。
    pub(crate) fn enter_task_home(&mut self) {
        self.management_view = false;
    }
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

    /// 状态栏左侧配置按钮：未进管理页时切到概览（左侧导航 + 右侧概览），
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

    /// 管理页之间的跳转（概览的统计磁贴与区块按钮）：与侧栏点菜单同一落点——
    /// 进任务台清掉工作区范围并离开管理视图，其它管理页留在管理视图里。
    pub(crate) fn navigate_to(&mut self, page: Page) {
        self.page = page;
        self.task_pane.tab = TaskTab::Detail;
        self.events_scroll = ScrollHandle::default();
        self.sidebar_open = false;
        if page == Page::Tasks {
            self.workspace_scope = None;
            self.workbench.management_view = false;
        } else {
            self.workbench.management_view = true;
        }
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

    /// 状态栏左侧文件编辑区按钮（ADR-230 / ADR-232）：按实际可见性切换；收起时
    /// 保留页签与未保存内容。要显示时先回任务台工作台、必要时重开右侧停靠面板，
    /// 没有当前页签就激活已有页签或开一个未命名空白编辑器——文件编辑区一定要显示。
    pub(crate) fn toggle_workbench_file_pane(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let active_tab = self.active_tab_ref().is_some();
        let show = next_file_pane_visible(
            self.workbench.management_view,
            self.workbench.right_panel,
            self.workbench.dock_note.as_deref(),
            active_tab,
            self.workbench.file_pane_visible,
        );
        if !show {
            self.workbench.file_pane_visible = false;
            cx.notify();
            return;
        }
        if self.workbench.management_view {
            self.enter_task_workbench();
        }
        self.workbench.file_pane_visible = true;
        if self.workbench.needs_dock_for_file_pane() {
            let had_context = self.code.root.is_some();
            self.workbench.right_panel = Some(WorkbenchPanel::Explorer);
            if had_context {
                self.workbench.dock_note = None;
            } else {
                self.open_default_workbench_dock(window, cx);
            }
        }
        if self.workbench.dock_note.is_none() {
            self.ensure_file_editor_tab(window, cx);
        }
        cx.notify();
    }

    /// 打开或切到文件页签时自动展开停靠态文件编辑区；整页编程模式不改工作台状态。
    pub(crate) fn show_workbench_file_pane(&mut self) {
        if !self.code.open {
            self.workbench.show_file_pane();
        }
    }

    /// 当前工作台面板应绑定的工作区：scope → 选中的分组 → 选中的会话 / 任务 → 第一个工作区。
    pub(crate) fn workbench_workspace(&self) -> Option<Workspace> {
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
        }
        cx.notify();
    }
}
