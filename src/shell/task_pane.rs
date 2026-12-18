//! 任务台合并面板的状态类型（`TaskPaneState`、它用的枚举，以及展开项 / 全屏层）。
//!
//! 从 `shell/mod.rs` 拆出（ADR-112）：状态类型与导航方法各自独占一块，
//! `shell/mod.rs` 回到七百行以内。

/// The session pane's two sort keys, newest first either way (`sessionSort`
/// / `sessionSortCreated` / `sessionSortUpdated`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum SessionSort {
    #[default]
    Updated,
    Created,
}

/// Which of the detail panel's three views is showing. 深度思考 is only
/// offered when the event carries one — opening onto an empty panel is what
/// the source avoids (`buildReasoningView` returning `None` hides the tab).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum EventTab {
    Reasoning,
    #[default]
    Friendly,
    Raw,
}

/// 任务面板的两个页签（展开在任务项下边，ADR-121）：任务详情与任务日志。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum TaskTab {
    #[default]
    Detail,
    Events,
}

/// 结果区的两个视图：渲染后的 Markdown，与它的源文本。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum TaskResultView {
    #[default]
    Rendered,
    Source,
}

/// 任务面板的全部状态（`TaskDetailPage` + `TaskDetail` + `TaskPromptPanel` +
/// `TaskResultPanel` + 计划面板与任务板，加上展开项与全屏层）。
///
/// 与 `events` 同一条边界：选中任务时才读，切换任务或新任务送达时重置；
/// 计划面板的折叠开关是窗口偏好，跨任务保留（源里存在 localStorage）。
pub(crate) struct TaskPaneState {
    pub(crate) tab: TaskTab,
    pub(crate) usage: dao_rs::TaskUsage,
    pub(crate) result: Option<String>,
    pub(crate) todos: Vec<serde_json::Value>,
    pub(crate) board: Vec<dao_rs::BoardTaskView>,
    pub(crate) prompt_open: bool,
    pub(crate) result_open: bool,
    pub(crate) result_view: TaskResultView,
    pub(crate) usage_open: bool,
    pub(crate) result_fullscreen: bool,
    pub(crate) result_copied: bool,
    /// 当前选中任务的变更文件数；`None` 表示检查点不可用 / 尚未读到时不给按钮
    /// 编造数字（ADR-222）。
    pub(crate) changes_count: Option<usize>,
    /// 是否已经为当前任务尝试读过变更数量，避免轮询每秒重跑两次 git。
    pub(crate) changes_checked: bool,
    pub(crate) todo_panel_open: bool,
    /// 合并任务台里当前展开的任务项（任务详情 / 任务日志直接挂在它下边）。只有一个
    /// 槽位，所以展开一项天然会折叠其它所有项（用户要求 2026-12-16）。
    pub(crate) expanded_task: Option<String>,
    /// 任务详情 / 任务日志标题栏上「全屏」按钮打开的窗口根遮罩层。
    pub(crate) panel_fullscreen: bool,
}

impl Default for TaskPaneState {
    fn default() -> Self {
        Self {
            tab: TaskTab::Detail,
            usage: dao_rs::TaskUsage::default(),
            result: None,
            todos: Vec::new(),
            board: Vec::new(),
            prompt_open: true,
            result_open: true,
            result_view: TaskResultView::Rendered,
            usage_open: false,
            result_fullscreen: false,
            result_copied: false,
            changes_count: None,
            changes_checked: false,
            todo_panel_open: true,
            expanded_task: None,
            panel_fullscreen: false,
        }
    }
}

impl TaskPaneState {
    /// `selectTask` in `App.jsx`: another task opens on 任务详情 with both
    /// sections expanded and the result back on its rendered view.
    pub(crate) fn reset_for_task(&mut self) {
        self.tab = TaskTab::Detail;
        self.usage = dao_rs::TaskUsage::default();
        self.result = None;
        self.todos.clear();
        self.board.clear();
        self.prompt_open = true;
        self.result_open = true;
        self.result_view = TaskResultView::Rendered;
        self.usage_open = false;
        self.result_fullscreen = false;
        self.result_copied = false;
        self.changes_count = None;
        self.changes_checked = false;
        self.expanded_task = None;
        self.panel_fullscreen = false;
    }

    pub(crate) fn clear(&mut self) {
        self.reset_for_task();
        self.todos.clear();
        self.board.clear();
    }

    /// 展开某一项任务（其它任务项随单槽位自动折叠）。
    pub(crate) fn expand_task(&mut self, task_id: &str) {
        self.expanded_task = Some(task_id.to_string());
    }

    pub(crate) fn is_task_expanded(&self, task_id: &str) -> bool {
        self.expanded_task.as_deref() == Some(task_id)
    }

    /// 折叠当前展开的任务项；同时收起全屏层，免得留一个没有来源的遮罩。
    pub(crate) fn collapse_detail(&mut self) {
        self.expanded_task = None;
        self.panel_fullscreen = false;
    }
}
