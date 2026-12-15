//! The tools page's detail modal and its test flow: clicking a row's「详情」
//! builds one input entity per argument and opens a masked modal layer (ADR-110),
//! the Test button turns the form into arguments (with the source's confirmation
//! for gated tools), and the run itself happens on the background executor so a
//! slow command cannot freeze the window.
//!
//! Source: `ToolDetailDialog.jsx` + `ToolDetailBody.jsx` + `Modal.jsx` and
//! `POST /api/tools/{name}/test`. The route bypasses the permission broker, so a
//! non-`none` tool is confirmed here, before the run starts — the same place the
//! browser's `window.confirm` sits.

use crate::tool_test::*;
use crate::*;

impl Shell {
    /// The「详情」button: open this tool in a fresh modal state. A new opening
    /// advances the epoch, so a still-running test from a previous opening cannot
    /// write into the new modal.
    pub(crate) fn open_tool_detail(
        &mut self,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let epoch = self.tool_test.epoch.wrapping_add(1);
        self.tool_test = ToolTestState {
            epoch,
            ..Default::default()
        };
        self.tool_detail = Some(name.to_string());
        let Some(tool) = dao_rs::TOOLS.iter().find(|tool| tool.name == name) else {
            return;
        };
        if !agent_rs::tools::is_implemented(name) {
            return;
        }
        self.tool_test.tool = Some(name.to_string());
        let fields = tool
            .params
            .iter()
            .map(|param| {
                let initial = param.default_value.unwrap_or("").to_string();
                let value = match input_kind(param) {
                    ToolInputKind::Select => ToolTestFieldValue::Choice(initial),
                    ToolInputKind::Textarea => {
                        let placeholder = input_placeholder(param);
                        let entity = cx.new(|cx| {
                            let state = TextareaState::new(window, cx).placeholder(placeholder);
                            if initial.is_empty() {
                                state
                            } else {
                                state.default_value(initial.clone())
                            }
                        });
                        ToolTestFieldValue::Textarea(entity)
                    }
                    ToolInputKind::Input => {
                        let placeholder = input_placeholder(param);
                        let entity = cx.new(|cx| {
                            let state = InputState::new(window, cx).placeholder(placeholder);
                            if initial.is_empty() {
                                state
                            } else {
                                state.default_value(initial.clone())
                            }
                        });
                        ToolTestFieldValue::Input(entity)
                    }
                };
                ToolTestField { param, value }
            })
            .collect();
        self.tool_test.fields = fields;
    }

    /// Close the detail modal from its backdrop, its「关闭」button, or any other
    /// dismissal. Advancing the epoch drops an in-flight test result and clears
    /// the confirmation prompt with the modal.
    pub(crate) fn close_tool_detail(&mut self, cx: &mut Context<Self>) {
        self.tool_detail = None;
        let epoch = self.tool_test.epoch.wrapping_add(1);
        self.tool_test = ToolTestState {
            epoch,
            ..Default::default()
        };
        cx.notify();
    }

    /// A dropdown choice in the test form. The three choices share one handler so
    /// the active option and the rendered label cannot come from two places.
    pub(crate) fn set_tool_test_choice(
        &mut self,
        index: usize,
        value: String,
        cx: &mut Context<Self>,
    ) {
        if let Some(ToolTestField {
            value: ToolTestFieldValue::Choice(slot),
            ..
        }) = self.tool_test.fields.get_mut(index)
        {
            *slot = value;
            cx.notify();
        }
    }

    /// The Test button. Validation errors stay in the form (source's `inputError`);
    /// a gated tool opens the confirmation modal instead of running immediately.
    pub(crate) fn open_tool_test(&mut self, cx: &mut Context<Self>) {
        let Some(name) = self.tool_detail.clone() else {
            return;
        };
        let Some(tool) = dao_rs::TOOLS.iter().find(|tool| tool.name == name) else {
            return;
        };
        if !agent_rs::tools::is_implemented(&name) {
            return;
        }
        self.tool_test.input_error = None;
        let values: Vec<String> = self
            .tool_test
            .fields
            .iter()
            .map(|field| match &field.value {
                ToolTestFieldValue::Input(entity) => entity.read(cx).value().to_string(),
                ToolTestFieldValue::Textarea(entity) => entity.read(cx).value().to_string(),
                ToolTestFieldValue::Choice(value) => value.clone(),
            })
            .collect();
        match build_tool_arguments(tool, &values) {
            Err(error) => {
                self.tool_test.input_error = Some(tool_argument_error_message(self.lang, &error));
                cx.notify();
            }
            Ok(arguments) => {
                if !tool.permission.is_empty() && tool.permission != "none" {
                    self.tool_test.confirm = Some(ToolTestPending {
                        tool: name,
                        arguments,
                    });
                    cx.notify();
                } else {
                    self.start_tool_test(name, arguments, cx);
                }
            }
        }
    }

    /// Confirmation modal's primary action: run the arguments that were built
    /// before the question was shown.
    pub(crate) fn confirm_tool_test(&mut self, cx: &mut Context<Self>) {
        let Some(pending) = self.tool_test.confirm.take() else {
            return;
        };
        self.start_tool_test(pending.tool, pending.arguments, cx);
    }

    pub(crate) fn cancel_tool_test_confirm(&mut self, cx: &mut Context<Self>) {
        self.tool_test.confirm = None;
        cx.notify();
    }

    /// Execute one test off the UI thread. The epoch is captured before spawning;
    /// closing the detail or starting another test increments it, so only the
    /// current run can fill `result`.
    fn start_tool_test(
        &mut self,
        tool: String,
        arguments: serde_json::Map<String, serde_json::Value>,
        cx: &mut Context<Self>,
    ) {
        self.tool_test.epoch = self.tool_test.epoch.wrapping_add(1);
        let epoch = self.tool_test.epoch;
        self.tool_test.tool = Some(tool.clone());
        self.tool_test.running = true;
        self.tool_test.result = None;
        self.tool_test.input_error = None;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    match agent_rs::tool_test::run_tool_test(&tool, &arguments) {
                        Ok(result) => result,
                        Err(error) => agent_rs::tool_test::ToolTestResult::failed(error),
                    }
                })
                .await;
            if let Some(shell) = this.upgrade() {
                shell.update(cx, |this, cx| {
                    if this.tool_test.epoch == epoch {
                        this.tool_test.running = false;
                        this.tool_test.result = Some(result);
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    /// The `window.confirm` replacement for gated tools. Same modal shape as the
    /// delete confirmations (ADR-068/079): the backdrop dismisses, the card
    /// `occlude`s, and only Confirm starts the run.
    pub(crate) fn tool_test_confirm_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        if self.tool_test.confirm.is_none() {
            return div().into_any_element();
        }
        let dismiss_target = weak.clone();
        let cancel_target = weak.clone();
        let confirm_target = weak;
        div()
            .id("tool-test-confirm-modal")
            .absolute()
            .inset_0()
            .occlude()
            .child(
                div()
                    .id("tool-test-confirm-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(theme.overlay)
                    .on_any_mouse_down(move |_, _, app| {
                        let _ = dismiss_target.update(app, |this, cx| {
                            this.cancel_tool_test_confirm(cx);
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
                            .id("tool-test-confirm-card")
                            .occlude()
                            .w(px(520.))
                            .gap_3()
                            .p_4()
                            .rounded_lg()
                            .border_1()
                            .border_color(theme.border)
                            .bg(theme.background)
                            .child(div().text_sm().child(tr(self.lang, "toolTestGatedConfirm")))
                            .child(
                                h_flex()
                                    .justify_end()
                                    .gap_2()
                                    .child(
                                        action_button(
                                            theme,
                                            tr(self.lang, "modelFormCancel"),
                                            false,
                                        )
                                        .id("cancel-tool-test-confirm")
                                        .click(
                                            theme,
                                            move |_, _, app| {
                                                let _ = cancel_target.update(app, |this, cx| {
                                                    this.cancel_tool_test_confirm(cx);
                                                });
                                            },
                                        ),
                                    )
                                    .child(
                                        action_button(
                                            theme,
                                            tr(self.lang, "sessionAddConfirm"),
                                            false,
                                        )
                                        .id("confirm-tool-test-confirm")
                                        .click(
                                            theme,
                                            move |_, _, app| {
                                                let _ = confirm_target.update(app, |this, cx| {
                                                    this.confirm_tool_test(cx);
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
