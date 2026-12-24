//! MCP 表单：新建与编辑共用一张，字段与 `McpServerManager.jsx` 的对话框一致。
//!
//! 从 `pages/mcp.rs` 搬来：那一页已接近 700 行，而表单是其中能整块搬走的部分。
//! 这一块只画内容：边框、底色与遮罩由 `Shell::mcp_modal` 的卡片给。

use std::rc::Rc;

use crate::*;

/// 源 `McpServerManager.jsx::submit` 在发请求前的两步：先校验名称、再校验目标，
/// 名称 / 描述 / 目标都 trim 后才发给路由。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum McpDraftError {
    NameRequired,
    TargetRequired,
}

pub(crate) fn normalize_mcp_draft(
    name: &str,
    description: &str,
    transport: &str,
    target: &str,
) -> Result<dao_rs::McpServerInput, McpDraftError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(McpDraftError::NameRequired);
    }
    let target = target.trim();
    if target.is_empty() {
        return Err(McpDraftError::TargetRequired);
    }
    Ok(dao_rs::McpServerInput {
        name: name.to_string(),
        description: description.trim().to_string(),
        transport: transport.to_string(),
        target: target.to_string(),
    })
}

/// 源目标框占位符：stdio 用命令示例，sse / http 用 URL 示例。
pub(crate) fn mcp_target_placeholder(transport: &str, lang: Lang) -> String {
    if transport == "stdio" {
        tr(lang, "mcpFormTargetPlaceholder").to_string()
    } else {
        "https://example.com/mcp".to_string()
    }
}

/// MCP 表单三个单行框里按回车提交（源 `McpServerManager.jsx` 的 `<form onSubmit>`）。
pub(crate) fn mcp_submit_on_enter(
    window: &mut Window,
    cx: &mut Context<Shell>,
    input: &Entity<InputState>,
) -> Subscription {
    let weak = cx.weak_entity();
    window.subscribe(input, cx, move |_, event: &InputEvent, _window, app| {
        if !matches!(event, InputEvent::PressEnter { .. }) {
            return;
        }
        let Some(shell) = weak.upgrade() else {
            return;
        };
        shell.update(app, |this, cx| {
            if this.mcp_form_open {
                this.submit_mcp(cx);
                cx.notify();
            }
        });
    })
}

impl Shell {
    pub(crate) fn mcp_form(&self, theme: &Theme, weak: WeakEntity<Self>) -> AnyElement {
        let submit_target = weak.clone();
        let cancel_target = weak.clone();
        let title = if self.mcp_editing.is_some() {
            tr(self.lang, "mcpFormEdit")
        } else {
            tr(self.lang, "mcpFormCreate")
        };
        let submit_label = if self.mcp_editing.is_some() {
            tr(self.lang, "mcpFormUpdate")
        } else {
            tr(self.lang, "mcpFormSave")
        };
        let caption = |text: &'static str| {
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(text)
        };

        let transport_label = mcp_transport_label(&self.mcp_transport);
        let transport_options: Vec<SelectOption> = dao_rs::MCP_TRANSPORTS
            .into_iter()
            .map(|transport| {
                let target = weak.clone();
                let picked = transport.to_string();
                let placeholder = mcp_target_placeholder(transport, self.lang);
                SelectOption {
                    label: mcp_transport_label(transport),
                    active: self.mcp_transport == transport,
                    pick: Rc::new(move |_, window, cx| {
                        let picked = picked.clone();
                        let placeholder = placeholder.clone();
                        let _ = target.update(cx, |this, cx| {
                            this.mcp_transport = picked;
                            this.llm_form_inputs.mcp_target.update(cx, |state, cx| {
                                state.set_placeholder(placeholder, window, cx);
                            });
                            cx.notify();
                        });
                    }),
                }
            })
            .collect();

        let mut form = v_flex()
            .gap_3()
            .child(div().text_sm().child(title))
            .child(
                v_flex()
                    .gap_1()
                    .child(caption(tr(self.lang, "mcpFormName")))
                    .child(Input::new(&self.llm_form_inputs.mcp_name).cleanable(true)),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(caption(tr(self.lang, "mcpFormDescription")))
                    .child(Input::new(&self.llm_form_inputs.mcp_description).cleanable(true)),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(caption(tr(self.lang, "mcpFormTransport")))
                    .child(dropdown_button(
                        "mcp-transport",
                        transport_label,
                        transport_options,
                        Anchor::TopLeft,
                    )),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(caption(tr(self.lang, "mcpFormTarget")))
                    .child(Input::new(&self.llm_form_inputs.mcp_target).cleanable(true)),
            );
        // 提交被拒时遮罩还盖着整页，红字必须画在卡片里。
        if let Some(error) = &self.mcp_write_error {
            form = form.child(div().text_xs().text_color(theme.red).child(error.clone()));
        }
        form.child(
            h_flex()
                .gap_2()
                .child(
                    action_button(theme, submit_label, false)
                        .id("submit-mcp")
                        .click(theme, move |_, _, app| {
                            let _ = submit_target.update(app, |this, cx| {
                                this.submit_mcp(cx);
                                cx.notify();
                            });
                        }),
                )
                .child(
                    action_button(theme, tr(self.lang, "modelFormCancel"), false)
                        .id("cancel-mcp")
                        .click(theme, move |_, _, app| {
                            let _ = cancel_target.update(app, |this, cx| {
                                this.cancel_mcp_form();
                                cx.notify();
                            });
                        }),
                ),
        )
        .into_any_element()
    }
}
