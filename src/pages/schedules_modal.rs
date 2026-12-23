//! 定时任务页的表单与删除确认模态层。
//!
//! 形状照工作区页（ADR-082/083）：挂在窗口根上，卡片自己 `occlude`，遮罩是它的
//! 兄弟节点、画在下面，点遮罩即收起。表单内容在 `forms/schedule.rs`。

use crate::*;

impl Shell {
    /// 新建 / 编辑定时任务的模态层。
    pub(crate) fn schedule_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let cron_value = self.schedule_cron_input.read(cx).value().to_string();
        let once_value = self.schedule_once_input.read(cx).value().to_string();
        let prompt_chars = schedule_prompt_chars(&self.schedule_prompt_input.read(cx).value());
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let dismiss_target = weak.clone();
        div()
            .id("schedule-modal")
            .absolute()
            .inset_0()
            .occlude()
            .child(
                div()
                    .id("schedule-modal-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(theme.overlay)
                    .on_any_mouse_down(move |_, _, app| {
                        let _ = dismiss_target.update(app, |this, cx| {
                            this.cancel_schedule_form();
                            cx.notify();
                        });
                    }),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .id("schedule-modal-card")
                            .occlude()
                            .w(px(SCHEDULE_MODAL_WIDTH))
                            .max_h_full()
                            .overflow_y_scroll()
                            .p_4()
                            .rounded_lg()
                            .border_1()
                            .border_color(theme.border)
                            .bg(theme.background)
                            .child(self.schedule_form(
                                theme,
                                weak,
                                cron_value,
                                once_value,
                                prompt_chars,
                            )),
                    ),
            )
            .into_any_element()
    }

    /// 删除确认的模态层：遮罩点一下就收，确认才落库。
    pub(crate) fn schedule_delete_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        if self.schedule_delete_pending.is_none() {
            return div().into_any_element();
        }
        let dismiss_target = weak.clone();
        let cancel_target = weak.clone();
        let confirm_target = weak;
        div()
            .id("schedule-delete-modal")
            .absolute()
            .inset_0()
            .occlude()
            .child(
                div()
                    .id("schedule-delete-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(theme.overlay)
                    .on_any_mouse_down(move |_, _, app| {
                        let _ = dismiss_target.update(app, |this, cx| {
                            this.cancel_schedule_delete();
                            cx.notify();
                        });
                    }),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        v_flex()
                            .id("schedule-delete-card")
                            .occlude()
                            .w(px(SCHEDULE_CONFIRM_WIDTH))
                            .gap_3()
                            .p_4()
                            .rounded_lg()
                            .border_1()
                            .border_color(theme.border)
                            .bg(theme.background)
                            .child(
                                div()
                                    .text_sm()
                                    .child(tr(self.lang, "scheduleDeleteConfirm")),
                            )
                            .child(
                                h_flex()
                                    .gap_2()
                                    .justify_end()
                                    .child(
                                        action_button(
                                            theme,
                                            tr(self.lang, "modelFormCancel"),
                                            false,
                                        )
                                        .id("cancel-schedule-delete")
                                        .click(
                                            theme,
                                            move |_, _, app| {
                                                let _ = cancel_target.update(app, |this, cx| {
                                                    this.cancel_schedule_delete();
                                                    cx.notify();
                                                });
                                            },
                                        ),
                                    )
                                    .child(
                                        action_button(
                                            theme,
                                            tr(self.lang, "guiConfirmDelete"),
                                            true,
                                        )
                                        .id("confirm-schedule-delete")
                                        .click(
                                            theme,
                                            move |_, _, app| {
                                                let _ = confirm_target.update(app, |this, cx| {
                                                    this.confirm_schedule_delete();
                                                    cx.notify();
                                                });
                                            },
                                        ),
                                    ),
                            ),
                    ),
            )
            .into_any_element()
    }

    /// 查看定时任务的只读模态层：定义、运行状态、绑定的智能体 / 模型 / 工作区、
    /// 完整提示词与时间。
    ///
    /// 形状照同页的表单 / 删除确认层：挂在窗口根上，遮罩可点即收，卡片自己
    /// `occlude`。内容抄的是点「查看」那一刻的快照。
    pub(crate) fn schedule_view_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let Some(schedule) = &self.schedule_view else {
            return div().into_any_element();
        };
        let weak: WeakEntity<Self> = cx.weak_entity();
        let dismiss_target = weak.clone();
        let close_target = weak;
        let status = if schedule.enabled {
            tr(self.lang, "scheduleEnabledOn")
        } else {
            tr(self.lang, "scheduleEnabledOff")
        };
        let repeat = if schedule.recurring {
            tr(self.lang, "scheduleFormRecurring")
        } else {
            tr(self.lang, "guiOnce")
        };
        let next_run = next_run_label(schedule, self.lang);
        let last_run = schedule
            .last_run_at
            .as_deref()
            .map(view_time)
            .unwrap_or_else(|| tr(self.lang, "scheduleNever").to_string());
        let basic = v_flex()
            .w_full()
            .gap_2()
            .child(view_section(theme, tr(self.lang, "taskDetailBasic")))
            .child(detail_row(
                theme,
                tr(self.lang, "modelListName"),
                view_value(&schedule.name),
            ))
            .child(detail_row(
                theme,
                tr(self.lang, "guiScheduleId"),
                view_mono_value(theme, &schedule.schedule_id),
            ))
            .child(detail_row(
                theme,
                tr(self.lang, "scheduleRunsStatus"),
                view_value(status),
            ))
            .child(detail_row(
                theme,
                tr(self.lang, "guiRepeat"),
                view_value(repeat),
            ))
            .child(detail_row(
                theme,
                tr(self.lang, "scheduleFormCron"),
                view_mono_value(theme, &schedule.cron),
            ))
            .child(detail_row(
                theme,
                tr(self.lang, "scheduleNextRun"),
                view_value(&next_run),
            ))
            .child(detail_row(
                theme,
                tr(self.lang, "scheduleLastRun"),
                view_value(&last_run),
            ));
        let config = v_flex()
            .w_full()
            .gap_2()
            .child(view_section(theme, tr(self.lang, "guiScheduleConfig")))
            .child(detail_row(
                theme,
                tr(self.lang, "scheduleFormAgent"),
                view_value(&schedule_agent_display(
                    &self.data.agents,
                    &schedule.agent_id,
                    self.lang,
                )),
            ))
            .child(detail_row(
                theme,
                tr(self.lang, "scheduleFormModel"),
                view_value(&schedule_model_display(
                    &self.data.models,
                    schedule.model_id.as_deref(),
                    self.lang,
                )),
            ))
            .child(detail_row(
                theme,
                tr(self.lang, "scheduleFormWorkspace"),
                view_value(&schedule_workspace_display(
                    &self.data.workspaces,
                    schedule.workspace_id.as_deref(),
                    self.lang,
                )),
            ))
            .child(detail_row(
                theme,
                tr(self.lang, "scheduleFormPermission"),
                view_value(&schedule_permission_display(
                    &schedule.permission_mode,
                    self.lang,
                )),
            ));
        let prompt = v_flex()
            .w_full()
            .gap_2()
            .child(view_section(theme, tr(self.lang, "taskDetailPrompt")))
            .child(view_text_block(theme, &schedule.prompt));
        let timestamps = v_flex()
            .w_full()
            .gap_2()
            .child(view_section(theme, tr(self.lang, "guiTimestamps")))
            .child(detail_row(
                theme,
                tr(self.lang, "taskListColumnCreated"),
                view_value(&view_time(&schedule.created_at)),
            ))
            .child(detail_row(
                theme,
                tr(self.lang, "memoryListUpdated"),
                view_value(&view_time(&schedule.updated_at)),
            ));
        let title = schedule_name(schedule, self.lang);
        let card = v_flex()
            .id("schedule-view-card")
            .occlude()
            .w(px(SCHEDULE_VIEW_WIDTH))
            .max_h_full()
            .overflow_y_scroll()
            .p_4()
            .rounded_lg()
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .pb_3()
                    .border_b_1()
                    .border_color(theme.border)
                    .child(
                        v_flex()
                            .gap_1()
                            .min_w(px(0.))
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .whitespace_normal()
                                    .child(title),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(tr(self.lang, "guiScheduleViewHint")),
                            ),
                    )
                    .child(
                        action_button(theme, tr(self.lang, "dialogClose"), false)
                            .id("close-schedule-view")
                            .click(theme, move |_, _, app| {
                                let _ = close_target.update(app, |this, cx| {
                                    this.cancel_schedule_view();
                                    cx.notify();
                                });
                            }),
                    ),
            )
            .child(
                v_flex()
                    .w_full()
                    .gap_4()
                    .pt_4()
                    .child(basic)
                    .child(config)
                    .child(prompt)
                    .child(timestamps),
            );
        div()
            .id("schedule-view-modal")
            .absolute()
            .inset_0()
            .occlude()
            .child(
                div()
                    .id("schedule-view-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(theme.overlay)
                    .on_any_mouse_down(move |_, _, app| {
                        let _ = dismiss_target.update(app, |this, cx| {
                            this.cancel_schedule_view();
                            cx.notify();
                        });
                    }),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .p_4()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(card),
            )
            .into_any_element()
    }

    /// 点「查看」：把这一行抄进只读模态层；找不到就什么都不开。
    pub(crate) fn open_schedule_view(&mut self, schedule_id: &str) {
        let Some(schedule) = schedule_view_snapshot(&self.data.schedules, schedule_id) else {
            return;
        };
        self.schedule_form_open = false;
        self.schedule_editing = None;
        self.schedule_delete_pending = None;
        self.schedule_write_error = None;
        self.schedule_view = Some(schedule);
    }

    /// 关闭查看层 / 点遮罩：只收层，不写库。
    pub(crate) fn cancel_schedule_view(&mut self) {
        self.schedule_view = None;
    }
}

/// 打开查看层前先抄下这一行：之后列表刷新不会换掉层里的内容。
pub(crate) fn schedule_view_snapshot(
    schedules: &[Schedule],
    schedule_id: &str,
) -> Option<Schedule> {
    schedules
        .iter()
        .find(|schedule| schedule.schedule_id == schedule_id)
        .cloned()
}

/// 智能体下拉的同一套叫法：内置走翻译，自定义用名字，找不到退回 id。
pub(crate) fn schedule_agent_display(agents: &[Agent], agent_id: &str, lang: Lang) -> String {
    let id = agent_id.trim();
    if id.is_empty() {
        return "-".to_string();
    }
    schedule_agent_options(agents, lang)
        .into_iter()
        .find(|(candidate, _)| candidate.as_deref() == Some(id))
        .map(|(_, label)| label)
        .unwrap_or_else(|| id.to_string())
}

/// 模型显示名；没有绑定模型时沿用表单的「跟随 provider 默认」。
pub(crate) fn schedule_model_display(
    models: &[Model],
    model_id: Option<&str>,
    lang: Lang,
) -> String {
    match model_id.map(str::trim).filter(|id| !id.is_empty()) {
        None => tr(lang, "scheduleFormModelDefault").to_string(),
        Some(id) => models
            .iter()
            .find(|model| model.model_id == id)
            .map(|model| {
                if model.name.trim().is_empty() {
                    model.model_id.clone()
                } else {
                    model.name.clone()
                }
            })
            .unwrap_or_else(|| id.to_string()),
    }
}

/// 工作区显示名；未绑定工作区时写「不指定工作区」。
pub(crate) fn schedule_workspace_display(
    workspaces: &[Workspace],
    workspace_id: Option<&str>,
    lang: Lang,
) -> String {
    match workspace_id.map(str::trim).filter(|id| !id.is_empty()) {
        None => tr(lang, "scheduleFormWorkspaceNone").to_string(),
        Some(id) => workspaces
            .iter()
            .find(|workspace| workspace.workspace_id == id)
            .map(|workspace| {
                if workspace.name.trim().is_empty() {
                    workspace.workspace_id.clone()
                } else {
                    workspace.name.clone()
                }
            })
            .unwrap_or_else(|| id.to_string()),
    }
}

/// 空串是「跟随全局设置」，其余走页面已有的权限模式翻译。
pub(crate) fn schedule_permission_display(mode: &str, lang: Lang) -> String {
    let mode = mode.trim();
    if mode.is_empty() {
        tr(lang, "scheduleFormPermissionGlobal").to_string()
    } else {
        permission_mode_label(mode, lang)
    }
}
