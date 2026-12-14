//! The global-config page: five cards, each a value, a source badge and, in
//! write mode, its own save button.
//!
//! Every card carries where its answer came from (`database` / `default` /
//! `env`), because the number alone cannot say whether editing it would do
//! anything (ADR-024/031).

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
        if !self.writable {
            self.config_write_error = Some((section, tr(lang, "guiReadOnlyNoWrite").to_string()));
            return;
        }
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
                ConfigSection::AgentsMd => dao_rs::parse_int_input(&bytes_text)
                    .and_then(|bytes| store.set_agents_md(enabled, bytes))
                    .map(|_| ()),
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

    /// The controls under one config card, in write mode only.
    ///
    /// A read-only window would otherwise show five forms whose buttons all refuse —
    /// which is a worse lie than showing no form at all. The fields are seeded from the
    /// loaders (see `config_inputs`), so the first thing an operator does is confirm or
    /// correct a value they can already read on the card above.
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
                row = row.child(config_choice_row(
                    theme,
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
                row = row
                    .child(config_choice_row(
                        theme,
                        tr(self.lang, "guiReadAgentsMd"),
                        ConfigChoice::AgentsMdToggle,
                        current,
                        &options,
                        weak.clone(),
                    ))
                    .child(
                        v_flex()
                            .gap_1()
                            .child(caption(tr(self.lang, "guiAgentsMdBytesPlaceholder")))
                            .child(div().w(px(180.)).child(
                                Input::new(&self.config_agents_md_bytes_input).cleanable(true),
                            )),
                    );
            }
            ConfigSection::Permission => {
                let options: Vec<(Option<String>, String)> = vec![
                    (Some("ask".to_string()), tr(self.lang, "permissionModeAsk").to_string()),
                    (Some("auto_approve".to_string()), tr(self.lang, "permissionModeAuto").to_string()),
                    (Some("deny_all".to_string()), tr(self.lang, "permissionModeDenyAll").to_string()),
                ];
                row = row.child(config_choice_row(
                    theme,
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
    /// force and the **source** that decided it. In write mode the card also carries
    /// the form — the same value pre-filled, a save button, and the store's refusal
    /// under the card that produced it. Read-only keeps just the facts, because five
    /// forms whose buttons all refuse would be a worse lie than no forms at all.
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
        let editor = |section: ConfigSection| {
            if self.writable {
                Some(self.config_editor(section, theme, &weak))
            } else {
                None
            }
        };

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

        let note = if self.writable {
            tr(self.lang, "guiConfigWriteNote")
        } else {
            tr(self.lang, "guiConfigReadOnlyNote")
        };

        v_flex()
            .id("config-scroll")
            .flex_1()
            .gap_4()
            .overflow_y_scroll()
            .track_scroll(&self.config_scroll)
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(note),
            )
            .child(cards)
            .into_any_element()
    }

    pub(crate) fn settings_table(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let data = &self.data;
        let body = match self.page {
            // The source makes the workspace row the entry point to its console
            // (`WorkspaceManager.jsx` → `onOpenTasks`), so this row clicks through
            // instead of only reporting numbers.
            Page::Workspaces => {
                // 与智能体页同一条线：搜索只决定画哪些行，计数栏报的是同一个列表。
                // 空态同样分两支，源的两句文案各归其位。
                let keyword = self.workspace_search.read(cx).value();
                let matched: Vec<&Workspace> = data
                    .workspaces
                    .iter()
                    .filter(|workspace| workspace_matches(&keyword, workspace))
                    .collect();
                let total = data.workspaces.len();

                let mut rows = v_flex();
                if total == 0 {
                    rows = rows.child(empty_note(theme, tr(self.lang, "workspaceListEmpty")));
                } else if matched.is_empty() {
                    rows = rows.child(empty_note(theme, tr(self.lang, "managerSearchNoMatch")));
                }
                for workspace in &matched {
                    let workspace_id = workspace.workspace_id.clone();
                    let target = weak.clone();
                    rows = rows.child(
                        table_row(
                            theme,
                            vec![
                                workspace.name.clone(),
                                workspace.root_path.clone(),
                                workspace.session_count.to_string(),
                            ],
                        )
                        .id(SharedString::from(format!("workspace-{workspace_id}")))
                        .cursor_pointer()
                        .click(theme, move |_, _, app| {
                            let workspace_id = workspace_id.clone();
                            let _ = target.update(app, |this, cx| {
                                this.open_workspace(workspace_id);
                                cx.notify();
                            });
                        }),
                    );
                }
                v_flex()
                    .gap_4()
                    .child(manager_search_bar(
                        theme,
                        &self.workspace_search,
                        matched.len(),
                        total,
                        self.lang,
                    ))
                    .child(
                        table_frame(theme)
                            .child(table_header(
                            theme,
                            &[
                                tr(self.lang, "providerListName"),
                                tr(self.lang, "workspaceFormRoot"),
                                tr(self.lang, "workspaceListSessions"),
                            ],
                        ))
                            .child(rows),
                    )
                    .into_any_element()
            }
            // The dispatcher sends only these four pages here, so anything else is a
            // dispatch mistake. Failing loudly beats rendering a blank table that
            // looks like "no rows".
            _ => unreachable!("settings_table does not serve this page"),
        };
        // A long list can outgrow the window; scrolling the table as one unit keeps
        // the header attached to the rows instead of letting it float away.
        v_flex()
            .id("settings-scroll")
            .flex_1()
            .gap_0()
            .overflow_y_scroll()
            .child(body)
            .into_any_element()
    }
}
