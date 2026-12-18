//! The host's saved workflows: trusted scripts the model may launch by name,
//! from `agent/workflows/registry.py`.
//!
//! The model never submits code, only a name that must exist here. That is the
//! whole security model of the tool: orchestration is written and reviewed by
//! the host, and the model's only choice is *which* saved plan to run and with
//! what arguments.

use std::sync::Arc;

use serde_json::{Map, Value};

use crate::workflow::errors::WorkflowError;
use crate::workflow::meta::{WorkflowMeta, parse_meta};
use crate::workflow::primitives::ExecutionState;

/// One trusted orchestration script: `(ctx, args) -> result`. The return value
/// becomes the workflow's own result, which the tool hands back to the model.
pub type WorkflowScript =
    dyn Fn(&ExecutionState, &Map<String, Value>) -> Result<Value, WorkflowError> + Send + Sync;

#[derive(Clone)]
pub struct SavedWorkflow {
    pub meta: WorkflowMeta,
    pub script: Arc<WorkflowScript>,
}

impl SavedWorkflow {
    pub fn name(&self) -> &str {
        &self.meta.name
    }
}

/// Name -> saved workflow, with registration-time validation.
///
/// An instance rather than module-level globals so a test can register its own
/// scripts without leaking them into the model-visible catalog.
#[derive(Default)]
pub struct WorkflowRegistry {
    by_name: Vec<(String, Arc<SavedWorkflow>)>,
}

impl WorkflowRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Validate `meta` and add the script under its name.
    pub fn register(
        &mut self,
        meta: &Value,
        script: Arc<WorkflowScript>,
    ) -> Result<Arc<SavedWorkflow>, WorkflowError> {
        let saved = Arc::new(SavedWorkflow {
            meta: parse_meta(meta)?,
            script,
        });
        self.add(saved.clone())?;
        Ok(saved)
    }

    pub fn add(
        &mut self,
        workflow: Arc<SavedWorkflow>,
    ) -> Result<Arc<SavedWorkflow>, WorkflowError> {
        if workflow.meta.name.is_empty() {
            return Err(WorkflowError::input("workflow name must not be blank"));
        }
        if self
            .by_name
            .iter()
            .any(|(name, _)| name == &workflow.meta.name)
        {
            return Err(WorkflowError::input(format!(
                "workflow '{}' is registered twice",
                workflow.meta.name
            )));
        }
        self.by_name
            .push((workflow.meta.name.clone(), workflow.clone()));
        Ok(workflow)
    }

    /// The workflow called `name`; a blank or unknown name is an input error.
    pub fn get(&self, name: &str) -> Result<Arc<SavedWorkflow>, WorkflowError> {
        let key = name.trim();
        if key.is_empty() {
            return Err(WorkflowError::input(
                "workflow name must be a non-empty string",
            ));
        }
        if let Some((_, workflow)) = self.by_name.iter().find(|(name, _)| name == key) {
            return Ok(workflow.clone());
        }
        let known = self.names().join(", ");
        let known = if known.is_empty() {
            "(none)".to_string()
        } else {
            known
        };
        Err(WorkflowError::input(format!(
            "unknown workflow '{key}'; available workflows: {known}"
        )))
    }

    pub fn names(&self) -> Vec<String> {
        self.by_name.iter().map(|(name, _)| name.clone()).collect()
    }

    /// Metadata in registration order (the description reads top down).
    pub fn catalog(&self) -> Vec<WorkflowMeta> {
        self.by_name
            .iter()
            .map(|(_, workflow)| workflow.meta.clone())
            .collect()
    }

    pub fn len(&self) -> usize {
        self.by_name.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_name.is_empty()
    }
}
