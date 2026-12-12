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
use std::path::Path;

mod agents;
mod catalog;
mod events;
mod llm;
mod mcp;
mod memories;
mod schedules;
mod settings;
mod skills;

pub use agents::{
    Agent, AgentInput, AgentPatch, AgentWriteError, DEFAULT_MCP_TRANSPORT, LEGACY_MCP_PREFIX,
    LegacyMcp, MAX_AGENT_DESCRIPTION_CHARS, MAX_AGENT_ICON_CHARS, MAX_AGENT_NAME_CHARS,
    MAX_MCP_ID_CHARS, MAX_MCP_NAME_CHARS, MAX_MCP_TARGET_CHARS, MAX_MCP_TRANSPORT_CHARS, McpEntry,
    McpSelection, legacy_mcp_id, resolve_mcp_servers, split_mcp_servers,
};
pub use catalog::{TOOLS, ToolParam, ToolSpec, tool_count};
pub use events::EventMeta;
pub use llm::{
    LlmWriteError, MAX_MODEL_NAME_CHARS, MAX_PROVIDER_BASE_URL_CHARS, MAX_PROVIDER_NAME_CHARS,
    Model, ModelInput, ModelPatch, PROVIDER_PROTOCOL_OPTIONS, Provider, ProviderInput,
    ProviderPatch, RPM_LIMIT_MAX, SUPPORTED_PROVIDERS, bucket_key, canonical_protocol,
};
pub use mcp::{
    MCP_TRANSPORTS, MAX_MCP_SERVER_DESCRIPTION_CHARS, MAX_MCP_SERVER_NAME_CHARS,
    MAX_MCP_SERVER_TARGET_CHARS, MAX_MCP_SERVER_TRANSPORT_CHARS, McpServer, McpServerInput,
    McpServerPatch, McpWriteError,
};
pub use memories::{
    DEFAULT_MAX_PROMPT_CHARS, MAX_BODY_CHARS, MAX_DESCRIPTION_CHARS, MAX_MEMORIES, MAX_NAME_CHARS,
    MAX_PROMPT_CHARS, MEMORY_TYPES, Memory, MemoryConfig, MemoryInput, MemoryPatch,
    MemoryWriteError, memory_slug, one_line,
};
pub use schedules::{
    DEFAULT_AGENT_ID, MAX_SCHEDULE_PROMPT_CHARS, ManualRunPlan, NewSchedule, PERMISSION_MODES,
    Patch, Schedule, ScheduleInput, ScheduleInputError, SchedulePatch, ScheduleRun,
    SCHEDULE_NAME_CHARS,
};
pub use settings::{
    AgentsMdConfig, ConfigWriteError, DEFAULT_AGENTS_MD_MAX_BYTES, DEFAULT_FETCH_PROVIDER,
    DEFAULT_MAX_STEPS, DEFAULT_PERMISSION_MODE, DEFAULT_RETENTION_DAYS, DEFAULT_SEARCH_PROVIDER,
    FETCH_PROVIDERS, MaxStepsConfig, PermissionModeConfig, ProviderSpec, RetentionConfig,
    SEARCH_PROVIDERS, TranslationConfig, WebBackendConfig, WebEnv, canonical_provider,
    normalize_mode, parse_int_input, provider_spec,
};
pub use skills::{
    MAX_SKILL_ROOT_CHARS, SkillRoot, SkillRootsError, normalize_roots as normalize_skill_roots,
};

pub struct Store {
    conn: Connection,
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

/// One project folder, from `WorkspaceEntity` (`dao/sessions.py`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Workspace {
    pub workspace_id: String,
    pub name: String,
    pub root_path: String,
    pub created_at: String,
    pub updated_at: String,
    pub session_count: i64,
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
    /// Open for writing. Used by tests that build their own database.
    pub fn open(path: impl AsRef<Path>) -> rusqlite::Result<Self> {
        Ok(Self {
            conn: Connection::open(path)?,
        })
    }

    /// Open the production database the way the desktop app will: read-only, so a
    /// port that is not finished cannot damage the file the Python server owns.
    pub fn open_read_only(path: impl AsRef<Path>) -> rusqlite::Result<Self> {
        Ok(Self {
            conn: Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?,
        })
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

    pub fn list_workspaces(&self) -> rusqlite::Result<Vec<Workspace>> {
        let mut stmt = self.conn.prepare(
            "SELECT w.workspace_id, w.name, w.root_path, w.created_at, w.updated_at,
                    COUNT(s.session_id) AS session_count
             FROM workspaces w
             LEFT JOIN sessions s ON s.workspace_id = w.workspace_id
             GROUP BY w.workspace_id, w.name, w.root_path, w.created_at, w.updated_at
             ORDER BY w.created_at ASC",
        )?;
        let rows = stmt.query_map([], workspace_from_row)?;
        rows.collect()
    }

    /// `session_id = None` returns every task; the source takes the same `None`
    /// (`dao/tasks.py`, `list_tasks`).
    pub fn list_tasks(&self, session_id: Option<&str>) -> rusqlite::Result<Vec<Task>> {
        const SELECT: &str = "SELECT t.task_id, t.query, t.name, t.status, t.provider, t.created_at,
                           t.updated_at, t.session_id, t.model_id, t.agent_id, m.name AS model_name,
                           t.result, COUNT(e.event_id) AS event_count
                    FROM tasks t
                    LEFT JOIN events e ON t.task_id = e.task_id
                    LEFT JOIN models m ON m.model_id = t.model_id";
        const GROUP: &str = "GROUP BY t.task_id, t.query, t.name, t.status, t.provider, t.created_at,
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

fn task_from_row(row: &Row<'_>) -> rusqlite::Result<Task> {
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
mod overview_fixture {
    use super::*;
    use std::path::PathBuf;

    /// The production database: the fixture was dumped from a copy of it, so both
    /// sides describe the same file.
    fn database() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("ngy-py-agent")
            .join("monitor_tasks.db")
    }

    fn fixture() -> serde_json::Value {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures")
            .join("overview.json");
        let text = std::fs::read_to_string(path).expect("fixtures/overview.json is readable");
        serde_json::from_str(&text).expect("fixture is JSON")
    }

    /// The tool catalog lives in its own fixture: 32 descriptions would bury the
    /// row queries above, and it is not a query anyway.
    fn tool_fixture() -> serde_json::Value {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures")
            .join("tools.json");
        let text = std::fs::read_to_string(&path).expect("fixtures/tools.json is readable");
        serde_json::from_str(&text).expect("fixture is JSON")
    }

    /// `Object.keys(properties)` as node spells it. `serde_json`'s objects are sorted,
    /// so the order a schema declares its parameters in cannot be read back from
    /// `tools.json` — only from the script that ran the source expression.
    fn parameter_fixture() -> serde_json::Value {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures")
            .join("tool_parameters.json");
        let text =
            std::fs::read_to_string(&path).expect("fixtures/tool_parameters.json is readable");
        serde_json::from_str(&text).expect("fixture is JSON")
    }

    /// `None` when this checkout has no data file, so the suite still runs where the
    /// database is absent. The dump script is what produces both.
    fn store() -> Option<Store> {
        let path = database();
        if !path.is_file() {
            eprintln!("skipping: no database at {}", path.display());
            return None;
        }
        Some(Store::open_read_only(&path).expect("database opens read-only"))
    }

    fn to_json<T: Serialize + ?Sized>(value: &T) -> serde_json::Value {
        serde_json::to_value(value).expect("serialises")
    }

    #[test]
    fn sessions_match_the_python_store() {
        let Some(store) = store() else { return };
        let got = to_json(&store.list_sessions().expect("list_sessions"));
        assert_eq!(got, fixture()["sessions"]);
    }

    #[test]
    fn workspaces_match_the_python_store() {
        let Some(store) = store() else { return };
        let got = to_json(&store.list_workspaces().expect("list_workspaces"));
        assert_eq!(got, fixture()["workspaces"]);
    }

    #[test]
    fn every_task_matches_the_python_store() {
        let Some(store) = store() else { return };
        let got = to_json(&store.list_tasks(None).expect("list_tasks"));
        assert_eq!(got, fixture()["tasks_all"]);
    }

    #[test]
    fn tasks_by_session_match_the_python_store() {
        let Some(store) = store() else { return };
        let fixture = fixture();
        let by_session = fixture["tasks_by_session"].as_object().expect("a map");
        assert!(!by_session.is_empty(), "the fixture must carry sessions");
        for (session_id, expected) in by_session {
            let got = to_json(&store.list_tasks(Some(session_id)).expect("list_tasks"));
            assert_eq!(&got, expected, "session {session_id}");
        }
    }

    #[test]
    fn agents_match_the_python_store() {
        let Some(store) = store() else { return };
        let got = to_json(&store.list_agents().expect("list_agents"));
        assert_eq!(got, fixture()["agents"]);
    }

    #[test]
    fn providers_match_the_python_store() {
        let Some(store) = store() else { return };
        let got = to_json(&store.list_providers().expect("list_providers"));
        assert_eq!(got, fixture()["providers"]);
    }

    #[test]
    fn models_match_the_python_store() {
        let Some(store) = store() else { return };
        let got = to_json(&store.list_models().expect("list_models"));
        assert_eq!(got, fixture()["models"]);
    }

    #[test]
    fn mcp_servers_match_the_python_store() {
        let Some(store) = store() else { return };
        let got = to_json(&store.list_mcp_servers().expect("list_mcp_servers"));
        assert_eq!(got, fixture()["mcp_servers"]);
    }

    /// The catalog is not read from the database, so this is the only thing that
    /// can catch a tool added to the Python registry and forgotten here.
    /// The tools are built in code, not selected from a table, so the port can
    /// only carry a copy — and the copy is generated from this fixture. Comparing
    /// the whole table (text, gate, category, file, arity) is what keeps it from
    /// drifting into a plausible-looking invention.
    #[test]
    fn tool_catalog_matches_the_python_registry() {
        let expected = tool_fixture();
        let expected_tools = expected["tools"].as_array().expect("tools is an array");
        assert_eq!(expected_tools.len(), TOOLS.len(), "tool count");
        let parameters = parameter_fixture();
        let declared = |name: &str| {
            parameters["tools"]
                .as_array()
                .expect("tools")
                .iter()
                .find(|tool| tool["name"] == name)
                .map(|tool| tool["parameter_names"].clone())
                .unwrap_or_else(|| panic!("{name} is in tool_parameters.json"))
        };
        let mut parameter_total = 0;
        for (index, expected) in expected_tools.iter().enumerate() {
            let actual = &TOOLS[index];
            let name = expected["name"].as_str().expect("name");
            assert_eq!(actual.name, name, "tool {index}");
            assert_eq!(
                actual.description,
                expected["description_en"].as_str().expect("description_en"),
                "{name} description"
            );
            assert_eq!(
                actual.description_zh,
                expected["description_zh"].as_str().expect("description_zh"),
                "{name} description_zh"
            );
            assert_eq!(
                to_json(actual.agent_ids),
                expected["agent_ids"],
                "{name} agent_ids"
            );
            assert_eq!(
                actual.permission,
                expected["permission"].as_str().expect("permission"),
                "{name} permission"
            );
            assert_eq!(to_json(actual.scopes), expected["scopes"], "{name} scopes");
            assert_eq!(
                actual.category,
                expected["category"].as_str().expect("category"),
                "{name} category"
            );
            assert_eq!(
                actual.has_preview,
                expected["has_preview"].as_bool().expect("has_preview"),
                "{name} has_preview"
            );
            assert_eq!(
                actual.source,
                expected["source"].as_str().expect("source"),
                "{name} source"
            );
            assert_eq!(
                actual.parameter_count(),
                expected["parameter_count"].as_u64().expect("parameter_count") as usize,
                "{name} parameter_count"
            );
            // Every parameter name, in the order the schema declares them: the
            // blacklist form's picker offers exactly this list (ADR-047), so a name
            // lost or reordered here is a rule the form cannot write.
            let names: Vec<&str> = actual.params.iter().map(|param| param.name).collect();
            assert_eq!(to_json(&names), declared(name), "{name} parameters");
            parameter_total += actual.params.len();
        }
        assert_eq!(parameter_total, 115, "the registry's total parameter count");
    }

    /// Who may call a tool is a join, not a column: `tool_names == None` means
    /// every registered tool while `[]` means none. Checking the join against the
    /// store is what distinguishes those two.
    #[test]
    fn tool_agent_bindings_match_the_python_join() {
        let Some(store) = store() else { return };
        let agents = store.list_agents().expect("list_agents");
        let expected = tool_fixture();
        for expected in expected["tools"].as_array().expect("tools") {
            let name = expected["name"].as_str().expect("name");
            let tool = TOOLS
                .iter()
                .find(|tool| tool.name == name)
                .unwrap_or_else(|| panic!("{name} is in TOOLS"));
            let got: Vec<&str> = agents
                .iter()
                .filter(|agent| tool.enabled_by(agent))
                .map(|agent| agent.agent_id.as_str())
                .collect();
            assert_eq!(to_json(&got), expected["agent_ids"], "{name} agent_ids");
        }
    }

    /// What each argument *is* — its type, its required flag, its own description —
    /// plus the one schema the dialog prints verbatim instead of laying out.
    ///
    /// `tool_detail.json` is the page's `normalizeParameters` and its
    /// `JSON.stringify(parameters, null, 2)` run over the route's rows (ADR-048), so
    /// this compares the catalog to the page's normalization rather than to the raw
    /// schema: `ty` is that function's `" | "` join (and its `"any"` fallback), and
    /// `required` is membership in the schema's list, not a field of the property.
    #[test]
    fn tool_arguments_match_the_normalized_schema() {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures")
            .join("tool_detail.json");
        let text = std::fs::read_to_string(&path).expect("fixtures/tool_detail.json is readable");
        let fixture: serde_json::Value = serde_json::from_str(&text).expect("fixture is JSON");
        let cases = fixture["cases"].as_array().expect("cases");
        assert_eq!(cases.len(), TOOLS.len(), "tool count");
        let mut total = 0;
        let mut printed = Vec::new();
        for case in cases {
            let name = case["name"].as_str().expect("name");
            let tool = TOOLS
                .iter()
                .find(|tool| tool.name == name)
                .unwrap_or_else(|| panic!("{name} is in TOOLS"));
            let expected = case["params"].as_array().expect("params");
            assert_eq!(tool.params.len(), expected.len(), "{name} argument count");
            for (param, expected) in tool.params.iter().zip(expected) {
                assert_eq!(
                    param.name,
                    expected["name"].as_str().expect("name"),
                    "{name} argument name"
                );
                assert_eq!(
                    param.ty,
                    expected["type"].as_str().expect("type"),
                    "{name}.{} type",
                    param.name
                );
                assert_eq!(
                    param.required,
                    expected["required"].as_bool().expect("required"),
                    "{name}.{} required",
                    param.name
                );
                assert_eq!(
                    param.description,
                    expected["description"].as_str().expect("description"),
                    "{name}.{} description",
                    param.name
                );
            }
            total += tool.params.len();
            match (tool.empty_schema_json, case["empty_schema"].as_str()) {
                (None, None) => {}
                (Some(got), Some(expected)) => {
                    assert_eq!(got, expected, "{name} printed schema");
                    printed.push(name);
                }
                (got, expected) => panic!("{name}: catalog {got:?}, fixture {expected:?}"),
            }
        }
        assert_eq!(
            total,
            fixture["param_total"].as_u64().expect("param_total") as usize
        );
        assert_eq!(total, 115, "the registry's total argument count");
        assert_eq!(
            printed,
            vec!["task_list"],
            "the one schema the dialog prints raw"
        );
    }

    /// The logs live in their own fixture: 7,681 event lines are 2 MB of metadata
    /// and would bury the queries above.
    #[test]
    fn events_match_the_python_store() {
        let Some(store) = store() else { return };
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures")
            .join("events.json");
        let text = std::fs::read_to_string(path).expect("fixtures/events.json is readable");
        let fixture: serde_json::Value = serde_json::from_str(&text).expect("fixture is JSON");
        let by_task = fixture["events_by_task"].as_object().expect("a map");
        assert!(!by_task.is_empty(), "the fixture must carry tasks");
        for (task_id, expected) in by_task {
            let got = to_json(&store.list_events(task_id).expect("list_events"));
            assert_eq!(&got, expected, "task {task_id}");
        }
    }

    /// The library and its switches. `config` is judged against
    /// `_load_memory_config`, not against the settings row: the clamp (a stored 0
    /// reports 4000) exists only in that loader, so a port that read the row
    /// directly would look right and disagree with the prompt the agent builds.
    #[test]
    fn memories_match_the_python_store() {
        let Some(store) = store() else { return };
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures")
            .join("memories.json");
        let text = std::fs::read_to_string(path).expect("fixtures/memories.json is readable");
        let fixture: serde_json::Value = serde_json::from_str(&text).expect("fixture is JSON");
        let got = to_json(&store.list_memories().expect("list_memories"));
        assert_eq!(got, fixture["memories"]);
        let got = to_json(&store.memory_config().expect("memory_config"));
        assert_eq!(got, fixture["config"]);
    }
}

/// The scheduled-task page. Its fixture is not read from the production database:
/// that file has no schedules, so an empty list would agree with a port that
/// cannot read the tables at all. `fixtures/gen_schedules.py` builds a fresh
/// database with the real writes and records both the rows (as a SQL dump, so the
/// queries run against real tables) and what the real reads answered.
#[cfg(test)]
mod schedule_fixture {
    use super::*;
    use std::path::PathBuf;

    fn fixture() -> serde_json::Value {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures")
            .join("schedules.json");
        let text = std::fs::read_to_string(path).expect("fixtures/schedules.json is readable");
        serde_json::from_str(&text).expect("fixture is JSON")
    }

    /// A store over the fixture's rows. In memory: replaying a 10 KB dump is
    /// faster than creating and deleting a file per test, and the dump is complete
    /// (`iterdump` writes the schema too), so nothing else has to be set up.
    fn store() -> Store {
        let dump = fixture()["dump_sql"]
            .as_str()
            .expect("dump_sql is a string")
            .to_string();
        let conn = rusqlite::Connection::open_in_memory().expect("in-memory database");
        conn.execute_batch(&dump).expect("the fixture dump replays");
        Store { conn }
    }

    fn to_json<T: Serialize + ?Sized>(value: &T) -> serde_json::Value {
        serde_json::to_value(value).expect("serialises")
    }

    #[test]
    fn schedules_match_the_python_store() {
        let got = to_json(&store().list_schedules().expect("list_schedules"));
        assert_eq!(got, fixture()["schedules"]);
    }

    /// The history of every schedule, at the page's depth and at depth 1: the
    /// limit is what decides "the latest run" in `_schedule_response`, so both the
    /// ordering and the cap have to agree.
    #[test]
    fn schedule_runs_match_the_python_store() {
        let store = store();
        let fixture = fixture();
        let by_schedule = fixture["runs_by_schedule"].as_object().expect("a map");
        assert!(!by_schedule.is_empty(), "the fixture must carry schedules");
        for (schedule_id, expected) in by_schedule {
            let got = to_json(
                &store
                    .list_schedule_runs(schedule_id, 50)
                    .expect("list_schedule_runs"),
            );
            assert_eq!(&got, expected, "schedule {schedule_id}");
            let got = to_json(
                &store
                    .list_schedule_runs(schedule_id, 1)
                    .expect("list_schedule_runs"),
            );
            assert_eq!(
                &got,
                &fixture["runs_limit_one"][schedule_id],
                "schedule {schedule_id} limit 1"
            );
        }
    }

    /// The runs in flight. `running` is a task state, not a run state: a run row
    /// that says `started` is only "running now" while its task has not settled.
    #[test]
    fn running_schedule_runs_match_the_python_store() {
        let got = to_json(&store().list_running_schedule_runs().expect("running"));
        assert_eq!(got, fixture()["running"]);
    }

    #[test]
    fn active_schedule_runs_match_the_python_store() {
        let store = store();
        let fixture = fixture();
        for (schedule_id, expected) in fixture["active"].as_object().expect("a map") {
            let got = store
                .has_active_schedule_run(schedule_id)
                .expect("has_active_schedule_run");
            assert_eq!(serde_json::Value::Bool(got), *expected, "{schedule_id}");
        }
    }

    /// The cron search, case by case. `next_fire_after` decides what the page's
    /// "下次运行" says, so a port that is off by a day or a weekday is caught here
    /// rather than by someone reading a plausible-looking timestamp.
    #[test]
    fn next_fire_matches_the_python_scheduler() {
        let fixture = fixture();
        let cases = fixture["cron"]["next_fires"].as_array().expect("an array");
        assert!(!cases.is_empty(), "the fixture must carry cron cases");
        for case in cases {
            let expression = case["expression"].as_str().expect("expression");
            let after = case["after"].as_str().expect("after");
            let moment = chrono::NaiveDateTime::parse_from_str(after, "%Y-%m-%dT%H:%M:%S")
                .unwrap_or_else(|error| panic!("after {after}: {error}"));
            let got = cron_rs::next_fire_after(expression, &moment)
                .unwrap_or_else(|error| panic!("{expression}: {error}"))
                .map(|fire| fire.format("%Y-%m-%dT%H:%M:%S").to_string());
            assert_eq!(
                serde_json::Value::from(got.clone()),
                case["next"],
                "{expression} after {after}"
            );
            let matched = cron_rs::matches(expression, &moment)
                .unwrap_or_else(|error| panic!("{expression}: {error}"));
            assert_eq!(
                serde_json::Value::Bool(matched),
                case["matches"],
                "{expression} at {after}"
            );
        }
    }

    /// The sentences the create form shows, verbatim.
    #[test]
    fn cron_validation_matches_the_python_validator() {
        let fixture = fixture();
        let cases = fixture["cron"]["validation"]
            .as_array()
            .expect("an array");
        for case in cases {
            let expression = case["expression"].as_str().expect("expression");
            let got = cron_rs::validate(expression);
            assert_eq!(
                serde_json::Value::from(got.clone()),
                case["error"],
                "{expression}"
            );
        }
    }
}

/// The skills page's configuration half. The fixture's rows were written through the
/// real `_set_setting` and read back through the real `get_skills_roots`, so the
/// cases pin the three shapes: a JSON list, the legacy single-path row, and the
/// several ways a row falls through to "never saved". The file scan is `skill-rs`,
/// tested against the same fixture's trees.
#[cfg(test)]
mod skill_fixture {
    use super::*;
    use std::path::PathBuf;

    fn fixture() -> serde_json::Value {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures")
            .join("skills.json");
        let text = std::fs::read_to_string(path).expect("fixtures/skills.json is readable");
        serde_json::from_str(&text).expect("fixture is JSON")
    }

    /// One settings table per case: the legacy fallback only runs when the JSON row is
    /// absent or unreadable, so the rows have to be the only ones in the database.
    fn store_with(rows: &serde_json::Map<String, serde_json::Value>) -> Store {
        let conn = rusqlite::Connection::open_in_memory().expect("in-memory database");
        conn.execute_batch("CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT, updated_at TEXT)")
            .expect("settings schema");
        for (key, value) in rows {
            conn.execute(
                "INSERT INTO settings (key, value) VALUES (?, ?)",
                rusqlite::params![key, value.as_str().unwrap_or_default()],
            )
            .expect("insert setting");
        }
        Store { conn }
    }

    #[test]
    fn stored_roots_match_python() {
        let fixture = fixture();
        for case in fixture["store_cases"].as_array().expect("cases") {
            let rows = case["settings"].as_object().expect("settings");
            let store = store_with(rows);
            let got = store
                .stored_skill_roots()
                .expect("stored_skill_roots")
                .map(|roots| serde_json::to_value(roots).expect("serialises"));
            let got = got.unwrap_or(serde_json::Value::Null);
            assert_eq!(got, case["expected"], "{}", case["label"].as_str().unwrap_or(""));
        }
    }

    /// The production rows are one of the cases above, recorded last, so the port is
    /// judged against the shape this installation really stores rather than only
    /// against hand-written ones.
    #[test]
    fn production_rows_are_a_case() {
        let fixture = fixture();
        let cases = fixture["store_cases"].as_array().expect("cases");
        let production = cases
            .iter()
            .find(|case| case["label"] == "production rows")
            .expect("the production case is recorded");
        assert!(production["expected"].is_array());
    }
}

/// The global-config page's five answers, judged against the Python loaders.
///
/// Every case gets its own in-memory database. The difference between "row absent"
/// and "row present but unreadable" is the whole subject of this page, and a shared
/// database would let a case inherit the previous one's rows.
#[cfg(test)]
mod settings_fixture {
    use super::*;
    use std::path::PathBuf;

    fn fixture() -> serde_json::Value {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures")
            .join("settings.json");
        let text = std::fs::read_to_string(path).expect("fixtures/settings.json is readable");
        serde_json::from_str(&text).expect("fixture is JSON")
    }

    fn to_json<T: Serialize + ?Sized>(value: &T) -> serde_json::Value {
        serde_json::to_value(value).expect("serialises")
    }

    /// The two tables the config page reads. `models` is here because the translation
    /// panel asks whether its stored id still names a model; the rest of the model
    /// table (provider, token caps) is not part of that question.
    fn store_with(settings: &serde_json::Map<String, serde_json::Value>) -> Store {
        let conn = rusqlite::Connection::open_in_memory().expect("in-memory database");
        conn.execute_batch(
            "CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL,
                                    updated_at TEXT NOT NULL);
             CREATE TABLE models (model_id TEXT PRIMARY KEY, name TEXT NOT NULL,
                                  provider_id TEXT NOT NULL,
                                  supports_tool_calls INTEGER NOT NULL DEFAULT 1,
                                  supports_image_input INTEGER NOT NULL DEFAULT 0,
                                  thinking_mode INTEGER NOT NULL DEFAULT 0,
                                  max_input_tokens INTEGER NOT NULL DEFAULT 0,
                                  max_output_tokens INTEGER NOT NULL DEFAULT 0,
                                  created_at TEXT NOT NULL, updated_at TEXT NOT NULL);",
        )
        .expect("schema");
        // The fixture's model row is the one `translation existing model` resolves;
        // every case gets it so the answer never depends on which case ran first.
        let model_id = "model-fixture-0001";
        conn.execute(
            "INSERT INTO models (model_id, name, provider_id, created_at, updated_at)
             VALUES (?1, 'fixture-translator', 'provider-fixture',
                     '2026-12-11T02:00:00+00:00', '2026-12-11T02:00:00+00:00')",
            [model_id],
        )
        .expect("model row");
        for (key, value) in settings {
            conn.execute(
                "INSERT INTO settings (key, value, updated_at) VALUES (?, ?, ?)",
                rusqlite::params![key, value.as_str().unwrap_or_default(), "2026-12-11T02:00:00+00:00"],
            )
            .expect("insert setting");
        }
        Store { conn }
    }

    #[test]
    fn resolved_config_matches_python() {
        let fixture = fixture();
        for case in fixture["cases"].as_array().expect("cases") {
            let rows = case["settings"].as_object().expect("settings");
            let store = store_with(rows);
            // The environment is handed in, so the case pins both sides of the
            // permission-mode fallback instead of whatever this shell exports.
            let env = case["env"]["PERMISSION_MODE"].as_str();
            let got = serde_json::json!({
                "max_steps": to_json(&store.max_steps_config().expect("max_steps_config")),
                "agents_md": to_json(&store.agents_md_config().expect("agents_md_config")),
                "permission_mode": to_json(
                    &store.permission_mode_config(env).expect("permission_mode_config")
                ),
                "translation": to_json(&store.translation_config().expect("translation_config")),
                "retention": to_json(&store.retention_config().expect("retention_config")),
            });
            assert_eq!(
                got,
                case["expected"],
                "{}",
                case["label"].as_str().unwrap_or("")
            );
        }
    }

    /// `int()` accepts whitespace and single underscores, which `str::parse` does
    /// not. Both spellings are in the fixture; this pins the helper directly so a
    /// regression says which rule broke instead of which panel did.
    #[test]
    fn integer_parsing_follows_python() {
        assert_eq!(super::settings::py_int_for_test(" 42 "), Some(42));
        assert_eq!(super::settings::py_int_for_test("1_000"), Some(1000));
        assert_eq!(super::settings::py_int_for_test("+7"), Some(7));
        assert_eq!(super::settings::py_int_for_test("-5"), Some(-5));
        assert_eq!(super::settings::py_int_for_test("_1"), None);
        assert_eq!(super::settings::py_int_for_test("1_"), None);
        assert_eq!(super::settings::py_int_for_test("1__0"), None);
        assert_eq!(super::settings::py_int_for_test("abc"), None);
        assert_eq!(super::settings::py_int_for_test(""), None);
    }
}

/// The five global-config **writes**, judged against the real routes.
///
/// `settings_fixture` pins what the loaders say about a given row; this pins what the
/// setters are willing to put there. The two halves fail differently: a read port that
/// gets `source` wrong shows the wrong badge, while a write port that gets a bound
/// wrong stores a value the next task will obey.
///
/// Three layers can refuse a write in the source, and the fixture records all of them
/// (see `gen_settings_write.py`). This test compares what a port can compare: the
/// **status** for every case, the route's own sentence for the 400s, and for the
/// accepted cases the response, the row text and what the loaders answer afterwards.
/// A 422's message is pydantic's English — replicating it would be theatre, so the
/// test only pins that the value is refused.
#[cfg(test)]
mod settings_write_fixture {
    use super::*;
    use std::path::PathBuf;

    fn fixture() -> serde_json::Value {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures")
            .join("settings_write.json");
        let text = std::fs::read_to_string(path).expect("fixtures/settings_write.json is readable");
        serde_json::from_str(&text).expect("fixture is JSON")
    }

    /// A fresh empty database plus the one model the translation cases name.
    ///
    /// Fresh because every case writes: a shared database would let case 3 see case
    /// 2's row and the "nothing stored" starting point would stop being true.
    fn store() -> Store {
        let conn = rusqlite::Connection::open_in_memory().expect("in-memory database");
        conn.execute_batch(
            "CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL,
                                    updated_at TEXT NOT NULL);
             CREATE TABLE models (model_id TEXT PRIMARY KEY, name TEXT NOT NULL,
                                  provider_id TEXT NOT NULL,
                                  supports_tool_calls INTEGER NOT NULL DEFAULT 1,
                                  supports_image_input INTEGER NOT NULL DEFAULT 0,
                                  thinking_mode INTEGER NOT NULL DEFAULT 0,
                                  max_input_tokens INTEGER NOT NULL DEFAULT 0,
                                  max_output_tokens INTEGER NOT NULL DEFAULT 0,
                                  created_at TEXT NOT NULL, updated_at TEXT NOT NULL);",
        )
        .expect("schema");
        conn.execute(
            "INSERT INTO models (model_id, name, provider_id, created_at, updated_at)
             VALUES ('model-fixture-0001', 'fixture-translator', 'provider-fixture',
                     '2026-12-11T02:00:00+00:00', '2026-12-11T02:00:00+00:00')",
            [],
        )
        .expect("model row");
        Store { conn }
    }

    fn rows(store: &Store) -> serde_json::Value {
        let mut statement = store
            .conn
            .prepare("SELECT key, value FROM settings ORDER BY key")
            .expect("prepare");
        let mut map = serde_json::Map::new();
        let mut rows = statement.query([]).expect("query");
        while let Some(row) = rows.next().expect("next") {
            let key: String = row.get(0).expect("key");
            let value: String = row.get(1).expect("value");
            map.insert(key, serde_json::Value::String(value));
        }
        serde_json::Value::Object(map)
    }

    fn after(store: &Store) -> serde_json::Value {
        serde_json::json!({
            "max_steps": store.max_steps_config().expect("max_steps_config"),
            "agents_md": store.agents_md_config().expect("agents_md_config"),
            "permission_mode": store
                .permission_mode_config(None)
                .expect("permission_mode_config"),
            "translation": store.translation_config().expect("translation_config"),
            "retention": store.retention_config().expect("retention_config"),
        })
    }

    /// pydantic's decoding of an `int` field, for the three shapes the fixture sends.
    ///
    /// `true` becomes 1 and `"7"` becomes 7 because the source's request model accepts
    /// both; `3.5` and a missing field are refused. None of this is business logic, so
    /// it lives in the test — the setters only ever see a real integer.
    fn decode_int(request: &serde_json::Value, key: &str) -> Result<i64, ConfigWriteError> {
        let missing = || ConfigWriteError::Invalid("Field required".to_string());
        match request.get(key) {
            None | Some(serde_json::Value::Null) => Err(missing()),
            Some(serde_json::Value::Bool(flag)) => Ok(i64::from(*flag)),
            Some(serde_json::Value::Number(number)) => number.as_i64().ok_or_else(|| {
                ConfigWriteError::Invalid(
                    "Input should be a valid integer, got a number with a fractional part"
                        .to_string(),
                )
            }),
            Some(serde_json::Value::String(text)) => parse_int_input(text),
            Some(_) => Err(missing()),
        }
    }

    /// pydantic's decoding of a `bool` field: the JSON boolean, or the two strings it
    /// is willing to read as one. `"false"` is `false` in the source (see the
    /// `agents md enabled as a string` case), so it has to be here too.
    fn decode_bool(request: &serde_json::Value, key: &str) -> Result<bool, ConfigWriteError> {
        match request.get(key) {
            Some(serde_json::Value::Bool(flag)) => Ok(*flag),
            Some(serde_json::Value::String(text)) => match text.trim().to_lowercase().as_str() {
                "true" | "1" => Ok(true),
                "false" | "0" => Ok(false),
                _ => Err(ConfigWriteError::Invalid("Input should be a valid boolean".to_string())),
            },
            _ => Err(ConfigWriteError::Invalid("Field required".to_string())),
        }
    }

    /// `TranslationConfigRequest.model_id` defaults to `""`, so a missing key is the
    /// documented way to turn translation off rather than an error; `null` is not.
    fn decode_model_id(request: &serde_json::Value) -> Result<String, ConfigWriteError> {
        match request.get("model_id") {
            None => Ok(String::new()),
            Some(serde_json::Value::String(text)) => Ok(text.clone()),
            _ => Err(ConfigWriteError::Invalid("Input should be a valid string".to_string())),
        }
    }

    fn dispatch(store: &Store, case: &serde_json::Value) -> Result<serde_json::Value, ConfigWriteError> {
        let request = &case["request"];
        let response = match case["path"].as_str().expect("path") {
            "/api/admin/retention" => {
                let mut value = serde_json::to_value(
                    store.set_retention_days(decode_int(request, "retention_days")?)?,
                )
                .expect("serialises");
                // The route reports the inline purge it did not run. The port has no
                // sweep to report on, so the field is the response's, not the store's.
                value["removed_tasks"] = serde_json::json!(0);
                value
            }
            "/api/admin/max-steps" => {
                serde_json::to_value(store.set_max_steps(decode_int(request, "max_steps")?)?)
                    .expect("serialises")
            }
            "/api/admin/agents-md" => serde_json::to_value(store.set_agents_md(
                decode_bool(request, "enabled")?,
                decode_int(request, "max_bytes")?,
            )?)
            .expect("serialises"),
            "/api/admin/permission-mode" => {
                let mode = request["mode"]
                    .as_str()
                    .ok_or_else(|| ConfigWriteError::Invalid("Field required".to_string()))?;
                serde_json::to_value(store.set_permission_mode(mode)?).expect("serialises")
            }
            "/api/admin/translation" => {
                serde_json::to_value(store.set_translation_model(&decode_model_id(request)?)?)
                    .expect("serialises")
            }
            other => panic!("fixture names a route this test does not know: {other}"),
        };
        Ok(response)
    }

    #[test]
    fn config_writes_match_python() {
        let fixture = fixture();
        for case in fixture["cases"].as_array().expect("cases") {
            let label = case["label"].as_str().unwrap_or("");
            let store = store();
            let outcome = dispatch(&store, case);
            let status = case["status"].as_u64().expect("status") as u16;
            match status {
                200 => {
                    let response = outcome.unwrap_or_else(|error| {
                        panic!("{label}: expected acceptance, got {error:?}")
                    });
                    assert_eq!(response, case["response"], "{label}");
                    assert_eq!(rows(&store), case["rows"], "{label}");
                    assert_eq!(after(&store), case["after"], "{label}");
                }
                other => {
                    let error = outcome
                        .err()
                        .unwrap_or_else(|| panic!("{label}: expected a refusal"));
                    assert_eq!(error.status(), other, "{label}: {error:?}");
                    // Only the route's own sentence is worth copying. A 422 is the
                    // schema's English, and the page prints a sentence of its own.
                    if other == 400 {
                        assert_eq!(
                            error.detail(),
                            case["detail"].as_str().expect("detail"),
                            "{label}"
                        );
                    }
                }
            }
        }
    }

    /// The one rule `set_max_steps` must not quietly fix: a value over the cap is
    /// refused, not clamped to the cap. The source clamps after pydantic has already
    /// rejected the value, so its clamp is unreachable — a port that clamps here would
    /// accept a typo the web page rejects, and store a number nobody asked for.
    #[test]
    fn steps_over_the_cap_are_refused_not_clamped() {
        let store = store();
        let error = store.set_max_steps(50_000).expect_err("refused");
        assert_eq!(error.status(), 422);
        assert_eq!(store.max_steps_config().expect("read").max_steps, DEFAULT_MAX_STEPS);
    }

    /// Text from an entry field: the whitespace pydantic ignores is ignored, and the
    /// two spellings it does not accept are not accepted here either.
    #[test]
    fn entry_text_decoding_follows_the_schema() {
        assert_eq!(parse_int_input(" 42 ").expect("plain"), 42);
        assert_eq!(parse_int_input("+7").expect("signed"), 7);
        assert_eq!(parse_int_input("-5").expect("negative"), -5);
        assert!(parse_int_input("1_000").is_err());
        assert!(parse_int_input("3.5").is_err());
        assert!(parse_int_input("").is_err());
    }
}

/// The tools page's two network backends, judged against the Python loaders.
///
/// Every case gets its own in-memory database, for the same reason the config page's
/// cases do: the whole subject is the difference between "no row" and "a row nobody
/// can read", and a shared database would let a case inherit the previous one's row.
///
/// The environment comes from the fixture, not from this process: `WEB_SEARCH_*` and
/// `WEB_FETCH_*` are the other half of every answer, and a shell that happens to
/// export them must not change what the test checks.
#[cfg(test)]
mod web_backend_fixture {
    use super::*;
    use std::path::PathBuf;

    fn fixture() -> serde_json::Value {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures")
            .join("web_backends.json");
        let text = std::fs::read_to_string(path).expect("fixtures/web_backends.json is readable");
        serde_json::from_str(&text).expect("fixture is JSON")
    }

    fn env_from(case: &serde_json::Value, prefix: &str) -> (String, String, String) {
        let get = |suffix: &str| {
            case["env"][format!("{prefix}_{suffix}")]
                .as_str()
                .unwrap_or_default()
                .to_string()
        };
        (get("PROVIDER"), get("API_KEY"), get("BASE_URL"))
    }

    /// A settings table with exactly this case's rows. `value` is `TEXT NOT NULL`, so
    /// the rows are inserted as text — including the broken JSON and the bare numbers
    /// the setters would never write.
    fn store_with(settings: &serde_json::Map<String, serde_json::Value>) -> Store {
        let conn = rusqlite::Connection::open_in_memory().expect("in-memory database");
        conn.execute_batch(
            "CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL,
                                    updated_at TEXT NOT NULL);",
        )
        .expect("schema");
        for (key, value) in settings {
            let text = match value {
                serde_json::Value::String(text) => text.clone(),
                other => other.to_string(),
            };
            conn.execute(
                "INSERT INTO settings (key, value, updated_at) VALUES (?, ?, ?)",
                rusqlite::params![key, text, "2026-12-11T03:00:00+00:00"],
            )
            .expect("insert setting");
        }
        Store { conn }
    }

    /// The table the page offers is the table the loader accepts: an id missing here
    /// is an id the loader silently downgrades, so the two lists have to agree.
    #[test]
    fn provider_tables_match_python() {
        let fixture = fixture();
        for (side, table, default) in [
            ("search", &SEARCH_PROVIDERS[..], DEFAULT_SEARCH_PROVIDER),
            ("fetch", &FETCH_PROVIDERS[..], DEFAULT_FETCH_PROVIDER),
        ] {
            let recorded = &fixture[side];
            let supported: Vec<&str> = recorded["supported"]
                .as_array()
                .expect("supported")
                .iter()
                .map(|name| name.as_str().expect("name"))
                .collect();
            let names: Vec<&str> = table.iter().map(|spec| spec.name).collect();
            assert_eq!(names, supported, "{side} provider order");
            for spec in table {
                let entry = recorded["providers"]
                    .as_array()
                    .expect("providers")
                    .iter()
                    .find(|entry| entry["name"] == spec.name)
                    .unwrap_or_else(|| panic!("{side}: {} is not recorded", spec.name));
                assert_eq!(entry["endpoint"], spec.endpoint, "{side}: {}", spec.name);
                assert_eq!(entry["needs_key"], spec.needs_key, "{side}: {}", spec.name);
            }
            assert_eq!(recorded["default_provider"], default, "{side} default");
        }
    }

    #[test]
    fn resolved_backends_match_python() {
        let fixture = fixture();
        for case in fixture["cases"].as_array().expect("cases") {
            let rows = case["settings"].as_object().expect("settings");
            let store = store_with(rows);

            let (provider, key, base) = env_from(case, "WEB_SEARCH");
            let search = store
                .web_search_config(&WebEnv {
                    provider: Some(&provider),
                    api_key: Some(&key),
                    base_url: Some(&base),
                })
                .expect("web_search_config");
            let (provider, key, base) = env_from(case, "WEB_FETCH");
            let fetch = store
                .web_fetch_config(&WebEnv {
                    provider: Some(&provider),
                    api_key: Some(&key),
                    base_url: Some(&base),
                })
                .expect("web_fetch_config");

            let got = serde_json::json!({
                "search": serde_json::to_value(&search).expect("serialises"),
                "fetch": serde_json::to_value(&fetch).expect("serialises"),
            });
            assert_eq!(got, case["expected"], "{}", case["label"].as_str().unwrap_or(""));
        }
    }

    /// An alias reaches the answer as its canonical id in both places it can appear,
    /// which is the whole reason `canonical_provider` exists.
    #[test]
    fn aliases_resolve_to_one_id() {
        assert_eq!(canonical_provider(" DeepSearch "), "deepseek");
        assert_eq!(canonical_provider("DEEPSEEK"), "deepseek");
        assert_eq!(canonical_provider("serpapi"), "serpapi");
        assert_eq!(canonical_provider("   "), "");
    }
}

/// The scheduled-task **form**, judged against the Python routes themselves.
///
/// `gen_schedule_write.py` calls `create_schedule` / `update_schedule` /
/// `delete_schedule` with `state.monitor_store` pointed at a temporary database,
/// so each case is the real answer: the exception the route raised, or the row the
/// store wrote. Reproducing that here means the checks cannot drift into "close
/// enough" — the cron wording, the 8000-character boundary, and the derived name
/// are compared character for character.
///
/// Timestamps and ids are deliberately absent from the fixture: they differ on
/// every run and are not what these rules decide.
#[cfg(test)]
mod schedule_write_fixture {
    use super::*;
    use std::path::PathBuf;

    const SCHEMA: &str = "
        CREATE TABLE agents (
            agent_id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );
        CREATE TABLE models (
            model_id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            provider_id TEXT NOT NULL,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );
        CREATE TABLE workspaces (
            workspace_id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            root_path TEXT NOT NULL,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );
        CREATE TABLE schedules (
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
        CREATE TABLE schedule_runs (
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

    fn fixture() -> serde_json::Value {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures")
            .join("schedule_write.json");
        let text = std::fs::read_to_string(path).expect("fixtures/schedule_write.json is readable");
        serde_json::from_str(&text).expect("fixture is JSON")
    }

    /// A database with the fixture's reference rows: two agents (the default among
    /// them), two models, two workspaces. The routes' existence checks are the
    /// subject of several cases, so "known" and "unknown" both have to be real.
    fn store(data: &serde_json::Value) -> Store {
        let conn = rusqlite::Connection::open_in_memory().expect("in-memory database");
        conn.execute_batch(SCHEMA).expect("schema");
        let now = "2026-12-11T04:00:00.000000+00:00";
        for id in data["agents"].as_array().expect("agents") {
            let id = id.as_str().expect("agent id");
            conn.execute(
                "INSERT INTO agents (agent_id, name, created_at, updated_at) VALUES (?, ?, ?, ?)",
                rusqlite::params![id, id, now, now],
            )
            .expect("insert agent");
        }
        for id in data["models"].as_array().expect("models") {
            let id = id.as_str().expect("model id");
            conn.execute(
                "INSERT INTO models (model_id, name, provider_id, created_at, updated_at)
                 VALUES (?, ?, 'provider-a', ?, ?)",
                rusqlite::params![id, id, now, now],
            )
            .expect("insert model");
        }
        for id in data["workspaces"].as_array().expect("workspaces") {
            let id = id.as_str().expect("workspace id");
            conn.execute(
                "INSERT INTO workspaces (workspace_id, name, root_path, created_at, updated_at)
                 VALUES (?, ?, 'E:/ws', ?, ?)",
                rusqlite::params![id, id, now, now],
            )
            .expect("insert workspace");
        }
        Store { conn }
    }

    fn input_from(payload: &serde_json::Value) -> ScheduleInput {
        let text = |key: &str| payload[key].as_str().unwrap_or("").to_string();
        let optional = |key: &str| payload.get(key).and_then(|value| value.as_str()).map(str::to_string);
        ScheduleInput {
            name: text("name"),
            cron: text("cron"),
            prompt: text("prompt"),
            agent_id: optional("agent_id"),
            model_id: optional("model_id"),
            workspace_id: optional("workspace_id"),
            permission_mode: optional("permission_mode"),
            enabled: payload["enabled"].as_bool().unwrap_or(true),
            recurring: payload["recurring"].as_bool().unwrap_or(true),
        }
    }

    /// The patch a route body would send. `null` is `Patch::Null`, a missing key is
    /// `Unset`: that distinction is the whole point of the three-state field.
    fn patch_from(changes: &serde_json::Value) -> SchedulePatch {
        let mut patch = SchedulePatch::default();
        fn text_field(slot: &mut Patch<String>, value: &serde_json::Value) {
            *slot = match value {
                serde_json::Value::Null => Patch::Null,
                other => Patch::Value(other.as_str().unwrap_or("").to_string()),
            };
        }
        if let Some(value) = changes.get("name") {
            text_field(&mut patch.name, value);
        }
        if let Some(value) = changes.get("cron") {
            text_field(&mut patch.cron, value);
        }
        if let Some(value) = changes.get("prompt") {
            text_field(&mut patch.prompt, value);
        }
        if let Some(value) = changes.get("agent_id") {
            text_field(&mut patch.agent_id, value);
        }
        if let Some(value) = changes.get("permission_mode") {
            text_field(&mut patch.permission_mode, value);
        }
        if let Some(value) = changes.get("model_id") {
            patch.model_id = match value {
                serde_json::Value::Null => Patch::Null,
                other => Patch::Value(Some(other.as_str().unwrap_or("").to_string())),
            };
        }
        if let Some(value) = changes.get("workspace_id") {
            patch.workspace_id = match value {
                serde_json::Value::Null => Patch::Null,
                other => Patch::Value(Some(other.as_str().unwrap_or("").to_string())),
            };
        }
        if let Some(value) = changes.get("enabled") {
            patch.enabled = match value {
                serde_json::Value::Null => Patch::Null,
                other => Patch::Value(other.as_bool().unwrap_or(false)),
            };
        }
        if let Some(value) = changes.get("recurring") {
            patch.recurring = match value {
                serde_json::Value::Null => Patch::Null,
                other => Patch::Value(other.as_bool().unwrap_or(false)),
            };
        }
        patch
    }

    /// The recorded fields of a stored row, in the fixture's order.
    fn record(schedule: &Schedule, fields: &[String]) -> serde_json::Value {
        let value = serde_json::to_value(schedule).expect("schedule serialises");
        let mut recorded = serde_json::Map::new();
        for field in fields {
            recorded.insert(field.clone(), value[field].clone());
        }
        serde_json::Value::Object(recorded)
    }

    fn create(store: &Store, payload: &serde_json::Value) -> Result<Schedule, ScheduleInputError> {
        let draft = store.check_schedule_create(input_from(payload))?;
        store.create_schedule(&draft).map_err(|error| {
            panic!("store rejected a checked draft: {error}");
        })
    }

    #[test]
    fn create_cases_match_the_routes() {
        let data = fixture();
        let fields: Vec<String> = data["fields"]
            .as_array()
            .expect("fields")
            .iter()
            .map(|field| field.as_str().unwrap_or("").to_string())
            .collect();
        for case in data["cases"].as_array().expect("cases") {
            if case["op"] != "create" {
                continue;
            }
            let label = case["label"].as_str().unwrap_or("");
            let store = store(&data);
            let expected = &case["expected"];
            match create(&store, &case["payload"]) {
                Ok(schedule) => {
                    assert!(expected["ok"].as_bool().unwrap_or(false), "{label}: unexpected success");
                    assert_eq!(
                        record(&schedule, &fields),
                        expected["value"],
                        "{label}: stored row"
                    );
                }
                Err(error) => {
                    assert!(
                        !expected["ok"].as_bool().unwrap_or(true),
                        "{label}: unexpected rejection: {error}"
                    );
                    assert_eq!(error.status() as i64, expected["status"], "{label}: status");
                    assert_eq!(error.detail(), expected["detail"], "{label}: detail");
                }
            }
        }
    }

    #[test]
    fn update_cases_match_the_routes() {
        let data = fixture();
        let fields: Vec<String> = data["fields"]
            .as_array()
            .expect("fields")
            .iter()
            .map(|field| field.as_str().unwrap_or("").to_string())
            .collect();
        for case in data["cases"].as_array().expect("cases") {
            if case["op"] != "update" {
                continue;
            }
            let label = case["label"].as_str().unwrap_or("");
            let store = store(&data);
            let expected = &case["expected"];

            let missing = case["missing_id"].as_bool().unwrap_or(false);
            let current = if missing {
                None
            } else {
                Some(create(&store, &case["base"]).expect("base schedule"))
            };
            let patch = patch_from(&case["changes"]);
            let checked = match current.as_ref() {
                None => Err(ScheduleInputError::NotFound),
                Some(current) => store.check_schedule_update(current, patch),
            };
            match checked {
                Ok(checked) => {
                    let current = current.expect("a checked update has a current row");
                    let updated = store
                        .update_schedule(&current.schedule_id, &checked)
                        .expect("update runs")
                        .expect("row still exists");
                    assert!(expected["ok"].as_bool().unwrap_or(false), "{label}: unexpected success");
                    assert_eq!(
                        record(&updated, &fields),
                        expected["value"],
                        "{label}: stored row"
                    );
                }
                Err(error) => {
                    assert!(
                        !expected["ok"].as_bool().unwrap_or(true),
                        "{label}: unexpected rejection: {error}"
                    );
                    assert_eq!(error.status() as i64, expected["status"], "{label}: status");
                    assert_eq!(error.detail(), expected["detail"], "{label}: detail");
                }
            }
        }
    }

    #[test]
    fn delete_cases_match_the_routes() {
        let data = fixture();
        for case in data["cases"].as_array().expect("cases") {
            if case["op"] != "delete" {
                continue;
            }
            let label = case["label"].as_str().unwrap_or("");
            let store = store(&data);
            let schedule = create(&store, &case["base"]).expect("base schedule");

            let first = store.delete_schedule(&schedule.schedule_id).expect("delete runs");
            assert!(first, "{label}: first delete removes the row");
            let second = store.delete_schedule(&schedule.schedule_id).expect("delete runs");
            assert!(!second, "{label}: second delete reports nothing to remove");

            let expected = &case["expected"];
            let expected_first = &expected["first"];
            assert!(expected_first["ok"].as_bool().unwrap_or(false), "{label}: first delete");
            assert_eq!(
                expected_first["value"]["deleted"],
                serde_json::json!(true),
                "{label}: deleted flag"
            );
            assert_eq!(expected["second"]["status"], 404, "{label}: second delete is a miss");
            assert_eq!(
                store.list_schedules().expect("list runs").len() as i64,
                expected["rows_left"],
                "{label}: rows left"
            );
        }
    }

    /// The form's fallbacks are not errors, so they deserve their own check: a
    /// schedule with no name, no agent and no permission pin must still store the
    /// defaults the list page expects to read.
    #[test]
    fn blank_form_falls_back_to_the_documented_defaults() {
        let data = fixture();
        let store = store(&data);
        let draft = store
            .check_schedule_create(ScheduleInput {
                cron: "  0  6  *  *  *  ".to_string(),
                prompt: "  巡检磁盘  ".to_string(),
                enabled: true,
                recurring: true,
                ..ScheduleInput::default()
            })
            .expect("blank form is accepted");
        assert_eq!(draft.cron, "0 6 * * *");
        assert_eq!(draft.prompt, "巡检磁盘");
        assert_eq!(draft.name, "巡检磁盘");
        assert_eq!(draft.agent_id, DEFAULT_AGENT_ID);
        assert_eq!(draft.model_id, None);
        assert_eq!(draft.workspace_id, None);
        assert_eq!(draft.permission_mode, "");
    }

    /// The peak the ceiling is measured in is characters, not bytes: an 8000-character
    /// Chinese prompt is 24000 bytes and must still be accepted.
    #[test]
    fn prompt_ceiling_counts_characters() {
        let data = fixture();
        let store = store(&data);
        let at_limit = "字".repeat(MAX_SCHEDULE_PROMPT_CHARS);
        assert!(store
            .check_schedule_create(ScheduleInput {
                cron: "0 9 * * *".to_string(),
                prompt: at_limit.clone(),
                ..ScheduleInput::default()
            })
            .is_ok());
        let over = format!("{at_limit}字");
        let error = store
            .check_schedule_create(ScheduleInput {
                cron: "0 9 * * *".to_string(),
                prompt: over,
                ..ScheduleInput::default()
            })
            .expect_err("one character over is refused");
        assert_eq!(
            error,
            ScheduleInputError::PromptTooLong {
                length: MAX_SCHEDULE_PROMPT_CHARS + 1,
                limit: MAX_SCHEDULE_PROMPT_CHARS
            }
        );
    }
}

/// The write channel's one safety net: a copy that opens and still has the rows.
///
/// The window refuses to write when this fails, so the property worth testing is
/// not "a file appeared" but "the file is a database whose contents survived".
#[cfg(test)]
mod backup {
    use super::*;

    #[test]
    fn backup_to_writes_a_database_that_opens() {
        let directory = std::env::temp_dir().join(format!("ngy-backup-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).expect("temp dir");
        let source = directory.join("monitor_tasks.db");
        let store = Store::open(&source).expect("write connection");
        store
            .conn
            .execute_batch(
                "CREATE TABLE probe (value TEXT NOT NULL);
                 INSERT INTO probe VALUES ('kept');",
            )
            .expect("schema");

        let target = directory.join("copy.db");
        store.backup_to(&target).expect("backup runs");

        let copy = Store::open_read_only(&target).expect("copy opens read-only");
        let value: String = copy
            .conn
            .query_row("SELECT value FROM probe", [], |row| row.get(0))
            .expect("row survived");
        assert_eq!(value, "kept");
        drop(copy);
        drop(store);
        let _ = std::fs::remove_dir_all(&directory);
    }
}

/// The memory write routes, judged against the Python routes themselves.
///
/// The source has three layers that refuse a request — pydantic (422), the route's own
/// sentences (400 / 409 / 404), and SQLite — and each case in the fixture is one run of
/// the real coroutine, so a case that passes here is one where the port refuses for the
/// same reason at the same layer. Identity is compared as booleans (`same_id`,
/// `created_at_kept`): the ids are `secrets.token_hex(8)` and cannot match.
#[cfg(test)]
mod memory_write_fixture {
    use super::*;
    use std::path::PathBuf;

    const SCHEMA: &str = "
        CREATE TABLE memories (
            memory_id TEXT PRIMARY KEY,
            name TEXT NOT NULL UNIQUE,
            type TEXT NOT NULL,
            description TEXT NOT NULL,
            body TEXT NOT NULL,
            source_task_id TEXT NOT NULL DEFAULT '',
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );
        CREATE TABLE settings (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );
    ";

    fn fixture() -> serde_json::Value {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures")
            .join("memory_write.json");
        let text = std::fs::read_to_string(path).expect("fixtures/memory_write.json is readable");
        serde_json::from_str(&text).expect("fixture is JSON")
    }

    fn store() -> Store {
        let conn = rusqlite::Connection::open_in_memory().expect("in-memory database");
        conn.execute_batch(SCHEMA).expect("schema");
        Store { conn }
    }

    fn text_of(value: &serde_json::Value, key: &str) -> String {
        value
            .get(key)
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .to_string()
    }

    /// The notes a case starts from, saved through the same path the route uses.
    fn seed(store: &Store, rows: &serde_json::Value) -> Vec<Memory> {
        rows.as_array()
            .expect("start")
            .iter()
            .map(|row| {
                store
                    .create_memory(MemoryInput {
                        name: text_of(row, "name"),
                        kind: if row.get("type").is_some() {
                            text_of(row, "type")
                        } else {
                            "project".to_string()
                        },
                        description: text_of(row, "description"),
                        body: if row.get("body").is_some() {
                            text_of(row, "body")
                        } else {
                            "正文".to_string()
                        },
                    })
                    .expect("seeded note")
            })
            .collect()
    }

    /// The 200 filler notes the ceiling cases start from, in one statement each.
    fn seed_filler(store: &Store, count: i64) {
        let now = "2026-12-11T04:00:00.000000+00:00";
        for index in 0..count {
            store
                .conn
                .execute(
                    "INSERT INTO memories (memory_id, name, type, description, body,
                        source_task_id, created_at, updated_at)
                     VALUES (?1, ?2, 'project', ?3, '填充正文', '', ?4, ?4)",
                    rusqlite::params![
                        format!("{index:016x}"),
                        format!("filler-{index:03}"),
                        format!("填充记忆 {index}"),
                        now
                    ],
                )
                .expect("filler row");
        }
    }

    /// One stored note, reduced to the fields the fixture records.
    fn row_json(memory: &Memory, fields: &[String]) -> serde_json::Value {
        let value = serde_json::to_value(memory).expect("memory serialises");
        let mut recorded = serde_json::Map::new();
        for field in fields {
            recorded.insert(field.clone(), value[field].clone());
        }
        serde_json::Value::Object(recorded)
    }

    /// The library after the case: a count, plus every row when it is small enough to
    /// look at and the one row the case was about when it is not.
    fn store_shape(store: &Store, fields: &[String], focus: Option<&str>) -> serde_json::Value {
        let stored = store.list_memories().expect("list");
        let mut shape = serde_json::Map::new();
        shape.insert("count".to_string(), serde_json::json!(stored.len() as i64));
        if stored.len() <= 6 {
            let rows: Vec<serde_json::Value> = stored
                .iter()
                .map(|memory| row_json(memory, fields))
                .collect();
            shape.insert("rows".to_string(), serde_json::Value::Array(rows));
        } else if let Some(focus) = focus {
            let found = stored.iter().find(|memory| memory.name == focus);
            shape.insert(
                "focus".to_string(),
                found
                    .map(|memory| row_json(memory, fields))
                    .unwrap_or(serde_json::Value::Null),
            );
        }
        serde_json::Value::Object(shape)
    }

    fn input_from(payload: &serde_json::Value) -> MemoryInput {
        MemoryInput {
            name: text_of(payload, "name"),
            kind: text_of(payload, "type"),
            description: text_of(payload, "description"),
            body: text_of(payload, "body"),
        }
    }

    /// `MemoryUpdateRequest` as the route sees it: a missing key and a null key are the
    /// same thing (`exclude_unset` then drop the nulls), a present value is a value.
    fn patch_from(payload: &serde_json::Value) -> MemoryPatch {
        let field = |key: &str| {
            payload
                .get(key)
                .and_then(serde_json::Value::as_str)
                .map(str::to_string)
        };
        MemoryPatch {
            name: field("name"),
            kind: field("type"),
            description: field("description"),
            body: field("body"),
        }
    }

    /// The field a 422 named, in the fixture's spelling (`type`, not `kind`).
    fn refused_field(field: &'static str) -> serde_json::Value {
        serde_json::json!([field])
    }

    fn assert_refusal(label: &str, error: &MemoryWriteError, expected: &serde_json::Value) {
        assert_eq!(
            i64::from(error.status()),
            expected["status"].as_i64().unwrap_or(0),
            "{label}: status"
        );
        if error.status() == 422 {
            assert_eq!(
                refused_field(match error {
                    MemoryWriteError::Invalid(field) => field,
                    other => panic!("{label}: expected a 422, got {other:?}"),
                }),
                expected["fields"],
                "{label}: refused field"
            );
        } else {
            assert_eq!(
                error.detail(),
                expected["detail"].as_str().unwrap_or(""),
                "{label}: detail"
            );
        }
    }

    fn identity(memory: &Memory, before: Option<&Memory>) -> (Option<bool>, Option<bool>) {
        match before {
            None => (None, None),
            Some(before) => (
                Some(memory.memory_id == before.memory_id),
                Some(memory.created_at == before.created_at),
            ),
        }
    }

    #[test]
    fn memory_writes_match_the_routes() {
        let data = fixture();
        let fields: Vec<String> = data["fields"]
            .as_array()
            .expect("fields")
            .iter()
            .map(|field| field.as_str().unwrap_or("").to_string())
            .collect();
        let mut checked = 0;
        for case in data["cases"].as_array().expect("cases") {
            let label = case["label"].as_str().unwrap_or("");
            let store = store();
            let seeded = seed(&store, &case["start"]);
            let filler = case["filler"].as_i64().unwrap_or(0);
            if filler > 0 {
                seed_filler(&store, filler);
            }
            let expected = &case["expected"];
            let focus = case["focus"].as_str();
            let payload = &case["payload"];

            match case["op"].as_str().unwrap_or("") {
                "create" => match store.create_memory(input_from(payload)) {
                    Ok(memory) => {
                        assert!(
                            expected["ok"].as_bool().unwrap_or(false),
                            "{label}: unexpected success"
                        );
                        assert_eq!(
                            row_json(&memory, &fields),
                            expected["value"],
                            "{label}: response"
                        );
                        let (same_id, kept) = identity(&memory, seeded.first());
                        if let Some(expected_same) = expected["same_id_as_seeded"].as_bool() {
                            assert_eq!(same_id, Some(expected_same), "{label}: id kept");
                        }
                        if let Some(expected_kept) = expected["created_at_kept"].as_bool() {
                            assert_eq!(kept, Some(expected_kept), "{label}: created_at kept");
                        }
                    }
                    Err(error) => {
                        assert!(
                            !expected["ok"].as_bool().unwrap_or(true),
                            "{label}: unexpected refusal: {error}"
                        );
                        assert_refusal(label, &error, expected);
                    }
                },
                "update" | "update_missing" => {
                    let memory_id = if case["op"] == "update_missing" {
                        "missing-memory-id".to_string()
                    } else {
                        seeded
                            .first()
                            .map(|current| current.memory_id.clone())
                            .expect("an update case starts from a note")
                    };
                    match store.update_memory(&memory_id, patch_from(payload)) {
                        Ok(memory) => {
                            assert!(
                                expected["ok"].as_bool().unwrap_or(false),
                                "{label}: unexpected success"
                            );
                            assert_eq!(
                                row_json(&memory, &fields),
                                expected["value"],
                                "{label}: response"
                            );
                            let (same_id, kept) = identity(&memory, seeded.first());
                            assert_eq!(same_id, Some(true), "{label}: id kept");
                            assert_eq!(kept, Some(true), "{label}: created_at kept");
                        }
                        Err(error) => {
                            assert!(
                                !expected["ok"].as_bool().unwrap_or(true),
                                "{label}: unexpected refusal: {error}"
                            );
                            assert_refusal(label, &error, expected);
                        }
                    }
                }
                "delete" | "delete_missing" => {
                    let memory_id = if case["op"] == "delete_missing" {
                        "missing-memory-id".to_string()
                    } else {
                        seeded
                            .first()
                            .map(|current| current.memory_id.clone())
                            .expect("a delete case starts from a note")
                    };
                    for round in ["first", "second"] {
                        let outcome = match store.delete_memory(&memory_id) {
                            Ok(true) => serde_json::json!({
                                "ok": true, "status": 200, "deleted": true
                            }),
                            Ok(false) => serde_json::json!({
                                "ok": false, "status": 404, "detail": "Memory not found."
                            }),
                            Err(error) => panic!("{label}: delete failed: {error}"),
                        };
                        assert_eq!(outcome, expected[round], "{label}: {round} delete");
                    }
                }
                "batch" => {
                    let ids: Vec<String> =
                        seeded.iter().map(|memory| memory.memory_id.clone()).collect();
                    let requested: Vec<String> = match payload.get("body") {
                        Some(body) => body
                            .get("memory_ids")
                            .and_then(serde_json::Value::as_array)
                            .map(|ids| {
                                ids.iter()
                                    .filter_map(serde_json::Value::as_str)
                                    .map(str::to_string)
                                    .collect()
                            })
                            .unwrap_or_default(),
                        None => {
                            let take = payload["take"].as_u64().unwrap_or(0) as usize;
                            let mut requested: Vec<String> =
                                ids.iter().take(take).cloned().collect();
                            for extra in payload["extra"].as_array().unwrap_or(&Vec::new()) {
                                requested.push(extra.as_str().unwrap_or("").to_string());
                            }
                            requested
                        }
                    };
                    let deleted = store.delete_memories(&requested).expect("batch delete");
                    assert_eq!(
                        expected["deleted"].as_u64(),
                        Some(deleted as u64),
                        "{label}: deleted count"
                    );
                }
                "config" => {
                    let enabled = match payload.get("enabled") {
                        None => true,
                        Some(serde_json::Value::Bool(flag)) => *flag,
                        // pydantic's lax mode: "no" and "yes" are booleans.
                        Some(serde_json::Value::String(text)) => {
                            !matches!(text.to_ascii_lowercase().as_str(), "0" | "off" | "f" | "false" | "n" | "no")
                        }
                        Some(other) => panic!("{label}: unexpected enabled {other:?}"),
                    };
                    let auto_extract = payload
                        .get("auto_extract")
                        .and_then(serde_json::Value::as_bool)
                        .unwrap_or(true);
                    let chars = match payload.get("max_prompt_chars") {
                        None => DEFAULT_MAX_PROMPT_CHARS,
                        Some(serde_json::Value::Number(number)) => {
                            number.as_i64().expect("integer")
                        }
                        Some(serde_json::Value::String(text)) => text.parse().expect("integer"),
                        Some(other) => panic!("{label}: unexpected chars {other:?}"),
                    };
                    match store.set_memory_config(enabled, auto_extract, chars) {
                        Ok(config) => {
                            assert!(
                                expected["ok"].as_bool().unwrap_or(false),
                                "{label}: unexpected success"
                            );
                            let reloaded = serde_json::json!({
                                "enabled": config.enabled,
                                "auto_extract": config.auto_extract,
                                "max_prompt_chars": config.max_prompt_chars,
                                "source": config.source,
                            });
                            assert_eq!(reloaded, expected["reloaded"], "{label}: re-read");
                            assert_eq!(
                                config.total,
                                expected["response"]["total"].as_i64().unwrap_or(-1),
                                "{label}: total"
                            );
                            let stored: String = store
                                .conn
                                .query_row(
                                    "SELECT value FROM settings WHERE key = 'memory_config'",
                                    [],
                                    |row| row.get(0),
                                )
                                .expect("settings row");
                            assert_eq!(stored, expected["stored"], "{label}: stored text");
                        }
                        Err(error) => {
                            assert!(
                                !expected["ok"].as_bool().unwrap_or(true),
                                "{label}: unexpected refusal: {error}"
                            );
                            assert_refusal(label, &error, expected);
                        }
                    }
                }
                other => panic!("{label}: unknown op {other}"),
            }

            assert_eq!(
                store_shape(&store, &fields, focus),
                expected["store"],
                "{label}: library after the case"
            );
            checked += 1;
        }
        assert_eq!(checked, 49, "every fixture case ran");
    }

    /// The direction of the two conversions the page depends on, in isolation: a slug
    /// keeps Chinese and folds everything else, and a stored 0 in the switches is read
    /// as "unset" rather than as "no memories in the prompt".
    #[test]
    fn slug_and_prompt_floor_keep_their_source_shape() {
        assert_eq!(memory_slug("  Release Notes: v2!  "), "release-notes-v2");
        assert_eq!(memory_slug("项目偏好：用中文"), "项目偏好-用中文");
        assert_eq!(memory_slug("---abc---"), "abc");
        assert_eq!(memory_slug("---"), "");
        assert_eq!(memory_slug(&"a".repeat(60)), "a".repeat(MAX_NAME_CHARS));
        assert_eq!(one_line("  a \n b    c "), "a b c");
    }
}


/// The skills-root write, judged against the real route.
///
/// Four of the fixture's refusals never reach the route: pydantic refuses the shape
/// before the coroutine runs. The port has one function, so the test rebuilds that
/// layer here, and what it then checks is the part the port owns — which layer each
/// refusal belongs to (422 or 400), what an accepted list leaves in the row
/// character for character, and what the reader answers afterwards.
#[cfg(test)]
mod skills_roots_write_fixture {
    use super::*;
    use std::path::PathBuf;

    fn fixture() -> serde_json::Value {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures")
            .join("skills_roots_write.json");
        let text = std::fs::read_to_string(path).expect("fixtures/skills_roots_write.json is readable");
        serde_json::from_str(&text).expect("fixture is JSON")
    }

    fn store() -> Store {
        let conn = rusqlite::Connection::open_in_memory().expect("in-memory database");
        conn.execute_batch("CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT, updated_at TEXT)")
            .expect("settings schema");
        Store { conn }
    }

    /// `SkillsRootsUpdateRequest` as the route receives it: the shape checks pydantic
    /// does before the coroutine. The two path bounds are repeated in the dao (see
    /// `set_skill_roots`), so the same input is refused at the same layer from either
    /// side.
    ///
    /// A complaint about an element (`fields == ["0"]` in the fixture) has no index
    /// here — there is no per-element path in this API — so it is reported as a
    /// complaint about the list.
    fn request_of(body: &serde_json::Value) -> Result<Vec<SkillRoot>, &'static str> {
        let roots = match body.get("roots") {
            // `default_factory=list`.
            None => return Ok(Vec::new()),
            Some(serde_json::Value::Array(items)) => items,
            Some(_) => return Err("roots"),
        };
        let mut out = Vec::new();
        for item in roots {
            let Some(item) = item.as_object() else {
                return Err("roots");
            };
            let Some(path) = item.get("path").and_then(serde_json::Value::as_str) else {
                return Err("path");
            };
            if path.is_empty() || path.chars().count() > MAX_SKILL_ROOT_CHARS {
                return Err("path");
            }
            // pydantic's lax mode: a missing flag is false, `"yes"` and `1` are true.
            let is_default = match item.get("is_default") {
                None => false,
                Some(serde_json::Value::Bool(flag)) => *flag,
                Some(serde_json::Value::Number(number)) => number.as_i64() == Some(1),
                Some(serde_json::Value::String(text)) => !matches!(
                    text.to_ascii_lowercase().as_str(),
                    "0" | "off" | "f" | "false" | "n" | "no"
                ),
                Some(other) => panic!("unhandled is_default {other:?}"),
            };
            out.push(SkillRoot {
                path: path.to_string(),
                is_default,
            });
        }
        Ok(out)
    }

    /// `resolve_skills_root`: the marked entry, else the first.
    fn default_root(roots: &[SkillRoot]) -> String {
        roots
            .iter()
            .find(|root| root.is_default)
            .or_else(|| roots.first())
            .map(|root| root.path.clone())
            .unwrap_or_default()
    }

    /// Every `settings` row whose key mentions skills, as text — the legacy row is
    /// recorded because a write must leave it exactly where it was.
    fn skills_rows(store: &Store) -> serde_json::Value {
        let mut stmt = store
            .conn
            .prepare("SELECT key, value FROM settings WHERE key LIKE '%skills%' ORDER BY key")
            .expect("prepare");
        let rows = stmt
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .expect("query");
        let mut recorded = serde_json::Map::new();
        for row in rows {
            let (key, value) = row.expect("row");
            recorded.insert(key, serde_json::Value::String(value));
        }
        serde_json::Value::Object(recorded)
    }

    #[test]
    fn skills_root_writes_match_the_route() {
        let data = fixture();
        let mut checked = 0;
        for case in data["cases"].as_array().expect("cases") {
            let label = case["label"].as_str().unwrap_or("");
            let store = store();
            if let Some(legacy) = case["legacy"].as_str() {
                store
                    .conn
                    .execute(
                        "INSERT INTO settings (key, value, updated_at)
                         VALUES ('skills_root', ?1, '2026-12-11T04:00:00.000000+00:00')",
                        rusqlite::params![legacy],
                    )
                    .expect("legacy row");
            }
            let expected_ok = case["ok"].as_bool().unwrap_or(false);
            let expected_status = case["status"].as_u64().unwrap_or(0) as u16;

            let outcome = match request_of(&case["request"]) {
                Err(field) => Err(SkillRootsError::Invalid(field)),
                Ok(roots) => store.set_skill_roots(&roots),
            };

            match outcome {
                Ok(roots) => {
                    assert!(expected_ok, "{label}: unexpected success");
                    assert_eq!(
                        serde_json::to_value(&roots).expect("serialises"),
                        case["response"]["skills_roots"],
                        "{label}: response list"
                    );
                    assert_eq!(
                        default_root(&roots),
                        case["response"]["skills_root"].as_str().unwrap_or(""),
                        "{label}: default root"
                    );
                    assert_eq!(
                        "database",
                        case["response"]["skills_root_source"].as_str().unwrap_or(""),
                        "{label}: source"
                    );
                    let reloaded = match store.stored_skill_roots().expect("read back") {
                        None => serde_json::Value::Null,
                        Some(roots) => serde_json::to_value(roots).expect("serialises"),
                    };
                    assert_eq!(reloaded, case["reloaded"], "{label}: read back");
                }
                Err(error) => {
                    assert!(!expected_ok, "{label}: unexpected refusal: {error}");
                    assert_eq!(
                        i64::from(error.status()),
                        i64::from(expected_status),
                        "{label}: status"
                    );
                    if error.status() == 422 {
                        let field = match &error {
                            SkillRootsError::Invalid(field) => *field,
                            other => panic!("{label}: expected a 422, got {other:?}"),
                        };
                        let fields: Vec<&str> = case["fields"]
                            .as_array()
                            .expect("fields")
                            .iter()
                            .filter_map(serde_json::Value::as_str)
                            .collect();
                        // pydantic names the element's index when the element itself
                        // is wrong; that has no spelling in this API.
                        let expected = if fields.as_slice() == ["path"] {
                            "path"
                        } else {
                            "roots"
                        };
                        assert_eq!(field, expected, "{label}: refused field");
                    } else {
                        assert_eq!(
                            error.detail(),
                            case["detail"].as_str().unwrap_or(""),
                            "{label}: detail"
                        );
                    }
                }
            }

            assert_eq!(skills_rows(&store), case["settings"], "{label}: settings rows");
            checked += 1;
        }
        assert_eq!(checked, 29, "every fixture case ran");
    }

    /// The two copies of `normalize_roots`, fed the same paths. One lives here
    /// because the write needs it; the other in `skill-rs`, which owns the scan.
    /// Neither crate may depend on the other for it, so this is what keeps them
    /// from drifting.
    #[test]
    fn both_normalize_copies_agree() {
        let cases: [&[(&str, bool)]; 11] = [
            &[],
            &[("E:/skills", false)],
            &[("  E:/skills  ", false)],
            &[("E:/a", false), ("E:/b", false)],
            &[("E:/a", true), ("E:/b", true)],
            &[("E:/Skills", false), ("e:/skills", true)],
            &[("E:/skills", false), ("E://skills//", true)],
            &[("E:/skills", false), ("E:/skills/.", false)],
            &[(" ", false), ("E:/a", false), ("E:/b", true)],
            &[("E:/..", false), ("E:/a/../b", false)],
            &[("C:", false), ("c://", true)],
        ];
        for case in cases {
            let mine: Vec<SkillRoot> = case
                .iter()
                .map(|(path, is_default)| SkillRoot {
                    path: path.to_string(),
                    is_default: *is_default,
                })
                .collect();
            let theirs: Vec<skill_rs::SkillRoot> = case
                .iter()
                .map(|(path, is_default)| skill_rs::SkillRoot {
                    path: path.to_string(),
                    is_default: *is_default,
                })
                .collect();
            let left: Vec<(String, bool)> = crate::skills::normalize_roots(&mine)
                .into_iter()
                .map(|root| (root.path, root.is_default))
                .collect();
            let right: Vec<(String, bool)> = skill_rs::normalize_roots(&theirs)
                .into_iter()
                .map(|root| (root.path, root.is_default))
                .collect();
            assert_eq!(left, right, "{case:?}");
        }
    }
}

#[cfg(test)]
mod agent_write_fixture {
    use super::*;
    use crate::agents::{AgentInput, AgentPatch, AgentWriteError, McpEntry};
    use std::path::PathBuf;

    const SCHEMA: &str = "
        CREATE TABLE agents (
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
    ";

    fn fixture() -> serde_json::Value {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures")
            .join("agent_write.json");
        let text = std::fs::read_to_string(path).expect("fixtures/agent_write.json is readable");
        serde_json::from_str(&text).expect("fixture is JSON")
    }

    fn store() -> Store {
        let conn = rusqlite::Connection::open_in_memory().expect("in-memory database");
        conn.execute_batch(SCHEMA).expect("schema");
        Store { conn }
    }

    /// The agent every case starts from — the same `BASE` the generator posts.
    fn seed(store: &Store) -> Agent {
        store
            .create_agent(AgentInput {
                name: "Seed".to_string(),
                icon: "wrench".to_string(),
                description: "基础描述".to_string(),
                system_prompt: "你是种子智能体。".to_string(),
                tool_names: Some(vec!["read_file".to_string(), "grep".to_string()]),
                skill_names: vec!["cite_sources".to_string()],
                mcp_servers: vec![McpEntry {
                    name: "seed-mcp".to_string(),
                    transport: Some("stdio".to_string()),
                    target: Some("cmd /c echo hi".to_string()),
                    mcp_id: Some(Some("m-seed".to_string())),
                }],
            })
            .expect("the seed agent is valid")
    }

    fn text_of(value: &serde_json::Value, key: &str) -> String {
        value
            .get(key)
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .to_string()
    }

    /// One MCP entry as the schema hands it to the store: a missing key stays
    /// missing, `null` stays `null`, and a wrong type is refused the way pydantic
    /// refuses it.
    fn entry_from(value: &serde_json::Value) -> Result<McpEntry, AgentWriteError> {
        let Some(map) = value.as_object() else {
            return Err(AgentWriteError::Invalid("mcp_servers"));
        };
        let string = |key: &str| -> Result<Option<String>, AgentWriteError> {
            match map.get(key) {
                None => Ok(None),
                Some(serde_json::Value::String(text)) => Ok(Some(text.clone())),
                Some(serde_json::Value::Null) => Ok(None),
                Some(_) => Err(AgentWriteError::Invalid("mcp_servers")),
            }
        };
        let name = match map.get("name") {
            Some(serde_json::Value::String(name)) => name.clone(),
            Some(_) | None => return Err(AgentWriteError::Invalid("name")),
        };
        let mcp_id = match map.get("mcp_id") {
            None => None,
            Some(serde_json::Value::Null) => Some(None),
            Some(serde_json::Value::String(id)) => Some(Some(id.clone())),
            Some(_) => return Err(AgentWriteError::Invalid("mcp_id")),
        };
        Ok(McpEntry {
            name,
            transport: string("transport").map_err(|_| AgentWriteError::Invalid("transport"))?,
            target: string("target").map_err(|_| AgentWriteError::Invalid("target"))?,
            mcp_id,
        })
    }

    /// `AgentUpsertRequest` as FastAPI applies it: the defaults live here, and a
    /// `null` on a list field the model does not allow to be null is a 422.
    fn input_from(payload: &serde_json::Value) -> Result<AgentInput, AgentWriteError> {
        let name = match payload.get("name") {
            Some(serde_json::Value::String(name)) => name.clone(),
            _ => return Err(AgentWriteError::Invalid("name")),
        };
        let entries = match payload.get("mcp_servers") {
            None => Vec::new(),
            Some(serde_json::Value::Null) => return Err(AgentWriteError::Invalid("mcp_servers")),
            Some(serde_json::Value::Array(items)) => {
                items.iter().map(entry_from).collect::<Result<Vec<_>, _>>()?
            }
            Some(_) => return Err(AgentWriteError::Invalid("mcp_servers")),
        };
        let tool_names = match payload.get("tool_names") {
            None | Some(serde_json::Value::Null) => None,
            Some(serde_json::Value::Array(items)) => Some(
                items
                    .iter()
                    .filter_map(serde_json::Value::as_str)
                    .map(str::to_string)
                    .collect(),
            ),
            Some(_) => return Err(AgentWriteError::Invalid("tool_names")),
        };
        let skill_names = match payload.get("skill_names") {
            None => Vec::new(),
            Some(serde_json::Value::Null) => return Err(AgentWriteError::Invalid("skill_names")),
            Some(serde_json::Value::Array(items)) => items
                .iter()
                .filter_map(serde_json::Value::as_str)
                .map(str::to_string)
                .collect(),
            Some(_) => return Err(AgentWriteError::Invalid("skill_names")),
        };
        Ok(AgentInput {
            name,
            icon: text_of(payload, "icon"),
            description: text_of(payload, "description"),
            system_prompt: text_of(payload, "system_prompt"),
            tool_names,
            skill_names,
            mcp_servers: entries,
        })
    }

    /// `AgentUpdateRequest`: absent and `null` are the same for text fields, and the
    /// three list fields carry the third state (`Unset`) the JSON needs `get` for.
    fn patch_from(payload: &serde_json::Value) -> Result<AgentPatch, AgentWriteError> {
        let string = |key: &str| {
            payload
                .get(key)
                .and_then(serde_json::Value::as_str)
                .map(str::to_string)
        };
        let names = |key: &str| -> Result<Patch<Vec<String>>, AgentWriteError> {
            match payload.get(key) {
                None => Ok(Patch::Unset),
                Some(serde_json::Value::Null) => Ok(Patch::Null),
                Some(serde_json::Value::Array(items)) => Ok(Patch::Value(
                    items
                        .iter()
                        .filter_map(serde_json::Value::as_str)
                        .map(str::to_string)
                        .collect(),
                )),
                Some(_) => Err(AgentWriteError::Invalid("mcp_servers")),
            }
        };
        let entries = match payload.get("mcp_servers") {
            None => Patch::Unset,
            Some(serde_json::Value::Null) => Patch::Null,
            Some(serde_json::Value::Array(items)) => {
                Patch::Value(items.iter().map(entry_from).collect::<Result<Vec<_>, _>>()?)
            }
            Some(_) => return Err(AgentWriteError::Invalid("mcp_servers")),
        };
        Ok(AgentPatch {
            name: string("name"),
            icon: string("icon"),
            description: string("description"),
            system_prompt: string("system_prompt"),
            tool_names: names("tool_names")?,
            skill_names: names("skill_names")?,
            mcp_servers: entries,
        })
    }

    /// The row as SQLite holds it, with the clock dropped and the id masked.
    fn stored_row(store: &Store, agent_id: &str, generated: bool) -> Option<serde_json::Value> {
        store
            .conn
            .prepare(
                "SELECT name, icon, description, system_prompt, tool_names,
                        skill_names, mcp_servers, is_builtin FROM agents WHERE agent_id = ?1",
            )
            .expect("statement")
            .query_row([agent_id], |row| {
                Ok(serde_json::json!({
                    "agent_id": if generated { "<generated>" } else { "<target>" },
                    "name": row.get::<_, String>(0)?,
                    "icon": row.get::<_, String>(1)?,
                    "description": row.get::<_, String>(2)?,
                    "system_prompt": row.get::<_, String>(3)?,
                    "tool_names": row.get::<_, Option<String>>(4)?,
                    "skill_names": row.get::<_, String>(5)?,
                    "mcp_servers": row.get::<_, String>(6)?,
                    "is_builtin": row.get::<_, i64>(7)? != 0,
                }))
            })
            .ok()
    }

    fn stamps(store: &Store, agent_id: &str) -> Option<(String, String)> {
        store
            .conn
            .query_row(
                "SELECT created_at, updated_at FROM agents WHERE agent_id = ?1",
                [agent_id],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
            )
            .ok()
    }

    /// The body a page would see: the response shape, with the clock masked.
    fn response_json(agent: &Agent, generated: bool) -> serde_json::Value {
        serde_json::json!({
            "agent_id": if generated { "<generated>" } else { "<target>" },
            "name": agent.name,
            "icon": agent.icon,
            "description": agent.description,
            "system_prompt": agent.system_prompt,
            "tool_names": agent.tool_names,
            "skill_names": agent.skill_names,
            "mcp_servers": agent.mcp_servers,
            "is_builtin": agent.is_builtin,
            "created_at": "<stamp>",
            "updated_at": "<stamp>",
        })
    }

    fn assert_refusal(label: &str, error: &AgentWriteError, expected: &serde_json::Value) {
        assert_eq!(
            i64::from(error.status()),
            expected["status"].as_i64().unwrap_or(0),
            "{label}: status, error: {error}"
        );
        match error {
            AgentWriteError::Invalid(field) => assert_eq!(
                serde_json::json!([field]),
                expected["fields"],
                "{label}: refused field"
            ),
            other => {
                if let Some(detail) = expected["detail"].as_str() {
                    assert_eq!(other.detail(), detail, "{label}: detail");
                }
            }
        }
    }

    /// `uuid4()` as a string: 36 characters, 8-4-4-4-12, lower-case hex.
    fn looks_like_uuid4(text: &str) -> bool {
        let parts: Vec<&str> = text.split('-').collect();
        parts.len() == 5
            && [8, 4, 4, 4, 12]
                == [
                    parts[0].len(),
                    parts[1].len(),
                    parts[2].len(),
                    parts[3].len(),
                    parts[4].len(),
                ]
            && parts.iter().all(|part| {
                part.chars()
                    .all(|character| character.is_ascii_digit() || ('a'..='f').contains(&character))
            })
    }

    #[test]
    fn agent_writes_match_the_routes() {
        let data = fixture();
        let mut checked = 0;
        for case in data["cases"].as_array().expect("cases") {
            let label = case["label"].as_str().unwrap_or("");
            let store = store();
            let seeded = seed(&store);
            let expected = &case["expected"];
            let payload = &case["payload"];
            let target = case["target"].as_str().unwrap_or("");

            // Which row the case is about; `missing` names one that cannot exist.
            let agent_id = match target {
                "seed" => seeded.agent_id.clone(),
                "builtin" => "ask".to_string(),
                "missing" => "11111111-2222-4333-8444-555555555555".to_string(),
                _ => String::new(),
            };
            if target == "builtin" {
                // The route refuses before it deletes, so the row only has to exist
                // and be built in; its text is not this side's business.
                store
                    .conn
                    .execute(
                        "INSERT INTO agents (agent_id, name, is_builtin, created_at, updated_at)
                         VALUES ('ask', 'Ask', 1, '2026-12-11T00:00:00.000000+00:00',
                                 '2026-12-11T00:00:00.000000+00:00')",
                        [],
                    )
                    .expect("built-in row");
            }
            let before = stamps(&store, &agent_id);

            let outcome: Result<Option<Agent>, AgentWriteError> =
                match case["op"].as_str() {
                    Some("create") => input_from(payload)
                        .and_then(|input| store.create_agent(input))
                        .map(Some),
                    Some("update") => patch_from(payload)
                        .and_then(|patch| store.update_agent(&agent_id, patch))
                        .map(Some),
                    Some("delete") => store.delete_agent(&agent_id).map(|()| None),
                    other => panic!("{label}: unknown op {other:?}"),
                };

            match outcome {
                Ok(agent) => {
                    assert_eq!(
                        expected["status"].as_i64(),
                        Some(200),
                        "{label}: unexpected success"
                    );
                    if let Some(agent) = agent {
                        let generated = expected["agent_id_generated"].as_bool().unwrap_or(false);
                        if generated {
                            assert!(
                                looks_like_uuid4(&agent.agent_id),
                                "{label}: {:?} is not a uuid4",
                                agent.agent_id
                            );
                        }
                        assert_eq!(
                            response_json(&agent, generated),
                            expected["value"],
                            "{label}: response"
                        );
                        assert_eq!(
                            stored_row(&store, &agent.agent_id, generated),
                            Some(expected["stored"].clone()),
                            "{label}: stored row"
                        );
                        let after = stamps(&store, &agent.agent_id).expect("stamps");
                        if let Some(kept) = expected["created_at_kept"].as_bool() {
                            assert_eq!(
                                after.0 == before.as_ref().expect("before").0,
                                kept,
                                "{label}: created_at kept"
                            );
                        }
                        if let Some(changed) = expected["updated_at_changed"].as_bool() {
                            assert_eq!(
                                after.1 != before.as_ref().expect("before").1,
                                changed,
                                "{label}: updated_at changed"
                            );
                        }
                    } else {
                        assert_eq!(
                            expected["stored"],
                            serde_json::Value::Null,
                            "{label}: row gone"
                        );
                        // The second delete is the interesting one: nothing is left.
                        let second = store.delete_agent(&agent_id).expect_err("the row is gone");
                        assert_eq!(
                            i64::from(second.status()),
                            expected["second_status"].as_i64().unwrap_or(0),
                            "{label}: second delete"
                        );
                        assert_eq!(
                            second.detail(),
                            expected["second_body"]["detail"].as_str().unwrap_or(""),
                            "{label}: second delete detail"
                        );
                    }
                }
                Err(error) => {
                    assert!(
                        expected["status"].as_i64() != Some(200),
                        "{label}: unexpected refusal: {error}"
                    );
                    assert_refusal(label, &error, expected);
                    // A refusal writes nothing: the row is either untouched or absent.
                    // The built-in case is the exception: the fixture's row is the one
                    // the source seeds, and this side only needed one to refuse.
                    if let Some(wanted) = expected["stored"].as_object()
                        && target != "builtin"
                    {
                        let stored = stored_row(&store, &agent_id, false).expect("row kept");
                        assert_eq!(
                            stored,
                            serde_json::Value::Object(wanted.clone()),
                            "{label}: stored row"
                        );
                    }
                }
            }
            checked += 1;
        }
        assert_eq!(checked, data["cases"].as_array().expect("cases").len());
        assert!(checked >= 45, "every case ran: {checked}");
    }

    /// A name that is only whitespace passes `min_length` and is a legal agent. The
    /// page trims before sending, so this is about the schema, not the form.
    #[test]
    fn a_blank_name_is_still_a_name() {
        let store = store();
        let created = store
            .create_agent(AgentInput {
                name: "   ".to_string(),
                ..AgentInput::default()
            })
            .expect("the schema has no rule against it");
        assert_eq!(created.name, "   ");
    }

    /// The three JSON columns are written the way `json.dumps` writes them: `", "`
    /// between items and `\uXXXX` for everything outside ASCII.
    #[test]
    fn json_columns_are_python_json() {
        let store = store();
        let created = store
            .create_agent(AgentInput {
                name: "A".to_string(),
                tool_names: Some(vec!["read_file".to_string(), "web搜索".to_string()]),
                skill_names: vec!["a\tb".to_string()],
                mcp_servers: vec![McpEntry {
                    name: "srv".to_string(),
                    target: Some("https://例子.cn/mcp".to_string()),
                    mcp_id: Some(None),
                    ..McpEntry::default()
                }],
                ..AgentInput::default()
            })
            .expect("valid");
        let row = stored_row(&store, &created.agent_id, true).expect("row");
        assert_eq!(
            row["tool_names"],
            serde_json::json!("[\"read_file\", \"web\\u641c\\u7d22\"]")
        );
        assert_eq!(row["skill_names"], serde_json::json!("[\"a\\tb\"]"));
        assert_eq!(
            row["mcp_servers"],
            serde_json::json!(
                "[{\"name\": \"srv\", \"transport\": \"stdio\", \"target\": \"https://\\u4f8b\\u5b50.cn/mcp\", \"mcp_id\": null}]"
            )
        );
    }
}

#[cfg(test)]
mod llm_write_fixture {
    use super::*;
    use crate::llm::{LlmWriteError, ModelInput, ModelPatch, ProviderInput, ProviderPatch};
    use serde_json::{Value, json};
    use std::path::PathBuf;

    const SCHEMA: &str = "
        CREATE TABLE providers (
            provider_id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            protocol TEXT NOT NULL,
            base_url TEXT NOT NULL DEFAULT '',
            api_key TEXT NOT NULL DEFAULT '',
            rpm_limit INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );
        CREATE TABLE models (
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

    const MISSING: &str = "11111111-2222-4333-8444-555555555555";

    fn fixture() -> Value {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures")
            .join("llm_write.json");
        let text = std::fs::read_to_string(path).expect("fixtures/llm_write.json is readable");
        serde_json::from_str(&text).expect("fixture is JSON")
    }

    fn store() -> Store {
        let conn = rusqlite::Connection::open_in_memory().expect("in-memory database");
        conn.execute_batch(SCHEMA).expect("schema");
        Store { conn }
    }

    /// pydantic's `int` in lax mode: a JSON integer, an integral float, a bool, or
    /// a string that parses. Anything else is the 422 the schema answers with.
    fn json_int(value: &Value) -> Result<i64, ()> {
        match value {
            Value::Bool(flag) => Ok(i64::from(*flag)),
            Value::Number(number) => {
                if let Some(int) = number.as_i64() {
                    return Ok(int);
                }
                match number.as_f64() {
                    Some(float) if float.fract() == 0.0 && float.abs() < 9.0e18 => Ok(float as i64),
                    _ => Err(()),
                }
            }
            Value::String(text) => text.trim().parse::<i64>().map_err(|_| ()),
            _ => Err(()),
        }
    }

    /// pydantic's `bool` in lax mode, for the "yes" the fixture sends.
    fn json_bool(value: &Value) -> Result<bool, ()> {
        match value {
            Value::Bool(flag) => Ok(*flag),
            Value::Number(number) => Ok(number.as_f64().unwrap_or(0.0) != 0.0),
            Value::String(text) => match text.trim().to_lowercase().as_str() {
                "1" | "true" | "t" | "yes" | "y" | "on" => Ok(true),
                "0" | "false" | "f" | "no" | "n" | "off" => Ok(false),
                _ => Err(()),
            },
            _ => Err(()),
        }
    }

    fn text_of(payload: &Value, key: &str, default: &str) -> Result<String, LlmWriteError> {
        match payload.get(key) {
            None => Ok(default.to_string()),
            Some(Value::String(text)) => Ok(text.clone()),
            Some(_) => Err(LlmWriteError::Invalid("protocol")),
        }
    }

    /// `ProviderCreateRequest` as FastAPI applies it.
    fn provider_input_from(payload: &Value) -> Result<ProviderInput, LlmWriteError> {
        let name = match payload.get("name") {
            Some(Value::String(name)) => name.clone(),
            _ => return Err(LlmWriteError::Invalid("name")),
        };
        let protocol = text_of(payload, "protocol", "openai-compatible")?;
        let base_url = text_of(payload, "base_url", "")?;
        let api_key = text_of(payload, "api_key", "")?;
        let rpm_limit = match payload.get("rpm_limit") {
            None => 0,
            Some(value) => json_int(value).map_err(|_| LlmWriteError::Invalid("rpm_limit"))?,
        };
        Ok(ProviderInput {
            name,
            protocol,
            base_url,
            api_key,
            rpm_limit,
        })
    }

    /// `ProviderUpdateRequest`: three states per field, and the model's own idea of
    /// what `null` means is the route's business, not this parser's.
    fn provider_patch_from(payload: &Value) -> Result<ProviderPatch, LlmWriteError> {
        let optional_text = |key: &str| -> Result<Option<String>, LlmWriteError> {
            match payload.get(key) {
                None | Some(Value::Null) => Ok(None),
                Some(Value::String(text)) => Ok(Some(text.clone())),
                Some(_) => Err(LlmWriteError::Invalid("protocol")),
            }
        };
        let text_patch = |key: &str| -> Result<Patch<String>, LlmWriteError> {
            match payload.get(key) {
                None => Ok(Patch::Unset),
                Some(Value::Null) => Ok(Patch::Null),
                Some(Value::String(text)) => Ok(Patch::Value(text.clone())),
                Some(_) => Err(LlmWriteError::Invalid("protocol")),
            }
        };
        let rpm = match payload.get("rpm_limit") {
            None => Patch::Unset,
            Some(Value::Null) => Patch::Null,
            Some(value) => Patch::Value(json_int(value).map_err(|_| LlmWriteError::Invalid("rpm_limit"))?),
        };
        Ok(ProviderPatch {
            name: optional_text("name")?,
            protocol: text_patch("protocol")?,
            base_url: text_patch("base_url")?,
            api_key: optional_text("api_key")?,
            rpm_limit: rpm,
        })
    }

    fn model_input_from(payload: &Value) -> Result<ModelInput, LlmWriteError> {
        let name = match payload.get("name") {
            Some(Value::String(name)) => name.clone(),
            _ => return Err(LlmWriteError::Invalid("name")),
        };
        let provider_id = match payload.get("provider_id") {
            Some(Value::String(id)) => id.clone(),
            _ => return Err(LlmWriteError::Invalid("provider_id")),
        };
        let flag = |key: &str, default: bool| -> Result<bool, LlmWriteError> {
            match payload.get(key) {
                None => Ok(default),
                Some(value) => json_bool(value).map_err(|_| LlmWriteError::Invalid(key_static(key))),
            }
        };
        let limit = |key: &str| -> Result<i64, LlmWriteError> {
            match payload.get(key) {
                None => Ok(0),
                Some(value) => json_int(value).map_err(|_| LlmWriteError::Invalid(key_static(key))),
            }
        };
        Ok(ModelInput {
            name,
            provider_id,
            supports_tool_calls: flag("supports_tool_calls", true)?,
            supports_image_input: flag("supports_image_input", false)?,
            thinking_mode: flag("thinking_mode", false)?,
            max_input_tokens: limit("max_input_tokens")?,
            max_output_tokens: limit("max_output_tokens")?,
        })
    }

    /// The two token fields are the only ones the fixture refuses, so the field name
    /// can be static.
    fn key_static(key: &str) -> &'static str {
        match key {
            "max_input_tokens" => "max_input_tokens",
            "max_output_tokens" => "max_output_tokens",
            "supports_tool_calls" | "supports_image_input" | "thinking_mode" => "flag",
            _ => "flag",
        }
    }

    fn model_patch_from(payload: &Value) -> Result<ModelPatch, LlmWriteError> {
        let text = |key: &str| -> Result<Option<String>, LlmWriteError> {
            match payload.get(key) {
                None | Some(Value::Null) => Ok(None),
                Some(Value::String(text)) => Ok(Some(text.clone())),
                Some(_) => Err(LlmWriteError::Invalid("provider_id")),
            }
        };
        let flag = |key: &str| -> Result<Option<bool>, LlmWriteError> {
            match payload.get(key) {
                None | Some(Value::Null) => Ok(None),
                Some(value) => {
                    json_bool(value).map(Some).map_err(|_| LlmWriteError::Invalid("flag"))
                }
            }
        };
        let limit = |key: &str| -> Result<Option<i64>, LlmWriteError> {
            match payload.get(key) {
                None | Some(Value::Null) => Ok(None),
                Some(value) => json_int(value)
                    .map(Some)
                    .map_err(|_| LlmWriteError::Invalid(key_static(key))),
            }
        };
        Ok(ModelPatch {
            name: text("name")?,
            provider_id: text("provider_id")?,
            supports_tool_calls: flag("supports_tool_calls")?,
            supports_image_input: flag("supports_image_input")?,
            thinking_mode: flag("thinking_mode")?,
            max_input_tokens: limit("max_input_tokens")?,
            max_output_tokens: limit("max_output_tokens")?,
        })
    }

    /// Seed the four endpoints and two models the generator seeds through the routes.
    fn seed(store: &Store, data: &Value) -> (Vec<Provider>, Vec<Model>) {
        let mut providers = Vec::new();
        for item in data["seed_providers"].as_array().expect("seed_providers") {
            let input = provider_input_from(item).expect("the seed is valid");
            providers.push(store.create_provider(input).expect("the seed is accepted"));
        }
        let mut models = Vec::new();
        for (name, index) in [("seed-model", 0usize), ("other-model", 1)] {
            models.push(
                store
                    .create_model(ModelInput {
                        name: name.to_string(),
                        provider_id: providers[index].provider_id.clone(),
                        ..ModelInput::default()
                    })
                    .expect("the seed model is accepted"),
            );
        }
        (providers, models)
    }

    fn symbols(providers: &[Provider]) -> [(&'static str, String); 4] {
        [
            ("<seed>", providers[0].provider_id.clone()),
            ("<other>", providers[1].provider_id.clone()),
            ("<spare>", providers[2].provider_id.clone()),
            ("<local>", providers[3].provider_id.clone()),
        ]
    }

    fn symbol_of(id: &str, providers: &[Provider]) -> String {
        for (symbol, real) in symbols(providers) {
            if real == id {
                return symbol.to_string();
            }
        }
        id.to_string()
    }

    fn provider_response(provider: &Provider, generated: bool) -> Value {
        json!({
            "provider_id": if generated { "<generated>" } else { "<target>" },
            "name": provider.name,
            "protocol": provider.protocol,
            "base_url": provider.base_url,
            "rpm_limit": provider.rpm_limit,
            "model_count": provider.model_count,
            "created_at": "<stamp>",
            "updated_at": "<stamp>",
        })
    }

    fn model_response(model: &Model, generated: bool, providers: &[Provider]) -> Value {
        json!({
            "model_id": if generated { "<generated>" } else { "<target>" },
            "name": model.name,
            "provider_id": symbol_of(&model.provider_id, providers),
            "provider_name": model.provider_name,
            "protocol": model.protocol,
            "base_url": model.base_url,
            "supports_tool_calls": model.supports_tool_calls,
            "supports_image_input": model.supports_image_input,
            "thinking_mode": model.thinking_mode,
            "max_input_tokens": model.max_input_tokens,
            "max_output_tokens": model.max_output_tokens,
            "created_at": "<stamp>",
            "updated_at": "<stamp>",
        })
    }

    /// The provider row as SQLite holds it, with the key reduced to its length.
    fn stored_provider(store: &Store, id: &str, generated: bool) -> Value {
        let row = store.conn.query_row(
            "SELECT name, protocol, base_url, length(api_key), rpm_limit
             FROM providers WHERE provider_id = ?1",
            [id],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, i64>(4)?,
                ))
            },
        );
        match row {
            Ok((name, protocol, base_url, key_length, rpm_limit)) => json!({
                "provider_id": if generated { "<generated>" } else { "<target>" },
                "name": name,
                "protocol": protocol,
                "base_url": base_url,
                "api_key": format!("<key:{key_length}>"),
                "rpm_limit": rpm_limit,
                "created_at": "<stamp>",
                "updated_at": "<stamp>",
            }),
            Err(_) => Value::Null,
        }
    }

    fn stored_model(store: &Store, id: &str, generated: bool, providers: &[Provider]) -> Value {
        let row = store.conn.query_row(
            "SELECT name, provider_id, supports_tool_calls, supports_image_input,
                    thinking_mode, max_input_tokens, max_output_tokens
             FROM models WHERE model_id = ?1",
            [id],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)? != 0,
                    row.get::<_, i64>(3)? != 0,
                    row.get::<_, i64>(4)? != 0,
                    row.get::<_, i64>(5)?,
                    row.get::<_, i64>(6)?,
                ))
            },
        );
        match row {
            Ok((name, provider_id, tools, images, thinking, input, output)) => json!({
                "model_id": if generated { "<generated>" } else { "<target>" },
                "name": name,
                "provider_id": symbol_of(&provider_id, providers),
                "supports_tool_calls": tools,
                "supports_image_input": images,
                "thinking_mode": thinking,
                "max_input_tokens": input,
                "max_output_tokens": output,
                "created_at": "<stamp>",
                "updated_at": "<stamp>",
            }),
            Err(_) => Value::Null,
        }
    }

    fn stamps(store: &Store, provider_side: bool, id: &str) -> Option<(String, String)> {
        let sql = if provider_side {
            "SELECT created_at, updated_at FROM providers WHERE provider_id = ?1"
        } else {
            "SELECT created_at, updated_at FROM models WHERE model_id = ?1"
        };
        store
            .conn
            .query_row(sql, [id], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .ok()
    }

    fn assert_refusal(label: &str, error: &LlmWriteError, expected: &Value) {
        assert_eq!(
            i64::from(error.status()),
            expected["status"].as_i64().unwrap_or(0),
            "{label}: status, error: {error}"
        );
        match error {
            LlmWriteError::Invalid(field) => {
                // `model_name` is this side's tag for "the model's `name` field",
                // which pydantic reports under the same key as the provider's.
                let reported = if *field == "model_name" { "name" } else { *field };
                assert_eq!(json!([reported]), expected["fields"], "{label}: refused field");
            }
            other => {
                if let Some(detail) = expected["detail"].as_str() {
                    assert_eq!(other.detail(), detail, "{label}: detail");
                }
            }
        }
    }

    #[test]
    fn llm_writes_match_the_routes() {
        let data = fixture();
        let mut checked = 0;
        for case in data["cases"].as_array().expect("cases") {
            let label = case["label"].as_str().unwrap_or("");
            let kind = case["kind"].as_str().unwrap_or("");
            let op = case["op"].as_str().unwrap_or("");
            let target = case["target"].as_str().unwrap_or("");
            let expected = &case["expected"];
            let store = store();
            let (providers, models) = seed(&store, &data);

            let provider_side = kind == "provider";
            let mut generated = false;
            let mut id = match (provider_side, target) {
                (true, "seed") => providers[0].provider_id.clone(),
                (true, "other") => providers[1].provider_id.clone(),
                (true, "spare") => providers[2].provider_id.clone(),
                (true, "local") => providers[3].provider_id.clone(),
                (false, "model") => models[0].model_id.clone(),
                (false, "other-model") => models[1].model_id.clone(),
                (_, "missing") => MISSING.to_string(),
                (_, "create") => String::new(),
                other => panic!("{label}: unknown target {other:?}"),
            };
            let before = stamps(&store, provider_side, &id);

            // The payload carries provider symbols; the store gets this run's ids.
            let mut payload = case["payload"].clone();
            if let Some(Value::String(text)) = payload.get("provider_id").cloned()
                && text.starts_with('<')
                && text != "<missing>"
                && let Some((_, real)) = symbols(&providers)
                    .iter()
                    .find(|(symbol, _)| *symbol == text.as_str())
            {
                payload["provider_id"] = json!(real);
            } else if payload.get("provider_id") == Some(&json!("<missing>")) {
                payload["provider_id"] = json!(MISSING);
            }

            let mut outcome: Result<Value, LlmWriteError> = match (provider_side, op) {
                (true, "create") => provider_input_from(&payload)
                    .and_then(|input| store.create_provider(input))
                    .map(|provider| {
                        generated = true;
                        id = provider.provider_id.clone();
                        provider_response(&provider, true)
                    }),
                (true, "update") => provider_patch_from(&payload)
                    .and_then(|patch| store.update_provider(&id, patch))
                    .map(|provider| provider_response(&provider, false)),
                (true, "delete") => store.delete_provider(&id).map(|()| {
                    json!({"provider_id": "<target>", "deleted": true})
                }),
                (false, "create") => model_input_from(&payload)
                    .and_then(|input| store.create_model(input))
                    .map(|model| {
                        generated = true;
                        id = model.model_id.clone();
                        model_response(&model, true, &providers)
                    }),
                (false, "update") => model_patch_from(&payload)
                    .and_then(|patch| store.update_model(&id, patch))
                    .map(|model| model_response(&model, false, &providers)),
                (false, "delete") => store
                    .delete_model(&id)
                    .map(|()| json!({"model_id": "<target>", "deleted": true})),
                other => panic!("{label}: unknown operation {other:?}"),
            };

            match &mut outcome {
                Ok(value) => {
                    assert_eq!(
                        expected["status"].as_i64(),
                        Some(200),
                        "{label}: unexpected success"
                    );
                    assert_eq!(*value, expected["value"], "{label}: response");
                    let stored = if provider_side {
                        stored_provider(&store, &id, generated)
                    } else {
                        stored_model(&store, &id, generated, &providers)
                    };
                    assert_eq!(stored, expected["stored"], "{label}: stored row");
                    if op == "delete" {
                        let mut second = if provider_side {
                            store.delete_provider(&id).map(|()| Value::Null)
                        } else {
                            store.delete_model(&id).map(|()| Value::Null)
                        };
                        match &mut second {
                            Err(error) => {
                                assert_eq!(
                                    i64::from(error.status()),
                                    expected["second_status"].as_i64().unwrap_or(0),
                                    "{label}: second delete"
                                );
                                assert_eq!(
                                    json!({"detail": error.detail()}),
                                    expected["second_body"],
                                    "{label}: second delete body"
                                );
                            }
                            Ok(_) => panic!("{label}: the row was still there"),
                        }
                    } else if let Some(kept) = expected["created_at_kept"].as_bool() {
                        let after = stamps(&store, provider_side, &id).expect("stamps");
                        assert_eq!(after.0 == before.as_ref().expect("before").0, kept, "{label}: created_at kept");
                        if let Some(changed) = expected["updated_at_changed"].as_bool() {
                            assert_eq!(
                                after.1 != before.as_ref().expect("before").1,
                                changed,
                                "{label}: updated_at changed"
                            );
                        }
                    }
                }
                Err(error) => {
                    assert_ne!(expected["status"].as_i64(), Some(200), "{label}: unexpected refusal");
                    assert_refusal(label, error, expected);
                    if let Some(stored) = expected["stored"].as_object() {
                        let actual = if provider_side {
                            stored_provider(&store, &id, false)
                        } else {
                            stored_model(&store, &id, false, &providers)
                        };
                        assert_eq!(
                            actual,
                            Value::Object(stored.clone()),
                            "{label}: the refusal left the row alone"
                        );
                    }
                }
            }
            checked += 1;
        }
        assert_eq!(checked, data["cases"].as_array().expect("cases").len());
        assert!(checked >= 65, "every case ran: {checked}");
    }

    /// The spellings the source folds, and the URL normalisation the endpoint
    /// identity depends on. Neither has a fixture row of its own.
    #[test]
    fn protocol_spellings_and_endpoint_keys() {
        assert_eq!(canonical_protocol(" Claude "), "anthropic");
        assert_eq!(canonical_protocol("OpenAI-Compatible"), "openai");
        assert_eq!(canonical_protocol("openai.compatible"), "openai");
        assert_eq!(canonical_protocol("  "), "openai");
        assert_eq!(canonical_protocol("mistral"), "mistral");

        // One endpoint, one budget: the empty URL resolves to the default one, and
        // an OpenAI-compatible URL always ends in `/v1`.
        assert_eq!(
            bucket_key("openai", ""),
            bucket_key("openai", "http://127.0.0.1:12434/v1/")
        );
        assert_eq!(bucket_key("openai", "http://x"), bucket_key("openai", "http://x/v1"));
        // A protocol that posts to a fixed endpoint keeps the URL as typed.
        assert_ne!(bucket_key("gemini", ""), bucket_key("openai", ""));
        assert_eq!(bucket_key("gemini", "  https://g/ "), "gemini|https://g");
    }
}

#[cfg(test)]
mod mcp_write_fixture {
    use super::*;
    use crate::mcp::{MCP_TRANSPORTS, McpServerInput, McpServerPatch, McpWriteError};
    use serde_json::{Value, json};
    use std::path::PathBuf;

    const SCHEMA: &str = "
        CREATE TABLE mcp_servers (
            mcp_id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            description TEXT NOT NULL DEFAULT '',
            transport TEXT NOT NULL DEFAULT 'stdio',
            target TEXT NOT NULL DEFAULT '',
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );
    ";

    const MISSING: &str = "11111111-2222-4333-8444-555555555555";

    fn fixture() -> Value {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures")
            .join("mcp_write.json");
        let text = std::fs::read_to_string(path).expect("fixtures/mcp_write.json is readable");
        serde_json::from_str(&text).expect("fixture is JSON")
    }

    fn store() -> Store {
        let conn = rusqlite::Connection::open_in_memory().expect("in-memory database");
        conn.execute_batch(SCHEMA).expect("schema");
        Store { conn }
    }

    /// `McpServerUpsertRequest`: every string field refuses `null`, and `name` has a
    /// floor of one character.
    fn input_from(payload: &Value) -> Result<McpServerInput, McpWriteError> {
        let text = |key: &str, default: &str| -> Result<String, McpWriteError> {
            match payload.get(key) {
                None => Ok(default.to_string()),
                Some(Value::String(text)) => Ok(text.clone()),
                Some(_) => Err(McpWriteError::Invalid(field_name(key))),
            }
        };
        let name = match payload.get("name") {
            Some(Value::String(name)) => name.clone(),
            _ => return Err(McpWriteError::Invalid("name")),
        };
        Ok(McpServerInput {
            name,
            description: text("description", "")?,
            transport: text("transport", "stdio")?,
            target: text("target", "")?,
        })
    }

    /// `McpServerUpdateRequest`: `null` and "absent" are the same thing — unchanged.
    fn patch_from(payload: &Value) -> Result<McpServerPatch, McpWriteError> {
        let text = |key: &str| -> Result<Option<String>, McpWriteError> {
            match payload.get(key) {
                None | Some(Value::Null) => Ok(None),
                Some(Value::String(text)) => Ok(Some(text.clone())),
                Some(_) => Err(McpWriteError::Invalid(field_name(key))),
            }
        };
        Ok(McpServerPatch {
            name: text("name")?,
            description: text("description")?,
            transport: text("transport")?,
            target: text("target")?,
        })
    }

    fn field_name(key: &str) -> &'static str {
        match key {
            "name" => "name",
            "description" => "description",
            "transport" => "transport",
            "target" => "target",
            _ => "name",
        }
    }

    fn server_json(server: &McpServer, generated: bool) -> Value {
        json!({
            "mcp_id": if generated { "<generated>" } else { "<target>" },
            "name": server.name,
            "description": server.description,
            "transport": server.transport,
            "target": server.target,
            "created_at": "<stamp>",
            "updated_at": "<stamp>",
        })
    }

    fn stored(store: &Store, id: &str, generated: bool) -> Value {
        let row = store.conn.query_row(
            "SELECT name, description, transport, target FROM mcp_servers WHERE mcp_id = ?1",
            [id],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                ))
            },
        );
        match row {
            Ok((name, description, transport, target)) => json!({
                "mcp_id": if generated { "<generated>" } else { "<target>" },
                "name": name,
                "description": description,
                "transport": transport,
                "target": target,
                "created_at": "<stamp>",
                "updated_at": "<stamp>",
            }),
            Err(_) => Value::Null,
        }
    }

    fn stamps(store: &Store, id: &str) -> Option<(String, String)> {
        store
            .conn
            .query_row(
                "SELECT created_at, updated_at FROM mcp_servers WHERE mcp_id = ?1",
                [id],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
            )
            .ok()
    }

    #[test]
    fn mcp_writes_match_the_routes() {
        let data = fixture();
        assert_eq!(
            json!(MCP_TRANSPORTS),
            data["transports"],
            "the refusal lists these in this order"
        );
        let mut checked = 0;
        for case in data["cases"].as_array().expect("cases") {
            let label = case["label"].as_str().unwrap_or("");
            let op = case["op"].as_str().unwrap_or("");
            let target = case["target"].as_str().unwrap_or("");
            let expected = &case["expected"];
            let store = store();

            let mut seed_ids = Vec::new();
            for item in data["seed"].as_array().expect("seed") {
                seed_ids.push(
                    store
                        .create_mcp_server(input_from(item).expect("the seed is valid"))
                        .expect("the seed is accepted")
                        .mcp_id,
                );
            }

            let mut generated = false;
            let mut id = match target {
                "seed" => seed_ids[0].clone(),
                "remote" => seed_ids[1].clone(),
                "missing" => MISSING.to_string(),
                "create" => String::new(),
                other => panic!("{label}: unknown target {other:?}"),
            };
            let before = stamps(&store, &id);
            let payload = case["payload"].clone();

            let outcome: Result<Value, McpWriteError> = match op {
                "create" => input_from(&payload)
                    .and_then(|input| store.create_mcp_server(input))
                    .map(|server| {
                        generated = true;
                        id = server.mcp_id.clone();
                        server_json(&server, true)
                    }),
                "update" => patch_from(&payload)
                    .and_then(|patch| store.update_mcp_server(&id, patch))
                    .map(|server| server_json(&server, false)),
                "delete" => store
                    .delete_mcp_server(&id)
                    .map(|()| json!({"mcp_id": "<target>", "deleted": true})),
                other => panic!("{label}: unknown op {other:?}"),
            };

            match outcome {
                Ok(value) => {
                    assert_eq!(
                        expected["status"].as_i64(),
                        Some(200),
                        "{label}: unexpected success"
                    );
                    assert_eq!(value, expected["value"], "{label}: response");
                    assert_eq!(
                        stored(&store, &id, generated),
                        expected["stored"],
                        "{label}: stored row"
                    );
                    if op == "delete" {
                        match store.delete_mcp_server(&id) {
                            Err(error) => {
                                assert_eq!(
                                    i64::from(error.status()),
                                    expected["second_status"].as_i64().unwrap_or(0),
                                    "{label}: second delete"
                                );
                                assert_eq!(
                                    json!({"detail": error.detail()}),
                                    expected["second_body"],
                                    "{label}: second delete body"
                                );
                            }
                            Ok(()) => panic!("{label}: the row was still there"),
                        }
                    } else if let Some(kept) = expected["created_at_kept"].as_bool() {
                        let after = stamps(&store, &id).expect("stamps");
                        assert_eq!(
                            after.0 == before.as_ref().expect("before").0,
                            kept,
                            "{label}: created_at kept"
                        );
                        if let Some(changed) = expected["updated_at_changed"].as_bool() {
                            assert_eq!(
                                after.1 != before.as_ref().expect("before").1,
                                changed,
                                "{label}: updated_at changed"
                            );
                        }
                    }
                }
                Err(error) => {
                    assert_ne!(expected["status"].as_i64(), Some(200), "{label}: unexpected refusal");
                    assert_eq!(
                        i64::from(error.status()),
                        expected["status"].as_i64().unwrap_or(0),
                        "{label}: status, error: {error}"
                    );
                    match &error {
                        McpWriteError::Invalid(field) => {
                            assert_eq!(json!([field]), expected["fields"], "{label}: field")
                        }
                        other => {
                            if let Some(detail) = expected["detail"].as_str() {
                                assert_eq!(other.detail(), detail, "{label}: detail");
                            }
                        }
                    }
                    if let Some(row) = expected["stored"].as_object() {
                        assert_eq!(
                            stored(&store, &id, false),
                            Value::Object(row.clone()),
                            "{label}: the refusal left the row alone"
                        );
                    }
                }
            }
            checked += 1;
        }
        assert_eq!(checked, data["cases"].as_array().expect("cases").len());
        assert!(checked >= 30, "every case ran: {checked}");
    }
}

#[cfg(test)]
mod mcp_selection_fixture {
    use super::*;
    use crate::agents::{
        LEGACY_MCP_PREFIX, McpEntry, legacy_mcp_id, resolve_mcp_servers, split_mcp_servers,
        update_entries_json,
    };
    use serde_json::{Value, json};
    use std::path::PathBuf;

    fn fixture() -> Value {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures")
            .join("mcp_selection.json");
        let text = std::fs::read_to_string(path).expect("fixtures/mcp_selection.json is readable");
        serde_json::from_str(&text).expect("fixture is JSON")
    }

    fn text_of(value: &Value, key: &str) -> String {
        value[key].as_str().unwrap_or_default().to_string()
    }

    fn server_from(value: &Value) -> McpServer {
        McpServer {
            mcp_id: text_of(value, "mcp_id"),
            name: text_of(value, "name"),
            description: text_of(value, "description"),
            transport: text_of(value, "transport"),
            target: text_of(value, "target"),
            created_at: text_of(value, "created_at"),
            updated_at: text_of(value, "updated_at"),
        }
    }

    /// The entry as `resolveMcpServers` returns it: a key is present only when the
    /// entry carries it, which is what decides whether `PUT` writes it at all.
    fn entry_json(entry: &McpEntry) -> Value {
        let mut map = serde_json::Map::new();
        map.insert("name".to_string(), json!(entry.name));
        if let Some(transport) = &entry.transport {
            map.insert("transport".to_string(), json!(transport));
        }
        if let Some(target) = &entry.target {
            map.insert("target".to_string(), json!(target));
        }
        if let Some(id) = &entry.mcp_id {
            map.insert("mcp_id".to_string(), json!(id));
        }
        Value::Object(map)
    }

    #[test]
    fn mcp_selection_matches_the_editor() {
        let data = fixture();
        assert_eq!(
            LEGACY_MCP_PREFIX,
            data["legacy_prefix"].as_str().expect("prefix"),
            "the check list's orphan ids are built from this"
        );
        assert_eq!(legacy_mcp_id("X"), "legacy::X");

        let servers: Vec<McpServer> = data["servers"]
            .as_array()
            .expect("servers")
            .iter()
            .map(server_from)
            .collect();
        let mut checked = 0;
        for case in data["cases"].as_array().expect("cases") {
            let label = case["label"].as_str().unwrap_or("");
            let entries: Vec<Value> = match case.get("entries") {
                None | Some(Value::Null) => Vec::new(),
                Some(Value::Array(items)) => items.clone(),
                other => panic!("{label}: entries is not a list: {other:?}"),
            };

            let split = split_mcp_servers(&entries, &servers);
            assert_eq!(
                json!(split.selection),
                case["split_selection"],
                "{label}: the ticks after opening"
            );
            let legacy: Vec<Value> = split
                .legacy
                .iter()
                .map(|entry| {
                    json!({
                        "name": entry.name,
                        "transport": entry.transport,
                        "target": entry.target,
                    })
                })
                .collect();
            assert_eq!(Value::Array(legacy), case["legacy"], "{label}: orphans");

            let selection: Vec<String> = case["selection"]
                .as_array()
                .expect("selection")
                .iter()
                .map(|id| id.as_str().expect("id").to_string())
                .collect();
            let resolved = resolve_mcp_servers(&selection, &servers, &split.legacy);
            assert_eq!(
                json!(resolved.iter().map(entry_json).collect::<Vec<_>>()),
                case["resolved"],
                "{label}: the snapshot the form posts"
            );
            assert_eq!(
                update_entries_json(&resolved),
                case["stored"].as_str().expect("stored"),
                "{label}: the column text"
            );
            checked += 1;
        }
        assert_eq!(checked, data["cases"].as_array().expect("cases").len());
        assert!(checked >= 26, "every case ran: {checked}");
    }
}

/// The manual trigger, judged against the route that performs it.
///
/// `gen_schedule_run.py` runs `POST /api/schedules/{id}/run` once per case on a fresh
/// database, with the real `launch_task` and only its thread stubbed out — so a
/// `failed` row is a real refusal and a `started` row is a real success. This port
/// does not fire anything: `plan_manual_run` answers the same question as a read,
/// and the comparison is sentence for sentence, because those sentences are what an
/// operator sees in the run history long after the request is gone.
#[cfg(test)]
mod schedule_run_fixture {
    use super::*;
    use std::path::PathBuf;

    fn fixture() -> serde_json::Value {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures")
            .join("schedule_run.json");
        let text = std::fs::read_to_string(path).expect("fixtures/schedule_run.json is readable");
        serde_json::from_str(&text).expect("fixture is JSON")
    }

    /// The rows as they were **before** the route fired: the dump is taken at that
    /// moment, so replaying it gives the plan exactly the world the route saw.
    fn store(case: &serde_json::Value) -> Store {
        let dump = case["dump_sql"]
            .as_str()
            .expect("dump_sql is a string")
            .to_string();
        let conn = rusqlite::Connection::open_in_memory().expect("in-memory database");
        conn.execute_batch(&dump).expect("the fixture dump replays");
        Store { conn }
    }

    fn count(store: &Store, table: &str) -> i64 {
        store
            .conn
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| row.get(0))
            .expect("count")
    }

    #[test]
    fn plans_match_what_the_route_did() {
        let data = fixture();
        let cases = data["cases"].as_array().expect("cases");
        assert!(cases.len() >= 12, "every case runs: {}", cases.len());

        for case in cases {
            let label = case["name"].as_str().expect("name");
            let store = store(case);
            let outcome = &case["outcome"];
            let schedule_id = case["schedule_id"].as_str().expect("schedule_id");
            let schedule = store
                .get_schedule(schedule_id)
                .expect("read runs")
                .expect("the fixture's row replays");

            // The plan is a read model: it may not create the session the route
            // creates (that write is the executor's, and this window has none).
            let before = (
                count(&store, "sessions"),
                count(&store, "tasks"),
                count(&store, "schedule_runs"),
            );
            let plan = store.plan_manual_run(&schedule).expect("plan runs");
            let after = (
                count(&store, "sessions"),
                count(&store, "tasks"),
                count(&store, "schedule_runs"),
            );
            assert_eq!(before, after, "{label}: the plan writes nothing");

            // A manual trigger is `manual` even when it never reaches the launch.
            assert_eq!(
                outcome["trigger"],
                serde_json::json!("manual"),
                "{label}: trigger"
            );
            let error = || outcome["error"].as_str().unwrap_or("").to_string();
            // What the card prints: only a refusal gets a line. A skip is already a
            // badge ("运行中"), and a ready schedule has nothing to warn about.
            let expected_line = match outcome["status"].as_str().expect("status") {
                "failed" => Some(error()),
                _ => None,
            };
            assert_eq!(
                plan.blocker().map(str::to_string),
                expected_line,
                "{label}: the card's line"
            );
            match outcome["status"].as_str().expect("status") {
                "skipped" => {
                    assert_eq!(
                        plan,
                        ManualRunPlan::Skipped { error: error() },
                        "{label}: a run in flight is skipped, not launched"
                    );
                    assert_eq!(outcome["sessions_created"], 0, "{label}: no session");
                }
                "failed" => {
                    assert_eq!(
                        plan,
                        ManualRunPlan::Blocked { error: error() },
                        "{label}: the sentence the run history would show"
                    );
                    // The route still opened a session before the launch failed; the
                    // port cannot, which is why it refuses to pretend.
                    assert_eq!(outcome["sessions_created"], 1, "{label}: session first");
                    assert_eq!(outcome["task_created"], false, "{label}: no task");
                }
                "started" => {
                    let ManualRunPlan::Ready {
                        agent_id,
                        model_id,
                        provider_id,
                    } = plan
                    else {
                        panic!("{label}: every check passed, so the plan must be ready: {plan:?}");
                    };
                    let launched = &outcome["launched"];
                    assert_eq!(
                        agent_id,
                        launched["agent_id"].as_str().expect("agent_id"),
                        "{label}: agent"
                    );
                    assert_eq!(
                        Some(model_id.as_str()),
                        launched["model_id"].as_str(),
                        "{label}: model"
                    );
                    assert_eq!(
                        provider_id,
                        outcome["provider_id"].as_str().unwrap_or(""),
                        "{label}: provider"
                    );
                    assert_eq!(outcome["sessions_created"], 1, "{label}: session first");
                    assert_eq!(outcome["task_created"], true, "{label}: task created");
                }
                other => panic!("{label}: unknown status {other}"),
            }
        }
    }

    /// The pause switch is about the clock, not about this question: a paused
    /// schedule still fires manually, so its plan is `Ready` like any other.
    #[test]
    fn a_paused_schedule_is_still_ready() {
        let data = fixture();
        for case in data["cases"].as_array().expect("cases") {
            if case["name"] != "ready-paused" {
                continue;
            }
            assert_eq!(case["schedule"]["enabled"], false);
            let store = store(case);
            let schedule = store
                .get_schedule(case["schedule_id"].as_str().expect("id"))
                .expect("read runs")
                .expect("row");
            assert!(
                matches!(
                    store.plan_manual_run(&schedule).expect("plan runs"),
                    ManualRunPlan::Ready { .. }
                ),
                "a paused schedule can still be fired by hand"
            );
            return;
        }
        panic!("the fixture must carry the paused case");
    }
}
