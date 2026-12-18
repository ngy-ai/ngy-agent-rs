//! The state of one workflow run and the progress events it publishes, from
//! `agent/workflows/task.py`.
//!
//! The event stream (`workflow` category) is the live, complete record the UI
//! reads while the run is going; the snapshot keeps a bounded copy next to the
//! journal, so an operator inspecting a crashed run on disk can see how far it
//! got without querying the database.

use std::sync::{Arc, Mutex};

use serde_json::{Map, Value, json};

use crate::events::EventEmitter;

/// How many progress entries the snapshot keeps. The event stream is unbounded.
pub const MAX_PROGRESS_ENTRIES: usize = 200;
pub const TASK_TYPE: &str = "workflow";

#[derive(Debug, Clone)]
pub struct WorkflowTask {
    pub task_id: String,
    pub run_id: String,
    pub workflow: String,
    pub status: String,
    pub agents: i64,
    pub tokens: i64,
    pub progress: Vec<Value>,
}

impl WorkflowTask {
    pub fn new(task_id: String, run_id: String, workflow: String) -> Self {
        Self {
            task_id,
            run_id,
            workflow,
            status: "running".to_string(),
            agents: 0,
            tokens: 0,
            progress: Vec::new(),
        }
    }

    pub fn record_progress(&mut self, payload: Value) {
        if self.progress.len() < MAX_PROGRESS_ENTRIES {
            self.progress.push(payload);
        }
    }

    pub fn record_agent(&mut self, tokens: i64) {
        self.agents += 1;
        self.tokens += tokens;
    }

    pub fn to_dict(&self) -> Value {
        let mut map = Map::new();
        map.insert("task_id".to_string(), json!(self.task_id));
        map.insert("task_type".to_string(), json!(TASK_TYPE));
        map.insert("run_id".to_string(), json!(self.run_id));
        map.insert("workflow".to_string(), json!(self.workflow));
        map.insert("status".to_string(), json!(self.status));
        map.insert("agents".to_string(), json!(self.agents));
        map.insert("tokens".to_string(), json!(self.tokens));
        map.insert("progress".to_string(), Value::Array(self.progress.clone()));
        Value::Object(map)
    }
}

/// Publishes the run's progress as `workflow` task events.
#[derive(Clone)]
pub struct WorkflowReporter {
    emitter: EventEmitter,
    task: Arc<Mutex<WorkflowTask>>,
}

impl WorkflowReporter {
    pub fn new(emitter: EventEmitter, task: Arc<Mutex<WorkflowTask>>) -> Self {
        Self { emitter, task }
    }

    pub fn started(&self, phases: &[String], resume: bool) {
        let workflow = self.lock_task().workflow.clone();
        self.publish(
            "started",
            &format!("Workflow started: {workflow}"),
            vec![("phases", json!(phases)), ("resume", json!(resume))],
        );
    }

    pub fn phase(&self, title: &str) {
        self.publish(
            "phase",
            &format!("Workflow phase: {title}"),
            vec![("phase", json!(title))],
        );
    }

    pub fn agent(&self, label: &str, phase: Option<&str>, status: &str, tokens: Option<i64>) {
        let mut data: Vec<(&str, Value)> = Vec::new();
        data.push(("label", json!(label)));
        data.push((
            "phase",
            match phase {
                Some(phase) => json!(phase),
                None => Value::Null,
            },
        ));
        data.push(("status", json!(status)));
        if let Some(tokens) = tokens {
            data.push(("tokens", json!(tokens)));
        }
        let title = if status == "cached" {
            format!("Workflow agent (cached): {label}")
        } else {
            format!("Workflow agent: {label}")
        };
        self.publish("agent", &title, data);
    }

    pub fn log(&self, message: &str) {
        self.publish("log", "Workflow log", vec![("message", json!(message))]);
    }

    pub fn finished(&self, status: &str, output_file: &str, error: Option<&str>) {
        let task = self.lock_task();
        let mut data: Vec<(&str, Value)> = vec![
            ("status", json!(status)),
            ("agents", json!(task.agents)),
            ("tokens", json!(task.tokens)),
            ("output_file", json!(output_file)),
        ];
        if let Some(error) = error
            && !error.is_empty()
        {
            data.push(("error", json!(error)));
        }
        drop(task);
        let title = match status {
            "completed" => "Workflow finished",
            "stopped" => "Workflow stopped",
            _ => "Workflow failed",
        };
        self.publish("finished", title, data);
    }

    fn publish(&self, event_type: &str, title: &str, data: Vec<(&str, Value)>) {
        let mut payload = Map::new();
        let (run_id, workflow) = {
            let task = self.lock_task();
            (task.run_id.clone(), task.workflow.clone())
        };
        payload.insert("type".to_string(), json!(event_type));
        payload.insert("run_id".to_string(), json!(run_id));
        payload.insert("workflow".to_string(), json!(workflow));
        for (key, value) in data {
            payload.insert(key.to_string(), value);
        }
        let payload = Value::Object(payload);
        self.lock_task().record_progress(payload.clone());
        self.emitter.publish("workflow", title, payload, true);
    }

    fn lock_task(&self) -> std::sync::MutexGuard<'_, WorkflowTask> {
        self.task.lock().unwrap_or_else(|error| error.into_inner())
    }
}
