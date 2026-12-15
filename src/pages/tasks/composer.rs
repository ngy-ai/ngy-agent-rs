//! The task window under the turn list: the query, its agent / model / skills
//! controls, and the two controls at the toolbar's right — the context meter and
//! the create-task icon button.
//!
//! The layout mirrors the source composer (`TaskComposer.jsx`): the confirmation
//! override is pinned to the panel header, and one toolbar row carries the agent,
//! the model, the skills button, then — flush right — the meter and the send
//! button. The meter is the source's `ContextMeter`: how full the selected
//! model's window already is, read back from the log (the newest turn that
//! reported usage) rather than guessed. The send button is an icon here, like the
//! source's composer; it launches the turn through `agent-rs` on the background
//! executor, and while that run is active it swaps to the stop button (ADR-100,
//! superseding ADR-041 for sending).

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
        let cancel_target = weak.clone();

        // The header owns the confirmation override, like the source's
        // `composer-permission-select` beside the title: the pick is per task,
        // not per keystroke, and keeping it out of the toolbar leaves the whole
        // bottom row for the pickers and the send button.
        let mut header_right = h_flex().items_center().gap_1().flex_shrink_0();
        if !self.data.agents.is_empty() || !self.data.models.is_empty() {
            header_right = header_right.child(self.permission_dropdown(weak.clone()));
        }
        header_right = header_right.children(editing.then(|| {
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
                })
                .into_any_element()
        }));

        let header = h_flex()
            .items_center()
            .justify_between()
            .gap_2()
            .min_w(px(0.))
            .child(
                v_flex()
                    .min_w(px(0.))
                    .gap_0()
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
            .child(header_right);

        // One toolbar row, the source's `composer-toolbar`: pickers and the
        // skills button on the left, the meter and send flush right. `flex_wrap`
        // on the left group lets long model names wrap instead of squeezing the
        // actions out of the pane.
        let mut left = h_flex()
            .items_center()
            .gap_1()
            .min_w(px(0.))
            .flex_wrap()
            .child(self.skills_button(weak.clone()));
        if !self.data.agents.is_empty() {
            left = left.child(self.agent_dropdown(weak.clone()));
        }
        if !self.data.models.is_empty() {
            left = left.child(self.model_dropdown(weak.clone()));
        }
        let right = h_flex()
            .items_center()
            .gap_1()
            .flex_shrink_0()
            .child(self.context_meter(theme))
            .child(self.send_button(weak.clone()));

        // The pane's height budget is tight at the default window size (the turn
        // list's `flex_1` gives the composer what is left), so every vertical
        // spend here is deliberate: compact padding, a 56 px textarea. A taller
        // draft box once pushed the toolbar row below the pane edge, and a
        // clipped send button reads as a missing one.
        // `gap_1_5` 不是 6px：带下划线的 `_1_5` 是分数（`relative(0.2)` = 容器高的 20%），
        // 间距刻度才是 `gap_1p5`（`rems(0.375)` = 6px）。百分比 gap 在 intrinsic
        // sizing 里按 0 计、渲染时又按容器高展开，composer 的 flex-basis 因此被算小
        // 整整两个 gap，工具行被挤出窗口（2026-12-15 实拍确认）。
        let mut composer = v_flex()
            .id("console-composer")
            .flex_shrink_0()
            .gap_1p5()
            .p_2()
            .border_t_1()
            .border_color(theme.border)
            .bg(theme.muted)
            .child(header)
            .child(Textarea::new(&self.composer_query).h(px(56.)))
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .min_w(px(0.))
                    .child(left)
                    .child(right),
            );

        if let Some(error) = &self.composer_error {
            composer = composer.child(div().text_xs().text_color(theme.red).child(error.clone()));
        }
        composer.into_any_element()
    }

    /// The 技能 button (the source's `composer-skills`): a sparkle that opens the
    /// skill library; picking one appends a 「使用技能 …」 line to the query, which
    /// is what the model sees — the picked names themselves are only the badge
    /// count and a dedupe set, exactly `pickedSkills` in the source.
    fn skills_button(&self, weak: WeakEntity<Self>) -> AnyElement {
        use std::rc::Rc;

        let lang = self.lang;
        let skills = Rc::new(self.data.skills.clone());
        let picked = self.composer_skills.len();
        // The menu builder runs again on every open and is an `Fn`, so the entity
        // handle travels in an `Rc` like the skill rows do.
        let weak = Rc::new(weak);

        let mut button = Button::new("composer-skills")
            .ghost()
            .compact()
            .icon(gpui_kit::assets::IconName::Sparkles)
            .tooltip(tr(lang, "taskFormSkills"));
        if picked > 0 {
            // The count rides in the button, the way the source's
            // `composer-skill-count` badge does.
            button = button.label(picked.to_string());
        }
        button
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                let skills = skills.clone();
                // `max_h` 要配 `scrollable(true)` 才生效（PopupMenu 渲染处按它
                // 决定是否套 `overflow_y_scroll` 与滚动条），否则同样溢出窗口。
                let mut menu = menu
                    .min_w(px(240.))
                    .max_h(px(320.))
                    .scrollable(true);
                if skills.is_empty() {
                    menu = menu.item(PopupMenuItem::new(tr(lang, "skillPickerEmpty").to_string()));
                }
                for skill in skills.iter() {
                    let skill = skill.clone();
                    let weak = weak.clone();
                    menu = menu.item(
                        PopupMenuItem::new(skill_label(&skill)).on_click(move |_, window, cx| {
                            let skill = skill.clone();
                            let _ = weak.update(cx, |this, cx| {
                                this.apply_composer_skill(skill, window, cx);
                                cx.notify();
                            });
                        }),
                    );
                }
                menu
            })
            .into_any_element()
    }

    /// The create-task button, or the stop button while this window's own run is in
    /// flight — the source composer swaps the same two icons on `composerRunning`.
    /// Sending launches through `agent-rs`; stopping asks the run to stop and settles
    /// the row at the click (ADR-100).
    fn send_button(&self, weak: WeakEntity<Self>) -> AnyElement {
        let lang = self.lang;
        if self.task_runtime.active.is_some() {
            return Button::new("composer-stop")
                .ghost()
                .compact()
                .icon(gpui_kit::assets::IconName::Square)
                .tooltip(tr(lang, "taskStop"))
                .on_click(move |_, _, cx| {
                    let target = weak.clone();
                    let _ = target.update(cx, |this, cx| {
                        this.stop_composer_task();
                        cx.notify();
                    });
                })
                .into_any_element();
        }
        Button::new("composer-send")
            .primary()
            .compact()
            .icon(gpui_kit::assets::IconName::SendHorizontal)
            .tooltip(tr(lang, "taskFormCreate"))
            .on_click(move |_, window, cx| {
                let target = weak.clone();
                let _ = target.update(cx, |this, cx| {
                    this.send_composer(window, cx);
                    cx.notify();
                });
            })
            .into_any_element()
    }

    /// The context reading beside the send button: a ring colored by how close
    /// the session is to the window's edge, with the fill growing toward the
    /// percent (the source's `ContextMeter` ring), and the short percent beside
    /// it — the full `used / max` numbers the source shows in its hover panel
    /// would not fit a 320 px pane.
    ///
    /// No reading still shows an empty ring — a session nobody has asked anything
    /// in yet has nothing to fill it with, and hiding the meter entirely read as
    /// the feature being missing.
    pub(crate) fn context_meter(&self, theme: &Theme) -> AnyElement {
        let (color, fill, label) = match self.context_usage.as_ref() {
            Some(usage) => {
                let color = if usage.percent >= 95.0 {
                    theme.red
                } else if usage.percent >= 80.0 {
                    theme.yellow
                } else {
                    theme.foreground
                };
                let percent = usage.percent.clamp(0.0, 100.0);
                let label = format!("{percent:.0}%");
                (color, percent, Some(label))
            }
            // An unread session: an empty, quiet ring, not a colored zero.
            None => (theme.border, 0.0, None),
        };
        // The dot inside the ring grows with the reading: 0% is a pinprick, 100%
        // fills the ring's inner width (10 px inside the 14 px ring).
        let dot = px(2.0 + 8.0 * fill as f32 / 100.0).max(px(2.0));
        let mut meter = h_flex().items_center().gap_1().flex_shrink_0().child(
            div()
                .id("composer-context")
                .size(px(14.))
                .rounded_full()
                .border_1()
                .border_color(color)
                .flex()
                .items_center()
                .justify_center()
                .child(div().size(dot).rounded_full().bg(color)),
        );
        if let Some(label) = label {
            meter = meter.child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(label),
            );
        }
        meter.into_any_element()
    }

    /// Picking a skill appends the source's line (`applySkill`): 「使用技能 名称」,
    /// plus the description when there is one, so the model receives the same
    /// prompt the Web composer would have sent. The pick is remembered only for
    /// the badge count and to avoid doubling the same name.
    pub(crate) fn apply_composer_skill(
        &mut self,
        skill: Skill,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let label = skill_label(&skill);
        let line = if skill.description.is_empty() {
            trf(self.lang, "composerSkillLine", &[&label])
        } else {
            trf(
                self.lang,
                "composerSkillLineDesc",
                &[&label, &skill.description],
            )
        };
        let current = self.composer_query.read(cx).value().to_string();
        let next = if current.is_empty() {
            line
        } else {
            format!("{current}\n{line}")
        };
        self.composer_query
            .update(cx, |state, cx| state.set_value(next, window, cx));
        if !self.composer_skills.iter().any(|name| name == &skill.name) {
            self.composer_skills.push(skill.name.clone());
        }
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
        dropdown_button("composer-permission", label, options, Anchor::TopRight)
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

/// What a picker row and the appended line call the skill: the frontmatter
/// `display_name`, falling back to the folder name (`applySkill`'s
/// `display_name || name`).
pub(crate) fn skill_label(skill: &Skill) -> String {
    if skill.display_name.is_empty() {
        skill.name.clone()
    } else {
        skill.display_name.clone()
    }
}
