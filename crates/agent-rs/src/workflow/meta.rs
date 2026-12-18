//! Saved-workflow metadata: the name, the purpose and the phases a run
//! announces, from `agent/workflows/meta.py`.
//!
//! Everything here is **host registry** data, never model input. The model only
//! chooses a name and passes arguments, so a saved workflow is trusted code and
//! its metadata can be validated once, at registration time, instead of on every
//! call. The name is a slug because it ends up in the run id and therefore in the
//! file names of the run's journal, snapshot and output.

use std::sync::OnceLock;

use regex::Regex;
use serde_json::{Map, Value};

use crate::workflow::errors::WorkflowError;

/// 1-64 characters, leading alphanumeric: the reference implementation's shape,
/// so a name is safe as a file name component on every platform.
pub const WORKFLOW_NAME_PATTERN: &str = r"^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$";

/// A phase list is display metadata, not a program: a runaway list would only
/// bloat the description the model reads on every request.
pub const MAX_PHASES: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkflowMeta {
    pub name: String,
    pub description: String,
    pub phases: Vec<String>,
}

impl WorkflowMeta {
    pub fn to_dict(&self) -> Value {
        let mut map = Map::new();
        map.insert("name".to_string(), Value::String(self.name.clone()));
        map.insert(
            "description".to_string(),
            Value::String(self.description.clone()),
        );
        map.insert(
            "phases".to_string(),
            Value::Array(self.phases.iter().cloned().map(Value::String).collect()),
        );
        Value::Object(map)
    }
}

pub fn valid_workflow_name(name: &str) -> bool {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    let pattern =
        PATTERN.get_or_init(|| Regex::new(WORKFLOW_NAME_PATTERN).expect("workflow name regex"));
    pattern.is_match(name)
}

/// Validate a declarative `{"name", "description", "phases"}` mapping.
///
/// Raises [`WorkflowError`] naming the field that is wrong: a registration
/// mistake should fail when the workflow is registered, not when a user runs it.
pub fn parse_meta(raw: &Value) -> Result<WorkflowMeta, WorkflowError> {
    let Some(map) = raw.as_object() else {
        return Err(WorkflowError::input("workflow meta must be a mapping"));
    };
    let name = map.get("name").and_then(Value::as_str);
    if !name.is_some_and(valid_workflow_name) {
        return Err(WorkflowError::input(
            "workflow meta.name must be a 1-64 character slug using letters, numbers, '.', '_' or '-'",
        ));
    }
    let description = map
        .get("description")
        .and_then(Value::as_str)
        .filter(|text| !text.trim().is_empty());
    let Some(description) = description else {
        return Err(WorkflowError::input(
            "workflow meta.description must be a non-empty string",
        ));
    };
    let phases = parse_phases(map.get("phases"))?;
    Ok(WorkflowMeta {
        name: name.unwrap().to_string(),
        description: description.trim().to_string(),
        phases,
    })
}

fn parse_phases(raw: Option<&Value>) -> Result<Vec<String>, WorkflowError> {
    let items = match raw {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(Value::Array(items)) => items,
        Some(_) => {
            return Err(WorkflowError::input(
                "workflow meta.phases must be a sequence of non-empty strings",
            ));
        }
    };
    if items.len() > MAX_PHASES {
        return Err(WorkflowError::input(format!(
            "workflow meta.phases is limited to {MAX_PHASES} entries"
        )));
    }
    let mut phases = Vec::with_capacity(items.len());
    for item in items {
        match item.as_str() {
            Some(text) if !text.trim().is_empty() => phases.push(text.trim().to_string()),
            _ => {
                return Err(WorkflowError::input(
                    "workflow meta.phases must be a sequence of non-empty strings",
                ));
            }
        }
    }
    Ok(phases)
}
