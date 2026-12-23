//! MCP 表单：新建与编辑共用一张，字段与 `McpServerManager.jsx` 的对话框一致。
//!
//! 从 `pages/mcp.rs` 搬来：那一页已接近 700 行，而表单是其中能整块搬走的部分。
//! 这一块只画内容：边框、底色与遮罩由 `Shell::mcp_modal` 的卡片给。

use crate::*;

impl Shell {
    pub(crate) fn mcp_form(&self, theme: &Theme, weak: WeakEntity<Self>) -> AnyElement {
        let submit_target = weak.clone();
        let cancel_target = weak.clone();
        let title = match &self.mcp_editing {
            None => tr(self.lang, "mcpFormCreate").to_string(),
            Some(mcp_id) => self
                .data
                .mcp_servers
                .iter()
                .find(|server| &server.mcp_id == mcp_id)
                .map(|server| trf(self.lang, "guiEditingName", &[&server.name]))
                .unwrap_or_else(|| tr(self.lang, "mcpFormEdit").to_string()),
        };
        let submit_label = if self.mcp_editing.is_some() {
            tr(self.lang, "mcpFormSave")
        } else {
            tr(self.lang, "guiCreate")
        };
        let caption = |text: &'static str| {
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(text)
        };

        let mut transport_chips = h_flex().flex_wrap().gap_1();
        for transport in dao_rs::MCP_TRANSPORTS {
            let selected = transport == self.mcp_transport;
            let target = weak.clone();
            let clicked = transport.to_string();
            transport_chips = transport_chips.child(
                div()
                    .id(SharedString::from(format!("mcp-transport-{transport}")))
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(if selected {
                        theme.primary
                    } else {
                        theme.border
                    })
                    .text_color(if selected {
                        theme.primary
                    } else {
                        theme.muted_foreground
                    })
                    .text_xs()
                    .cursor_pointer()
                    .child(transport)
                    .click(theme, move |_, _, app| {
                        let clicked = clicked.clone();
                        let _ = target.update(app, |this, cx| {
                            this.mcp_transport = clicked;
                            cx.notify();
                        });
                    }),
            );
        }

        let mut form = v_flex()
            .gap_3()
            .child(div().text_sm().child(title))
            .child(
                v_flex()
                    .gap_1()
                    .child(caption(tr(self.lang, "guiMcpNamePlaceholder")))
                    .child(Input::new(&self.llm_form_inputs.mcp_name).cleanable(true)),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(caption(tr(self.lang, "mcpFormTransport")))
                    .child(transport_chips),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(caption(tr(self.lang, "guiMcpTargetLongPlaceholder")))
                    .child(Input::new(&self.llm_form_inputs.mcp_target).cleanable(true)),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(caption(tr(self.lang, "guiMcpDescriptionLongPlaceholder")))
                    .child(Input::new(&self.llm_form_inputs.mcp_description).cleanable(true)),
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
