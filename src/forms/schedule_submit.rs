//! 定时任务表单的写操作：取消、编辑回填、提交、启停与删除。

use crate::*;

impl Shell {
    /// 取消 / 点遮罩：只收层，什么都不写。
    pub(crate) fn cancel_schedule_form(&mut self) {
        self.schedule_form_open = false;
        self.schedule_editing = None;
        self.schedule_write_error = None;
    }

    /// Load a stored schedule into the form.
    ///
    /// The fields come from what the page already loaded, cron included — an
    /// operator editing a task should see the row as stored, not a normalised version
    /// of it. A hand-edited cron that never passed through the form is exactly the case
    /// worth being able to see.
    ///
    /// Filling an input needs the window (the text system lives there), so the callers
    /// pass it down instead of reaching for a `WeakEntity` that has no window.
    pub(crate) fn open_schedule_editor(
        &mut self,
        schedule_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let schedule = self
            .data
            .schedules
            .iter()
            .find(|schedule| schedule.schedule_id == schedule_id)
            .cloned();
        let Some(schedule) = schedule else {
            self.schedule_write_error = Some("Scheduled task not found.".to_string());
            return;
        };
        self.schedule_form_open = true;
        self.schedule_editing = Some(schedule_id);
        self.schedule_write_error = None;
        self.schedule_delete_pending = None;
        self.schedule_view = None;
        self.schedule_prompt_input.update(cx, |state, cx| {
            state.set_value(schedule.prompt.clone(), window, cx)
        });
        self.schedule_cron_input.update(cx, |state, cx| {
            state.set_value(schedule.cron.clone(), window, cx)
        });
        self.schedule_name_input.update(cx, |state, cx| {
            state.set_value(schedule.name.clone(), window, cx)
        });
        self.schedule_agent_choice = if schedule.agent_id.is_empty() {
            None
        } else {
            Some(schedule.agent_id.clone())
        };
        // 周期任务把单次输入留空：切到「仅一次」时再从当前 cron 预填；已存的一次性
        // 任务则把它的下一次触发还原成日期时间，编辑时不用重抄 cron。
        let once_at = if schedule.recurring {
            String::new()
        } else {
            once_at_from_cron(&schedule.cron, Local::now().naive_local()).unwrap_or_default()
        };
        self.schedule_once_input
            .update(cx, |state, cx| state.set_value(once_at, window, cx));
        // The model and workspace bindings are ids, so they are restored as choices
        // rather than as text: a wrong id would silently fall back to the default on
        // save, and an empty `permission_mode` means "follow the global setting", not
        // "ask". A legacy row with no model stays unselected; the form then asks for
        // one before it will save (ADR-331).
        self.schedule_model_choice = required_schedule_model(schedule.model_id.as_deref());
        self.schedule_workspace_choice = schedule.workspace_id.clone();
        self.schedule_permission_choice = if schedule.permission_mode.is_empty() {
            None
        } else {
            Some(schedule.permission_mode.clone())
        };
        self.schedule_recurring = schedule.recurring;
    }

    /// 从周期切到「仅一次」时，用当前 crontab 的下一次触发预填运行时间；已经填过
    /// 的单次时间不覆盖，来回切换不会丢掉用户输入。
    pub(crate) fn prefill_schedule_once(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.schedule_once_input.read(cx).value().trim().is_empty() {
            return;
        }
        let cron = self.schedule_cron_input.read(cx).value().to_string();
        if let Some(once_at) = once_at_from_cron(&cron, Local::now().naive_local()) {
            self.schedule_once_input
                .update(cx, |state, cx| state.set_value(once_at, window, cx));
        }
    }

    /// Empty the form and point it at "new".
    ///
    /// The header button and a cancel both land here: the next "新建" must not start
    /// from the last task's text, which would look like an edit and quietly create a
    /// second copy of it.
    pub(crate) fn reset_schedule_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.schedule_form_open = true;
        self.schedule_editing = None;
        self.schedule_write_error = None;
        self.schedule_delete_pending = None;
        self.schedule_view = None;
        self.schedule_prompt_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.schedule_cron_input
            .update(cx, |state, cx| state.set_value(DEFAULT_CRON, window, cx));
        self.schedule_once_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.schedule_name_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.schedule_agent_choice = None;
        // 模型必填，但新建时不替用户预选：让必填占位与提交校验一起把选择交给操作者。
        self.schedule_model_choice = None;
        self.schedule_workspace_choice = None;
        self.schedule_permission_choice = None;
        self.schedule_recurring = true;
    }

    /// Read the form, apply the source form's own checks, then write.
    ///
    /// Creating and editing share the fields, so they share this function; only the
    /// checker differs (`check_schedule_create` turns a blank form into a draft,
    /// `check_schedule_update` patches a stored row). The blank cron / prompt and
    /// overlong prompt are rejected here with the same translated sentences the
    /// source form uses; the rest (bad cron, unknown agent and so on) still comes
    /// back as the route's own sentence. The one desktop-only rule is the required
    /// model: the route still accepts `None`, so the window refuses to send it
    /// (ADR-331).
    ///
    /// On success the form closes but keeps its text: reopening it with the last draft is
    /// more useful than an empty form, and the closed panel is the signal that it stored.
    pub(crate) fn submit_schedule(&mut self, cx: &mut Context<Self>) {
        self.schedule_write_error = None;
        let text = |input: &Entity<InputState>| input.read(cx).value().to_string();
        let prompt = self
            .schedule_prompt_input
            .read(cx)
            .value()
            .trim()
            .to_string();
        let recurring = self.schedule_recurring;
        let cron_text = text(&self.schedule_cron_input);
        if recurring && normalize_cron(&cron_text).is_empty() {
            self.schedule_write_error = Some(tr(self.lang, "scheduleFormCronRequired").to_string());
            return;
        }
        let cron = match submitted_cron(
            recurring,
            &cron_text,
            &text(&self.schedule_once_input),
            Local::now().naive_local(),
        ) {
            Ok(cron) => cron,
            Err(error) => {
                self.schedule_write_error = Some(tr(self.lang, error.message_key()).to_string());
                return;
            }
        };
        if prompt.is_empty() {
            self.schedule_write_error =
                Some(tr(self.lang, "scheduleFormPromptRequired").to_string());
            return;
        }
        let prompt_chars = schedule_prompt_chars(&prompt);
        if schedule_prompt_too_long(&prompt) {
            self.schedule_write_error = Some(format!(
                "{} ({}/{})",
                tr(self.lang, "scheduleFormPromptTooLong"),
                prompt_chars,
                dao_rs::MAX_SCHEDULE_PROMPT_CHARS
            ));
            return;
        }
        let name = text(&self.schedule_name_input);
        // 显式选择优先，否则取列表第一个；列表为空时提交空串，交给后端的
        // `check_agent` 按 `build` 兜底（与旧文本框留空时一致）。
        let agent_id =
            effective_schedule_agent(self.schedule_agent_choice.as_deref(), &self.data.agents)
                .unwrap_or_default();
        // Copied out before the store borrow: `check_schedule_*` needs `&self.store`,
        // and holding `&self.schedule_model_choice` across it would borrow the whole
        // shell twice.
        let Some(model_id) = required_schedule_model(self.schedule_model_choice.as_deref()) else {
            self.schedule_write_error = Some(tr(self.lang, "guiScheduleModelRequired").to_string());
            return;
        };
        let workspace_id = self.schedule_workspace_choice.clone();
        let permission_mode = self.schedule_permission_choice.clone();

        let editing = self.schedule_editing.clone();
        let written = {
            let Some(store) = &self.store else {
                return;
            };
            match editing {
                None => match store.check_schedule_create(dao_rs::ScheduleInput {
                    name,
                    cron,
                    prompt,
                    agent_id: Some(agent_id),
                    model_id: Some(model_id),
                    workspace_id,
                    permission_mode,
                    enabled: true,
                    recurring,
                }) {
                    Ok(draft) => store.create_schedule(&draft).map(Some),
                    Err(error) => {
                        self.schedule_write_error = Some(error.detail());
                        return;
                    }
                },
                Some(schedule_id) => {
                    // The row comes from what the page loaded, not a fresh read: the
                    // checker wants the *current* prompt (a blank name is derived from
                    // it) and the current agent (a repeated field keeps it), and the
                    // loaded list is exactly that.
                    let current = self
                        .data
                        .schedules
                        .iter()
                        .find(|schedule| schedule.schedule_id == schedule_id)
                        .cloned();
                    let Some(current) = current else {
                        self.schedule_write_error = Some("Scheduled task not found.".to_string());
                        return;
                    };
                    let patch = schedule_form_patch(
                        name,
                        cron,
                        prompt,
                        agent_id,
                        model_id,
                        workspace_id,
                        // The checker wants `""` for "follow the global mode", which is
                        // also what the column stores; an `Option` here would make the
                        // page's "跟随全局" and the row's empty string two spellings of
                        // one thing, one of which nobody could write.
                        permission_mode.unwrap_or_default(),
                        recurring,
                    );
                    match store.check_schedule_update(&current, patch) {
                        Ok(checked) => store.update_schedule(&schedule_id, &checked),
                        Err(error) => {
                            self.schedule_write_error = Some(error.detail());
                            return;
                        }
                    }
                }
            }
        };
        match written {
            Err(error) => {
                self.schedule_write_error =
                    Some(trf(self.lang, "guiWriteFailed", &[&error.to_string()]))
            }
            Ok(None) => self.schedule_write_error = Some("Scheduled task not found.".to_string()),
            Ok(Some(schedule)) => {
                self.schedule_form_open = false;
                self.schedule_editing = None;
                self.schedule_delete_pending = None;
                self.selected_schedule = Some(schedule.schedule_id);
                if let Err(error) = self.reload_schedules() {
                    self.schedule_write_error = Some(error);
                }
            }
        }
    }

    /// The pause switch. One row, one column; the page then re-reads.
    pub(crate) fn set_schedule_enabled(&mut self, schedule_id: String, enabled: bool) {
        self.schedule_write_error = None;
        let result = self
            .store
            .as_ref()
            .map(|store| store.set_schedule_enabled(&schedule_id, enabled));
        match result {
            None => {}
            Some(Err(error)) => {
                self.schedule_write_error =
                    Some(trf(self.lang, "guiWriteFailed", &[&error.to_string()]))
            }
            Some(Ok(false)) => {
                self.schedule_write_error = Some("Scheduled task not found.".to_string())
            }
            Some(Ok(true)) => {
                if let Err(error) = self.reload_schedules() {
                    self.schedule_write_error = Some(error);
                }
            }
        }
    }

    /// 点「删除」：不写库，只把这一行挂到确认层上。
    pub(crate) fn open_schedule_delete(&mut self, schedule_id: String) {
        self.schedule_write_error = None;
        self.schedule_view = None;
        self.schedule_delete_pending = Some(schedule_id);
    }

    /// 取消 / 点遮罩：确认层收起，什么都不做。
    pub(crate) fn cancel_schedule_delete(&mut self) {
        self.schedule_delete_pending = None;
    }

    /// 确认：按 `schedule_delete_pending` 里那个 id 落库。
    pub(crate) fn confirm_schedule_delete(&mut self) {
        let Some(schedule_id) = self.schedule_delete_pending.take() else {
            return;
        };
        self.schedule_write_error = None;
        let result = self
            .store
            .as_ref()
            .map(|store| store.delete_schedule(&schedule_id));
        match result {
            None => {}
            Some(Err(error)) => {
                self.schedule_write_error =
                    Some(trf(self.lang, "guiDeleteFailed", &[&error.to_string()]))
            }
            Some(Ok(false)) => {
                self.schedule_write_error = Some("Scheduled task not found.".to_string())
            }
            Some(Ok(true)) => {
                if let Err(error) = self.reload_schedules() {
                    self.schedule_write_error = Some(error);
                }
            }
        }
    }
}
