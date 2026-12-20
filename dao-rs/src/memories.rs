//! Cross-session memories and the switches that decide whether they are used,
//! from `dao/memories.py` and the `settings` row `memory_config`.
//!
//! A memory is a note an earlier conversation kept on purpose; the `name` is a slug
//! that saving again replaces, so the list is ordered by name and not by age — the
//! source orders it that way so the same library always builds the same prompt
//! index, and a page that ordered by `updated_at` would disagree with it.
//!
//! The switches are not a table of their own: `dao/settings.py` keeps them as one
//! JSON row, and `routes/admin_api.py::_load_memory_config` is what turns that row
//! into four values plus a `source`. The clamping of `max_prompt_chars` lives
//! there, not in the store, so it is reproduced here rather than read from the
//! database — storing 0 and reporting 4000 is exactly what the page does.

use rusqlite::{OptionalExtension, Row, params};
use serde::Serialize;

use crate::{Store, stamp_now, truthy};

/// One stored note, from `MemoryEntity` (`dao/memories.py`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Memory {
    pub memory_id: String,
    pub name: String,
    /// `user` / `feedback` / `project` / `reference`. Plain text in the source too: a
    /// new kind is a prompt and UI change, not a migration.
    #[serde(rename = "type")]
    pub kind: String,
    pub description: String,
    pub body: String,
    /// Empty when the saving task is unknown, like the source's `or ""`.
    pub source_task_id: String,
    pub created_at: String,
    pub updated_at: String,
}

/// The four values `GET /api/memories` returns beside the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MemoryConfig {
    pub enabled: bool,
    pub auto_extract: bool,
    pub max_prompt_chars: i64,
    /// `database` when the settings row exists, `default` when the code's values are
    /// in force. The page prints it, so it cannot be dropped.
    pub source: String,
    /// Number of stored notes, which is what the page puts in its title.
    pub total: i64,
}

/// The values in force when there is nothing to read — a page that failed to load
/// shows the code's defaults rather than `false` for both switches, which would
/// claim the feature is off.
impl Default for MemoryConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            auto_extract: true,
            max_prompt_chars: DEFAULT_MAX_PROMPT_CHARS,
            source: "default".to_string(),
            total: 0,
        }
    }
}

/// `agent/tools/memory_notes.py` defaults, used when the row is absent or unreadable.
pub const DEFAULT_MAX_PROMPT_CHARS: i64 = 4000;
/// The ceiling the admin API will store (`MAX_PROMPT_CHARS`).
pub const MAX_PROMPT_CHARS: i64 = 12000;
/// The kinds the tools, the API and the extractor agree on.
pub const MEMORY_TYPES: [&str; 4] = ["user", "feedback", "project", "reference"];
/// `MAX_NAME_CHARS`, in code points — the same unit pydantic's `max_length` counts.
pub const MAX_NAME_CHARS: usize = 48;
pub const MAX_DESCRIPTION_CHARS: usize = 200;
pub const MAX_BODY_CHARS: usize = 4000;
/// A hard ceiling on the library itself.
pub const MAX_MEMORIES: i64 = 200;

/// One note to save, from `MemoryCreateRequest`.
///
/// The text arrives raw: the route is what applies the slug and `one_line`, and a
/// caller that pre-normalised would be a second implementation of the same rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemoryInput {
    pub name: String,
    pub kind: String,
    pub description: String,
    pub body: String,
}

/// One note saved by the `memory_save` tool (`dao/memories.py::upsert_memory`).
///
/// Unlike the admin create route, the tool path keeps `source_task_id`: the row
/// records which task learned the note, and the description has already been
/// normalised to one line by `memory_notes::one_line`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemoryUpsert {
    pub name: String,
    pub kind: String,
    pub description: String,
    pub body: String,
    pub source_task_id: String,
}

/// What an edit may change, from `MemoryUpdateRequest`.
///
/// `None` means "leave it": the route drops omitted and explicitly-null fields before
/// building `MemoryUpdate`, so the two are the same thing here. `Some("")` is a value
/// — and for `name` and `body` an invalid one, exactly as the schema says.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MemoryPatch {
    pub name: Option<String>,
    pub kind: Option<String>,
    pub description: Option<String>,
    pub body: Option<String>,
}

/// Why a memory write was refused, in the three layers the source has.
///
/// `Invalid` is the schema's boundary (422), `Rejected` and `Conflict` are the route's
/// sentences (400 / 409), `NotFound` is HTTP's (404), and `Store` is SQLite. Keeping
/// them apart is what lets the page print the source's sentence verbatim where there is
/// one, and its own Chinese where the 422 was pydantic's English.
#[derive(Debug)]
pub enum MemoryWriteError {
    /// Which request field the schema refused; the message is this side's.
    Invalid(&'static str),
    /// A value the route refuses with a sentence (`Name must contain ...`).
    Rejected(String),
    /// A taken name, or a full library.
    Conflict(String),
    /// The id is not there.
    NotFound(String),
    Store(rusqlite::Error),
}

impl MemoryWriteError {
    pub fn status(&self) -> u16 {
        match self {
            Self::Invalid(_) => 422,
            Self::Rejected(_) => 400,
            Self::Conflict(_) => 409,
            Self::NotFound(_) => 404,
            Self::Store(_) => 500,
        }
    }

    pub fn detail(&self) -> String {
        match self {
            Self::Invalid(field) => match *field {
                "name" => format!("名称需 1–{MAX_NAME_CHARS} 字。"),
                "type" => format!("类型需为 {} 之一。", MEMORY_TYPES.join(" / ")),
                "description" => format!("描述最多 {MAX_DESCRIPTION_CHARS} 字。"),
                "body" => format!("正文需 1–{MAX_BODY_CHARS} 字。"),
                "max_prompt_chars" => format!("索引上限需在 0–{MAX_PROMPT_CHARS} 之间。"),
                _ => "请求字段不合法。".to_string(),
            },
            Self::Rejected(text) | Self::Conflict(text) | Self::NotFound(text) => text.clone(),
            Self::Store(error) => format!("写入记忆失败：{error}"),
        }
    }
}

impl std::fmt::Display for MemoryWriteError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.detail())
    }
}

impl std::error::Error for MemoryWriteError {}

impl From<rusqlite::Error> for MemoryWriteError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Store(error)
    }
}

/// `memory_slug`: the identity a later save replaces.
///
/// Lower case, then every run of non-word characters becomes one dash, then dashes at
/// either end go, then the 48-code-point cut is applied and trimmed again. The order
/// matters: cutting before trimming could leave a trailing dash, and Python cuts last.
/// Chinese characters survive — they are what the user and the model both wrote.
pub fn memory_slug(name: &str) -> String {
    let lowered = name.trim().to_lowercase();
    let mut text = String::with_capacity(lowered.len());
    for character in lowered.chars() {
        if character.is_alphanumeric() || character == '_' {
            text.push(character);
        } else if !text.ends_with('-') {
            text.push('-');
        }
    }
    let cut: String = text
        .trim_matches('-')
        .chars()
        .take(MAX_NAME_CHARS)
        .collect();
    cut.trim_matches('-').to_string()
}

/// `one_line`: a description is an index line, not a paragraph.
pub fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `secrets.token_hex(8)`: sixteen lower-case hex characters.
fn new_memory_id() -> String {
    let uuid = uuid::Uuid::new_v4();
    let mut id = String::with_capacity(16);
    for byte in &uuid.as_bytes()[..8] {
        id.push_str(&format!("{byte:02x}"));
    }
    id
}

/// `MemoryCreateRequest`'s bounds, in the model's field order.
fn check_create(input: &MemoryInput) -> Result<(), MemoryWriteError> {
    check_name(&input.name)?;
    check_kind(&input.kind)?;
    check_description(&input.description)?;
    check_body(&input.body)
}

/// `MemoryUpdateRequest`'s bounds: only the fields the request carried.
fn check_patch(patch: &MemoryPatch) -> Result<(), MemoryWriteError> {
    if let Some(name) = &patch.name {
        check_name(name)?;
    }
    if let Some(kind) = &patch.kind {
        check_kind(kind)?;
    }
    if let Some(description) = &patch.description {
        check_description(description)?;
    }
    if let Some(body) = &patch.body {
        check_body(body)?;
    }
    Ok(())
}

fn check_name(name: &str) -> Result<(), MemoryWriteError> {
    let length = name.chars().count();
    if length == 0 || length > MAX_NAME_CHARS {
        return Err(MemoryWriteError::Invalid("name"));
    }
    Ok(())
}

fn check_kind(kind: &str) -> Result<(), MemoryWriteError> {
    if !MEMORY_TYPES.contains(&kind) {
        return Err(MemoryWriteError::Invalid("type"));
    }
    Ok(())
}

fn check_description(description: &str) -> Result<(), MemoryWriteError> {
    if description.chars().count() > MAX_DESCRIPTION_CHARS {
        return Err(MemoryWriteError::Invalid("description"));
    }
    Ok(())
}

fn check_body(body: &str) -> Result<(), MemoryWriteError> {
    let length = body.chars().count();
    if length == 0 || length > MAX_BODY_CHARS {
        return Err(MemoryWriteError::Invalid("body"));
    }
    Ok(())
}

const MEMORY_COLUMNS: &str = "SELECT memory_id, name, type, description, body, source_task_id,
             created_at, updated_at FROM memories";

impl Store {
    /// Save one note under its slug, replacing what that name held.
    ///
    /// This is the tool-facing write: the identity (`memory_id`, `created_at`)
    /// survives a replacement, while `source_task_id` and `updated_at` move to
    /// the task that just wrote it.
    pub fn upsert_memory(&self, input: MemoryUpsert) -> rusqlite::Result<Memory> {
        let now = stamp_now();
        self.conn.execute(
            "INSERT INTO memories (memory_id, name, type, description, body,
                source_task_id, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)
             ON CONFLICT(name) DO UPDATE SET
                type = excluded.type,
                description = excluded.description,
                body = excluded.body,
                source_task_id = excluded.source_task_id,
                updated_at = excluded.updated_at",
            params![
                new_memory_id(),
                input.name,
                input.kind,
                input.description,
                input.body,
                input.source_task_id,
                now
            ],
        )?;
        self.get_memory_by_name(&input.name)?
            .ok_or(rusqlite::Error::QueryReturnedNoRows)
    }

    /// One note by id; `None` for an empty or unknown id, like `get_memory`.
    pub fn get_memory(&self, memory_id: &str) -> rusqlite::Result<Option<Memory>> {
        if memory_id.is_empty() {
            return Ok(None);
        }
        let mut stmt = self
            .conn
            .prepare(&format!("{MEMORY_COLUMNS} WHERE memory_id = ?1"))?;
        stmt.query_row([memory_id], memory_from_row).optional()
    }

    /// One note by slug; the lookup that decides "replace" in the create route.
    pub fn get_memory_by_name(&self, name: &str) -> rusqlite::Result<Option<Memory>> {
        if name.is_empty() {
            return Ok(None);
        }
        let mut stmt = self
            .conn
            .prepare(&format!("{MEMORY_COLUMNS} WHERE name = ?1"))?;
        stmt.query_row([name], memory_from_row).optional()
    }

    /// `POST /api/memories`: save under the slug, replacing what that name held.
    ///
    /// A replacement keeps `memory_id` and `created_at` — the note was learned then —
    /// and `source_task_id` is cleared, because the note was last written by this page
    /// and no task is responsible for it.
    pub fn create_memory(&self, input: MemoryInput) -> Result<Memory, MemoryWriteError> {
        check_create(&input)?;
        let name = memory_slug(&input.name);
        if name.is_empty() {
            return Err(MemoryWriteError::Rejected(
                "Name must contain letters, digits or dashes.".to_string(),
            ));
        }
        let existing = self.get_memory_by_name(&name)?;
        if existing.is_none() && self.count_memories()? >= MAX_MEMORIES {
            return Err(MemoryWriteError::Conflict(format!(
                "The library already holds {MAX_MEMORIES} memories; delete one first."
            )));
        }
        let now = stamp_now();
        self.conn.execute(
            "INSERT INTO memories (memory_id, name, type, description, body, source_task_id,
                created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, '', ?6, ?6)
             ON CONFLICT(name) DO UPDATE SET
                type = excluded.type,
                description = excluded.description,
                body = excluded.body,
                source_task_id = excluded.source_task_id,
                updated_at = excluded.updated_at",
            params![
                new_memory_id(),
                name,
                input.kind,
                one_line(&input.description),
                input.body,
                now
            ],
        )?;
        self.get_memory_by_name(&name)?
            .ok_or_else(|| MemoryWriteError::Store(rusqlite::Error::QueryReturnedNoRows))
    }

    /// `PUT /api/memories/{id}`: change the fields the patch carries.
    ///
    /// The schema is checked before the id is: a request that is invalid *and* points
    /// at nothing is a 422 in the source, because pydantic never reaches the route.
    pub fn update_memory(
        &self,
        memory_id: &str,
        patch: MemoryPatch,
    ) -> Result<Memory, MemoryWriteError> {
        check_patch(&patch)?;
        let Some(current) = self.get_memory(memory_id)? else {
            return Err(MemoryWriteError::NotFound("Memory not found.".to_string()));
        };
        let name = match &patch.name {
            None => current.name.clone(),
            Some(raw) => {
                let slug = memory_slug(raw);
                if slug.is_empty() {
                    return Err(MemoryWriteError::Rejected(
                        "Name must contain letters, digits or dashes.".to_string(),
                    ));
                }
                // Renaming onto another note's slug is refused rather than merged:
                // "save" merges by name, an edit must not silently absorb a neighbour.
                if let Some(clash) = self.get_memory_by_name(&slug)? {
                    if clash.memory_id != current.memory_id {
                        return Err(MemoryWriteError::Conflict(format!(
                            "Memory '{slug}' already exists."
                        )));
                    }
                }
                slug
            }
        };
        self.conn.execute(
            "UPDATE memories SET name = ?2, type = ?3, description = ?4, body = ?5,
                updated_at = ?6 WHERE memory_id = ?1",
            params![
                memory_id,
                name,
                patch.kind.unwrap_or_else(|| current.kind.clone()),
                patch
                    .description
                    .map(|text| one_line(&text))
                    .unwrap_or_else(|| current.description.clone()),
                patch.body.unwrap_or_else(|| current.body.clone()),
                stamp_now(),
            ],
        )?;
        self.get_memory(memory_id)?
            .ok_or_else(|| MemoryWriteError::NotFound("Memory not found.".to_string()))
    }

    /// One row, by id. `false` covers both "empty id" and "already gone".
    pub fn delete_memory(&self, memory_id: &str) -> rusqlite::Result<bool> {
        if memory_id.is_empty() {
            return Ok(false);
        }
        let removed = self
            .conn
            .execute("DELETE FROM memories WHERE memory_id = ?1", [memory_id])?;
        Ok(removed > 0)
    }

    /// Several rows in one statement; ids that are not there are ignored, which is
    /// what lets the page offer "delete selected" over a list it has already stale.
    pub fn delete_memories(&self, memory_ids: &[String]) -> rusqlite::Result<usize> {
        let ids: Vec<&String> = memory_ids.iter().filter(|id| !id.is_empty()).collect();
        if ids.is_empty() {
            return Ok(0);
        }
        let placeholders = vec!["?"; ids.len()].join(",");
        self.conn.execute(
            &format!("DELETE FROM memories WHERE memory_id IN ({placeholders})"),
            rusqlite::params_from_iter(ids),
        )
    }

    /// `PUT /api/admin/memory-config`: the three switches, one `settings` row.
    ///
    /// The row is written with `json.dumps`' default separators, character for
    /// character, because the stored text is the evidence a test compares. The answer
    /// is re-read from the database, so a stored 0 comes back as the 4000 the next
    /// start will resolve it to — the source's route instead echoes `commons.state`,
    /// which is the only place the two disagree.
    pub fn set_memory_config(
        &self,
        enabled: bool,
        auto_extract: bool,
        max_prompt_chars: i64,
    ) -> Result<MemoryConfig, MemoryWriteError> {
        if !(0..=MAX_PROMPT_CHARS).contains(&max_prompt_chars) {
            return Err(MemoryWriteError::Invalid("max_prompt_chars"));
        }
        let payload = format!(
            "{{\"enabled\": {enabled}, \"auto_extract\": {auto_extract}, \"max_prompt_chars\": {max_prompt_chars}}}"
        );
        self.conn.execute(
            "INSERT INTO settings (key, value, updated_at) VALUES ('memory_config', ?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
            params![payload, stamp_now()],
        )?;
        Ok(self.memory_config()?)
    }
}

impl Store {
    /// Every stored memory, by name (`list_memories`).
    pub fn list_memories(&self) -> rusqlite::Result<Vec<Memory>> {
        let mut stmt = self.conn.prepare(
            "SELECT memory_id, name, type, description, body, source_task_id,
                    created_at, updated_at
             FROM memories ORDER BY name",
        )?;
        let rows = stmt.query_map([], memory_from_row)?;
        rows.collect()
    }

    /// The switches, resolved the way startup resolves them: the stored row when it
    /// parses, the code's defaults otherwise.
    pub fn memory_config(&self) -> rusqlite::Result<MemoryConfig> {
        let mut stmt = self
            .conn
            .prepare("SELECT value FROM settings WHERE key = 'memory_config'")?;
        let mut rows = stmt.query([])?;
        let payload = match rows.next()? {
            None => None,
            Some(row) => {
                let text: String = row.get(0)?;
                // `_get_json_setting` returns None for bad JSON and for a JSON value
                // that is not an object, which is why both cases fall through to the
                // defaults instead of erroring.
                serde_json::from_str::<serde_json::Value>(&text)
                    .ok()
                    .filter(serde_json::Value::is_object)
            }
        };
        let total = self.count_memories()?;
        Ok(match payload {
            None => MemoryConfig {
                enabled: true,
                auto_extract: true,
                max_prompt_chars: DEFAULT_MAX_PROMPT_CHARS,
                source: "default".to_string(),
                total,
            },
            Some(payload) => MemoryConfig {
                enabled: truthy(
                    payload
                        .get("enabled")
                        .unwrap_or(&serde_json::Value::Bool(true)),
                ),
                auto_extract: truthy(
                    payload
                        .get("auto_extract")
                        .unwrap_or(&serde_json::Value::Bool(true)),
                ),
                max_prompt_chars: clamp_prompt_chars(payload.get("max_prompt_chars")),
                source: "database".to_string(),
                total,
            },
        })
    }

    pub fn count_memories(&self) -> rusqlite::Result<i64> {
        let mut stmt = self
            .conn
            .prepare("SELECT COUNT(*) AS total FROM memories")?;
        let total: Option<i64> = stmt.query_row([], |row| row.get(0))?;
        Ok(total.unwrap_or(0))
    }
}

fn memory_from_row(row: &Row) -> rusqlite::Result<Memory> {
    let source_task_id: Option<String> = row.get("source_task_id")?;
    Ok(Memory {
        memory_id: row.get("memory_id")?,
        name: row.get("name")?,
        kind: row.get("type")?,
        description: row.get("description")?,
        body: row.get("body")?,
        source_task_id: source_task_id.unwrap_or_default(),
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

/// `_as_int(value) or 0`, then `_clamp_memory_prompt_chars(value or None)`.
///
/// The double `or 0` / `or None` round trip in the source is not redundant: a stored
/// 0 means "unset" and resolves to the default, while a negative number is clamped
/// to 0 and stays 0. Both cases are reproduced, because a page that showed 4000 for
/// a stored -5 would disagree with the prompt the agent actually builds.
fn clamp_prompt_chars(value: Option<&serde_json::Value>) -> i64 {
    let stored = match value {
        None => 0,
        Some(serde_json::Value::Null) => 0,
        Some(serde_json::Value::Bool(flag)) => i64::from(*flag),
        Some(serde_json::Value::Number(number)) => number
            .as_i64()
            .or_else(|| number.as_f64().map(|value| value.trunc() as i64))
            .unwrap_or(0),
        Some(serde_json::Value::String(text)) => text.trim().parse().unwrap_or(0),
        Some(_) => 0,
    };
    if stored == 0 {
        return DEFAULT_MAX_PROMPT_CHARS;
    }
    stored.clamp(0, MAX_PROMPT_CHARS)
}
