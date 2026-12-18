//! Running one saved workflow: the envelope around a script, from
//! `agent/workflows/runtime.py`.
//!
//! This module owns everything a script must not have to think about:
//! resolving the name against the host registry (the model cannot submit code),
//! reserving a run id and holding its lock for the whole lifecycle, opening,
//! replaying and closing the journal, recording the run's snapshot and output
//! next to the journal, and turning a finished, failed or stopped script into
//! one JSON result for the model.

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

use serde_json::{Map, Value, json};

use crate::events::EventEmitter;
use crate::loop_run::StopCheck;
use crate::workflow::builtin::default_registry;
use crate::workflow::errors::WorkflowError;
use crate::workflow::journal::WorkflowJournal;
use crate::workflow::primitives::{Budget, ExecutionLimits, ExecutionState};
use crate::workflow::registry::{SavedWorkflow, WorkflowRegistry};
use crate::workflow::store::{
    ensure_workflow_directory, journal_path, output_path, read_json, reserve_run_id, run_lock,
    snapshot_path, validate_run_id, write_json,
};
use crate::workflow::task::{WorkflowReporter, WorkflowTask};

pub const STATUS_COMPLETED: &str = "completed";
pub const STATUS_FAILED: &str = "failed";
pub const STATUS_STOPPED: &str = "stopped";

/// One sub-agent answer, plus what it cost.
#[derive(Debug, Clone, PartialEq)]
pub struct RunnerOutput {
    pub value: Value,
    pub tokens: i64,
}

/// Whatever `agent()` calls. Synchronous on purpose: the runtime runs it on the
/// calling branch's thread, and `parallel`/`pipeline` spread branches over
/// threads.
pub trait AgentRunner: Send + Sync {
    fn run(
        &self,
        prompt: &str,
        schema: Option<&Value>,
        label: Option<&str>,
    ) -> Result<RunnerOutput, WorkflowError>;
}

/// One run-bound entry point to the saved workflow registry.
pub struct WorkflowRuntime {
    runner: Arc<dyn AgentRunner>,
    registry: Arc<WorkflowRegistry>,
    base_dir: Option<String>,
    emitter: EventEmitter,
    should_stop: Option<StopCheck>,
    agent_cap: usize,
}

impl WorkflowRuntime {
    pub fn new(
        runner: Arc<dyn AgentRunner>,
        registry: Option<Arc<WorkflowRegistry>>,
        base_dir: Option<String>,
        emitter: EventEmitter,
        should_stop: Option<StopCheck>,
    ) -> Self {
        Self {
            runner,
            registry: registry.unwrap_or_else(default_registry),
            base_dir,
            emitter,
            should_stop,
            agent_cap: crate::workflow::primitives::AGENT_CAP,
        }
    }

    /// The source tests patch `primitives.AGENT_CAP`; this is the same hook.
    pub fn with_agent_cap(mut self, cap: usize) -> Self {
        self.agent_cap = cap;
        self
    }

    pub fn registry(&self) -> &Arc<WorkflowRegistry> {
        &self.registry
    }

    /// Run (or resume) one workflow and return the tool result. Input problems
    /// raise: an unknown name, arguments that are not an object, a run id from
    /// another workflow or another argument set. A script that fails *while
    /// running* is a run outcome instead, returned with `status="failed"` so the
    /// model sees what happened without losing the run id.
    pub fn run(
        &self,
        name: &str,
        args: Option<&Value>,
        resume_from_run_id: Option<&str>,
    ) -> Result<Value, WorkflowError> {
        let workflow = self.registry.get(name)?;
        let args_map: Option<Map<String, Value>> = match args {
            None => None,
            Some(Value::Object(map)) => Some(map.clone()),
            Some(_) => {
                return Err(WorkflowError::input("workflow args must be an object"));
            }
        };
        let resuming = resume_from_run_id.is_some();
        if !resuming {
            // Validated before a run id is reserved, so a bad budget leaves no
            // file behind.
            Budget::from_value(args_map.as_ref().and_then(|map| map.get("budget")))?;
        }
        let directory = ensure_workflow_directory(self.base_dir.as_deref())?;
        let run_id = match resume_from_run_id {
            Some(run_id) => {
                validate_run_id(run_id)?;
                run_id.to_string()
            }
            None => reserve_run_id(workflow.name(), &directory)?,
        };
        let _guard = run_lock(&run_id, &directory)?;
        self.run_locked(&workflow, args_map.as_ref(), &run_id, resuming, &directory)
    }

    fn run_locked(
        &self,
        workflow: &SavedWorkflow,
        args: Option<&Map<String, Value>>,
        run_id: &str,
        resuming: bool,
        directory: &Path,
    ) -> Result<Value, WorkflowError> {
        let (args_map, journal) = self.open(workflow, args, run_id, resuming, directory)?;
        let journal = Arc::new(Mutex::new(journal));
        let task = Arc::new(Mutex::new(WorkflowTask::new(
            format!("workflow_{run_id}"),
            run_id.to_string(),
            workflow.name().to_string(),
        )));
        let reporter = WorkflowReporter::new(self.emitter.clone(), task.clone());

        let outcome = (|| -> Result<Value, WorkflowError> {
            reporter.started(&workflow.meta.phases, resuming);
            self.write_snapshot(directory, workflow, &args_map, &task, run_id)?;
            let state = ExecutionState::new(
                task.clone(),
                journal.clone(),
                self.runner.clone(),
                Budget::from_value(args_map.get("budget"))?,
                args_map.clone(),
                self.registry.clone(),
                reporter.clone(),
                0,
                Arc::new(ExecutionLimits::with_cap(self.agent_cap)),
                self.should_stop.clone(),
            );
            (workflow.script)(&state, &args_map)
        })();
        lock(&journal).close();

        let (status, result_value, error) = match outcome {
            Ok(value) => (STATUS_COMPLETED.to_string(), Some(value), None),
            Err(error) if error.is_stopped() => {
                (STATUS_STOPPED.to_string(), None, Some(error.message))
            }
            Err(error) => (
                STATUS_FAILED.to_string(),
                None,
                Some(error.describe_failure()),
            ),
        };
        {
            let mut task = lock(&task);
            task.status = status.clone();
        }

        let output = output_path(directory, run_id);
        let output_file = output.to_string_lossy().into_owned();
        let written = match &error {
            Some(message) => json!({"error": message}),
            None => result_value.clone().unwrap_or(Value::Null),
        };
        write_json(&output, &written)?;
        self.write_snapshot(directory, workflow, &args_map, &task, run_id)?;
        reporter.finished(&status, &output_file, error.as_deref());
        Ok(tool_result(
            &task,
            result_value,
            error.as_deref(),
            &output_file,
        ))
    }

    fn open(
        &self,
        workflow: &SavedWorkflow,
        args: Option<&Map<String, Value>>,
        run_id: &str,
        resuming: bool,
        directory: &Path,
    ) -> Result<(Map<String, Value>, WorkflowJournal), WorkflowError> {
        if !resuming {
            let args_map = args.cloned().unwrap_or_default();
            let journal = WorkflowJournal::new(&journal_path(directory, run_id), false)?;
            return Ok((args_map, journal));
        }
        let snapshot = read_json(&snapshot_path(directory, run_id))?;
        if snapshot.get("workflow").and_then(Value::as_str) != Some(workflow.name()) {
            return Err(WorkflowError::input(
                "resume_from_run_id belongs to a different workflow",
            ));
        }
        let saved_args = snapshot.get("args").cloned().unwrap_or(Value::Null);
        let saved_args = if crate::jsonutil::truthy(&saved_args) {
            match saved_args.as_object() {
                Some(map) => map.clone(),
                None => {
                    return Err(WorkflowError::input("the saved run has invalid arguments"));
                }
            }
        } else {
            Map::new()
        };
        let chosen = match args {
            None => saved_args.clone(),
            Some(given) => {
                if given != &saved_args {
                    return Err(WorkflowError::input(
                        "resume args do not match the original run; omit args to reuse them",
                    ));
                }
                given.clone()
            }
        };
        let journal = WorkflowJournal::new(&journal_path(directory, run_id), true)?;
        Ok((chosen, journal))
    }

    fn write_snapshot(
        &self,
        directory: &Path,
        workflow: &SavedWorkflow,
        args: &Map<String, Value>,
        task: &Arc<Mutex<WorkflowTask>>,
        run_id: &str,
    ) -> Result<(), WorkflowError> {
        let mut snapshot = Map::new();
        snapshot.insert("run_id".to_string(), json!(run_id));
        snapshot.insert("workflow".to_string(), json!(workflow.name()));
        snapshot.insert("args".to_string(), Value::Object(args.clone()));
        snapshot.insert(
            "output_file".to_string(),
            json!(output_path(directory, run_id).to_string_lossy()),
        );
        snapshot.insert("task".to_string(), lock(task).to_dict());
        write_json(&snapshot_path(directory, run_id), &Value::Object(snapshot))
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

fn tool_result(
    task: &Arc<Mutex<WorkflowTask>>,
    result: Option<Value>,
    error: Option<&str>,
    output_file: &str,
) -> Value {
    let task = lock(task);
    let mut payload = Map::new();
    payload.insert("run_id".to_string(), json!(task.run_id));
    // Spelled like the tool argument, so resuming is one field away.
    payload.insert("resume_from_run_id".to_string(), json!(task.run_id));
    payload.insert("workflow".to_string(), json!(task.workflow));
    payload.insert("status".to_string(), json!(task.status));
    payload.insert("agents".to_string(), json!(task.agents));
    payload.insert("tokens".to_string(), json!(task.tokens));
    payload.insert("output_file".to_string(), json!(output_file));
    let result = match error {
        Some(message) => json!({"error": message}),
        None => result.unwrap_or(Value::Null),
    };
    payload.insert("result".to_string(), result);
    if let Some(message) = error
        && !message.is_empty()
    {
        payload.insert("error".to_string(), json!(message));
    }
    Value::Object(payload)
}
