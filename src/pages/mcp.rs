//! The MCP services page: the list, the two desktop filter dropdowns in front of
//! the search box, and the row's four actions (查看 / 测试连接 / 编辑 / 删除).
//!
//! The row mirrors the source's `McpServerManager.jsx`: the web page probes a
//! server (`POST /{id}/probe`), edits it, removes it with a confirm dialog. The
//! form and the remove confirm are window-level modal layers now (user asked for
//! the same interaction the models page got), and the probe runs on a background
//! thread — a cold `npx` must not freeze the window while it downloads.
//!
//! ADR-038 recorded the probe as deliberately left out of this port; that
//! decision is superseded: the page is expected to offer 测试连接 like the web
//! UI, and `crates/mcp-probe` answers it.

use std::rc::Rc;

use crate::forms::mcp::{McpDraftError, mcp_target_placeholder, normalize_mcp_draft};
use crate::*;

impl Shell {
    /// 标题行右端的两枚按钮：刷新与新增（用户指定，与模型页同一形状）。
    ///
    /// 刷新重读整个列表：别的进程（web 端）也在写这个库，所以它一直在。
    pub(crate) fn mcp_header_actions(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let refresh_target = weak.clone();
        let create_target = weak;
        h_flex()
            .items_center()
            .gap_3()
            .child(
                action_button(theme, tr(self.lang, "mcpListRefresh"), false)
                    .id("refresh-mcp")
                    .click(theme, move |_, _, app| {
                        let _ = refresh_target.update(app, |this, cx| {
                            this.mcp_write_error = this.reload_mcp().err();
                            // 重读之后，待确认的那个 id 可能已经不在了；留着它会让
                            // 确认层指着一行已经消失的服务（ADR-079 的同一理由）。
                            this.mcp_delete_pending = None;
                            cx.notify();
                        });
                    }),
            )
            .child(
                action_button(theme, tr(self.lang, "mcpFormCreate"), false)
                    .id("new-mcp")
                    .click(theme, move |_, window, app| {
                        let _ = create_target.update(app, |this, cx| {
                            this.open_mcp_create(window, cx);
                            cx.notify();
                        });
                    }),
            )
            .into_any_element()
    }

    pub(crate) fn mcp_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let data = &self.data;

        let mut rows = v_flex();
        let query = self.mcp_search.read(cx).value().to_string();
        let scope = self.mcp_search_scope;
        let transport_filter = self.mcp_filter_transport.clone();
        let visible: Vec<&McpServer> = data
            .mcp_servers
            .iter()
            .filter(|server| {
                mcp_scope_matches(&query, scope, server)
                    && mcp_transport_matches(transport_filter.as_deref(), server)
            })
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
                        .font_weight(FontWeight::SEMIBOLD)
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
                        .font_family(theme.mono_font_family.clone())
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .pr_2()
                        .child(mcp_transport_label(&server.transport)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .font_family(theme.mono_font_family.clone())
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

            let mcp_id = server.mcp_id.clone();
            let view_id = server.mcp_id.clone();
            let probe_id = server.mcp_id.clone();
            let edit_id = server.mcp_id.clone();
            let delete_id = server.mcp_id.clone();
            let view_target = weak.clone();
            let probe_target = weak.clone();
            let edit_target = weak.clone();
            let delete_target = weak.clone();
            row = row.child(mcp_row_actions(
                theme,
                self.lang,
                &mcp_id,
                MCP_ACTIONS_WIDTH,
                move |_, app| {
                    let mcp_id = view_id.clone();
                    let _ = view_target.update(app, |this, cx| {
                        this.open_mcp_view(&mcp_id);
                        cx.notify();
                    });
                },
                move |_, app| {
                    let mcp_id = probe_id.clone();
                    let _ = probe_target.update(app, |this, cx| {
                        this.start_mcp_probe(mcp_id, cx);
                    });
                },
                move |window, app| {
                    let _ = edit_target.update(app, |this, cx| {
                        this.open_mcp_editor(edit_id.clone(), window, cx);
                        cx.notify();
                    });
                },
                move |_, app| {
                    let mcp_id = delete_id.clone();
                    let _ = delete_target.update(app, |this, cx| {
                        this.open_mcp_delete(mcp_id);
                        cx.notify();
                    });
                },
            ));
            rows = rows.child(row);
        }

        let mut page = v_flex()
            .id("mcp-scroll")
            .flex_1()
            .gap_4()
            .overflow_y_scroll()
            .track_scroll(&self.mcp_scroll);
        // 写失败的提示留在页内第一行：按钮已经挪到标题行右侧，理由同提供商页
        // （ADR-066）——红字跟着上去会把标题挤走。
        if !self.window_modal_open()
            && let Some(error) = &self.mcp_write_error
        {
            page = page.child(div().text_xs().text_color(theme.red).child(error.clone()));
        }
        page = page.child(self.mcp_filter_bar(
            theme,
            visible.len(),
            data.mcp_servers.len(),
            weak.clone(),
        ));
        page.child(
            table_frame(theme)
                .child(mcp_header(theme, self.lang))
                .child(rows),
        )
        .into_any_element()
    }

    /// 搜索行：两枚下拉在输入框**前边**（用户指定）。传输方式是三档加「全部」，
    /// 搜索范围是四档。收起时写**当前值**（`传输方式 · stdio`），不点开也知道在
    /// 筛什么；展开方向朝下（`Anchor::TopLeft`，这一行在窗口顶部）。
    fn mcp_filter_bar(
        &self,
        theme: &Theme,
        matched: usize,
        total: usize,
        weak: WeakEntity<Self>,
    ) -> AnyElement {
        let all_label = tr(self.lang, "modelFilterAll");
        let selected_transport = self.mcp_filter_transport.clone();

        let mut transport_options = Vec::with_capacity(dao_rs::MCP_TRANSPORTS.len() + 1);
        {
            let all_target = weak.clone();
            transport_options.push(SelectOption {
                label: all_label.to_string(),
                active: selected_transport.is_none(),
                pick: Rc::new(move |_, _, cx| {
                    let _ = all_target.update(cx, |this, cx| {
                        this.mcp_filter_transport = None;
                        cx.notify();
                    });
                }),
            });
            for transport in dao_rs::MCP_TRANSPORTS {
                let target = weak.clone();
                let value = transport.to_string();
                transport_options.push(SelectOption {
                    label: value.clone(),
                    active: selected_transport.as_deref() == Some(transport),
                    pick: Rc::new(move |_, _, cx| {
                        let value = value.clone();
                        let _ = target.update(cx, |this, cx| {
                            this.mcp_filter_transport = Some(value);
                            cx.notify();
                        });
                    }),
                });
            }
        }
        let transport_value = selected_transport
            .clone()
            .unwrap_or_else(|| all_label.to_string());
        let transport_label = format!("{} · {transport_value}", tr(self.lang, "mcpFormTransport"));

        let scope = self.mcp_search_scope;
        let scope_options: Vec<SelectOption> = McpSearchScope::OPTIONS
            .into_iter()
            .map(|choice| {
                let target = weak.clone();
                SelectOption {
                    label: choice.label(self.lang).to_string(),
                    active: choice == scope,
                    pick: Rc::new(move |_, _, cx| {
                        let _ = target.update(cx, |this, cx| {
                            this.mcp_search_scope = choice;
                            cx.notify();
                        });
                    }),
                }
            })
            .collect();
        let scope_label = format!(
            "{} · {}",
            tr(self.lang, "skillSearchScopeLabel"),
            scope.label(self.lang)
        );

        // 长语言下这一行会超过窗口宽度：折行而不是把输入框推出窗口
        // （ADR-064 的 `min-width: auto` 教训）。
        h_flex()
            .items_center()
            .flex_wrap()
            .gap_3()
            .child(dropdown_button(
                "mcp-filter-transport",
                transport_label,
                transport_options,
                Anchor::TopLeft,
            ))
            .child(dropdown_button(
                "mcp-filter-scope",
                scope_label,
                scope_options,
                Anchor::TopLeft,
            ))
            .child(
                div().w(px(320.)).child(
                    Input::new(&self.mcp_search).cleanable(true).prefix(
                        Icon::new(gpui_kit::assets::IconName::Search)
                            .size(px(14.))
                            .text_color(theme.muted_foreground),
                    ),
                ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(format!(
                        "{} {matched}/{total}",
                        tr(self.lang, "managerSearchResult")
                    )),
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
        let lang = self.lang;
        self.mcp_form_open = true;
        self.mcp_editing = None;
        self.mcp_write_error = None;
        self.mcp_delete_pending = None;
        self.mcp_view = None;
        self.mcp_probe = None;
        self.mcp_transport = "stdio".to_string();
        let target_placeholder = mcp_target_placeholder("stdio", lang);
        self.llm_form_inputs.mcp_name.update(cx, |state, cx| {
            state.set_placeholder(tr(lang, "mcpFormNamePlaceholder"), window, cx);
            state.set_value("", window, cx);
            state.focus(window, cx);
        });
        self.llm_form_inputs
            .mcp_description
            .update(cx, |state, cx| {
                state.set_placeholder(tr(lang, "mcpFormDescriptionPlaceholder"), window, cx);
                state.set_value("", window, cx);
            });
        self.llm_form_inputs.mcp_target.update(cx, |state, cx| {
            state.set_placeholder(target_placeholder, window, cx);
            state.set_value("", window, cx);
        });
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
        let lang = self.lang;
        self.mcp_form_open = true;
        self.mcp_editing = Some(server.mcp_id.clone());
        self.mcp_write_error = None;
        self.mcp_delete_pending = None;
        self.mcp_view = None;
        self.mcp_probe = None;
        self.mcp_transport = if server.transport.is_empty() {
            "stdio".to_string()
        } else {
            server.transport.clone()
        };
        let target_placeholder = mcp_target_placeholder(&self.mcp_transport, lang);
        self.llm_form_inputs.mcp_name.update(cx, |state, cx| {
            state.set_placeholder(tr(lang, "mcpFormNamePlaceholder"), window, cx);
            state.set_value(server.name.clone(), window, cx);
            state.focus(window, cx);
        });
        self.llm_form_inputs
            .mcp_description
            .update(cx, |state, cx| {
                state.set_placeholder(tr(lang, "mcpFormDescriptionPlaceholder"), window, cx);
                state.set_value(server.description.clone(), window, cx);
            });
        self.llm_form_inputs.mcp_target.update(cx, |state, cx| {
            state.set_placeholder(target_placeholder, window, cx);
            state.set_value(server.target.clone(), window, cx);
        });
    }

    pub(crate) fn submit_mcp(&mut self, cx: &mut Context<Self>) {
        self.mcp_write_error = None;
        let name = self.llm_form_inputs.mcp_name.read(cx).value().to_string();
        let description = self
            .llm_form_inputs
            .mcp_description
            .read(cx)
            .value()
            .to_string();
        let target = self.llm_form_inputs.mcp_target.read(cx).value().to_string();
        let transport = self.mcp_transport.clone();
        let editing = self.mcp_editing.clone();
        let draft = match normalize_mcp_draft(&name, &description, &transport, &target) {
            Ok(draft) => draft,
            Err(error) => {
                let key = match error {
                    McpDraftError::NameRequired => "mcpNameRequired",
                    McpDraftError::TargetRequired => "mcpTargetRequired",
                };
                self.mcp_write_error = Some(tr(self.lang, key).to_string());
                return;
            }
        };

        let written = self.store.as_ref().map(|store| match &editing {
            None => store.create_mcp_server(draft).map(|_| ()),
            Some(mcp_id) => store
                .update_mcp_server(
                    mcp_id,
                    dao_rs::McpServerPatch {
                        name: Some(draft.name),
                        description: Some(draft.description),
                        transport: Some(draft.transport),
                        target: Some(draft.target),
                    },
                )
                .map(|_| ()),
        });
        match written {
            None => {}
            Some(Err(error)) => self.mcp_write_error = Some(error.detail()),
            Some(Ok(())) => {
                self.cancel_mcp_form();
                if let Err(error) = self.reload_mcp() {
                    self.mcp_write_error = Some(error);
                }
            }
        }
    }

    /// 行上「测试连接」：先起层（画「连接中…」），探测放到后台线程，跑完按
    /// `(mcp_id, epoch)` 回填。层开着的时候表单与确认层都收起——同一时刻整扇窗
    /// 只有最上面那一层说话。
    pub(crate) fn start_mcp_probe(&mut self, mcp_id: String, cx: &mut Context<Self>) {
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
        self.mcp_form_open = false;
        self.mcp_editing = None;
        self.mcp_delete_pending = None;
        self.mcp_view = None;
        self.mcp_write_error = None;
        self.mcp_probe_epoch = self.mcp_probe_epoch.wrapping_add(1);
        self.mcp_probe = Some(McpProbeState {
            mcp_id: server.mcp_id.clone(),
            name: server.name.clone(),
            transport: server.transport.clone(),
            target: server.target.clone(),
            running: true,
            result: None,
            test: McpToolTestState::default(),
        });
        cx.notify();

        let epoch = self.mcp_probe_epoch;
        let transport = server.transport;
        let target = server.target;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { mcp_probe::probe(&transport, &target) })
                .await;
            if let Some(shell) = this.upgrade() {
                shell.update(cx, |this, cx| {
                    if this.mcp_probe_epoch == epoch {
                        if let Some(probe) = this.mcp_probe.as_mut() {
                            probe.running = false;
                            probe.result = Some(result);
                        }
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    /// 关掉结果层 / 点遮罩。后台线程还在跑也没关系：层关了 `mcp_probe` 就是
    /// `None`，迟到的结果无处可写。
    pub(crate) fn close_mcp_probe(&mut self) {
        self.mcp_probe = None;
    }

    /// 取消 / 点遮罩：只收层，什么都不写。表单的三个字段留着，下次打开会重新填。
    pub(crate) fn cancel_mcp_form(&mut self) {
        self.mcp_form_open = false;
        self.mcp_editing = None;
        self.mcp_write_error = None;
    }

    /// 点「移除」：不写库，只把这一行挂到确认层上。
    ///
    /// 名字跟着存，是为了问句能指着用户点的那一行——列表被别的进程改过时也一样。
    pub(crate) fn open_mcp_delete(&mut self, mcp_id: String) {
        self.mcp_write_error = None;
        self.mcp_form_open = false;
        self.mcp_editing = None;
        self.mcp_probe = None;
        self.mcp_view = None;
        let name = self
            .data
            .mcp_servers
            .iter()
            .find(|server| server.mcp_id == mcp_id)
            .map(|server| server.name.clone())
            .unwrap_or_default();
        self.mcp_delete_pending = Some((mcp_id, name));
    }

    /// 取消 / 点遮罩：什么都不做，确认层收起。
    pub(crate) fn cancel_mcp_delete(&mut self) {
        self.mcp_delete_pending = None;
    }

    /// 确认：按 `mcp_delete_pending` 里那个 id 落库。
    ///
    /// 失败时先收层、红字留在页内——遮罩还盖着的话那句话没人看得见（ADR-070）。
    pub(crate) fn confirm_mcp_delete(&mut self) {
        let Some((mcp_id, _)) = self.mcp_delete_pending.take() else {
            return;
        };
        self.mcp_write_error = None;
        let result = self
            .store
            .as_ref()
            .map(|store| store.delete_mcp_server(&mcp_id));
        match result {
            None => {}
            Some(Err(error)) => self.mcp_write_error = Some(error.detail()),
            Some(Ok(())) => {
                if self.mcp_editing.as_deref() == Some(mcp_id.as_str()) {
                    self.cancel_mcp_form();
                }
                if self
                    .mcp_probe
                    .as_ref()
                    .is_some_and(|probe| probe.mcp_id == mcp_id)
                {
                    self.close_mcp_probe();
                }
                if self
                    .mcp_view
                    .as_ref()
                    .is_some_and(|server| server.mcp_id == mcp_id)
                {
                    self.cancel_mcp_view();
                }
                if let Err(error) = self.reload_mcp() {
                    self.mcp_write_error = Some(error);
                }
            }
        }
    }
}

/// The MCP row's four chips: 查看 / 测试连接 / 编辑 / 删除.
///
/// 查看放在最前，与其它管理表一致；测试连接保留在源 Web 端的前排位置。四枚都走
/// `row_action_chip`，与模型 / 提供商 / 智能体 / 工作区行的按钮形状一致。
#[allow(clippy::too_many_arguments)]
fn mcp_row_actions(
    theme: &Theme,
    lang: Lang,
    row_id: &str,
    width: f32,
    on_view: impl Fn(&mut Window, &mut App) + 'static,
    on_probe: impl Fn(&mut Window, &mut App) + 'static,
    on_edit: impl Fn(&mut Window, &mut App) + 'static,
    on_delete: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let chip = |slot: &'static str, label: &'static str| {
        row_action_chip(theme, slot, "mcp", row_id, label, false, false)
    };
    h_flex()
        .w(px(width))
        .flex_shrink_0()
        .gap_2()
        .items_center()
        .justify_end()
        .child(
            chip("view", tr(lang, "guiView"))
                .click(theme, move |_, window, app| on_view(window, app)),
        )
        .child(
            chip("probe", tr(lang, "mcpProbeRun"))
                .click(theme, move |_, window, app| on_probe(window, app)),
        )
        .child(
            chip("edit", tr(lang, "modelEdit"))
                .click(theme, move |_, window, app| on_edit(window, app)),
        )
        .child(
            chip("delete", tr(lang, "modelDelete"))
                .click(theme, move |_, window, app| on_delete(window, app)),
        )
        .into_any_element()
}
