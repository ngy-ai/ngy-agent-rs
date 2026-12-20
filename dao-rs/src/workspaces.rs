//! Workspaces, from `dao/sessions.py` and `routes/workspace_api.py`.
//!
//! A workspace is the folder a conversation starts in: `name` and `root_path` are
//! the two columns a person writes, the id and the two stamps belong to the store.
//!
//! The read half (`list_workspaces`) was here first, on the overview page. The
//! write half keeps the route's two quirks rather than tidying them:
//!
//! * the schema checks the length of what the body carried, **before** the route
//!   strips it — so `"  "` is a valid name that stores `""`;
//! * a delete unbinds the workspace's sessions and drops its task board *even when
//!   the workspace row itself is missing*, because the three statements commit
//!   before the route looks at the affected-row count and answers 404.

use rusqlite::{OptionalExtension, Row};

use crate::skills::norm_key;
use crate::{Store, stamp_now};

/// One project folder, from `WorkspaceEntity` (`dao/sessions.py`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Workspace {
    pub workspace_id: String,
    pub name: String,
    pub root_path: String,
    pub created_at: String,
    pub updated_at: String,
    pub session_count: i64,
}

/// `WorkspaceCreateRequest`'s bounds, in the model's field order.
pub const MAX_WORKSPACE_NAME_CHARS: usize = 120;
pub const MAX_WORKSPACE_ROOT_CHARS: usize = 1024;

/// One workspace to create, as the body carried it (unstripped).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorkspaceInput {
    pub name: String,
    pub root_path: String,
}

/// What an edit may change. `None` is the route's "leave it alone"; there is no
/// third state, because `null` and an absent key mean the same thing here.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorkspacePatch {
    pub name: Option<String>,
    pub root_path: Option<String>,
}

/// Why a workspace write was refused, in the layers the source has.
#[derive(Debug)]
pub enum WorkspaceWriteError {
    /// The schema refused this field; the message is this side's.
    Invalid(&'static str),
    /// Another workspace already uses this root path.
    DuplicateRoot,
    NotFound(String),
    Store(rusqlite::Error),
}

impl WorkspaceWriteError {
    pub fn status(&self) -> u16 {
        match self {
            Self::Invalid(_) => 422,
            Self::DuplicateRoot => 409,
            Self::NotFound(_) => 404,
            Self::Store(_) => 500,
        }
    }

    pub fn detail(&self) -> String {
        match self {
            Self::Invalid(field) => match *field {
                "name" => format!("名称需 1–{MAX_WORKSPACE_NAME_CHARS} 字。"),
                "root_path" => format!("根路径需 1–{MAX_WORKSPACE_ROOT_CHARS} 字。"),
                _ => "请求字段不合法。".to_string(),
            },
            Self::DuplicateRoot => "该空间根路径已存在。".to_string(),
            Self::NotFound(text) => text.clone(),
            Self::Store(error) => format!("写入工作区失败：{error}"),
        }
    }
}

impl std::fmt::Display for WorkspaceWriteError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.detail())
    }
}

impl std::error::Error for WorkspaceWriteError {}

impl From<rusqlite::Error> for WorkspaceWriteError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Store(error)
    }
}

const WORKSPACE_COLUMNS: &str = "SELECT w.workspace_id, w.name, w.root_path, w.created_at,
     w.updated_at, COUNT(s.session_id) AS session_count
     FROM workspaces w
     LEFT JOIN sessions s ON s.workspace_id = w.workspace_id";

const WORKSPACE_GROUP: &str =
    "GROUP BY w.workspace_id, w.name, w.root_path, w.created_at, w.updated_at";

fn workspace_from_row(row: &Row<'_>) -> rusqlite::Result<Workspace> {
    Ok(Workspace {
        workspace_id: row.get(0)?,
        name: row.get(1)?,
        root_path: row.get(2)?,
        created_at: row.get(3)?,
        updated_at: row.get(4)?,
        session_count: row.get(5)?,
    })
}

/// `min_length` counts the body's characters, not the stripped ones.
fn check_length(field: &'static str, text: &str, max: usize) -> Result<(), WorkspaceWriteError> {
    let length = text.chars().count();
    if length == 0 || length > max {
        return Err(WorkspaceWriteError::Invalid(field));
    }
    Ok(())
}

/// Whether another workspace already owns `root_path`, compared the way Windows
/// compares folders (separator style, `.`/`..`, trailing separator, case).
fn root_path_taken(
    conn: &rusqlite::Connection,
    root_path: &str,
    except: Option<&str>,
) -> rusqlite::Result<bool> {
    let key = norm_key(root_path.trim());
    let mut stmt = conn.prepare("SELECT workspace_id, root_path FROM workspaces")?;
    let rows = stmt.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;
    for row in rows {
        let (workspace_id, existing) = row?;
        if except == Some(workspace_id.as_str()) {
            continue;
        }
        if norm_key(&existing) == key {
            return Ok(true);
        }
    }
    Ok(false)
}

impl Store {
    pub fn list_workspaces(&self) -> rusqlite::Result<Vec<Workspace>> {
        let sql = format!("{WORKSPACE_COLUMNS} {WORKSPACE_GROUP} ORDER BY w.created_at ASC");
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map([], workspace_from_row)?;
        rows.collect()
    }

    pub fn get_workspace(&self, workspace_id: &str) -> rusqlite::Result<Option<Workspace>> {
        let sql = format!("{WORKSPACE_COLUMNS} WHERE w.workspace_id = ?1 {WORKSPACE_GROUP}");
        let mut stmt = self.conn.prepare(&sql)?;
        stmt.query_row([workspace_id], workspace_from_row)
            .optional()
    }

    /// `POST /api/workspaces`.
    ///
    /// The schema runs on the raw text and the route then strips both fields, so
    /// `"  "` passes the length check and stores `""` — the same row the source
    /// writes.
    pub fn create_workspace(
        &self,
        input: WorkspaceInput,
    ) -> Result<Workspace, WorkspaceWriteError> {
        check_length("name", &input.name, MAX_WORKSPACE_NAME_CHARS)?;
        check_length("root_path", &input.root_path, MAX_WORKSPACE_ROOT_CHARS)?;
        if root_path_taken(&self.conn, &input.root_path, None)? {
            return Err(WorkspaceWriteError::DuplicateRoot);
        }
        let workspace_id = uuid::Uuid::new_v4().to_string();
        let now = stamp_now();
        self.conn.execute(
            "INSERT INTO workspaces (workspace_id, name, root_path, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?4)",
            rusqlite::params![workspace_id, input.name.trim(), input.root_path.trim(), now],
        )?;
        Ok(self
            .get_workspace(&workspace_id)?
            .expect("the row was just inserted"))
    }

    /// `PUT /api/workspaces/{workspace_id}`.
    ///
    /// The schema runs before the lookup: an unknown id with an over-long name is a
    /// 422, not a 404. `null` keeps the stored value; an empty string does not —
    /// the route strips it into the column.
    pub fn update_workspace(
        &self,
        workspace_id: &str,
        patch: WorkspacePatch,
    ) -> Result<Workspace, WorkspaceWriteError> {
        if let Some(name) = &patch.name {
            check_length("name", name, MAX_WORKSPACE_NAME_CHARS)?;
        }
        if let Some(root_path) = &patch.root_path {
            check_length("root_path", root_path, MAX_WORKSPACE_ROOT_CHARS)?;
        }
        let current = self
            .get_workspace(workspace_id)?
            .ok_or_else(|| WorkspaceWriteError::NotFound("Workspace not found.".to_string()))?;
        let name = patch
            .name
            .as_deref()
            .map(str::trim)
            .unwrap_or(&current.name);
        let root_path = patch
            .root_path
            .as_deref()
            .map(str::trim)
            .unwrap_or(&current.root_path);
        if patch.root_path.is_some() && root_path_taken(&self.conn, root_path, Some(workspace_id))?
        {
            return Err(WorkspaceWriteError::DuplicateRoot);
        }
        self.conn.execute(
            "UPDATE workspaces SET name = ?1, root_path = ?2, updated_at = ?3
             WHERE workspace_id = ?4",
            rusqlite::params![name, root_path, stamp_now(), workspace_id],
        )?;
        Ok(self
            .get_workspace(workspace_id)?
            .expect("the row was just updated"))
    }

    /// `DELETE /api/workspaces/{workspace_id}`.
    ///
    /// Three statements in one commit, in the source's order: unbind the sessions,
    /// drop the project's task board (`workspace:<id>`), then the row. The commit
    /// happens before the row count is inspected, so an unknown id still unbound
    /// whatever pointed at it and is answered 404 afterwards.
    pub fn delete_workspace(&self, workspace_id: &str) -> Result<(), WorkspaceWriteError> {
        let transaction = self.conn.unchecked_transaction()?;
        transaction.execute(
            "UPDATE sessions SET workspace_id = NULL WHERE workspace_id = ?1",
            [workspace_id],
        )?;
        transaction.execute(
            "DELETE FROM board_tasks WHERE board_id = ?1",
            [format!("workspace:{workspace_id}")],
        )?;
        let deleted = transaction.execute(
            "DELETE FROM workspaces WHERE workspace_id = ?1",
            [workspace_id],
        )?;
        transaction.commit()?;
        if deleted == 0 {
            return Err(WorkspaceWriteError::NotFound(
                "Workspace not found.".to_string(),
            ));
        }
        Ok(())
    }
}
