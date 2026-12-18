//! Session search over event logs: metadata, payloads, escaping and scope.

use super::*;
use rusqlite::params;

const SCHEMA: &str = "
    CREATE TABLE sessions (
        session_id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        workspace_id TEXT,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL
    );
    CREATE TABLE tasks (
        task_id TEXT PRIMARY KEY,
        query TEXT NOT NULL,
        name TEXT NOT NULL DEFAULT '',
        provider TEXT NOT NULL DEFAULT '',
        status TEXT NOT NULL DEFAULT '',
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL,
        session_id TEXT,
        model_id TEXT,
        agent_id TEXT NOT NULL DEFAULT 'build',
        result TEXT,
        resume_count INTEGER NOT NULL DEFAULT 0
    );
    CREATE TABLE events (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        event_id TEXT UNIQUE NOT NULL,
        task_id TEXT NOT NULL,
        timestamp TEXT NOT NULL,
        category TEXT NOT NULL,
        title TEXT NOT NULL,
        source TEXT NOT NULL,
        data TEXT NOT NULL,
        collapsed INTEGER NOT NULL DEFAULT 1
    );
";

fn store() -> Store {
    Store::from_dump(SCHEMA).expect("schema")
}

fn session(store: &Store, session_id: &str, name: &str) {
    store
        .conn
        .execute(
            "INSERT INTO sessions (session_id, name, created_at, updated_at)
             VALUES (?1, ?2, '2026-01-01T00:00:00+00:00', '2026-01-01T00:00:00+00:00')",
            params![session_id, name],
        )
        .expect("insert session");
}

fn task(store: &Store, task_id: &str, session_id: Option<&str>) {
    store
        .conn
        .execute(
            "INSERT INTO tasks (task_id, query, created_at, updated_at, session_id)
             VALUES (?1, 'query', '2026-01-01T00:00:00+00:00', '2026-01-01T00:00:00+00:00', ?2)",
            params![task_id, session_id],
        )
        .expect("insert task");
}

#[allow(clippy::too_many_arguments)]
fn event(
    store: &Store,
    event_id: &str,
    task_id: &str,
    category: &str,
    title: &str,
    source: &str,
    data: &str,
) {
    store
        .conn
        .execute(
            "INSERT INTO events (event_id, task_id, timestamp, category, title, source, data)
             VALUES (?1, ?2, '2026-01-01T00:00:00+00:00', ?3, ?4, ?5, ?6)",
            params![event_id, task_id, category, title, source, data],
        )
        .expect("insert event");
}

#[test]
fn matches_title_category_source_and_payload() {
    let store = store();
    session(&store, "s-1", "First");
    task(&store, "t-1", Some("s-1"));
    task(&store, "t-2", Some("s-1"));
    event(
        &store,
        "e-1",
        "t-1",
        "permission_decision",
        "Permission granted: edit_file",
        "tool",
        r#"{"result":"write ok","note":"权限通过"}"#,
    );
    event(
        &store,
        "e-2",
        "t-2",
        "tool_result",
        "edit_file : README.md",
        "agent",
        r#"{"result":"unique payload marker"}"#,
    );

    for keyword in [
        "permission_decision",
        "Permission granted",
        "tool",
        "权限通过",
        "unique payload marker",
        "UNIQUE PAYLOAD",
    ] {
        assert_eq!(
            store.sessions_matching_events(keyword).expect("search"),
            vec!["s-1".to_string()],
            "keyword {keyword:?}"
        );
    }
}

#[test]
fn wildcards_are_literal_and_blank_matches_nothing() {
    let store = store();
    session(&store, "s-percent", "Percent");
    session(&store, "s-underscore", "Underscore");
    session(&store, "s-backslash", "Backslash");
    task(&store, "t-percent", Some("s-percent"));
    task(&store, "t-underscore", Some("s-underscore"));
    task(&store, "t-backslash", Some("s-backslash"));
    event(
        &store,
        "e-percent",
        "t-percent",
        "debug",
        "x",
        "agent",
        r#"{"n":"100% done"}"#,
    );
    event(
        &store,
        "e-underscore",
        "t-underscore",
        "debug",
        "x",
        "agent",
        r#"{"n":"100_ok"}"#,
    );
    event(
        &store,
        "e-backslash",
        "t-backslash",
        "debug",
        "x",
        "agent",
        r#"{"path":"C:\temp"}"#,
    );

    assert_eq!(
        store.sessions_matching_events("100%").expect("percent"),
        vec!["s-percent".to_string()]
    );
    assert_eq!(
        store.sessions_matching_events("100_").expect("underscore"),
        vec!["s-underscore".to_string()]
    );
    assert_eq!(
        store
            .sessions_matching_events(r"C:\temp")
            .expect("backslash"),
        vec!["s-backslash".to_string()]
    );
    assert!(
        store
            .sessions_matching_events("")
            .expect("empty")
            .is_empty()
    );
    assert!(
        store
            .sessions_matching_events("   ")
            .expect("spaces")
            .is_empty()
    );
}

#[test]
fn llm_request_payload_is_skipped_but_its_metadata_is_searched() {
    let store = store();
    session(&store, "s-1", "First");
    task(&store, "t-1", Some("s-1"));
    event(
        &store,
        "e-1",
        "t-1",
        "llm_request",
        "Step 7",
        "agent",
        r#"{"raw_request":{"messages":[{"content":"prompt-only secret"}]}}"#,
    );

    assert!(
        store
            .sessions_matching_events("prompt-only secret")
            .expect("payload")
            .is_empty(),
        "the full history copy in llm_request data must not be scanned"
    );
    assert_eq!(
        store.sessions_matching_events("Step 7").expect("title"),
        vec!["s-1".to_string()]
    );
    assert_eq!(
        store
            .sessions_matching_events("llm_request")
            .expect("category"),
        vec!["s-1".to_string()]
    );
}

#[test]
fn returns_each_session_once_and_ignores_unbound_or_missing_sessions() {
    let store = store();
    session(&store, "s-1", "First");
    task(&store, "t-1", Some("s-1"));
    task(&store, "t-2", Some("s-1"));
    task(&store, "t-orphan", None);
    task(&store, "t-empty", Some(""));
    task(&store, "t-ghost", Some("missing-session"));
    event(&store, "e-1", "t-1", "debug", "marker one", "agent", "{}");
    event(&store, "e-2", "t-2", "debug", "marker two", "agent", "{}");
    event(
        &store,
        "e-3",
        "t-orphan",
        "debug",
        "marker orphan",
        "agent",
        "{}",
    );
    event(
        &store,
        "e-4",
        "t-empty",
        "debug",
        "marker empty",
        "agent",
        "{}",
    );
    event(
        &store,
        "e-5",
        "t-ghost",
        "debug",
        "marker ghost",
        "agent",
        "{}",
    );

    assert_eq!(
        store.sessions_matching_events("marker").expect("search"),
        vec!["s-1".to_string()]
    );
    assert!(
        store
            .sessions_matching_events("no such marker")
            .expect("miss")
            .is_empty()
    );
}
