//! The agent form: four fields, thirty-two tool chips and the two nested
//! pickers (skills, MCP servers).
//!
//! "Every tool" is a third state, not all chips clicked: the source stores it
//! as null and the difference has to survive a save (ADR-036/039).

use crate::*;

impl Shell {
    /// The agent editor: name, icon, description, system prompt, then the two
    /// selections.
    ///
    /// One form for both modes, like the note form. `agent_editing` decides which
    /// method it calls, because the seven fields are the whole difference between
    /// "add" and "fix".
    pub(crate) fn agent_form(&self, theme: &Theme, weak: WeakEntity<Self>) -> AnyElement {
        let submit_target = weak.clone();
        let cancel_target = weak.clone();
        let title = match &self.agent_editing {
            None => tr(self.lang, "agentFormCreate").to_string(),
            Some(agent_id) => self
                .data
                .agents
                .iter()
                .find(|agent| &agent.agent_id == agent_id)
                .map(|agent| trf(self.lang, "guiEditingName", &[&agent.name]))
                .unwrap_or_else(|| tr(self.lang, "agentFormEdit").to_string()),
        };
        let submit_label = if self.agent_editing.is_some() {
            tr(self.lang, "agentFormSave")
        } else {
            tr(self.lang, "guiCreate")
        };
        let caption = |text: &'static str| {
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(text)
        };

        // The tool chips. While 全部工具 is on every chip reads as selected, and
        // clicking one switches the form to an explicit list that keeps the rest —
        // the source's `toggleTool`, so unchecking one tool never means "no tools".
        let mut tool_chips = h_flex().flex_wrap().gap_1();
        {
            let target = weak.clone();
            tool_chips = tool_chips.child(
                div()
                    .id("agent-chip-all-tools")
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(if self.agent_all_tools {
                        theme.primary
                    } else {
                        theme.border
                    })
                    .text_color(if self.agent_all_tools {
                        theme.primary
                    } else {
                        theme.muted_foreground
                    })
                    .text_xs()
                    .cursor_pointer()
                    .child(tr(self.lang, "agentAllTools"))
                    .click(theme, move |_, _, app| {
                        let _ = target.update(app, |this, cx| {
                            this.agent_all_tools = true;
                            this.agent_tools.clear();
                            cx.notify();
                        });
                    }),
            );
        }
        let all_tool_names: Vec<String> = dao_rs::TOOLS
            .iter()
            .map(|tool| tool.name.to_string())
            .collect();
        for tool in dao_rs::TOOLS.iter() {
            let name = tool.name.to_string();
            let selected =
                self.agent_all_tools || self.agent_tools.iter().any(|item| *item == name);
            let target = weak.clone();
            let clicked = name.clone();
            // One copy per chip: the handler is `'static` and moves what it captures,
            // so sharing one vector would leave the second chip without.
            let every = all_tool_names.clone();
            tool_chips = tool_chips.child(
                div()
                    .id(SharedString::from(format!("agent-tool-{name}")))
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
                    .child(name)
                    .click(theme, move |_, _, app| {
                        let clicked = clicked.clone();
                        let every = every.clone();
                        let _ = target.update(app, |this, cx| {
                            if this.agent_all_tools {
                                // Everything except the one just unchecked.
                                this.agent_all_tools = false;
                                this.agent_tools =
                                    every.into_iter().filter(|item| *item != clicked).collect();
                            } else if let Some(index) =
                                this.agent_tools.iter().position(|item| *item == clicked)
                            {
                                this.agent_tools.remove(index);
                            } else {
                                this.agent_tools.push(clicked);
                            }
                            cx.notify();
                        });
                    }),
            );
        }

        // Skills: the three the runtime knows, then any stored name it does not —
        // dropping those silently would make saving an edit lose configuration the
        // operator never saw (`AgentManager.jsx` keeps the same rows visible).
        let mut skill_chips = h_flex().flex_wrap().gap_1();
        let mut skill_names: Vec<(String, &'static str)> = BUILTIN_SKILLS
            .iter()
            .map(|(name, label)| (name.to_string(), *label))
            .collect();
        for name in &self.agent_skills {
            if !skill_names.iter().any(|(known, _)| known == name) {
                skill_names.push((name.clone(), tr(self.lang, "guiNotBuiltin")));
            }
        }
        for (name, label) in skill_names {
            let selected = self.agent_skills.iter().any(|item| *item == name);
            let target = weak.clone();
            let clicked = name.clone();
            skill_chips = skill_chips.child(
                div()
                    .id(SharedString::from(format!("agent-skill-{name}")))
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
                    .child(format!("{label}（{name}）"))
                    .click(theme, move |_, _, app| {
                        let clicked = clicked.clone();
                        let _ = target.update(app, |this, cx| {
                            if let Some(index) =
                                this.agent_skills.iter().position(|item| *item == clicked)
                            {
                                this.agent_skills.remove(index);
                            } else {
                                this.agent_skills.push(clicked);
                            }
                            cx.notify();
                        });
                    }),
            );
        }

        // MCP: the column is a copy of each tick, not a foreign key, so the list has
        // two halves. The marketplace rows come first; a row the column holds but the
        // marketplace no longer has stays selectable and is marked 缺失 — dropping it
        // on the next save would silently change a preset nobody edited.
        let mut mcp_chips = h_flex().flex_wrap().gap_1();
        if self.data.mcp_servers.is_empty() && self.agent_mcp_legacy.is_empty() {
            mcp_chips = mcp_chips.child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr(self.lang, "guiMcpMarketEmpty")),
            );
        }
        for server in &self.data.mcp_servers {
            let id = server.mcp_id.clone();
            let selected = self.agent_mcp_selection.iter().any(|item| *item == id);
            let target = weak.clone();
            let clicked = id.clone();
            mcp_chips = mcp_chips.child(
                div()
                    .id(SharedString::from(format!("agent-mcp-{id}")))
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
                    .child(server.name.clone())
                    .click(theme, move |_, _, app| {
                        let clicked = clicked.clone();
                        let _ = target.update(app, |this, cx| {
                            toggle_selection_id(&mut this.agent_mcp_selection, clicked);
                            cx.notify();
                        });
                    }),
            );
        }
        for entry in &self.agent_mcp_legacy {
            let id = dao_rs::legacy_mcp_id(&entry.name);
            let selected = self.agent_mcp_selection.iter().any(|item| *item == id);
            let label = trf(self.lang, "guiMissingEntry", &[&entry.name]);
            let target = weak.clone();
            let clicked = id.clone();
            mcp_chips = mcp_chips.child(
                div()
                    .id(SharedString::from(format!("agent-mcp-{id}")))
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(if selected {
                        theme.primary
                    } else {
                        theme.danger
                    })
                    .text_color(if selected { theme.primary } else { theme.red })
                    .text_xs()
                    .cursor_pointer()
                    .child(label)
                    .click(theme, move |_, _, app| {
                        let clicked = clicked.clone();
                        let _ = target.update(app, |this, cx| {
                            toggle_selection_id(&mut this.agent_mcp_selection, clicked);
                            cx.notify();
                        });
                    }),
            );
        }

        let mut form = v_flex()
            .gap_3()
            .child(div().text_sm().child(title))
            .child(
                h_flex()
                    .gap_3()
                    .items_end()
                    .child(
                        v_flex()
                            .gap_1()
                            .flex_1()
                            .child(caption(tr(self.lang, "guiAgentNamePlaceholder")))
                            .child(Input::new(&self.agent_name_input).cleanable(true)),
                    )
                    .child(
                        v_flex()
                            .gap_1()
                            .w(px(220.))
                            .child(caption(tr(self.lang, "guiAgentIconHint")))
                            .child(Input::new(&self.agent_icon_input).cleanable(true)),
                    ),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(caption(tr(self.lang, "guiAgentDescriptionLongPlaceholder")))
                    .child(Input::new(&self.agent_description_input).cleanable(true)),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(caption(tr(self.lang, "agentFormPrompt")))
                    .child(Textarea::new(&self.agent_prompt_input).h(px(110.))),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(caption(tr(self.lang, "guiAgentToolsHint")))
                    .child(tool_chips),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(caption(tr(self.lang, "guiAgentSkillsHint")))
                    .child(skill_chips),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(caption(
                        tr(self.lang, "guiAgentMcpHint"),
                    ))
                    .child(mcp_chips),
            );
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

    /// Open the editor on an empty draft: every tool on, no skills, no MCP.
    pub(crate) fn open_agent_create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.agent_form_open = true;
        self.agent_editing = None;
        self.agent_write_error = None;
        self.agent_delete_pending = None;
        self.agent_all_tools = true;
        self.agent_tools.clear();
        self.agent_skills.clear();
        self.agent_mcp_selection.clear();
        self.agent_mcp_legacy.clear();
        self.agent_name_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.agent_icon_input
            .update(cx, |state, cx| state.set_value("", window, cx));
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
        self.agent_all_tools = agent.tool_names.is_none();
        self.agent_tools = agent.tool_names.clone().unwrap_or_default();
        self.agent_skills = agent.skill_names.clone();
        let selection = dao_rs::split_mcp_servers(&agent.mcp_servers, &self.data.mcp_servers);
        self.agent_mcp_selection = selection.selection;
        self.agent_mcp_legacy = selection.legacy;
        self.agent_name_input.update(cx, |state, cx| {
            state.set_value(agent.name.clone(), window, cx)
        });
        self.agent_icon_input.update(cx, |state, cx| {
            state.set_value(agent.icon.clone(), window, cx)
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
    }

    /// 点「移除」：不写库，只把这一行挂到确认层上（ADR-108）。
    ///
    /// 名字跟着存，是为了问句能指着用户点的那一行——列表被别的进程改过时也一样。
    pub(crate) fn open_agent_delete(&mut self, agent_id: String) {
        self.agent_write_error = None;
        let name = self
            .data
            .agents
            .iter()
            .find(|agent| agent.agent_id == agent_id)
            .map(|agent| agent.name.clone())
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
        let icon = self.agent_icon_input.read(cx).value().to_string();
        let description = self.agent_description_input.read(cx).value().to_string();
        let system_prompt = self.agent_prompt_input.read(cx).value().to_string();
        // The source refuses an empty name in the browser before it posts
        // (`agentNameRequired`), and the route would answer 422 anyway — the same
        // check here saves a round trip and says the same thing.
        if name.is_empty() {
            self.agent_write_error = Some(tr(self.lang, "memoryNameRequired").to_string());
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
                if let Err(error) = self.reload_agents() {
                    self.agent_write_error = Some(error);
                }
            }
        }
    }
}
