//! 任务台的后台执行与运行中安全节拍（ADR-100 / ADR-261）。
//!
//! 源把 ReAct 循环跑在 HTTP 服务里，经 WebSocket 把事件帧推给页面（`taskStream.js`）。
//! 桌面窗口没有那条连接：发送按钮在窗口里调 `agent_rs::launch::prepare_launch` 落任务
//! 行，再把 `agent_rs::runner::run_prepared_task` 放到 GPUI 后台执行器上跑（后台线程
//! 自己开一个 `Store` 连接写事件，和窗口共用同一个 SQLite 文件）。事件与状态变化
//! 经 `agent_rs::live` 的进程内总线即时推来（`pages/tasks/live.rs`，对应源 ADR 0036
//! 的实时流）；这里只留源 `_live_task_updates` 同款的一秒状态节拍，读一列状态用来
//! 发现没有推帧的收尾。界面静止时循环自己退出，不空转。
//!
//! 停止按钮沿用源 `POST /api/tasks/{id}/stop` 的做法：先置协作式取消标志，再把任务行
//! 立即落成 `stopped`（已经收尾的行不动）；后台线程稍后看到标志返回，`finish_task`
//! 不会把 `stopped` 翻回别的状态。

use std::time::Duration;

use super::TASK_PAGE_SIZE;
use crate::*;

/// 运行中安全节拍：源 `_live_task_updates` 的 `TICK_SECONDS`，每秒只读一次状态列。
pub(crate) const TASK_POLL_INTERVAL: Duration = Duration::from_millis(1000);
/// 确认 / 提问的刷新节拍：任务线程停在 `PromptBroker` 上等界面回答，100ms
/// 足够让弹窗及时出现，又不会让界面每秒重读数据库。
const TASK_PROMPT_POLL_INTERVAL: Duration = Duration::from_millis(100);

/// 与源 `isTaskRunningStatus` 同口径：这些状态的任务行还在跑，日志还可能在长。
pub(crate) fn task_running_status(status: &str) -> bool {
    matches!(
        normalize_status(status).as_str(),
        "running" | "waiting" | "pending" | "in_progress" | "processing" | "started"
    )
}

/// 与源 `normalizeTaskStatus` 同口径：小写、去空白、空白串折成下划线。
fn normalize_status(status: &str) -> String {
    status
        .trim()
        .to_ascii_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("_")
}

/// 定时刷新循环该不该继续：自己的后台任务还在跑，或者选中的任务还在跑。
pub(crate) fn live_task_work(own_active: bool, selected_status: Option<&str>) -> bool {
    own_active || selected_status.is_some_and(task_running_status)
}

/// 库里读到的状态是否已经与界面上的行不同（源每秒 `get_task_status` 的判定）：
/// 行没了也算不同，界面要据此把选中的任务清掉。
pub(crate) fn status_row_differs(shown: Option<&str>, stored: Option<&str>) -> bool {
    match stored {
        Some(status) => shown != Some(status),
        None => shown.is_some(),
    }
}

impl Shell {
    /// 发送按钮：校验、用 `agent-rs` 落任务行、把循环交给后台执行器，然后让任务台跟着
    /// 这一轮走。空提示词按源的前端规则直接不发（不算错误）；超长先拦下来给本地化
    /// 提示；编辑模式先撤销原任务并截断它之后的轮次，冲突时保留原任务与编辑态。
    pub(crate) fn send_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.task_runtime.active.is_some() {
            return;
        }
        let (query, images) = self.composer_prompt(cx);
        if query.trim().is_empty() {
            return;
        }
        if query.chars().count() > agent_rs::history::MAX_MESSAGE_CHARS {
            self.composer_error = Some(tr(self.lang, "taskFormQueryTooLong").to_string());
            return;
        }
        if let Some(edit_task_id) = self.composer_editing.clone() {
            let session_id = self.selected_session.clone();
            let outcome = match self.truncate_for_replacement(&edit_task_id, session_id.as_deref())
            {
                Ok(outcome) => outcome,
                Err(error) => {
                    self.composer_error = Some(error);
                    return;
                }
            };
            if !outcome.deleted {
                self.composer_error = Some(super::changes::revert_blocked_message(
                    self.lang,
                    &outcome.blocked,
                ));
                return;
            }
            self.composer_editing = None;
        }
        let request = agent_rs::launch::LaunchRequest {
            query,
            images,
            session_id: self.selected_session.clone(),
            model_id: self
                .composer_model
                .clone()
                .or_else(|| self.data.models.first().map(|model| model.model_id.clone())),
            agent_id: self
                .composer_agent
                .clone()
                .or_else(|| self.data.agents.first().map(|agent| agent.agent_id.clone())),
            permission_mode: self.composer_permission.clone(),
        };
        if let Err(error) = self.launch_task_request(request, window, cx, true) {
            self.composer_error = Some(error);
        }
    }

    /// 落一轮新任务并交给后台执行器。`clear_composer` 只在输入框提交时为真；
    /// 从行菜单重新执行沿用当前输入框里尚未发送的草稿。
    pub(crate) fn launch_task_request(
        &mut self,
        request: agent_rs::launch::LaunchRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
        clear_composer: bool,
    ) -> Result<(), String> {
        let prepared = match self
            .store
            .as_ref()
            .map(|store| agent_rs::launch::prepare_launch(store, &request))
        {
            Some(Ok(prepared)) => prepared,
            Some(Err(error)) => return Err(error.detail),
            None => return Err("Storage unavailable.".to_string()),
        };
        let task_id = prepared.task_id.clone();
        if clear_composer {
            self.composer_query
                .update(cx, |state, cx| state.set_value("", window, cx));
            self.composer_refs.clear();
            self.composer_mention = None;
            self.composer_pre_edit_draft = None;
            // 发送成功等于清空草稿：源 `writeDraft(emptyComposerDraft())` 会删掉
            // 这个会话的草稿键。
            self.save_composer_draft(cx);
        }
        self.composer_error = None;
        let prompts = std::sync::Arc::new(agent_rs::prompts::PromptBroker::new());
        self.task_runtime.active = Some(ActiveTaskRun {
            task_id: task_id.clone(),
            cancel: prepared.cancel.clone(),
            prompts: prompts.clone(),
        });
        if let Err(error) = self.reload_console() {
            if clear_composer {
                self.composer_error = Some(error);
            } else {
                self.task_notice = Some(error);
            }
        }
        // 新任务排在这一会话的末尾：选中它，把分页落在最后一页，日志区空着等第一
        // 批事件到达。
        self.task_page = self.session_tasks().len().div_ceil(TASK_PAGE_SIZE).max(1);
        self.select_task(task_id);
        // 源 `handleSubmit` 在新任务送达后把右侧切到任务日志（默认是任务详情）。
        self.task_pane.tab = TaskTab::Events;
        self.ensure_task_poll(cx);
        self.ensure_prompt_poll(window, cx);
        self.spawn_task_run(prepared, prompts, cx);
        Ok(())
    }

    /// 把一轮已落行的任务交给 GPUI 后台执行器；跑完后回到界面收尾并按需报告失败。
    fn spawn_task_run(
        &self,
        prepared: agent_rs::launch::PreparedTask,
        prompts: std::sync::Arc<agent_rs::prompts::PromptBroker>,
        cx: &mut Context<Self>,
    ) {
        let path = database_path();
        let task_id = prepared.task_id.clone();
        cx.spawn(async move |this, cx| {
            let outcome = cx
                .background_executor()
                .spawn(async move {
                    let store = dao_rs::Store::open(&path).map_err(|error| error.to_string())?;
                    let store = std::sync::Arc::new(std::sync::Mutex::new(store));
                    Ok::<_, String>(agent_rs::runner::run_prepared_task_with_broker(
                        store,
                        prepared,
                        None,
                        Some(prompts),
                    ))
                })
                .await;
            if let Some(shell) = this.upgrade() {
                shell.update(cx, |this, cx| {
                    this.finish_task_run(&task_id, outcome);
                    this.maybe_auto_translate_reasoning(cx);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// 后台执行结束：清掉自己的「进行中」标记，重读任务行与日志。任务跑失败时错误已经
    /// 在日志的 error 事件里、任务行也会落成 `failed`，不在 composer 下面再铺一遍长
    /// 文本（源也不这么做）；只有后台线程自己没起来（连库都打不开）才把那一行写出来，
    /// 并把卡住的运行中任务行收成失败。
    fn finish_task_run(
        &mut self,
        task_id: &str,
        outcome: Result<agent_rs::runner::RunReport, String>,
    ) {
        let ours = self
            .task_runtime
            .active
            .as_ref()
            .is_some_and(|run| run.task_id == task_id);
        if ours {
            self.task_runtime.active = None;
            self.clear_task_prompt();
            if let Err(error) = &outcome {
                self.composer_error = Some(error.clone());
                if let Some(store) = &self.store {
                    let _ = store.finish_task(
                        task_id,
                        &dao_rs::TaskFinish {
                            success: false,
                            result: None,
                            status: None,
                        },
                    );
                }
            }
        }
        let _ = self.reload_console();
        self.refresh_selected_events();
    }

    /// 停止按钮：置取消标志并立即把任务行落成 `stopped`，和源 `POST /api/tasks/{id}/stop`
    /// 的收尾时机一致（点击就是决定）；后台线程在下一个检查点返回。
    pub(crate) fn stop_composer_task(&mut self) {
        let Some(active) = self.task_runtime.active.take() else {
            return;
        };
        self.clear_task_prompt();
        active
            .cancel
            .store(true, std::sync::atomic::Ordering::SeqCst);
        if let Some(store) = &self.store {
            // Signal through the registry and settle the row at the click
            // (`routes/task_api.py::stop_task`); a settled task is left alone.
            let _ = agent_rs::task_stop::stop_task(store, &active.task_id);
        }
        let _ = self.reload_console();
        self.refresh_selected_events();
    }

    /// 选中的一轮还在跑时启动定时刷新：从运行记录页点进来的任务（不是本窗口发起的）
    /// 也能像源的实时流那样继续长日志。
    pub(crate) fn watch_selected_task(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.maybe_auto_translate_reasoning(cx);
        if self.selected_task_running() {
            self.ensure_task_poll(cx);
            self.ensure_prompt_poll(window, cx);
        }
    }

    /// 有活着的工作（本窗口的后台任务，或选中的任务还在跑）才开着刷新循环。
    pub(super) fn has_live_task_work(&self) -> bool {
        live_task_work(
            self.task_runtime.active.is_some(),
            self.selected_task_status(),
        )
    }

    /// 启动确认/提问弹窗的快速刷新循环。循环只读 `PromptBroker` 的内存状态，
    /// 不碰数据库；一轮任务结束（`active` 清空）就退出。
    pub(crate) fn ensure_prompt_poll(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.task_runtime.prompt_polling {
            return;
        }
        self.task_runtime.prompt_polling = true;
        self.task_runtime.prompt_generation = self.task_runtime.prompt_generation.wrapping_add(1);
        let generation = self.task_runtime.prompt_generation;
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(TASK_PROMPT_POLL_INTERVAL)
                    .await;
                let keep_going = this
                    .update_in(cx, |this, window, cx| {
                        if this.task_runtime.prompt_generation != generation {
                            return false;
                        }
                        if this.task_runtime.active.is_none() && !this.selected_task_running() {
                            this.task_runtime.prompt_polling = false;
                            this.clear_task_prompt();
                            cx.notify();
                            return false;
                        }
                        let changed = this.sync_task_prompt(window, cx);
                        if changed {
                            cx.notify();
                        }
                        true
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        })
        .detach();
    }

    /// 把 `PromptBroker` 的待处理请求同步到界面状态。同一条请求反复读到不重建
    /// 选项和输入框；请求被回答、超时或任务停止后，界面状态随之清空。
    fn sync_task_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(broker) = self.selected_prompt_broker() else {
            return self.clear_task_prompt();
        };
        let pending_permission = broker.pending_permission();
        let pending_question = broker.pending_question();
        if let Some(request) = pending_permission {
            let same = self
                .task_runtime
                .prompt
                .permission
                .as_ref()
                .is_some_and(|prompt| prompt.request.request_id == request.request_id);
            if same && self.task_runtime.prompt.question.is_none() {
                return false;
            }
            self.task_runtime.prompt.permission = Some(PermissionPromptState {
                request,
                error: None,
            });
            self.task_runtime.prompt.question = None;
            return true;
        }
        if let Some(request) = pending_question {
            let same = self
                .task_runtime
                .prompt
                .question
                .as_ref()
                .is_some_and(|prompt| prompt.request.request_id == request.request_id);
            if same && self.task_runtime.prompt.permission.is_none() {
                return false;
            }
            let lang = self.lang;
            let request_id = request.request_id.clone();
            let mut notes = HashMap::new();
            let mut subscriptions = Vec::new();
            for question in &request.questions {
                let input = cx.new(|cx| {
                    InputState::new(window, cx).placeholder(tr(lang, "questionOtherPlaceholder"))
                });
                let qid = question.id.clone();
                let watched_request = request_id.clone();
                let subscription = cx.subscribe(&input, move |this, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Focus)
                        && let Some(prompt) = this.task_runtime.prompt.question.as_mut()
                        && prompt.request.request_id == watched_request
                    {
                        prompt
                            .selected
                            .insert(qid.clone(), super::prompt::QUESTION_OTHER.to_string());
                        cx.notify();
                    }
                });
                notes.insert(question.id.clone(), input);
                subscriptions.push(subscription);
            }
            self.task_runtime.prompt.question = Some(QuestionPromptState {
                request,
                selected: HashMap::new(),
                notes,
                _subscriptions: subscriptions,
                error: None,
            });
            self.task_runtime.prompt.permission = None;
            return true;
        }
        self.clear_task_prompt()
    }

    pub(crate) fn clear_task_prompt(&mut self) -> bool {
        if self.task_runtime.prompt.permission.is_none()
            && self.task_runtime.prompt.question.is_none()
        {
            return false;
        }
        self.task_runtime.prompt.permission = None;
        self.task_runtime.prompt.question = None;
        true
    }

    /// The channels of the selected task: the window's own active run when it is
    /// the one selected, else the process-wide registry (a scheduled run).
    pub(crate) fn selected_prompt_broker(
        &self,
    ) -> Option<std::sync::Arc<agent_rs::prompts::PromptBroker>> {
        if let Some(active) = self.task_runtime.active.as_ref()
            && self.selected_task.as_deref() == Some(active.task_id.as_str())
        {
            return Some(active.prompts.clone());
        }
        self.selected_task
            .as_deref()
            .and_then(agent_rs::prompts::task_prompts)
    }

    fn selected_task_status(&self) -> Option<&str> {
        let task_id = self.selected_task.as_deref()?;
        self.data
            .tasks
            .iter()
            .find(|task| task.task_id == task_id)
            .map(|task| task.status.as_str())
    }

    pub(crate) fn selected_task_running(&self) -> bool {
        self.selected_task_status().is_some_and(task_running_status)
    }

    /// 确保只有一条运行中安全节拍在跑。事件与状态由 live 总线即时推来；循环每秒
    /// 醒一次，只读选中任务的状态列，发现库里已经与界面上的行不同才重读任务台与
    /// 日志（另一个进程写的任务、被删的行）。工作结束（或代号变了）就退出。
    pub(crate) fn ensure_task_poll(&mut self, cx: &mut Context<Self>) {
        if self.task_runtime.polling {
            return;
        }
        self.task_runtime.polling = true;
        self.task_runtime.poll_generation = self.task_runtime.poll_generation.wrapping_add(1);
        let generation = self.task_runtime.poll_generation;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(TASK_POLL_INTERVAL).await;
                let Some(shell) = this.upgrade() else {
                    break;
                };
                let keep_going = shell.update(cx, |this, cx| {
                    if !this.task_runtime.polling || this.task_runtime.poll_generation != generation
                    {
                        return false;
                    }
                    if this.selected_task_status_changed() {
                        let _ = this.reload_console();
                        this.refresh_selected_events();
                        this.maybe_auto_translate_reasoning(cx);
                        cx.notify();
                    }
                    let live = this.has_live_task_work();
                    if !live {
                        this.task_runtime.polling = false;
                    }
                    live
                });
                if !keep_going {
                    break;
                }
            }
        })
        .detach();
    }

    /// 选中的任务在库里的状态是否已经与界面上的行不同（源每秒的 `get_task_status`）。
    fn selected_task_status_changed(&self) -> bool {
        let Some(task_id) = self.selected_task.as_deref() else {
            return false;
        };
        let Some(store) = &self.store else {
            return false;
        };
        match store.task_status(task_id) {
            Ok(Some(status)) => status_row_differs(self.selected_task_status(), Some(&status)),
            Ok(None) => status_row_differs(self.selected_task_status(), None),
            Err(_) => false,
        }
    }

    /// 运行中刷新只在事件总数增长时按 `events_next_offset` 增量读下一页并追加
    /// （ADR-273，源 live 流到达时的 `loadEvents(taskId, false)`），不重置滚动位置，
    /// 也不收起已经展开的事件明细；没有新事件时只更新总数，不替用户翻页。
    pub(crate) fn refresh_selected_events(&mut self) {
        let Some(task_id) = self.selected_task.clone() else {
            return;
        };
        let Some(store) = &self.store else {
            return;
        };
        let total = store.event_count(&task_id).unwrap_or(self.events_total);
        if total > self.events_total {
            self.append_events_page(&task_id);
        } else {
            self.events_total = total;
            self.events_has_more = self.events_next_offset < total;
        }
        self.refresh_task_detail();
    }
}
