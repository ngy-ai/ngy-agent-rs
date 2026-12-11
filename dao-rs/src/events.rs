//! A task's event log, from `get_events` in `dao/tasks.py`.
//!
//! Only the metadata is carried: the transcript line is built from `timestamp`,
//! `category`, `title` and `source`, and that is what the timeline shows. The
//! `data` column is the payload of the event (a whole tool result, a whole model
//! response) and adds up to 154 MB in the production database — an order of
//! magnitude more than everything else this crate reads, for a string the list
//! does not render. A detail panel that opens one event can read it on demand.

use rusqlite::Row;
use serde::Serialize;

use crate::Store;

/// One row of a task's log, without the payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EventMeta {
    pub event_id: String,
    pub task_id: String,
    pub timestamp: String,
    pub category: String,
    pub title: String,
    /// Who emitted it: `agent`, `tool`, `user`.
    pub source: String,
    /// Whether the web admin shows it collapsed.
    pub collapsed: bool,
}

impl Store {
    /// The log of one task, in the order it was written.
    pub fn list_events(&self, task_id: &str) -> rusqlite::Result<Vec<EventMeta>> {
        let mut stmt = self.conn.prepare(
            "SELECT e.event_id, e.task_id, e.timestamp, e.category, e.title, e.source, e.collapsed
             FROM events e
             WHERE e.task_id = ?1
             ORDER BY e.id ASC",
        )?;
        let rows = stmt.query_map([task_id], event_meta_from_row)?;
        rows.collect()
    }
}

fn event_meta_from_row(row: &Row<'_>) -> rusqlite::Result<EventMeta> {
    Ok(EventMeta {
        event_id: row.get(0)?,
        task_id: row.get(1)?,
        timestamp: row.get(2)?,
        category: row.get(3)?,
        title: row.get(4)?,
        source: row.get(5)?,
        collapsed: row.get::<_, i64>(6)? != 0,
    })
}
