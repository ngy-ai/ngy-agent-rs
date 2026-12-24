//! The console's actions: folding, adding a session, copying a prompt, forking
//! or deleting a turn, and the reading the composer's meter shows. Editing /
//! re-running and reverting live with the checkpoint dialog in `changes.rs`.

use crate::*;

use super::TASK_PAGE_SIZE;
use super::composer::effective_model_id;
use super::console_selection::{
    folded_workspaces_for, kept_workspace_for_restore, latest_task_id, newest_workspace_session,
    page_of_task,
};

impl Shell {
    /// Fold one group's rows behind its header, or unfold it.
    pub(crate) fn toggle_group(&mut self, workspace_id: Option<&str>) {
        match workspace_id {
            None => self.collapsed_orphans = !self.collapsed_orphans,
            Some(id) => {
                if let Some(at) = self
                    .collapsed_workspaces
                    .iter()
                    .position(|folded| folded == id)
                {
                    self.collapsed_workspaces.remove(at);
                } else {
                    self.collapsed_workspaces.push(id.to_string());
                }
            }
        }
    }

    /// The pane's collapse button: fold everything, or unfold everything. What
    /// "everything" is follows what the pane currently shows — folding when any
    /// group is still open, unfolding otherwise, so the button always does
    /// something visible.
    pub(crate) fn all_groups_collapsed(&self) -> bool {
        if self.workspace_scope.is_some() {
            return true;
        }
        let groups: Vec<Option<&str>> = self
            .data
            .workspaces
            .iter()
            .map(|workspace| Some(workspace.workspace_id.as_str()))
            .chain(std::iter::once(None))
            .collect();
        groups.iter().all(|group| self.group_collapsed(*group))
    }

    pub(crate) fn toggle_all_groups(&mut self) {
        if self.all_groups_collapsed() {
            self.collapsed_workspaces.clear();
            self.collapsed_orphans = false;
        } else {
            self.collapsed_workspaces = self
                .data
                .workspaces
                .iter()
                .map(|workspace| workspace.workspace_id.clone())
                .collect();
            self.collapsed_orphans = true;
        }
    }

    /// 新建工作区后只留下它这一组展开（ADR-171）：其它工作区全折起，「任务」组
    /// 保持原样。与 `restore_open_session` 用同一份折叠集合，`keep` 是新工作区 id。
    pub(crate) fn fold_workspaces_except(&mut self, keep: &str) {
        self.collapsed_workspaces = folded_workspaces_for(&self.data.workspaces, Some(keep));
    }

    /// 回到上次打开的会话（ADR-170）：只展开它所在的工作区组，其余工作区折起。
    /// 两种情形折起所有工作区：会话在「任务」组（没有工作区），或关闭时展开着一条
    /// 属于该会话的任务。会话 id 已经不在库里（换库或会话被删）时什么都不改，
    /// 让启动路径保留自己的默认选择。
    pub(crate) fn restore_open_session(&mut self, session_id: Option<&str>, task_id: Option<&str>) {
        let Some(id) = session_id else { return };
        let Some(session) = self
            .data
            .sessions
            .iter()
            .find(|session| session.session_id == id)
            .cloned()
        else {
            return;
        };
        // 记住的任务必须仍属于这条会话：换过库、任务被删之后拿旧 id 去折全部，
        // 用户会看到一棵全折的树却找不到那一条任务。
        let task_was_open = task_id.is_some_and(|task_id| {
            self.data
                .tasks
                .iter()
                .any(|task| task.task_id == task_id && task.session_id.as_deref() == Some(id))
        });
        let keep = kept_workspace_for_restore(session.workspace_id.as_deref(), task_was_open);
        self.selected_session = Some(id.to_string());
        self.session_menu.active_workspace_id = session.workspace_id.clone();
        self.collapsed_workspaces = folded_workspaces_for(&self.data.workspaces, keep);
        self.collapsed_orphans = false;
    }

    /// The group's 「添加会话」 button (`createNewSession` in `App.jsx`): reuse
    /// the group's newest still-empty conversation instead of stacking another
    /// empty one, and create one when there is nothing to reuse.
    pub(crate) fn add_session_to_group(
        &mut self,
        workspace_id: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // 新会话 / 复用的空会话不一定命中当前关键词；清掉所在分区的筛选让刚
        // 选中的一行确实出现在列表里（ADR-248/254）。
        match workspace_id {
            Some(_) => self.clear_session_search(window, cx),
            None => self.clear_task_group_search(window, cx),
        }
        let empty = self
            .data
            .sessions
            .iter()
            .filter(|session| session.workspace_id.as_deref() == workspace_id)
            .max_by(|left, right| left.created_at.cmp(&right.created_at))
            .filter(|session| session.task_count == 0);
        if let Some(session) = empty {
            self.select_console_session(session.session_id.clone(), window, cx);
            return;
        }
        let Some(store) = &self.store else {
            return;
        };
        let created = store.create_session(None, workspace_id);
        match created {
            Ok(session) => {
                let session_id = session.session_id.clone();
                if self.reload_console().is_ok() {
                    self.select_console_session(session_id, window, cx);
                }
            }
            Err(error) => self.task_notice = Some(error.to_string()),
        }
    }

    /// 新建工作区后的第一条会话（源 `bindCodeWorkspace` → `ensureWorkspaceSession`）：
    /// 已有会话就取最新更新的那条，一条都没有就写一条空会话，再选中它。不进
    /// scoped——会话列仍列全部工作区，只把分组高亮与当前会话带过去（ADR-168）。
    pub(crate) fn ensure_workspace_session(
        &mut self,
        workspace_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // 新建工作区后要把它绑定并选中的会话展示出来，搜索筛选不能把它藏起来。
        self.clear_session_search(window, cx);
        let session_id = match newest_workspace_session(&self.data.sessions, workspace_id) {
            Some(session) => Some(session.session_id.clone()),
            None => {
                let created = self
                    .store
                    .as_ref()
                    .map(|store| store.create_session(None, Some(workspace_id)));
                match created {
                    Some(Ok(session)) => {
                        let session_id = session.session_id.clone();
                        if let Err(error) = self.reload_console() {
                            self.task_notice = Some(error);
                            return;
                        }
                        Some(session_id)
                    }
                    Some(Err(error)) => {
                        self.task_notice = Some(error.to_string());
                        return;
                    }
                    None => return,
                }
            }
        };
        if let Some(session_id) = session_id {
            self.select_console_session(session_id, window, cx);
        }
    }

    pub(crate) fn select_console_session(
        &mut self,
        session_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.session_menu.active_workspace_id = self
            .data
            .sessions
            .iter()
            .find(|session| session.session_id == session_id)
            .and_then(|session| session.workspace_id.clone());
        self.selected_session = Some(session_id);
        self.task_page = 1;
        clear_task_selection(self);
        self.select_latest_task_for_session();
        self.refresh_context_usage();
        // 点会话就是要在智能体栏里看它的任务（ADR-162）：面板收起时自动展开。
        self.workbench.show_console_pane();
        // 右侧停靠面板（资源管理等）跟着会话所属的工作区走。
        self.sync_workbench_workspace(window, cx);
        self.remember_open_session();
        self.sync_composer_for_selection(window, cx);
        cx.notify();
    }

    /// 源 `selectSession` / `refreshTasks`：没有显式选中任务时落到该会话最新的一轮。
    pub(crate) fn select_latest_task_for_session(&mut self) -> bool {
        let Some(task_id) =
            latest_task_id(&self.data.tasks, self.selected_session.as_deref()).map(str::to_string)
        else {
            return false;
        };
        self.select_task(task_id);
        true
    }

    /// 源 `TaskList` 的跟随效果：选中任务所在的那一页必须可见；搜索词把选中项
    /// 过滤掉时不强行改页，保留用户正在看的那一页。
    pub(crate) fn follow_selected_task_page(&mut self) {
        let Some(selected) = self.selected_task.as_deref() else {
            return;
        };
        let needle = self.task_search_query.as_str();
        let mut tasks: Vec<&Task> = self
            .session_tasks()
            .into_iter()
            .filter(|task| task_matches(needle, task))
            .collect();
        tasks.sort_by(|left, right| left.created_at.cmp(&right.created_at));
        if let Some(page) = page_of_task(&tasks, selected, TASK_PAGE_SIZE) {
            self.task_page = page;
        }
    }

    /// Re-read what a console write changed: the sessions (task counts, the
    /// fork's new row) and the tasks (a deletion). Scoped like the other
    /// `reload_*` readers: a failed reread must not turn a successful write
    /// into an error somewhere else.
    pub(crate) fn reload_console(&mut self) -> Result<(), String> {
        let lang = self.lang;
        let Some(store) = &self.store else {
            return Ok(());
        };
        self.data.sessions = store
            .list_sessions()
            .map_err(|error| error.to_string())
            .map_err(|error| trf(lang, "guiLoadSessionsFailed", &[&error]))?;
        self.data.tasks = store
            .list_tasks(None)
            .map_err(|error| error.to_string())
            .map_err(|error| trf(lang, "guiLoadTasksFailed", &[&error]))?;
        // 概览页的会话预览是从任务行派生的；源在 App.jsx 用 useMemo 跟着 tasks
        // 重算，这里重读任务后一并重建（ADR-293）。
        self.data.previews = previews_from_tasks(&self.data.tasks);
        // The selected turn may be the one just deleted.
        // 源的 effect 在任务列表刷新后把不存在的 id 剔出批量选择（App.jsx:795）。
        let known: std::collections::HashSet<&str> = self
            .data
            .tasks
            .iter()
            .map(|task| task.task_id.as_str())
            .collect();
        self.selected_task_ids
            .retain(|task_id| known.contains(task_id.as_str()));
        let close_changes = self
            .task_changes
            .as_ref()
            .is_some_and(|modal| !known.contains(modal.task_id.as_str()));
        if close_changes {
            self.task_changes = None;
        }
        let selected_missing = self
            .selected_task
            .as_deref()
            .is_none_or(|task_id| !known.contains(task_id));
        drop(known);
        if selected_missing {
            clear_task_selection(self);
            self.select_latest_task_for_session();
        }
        self.follow_selected_task_page();
        self.refresh_context_usage();
        Ok(())
    }

    /// 任务列表标题栏的刷新按钮（源 `refreshTasks`）：重读任务与会话。
    pub(crate) fn refresh_tasks(&mut self) {
        if let Err(error) = self.reload_console() {
            self.task_notice = Some(error);
        }
    }

    /// 任务项上的折叠 / 展开箭头：展开一项要先选中它（详情和日志读的是选中任务），
    /// 单槽位保证其它任务项一起折叠。
    pub(crate) fn toggle_task_expanded(
        &mut self,
        task_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.task_pane.is_task_expanded(&task_id) {
            self.task_pane.collapse_detail();
        } else {
            self.select_task(task_id);
            self.watch_selected_task(window, cx);
        }
    }

    /// 任务列表标题栏的折叠按钮：把任务项里的详情与日志全部折起。
    pub(crate) fn collapse_all_task_details(&mut self) {
        self.task_pane.collapse_detail();
    }

    /// 行首复选框（源 `selectTaskForBatch`）：点一下加入，再点一下移出。
    pub(crate) fn toggle_task_selected(&mut self, task_id: &str) {
        if let Some(position) = self
            .selected_task_ids
            .iter()
            .position(|item| item == task_id)
        {
            self.selected_task_ids.remove(position);
        } else {
            self.selected_task_ids.push(task_id.to_string());
        }
    }

    /// 页尾全选（源 `selectAllPageForBatch`）：本页全勾着就全取消，否则补齐本页。
    pub(crate) fn toggle_page_selection(&mut self, page_ids: &[String]) {
        let all_selected = !page_ids.is_empty()
            && page_ids
                .iter()
                .all(|id| self.selected_task_ids.contains(id));
        if all_selected {
            self.selected_task_ids.retain(|id| !page_ids.contains(id));
        } else {
            for id in page_ids {
                if !self.selected_task_ids.contains(id) {
                    self.selected_task_ids.push(id.clone());
                }
            }
        }
    }

    /// 标题栏的删除选中：没勾选时按钮不可点（源 `disabled={selectedCount === 0}`）。
    pub(crate) fn open_task_batch_delete(&mut self) {
        if !self.selected_task_ids.is_empty() {
            self.task_batch_delete_pending = true;
        }
    }

    /// 批量删除的确认：逐个删（源 `Promise.all(ids.map(deleteTask))`），清空勾选；
    /// 删掉的若含当前选中的任务，就落到当前会话剩余任务里最新的那条。
    pub(crate) fn confirm_task_batch_delete(&mut self) {
        self.task_batch_delete_pending = false;
        let ids: Vec<String> = self.selected_task_ids.clone();
        if ids.is_empty() {
            return;
        }
        let Some(store) = &self.store else {
            return;
        };
        let mut failure: Option<String> = None;
        for task_id in &ids {
            match agent_rs::checkpoints::delete_task_with_checkpoints(store, task_id) {
                Ok(_) => {}
                Err(error) => {
                    if failure.is_none() {
                        failure = Some(error.to_string());
                    }
                }
            }
        }
        self.selected_task_ids.clear();
        if let Some(error) = failure {
            self.task_notice = Some(error);
        } else {
            self.task_notice = None;
        }
        let selected_removed = self
            .selected_task
            .as_ref()
            .is_some_and(|selected| ids.contains(selected));
        if selected_removed {
            let remaining: Vec<&Task> = self
                .data
                .tasks
                .iter()
                .filter(|task| {
                    task.session_id == self.selected_session && !ids.contains(&task.task_id)
                })
                .collect();
            let next = remaining
                .iter()
                .max_by(|left, right| {
                    left.created_at
                        .cmp(&right.created_at)
                        .then_with(|| left.task_id.cmp(&right.task_id))
                })
                .map(|task| task.task_id.clone());
            clear_task_selection(self);
            if let Some(next) = next {
                self.select_task(next);
            }
        }
        let _ = self.reload_console();
    }

    /// 复制提示词：菜单项保留源里 1600ms 的「已复制」状态；GPUI 的 `PopupMenu`
    /// 点击后会自动收起，所以列表下方同时留一行回执，避免反馈只在重新打开菜单时才可见。
    pub(crate) fn copy_task_prompt(&mut self, task_id: &str, cx: &mut Context<Self>) {
        self.task_notice = Some(tr(self.lang, "taskCopyPromptDone").to_string());
        self.task_copy_feedback = Some(task_id.to_string());
        self.task_copy_generation = self.task_copy_generation.wrapping_add(1);
        let generation = self.task_copy_generation;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(1600))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.task_copy_generation == generation {
                    this.task_copy_feedback = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The frozen turn's refusal: edit, rerun, fork and revert stay closed
    /// while the log is still being written. The row menu now greys those four
    /// entries out like the source; this remains the fail-closed answer for a
    /// direct call.
    pub(crate) fn frozen_task_refused(&mut self) {
        self.task_notice = Some(tr(self.lang, "guiTaskFrozen").to_string());
    }

    /// 从此处创建新的分支会话: the pure-database copy (`dao/forks.py`), the one
    /// menu entry the web needed a server for and the window can do itself.
    pub(crate) fn fork_task(
        &mut self,
        task_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(store) = &self.store else {
            return;
        };
        let forked = store.fork_session_through_task(&task_id);
        match forked {
            Ok(Some(fork)) => {
                let notice = trf(
                    self.lang,
                    "guiTaskForkDone",
                    &[&fork.copied_task_count.to_string()],
                );
                let new_session = fork.session_id.clone();
                let new_task = fork.task_id.clone();
                if self.reload_console().is_ok() {
                    self.selected_session = Some(new_session);
                    self.task_page = 1;
                    self.sync_composer_for_selection(window, cx);
                    self.select_task(new_task);
                    self.refresh_context_usage();
                    self.remember_open_session();
                }
                self.task_notice = Some(notice);
            }
            Ok(None) => {
                self.task_notice = Some(tr(self.lang, "guiTaskFrozen").to_string());
            }
            Err(error) => self.task_notice = Some(error.to_string()),
        }
    }

    /// The delete confirmation's second click: remove the turn and its events
    /// (`DELETE /api/tasks/{id}`), then re-read the list.
    pub(crate) fn confirm_task_delete(&mut self) {
        let Some((task_id, _)) = self.task_delete_pending.take() else {
            return;
        };
        self.selected_task_ids
            .retain(|selected| selected != &task_id);
        let Some(store) = &self.store else {
            return;
        };
        match agent_rs::checkpoints::delete_task_with_checkpoints(store, &task_id) {
            Ok(true) => {
                let _ = self.reload_console();
            }
            Ok(false) => {
                self.task_notice =
                    Some(trf(self.lang, "guiLoadEventsFailed", &["task not found"]).to_string());
            }
            Err(error) => self.task_notice = Some(error.to_string()),
        }
    }

    pub(crate) fn cancel_task_delete(&mut self) {
        self.task_delete_pending = None;
    }

    /// The reading behind the meter (`session_context_usage`), cached on the
    /// shell. Called at the points that can change the answer: another session,
    /// another model, a write to the session's turns.
    pub(crate) fn refresh_context_usage(&mut self) {
        self.context_usage = None;
        let Some(session_id) = self.selected_session.clone() else {
            return;
        };
        let Some(store) = &self.store else {
            return;
        };
        let model_id = effective_model_id(&self.data.models, self.composer_model.as_deref());
        if let Ok(Some(usage)) = store.session_context_usage(&session_id, model_id.as_deref()) {
            self.context_usage = Some(usage);
        }
    }

    /// 退出任务详情 / 任务日志的全屏层（ADR-121）。
    pub(crate) fn close_task_panel_fullscreen(&mut self) {
        self.task_pane.panel_fullscreen = false;
    }

    /// 在新窗口中打开任务详情 / 任务日志：第二个独立窗口装一份当前快照（任务行、
    /// 用量、结果与日志元数据），像事件详情的独立窗口一样不跟随主窗后续变化。
    pub(crate) fn open_task_window(&mut self, cx: &mut Context<Self>) {
        let Some(task_id) = self.selected_task.clone() else {
            return;
        };
        let Some(task) = self
            .data
            .tasks
            .iter()
            .find(|task| task.task_id == task_id)
            .cloned()
        else {
            return;
        };
        let agent_name = self.task_agent_name(&task.agent_id);
        let title = if task.name.is_empty() {
            shorten(&task.query, 60)
        } else {
            task.name.clone()
        };
        let title = if title.is_empty() {
            tr(self.lang, "taskDetailTitle").to_string()
        } else {
            title
        };
        let payload = crate::task_window::TaskWindowPayload {
            task,
            agent_name,
            usage: self.task_pane.usage.clone(),
            result: self.task_pane.result.clone(),
            events: self.events.clone(),
            tab: self.task_pane.tab,
            lang: self.lang,
        };
        let bounds = Bounds::centered(None, size(px(760.), px(640.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some(title.into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, move |_window, cx| {
            cx.new(move |cx| {
                crate::task_window::TaskWindow::new(payload).with_focus(cx.focus_handle())
            })
        })
        .detach_and_log_err(cx);
    }

    /// 全屏查看: the same detail, as a window-level overlay. Opening reads the
    /// payload too, so a card can be blown up without expanding it first.
    pub(crate) fn open_event_fullscreen(
        &mut self,
        event_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let expanded = self
            .events
            .iter()
            .find(|event| event.event_id == event_id)
            .is_some_and(|event| self.event_is_expanded(event));
        if !expanded {
            self.toggle_event_detail(event_id.clone());
        }
        self.event_fullscreen = Some(event_id);
        window.focus(&self.overlay_focus, cx);
    }

    pub(crate) fn close_event_fullscreen(&mut self) {
        self.event_fullscreen = None;
    }

    /// 在新窗口打开: a second, chrome-less window rendering the same detail
    /// (`EventStandalonePage` in the source). Built from what the shell holds
    /// now — the standalone copy does not follow the console afterwards, which
    /// is exactly what the source's URL-shaped page does either.
    pub(crate) fn open_event_window(&mut self, event_id: &str, cx: &mut Context<Self>) {
        let Some(event) = self
            .events
            .iter()
            .find(|event| event.event_id == event_id)
            .cloned()
        else {
            return;
        };
        self.ensure_event_data(event_id);
        let Some(data) = self.event_json.get(event_id).cloned() else {
            return;
        };
        let raw = self.raw_event_payload(&event);
        let lang = self.lang;
        let payload = crate::event_window::EventWindowPayload {
            event,
            data,
            raw,
            lang,
        };
        let bounds = Bounds::centered(None, size(px(720.), px(560.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some(tr(lang, "eventStandaloneTitle").into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, move |window, cx| {
            cx.new(|cx| crate::event_window::EventWindow::new(payload, window, cx))
        })
        .detach_and_log_err(cx);
    }
}
