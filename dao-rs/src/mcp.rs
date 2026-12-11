//! The MCP server marketplace, from `dao/mcp.py`.
//!
//! The table lives in the task database but is managed by its own store in the
//! source (`mcp_store`, a module-level singleton). Here it is one more query on
//! the same connection — one file, one handle, no second store to keep in step.

use rusqlite::{OptionalExtension, Row, params};
use serde::Serialize;

use crate::Store;
use crate::stamp_now;

/// One MCP server preset, keyed by `mcp_id`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct McpServer {
    pub mcp_id: String,
    pub name: String,
    pub description: String,
    /// `stdio`, `sse` or `http`.
    pub transport: String,
    /// Command (stdio) or URL (sse/http).
    pub target: String,
    pub created_at: String,
    pub updated_at: String,
}

impl Store {
    pub fn list_mcp_servers(&self) -> rusqlite::Result<Vec<McpServer>> {
        let mut stmt = self.conn.prepare(
            "SELECT m.mcp_id, m.name, m.description, m.transport, m.target,
                    m.created_at, m.updated_at
             FROM mcp_servers m
             ORDER BY m.created_at ASC, m.rowid ASC",
        )?;
        let rows = stmt.query_map([], mcp_server_from_row)?;
        rows.collect()
    }
}

fn mcp_server_from_row(row: &Row<'_>) -> rusqlite::Result<McpServer> {
    Ok(McpServer {
        mcp_id: row.get(0)?,
        name: row.get(1)?,
        description: row.get::<_, Option<String>>(2)?.unwrap_or_default(),
        // `transport or DEFAULT_MCP_TRANSPORT`: the store writes `stdio` when it
        // does not know better, so an empty column reads as `stdio`.
        transport: match row.get::<_, Option<String>>(3)? {
            Some(value) if !value.is_empty() => value,
            _ => "stdio".to_string(),
        },
        target: row.get::<_, Option<String>>(4)?.unwrap_or_default(),
        created_at: row.get(5)?,
        updated_at: row.get(6)?,
    })
}

// ---------------------------------------------------------------------- writes
//
// `POST` / `PUT` / `DELETE /api/mcp-servers` (and `dao/mcp.py`'s store). The
// marketplace is what an agent editor picks from, so these rows are the thing the
// agent's stored `mcp_servers` snapshot was copied out of; deleting one leaves the
// snapshots alone, which the source says in a comment and the route does by doing
// nothing else.

/// The transports a preset may name, in the order the refusal lists them.
pub const MCP_TRANSPORTS: [&str; 3] = ["stdio", "sse", "http"];

/// `McpServerUpsertRequest`'s bounds.
pub const MAX_MCP_SERVER_NAME_CHARS: usize = 200;
pub const MAX_MCP_SERVER_DESCRIPTION_CHARS: usize = 1024;
pub const MAX_MCP_SERVER_TRANSPORT_CHARS: usize = 32;
pub const MAX_MCP_SERVER_TARGET_CHARS: usize = 1024;

const DEFAULT_TRANSPORT: &str = "stdio";

/// `POST /api/mcp-servers`. A missing `transport` is `stdio`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpServerInput {
    pub name: String,
    pub description: String,
    pub transport: String,
    pub target: String,
}

impl Default for McpServerInput {
    fn default() -> Self {
        Self {
            name: String::new(),
            description: String::new(),
            transport: DEFAULT_TRANSPORT.to_string(),
            target: String::new(),
        }
    }
}

/// `PUT /api/mcp-servers/{id}`. Unlike a provider's `base_url`, `null` here means
/// "leave it alone" for all four fields — `exclude_unset` keeps the key and the
/// store only writes what is not `None`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct McpServerPatch {
    /// Note that this route has **no** `min_length`: an empty name is accepted on
    /// update even though create refuses it.
    pub name: Option<String>,
    pub description: Option<String>,
    pub transport: Option<String>,
    pub target: Option<String>,
}

/// Why an MCP write was refused.
#[derive(Debug)]
pub enum McpWriteError {
    Invalid(&'static str),
    Rejected(String),
    NotFound(String),
    Store(rusqlite::Error),
}

impl McpWriteError {
    pub fn status(&self) -> u16 {
        match self {
            Self::Invalid(_) => 422,
            Self::Rejected(_) => 400,
            Self::NotFound(_) => 404,
            Self::Store(_) => 500,
        }
    }

    pub fn detail(&self) -> String {
        match self {
            Self::Invalid(field) => match *field {
                "name" => format!("名称需 1–{MAX_MCP_SERVER_NAME_CHARS} 字。"),
                "description" => {
                    format!("描述最多 {MAX_MCP_SERVER_DESCRIPTION_CHARS} 字。")
                }
                "transport" => {
                    format!("Transport 最多 {MAX_MCP_SERVER_TRANSPORT_CHARS} 字。")
                }
                "target" => format!("Target 最多 {MAX_MCP_SERVER_TARGET_CHARS} 字。"),
                _ => "请求字段不合法。".to_string(),
            },
            Self::Rejected(text) | Self::NotFound(text) => text.clone(),
            Self::Store(error) => format!("写入 MCP 服务失败：{error}"),
        }
    }
}

impl std::fmt::Display for McpWriteError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.detail())
    }
}

impl std::error::Error for McpWriteError {}

impl From<rusqlite::Error> for McpWriteError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Store(error)
    }
}

/// `_reject_unknown_transport`: only a **named** transport is checked, so an
/// absent or `null` one passes through as "unchanged".
fn reject_unknown_transport(transport: Option<&str>) -> Result<(), McpWriteError> {
    let Some(transport) = transport else {
        return Ok(());
    };
    if !MCP_TRANSPORTS.contains(&transport) {
        return Err(McpWriteError::Rejected(format!(
            "Unsupported MCP transport '{transport}'. Use one of: {}.",
            MCP_TRANSPORTS.join(", ")
        )));
    }
    Ok(())
}

fn check_input(input: &McpServerInput) -> Result<(), McpWriteError> {
    let name = input.name.chars().count();
    if name == 0 || name > MAX_MCP_SERVER_NAME_CHARS {
        return Err(McpWriteError::Invalid("name"));
    }
    if input.description.chars().count() > MAX_MCP_SERVER_DESCRIPTION_CHARS {
        return Err(McpWriteError::Invalid("description"));
    }
    if input.transport.chars().count() > MAX_MCP_SERVER_TRANSPORT_CHARS {
        return Err(McpWriteError::Invalid("transport"));
    }
    if input.target.chars().count() > MAX_MCP_SERVER_TARGET_CHARS {
        return Err(McpWriteError::Invalid("target"));
    }
    Ok(())
}

/// The update schema has no `min_length`, so an empty name is only a length check.
fn check_patch(patch: &McpServerPatch) -> Result<(), McpWriteError> {
    if let Some(name) = &patch.name
        && name.chars().count() > MAX_MCP_SERVER_NAME_CHARS
    {
        return Err(McpWriteError::Invalid("name"));
    }
    if let Some(description) = &patch.description
        && description.chars().count() > MAX_MCP_SERVER_DESCRIPTION_CHARS
    {
        return Err(McpWriteError::Invalid("description"));
    }
    if let Some(transport) = &patch.transport
        && transport.chars().count() > MAX_MCP_SERVER_TRANSPORT_CHARS
    {
        return Err(McpWriteError::Invalid("transport"));
    }
    if let Some(target) = &patch.target
        && target.chars().count() > MAX_MCP_SERVER_TARGET_CHARS
    {
        return Err(McpWriteError::Invalid("target"));
    }
    Ok(())
}

impl Store {
    /// One preset by id, `None` when the id names nothing.
    pub fn get_mcp_server(&self, mcp_id: &str) -> rusqlite::Result<Option<McpServer>> {
        self.conn
            .query_row(
                "SELECT m.mcp_id, m.name, m.description, m.transport, m.target,
                        m.created_at, m.updated_at
                 FROM mcp_servers m
                 WHERE m.mcp_id = ?1",
                [mcp_id],
                mcp_server_from_row,
            )
            .optional()
    }

    /// `POST /api/mcp-servers`.
    pub fn create_mcp_server(&self, input: McpServerInput) -> Result<McpServer, McpWriteError> {
        check_input(&input)?;
        reject_unknown_transport(Some(&input.transport))?;
        let mcp_id = uuid::Uuid::new_v4().to_string();
        let now = stamp_now();
        let transport = if input.transport.is_empty() {
            DEFAULT_TRANSPORT
        } else {
            input.transport.as_str()
        };
        self.conn.execute(
            "INSERT INTO mcp_servers (mcp_id, name, description, transport, target,
                created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
            params![
                mcp_id,
                input.name,
                input.description,
                transport,
                input.target,
                now
            ],
        )?;
        Ok(self
            .get_mcp_server(&mcp_id)?
            .expect("the row was just inserted"))
    }

    /// `PUT /api/mcp-servers/{id}`.
    ///
    /// The transport check runs before the lookup, so an unknown id with a bogus
    /// transport is a 400 rather than a 404.
    pub fn update_mcp_server(
        &self,
        mcp_id: &str,
        patch: McpServerPatch,
    ) -> Result<McpServer, McpWriteError> {
        check_patch(&patch)?;
        reject_unknown_transport(patch.transport.as_deref())?;
        let current = self
            .get_mcp_server(mcp_id)?
            .ok_or_else(|| McpWriteError::NotFound("MCP server not found.".to_string()))?;

        self.conn.execute(
            "UPDATE mcp_servers
             SET name = ?1, description = ?2, transport = ?3, target = ?4, updated_at = ?5
             WHERE mcp_id = ?6",
            params![
                patch.name.as_deref().unwrap_or(&current.name),
                patch.description.as_deref().unwrap_or(&current.description),
                patch.transport.as_deref().unwrap_or(&current.transport),
                patch.target.as_deref().unwrap_or(&current.target),
                stamp_now(),
                mcp_id,
            ],
        )?;
        Ok(self
            .get_mcp_server(mcp_id)?
            .expect("the row was just updated"))
    }

    /// `DELETE /api/mcp-servers/{id}`. Agent presets that copied this server keep
    /// their snapshot: the source says so and deliberately does nothing about it.
    pub fn delete_mcp_server(&self, mcp_id: &str) -> Result<(), McpWriteError> {
        let deleted = self
            .conn
            .execute("DELETE FROM mcp_servers WHERE mcp_id = ?1", [mcp_id])?;
        if deleted == 0 {
            return Err(McpWriteError::NotFound("MCP server not found.".to_string()));
        }
        Ok(())
    }
}
