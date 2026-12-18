//! `workflow` runtime scenarios replayed from `fixtures/workflow.json`: the
//! script templates, scripted runner modes, payload, events, runner calls,
//! snapshot and files for every case captured from the real Python engine.

use std::collections::VecDeque;
use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use agent_rs::events::{EventEmitter, VecSink};
use agent_rs::jsonutil::dumps_sorted_unicode;
use agent_rs::loop_run::StopCheck;
use agent_rs::workflow::WorkflowError;
use agent_rs::workflow::builtin::{default_registry, findings_schema};
use agent_rs::workflow::primitives::{Stage, Thunk};
use agent_rs::workflow::registry::{WorkflowRegistry, WorkflowScript};
use agent_rs::workflow::runtime::{AgentRunner, RunnerOutput, WorkflowRuntime};
use agent_rs::workflow::store::workflow_directory;
use serde_json::{Value, json};
use tempfile::TempDir;

const FIXTURE: &str = include_str!("../fixtures/workflow.json");

fn fixture() -> Value {
    serde_json::from_str(FIXTURE).expect("workflow.json")
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RunnerMode {
    Queue,
    EchoLabelPrompt,
    EchoOkLabel,
    Review,
    ReviewEmpty,
}

struct ScriptedRunner {
    mode: RunnerMode,
    answers: Mutex<VecDeque<(Value, i64)>>,
    tokens: i64,
    calls: Mutex<Vec<Value>>,
}

impl ScriptedRunner {
    fn from_request(request: &Value) -> Arc<Self> {
        let mode = match request["runner_mode"].as_str().unwrap_or("queue") {
            "queue" => RunnerMode::Queue,
            "echo_label_prompt" => RunnerMode::EchoLabelPrompt,
            "echo_ok_label" => RunnerMode::EchoOkLabel,
            "review" => RunnerMode::Review,
            "review_empty" => RunnerMode::ReviewEmpty,
            other => panic!("unknown runner mode: {other}"),
        };
        let answers = request["answers"]
            .as_array()
            .map(|answers| {
                answers
                    .iter()
                    .map(|answer| {
                        (
                            answer["value"].clone(),
                            answer["tokens"].as_i64().unwrap_or(7),
                        )
                    })
                    .collect::<VecDeque<_>>()
            })
            .unwrap_or_default();
        Arc::new(Self {
            mode,
            answers: Mutex::new(answers),
            tokens: request["tokens"].as_i64().unwrap_or(7),
            calls: Mutex::new(Vec::new()),
        })
    }
}

fn review_answer(prompt: &str) -> Value {
    if let Some(rest) = prompt.strip_prefix("Review this change context for ") {
        let dimension = rest.split(" issues.").next().unwrap_or("");
        let findings = match dimension {
            "correctness" => json!([{"title": "Off by one", "severity": "medium"}]),
            "security" => json!([
                {"title": "SQL injection", "severity": "high"},
                {"title": "Weak hash", "severity": "low"}
            ]),
            "performance" => json!([]),
            "style" => json!([{"title": "Long function", "severity": "low"}]),
            _ => json!([]),
        };
        return json!({"findings": findings});
    }
    if prompt.contains("Finding:\nWeak hash ") {
        return json!({"isReal": false, "reason": "not reproduced"});
    }
    json!({"isReal": true, "reason": "reproduced"})
}

impl AgentRunner for ScriptedRunner {
    fn run(
        &self,
        prompt: &str,
        schema: Option<&Value>,
        label: Option<&str>,
    ) -> Result<RunnerOutput, WorkflowError> {
        self.calls.lock().unwrap().push(json!({
            "prompt": prompt,
            "schema": schema.cloned().unwrap_or(Value::Null),
            "label": label,
        }));
        let output = match self.mode {
            RunnerMode::Queue => {
                let (value, tokens) = self
                    .answers
                    .lock()
                    .unwrap()
                    .pop_front()
                    .expect("queued answer");
                RunnerOutput { value, tokens }
            }
            RunnerMode::EchoLabelPrompt => RunnerOutput {
                value: json!({"label": label, "prompt": prompt}),
                tokens: self.tokens,
            },
            RunnerMode::EchoOkLabel => RunnerOutput {
                value: json!({"ok": label}),
                tokens: self.tokens,
            },
            RunnerMode::Review => RunnerOutput {
                value: review_answer(prompt),
                tokens: self.tokens,
            },
            RunnerMode::ReviewEmpty => {
                if prompt.starts_with("Review this change context") {
                    RunnerOutput {
                        value: json!({"findings": []}),
                        tokens: self.tokens,
                    }
                } else {
                    RunnerOutput {
                        value: json!({"isReal": true, "reason": "reproduced"}),
                        tokens: self.tokens,
                    }
                }
            }
        };
        Ok(output)
    }
}

fn build_registry(template: &str, variant: Option<&str>) -> Arc<WorkflowRegistry> {
    let mut registry = WorkflowRegistry::new();
    match template {
        "single_agent" => {
            let script: Arc<WorkflowScript> = Arc::new(|ctx, args| {
                ctx.phase("Review")?;
                let text = args.get("text").and_then(Value::as_str).unwrap_or("");
                let prompt = format!("audit {text}");
                let out = ctx.agent(&prompt, Some(&findings_schema()), Some("audit"), None)?;
                let findings = out.get("findings").cloned().unwrap_or(Value::Null);
                let count = findings.as_array().map(Vec::len).unwrap_or(0);
                ctx.log(&format!("findings: {count}"));
                Ok(json!({"findings": findings}))
            });
            registry
                .register(
                    &json!({"name": "sample", "description": "one audit step", "phases": ["Review"]}),
                    script,
                )
                .unwrap();
        }
        "pair" => {
            let prompt_a = if variant == Some("changed") {
                "changed a"
            } else {
                "original a"
            };
            let script: Arc<WorkflowScript> = Arc::new(move |ctx, _args| {
                let first = ctx.agent(prompt_a, None, Some("a"), None)?;
                let second = ctx.agent("unchanged b", None, Some("b"), None)?;
                Ok(json!({"first": first, "second": second}))
            });
            registry
                .register(&json!({"name": "pair", "description": "two steps"}), script)
                .unwrap();
        }
        "pipeline" => {
            let script: Arc<WorkflowScript> = Arc::new(|ctx, _args| {
                let seen: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));
                let seen_one = seen.clone();
                let stage_one: Stage<'_> = Arc::new(move |_value, item, _index| {
                    seen_one
                        .lock()
                        .unwrap()
                        .push(("one".to_string(), item.as_str().unwrap_or("").to_string()));
                    Ok(item.clone())
                });
                let seen_two = seen.clone();
                let stage_two: Stage<'_> = Arc::new(move |value, item, _index| {
                    seen_two
                        .lock()
                        .unwrap()
                        .push(("two".to_string(), item.as_str().unwrap_or("").to_string()));
                    Ok(json!(format!("{}!", value.as_str().unwrap_or(""))))
                });
                let items = ctx.pipeline(
                    vec![json!("a"), json!("b"), json!("c")],
                    &[stage_one, stage_two],
                )?;
                let mut seen_list = seen.lock().unwrap().clone();
                seen_list.sort();
                let seen_json: Vec<Value> = seen_list
                    .into_iter()
                    .map(|(tag, item)| json!([tag, item]))
                    .collect();
                Ok(json!({"items": items, "seen": seen_json}))
            });
            registry
                .register(&json!({"name": "pipe", "description": "stages"}), script)
                .unwrap();
        }
        "parallel" => {
            let script: Arc<WorkflowScript> = Arc::new(|ctx, _args| {
                let slow: Thunk<'_> = Box::new(|| {
                    std::thread::sleep(Duration::from_millis(50));
                    Ok(json!("slow"))
                });
                let fast: Thunk<'_> = Box::new(|| Ok(json!("fast")));
                let results = ctx.parallel(vec![slow, fast])?;
                Ok(json!({"results": results}))
            });
            registry
                .register(&json!({"name": "fan", "description": "fan out"}), script)
                .unwrap();
        }
        "free" => {
            let script: Arc<WorkflowScript> = Arc::new(|ctx, _args| {
                let value = ctx.agent("anything", None, None, None)?;
                Ok(json!({"value": value}))
            });
            registry
                .register(&json!({"name": "free", "description": "no schema"}), script)
                .unwrap();
        }
        "many" => {
            let script: Arc<WorkflowScript> = Arc::new(|ctx, _args| {
                for index in 0..3 {
                    ctx.agent(
                        &format!("step {index}"),
                        None,
                        Some(&format!("step-{index}")),
                        None,
                    )?;
                }
                Ok(json!({"ok": true}))
            });
            registry
                .register(
                    &json!({"name": "many", "description": "three steps"}),
                    script,
                )
                .unwrap();
        }
        "nesting" => {
            let inner: Arc<WorkflowScript> = Arc::new(|ctx, _args| ctx.workflow("inner", None));
            let outer: Arc<WorkflowScript> = Arc::new(|ctx, _args| ctx.workflow("inner", None));
            registry
                .register(&json!({"name": "inner", "description": "inner"}), inner)
                .unwrap();
            registry
                .register(&json!({"name": "outer", "description": "outer"}), outer)
                .unwrap();
        }
        "two_workflows" => {
            let first: Arc<WorkflowScript> = Arc::new(|_ctx, _args| Ok(json!({"first": true})));
            let second: Arc<WorkflowScript> = Arc::new(|_ctx, _args| Ok(json!({"second": true})));
            registry
                .register(&json!({"name": "first", "description": "first"}), first)
                .unwrap();
            registry
                .register(&json!({"name": "second", "description": "second"}), second)
                .unwrap();
        }
        "review_changes" => return default_registry(),
        other => panic!("unknown template: {other}"),
    }
    Arc::new(registry)
}

fn root_texts(root: &Path) -> Vec<String> {
    let raw = root.to_string_lossy().to_string();
    let canonical = fs::canonicalize(root)
        .map(|path| path.to_string_lossy().to_string())
        .unwrap_or_else(|_| raw.clone());
    let mut texts = Vec::new();
    for candidate in [raw, canonical] {
        for variant in [candidate.clone(), candidate.replace('\\', "/")] {
            if !texts.contains(&variant) {
                texts.push(variant);
            }
        }
    }
    texts
}

fn normalize_string(text: &str, roots: &[String], run_id: Option<&str>) -> String {
    let mut normalized = text.to_string();
    for root in roots {
        normalized = normalized.replace(root, "<root>");
    }
    if let Some(run_id) = run_id {
        normalized = normalized.replace(run_id, "<run_id>");
    }
    normalized
}

fn normalize_value(value: &Value, roots: &[String], run_id: Option<&str>) -> Value {
    match value {
        Value::String(text) => Value::String(normalize_string(text, roots, run_id)),
        Value::Array(items) => Value::Array(
            items
                .iter()
                .map(|item| normalize_value(item, roots, run_id))
                .collect(),
        ),
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(key, item)| (key.clone(), normalize_value(item, roots, run_id)))
                .collect(),
        ),
        other => other.clone(),
    }
}

#[test]
fn runtime_scenarios_match_the_source() {
    let data = fixture();
    for scenario in data["scenarios"].as_array().expect("scenarios") {
        let name = scenario["name"].as_str().unwrap();
        let directory = TempDir::new().unwrap();
        let root = directory.path();
        let root_string = root.to_string_lossy().to_string();
        let roots = root_texts(root);
        let mut previous_run_id: Option<String> = None;
        for (index, run) in scenario["runs"].as_array().unwrap().iter().enumerate() {
            let request = &run["request"];
            let registry = build_registry(
                scenario["template"].as_str().unwrap(),
                request["variant"].as_str(),
            );
            let runner = ScriptedRunner::from_request(request);
            let sink = Arc::new(VecSink::new());
            let emitter = EventEmitter::new(Some("task-workflow".to_string()), Some(sink.clone()));
            let stop: Option<StopCheck> = request["stop"]
                .as_bool()
                .unwrap_or(false)
                .then(|| Arc::new(|| true) as StopCheck);
            let mut runtime = WorkflowRuntime::new(
                runner.clone(),
                Some(registry),
                Some(root_string.clone()),
                emitter,
                stop,
            );
            if let Some(cap) = scenario["agent_cap"].as_u64() {
                runtime = runtime.with_agent_cap(cap as usize);
            }
            let args = (!request["args"].is_null()).then(|| request["args"].clone());
            let resume = if request["resume"].as_str() == Some("previous") {
                previous_run_id.as_deref()
            } else {
                None
            };
            let result = runtime.run(request["name"].as_str().unwrap(), args.as_ref(), resume);
            let mut run_id = previous_run_id.clone();
            match (result, run.get("error")) {
                (Err(error), Some(expected)) => {
                    assert_eq!(
                        json!(error.message),
                        expected["message"],
                        "{name} run {index}: error"
                    );
                    assert_eq!(
                        json!(error.name),
                        expected["type"],
                        "{name} run {index}: type"
                    );
                    assert_eq!(
                        json!(error.reason),
                        expected["reason"],
                        "{name} run {index}: reason"
                    );
                }
                (Ok(payload), None) => {
                    let id = payload["run_id"].as_str().unwrap().to_string();
                    run_id = Some(id.clone());
                    previous_run_id = Some(id.clone());
                    assert_eq!(
                        normalize_value(&payload, &roots, Some(&id)),
                        run["payload"],
                        "{name} run {index}: payload"
                    );
                    let workflow_dir = workflow_directory(Some(&root_string));
                    for (suffix, expected_exists) in run["files"].as_object().unwrap() {
                        let path = workflow_dir.join(format!("{id}{suffix}"));
                        assert_eq!(
                            path.exists(),
                            expected_exists.as_bool().unwrap(),
                            "{name} run {index}: {suffix}"
                        );
                    }
                    let snapshot_path = workflow_dir.join(format!("{id}.json"));
                    let snapshot: Value =
                        serde_json::from_str(&fs::read_to_string(&snapshot_path).unwrap()).unwrap();
                    let mut snapshot = normalize_value(&snapshot, &roots, Some(&id));
                    if scenario["sort_events"].as_bool().unwrap_or(false) {
                        if let Some(progress) = snapshot
                            .get_mut("task")
                            .and_then(|task| task.get_mut("progress"))
                            .and_then(Value::as_array_mut)
                        {
                            progress.sort_by_key(|item| dumps_sorted_unicode(item));
                        }
                    }
                    assert_eq!(snapshot, run["snapshot"], "{name} run {index}: snapshot");
                }
                (Ok(payload), Some(expected)) => {
                    panic!("{name} run {index}: expected error {expected}, got {payload}")
                }
                (Err(error), None) => {
                    panic!("{name} run {index}: unexpected error {}", error.message)
                }
            }

            let mut events: Vec<Value> = sink
                .snapshot()
                .into_iter()
                .filter(|event| event.category == "workflow")
                .map(|event| {
                    let data: Value = serde_json::from_str(&event.data).unwrap();
                    json!({
                        "category": event.category,
                        "title": event.title,
                        "data": normalize_value(&data, &roots, run_id.as_deref()),
                    })
                })
                .collect();
            if scenario["sort_events"].as_bool().unwrap_or(false) {
                events.sort_by_key(|event| dumps_sorted_unicode(event));
            }
            assert_eq!(
                Value::Array(events),
                run["events"],
                "{name} run {index}: events"
            );

            let mut calls: Vec<Value> = runner
                .calls
                .lock()
                .unwrap()
                .iter()
                .map(|call| normalize_value(call, &roots, run_id.as_deref()))
                .collect();
            calls.sort_by(|left, right| {
                let key = |value: &Value| {
                    (
                        value["label"].as_str().unwrap_or("").to_string(),
                        value["prompt"].as_str().unwrap_or("").to_string(),
                    )
                };
                key(left).cmp(&key(right))
            });
            assert_eq!(
                Value::Array(calls),
                run["calls"],
                "{name} run {index}: calls"
            );
        }
    }
}
