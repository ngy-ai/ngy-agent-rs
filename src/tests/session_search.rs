//! 会话列关键词搜索：会话 / 任务 / 事件日志的命中规则、范围和接线（ADR-248/254）。

use crate::pages::tasks::session_search::*;
use crate::*;

fn session(id: &str, name: &str) -> Session {
    Session {
        session_id: id.to_string(),
        name: name.to_string(),
        workspace_id: None,
        created_at: "2026-12-18T00:00:00+00:00".to_string(),
        updated_at: "2026-12-18T00:00:00+00:00".to_string(),
        task_count: 0,
    }
}

fn task(id: &str, session_id: &str, name: &str, query: &str, result: &str) -> Task {
    Task {
        task_id: id.to_string(),
        query: query.to_string(),
        name: name.to_string(),
        status: "success".to_string(),
        provider: "openai".to_string(),
        created_at: "2026-12-18T00:00:00+00:00".to_string(),
        updated_at: "2026-12-18T00:00:00+00:00".to_string(),
        session_id: Some(session_id.to_string()),
        model_id: None,
        agent_id: "build".to_string(),
        model_name: None,
        result: result.to_string(),
        event_count: 0,
    }
}

#[test]
fn hits_prefer_session_name_then_newest_task_then_event_log() {
    let sessions = [
        session("s-name", "Rust README notes"),
        session("s-task", "Task conversation"),
        session("s-event", "Event conversation"),
        session("s-both", "Both conversation"),
        session("s-name-and-task", "README conversation"),
        session("s-miss", "Unrelated"),
    ];
    let tasks = [
        // Older matching task first: the newer one must supply the hint.
        Task {
            created_at: "2026-12-17T00:00:00+00:00".to_string(),
            ..task("t-old", "s-task", "", "older README query", "")
        },
        task("t-new", "s-task", "README rewrite", "rewrite", ""),
        task("t-both", "s-both", "README task", "x", ""),
        task("t-name", "s-name-and-task", "other task", "x", ""),
    ];
    let event_sessions = vec![
        "s-event".to_string(),
        "s-both".to_string(),
        "s-name-and-task".to_string(),
    ];
    let refs: Vec<&Session> = sessions.iter().collect();
    let results = SessionSearchResults::build(&refs, &tasks, &event_sessions, "  readme  ");

    assert_eq!(results.matched(), 5);
    assert_eq!(results.total(), 6);
    assert_eq!(
        results.hit("s-name"),
        Some(&SessionSearchMatch::SessionName)
    );
    assert_eq!(
        results.hit("s-task"),
        Some(&SessionSearchMatch::Task("README rewrite".to_string()))
    );
    assert_eq!(results.hit("s-event"), Some(&SessionSearchMatch::EventLog));
    assert_eq!(
        results.hit("s-both"),
        Some(&SessionSearchMatch::Task("README task".to_string()))
    );
    assert_eq!(
        results.hit("s-name-and-task"),
        Some(&SessionSearchMatch::SessionName),
        "标题命中排在任务 / 事件命中之前，行下不再重复解释"
    );
    assert_eq!(results.hit("s-miss"), None);
}

#[test]
fn task_fields_cover_the_task_list_search_and_content() {
    let session = session("s-1", "Conversation");
    let mut tasks = vec![
        task("t-title", "s-1", "Needle title", "x", "x"),
        task("t-query", "s-1", "", "Needle query", "x"),
        task("t-result", "s-1", "", "x", "Needle result"),
    ];
    let mut metadata = task("needle-id", "s-1", "", "x", "x");
    metadata.status = "needle-status".to_string();
    metadata.provider = "needle-provider".to_string();
    metadata.model_name = Some("needle-model".to_string());
    tasks.push(metadata);

    for keyword in [
        "needle title",
        "needle query",
        "needle result",
        "needle-id",
        "needle-provider",
        "needle-status",
        "needle-model",
    ] {
        let hit = session_search_match(&session, &tasks, &[], keyword);
        assert!(
            matches!(hit, Some(SessionSearchMatch::Task(_))),
            "keyword {keyword:?}"
        );
    }
    assert_eq!(
        session_search_match(&session, &tasks, &[], "not-present"),
        None
    );
}

#[test]
fn empty_keyword_matches_nothing_and_labels_stay_short() {
    let sessions = [session("s-1", "Anything")];
    let refs: Vec<&Session> = sessions.iter().collect();
    let results = SessionSearchResults::build(&refs, &[], &[], "   ");
    assert_eq!(results.matched(), 0);
    assert_eq!(results.hit("s-1"), None);
    assert_eq!(results.total(), 1);

    let long_name = "任务".repeat(40);
    let long_task = task("t-1", "s-1", &long_name, "", "");
    let Some(SessionSearchMatch::Task(label)) =
        session_search_match(&sessions[0], &[long_task], &[], "任务")
    else {
        panic!("expected a task hit");
    };
    assert!(label.ends_with('…'));
    assert_eq!(label.chars().count(), 41);

    let query_only = task("t-2", "s-1", "", "只写了提示词的任务", "");
    let Some(SessionSearchMatch::Task(label)) =
        session_search_match(&sessions[0], &[query_only], &[], "提示词")
    else {
        panic!("expected a query label");
    };
    assert_eq!(label, "只写了提示词的任务");
}

#[test]
fn event_hits_only_count_sessions_in_the_current_scope() {
    let sessions = [session("s-1", "Visible")];
    let refs: Vec<&Session> = sessions.iter().collect();
    let event_sessions = vec!["s-1".to_string(), "s-outside-scope".to_string()];
    let results = SessionSearchResults::build(&refs, &[], &event_sessions, "needle");
    assert_eq!(results.matched(), 1);
    assert_eq!(results.total(), 1);
    assert_eq!(results.hit("s-1"), Some(&SessionSearchMatch::EventLog));
    assert_eq!(results.hit("s-outside-scope"), None);
}

#[test]
fn each_section_searches_only_its_own_sessions() {
    let mut workspace_session = session("s-workspace", "Workspace conversation");
    workspace_session.workspace_id = Some("w-1".to_string());
    let orphan = session("s-orphan", "Task conversation");
    let tasks = [
        task(
            "t-workspace",
            "s-workspace",
            "Needle workspace task",
            "",
            "",
        ),
        task("t-orphan", "s-orphan", "Needle task-group task", "", ""),
    ];
    let event_sessions = vec!["s-workspace".to_string(), "s-orphan".to_string()];
    let sessions = [workspace_session, orphan];
    let refs: Vec<&Session> = sessions.iter().collect();

    let workspace = SessionSearchResults::build_scoped(
        SessionSearchScope::Workspace,
        &refs,
        &tasks,
        &event_sessions,
        "needle",
    );
    assert_eq!((workspace.matched(), workspace.total()), (1, 1));
    assert_eq!(
        workspace.hit("s-workspace"),
        Some(&SessionSearchMatch::Task(
            "Needle workspace task".to_string()
        ))
    );
    assert_eq!(workspace.hit("s-orphan"), None);

    let task_group = SessionSearchResults::build_scoped(
        SessionSearchScope::TaskGroup,
        &refs,
        &tasks,
        &event_sessions,
        "needle",
    );
    assert_eq!((task_group.matched(), task_group.total()), (1, 1));
    assert_eq!(
        task_group.hit("s-orphan"),
        Some(&SessionSearchMatch::Task(
            "Needle task-group task".to_string()
        ))
    );
    assert_eq!(task_group.hit("s-workspace"), None);
}

#[test]
fn task_group_search_covers_session_name_tasks_and_event_logs() {
    let orphan = session("s-orphan", "Softmax notes");
    let mut workspace_session = session("s-workspace", "Softmax workspace");
    workspace_session.workspace_id = Some("w-1".to_string());
    let tasks = [task("t-orphan", "s-orphan", "", "transformer prompt", "")];
    let event_sessions = vec!["s-orphan".to_string(), "s-workspace".to_string()];
    let sessions = [orphan, workspace_session];
    let refs: Vec<&Session> = sessions.iter().collect();
    let expected = [
        ("softmax", SessionSearchMatch::SessionName),
        (
            "transformer",
            SessionSearchMatch::Task("transformer prompt".to_string()),
        ),
        ("trace-only", SessionSearchMatch::EventLog),
    ];
    for (keyword, want) in expected {
        let results = SessionSearchResults::build_scoped(
            SessionSearchScope::TaskGroup,
            &refs,
            &tasks,
            &event_sessions,
            keyword,
        );
        assert_eq!(results.total(), 1, "keyword {keyword:?}");
        assert_eq!(results.matched(), 1, "keyword {keyword:?}");
        assert_eq!(results.hit("s-orphan"), Some(&want), "keyword {keyword:?}");
    }
}

#[test]
fn search_copy_exists_in_every_language_and_fills_placeholders() {
    let keys = [
        "guiSessionSearchPlaceholder",
        "guiSessionSearchNoMatch",
        "guiSessionSearchScanning",
        "guiSessionSearchEventError",
        "guiSessionSearchHitTask",
        "guiSessionSearchHitEvent",
    ];
    for lang in i18n::LOCALES {
        for key in keys {
            assert!(i18n::has_key(lang, key), "{:?} missing {key}", lang);
        }
        let task_hint = trf(lang, "guiSessionSearchHitTask", &["Demo"]);
        assert!(task_hint.contains("Demo") && !task_hint.contains("{}"));
        let error = trf(lang, "guiSessionSearchEventError", &["boom"]);
        assert!(error.contains("boom") && !error.contains("{}"));
    }
}

#[test]
fn session_column_wires_pinned_search_background_events_and_collapse_lock() {
    let tasks_mod = include_str!("../pages/tasks/mod.rs").replace("\r\n", "\n");
    let search = include_str!("../pages/tasks/session_search.rs");
    let sessions = include_str!("../pages/tasks/sessions.rs");
    let forms = include_str!("../forms/mod.rs");
    let actions = include_str!("../pages/tasks/actions.rs");

    assert!(
        tasks_mod.contains("SessionSearchScope::Workspace")
            && tasks_mod.contains("SessionSearchScope::TaskGroup")
            && tasks_mod.contains("self.session_search_bar(")
            && tasks_mod.contains("&workspace_results")
            && tasks_mod.contains("workspace_searching")
            && tasks_mod.contains("self.task_group_search_bar(")
            && tasks_mod.contains("&task_group_results")
            && tasks_mod.contains("task_group_searching")
            && tasks_mod.contains("self.session_search_state.event_query")
            && tasks_mod.contains("self.task_group_search_state.event_query"),
        "工作空间与任务分组两个搜索框必须各自构建分区结果，并只合并当前关键词的事件结果"
    );
    let header_at = tasks_mod
        .find("tr(lang, \"taskGroupTitle\")")
        .expect("任务分组标题必须存在");
    let bar_at = tasks_mod
        .find("self.task_group_search_bar(")
        .expect("任务分组搜索框必须存在");
    let rows_at = tasks_mod
        .rfind("if task_group_searching {")
        .expect("任务分组搜索结果分支必须存在");
    assert!(
        header_at < bar_at && bar_at < rows_at,
        "任务分组搜索框要排在组头之后、会话行之前（截图红框位置）"
    );
    assert!(
        tasks_mod.contains(".child(header)\n            .child(session_column)"),
        "工作空间搜索框要固定在滚动容器外（ADR-248）"
    );
    assert!(
        tasks_mod.contains("if workspace_searching && owned.is_empty()")
            && tasks_mod.matches("guiSessionSearchNoMatch").count() >= 2,
        "搜索时隐藏空工作区组，并给两个分区各自的无命中空态"
    );
    assert!(
        search.contains(".cleanable(true)")
            && search.contains(".aria_label(placeholder)")
            && search.contains("sessions_matching_events")
            && search.contains("SESSION_SEARCH_DEBOUNCE")
            && search.contains("state.event_generation != generation"),
        "搜索框、后台事件日志查询、防抖与过期结果丢弃都要在位"
    );
    assert!(
        sessions.contains(".disabled(searching)")
            && sessions
                .contains("self.session_search_active(cx) || self.task_group_search_active(cx)"),
        "任一搜索进行时折叠按钮应禁用"
    );
    assert!(
        forms.contains("session_search_input")
            && forms.contains("on_session_search_changed")
            && forms.contains("task_group_search_input")
            && forms.contains("on_task_group_search_changed"),
        "两个输入框订阅要各自驱动搜索状态"
    );
    assert!(
        actions.contains("Some(_) => self.clear_session_search(window, cx)")
            && actions.contains("None => self.clear_task_group_search(window, cx)"),
        "新建会话要清掉所在分区的筛选"
    );
}
