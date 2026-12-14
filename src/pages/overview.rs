//! The overview page and the single load that feeds it.
//!
//! Five counts, four of them rows and one of them a directory walk (ADR-015);
//! the sessions' previews come from the same load so the page fires no query
//! of its own.

use crate::*;

pub(crate) fn load_overview(
    store: &dao_rs::Store,
    database: &Path,
    lang: Lang,
) -> Result<OverviewData, String> {
    let workspaces = store
        .list_workspaces()
        .map_err(|error| format!("读取工作区失败：{error}"))?;
    let sessions = store
        .list_sessions()
        .map_err(|error| format!("读取会话失败：{error}"))?;
    let tasks = store
        .list_tasks(None)
        .map_err(|error| format!("读取任务失败：{error}"))?;
    let agents = store
        .list_agents()
        .map_err(|error| format!("读取智能体失败：{error}"))?;
    let models = store
        .list_models()
        .map_err(|error| format!("读取模型失败：{error}"))?;
    let providers = store
        .list_providers()
        .map_err(|error| format!("读取提供商失败：{error}"))?;
    let mcp_servers = store
        .list_mcp_servers()
        .map_err(|error| format!("读取 MCP 服务失败：{error}"))?;
    let memories = store
        .list_memories()
        .map_err(|error| format!("读取记忆失败：{error}"))?;
    let memory_config = store
        .memory_config()
        .map_err(|error| format!("读取记忆设置失败：{error}"))?;
    // The five global switches. Each carries its own `source`, and
    // `permission_mode` also reads `PERMISSION_MODE` — the environment is passed in
    // so the resolution order (row, then variable, then `ask`) stays in one place.
    let permission_mode_env = std::env::var("PERMISSION_MODE").ok();
    let config = ConfigView {
        max_steps: store
            .max_steps_config()
            .map_err(|error| format!("读取最大步数设置失败：{error}"))?,
        agents_md: store
            .agents_md_config()
            .map_err(|error| format!("读取 AGENTS.md 设置失败：{error}"))?,
        permission_mode: store
            .permission_mode_config(permission_mode_env.as_deref())
            .map_err(|error| format!("读取工具确认设置失败：{error}"))?,
        translation: store
            .translation_config()
            .map_err(|error| format!("读取翻译模型设置失败：{error}"))?,
        retention: store
            .retention_config()
            .map_err(|error| format!("读取保留设置失败：{error}"))?,
    };
    // The tools page's two network backends. Each loader reads one `settings` row and
    // falls back to `WEB_SEARCH_*` / `WEB_FETCH_*`, so the six variables are read here
    // and handed in — that keeps "row, then variable, then keyless default" in one
    // place instead of split across the shell and the store.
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
        .map_err(|error| format!("读取联网搜索设置失败：{error}"))?;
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
        .map_err(|error| format!("读取网页抓取设置失败：{error}"))?;
    let network = NetworkBackends { search, fetch };

    let schedules = store
        .list_schedules()
        .map_err(|error| format!("读取定时任务失败：{error}"))?;
    let running_runs = store
        .list_running_schedule_runs()
        .map_err(|error| format!("读取运行中的定时任务失败：{error}"))?;
    // `_schedule_response` asks for one run per schedule to report "the last run".
    // It is the same question here, asked once at load instead of once per frame.
    let mut latest_runs = HashMap::new();
    for schedule in &schedules {
        if let Some(run) = store
            .list_schedule_runs(&schedule.schedule_id, 1)
            .map_err(|error| format!("读取定时任务运行记录失败：{error}"))?
            .into_iter()
            .next()
        {
            latest_runs.insert(schedule.schedule_id.clone(), run);
        }
    }
    let schedule_blockers = schedule_blockers(store, &schedules)?;
    let tools = dao_rs::tool_count();

    // The skills library: rows decide the roots, the file system answers the rest.
    let skills_view = load_skills(store, lang)?;

    // The two policy files sit in `data/` beside the database: the source reads
    // them from `ROOT_DIR`, which is where `monitor_tasks.db` lives. Each has its
    // own override variable, so the paths are resolved rather than joined here.
    let root_dir = database.parent().unwrap_or_else(|| Path::new("."));
    let permission = policy_rs::permission::load(policy_rs::permission::resolve_path(root_dir));
    let permission_rules_path = permission.posix_path();
    let deny = policy_rs::deny::load(policy_rs::deny::resolve_path(root_dir));
    let deny_path = deny.posix_path();

    let mut previews: HashMap<String, Previews> = HashMap::new();
    for task in &tasks {
        let Some(session_id) = task.session_id.as_ref() else {
            continue;
        };
        let entry = previews.entry(session_id.clone()).or_default();
        entry.queries.push(task.query.clone());
        if !task.result.is_empty() {
            entry.results.push(task.result.clone());
        }
    }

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
        permission_rules: permission.rules,
        permission_rules_path,
        permission_rules_present: permission.present,
        deny_rules: deny.rules,
        deny_problems: deny.problems,
        deny_path,
        deny_present: deny.present,
        previews,
        health: Health::Ok,
    })
}

impl Shell {
    pub(crate) fn overview(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let data = &self.data;

        // The five tiles are the five things the shell loads beside the session
        // list. They are readouts, not links, until the pages behind them exist.
        let stats = h_flex()
            .gap_3()
            .child(stat_card(theme, "会话", data.sessions.len()))
            .child(stat_card(theme, "智能体", data.agents.len()))
            .child(stat_card(theme, "工具", data.tools))
            .child(stat_card(theme, "模型", data.models.len()))
            .child(stat_card(theme, "提供商", data.providers.len()));

        let weak: WeakEntity<Self> = cx.weak_entity();
        // 同一行的卡片拉到一样高：一段多行预览会把邻居的下边框留在半空（走查所见）。
        let mut workspace_grid = h_flex().flex_wrap().items_stretch().gap_3();
        if data.workspaces.is_empty() {
            workspace_grid = workspace_grid.child(empty_note(theme, "还没有工作区"));
        } else {
            for workspace in &data.workspaces {
                let workspace_id = workspace.workspace_id.clone();
                let target = weak.clone();
                workspace_grid = workspace_grid.child(
                    workspace_card(theme, workspace, self.lang)
                        .id(SharedString::from(format!("card-{workspace_id}")))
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
            session_list = session_list.child(empty_note(theme, "没有独立的全局会话"));
        } else {
            for session in &global {
                session_list = session_list.child(session_card(
                    theme,
                    session,
                    data.previews.get(&session.session_id),
                    self.lang,
                ));
            }
        }

        // Order follows the source page: the workspaces are the entry point, the
        // KPIs and the environment readout sit underneath them
        // (`pages/OverviewPage.jsx`).
        v_flex()
            .id("overview-scroll")
            .flex_1()
            .gap_4()
            .overflow_y_scroll()
            .track_scroll(&self.overview_scroll)
            .child(section_title(
                theme,
                "工作区",
                "每个卡片对应会话开始时所在的文件夹",
            ))
            .child(workspace_grid)
            .child(section_title(
                theme,
                "全局会话",
                "未被工作区归属、且已运行过的会话",
            ))
            .child(session_list)
            .child(stats)
            .child(section_title(
                theme,
                "运行环境",
                "数据来源与外部服务的连接情况",
            ))
            .child(system_panel(theme, data, self.lang))
            .into_any_element()
    }
}
