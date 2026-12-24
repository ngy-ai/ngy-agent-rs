//! The agent form: icon picker, name / description / system prompt, then the
//! three check lists (tools, skills, MCP servers), matching the source
//! `AgentManager.jsx` + `AgentCheckList.jsx`.
//!
//! "Every tool" is a third state, not all rows ticked: the source stores it as
//! null and the difference has to survive a save (ADR-036/039). Ticking one tool
//! while "every tool" is on switches to an explicit list that keeps the rest
//! (`toggleTool`), so unchecking one tool never means "no tools".

use crate::*;

#[derive(Clone, Copy, PartialEq, Eq)]
enum AgentCheckKind {
    Tool,
    Skill,
    Mcp,
}

impl AgentCheckKind {
    fn label(self) -> &'static str {
        match self {
            Self::Tool => "tool",
            Self::Skill => "skill",
            Self::Mcp => "mcp",
        }
    }
}

impl Shell {
    /// The agent editor: icon, three text fields, then the three check lists.
    ///
    /// One form for both modes, like the note form. `agent_editing` decides which
    /// method it calls, because the seven fields are the whole difference between
    /// "add" and "fix".
    pub(crate) fn agent_form(&self, theme: &Theme, weak: WeakEntity<Self>) -> AnyElement {
        let submit_target = weak.clone();
        let cancel_target = weak.clone();
        let close_target = weak.clone();
        let title = if self.agent_editing.is_some() {
            tr(self.lang, "agentFormEdit")
        } else {
            tr(self.lang, "agentFormCreate")
        };
        let submit_label = if self.agent_editing.is_some() {
            tr(self.lang, "agentFormUpdate")
        } else {
            tr(self.lang, "agentFormSave")
        };
        let caption = |text: &'static str| {
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(text)
        };

        // 图标：源 `AGENT_ICON_KEYS` 八枚按钮；当前值空时按内置三档兜底（`agentIconName`）。
        let active_icon = self.agent_form_icon_key();
        let mut icon_options = h_flex().flex_wrap().gap_1();
        for key in AGENT_ICON_KEYS {
            let active = key == active_icon;
            let target = weak.clone();
            icon_options = icon_options.child(
                div()
                    .id(SharedString::from(format!("agent-icon-{key}")))
                    .size(px(26.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_md()
                    .border_1()
                    .border_color(if active { theme.primary } else { theme.border })
                    .bg(if active {
                        theme.accent
                    } else {
                        theme.secondary_hover
                    })
                    .cursor_pointer()
                    .child(agent_icon(
                        key,
                        14.,
                        if active {
                            theme.primary
                        } else {
                            theme.muted_foreground
                        },
                    ))
                    .click(theme, move |_, _, app| {
                        let _ = target.update(app, |this, cx| {
                            this.agent_icon = key.to_string();
                            cx.notify();
                        });
                    }),
            );
        }

        // 工具：源表单的标题行带「全部工具」勾选框与计数；列表是 `AgentCheckList`。
        let tool_items = agent_tool_items();
        let tool_selected: Vec<String> = if self.agent_all_tools {
            tool_items.iter().map(|item| item.id.clone()).collect()
        } else {
            self.agent_tools.clone()
        };
        let tool_hint = if self.agent_all_tools {
            tr(self.lang, "agentAllTools").to_string()
        } else {
            format!("{}/{}", self.agent_tools.len(), tool_items.len())
        };
        let all_tools_target = weak.clone();
        let all_tools_checked = self.agent_all_tools;
        let tools_header = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_2()
            .child(caption(tr(self.lang, "agentFormTools")))
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(tool_hint),
                    )
                    .child(
                        Checkbox::new("agent-all-tools")
                            .checked(all_tools_checked)
                            .cursor_pointer()
                            .on_click(move |checked, _, app| {
                                let checked = *checked;
                                let _ = all_tools_target.update(app, |this, cx| {
                                    this.set_agent_all_tools(checked);
                                    cx.notify();
                                });
                            }),
                    )
                    .child(div().text_xs().child(tr(self.lang, "agentFormAllTools"))),
            );
        let tools_section = v_flex().gap_2().child(tools_header).child(agent_check_list(
            theme,
            weak.clone(),
            self.lang,
            &tool_items,
            &tool_selected,
            AgentCheckKind::Tool,
            tr(self.lang, "agentNoTools"),
        ));

        // 技能：内置三个 + 技能库；徽章区分两者（`skillItems`）。
        let skill_items = agent_skill_items(&self.data.skills, self.lang);
        let skill_hint = format!("{}/{}", self.agent_skills.len(), skill_items.len());
        let skills_header = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_2()
            .child(caption(tr(self.lang, "agentFormSkills")))
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(skill_hint),
            );
        let skills_section = v_flex()
            .gap_2()
            .child(skills_header)
            .child(agent_check_list(
                theme,
                weak.clone(),
                self.lang,
                &skill_items,
                &self.agent_skills,
                AgentCheckKind::Skill,
                tr(self.lang, "agentNoSkills"),
            ))
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr(self.lang, "agentSkillHint")),
            );

        // MCP：市场行在前、缺失的旧快照在后；标题行带「MCP 管理」入口。
        let mcp_items = agent_mcp_items(&self.data.mcp_servers, &self.agent_mcp_legacy, self.lang);
        let mcp_hint = format!("{}/{}", self.agent_mcp_selection.len(), mcp_items.len());
        let manage_target = weak.clone();
        let mcp_header = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_2()
            .child(caption(tr(self.lang, "agentFormMcp")))
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(mcp_hint),
                    )
                    .child(
                        action_button(theme, tr(self.lang, "agentMcpManage"), false)
                            .id("agent-mcp-manage")
                            .click(theme, move |_, _, app| {
                                let _ = manage_target.update(app, |this, cx| {
                                    this.cancel_agent_form();
                                    this.navigate_to(Page::Mcp);
                                    cx.notify();
                                });
                            }),
                    ),
            );
        let mcp_section = v_flex()
            .gap_2()
            .child(mcp_header)
            .child(agent_check_list(
                theme,
                weak.clone(),
                self.lang,
                &mcp_items,
                &self.agent_mcp_selection,
                AgentCheckKind::Mcp,
                tr(self.lang, "agentMcpEmpty"),
            ))
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr(self.lang, "agentMcpHint")),
            );

        let mut form = v_flex()
            .gap_3()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(
                        action_button(theme, tr(self.lang, "dialogClose"), false)
                            .id("close-agent-form")
                            .click(theme, move |_, _, app| {
                                let _ = close_target.update(app, |this, cx| {
                                    this.cancel_agent_form();
                                    cx.notify();
                                });
                            }),
                    ),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(caption(tr(self.lang, "agentFormIcon")))
                    .child(icon_options),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(caption(tr(self.lang, "agentFormName")))
                    .child(Input::new(&self.agent_name_input).cleanable(true)),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(caption(tr(self.lang, "agentFormDescription")))
                    .child(Input::new(&self.agent_description_input).cleanable(true)),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(caption(tr(self.lang, "agentFormPrompt")))
                    .child(Textarea::new(&self.agent_prompt_input).h(px(110.))),
            )
            .child(tools_section)
            .child(skills_section)
            .child(mcp_section);
        // 错误在字段之后、按钮之前：模态层盖住了页面，红字若只留在页内就会被遮住。
        if let Some(error) = &self.agent_write_error {
            form = form.child(div().text_xs().text_color(theme.red).child(error.clone()));
        }
        form.child(
            h_flex()
                .gap_2()
                .child(
                    action_button(theme, submit_label, false)
                        .id("submit-agent")
                        .click(theme, move |_, _, app| {
                            let _ = submit_target.update(app, |this, cx| {
                                this.submit_agent(cx);
                                cx.notify();
                            });
                        }),
                )
                .child(
                    action_button(theme, tr(self.lang, "modelFormCancel"), false)
                        .id("cancel-agent")
                        .click(theme, move |_, _, app| {
                            let _ = cancel_target.update(app, |this, cx| {
                                this.cancel_agent_form();
                                cx.notify();
                            });
                        }),
                ),
        )
        .into_any_element()
    }

    /// 表单里当前高亮的图标键：用户选过的优先，否则按被编辑的智能体取内置图标，
    /// 新建时回退 `bot`（源 `(form.icon || agentIconName(form))`）。
    fn agent_form_icon_key(&self) -> &'static str {
        if let Some(key) = AGENT_ICON_KEYS.iter().find(|key| **key == self.agent_icon) {
            return key;
        }
        if let Some(agent_id) = &self.agent_editing
            && let Some(agent) = self
                .data
                .agents
                .iter()
                .find(|agent| &agent.agent_id == agent_id)
        {
            return agent_icon_key(agent);
        }
        "bot"
    }

    /// 源 `setField("use_all_tools", checked)`：只改开关，不清显式列表——切回
    /// 「全部工具」再取消时，之前的勾选还在（与 `AgentManager.jsx` 一致）。
    pub(crate) fn set_agent_all_tools(&mut self, checked: bool) {
        self.agent_all_tools = checked;
    }

    /// 源 `toggleTool`：全选状态下取消一枚工具，转成「其余全选」的显式列表。
    pub(crate) fn toggle_agent_tool(&mut self, name: &str) {
        let (all_tools, tools) = toggled_tool(self.agent_all_tools, &self.agent_tools, name);
        self.agent_all_tools = all_tools;
        self.agent_tools = tools;
    }

    pub(crate) fn toggle_agent_skill(&mut self, name: &str) {
        self.agent_skills = toggled_selection(&self.agent_skills, name);
    }

    pub(crate) fn toggle_agent_mcp(&mut self, id: &str) {
        self.agent_mcp_selection = toggled_selection(&self.agent_mcp_selection, id);
    }

    pub(crate) fn open_agent_item_detail(&mut self, detail: AgentItemDetail) {
        self.agent_item_detail = Some(detail);
    }

    pub(crate) fn close_agent_item_detail(&mut self) {
        self.agent_item_detail = None;
    }

    /// Open the editor on an empty draft: every tool on, no skills, no MCP.
    pub(crate) fn open_agent_create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.agent_form_open = true;
        self.agent_editing = None;
        self.agent_write_error = None;
        self.agent_delete_pending = None;
        self.agent_view = None;
        self.agent_item_detail = None;
        self.agent_icon.clear();
        self.agent_all_tools = true;
        self.agent_tools.clear();
        self.agent_skills.clear();
        self.agent_mcp_selection.clear();
        self.agent_mcp_legacy.clear();
        self.agent_name_input.update(cx, |state, cx| {
            state.set_value("", window, cx);
            // 源 `openCreate` 给名称框 `autoFocus`（ADR-346）。
            state.focus(window, cx);
        });
        self.agent_description_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.agent_prompt_input
            .update(cx, |state, cx| state.set_value("", window, cx));
    }

    /// Open the same form on a stored agent. The loaded list is the source, as on the
    /// memories page: a fresh read could disagree with the row the click came from.
    pub(crate) fn open_agent_editor(
        &mut self,
        agent_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let agent = self
            .data
            .agents
            .iter()
            .find(|agent| agent.agent_id == agent_id)
            .cloned();
        let Some(agent) = agent else {
            self.agent_write_error = Some("Agent not found.".to_string());
            return;
        };
        self.agent_form_open = true;
        self.agent_editing = Some(agent.agent_id.clone());
        self.agent_write_error = None;
        self.agent_delete_pending = None;
        self.agent_view = None;
        self.agent_item_detail = None;
        self.agent_icon = agent.icon.clone();
        self.agent_all_tools = agent.tool_names.is_none();
        self.agent_tools = agent.tool_names.clone().unwrap_or_default();
        self.agent_skills = agent.skill_names.clone();
        let selection = dao_rs::split_mcp_servers(&agent.mcp_servers, &self.data.mcp_servers);
        self.agent_mcp_selection = selection.selection;
        self.agent_mcp_legacy = selection.legacy;
        self.agent_name_input.update(cx, |state, cx| {
            state.set_value(agent.name.clone(), window, cx);
            state.focus(window, cx);
        });
        self.agent_description_input.update(cx, |state, cx| {
            state.set_value(agent.description.clone(), window, cx)
        });
        self.agent_prompt_input.update(cx, |state, cx| {
            state.set_value(agent.system_prompt.clone(), window, cx)
        });
    }

    /// 取消 / 点遮罩：只收层，什么都不写（ADR-108）。
    pub(crate) fn cancel_agent_form(&mut self) {
        self.agent_form_open = false;
        self.agent_editing = None;
        self.agent_write_error = None;
        self.agent_item_detail = None;
    }

    /// 点「移除」：不写库，只把这一行挂到确认层上（ADR-108）。
    ///
    /// 名字跟着存，是为了问句能指着用户点的那一行——列表被别的进程改过时也一样。
    pub(crate) fn open_agent_delete(&mut self, agent_id: String) {
        self.agent_write_error = None;
        self.agent_view = None;
        self.agent_item_detail = None;
        let name = self
            .data
            .agents
            .iter()
            .find(|agent| agent.agent_id == agent_id)
            .map(|agent| agent_display_name(agent, self.lang))
            .unwrap_or_default();
        self.agent_delete_pending = Some((agent_id, name));
    }

    /// 取消 / 点遮罩：确认层收起，什么都不做。
    pub(crate) fn cancel_agent_delete(&mut self) {
        self.agent_delete_pending = None;
    }

    /// 确认：按 `agent_delete_pending` 里那个 id 落库（ADR-108）。
    ///
    /// 失败时先收层、红字留在页内——遮罩还盖着的话那句话没人看得见（ADR-070）。
    pub(crate) fn confirm_agent_delete(&mut self) {
        let Some((agent_id, _)) = self.agent_delete_pending.take() else {
            return;
        };
        self.agent_write_error = None;
        let result = self
            .store
            .as_ref()
            .map(|store| store.delete_agent(&agent_id));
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

    /// Save the form: create when it opened empty, patch when it opened on an agent.
    ///
    /// Every field is sent, because the form shows all of them: there is a difference
    /// between "I changed this" and "I did not look", and this form always looked. The
    /// MCP column is rewritten from the ticks, orphans included, which is the one place
    /// the window and `AgentManager.jsx` agree byte for byte (ADR-039).
    pub(crate) fn submit_agent(&mut self, cx: &mut Context<Self>) {
        self.agent_write_error = None;
        // `form.name.trim()` in `AgentManager.jsx`: the dialog sends the name without
        // its surrounding spaces, and the other three fields raw. Matching that keeps
        // the two front ends from storing differently-spelled copies of one name.
        let name = self.agent_name_input.read(cx).value().trim().to_string();
        let icon = self.agent_icon.clone();
        let description = self.agent_description_input.read(cx).value().to_string();
        let system_prompt = self.agent_prompt_input.read(cx).value().to_string();
        // The source refuses an empty name in the browser before it posts
        // (`agentNameRequired`), and the route would answer 422 anyway — the same
        // check here saves a round trip and says the same thing.
        if name.is_empty() {
            self.agent_write_error = Some(tr(self.lang, "agentNameRequired").to_string());
            return;
        }
        let all_tools = self.agent_all_tools;
        let tools = self.agent_tools.clone();
        let skills = self.agent_skills.clone();
        // Each tick becomes a copy of the marketplace row, as `resolveMcpServers` builds
        // it: the id, the name and the endpoint are frozen at save time, so the preset
        // keeps working after the row is renamed or removed. Rebuilding it on every save
        // is also what normalises a column somebody edited by hand.
        let mcp_servers = dao_rs::resolve_mcp_servers(
            &self.agent_mcp_selection,
            &self.data.mcp_servers,
            &self.agent_mcp_legacy,
        );
        let editing = self.agent_editing.clone();

        let written = self.store.as_ref().map(|store| match &editing {
            None => store.create_agent(dao_rs::AgentInput {
                name,
                icon,
                description,
                system_prompt,
                tool_names: if all_tools { None } else { Some(tools) },
                skill_names: skills,
                mcp_servers,
            }),
            Some(agent_id) => store.update_agent(
                agent_id,
                dao_rs::AgentPatch {
                    name: Some(name),
                    icon: Some(icon),
                    description: Some(description),
                    system_prompt: Some(system_prompt),
                    // `Null` is "every registered tool", which is why the empty
                    // allow list cannot stand in for it.
                    tool_names: if all_tools {
                        dao_rs::Patch::Null
                    } else {
                        dao_rs::Patch::Value(tools)
                    },
                    skill_names: dao_rs::Patch::Value(skills),
                    mcp_servers: dao_rs::Patch::Value(mcp_servers),
                },
            ),
        });
        match written {
            None => {}
            Some(Err(error)) => self.agent_write_error = Some(error.detail()),
            Some(Ok(_)) => {
                self.agent_form_open = false;
                self.agent_editing = None;
                self.agent_item_detail = None;
                if let Err(error) = self.reload_agents() {
                    self.agent_write_error = Some(error);
                }
            }
        }
    }
}

/// One `AgentCheckList`: a checkbox, title + badge, description, and a「详情」
/// button (source `AgentCheckList.jsx`). An empty list prints the source's own
/// sentence instead of an empty box.
fn agent_check_list(
    theme: &Theme,
    weak: WeakEntity<Shell>,
    lang: Lang,
    items: &[AgentCheckItem],
    selected_ids: &[String],
    kind: AgentCheckKind,
    empty_label: &'static str,
) -> AnyElement {
    if items.is_empty() {
        return div()
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(empty_label)
            .into_any_element();
    }
    let mut list = v_flex().gap_1();
    for item in items {
        let selected = selected_ids.iter().any(|id| id == &item.id);
        let toggle_target = weak.clone();
        let toggle_id = item.id.clone();
        let detail_target = weak.clone();
        let detail = item.detail.clone();
        let description = if item.description.is_empty() {
            tr(lang, "agentToolNoDescription").to_string()
        } else {
            item.description.clone()
        };
        let badge_color = match item.badge_tone {
            AgentBadgeTone::Builtin => theme.primary,
            AgentBadgeTone::Library => theme.muted_foreground,
            AgentBadgeTone::Warning => theme.warning,
        };
        let mut head = h_flex().items_center().gap_2().child(
            div()
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .child(item.title.clone()),
        );
        if let Some(badge) = &item.badge {
            head = head.child(status_badge(theme, badge, badge_color));
        }
        list = list.child(
            h_flex()
                .w_full()
                .items_start()
                .gap_2()
                .px_2()
                .py_1()
                .rounded_md()
                .border_1()
                .border_color(theme.border)
                .child(
                    Checkbox::new(SharedString::from(format!(
                        "agent-check-{}-{}",
                        kind.label(),
                        item.id
                    )))
                    .checked(selected)
                    .cursor_pointer()
                    .on_click(move |_, _, app| {
                        let id = toggle_id.clone();
                        let _ = toggle_target.update(app, |this, cx| {
                            match kind {
                                AgentCheckKind::Tool => this.toggle_agent_tool(&id),
                                AgentCheckKind::Skill => this.toggle_agent_skill(&id),
                                AgentCheckKind::Mcp => this.toggle_agent_mcp(&id),
                            }
                            cx.notify();
                        });
                    }),
                )
                .child(
                    v_flex().flex_1().min_w(px(0.)).gap_1().child(head).child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .whitespace_normal()
                            .child(description),
                    ),
                )
                .child(
                    action_button(theme, tr(lang, "agentToolDetail"), false)
                        .id(SharedString::from(format!(
                            "agent-detail-{}-{}",
                            kind.label(),
                            item.id
                        )))
                        .click(theme, move |_, _, app| {
                            let detail = detail.clone();
                            let _ = detail_target.update(app, |this, cx| {
                                this.open_agent_item_detail(detail.clone());
                                cx.notify();
                            });
                        }),
                ),
        );
    }
    list.into_any_element()
}
