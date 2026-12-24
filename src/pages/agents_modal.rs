//! 智能体页的模态层：新建 / 编辑表单、查看详情与移除确认（ADR-108/332）。

use crate::*;

impl Shell {
    /// 新建 / 编辑智能体的模态层（ADR-108）。
    ///
    /// 形状照工作区页（ADR-083）：挂在窗口根上，页面自己的滚动容器会把 `absolute`
    /// 的子元素裁在表格那一格里；卡片自己 `occlude`，遮罩是它的兄弟节点、画在下面，
    /// 点遮罩即收起，点卡片则断在卡片那一层。
    pub(crate) fn agent_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let dismiss_target = weak.clone();
        div()
            .id("agent-modal")
            .absolute()
            .inset_0()
            .occlude()
            .child(
                div()
                    .id("agent-modal-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(theme.overlay)
                    .on_any_mouse_down(move |_, _, app| {
                        let _ = dismiss_target.update(app, |this, cx| {
                            this.cancel_agent_form();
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
                            .id("agent-modal-card")
                            .occlude()
                            .w(px(AGENT_MODAL_WIDTH))
                            .max_h_full()
                            .overflow_y_scroll()
                            .p_4()
                            .rounded_lg()
                            .border_1()
                            .border_color(theme.border)
                            .bg(theme.background)
                            .child(self.agent_form(theme, weak)),
                    ),
            )
            .into_any_element()
    }

    /// 查看智能体的只读模态层：基础信息、系统提示词、工具 / 技能 / MCP 与时间。
    ///
    /// 形状照同页的表单 / 移除确认层：挂在窗口根上，遮罩可点即收，卡片自己
    /// `occlude`。内容抄的是点「查看」那一刻的快照。
    pub(crate) fn agent_view_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let Some(agent) = &self.agent_view else {
            return div().into_any_element();
        };
        let weak: WeakEntity<Self> = cx.weak_entity();
        let dismiss_target = weak.clone();
        let close_target = weak;
        let basic = v_flex()
            .w_full()
            .gap_2()
            .child(view_section(theme, tr(self.lang, "taskDetailBasic")))
            .child(detail_row(
                theme,
                tr(self.lang, "agentListName"),
                view_value(&agent_display_name(agent, self.lang)),
            ))
            .child(detail_row(
                theme,
                tr(self.lang, "guiAgentId"),
                view_mono_value(theme, &agent.agent_id),
            ))
            .child(detail_row(
                theme,
                tr(self.lang, "agentFormIcon"),
                view_mono_value(theme, &agent.icon),
            ))
            .child(detail_row(
                theme,
                tr(self.lang, "agentFormDescription"),
                view_lines(&agent.description),
            ))
            .child(detail_row(
                theme,
                tr(self.lang, "agentBuiltin"),
                view_flag(theme, agent.is_builtin, self.lang),
            ));
        let prompt = v_flex()
            .w_full()
            .gap_2()
            .child(view_section(theme, tr(self.lang, "agentFormPrompt")))
            .child(view_text_block(theme, &agent.system_prompt));
        let config = v_flex()
            .w_full()
            .gap_2()
            .child(view_section(theme, tr(self.lang, "guiCapabilities")))
            .child(detail_row(
                theme,
                tr(self.lang, "agentListTools"),
                view_lines(&agent_tools_summary(agent.tool_names.as_deref(), self.lang)),
            ))
            .child(detail_row(
                theme,
                tr(self.lang, "agentListSkills"),
                view_lines(&join_or_dash(&agent.skill_names)),
            ))
            .child(detail_row(
                theme,
                tr(self.lang, "agentListMcp"),
                view_lines(&agent_mcp_summary(&agent.mcp_servers)),
            ));
        let timestamps = v_flex()
            .w_full()
            .gap_2()
            .child(view_section(theme, tr(self.lang, "guiTimestamps")))
            .child(detail_row(
                theme,
                tr(self.lang, "taskListColumnCreated"),
                view_value(&view_time(&agent.created_at)),
            ))
            .child(detail_row(
                theme,
                tr(self.lang, "memoryListUpdated"),
                view_value(&view_time(&agent.updated_at)),
            ));
        let display_name = agent_display_name(agent, self.lang);
        let title = if display_name.trim().is_empty() {
            "-".to_string()
        } else {
            display_name.trim().to_string()
        };
        let card = v_flex()
            .id("agent-view-card")
            .occlude()
            .w(px(AGENT_VIEW_WIDTH))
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
                                    .child(title),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(tr(self.lang, "guiAgentViewHint")),
                            ),
                    )
                    .child(
                        action_button(theme, tr(self.lang, "dialogClose"), false)
                            .id("close-agent-view")
                            .click(theme, move |_, _, app| {
                                let _ = close_target.update(app, |this, cx| {
                                    this.cancel_agent_view();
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
                    .child(prompt)
                    .child(config)
                    .child(timestamps),
            );
        div()
            .id("agent-view-modal")
            .absolute()
            .inset_0()
            .occlude()
            .child(
                div()
                    .id("agent-view-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(theme.overlay)
                    .on_any_mouse_down(move |_, _, app| {
                        let _ = dismiss_target.update(app, |this, cx| {
                            this.cancel_agent_view();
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

    /// 移除确认的模态层（ADR-108）。
    ///
    /// 源用 `window.confirm(`${agentDeleteConfirm} (${name})`)` 问一句带名字的话。
    /// 取消什么都不做，确认才落库。
    pub(crate) fn agent_delete_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let Some((_, name)) = &self.agent_delete_pending else {
            // `render` 只在 `Some` 时挂这一层；这里留一个空元素而不是 panic。
            return div().into_any_element();
        };
        let dismiss_target = weak.clone();
        let cancel_target = weak.clone();
        let confirm_target = weak;
        div()
            .id("agent-delete-modal")
            .absolute()
            .inset_0()
            .occlude()
            .child(
                div()
                    .id("agent-delete-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(theme.overlay)
                    .on_any_mouse_down(move |_, _, app| {
                        let _ = dismiss_target.update(app, |this, cx| {
                            this.cancel_agent_delete();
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
                            .id("agent-delete-card")
                            .occlude()
                            .w(px(AGENT_CONFIRM_WIDTH))
                            .gap_3()
                            .p_4()
                            .rounded_lg()
                            .border_1()
                            .border_color(theme.border)
                            .bg(theme.background)
                            .child(
                                div().text_sm().child(format!(
                                    "{} ({name})",
                                    tr(self.lang, "agentDeleteConfirm")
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
                                        .id("cancel-agent-delete")
                                        .click(
                                            theme,
                                            move |_, _, app| {
                                                let _ = cancel_target.update(app, |this, cx| {
                                                    this.cancel_agent_delete();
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
                                        .id("confirm-agent-delete")
                                        .click(
                                            theme,
                                            move |_, _, app| {
                                                let _ = confirm_target.update(app, |this, cx| {
                                                    this.confirm_agent_delete();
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

    /// 表单里点某个工具 / 技能 / MCP 的「详情」（源 `AgentDetail.jsx` 的
    /// `AgentToolDetail` / `AgentSkillDetail` / `AgentMcpDetail`）。
    ///
    /// 这是叠在表单之上的第二层：标题与提示语照 `DETAIL_HINT_KEYS`，遮罩点一下
    /// 只收这一层，表单保持原样（源里 `detail` 是 `AgentManager` 的状态，点遮罩
    /// 调 `setDetail(null)`，表单仍在）。
    pub(crate) fn agent_item_detail_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let Some(detail) = &self.agent_item_detail else {
            return div().into_any_element();
        };
        let weak: WeakEntity<Self> = cx.weak_entity();
        let dismiss_target = weak.clone();
        let close_target = weak;
        let title = detail.title().to_string();
        let hint = tr(self.lang, detail.hint_key());
        let body = match detail {
            AgentItemDetail::Tool { name } => agent_tool_detail(theme, name, self.lang),
            AgentItemDetail::Skill {
                builtin,
                name,
                description,
                path,
                instruction,
                ..
            } => agent_skill_detail(
                theme,
                *builtin,
                name,
                description,
                path,
                instruction,
                self.lang,
            ),
            AgentItemDetail::Mcp {
                transport,
                target,
                description,
                ..
            } => agent_mcp_detail(theme, transport, target, description, self.lang),
        };
        div()
            .id("agent-item-detail-modal")
            .absolute()
            .inset_0()
            .occlude()
            .child(
                div()
                    .id("agent-item-detail-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(theme.overlay)
                    .on_any_mouse_down(move |_, _, app| {
                        let _ = dismiss_target.update(app, |this, cx| {
                            this.close_agent_item_detail();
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
                    .child(
                        v_flex()
                            .id("agent-item-detail-card")
                            .occlude()
                            .w(px(AGENT_MODAL_WIDTH))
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
                                                    .child(title),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(theme.muted_foreground)
                                                    .child(hint),
                                            ),
                                    )
                                    .child(
                                        action_button(theme, tr(self.lang, "dialogClose"), false)
                                            .id("close-agent-item-detail")
                                            .click(theme, move |_, _, app| {
                                                let _ = close_target.update(app, |this, cx| {
                                                    this.close_agent_item_detail();
                                                    cx.notify();
                                                });
                                            }),
                                    ),
                            )
                            .child(v_flex().w_full().gap_4().pt_4().child(body)),
                    ),
            )
            .into_any_element()
    }
}

/// 源 `AgentToolDetail`：英文描述 + 本地化描述（有才画），再按 `ParamSchema`
/// 列出参数；无属性但声明了 schema 时打印原始 JSON，否则说「没有参数」。
fn agent_tool_detail(theme: &Theme, name: &str, lang: Lang) -> AnyElement {
    let Some(tool) = dao_rs::TOOLS.iter().find(|tool| tool.name == name) else {
        return div().into_any_element();
    };
    let mut body = v_flex().w_full().gap_4();
    body = body.child(
        div()
            .text_sm()
            .whitespace_normal()
            .child(if tool.description.is_empty() {
                tr(lang, "agentToolNoDescription").to_string()
            } else {
                tool.description.to_string()
            }),
    );
    if !tool.description_zh.is_empty() {
        body = body.child(
            div()
                .text_sm()
                .text_color(theme.muted_foreground)
                .whitespace_normal()
                .child(tool.description_zh.to_string()),
        );
    }
    body = body.child(view_section(theme, tr(lang, "agentToolParams")));
    if tool.params.is_empty() {
        body = body.child(tool_schema_body(theme, tool, lang));
    } else {
        let mut list = v_flex().w_full().gap_2();
        for param in tool.params {
            let description = if param.description.is_empty() {
                tr(lang, "agentToolNoDescription").to_string()
            } else {
                param.description.to_string()
            };
            list = list.child(
                v_flex()
                    .w_full()
                    .gap_1()
                    .p_3()
                    .rounded_md()
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.secondary_hover)
                    .child(tool_param_head(theme, param, lang))
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .whitespace_normal()
                            .child(description),
                    ),
            );
        }
        body = body.child(list);
    }
    body.into_any_element()
}

/// 源 `AgentSkillDetail`：标识 + 内置 / 技能库徽章；技能库显示路径与描述，
/// 内置技能显示注入系统提示词的指令正文。
fn agent_skill_detail(
    theme: &Theme,
    builtin: bool,
    name: &str,
    description: &str,
    path: &str,
    instruction: &str,
    lang: Lang,
) -> AnyElement {
    let mut body = v_flex().w_full().gap_4();
    let badge = if builtin {
        status_badge(theme, tr(lang, "agentBuiltin"), theme.primary)
    } else {
        status_badge(theme, tr(lang, "agentSkillLibrary"), theme.muted_foreground)
    };
    body = body.child(
        h_flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr(lang, "agentSkillIdentifier")),
            )
            .child(
                div()
                    .text_xs()
                    .font_family(theme.mono_font_family.clone())
                    .child(name.to_string()),
            )
            .child(badge),
    );
    if !builtin && !path.trim().is_empty() {
        body = body.child(detail_row(
            theme,
            tr(lang, "skillListPath"),
            view_value(path),
        ));
    }
    if builtin {
        body = body.child(view_section(theme, tr(lang, "agentSkillInstruction")));
        if instruction.trim().is_empty() {
            body = body.child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr(lang, "agentSkillNoInstruction")),
            );
        } else {
            body = body.child(view_text_block(theme, instruction));
        }
    } else {
        body = body.child(view_section(theme, tr(lang, "skillListDescription")));
        body = body.child(div().text_sm().whitespace_normal().child(
            if description.trim().is_empty() {
                tr(lang, "agentToolNoDescription").to_string()
            } else {
                description.to_string()
            },
        ));
    }
    body.into_any_element()
}

/// 源 `AgentMcpDetail`：传输方式（`mcpTransportLabel`）、目标、描述。
fn agent_mcp_detail(
    theme: &Theme,
    transport: &str,
    target: &str,
    description: &str,
    lang: Lang,
) -> AnyElement {
    let transport_label = if transport.trim().is_empty() {
        "-".to_string()
    } else {
        mcp_transport_label(transport)
    };
    v_flex()
        .w_full()
        .gap_4()
        .child(detail_row(
            theme,
            tr(lang, "mcpListTransport"),
            view_value(&transport_label),
        ))
        .child(detail_row(
            theme,
            tr(lang, "mcpListTarget"),
            view_value(target),
        ))
        .child(view_section(theme, tr(lang, "mcpListDescription")))
        .child(
            div()
                .text_sm()
                .whitespace_normal()
                .child(if description.trim().is_empty() {
                    tr(lang, "agentToolNoDescription").to_string()
                } else {
                    description.to_string()
                }),
        )
        .into_any_element()
}
