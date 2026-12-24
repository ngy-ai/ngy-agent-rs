//! The task composer's pickers: the agent menu, the model menu, the skill
//! picker, and the per-run permission override. Split from `composer.rs` so
//! the composer's main layout stays under the file-size rule.

use std::rc::Rc;

use gpui_kit::component::popover::Popover;

use super::composer::{effective_model_id, skill_label};
use crate::*;

/// The skill picker's retained search input and open flag.
pub(crate) struct ComposerSkillPickerState {
    pub(crate) open: bool,
    pub(crate) search: Entity<InputState>,
    pub(crate) _subscription: Subscription,
}

pub(crate) fn composer_skill_picker_state(
    window: &mut Window,
    cx: &mut Context<Shell>,
    lang: Lang,
) -> ComposerSkillPickerState {
    let search =
        cx.new(|cx| InputState::new(window, cx).placeholder(tr(lang, "skillSearchPlaceholder")));
    let subscription = cx.subscribe(&search, |_, _, _: &InputEvent, cx| cx.notify());
    ComposerSkillPickerState {
        open: false,
        search,
        _subscription: subscription,
    }
}

impl Shell {
    /// The 技能 button (the source's `composer-skills`): a sparkle that opens the
    /// skill library; picking one appends a 「使用技能 …」 line to the query, which
    /// is what the model sees — the picked names themselves are only the badge
    /// count and a dedupe set, exactly `pickedSkills` in the source.
    pub(crate) fn skills_button(
        &self,
        weak: WeakEntity<Self>,
        picked: usize,
        theme: &Theme,
    ) -> AnyElement {
        let lang = self.lang;
        let skills = Rc::new(self.data.skills.clone());
        let input = self.composer_skill_picker.search.clone();
        let open = self.composer_skill_picker.open;
        let theme = theme.clone();
        // The content builder runs again on every render and is an `Fn`, so the
        // entity handle travels in an `Rc` like the skill rows do.
        let weak = Rc::new(weak);
        let open_target = weak.clone();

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
        Popover::new("composer-skills-picker")
            .anchor(Anchor::BottomLeft)
            .offset(px(6.))
            .open(open)
            .w(px(340.))
            .p_2()
            .on_open_change(move |next, window, app| {
                let next = *next;
                let target = open_target.clone();
                let _ = target.update(app, |this, cx| {
                    this.composer_skill_picker.open = next;
                    if next {
                        this.composer_skill_picker.search.update(cx, |state, cx| {
                            state.set_value("", window, cx);
                            state.focus(window, cx);
                        });
                    }
                    cx.notify();
                });
            })
            .trigger(button)
            .content(move |_, _, cx| {
                let query = input.read(cx).value().trim().to_lowercase();
                let filtered: Vec<Skill> = skills
                    .iter()
                    .filter(|skill| {
                        query.is_empty()
                            || format!(
                                "{} {} {}",
                                skill.display_name, skill.name, skill.description
                            )
                            .to_lowercase()
                            .contains(&query)
                    })
                    .cloned()
                    .collect();
                let mut panel = v_flex()
                    .w_full()
                    .min_w(px(0.))
                    .gap_2()
                    .child(Input::new(&input).w_full().cleanable(true));
                if filtered.is_empty() {
                    panel = panel.child(
                        div()
                            .px_2()
                            .py_2()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child(tr(lang, "skillPickerEmpty")),
                    );
                } else {
                    let mut list = v_flex()
                        .id("composer-skill-list")
                        .w_full()
                        .min_w(px(0.))
                        .gap_1()
                        .max_h(px(240.))
                        .overflow_y_scroll();
                    for skill in filtered {
                        let target = weak.clone();
                        let label = skill_label(&skill);
                        let initial = label
                            .chars()
                            .next()
                            .map(|ch| ch.to_uppercase().to_string())
                            .unwrap_or_else(|| "?".to_string());
                        let description = if skill.description.trim().is_empty() {
                            skill.name.clone()
                        } else {
                            skill.description.clone()
                        };
                        let row = h_flex()
                            .id(SharedString::from(format!("composer-skill-{}", skill.path)))
                            .w_full()
                            .min_w(px(0.))
                            .items_center()
                            .gap_2()
                            .px_2()
                            .py_1p5()
                            .rounded_md()
                            .child(
                                div()
                                    .size(px(24.))
                                    .flex_shrink_0()
                                    .rounded_full()
                                    .bg(theme.muted)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_xs()
                                    .child(initial),
                            )
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .gap_0()
                                    .child(
                                        div().text_sm().min_w(px(0.)).text_ellipsis().child(label),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .min_w(px(0.))
                                            .text_ellipsis()
                                            .text_color(theme.muted_foreground)
                                            .child(description),
                                    ),
                            )
                            .click(&theme, move |_, window, cx| {
                                let skill = skill.clone();
                                let _ = target.update(cx, |this, cx| {
                                    this.apply_composer_skill(skill, window, cx);
                                    this.composer_skill_picker.open = false;
                                    cx.notify();
                                });
                            });
                        list = list.child(row);
                    }
                    panel = panel.child(list);
                }
                let import_target = weak.clone();
                panel.child(
                    Button::new("composer-skill-import")
                        .ghost()
                        .compact()
                        .text_xs()
                        .label(tr(lang, "skillImport").to_string())
                        .on_click(move |_, window, cx| {
                            let target = import_target.clone();
                            let _ = target.update(cx, |this, cx| {
                                this.open_skill_add(window, cx);
                                cx.notify();
                            });
                        }),
                )
            })
            .into_any_element()
    }

    /// The composer's agent picker. The current value is the selected agent, or
    /// the first one when nothing was picked — the source's `effectiveAgentId`.
    pub(crate) fn agent_dropdown(&self, weak: WeakEntity<Self>) -> AnyElement {
        let lang = self.lang;
        let agents = Rc::new(self.data.agents.clone());
        let weak = Rc::new(weak);
        let selected = self
            .composer_agent
            .clone()
            .or_else(|| self.data.agents.first().map(|agent| agent.agent_id.clone()));
        let label = self
            .effective_agent_name()
            .unwrap_or_else(|| tr(lang, "taskFormAgent").to_string());
        let current_icon = selected
            .as_deref()
            .and_then(|id| self.data.agents.iter().find(|agent| agent.agent_id == id))
            .map(|agent| agent_icon_name(agent_icon_key(agent)));
        let mut button = Button::new("composer-agent")
            .outline()
            .compact()
            .text_xs()
            .label(label)
            .tooltip(tr(lang, "taskFormAgent"));
        if let Some(icon) = current_icon {
            button = button.icon(icon);
        }
        button
            .dropdown_caret(true)
            .dropdown_menu_with_anchor(Anchor::TopLeft, move |menu, _, _| {
                let agents = agents.clone();
                let weak = weak.clone();
                let selected = selected.clone();
                let mut menu = menu.min_w(px(220.)).max_h(px(320.)).scrollable(true);
                for agent in agents.iter() {
                    let target = weak.clone();
                    let id = agent.agent_id.clone();
                    let active = selected.as_deref() == Some(id.as_str());
                    let icon = agent_icon_name(agent_icon_key(agent));
                    menu = menu.item(
                        PopupMenuItem::new(agent_display_name(agent, lang))
                            .icon(Icon::new(icon))
                            .checked(active)
                            .on_click(move |_, _, cx| {
                                let id = id.clone();
                                let _ = target.update(cx, |this, cx| {
                                    this.composer_agent = Some(id);
                                    cx.notify();
                                });
                            }),
                    );
                }
                let create_target = weak.clone();
                menu.item(
                    PopupMenuItem::new(tr(lang, "agentCreateOption").to_string()).on_click(
                        move |_, window, cx| {
                            let target = create_target.clone();
                            let _ = target.update(cx, |this, cx| {
                                this.navigate_to(Page::Agents);
                                this.open_agent_create(window, cx);
                                cx.notify();
                            });
                        },
                    ),
                )
            })
            .into_any_element()
    }

    /// The composer's model picker, same shape: the selected model or the first.
    pub(crate) fn model_dropdown(&self, weak: WeakEntity<Self>) -> AnyElement {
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
                            this.remember_composer_model(&id);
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
    pub(crate) fn permission_dropdown(&self, weak: WeakEntity<Self>) -> AnyElement {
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
        let id = self.composer_agent.as_deref().or_else(|| {
            self.data
                .agents
                .first()
                .map(|agent| agent.agent_id.as_str())
        })?;
        self.data
            .agents
            .iter()
            .find(|agent| agent.agent_id == id)
            .map(|agent| agent_display_name(agent, self.lang))
    }

    /// The model the picker shows, same rule as `effective_agent_name`.
    fn effective_model_name(&self) -> Option<String> {
        let id = effective_model_id(&self.data.models, self.composer_model.as_deref())?;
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
