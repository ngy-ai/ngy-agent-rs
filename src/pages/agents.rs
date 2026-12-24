//! The agents page: the table, the delete button and the reload.
//!
//! The form is in `forms/agent.rs`. A built-in agent has no delete button at
//! all, which is the source's own rule and easier to see where the row is
//! drawn than in a handler that refuses (ADR-036).
//!
//! 表单与移除确认都进窗口级模态层（ADR-108）：标题行右端是「新建智能体」，
//! 遮罩点一下就收。页面本身只剩搜索行、表格，以及有话说时才出现的那条回执。

use crate::*;

impl Shell {
    /// 标题行右端的「刷新智能体 / 新建智能体」。位置照模型 / 记忆 / 工作区页
    /// （ADR-066/082），按钮挂在壳层画的标题行上，而不是页面内容的第一行。
    ///
    /// 刷新照源 `AgentManager.jsx` 的 `onRefresh` 重读列表（ADR-346）；技能库也
    /// 一并重读，因为表单的技能勾选清单读的是 `data.skills`。
    pub(crate) fn agents_header_actions(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let refresh_target = weak.clone();
        let create_target = weak;
        h_flex()
            .items_center()
            .gap_3()
            .child(
                action_button(theme, tr(self.lang, "agentListRefresh"), false)
                    .id("refresh-agents")
                    .click(theme, move |_, _, app| {
                        let _ = refresh_target.update(app, |this, cx| {
                            this.agent_write_error = this
                                .reload_agents()
                                .and_then(|()| this.reload_skills())
                                .err();
                            cx.notify();
                        });
                    }),
            )
            .child(
                action_button(theme, tr(self.lang, "agentFormCreate"), false)
                    .id("new-agent")
                    .click(theme, move |_, window, app| {
                        let _ = create_target.update(app, |this, cx| {
                            this.open_agent_create(window, cx);
                            cx.notify();
                        });
                    }),
            )
            .into_any_element()
    }

    /// The agent presets: what each one runs with, and — in write mode — the form
    /// that creates and edits them.
    ///
    /// The four columns are the source table's (`AgentManager.jsx`): name with the
    /// built-in badge, the tool allow list, the skills, the MCP count. What the table
    /// cannot say is the rest of the configuration — the whole system prompt, and
    /// *which* tools when the column says 全部工具 — so the form shows it.
    ///
    /// A built-in row has no remove button: the store refuses it with a sentence, and
    /// a button whose only outcome is that sentence is worse than no button.
    pub(crate) fn agents_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let data = &self.data;

        let keyword = self.agent_search.read(cx).value();
        // 与源一样：筛选只影响「画哪些行」，计数栏的分子分母都来自同一个列表。
        let matched: Vec<&Agent> = data
            .agents
            .iter()
            .filter(|agent| agent_matches(&keyword, agent, self.lang))
            .collect();
        let total = data.agents.len();

        let mut rows = v_flex();
        // 两种空是两个意思：没有配置，和「筛掉了所有行」。源在这里也分两支
        // （`agentListEmpty` / `managerSearchNoMatch`），后者若说成「暂无」，
        // 会让人去查库而问题在搜索框里。
        if total == 0 {
            rows = rows.child(empty_note(theme, tr(self.lang, "agentListEmpty")));
        } else if matched.is_empty() {
            rows = rows.child(empty_note(theme, tr(self.lang, "managerSearchNoMatch")));
        }
        for agent in &matched {
            let mut name_cell = h_flex()
                .gap_2()
                .items_center()
                .child(agent_icon(
                    agent_icon_key(agent),
                    14.,
                    theme.muted_foreground,
                ))
                .child(
                    div()
                        .text_sm()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .pr_4()
                        .child(agent_display_name(agent, self.lang)),
                );
            if agent.is_builtin {
                name_cell = name_cell.child(status_badge(
                    theme,
                    tr(self.lang, "agentBuiltin"),
                    theme.muted_foreground,
                ));
            }

            let mut row = h_flex()
                .items_center()
                .px_4()
                .py_2()
                .border_b_1()
                .border_color(theme.border)
                .child(
                    div()
                        .w(px(AGENT_NAME_WIDTH))
                        .flex_shrink_0()
                        .child(name_cell),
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
                        .child(match &agent.tool_names {
                            // `NULL` is "every registered tool", not "none".
                            None => tr(self.lang, "agentAllTools").to_string(),
                            Some(names) => join_or_dash(names),
                        }),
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
                        .child(join_or_dash(&agent.skill_names)),
                )
                .child(
                    div()
                        .w(px(AGENT_MCP_WIDTH))
                        .flex_shrink_0()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .font_family(theme.mono_font_family.clone())
                        .child(count_or_dash(agent.mcp_servers.len())),
                );

            let agent_id = agent.agent_id.clone();
            let view_id = agent.agent_id.clone();
            let edit_id = agent.agent_id.clone();
            let view_target = weak.clone();
            let edit_target = weak.clone();
            let delete_target = weak.clone();
            let mut actions = h_flex()
                .w(px(AGENT_ACTIONS_WIDTH))
                .flex_shrink_0()
                .gap_2()
                .items_center()
                .justify_end()
                .child(
                    row_action_chip(
                        theme,
                        "view",
                        "agent",
                        &agent_id,
                        tr(self.lang, "guiView"),
                        false,
                        false,
                    )
                    .click(theme, move |_, _, app| {
                        let _ = view_target.update(app, |this, cx| {
                            this.open_agent_view(&view_id);
                            cx.notify();
                        });
                    }),
                )
                .child(
                    row_action_chip(
                        theme,
                        "edit",
                        "agent",
                        &agent_id,
                        tr(self.lang, "scheduleEdit"),
                        false,
                        false,
                    )
                    .click(theme, move |_, window, app| {
                        let _ = edit_target.update(app, |this, cx| {
                            this.open_agent_editor(edit_id.clone(), window, cx);
                            cx.notify();
                        });
                    }),
                );
            if !agent.is_builtin {
                actions = actions.child(
                    row_action_chip(
                        theme,
                        "delete",
                        "agent",
                        &agent_id,
                        tr(self.lang, "permissionRulesRemove"),
                        false,
                        true,
                    )
                    .click(theme, move |_, _, app| {
                        let agent_id = agent_id.clone();
                        let _ = delete_target.update(app, |this, cx| {
                            this.open_agent_delete(agent_id);
                            cx.notify();
                        });
                    }),
                );
            }
            row = row.child(actions);
            rows = rows.child(row);
        }

        // 写失败的提示留在页内第一行：新建按钮已挪到标题行右侧（ADR-108），
        // 红字跟着上去会把标题挤走。
        let mut page = v_flex()
            .id("agents-scroll")
            .flex_1()
            .gap_4()
            .overflow_y_scroll()
            .track_scroll(&self.agents_scroll);
        if let Some(error) = &self.agent_write_error {
            page = page.child(div().text_xs().text_color(theme.red).child(error.clone()));
        }
        page.child(manager_search_bar(
            theme,
            &self.agent_search,
            matched.len(),
            total,
            self.lang,
        ))
        .child(
            table_frame(theme)
                .child(agent_header(theme, self.lang))
                .child(rows),
        )
        .into_any_element()
    }

    /// Re-read the presets after a write. Scoped like `reload_memories`: a failed
    /// skills read must not turn a saved agent into an error message.
    pub(crate) fn reload_agents(&mut self) -> Result<(), String> {
        let Some(store) = &self.store else {
            return Ok(());
        };
        let lang = self.lang;
        self.data.agents = store
            .list_agents()
            .map_err(|error| trf(lang, "guiLoadAgentsFailed", &[&error.to_string()]))?;
        Ok(())
    }

    /// 点「查看」：把这一行抄进只读模态层；找不到就什么都不开。
    pub(crate) fn open_agent_view(&mut self, agent_id: &str) {
        let Some(agent) = agent_view_snapshot(&self.data.agents, agent_id) else {
            return;
        };
        self.agent_view = Some(agent);
        self.agent_form_open = false;
        self.agent_editing = None;
        self.agent_item_detail = None;
        self.agent_delete_pending = None;
        self.agent_write_error = None;
    }

    /// 关闭查看层 / 点遮罩：只收层，不写库。
    pub(crate) fn cancel_agent_view(&mut self) {
        self.agent_view = None;
    }
}

/// 打开查看层前先抄下这一行：之后列表刷新不会换掉层里的内容。
pub(crate) fn agent_view_snapshot(agents: &[Agent], agent_id: &str) -> Option<Agent> {
    agents
        .iter()
        .find(|agent| agent.agent_id == agent_id)
        .cloned()
}

/// 工具列的口径：`None` 是「全部工具」，显式空列表才是「没有工具」。
pub(crate) fn agent_tools_summary(tool_names: Option<&[String]>, lang: Lang) -> String {
    match tool_names {
        None => tr(lang, "agentAllTools").to_string(),
        Some(names) => join_or_dash(names),
    }
}

/// 把智能体保存的 MCP 快照逐条写成「名称 · 传输 · 目标」，空列表画 `-`。
pub(crate) fn agent_mcp_summary(servers: &[serde_json::Value]) -> String {
    let mut lines = Vec::new();
    for server in servers {
        let Some(map) = server.as_object() else {
            continue;
        };
        let text = |key: &str| {
            map.get(key)
                .and_then(|value| value.as_str())
                .unwrap_or("")
                .trim()
        };
        let name = text("name");
        let name = if name.is_empty() {
            text("mcp_id")
        } else {
            name
        };
        if name.is_empty() {
            continue;
        }
        let transport = text("transport");
        let target = text("target");
        let mut parts = vec![name.to_string()];
        if !transport.is_empty() {
            parts.push(transport.to_string());
        }
        if !target.is_empty() {
            parts.push(target.to_string());
        }
        if !parts.is_empty() {
            lines.push(parts.join(" · "));
        }
    }
    if lines.is_empty() {
        "-".to_string()
    } else {
        lines.join("\n")
    }
}
