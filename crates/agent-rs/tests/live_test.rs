//! The live-update bus replayed from the real Python source: `fixtures/live.json`
//! pins `status_for_event`, the frames `publish_task_status` and
//! `record_task_event` send (task topic + app topics), and the topic fan-out of
//! `commons.live_updates.UpdateHub`.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use agent_rs::events::{EventSink, StoreSink};
use agent_rs::live::{
    APP_TOPIC, CrossProcessWatch, IN_FLIGHT_STATUSES, LOCAL_ECHO_QUIET, LiveHub, LiveMessage,
    TaskUpdate, cross_process_topics, status_for_event,
};
use dao_rs::{NewEvent, Store};
use serde_json::Value;

const FIXTURE: &str = include_str!("../fixtures/live.json");

fn fixture() -> Value {
    serde_json::from_str(FIXTURE).expect("live fixture is JSON")
}

const SCHEMA: &str = "
    CREATE TABLE tasks (
        task_id TEXT PRIMARY KEY,
        query TEXT NOT NULL,
        name TEXT NOT NULL DEFAULT '',
        provider TEXT NOT NULL,
        status TEXT NOT NULL,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL,
        session_id TEXT,
        model_id TEXT,
        agent_id TEXT NOT NULL DEFAULT 'build',
        result TEXT,
        resume_count INTEGER NOT NULL DEFAULT 0
    );
    CREATE TABLE events (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        event_id TEXT UNIQUE NOT NULL,
        task_id TEXT NOT NULL,
        timestamp TEXT NOT NULL,
        category TEXT NOT NULL,
        title TEXT NOT NULL,
        source TEXT NOT NULL,
        data TEXT NOT NULL,
        collapsed INTEGER NOT NULL DEFAULT 1
    );
";

fn store_with_task(task_id: &str, status: Option<&str>) -> Store {
    let mut sql = SCHEMA.to_string();
    if let Some(status) = status {
        sql.push_str(&format!(
            "INSERT INTO tasks (task_id, query, name, provider, status, created_at, updated_at, \
             session_id, agent_id, result, resume_count) VALUES \
             ('{task_id}', 'do something', '', 'openai', '{status}', \
             '2026-01-01T00:00:00+00:00', '2026-01-01T00:00:00+00:00', 'session-1', 'build', '', 0);"
        ));
    }
    Store::from_dump(&sql).expect("schema")
}

fn drain(rx: &flume::Receiver<LiveMessage>) -> Vec<LiveMessage> {
    let mut messages = Vec::new();
    while let Ok(message) = rx.try_recv() {
        messages.push(message);
    }
    messages
}

fn topics(frame: &Value) -> Vec<String> {
    assert_eq!(frame["type"], "changed");
    frame["topics"]
        .as_array()
        .expect("topics array")
        .iter()
        .map(|topic| topic.as_str().expect("topic").to_string())
        .collect()
}

#[test]
fn status_for_event_and_in_flight_match_the_source() {
    let data = fixture();
    for case in data["status_for_event"].as_array().expect("status cases") {
        let category = case["category"].as_str().expect("category");
        assert_eq!(
            status_for_event(category),
            case["status"].as_str(),
            "{category}: status"
        );
    }
    let expected: Vec<String> = data["in_flight_statuses"]
        .as_array()
        .expect("in-flight statuses")
        .iter()
        .map(|status| status.as_str().expect("status").to_string())
        .collect();
    assert_eq!(IN_FLIGHT_STATUSES.to_vec(), expected);
}

#[test]
fn publish_task_status_matches_the_source() {
    let data = fixture();
    for case in data["publish_task_status"]
        .as_array()
        .expect("status cases")
    {
        let status = case["status"].as_str();
        let hub = LiveHub::new();
        let task_rx = hub.subscribe("task-1");
        let app_rx = hub.subscribe(APP_TOPIC);
        if let Some(status) = status {
            hub.publish_task_status("task-1", status);
        }

        let expected_task: Vec<LiveMessage> = case["task_frames"]
            .as_array()
            .expect("task frames")
            .iter()
            .map(|frame| {
                assert_eq!(frame["type"], "status");
                LiveMessage::Task {
                    task_id: "task-1".to_string(),
                    update: TaskUpdate::Status {
                        status: frame["status"].as_str().expect("status").to_string(),
                    },
                }
            })
            .collect();
        let expected_app: Vec<LiveMessage> = case["app_frames"]
            .as_array()
            .expect("app frames")
            .iter()
            .map(|frame| LiveMessage::Topics(topics(frame)))
            .collect();

        assert_eq!(
            drain(&task_rx),
            expected_task,
            "{status:?}: task topic frames"
        );
        assert_eq!(drain(&app_rx), expected_app, "{status:?}: app topic frames");
    }
}

#[test]
fn record_task_event_matches_the_source() {
    let data = fixture();
    for case in data["record_task_event"].as_array().expect("record cases") {
        let name = case["name"].as_str().expect("name");
        let initial = case["initial_status"].as_str();
        let task_id = if initial.is_some() {
            "task-1"
        } else {
            "missing-task"
        };
        let store = Arc::new(Mutex::new(store_with_task(task_id, initial)));
        let sink = StoreSink {
            store: store.clone(),
        };
        let task_rx = agent_rs::live::subscribe(task_id);
        let app_rx = agent_rs::live::subscribe(APP_TOPIC);
        let event = NewEvent::new(
            task_id,
            case["category"].as_str().expect("category"),
            "Sample event",
            "{\"ok\":true}".to_string(),
            true,
        );
        let event_id = event.event_id.clone();
        sink.emit(event);

        let expected_task: Vec<LiveMessage> = case["task_frames"]
            .as_array()
            .expect("task frames")
            .iter()
            .map(|frame| match frame["type"].as_str().expect("frame type") {
                "event" => LiveMessage::Task {
                    task_id: task_id.to_string(),
                    update: TaskUpdate::Event {
                        event_id: event_id.clone(),
                    },
                },
                "status" => LiveMessage::Task {
                    task_id: task_id.to_string(),
                    update: TaskUpdate::Status {
                        status: frame["status"].as_str().expect("status").to_string(),
                    },
                },
                other => panic!("{name}: unexpected task frame {other}"),
            })
            .collect();
        let expected_app: Vec<LiveMessage> = case["app_frames"]
            .as_array()
            .expect("app frames")
            .iter()
            .map(|frame| LiveMessage::Topics(topics(frame)))
            .collect();
        assert_eq!(drain(&task_rx), expected_task, "{name}: task frames");
        assert_eq!(drain(&app_rx), expected_app, "{name}: app frames");
        drop(task_rx);
        drop(app_rx);

        let store = store.lock().unwrap();
        assert_eq!(
            store.task_status(task_id).unwrap().as_deref(),
            case["after_status"].as_str(),
            "{name}: status after"
        );
        let stored = store
            .list_events(task_id)
            .unwrap()
            .iter()
            .any(|event| event.event_id == event_id);
        assert_eq!(
            stored,
            case["stored"].as_bool().expect("stored"),
            "{name}: stored"
        );
    }
}

#[test]
fn hub_delivers_by_topic_and_drops_without_subscribers() {
    let data = fixture();
    let expected = &data["hub"];
    let hub = LiveHub::new();
    hub.publish("t", LiveMessage::Topics(vec!["dropped".to_string()]));
    assert_eq!(
        hub.subscriber_count("t") as u64,
        expected["before"].as_u64().unwrap()
    );
    let first = hub.subscribe("t");
    let second = hub.subscribe("t");
    let other = hub.subscribe("other");
    hub.publish("t", LiveMessage::Topics(vec!["t".to_string()]));
    hub.publish("other", LiveMessage::Topics(vec!["other".to_string()]));
    assert_eq!(
        hub.subscriber_count("t") as u64,
        expected["during"].as_u64().unwrap()
    );
    assert_eq!(
        drain(&first),
        vec![LiveMessage::Topics(vec!["t".to_string()])]
    );
    assert_eq!(
        drain(&second),
        vec![LiveMessage::Topics(vec!["t".to_string()])]
    );
    assert_eq!(
        drain(&other),
        vec![LiveMessage::Topics(vec!["other".to_string()])]
    );
    drop(first);
    drop(second);
    assert_eq!(
        hub.subscriber_count("t") as u64,
        expected["after"].as_u64().unwrap()
    );
}

#[test]
fn publish_topics_dedupes_and_skips_empty() {
    let hub = LiveHub::new();
    let rx = hub.subscribe(APP_TOPIC);
    hub.publish_topics(&[]);
    hub.publish_topics(&["", ""]);
    assert!(drain(&rx).is_empty());
    hub.publish_topics(&["tasks", "", "tasks", "context"]);
    assert_eq!(
        drain(&rx),
        vec![LiveMessage::Topics(vec![
            "tasks".to_string(),
            "context".to_string()
        ])]
    );
}

#[test]
fn cross_process_watch_defers_local_echo_and_fires_for_external_commits() {
    let mut watch = CrossProcessWatch::new();
    assert!(
        !watch.observe(10, None),
        "first observation is the baseline"
    );
    assert!(!watch.observe(10, None));
    assert!(!watch.pending());

    // A bump right after a local publish is treated as our own runner echo.
    assert!(!watch.observe(11, Some(Duration::from_millis(50))));
    assert!(watch.pending());
    assert!(!watch.observe(11, Some(LOCAL_ECHO_QUIET / 2)));
    assert!(watch.pending());

    // Once the process has been quiet, the deferred refresh fires exactly once.
    assert!(watch.observe(11, Some(LOCAL_ECHO_QUIET)));
    assert!(!watch.pending());
    assert!(!watch.observe(11, Some(LOCAL_ECHO_QUIET)));

    // Another process's commit with no local publish is immediate.
    assert!(watch.observe(12, None));
    assert!(!watch.observe(12, None));

    // A commit between window construction and the first tick is not lost.
    let mut seeded = CrossProcessWatch::starting_at(Some(20));
    assert!(seeded.observe(21, None));
}

#[test]
fn cross_process_topics_cover_the_resource_groups_the_window_renders() {
    let topics = cross_process_topics();
    for wanted in [
        "tasks",
        "sessions",
        "schedules",
        "memories",
        "context",
        "workspaces",
        "agents",
        "skills",
        "tools",
        "models",
        "providers",
        "mcp",
        "config",
        "permissions",
        "denylist",
    ] {
        assert!(topics.iter().any(|topic| topic == wanted), "{wanted}");
    }
}
