//! 记忆页的三层窗口级模态：新建/编辑表单、移除确认、记忆设置（ADR-084）。
//!
//! 形状是模型页 / 工作区页的（ADR-079/083）：层挂在**窗口根**上（页面自己的滚动容器
//! 会把 `absolute` 子元素裁在表格那一格），卡片自己 `occlude`，遮罩是卡片的**兄弟
//! 节点**、画在下面——点遮罩即收起，点卡片则断在卡片那一层。卡片必须 `occlude`：
//! 把卡片套进遮罩里，卡片上的每一次点击都会冒泡到「点遮罩」那个处理器，刚打开的表单
//! 会自己关掉。
//!
//! 三层互斥（开一个会收起另外两个），所以 `render` 里它们是三个独立的 `if`，顺序只
//! 决定万一同时开着谁在上面。

use crate::*;

impl Shell {
    /// 新建 / 编辑记忆的模态层。内容在 `forms/memory.rs::memory_form`。
    pub(crate) fn memories_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let dismiss_target = weak.clone();
        div()
            .id("memory-modal")
            .absolute()
            .inset_0()
            .occlude()
            .child(
                div()
                    .id("memory-modal-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(theme.overlay)
                    .on_any_mouse_down(move |_, _, app| {
                        let _ = dismiss_target.update(app, |this, cx| {
                            this.cancel_memory_form();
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
                            .id("memory-modal-card")
                            .occlude()
                            .w(px(MEMORY_MODAL_WIDTH))
                            .max_h_full()
                            .overflow_y_scroll()
                            .p_4()
                            .rounded_lg()
                            .border_1()
                            .border_color(theme.border)
                            .bg(theme.background)
                            .child(self.memory_form(theme, weak)),
                    ),
            )
            .into_any_element()
    }

    /// 移除确认的模态层：一个问句、两枚按钮。
    ///
    /// 单条与批量共用这一层，两层状态互斥，所以问句只会是其中之一：单条问「（名字）」，
    /// 批量念条数（`guiConfirmDeleteCount`）。单条那句带名字，是源 `window.confirm` 的
    /// 写法，也让「删的是哪一行」不必回头看。
    pub(crate) fn memories_delete_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let question = if let Some((_, name)) = &self.memory_delete_pending {
            format!("{} ({name})", tr(self.lang, "memoryDeleteConfirm"))
        } else if self.confirm_memory_batch {
            trf(
                self.lang,
                "guiConfirmDeleteCount",
                &[&self.memory_selected.len().to_string()],
            )
        } else {
            // `render` 只在两种状态之一为真时挂这一层；这里留一个空元素而不是 panic。
            return div().into_any_element();
        };
        let dismiss_target = weak.clone();
        let cancel_target = weak.clone();
        let confirm_target = weak;
        div()
            .id("memory-delete-modal")
            .absolute()
            .inset_0()
            .occlude()
            .child(
                div()
                    .id("memory-delete-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(theme.overlay)
                    .on_any_mouse_down(move |_, _, app| {
                        let _ = dismiss_target.update(app, |this, cx| {
                            this.cancel_memory_delete();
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
                            .id("memory-delete-card")
                            .occlude()
                            .w(px(MEMORY_CONFIRM_WIDTH))
                            .gap_3()
                            .p_4()
                            .rounded_lg()
                            .border_1()
                            .border_color(theme.border)
                            .bg(theme.background)
                            .child(div().text_sm().child(question))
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
                                        .id("cancel-memory-delete")
                                        .click(
                                            theme,
                                            move |_, _, app| {
                                                let _ = cancel_target.update(app, |this, cx| {
                                                    this.cancel_memory_delete();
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
                                        .id("confirm-memory-delete")
                                        .click(
                                            theme,
                                            move |_, _, app| {
                                                let _ = confirm_target.update(app, |this, cx| {
                                                    // 两个问句共用一层，按挂着的那一个落库。
                                                    if this.memory_delete_pending.is_some() {
                                                        this.confirm_memory_delete();
                                                    } else {
                                                        this.confirm_memory_batch_delete();
                                                    }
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

    /// 「记忆设置」的模态层（ADR-084）。内容在 `forms/memory_config.rs`。
    pub(crate) fn memories_config_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let dismiss_target = weak.clone();
        let close_target = weak.clone();
        div()
            .id("memory-config-modal")
            .absolute()
            .inset_0()
            .occlude()
            .child(
                div()
                    .id("memory-config-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(theme.overlay)
                    .on_any_mouse_down(move |_, _, app| {
                        let _ = dismiss_target.update(app, |this, cx| {
                            this.cancel_memory_config();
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
                            .id("memory-config-card")
                            .occlude()
                            .w(px(MEMORY_CONFIG_WIDTH))
                            .max_h_full()
                            .overflow_y_scroll()
                            .gap_3()
                            .p_4()
                            .rounded_lg()
                            .border_1()
                            .border_color(theme.border)
                            .bg(theme.background)
                            .child(div().text_sm().child(tr(self.lang, "memoryConfigTitle")))
                            .child(self.memory_config_form(theme, weak))
                            .child(
                                h_flex().justify_end().child(
                                    action_button(theme, tr(self.lang, "modelFormCancel"), false)
                                        .id("close-memory-config")
                                        .click(theme, move |_, _, app| {
                                            let _ = close_target.update(app, |this, cx| {
                                                this.cancel_memory_config();
                                                cx.notify();
                                            });
                                        }),
                                ),
                            ),
                    ),
            )
            .into_any_element()
    }
}
