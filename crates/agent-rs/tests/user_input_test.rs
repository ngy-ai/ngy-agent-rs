//! `ask_user_question` fixture tests: validation, tool output and broker events
//! replayed from `fixtures/questions.json` (generated from the Python source).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use agent_rs::events::{EventEmitter, VecSink};
use agent_rs::prompts::{
    PromptBroker, Question, QuestionRequest, normalize_questions, validate_answers,
};
use agent_rs::tools::{PermissionMode, ToolEnv, ask_user_question};
use serde_json::{Map, Value, json};

const FIXTURE: &str = include_str!("../fixtures/questions.json");

fn fixture() -> Value {
    serde_json::from_str(FIXTURE).expect("questions fixture")
}

#[test]
fn the_task_prompt_registry_round_trips() {
    let id = "task-registry-roundtrip";
    assert!(agent_rs::prompts::task_prompts(id).is_none());
    let broker = Arc::new(PromptBroker::new());
    agent_rs::prompts::register_task_prompts(id, broker.clone());
    assert!(agent_rs::prompts::task_prompts(id).is_some());
    agent_rs::prompts::unregister_task_prompts(id);
    assert!(agent_rs::prompts::task_prompts(id).is_none());
}

fn normalize_json(value: Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut out = Map::new();
            for (key, item) in map {
                if key == "request_id" {
                    out.insert(key, json!("<id>"));
                } else if key == "created_at" {
                    out.insert(key, json!("<now>"));
                } else {
                    out.insert(key, normalize_json(item));
                }
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.into_iter().map(normalize_json).collect()),
        other => other,
    }
}

fn question_values(questions: &[Question]) -> Value {
    Value::Array(questions.iter().map(Question::to_value).collect())
}

fn answers_value(answers: &[(String, Vec<String>)]) -> Value {
    let mut map = Map::new();
    for (id, items) in answers {
        map.insert(id.clone(), json!({"answers": items}));
    }
    Value::Object(map)
}

fn args_with_questions(raw: &Value) -> Map<String, Value> {
    json!({"questions": raw})
        .as_object()
        .cloned()
        .expect("arguments object")
}

#[test]
fn normalize_questions_matches_the_source() {
    let fixture = fixture();
    for case in fixture["normalize_cases"].as_array().expect("cases") {
        let label = case["label"].as_str().expect("label");
        let got = normalize_questions(&case["raw"]);
        if let Some(expected_error) = case["error"].as_str() {
            let error = got.expect_err(label);
            assert_eq!(error, expected_error, "{label}");
        } else {
            let questions = got.unwrap_or_else(|error| panic!("{label}: {error}"));
            assert_eq!(question_values(&questions), case["questions"], "{label}");
        }
    }
}

#[test]
fn validate_answers_matches_the_source() {
    let fixture = fixture();
    let raw_questions = fixture["normalize_cases"][0]["raw"].clone();
    let questions = normalize_questions(&raw_questions).expect("valid questions");
    let request = QuestionRequest {
        request_id: "req-1".to_string(),
        task_id: "task-1".to_string(),
        questions,
        created_at: 0.0,
    };
    for case in fixture["validate_cases"].as_array().expect("cases") {
        let got = validate_answers(&request, &case["payload"]);
        if let Some(expected_error) = case["error"].as_str() {
            let error = got.expect_err("validation error");
            assert_eq!(error, expected_error, "payload {:?}", case["payload"]);
        } else {
            let answers = got.unwrap_or_else(|error| panic!("{:?}: {error}", case["payload"]));
            assert_eq!(
                answers_value(&answers),
                case["answers"],
                "payload {:?}",
                case["payload"]
            );
        }
    }
}

#[test]
fn ask_user_question_tool_matches_the_source() {
    let fixture = fixture();
    for case in fixture["tool_cases"].as_array().expect("cases") {
        let label = case["label"].as_str().expect("label");
        let args = args_with_questions(&case["questions"]);
        let broker = Arc::new(PromptBroker::new());
        let mut env = ToolEnv::new(None, PermissionMode::Ask);
        env.task_id = "task-1".to_string();
        let outcome = match label {
            "no_client" | "invalid_questions" => {
                ask_user_question::execute(&env, &args, &EventEmitter::disabled())
            }
            "stopped" => {
                env.prompts = Some(broker);
                env.should_stop = Some(Arc::new(AtomicBool::new(true)));
                ask_user_question::execute(&env, &args, &EventEmitter::disabled())
            }
            "answered" => {
                env.prompts = Some(broker.clone());
                let resolver_broker = broker.clone();
                let resolver = thread::spawn(move || {
                    let deadline = Instant::now() + Duration::from_secs(5);
                    while Instant::now() < deadline {
                        if let Some(pending) = resolver_broker.pending_question() {
                            let resolved = resolver_broker.resolve_question(
                                &pending.request_id,
                                vec![(
                                    "approach".to_string(),
                                    vec!["Patch it".to_string(), "only the parser".to_string()],
                                )],
                            );
                            assert!(resolved, "resolve pending question");
                            return;
                        }
                        thread::sleep(Duration::from_millis(1));
                    }
                    panic!("question was never asked");
                });
                let outcome = ask_user_question::execute(&env, &args, &EventEmitter::disabled());
                resolver.join().expect("resolver thread");
                outcome
            }
            other => panic!("unknown fixture case {other}"),
        };
        assert_eq!(
            outcome.model_text, case["model_text"],
            "{label}: model text"
        );
        assert_eq!(
            normalize_json(outcome.details),
            case["details"],
            "{label}: details"
        );
        assert!(outcome.event_category.is_none(), "{label}: event category");
    }
}

#[test]
fn question_broker_matches_the_source() {
    let fixture = fixture();
    for case in fixture["broker_cases"].as_array().expect("cases") {
        let label = case["label"].as_str().expect("label");
        let questions =
            normalize_questions(&case["questions"]).expect("normalized fixture questions");
        let broker = Arc::new(PromptBroker::new());
        let sink = Arc::new(VecSink::new());
        let emitter = EventEmitter::new(Some("task-1".to_string()), Some(sink.clone()));
        let stop = Arc::new(AtomicBool::new(false));
        let worker_broker = broker.clone();
        let worker_emitter = emitter.clone();
        let worker_stop = stop.clone();
        let worker_questions = questions.clone();
        let worker = thread::spawn(move || {
            worker_broker.wait_question(
                "task-1",
                worker_questions,
                &worker_emitter,
                Some(worker_stop.as_ref()),
            )
        });

        let deadline = Instant::now() + Duration::from_secs(5);
        let mut pending = None;
        while Instant::now() < deadline {
            pending = broker.pending_question();
            if pending.is_some() {
                break;
            }
            thread::sleep(Duration::from_millis(1));
        }
        let pending = pending.expect("question request");
        assert_eq!(
            normalize_json(pending.to_payload()),
            case["request"],
            "{label}: request"
        );
        match label {
            "answered" => {
                let answers = case["result"]["answers"]
                    .as_object()
                    .expect("answers object")
                    .iter()
                    .map(|(id, value)| {
                        let items = value["answers"]
                            .as_array()
                            .expect("answer list")
                            .iter()
                            .map(|item| item.as_str().expect("answer string").to_string())
                            .collect();
                        (id.clone(), items)
                    })
                    .collect();
                assert!(broker.resolve_question(&pending.request_id, answers));
            }
            "skipped" => {
                assert!(broker.resolve_question(&pending.request_id, Vec::new()));
            }
            "stopped" => stop.store(true, Ordering::SeqCst),
            other => panic!("unknown fixture case {other}"),
        }
        let result = worker.join().expect("broker thread");
        assert_eq!(result.status, case["result"]["status"], "{label}: status");
        assert_eq!(result.note(), case["result"]["note"], "{label}: note");
        assert_eq!(
            normalize_json(result.response()),
            case["result"]["response"],
            "{label}: response"
        );
        let events: Vec<Value> = sink
            .snapshot()
            .into_iter()
            .map(|event| {
                let data: Value = serde_json::from_str(&event.data).expect("event payload json");
                json!({
                    "category": event.category,
                    "title": event.title,
                    "data": normalize_json(data),
                })
            })
            .collect();
        assert_eq!(Value::Array(events), case["events"], "{label}: events");
    }
}
