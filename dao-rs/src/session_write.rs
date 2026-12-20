//! Session rename and delete, from `dao/sessions.py` and `routes/workspace_api.py`.
//!
//! Two quirks are kept from the routes rather than tidied:
//!
//! * `PUT /api/sessions/{id}` validates the **raw** name before stripping it, so
//!   `"  "` passes the 1..=120 check and stores `""`;
//! * `DELETE /api/sessions/{id}` refuses when only one session row exists
//!   (400, before any id lookup), and removes the session's events, tasks and
//!   session_todos in one commit.

use rusqlite::params;

use crate::{Session, Store, stamp_now};

/// `SessionUpdateRequest.name`'s upper bound, in Unicode code points.
pub const MAX_SESSION_NAME_CHARS: usize = 120;

/// Why a session write was refused, in the layers the source has.
#[derive(Debug)]
pub enum SessionWriteError {
    /// The schema refused the name; the message is this side's.
    Invalid(&'static str),
    /// 404, exact source detail.
    NotFound(String),
    /// 400 when the delete would leave no session.
    Last(String),
    Store(rusqlite::Error),
}

impl SessionWriteError {
    pub fn status(&self) -> u16 {
        match self {
            Self::Invalid(_) => 422,
            Self::NotFound(_) => 404,
            Self::Last(_) => 400,
            Self::Store(_) => 500,
        }
    }

    pub fn detail(&self) -> String {
        match self {
            Self::Invalid(field) => match *field {
                "name" => {
                    format!("name must be 1–{MAX_SESSION_NAME_CHARS} characters")
                }
                _ => "invalid request".to_string(),
            },
            Self::NotFound(message) | Self::Last(message) => message.clone(),
            Self::Store(error) => error.to_string(),
        }
    }
}

impl From<rusqlite::Error> for SessionWriteError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Store(error)
    }
}

impl Store {
    /// `PUT /api/sessions/{session_id}`: strip `name`, bump `updated_at`, keep
    /// the rest of the row. Returns the updated session (with its task count).
    pub fn rename_session(
        &self,
        session_id: &str,
        name: &str,
    ) -> Result<Session, SessionWriteError> {
        let length = name.chars().count();
        if length == 0 || length > MAX_SESSION_NAME_CHARS {
            return Err(SessionWriteError::Invalid("name"));
        }
        let current = self
            .get_session(session_id)?
            .ok_or_else(|| SessionWriteError::NotFound("Session not found.".to_string()))?;
        let _ = current;
        self.conn.execute(
            "UPDATE sessions SET name = ?1, updated_at = ?2 WHERE session_id = ?3",
            params![name.trim(), stamp_now(), session_id],
        )?;
        Ok(self
            .get_session(session_id)?
            .expect("the row was just updated"))
    }

    /// `DELETE /api/sessions/{session_id}`: refuse when the table holds a single
    /// row, then delete events -> tasks -> session_todos -> session.
    pub fn delete_session(&self, session_id: &str) -> Result<(), SessionWriteError> {
        let total: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM sessions", [], |row| row.get(0))?;
        if total <= 1 {
            return Err(SessionWriteError::Last(
                "At least one session must be kept.".to_string(),
            ));
        }
        let transaction = self.conn.unchecked_transaction()?;
        transaction.execute(
            "DELETE FROM events WHERE task_id IN (SELECT task_id FROM tasks WHERE session_id = ?1)",
            [session_id],
        )?;
        transaction.execute("DELETE FROM tasks WHERE session_id = ?1", [session_id])?;
        transaction.execute(
            "DELETE FROM session_todos WHERE session_id = ?1",
            [session_id],
        )?;
        let deleted =
            transaction.execute("DELETE FROM sessions WHERE session_id = ?1", [session_id])?;
        transaction.commit()?;
        if deleted == 0 {
            return Err(SessionWriteError::NotFound(
                "Session not found.".to_string(),
            ));
        }
        Ok(())
    }

    /// Read back a raw session row (no column subset), for fixture checks.
    #[cfg(test)]
    pub(crate) fn raw_session_row(
        &self,
        session_id: &str,
    ) -> rusqlite::Result<Option<(String, String, Option<String>)>> {
        use rusqlite::OptionalExtension as _;
        self.conn
            .query_row(
                "SELECT session_id, name, workspace_id FROM sessions WHERE session_id = ?1",
                [session_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()
    }
}
