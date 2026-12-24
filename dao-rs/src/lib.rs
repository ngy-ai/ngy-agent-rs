//! Read-only port of the `dao/` reads the overview page needs.
//!
//! The Python store is one SQLite file behind eleven mixins that share a
//! connection and a lock (`dao/store.py`). Rust has no mixins, so this is one
//! struct with one connection and a module per concern.
//!
//! Only reads live here. The web admin's overview page fires no requests of its
//! own — it renders what the shell already loaded — so its data surface is the
//! session list with its previews, the workspaces, the agents, the provider and
//! model lists, the MCP marketplace and the tool catalog, which is code rather
//! than rows (`catalog::TOOLS`).
//!
//! Timestamps stay `String` on purpose. The source parses `TEXT` into `datetime`
//! and pydantic re-serialises it, which normalises a space separator to `T` but
//! otherwise returns the stored text; carrying the string means the port cannot
//! disagree with the database about a value it never had to interpret.

use rusqlite::{Connection, OpenFlags, Row};
use serde::Serialize;
use std::path::{Path, PathBuf};

mod agents;
mod board;
mod catalog;
mod console;
mod events;
mod legacy_policy_import;
mod llm;
mod mcp;
mod memories;
mod policies;
mod schedules;
mod schema;
mod session_write;
mod settings;
mod skills;
mod task_detail;
mod tasks;
mod todos;
mod translations;
mod web_settings;
mod workspaces;

pub use tasks::{NewEvent, StoredEvent, TaskCreate, TaskFinish, UnfinishedTask};

pub use legacy_policy_import::LegacyPolicyImportPlan;
pub use policies::DenyMatch;
pub use policy_rs::file_access::FileAccessConfig;
pub use schema::{BUILTIN_AGENTS, BuiltinAgent};

pub use agents::{
    Agent, AgentInput, AgentPatch, AgentWriteError, DEFAULT_MCP_TRANSPORT, LEGACY_MCP_PREFIX,
    LegacyMcp, MAX_AGENT_DESCRIPTION_CHARS, MAX_AGENT_ICON_CHARS, MAX_AGENT_NAME_CHARS,
    MAX_MCP_ID_CHARS, MAX_MCP_NAME_CHARS, MAX_MCP_TARGET_CHARS, MAX_MCP_TRANSPORT_CHARS, McpEntry,
    McpSelection, legacy_mcp_id, resolve_mcp_servers, split_mcp_servers,
};
pub use board::{
    BOARD_SESSION_PREFIX, BOARD_WORKSPACE_PREFIX, BoardTask, BoardTaskPatch, BoardTaskView,
};
pub use catalog::{TOOLS, ToolParam, ToolSpec, tool_count};
pub use console::{ContextUsage, ForkResult};
pub use events::{EventMeta, EventPage, EventPayload, event_payload};
pub use llm::{
    DEFAULT_OPENAI_BASE_URL, LlmWriteError, MAX_MODEL_NAME_CHARS, MAX_PROVIDER_BASE_URL_CHARS,
    MAX_PROVIDER_NAME_CHARS, Model, ModelInput, ModelPatch, PROVIDER_PROTOCOL_OPTIONS, Provider,
    ProviderInput, ProviderPatch, RPM_LIMIT_MAX, SUPPORTED_PROVIDERS, bucket_key,
    canonical_protocol, normalize_base_url, normalize_openai_base_url,
};
pub use mcp::{
    MAX_MCP_SERVER_DESCRIPTION_CHARS, MAX_MCP_SERVER_NAME_CHARS, MAX_MCP_SERVER_TARGET_CHARS,
    MAX_MCP_SERVER_TRANSPORT_CHARS, MCP_TRANSPORTS, McpServer, McpServerInput, McpServerPatch,
    McpWriteError,
};
pub use memories::{
    DEFAULT_MAX_PROMPT_CHARS, MAX_BODY_CHARS, MAX_DESCRIPTION_CHARS, MAX_MEMORIES, MAX_NAME_CHARS,
    MAX_PROMPT_CHARS, MEMORY_TYPES, Memory, MemoryConfig, MemoryInput, MemoryPatch, MemoryUpsert,
    MemoryWriteError, memory_slug, one_line,
};
pub use schedules::{
    DEFAULT_AGENT_ID, MAX_SCHEDULE_PROMPT_CHARS, ManualRunPlan, NewSchedule, PERMISSION_MODES,
    Patch, RUN_FAILED, RUN_IN_FLIGHT_ERROR, RUN_SKIPPED, RUN_STARTED, SCHEDULE_NAME_CHARS,
    Schedule, ScheduleInput, ScheduleInputError, SchedulePatch, ScheduleRun, ScheduleRunCreate,
    TRIGGER_CRON, TRIGGER_MANUAL,
};
pub use session_write::{MAX_SESSION_NAME_CHARS, SessionWriteError};
pub use settings::{
    AgentsMdConfig, ConfigWriteError, DEFAULT_AGENTS_MD_MAX_BYTES, DEFAULT_MAX_STEPS,
    DEFAULT_PERMISSION_MODE, DEFAULT_RETENTION_DAYS, MAX_AGENTS_MD_MAX_BYTES, MAX_STEPS_LIMIT,
    MIN_AGENTS_MD_MAX_BYTES, MaxStepsConfig, PermissionModeConfig, RetentionConfig,
    TranslationConfig, normalize_mode, parse_int_input,
};
pub use skills::{
    MAX_SKILL_ROOT_CHARS, SkillRoot, SkillRootsError, normalize_roots as normalize_skill_roots,
};
pub use task_detail::{TaskUsage, elapsed_ms, elapsed_since_now};
pub use translations::Translation;
pub use web_settings::{
    DEFAULT_FETCH_PROVIDER, DEFAULT_SEARCH_PROVIDER, FETCH_PROVIDERS, ProviderSpec,
    SEARCH_PROVIDERS, WEB_FETCH_CONFIG_KEY, WEB_SEARCH_CONFIG_KEY, WebBackendConfig, WebEnv,
    canonical_provider, provider_spec,
};
pub use workspaces::{
    MAX_WORKSPACE_NAME_CHARS, MAX_WORKSPACE_ROOT_CHARS, Workspace, WorkspaceInput, WorkspacePatch,
    WorkspaceWriteError,
};

/// `sqlite3`'s in-memory names are not files a caller can take a folder from.
fn file_path(path: &Path) -> Option<PathBuf> {
    let text = path.to_string_lossy();
    if text.is_empty() || text == ":memory:" {
        None
    } else {
        Some(path.to_path_buf())
    }
}

pub struct Store {
    conn: Connection,
    /// Where the database file lives; `None` for in-memory stores (and dumps).
    /// `skill_create` derives its default skill root from the database's folder,
    /// the same way the Python app derives it from `ROOT_DIR`.
    path: Option<PathBuf>,
}

/// One conversation, from `SessionEntity` (`dao/sessions.py`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Session {
    pub session_id: String,
    pub name: String,
    pub workspace_id: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub task_count: i64,
}

/// One turn, from the list query of `TaskEntity` (`dao/tasks.py`). Fields the list
/// does not select (`events`, `resume_count`) are not carried.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Task {
    pub task_id: String,
    pub query: String,
    pub name: String,
    pub status: String,
    pub provider: String,
    pub created_at: String,
    pub updated_at: String,
    pub session_id: Option<String>,
    pub model_id: Option<String>,
    pub agent_id: String,
    pub model_name: Option<String>,
    pub result: String,
    pub event_count: i64,
}

impl Store {
    /// Replay a recorded SQL dump (a fixture snapshot) into an in-memory database.
    ///
    /// `iterdump` writes tables alphabetically, so a child table can precede the
    /// parent its foreign key names; SQLite only accepts that forward reference while
    /// foreign-key enforcement is off (the default of Python's `sqlite3.connect`).
    pub fn from_dump(dump: &str) -> rusqlite::Result<Self> {
        let conn = Connection::open_in_memory()?;
        conn.execute_batch("PRAGMA foreign_keys=OFF;")?;
        conn.execute_batch(dump)?;
        Ok(Self { conn, path: None })
    }

    /// Open for writing. Used by tests that build their own database.
    pub fn open(path: impl AsRef<Path>) -> rusqlite::Result<Self> {
        let path = path.as_ref();
        let conn = Connection::open(path)?;
        // Python's `sqlite3.connect` waits up to 5 s on a locked database by
        // default; the executor thread and the window share one file, so a write
        // from either side must wait for the other instead of failing outright.
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        Ok(Self {
            conn,
            path: file_path(path),
        })
    }

    /// Open the production database the way the desktop app will: read-only, so a
    /// port that is not finished cannot damage the file the Python server owns.
    pub fn open_read_only(path: impl AsRef<Path>) -> rusqlite::Result<Self> {
        let path = path.as_ref();
        let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        // Event-log searches open a second, read-only connection while the
        // window's writer may be committing a running task's events. Wait for
        // the writer like the main connection does instead of failing the
        // search with "database is locked".
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        Ok(Self {
            conn,
            path: file_path(path),
        })
    }

    /// The database file this store was opened from, or `None` for an in-memory
    /// database (`:memory:` and dumps).
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// SQLite's per-connection change counter (`PRAGMA data_version`): it moves
    /// when another connection commits, and stays put for this connection's own
    /// writes. The window uses it to notice a second process writing the same
    /// database without polling the event table row by row.
    pub fn data_version(&self) -> rusqlite::Result<i64> {
        self.conn
            .query_row("PRAGMA data_version", [], |row| row.get(0))
    }

    /// Write a consistent copy of the database to `target`, which must not exist.
    ///
    /// `VACUUM INTO` rather than a file copy: it goes through SQLite, so pages still
    /// sitting in a WAL are included, and a half-written page cannot be. The window
    /// calls this once, before the first write it might make.
    pub fn backup_to(&self, target: impl AsRef<Path>) -> rusqlite::Result<()> {
        self.conn.execute(
            "VACUUM INTO ?1",
            [target.as_ref().to_string_lossy().to_string()],
        )?;
        Ok(())
    }

    pub fn list_sessions(&self) -> rusqlite::Result<Vec<Session>> {
        let mut stmt = self.conn.prepare(
            "SELECT s.session_id, s.name, s.workspace_id, s.created_at, s.updated_at,
                    COUNT(t.task_id) AS task_count
             FROM sessions s
             LEFT JOIN tasks t ON t.session_id = s.session_id
             GROUP BY s.session_id, s.name, s.workspace_id, s.created_at, s.updated_at
             ORDER BY s.created_at ASC",
        )?;
        let rows = stmt.query_map([], session_from_row)?;
        rows.collect()
    }

    /// `session_id = None` returns every task; the source takes the same `None`
    /// (`dao/tasks.py`, `list_tasks`).
    pub fn list_tasks(&self, session_id: Option<&str>) -> rusqlite::Result<Vec<Task>> {
        const SELECT: &str =
            "SELECT t.task_id, t.query, t.name, t.status, t.provider, t.created_at,
                           t.updated_at, t.session_id, t.model_id, t.agent_id, m.name AS model_name,
                           t.result, COUNT(e.event_id) AS event_count
                    FROM tasks t
                    LEFT JOIN events e ON t.task_id = e.task_id
                    LEFT JOIN models m ON m.model_id = t.model_id";
        const GROUP: &str =
            "GROUP BY t.task_id, t.query, t.name, t.status, t.provider, t.created_at,
                             t.updated_at, t.session_id, t.model_id, t.agent_id, m.name, t.result
                     ORDER BY t.created_at ASC, t.task_id ASC";

        match session_id {
            Some(id) => {
                let sql = format!("{SELECT} WHERE t.session_id = ?1 {GROUP}");
                let mut stmt = self.conn.prepare(&sql)?;
                let rows = stmt.query_map([id], task_from_row)?;
                rows.collect()
            }
            None => {
                let sql = format!("{SELECT} {GROUP}");
                let mut stmt = self.conn.prepare(&sql)?;
                let rows = stmt.query_map([], task_from_row)?;
                rows.collect()
            }
        }
    }
}

fn session_from_row(row: &Row<'_>) -> rusqlite::Result<Session> {
    Ok(Session {
        session_id: row.get(0)?,
        name: row.get(1)?,
        workspace_id: row.get(2)?,
        created_at: row.get(3)?,
        updated_at: row.get(4)?,
        task_count: row.get(5)?,
    })
}

pub(crate) fn task_from_row(row: &Row<'_>) -> rusqlite::Result<Task> {
    Ok(Task {
        task_id: row.get(0)?,
        query: row.get(1)?,
        name: row.get(2)?,
        // The source orders the select `status, provider` and the entity
        // `provider, status`, so the indexes below follow the select list.
        status: row.get(3)?,
        provider: row.get(4)?,
        created_at: row.get(5)?,
        updated_at: row.get(6)?,
        session_id: row.get(7)?,
        model_id: row.get(8)?,
        agent_id: row.get(9)?,
        model_name: row.get(10)?,
        // `result` is nullable in the schema and the source reads it as `or ""`.
        result: row.get::<_, Option<String>>(11)?.unwrap_or_default(),
        event_count: row.get(12)?,
    })
}

/// Python `bool(value)` for the shapes a JSON row can hold. `null` is falsy there,
/// and `false` is not the only falsy value a hand-edited row can contain.
///
/// Two readers share it: the memory switches (`memories.rs`) and the skill roots'
/// `is_default` flag (`skills.rs`). Both read JSON written by pydantic, which is
/// why the type is inferred rather than declared.
pub(crate) fn truthy(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::Null => false,
        serde_json::Value::Bool(flag) => *flag,
        serde_json::Value::Number(number) => number.as_f64().is_some_and(|value| value != 0.0),
        serde_json::Value::String(text) => !text.is_empty(),
        serde_json::Value::Array(items) => !items.is_empty(),
        serde_json::Value::Object(map) => !map.is_empty(),
    }
}

/// One string the way Python's `json.dumps` writes it with `ensure_ascii=True`.
///
/// Two columns are compared byte for byte against what the server wrote — the
/// `skills_roots` row (ADR-033) and an agent's three JSON columns (ADR-036) — so the
/// escaping has to be Python's, not `serde_json`'s: every character at or above 0x7f
/// becomes `\uXXXX`, surrogate pairs included, and `\b \f \n \r \t` get their short
/// forms.
pub(crate) fn python_json_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || (c as u32) >= 0x7f => {
                let mut buffer = [0u16; 2];
                for unit in c.encode_utf16(&mut buffer) {
                    out.push_str(&format!("\\u{unit:04x}"));
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A write's clock, in the format the source's `datetime.now(UTC).isoformat()`
/// writes (microseconds, `+00:00`).
///
/// Shared rather than duplicated: two copies that disagreed by a digit would make a
/// `created_at` written by one path and compared by the other look like a different
/// row, and nothing on screen would say why.
pub(crate) fn stamp_now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Micros, false)
}
#[cfg(test)]
mod tests;
