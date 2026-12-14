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
        let Some(store) = &self.store else {
            return Ok(());
        };
        let permission_mode_env = std::env::var("PERMISSION_MODE").ok();
        let config = ConfigView {
            max_steps: store
                .max_steps_config()
                .map_err(|error| format!("读取最大步数失败：{error}"))?,
            agents_md: store
                .agents_md_config()
                .map_err(|error| format!("读取 AGENTS.md 配置失败：{error}"))?,
            permission_mode: store
                .permission_mode_config(permission_mode_env.as_deref())
                .map_err(|error| format!("读取工具确认模式失败：{error}"))?,
            translation: store
                .translation_config()
                .map_err(|error| format!("读取翻译模型失败：{error}"))?,
            retention: store
                .retention_config()
                .map_err(|error| format!("读取保留设置失败：{error}"))?,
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
        self.config_write_error = None;
        if !self.writable {
            self.config_write_error = Some((section, "只读模式，无法写入。".to_string()));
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
                        "请选择一种工具确认模式。".to_string(),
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
                        .child(caption("最大步数（1–10000）"))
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
                let mut options: Vec<(Option<String>, String)> = vec![(None, "不翻译".to_string())];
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
                    "翻译模型",
                    ConfigChoice::Translation,
                    self.config_translation_choice.as_deref(),
                    &options,
                    weak.clone(),
                ));
            }
            ConfigSection::AgentsMd => {
                let options: Vec<(Option<String>, String)> = vec![
                    (Some("on".to_string()), "读取".to_string()),
                    (Some("off".to_string()), "不读取".to_string()),
                ];
                let current = if self.config_agents_md_enabled {
                    Some("on")
                } else {
                    Some("off")
                };
                row = row
                    .child(config_choice_row(
                        theme,
                        "是否读取",
                        ConfigChoice::AgentsMdToggle,
                        current,
                        &options,
                        weak.clone(),
                    ))
                    .child(
                        v_flex()
                            .gap_1()
                            .child(caption("单文件字节上限（1024–1048576）"))
                            .child(div().w(px(180.)).child(
                                Input::new(&self.config_agents_md_bytes_input).cleanable(true),
                            )),
                    );
            }
            ConfigSection::Permission => {
                let options: Vec<(Option<String>, String)> = vec![
                    (Some("ask".to_string()), "询问".to_string()),
                    (Some("auto_approve".to_string()), "自动批准".to_string()),
                    (Some("deny_all".to_string()), "全部拒绝".to_string()),
                ];
                row = row.child(config_choice_row(
                    theme,
                    "全局模式",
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
                            .child(caption("保留天数（0 表示保留全部）"))
                            .child(div().w(px(160.)).child(
                                Input::new(&self.config_retention_days_input).cleanable(true),
                            )),
                    );
            }
        }

        let target = weak.clone();
        row = row.child(
            action_button(theme, "保存", false)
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
            "不翻译".to_string()
        } else {
            config.translation.model_name.clone()
        };
        let translation_id = if config.translation.model_id.is_empty() {
            "—".to_string()
        } else {
            config.translation.model_id.clone()
        };
        let retention_value = if config.retention.retention_days == 0 {
            "0 天（保留全部）".to_string()
        } else {
            format!("{} 天", config.retention.retention_days)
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
                "全局最大步数",
                &config.max_steps.source,
                &[
                    ("最大步数", format!("{} 步", config.max_steps.max_steps)),
                    ("取值范围", "1–10000，超出直接拒绝".to_string()),
                ],
                "settings.agent_max_steps",
                "设置全局 ReAct 最大步数，对所有新创建的任务生效。",
                editor(ConfigSection::MaxSteps),
                self.lang,
            ))
            .child(config_card(
                theme,
                "深度思考翻译",
                &config.translation.source,
                &[("翻译模型", translation_value), ("模型 ID", translation_id)],
                "settings.translation_model_id",
                "任务完成后，用这个模型把深度思考内容翻译成当前界面语言；不指定模型就不翻译。\
                 选了模型又被删除的，按未配置处理。",
                editor(ConfigSection::Translation),
                self.lang,
            ))
            .child(config_card(
                theme,
                "AGENTS.md 项目指令",
                &config.agents_md.source,
                &[
                    ("读取工作区 AGENTS.md", yes_no(config.agents_md.enabled, self.lang)),
                    (
                        "单文件字节上限",
                        format!(
                            "{} 字节（{} KB）",
                            config.agents_md.max_bytes,
                            config.agents_md.max_bytes / 1024
                        ),
                    ),
                ],
                "settings.agents_md_config",
                "工作区根目录的 AGENTS.md 会全文进入系统提示词，子目录的只列成索引。\
                 单文件 1024–1048576 字节。",
                editor(ConfigSection::AgentsMd),
                self.lang,
            ))
            .child(config_card(
                theme,
                "工具确认",
                &config.permission_mode.source,
                &[
                    ("模式", permission_mode_label(&config.permission_mode.mode, self.lang)),
                    ("模式值", config.permission_mode.mode.clone()),
                ],
                "settings.permission_mode（未设置时读 PERMISSION_MODE）",
                "自动批准会关闭确认弹窗；全部拒绝会拒绝所有受门禁的工具调用。\
                 除非弹窗确实妨碍你，否则保持每次都确认。",
                editor(ConfigSection::Permission),
                self.lang,
            ))
            .child(config_card(
                theme,
                "保留设置",
                &config.retention.source,
                &[("保留天数", retention_value)],
                "settings.task_retention_days",
                "设置为 0 表示保留全部任务记录；清理由后台每小时扫一次，不在保存时执行。",
                editor(ConfigSection::Retention),
                self.lang,
            ));

        let note = if self.writable {
            "写模式：五项各自是一个 settings 行，保存后立刻对下一个任务生效，不等重启。\
             来源一栏说明当前值是谁定的——数据库里没有行时才会读环境变量或代码默认值。"
        } else {
            "只读视图：这五项存在 settings 表里，由 web 端的全局配置面板写入。\
             来源一栏说明当前值是谁定的——数据库里没有行时才会读环境变量或代码默认值。"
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
                    rows = rows.child(empty_note(theme, "暂无工作空间配置"));
                } else if matched.is_empty() {
                    rows = rows.child(empty_note(theme, "没有匹配结果"));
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
                            .child(table_header(theme, &["名称", "根目录", "会话数"]))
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
