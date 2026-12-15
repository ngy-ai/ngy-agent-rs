//! How the window starts: the normal path, and the two ways it opens without data.
//!
//! `empty` and `failed` are not error screens — the window opens and says what
//! is missing, because a database that is absent is a state the source also
//! ran in.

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
        let data = match load_overview(&store, &path, prefs.lang) {
            Ok(data) => data,
            Err(error) => return Self::failed_with_store(window, cx, store, error),
        };
        // The console opens on the most recently touched conversation, which is
        // what the operator would click first anyway.
        let selected_session = data
            .sessions
            .iter()
            .max_by(|left, right| left.updated_at.cmp(&right.updated_at))
            .map(|session| session.session_id.clone());
        let memory_search = cx
            .new(|cx| InputState::new(window, cx).placeholder(tr(prefs.lang, "guiMemorySearchPlaceholder")));
        let subscription = cx.subscribe(&memory_search, |_, _, _: &InputEvent, cx| cx.notify());
        let (schedule_name_input, schedule_cron_input, schedule_prompt_input, schedule_agent_input) =
            schedule_inputs(window, cx, prefs.lang);
        // The config page starts from what the loaders answered. Copying the loaded
        // values into the fields here, once, is what lets the page show "9 steps"
        // before the operator types anything; a placeholder saying "9" would look the
        // same and save nothing.
        let (config_max_steps_input, config_agents_md_bytes_input, config_retention_days_input) =
            config_inputs(window, cx, &data.config, prefs.lang);
        let config_translation_choice = if data.config.translation.model_id.is_empty() {
            None
        } else {
            Some(data.config.translation.model_id.clone())
        };
        let config_permission_choice = Some(data.config.permission_mode.mode.clone());
        let config_agents_md_enabled = data.config.agents_md.enabled;
        let (memory_name_input, memory_description_input, memory_body_input) =
            memory_inputs(window, cx, prefs.lang);
        let memory_chars_input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(data.memory_config.max_prompt_chars.to_string())
                .placeholder("0–12000")
        });
        let memory_enabled = data.memory_config.enabled;
        let memory_auto_extract = data.memory_config.auto_extract;
        let skill_root_input =
            cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(prefs.lang, "skillRootPlaceholder"))
        });
        let skill_search =
            cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(prefs.lang, "skillSearchPlaceholder"))
        });
        let skill_search_subscription =
            cx.subscribe(&skill_search, |_, _, _: &InputEvent, cx| cx.notify());
        let skill_add_brief_input = cx.new(|cx| {
            TextareaState::new(window, cx).placeholder(tr(prefs.lang, "skillAddAgentPlaceholder"))
        });
        let skill_add_github_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(prefs.lang, "skillAddGithubPlaceholder"))
        });
        let skill_add_github_subscription = cx.subscribe(
            &skill_add_github_input,
            |_, _, _: &InputEvent, cx| cx.notify(),
        );
        // The blacklist form opens on one empty argument row, the way the source's
        // form starts: a rule with no arguments blocks the whole tool, and an empty
        // row is how the page says "no condition".
        let deny_tool_input =
            cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(prefs.lang, "guiDenyToolPlaceholder"))
        });
        let deny_reason_input =
            cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(prefs.lang, "guiDenyReasonPlaceholder"))
        });
        let deny_tool_input_subscription =
            cx.subscribe(&deny_tool_input, |_, _, _: &InputEvent, cx| cx.notify());
        let permission_search =
            cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(prefs.lang, "permissionRulesSearchPlaceholder"))
        });
        // Typing is a new question, so it starts at page one — the same reset the
        // source does in `changeSearch`, which is the only place it is observable.
        let permission_search_subscription =
            cx.subscribe(&permission_search, |this, _, _: &InputEvent, cx| {
                this.permission_page = 1;
                cx.notify();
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
        let deny_args = vec![DenyArgRow::new(window, cx, prefs.lang)];
        let (agent_name_input, agent_icon_input, agent_description_input, agent_prompt_input) =
            agent_inputs(window, cx, prefs.lang);
        let (workspace_name_input, workspace_root_input) =
            workspace_inputs(window, cx, prefs.lang);
        let llm_form_inputs = llm_form_inputs(window, cx, prefs.lang);
        let (
            provider_search,
            model_search,
            mcp_search,
            [provider_search_sub, model_search_sub, mcp_search_sub],
        ) = manager_search_inputs(window, cx, prefs.lang);
        let (agent_search, workspace_search, [agent_search_sub, workspace_search_sub]) =
            agent_workspace_search_inputs(window, cx, prefs.lang);
        let (tool_search, tool_search_sub) = tool_search_input(window, cx, prefs.lang);
        let (task_search, task_search_sub) = task_search_input(window, cx, prefs.lang);
        let composer_query = composer_inputs(window, cx, prefs.lang);
        let policy_root = path.parent().map(Path::to_path_buf).unwrap_or_default();
        let theme_choice = prefs.theme;
        let appearance_subscription = follow_appearance(theme_choice, window, cx);
        let narrow = is_narrow(f32::from(window.viewport_size().width));
        let bounds_subscription = follow_window_width(window, cx);
        // TEMP screenshot hook: NGY_PAGE=tasks opens the console directly.
        let initial_page = std::env::var("NGY_PAGE")
            .ok()
            .map(|value| match value.as_str() {
                "tasks" => Some(Page::Tasks),
                "workspaces" => Some(Page::Workspaces),
                "schedules" => Some(Page::Schedules),
                "tools" => Some(Page::Tools),
                _ => None,
            })
            .flatten()
            .unwrap_or(Page::Overview);
        let mut shell = Self {
            page: initial_page,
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
            permission_tool: None,
            permission_page: 1,
            deny_form_open: false,
            deny_editing: None,
            deny_tool_input,
            _deny_tool_input_subscription: deny_tool_input_subscription,
            deny_tool_match: policy_rs::deny::MATCH_FIXED.to_string(),
            deny_reason_input,
            deny_args,
            deny_write_error: None,
            deny_delete_pending: None,
            agent_form_open: false,
            agent_editing: None,
            agent_name_input,
            agent_icon_input,
            agent_description_input,
            agent_prompt_input,
            agent_all_tools: true,
            agent_tools: Vec::new(),
            agent_skills: Vec::new(),
            agent_mcp_selection: Vec::new(),
            agent_mcp_legacy: Vec::new(),
            agent_write_error: None,
            agent_delete_pending: None,
            workspace_form_open: false,
            workspace_editing: None,
            workspace_name_input,
            workspace_root_input,
            workspace_write_error: None,
            workspace_delete_pending: None,
            provider_form_open: false,
            provider_editing: None,
            provider_protocol: "openai".to_string(),
            provider_clear_key: false,
            provider_key_length: None,
            provider_write_error: None,
            provider_delete_pending: None,
            model_form_open: false,
            model_editing: None,
            model_provider_choice: None,
            model_tools: true,
            model_image: false,
            model_thinking: false,
            model_write_error: None,
            model_delete_pending: None,
            mcp_form_open: false,
            mcp_editing: None,
            mcp_transport: "stdio".to_string(),
            mcp_write_error: None,
            mcp_delete_pending: None,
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
            _mcp_search_subscription: mcp_search_sub,
            agent_search,
            workspace_search,
            _agent_search_subscription: agent_search_sub,
            _workspace_search_subscription: workspace_search_sub,
            tool_search,
            _tool_search_subscription: tool_search_sub,
            show_english: false,
            tool_detail: None,
            tool_test: ToolTestState::default(),
            llm_form_inputs,
            agents_scroll: ScrollHandle::default(),
            overview_scroll: ScrollHandle::default(),
            selected_session,
            selected_task: None,
            events: Vec::new(),
            task_pane: TaskPaneState::default(),
            tasks_scroll: ScrollHandle::default(),
            events_scroll: ScrollHandle::default(),
            workspace_scope: None,
            workspace_menu: WorkspaceMenuState::default(),
            task_search,
            _task_search_subscription: task_search_sub,
            task_page: 1,
            open_event: None,
            event_data: None,
            event_json: None,
            event_raw_editor: None,
            event_tab: EventTab::default(),
            event_fullscreen: false,
            session_sort: SessionSort::default(),
            collapsed_workspaces: Vec::new(),
            collapsed_orphans: false,
            task_notice: None,
            task_delete_pending: None,
            context_usage: None,
            composer_query,
            composer_model: None,
            composer_agent: None,
            composer_permission: None,
            composer_editing: None,
            composer_error: None,
            task_runtime: TaskRuntimeState::default(),
            composer_skills: Vec::new(),
            open_memory: None,
            memories_scroll: ScrollHandle::default(),
            memory_search,
            _memory_search_subscription: subscription,
            memory_scope: MemoryScope::All,
            memory_chars_input,
            memory_enabled,
            memory_auto_extract,
            memory_config_error: None,
            memory_form_open: false,
            memory_editing: None,
            memory_name_input,
            memory_description_input,
            memory_body_input,
            memory_kind: "user".to_string(),
            memory_write_error: None,
            memory_delete_pending: None,
            memory_selected: Vec::new(),
            confirm_memory_batch: false,
            memory_config_open: false,
            memory_notice: None,
            skill_root_input,
            skill_roots_error: None,
            skill_add_open: false,
            skill_add_step: SkillAddStep::Choose,
            skill_add_error: None,
            skill_add_busy: false,
            skill_add_brief_input,
            skill_add_github_input,
            _skill_add_github_subscription: skill_add_github_subscription,
            skill_add_epoch: 0,
            skill_delete_pending: None,
            skill_delete_error: None,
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
            schedule_prompt_input,
            schedule_agent_input,
            schedule_write_error: None,
            schedule_model_choice: None,
            schedule_workspace_choice: None,
            schedule_permission_choice: None,
            schedule_recurring: true,
            schedule_delete_pending: None,
            config_max_steps_input,
            config_agents_md_bytes_input,
            config_retention_days_input,
            config_translation_choice,
            config_permission_choice,
            config_agents_md_enabled,
            config_write_error: None,
            theme_choice,
            lang: prefs.lang,
            _appearance_subscription: appearance_subscription,
            narrow,
            sidebar_open: false,
            _bounds_subscription: bounds_subscription,
        };
        if let Ok(task_id) = std::env::var("NGY_TASK") {
            if let Some(task) = shell
                .data
                .tasks
                .iter()
                .find(|task| task.task_id == task_id)
                .cloned()
            {
                shell.open_task(task.session_id.unwrap_or_default(), task_id);
                if std::env::var("NGY_FULLSCREEN").is_ok() {
                    shell.task_pane.result_fullscreen = true;
                }
            }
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

    /// The shell with no data. Still needs a window: the search box is an input
    /// state, and an input state cannot be built without one.
    pub(crate) fn empty(window: &mut Window, cx: &mut Context<Self>) -> Self {
        // 同 `new`：输入框的占位符要按当前语言写（ADR-064）。
        let prefs = UiPrefs::load();
        let memory_search = cx
            .new(|cx| InputState::new(window, cx).placeholder(tr(prefs.lang, "guiMemorySearchPlaceholder")));
        let subscription = cx.subscribe(&memory_search, |_, _, _: &InputEvent, cx| cx.notify());
        let (schedule_name_input, schedule_cron_input, schedule_prompt_input, schedule_agent_input) =
            schedule_inputs(window, cx, prefs.lang);
        // The code defaults, for the reason `ConfigView::default` explains: a shell
        // without a database still has to show something true, and the empty text
        // would look like "nobody configured this" — which is a different sentence.
        let (config_max_steps_input, config_agents_md_bytes_input, config_retention_days_input) =
            config_inputs(window, cx, &ConfigView::default(), prefs.lang);
        let (memory_name_input, memory_description_input, memory_body_input) =
            memory_inputs(window, cx, prefs.lang);
        let memory_chars_input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(dao_rs::DEFAULT_MAX_PROMPT_CHARS.to_string())
                .placeholder("0–12000")
        });
        let skill_root_input =
            cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(prefs.lang, "skillRootPlaceholder"))
        });
        let skill_search =
            cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(prefs.lang, "skillSearchPlaceholder"))
        });
        let skill_search_subscription =
            cx.subscribe(&skill_search, |_, _, _: &InputEvent, cx| cx.notify());
        let skill_add_brief_input = cx.new(|cx| {
            TextareaState::new(window, cx).placeholder(tr(prefs.lang, "skillAddAgentPlaceholder"))
        });
        let skill_add_github_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(prefs.lang, "skillAddGithubPlaceholder"))
        });
        let skill_add_github_subscription = cx.subscribe(
            &skill_add_github_input,
            |_, _, _: &InputEvent, cx| cx.notify(),
        );
        let deny_tool_input =
            cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(prefs.lang, "guiDenyToolPlaceholder"))
        });
        let deny_reason_input =
            cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(prefs.lang, "guiDenyReasonPlaceholder"))
        });
        let deny_tool_input_subscription =
            cx.subscribe(&deny_tool_input, |_, _, _: &InputEvent, cx| cx.notify());
        let permission_search =
            cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(prefs.lang, "permissionRulesSearchPlaceholder"))
        });
        // Typing is a new question, so it starts at page one — the same reset the
        // source does in `changeSearch`, which is the only place it is observable.
        let permission_search_subscription =
            cx.subscribe(&permission_search, |this, _, _: &InputEvent, cx| {
                this.permission_page = 1;
                cx.notify();
            });
        let permission_tool_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(prefs.lang, "guiPermissionToolPlaceholder"))
        });
        let permission_target_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(tr(prefs.lang, "guiPermissionTargetPlaceholder"))
        });
        let (agent_name_input, agent_icon_input, agent_description_input, agent_prompt_input) =
            agent_inputs(window, cx, prefs.lang);
        let (workspace_name_input, workspace_root_input) =
            workspace_inputs(window, cx, prefs.lang);
        let llm_form_inputs = llm_form_inputs(window, cx, prefs.lang);
        let (
            provider_search,
            model_search,
            mcp_search,
            [provider_search_sub, model_search_sub, mcp_search_sub],
        ) = manager_search_inputs(window, cx, prefs.lang);
        let (agent_search, workspace_search, [agent_search_sub, workspace_search_sub]) =
            agent_workspace_search_inputs(window, cx, prefs.lang);
        let (tool_search, tool_search_sub) = tool_search_input(window, cx, prefs.lang);
        let (task_search, task_search_sub) = task_search_input(window, cx, prefs.lang);
        let composer_query = composer_inputs(window, cx, prefs.lang);
        let memory_enabled = true;
        let memory_auto_extract = true;
        let theme_choice = prefs.theme;
        let deny_args = vec![DenyArgRow::new(window, cx, prefs.lang)];
        let appearance_subscription = follow_appearance(theme_choice, window, cx);
        let narrow = is_narrow(f32::from(window.viewport_size().width));
        let bounds_subscription = follow_window_width(window, cx);
        Self {
            page: Page::Overview,
            data: OverviewData::default(),
            store: None,
            error: None,
            code: CodeMode::default(),
            overview_scroll: ScrollHandle::default(),
            selected_session: None,
            selected_task: None,
            events: Vec::new(),
            task_pane: TaskPaneState::default(),
            tasks_scroll: ScrollHandle::default(),
            events_scroll: ScrollHandle::default(),
            workspace_scope: None,
            workspace_menu: WorkspaceMenuState::default(),
            task_search,
            _task_search_subscription: task_search_sub,
            task_page: 1,
            open_event: None,
            event_data: None,
            event_json: None,
            event_raw_editor: None,
            event_tab: EventTab::default(),
            event_fullscreen: false,
            session_sort: SessionSort::default(),
            collapsed_workspaces: Vec::new(),
            collapsed_orphans: false,
            task_notice: None,
            task_delete_pending: None,
            context_usage: None,
            composer_query,
            composer_model: None,
            composer_agent: None,
            composer_permission: None,
            composer_editing: None,
            composer_error: None,
            task_runtime: TaskRuntimeState::default(),
            composer_skills: Vec::new(),
            open_memory: None,
            memories_scroll: ScrollHandle::default(),
            memory_search,
            _memory_search_subscription: subscription,
            memory_scope: MemoryScope::All,
            memory_chars_input,
            memory_enabled,
            memory_auto_extract,
            memory_config_error: None,
            memory_form_open: false,
            memory_editing: None,
            memory_name_input,
            memory_description_input,
            memory_body_input,
            memory_kind: "user".to_string(),
            memory_write_error: None,
            memory_delete_pending: None,
            memory_selected: Vec::new(),
            confirm_memory_batch: false,
            memory_config_open: false,
            memory_notice: None,
            skill_root_input,
            skill_roots_error: None,
            skill_add_open: false,
            skill_add_step: SkillAddStep::Choose,
            skill_add_error: None,
            skill_add_busy: false,
            skill_add_brief_input,
            skill_add_github_input,
            _skill_add_github_subscription: skill_add_github_subscription,
            skill_add_epoch: 0,
            skill_delete_pending: None,
            skill_delete_error: None,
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
            permission_tool: None,
            permission_page: 1,
            deny_form_open: false,
            deny_editing: None,
            deny_tool_input,
            _deny_tool_input_subscription: deny_tool_input_subscription,
            deny_tool_match: policy_rs::deny::MATCH_FIXED.to_string(),
            deny_reason_input,
            deny_args,
            deny_write_error: None,
            deny_delete_pending: None,
            agent_form_open: false,
            agent_editing: None,
            agent_name_input,
            agent_icon_input,
            agent_description_input,
            agent_prompt_input,
            agent_all_tools: true,
            agent_tools: Vec::new(),
            agent_skills: Vec::new(),
            agent_mcp_selection: Vec::new(),
            agent_mcp_legacy: Vec::new(),
            agent_write_error: None,
            agent_delete_pending: None,
            workspace_form_open: false,
            workspace_editing: None,
            workspace_name_input,
            workspace_root_input,
            workspace_write_error: None,
            workspace_delete_pending: None,
            provider_form_open: false,
            provider_editing: None,
            provider_protocol: "openai".to_string(),
            provider_clear_key: false,
            provider_key_length: None,
            provider_write_error: None,
            provider_delete_pending: None,
            model_form_open: false,
            model_editing: None,
            model_provider_choice: None,
            model_tools: true,
            model_image: false,
            model_thinking: false,
            model_write_error: None,
            model_delete_pending: None,
            mcp_form_open: false,
            mcp_editing: None,
            mcp_transport: "stdio".to_string(),
            mcp_write_error: None,
            mcp_delete_pending: None,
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
            _mcp_search_subscription: mcp_search_sub,
            agent_search,
            workspace_search,
            _agent_search_subscription: agent_search_sub,
            _workspace_search_subscription: workspace_search_sub,
            tool_search,
            _tool_search_subscription: tool_search_sub,
            show_english: false,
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
            schedule_prompt_input,
            schedule_agent_input,
            schedule_write_error: None,
            schedule_model_choice: None,
            schedule_workspace_choice: None,
            schedule_permission_choice: None,
            schedule_recurring: true,
            schedule_delete_pending: None,
            config_max_steps_input,
            config_agents_md_bytes_input,
            config_retention_days_input,
            // `None` for the model is "不翻译", the same state a fresh install shows;
            // the mode and the toggle come from the defaults above.
            config_translation_choice: None,
            config_permission_choice: Some(ConfigView::default().permission_mode.mode),
            config_agents_md_enabled: ConfigView::default().agents_md.enabled,
            config_write_error: None,
            theme_choice,
            lang: prefs.lang,
            _appearance_subscription: appearance_subscription,
            narrow,
            sidebar_open: false,
            _bounds_subscription: bounds_subscription,
        }
    }
}

