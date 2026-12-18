//! Reasoning translations: upsert, per-task/per-locale listing, and cleanup
//! when a task is deleted or purged.

use super::*;
use rusqlite::params;

const SCHEMA: &str = "
    CREATE TABLE tasks (
        task_id TEXT PRIMARY KEY,
        query TEXT NOT NULL DEFAULT '',
        name TEXT NOT NULL DEFAULT '',
        provider TEXT NOT NULL DEFAULT '',
        status TEXT NOT NULL DEFAULT 'success',
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL,
        session_id TEXT,
        model_id TEXT,
        agent_id TEXT NOT NULL DEFAULT '',
        result TEXT,
        resume_count INTEGER NOT NULL DEFAULT 0
    );
    CREATE TABLE events (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        event_id TEXT UNIQUE NOT NULL,
        task_id TEXT NOT NULL,
        timestamp TEXT NOT NULL DEFAULT '',
        category TEXT NOT NULL DEFAULT '',
        title TEXT NOT NULL DEFAULT '',
        source TEXT NOT NULL DEFAULT 'agent',
        data TEXT NOT NULL DEFAULT '{}',
        collapsed INTEGER NOT NULL DEFAULT 1
    );
";

fn store() -> Store {
    Store::from_dump(SCHEMA).expect("schema")
}

fn add_event(store: &Store, event_id: &str, task_id: &str) {
    store
        .conn
        .execute(
            "INSERT INTO events (event_id, task_id, category) VALUES (?1, ?2, 'llm_response')",
            params![event_id, task_id],
        )
        .unwrap();
}

fn add_task(store: &Store, task_id: &str, created_at: &str) {
    store
        .conn
        .execute(
            "INSERT INTO tasks (task_id, created_at, updated_at) VALUES (?1, ?2, ?2)",
            params![task_id, created_at],
        )
        .unwrap();
}

#[test]
fn translations_upsert_and_list_per_task_and_locale() {
    let store = store();
    add_task(&store, "task-a", "2026-12-18T00:00:00+00:00");
    add_task(&store, "task-b", "2026-12-18T00:00:00+00:00");
    add_event(&store, "e1", "task-a");
    add_event(&store, "e2", "task-a");
    add_event(&store, "e3", "task-b");

    let first = store
        .save_reasoning_translation("e1", "zh-CN", "第一版", "model-1")
        .unwrap();
    assert_eq!(first.event_id, "e1");
    assert_eq!(first.locale, "zh-CN");
    assert_eq!(first.text, "第一版");
    assert_eq!(first.model_id, "model-1");
    assert!(!first.created_at.is_empty());
    store
        .save_reasoning_translation("e2", "zh-CN", "第二段", "model-1")
        .unwrap();
    store
        .save_reasoning_translation("e1", "en", "first", "model-2")
        .unwrap();
    store
        .save_reasoning_translation("e3", "zh-CN", "另一任务", "model-1")
        .unwrap();

    // Upsert replaces the text and model for the same (event, locale).
    let replaced = store
        .save_reasoning_translation("e1", "zh-CN", "更新版", "model-3")
        .unwrap();
    assert_eq!(replaced.text, "更新版");
    assert_eq!(replaced.model_id, "model-3");

    let zh = store
        .list_reasoning_translations("task-a", "zh-CN")
        .unwrap();
    assert_eq!(zh.len(), 2);
    assert_eq!(zh[0].event_id, "e1");
    assert_eq!(zh[0].text, "更新版");
    assert_eq!(zh[1].event_id, "e2");
    assert_eq!(zh[1].text, "第二段");
    let en = store.list_reasoning_translations("task-a", "en").unwrap();
    assert_eq!(en.len(), 1);
    assert_eq!(en[0].text, "first");
    let other = store
        .list_reasoning_translations("task-b", "zh-CN")
        .unwrap();
    assert_eq!(other.len(), 1);
    assert_eq!(other[0].text, "另一任务");
    assert!(
        store
            .list_reasoning_translations("task-missing", "zh-CN")
            .unwrap()
            .is_empty()
    );
}

#[test]
fn listing_a_database_without_the_table_is_empty() {
    let store = store();
    assert!(
        store
            .list_reasoning_translations("task-a", "zh-CN")
            .unwrap()
            .is_empty()
    );
    // Saving creates the table on demand, like the source schema does on connect.
    add_task(&store, "task-a", "2026-12-18T00:00:00+00:00");
    add_event(&store, "e1", "task-a");
    store
        .save_reasoning_translation("e1", "en", "hello", "")
        .unwrap();
    assert_eq!(
        store
            .list_reasoning_translations("task-a", "en")
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn deleting_and_purging_tasks_removes_their_translations() {
    let store = store();
    add_task(&store, "task-old", "2026-01-01T00:00:00+00:00");
    add_task(&store, "task-new", "2026-12-18T00:00:00+00:00");
    add_event(&store, "e-old", "task-old");
    add_event(&store, "e-new", "task-new");
    store
        .save_reasoning_translation("e-old", "zh-CN", "旧任务", "model-1")
        .unwrap();
    store
        .save_reasoning_translation("e-new", "zh-CN", "新任务", "model-1")
        .unwrap();

    let removed = store.purge_expired_tasks(30).unwrap();
    assert_eq!(removed, 1);
    assert!(
        store
            .list_reasoning_translations("task-old", "zh-CN")
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        store
            .list_reasoning_translations("task-new", "zh-CN")
            .unwrap()
            .len(),
        1
    );

    assert!(store.delete_task("task-new").unwrap());
    assert!(
        store
            .list_reasoning_translations("task-new", "zh-CN")
            .unwrap()
            .is_empty()
    );
    let remaining: i64 = store
        .conn
        .query_row("SELECT COUNT(*) FROM event_translations", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(remaining, 0);
}
