//! The MCP services page and its form: name, transport, target.
//!
//! No probe and no tool call: both need to speak the protocol to a child
//! process, which this port does not do (ADR-037).

use crate::*;

impl Shell {
    /// MCP 集市。连接测试与工具试调（`/probe`、`/tools/{name}/test`）不在这里：
    /// 那两条要起子进程并说一个协议，桌面端这一轮还没接（ADR-038）。
    pub(crate) fn mcp_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let data = &self.data;

        let mut toolbar = h_flex().items_center().gap_3();
        if self.writable {
            let target = weak.clone();
            toolbar = toolbar.child(
                action_button(theme, tr(self.lang, "mcpFormCreate"), false)
                    .id("new-mcp")
                    .click(theme, move |_, window, app| {
                        let _ = target.update(app, |this, cx| {
                            this.open_mcp_create(window, cx);
                            cx.notify();
                        });
                    }),
            );
        }
        if let Some(error) = &self.mcp_write_error {
            toolbar = toolbar.child(div().text_xs().text_color(theme.red).child(error.clone()));
        }

        let mut rows = v_flex();
        let query = self.mcp_search.read(cx).value().to_string();
        let visible: Vec<&McpServer> = data
            .mcp_servers
            .iter()
            .filter(|server| mcp_matches(&query, server))
            .collect();
        if data.mcp_servers.is_empty() {
            rows = rows.child(empty_note(theme, tr(self.lang, "mcpListEmpty")));
        } else if visible.is_empty() {
            rows = rows.child(empty_note(theme, tr(self.lang, "managerSearchNoMatch")));
        }
        for server in &visible {
            let mut row = h_flex()
                .items_center()
                .px_4()
                .py_2()
                .border_b_1()
                .border_color(theme.border)
                .child(
                    div()
                        .w(px(MCP_NAME_WIDTH))
                        .min_w(px(0.))
                        .flex_shrink_0()
                        .text_sm()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .pr_4()
                        .child(server.name.clone()),
                )
                .child(
                    div()
                        .w(px(MCP_TRANSPORT_WIDTH))
                        .flex_shrink_0()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(server.transport.clone()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .pr_4()
                        .child(dash_if_empty(&server.target)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .pr_4()
                        .child(dash_if_empty(&server.description)),
                );

            if self.writable {
                let mcp_id = server.mcp_id.clone();
                let edit_id = server.mcp_id.clone();
                let delete_id = server.mcp_id.clone();
                let edit_target = weak.clone();
                let delete_target = weak.clone();
                let armed = self.confirm_mcp_delete.as_deref() == Some(mcp_id.as_str());
                row = row.child(row_actions(
                    theme,
                    self.lang,
                    "mcp",
                    &mcp_id,
                    armed,
                    true,
                    MCP_ACTIONS_WIDTH,
                    move |window, app| {
                        let _ = edit_target.update(app, |this, cx| {
                            this.open_mcp_editor(edit_id.clone(), window, cx);
                            cx.notify();
                        });
                    },
                    move |_, app| {
                        let mcp_id = delete_id.clone();
                        let _ = delete_target.update(app, |this, cx| {
                            this.click_delete_mcp(mcp_id);
                            cx.notify();
                        });
                    },
                ));
            }
            rows = rows.child(row);
        }

        let mut page = v_flex()
            .id("mcp-scroll")
            .flex_1()
            .gap_4()
            .overflow_y_scroll()
            .track_scroll(&self.mcp_scroll)
            .child(toolbar)
            .child(manager_search_bar(
                theme,
                &self.mcp_search,
                visible.len(),
                data.mcp_servers.len(),
                self.lang,
            ));
        if self.mcp_form_open {
            page = page.child(self.mcp_form(theme, weak.clone()));
        }
        page.child(
            table_frame(theme)
                .child(mcp_header(theme, self.writable, self.lang))
                .child(rows),
        )
        .into_any_element()
    }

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

        v_flex()
            .gap_3()
            .p_4()
            .rounded_lg()
            .border_1()
            .border_color(theme.border)
            .bg(theme.muted)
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
            )
            .child(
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
                                    this.mcp_form_open = false;
                                    this.mcp_editing = None;
                                    this.mcp_write_error = None;
                                    cx.notify();
                                });
                            }),
                    ),
            )
            .into_any_element()
    }

    pub(crate) fn reload_mcp(&mut self) -> Result<(), String> {
        let Some(store) = &self.store else {
            return Ok(());
        };
        let lang = self.lang;
        self.data.mcp_servers = store
            .list_mcp_servers()
            .map_err(|error| trf(lang, "guiLoadMcpFailed", &[&error.to_string()]))?;
        Ok(())
    }

    pub(crate) fn open_mcp_create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.mcp_form_open = true;
        self.mcp_editing = None;
        self.mcp_write_error = None;
        self.confirm_mcp_delete = None;
        self.mcp_transport = "stdio".to_string();
        for input in [
            &self.llm_form_inputs.mcp_name,
            &self.llm_form_inputs.mcp_description,
            &self.llm_form_inputs.mcp_target,
        ] {
            input.update(cx, |state, cx| state.set_value("", window, cx));
        }
    }

    pub(crate) fn open_mcp_editor(
        &mut self,
        mcp_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let server = self
            .data
            .mcp_servers
            .iter()
            .find(|server| server.mcp_id == mcp_id)
            .cloned();
        let Some(server) = server else {
            self.mcp_write_error = Some("MCP server not found.".to_string());
            return;
        };
        self.mcp_form_open = true;
        self.mcp_editing = Some(server.mcp_id.clone());
        self.mcp_write_error = None;
        self.confirm_mcp_delete = None;
        self.mcp_transport = server.transport.clone();
        self.llm_form_inputs.mcp_name.update(cx, |state, cx| {
            state.set_value(server.name.clone(), window, cx)
        });
        self.llm_form_inputs
            .mcp_description
            .update(cx, |state, cx| {
                state.set_value(server.description.clone(), window, cx)
            });
        self.llm_form_inputs.mcp_target.update(cx, |state, cx| {
            state.set_value(server.target.clone(), window, cx)
        });
    }

    pub(crate) fn submit_mcp(&mut self, cx: &mut Context<Self>) {
        self.mcp_write_error = None;
        if !self.writable {
            self.mcp_write_error = Some(tr(self.lang, "guiReadOnlyNoWrite").to_string());
            return;
        }
        // `McpServerManager.jsx` refuses a blank name before posting; the create
        // route has `min_length=1` too (the update route does not, but the form is
        // the same one, so an edit cannot clear it either).
        let name = self
            .llm_form_inputs
            .mcp_name
            .read(cx)
            .value()
            .trim()
            .to_string();
        if name.is_empty() {
            self.mcp_write_error = Some(tr(self.lang, "memoryNameRequired").to_string());
            return;
        }
        let description = self
            .llm_form_inputs
            .mcp_description
            .read(cx)
            .value()
            .to_string();
        let target = self.llm_form_inputs.mcp_target.read(cx).value().to_string();
        let transport = self.mcp_transport.clone();
        let editing = self.mcp_editing.clone();

        let written = self.store.as_ref().map(|store| match &editing {
            None => store
                .create_mcp_server(dao_rs::McpServerInput {
                    name,
                    description,
                    transport,
                    target,
                })
                .map(|_| ()),
            Some(mcp_id) => store
                .update_mcp_server(
                    mcp_id,
                    dao_rs::McpServerPatch {
                        name: Some(name),
                        description: Some(description),
                        transport: Some(transport),
                        target: Some(target),
                    },
                )
                .map(|_| ()),
        });
        match written {
            None => {}
            Some(Err(error)) => self.mcp_write_error = Some(error.detail()),
            Some(Ok(())) => {
                self.mcp_form_open = false;
                self.mcp_editing = None;
                if let Err(error) = self.reload_mcp() {
                    self.mcp_write_error = Some(error);
                }
            }
        }
    }

    pub(crate) fn click_delete_mcp(&mut self, mcp_id: String) {
        self.mcp_write_error = None;
        if self.confirm_mcp_delete.as_deref() != Some(mcp_id.as_str()) {
            self.confirm_mcp_delete = Some(mcp_id);
            return;
        }
        let result = self
            .store
            .as_ref()
            .map(|store| store.delete_mcp_server(&mcp_id));
        self.confirm_mcp_delete = None;
        match result {
            None => {}
            Some(Err(error)) => self.mcp_write_error = Some(error.detail()),
            Some(Ok(())) => {
                if self.mcp_editing.as_deref() == Some(mcp_id.as_str()) {
                    self.mcp_form_open = false;
                    self.mcp_editing = None;
                }
                if let Err(error) = self.reload_mcp() {
                    self.mcp_write_error = Some(error);
                }
            }
        }
    }
}
