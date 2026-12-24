//! The global-config page: the window-preference card plus the five database
//! settings panels from `SettingsPanels.jsx`.
//!
//! Each panel is the source's `panel-titlebar` shape: title and `当前来源: …` on the
//! left, a per-panel refresh button on the right, then the editable form, save button
//! and hint. Every answer carries where it came from (`database` / `default` / `env` /
//! `ui`), because the number alone cannot say whether editing it would do anything
//! (ADR-024/031). The current value lives in the input or dropdown itself; the panel
//! does not repeat it as a read-only summary above the form.

use std::rc::Rc;

use gpui_kit::component::Disableable as _;

use crate::*;

/// 源 `SettingsPanels.jsx` 标题栏的第二行：`当前来源: 数据库 / 默认值 / 环境变量`。
///
/// 五个面板各有一组自己的源键：权限模式的兜底来源是环境变量，其余四项是默认值。
pub(crate) fn config_source_label(section: ConfigSection, lang: Lang, source: &str) -> String {
    let (current, db, fallback) = match section {
        ConfigSection::MaxSteps => (
            "maxStepsCurrentSource",
            "maxStepsSourceDb",
            "maxStepsSourceDefault",
        ),
        ConfigSection::Translation => (
            "translationCurrentSource",
            "translationSourceDb",
            "translationSourceDefault",
        ),
        ConfigSection::AgentsMd => (
            "agentsMdCurrentSource",
            "agentsMdSourceDb",
            "agentsMdSourceDefault",
        ),
        ConfigSection::Permission => (
            "permissionModeCurrentSource",
            "permissionModeSourceDb",
            "permissionModeSourceEnv",
        ),
        ConfigSection::Retention => (
            "retentionCurrentSource",
            "retentionSourceDb",
            "retentionSourceDefault",
        ),
    };
    let source_key = if source == "database" { db } else { fallback };
    format!("{}: {}", tr(lang, current), tr(lang, source_key))
}

/// 配置页数字框的订阅：输入变化让「未变更禁用」跟着重画；回车只在 `changed` 时提交
/// （源 `<form onSubmit>` 的隐式提交遇到禁用的提交按钮不会触发）。
pub(crate) fn config_input_subscription(
    window: &mut Window,
    cx: &mut Context<Shell>,
    input: &Entity<InputState>,
    section: ConfigSection,
) -> Subscription {
    let weak = cx.weak_entity();
    window.subscribe(input, cx, move |_, event: &InputEvent, window, app| {
        let Some(shell) = weak.upgrade() else {
            return;
        };
        match event {
            InputEvent::Change => shell.update(app, |_, cx| cx.notify()),
            InputEvent::PressEnter { .. } => shell.update(app, |this, cx| {
                if this.page == Page::Config
                    && !this.window_modal_open()
                    && this.config_changed(section, cx)
                {
                    this.save_config(section, window, cx);
                    cx.notify();
                }
            }),
            _ => {}
        }
    })
}

/// 一个字段：上面一行说明，下面控件；与 `forms::config_dropdown` 同一形状。
fn config_field(theme: &Theme, label: &str, control: impl IntoElement) -> Div {
    v_flex()
        .gap_1()
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(label.to_string()),
        )
        .child(control)
}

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

    /// 一个面板标题栏的刷新按钮：重读五项配置，并把被点的这一块写回控件。
    ///
    /// 源 `onRefresh` 每块只拉自己那一项；桌面端五次读取都在同一个 SQLite 里，
    /// 重读整组配置不会多出网络往返，另一块被别处改过也能顺带看到最新值。只有被点的
    /// 这一块把值写回草稿，别的卡片上没保存的输入不会被冲掉。
    pub(crate) fn refresh_config_section(
        &mut self,
        section: ConfigSection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.config_write_error = None;
        match self.reload_config() {
            Ok(()) => self.sync_config_editor(section, window, cx),
            Err(error) => self.config_write_error = Some((section, error)),
        }
        cx.notify();
    }

    /// Save one panel.
    ///
    /// The window re-implements no rule: the text becomes an integer here, and every
    /// bound, the permission-mode spelling and the model-existence check belong to the
    /// store (ADR-031). What lands on the page is the store's own sentence, except for
    /// the text-to-integer step, which the source does in the browser and the window
    /// has to do somewhere.
    pub(crate) fn save_config(
        &mut self,
        section: ConfigSection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
                // `None` is not a mode the request schema accepts, and the dropdown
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
                } else {
                    self.sync_config_editor(section, window, cx);
                }
            }
            Err(error) => {
                self.config_write_error = Some((section, error.detail().to_string()));
            }
        }
    }

    /// Put the reloaded value back into the control that was just saved.
    ///
    /// The cards no longer print a separate read-only value above the form, so the
    /// input itself has to show what the next task will obey — including when the
    /// store accepted a different spelling than the text typed (`007` → `7`, or a
    /// hidden bytes field kept while AGENTS.md is turned off). Only this card's
    /// controls are touched: other cards may hold unsaved drafts.
    fn sync_config_editor(
        &mut self,
        section: ConfigSection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match section {
            ConfigSection::MaxSteps => {
                let value = self.data.config.max_steps.max_steps.to_string();
                self.config_max_steps_input
                    .update(cx, |state, cx| state.set_value(value, window, cx));
            }
            ConfigSection::Translation => {
                let model_id = self.data.config.translation.model_id.clone();
                self.config_translation_choice = if model_id.is_empty() {
                    None
                } else {
                    Some(model_id)
                };
            }
            ConfigSection::AgentsMd => {
                self.config_agents_md_enabled = self.data.config.agents_md.enabled;
                let value = self.data.config.agents_md.max_bytes.to_string();
                self.config_agents_md_bytes_input
                    .update(cx, |state, cx| state.set_value(value, window, cx));
            }
            ConfigSection::Permission => {
                self.config_permission_choice = Some(self.data.config.permission_mode.mode.clone());
            }
            ConfigSection::Retention => {
                let value = self.data.config.retention.retention_days.to_string();
                self.config_retention_days_input
                    .update(cx, |state, cx| state.set_value(value, window, cx));
            }
        }
    }

    /// 源每个面板的 `changed`：只有草稿与当前配置不同才点亮「保存」。
    fn config_changed(&self, section: ConfigSection, cx: &Context<Self>) -> bool {
        match section {
            ConfigSection::MaxSteps => {
                let value = self.config_max_steps_input.read(cx).value().to_string();
                !value.is_empty() && value != self.data.config.max_steps.max_steps.to_string()
            }
            ConfigSection::Translation => {
                self.config_translation_choice.as_deref().unwrap_or("")
                    != self.data.config.translation.model_id
            }
            ConfigSection::AgentsMd => {
                let value = self
                    .config_agents_md_bytes_input
                    .read(cx)
                    .value()
                    .to_string();
                self.config_agents_md_enabled != self.data.config.agents_md.enabled
                    || value != self.data.config.agents_md.max_bytes.to_string()
            }
            ConfigSection::Permission => {
                self.config_permission_choice
                    .as_deref()
                    .is_some_and(|mode| {
                        !mode.is_empty() && mode != self.data.config.permission_mode.mode
                    })
            }
            ConfigSection::Retention => {
                let value = self
                    .config_retention_days_input
                    .read(cx)
                    .value()
                    .to_string();
                !value.is_empty() && value != self.data.config.retention.retention_days.to_string()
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
            "ui.json · gitView",
            tr(lang, "guiGitDefaultViewHint"),
            Some(editor.into_any_element()),
            lang,
        )
    }

    /// The controls under one config panel.
    ///
    /// The fields are seeded from the loaders (see `config_inputs`), so an operator
    /// reads the current value in the control itself and confirms or corrects it.
    /// Labels, hints, options and the save key come from `SettingsPanels.jsx`; the
    /// save button is disabled until the draft differs from the loaded config.
    pub(crate) fn config_editor(
        &self,
        section: ConfigSection,
        theme: &Theme,
        weak: &WeakEntity<Self>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let mut row = h_flex().flex_wrap().items_end().gap_3();
        match section {
            ConfigSection::MaxSteps => {
                row = row.child(config_field(
                    theme,
                    tr(self.lang, "maxStepsSet"),
                    div()
                        .w(px(160.))
                        .child(Input::new(&self.config_max_steps_input).cleanable(true)),
                ));
            }
            ConfigSection::Translation => {
                // The model list is the same one the schedule editor offers, plus
                // "不翻译" first: an empty id is how the feature is turned off, and
                // that is a state worth being able to click rather than type.
                let current_id = self.data.config.translation.model_id.as_str();
                let known = self
                    .data
                    .models
                    .iter()
                    .any(|model| model.model_id == current_id);
                let mut options: Vec<(Option<String>, String)> =
                    vec![(None, tr(self.lang, "translationModelOff").to_string())];
                // 源 `!known && current ? <option value={current}>{current}</option> : null`：
                // 库里的模型被删了而列表还没刷新时，至少把当前 id 留在选项里。
                if !current_id.is_empty() && !known {
                    options.push((Some(current_id.to_string()), current_id.to_string()));
                }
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
                    (
                        Some("on".to_string()),
                        tr(self.lang, "agentsMdEnabledOn").to_string(),
                    ),
                    (
                        Some("off".to_string()),
                        tr(self.lang, "agentsMdEnabledOff").to_string(),
                    ),
                ];
                let current = if self.config_agents_md_enabled {
                    Some("on")
                } else {
                    Some("off")
                };
                row = row.child(config_dropdown(
                    theme,
                    "config-agents-md",
                    tr(self.lang, "agentsMdEnabled"),
                    ConfigChoice::AgentsMdToggle,
                    current,
                    &options,
                    weak.clone(),
                ));
                // 选「关闭」时字节上限没有意义：输入框藏起来，只留一行「读取工作区
                // AGENTS.md」；选回「开启」再出现，已填的数仍在 InputState 里（ADR-097）。
                if self.config_agents_md_enabled {
                    row = row.child(config_field(
                        theme,
                        tr(self.lang, "agentsMdMaxBytes"),
                        div()
                            .w(px(180.))
                            .child(Input::new(&self.config_agents_md_bytes_input).cleanable(true)),
                    ));
                }
            }
            ConfigSection::Permission => {
                let options: Vec<(Option<String>, String)> = vec![
                    (
                        Some("ask".to_string()),
                        tr(self.lang, "permissionModeAsk").to_string(),
                    ),
                    (
                        Some("auto_approve".to_string()),
                        tr(self.lang, "permissionModeAuto").to_string(),
                    ),
                    (
                        Some("deny_all".to_string()),
                        tr(self.lang, "permissionModeDenyAll").to_string(),
                    ),
                ];
                row = row.child(config_dropdown(
                    theme,
                    "config-permission",
                    tr(self.lang, "permissionModeSet"),
                    ConfigChoice::Permission,
                    self.config_permission_choice.as_deref(),
                    &options,
                    weak.clone(),
                ));
            }
            ConfigSection::Retention => {
                row = row.child(config_field(
                    theme,
                    tr(self.lang, "retentionSetDays"),
                    div()
                        .w(px(160.))
                        .child(Input::new(&self.config_retention_days_input).cleanable(true)),
                ));
            }
        }

        let save_key = match section {
            ConfigSection::MaxSteps => "maxStepsSave",
            ConfigSection::Translation => "translationSave",
            ConfigSection::AgentsMd => "agentsMdSave",
            ConfigSection::Permission => "permissionModeSave",
            ConfigSection::Retention => "retentionSave",
        };
        let changed = self.config_changed(section, cx);
        let target = weak.clone();
        let mut save = Button::new(SharedString::from(format!("save-{section:?}")))
            .primary()
            .compact()
            .text_xs()
            .label(tr(self.lang, save_key))
            .disabled(!changed);
        if changed {
            save = save.on_click(move |_, window, app| {
                let _ = target.update(app, |this, cx| {
                    this.save_config(section, window, cx);
                    cx.notify();
                });
            });
        }
        row = row.child(save);

        let mut editor = v_flex().gap_2().child(row);
        if let Some((failed, message)) = &self.config_write_error
            && *failed == section
        {
            editor = editor.child(div().text_xs().text_color(theme.red).child(message.clone()));
        }
        editor.into_any_element()
    }

    /// 源面板的标题栏 + 正文：标题、`当前来源`、刷新按钮，下面是表单与提示。
    #[allow(clippy::too_many_arguments)]
    fn config_panel_for(
        &self,
        section: ConfigSection,
        title: &'static str,
        source: &str,
        refresh_key: &'static str,
        hint: &'static str,
        theme: &Theme,
        weak: &WeakEntity<Self>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let target = weak.clone();
        let refresh = action_button(theme, tr(self.lang, refresh_key), false)
            .id(SharedString::from(format!("refresh-{section:?}")))
            .click(theme, move |_, window, app| {
                let _ = target.update(app, |this, cx| {
                    this.refresh_config_section(section, window, cx);
                });
            });
        config_panel(
            theme,
            title,
            config_source_label(section, self.lang, source),
            refresh.into_any_element(),
            self.config_editor(section, theme, weak, cx),
            tr(self.lang, hint),
        )
    }

    /// The global settings page: the version-control default view card plus the five
    /// panels from `SettingsPanels.jsx`, in the source's order.
    pub(crate) fn config_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let config = &self.data.config;

        let cards = v_flex()
            .gap_4()
            .child(self.config_panel_for(
                ConfigSection::MaxSteps,
                tr(self.lang, "maxStepsTitle"),
                &config.max_steps.source,
                "sidebarQuickRefreshMaxSteps",
                "maxStepsHint",
                theme,
                &weak,
                cx,
            ))
            .child(self.config_panel_for(
                ConfigSection::Translation,
                tr(self.lang, "translationTitle"),
                &config.translation.source,
                "sidebarQuickRefreshTranslation",
                "translationHint",
                theme,
                &weak,
                cx,
            ))
            .child(self.config_panel_for(
                ConfigSection::AgentsMd,
                tr(self.lang, "agentsMdTitle"),
                &config.agents_md.source,
                "sidebarQuickRefreshAgentsMd",
                "agentsMdHint",
                theme,
                &weak,
                cx,
            ))
            .child(self.config_panel_for(
                ConfigSection::Permission,
                tr(self.lang, "permissionModeTitle"),
                &config.permission_mode.source,
                "sidebarQuickRefreshPermissionMode",
                "permissionModeHint",
                theme,
                &weak,
                cx,
            ))
            .child(self.config_panel_for(
                ConfigSection::Retention,
                tr(self.lang, "retentionTitle"),
                &config.retention.source,
                "sidebarQuickRefreshRetention",
                "retentionHint",
                theme,
                &weak,
                cx,
            ));

        let git_view_card = self.config_git_view_card(theme, &weak);

        v_flex()
            .id("config-scroll")
            .flex_1()
            .gap_4()
            .overflow_y_scroll()
            .track_scroll(&self.config_scroll)
            .child(git_view_card)
            .child(cards)
            .into_any_element()
    }
}
