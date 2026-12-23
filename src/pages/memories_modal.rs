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

    /// 查看一条记忆的模态层（ADR-321）：记忆页点行、任务日志 `Recalled memories`
    /// 友好展示点记忆名，都落到同一个只读窗口。正文、描述与来源任务都在这里看，
    /// 不再把行就地撑开。
    pub(crate) fn memory_view_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let Some(memory) = self.open_memory.as_deref().and_then(|id| {
            self.data
                .memories
                .iter()
                .find(|memory| memory.memory_id == id)
        }) else {
            return div().into_any_element();
        };
        let dismiss_target = weak.clone();
        let close_target = weak.clone();
        let session_id = self
            .data
            .tasks
            .iter()
            .find(|task| !memory.source_task_id.is_empty() && task.task_id == memory.source_task_id)
            .and_then(|task| task.session_id.clone());

        // `source_task_id` is the one field that points somewhere: resolve the
        // session from the already-loaded task list, so a deleted task stays plain
        // text instead of becoming a link that goes nowhere.
        let source = match session_id {
            Some(session_id) => {
                let target = weak.clone();
                let task_id = memory.source_task_id.clone();
                action_button(
                    theme,
                    &trf(self.lang, "guiOpenSourceTask", &[&short_id(&task_id)]),
                    false,
                )
                .id(SharedString::from(format!("memory-view-task-{task_id}")))
                .click(theme, move |_, window, app| {
                    let session_id = session_id.clone();
                    let task_id = task_id.clone();
                    let _ = target.update(app, |this, cx| {
                        this.close_memory_view();
                        this.open_task(session_id.clone(), task_id.clone(), window, cx);
                        this.watch_selected_task(window, cx);
                        cx.notify();
                    });
                })
                .into_any_element()
            }
            None => div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(trf(
                    self.lang,
                    "guiTaskLabel",
                    &[&dash_if_empty(&memory.source_task_id)],
                ))
                .into_any_element(),
        };

        let details = v_flex()
            .w_full()
            .min_w(px(0.))
            .gap_2()
            .child(detail_row(
                theme,
                tr(self.lang, "memoryListName"),
                div()
                    .w_full()
                    .min_w(px(0.))
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .whitespace_normal()
                    .child(dash_if_empty(&memory.name))
                    .into_any_element(),
            ))
            .child(detail_row(
                theme,
                tr(self.lang, "memoryListType"),
                div()
                    .min_w(px(0.))
                    .text_xs()
                    .child(memory_type_label(&memory.kind, self.lang))
                    .into_any_element(),
            ))
            .child(detail_row(
                theme,
                tr(self.lang, "memoryListDescription"),
                div()
                    .w_full()
                    .min_w(px(0.))
                    .text_xs()
                    .whitespace_normal()
                    .child(dash_if_empty(&memory.description))
                    .into_any_element(),
            ))
            .child(detail_row(
                theme,
                tr(self.lang, "memoryListUpdated"),
                div()
                    .min_w(px(0.))
                    .text_xs()
                    .child(stamp_of(&memory.updated_at))
                    .into_any_element(),
            ))
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(trf(
                        self.lang,
                        "guiSavedAt",
                        &[
                            memory_type_label(&memory.kind, self.lang),
                            &stamp_of(&memory.created_at),
                        ],
                    )),
            )
            .child(h_flex().w_full().items_center().child(source));

        let mut body = v_flex()
            .w_full()
            .min_w(px(0.))
            .gap_1()
            .p_3()
            .rounded_md()
            .border_1()
            .border_color(theme.border)
            .bg(theme.muted);
        let body_text = if memory.body.is_empty() {
            "-"
        } else {
            memory.body.as_str()
        };
        for line in body_text.split('\n') {
            let text = if line.is_empty() { " " } else { line };
            body = body.child(
                div()
                    .w_full()
                    .min_w(px(0.))
                    .text_sm()
                    .whitespace_normal()
                    .child(text.to_string()),
            );
        }

        div()
            .id("memory-view-modal")
            .absolute()
            .inset_0()
            .occlude()
            .child(
                div()
                    .id("memory-view-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(theme.overlay)
                    .on_any_mouse_down(move |_, _, app| {
                        let _ = dismiss_target.update(app, |this, cx| {
                            this.close_memory_view();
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
                            .id("memory-view-card")
                            .occlude()
                            .w(px(MEMORY_MODAL_WIDTH))
                            .max_h_full()
                            .overflow_y_scroll()
                            .gap_3()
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
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(tr(self.lang, "memoryViewTitle")),
                                    )
                                    .child(
                                        action_button(theme, tr(self.lang, "dialogClose"), false)
                                            .id("close-memory-view")
                                            .click(theme, move |_, _, app| {
                                                let _ = close_target.update(app, |this, cx| {
                                                    this.close_memory_view();
                                                    cx.notify();
                                                });
                                            }),
                                    ),
                            )
                            .child(details)
                            .child(
                                v_flex()
                                    .w_full()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(theme.muted_foreground)
                                            .child(tr(self.lang, "memoryBody")),
                                    )
                                    .child(body),
                            ),
                    ),
            )
            .into_any_element()
    }
}
