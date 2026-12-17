//! The global-config page: five cards, each a value, a source badge and, in
//! write mode, its own save button.
//!
//! Every card carries where its answer came from (`database` / `default` /
//! `env`), because the number alone cannot say whether editing it would do
//! anything (ADR-024/031).

use std::rc::Rc;

use crate::*;

impl Shell {
    /// Re-read the five config values after a write.
    ///
    /// The loaders, not the saved values: a write can be normalised (the permission
    /// mode's spelling) or re-derived (a translation model id that no longer names a
    /// row), and the page has to show what the next task will actually obey. The scope
    /// is these five rows — re-running `load_overview` would let an unrelated read
    /// failure turn a successful save into an error message.
    pub(crate) fn reload_config(&mut self) -> Result<(), String> {
        // 先取语言：几个 `map_err` 闭包与 `&self.store` 同时活着。
        let lang = self.lang;
        let Some(store) = &self.store else {
            return Ok(());
        };
        let permission_mode_env = std::env::var("PERMISSION_MODE").ok();
        let config = ConfigView {
            max_steps: store
                .max_steps_config()
                .map_err(|error| trf(lang, "guiLoadMaxStepsFailed", &[&error.to_string()]))?,
            agents_md: store
                .agents_md_config()
                .map_err(|error| trf(lang, "guiLoadAgentsMdFailed", &[&error.to_string()]))?,
            permission_mode: store
                .permission_mode_config(permission_mode_env.as_deref())
                .map_err(|error| trf(lang, "guiLoadPermissionModeFailed", &[&error.to_string()]))?,
            translation: store
                .translation_config()
                .map_err(|error| trf(lang, "guiLoadTranslationFailed", &[&error.to_string()]))?,
            retention: store
                .retention_config()
                .map_err(|error| trf(lang, "guiLoadRetentionFailed", &[&error.to_string()]))?,
        };
        self.data.config = config;
        Ok(())
    }

    /// Save one panel.
    ///
    /// The window re-implements no rule: the text becomes an integer here, and every
    /// bound, the permission-mode spelling and the model-existence check belong to the
    /// store (ADR-031). What lands on the page is the store's own sentence, except for
    /// the text-to-integer step, which the source does in the browser and the window
    /// has to do somewhere.
    pub(crate) fn save_config(&mut self, section: ConfigSection, cx: &mut Context<Self>) {
        let lang = self.lang;
        self.config_write_error = None;
        let steps_text = self.config_max_steps_input.read(cx).value().to_string();
        let bytes_text = self
            .config_agents_md_bytes_input
            .read(cx)
            .value()
            .to_string();
        let days_text = self
            .config_retention_days_input
            .read(cx)
            .value()
            .to_string();
        let enabled = self.config_agents_md_enabled;
        let translation = self.config_translation_choice.clone();
        let permission = self.config_permission_choice.clone();

        // The store borrow ends before `reload_config` needs `&mut self`.
        let result = {
            let Some(store) = &self.store else {
                return;
            };
            match section {
                ConfigSection::MaxSteps => dao_rs::parse_int_input(&steps_text)
                    .and_then(|steps| store.set_max_steps(steps))
                    .map(|_| ()),
                ConfigSection::Translation => store
                    .set_translation_model(translation.as_deref().unwrap_or(""))
                    .map(|_| ()),
                ConfigSection::AgentsMd => {
                    // 「不读取」时上限框已隐藏，操作员改不了它，保存就用库里当前值，
                    // 不能让一个看不见的输入框挡住下拉的保存（ADR-097）。
                    let bytes = if enabled {
                        dao_rs::parse_int_input(&bytes_text)
                    } else {
                        Ok(self.data.config.agents_md.max_bytes)
                    };
                    bytes
                        .and_then(|bytes| store.set_agents_md(enabled, bytes))
                        .map(|_| ())
                }
                // `None` is not a mode the request schema accepts, and the chip row
                // always has one selected — so reaching `None` is a window bug, not an
                // operator mistake, and saying so is more useful than sending "ask".
                ConfigSection::Permission => match permission {
                    Some(mode) => store.set_permission_mode(&mode).map(|_| ()),
                    None => Err(dao_rs::ConfigWriteError::Rejected(
                        tr(lang, "guiPickPermissionMode").to_string(),
                    )),
                },
                ConfigSection::Retention => dao_rs::parse_int_input(&days_text)
                    .and_then(|days| store.set_retention_days(days))
                    .map(|_| ()),
            }
        };
        match result {
            Ok(()) => {
                if let Err(error) = self.reload_config() {
                    self.config_write_error = Some((section, error));
                }
            }
            Err(error) => {
                self.config_write_error = Some((section, error.detail().to_string()));
            }
        }
    }

    /// 全局配置页顶部的窗口偏好卡：版本控制面板的默认视图（ADR-139）。
    ///
    /// 这一项不写 `settings` 表，写窗口自己的 `ui.json`；下拉选中即生效并落盘，
    /// 没有「保存」按钮。面板菜单里的切换只改当前这次，不改这里的默认值。
    pub(crate) fn config_git_view_card(
        &self,
        theme: &Theme,
        weak: &WeakEntity<Self>,
    ) -> AnyElement {
        let lang = self.lang;
        let current = self.git_view_default;
        let options: Vec<SelectOption> = [GitViewChoice::Tree, GitViewChoice::List]
            .into_iter()
            .map(|choice| {
                let target = weak.clone();
                SelectOption {
                    label: choice.label(lang).to_string(),
                    active: choice == current,
                    pick: Rc::new(move |_, _, cx| {
                        let target = target.clone();
                        let _ = target.update(cx, |this, cx| {
                            if this.git_view_default == choice {
                                return;
                            }
                            this.git_view_default = choice;
                            save_ui_prefs(&this.ui_prefs());
                            cx.notify();
                        });
                    }),
                }
            })
            .collect();
        let current_label = current.label(lang).to_string();
        let editor = v_flex()
            .gap_1()
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr(lang, "guiGitDefaultViewLabel")),
            )
            .child(dropdown_button(
                "config-git-view",
                current_label.clone(),
                options,
                Anchor::TopLeft,
            ));
        config_card(
            theme,
            tr(lang, "guiGitDefaultView"),
            "ui",
            &[(tr(lang, "guiGitDefaultViewCurrent"), current_label)],
            "ui.json · gitView",
            tr(lang, "guiGitDefaultViewHint"),
            Some(editor.into_any_element()),
            lang,
        )
    }

    /// The controls under one config card.
    ///
    /// The fields are seeded from the loaders (see `config_inputs`), so the first thing
    /// an operator does is confirm or correct a value they can already read on the card
    /// above.
    pub(crate) fn config_editor(
        &self,
        section: ConfigSection,
        theme: &Theme,
        weak: &WeakEntity<Self>,
    ) -> AnyElement {
        let caption = |text: &'static str| {
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(text)
        };
        let mut row = h_flex().flex_wrap().items_end().gap_3();
        match section {
            ConfigSection::MaxSteps => {
                row = row.child(
                    v_flex()
                        .gap_1()
                        .child(caption(tr(self.lang, "guiMaxStepsPlaceholder")))
                        .child(
                            div()
                                .w(px(160.))
                                .child(Input::new(&self.config_max_steps_input).cleanable(true)),
                        ),
                );
            }
            ConfigSection::Translation => {
                // The model list is the same one the schedule editor offers, plus
                // "不翻译" first: an empty id is how the feature is turned off, and
                // that is a state worth being able to click rather than type.
                let mut options: Vec<(Option<String>, String)> = vec![(None, tr(self.lang, "translationModelOff").to_string())];
                options.extend(self.data.models.iter().map(|model| {
                    (
                        Some(model.model_id.clone()),
                        if model.name.is_empty() {
                            model.model_id.clone()
                        } else {
                            model.name.clone()
                        },
                    )
                }));
                row = row.child(config_dropdown(
                    theme,
                    "config-translation",
                    tr(self.lang, "translationModelLabel"),
                    ConfigChoice::Translation,
                    self.config_translation_choice.as_deref(),
                    &options,
                    weak.clone(),
                ));
            }
            ConfigSection::AgentsMd => {
                let options: Vec<(Option<String>, String)> = vec![
                    (Some("on".to_string()), tr(self.lang, "guiReadOn").to_string()),
                    (Some("off".to_string()), tr(self.lang, "guiReadOff").to_string()),
                ];
                let current = if self.config_agents_md_enabled {
                    Some("on")
                } else {
                    Some("off")
                };
                row = row.child(config_dropdown(
                    theme,
                    "config-agents-md",
                    tr(self.lang, "guiReadAgentsMd"),
                    ConfigChoice::AgentsMdToggle,
                    current,
                    &options,
                    weak.clone(),
                ));
                // 「不读取」时字节上限没有意义：输入框藏起来，只留一行「是否读取」；
                // 选回「读取」再出现，已填的数仍在 InputState 里（ADR-097）。
                if self.config_agents_md_enabled {
                    row = row.child(
                        v_flex()
                            .gap_1()
                            .child(caption(tr(self.lang, "guiAgentsMdBytesPlaceholder")))
                            .child(div().w(px(180.)).child(
                                Input::new(&self.config_agents_md_bytes_input).cleanable(true),
                            )),
                    );
                }
            }
            ConfigSection::Permission => {
                let options: Vec<(Option<String>, String)> = vec![
                    (Some("ask".to_string()), tr(self.lang, "permissionModeAsk").to_string()),
                    (Some("auto_approve".to_string()), tr(self.lang, "permissionModeAuto").to_string()),
                    (Some("deny_all".to_string()), tr(self.lang, "permissionModeDenyAll").to_string()),
                ];
                row = row.child(config_dropdown(
                    theme,
                    "config-permission",
                    tr(self.lang, "guiGlobalMode"),
                    ConfigChoice::Permission,
                    self.config_permission_choice.as_deref(),
                    &options,
                    weak.clone(),
                ));
            }
            ConfigSection::Retention => {
                row =
                    row.child(
                        v_flex()
                            .gap_1()
                            .child(caption(tr(self.lang, "guiRetentionDaysPlaceholder")))
                            .child(div().w(px(160.)).child(
                                Input::new(&self.config_retention_days_input).cleanable(true),
                            )),
                    );
            }
        }

        let target = weak.clone();
        row = row.child(
            action_button(theme, tr(self.lang, "webSearchSave"), false)
                .id(SharedString::from(format!("save-{section:?}")))
                .click(theme, move |_, _, app| {
                    let _ = target.update(app, |this, cx| {
                        this.save_config(section, cx);
                        cx.notify();
                    });
                }),
        );

        let mut editor = v_flex().gap_2().child(row);
        if let Some((failed, message)) = &self.config_write_error {
            if *failed == section {
                editor = editor.child(div().text_xs().text_color(theme.red).child(message.clone()));
            }
        }
        editor.into_any_element()
    }

    /// The global settings page: five panels from `SettingsPanels.jsx`.
    ///
    /// Each card keeps the two things a form's input box cannot show: the value in
    /// force and the **source** that decided it. The card also carries the form — the
    /// same value pre-filled, a save button, and the store's refusal under the card
    /// that produced it.
    pub(crate) fn config_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let config = &self.data.config;

        let translation_value = if config.translation.model_name.is_empty() {
            tr(self.lang, "translationModelOff").to_string()
        } else {
            config.translation.model_name.clone()
        };
        let translation_id = if config.translation.model_id.is_empty() {
            "—".to_string()
        } else {
            config.translation.model_id.clone()
        };
        let retention_value = if config.retention.retention_days == 0 {
            tr(self.lang, "guiRetentionKeepAllDays").to_string()
        } else {
            trf(
                self.lang,
                "guiDayCount",
                &[&config.retention.retention_days.to_string()],
            )
        };
        let editor = |section: ConfigSection| Some(self.config_editor(section, theme, &weak));

        let cards = v_flex()
            .gap_4()
            .child(config_card(
                theme,
                tr(self.lang, "maxStepsTitle"),
                &config.max_steps.source,
                &[
                    (
                        tr(self.lang, "guiMaxSteps"),
                        trf(
                            self.lang,
                            "guiStepCount",
                            &[&config.max_steps.max_steps.to_string()],
                        ),
                    ),
                    (
                        tr(self.lang, "guiAllowedRange"),
                        tr(self.lang, "guiAllowedRangeSteps").to_string(),
                    ),
                ],
                "settings.agent_max_steps",
                tr(self.lang, "maxStepsHint"),
                editor(ConfigSection::MaxSteps),
                self.lang,
            ))
            .child(config_card(
                theme,
                tr(self.lang, "translationTitle"),
                &config.translation.source,
                &[
                    (tr(self.lang, "translationModelLabel"), translation_value),
                    (tr(self.lang, "guiModelId"), translation_id),
                ],
                "settings.translation_model_id",
                tr(self.lang, "guiTranslationCardHint"),
                editor(ConfigSection::Translation),
                self.lang,
            ))
            .child(config_card(
                theme,
                tr(self.lang, "agentsMdTitle"),
                &config.agents_md.source,
                &[
                    (
                        tr(self.lang, "agentsMdEnabled"),
                        yes_no(config.agents_md.enabled, self.lang),
                    ),
                    (
                        tr(self.lang, "agentsMdMaxBytes"),
                        trf(
                            self.lang,
                            "guiByteCount",
                            &[
                                &config.agents_md.max_bytes.to_string(),
                                &(config.agents_md.max_bytes / 1024).to_string(),
                            ],
                        ),
                    ),
                ],
                "settings.agents_md_config",
                tr(self.lang, "agentsMdHint"),
                editor(ConfigSection::AgentsMd),
                self.lang,
            ))
            .child(config_card(
                theme,
                tr(self.lang, "permissionModeTitle"),
                &config.permission_mode.source,
                &[
                    (
                        tr(self.lang, "permissionModeSet"),
                        permission_mode_label(&config.permission_mode.mode, self.lang),
                    ),
                    (
                        tr(self.lang, "guiModeValue"),
                        config.permission_mode.mode.clone(),
                    ),
                ],
                tr(self.lang, "guiPermissionModeSource"),
                tr(self.lang, "guiPermissionCardHint"),
                editor(ConfigSection::Permission),
                self.lang,
            ))
            .child(config_card(
                theme,
                tr(self.lang, "retentionTitle"),
                &config.retention.source,
                &[(tr(self.lang, "guiRetentionDays"), retention_value)],
                "settings.task_retention_days",
                tr(self.lang, "guiRetentionCleanupHint"),
                editor(ConfigSection::Retention),
                self.lang,
            ));

        let note = tr(self.lang, "guiConfigWriteNote");
        let git_view_card = self.config_git_view_card(theme, &weak);

        v_flex()
            .id("config-scroll")
            .flex_1()
            .gap_4()
            .overflow_y_scroll()
            .track_scroll(&self.config_scroll)
            .child(git_view_card)
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(note),
            )
            .child(cards)
            .into_any_element()
    }

}
