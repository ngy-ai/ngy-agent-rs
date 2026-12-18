//! The saved workflows this build ships, from `agent/workflows/builtin/`.
//!
//! Adding one means adding a module here that exposes a [`SavedWorkflow`] and
//! listing it in [`BUILTIN_WORKFLOWS`]. Its name and description then reach the
//! model through the `workflow` tool's description and `name` enum, so nothing
//! else has to be edited.

use std::sync::{Arc, OnceLock};

use serde_json::{Map, Value, json};

use crate::jsonutil::truthy;
use crate::workflow::errors::WorkflowError;
use crate::workflow::meta::parse_meta;
use crate::workflow::primitives::{ExecutionState, Stage, Thunk};
use crate::workflow::registry::{SavedWorkflow, WorkflowRegistry};

pub const REVIEW_NAME: &str = "review-changes";
pub const REVIEW_DESCRIPTION: &str = "Review supplied change context across correctness, security, performance and style, verify every finding adversarially, and return only the confirmed ones ordered by severity. Pass the diff or file text in args.changes.";
pub const REVIEW_PHASES: [&str; 2] = ["Review", "Verify"];
pub const REVIEW_DIMENSIONS: [&str; 4] = ["correctness", "security", "performance", "style"];
pub const NO_CONTEXT: &str = "No change context was supplied.";

/// `FINDINGS_SCHEMA` from `agent/workflows/builtin/review_changes.py`.
pub fn findings_schema() -> Value {
    json!({
        "type": "object",
        "required": ["findings"],
        "properties": {
            "findings": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["title", "severity"],
                    "properties": {
                        "title": {"type": "string"},
                        "severity": {"type": "string", "enum": ["high", "medium", "low"]},
                    },
                },
            },
        },
    })
}

/// `VERDICT_SCHEMA` from `agent/workflows/builtin/review_changes.py`.
pub fn verdict_schema() -> Value {
    json!({
        "type": "object",
        "required": ["isReal", "reason"],
        "properties": {
            "isReal": {"type": "boolean"},
            "reason": {"type": "string"},
        },
    })
}

fn severity_rank(severity: Option<&str>) -> u8 {
    match severity {
        Some("high") => 0,
        Some("medium") => 1,
        Some("low") => 2,
        _ => 3,
    }
}

/// `review_changes`: pipeline over review dimensions, then merge the confirmed
/// findings.
pub fn review_changes(
    ctx: &ExecutionState,
    args: &Map<String, Value>,
) -> Result<Value, WorkflowError> {
    ctx.phase("Review")?;
    let changes = match args.get("changes") {
        None => "",
        Some(Value::String(text)) => text.as_str(),
        Some(_) => {
            return Err(WorkflowError::input("args.changes must be a string"));
        }
    };
    let material = if changes.trim().is_empty() {
        NO_CONTEXT.to_string()
    } else {
        changes.trim().to_string()
    };

    let findings_schema = findings_schema();
    let verdict_schema = verdict_schema();

    let audit = {
        let material = material.clone();
        let findings_schema = findings_schema.clone();
        Arc::new(
            move |_value: &Value,
                  dimension: &Value,
                  _index: usize|
                  -> Result<Value, WorkflowError> {
                let dimension = dimension.as_str().unwrap_or("");
                let out = ctx.agent(
                    &format!(
                        "Review this change context for {dimension} issues. Report only issues \
                         supported by the supplied text; return an empty list when you find none.\n\n\
                         {material}"
                    ),
                    Some(&findings_schema),
                    Some(&format!("audit:{dimension}")),
                    Some("Review"),
                )?;
                let findings = out
                    .as_object()
                    .and_then(|map| map.get("findings"))
                    .cloned()
                    .ok_or_else(|| WorkflowError::other("KeyError", "'findings'"))?;
                let mut audited = Map::new();
                audited.insert("dimension".to_string(), json!(dimension));
                audited.insert("findings".to_string(), findings);
                Ok(Value::Object(audited))
            },
        ) as Stage<'_>
    };

    let verify = {
        let material = material.clone();
        let verdict_schema = verdict_schema.clone();
        Arc::new(
            move |audited: &Value,
                  dimension: &Value,
                  _index: usize|
                  -> Result<Value, WorkflowError> {
                ctx.phase("Verify")?;
                let dimension = dimension.as_str().unwrap_or("");
                let findings = audited
                    .get("findings")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                let mut thunks: Vec<Thunk<'_>> = Vec::with_capacity(findings.len());
                for finding in &findings {
                    let title = finding.get("title").cloned().unwrap_or(Value::Null);
                    let severity = finding.get("severity").cloned().unwrap_or(Value::Null);
                    let prompt = format!(
                        "Adversarially verify this {dimension} finding against the supplied \
                         change context.\n\nChange context:\n{material}\n\nFinding:\n{} (severity \
                         {})",
                        pycompat::str_of(&title),
                        pycompat::str_of(&severity)
                    );
                    let label = format!("verify:{dimension}:{}", pycompat::str_of(&title));
                    let schema = verdict_schema.clone();
                    thunks.push(Box::new(move || {
                        ctx.agent(&prompt, Some(&schema), Some(&label), Some("Verify"))
                    }));
                }
                let verdicts = ctx.parallel(thunks)?;
                let mut confirmed = Vec::new();
                for (finding, verdict) in findings.iter().zip(verdicts.iter()) {
                    let is_real = verdict
                        .as_object()
                        .and_then(|map| map.get("isReal"))
                        .is_some_and(truthy);
                    if is_real {
                        confirmed.push(finding.clone());
                    }
                }
                let mut result = Map::new();
                result.insert("dimension".to_string(), json!(dimension));
                result.insert("confirmed".to_string(), Value::Array(confirmed));
                Ok(Value::Object(result))
            },
        ) as Stage<'_>
    };

    let dimensions: Vec<Value> = REVIEW_DIMENSIONS
        .iter()
        .map(|dimension| json!(dimension))
        .collect();
    let stages = vec![audit, verify];
    let results = ctx.pipeline(dimensions, &stages)?;

    let mut merged: Vec<Value> = Vec::new();
    for result in results {
        let dimension = result.get("dimension").cloned().unwrap_or(Value::Null);
        if let Some(items) = result.get("confirmed").and_then(Value::as_array) {
            for finding in items {
                let mut item = Map::new();
                item.insert("dimension".to_string(), dimension.clone());
                if let Some(finding) = finding.as_object() {
                    for (key, value) in finding {
                        item.insert(key.clone(), value.clone());
                    }
                }
                merged.push(Value::Object(item));
            }
        }
    }
    merged.sort_by_key(|item| severity_rank(item.get("severity").and_then(Value::as_str)));
    ctx.log(&format!("confirmed {} finding(s)", merged.len()));
    Ok(json!({"confirmed": merged}))
}

/// The builtin workflow tuple.
pub fn builtin_workflows() -> Vec<Arc<SavedWorkflow>> {
    let meta = json!({
        "name": REVIEW_NAME,
        "description": REVIEW_DESCRIPTION,
        "phases": REVIEW_PHASES,
    });
    let list_meta = parse_meta(&meta).expect("builtin review-changes meta");
    vec![Arc::new(SavedWorkflow {
        meta: list_meta,
        script: Arc::new(review_changes),
    })]
}

/// The registry the runtime uses when the caller passes none.
pub fn default_registry() -> Arc<WorkflowRegistry> {
    static REGISTRY: OnceLock<Arc<WorkflowRegistry>> = OnceLock::new();
    REGISTRY
        .get_or_init(|| {
            let mut registry = WorkflowRegistry::new();
            for workflow in builtin_workflows() {
                registry
                    .add(workflow)
                    .expect("builtin workflow registration");
            }
            Arc::new(registry)
        })
        .clone()
}
