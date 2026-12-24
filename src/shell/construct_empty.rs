//! `Shell::empty`: the no-data shell used by the failed state and tests.

use crate::pages::tasks::composer_draft::ComposerStore;
use crate::shell::chrome::system_time_text;
use crate::*;

impl Shell {
    /// The shell with no data. Still needs a window: the search box is an input
    /// state, and an input state cannot be built without one.
    pub(crate) fn empty(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let shell = Self::empty_without_clock(window, cx);
        Self::start_clock(cx);
        shell
    }

    fn empty_without_clock(window: &mut Window, cx: &mut Context<Self>) -> Self {
        // 同 `new`：输入框的占位符要按当前语言写（ADR-064）。
        let prefs = UiPrefs::load();
        let memory_search = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(prefs.lang, "memorySearchPlaceholder"))
        });
        let subscription = cx.subscribe(&memory_search, |_, _, _: &InputEvent, cx| cx.notify());
        let ScheduleInputs {
            name: schedule_name_input,
            cron: schedule_cron_input,
            once_at: schedule_once_input,
            prompt: schedule_prompt_input,
        } = schedule_inputs(window, cx, prefs.lang);
        let schedule_cron_subscription =
            cx.subscribe(&schedule_cron_input, |_, _, _: &InputEvent, cx| cx.notify());
        let schedule_once_subscription =
            cx.subscribe(&schedule_once_input, |_, _, _: &InputEvent, cx| cx.notify());
        // The code defaults, for the reason `ConfigView::default` explains: a shell
        // without a database still has to show something true, and the empty text
        // would look like "nobody configured this" — which is a different sentence.
        let (config_max_steps_input, config_agents_md_bytes_input, config_retention_days_input) =
            config_inputs(window, cx, &ConfigView::default());
        let config_max_steps_subscription =
            config_input_subscription(window, cx, &config_max_steps_input, ConfigSection::MaxSteps);
        let config_agents_md_bytes_subscription = config_input_subscription(
            window,
            cx,
            &config_agents_md_bytes_input,
            ConfigSection::AgentsMd,
        );
        let config_retention_days_subscription = config_input_subscription(
            window,
            cx,
            &config_retention_days_input,
            ConfigSection::Retention,
        );
        let (memory_name_input, memory_description_input, memory_body_input) =
            memory_inputs(window, cx, prefs.lang);
        let memory_name_subscription = memory_submit_on_enter(window, cx, &memory_name_input);
        let memory_description_subscription =
            memory_submit_on_enter(window, cx, &memory_description_input);
        let memory_chars_input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(dao_rs::DEFAULT_MAX_PROMPT_CHARS.to_string())
                .placeholder("0–12000")
        });
        let skill_root_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(prefs.lang, "skillRootPlaceholder"))
        });
        let skill_root_weak = cx.weak_entity();
        let skill_root_subscription = window.subscribe(
            &skill_root_input,
            cx,
            move |_, event: &InputEvent, window, app| {
                let Some(shell) = skill_root_weak.upgrade() else {
                    return;
                };
                match event {
                    InputEvent::Change => shell.update(app, |_, cx| cx.notify()),
                    InputEvent::PressEnter { .. } => shell.update(app, |this, cx| {
                        if this.page == Page::Skills
                            && !this.window_modal_open()
                            && !this.skill_root_input.read(cx).value().trim().is_empty()
                        {
                            this.add_skill_root(window, cx);
                            cx.notify();
                        }
                    }),
                    _ => {}
                }
            },
        );
        let skill_search = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(prefs.lang, "skillSearchPlaceholder"))
        });
        let skill_search_subscription =
            cx.subscribe(&skill_search, |_, _, _: &InputEvent, cx| cx.notify());
        let skill_add_brief_input = cx.new(|cx| {
            TextareaState::new(window, cx).placeholder(tr(prefs.lang, "skillAddAgentPlaceholder"))
        });
        let skill_add_brief_subscription = cx
            .subscribe(&skill_add_brief_input, |_, _, _: &InputEvent, cx| {
                cx.notify()
            });
        let skill_add_github_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(prefs.lang, "skillAddGithubPlaceholder"))
        });
        let skill_add_github_weak = cx.weak_entity();
        let skill_add_github_subscription = window.subscribe(
            &skill_add_github_input,
            cx,
            move |_, event: &InputEvent, _window, app| {
                let Some(shell) = skill_add_github_weak.upgrade() else {
                    return;
                };
                match event {
                    InputEvent::Change => shell.update(app, |_, cx| cx.notify()),
                    InputEvent::PressEnter { .. } => shell.update(app, |this, cx| {
                        if this.skill_add_open && this.skill_add_step == SkillAddStep::Github {
                            this.submit_skill_add_github(cx);
                            cx.notify();
                        }
                    }),
                    _ => {}
                }
            },
        );
        let deny_tool_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(prefs.lang, "denyListToolPlaceholder"))
        });
        let deny_reason_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(prefs.lang, "denyListReasonPlaceholder"))
        });
        let deny_form_subscriptions =
            deny_form_subscriptions(window, cx, &deny_tool_input, &deny_reason_input);
        let permission_search = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(tr(prefs.lang, "permissionRulesSearchPlaceholder"))
        });
        // Typing is a new question, so it starts at page one — the same reset the
        // source does in `changeSearch`, which is the only place it is observable.
        let permission_search_subscription =
            cx.subscribe(&permission_search, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.permission_page = 1;
                    cx.notify();
                }
            });
        let permission_tool_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(prefs.lang, "guiPermissionToolPlaceholder"))
        });
        let permission_target_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(tr(prefs.lang, "guiPermissionTargetPlaceholder"))
        });
        let permission_form_subscriptions = permission_form_subscriptions(
            window,
            cx,
            &permission_tool_input,
            &permission_target_input,
        );
        let (agent_name_input, agent_description_input, agent_prompt_input) =
            agent_inputs(window, cx, prefs.lang);
        let agent_name_subscription = agent_submit_on_enter(window, cx, &agent_name_input);
        let agent_description_subscription =
            agent_submit_on_enter(window, cx, &agent_description_input);
        let (workspace_name_input, workspace_root_input) = workspace_inputs(window, cx, prefs.lang);
        // 与 construct.rs 同一条订阅：根路径改动时带出末段目录名（ADR-169），
        // 两个输入框的回车都照源表单提交（ADR-344）。
        let workspace_weak = cx.weak_entity();
        let workspace_root_subscription = window.subscribe(
            &workspace_root_input,
            cx,
            move |_, event: &InputEvent, window, app| {
                let Some(shell) = workspace_weak.upgrade() else {
                    return;
                };
                match event {
                    InputEvent::Change => shell.update(app, |this, cx| {
                        this.fill_workspace_name_from_root(window, cx)
                    }),
                    InputEvent::PressEnter { .. } => shell.update(app, |this, cx| {
                        if this.workspace_form_open {
                            this.submit_workspace(window, cx);
                            cx.notify();
                        }
                    }),
                    _ => {}
                }
            },
        );
        let workspace_name_weak = cx.weak_entity();
        let workspace_name_subscription = window.subscribe(
            &workspace_name_input,
            cx,
            move |_, event: &InputEvent, window, app| {
                if !matches!(event, InputEvent::PressEnter { .. }) {
                    return;
                }
                let Some(shell) = workspace_name_weak.upgrade() else {
                    return;
                };
                shell.update(app, |this, cx| {
                    if this.workspace_form_open {
                        this.submit_workspace(window, cx);
                        cx.notify();
                    }
                });
            },
        );
        let llm_form_inputs = llm_form_inputs(window, cx, prefs.lang);
        let provider_form_subscriptions = provider_form_subscriptions(window, cx, &llm_form_inputs);
        let model_form_subscriptions = model_form_subscriptions(window, cx, &llm_form_inputs);
        let mcp_form_subscriptions = [
            mcp_submit_on_enter(window, cx, &llm_form_inputs.mcp_name),
            mcp_submit_on_enter(window, cx, &llm_form_inputs.mcp_description),
            mcp_submit_on_enter(window, cx, &llm_form_inputs.mcp_target),
        ];
        let (
            provider_search,
            model_search,
            mcp_search,
            [provider_search_sub, model_search_sub, mcp_search_sub],
        ) = manager_search_inputs(window, cx, prefs.lang);
        let (agent_search, workspace_search, [agent_search_sub, workspace_search_sub]) =
            agent_workspace_search_inputs(window, cx, prefs.lang);
        let (tool_search, tool_search_sub) = tool_search_input(window, cx, prefs.lang);
        let WebBackendInputs {
            search_provider: web_search_provider,
            fetch_provider: web_fetch_provider,
            search_key: web_search_key_input,
            search_base: web_search_base_input,
            fetch_key: web_fetch_key_input,
            fetch_base: web_fetch_base_input,
            subscriptions: web_backend_subscriptions,
        } = web_backend_inputs(window, cx, &NetworkBackends::default(), prefs.lang);
        let (task_search, task_search_sub) = task_search_input(window, cx, prefs.lang);
        let (session_search, session_search_sub) = session_search_input(window, cx, prefs.lang);
        let (task_group_search, task_group_search_sub) =
            task_group_search_input(window, cx, prefs.lang);
        let (event_filter_search, event_filter_search_sub) =
            event_filter_search_input(window, cx, prefs.lang);
        let composer_query = composer_inputs(window, cx, prefs.lang);
        let composer_query_subscription =
            cx.subscribe(&composer_query, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.sync_composer_mention(cx);
                    this.save_composer_draft(cx);
                    cx.notify();
                }
            });
        let composer_key_target = cx.weak_entity();
        let composer_key_interceptor = cx.intercept_keystrokes(move |event, window, cx| {
            let Some(target) = composer_key_target.upgrade() else {
                return;
            };
            let mut handled = false;
            target.update(cx, |this, cx| {
                handled = this.handle_composer_key(&event.keystroke, window, cx);
            });
            if handled {
                cx.stop_propagation();
            }
        });
        let memory_enabled = true;
        let memory_auto_extract = true;
        let theme_choice = prefs.theme;
        let (deny_args, deny_arg_subscriptions) = initial_deny_args(window, cx, prefs.lang);
        let appearance_subscription = follow_appearance(theme_choice, window, cx);
        let narrow = is_narrow(f32::from(window.viewport_size().width));
        let bounds_subscription = follow_window_width(window, cx);
        Self {
            page: Page::Overview,
            workbench: WorkbenchState {
                management_view: true,
                right_panel: None,
                ..WorkbenchState::default()
            },
            data: OverviewData::default(),
            store: None,
            error: None,
            code: CodeMode::default(),
            overview_scroll: ScrollHandle::default(),
            markdown_focus: cx.focus_handle(),
            overlay_focus: cx.focus_handle(),
            selected_session: None,
            selected_task: None,
            events: Vec::new(),
            task_pane: TaskPaneState::default(),
            tasks_scroll: ScrollHandle::default(),
            events_scroll: ScrollHandle::default(),
            task_panel_scroll: ScrollHandle::default(),
            session_scroll: ScrollHandle::default(),
            workspace_scope: None,
            workspace_menu: WorkspaceMenuState::default(),
            session_menu: SessionUiState::default(),
            selected_task_ids: Vec::new(),
            task_batch_delete_pending: false,
            task_search,
            _task_search_subscription: task_search_sub,
            task_search_query: String::new(),
            task_page: 1,
            task_copy_feedback: None,
            task_copy_generation: 0,
            session_search,
            _session_search_subscription: session_search_sub,
            session_search_state: SessionSearchState::default(),
            task_group_search,
            _task_group_search_subscription: task_group_search_sub,
            task_group_search_state: SessionSearchState::default(),
            events_total: 0,
            events_next_offset: 0,
            events_has_more: false,
            event_filter_categories: Vec::new(),
            event_filter_query: String::new(),
            event_filter_search,
            _event_filter_search_subscription: event_filter_search_sub,
            event_filter_menu_open: false,
            event_filter_reset_pending: false,
            event_search_index: HashMap::new(),
            event_collapsed: HashMap::new(),
            event_data: HashMap::new(),
            event_json: HashMap::new(),
            event_tabs: HashMap::new(),
            event_raw_editors: HashMap::new(),
            event_raw_fits: HashMap::new(),
            event_fullscreen: None,
            event_text_overrides: HashMap::new(),
            event_text_expanded: HashSet::new(),
            event_clean: None,
            session_sort: SessionSort::default(),
            collapsed_workspaces: Vec::new(),
            collapsed_orphans: false,
            task_notice: None,
            task_delete_pending: None,
            task_changes: None,
            context_usage: None,
            composer_query,
            composer_model: None,
            composer_agent: None,
            composer_permission: None,
            composer_editing: None,
            composer_error: None,
            composer_refs: HashMap::new(),
            composer_store: ComposerStore::load(),
            composer_draft_session: None,
            composer_model_scope: None,
            composer_pre_edit_draft: None,
            composer_skill_picker: composer_skill_picker_state(window, cx, prefs.lang),
            composer_mention: None,
            composer_mention_root: None,
            composer_mention_files: Vec::new(),
            _composer_query_subscription: composer_query_subscription,
            _composer_key_interceptor: composer_key_interceptor,
            task_runtime: TaskRuntimeState::default(),
            reasoning_translation: ReasoningTranslationState::default(),
            open_memory: None,
            memories_scroll: ScrollHandle::default(),
            memory_search,
            _memory_search_subscription: subscription,
            memory_scope: MemoryScope::All,
            memory_chars_input,
            memory_enabled,
            memory_auto_extract,
            memory_config_error: None,
            memory_config_saved: false,
            memory_form_open: false,
            memory_editing: None,
            memory_name_input,
            memory_description_input,
            memory_body_input,
            _memory_name_input_subscription: memory_name_subscription,
            _memory_description_input_subscription: memory_description_subscription,
            memory_kind: "user".to_string(),
            memory_write_error: None,
            memory_delete_pending: None,
            memory_selected: Vec::new(),
            confirm_memory_batch: false,
            memory_config_open: false,
            memory_notice: None,
            skill_root_input,
            _skill_root_input_subscription: skill_root_subscription,
            skill_roots_error: None,
            skill_add_open: false,
            skill_add_step: SkillAddStep::Choose,
            skill_add_error: None,
            skill_add_busy: false,
            skill_add_brief_input,
            _skill_add_brief_subscription: skill_add_brief_subscription,
            skill_add_github_input,
            _skill_add_github_subscription: skill_add_github_subscription,
            skill_add_epoch: 0,
            skill_delete_pending: None,
            skill_delete_error: None,
            skill_view: None,
            skill_search,
            _skill_search_subscription: skill_search_subscription,
            skill_scope: SkillScope::All,
            policy_root: PathBuf::new(),
            permission_write_error: None,
            permission_form_open: false,
            permission_editing: None,
            permission_tool_input,
            permission_target_input,
            permission_delete_pending: None,
            permission_search,
            _permission_search_subscription: permission_search_subscription,
            _permission_form_subscriptions: permission_form_subscriptions,
            permission_tool: None,
            permission_page: 1,
            deny_form_open: false,
            deny_editing: None,
            deny_tool_input,
            _deny_form_subscriptions: deny_form_subscriptions,
            deny_tool_match: policy_rs::deny::MATCH_FIXED.to_string(),
            deny_reason_input,
            deny_args,
            deny_arg_subscriptions,
            deny_write_error: None,
            deny_delete_pending: None,
            agent_form_open: false,
            agent_editing: None,
            agent_name_input,
            agent_description_input,
            agent_prompt_input,
            _agent_name_input_subscription: agent_name_subscription,
            _agent_description_input_subscription: agent_description_subscription,
            agent_icon: String::new(),
            agent_all_tools: true,
            agent_tools: Vec::new(),
            agent_skills: Vec::new(),
            agent_mcp_selection: Vec::new(),
            agent_mcp_legacy: Vec::new(),
            agent_write_error: None,
            agent_delete_pending: None,
            agent_view: None,
            agent_item_detail: None,
            workspace_form_open: false,
            workspace_editing: None,
            workspace_name_input,
            workspace_root_input,
            workspace_write_error: None,
            workspace_create_binds_session: false,
            workspace_auto_name: None,
            _workspace_root_input_subscription: workspace_root_subscription,
            _workspace_name_input_subscription: workspace_name_subscription,
            workspace_delete_pending: None,
            workspace_view: None,
            provider_form_open: false,
            provider_editing: None,
            provider_protocol: "openai".to_string(),
            provider_clear_key: false,
            provider_key_length: None,
            provider_write_error: None,
            provider_delete_pending: None,
            provider_view: None,
            provider_view_key_length: None,
            model_form_open: false,
            model_editing: None,
            model_provider_choice: None,
            model_tools: true,
            model_image: false,
            model_thinking: false,
            model_write_error: None,
            model_delete_pending: None,
            model_view: None,
            mcp_form_open: false,
            mcp_editing: None,
            mcp_transport: "stdio".to_string(),
            mcp_write_error: None,
            mcp_delete_pending: None,
            mcp_view: None,
            providers_scroll: ScrollHandle::default(),
            models_scroll: ScrollHandle::default(),
            mcp_scroll: ScrollHandle::default(),
            provider_search,
            provider_scope: ProviderScope::All,
            provider_page: 1,
            model_search,
            model_filter_provider: None,
            model_filter_tools: ModelFlagFilter::Any,
            model_filter_image: ModelFlagFilter::Any,
            model_filter_thinking: ModelFlagFilter::Any,
            mcp_search,
            mcp_filter_transport: None,
            mcp_search_scope: McpSearchScope::All,
            mcp_probe: None,
            mcp_probe_epoch: 0,
            _provider_search_subscription: provider_search_sub,
            _model_search_subscription: model_search_sub,
            _provider_form_subscriptions: provider_form_subscriptions,
            _model_form_subscriptions: model_form_subscriptions,
            _mcp_search_subscription: mcp_search_sub,
            _mcp_form_subscriptions: mcp_form_subscriptions,
            agent_search,
            workspace_search,
            _agent_search_subscription: agent_search_sub,
            _workspace_search_subscription: workspace_search_sub,
            tool_search,
            _tool_search_subscription: tool_search_sub,
            show_english: false,
            web_search_provider,
            web_fetch_provider,
            web_search_key_input,
            web_search_base_input,
            web_fetch_key_input,
            web_fetch_base_input,
            _web_backend_subscriptions: web_backend_subscriptions,
            tools_write_error: None,
            tool_detail: None,
            tool_test: ToolTestState::default(),
            llm_form_inputs,
            agents_scroll: ScrollHandle::default(),
            selected_schedule: None,
            schedule_runs: Vec::new(),
            schedule_tab: ScheduleTab::default(),
            schedules_scroll: ScrollHandle::default(),
            skills_scroll: ScrollHandle::default(),
            permissions_scroll: ScrollHandle::default(),
            denylist_scroll: ScrollHandle::default(),
            config_scroll: ScrollHandle::default(),
            tools_tab: ToolsTab::default(),
            tools_scroll: ScrollHandle::default(),
            backup_path: None,
            write_error: None,
            schedule_form_open: false,
            schedule_editing: None,
            schedule_name_input,
            schedule_cron_input,
            schedule_once_input,
            schedule_prompt_input,
            _schedule_cron_subscription: schedule_cron_subscription,
            _schedule_once_subscription: schedule_once_subscription,
            schedule_write_error: None,
            schedule_agent_choice: None,
            schedule_model_choice: None,
            schedule_workspace_choice: None,
            schedule_permission_choice: None,
            schedule_recurring: true,
            schedule_delete_pending: None,
            schedule_view: None,
            config_max_steps_input,
            config_agents_md_bytes_input,
            config_retention_days_input,
            _config_max_steps_subscription: config_max_steps_subscription,
            _config_agents_md_bytes_subscription: config_agents_md_bytes_subscription,
            _config_retention_days_subscription: config_retention_days_subscription,
            // `None` for the model is "不翻译", the same state a fresh install shows;
            // the mode and the toggle come from the defaults above.
            config_translation_choice: None,
            config_permission_choice: Some(ConfigView::default().permission_mode.mode),
            config_agents_md_enabled: ConfigView::default().agents_md.enabled,
            config_write_error: None,
            theme_choice,
            lang: prefs.lang,
            git_view_default: prefs.git_view,
            open_with_defaults: prefs.open_with,
            open_with_suffixes: prefs.open_with_suffixes,
            file_editor_form: None,
            open_outside: prefs.open_outside,
            update_check: prefs.update_check,
            _appearance_subscription: appearance_subscription,
            narrow,
            sidebar_open: false,
            nav_collapsed: false,
            closed_nav_groups: Vec::new(),
            now_text: system_time_text(),
            update: UpdatePhase::Idle,
            update_epoch: 0,
            update_notes: None,
            _bounds_subscription: bounds_subscription,
        }
    }
}
