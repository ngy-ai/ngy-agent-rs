//! Schema creation and startup migrations, from `dao/schema.py`,
//! `dao/llm.py::ensure_schema`, `dao/mcp.py::_init_schema` and
//! `agent/modes.py::MODE_CONFIGS`.
//!
//! The Python store builds the whole schema inside `_init_schema` on connect:
//! create every table, backfill columns an older database lacks, split the
//! legacy `models` table into providers + models, open a default session for
//! orphan tasks, and seed the three built-in agents. The desktop app has no
//! Python server to prepare a fresh file, so `Store::init_schema` is what makes
//! an empty database usable and an old one migratable.
//!
//! The order below follows the source step for step: `_ensure_session_columns`
//! has to run before `idx_sessions_workspace_id` is created, and
//! `llm.ensure_schema` runs after the base tables so a legacy `models` table is
//! still intact when it is read.

use std::collections::{HashMap, HashSet};

use rusqlite::{OptionalExtension, params};
use uuid::Uuid;

use crate::{Store, canonical_protocol, python_json_string, stamp_now};

/// `_init_schema`'s base tables, in creation order.
const BASE_TABLES: &str = "
    CREATE TABLE IF NOT EXISTS sessions (
        session_id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL
    );
    CREATE TABLE IF NOT EXISTS workspaces (
        workspace_id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        root_path TEXT NOT NULL,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL
    );
    CREATE TABLE IF NOT EXISTS agents (
        agent_id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        icon TEXT NOT NULL DEFAULT '',
        description TEXT NOT NULL DEFAULT '',
        system_prompt TEXT NOT NULL DEFAULT '',
        tool_names TEXT,
        skill_names TEXT NOT NULL DEFAULT '[]',
        mcp_servers TEXT NOT NULL DEFAULT '[]',
        is_builtin INTEGER NOT NULL DEFAULT 0,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL
    );
    CREATE TABLE IF NOT EXISTS tasks (
        task_id TEXT PRIMARY KEY,
        query TEXT NOT NULL,
        name TEXT NOT NULL DEFAULT '',
        provider TEXT NOT NULL,
        status TEXT NOT NULL,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL,
        session_id TEXT,
        model_id TEXT,
        agent_id TEXT NOT NULL DEFAULT 'build',
        resume_count INTEGER NOT NULL DEFAULT 0
    );
    CREATE TABLE IF NOT EXISTS events (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        event_id TEXT UNIQUE NOT NULL,
        task_id TEXT NOT NULL REFERENCES tasks(task_id) ON DELETE CASCADE,
        timestamp TEXT NOT NULL,
        category TEXT NOT NULL,
        title TEXT NOT NULL,
        source TEXT NOT NULL,
        data TEXT NOT NULL,
        collapsed INTEGER NOT NULL DEFAULT 1
    );
    CREATE TABLE IF NOT EXISTS event_translations (
        event_id TEXT NOT NULL REFERENCES events(event_id) ON DELETE CASCADE,
        locale TEXT NOT NULL,
        text TEXT NOT NULL,
        model_id TEXT NOT NULL DEFAULT '',
        created_at TEXT NOT NULL,
        PRIMARY KEY (event_id, locale)
    );
    CREATE TABLE IF NOT EXISTS settings (
        key TEXT PRIMARY KEY,
        value TEXT NOT NULL,
        updated_at TEXT NOT NULL
    );
    CREATE TABLE IF NOT EXISTS session_todos (
        session_id TEXT PRIMARY KEY,
        items TEXT NOT NULL,
        task_id TEXT NOT NULL DEFAULT '',
        updated_at TEXT NOT NULL
    );
    CREATE TABLE IF NOT EXISTS board_tasks (
        board_id TEXT NOT NULL,
        task_id TEXT NOT NULL,
        subject TEXT NOT NULL,
        description TEXT NOT NULL DEFAULT '',
        status TEXT NOT NULL,
        owner TEXT,
        blocked_by TEXT NOT NULL DEFAULT '[]',
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL,
        PRIMARY KEY (board_id, task_id)
    );
    CREATE TABLE IF NOT EXISTS memories (
        memory_id TEXT PRIMARY KEY,
        name TEXT NOT NULL UNIQUE,
        type TEXT NOT NULL,
        description TEXT NOT NULL,
        body TEXT NOT NULL,
        source_task_id TEXT NOT NULL DEFAULT '',
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL
    );
";

/// The scheduled-task tables, created after the column backfills in the source.
const SCHEDULE_TABLES: &str = "
    CREATE TABLE IF NOT EXISTS schedules (
        schedule_id TEXT PRIMARY KEY,
        name TEXT NOT NULL DEFAULT '',
        cron TEXT NOT NULL,
        prompt TEXT NOT NULL,
        agent_id TEXT NOT NULL DEFAULT 'build',
        model_id TEXT,
        workspace_id TEXT,
        permission_mode TEXT NOT NULL DEFAULT '',
        enabled INTEGER NOT NULL DEFAULT 1,
        recurring INTEGER NOT NULL DEFAULT 1,
        last_fired TEXT,
        last_run_at TEXT,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL
    );
    CREATE TABLE IF NOT EXISTS schedule_runs (
        run_id TEXT PRIMARY KEY,
        schedule_id TEXT NOT NULL,
        trigger TEXT NOT NULL,
        session_id TEXT NOT NULL DEFAULT '',
        task_id TEXT NOT NULL DEFAULT '',
        status TEXT NOT NULL,
        error TEXT NOT NULL DEFAULT '',
        created_at TEXT NOT NULL
    );
";

/// The six indexes `_init_schema` creates after every column exists.
const INDEXES: &str = "
    CREATE INDEX IF NOT EXISTS idx_events_task_id_id ON events(task_id, id);
    CREATE INDEX IF NOT EXISTS idx_tasks_created_at ON tasks(created_at);
    CREATE INDEX IF NOT EXISTS idx_tasks_session_id ON tasks(session_id);
    CREATE INDEX IF NOT EXISTS idx_sessions_workspace_id ON sessions(workspace_id);
    CREATE INDEX IF NOT EXISTS idx_schedule_runs_schedule
        ON schedule_runs(schedule_id, created_at);
    CREATE INDEX IF NOT EXISTS idx_schedule_runs_task ON schedule_runs(task_id);
";

/// `PROVIDERS_TABLE` in `dao/llm.py`.
const PROVIDERS_TABLE: &str = "
    CREATE TABLE IF NOT EXISTS providers (
        provider_id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        protocol TEXT NOT NULL,
        base_url TEXT NOT NULL DEFAULT '',
        api_key TEXT NOT NULL DEFAULT '',
        rpm_limit INTEGER NOT NULL DEFAULT 0,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL
    );
";

/// `MODELS_TABLE` in `dao/llm.py`.
const MODELS_TABLE: &str = "
    CREATE TABLE IF NOT EXISTS models (
        model_id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        provider_id TEXT NOT NULL,
        supports_tool_calls INTEGER NOT NULL DEFAULT 1,
        supports_image_input INTEGER NOT NULL DEFAULT 0,
        thinking_mode INTEGER NOT NULL DEFAULT 0,
        max_input_tokens INTEGER NOT NULL DEFAULT 0,
        max_output_tokens INTEGER NOT NULL DEFAULT 0,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL
    );
";

/// `_SqliteMcpServerStore._init_schema` in `dao/mcp.py`.
const MCP_SERVERS_TABLE: &str = "
    CREATE TABLE IF NOT EXISTS mcp_servers (
        mcp_id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        description TEXT NOT NULL DEFAULT '',
        transport TEXT NOT NULL DEFAULT 'stdio',
        target TEXT NOT NULL DEFAULT '',
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL
    );
";

/// One of the three built-in agents seeded by `_seed_default_agents`.
pub struct BuiltinAgent {
    pub agent_id: &'static str,
    pub label: &'static str,
    pub icon: &'static str,
    pub description: &'static str,
    pub system_prompt: &'static str,
    /// `None` means "every registered tool" (stored as SQL `NULL`).
    pub tool_names: Option<&'static [&'static str]>,
    pub skills: &'static [&'static str],
}

/// `MODE_CONFIGS` from `agent/modes.py`, in insertion order.
pub const BUILTIN_AGENTS: [BuiltinAgent; 3] = [
    BuiltinAgent {
        agent_id: "build",
        label: "Build",
        icon: "wrench",
        description: "Implement solutions end-to-end using all available tools.",
        system_prompt: "You are a Build agent operating in a ReAct loop. Your job is to implement the user's request end-to-end: reason about the goal, use the available tools to gather information and perform actions, observe the results, and continue until the task is complete. When done, summarize what you built and the outcome.",
        tool_names: None,
        skills: &["step_by_step", "self_reflect"],
    },
    BuiltinAgent {
        agent_id: "ask",
        label: "Ask",
        icon: "message",
        description: "Answer questions clearly using read-only tools when helpful.",
        system_prompt: "You are an Ask agent. Answer the user's question clearly and accurately. You may use read-only tools (such as the code interpreter) to verify facts, but do not perform side-effecting actions. If the question is ambiguous, state your assumptions before answering.",
        tool_names: Some(&[
            "code_interpreter",
            "glob",
            "grep",
            "read_file",
            "web_fetch",
            "web_browser",
            "web_search",
            "memory_search",
            "ask_user_question",
        ]),
        skills: &["cite_sources"],
    },
    BuiltinAgent {
        agent_id: "plan",
        label: "Plan",
        icon: "clipboard",
        description: "Produce a concrete plan without performing actions.",
        system_prompt: "You are a Plan agent. Do NOT execute the task. Instead, produce a concrete, ordered plan that another agent could follow: goals, milestones, required tools or information, risks, and acceptance criteria. Reason carefully and avoid calling tools that change state.",
        tool_names: Some(&[]),
        skills: &["step_by_step"],
    },
];

fn column_names(store: &Store, table: &str) -> rusqlite::Result<HashSet<String>> {
    let mut stmt = store.conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let rows = stmt.query_map([], |row| row.get::<_, String>(1))?;
    let mut names = HashSet::new();
    for name in rows {
        names.insert(name?);
    }
    Ok(names)
}

fn string_list_json(items: &[&str]) -> String {
    let encoded: Vec<String> = items.iter().map(|item| python_json_string(item)).collect();
    format!("[{}]", encoded.join(", "))
}

/// A readable name for a provider row created by the legacy migration
/// (`_legacy_provider_name`).
fn legacy_provider_name(protocol: &str, base_url: &str) -> String {
    if base_url.is_empty() {
        protocol.to_string()
    } else {
        format!("{protocol} · {base_url}")
    }
}

impl Store {
    /// `_init_schema`: create every table, migrate older databases, open the
    /// default session and seed the built-in agents.
    ///
    /// Idempotent: running it on a prepared database changes nothing.
    pub fn init_schema(&self) -> rusqlite::Result<()> {
        self.conn.execute_batch("PRAGMA foreign_keys = ON;")?;
        self.conn.execute_batch(BASE_TABLES)?;
        self.ensure_task_columns()?;
        self.ensure_session_columns()?;
        self.ensure_agent_columns()?;
        self.conn.execute_batch(SCHEDULE_TABLES)?;
        self.ensure_schedule_columns()?;
        self.conn.execute_batch(INDEXES)?;
        self.ensure_llm_schema()?;
        self.conn.execute_batch(MCP_SERVERS_TABLE)?;
        self.ensure_policy_tables()?;
        let default_session_id = self.ensure_default_session()?;
        self.assign_orphan_tasks(&default_session_id)?;
        self.seed_default_agents()
    }

    /// `_ensure_task_columns`: add the columns older `tasks` tables lack; a
    /// legacy `mode` column is renamed in place so its values survive.
    fn ensure_task_columns(&self) -> rusqlite::Result<()> {
        let existing = column_names(self, "tasks")?;
        if !existing.contains("session_id") {
            self.conn
                .execute_batch("ALTER TABLE tasks ADD COLUMN session_id TEXT;")?;
        }
        if !existing.contains("model_id") {
            self.conn
                .execute_batch("ALTER TABLE tasks ADD COLUMN model_id TEXT;")?;
        }
        if !existing.contains("agent_id") {
            if existing.contains("mode") {
                self.conn
                    .execute_batch("ALTER TABLE tasks RENAME COLUMN mode TO agent_id;")?;
            } else {
                self.conn.execute_batch(
                    "ALTER TABLE tasks ADD COLUMN agent_id TEXT NOT NULL DEFAULT 'build';",
                )?;
            }
        }
        if !existing.contains("result") {
            self.conn
                .execute_batch("ALTER TABLE tasks ADD COLUMN result TEXT;")?;
        }
        if !existing.contains("name") {
            self.conn
                .execute_batch("ALTER TABLE tasks ADD COLUMN name TEXT NOT NULL DEFAULT '';")?;
        }
        if !existing.contains("resume_count") {
            self.conn.execute_batch(
                "ALTER TABLE tasks ADD COLUMN resume_count INTEGER NOT NULL DEFAULT 0;",
            )?;
        }
        Ok(())
    }

    fn ensure_session_columns(&self) -> rusqlite::Result<()> {
        if !column_names(self, "sessions")?.contains("workspace_id") {
            self.conn
                .execute_batch("ALTER TABLE sessions ADD COLUMN workspace_id TEXT;")?;
        }
        Ok(())
    }

    fn ensure_agent_columns(&self) -> rusqlite::Result<()> {
        if !column_names(self, "agents")?.contains("icon") {
            self.conn
                .execute_batch("ALTER TABLE agents ADD COLUMN icon TEXT NOT NULL DEFAULT '';")?;
        }
        Ok(())
    }

    fn ensure_schedule_columns(&self) -> rusqlite::Result<()> {
        if !column_names(self, "schedules")?.contains("permission_mode") {
            self.conn.execute_batch(
                "ALTER TABLE schedules ADD COLUMN permission_mode TEXT NOT NULL DEFAULT '';",
            )?;
        }
        Ok(())
    }

    /// `LlmStore.ensure_schema`: create the provider table, then either create
    /// `models` or split a legacy table that stored endpoints on each model.
    fn ensure_llm_schema(&self) -> rusqlite::Result<()> {
        self.conn.execute_batch(PROVIDERS_TABLE)?;
        let existing = column_names(self, "models")?;
        if !existing.is_empty() && !existing.contains("provider_id") {
            self.migrate_endpoints_onto_providers()?;
        } else {
            self.conn.execute_batch(MODELS_TABLE)?;
        }
        Ok(())
    }

    /// `_migrate_endpoints_onto_providers`: one provider per distinct
    /// `(protocol, base_url, api_key)` triple, in first-seen order.
    fn migrate_endpoints_onto_providers(&self) -> rusqlite::Result<()> {
        let mut stmt = self.conn.prepare(
            "SELECT model_id, name, provider, base_url, api_key,
                    supports_tool_calls, supports_image_input, thinking_mode,
                    max_input_tokens, max_output_tokens, created_at, updated_at
             FROM models ORDER BY created_at ASC",
        )?;
        let rows = stmt
            .query_map([], |row| {
                Ok(LegacyModel {
                    model_id: row.get(0)?,
                    name: row.get(1)?,
                    provider: row.get(2)?,
                    base_url: row.get(3)?,
                    api_key: row.get(4)?,
                    supports_tool_calls: row.get(5)?,
                    supports_image_input: row.get(6)?,
                    thinking_mode: row.get(7)?,
                    max_input_tokens: row.get(8)?,
                    max_output_tokens: row.get(9)?,
                    created_at: row.get(10)?,
                    updated_at: row.get(11)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        drop(stmt);

        let now = stamp_now();
        let mut provider_ids: HashMap<(String, String, String), String> = HashMap::new();
        for model in &rows {
            let triple = (
                canonical_protocol(model.provider.as_deref().unwrap_or("")),
                model.base_url.clone().unwrap_or_default(),
                model.api_key.clone().unwrap_or_default(),
            );
            if provider_ids.contains_key(&triple) {
                continue;
            }
            let provider_id = Uuid::new_v4().to_string();
            let name = legacy_provider_name(&triple.0, &triple.1);
            self.conn.execute(
                "INSERT INTO providers (
                    provider_id, name, protocol, base_url, api_key, rpm_limit,
                    created_at, updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, 0, ?6, ?6)",
                params![provider_id, name, triple.0, triple.1, triple.2, now],
            )?;
            provider_ids.insert(triple, provider_id);
        }

        self.conn
            .execute_batch("ALTER TABLE models RENAME TO models_legacy;")?;
        self.conn.execute_batch(MODELS_TABLE)?;
        for model in &rows {
            let triple = (
                canonical_protocol(model.provider.as_deref().unwrap_or("")),
                model.base_url.clone().unwrap_or_default(),
                model.api_key.clone().unwrap_or_default(),
            );
            let provider_id = provider_ids
                .get(&triple)
                .expect("provider was created for every triple");
            self.conn.execute(
                "INSERT INTO models (
                    model_id, name, provider_id, supports_tool_calls,
                    supports_image_input, thinking_mode, max_input_tokens,
                    max_output_tokens, created_at, updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    model.model_id,
                    model.name,
                    provider_id,
                    if model.supports_tool_calls.unwrap_or(0) != 0 {
                        1
                    } else {
                        0
                    },
                    if model.supports_image_input.unwrap_or(0) != 0 {
                        1
                    } else {
                        0
                    },
                    if model.thinking_mode.unwrap_or(0) != 0 {
                        1
                    } else {
                        0
                    },
                    model.max_input_tokens.unwrap_or(0),
                    model.max_output_tokens.unwrap_or(0),
                    model.created_at,
                    model.updated_at,
                ],
            )?;
        }
        self.conn.execute_batch("DROP TABLE models_legacy;")?;
        Ok(())
    }

    /// `_assign_orphan_tasks`: tasks without a session join the default one.
    fn assign_orphan_tasks(&self, session_id: &str) -> rusqlite::Result<usize> {
        self.conn.execute(
            "UPDATE tasks SET session_id = ?1
             WHERE session_id IS NULL OR session_id = ''",
            params![session_id],
        )
    }

    /// `_seed_default_agents`: insert the built-in agents, and backfill a
    /// missing icon on rows that predate the column.
    fn seed_default_agents(&self) -> rusqlite::Result<()> {
        let now = stamp_now();
        for agent in &BUILTIN_AGENTS {
            let existing: Option<Option<String>> = self
                .conn
                .query_row(
                    "SELECT icon FROM agents WHERE agent_id = ?1",
                    params![agent.agent_id],
                    |row| row.get::<_, Option<String>>(0),
                )
                .optional()?;
            if let Some(icon) = existing {
                let icon = icon.unwrap_or_default();
                if !agent.icon.is_empty() && icon.is_empty() {
                    self.conn.execute(
                        "UPDATE agents SET icon = ?1 WHERE agent_id = ?2",
                        params![agent.icon, agent.agent_id],
                    )?;
                }
                continue;
            }
            let tool_names = agent.tool_names.map(string_list_json);
            self.conn.execute(
                "INSERT INTO agents (
                    agent_id, name, icon, description, system_prompt,
                    tool_names, skill_names, mcp_servers, is_builtin,
                    created_at, updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 1, ?9, ?9)",
                params![
                    agent.agent_id,
                    agent.label,
                    agent.icon,
                    agent.description,
                    agent.system_prompt,
                    tool_names,
                    string_list_json(agent.skills),
                    "[]",
                    now,
                ],
            )?;
        }
        Ok(())
    }
}

/// One row of a legacy `models` table, before providers were split out.
struct LegacyModel {
    model_id: String,
    name: String,
    provider: Option<String>,
    base_url: Option<String>,
    api_key: Option<String>,
    supports_tool_calls: Option<i64>,
    supports_image_input: Option<i64>,
    thinking_mode: Option<i64>,
    max_input_tokens: Option<i64>,
    max_output_tokens: Option<i64>,
    created_at: String,
    updated_at: String,
}
