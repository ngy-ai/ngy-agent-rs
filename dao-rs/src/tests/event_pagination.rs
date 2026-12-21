//! `list_events_paginated` and `event_count`, from `dao/tasks.py`.
//!
//! The route returns `items`, `total`, `next_offset = offset + len(items)` and
//! `has_more = next_offset < total`; an offset at or past the end returns no
//! items, keeps the requested offset and reports `has_more = false`.

use rusqlite::params;

use crate::Store;

const SCHEMA: &str = "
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

fn event(store: &Store, event_id: &str, task_id: &str, title: &str) {
    store
        .conn
        .execute(
            "INSERT INTO events (event_id, task_id, timestamp, category, title, source, data, collapsed)
             VALUES (?1, ?2, '2026-01-01T00:00:00+00:00', 'debug', ?3, 'agent', '{}', 1)",
            params![event_id, task_id, title],
        )
        .expect("insert event");
}

#[test]
fn pages_follow_id_order_and_report_total_and_next_offset() {
    let store = store();
    for index in 0..5 {
        event(
            &store,
            &format!("e{index}"),
            "task",
            &format!("title {index}"),
        );
    }
    event(&store, "other-1", "other", "other task");

    let first = store.list_events_paginated("task", 0, 2).expect("page 1");
    assert_eq!(
        first
            .items
            .iter()
            .map(|item| item.event_id.as_str())
            .collect::<Vec<_>>(),
        ["e0", "e1"]
    );
    assert_eq!(
        (first.total, first.next_offset, first.has_more),
        (5, 2, true)
    );

    let second = store.list_events_paginated("task", 2, 2).expect("page 2");
    assert_eq!(
        second
            .items
            .iter()
            .map(|item| item.event_id.as_str())
            .collect::<Vec<_>>(),
        ["e2", "e3"]
    );
    assert_eq!(
        (second.total, second.next_offset, second.has_more),
        (5, 4, true)
    );

    let last = store
        .list_events_paginated("task", 4, 2)
        .expect("last page");
    assert_eq!(last.items.len(), 1);
    assert_eq!((last.total, last.next_offset, last.has_more), (5, 5, false));

    // At or past the end: no items, the requested offset is echoed back.
    let at_end = store.list_events_paginated("task", 5, 2).expect("at end");
    assert!(at_end.items.is_empty());
    assert_eq!(
        (at_end.total, at_end.next_offset, at_end.has_more),
        (5, 5, false)
    );
    let past = store
        .list_events_paginated("task", 10, 2)
        .expect("past end");
    assert!(past.items.is_empty());
    assert_eq!(
        (past.total, past.next_offset, past.has_more),
        (5, 10, false)
    );

    // Another task's events never leak in; a missing task is an empty page.
    let other = store.list_events_paginated("other", 0, 30).expect("other");
    assert_eq!(other.items.len(), 1);
    assert_eq!(other.total, 1);
    let missing = store
        .list_events_paginated("missing", 0, 30)
        .expect("missing");
    assert!(missing.items.is_empty());
    assert_eq!(
        (missing.total, missing.next_offset, missing.has_more),
        (0, 0, false)
    );

    assert_eq!(store.event_count("task").expect("count"), 5);
    assert_eq!(store.event_count("other").expect("count"), 1);
    assert_eq!(store.event_count("missing").expect("count"), 0);
}
