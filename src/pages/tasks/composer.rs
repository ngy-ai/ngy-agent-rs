//! The task window under the turn list: the query, its agent / model /
//! confirmation pickers, and the two controls at the lower right — the context
//! meter and the create-task icon button.
//!
//! The meter is the source's `ContextMeter`: how full the selected model's
//! window already is, read back from the log (the newest turn that reported
//! usage) rather than guessed. The send button is an icon here, like the
//! source's composer; it still cannot fire — no executor (ADR-041) — so it
//! explains instead of inventing a task row that never runs.

use std::rc::Rc;

use crate::*;

impl Shell {
    /// The task window. Editing a turn pre-fills it and titles it 「编辑任务」.
    pub(crate) fn composer(&self, cx: &Context<Self>, theme: &Theme) -> AnyElement {
        let lang = self.lang;
        let weak: WeakEntity<Self> = cx.weak_entity();
        let editing = self.composer_editing.is_some();
        let title = if editing {
            tr(lang, "taskComposerEditTitle")
        } else {
            tr(lang, "taskComposerTitle")
        };

        let mut toolbar = h_flex().gap_2().items_center().flex_wrap();
        if !self.data.agents.is_empty() {
            toolbar = toolbar.child(self.agent_dropdown(weak.clone()));
        }
        if !self.data.models.is_empty() {
            toolbar = toolbar.child(self.model_dropdown(weak.clone()));
        }
        toolbar = toolbar.child(self.permission_dropdown(weak.clone()));

        let send_target = weak.clone();
        let cancel_target = weak;

        let mut composer = v_flex()
            .id("console-composer")
            .flex_shrink_0()
            .gap_2()
            .p_3()
            .border_t_1()
            .border_color(theme.border)
            .bg(theme.muted)
            .child(
                v_flex()
                    .gap_1()
                    .child(div().text_sm().child(title))
                    .child(if editing {
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(tr(lang, "composerEditNotice"))
                    } else {
                        div()
                    }),
            )
            .child(Textarea::new(&self.composer_query).h(px(80.)))
            .child(toolbar);

        if let Some(error) = &self.composer_error {
            composer = composer.child(div().text_xs().text_color(theme.red).child(error.clone()));
        }

        // 右下角两枚图标按钮（源 composer 的布局）：先是上下文用量，后是创建任务。
        let mut buttons = h_flex()
            .justify_end()
            .items_center()
            .gap_2()
            .child(self.context_meter(theme))
            .child(
                Button::new("composer-send")
                    .ghost()
                    .compact()
                    .icon(gpui_kit::assets::IconName::SendHorizontal)
                    .tooltip(tr(lang, "taskFormCreate"))
                    .on_click(move |_, _, cx| {
                        let target = send_target.clone();
                        let _ = target.update(cx, |this, cx| {
                            this.send_composer();
                            cx.notify();
                        });
                    }),
            );
        if editing {
            buttons = buttons.child(
                Button::new("composer-cancel-edit")
                    .ghost()
                    .compact()
                    .icon(gpui_kit::assets::IconName::Close)
                    .tooltip(tr(lang, "taskComposerEditCancel"))
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        let target = cancel_target.clone();
                        let _ = target.update(cx, |this, cx| {
                            this.cancel_composer_edit(window, cx);
                            cx.notify();
                        });
                    }),
            );
        }
        composer = composer.child(buttons);
        composer.into_any_element()
    }

    /// The context reading beside the send button: a dot colored by how close
    /// the session is to the window's edge, with the numbers the source's
    /// hover panel shows (`composerContextUsed`).
    ///
    /// `None` turns the meter off rather than showing a zero: a session with no
    /// recorded usage yet has no reading, and 「0%」 would read as a fact.
    pub(crate) fn context_meter(&self, theme: &Theme) -> AnyElement {
        let Some(usage) = self.context_usage.as_ref() else {
            return div().into_any_element();
        };
        let color = if usage.percent >= 95.0 {
            theme.red
        } else if usage.percent >= 80.0 {
            theme.yellow
        } else {
            theme.muted_foreground
        };
        let label = format!(
            "{:.1}% · {} / {}",
            usage.percent,
            token_total(usage.used_tokens),
            token_total(usage.max_tokens)
        );
        h_flex()
            .gap_1()
            .items_center()
            .child(Icon::new(gpui_kit::assets::IconName::CircleCheck).size(px(14.)).text_color(color))
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(label),
            )
            .into_any_element()
    }

    /// The composer's agent picker. The current value is the selected agent, or
    /// the first one when nothing was picked — the source's `effectiveAgentId`.
    fn agent_dropdown(&self, weak: WeakEntity<Self>) -> AnyElement {
        let lang = self.lang;
        let options: Vec<SelectOption> = self
            .data
            .agents
            .iter()
            .map(|agent| {
                let target = weak.clone();
                let id = agent.agent_id.clone();
                let label = if agent.name.is_empty() {
                    agent.agent_id.clone()
                } else {
                    agent.name.clone()
                };
                SelectOption {
                    label: label.clone(),
                    active: self.composer_agent.as_deref() == Some(id.as_str()),
                    pick: Rc::new(move |_, _, cx| {
                        let id = id.clone();
                        let _ = target.update(cx, |this, cx| {
                            this.composer_agent = Some(id);
                            cx.notify();
                        });
                    }),
                }
            })
            .collect();
        let label = self
            .effective_agent_name()
            .unwrap_or_else(|| tr(lang, "taskFormAgent").to_string());
        dropdown_button("composer-agent", label, options, Anchor::TopLeft)
    }

    /// The composer's model picker, same shape: the selected model or the first.
    fn model_dropdown(&self, weak: WeakEntity<Self>) -> AnyElement {
        let lang = self.lang;
        let options: Vec<SelectOption> = self
            .data
            .models
            .iter()
            .map(|model| {
                let target = weak.clone();
                let id = model.model_id.clone();
                let label = if model.name.is_empty() {
                    model.model_id.clone()
                } else {
                    model.name.clone()
                };
                SelectOption {
                    label: label.clone(),
                    active: self.composer_model.as_deref() == Some(id.as_str()),
                    pick: Rc::new(move |_, _, cx| {
                        let id = id.clone();
                        let _ = target.update(cx, |this, cx| {
                            this.composer_model = Some(id);
                            cx.notify();
                        });
                    }),
                }
            })
            .collect();
        let label = self
            .effective_model_name()
            .unwrap_or_else(|| tr(lang, "taskFormModel").to_string());
        dropdown_button("composer-model", label, options, Anchor::TopLeft)
    }

    /// The composer's confirmation-mode picker: "follow the global setting" plus
    /// the three modes, empty meaning the global one.
    fn permission_dropdown(&self, weak: WeakEntity<Self>) -> AnyElement {
        let lang = self.lang;
        let mut options: Vec<SelectOption> = Vec::new();
        {
            let target = weak.clone();
            options.push(SelectOption {
                label: tr(lang, "taskFormPermissionGlobal").to_string(),
                active: self.composer_permission.is_none(),
                pick: Rc::new(move |_, _, cx| {
                    let _ = target.update(cx, |this, cx| {
                        this.composer_permission = None;
                        cx.notify();
                    });
                }),
            });
        }
        for mode in dao_rs::PERMISSION_MODES {
            let target = weak.clone();
            let picked = mode.to_string();
            options.push(SelectOption {
                label: permission_mode_label(mode, lang),
                active: self.composer_permission.as_deref() == Some(mode),
                pick: Rc::new(move |_, _, cx| {
                    let picked = picked.clone();
                    let _ = target.update(cx, |this, cx| {
                        this.composer_permission = Some(picked);
                        cx.notify();
                    });
                }),
            });
        }
        let label = match self.composer_permission.as_deref() {
            Some(mode) => permission_mode_label(mode, lang),
            None => tr(lang, "taskFormPermissionGlobal").to_string(),
        };
        dropdown_button("composer-permission", label, options, Anchor::TopLeft)
    }

    /// The agent the picker shows: the selected one, or the first when nothing was
    /// picked (the source's `effectiveAgentId`).
    fn effective_agent_name(&self) -> Option<String> {
        let id = self
            .composer_agent
            .as_deref()
            .or_else(|| self.data.agents.first().map(|agent| agent.agent_id.as_str()))?;
        self.data
            .agents
            .iter()
            .find(|agent| agent.agent_id == id)
            .map(|agent| {
                if agent.name.is_empty() {
                    agent.agent_id.clone()
                } else {
                    agent.name.clone()
                }
            })
    }

    /// The model the picker shows, same rule as `effective_agent_name`.
    fn effective_model_name(&self) -> Option<String> {
        let id = self
            .composer_model
            .as_deref()
            .or_else(|| self.data.models.first().map(|model| model.model_id.as_str()))?;
        self.data
            .models
            .iter()
            .find(|model| model.model_id == id)
            .map(|model| {
                if model.name.is_empty() {
                    model.model_id.clone()
                } else {
                    model.name.clone()
                }
            })
    }
}

/// `formatTokenTotal` from `contextUsage.js`: binary K/M, one decimal.
pub(crate) fn token_total(tokens: i64) -> String {
    let value = tokens as f64;
    if tokens >= 1024 * 1024 {
        format!("{:.1}M", value / (1024.0 * 1024.0))
    } else if tokens >= 1024 {
        format!("{:.1}K", value / 1024.0)
    } else {
        tokens.to_string()
    }
}
