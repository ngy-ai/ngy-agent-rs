//! 任务、事件、定时任务与工作区的选中动作：切换 `Shell` 的选中态，并读对应的
//! 事件日志或运行记录。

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
        self.events = match &self.store {
            Some(store) => match store.list_events(&task_id) {
                Ok(events) => events,
                Err(error) => {
                    self.error = Some(trf(self.lang, "guiLoadEventsFailed", &[&error.to_string()]));
                    Vec::new()
                }
            },
            None => Vec::new(),
        };
        self.selected_task = Some(task_id.clone());
        self.reasoning_translation.show_translation = true;
        self.load_reasoning_translations();
        // 选中即展开：任务详情 / 任务日志挂在任务项下边，切换到别的任务时同一时间只留
        // 这一步展开（单槽位）。
        self.task_pane.expand_task(&task_id);
        self.events_scroll = ScrollHandle::default();
        self.task_panel_scroll = ScrollHandle::default();
        // The expanded detail belongs to the turn it was opened from: a stale
        // payload under a different task would read as if it belonged to it.
        self.open_event = None;
        self.event_data = None;
        self.event_raw_editor = None;
        self.refresh_task_detail();
        // 任务详情展开着这件事也要记住：下次启动时「如果是任务，就折叠所有工作区」。
        self.remember_open_session();
    }

    /// Toggle one event's detail. Opening reads its payload through the store;
    /// closing just forgets both, so the row collapses without a second read.
    /// The parsed copy feeds the friendly view, and the tab that opens first is
    /// 深度思考 when the event carries one, else 友好展示 (`EventDetail.jsx`).
    pub(crate) fn toggle_event_detail(&mut self, event_id: String) {
        if self.open_event.as_deref() == Some(event_id.as_str()) {
            self.open_event = None;
            self.event_data = None;
            self.event_json = None;
            self.event_raw_editor = None;
            return;
        }
        self.event_data = match &self.store {
            Some(store) => match store.get_event_data(&event_id) {
                Ok(Some(data)) => Some(data),
                Ok(None) => None,
                Err(error) => {
                    self.error = Some(trf(self.lang, "guiLoadEventsFailed", &[&error.to_string()]));
                    None
                }
            },
            None => None,
        };
        self.event_json = self
            .event_data
            .as_deref()
            .and_then(|data| serde_json::from_str(data).ok());
        self.event_raw_editor = None;
        self.event_tab = if self.has_reasoning(&event_id) {
            EventTab::Reasoning
        } else {
            EventTab::Friendly
        };
        self.open_event = Some(event_id);
        self.reasoning_translation.show_translation = true;
    }

    /// Does this event carry a reasoning trace? The tab is only offered when it
    /// does — the source hides it rather than opening onto an empty panel.
    pub(crate) fn has_reasoning(&self, event_id: &str) -> bool {
        let Some(data) = self.event_json.as_ref() else {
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
        let model_known = task
            .model_id
            .as_deref()
            .is_some_and(|id| self.data.models.iter().any(|model| model.model_id == id));
        self.composer_query
            .update(cx, |state, cx| state.set_value(task.query, window, cx));
        self.composer_agent = if agent_known {
            Some(task.agent_id)
        } else {
            None
        };
        self.composer_model = if model_known { task.model_id } else { None };
        self.composer_permission = None;
        self.composer_editing = Some(task_id);
        self.composer_error = None;
        self.refresh_context_usage();
    }

    /// Leave edit mode and empty the query, so the next draft does not start from a
    /// turn it is not editing.
    pub(crate) fn cancel_composer_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.composer_editing = None;
        self.composer_error = None;
        self.composer_query
            .update(cx, |state, cx| state.set_value("", window, cx));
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
    pub(crate) fn open_task(&mut self, session_id: String, task_id: String) {
        self.enter_task_workbench();
        self.workspace_scope = None;
        self.selected_session = Some(session_id);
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
        self.refresh_context_usage();
        self.session_menu.active_workspace_id = Some(workspace_id.clone());
        self.workspace_scope = Some(workspace_id);
        self.enter_task_workbench();
        clear_task_selection(self);
        // 右侧停靠面板（资源管理等）跟着打开的工作区走。
        self.sync_workbench_workspace(window, cx);
        self.remember_open_session();
    }
}
