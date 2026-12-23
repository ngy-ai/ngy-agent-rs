//! The overview page and the single load that feeds it.
//!
//! Five counts, four of them rows and one of them a directory walk (ADR-015);
//! the sessions' previews come from the same load so the page fires no query
//! of its own.

use crate::*;

pub(crate) fn load_overview(store: &dao_rs::Store, lang: Lang) -> Result<OverviewData, String> {
    let workspaces = store
        .list_workspaces()
        .map_err(|error| trf(lang, "guiLoadWorkspacesFailed", &[&error.to_string()]))?;
    let sessions = store
        .list_sessions()
        .map_err(|error| trf(lang, "guiLoadSessionsFailed", &[&error.to_string()]))?;
    let tasks = store
        .list_tasks(None)
        .map_err(|error| trf(lang, "guiLoadTasksFailed", &[&error.to_string()]))?;
    let agents = store
        .list_agents()
        .map_err(|error| trf(lang, "guiLoadAgentsFailed", &[&error.to_string()]))?;
    let models = store
        .list_models()
        .map_err(|error| trf(lang, "guiLoadModelsFailed", &[&error.to_string()]))?;
    let providers = store
        .list_providers()
        .map_err(|error| trf(lang, "guiLoadProvidersFailed", &[&error.to_string()]))?;
    let mcp_servers = store
        .list_mcp_servers()
        .map_err(|error| trf(lang, "guiLoadMcpFailed", &[&error.to_string()]))?;
    let memories = store
        .list_memories()
        .map_err(|error| trf(lang, "guiLoadMemoriesFailed", &[&error.to_string()]))?;
    let memory_config = store
        .memory_config()
        .map_err(|error| trf(lang, "guiLoadMemoryConfigFailed", &[&error.to_string()]))?;
    // The five global switches. Each carries its own `source`, and
    // `permission_mode` also reads `PERMISSION_MODE` — the environment is passed in
    // so the resolution order (row, then variable, then `ask`) stays in one place.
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
    let network = load_network(store, lang)?;

    let schedules = store
        .list_schedules()
        .map_err(|error| trf(lang, "guiLoadSchedulesFailed", &[&error.to_string()]))?;
    let running_runs = store
        .list_running_schedule_runs()
        .map_err(|error| trf(lang, "guiLoadRunningSchedulesFailed", &[&error.to_string()]))?;
    // `_schedule_response` asks for one run per schedule to report "the last run".
    // It is the same question here, asked once at load instead of once per frame.
    let mut latest_runs = HashMap::new();
    for schedule in &schedules {
        if let Some(run) = store
            .list_schedule_runs(&schedule.schedule_id, 1)
            .map_err(|error| trf(lang, "guiLoadScheduleRunsFailed", &[&error.to_string()]))?
            .into_iter()
            .next()
        {
            latest_runs.insert(schedule.schedule_id.clone(), run);
        }
    }
    let schedule_blockers = schedule_blockers(store, &schedules, lang)?;
    let tools = dao_rs::tool_count();

    // The skills library: rows decide the roots, the file system answers the rest.
    let skills_view = load_skills(store, lang)?;

    // The whitelist and blacklist live in the database since ADR-205.
    let permission_rules = store
        .list_permission_rules()
        .map_err(|error| trf(lang, "guiLoadPoliciesFailed", &[&error.to_string()]))?;
    let (deny_rules, deny_problems) = store
        .list_deny_rules()
        .map_err(|error| trf(lang, "guiLoadPoliciesFailed", &[&error.to_string()]))?;

    let previews = previews_from_tasks(&tasks);

    Ok(OverviewData {
        workspaces,
        sessions,
        tasks,
        agents,
        tools,
        models,
        providers,
        mcp_servers,
        memories,
        memory_config,
        config,
        network,
        schedules,
        running_runs,
        latest_runs,
        schedule_blockers,
        skill_roots: skills_view.roots,
        skills: skills_view.skills,
        skill_default_root: skills_view.default_root,
        skill_root_source: skills_view.source,
        permission_rules,
        deny_rules,
        deny_problems,
        previews,
        health: Health::Ok,
    })
}

/// The tools page's two network backends. Each loader reads one `settings` row and
/// falls back to `WEB_SEARCH_*` / `WEB_FETCH_*`, so the six variables are read here
/// and handed in — that keeps "row, then variable, then keyless default" in one
/// place instead of split across the shell and the store.
pub(crate) fn load_network(store: &dao_rs::Store, lang: Lang) -> Result<NetworkBackends, String> {
    let (search_provider, search_key, search_base) = env_triplet([
        "WEB_SEARCH_PROVIDER",
        "WEB_SEARCH_API_KEY",
        "WEB_SEARCH_BASE_URL",
    ]);
    let search = store
        .web_search_config(&WebEnv {
            provider: search_provider.as_deref(),
            api_key: search_key.as_deref(),
            base_url: search_base.as_deref(),
        })
        .map_err(|error| trf(lang, "guiLoadWebSearchFailed", &[&error.to_string()]))?;
    let (fetch_provider, fetch_key, fetch_base) = env_triplet([
        "WEB_FETCH_PROVIDER",
        "WEB_FETCH_API_KEY",
        "WEB_FETCH_BASE_URL",
    ]);
    let fetch = store
        .web_fetch_config(&WebEnv {
            provider: fetch_provider.as_deref(),
            api_key: fetch_key.as_deref(),
            base_url: fetch_base.as_deref(),
        })
        .map_err(|error| trf(lang, "guiLoadWebFetchFailed", &[&error.to_string()]))?;
    Ok(NetworkBackends { search, fetch })
}

/// The overview's per-session previews, derived from the task rows so a live
/// refresh of `tasks` updates them too (ADR-293).
pub(crate) fn previews_from_tasks(tasks: &[Task]) -> HashMap<String, Previews> {
    let mut previews: HashMap<String, Previews> = HashMap::new();
    for task in tasks {
        let Some(session_id) = task.session_id.as_ref() else {
            continue;
        };
        let entry = previews.entry(session_id.clone()).or_default();
        entry.queries.push(task.query.clone());
        if !task.result.is_empty() {
            entry.results.push(task.result.clone());
        }
    }
    previews
}

impl Shell {
    /// Re-read the two network backends after a `config` topic (ADR-293).
    pub(crate) fn reload_network(&mut self) -> Result<(), String> {
        let lang = self.lang;
        let Some(store) = &self.store else {
            return Ok(());
        };
        self.data.network = load_network(store, lang)?;
        Ok(())
    }

    pub(crate) fn overview(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let lang = self.lang;
        let data = &self.data;
        let weak: WeakEntity<Self> = cx.weak_entity();

        // 五块统计磁贴各自跳到对应页面（源 `StatTile` 是 button，`onOpen` 调
        // `onNavigate(menu)`；ADR-341）。
        let mut stats = h_flex().gap_3();
        for (label, value, page, id) in [
            (
                tr(lang, "overviewStatSessions"),
                data.sessions.len(),
                Page::Tasks,
                "overview-stat-sessions",
            ),
            (
                tr(lang, "overviewStatAgents"),
                data.agents.len(),
                Page::Agents,
                "overview-stat-agents",
            ),
            (
                tr(lang, "overviewStatTools"),
                data.tools,
                Page::Tools,
                "overview-stat-tools",
            ),
            (
                tr(lang, "overviewStatModels"),
                data.models.len(),
                Page::Models,
                "overview-stat-models",
            ),
            (
                tr(lang, "overviewStatProviders"),
                data.providers.len(),
                Page::Providers,
                "overview-stat-providers",
            ),
        ] {
            let target = weak.clone();
            stats = stats.child(
                stat_card(theme, label, value)
                    .id(id)
                    .cursor_pointer()
                    .click(theme, move |_, _, app| {
                        let _ = target.update(app, |this, cx| {
                            this.navigate_to(page);
                            cx.notify();
                        });
                    }),
            );
        }

        // 同一行的卡片拉到一样高：一段多行预览会把邻居的下边框留在半空（走查所见）。
        let mut workspace_grid = h_flex().flex_wrap().items_stretch().gap_3();
        if data.workspaces.is_empty() {
            let create_target = weak.clone();
            workspace_grid = workspace_grid.child(
                h_flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child(tr(lang, "overviewWorkspacesEmpty")),
                    )
                    .child(
                        action_button(theme, tr(lang, "overviewWorkspacesCreate"), false)
                            .id("overview-create-workspace")
                            .click(theme, move |_, _, app| {
                                let _ = create_target.update(app, |this, cx| {
                                    this.navigate_to(Page::Workspaces);
                                    cx.notify();
                                });
                            }),
                    ),
            );
        } else {
            for workspace in &data.workspaces {
                let workspace_id = workspace.workspace_id.clone();
                let target = weak.clone();
                workspace_grid = workspace_grid.child(
                    workspace_card(theme, workspace, self.lang, weak.clone())
                        .id(SharedString::from(format!("card-{workspace_id}")))
                        .cursor_pointer()
                        .click(theme, move |_, window, app| {
                            let workspace_id = workspace_id.clone();
                            let _ = target.update(app, |this, cx| {
                                this.open_code_mode(&workspace_id, window, cx);
                                cx.notify();
                            });
                        }),
                );
            }
        }

        // "Global tasks" is the session-level view: the conversations no workspace
        // owns and that have run at least once, most recently active first. The
        // stored timestamps share one format, so their text order is time order.
        let mut global: Vec<&Session> = data
            .sessions
            .iter()
            .filter(|session| session.workspace_id.is_none() && session.task_count > 0)
            .collect();
        global.sort_by(|left, right| right.updated_at.cmp(&left.updated_at));

        let mut session_list = h_flex().flex_wrap().items_stretch().gap_3();
        if global.is_empty() {
            session_list =
                session_list.child(empty_note(theme, tr(lang, "overviewGlobalTasksEmpty")));
        } else {
            for session in &global {
                let session_id = session.session_id.clone();
                let target = weak.clone();
                session_list = session_list.child(
                    session_card(
                        theme,
                        session,
                        data.previews.get(&session.session_id),
                        self.lang,
                    )
                    .id(SharedString::from(format!("session-card-{session_id}")))
                    .cursor_pointer()
                    .click(theme, move |_, window, app| {
                        let session_id = session_id.clone();
                        let _ = target.update(app, |this, cx| {
                            this.open_global_session(session_id, window, cx);
                            cx.notify();
                        });
                    }),
                );
            }
        }

        let manage_target = weak.clone();
        let manage_action = action_button(theme, tr(lang, "overviewWorkspacesManage"), false)
            .id("overview-manage-workspaces")
            .click(theme, move |_, _, app| {
                let _ = manage_target.update(app, |this, cx| {
                    this.navigate_to(Page::Workspaces);
                    cx.notify();
                });
            });
        let view_all_target = weak.clone();
        let view_all_action = action_button(theme, tr(lang, "overviewGlobalTasksViewAll"), false)
            .id("overview-view-all-tasks")
            .click(theme, move |_, _, app| {
                let _ = view_all_target.update(app, |this, cx| {
                    this.navigate_to(Page::Tasks);
                    cx.notify();
                });
            });

        // Order follows the source page: the workspaces are the entry point, the
        // KPIs and the environment readout sit underneath them
        // (`pages/OverviewPage.jsx`).
        v_flex()
            .id("overview-scroll")
            .flex_1()
            .gap_4()
            .overflow_y_scroll()
            .track_scroll(&self.overview_scroll)
            .child(section_title_with_action(
                theme,
                tr(lang, "menuWorkspaces"),
                tr(lang, "overviewWorkspacesHint"),
                manage_action,
            ))
            .child(workspace_grid)
            .child(section_title_with_action(
                theme,
                tr(lang, "overviewGlobalTasks"),
                tr(lang, "overviewGlobalTasksHint"),
                view_all_action,
            ))
            .child(session_list)
            .child(stats)
            .child(section_title(
                theme,
                tr(lang, "overviewSystem"),
                tr(lang, "guiOverviewSystemHint"),
            ))
            .child(system_panel(theme, data, self.lang))
            .into_any_element()
    }
}

/// 带右端动作按钮的区块标题（源 `panel-titlebar`：左边标题 + 说明，右边按钮）。
fn section_title_with_action(theme: &Theme, title: &str, hint: &str, action: Stateful<Div>) -> Div {
    h_flex()
        .items_start()
        .justify_between()
        .gap_3()
        .child(section_title(theme, title, hint).flex_1().min_w_0())
        .child(action)
}
