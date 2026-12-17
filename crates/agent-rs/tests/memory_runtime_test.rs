//! End-to-end memory prompt wiring: a real task created through the scheduler
//! reads the memory library at run start, puts the index (not the body) into
//! the system prompt, and records the `Recalled memories` debug event.

use std::sync::{Arc, Mutex};

use agent_rs::prompts::PromptBroker;
use agent_rs::provider::{
    ChatProvider, CompletionTurn, LlmFailure, ProviderConfig, RequestOptions, message_from_payload,
};
use agent_rs::runner::run_prepared_task_with_broker;
use agent_rs::scheduling::fire_schedule;
use agent_rs::streaming::StreamDelta;
use dao_rs::{MemoryUpsert, Store, TRIGGER_MANUAL};
use serde_json::{Value, json};

const RUN_FIXTURE: &str = include_str!("../../../dao-rs/fixtures/schedule_run.json");
const BODY: &str = "Use tabs, not spaces, in every Python file.";

struct CapturingProvider {
    config: ProviderConfig,
    requests: Arc<Mutex<Vec<Vec<Value>>>>,
}

impl ChatProvider for CapturingProvider {
    fn config(&self) -> &ProviderConfig {
        &self.config
    }

    fn supports_streaming(&self) -> bool {
        false
    }

    fn build_request_payload(
        &self,
        messages: &[Value],
        tools: Option<&[Value]>,
        _options: &RequestOptions,
    ) -> Value {
        self.requests.lock().unwrap().push(messages.to_vec());
        json!({"messages": messages, "tools": tools.unwrap_or(&[])})
    }

    fn chat_completion(&self, _payload: &Value) -> Result<CompletionTurn, LlmFailure> {
        let message = message_from_payload(&json!({
            "role": "assistant",
            "content": "memory answer",
        }));
        let raw_response = json!({
            "object": "chat.completion",
            "choices": [{
                "index": 0,
                "message": message,
                "finish_reason": "stop",
            }],
        });
        Ok(CompletionTurn {
            message,
            finish_reason: Some("stop".to_string()),
            raw_response,
        })
    }

    fn stream_chat_completion(&self, _payload: &Value) -> Result<Vec<StreamDelta>, LlmFailure> {
        panic!("this provider does not stream")
    }
}

#[test]
fn a_running_task_recalls_the_memory_index_and_logs_it() {
    let fixture: Value = serde_json::from_str(RUN_FIXTURE).expect("schedule fixture");
    let ready = fixture["cases"]
        .as_array()
        .expect("cases")
        .iter()
        .find(|case| case["name"] == "ready")
        .expect("ready case");
    let directory = tempfile::tempdir().expect("temp dir");
    let path = directory.path().join("monitor_tasks.db");
    let connection = rusqlite::Connection::open(&path).expect("open fixture database");
    connection
        .execute_batch(ready["dump_sql"].as_str().expect("dump_sql"))
        .expect("dump replays");
    drop(connection);

    let store = Store::open(&path).expect("open store");
    store
        .upsert_memory(MemoryUpsert {
            name: "tab-policy".to_string(),
            kind: "user".to_string(),
            description: "Use tabs for indentation".to_string(),
            body: BODY.to_string(),
            source_task_id: String::new(),
        })
        .expect("seed memory");
    store
        .set_memory_config(true, true, 4000)
        .expect("enable memory");
    let schedule_id = ready["schedule_id"].as_str().expect("schedule_id");
    let schedule = store
        .get_schedule(schedule_id)
        .expect("read schedule")
        .expect("schedule exists");
    let fired = fire_schedule(&store, &schedule, TRIGGER_MANUAL).expect("fire");
    let prepared = fired.prepared.expect("prepared task");
    let task_id = prepared.task_id.clone();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let provider = Arc::new(CapturingProvider {
        config: prepared.provider_config.clone(),
        requests: requests.clone(),
    });
    let report = run_prepared_task_with_broker(
        Arc::new(Mutex::new(Store::open(&path).expect("runner store"))),
        prepared,
        Some(provider),
        Some(Arc::new(PromptBroker::new())),
    );
    assert_eq!(report.status, "success");
    assert_eq!(report.result.as_deref(), Some("memory answer"));

    let captured = requests.lock().unwrap();
    let system = captured[0][0]["content"].as_str().expect("system prompt");
    assert!(system.contains("## Remembered from earlier conversations"));
    assert!(system.contains("- [user] tab-policy: Use tabs for indentation"));
    assert!(
        !system.contains(BODY),
        "memory bodies stay out of the prompt"
    );

    let events = store
        .task_events_with_data(&task_id)
        .expect("task events");
    let recalled = events
        .iter()
        .find(|event| event.title == "Recalled memories")
        .expect("Recalled memories event");
    let data: Value = serde_json::from_str(&recalled.data).expect("event data");
    assert_eq!(data, json!({"count": 1, "names": ["tab-policy"]}));
}
