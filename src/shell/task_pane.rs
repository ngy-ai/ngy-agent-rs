//! 任务台窗口与右侧面板的状态类型（`TaskPaneState` 与它用的四个枚举）。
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EventTab {
    Reasoning,
    Friendly,
    Raw,
}

impl Default for EventTab {
    fn default() -> Self {
        Self::Friendly
    }
}

/// 任务台右侧面板的两个页签（`TaskDetailPage`）：任务详情与任务日志。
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

/// 任务详情页签的全部状态（`TaskDetailPage` + `TaskDetail` +
/// `TaskPromptPanel` + `TaskResultPanel` + 计划面板与任务板）。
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
    pub(crate) todo_panel_open: bool,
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
            todo_panel_open: true,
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
    }

    pub(crate) fn clear(&mut self) {
        self.reset_for_task();
        self.todos.clear();
        self.board.clear();
    }
}
