//! The task composer's pickers: the agent menu, the model menu, the skill
//! picker, and the per-run permission override. Split from `composer.rs` so
//! the composer's main layout stays under the file-size rule.

use std::rc::Rc;

use super::composer::{effective_model_id, skill_label};
use crate::*;

impl Shell {
    /// The 技能 button (the source's `composer-skills`): a sparkle that opens the
    /// skill library; picking one appends a 「使用技能 …」 line to the query, which
    /// is what the model sees — the picked names themselves are only the badge
    /// count and a dedupe set, exactly `pickedSkills` in the source.
    pub(crate) fn skills_button(&self, weak: WeakEntity<Self>, picked: usize) -> AnyElement {
        let lang = self.lang;
        let skills = Rc::new(self.data.skills.clone());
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
                let mut menu = menu.min_w(px(240.)).max_h(px(320.)).scrollable(true);
                if skills.is_empty() {
                    menu = menu.item(PopupMenuItem::new(tr(lang, "skillPickerEmpty").to_string()));
                }
                for skill in skills.iter() {
                    let skill = skill.clone();
                    let weak = weak.clone();
                    menu = menu.item(PopupMenuItem::new(skill_label(&skill)).on_click(
                        move |_, window, cx| {
                            let skill = skill.clone();
                            let _ = weak.update(cx, |this, cx| {
                                this.apply_composer_skill(skill, window, cx);
                                cx.notify();
                            });
                        },
                    ));
                }
                menu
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
