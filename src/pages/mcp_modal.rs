//! The MCP page's create/edit form, remove confirm, and read-only view layers.
//!
//! The probe result lives in `mcp_probe_modal.rs` so this file stays comfortably under
//! the 700-line limit.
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

    /// 查看 MCP 服务的只读模态层：名称、ID、传输方式、命令 / URL、描述与时间。
    ///
    /// 形状照同页的表单 / 移除确认层：挂在窗口根上，遮罩可点即收，卡片自己
    /// `occlude`。内容抄的是点「查看」那一刻的快照。
    pub(crate) fn mcp_view_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let Some(server) = &self.mcp_view else {
            return div().into_any_element();
        };
        let weak: WeakEntity<Self> = cx.weak_entity();
        let dismiss_target = weak.clone();
        let close_target = weak;
        let transport = mcp_transport_label(&server.transport);
        let basic = v_flex()
            .w_full()
            .gap_2()
            .child(view_section(theme, tr(self.lang, "taskDetailBasic")))
            .child(detail_row(
                theme,
                tr(self.lang, "mcpListName"),
                view_value(&server.name),
            ))
            .child(detail_row(
                theme,
                tr(self.lang, "guiMcpId"),
                view_mono_value(theme, &server.mcp_id),
            ))
            .child(detail_row(
                theme,
                tr(self.lang, "mcpListTransport"),
                view_value(&transport),
            ))
            .child(detail_row(
                theme,
                tr(self.lang, "mcpListTarget"),
                view_mono_value(theme, &server.target),
            ))
            .child(detail_row(
                theme,
                tr(self.lang, "mcpListDescription"),
                view_value(&server.description),
            ));
        let timestamps = v_flex()
            .w_full()
            .gap_2()
            .child(view_section(theme, tr(self.lang, "guiTimestamps")))
            .child(detail_row(
                theme,
                tr(self.lang, "taskListColumnCreated"),
                view_value(&view_time(&server.created_at)),
            ))
            .child(detail_row(
                theme,
                tr(self.lang, "memoryListUpdated"),
                view_value(&view_time(&server.updated_at)),
            ));
        let title = if server.name.trim().is_empty() {
            "-"
        } else {
            server.name.trim()
        };
        let card = v_flex()
            .id("mcp-view-card")
            .occlude()
            .w(px(MCP_VIEW_WIDTH))
            .max_h_full()
            .overflow_y_scroll()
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
                            .gap_1()
                            .min_w(px(0.))
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .whitespace_normal()
                                    .child(title.to_string()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(tr(self.lang, "guiMcpViewHint")),
                            ),
                    )
                    .child(
                        action_button(theme, tr(self.lang, "dialogClose"), false)
                            .id("close-mcp-view")
                            .click(theme, move |_, _, app| {
                                let _ = close_target.update(app, |this, cx| {
                                    this.cancel_mcp_view();
                                    cx.notify();
                                });
                            }),
                    ),
            )
            .child(
                v_flex()
                    .w_full()
                    .gap_4()
                    .pt_4()
                    .child(basic)
                    .child(timestamps),
            );
        div()
            .id("mcp-view-modal")
            .absolute()
            .inset_0()
            .occlude()
            .child(
                div()
                    .id("mcp-view-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(theme.overlay)
                    .on_any_mouse_down(move |_, _, app| {
                        let _ = dismiss_target.update(app, |this, cx| {
                            this.cancel_mcp_view();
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

    /// 点「查看」：把这一行抄进只读模态层；找不到就什么都不开。
    pub(crate) fn open_mcp_view(&mut self, mcp_id: &str) {
        let Some(server) = mcp_view_snapshot(&self.data.mcp_servers, mcp_id) else {
            return;
        };
        self.mcp_form_open = false;
        self.mcp_editing = None;
        self.mcp_delete_pending = None;
        self.mcp_probe = None;
        self.mcp_write_error = None;
        self.mcp_view = Some(server);
    }

    /// 关闭查看层 / 点遮罩：只收层，不写库。
    pub(crate) fn cancel_mcp_view(&mut self) {
        self.mcp_view = None;
    }
}

/// 打开查看层前先抄下这一行：之后列表刷新不会换掉层里的内容。
pub(crate) fn mcp_view_snapshot(servers: &[McpServer], mcp_id: &str) -> Option<McpServer> {
    servers
        .iter()
        .find(|server| server.mcp_id == mcp_id)
        .cloned()
}
