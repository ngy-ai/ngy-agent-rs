//! The scheduled-task form: create and edit share one sheet, and the blocker
//! line explains what would stop a run before anyone presses it.
//!
//! An edit sends every field the form shows; only `enabled` stays `Unset` because
//! pausing is a card button. The model is required, so the patch always binds one
//! (ADR-331).

use gpui_kit::component::Disableable as _;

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

/// 提示词按源表单的口径计数：先 trim，再按 Unicode 字符数算，和后端
/// `check_prompt` 用同一个长度；只用于界面提前提示与禁用提交。
pub(crate) fn schedule_prompt_chars(prompt: &str) -> usize {
    prompt.trim().chars().count()
}

pub(crate) fn schedule_prompt_too_long(prompt: &str) -> bool {
    schedule_prompt_chars(prompt) > dao_rs::MAX_SCHEDULE_PROMPT_CHARS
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
        prompt_chars: usize,
    ) -> AnyElement {
        let submit_target = weak.clone();
        let cancel_target = weak.clone();
        let prompt_too_long = prompt_chars > dao_rs::MAX_SCHEDULE_PROMPT_CHARS;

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
                    .child(Textarea::new(&self.schedule_prompt_input).h(px(88.)))
                    .when(prompt_too_long, |this| {
                        this.child(div().text_xs().text_color(theme.red).child(format!(
                            "{} ({}/{})",
                            tr(self.lang, "scheduleFormPromptTooLong"),
                            prompt_chars,
                            dao_rs::MAX_SCHEDULE_PROMPT_CHARS
                        )))
                    }),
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
                        if self.data.models.is_empty() && self.schedule_model_choice.is_none() {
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
                    Button::new("submit-schedule")
                        .primary()
                        .compact()
                        .text_xs()
                        .label(submit_label)
                        .disabled(prompt_too_long)
                        .on_click(move |_, _, app| {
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
}
