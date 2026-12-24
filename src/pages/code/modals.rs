//! 编程模式的窗口根模态层：新建 / 重命名输入层、删除确认层、关闭未保存页签的
//! 确认层与带着未保存页签离开 / 换工作区的确认层。
//!
//! 四层都是遮罩为卡片兄弟节点、点遮罩即收、卡片 `occlude`（同其他页模态层，ADR-111）；
//! 状态留在 `CodeMode` 里，`mod.rs` 的 `code_page` 按状态把它们挂到整页根上。

use crate::*;

const CODE_PROMPT_WIDTH: f32 = 420.;

impl Shell {
    /// 新建 / 重命名的输入层：打开时备好输入框与回车提交的订阅。
    pub(crate) fn open_code_prompt(
        &mut self,
        prompt: CodePrompt,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let lang = self.lang;
        let placeholder = prompt.placeholder(lang);
        let initial = prompt.initial();
        let input = match &self.code.prompt_input {
            Some(input) => input.clone(),
            None => cx.new(|cx| InputState::new(window, cx)),
        };
        input.update(cx, |state, cx| {
            state.set_placeholder(placeholder, window, cx);
            state.set_value(initial, window, cx);
        });
        if self.code.prompt_subscription.is_none() {
            // `window.subscribe` 把窗口带进回调：新建文件成功后要立刻用
            // `open_code_file` 开编辑器，而 `EditorState::new` 需要窗口。
            let weak = cx.weak_entity();
            let subscription =
                window.subscribe(&input, cx, move |_, event: &InputEvent, window, app| {
                    if !matches!(event, InputEvent::PressEnter { .. }) {
                        return;
                    }
                    let Some(shell) = weak.upgrade() else {
                        return;
                    };
                    shell.update(app, |this, cx| {
                        this.submit_code_prompt(window, cx);
                    });
                });
            self.code.prompt_subscription = Some(subscription);
        }
        self.code.prompt_input = Some(input);
        self.code.prompt = Some(prompt);
        self.code.prompt_error = None;
        cx.notify();
    }

    pub(crate) fn cancel_code_prompt(&mut self) {
        self.code.prompt = None;
        self.code.prompt_error = None;
    }

    pub(crate) fn code_prompt_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let lang = self.lang;
        let Some(prompt) = &self.code.prompt else {
            return div().into_any_element();
        };
        let title = prompt.title(lang);
        let weak = cx.weak_entity();
        let dismiss_target = weak.clone();
        let cancel_target = weak.clone();
        let submit_target = weak;
        let input = self.code.prompt_input.clone();
        let error = self.code.prompt_error.clone();
        let mut card = v_flex()
            .id("code-prompt-card")
            .occlude()
            .w(px(CODE_PROMPT_WIDTH))
            .gap_3()
            .p_4()
            .rounded_lg()
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .child(div().text_sm().child(title.to_string()));
        if let Some(input) = input {
            card = card.child(Input::new(&input).w_full());
        }
        if let Some(error) = error {
            card = card.child(div().text_xs().text_color(theme.red).child(error));
        }
        let card = card.child(
            h_flex()
                .gap_2()
                .justify_end()
                .child(
                    action_button(theme, tr(lang, "modelFormCancel"), false)
                        .id("code-prompt-cancel")
                        .click(theme, move |_, _, app| {
                            let _ = cancel_target.update(app, |this, cx| {
                                this.cancel_code_prompt();
                                cx.notify();
                            });
                        }),
                )
                .child(
                    action_button(theme, tr(lang, "agentFormSave"), false)
                        .id("code-prompt-submit")
                        .click(theme, move |_, window, app| {
                            let _ = submit_target.update(app, |this, cx| {
                                this.submit_code_prompt(window, cx);
                            });
                        }),
                ),
        );
        div()
            .id("code-prompt-modal")
            .absolute()
            .inset_0()
            .occlude()
            .child(
                div()
                    .id("code-prompt-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(theme.overlay)
                    .on_any_mouse_down(move |_, _, app| {
                        let _ = dismiss_target.update(app, |this, cx| {
                            this.cancel_code_prompt();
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
                    .child(card),
            )
            .into_any_element()
    }

    pub(crate) fn code_delete_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let lang = self.lang;
        let Some(path) = &self.code.delete_pending else {
            return div().into_any_element();
        };
        let name = path.rsplit('/').next().unwrap_or(path).to_string();
        let weak = cx.weak_entity();
        let dismiss_target = weak.clone();
        let cancel_target = weak.clone();
        let confirm_target = weak;
        div()
            .id("code-delete-modal")
            .absolute()
            .inset_0()
            .occlude()
            .child(
                div()
                    .id("code-delete-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(theme.overlay)
                    .on_any_mouse_down(move |_, _, app| {
                        let _ = dismiss_target.update(app, |this, cx| {
                            this.code.delete_pending = None;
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
                            .id("code-delete-card")
                            .occlude()
                            .w(px(CODE_PROMPT_WIDTH))
                            .gap_3()
                            .p_4()
                            .rounded_lg()
                            .border_1()
                            .border_color(theme.border)
                            .bg(theme.background)
                            .child(
                                div().text_sm().child(format!(
                                    "{} ({name})",
                                    tr(lang, "codeMediaDeleteConfirm")
                                )),
                            )
                            .child(
                                h_flex()
                                    .gap_2()
                                    .justify_end()
                                    .child(
                                        action_button(theme, tr(lang, "modelFormCancel"), false)
                                            .id("cancel-code-delete")
                                            .click(theme, move |_, _, app| {
                                                let _ = cancel_target.update(app, |this, cx| {
                                                    this.code.delete_pending = None;
                                                    cx.notify();
                                                });
                                            }),
                                    )
                                    .child(
                                        action_button(theme, tr(lang, "guiConfirmDelete"), true)
                                            .id("confirm-code-delete")
                                            .click(theme, move |_, _, app| {
                                                let _ = confirm_target.update(app, |this, cx| {
                                                    this.confirm_code_delete(cx);
                                                });
                                            }),
                                    ),
                            ),
                    ),
            )
            .into_any_element()
    }

    pub(crate) fn code_leave_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let lang = self.lang;
        let weak = cx.weak_entity();
        let dismiss_target = weak.clone();
        let cancel_target = weak.clone();
        let confirm_target = weak;
        div()
            .id("code-leave-modal")
            .absolute()
            .inset_0()
            .occlude()
            .child(
                div()
                    .id("code-leave-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(theme.overlay)
                    .on_any_mouse_down(move |_, _, app| {
                        let _ = dismiss_target.update(app, |this, cx| {
                            this.code.leave_action = None;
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
                            .id("code-leave-card")
                            .occlude()
                            .w(px(CODE_PROMPT_WIDTH))
                            .gap_3()
                            .p_4()
                            .rounded_lg()
                            .border_1()
                            .border_color(theme.border)
                            .bg(theme.background)
                            .child(div().text_sm().child(tr(lang, "codeLeaveWithChanges")))
                            .child(
                                h_flex()
                                    .gap_2()
                                    .justify_end()
                                    .child(
                                        action_button(theme, tr(lang, "modelFormCancel"), false)
                                            .id("cancel-code-leave")
                                            .click(theme, move |_, _, app| {
                                                let _ = cancel_target.update(app, |this, cx| {
                                                    this.code.leave_action = None;
                                                    cx.notify();
                                                });
                                            }),
                                    )
                                    .child(
                                        action_button(theme, tr(lang, "guiConfirmDelete"), true)
                                            .id("confirm-code-leave")
                                            .click(theme, move |_, window, app| {
                                                let _ = confirm_target.update(app, |this, cx| {
                                                    this.confirm_code_leave(window, cx);
                                                });
                                            }),
                                    ),
                            ),
                    ),
            )
            .into_any_element()
    }

    /// 关闭未保存页签的确认层（源 `useCodeFiles.js::closePaths` 的
    /// `window.confirm(codeDiscardChanges)`）：确认后一次关掉待决页签。
    pub(crate) fn code_close_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let lang = self.lang;
        let weak = cx.weak_entity();
        let dismiss_target = weak.clone();
        let cancel_target = weak.clone();
        let confirm_target = weak;
        div()
            .id("code-close-modal")
            .absolute()
            .inset_0()
            .occlude()
            .child(
                div()
                    .id("code-close-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(theme.overlay)
                    .on_any_mouse_down(move |_, _, app| {
                        let _ = dismiss_target.update(app, |this, cx| {
                            this.cancel_code_close(cx);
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
                            .id("code-close-card")
                            .occlude()
                            .w(px(CODE_PROMPT_WIDTH))
                            .gap_3()
                            .p_4()
                            .rounded_lg()
                            .border_1()
                            .border_color(theme.border)
                            .bg(theme.background)
                            .child(div().text_sm().child(tr(lang, "codeDiscardChanges")))
                            .child(
                                h_flex()
                                    .gap_2()
                                    .justify_end()
                                    .child(
                                        action_button(theme, tr(lang, "modelFormCancel"), false)
                                            .id("cancel-code-close")
                                            .click(theme, move |_, _, app| {
                                                let _ = cancel_target.update(app, |this, cx| {
                                                    this.cancel_code_close(cx);
                                                });
                                            }),
                                    )
                                    .child(
                                        action_button(theme, tr(lang, "guiConfirmDelete"), true)
                                            .id("confirm-code-close")
                                            .click(theme, move |_, window, app| {
                                                let _ = confirm_target.update(app, |this, cx| {
                                                    this.confirm_code_close(window, cx);
                                                });
                                            }),
                                    ),
                            ),
                    ),
            )
            .into_any_element()
    }
}
