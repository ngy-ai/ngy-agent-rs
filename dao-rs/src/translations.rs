//! Reasoning translations, from `dao/translations.py`.
//!
//! Events stay untouched: a translation is a second rendering beside the event,
//! keyed by `(event_id, locale)`, so the original remains available for the
//! side-by-side switch and a streaming log row is never rewritten.

use rusqlite::params;
use serde::Serialize;

use crate::{Store, stamp_now};

/// One translated trace, keyed by `(event_id, locale)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Translation {
    pub event_id: String,
    pub locale: String,
    pub text: String,
    pub model_id: String,
    pub created_at: String,
}

const CREATE_TABLE: &str = "
    CREATE TABLE IF NOT EXISTS event_translations (
        event_id TEXT NOT NULL REFERENCES events(event_id) ON DELETE CASCADE,
        locale TEXT NOT NULL,
        text TEXT NOT NULL,
        model_id TEXT NOT NULL DEFAULT '',
        created_at TEXT NOT NULL,
        PRIMARY KEY (event_id, locale)
    )";

impl Store {
    /// Create the translations table; the Python schema creates it on connect.
    pub fn ensure_translation_table(&self) -> rusqlite::Result<()> {
        self.conn.execute_batch(CREATE_TABLE)
    }

    /// Store (or replace) one trace's translation for one language.
    pub fn save_reasoning_translation(
        &self,
        event_id: &str,
        locale: &str,
        text: &str,
        model_id: &str,
    ) -> rusqlite::Result<Translation> {
        self.ensure_translation_table()?;
        let now = stamp_now();
        self.conn.execute(
            "INSERT INTO event_translations (event_id, locale, text, model_id, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(event_id, locale) DO UPDATE SET
                 text = excluded.text,
                 model_id = excluded.model_id,
                 created_at = excluded.created_at",
            params![event_id, locale, text, model_id, now],
        )?;
        let mut stmt = self.conn.prepare(
            "SELECT event_id, locale, text, model_id, created_at
             FROM event_translations WHERE event_id = ?1 AND locale = ?2",
        )?;
        stmt.query_row(params![event_id, locale], |row| {
            Ok(Translation {
                event_id: row.get(0)?,
                locale: row.get(1)?,
                text: row.get(2)?,
                model_id: row.get::<_, Option<String>>(3)?.unwrap_or_default(),
                created_at: row.get(4)?,
            })
        })
    }

    /// The stored translations for one task and one language; empty when none exist.
    pub fn list_reasoning_translations(
        &self,
        task_id: &str,
        locale: &str,
    ) -> rusqlite::Result<Vec<Translation>> {
        if !self.table_exists("event_translations")? {
            return Ok(Vec::new());
        }
        let mut stmt = self.conn.prepare(
            "SELECT t.event_id, t.locale, t.text, t.model_id, t.created_at
             FROM event_translations t
             JOIN events e ON e.event_id = t.event_id
             WHERE e.task_id = ?1 AND t.locale = ?2",
        )?;
        let rows = stmt.query_map(params![task_id, locale], |row| {
            Ok(Translation {
                event_id: row.get(0)?,
                locale: row.get(1)?,
                text: row.get(2)?,
                model_id: row.get::<_, Option<String>>(3)?.unwrap_or_default(),
                created_at: row.get(4)?,
            })
        })?;
        rows.collect()
    }

    /// Delete translations that belong to a task's events. The Python schema
    /// cascades these with `PRAGMA foreign_keys = ON`; the delete and purge paths
    /// here run with the connection default, so they clean up explicitly.
    pub(crate) fn delete_task_translations(&self, task_id: &str) -> rusqlite::Result<()> {
        if !self.table_exists("event_translations")? {
            return Ok(());
        }
        self.conn.execute(
            "DELETE FROM event_translations
             WHERE event_id IN (SELECT event_id FROM events WHERE task_id = ?1)",
            [task_id],
        )?;
        Ok(())
    }

    pub(crate) fn table_exists(&self, name: &str) -> rusqlite::Result<bool> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
            [name],
            |row| row.get(0),
        )?;
        Ok(count > 0)
    }
}
