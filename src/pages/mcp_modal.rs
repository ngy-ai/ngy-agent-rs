//! The MCP page's three window-level layers: the create/edit form, the remove
//! confirm, and the probe result.
//!
//! The shape is the models page's (ADR-079), which is the one the user asked the
//! MCP page to follow: the layers hang on the window root (the page's own scroll
//! container clips `absolute` children), and **the backdrop can be clicked** to
//! dismiss. The backdrop is therefore a *sibling* painted under the card, and the
//! card itself `occlude`s — click lists break at the card, so only a click on the
//! backdrop reaches the dismiss handler. Nesting the card inside the backdrop
//! would bubble every card click into that handler and close a freshly opened
//! form by itself.

use crate::*;

impl Shell {
    /// 新建 / 编辑 MCP 的模态层：遮罩点一下就收（用户指定），表单内容在卡片里。
    pub(crate) fn mcp_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let dismiss_target = weak.clone();
        div()
            .id("mcp-modal")
            .absolute()
            .inset_0()
            .occlude()
            .child(
                div()
                    .id("mcp-modal-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(theme.overlay)
                    .on_any_mouse_down(move |_, _, app| {
                        let _ = dismiss_target.update(app, |this, cx| {
                            this.cancel_mcp_form();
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
                            .id("mcp-modal-card")
                            .occlude()
                            .w(px(MCP_MODAL_WIDTH))
                            .max_h_full()
                            .overflow_y_scroll()
                            .p_4()
                            .rounded_lg()
                            .border_1()
                            .border_color(theme.border)
                            .bg(theme.background)
                            .child(self.mcp_form(theme, weak)),
                    ),
            )
            .into_any_element()
    }

    /// 移除确认的模态层。与模型页同一句问法：一句带名字的确认、两枚各说清楚
    /// 自己做什么的按钮——取消什么都不做，确认才落库。
    pub(crate) fn mcp_delete_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let Some((_, name)) = &self.mcp_delete_pending else {
            // `render` 只在 `Some` 时挂这一层；这里留一个空元素而不是 panic，
            // 免得将来有人在别处调用它时把整扇窗带下去。
            return div().into_any_element();
        };
        let dismiss_target = weak.clone();
        let cancel_target = weak.clone();
        let confirm_target = weak;
        div()
            .id("mcp-delete-modal")
            .absolute()
            .inset_0()
            .occlude()
            .child(
                div()
                    .id("mcp-delete-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(theme.overlay)
                    .on_any_mouse_down(move |_, _, app| {
                        let _ = dismiss_target.update(app, |this, cx| {
                            this.cancel_mcp_delete();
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
                            .id("mcp-delete-card")
                            .occlude()
                            .w(px(MCP_CONFIRM_WIDTH))
                            .gap_3()
                            .p_4()
                            .rounded_lg()
                            .border_1()
                            .border_color(theme.border)
                            .bg(theme.background)
                            .child(
                                div().text_sm().child(format!(
                                    "{} ({name})",
                                    tr(self.lang, "mcpDeleteConfirm")
                                )),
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
                                        .id("cancel-mcp-delete")
                                        .click(
                                            theme,
                                            move |_, _, app| {
                                                let _ = cancel_target.update(app, |this, cx| {
                                                    this.cancel_mcp_delete();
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
                                        .id("confirm-mcp-delete")
                                        .click(
                                            theme,
                                            move |_, _, app| {
                                                let _ = confirm_target.update(app, |this, cx| {
                                                    this.confirm_mcp_delete();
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
            None => trf(self.lang, "guiEditingName", &[&probe.name]),
        };

        let mut body = v_flex()
            .id("mcp-probe-body")
            .gap_3()
            .p_4()
            .rounded_lg()
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .w(px(MCP_PROBE_WIDTH))
            .max_h_full()
            .overflow_y_scroll()
            .occlude();
        body = body
            .child(div().text_sm().child(title))
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(hint),
            );

        if picked.is_some() {
            body = body.child(super::mcp_tool_test::mcp_tool_test_body(
                theme,
                probe,
                weak.clone(),
                self.lang,
            ));
        } else if probe.running {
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
                (tr(self.lang, "mcpProbeFailed"), theme.red)
            };
            body = body
                .child(section_line(
                    theme,
                    tr(self.lang, "mcpProbeStatus"),
                    format!("{status_label} · {} ms", result.duration_ms),
                    status_color,
                ))
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(format!(
                            "{} · {}",
                            tr(self.lang, "mcpListTransport"),
                            result.transport
                        )),
                );
            if let Some(error) = &result.error {
                body = body.child(div().text_xs().text_color(theme.red).child(error.clone()));
            }
            if result.ok {
                let server = if result.server_version.is_empty() {
                    result.server_name.clone()
                } else {
                    format!("{} ({})", result.server_name, result.server_version)
                };
                body = body.child(section_line(
                    theme,
                    tr(self.lang, "mcpProbeServer"),
                    if server.is_empty() {
                        "-".to_string()
                    } else {
                        server
                    },
                    theme.foreground,
                ));
                body = body.child(section_line(
                    theme,
                    tr(self.lang, "mcpProbeProtocol"),
                    if result.protocol_version.is_empty() {
                        "-".to_string()
                    } else {
                        result.protocol_version.clone()
                    },
                    theme.foreground,
                ));
                let mut tools = v_flex()
                    .id("mcp-probe-tools")
                    .gap_1()
                    .max_h(px(320.))
                    .overflow_y_scroll();
                if result.tools.is_empty() {
                    tools = tools.child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(tr(self.lang, "mcpProbeToolsEmpty")),
                    );
                } else {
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
                                .id(SharedString::from(format!(
                                    "mcp-probe-tool-{}",
                                    tool.name
                                )))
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
                                    action_button(theme, tr(self.lang, "toolTest"), false)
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
                }
                body = body
                    .child(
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
                                        div()
                                            .text_xs()
                                            .text_color(theme.muted_foreground)
                                            .child(if result.tools.is_empty() {
                                                String::new()
                                            } else {
                                                tr(self.lang, "mcpToolTestPickHint").to_string()
                                            }),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(theme.muted_foreground)
                                            .child(result.tools.len().to_string()),
                                    ),
                            ),
                    )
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
                                    .w(px(72.))
                                    .flex_shrink_0()
                                    .child(tr(self.lang, "modelListActions")),
                            ),
                    )
                    .child(tools);
            }
        }

        body = body.child(
            h_flex().gap_2().justify_end().child(
                action_button(theme, tr(self.lang, "modelFormCancel"), false)
                    .id("close-mcp-probe")
                    .click(theme, move |_, _, app| {
                        let _ = close_target.update(app, |this, cx| {
                            this.close_mcp_probe();
                            cx.notify();
                        });
                    }),
            ),
        );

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
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(body),
            )
            .into_any_element()
    }
}

/// One labelled fact: the key in muted text, the value in the given colour.
fn section_line(
    theme: &Theme,
    label: &'static str,
    value: String,
    color: gpui_kit::Hsla,
) -> AnyElement {
    h_flex()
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
