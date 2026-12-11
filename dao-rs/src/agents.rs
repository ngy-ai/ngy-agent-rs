//! Agent presets, from `dao/agents.py`.
//!
//! Three columns hold JSON text rather than rows: `tool_names`, `skill_names`
//! and `mcp_servers`. The source parses them with `json.loads` and falls back to
//! a default when the text is unreadable, which is what the helpers below do.
//!
//! The parsed values are narrowed to the shapes the Python model declares
//! (`list[str]`, and objects for the MCP presets). A column holding something
//! else would make pydantic reject the row outright, so there is no behaviour to
//! match there — only a type to keep honest.
//!
//! The write half (`POST` / `PUT` / `DELETE /api/agents`) writes those three
//! columns as **text**, and that text is compared byte for byte: `json.dumps` puts
//! `", "` between items, `": "` after a key, and `\uXXXX` for anything outside
//! ASCII. `python_json_string` in the crate root is what does the escaping; the
//! shapes below build the surrounding brackets and braces.

use std::collections::HashMap;

use rusqlite::{OptionalExtension, Row};
use serde::Serialize;
use serde_json::Value;

use crate::mcp::McpServer;
use crate::schedules::Patch;
use crate::{Store, python_json_string, stamp_now};

/// One configured agent preset, keyed by `agent_id`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Agent {
    pub agent_id: String,
    pub name: String,
    pub icon: String,
    pub description: String,
    pub system_prompt: String,
    /// `None` means "every registered tool", which is not the same as "no tools".
    pub tool_names: Option<Vec<String>>,
    pub skill_names: Vec<String>,
    /// MCP server presets, stored as the config objects the runtime opens.
    pub mcp_servers: Vec<Value>,
    pub is_builtin: bool,
    pub created_at: String,
    pub updated_at: String,
}

impl Store {
    pub fn list_agents(&self) -> rusqlite::Result<Vec<Agent>> {
        let mut stmt = self.conn.prepare(
            "SELECT a.agent_id, a.name, a.icon, a.description, a.system_prompt, a.tool_names,
                    a.skill_names, a.mcp_servers, a.is_builtin, a.created_at, a.updated_at
             FROM agents a
             ORDER BY a.created_at ASC, a.rowid ASC",
        )?;
        let rows = stmt.query_map([], agent_from_row)?;
        rows.collect()
    }
}

fn agent_from_row(row: &Row<'_>) -> rusqlite::Result<Agent> {
    // `None` (the column is NULL) and unreadable text both mean "all tools" in
    // the source: `tool_names = None if raw is None else _load_json(raw, None)`.
    let tool_names = match row.get::<_, Option<String>>(5)? {
        None => None,
        Some(raw) => string_list(&raw),
    };
    Ok(Agent {
        agent_id: row.get(0)?,
        name: row.get(1)?,
        icon: row.get(2)?,
        description: row.get(3)?,
        system_prompt: row.get(4)?,
        tool_names,
        skill_names: row
            .get::<_, Option<String>>(6)?
            .and_then(|raw| string_list(&raw))
            .unwrap_or_default(),
        mcp_servers: row
            .get::<_, Option<String>>(7)?
            .and_then(|raw| array_of_objects(&raw))
            .unwrap_or_default(),
        is_builtin: row.get::<_, i64>(8)? != 0,
        created_at: row.get(9)?,
        updated_at: row.get(10)?,
    })
}

/// The strings of a JSON array, or `None` when the text is not one.
fn string_list(raw: &str) -> Option<Vec<String>> {
    let parsed: Value = serde_json::from_str(raw).ok()?;
    let items = parsed.as_array()?;
    Some(
        items
            .iter()
            .filter_map(|item| item.as_str().map(str::to_owned))
            .collect(),
    )
}

/// The elements of a JSON array, or `None` when the text is not one.
fn array_of_objects(raw: &str) -> Option<Vec<Value>> {
    let parsed: Value = serde_json::from_str(raw).ok()?;
    Some(parsed.as_array()?.clone())
}

/// `AgentUpsertRequest`'s bounds, in the model's field order.
pub const MAX_AGENT_NAME_CHARS: usize = 120;
pub const MAX_AGENT_ICON_CHARS: usize = 32;
pub const MAX_AGENT_DESCRIPTION_CHARS: usize = 2000;
/// `McpServerConfig`'s bounds.
pub const MAX_MCP_NAME_CHARS: usize = 120;
pub const MAX_MCP_TRANSPORT_CHARS: usize = 32;
pub const MAX_MCP_TARGET_CHARS: usize = 1024;
pub const MAX_MCP_ID_CHARS: usize = 64;

/// One MCP preset as the request body carried it.
///
/// Nothing is defaulted here on purpose. The two routes disagree about what a
/// missing key means: `POST` fills `transport`/`target` with `stdio` / `""`, while
/// `PUT` stores the keys the body carried and nothing else — pydantic's
/// `exclude_unset` reaches nested models, so an update that only names the server
/// leaves no `transport` in the column for the runtime to read. Both are the
/// source's behaviour and the fixture pins them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct McpEntry {
    pub name: String,
    pub transport: Option<String>,
    pub target: Option<String>,
    /// `Some(None)` is an explicit `null` — the column keeps `"mcp_id": null`;
    /// `None` means the body never mentioned the key.
    pub mcp_id: Option<Option<String>>,
}

impl McpEntry {
    /// Every key, the way `POST` writes it: `model_dump()` fills the defaults and
    /// keeps `mcp_id` as `null` when the body left it out.
    fn to_create_json(&self) -> String {
        format!(
            "{{\"name\": {}, \"transport\": {}, \"target\": {}, \"mcp_id\": {}}}",
            python_json_string(&self.name),
            python_json_string(self.transport.as_deref().unwrap_or(DEFAULT_MCP_TRANSPORT)),
            python_json_string(self.target.as_deref().unwrap_or("")),
            match &self.mcp_id {
                Some(Some(id)) => python_json_string(id),
                _ => "null".to_string(),
            }
        )
    }

    /// Only the keys the body carried, in the model's field order — what
    /// `model_dump(exclude_unset=True)` hands the `UPDATE` statement.
    fn to_update_json(&self) -> String {
        let mut parts = vec![format!("\"name\": {}", python_json_string(&self.name))];
        if let Some(transport) = &self.transport {
            parts.push(format!("\"transport\": {}", python_json_string(transport)));
        }
        if let Some(target) = &self.target {
            parts.push(format!("\"target\": {}", python_json_string(target)));
        }
        if let Some(id) = &self.mcp_id {
            parts.push(format!(
                "\"mcp_id\": {}",
                match id {
                    Some(id) => python_json_string(id),
                    None => "null".to_string(),
                }
            ));
        }
        format!("{{{}}}", parts.join(", "))
    }
}

/// The transport a create fills in when the body does not name one.
pub const DEFAULT_MCP_TRANSPORT: &str = "stdio";

/// The prefix the editor gives a stored entry the marketplace no longer has.
///
/// A row in the check list is identified by `mcp_id`; an orphan has none, so the
/// source invents `legacy::<name>` to keep it selectable. The prefix never reaches
/// the database — `resolve_mcp_servers` turns it back into the stored copy.
pub const LEGACY_MCP_PREFIX: &str = "legacy::";

/// One stored MCP preset whose marketplace row is gone.
///
/// The stored copy is what the runtime opens, so the editor keeps showing it even
/// when the marketplace cannot describe it any more; dropping it on the next save
/// would break a task the operator never touched.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LegacyMcp {
    pub name: String,
    pub transport: String,
    pub target: String,
}

/// What the check list shows for a stored `mcp_servers` column.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct McpSelection {
    /// Marketplace ids, then `legacy::<name>` for the orphans — in the order the
    /// column stored them, which is the order the rows are ticked.
    pub selection: Vec<String>,
    pub legacy: Vec<LegacyMcp>,
}

/// The id the check list uses for an orphan.
pub fn legacy_mcp_id(name: &str) -> String {
    format!("{LEGACY_MCP_PREFIX}{name}")
}

/// JavaScript's `String(value)`, for the handful of types a hand-edited column can
/// hold in `name`. Objects are the one case not reproduced (`String({})` is
/// `"[object Object]"`); nothing the two front ends write is an object, and a name
/// that turns into that string would be a legacy row no operator could recognise.
fn js_string(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Bool(true) => "true".to_string(),
        Value::Bool(false) => "false".to_string(),
        Value::Number(number) => number.to_string(),
        // `null` is falsy in `entry.name || ""`, and an array stringifies by joining.
        Value::Null => String::new(),
        Value::Array(items) => items
            .iter()
            .map(|item| match item {
                Value::Null => String::new(),
                other => js_string(other),
            })
            .collect::<Vec<_>>()
            .join(","),
        Value::Object(_) => String::new(),
    }
}

/// The stored entry's `name`, through `String(entry.name || "")`: a falsy value is
/// the empty string, and only then is the rest stringified.
fn entry_name(map: &serde_json::Map<String, Value>) -> String {
    match map.get("name") {
        None | Some(Value::Null) | Some(Value::Bool(false)) => String::new(),
        Some(Value::Number(number)) if number.as_f64() == Some(0.0) => String::new(),
        Some(Value::String(text)) if text.is_empty() => String::new(),
        Some(other) => js_string(other),
    }
}

/// The text of a stored entry's field, when it is a non-empty string — `value || ""`.
fn truthy_text<'a>(entry: &'a serde_json::Map<String, Value>, key: &str) -> Option<&'a str> {
    entry
        .get(key)
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
}

/// Bind a stored `mcp_servers` column to the marketplace rows, from
/// `splitAgentMcpServers`.
///
/// The id is tried first and the name second, so renaming a marketplace row keeps
/// the tick where it was; a server that is gone (both lookups miss) becomes a
/// legacy row rather than disappearing from the list.
pub fn split_mcp_servers(entries: &[Value], servers: &[McpServer]) -> McpSelection {
    let by_id: HashMap<&str, &McpServer> = servers
        .iter()
        .map(|server| (server.mcp_id.as_str(), server))
        .collect();
    // Later rows win on a duplicate key, which is what building a `Map` does.
    let by_name: HashMap<&str, &McpServer> = servers
        .iter()
        .map(|server| (server.name.as_str(), server))
        .collect();

    let mut selection = Vec::new();
    let mut legacy = Vec::new();
    for entry in entries {
        // `typeof entry !== "object"` — a string or a number in the array is skipped.
        let Value::Object(map) = entry else { continue };
        let name = entry_name(map).trim().to_string();
        // The name side is searched trimmed, the servers' names are keyed as stored:
        // a row saved as `Pad ` is reachable as `Pad `, not as `Pad`.
        let matched = map
            .get("mcp_id")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())
            .and_then(|id| by_id.get(id).copied())
            .or_else(|| by_name.get(name.as_str()).copied());
        match matched {
            Some(server) => selection.push(server.mcp_id.clone()),
            None if !name.is_empty() => {
                legacy.push(LegacyMcp {
                    name: name.clone(),
                    transport: truthy_text(map, "transport")
                        .unwrap_or(DEFAULT_MCP_TRANSPORT)
                        .to_string(),
                    target: truthy_text(map, "target").unwrap_or_default().to_string(),
                });
                selection.push(legacy_mcp_id(&name));
            }
            None => {}
        }
    }
    McpSelection { selection, legacy }
}

/// Rebuild the stored column from the check list, from `resolveMcpServers`.
///
/// A marketplace row is written as the four fields the runtime needs, including the
/// id; an orphan is written as `name` / `transport` / `target` **without** `mcp_id`,
/// which is what makes `PUT` leave the key out of its text (pydantic's
/// `exclude_unset`).
pub fn resolve_mcp_servers(
    selection: &[String],
    servers: &[McpServer],
    legacy: &[LegacyMcp],
) -> Vec<McpEntry> {
    let by_id: HashMap<&str, &McpServer> = servers
        .iter()
        .map(|server| (server.mcp_id.as_str(), server))
        .collect();
    let by_legacy: HashMap<&str, &LegacyMcp> = legacy
        .iter()
        .map(|entry| (entry.name.as_str(), entry))
        .collect();

    let mut resolved = Vec::new();
    for id in selection {
        if let Some(name) = id.strip_prefix(LEGACY_MCP_PREFIX) {
            if let Some(entry) = by_legacy.get(name) {
                resolved.push(McpEntry {
                    name: entry.name.clone(),
                    transport: Some(entry.transport.clone()),
                    target: Some(entry.target.clone()),
                    mcp_id: None,
                });
            }
            continue;
        }
        if let Some(server) = by_id.get(id.as_str()) {
            resolved.push(McpEntry {
                name: server.name.clone(),
                transport: Some(server.transport.clone()),
                target: Some(server.target.clone()),
                mcp_id: Some(Some(server.mcp_id.clone())),
            });
        }
    }
    resolved
}

/// One agent to create, from `AgentUpsertRequest`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AgentInput {
    pub name: String,
    pub icon: String,
    pub description: String,
    pub system_prompt: String,
    /// `None` means "every registered tool"; `Some(vec![])` means none.
    pub tool_names: Option<Vec<String>>,
    pub skill_names: Vec<String>,
    pub mcp_servers: Vec<McpEntry>,
}

/// What an edit may change, from `AgentUpdateRequest`.
///
/// Text fields have no `Null` state because `null` and "absent" mean the same thing
/// to the route: leave it alone.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AgentPatch {
    pub name: Option<String>,
    pub icon: Option<String>,
    pub description: Option<String>,
    pub system_prompt: Option<String>,
    pub tool_names: Patch<Vec<String>>,
    pub skill_names: Patch<Vec<String>>,
    pub mcp_servers: Patch<Vec<McpEntry>>,
}

/// Why an agent write was refused, in the layers the source has.
#[derive(Debug)]
pub enum AgentWriteError {
    /// The schema refused this field; the message is this side's. The source answers
    /// with pydantic's English, and the window should not.
    Invalid(&'static str),
    /// A value the route refuses with a sentence (a built-in agent's delete).
    Rejected(String),
    NotFound(String),
    /// The source's own crash: `null` on a list field that the store then iterates.
    /// Kept as a variant so the fixture's 500 can be reproduced instead of being
    /// quietly turned into a 200.
    Crash(&'static str),
    Store(rusqlite::Error),
}

impl AgentWriteError {
    pub fn status(&self) -> u16 {
        match self {
            Self::Invalid(_) => 422,
            Self::Rejected(_) => 400,
            Self::NotFound(_) => 404,
            Self::Crash(_) | Self::Store(_) => 500,
        }
    }

    pub fn detail(&self) -> String {
        match self {
            Self::Invalid(field) => match *field {
                "name" => format!("名称需 1–{MAX_AGENT_NAME_CHARS} 字。"),
                "icon" => "图标只能用小写字母、数字、下划线和连字符。".to_string(),
                "description" => format!("描述最多 {MAX_AGENT_DESCRIPTION_CHARS} 字。"),
                "mcp_servers" => "MCP 服务列表格式不对。".to_string(),
                "transport" => format!("MCP transport 最多 {MAX_MCP_TRANSPORT_CHARS} 字。"),
                "target" => format!("MCP 目标最多 {MAX_MCP_TARGET_CHARS} 字。"),
                "mcp_id" => format!("MCP 条目 id 最多 {MAX_MCP_ID_CHARS} 字。"),
                _ => "请求字段不合法。".to_string(),
            },
            Self::Rejected(text) | Self::NotFound(text) => text.clone(),
            Self::Crash(field) => {
                format!("{field} 不能为 null；服务端会直接报错（源实现同样 500）。")
            }
            Self::Store(error) => format!("写入智能体失败：{error}"),
        }
    }
}

impl std::fmt::Display for AgentWriteError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.detail())
    }
}

impl std::error::Error for AgentWriteError {}

impl From<rusqlite::Error> for AgentWriteError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Store(error)
    }
}

/// `^[a-z0-9_-]*$`.
///
/// Plain `re` would let `$` match before one trailing newline and accept `"a\n"`;
/// pydantic v2 does not, because its core is Rust and so is its `regex` — the
/// fixture's "icon with a trailing newline" case is a 422 for that reason. This
/// therefore matches the whole string and nothing else.
fn valid_icon(icon: &str) -> bool {
    icon.chars().all(|character| {
        character.is_ascii_lowercase()
            || character.is_ascii_digit()
            || character == '_'
            || character == '-'
    })
}

fn check_icon(icon: &str) -> Result<(), AgentWriteError> {
    if icon.chars().count() > MAX_AGENT_ICON_CHARS || !valid_icon(icon) {
        return Err(AgentWriteError::Invalid("icon"));
    }
    Ok(())
}

fn check_name(name: &str) -> Result<(), AgentWriteError> {
    let length = name.chars().count();
    if length == 0 || length > MAX_AGENT_NAME_CHARS {
        return Err(AgentWriteError::Invalid("name"));
    }
    Ok(())
}

fn check_description(description: &str) -> Result<(), AgentWriteError> {
    if description.chars().count() > MAX_AGENT_DESCRIPTION_CHARS {
        return Err(AgentWriteError::Invalid("description"));
    }
    Ok(())
}

fn check_entries(entries: &[McpEntry]) -> Result<(), AgentWriteError> {
    for entry in entries {
        let name = entry.name.chars().count();
        if name == 0 || name > MAX_MCP_NAME_CHARS {
            return Err(AgentWriteError::Invalid("name"));
        }
        if entry
            .transport
            .as_ref()
            .is_some_and(|text| text.chars().count() > MAX_MCP_TRANSPORT_CHARS)
        {
            return Err(AgentWriteError::Invalid("transport"));
        }
        if entry
            .target
            .as_ref()
            .is_some_and(|text| text.chars().count() > MAX_MCP_TARGET_CHARS)
        {
            return Err(AgentWriteError::Invalid("target"));
        }
        if entry
            .mcp_id
            .as_ref()
            .and_then(|id| id.as_ref())
            .is_some_and(|text| text.chars().count() > MAX_MCP_ID_CHARS)
        {
            return Err(AgentWriteError::Invalid("mcp_id"));
        }
    }
    Ok(())
}

fn check_create(input: &AgentInput) -> Result<(), AgentWriteError> {
    check_name(&input.name)?;
    check_icon(&input.icon)?;
    check_description(&input.description)?;
    check_entries(&input.mcp_servers)
}

/// `AgentUpdateRequest`'s bounds: only the fields the body carried.
fn check_patch(patch: &AgentPatch) -> Result<(), AgentWriteError> {
    if let Some(name) = &patch.name {
        check_name(name)?;
    }
    if let Some(icon) = &patch.icon {
        check_icon(icon)?;
    }
    if let Some(description) = &patch.description {
        check_description(description)?;
    }
    if let Patch::Value(entries) = &patch.mcp_servers {
        check_entries(entries)?;
    }
    Ok(())
}

/// `json.dumps` of a list of strings, with `", "` between the items.
fn string_list_json(names: &[String]) -> String {
    let items: Vec<String> = names.iter().map(|name| python_json_string(name)).collect();
    format!("[{}]", items.join(", "))
}

/// The same, for a column that may be `NULL` (`tool_names = None`).
fn optional_string_list_json(names: &Option<Vec<String>>) -> Option<String> {
    names.as_ref().map(|names| string_list_json(names))
}

fn create_entries_json(entries: &[McpEntry]) -> String {
    let items: Vec<String> = entries.iter().map(McpEntry::to_create_json).collect();
    format!("[{}]", items.join(", "))
}

/// The column text an update writes: only the keys each entry carried.
pub(crate) fn update_entries_json(entries: &[McpEntry]) -> String {
    let items: Vec<String> = entries.iter().map(McpEntry::to_update_json).collect();
    format!("[{}]", items.join(", "))
}

const AGENT_COLUMNS: &str = "SELECT a.agent_id, a.name, a.icon, a.description, a.system_prompt,
     a.tool_names, a.skill_names, a.mcp_servers, a.is_builtin, a.created_at, a.updated_at
     FROM agents a";

impl Store {
    /// One agent by id, `None` when the id is not there.
    pub fn get_agent(&self, agent_id: &str) -> rusqlite::Result<Option<Agent>> {
        let mut stmt = self
            .conn
            .prepare(&format!("{AGENT_COLUMNS} WHERE a.agent_id = ?1"))?;
        stmt.query_row([agent_id], agent_from_row).optional()
    }

    /// `POST /api/agents`.
    ///
    /// The id is `uuid4()` and both stamps are the same string — the row is created
    /// once, so `created_at == updated_at` exactly, down to the microsecond.
    pub fn create_agent(&self, input: AgentInput) -> Result<Agent, AgentWriteError> {
        check_create(&input)?;
        let agent_id = uuid::Uuid::new_v4().to_string();
        let now = stamp_now();
        self.conn.execute(
            "INSERT INTO agents (agent_id, name, icon, description, system_prompt,
                tool_names, skill_names, mcp_servers, is_builtin, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 0, ?9, ?9)",
            rusqlite::params![
                agent_id,
                input.name,
                input.icon,
                input.description,
                input.system_prompt,
                optional_string_list_json(&input.tool_names),
                string_list_json(&input.skill_names),
                create_entries_json(&input.mcp_servers),
                now,
            ],
        )?;
        Ok(self
            .get_agent(&agent_id)?
            .expect("the row was just inserted"))
    }

    /// `PUT /api/agents/{agent_id}`.
    ///
    /// The schema runs before the lookup, exactly as FastAPI does it: an unknown id
    /// with an over-long name is a **422**, not a 404.
    pub fn update_agent(
        &self,
        agent_id: &str,
        patch: AgentPatch,
    ) -> Result<Agent, AgentWriteError> {
        check_patch(&patch)?;
        let current = self
            .get_agent(agent_id)?
            .ok_or_else(|| AgentWriteError::NotFound("Agent not found.".to_string()))?;

        let tool_names = match &patch.tool_names {
            // `None` is a real value here: "every registered tool".
            Patch::Null => None,
            Patch::Unset => current.tool_names.clone(),
            Patch::Value(names) => Some(names.clone()),
        };
        let skill_names = match &patch.skill_names {
            Patch::Null => return Err(AgentWriteError::Crash("skill_names")),
            Patch::Unset => current.skill_names.clone(),
            Patch::Value(names) => names.clone(),
        };
        // `None` here means "the body did not carry the field", and `COALESCE` then
        // keeps the column as it is. The source re-serialises the parsed list instead,
        // which is the same bytes for every row this route wrote — a hand-edited row
        // keeps its own spacing here and would be normalised there (ADR-036).
        let mcp_json: Option<String> = match &patch.mcp_servers {
            Patch::Null => return Err(AgentWriteError::Crash("mcp_servers")),
            Patch::Unset => None,
            Patch::Value(entries) => Some(update_entries_json(entries)),
        };

        self.conn.execute(
            "UPDATE agents
             SET name = ?1, icon = ?2, description = ?3, system_prompt = ?4,
                 tool_names = ?5, skill_names = ?6,
                 mcp_servers = COALESCE(?7, mcp_servers), updated_at = ?8
             WHERE agent_id = ?9",
            rusqlite::params![
                patch.name.as_deref().unwrap_or(&current.name),
                patch.icon.as_deref().unwrap_or(&current.icon),
                patch.description.as_deref().unwrap_or(&current.description),
                patch
                    .system_prompt
                    .as_deref()
                    .unwrap_or(&current.system_prompt),
                optional_string_list_json(&tool_names),
                string_list_json(&skill_names),
                mcp_json,
                stamp_now(),
                agent_id,
            ],
        )?;
        Ok(self.get_agent(agent_id)?.expect("the row was just updated"))
    }

    /// `DELETE /api/agents/{agent_id}`.
    ///
    /// A built-in agent is refused with a sentence rather than deleted: the source's
    /// built-ins are the only presets a fresh database has, so losing one is not
    /// something the page could undo.
    pub fn delete_agent(&self, agent_id: &str) -> Result<(), AgentWriteError> {
        let current = self
            .get_agent(agent_id)?
            .ok_or_else(|| AgentWriteError::NotFound("Agent not found.".to_string()))?;
        if current.is_builtin {
            return Err(AgentWriteError::Rejected(
                "Built-in agents cannot be deleted.".to_string(),
            ));
        }
        let deleted = self
            .conn
            .execute("DELETE FROM agents WHERE agent_id = ?1", [agent_id])?;
        if deleted == 0 {
            return Err(AgentWriteError::NotFound("Agent not found.".to_string()));
        }
        Ok(())
    }
}
