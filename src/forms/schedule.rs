//! The scheduled-task form: create and edit share one sheet, and the blocker
//! line explains what would stop a run before anyone presses it.
//!
//! An edit sends every field the form shows; only `enabled` stays `Unset` because
//! pausing is a card button. The model is required, so the patch always binds one
//! (ADR-331).

use crate::*;

/// The refusal each schedule's manual trigger would carry, keyed by id.
///
/// `plan_manual_run` answers three things and only one of them belongs on a card: a
/// `Skipped` plan is a run in flight (the card already says "运行中"), and `Ready`
/// is a schedule with nothing to warn about. What is left is the sentence a
/// `failed` run row would hold — the one an operator would otherwise read only
/// after an unattended fire.
pub(crate) fn schedule_blockers(
    store: &dao_rs::Store,
    schedules: &[Schedule],
    lang: Lang,
) -> Result<HashMap<String, String>, String> {
    let mut blockers = HashMap::new();
    for schedule in schedules {
        let plan = store
            .plan_manual_run(schedule)
            .map_err(|error| trf(lang, "guiLoadScheduleBlockersFailed", &[&error.to_string()]))?;
        if let Some(error) = plan.blocker() {
            blockers.insert(schedule.schedule_id.clone(), error.to_string());
        }
    }
    Ok(blockers)
}

/// `agentDisplayName` from the source form: a built-in agent shows its translated
/// mode label, a custom agent its name, and a nameless row falls back to its id.
fn schedule_agent_label(agent: &Agent, lang: Lang) -> String {
    if agent.is_builtin {
        match agent.agent_id.as_str() {
            "build" => return tr(lang, "modeBuild").to_string(),
            "ask" => return tr(lang, "modeAsk").to_string(),
            "plan" => return tr(lang, "modePlan").to_string(),
            _ => {}
        }
    }
    if agent.name.is_empty() {
        agent.agent_id.clone()
    } else {
        agent.name.clone()
    }
}

/// The agent dropdown's options: every stored agent in list order, labelled the
/// same way the task list names agents.
pub(crate) fn schedule_agent_options(
    agents: &[Agent],
    lang: Lang,
) -> Vec<(Option<String>, String)> {
    agents
        .iter()
        .map(|agent| {
            (
                Some(agent.agent_id.clone()),
                schedule_agent_label(agent, lang),
            )
        })
        .collect()
}

/// The agent the form will save: an explicit pick, otherwise the first stored
/// agent (the source's `effectiveAgentId`). `None` leaves the id blank so the
/// backend applies its own `build` fallback.
pub(crate) fn effective_schedule_agent(choice: Option<&str>, agents: &[Agent]) -> Option<String> {
    choice
        .map(str::to_string)
        .or_else(|| agents.first().map(|agent| agent.agent_id.clone()))
}

/// The model dropdown's options: every stored model in list order, labelled by
/// name (falling back to its id when nameless). There is deliberately no
/// "follow the provider default" entry: a scheduled task must pin a model
/// (ADR-331).
pub(crate) fn schedule_model_options(models: &[Model]) -> Vec<(Option<String>, String)> {
    models
        .iter()
        .filter(|model| !model.model_id.trim().is_empty())
        .map(|model| {
            (
                Some(model.model_id.clone()),
                if model.name.is_empty() {
                    model.model_id.clone()
                } else {
                    model.name.clone()
                },
            )
        })
        .collect()
}

/// The model the form will save: a non-blank explicit choice. `None` blocks the
/// submit and shows the required-model sentence.
pub(crate) fn required_schedule_model(choice: Option<&str>) -> Option<String> {
    choice
        .map(str::trim)
        .filter(|model_id| !model_id.is_empty())
        .map(str::to_string)
}

impl Shell {
    /// The new-schedule form.
    ///
    /// The same fields the route checks, grouped so "重复" and its timing sit together:
    /// periodic shows the crontab editor directly underneath, one-shot shows a local
    /// run time instead. The name stays optional — leaving it empty derives a label
    /// from the prompt, which is what an operator expects when they skip it. The model
    /// is required: the dropdown has no "provider default" row (ADR-331).
    pub(crate) fn schedule_form(
        &self,
        theme: &Theme,
        weak: WeakEntity<Self>,
        cron_value: String,
        once_value: String,
    ) -> AnyElement {
        let submit_target = weak.clone();
        let cancel_target = weak.clone();

        let editing = self.schedule_editing.as_deref();
        let title = match editing {
            None => tr(self.lang, "scheduleFormCreateTitle").to_string(),
            Some(id) => self
                .data
                .schedules
                .iter()
                .find(|schedule| schedule.schedule_id == id)
                .map(|schedule| {
                    if schedule.name.is_empty() {
                        trf(
                            self.lang,
                            "guiEditingName",
                            &[tr(self.lang, "scheduleUnnamed")],
                        )
                    } else {
                        trf(self.lang, "guiEditingName", &[&schedule.name])
                    }
                })
                .unwrap_or_else(|| tr(self.lang, "scheduleFormEditTitle").to_string()),
        };
        let submit_label = if editing.is_some() {
            tr(self.lang, "scheduleFormSave")
        } else {
            tr(self.lang, "guiCreate")
        };

        // A model or workspace with no name is shown by its id: an unnamed row is a
        // hand-edited one, and a blank chip would be unclickable in practice. The
        // model list has no "provider default" row: the field is required (ADR-331).
        let model_options = schedule_model_options(&self.data.models);
        let workspace_options: Vec<(Option<String>, String)> =
            std::iter::once((None, tr(self.lang, "scheduleFormWorkspaceNone").to_string()))
                .chain(self.data.workspaces.iter().map(|workspace| {
                    (
                        Some(workspace.workspace_id.clone()),
                        if workspace.name.is_empty() {
                            workspace.workspace_id.clone()
                        } else {
                            workspace.name.clone()
                        },
                    )
                }))
                .collect();
        let permission_options: Vec<(Option<String>, String)> = vec![
            (
                None,
                tr(self.lang, "scheduleFormPermissionGlobal").to_string(),
            ),
            (
                Some("ask".to_string()),
                tr(self.lang, "permissionModeAsk").to_string(),
            ),
            (
                Some("auto_approve".to_string()),
                tr(self.lang, "permissionModeAuto").to_string(),
            ),
            (
                Some("deny_all".to_string()),
                tr(self.lang, "permissionModeDenyAll").to_string(),
            ),
        ];
        // `"period"` is not an id, it is this row's word for "the bool is true"; the
        // mapping happens in `schedule_choice_row`.
        let repeat_options: Vec<(Option<String>, String)> = vec![
            (
                Some("period".to_string()),
                tr(self.lang, "scheduleFormRecurring").to_string(),
            ),
            (None, tr(self.lang, "guiOnce").to_string()),
        ];
        let repeat_current = if self.schedule_recurring {
            Some("period")
        } else {
            None
        };
        let agent_options = schedule_agent_options(&self.data.agents, self.lang);
        let effective_agent =
            effective_schedule_agent(self.schedule_agent_choice.as_deref(), &self.data.agents);

        let mut form = v_flex()
            .gap_3()
            .child(div().text_sm().child(title))
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(tr(self.lang, "guiNameOptional")),
                    )
                    .child(Input::new(&self.schedule_name_input).cleanable(true)),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(tr(self.lang, "guiSchedulePromptPlaceholderRequired")),
                    )
                    .child(Textarea::new(&self.schedule_prompt_input).h(px(88.))),
            )
            .child(
                h_flex()
                    .gap_4()
                    .child(div().flex_1().child(schedule_choice_row(
                        theme,
                        "schedule-agent",
                        tr(self.lang, "taskFormAgent"),
                        "",
                        ScheduleChoice::Agent,
                        effective_agent.as_deref(),
                        &agent_options,
                        weak.clone(),
                    )))
                    .child(div().flex_1().child(
                        if self.data.models.is_empty()
                            && self.schedule_model_choice.is_none()
                        {
                            v_flex()
                                .gap_1()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(theme.muted_foreground)
                                        .child(tr(self.lang, "guiModelRequired")),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(theme.red)
                                        .child(tr(self.lang, "guiScheduleNoModels")),
                                )
                                .into_any_element()
                        } else {
                            schedule_choice_row(
                                theme,
                                "schedule-model",
                                tr(self.lang, "guiModelRequired"),
                                tr(self.lang, "guiPickModel"),
                                ScheduleChoice::Model,
                                self.schedule_model_choice.as_deref(),
                                &model_options,
                                weak.clone(),
                            )
                        },
                    )),
            )
            .child(
                h_flex()
                    .gap_4()
                    .child(div().flex_1().child(schedule_choice_row(
                        theme,
                        "schedule-workspace",
                        tr(self.lang, "guiWorkspaceOptional"),
                        tr(self.lang, "scheduleFormWorkspaceNone"),
                        ScheduleChoice::Workspace,
                        self.schedule_workspace_choice.as_deref(),
                        &workspace_options,
                        weak.clone(),
                    )))
                    .child(div().flex_1().child(schedule_choice_row(
                        theme,
                        "schedule-permission",
                        tr(self.lang, "guiPermissionMode"),
                        tr(self.lang, "scheduleFormPermissionGlobal"),
                        ScheduleChoice::Permission,
                        self.schedule_permission_choice.as_deref(),
                        &permission_options,
                        weak.clone(),
                    ))),
            );
        let mut repeat_group = v_flex().gap_2().child(schedule_choice_row(
            theme,
            "schedule-recurring",
            tr(self.lang, "guiRepeat"),
            tr(self.lang, "guiOnce"),
            ScheduleChoice::Recurring,
            repeat_current,
            &repeat_options,
            weak.clone(),
        ));
        if self.schedule_recurring {
            repeat_group = repeat_group.child(cron_editor(
                theme,
                self.lang,
                &self.schedule_cron_input,
                &cron_value,
                weak.clone(),
            ));
        } else {
            repeat_group = repeat_group.child(once_editor(
                theme,
                self.lang,
                &self.schedule_once_input,
                &once_value,
                Local::now().naive_local(),
            ));
        }
        form = form.child(repeat_group);
        if let Some(error) = &self.schedule_write_error {
            form = form.child(div().text_xs().text_color(theme.red).child(error.clone()));
        }
        form.child(
            h_flex()
                .gap_2()
                .child(
                    action_button(theme, submit_label, false)
                        .id("submit-schedule")
                        .click(theme, move |_, _, app| {
                            let _ = submit_target.update(app, |this, cx| {
                                this.submit_schedule(cx);
                                cx.notify();
                            });
                        }),
                )
                .child(
                    action_button(theme, tr(self.lang, "modelFormCancel"), false)
                        .id("cancel-schedule")
                        .click(theme, move |_, _, app| {
                            let _ = cancel_target.update(app, |this, cx| {
                                this.cancel_schedule_form();
                                cx.notify();
                            });
                        }),
                ),
        )
        .into_any_element()
    }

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

    /// Read the form, let the ported checker decide, then write.
    ///
    /// Creating and editing share the fields, so they share this function; only the
    /// checker differs (`check_schedule_create` turns a blank form into a draft,
    /// `check_schedule_update` patches a stored row). The window still re-implements no
    /// rule — an empty prompt, a bad cron and an unknown agent all come back as the
    /// route's own sentence. The one desktop-only rule is the required model: the
    /// route still accepts `None`, so the window refuses to send it (ADR-331).
    ///
    /// On success the form closes but keeps its text: reopening it with the last draft is
    /// more useful than an empty form, and the closed panel is the signal that it stored.
    pub(crate) fn submit_schedule(&mut self, cx: &mut Context<Self>) {
        self.schedule_write_error = None;
        let text = |input: &Entity<InputState>| input.read(cx).value().to_string();
        let prompt = self.schedule_prompt_input.read(cx).value().to_string();
        let recurring = self.schedule_recurring;
        let cron = match submitted_cron(
            recurring,
            &text(&self.schedule_cron_input),
            &text(&self.schedule_once_input),
            Local::now().naive_local(),
        ) {
            Ok(cron) => cron,
            Err(error) => {
                self.schedule_write_error = Some(tr(self.lang, error.message_key()).to_string());
                return;
            }
        };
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
            self.schedule_write_error =
                Some(tr(self.lang, "guiScheduleModelRequired").to_string());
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
