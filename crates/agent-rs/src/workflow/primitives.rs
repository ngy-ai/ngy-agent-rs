//! The primitives a saved workflow script orchestrates with, from
//! `agent/workflows/primitives.py`.
//!
//! A script receives an [`ExecutionState`] and nothing else: no file handles, no
//! shell, no provider. Everything it can do is one of these:
//!
//! | primitive | what it does |
//! |---|---|
//! | `agent` | one focused model call, optionally with a JSON schema |
//! | `parallel` | barrier: every branch runs, then all results come back |
//! | `pipeline` | per-item staged flow, no barrier between stages |
//! | `phase` | name the current progress phase |
//! | `log` | one progress line |
//! | `workflow` | a nested saved workflow (one level only) |
//!
//! Two rules are enforced here rather than left to the scripts:
//!
//! - a branch failure waits for the branches already started, then raises, so
//!   the journal is closed with every successful call recorded and a resume does
//!   not redo that work;
//! - a stop request interrupts at call boundaries only, never mid-request.

use std::collections::HashSet;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

use serde_json::{Map, Value};

use crate::loop_run::StopCheck;
use crate::workflow::errors::WorkflowError;
use crate::workflow::journal::{WorkflowJournal, call_key};
use crate::workflow::registry::WorkflowRegistry;
use crate::workflow::runtime::{AgentRunner, RunnerOutput};
use crate::workflow::schema::validate;
use crate::workflow::task::{WorkflowReporter, WorkflowTask};

/// Hard caps shared by a run and every nested workflow inside it.
pub const AGENT_CAP: usize = 1000;
pub const CONCURRENCY: usize = 8;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

/// A run-wide token budget; `None` means "no cap".
#[derive(Debug, Clone)]
pub struct Budget {
    total: Option<i128>,
    spent: i128,
}

impl Budget {
    /// The source's `Budget(total)` validation.
    pub fn from_value(value: Option<&Value>) -> Result<Self, WorkflowError> {
        let total = match value {
            None | Some(Value::Null) => None,
            Some(Value::Number(number)) => {
                if let Some(unsigned) = number.as_u64() {
                    Some(i128::from(unsigned))
                } else if let Some(signed) = number.as_i64() {
                    if signed < 0 {
                        return Err(budget_error());
                    }
                    Some(i128::from(signed))
                } else {
                    return Err(budget_error());
                }
            }
            Some(_) => return Err(budget_error()),
        };
        Ok(Self { total, spent: 0 })
    }

    pub fn add(&mut self, tokens: i64) -> Result<(), WorkflowError> {
        let count = i128::from(tokens);
        if let Some(total) = self.total
            && self.spent + count > total
        {
            return Err(WorkflowError::input(format!(
                "workflow token budget exceeded ({} > {total})",
                self.spent + count
            )));
        }
        self.spent += count;
        Ok(())
    }

    pub fn spent(&self) -> i128 {
        self.spent
    }

    pub fn remaining(&self) -> f64 {
        match self.total {
            None => f64::INFINITY,
            Some(total) => (total - self.spent).max(0) as f64,
        }
    }

    pub fn total(&self) -> Option<i128> {
        self.total
    }
}

fn budget_error() -> WorkflowError {
    WorkflowError::input("workflow args.budget must be a non-negative integer")
}

struct SlotGuard<'a> {
    limits: &'a ExecutionLimits,
}

impl Drop for SlotGuard<'_> {
    fn drop(&mut self) {
        let mut in_use = lock(&self.limits.slots);
        *in_use = in_use.saturating_sub(1);
        self.limits.ready.notify_one();
    }
}

/// Shared run-wide limits, including nested workflows.
pub struct ExecutionLimits {
    agents: Mutex<usize>,
    slots: Mutex<usize>,
    ready: Condvar,
    cap: usize,
}

impl Default for ExecutionLimits {
    fn default() -> Self {
        Self::new()
    }
}

impl ExecutionLimits {
    pub fn new() -> Self {
        Self::with_cap(AGENT_CAP)
    }

    pub fn with_cap(cap: usize) -> Self {
        Self {
            agents: Mutex::new(0),
            slots: Mutex::new(0),
            ready: Condvar::new(),
            cap,
        }
    }

    pub fn claim_agent(&self) -> Result<(), WorkflowError> {
        let mut agents = lock(&self.agents);
        *agents += 1;
        if *agents > self.cap {
            return Err(WorkflowError::input(format!(
                "agent() cap reached ({})",
                self.cap
            )));
        }
        Ok(())
    }

    fn acquire(&self) -> SlotGuard<'_> {
        let mut in_use = lock(&self.slots);
        while *in_use >= CONCURRENCY {
            in_use = self
                .ready
                .wait(in_use)
                .unwrap_or_else(|error| error.into_inner());
        }
        *in_use += 1;
        SlotGuard { limits: self }
    }
}

/// A zero-argument branch run by [`ExecutionState::parallel`].
pub type Thunk<'a> = Box<dyn Fn() -> Result<Value, WorkflowError> + Send + 'a>;

/// One stage of [`ExecutionState::pipeline`]: `(previous_result, original_item, index)`.
pub type Stage<'a> =
    Arc<dyn Fn(&Value, &Value, usize) -> Result<Value, WorkflowError> + Send + Sync + 'a>;

/// What a workflow script is handed: arguments plus the orchestration primitives.
pub struct ExecutionState {
    task: Arc<Mutex<WorkflowTask>>,
    journal: Arc<Mutex<WorkflowJournal>>,
    runner: Arc<dyn AgentRunner>,
    budget: Arc<Mutex<Budget>>,
    pub args: Map<String, Value>,
    registry: Arc<WorkflowRegistry>,
    reporter: WorkflowReporter,
    depth: usize,
    limits: Arc<ExecutionLimits>,
    should_stop: Option<StopCheck>,
    phase: Mutex<Option<String>>,
    phases_seen: Mutex<HashSet<String>>,
}

impl ExecutionState {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        task: Arc<Mutex<WorkflowTask>>,
        journal: Arc<Mutex<WorkflowJournal>>,
        runner: Arc<dyn AgentRunner>,
        budget: Budget,
        args: Map<String, Value>,
        registry: Arc<WorkflowRegistry>,
        reporter: WorkflowReporter,
        depth: usize,
        limits: Arc<ExecutionLimits>,
        should_stop: Option<StopCheck>,
    ) -> Self {
        Self {
            task,
            journal,
            runner,
            budget: Arc::new(Mutex::new(budget)),
            args,
            registry,
            reporter,
            depth,
            limits,
            should_stop,
            phase: Mutex::new(None),
            phases_seen: Mutex::new(HashSet::new()),
        }
    }

    fn current_phase(&self) -> Option<String> {
        lock(&self.phase).clone()
    }

    fn report_phase(&self, explicit: Option<&str>) -> Option<String> {
        match explicit {
            Some(text) if !text.is_empty() => Some(text.to_string()),
            _ => self.current_phase(),
        }
    }

    fn raise_if_stopped(&self) -> Result<(), WorkflowError> {
        if self.should_stop.as_ref().is_some_and(|check| check()) {
            return Err(WorkflowError::stopped());
        }
        Ok(())
    }

    // --- progress -------------------------------------------------------------

    /// Start a phase; later `agent()` calls group under it. Upsert: a pipeline
    /// item announcing the same phase again does not re-announce it.
    pub fn phase(&self, title: &str) -> Result<(), WorkflowError> {
        let name = title.trim();
        if name.is_empty() {
            return Err(WorkflowError::input(
                "phase title must be a non-empty string",
            ));
        }
        *lock(&self.phase) = Some(name.to_string());
        if lock(&self.phases_seen).insert(name.to_string()) {
            self.reporter.phase(name);
        }
        Ok(())
    }

    pub fn log(&self, message: &str) {
        self.reporter.log(message);
    }

    // --- one sub-agent --------------------------------------------------------

    /// Spawn one focused model call; with a schema, validate and retry once.
    /// On resume, a call whose semantic key is already in the journal returns
    /// the recorded value without touching the model.
    pub fn agent(
        &self,
        prompt: &str,
        schema: Option<&Value>,
        label: Option<&str>,
        phase: Option<&str>,
    ) -> Result<Value, WorkflowError> {
        let text = prompt.trim().to_string();
        if text.is_empty() {
            return Err(WorkflowError::input(
                "agent() prompt must be a non-empty string",
            ));
        }
        if let Some(schema) = schema
            && !schema.is_object()
        {
            return Err(WorkflowError::input("agent() schema must be a mapping"));
        }
        let name = match label {
            Some(label) => label.trim().to_string(),
            None => default_label(&text),
        };
        if name.is_empty() {
            return Err(WorkflowError::input(
                "agent() label must be a non-empty string",
            ));
        }

        self.raise_if_stopped()?;
        self.limits.claim_agent()?;
        if lock(&self.budget).remaining() <= 0.0 {
            return Err(WorkflowError::input("workflow token budget exhausted"));
        }

        let key = call_key("agent", &name, &text, schema);
        let cached = lock(&self.journal).cached(&key);
        if let Some(cached) = cached {
            if let Some(schema) = schema {
                let (ok, error) = validate(&cached, schema);
                if !ok {
                    return Err(WorkflowError::input(format!(
                        "cached agent output for '{name}' no longer matches its schema: {error}"
                    )));
                }
            }
            let report_phase = self.report_phase(phase);
            self.reporter
                .agent(&name, report_phase.as_deref(), "cached", None);
            return Ok(cached);
        }

        let (mut value, mut tokens) = {
            let _slot = self.limits.acquire();
            self.raise_if_stopped()?;
            let run: RunnerOutput = self.runner.run(&text, schema, Some(&name))?;
            (run.value, run.tokens)
        };

        if let Some(schema) = schema {
            let (ensured, retry_tokens) =
                self.ensure_schema(&text, &name, schema, value, tokens)?;
            value = ensured;
            tokens = retry_tokens;
        }

        lock(&self.budget).add(tokens)?;
        lock(&self.task).record_agent(tokens);
        lock(&self.journal).record(&key, &value)?;
        let report_phase = self.report_phase(phase);
        self.reporter
            .agent(&name, report_phase.as_deref(), "done", Some(tokens));
        Ok(value)
    }

    /// Validate the answer; one corrective retry, then fail the run.
    fn ensure_schema(
        &self,
        prompt: &str,
        label: &str,
        schema: &Value,
        value: Value,
        tokens: i64,
    ) -> Result<(Value, i64), WorkflowError> {
        let (ok, _) = validate(&value, schema);
        if ok {
            return Ok((value, tokens));
        }
        let retry_prompt =
            format!("{prompt}\n\nReturn valid JSON that matches the requested schema.");
        let retry = self.runner.run(&retry_prompt, Some(schema), Some(label))?;
        let total_tokens = tokens + retry.tokens;
        let (ok, error) = validate(&retry.value, schema);
        if !ok {
            return Err(WorkflowError::input(format!(
                "agent('{label}') returned output that does not match its schema: {error}"
            )));
        }
        Ok((retry.value, total_tokens))
    }

    // --- barriers and staged flows --------------------------------------------

    /// Barrier: run every branch concurrently, wait for all, then raise the
    /// first error in input order. Waiting for the branches already started is
    /// deliberate: the journal is closed afterwards, and a successful call that
    /// is still in flight when a sibling fails must still be recorded.
    pub fn parallel<'a>(&'a self, thunks: Vec<Thunk<'a>>) -> Result<Vec<Value>, WorkflowError> {
        if thunks.is_empty() {
            return Ok(Vec::new());
        }
        let results: Vec<Result<Value, WorkflowError>> = std::thread::scope(|scope| {
            let handles: Vec<_> = thunks
                .into_iter()
                .map(|thunk| scope.spawn(move || thunk()))
                .collect();
            handles
                .into_iter()
                .map(|handle| match handle.join() {
                    Ok(result) => result,
                    Err(_) => Err(WorkflowError::other(
                        "RuntimeError",
                        "parallel branch panicked",
                    )),
                })
                .collect()
        });
        let mut values = Vec::with_capacity(results.len());
        let mut first_error: Option<WorkflowError> = None;
        for result in results {
            match result {
                Ok(value) => values.push(value),
                Err(error) => {
                    if first_error.is_none() {
                        first_error = Some(error);
                    }
                }
            }
        }
        match first_error {
            Some(error) => Err(error),
            None => Ok(values),
        }
    }

    /// Per-item staged flow with **no** barrier between stages. Each stage is
    /// called with `(previous_result, original_item, index)`.
    pub fn pipeline<'a>(
        &'a self,
        items: Vec<Value>,
        stages: &[Stage<'a>],
    ) -> Result<Vec<Value>, WorkflowError> {
        let stages: Vec<Stage<'a>> = stages.to_vec();
        let mut thunks: Vec<Thunk<'a>> = Vec::with_capacity(items.len());
        for (index, item) in items.into_iter().enumerate() {
            let stages = stages.clone();
            thunks.push(Box::new(move || {
                let mut value = item.clone();
                for stage in &stages {
                    value = stage(&value, &item, index)?;
                }
                Ok(value)
            }));
        }
        self.parallel(thunks)
    }

    // --- nesting --------------------------------------------------------------

    /// Run another saved workflow inline, sharing this run's journal and limits.
    pub fn workflow(&self, name: &str, args: Option<&Value>) -> Result<Value, WorkflowError> {
        if self.depth >= 1 {
            return Err(WorkflowError::input("workflow() nesting is one level only"));
        }
        let saved = self.registry.get(name)?;
        let args_map = match args {
            None => Map::new(),
            Some(Value::Object(map)) => map.clone(),
            Some(_) => {
                return Err(WorkflowError::input("workflow() args must be an object"));
            }
        };
        let child = ExecutionState {
            task: self.task.clone(),
            journal: self.journal.clone(),
            runner: self.runner.clone(),
            budget: self.budget.clone(),
            args: args_map.clone(),
            registry: self.registry.clone(),
            reporter: self.reporter.clone(),
            depth: self.depth + 1,
            limits: self.limits.clone(),
            should_stop: self.should_stop.clone(),
            phase: Mutex::new(None),
            phases_seen: Mutex::new(HashSet::new()),
        };
        (saved.script)(&child, &args_map)
    }
}

/// `_default_label`: a short, deterministic label derived from the prompt (it
/// is part of the journal key).
pub fn default_label(prompt: &str) -> String {
    let line = prompt.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() > 48 {
        let head: String = line.chars().take(48).collect();
        format!("{head}…")
    } else {
        line
    }
}
