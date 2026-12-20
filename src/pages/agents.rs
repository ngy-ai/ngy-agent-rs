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
    /// 标题行右端的「新建智能体」。位置照模型 / 记忆 / 工作区页（ADR-066/082），
    /// 按钮挂在壳层画的标题行上，而不是页面内容的第一行。
    pub(crate) fn agents_header_actions(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        action_button(theme, tr(self.lang, "agentFormCreate"), false)
            .id("new-agent")
            .click(theme, move |_, window, app| {
                let _ = weak.update(app, |this, cx| {
                    this.open_agent_create(window, cx);
                    cx.notify();
                });
            })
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
            .filter(|agent| agent_matches(&keyword, agent))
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
            let mut name_cell = h_flex().gap_2().items_center().child(
                div()
                    .text_sm()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .pr_4()
                    .child(agent.name.clone()),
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
                        .child(count_or_dash(agent.mcp_servers.len())),
                );

            let agent_id = agent.agent_id.clone();
            let edit_id = agent.agent_id.clone();
            let edit_target = weak.clone();
            let delete_target = weak.clone();
            let mut actions = h_flex()
                .w(px(AGENT_ACTIONS_WIDTH))
                .flex_shrink_0()
                .gap_2()
                .items_center()
                .justify_end()
                .child(
                    div()
                        .id(SharedString::from(format!("edit-agent-{edit_id}")))
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .border_1()
                        .border_color(theme.border)
                        .text_xs()
                        .cursor_pointer()
                        .child(tr(self.lang, "scheduleEdit"))
                        .click(theme, move |_, window, app| {
                            let _ = edit_target.update(app, |this, cx| {
                                this.open_agent_editor(edit_id.clone(), window, cx);
                                cx.notify();
                            });
                        }),
                );
            if !agent.is_builtin {
                actions = actions.child(
                    div()
                        .id(SharedString::from(format!("delete-agent-{agent_id}")))
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .border_1()
                        .border_color(theme.border)
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .cursor_pointer()
                        .child(tr(self.lang, "permissionRulesRemove"))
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
}
