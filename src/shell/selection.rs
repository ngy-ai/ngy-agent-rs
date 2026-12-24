//! 任务、事件、定时任务与工作区的选中动作：切换 `Shell` 的选中态，并读对应的
//! 事件日志或运行记录。

use crate::pages::tasks::composer_draft::ComposerDraft;
use crate::*;

impl Shell {
    pub(crate) fn session_tasks(&self) -> Vec<&Task> {
        let Some(session_id) = self.selected_session.as_deref() else {
            return Vec::new();
        };
        self.data
            .tasks
            .iter()
            .filter(|task| task.session_id.as_deref() == Some(session_id))
            .collect()
    }

    /// Select a task and read its log. A failed read is reported, not swallowed:
    /// an empty transcript and a broken one look the same otherwise.
    pub(crate) fn select_task(&mut self, task_id: String) {
        self.task_pane.reset_for_task();
        self.task_changes = None;
        self.reset_event_log_state();
        self.load_events_first_page(&task_id);
        self.selected_task = Some(task_id.clone());
        self.reasoning_translation.show_translation = true;
        self.load_reasoning_translations();
        // 选中即展开：任务详情 / 任务日志挂在任务项下边，切换到别的任务时同一时间只留
        // 这一步展开（单槽位）。
        self.task_pane.expand_task(&task_id);
        self.events_scroll = ScrollHandle::default();
        self.task_panel_scroll = ScrollHandle::default();
        self.refresh_task_detail();
        self.follow_selected_task_page();
        // 任务详情展开着这件事也要记住：下次启动时「如果是任务，就折叠所有工作区」。
        self.remember_open_session();
    }

    /// Does this event carry a reasoning trace? The tab is only offered when it
    /// does — the source hides it rather than opening onto an empty panel.
    pub(crate) fn has_reasoning(&self, event_id: &str) -> bool {
        let Some(data) = self.event_json.get(event_id) else {
            return false;
        };
        let Some(event) = self.events.iter().find(|event| event.event_id == event_id) else {
            return false;
        };
        crate::events::build_reasoning_view(&event.category, &event.title, data, self.lang)
            .is_some()
    }

    /// Fill the composer from a task row (`buildTaskEditDraft` in `taskEditFlow.js`):
    /// the prompt comes back, and so do the agent and model, but only when they still
    /// exist — a removed one is left empty so the picker keeps its own default.
    pub(crate) fn edit_composer_task(
        &mut self,
        task_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let task = self
            .data
            .tasks
            .iter()
            .find(|task| task.task_id == task_id)
            .cloned();
        let Some(task) = task else {
            self.composer_error = Some("Task not found.".to_string());
            return;
        };
        let agent_known = self
            .data
            .agents
            .iter()
            .any(|agent| agent.agent_id == task.agent_id);
        let task_model = task.model_id.clone();
        let model_known = task_model
            .as_deref()
            .is_some_and(|id| self.data.models.iter().any(|model| model.model_id == id));
        // 编辑前的草稿先收起来（源 `preEditDraftRef`），取消编辑时放回输入框。
        self.composer_pre_edit_draft = Some(self.composer_draft(cx));
        let edit_draft = ComposerDraft {
            text: task.query,
            tokens: Vec::new(),
        };
        self.apply_composer_draft(&edit_draft, window, cx);
        self.save_composer_draft(cx);
        self.composer_agent = if agent_known {
            Some(task.agent_id)
        } else {
            None
        };
        // 源只在任务模型仍存在时调用 `selectModel`：模型已被删掉就保留当前
        // 选择，而不是把记忆清空。
        if model_known && let Some(model_id) = task_model.as_deref() {
            self.remember_composer_model(model_id);
        }
        self.composer_permission = None;
        self.composer_editing = Some(task_id);
        self.composer_error = None;
        self.refresh_context_usage();
    }

    /// Leave edit mode and put the pre-edit draft back (source `cancelEdit`):
    /// the draft that was in the box before the edit replaces the edit query.
    pub(crate) fn cancel_composer_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let restore = self.composer_pre_edit_draft.take().unwrap_or_default();
        self.composer_editing = None;
        self.composer_error = None;
        self.apply_composer_draft(&restore, window, cx);
        self.save_composer_draft(cx);
    }

    /// Selecting a schedule reads its history. `None` closes it: the source keeps
    /// the runs tab on whatever is selected, and a selection the page cannot see
    /// would be a trap.
    pub(crate) fn select_schedule(&mut self, schedule_id: String) {
        self.schedule_runs = match &self.store {
            Some(store) => match store.list_schedule_runs(&schedule_id, SCHEDULE_RUN_LIMIT) {
                Ok(runs) => runs,
                Err(error) => {
                    // A history that failed to read is not the same as one that is
                    // empty, so it is reported instead of shown as "never ran".
                    self.error = Some(trf(
                        self.lang,
                        "guiLoadScheduleRunsFailed",
                        &[&error.to_string()],
                    ));
                    Vec::new()
                }
            },
            None => Vec::new(),
        };
        self.selected_schedule = Some(schedule_id);
        self.schedules_scroll = ScrollHandle::default();
    }

    /// A scheduled run's "打开": the console on the conversation and turn that run
    /// created (`onOpenRun` does the same). The workspace scope is cleared, because
    /// the console would otherwise filter the session out and land on nothing.
    pub(crate) fn open_task(
        &mut self,
        session_id: String,
        task_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.enter_task_workbench();
        self.workspace_scope = None;
        // `openScheduleRun` also sets the workspace from the session it just
        // refreshed, so the sidebar lands on that folder. The session list is
        // already current here; a scheduled run that just created a session also
        // reloads the console before this is called.
        self.session_menu.active_workspace_id = self
            .data
            .sessions
            .iter()
            .find(|session| session.session_id == session_id)
            .and_then(|session| session.workspace_id.clone());
        if task_id.is_empty() {
            // A failed launch may still have created its session. The source's
            // `openScheduleRun` selects the session and only selects a task when
            // one exists.
            self.select_console_session(session_id, window, cx);
            return;
        }
        self.selected_session = Some(session_id);
        self.sync_composer_for_selection(window, cx);
        self.select_task(task_id);
        self.refresh_context_usage();
        self.remember_open_session();
    }

    /// Opening a workspace lands on that folder's most recently active
    /// conversation, the same place `openWorkspaceConsole` lands. The source
    /// creates a session when the folder has none; a read-only port cannot, so the
    /// empty state says so instead of inventing a conversation.
    pub(crate) fn open_workspace(
        &mut self,
        workspace_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected_session = self
            .data
            .sessions
            .iter()
            .filter(|session| session.workspace_id.as_deref() == Some(workspace_id.as_str()))
            .max_by(|left, right| left.updated_at.cmp(&right.updated_at))
            .map(|session| session.session_id.clone());
        self.session_menu.active_workspace_id = Some(workspace_id.clone());
        self.workspace_scope = Some(workspace_id);
        self.enter_task_workbench();
        clear_task_selection(self);
        // 源 `openWorkspaceConsole` 进任务台时清空任务搜索：留着上一次的关键词，
        // 刚点开的工作区可能一行任务都不显示（ADR-344）。
        self.task_search
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.task_search_query.clear();
        self.task_page = 1;
        self.select_latest_task_for_session();
        self.refresh_context_usage();
        self.sync_composer_for_selection(window, cx);
        // 右侧停靠面板（资源管理等）跟着打开的工作区走。
        self.sync_workbench_workspace(window, cx);
        self.remember_open_session();
    }

    /// 概览页的全局会话卡片（源 `openGlobalSession`）：切到任务台、清掉工作区
    /// 范围，并选中该会话（`select_console_session` 负责清任务选中、同步 composer
    /// 与停靠面板、记住打开过的会话）。
    pub(crate) fn open_global_session(
        &mut self,
        session_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.enter_task_workbench();
        self.workspace_scope = None;
        self.task_pane.tab = TaskTab::Detail;
        self.events_scroll = ScrollHandle::default();
        self.sidebar_open = false;
        self.select_console_session(session_id, window, cx);
    }
}
