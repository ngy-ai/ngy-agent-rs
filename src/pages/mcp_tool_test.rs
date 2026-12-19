//! MCP 工具试调（ADR-267）：从 `McpProbeDialog.jsx` 与 `McpToolTestView.jsx`
//! 移植。
//!
//! 探测列出服务端的工具；点一行后，这一层按该工具的 `inputSchema` 生成表单，
//! 提交时重新握手并调用一次 `tools/call`。源路由明确这不是任务 API：没有
//! task、没有事件流、也没有权限确认门，失败是 `ok=false` 的结果而不是异常。

use std::rc::Rc;

use serde_json::Value;

use crate::tool_test::*;
use crate::*;

/// 一次试调的结果；`result` 已按源路由的 `_clip` 截断（20000 字符）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct McpToolTestResult {
    pub(crate) ok: bool,
    pub(crate) tool: String,
    pub(crate) result: String,
    pub(crate) error: String,
    pub(crate) truncated: bool,
    pub(crate) duration_ms: u64,
}

impl McpToolTestResult {
    pub(crate) fn from_call(call: mcp_probe::McpToolCallResult) -> Self {
        let (result, truncated) = agent_rs::tool_test::clip(&call.result);
        Self {
            ok: call.ok,
            tool: call.tool,
            result,
            error: call.error,
            truncated,
            duration_ms: call.duration_ms,
        }
    }
}

/// 一个 MCP 工具参数的输入控件；形状与内置工具的 `ToolTestField` 相同，
/// 只是参数来自服务端返回的动态 schema，不是 `dao_rs` 的静态目录。
pub(crate) struct McpToolTestField {
    pub(crate) param: McpParam,
    pub(crate) value: McpToolTestFieldValue,
}

pub(crate) enum McpToolTestFieldValue {
    Input(Entity<InputState>),
    Textarea(Entity<TextareaState>),
    /// 下拉当前值；空串是源里的「（不设置）」选项。
    Choice(String),
}

/// MCP 页连接测试的进行时状态。`None` 是没有层开着。
///
/// 探测在后台线程跑（一次冷 `npx` 可以要一分钟），层先画「连接中…」；线程跑完
/// 按 shell 上的 `mcp_probe_epoch` 回填——那是开始新一轮测试时递增的计数，层已经
/// 被关掉或同一行又测了一轮的迟到结果据此丢弃，不会把旧答案写进新问题。
pub(crate) struct McpProbeState {
    pub(crate) mcp_id: String,
    pub(crate) name: String,
    /// 行里存的连接参数：工具试调要在探测之外重新开一次连接（ADR-267）。
    pub(crate) transport: String,
    pub(crate) target: String,
    pub(crate) running: bool,
    pub(crate) result: Option<mcp_probe::McpProbeResult>,
    /// 探测摘要或选中的工具试调；`tool` 为 `Some` 时层里画的是试调表单。
    pub(crate) test: McpToolTestState,
}

/// 探测层里的试调状态。`tool` 为 `None` 时层里画的是探测摘要。
#[derive(Default)]
pub(crate) struct McpToolTestState {
    pub(crate) tool: Option<mcp_probe::McpProbeTool>,
    pub(crate) params: Vec<McpParam>,
    pub(crate) fields: Vec<McpToolTestField>,
    pub(crate) running: bool,
    pub(crate) result: Option<McpToolTestResult>,
    pub(crate) input_error: Option<String>,
    pub(crate) epoch: u64,
}

impl Shell {
    /// 点工具行（或行末「测试」）：按 schema 建表单并切到试调视图。
    pub(crate) fn pick_mcp_tool(
        &mut self,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tool) = self
            .mcp_probe
            .as_ref()
            .and_then(|probe| probe.result.as_ref())
            .and_then(|result| result.tools.iter().find(|tool| tool.name == name))
            .cloned()
        else {
            return;
        };
        let params = normalize_parameters(&tool.input_schema);
        let initial_values = mcp_initial_values(&params);
        let fields: Vec<McpToolTestField> = params
            .iter()
            .map(|param| {
                let initial = initial_values
                    .get(&param.name)
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let value = match mcp_input_kind(param) {
                    ToolInputKind::Select => McpToolTestFieldValue::Choice(initial),
                    ToolInputKind::Textarea => {
                        let placeholder = mcp_input_placeholder(param);
                        let entity = cx.new(|cx| {
                            let state = TextareaState::new(window, cx).placeholder(placeholder);
                            if initial.is_empty() {
                                state
                            } else {
                                state.default_value(initial.clone())
                            }
                        });
                        McpToolTestFieldValue::Textarea(entity)
                    }
                    ToolInputKind::Input => {
                        let placeholder = mcp_input_placeholder(param);
                        let entity = cx.new(|cx| {
                            let state = InputState::new(window, cx).placeholder(placeholder);
                            if initial.is_empty() {
                                state
                            } else {
                                state.default_value(initial.clone())
                            }
                        });
                        McpToolTestFieldValue::Input(entity)
                    }
                };
                McpToolTestField {
                    param: param.clone(),
                    value,
                }
            })
            .collect();
        if let Some(probe) = self.mcp_probe.as_mut() {
            let epoch = probe.test.epoch.wrapping_add(1);
            probe.test = McpToolTestState {
                tool: Some(tool),
                params,
                fields,
                running: false,
                result: None,
                input_error: None,
                epoch,
            };
        }
        cx.notify();
    }

    /// 「返回工具清单」：丢掉表单与进行中的结果（代号递增让迟到结果无处可写）。
    pub(crate) fn back_to_mcp_tools(&mut self, cx: &mut Context<Self>) {
        if let Some(probe) = self.mcp_probe.as_mut() {
            let epoch = probe.test.epoch.wrapping_add(1);
            probe.test = McpToolTestState {
                epoch,
                ..Default::default()
            };
        }
        cx.notify();
    }

    pub(crate) fn set_mcp_test_choice(
        &mut self,
        index: usize,
        value: String,
        cx: &mut Context<Self>,
    ) {
        let Some(probe) = self.mcp_probe.as_mut() else {
            return;
        };
        if let Some(McpToolTestField {
            value: McpToolTestFieldValue::Choice(slot),
            ..
        }) = probe.test.fields.get_mut(index)
        {
            *slot = value;
            cx.notify();
        }
    }

    /// 试调按钮：先按 schema 转参数；校验失败留在表单里，成功后后台调用。
    pub(crate) fn run_mcp_tool_test(&mut self, cx: &mut Context<Self>) {
        let Some(probe) = self.mcp_probe.as_mut() else {
            return;
        };
        let Some(tool) = probe.test.tool.as_ref() else {
            return;
        };
        let tool_name = tool.name.clone();
        probe.test.input_error = None;
        let values: Vec<String> = probe
            .test
            .fields
            .iter()
            .map(|field| match &field.value {
                McpToolTestFieldValue::Input(entity) => entity.read(cx).value().to_string(),
                McpToolTestFieldValue::Textarea(entity) => entity.read(cx).value().to_string(),
                McpToolTestFieldValue::Choice(value) => value.clone(),
            })
            .collect();
        let arguments = match build_mcp_arguments(&probe.test.params, &values) {
            Ok(arguments) => arguments,
            Err(error) => {
                probe.test.input_error = Some(tool_argument_error_message(self.lang, &error));
                cx.notify();
                return;
            }
        };
        probe.test.epoch = probe.test.epoch.wrapping_add(1);
        let epoch = probe.test.epoch;
        probe.test.running = true;
        probe.test.result = None;
        let transport = probe.transport.clone();
        let target = probe.target.clone();
        cx.notify();

        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let mut preset = serde_json::Map::new();
                    preset.insert("transport".to_string(), serde_json::json!(transport));
                    preset.insert("target".to_string(), serde_json::json!(target));
                    McpToolTestResult::from_call(mcp_probe::call_server_tool(
                        &preset,
                        &tool_name,
                        Some(&arguments),
                        mcp_probe::PROBE_TIMEOUT,
                        None,
                    ))
                })
                .await;
            if let Some(shell) = this.upgrade() {
                shell.update(cx, |this, cx| {
                    if let Some(probe) = this.mcp_probe.as_mut() {
                        if probe.test.epoch == epoch {
                            probe.test.running = false;
                            probe.test.result = Some(result);
                            cx.notify();
                        }
                    }
                });
            }
        })
        .detach();
    }
}

/// 试调视图：工具说明、参数表单、运行按钮与结果框。
pub(crate) fn mcp_tool_test_body(
    theme: &Theme,
    probe: &McpProbeState,
    weak: WeakEntity<Shell>,
    lang: Lang,
) -> AnyElement {
    let test = &probe.test;
    let Some(tool) = &test.tool else {
        return div().into_any_element();
    };
    let description = if tool.description.is_empty() {
        tr(lang, "agentToolNoDescription").to_string()
    } else {
        tool.description.clone()
    };
    let back_target = weak.clone();
    let mut body = v_flex()
        .gap_3()
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(description),
        )
        .child(
            h_flex()
                .items_center()
                .justify_between()
                .gap_3()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM)
                        .child(tr(lang, "toolTestPanel")),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            action_button(theme, tr(lang, "mcpToolTestBack"), false)
                                .id("mcp-tool-test-back")
                                .click(theme, move |_, _, app| {
                                    let _ = back_target.update(app, |this, cx| {
                                        this.back_to_mcp_tools(cx);
                                    });
                                }),
                        )
                        .child(mcp_tool_test_run_button(test.running, weak.clone(), lang)),
                ),
        );

    if test.params.is_empty() {
        body = body.child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(tr(lang, "toolTestNoParams")),
        );
    } else {
        let mut form = v_flex().gap_2();
        for (index, param) in test.params.iter().enumerate() {
            let mut card = v_flex()
                .gap_1()
                .p_3()
                .rounded_md()
                .border_1()
                .border_color(theme.border)
                .bg(theme.secondary_hover)
                .child(mcp_param_head(theme, param, lang));
            if let Some(field) = test.fields.get(index) {
                card = card.child(mcp_tool_test_field(field, index, weak.clone(), lang));
            }
            if !param.description.is_empty() {
                card = card.child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(param.description.clone()),
                );
            }
            form = form.child(card);
        }
        body = body.child(form);
    }
    if let Some(error) = &test.input_error {
        body = body.child(div().text_xs().text_color(theme.red).child(error.clone()));
    }

    let mut result_head = h_flex().items_center().gap_2().child(
        div()
            .text_sm()
            .font_weight(FontWeight::MEDIUM)
            .child(tr(lang, "toolTestResult")),
    );
    if let Some(result) = &test.result {
        result_head = result_head
            .child(status_badge(
                theme,
                tr(
                    lang,
                    if result.ok {
                        "toolTestOk"
                    } else {
                        "toolTestFailed"
                    },
                ),
                if result.ok {
                    theme.green
                } else {
                    theme.warning
                },
            ))
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(format!("{} ms", result.duration_ms)),
            );
    }

    let mut result_body = v_flex().w_full().gap_2();
    if test.running {
        result_body = result_body.child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(tr(lang, "toolTestRunning")),
        );
    } else if let Some(result) = &test.result {
        if !result.ok {
            let error = if result.error.is_empty() {
                tr(lang, "toolTestFailed").to_string()
            } else {
                result.error.clone()
            };
            result_body = result_body.child(output_block(theme, &error, theme.red));
        } else {
            let text = if result.result.is_empty() {
                "-"
            } else {
                result.result.as_str()
            };
            result_body = result_body.child(output_block(theme, text, theme.foreground));
            if result.truncated {
                result_body = result_body.child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(tr(lang, "toolTestTruncated")),
                );
            }
        }
    } else {
        result_body = result_body.child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(tr(lang, "toolTestEmpty")),
        );
    }
    body.child(result_head)
        .child(
            v_flex()
                .id("mcp-tool-test-result-box")
                .w_full()
                .h(px(210.))
                .gap_2()
                .p_3()
                .rounded_md()
                .border_1()
                .border_color(theme.border)
                .bg(theme.muted)
                .overflow_y_scroll()
                .child(result_body),
        )
        .into_any_element()
}

fn mcp_tool_test_run_button(running: bool, weak: WeakEntity<Shell>, lang: Lang) -> AnyElement {
    let label = tr(
        lang,
        if running {
            "toolTestRunning"
        } else {
            "toolTest"
        },
    );
    let mut button = Button::new("mcp-tool-test-run")
        .primary()
        .compact()
        .text_xs()
        .loading(running)
        .label(label);
    if !running {
        button = button.on_click(move |_, _, app| {
            let _ = weak.update(app, |this, cx| {
                this.run_mcp_tool_test(cx);
            });
        });
    }
    button.into_any_element()
}

fn mcp_param_head(theme: &Theme, param: &McpParam, lang: Lang) -> AnyElement {
    let mut head = h_flex()
        .min_w(px(0.))
        .flex_wrap()
        .items_center()
        .gap_2()
        .child(
            div()
                .text_sm()
                .font_weight(FontWeight::MEDIUM)
                .child(param.name.clone()),
        )
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(param.ty.clone()),
        );
    if param.required {
        head = head.child(status_badge(
            theme,
            tr(lang, "agentToolRequired"),
            theme.primary,
        ));
    }
    head.into_any_element()
}

fn mcp_tool_test_field(
    field: &McpToolTestField,
    index: usize,
    weak: WeakEntity<Shell>,
    lang: Lang,
) -> AnyElement {
    match &field.value {
        McpToolTestFieldValue::Input(entity) => v_flex()
            .w_full()
            .child(Input::new(entity).cleanable(true))
            .into_any_element(),
        McpToolTestFieldValue::Textarea(entity) => v_flex()
            .w_full()
            .child(Textarea::new(entity).h(px(84.)))
            .into_any_element(),
        McpToolTestFieldValue::Choice(current) => {
            let current = current.clone();
            let label = if current.is_empty() {
                tr(lang, "toolTestValueUnset").to_string()
            } else {
                current.clone()
            };
            let choices = mcp_input_options(&field.param);
            let mut options = Vec::with_capacity(choices.len() + 1);
            {
                let target = weak.clone();
                options.push(SelectOption {
                    label: tr(lang, "toolTestValueUnset").to_string(),
                    active: current.is_empty(),
                    pick: Rc::new(move |_, _, cx| {
                        let _ = target.update(cx, |this, cx| {
                            this.set_mcp_test_choice(index, String::new(), cx);
                        });
                    }),
                });
            }
            for choice in choices {
                let target = weak.clone();
                let value = choice.clone();
                options.push(SelectOption {
                    label: choice,
                    active: current == value,
                    pick: Rc::new(move |_, _, cx| {
                        let picked = value.clone();
                        let _ = target.update(cx, |this, cx| {
                            this.set_mcp_test_choice(index, picked, cx);
                        });
                    }),
                });
            }
            v_flex()
                .w_full()
                .child(dropdown_button(
                    SharedString::from(format!("mcp-test-choice-{}", field.param.name)),
                    label,
                    options,
                    Anchor::TopLeft,
                ))
                .into_any_element()
        }
    }
}
