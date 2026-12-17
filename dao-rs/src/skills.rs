//! The configured skill roots, from the `settings` rows in `dao/settings.py`.
//!
//! This is only the *configuration* half of the skills page. Walking the folders is
//! `skill-rs`, because it needs a file system rather than a connection — the page's
//! list is the one read in the port whose answer comes from disk.
//!
//! `get_skills_roots` has three shapes, and the order between them matters:
//!
//! 1. `skills_roots` holds JSON `{"roots": [...]}`.
//! 2. If that row is absent **or unreadable**, the legacy single-path row
//!    `skills_root` is read as a one-entry list — so an installation upgraded from
//!    the single-folder version keeps its folder.
//! 3. Otherwise the answer is `None`, meaning "never saved", which lets the caller
//!    fall back to `SKILLS_ROOT` and then to the repository folder.
//!
//! A row that exists but says something unusable (`[]`, `{"roots": 5}`) is `None`
//! as well, and that is not the same as an empty list: `None` still reads the legacy
//! row, an empty list does not. `stored_skill_roots` keeps the distinction by
//! returning `Option<Vec<_>>`.
//!
//! The write half is `PUT /api/admin/skills-roots`, which replaces the whole list.
//! It needs the same normalization the reader applies (`normalize_roots`), and this
//! crate keeps its own copy of it because `skill-rs` is not a dependency: the other
//! direction — pulling SQLite into the file-system crate — is worse than a second
//! thirty-line function. A test compares the two copies so they cannot drift.

use rusqlite::Result;
use serde::Serialize;
use serde_json::Value;

use crate::{Store, stamp_now, truthy};

/// `SkillRootEntry.path`'s upper bound, from `commons/schemas/tools.py`.
pub const MAX_SKILL_ROOT_CHARS: usize = 1024;

/// One root folder, from the `SkillRoot` model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SkillRoot {
    /// Where the folder is, as stored — not normalized, not resolved.
    pub path: String,
    /// Where an imported skill is copied. Exactly one entry is meant to carry it;
    /// `normalize_roots` enforces that on the way in, the store does not on the way out.
    pub is_default: bool,
}

/// Why a skills-root write was refused, in the layers the source has.
#[derive(Debug)]
pub enum SkillRootsError {
    /// Which request field the schema refused; the message is this side's.
    Invalid(&'static str),
    /// Nothing survived normalization: the route's 400.
    Empty,
    Store(rusqlite::Error),
}

impl SkillRootsError {
    pub fn status(&self) -> u16 {
        match self {
            Self::Invalid(_) => 422,
            Self::Empty => 400,
            Self::Store(_) => 500,
        }
    }

    pub fn detail(&self) -> String {
        match self {
            Self::Invalid(field) => match *field {
                "path" => format!("路径需 1–{MAX_SKILL_ROOT_CHARS} 字。"),
                "roots" => "roots 需为列表。".to_string(),
                _ => "请求字段不合法。".to_string(),
            },
            // The route's own sentence, verbatim.
            Self::Empty => "At least one skills root is required.".to_string(),
            Self::Store(error) => format!("写入技能根文件夹失败：{error}"),
        }
    }
}

impl std::fmt::Display for SkillRootsError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.detail())
    }
}

impl std::error::Error for SkillRootsError {}

impl From<rusqlite::Error> for SkillRootsError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Store(error)
    }
}

impl Store {
    /// Every stored root in scan order, `None` when nothing usable was ever saved.
    pub fn stored_skill_roots(&self) -> Result<Option<Vec<SkillRoot>>> {
        // `_get_json_setting`: None for a missing row, invalid JSON, or JSON that is
        // not an object. All three fall through to the legacy row below.
        let payload = self
            .setting_text("skills_roots")?
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .filter(Value::is_object);

        let Some(payload) = payload else {
            let Some(legacy) = self.setting_text("skills_root")? else {
                return Ok(None);
            };
            let path = legacy.trim();
            if path.is_empty() {
                return Ok(None);
            }
            return Ok(Some(vec![SkillRoot {
                path: path.to_string(),
                is_default: true,
            }]));
        };

        // A well-formed row with the wrong shape is "nothing saved", not "no roots".
        let Some(items) = payload.get("roots").and_then(Value::as_array) else {
            return Ok(None);
        };
        let mut roots = Vec::new();
        for item in items {
            let Some(item) = item.as_object() else {
                continue;
            };
            let path = match item.get("path") {
                None => String::new(),
                // `str(value or "")`: every falsy JSON shape becomes the empty
                // string, everything else is stringified. Only a string is a real
                // path here, but a hand-edited row can hold anything.
                Some(value) => {
                    if truthy(value) {
                        match value {
                            Value::String(text) => text.clone(),
                            other => other.to_string(),
                        }
                    } else {
                        String::new()
                    }
                }
            };
            let path = path.trim();
            if path.is_empty() {
                continue;
            }
            roots.push(SkillRoot {
                path: path.to_string(),
                is_default: item.get("is_default").is_some_and(truthy),
            });
        }
        Ok(Some(roots))
    }

    fn setting_text(&self, key: &str) -> Result<Option<String>> {
        let mut stmt = self
            .conn
            .prepare("SELECT value FROM settings WHERE key = ?")?;
        let mut rows = stmt.query([key])?;
        match rows.next()? {
            None => Ok(None),
            Some(row) => Ok(Some(row.get(0)?)),
        }
    }

    /// `PUT /api/admin/skills-roots`: replace the whole list in one write.
    ///
    /// The order is the route's: the schema's two path bounds first (422, nothing
    /// written), then normalization, then the "nothing left" refusal (400), then the
    /// row. The return value is the list **read back**, which is what the next page
    /// load will see — the same choice `set_memory_config` makes, and for the same
    /// reason: there is no live `commons.state` here to echo.
    pub fn set_skill_roots(
        &self,
        entries: &[SkillRoot],
    ) -> std::result::Result<Vec<SkillRoot>, SkillRootsError> {
        for entry in entries {
            let chars = entry.path.chars().count();
            if chars == 0 || chars > MAX_SKILL_ROOT_CHARS {
                return Err(SkillRootsError::Invalid("path"));
            }
        }
        let roots = normalize_roots(entries);
        if roots.is_empty() {
            return Err(SkillRootsError::Empty);
        }
        // One row, `json.dumps`'s default separators, and `ensure_ascii=True` — a
        // Chinese folder is stored as `\uXXXX`, because the row is the evidence and
        // it has to match the source's bytes, not just its meaning.
        let items: Vec<String> = roots
            .iter()
            .map(|root| {
                format!(
                    "{{\"path\": {}, \"is_default\": {}}}",
                    crate::python_json_string(&root.path),
                    if root.is_default { "true" } else { "false" }
                )
            })
            .collect();
        let payload = format!("{{\"roots\": [{}]}}", items.join(", "));
        self.conn.execute(
            "INSERT INTO settings (key, value, updated_at) VALUES ('skills_roots', ?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
            rusqlite::params![payload, stamp_now()],
        )?;
        let stored = self.stored_skill_roots()?.unwrap_or_default();
        Ok(normalize_roots(&stored))
    }
}

/// `normalize_skills_roots`: drop blanks and duplicates, keep exactly one default.
///
/// A copy of `skill_rs::normalize_roots`, for the dependency reason in the module
/// comment. Paths are compared the way `os.path.normcase(os.path.normpath(path))`
/// does, so `E:/skills` and `e:\skills\` are one folder; the spelling of the entry
/// that came first is what survives, because that is the one someone typed.
pub fn normalize_roots(entries: &[SkillRoot]) -> Vec<SkillRoot> {
    let mut roots: Vec<SkillRoot> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for entry in entries {
        let path = entry.path.trim();
        if path.is_empty() {
            continue;
        }
        let key = norm_key(path);
        if seen.contains(&key) {
            continue;
        }
        seen.push(key);
        roots.push(SkillRoot {
            path: path.to_string(),
            is_default: entry.is_default,
        });
    }
    // Nothing marked means the first entry is the default.
    if !roots.is_empty() && !roots.iter().any(|root| root.is_default) {
        roots[0].is_default = true;
    }
    // Two marked is a stored mistake; the first one wins.
    let mut default_seen = false;
    for root in &mut roots {
        if !root.is_default {
            continue;
        }
        if default_seen {
            root.is_default = false;
        } else {
            default_seen = true;
        }
    }
    roots
}

/// `os.path.normcase(os.path.normpath(path))`, for duplicate checks only. Shared
/// with the workspace root uniqueness check.
pub(crate) fn norm_key(path: &str) -> String {
    let normalized = norm_path(path);
    if cfg!(windows) {
        normalized.to_lowercase()
    } else {
        normalized
    }
}

/// `os.path.normpath`, reduced to what decides equality: separator style, `.` /
/// `..` segments, repeated separators, and a trailing separator.
fn norm_path(path: &str) -> String {
    let sep = if cfg!(windows) { '\\' } else { '/' };
    let text: String = if cfg!(windows) {
        path.chars()
            .map(|c| if c == '/' { '\\' } else { c })
            .collect()
    } else {
        path.to_string()
    };
    let (prefix, rest) = split_prefix(&text);
    let absolute = rest.starts_with(sep);
    let mut segments: Vec<&str> = Vec::new();
    for segment in rest.split(sep) {
        match segment {
            "" | "." => {}
            // `..` at the root has nowhere to go, which is also what normpath does.
            ".." => {
                segments.pop();
            }
            other => segments.push(other),
        }
    }
    let mut out = prefix;
    if absolute && !out.ends_with(sep) {
        out.push(sep);
    }
    out.push_str(&segments.join(&sep.to_string()));
    if out.is_empty() {
        return ".".to_string();
    }
    out
}

/// The part of a path that is not a segment: `C:` on Windows, `\\server\share` for
/// a UNC path.
fn split_prefix(text: &str) -> (String, String) {
    if !cfg!(windows) {
        return (String::new(), text.to_string());
    }
    if let Some(unc) = text.strip_prefix("\\\\") {
        let mut parts = unc.splitn(3, '\\');
        let server = parts.next().unwrap_or("");
        let share = parts.next().unwrap_or("");
        let rest = parts.next().unwrap_or("");
        return (format!("\\\\{server}\\{share}"), rest.to_string());
    }
    let bytes = text.as_bytes();
    if bytes.len() >= 2 && bytes[1] == b':' {
        return (text[..2].to_string(), text[2..].to_string());
    }
    (String::new(), text.to_string())
}

