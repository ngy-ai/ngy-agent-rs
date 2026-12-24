//! The MCP connection probe result layer, split from `mcp_modal.rs` so each
//! window-level layer has room to grow without crossing the 700-line limit.

use crate::*;

/// `McpProbeDialog.jsx::serverLabel`: `name version`, with `-` when the server
/// did not identify itself.
pub(crate) fn mcp_probe_server_label(server_name: &str, server_version: &str) -> String {
    let name = if server_name.is_empty() {
        "-"
    } else {
        server_name
    };
    if server_version.is_empty() {
        name.to_string()
    } else {
        format!("{name} {server_version}")
    }
}

/// `McpProbeDialog.jsx` 的 Modal hint：`name · transportLabel · target`。
pub(crate) fn mcp_probe_hint(name: &str, transport: &str, target: &str) -> String {
    format!("{name} · {} · {target}", mcp_transport_label(transport))
}

/// 源 `result.protocol_version || "-"`。
pub(crate) fn mcp_probe_protocol_label(protocol_version: &str) -> String {
    if protocol_version.is_empty() {
        "-".to_string()
    } else {
        protocol_version.to_string()
    }
}

impl Shell {
    /// 连接测试的结果层。
    ///
    /// 层先画「连接中…」（探测在后台线程跑，冷 `npx` 可以要一分钟）；结果回来后
    /// 按源页面的三段念：状态（成功 / 失败加服务自己的原话）、服务端标识、协议
    /// 版本，最后是工具清单——每行「工具名 + 说明」，清单可滚。遮罩同样可以点。
    pub(crate) fn mcp_probe_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let Some(probe) = &self.mcp_probe else {
            return div().into_any_element();
        };
        let dismiss_target = weak.clone();
        let close_target = weak.clone();
        let picked = probe.test.tool.as_ref();
        let title = if picked.is_some() {
            tr(self.lang, "mcpToolTestTitle")
        } else {
            tr(self.lang, "mcpProbeTitle")
        };
        let hint = match picked {
            Some(tool) => format!("{} · {}", probe.name, tool.name),
            None => mcp_probe_hint(&probe.name, &probe.transport, &probe.target),
        };

        let mut body = v_flex()
            .id("mcp-probe-body")
            .w_full()
            .min_w(px(0.))
            .min_h(px(0.))
            .flex_1()
            .gap_3()
            .pt_4()
            .overflow_y_scroll();

        if picked.is_some() {
            body = body.child(super::mcp_tool_test::mcp_tool_test_body(
                theme,
                probe,
                weak.clone(),
                self.lang,
            ));
        } else {
            body = body.child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr(self.lang, "mcpProbeHint")),
            );
            if probe.running {
                body = body.child(
                    div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(tr(self.lang, "mcpProbeRunning")),
                );
            } else if let Some(result) = &probe.result {
                let (status_label, status_color) = if result.ok {
                    (tr(self.lang, "mcpProbeOk"), theme.green)
                } else {
                    (tr(self.lang, "mcpProbeFailed"), theme.warning)
                };
                body = body.child(
                    h_flex()
                        .items_center()
                        .gap_2()
                        .text_xs()
                        .child(
                            div()
                                .text_color(theme.muted_foreground)
                                .child(tr(self.lang, "mcpProbeStatus")),
                        )
                        .child(status_badge(theme, status_label, status_color))
                        .child(
                            div()
                                .text_color(theme.muted_foreground)
                                .child(format!("{} ms", result.duration_ms)),
                        ),
                );
                body = body.child(section_line(
                    theme,
                    tr(self.lang, "mcpProbeServer"),
                    mcp_probe_server_label(&result.server_name, &result.server_version),
                    theme.foreground,
                ));
                body = body.child(section_line(
                    theme,
                    tr(self.lang, "mcpProbeProtocol"),
                    mcp_probe_protocol_label(&result.protocol_version),
                    theme.foreground,
                ));
                if result.ok {
                    body = body.child(
                        h_flex()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(tr(self.lang, "mcpProbeTools")),
                            )
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div().text_xs().text_color(theme.muted_foreground).child(
                                            if result.tools.is_empty() {
                                                String::new()
                                            } else {
                                                tr(self.lang, "mcpToolTestPickHint").to_string()
                                            },
                                        ),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(theme.muted_foreground)
                                            .child(result.tools.len().to_string()),
                                    ),
                            ),
                    );
                    if result.tools.is_empty() {
                        body = body.child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(tr(self.lang, "mcpProbeToolsEmpty")),
                        );
                    } else {
                        body = body
                            .child(
                                h_flex()
                                    .gap_3()
                                    .px_1()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(
                                        div()
                                            .w(px(180.))
                                            .flex_shrink_0()
                                            .child(tr(self.lang, "mcpProbeToolName")),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w(px(0.))
                                            .child(tr(self.lang, "mcpProbeToolDescription")),
                                    )
                                    .child(
                                        div()
                                            .w(px(96.))
                                            .flex_shrink_0()
                                            .child(tr(self.lang, "modelListActions")),
                                    ),
                            )
                            .child(probe_tools(theme, probe, weak.clone(), self.lang));
                    }
                } else {
                    let error = result
                        .error
                        .as_deref()
                        .filter(|error| !error.is_empty())
                        .unwrap_or_else(|| tr(self.lang, "mcpProbeFailed"));
                    body = body.child(
                        div()
                            .id("mcp-probe-error")
                            .w_full()
                            .min_w(px(0.))
                            .max_h(px(240.))
                            .overflow_y_scroll()
                            .child(output_block(theme, error, theme.red)),
                    );
                }
            }
        }

        let card = v_flex()
            .id("mcp-probe-card")
            .occlude()
            .w(px(MCP_PROBE_WIDTH))
            .max_h_full()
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
                            .min_w(px(0.))
                            .gap_1()
                            .child(div().text_sm().whitespace_normal().child(title))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .whitespace_normal()
                                    .child(hint),
                            ),
                    )
                    .child(
                        action_button(theme, tr(self.lang, "dialogClose"), false)
                            .id("close-mcp-probe")
                            .click(theme, move |_, _, app| {
                                let _ = close_target.update(app, |this, cx| {
                                    this.close_mcp_probe();
                                    cx.notify();
                                });
                            }),
                    ),
            )
            .child(body);

        div()
            .id("mcp-probe-modal")
            .absolute()
            .inset_0()
            .occlude()
            .child(
                div()
                    .id("mcp-probe-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(theme.overlay)
                    .on_any_mouse_down(move |_, _, app| {
                        let _ = dismiss_target.update(app, |this, cx| {
                            this.close_mcp_probe();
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
}

fn probe_tools(
    theme: &Theme,
    probe: &McpProbeState,
    weak: WeakEntity<Shell>,
    lang: Lang,
) -> AnyElement {
    let Some(result) = &probe.result else {
        return v_flex().into_any_element();
    };
    let mut tools = v_flex()
        .id("mcp-probe-tools")
        .w_full()
        .gap_1()
        .max_h(px(320.))
        .overflow_y_scroll();
    for tool in &result.tools {
        let description = if tool.description.is_empty() {
            "-".to_string()
        } else {
            tool.description.clone()
        };
        let pick_name = tool.name.clone();
        let pick_target = weak.clone();
        let button_name = tool.name.clone();
        let button_target = weak.clone();
        tools = tools.child(
            h_flex()
                .id(SharedString::from(format!("mcp-probe-tool-{}", tool.name)))
                .w_full()
                .items_center()
                .gap_3()
                .border_b_1()
                .border_color(theme.border)
                .pb_1()
                .child(
                    div()
                        .w(px(180.))
                        .flex_shrink_0()
                        .text_xs()
                        .font_family(theme.mono_font_family.clone())
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(tool.name.clone()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(description),
                )
                .child(
                    action_button(theme, tr(lang, "toolTest"), false)
                        .id(SharedString::from(format!(
                            "mcp-probe-tool-test-{}",
                            tool.name
                        )))
                        .click(theme, move |_, window, app| {
                            app.stop_propagation();
                            let name = button_name.clone();
                            let _ = button_target.update(app, |this, cx| {
                                this.pick_mcp_tool(&name, window, cx);
                            });
                        }),
                )
                .click(theme, move |_, window, app| {
                    let name = pick_name.clone();
                    let _ = pick_target.update(app, |this, cx| {
                        this.pick_mcp_tool(&name, window, cx);
                    });
                }),
        );
    }
    tools.into_any_element()
}

/// One labelled fact: the key in muted text, the value in the given colour.
fn section_line(
    theme: &Theme,
    label: &'static str,
    value: String,
    color: gpui_kit::Hsla,
) -> AnyElement {
    h_flex()
        .items_center()
        .gap_2()
        .text_xs()
        .child(
            div()
                .text_color(theme.muted_foreground)
                .child(label.to_string()),
        )
        .child(div().text_color(color).child(value))
        .into_any_element()
}
