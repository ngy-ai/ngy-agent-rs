//! Live mock-server check that a normal runner invocation names the task at start,
//! renames the session after every task, and extracts memories after the answer is
//! recorded.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use agent_rs::launch::{LaunchRequest, prepare_launch};
use agent_rs::prompts::PromptBroker;
use agent_rs::runner::run_prepared_task_with_broker;
use dao_rs::Store;
use serde_json::{Value, json};

const RUN_FIXTURE: &str = include_str!("../../../dao-rs/fixtures/schedule_run.json");

struct MockState {
    base: String,
    order: Arc<Mutex<Vec<String>>>,
    session_messages: Arc<Mutex<Vec<String>>>,
}

fn start_mock() -> MockState {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock");
    let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let order = Arc::new(Mutex::new(Vec::new()));
    let session_messages = Arc::new(Mutex::new(Vec::new()));
    let handler_order = order.clone();
    let handler_messages = session_messages.clone();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { continue };
            let order = handler_order.clone();
            let session_messages = handler_messages.clone();
            thread::spawn(move || handle(stream, order, session_messages));
        }
    });
    MockState {
        base,
        order,
        session_messages,
    }
}

fn handle(
    mut stream: TcpStream,
    order: Arc<Mutex<Vec<String>>>,
    session_messages: Arc<Mutex<Vec<String>>>,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut raw = Vec::new();
    let mut buffer = [0_u8; 4096];
    let header_end;
    loop {
        let Ok(count) = stream.read(&mut buffer) else {
            return;
        };
        if count == 0 {
            return;
        }
        raw.extend_from_slice(&buffer[..count]);
        if let Some(index) = raw.windows(4).position(|window| window == b"\r\n\r\n") {
            header_end = index + 4;
            break;
        }
    }
    let head = String::from_utf8_lossy(&raw[..header_end]).to_string();
    let content_length: usize = head
        .split("\r\n")
        .find_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.eq_ignore_ascii_case("content-length")
                .then(|| value.trim().parse().ok())
                .flatten()
        })
        .unwrap_or(0);
    while raw.len() < header_end + content_length {
        let Ok(count) = stream.read(&mut buffer) else {
            return;
        };
        if count == 0 {
            break;
        }
        raw.extend_from_slice(&buffer[..count]);
    }
    let body: Value = serde_json::from_slice(&raw[header_end..header_end + content_length])
        .unwrap_or(Value::Null);
    let system = body["messages"][0]["content"].as_str().unwrap_or("");
    let reply = if system.starts_with("You name tasks") {
        order.lock().unwrap().push("task-name".to_string());
        "Short task name"
    } else if system.starts_with("You update the short title") {
        let user = body["messages"][1]["content"]
            .as_str()
            .unwrap_or("")
            .to_string();
        let second = user.contains("Please add a test");
        session_messages.lock().unwrap().push(user);
        order.lock().unwrap().push("session-title".to_string());
        if second {
            "Parser and tests"
        } else {
            "Parser cleanup"
        }
    } else if system.starts_with("You read one finished task") {
        order.lock().unwrap().push("memory".to_string());
        let user = body["messages"][1]["content"].as_str().unwrap_or("");
        if user.contains("Please add a test") {
            r#"[{"name":"parser-tests","type":"project","description":"Parser tests","body":"Keep parser tests.","scope":"persistent"}]"#
        } else {
            r#"[{"name":"tab-policy","type":"user","description":"Use tabs","body":"Indent with tabs.","scope":"persistent"}]"#
        }
    } else {
        order.lock().unwrap().push("main".to_string());
        "main answer"
    };
    let (content_type, payload) = if body["stream"].as_bool() == Some(true) {
        let event = json!({
            "choices": [{
                "index": 0,
                "delta": {"role": "assistant", "content": reply},
                "finish_reason": null,
            }],
        });
        let done = json!({
            "choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}],
            "usage": {"prompt_tokens": 2, "completion_tokens": 2, "total_tokens": 4},
        });
        (
            "text/event-stream",
            format!("data: {event}\n\ndata: {done}\n\ndata: [DONE]\n\n").into_bytes(),
        )
    } else {
        let response = json!({
            "id": "mock",
            "object": "chat.completion",
            "choices": [{
                "index": 0,
                "message": {"role": "assistant", "content": reply},
                "finish_reason": "stop",
            }],
            "usage": {"prompt_tokens": 2, "completion_tokens": 2, "total_tokens": 4},
        });
        ("application/json", serde_json::to_vec(&response).unwrap())
    };
    let header = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        payload.len()
    );
    let _ = stream.write_all(header.as_bytes());
    let _ = stream.write_all(&payload);
    let _ = stream.flush();
}

fn wait_for<F>(mut check: F)
where
    F: FnMut() -> bool,
{
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if check() {
            return;
        }
        thread::sleep(Duration::from_millis(50));
    }
    panic!("background service did not finish within 5 seconds");
}

#[test]
fn the_runner_names_the_task_and_extracts_memories_in_the_background() {
    let fixture: Value = serde_json::from_str(RUN_FIXTURE).unwrap();
    let ready = fixture["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["name"] == "ready")
        .unwrap();
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("monitor_tasks.db");
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute_batch(ready["dump_sql"].as_str().unwrap())
        .unwrap();
    let mock = start_mock();
    conn.execute(
        "UPDATE providers SET base_url = ?1 WHERE provider_id = 'provider-a'",
        [format!("{}/v1", mock.base)],
    )
    .unwrap();
    let session_id: String = conn
        .query_row("SELECT session_id FROM sessions LIMIT 1", [], |row| {
            row.get(0)
        })
        .unwrap();
    drop(conn);

    let store = Store::open(&path).unwrap();
    store.set_memory_config(true, true, 4000).unwrap();
    let prepared = prepare_launch(
        &store,
        &LaunchRequest {
            query: "Please rename the parser and update the tests for the new layout".to_string(),
            images: Vec::new(),
            session_id: Some(session_id.clone()),
            model_id: Some("model-a".to_string()),
            agent_id: Some("build".to_string()),
            permission_mode: None,
        },
    )
    .expect("prepare launch");
    let task_id = prepared.task_id.clone();
    let report = run_prepared_task_with_broker(
        Arc::new(Mutex::new(Store::open(&path).unwrap())),
        prepared,
        None,
        Some(Arc::new(PromptBroker::new())),
    );
    assert_eq!(report.status, "success");
    assert_eq!(report.result.as_deref(), Some("main answer"));

    wait_for(|| {
        let store = Store::open(&path).unwrap();
        let task = store.read_task(&task_id).unwrap().unwrap();
        let session = store.get_session(&session_id).unwrap().unwrap();
        let memories = store.list_memories().unwrap();
        let remembered = store
            .task_events_with_data(&task_id)
            .map(|events| events.iter().any(|event| event.title == "Memories updated"))
            .unwrap_or(false);
        task.name == "Short task name"
            && session.name == "Parser cleanup"
            && memories.iter().any(|memory| memory.name == "tab-policy")
            && remembered
    });
    {
        let order = mock.order.lock().unwrap().clone();
        let main_pos = order
            .iter()
            .position(|kind| kind == "main")
            .expect("main request");
        let title_pos = order
            .iter()
            .position(|kind| kind == "session-title")
            .expect("session title request");
        assert!(
            title_pos > main_pos,
            "session renaming must run after the task finishes: {order:?}"
        );
    }
    let store = Store::open(&path).unwrap();
    let events = store.task_events_with_data(&task_id).unwrap();
    let memories_event = events
        .iter()
        .find(|event| event.title == "Memories updated")
        .expect("Memories updated event");
    let data: Value = serde_json::from_str(&memories_event.data).unwrap();
    assert_eq!(data["saved"], 1);
    assert_eq!(data["names"], json!(["tab-policy"]));
    let memory = &store.list_memories().unwrap()[0];
    assert_eq!(memory.source_task_id, task_id);

    // A follow-up task in the same session must ask the model again and replace the
    // session title with one that reflects the whole conversation.
    let prepared = prepare_launch(
        &store,
        &LaunchRequest {
            query: "Please add a test for the parser".to_string(),
            images: Vec::new(),
            session_id: Some(session_id.clone()),
            model_id: Some("model-a".to_string()),
            agent_id: Some("build".to_string()),
            permission_mode: None,
        },
    )
    .expect("prepare second launch");
    let second_task_id = prepared.task_id.clone();
    let report = run_prepared_task_with_broker(
        Arc::new(Mutex::new(Store::open(&path).unwrap())),
        prepared,
        None,
        Some(Arc::new(PromptBroker::new())),
    );
    assert_eq!(report.status, "success");
    wait_for(|| {
        let store = Store::open(&path).unwrap();
        let task = store.read_task(&second_task_id).unwrap().unwrap();
        let session = store.get_session(&session_id).unwrap().unwrap();
        let remembered = store
            .task_events_with_data(&second_task_id)
            .map(|events| events.iter().any(|event| event.title == "Memories updated"))
            .unwrap_or(false);
        task.name == "Short task name" && session.name == "Parser and tests" && remembered
    });
    {
        let messages = mock.session_messages.lock().unwrap();
        assert_eq!(messages.len(), 2, "one session-title call per task");
        let second = &messages[1];
        assert!(
            second.contains("Request: Please rename the parser"),
            "second prompt must include the first task: {second}"
        );
        assert!(
            second.contains("Request: Please add a test for the parser"),
            "second prompt must include the new task: {second}"
        );
        let order = mock.order.lock().unwrap().clone();
        let main_pos = order
            .iter()
            .rposition(|kind| kind == "main")
            .expect("second main request");
        let title_pos = order
            .iter()
            .rposition(|kind| kind == "session-title")
            .expect("second session title request");
        assert!(
            title_pos > main_pos,
            "session renaming must run after the second task finishes: {order:?}"
        );
    }
}
