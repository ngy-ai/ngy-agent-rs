//! `skill_create`: save one reusable skill into the skill library, from
//! `agent/tools/skill_create/`.
//!
//! The wrapper's whole job is wording: the safety rules (ASCII slug name,
//! relative POSIX paths, one top-level SKILL.md, size caps, never overwrite)
//! live in `skill-rs::install_skill_files`. A refusal is an answer for the model
//! to act on, not an exception to retry.

use dao_rs::Store;
use serde_json::{Value, json};
use skill_rs::{SkillFile, SkillRoot, SourceError, install_skill_files};

use crate::tools::{ToolEnv, ToolOutcome};

pub const SKILL_CREATE_TOOL_NAME: &str = "skill_create";

const NOT_CONFIGURED: &str = "The skill library root is not configured.";

fn outcome(model_text: String, details: Value) -> ToolOutcome {
    ToolOutcome {
        model_text,
        event_category: None,
        event_title: String::new(),
        details,
        images: Vec::new(),
    }
}

fn refusal(reason: &str, model_text: String, error: &str) -> ToolOutcome {
    outcome(
        model_text,
        json!({
            "success": false,
            "reason": reason,
            "error": error,
        }),
    )
}

/// Python's `str(value or "")`: falsy values become the empty string, anything
/// else its `str()` spelling.
fn python_str_or_empty(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::Bool(false)) => String::new(),
        Some(Value::Number(number)) if number.as_f64() == Some(0.0) => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(items)) if items.is_empty() => String::new(),
        Some(Value::Object(map)) if map.is_empty() => String::new(),
        Some(other) => pycompat::str_of(other),
    }
}

/// Turn the `files` argument into `SkillFile`s, keeping the source's order of
/// refusals for the shapes JSON can carry.
fn parse_files(value: Option<&Value>) -> Result<Vec<SkillFile>, SourceError> {
    let items = match value {
        None | Some(Value::Null) | Some(Value::Bool(false)) => return Ok(Vec::new()),
        Some(Value::String(text)) if text.is_empty() => return Ok(Vec::new()),
        Some(Value::Number(number)) if number.as_f64() == Some(0.0) => return Ok(Vec::new()),
        Some(Value::Array(items)) if items.is_empty() => return Ok(Vec::new()),
        Some(Value::Object(map)) if map.is_empty() => return Ok(Vec::new()),
        Some(Value::Array(items)) => items,
        // A non-empty string/object is iterable in Python; `_validated_paths`
        // checks its length first, then refuses the first element for not being
        // an object.
        Some(Value::String(text)) => {
            if text.chars().count() > skill_rs::MAX_FILES {
                return Err(SourceError::Invalid(format!(
                    "A skill may hold at most {} files.",
                    skill_rs::MAX_FILES
                )));
            }
            return Err(SourceError::Invalid(
                "Every file must be an object with 'path' and 'content'.".to_string(),
            ));
        }
        Some(Value::Object(map)) => {
            if map.len() > skill_rs::MAX_FILES {
                return Err(SourceError::Invalid(format!(
                    "A skill may hold at most {} files.",
                    skill_rs::MAX_FILES
                )));
            }
            return Err(SourceError::Invalid(
                "Every file must be an object with 'path' and 'content'.".to_string(),
            ));
        }
        Some(other) => {
            return Err(SourceError::Store(format!(
                "object of type '{}' has no len()",
                python_type_name(other)
            )));
        }
    };

    let mut files = Vec::with_capacity(items.len());
    for item in items {
        let Some(entry) = item.as_object() else {
            return Err(SourceError::Invalid(
                "Every file must be an object with 'path' and 'content'.".to_string(),
            ));
        };
        let content = match entry.get("content") {
            Some(Value::String(text)) => text.clone(),
            _ => {
                let raw_path = python_str_or_empty(entry.get("path"));
                return Err(SourceError::Invalid(format!(
                    "File {}: content must be text.",
                    pycompat::string_repr(&raw_path)
                )));
            }
        };
        files.push(SkillFile {
            path: python_str_or_empty(entry.get("path")),
            content,
        });
    }
    Ok(files)
}

fn python_type_name(value: &Value) -> &'static str {
    match value {
        Value::Null => "NoneType",
        Value::Bool(_) => "bool",
        Value::Number(number) if number.is_i64() || number.is_u64() => "int",
        Value::Number(_) => "float",
        Value::String(_) => "str",
        Value::Array(_) => "list",
        Value::Object(_) => "dict",
    }
}

/// `skill_create_impl`: install one skill or return the refusal's `(text, details)`.
pub fn skill_create_impl(
    name: &str,
    files: &[SkillFile],
    skills_root: Option<&str>,
) -> Result<(String, Value), SourceError> {
    let Some(root) = skills_root.filter(|root| !root.is_empty()) else {
        return Err(SourceError::Invalid(NOT_CONFIGURED.to_string()));
    };
    let installed = install_skill_files(root, name, files)?;
    let model_text = format!(
        "Saved skill {} ({} files) at {}.\nIt is now part of the skill library; the display name and description come from its SKILL.md frontmatter.",
        pycompat::string_repr(&installed.name),
        installed.file_count,
        installed.path,
    );
    Ok((
        model_text,
        json!({
            "success": true,
            "name": installed.name,
            "path": installed.path,
            "file_count": installed.file_count,
        }),
    ))
}

pub fn execute(env: &ToolEnv, arguments: &Value) -> ToolOutcome {
    let name = python_str_or_empty(arguments.get("name"));
    let files = match parse_files(arguments.get("files")) {
        Ok(files) => files,
        Err(error) => return error_outcome(error),
    };
    match skill_create_impl(&name, &files, env.skills_root.as_deref()) {
        Ok((model_text, details)) => outcome(model_text, details),
        Err(error) => error_outcome(error),
    }
}

fn error_outcome(error: SourceError) -> ToolOutcome {
    match error {
        SourceError::Invalid(message) => {
            refusal("invalid_skill", format!("Error: {message}"), &message)
        }
        SourceError::Conflict(message) => refusal(
            "conflict",
            format!(
                "Error: {message} Nothing was overwritten. Choose a different name, or tell the user how the existing skill should be updated."
            ),
            &message,
        ),
        SourceError::Store(message) => refusal(
            "write_error",
            format!("Error: the skill could not be saved: {message}"),
            &message,
        ),
    }
}

/// `resolve_skills_root`: stored roots first, then `SKILLS_ROOT`, then the
/// `skills` folder beside the database (the Python app's `ROOT_DIR / "skills"`).
pub fn resolve_skills_root(store: &Store) -> String {
    let stored = store.stored_skill_roots().ok().flatten().map(|roots| {
        roots
            .into_iter()
            .map(|root| SkillRoot {
                path: root.path,
                is_default: root.is_default,
            })
            .collect::<Vec<_>>()
    });
    let skills_env = std::env::var("SKILLS_ROOT").ok();
    let fallback = store
        .path()
        .and_then(|path| path.parent())
        .map(|dir| dir.join("skills").to_string_lossy().into_owned())
        .unwrap_or_default();
    let roots = skill_rs::resolve_roots(stored.as_deref(), skills_env.as_deref(), &fallback);
    skill_rs::resolve_root(&roots)
}
