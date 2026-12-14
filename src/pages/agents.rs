//! The agents page: the table, the delete button and the reload.
//!
//! The form is in `forms/agent.rs`. A built-in agent has no delete button at
//! all, which is the source's own rule and easier to see where the row is
//! drawn than in a handler that refuses (ADR-036).

use crate::*;

impl Shell {
    /// The pages whose rows are already in `dao-rs`: agents, models, providers,
    /// MCP servers and workspaces. The source app renders these as CRUD managers;
    /// these are the same tables without the edit/delete column, because a read
    /// that cannot write is the honest first step — it cannot half-apply a change.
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

        let mut toolbar = h_flex().items_center().gap_3();
        if self.writable {
            let target = weak.clone();
            toolbar = toolbar.child(
                action_button(theme, tr(self.lang, "agentFormCreate"), false)
                    .id("new-agent")
                    .click(theme, move |_, window, app| {
                        let _ = target.update(app, |this, cx| {
                            this.open_agent_create(window, cx);
                            cx.notify();
                        });
                    }),
            );
        }
        if let Some(error) = &self.agent_write_error {
            toolbar = toolbar.child(div().text_xs().text_color(theme.red).child(error.clone()));
        }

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

            if self.writable {
                let agent_id = agent.agent_id.clone();
                let edit_id = agent.agent_id.clone();
                let edit_target = weak.clone();
                let delete_target = weak.clone();
                let armed = self.confirm_agent_delete.as_deref() == Some(agent_id.as_str());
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
                            .border_color(if armed { theme.danger } else { theme.border })
                            .text_xs()
                            .text_color(if armed {
                                theme.red
                            } else {
                                theme.muted_foreground
                            })
                            .cursor_pointer()
                            .child(if armed {
                                tr(self.lang, "guiConfirmDelete")
                            } else {
                                tr(self.lang, "permissionRulesRemove")
                            })
                            .click(theme, move |_, _, app| {
                                let agent_id = agent_id.clone();
                                let _ = delete_target.update(app, |this, cx| {
                                    this.click_delete_agent(agent_id);
                                    cx.notify();
                                });
                            }),
                    );
                }
                row = row.child(actions);
            }
            rows = rows.child(row);
        }

        let mut page = v_flex()
            .id("agents-scroll")
            .flex_1()
            .gap_4()
            .overflow_y_scroll()
            .track_scroll(&self.agents_scroll)
            .child(toolbar)
            .child(manager_search_bar(
                theme,
                &self.agent_search,
                matched.len(),
                total,
                self.lang,
            ));
        if self.agent_form_open {
            page = page.child(self.agent_form(theme, weak));
        }
        page.child(
            table_frame(theme)
                .child(agent_header(theme, self.writable, self.lang))
                .child(rows),
        )
        .into_any_element()
    }

    /// Delete on the second click. Arming another row re-arms that row instead of
    /// deleting the first one by accident — the rule the other three pages use.
    pub(crate) fn click_delete_agent(&mut self, agent_id: String) {
        self.agent_write_error = None;
        if self.confirm_agent_delete.as_deref() != Some(agent_id.as_str()) {
            self.confirm_agent_delete = Some(agent_id);
            return;
        }
        let result = self
            .store
            .as_ref()
            .map(|store| store.delete_agent(&agent_id));
        self.confirm_agent_delete = None;
        match result {
            None => {}
            Some(Err(error)) => self.agent_write_error = Some(error.detail()),
            Some(Ok(())) => {
                if self.agent_editing.as_deref() == Some(agent_id.as_str()) {
                    self.agent_form_open = false;
                    self.agent_editing = None;
                }
                if let Err(error) = self.reload_agents() {
                    self.agent_write_error = Some(error);
                }
            }
        }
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
