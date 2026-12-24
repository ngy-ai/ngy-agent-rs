//! How the window starts: the normal path, and the two ways it opens without data.
//!
//! `empty` and `failed` are not error screens — the window opens and says what
//! is missing, because a database that is absent is a state the source also
//! ran in.

use crate::pages::tasks::composer_draft::ComposerStore;
use crate::shell::chrome::system_time_text;
use crate::*;

impl Shell {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        // 语言要先读出来：下面一整排输入框的占位符都要它（ADR-064）。
        let prefs = UiPrefs::load();
        let path = database_path();
        let OpenedStore {
            store,
            backup: backup_path,
            backup_error,
        } = match open_store(&path, prefs.lang) {
            Ok(opened) => opened,
            Err(error) => return Self::failed(window, cx, error),
        };
        let data = match load_overview(&store, prefs.lang) {
            Ok(data) => data,
            Err(error) => return Self::failed_with_store(window, cx, store, error),
        };
        // `_load_runtime_config` 在启动时 sync_provider_throttle：把库里的端点预算
        // 交给进程级限流器；之后每次任务启动与提供商页重读都会再同步一次。
        agent_rs::rate_limit::provider_throttle().configure_endpoints(&data.providers);
        // The console opens on the most recently touched conversation, which is
        // what the operator would click first anyway.
        let selected_session = data
            .sessions
            .iter()
            .max_by(|left, right| left.updated_at.cmp(&right.updated_at))
            .map(|session| session.session_id.clone());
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
        // The config page starts from what the loaders answered. Copying the loaded
        // values into the fields here, once, is what lets the page show "9 steps"
        // before the operator types anything; a placeholder saying "9" would look the
        // same and save nothing.
        let (config_max_steps_input, config_agents_md_bytes_input, config_retention_days_input) =
            config_inputs(window, cx, &data.config);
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
        let config_translation_choice = if data.config.translation.model_id.is_empty() {
            None
        } else {
            Some(data.config.translation.model_id.clone())
        };
        let config_permission_choice = Some(data.config.permission_mode.mode.clone());
        let config_agents_md_enabled = data.config.agents_md.enabled;
        let (memory_name_input, memory_description_input, memory_body_input) =
            memory_inputs(window, cx, prefs.lang);
        let memory_name_subscription = memory_submit_on_enter(window, cx, &memory_name_input);
        let memory_description_subscription =
            memory_submit_on_enter(window, cx, &memory_description_input);
        let memory_chars_input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(data.memory_config.max_prompt_chars.to_string())
                .placeholder("0–12000")
        });
        let memory_enabled = data.memory_config.enabled;
        let memory_auto_extract = data.memory_config.auto_extract;
        let skill_root_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(prefs.lang, "skillRootPlaceholder"))
        });
        // 源根路径输入框在 `<form onSubmit>` 里：回车提交，且输入为空时按钮禁用。
        // 订阅既负责让按钮随输入重画，也负责把回车交给 `add_skill_root`；模态层
        // 开着时焦点可能还在输入框上，这时不能误提交后面的根列表。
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
        // The blacklist form opens on one empty argument row, the way the source's
        // form starts: a rule with no arguments blocks the whole tool, and an empty
        // row is how the page says "no condition".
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
        // 白名单表单的两个字段（ADR-077）。工具是单行输入框而不是注册名 chip：文件里
        // 可以有一条指向本窗口不认识的工具（手改的、MCP 的），编辑它时把名字改写成
        // 注册表里的某一条是静默改内容。目标是多行，它可以是一段代码。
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
        let (deny_args, deny_arg_subscriptions) = initial_deny_args(window, cx, prefs.lang);
        let (agent_name_input, agent_description_input, agent_prompt_input) =
            agent_inputs(window, cx, prefs.lang);
        let agent_name_subscription = agent_submit_on_enter(window, cx, &agent_name_input);
        let agent_description_subscription =
            agent_submit_on_enter(window, cx, &agent_description_input);
        let (workspace_name_input, workspace_root_input) = workspace_inputs(window, cx, prefs.lang);
        // 根路径打字 / 选文件夹都走 `InputEvent::Change`；`set_value` 不发事件，
        // 选文件夹那条路径在 forms/workspace.rs 里显式调同一个方法（ADR-169）。
        // 两个输入框里的回车都照源表单的 `onSubmit` 提交（ADR-344）。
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
        } = web_backend_inputs(window, cx, &data.network, prefs.lang);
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
        let policy_root = path.parent().map(Path::to_path_buf).unwrap_or_default();
        let theme_choice = prefs.theme;
        let appearance_subscription = follow_appearance(theme_choice, window, cx);
        let narrow = is_narrow(f32::from(window.viewport_size().width));
        let bounds_subscription = follow_window_width(window, cx);
        // 走查钩子：NGY_PAGE 固定首屏页面（截图与端到端走查用），未设置时进任务台。
        let initial_page = std::env::var("NGY_PAGE")
            .ok()
            .and_then(|value| match value.as_str() {
                "overview" => Some(Page::Overview),
                "tasks" => Some(Page::Tasks),
                "workspaces" => Some(Page::Workspaces),
                "agents" => Some(Page::Agents),
                "schedules" => Some(Page::Schedules),
                "tools" => Some(Page::Tools),
                "skills" => Some(Page::Skills),
                "memories" => Some(Page::Memories),
                "mcp" => Some(Page::Mcp),
                "models" => Some(Page::Models),
                "providers" => Some(Page::Providers),
                "config" => Some(Page::Config),
                "policies" => Some(Page::Permissions),
                "deny" | "denylist" => Some(Page::Denylist),
                "appearance" => Some(Page::Appearance),
                _ => None,
            })
            .unwrap_or(Page::Tasks);
        let management_view = initial_page != Page::Tasks;
        let mut shell = Self {
            page: initial_page,
            workbench: WorkbenchState {
                management_view,
                right_panel: if management_view {
                    None
                } else {
                    Some(WorkbenchPanel::Explorer)
                },
                ..WorkbenchState::default()
            },
            data,
            store: Some(store),
            error: None,
            code: CodeMode::default(),
            policy_root,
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
            overview_scroll: ScrollHandle::default(),
            markdown_focus: cx.focus_handle(),
            overlay_focus: cx.focus_handle(),
            selected_session,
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
            backup_path,
            write_error: backup_error,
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
            config_translation_choice,
            config_permission_choice,
            config_agents_md_enabled,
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
        };
        // 记住的会话压过默认的「最近更新的一条」：它带的不只是选中态，还有会话列里
        // 该展开哪一组工作区（ADR-170）。放在构造之后是为了让这条恢复路径和点击会话
        // 走同一批字段，不会多出第二套只启动时生效的逻辑。
        shell.restore_open_session(prefs.open_session.as_deref(), prefs.open_task.as_deref());
        shell.task_pane.todo_panel_open = prefs.todo_panel_open;
        if shell.selected_task.is_none() {
            shell.select_latest_task_for_session();
        }
        shell.sync_composer_for_selection(window, cx);
        shell.refresh_context_usage();
        Self::start_clock(cx);
        shell.start_runtime_services(cx);
        shell.start_scheduler(cx);
        shell.start_live_updates(cx);
        shell.start_cross_process_updates(cx);
        if shell.update_check {
            shell.start_update_check(false, cx);
        }
        if let Ok(task_id) = std::env::var("NGY_TASK")
            && let Some(task) = shell
                .data
                .tasks
                .iter()
                .find(|task| task.task_id == task_id)
                .cloned()
        {
            shell.open_task(task.session_id.unwrap_or_default(), task_id, window, cx);
            if std::env::var("NGY_FULLSCREEN").is_ok() {
                shell.task_pane.result_fullscreen = true;
                window.focus(&shell.overlay_focus, cx);
            }
            // 走查用：`NGY_TAB=events` 直接落在任务日志页签（与 NGY_TASK 同形）。
            if std::env::var("NGY_TAB").ok().as_deref() == Some("events") {
                shell.task_pane.tab = TaskTab::Events;
            }
        }
        // 走查用：`NGY_CODE=<workspace_id>` 直接打开代码模式（与 NGY_TASK 同形）。
        if let Ok(workspace_id) = std::env::var("NGY_CODE") {
            shell.open_code_mode(&workspace_id, window, cx);
        }
        // After the optional `NGY_TASK` selection so a restored/forced selection of
        // a running (or recovered) task also starts the log and confirmation polls.
        shell.watch_selected_task(window, cx);
        if !shell.workbench.management_view && shell.workbench.right_panel.is_some() {
            shell.open_default_workbench_dock(window, cx);
        }
        shell
    }

    pub(crate) fn failed(window: &mut Window, cx: &mut Context<Self>, error: String) -> Self {
        Self {
            error: Some(error),
            ..Self::empty(window, cx)
        }
    }

    pub(crate) fn failed_with_store(
        window: &mut Window,
        cx: &mut Context<Self>,
        store: dao_rs::Store,
        error: String,
    ) -> Self {
        Self {
            store: Some(store),
            error: Some(error),
            ..Self::empty(window, cx)
        }
    }
}
