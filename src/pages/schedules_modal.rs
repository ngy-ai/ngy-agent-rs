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
                            .child(self.schedule_form(theme, weak, cron_value, once_value)),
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
}
