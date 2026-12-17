//! The scheduler's two decisions, replayed from the Python source:
//!
//! * `fire_schedule` against `dao-rs/fixtures/schedule_run.json` - the same 13
//!   cases the manual-run route recorded, including the skip, every launch
//!   refusal, and the session that is opened before a refusal.
//! * `tick` against `dao-rs/fixtures/schedules.json` - only enabled schedules
//!   matching this minute fire, and a minute already claimed never fires twice.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use agent_rs::launch::PreparedTask;
use agent_rs::prompts::{PromptBroker, task_prompts};
use agent_rs::provider::{
    ChatProvider, CompletionTurn, LlmFailure, ProviderConfig, RequestOptions, message_from_payload,
};
use agent_rs::runner::run_prepared_task_with_broker;
use agent_rs::scheduling::{fire_schedule, spawn_scheduled_run, tick};
use agent_rs::streaming::StreamDelta;
use chrono::NaiveDateTime;
use dao_rs::{NewSchedule, Store, TRIGGER_MANUAL};
use serde_json::{Value, json};

fn fixture(name: &str) -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../dao-rs/fixtures")
        .join(name);
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{} is readable: {error}", path.display()));
    serde_json::from_str(&text).expect("fixture is JSON")
}

/// A fresh database file replayed from a fixture's `iterdump()` SQL, opened
/// through the real store. The temporary directory travels with the store so the
/// file survives for the whole test.
fn store_from_dump(dump: &str) -> (tempfile::TempDir, Store) {
    let directory = tempfile::tempdir().expect("temp dir");
    let path = directory.path().join("monitor_tasks.db");
    let connection = rusqlite::Connection::open(&path).expect("open fixture database");
    connection
        .execute_batch(dump)
        .expect("the fixture dump replays");
    drop(connection);
    let store = Store::open(&path).expect("open store");
    (directory, store)
}

fn count_sessions(store: &Store) -> usize {
    store.list_sessions().expect("list sessions").len()
}

fn count_tasks(store: &Store) -> usize {
    store.list_tasks(None).expect("list tasks").len()
}

fn count_runs(store: &Store, schedule_id: &str) -> usize {
    store
        .list_schedule_runs(schedule_id, 200)
        .expect("list runs")
        .len()
}

fn moment(text: &str) -> NaiveDateTime {
    NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M").expect("naive timestamp")
}

/// Every manual-trigger case the route fixture recorded. The port fires for
/// real now: session, task, run row and one-shot pause are all written.
#[test]
fn manual_fires_match_the_route() {
    let data = fixture("schedule_run.json");
    let cases = data["cases"].as_array().expect("cases");
    assert!(cases.len() >= 12, "the fixture must carry every case");

    for case in cases {
        let label = case["name"].as_str().expect("name");
        let schedule_id = case["schedule_id"].as_str().expect("schedule_id");
        let outcome = &case["outcome"];
        let (_directory, store) = store_from_dump(case["dump_sql"].as_str().expect("dump_sql"));
        let schedule = store
            .get_schedule(schedule_id)
            .expect("read schedule")
            .expect("the fixture row replays");

        let sessions_before = count_sessions(&store);
        let tasks_before = count_tasks(&store);
        let runs_before = count_runs(&store, schedule_id);
        let fired = fire_schedule(&store, &schedule, TRIGGER_MANUAL).expect("fire");

        assert_eq!(fired.run.status, outcome["status"], "{label}: status");
        assert_eq!(fired.run.error, outcome["error"], "{label}: error");
        assert_eq!(fired.run.trigger, outcome["trigger"], "{label}: trigger");
        assert_eq!(
            !fired.run.task_id.is_empty(),
            outcome["task_created"].as_bool().expect("task_created"),
            "{label}: task created"
        );
        assert_eq!(
            count_sessions(&store) - sessions_before,
            outcome["sessions_created"]
                .as_u64()
                .expect("sessions_created") as usize,
            "{label}: sessions created"
        );
        assert_eq!(
            count_runs(&store, schedule_id) - runs_before,
            outcome["runs_created"].as_u64().expect("runs_created") as usize,
            "{label}: runs created"
        );
        assert_eq!(
            count_tasks(&store) - tasks_before,
            usize::from(outcome["task_created"].as_bool().expect("task_created")),
            "{label}: tasks created"
        );

        let launched = &outcome["launched"];
        let Some(prepared) = fired.prepared.as_ref() else {
            // A refused launch prepares nothing. The fixture still records the
            // call the route made into `launch_task` before the refusal.
            continue;
        };
        assert!(
            !launched.is_null(),
            "{label}: a started launch must have reached launch_task"
        );
        assert_eq!(
            prepared.task.query,
            launched["query"].as_str().expect("query"),
            "{label}: query"
        );
        assert_eq!(
            prepared.task.model_id,
            launched["model_id"].as_str().expect("model_id"),
            "{label}: model"
        );
        assert_eq!(
            prepared.task.agent_id,
            launched["agent_id"].as_str().expect("agent_id"),
            "{label}: agent"
        );
        assert_eq!(
            Value::from(prepared.task.permission_mode.clone()),
            launched["permission_mode"],
            "{label}: permission mode"
        );
    }
}

/// The clock: only enabled schedules matching this minute fire, a minute already
/// claimed never fires twice, and a paused one never fires at all.
#[test]
fn tick_claims_each_minute_once() {
    let fixture = fixture("schedules.json");
    let (_directory, store) =
        store_from_dump(fixture["dump_sql"].as_str().expect("dump_sql is a string"));
    // 2026-12-11 is a Friday: `0 9 * * *` and `*/15 * * * 1-5` both name 09:00.
    let nine = moment("2026-12-11 09:00");
    let fired = tick(&store, &nine).expect("tick");
    assert_eq!(fired.len(), 2, "two enabled schedules are due at 09:00");
    for item in &fired {
        assert_eq!(item.run.trigger, "cron");
        if item.run.schedule_id == "2e3b632d-50d9-4a3e-96e5-2eea2fbf8f5d" {
            // The fixture shows this daily schedule already has a task in flight:
            // the fire is recorded as skipped, not launched a second time.
            assert_eq!(item.run.status, "skipped");
            assert_eq!(item.run.error, agent_rs::scheduling::RUN_IN_FLIGHT_ERROR);
        } else {
            // The other due schedule names an agent the fixture does not have:
            // the launch is refused, but the claim and the run row still happened.
            assert_eq!(item.run.status, "failed");
            assert_eq!(item.run.error, "Agent not found.");
        }
        assert!(item.prepared.is_none());
        let row = store
            .get_schedule(&item.run.schedule_id)
            .expect("read schedule")
            .expect("row exists");
        assert_eq!(row.last_fired, "2026-12-11 09:00");
        assert!(row.last_run_at.is_some());
    }

    // The same minute again: both rows are already claimed.
    let again = tick(&store, &nine).expect("second tick");
    assert!(again.is_empty(), "a claimed minute does not fire twice");

    // 09:15 a quarter of an hour later: only the weekday */15 schedule is due.
    let fifteen = tick(&store, &moment("2026-12-11 09:15")).expect("third tick");
    assert_eq!(fifteen.len(), 1);
    let schedule = store
        .get_schedule(&fifteen[0].run.schedule_id)
        .expect("read schedule")
        .expect("row exists");
    assert_eq!(schedule.cron, "*/15 * * * 1-5");

    // 22:00 is the paused schedule's hour: it is not due, while the weekday
    // every-quarter-hour schedule still matches.
    let night = tick(&store, &moment("2026-12-11 22:00")).expect("night tick");
    assert_eq!(night.len(), 1);
    assert_eq!(
        night[0].run.schedule_id,
        "fcb39be9-0d6d-4972-a9f0-e34658940e1f"
    );
    assert!(
        night
            .iter()
            .all(|item| item.run.schedule_id != "e1d90936-e601-4fba-aa87-dd3c5b911e30"),
        "the paused schedule is never due"
    );
}

/// A one-shot schedule is paused after its one successful launch, so the next
/// matching minute has nothing to fire.
#[test]
fn a_one_shot_schedule_pauses_after_it_fires() {
    let data = fixture("schedule_run.json");
    let ready = data["cases"]
        .as_array()
        .expect("cases")
        .iter()
        .find(|case| case["name"] == "ready")
        .expect("the ready case");
    let (_directory, store) = store_from_dump(ready["dump_sql"].as_str().expect("dump_sql"));
    let schedule = store
        .create_schedule(&NewSchedule {
            name: "一次性".to_string(),
            cron: "0 9 * * *".to_string(),
            prompt: "Only once.".to_string(),
            agent_id: "build".to_string(),
            model_id: Some("model-a".to_string()),
            workspace_id: None,
            permission_mode: String::new(),
            enabled: true,
            recurring: false,
        })
        .expect("create schedule");

    let fired = tick(&store, &moment("2026-12-11 09:00")).expect("tick");
    let ours = fired
        .iter()
        .find(|item| item.run.schedule_id == schedule.schedule_id)
        .expect("the one-shot schedule is due at 09:00");
    assert!(ours.prepared.is_some());
    let after = store
        .get_schedule(&schedule.schedule_id)
        .expect("read schedule")
        .expect("row exists");
    assert!(!after.enabled, "the one-shot schedule is paused");
    assert_eq!(after.last_fired, "2026-12-11 09:00");

    let next_day = tick(&store, &moment("2026-12-12 09:00")).expect("next day");
    assert!(
        next_day
            .iter()
            .all(|item| item.run.schedule_id != schedule.schedule_id),
        "a paused one-shot never fires again"
    );
}

/// `_session_name`: collapse whitespace, fall back to the prompt's first 40
/// characters, then to `Scheduled run`; always suffixed with local month-day and
/// hour-minute.
#[test]
fn session_names_follow_the_source_fallback() {
    let mut schedule = dao_rs::Schedule {
        schedule_id: "s".to_string(),
        name: "  每周   汇总  ".to_string(),
        cron: "0 9 * * *".to_string(),
        prompt: "看看磁盘".to_string(),
        agent_id: "build".to_string(),
        model_id: None,
        workspace_id: None,
        permission_mode: String::new(),
        enabled: true,
        recurring: true,
        last_fired: String::new(),
        last_run_at: None,
        created_at: String::new(),
        updated_at: String::new(),
    };
    let at = moment("2026-12-11 09:05");
    assert_eq!(
        agent_rs::scheduling::session_name(&schedule, at),
        "每周 汇总 12-11 09:05"
    );

    schedule.name.clear();
    schedule.prompt = format!("  {}  ", "长".repeat(50));
    let label = agent_rs::scheduling::session_name(&schedule, at);
    assert_eq!(label, format!("{} 12-11 09:05", "长".repeat(40)));

    schedule.prompt = "   ".to_string();
    assert_eq!(
        agent_rs::scheduling::session_name(&schedule, at),
        "Scheduled run 12-11 09:05"
    );
}

/// A hand-edited row with an unparsable expression is skipped without stopping
/// the other schedules, and it is never claimed.
#[test]
fn a_corrupt_cron_row_does_not_stop_the_clock() {
    let fixture = fixture("schedules.json");
    let directory = tempfile::tempdir().expect("temp dir");
    let path = directory.path().join("monitor_tasks.db");
    let connection = rusqlite::Connection::open(&path).expect("open fixture database");
    connection
        .execute_batch(fixture["dump_sql"].as_str().expect("dump_sql"))
        .expect("dump replays");
    connection
        .execute(
            "INSERT INTO schedules (schedule_id, name, cron, prompt, agent_id, model_id,
                 workspace_id, permission_mode, enabled, recurring, last_fired, last_run_at,
                 created_at, updated_at)
             VALUES ('bad-cron', '坏表达式', 'not a cron', 'x', 'build', NULL, NULL, '',
                 1, 1, NULL, NULL, '2000-01-01T00:00:00+00:00', '2000-01-01T00:00:00+00:00')",
            [],
        )
        .expect("insert corrupt schedule");
    drop(connection);
    let store = Store::open(&path).expect("open store");

    let fired = tick(&store, &moment("2026-12-11 09:00")).expect("tick");
    assert_eq!(
        fired.len(),
        2,
        "the invalid row does not stop the other two"
    );
    assert!(fired.iter().all(|item| item.run.schedule_id != "bad-cron"));
    let row = store
        .get_schedule("bad-cron")
        .expect("read schedule")
        .expect("row exists");
    assert_eq!(row.last_fired, "", "a corrupt row is never claimed");
}

struct DirectProvider {
    config: ProviderConfig,
    task_id: String,
}

impl ChatProvider for DirectProvider {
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
        json!({"messages": messages, "tools": tools.unwrap_or(&[])})
    }

    fn chat_completion(&self, _payload: &Value) -> Result<CompletionTurn, LlmFailure> {
        assert!(
            task_prompts(&self.task_id).is_some(),
            "the runner publishes its prompt channel for the run"
        );
        let message = message_from_payload(&json!({
            "role": "assistant",
            "content": "scheduled answer",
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
        panic!("the direct provider does not stream")
    }
}

/// The whole chain one scheduled fire starts: session, task row, run row, the
/// provider call and the closing status the schedule history joins.
#[test]
fn a_fired_schedule_runs_to_completion() {
    let data = fixture("schedule_run.json");
    let ready = data["cases"]
        .as_array()
        .expect("cases")
        .iter()
        .find(|case| case["name"] == "ready")
        .expect("the ready case");
    let directory = tempfile::tempdir().expect("temp dir");
    let path = directory.path().join("monitor_tasks.db");
    let connection = rusqlite::Connection::open(&path).expect("open fixture database");
    connection
        .execute_batch(ready["dump_sql"].as_str().expect("dump_sql"))
        .expect("dump replays");
    drop(connection);

    let store = Store::open(&path).expect("open store");
    let schedule_id = ready["schedule_id"].as_str().expect("schedule_id");
    let schedule = store
        .get_schedule(schedule_id)
        .expect("read schedule")
        .expect("row exists");
    let fired = fire_schedule(&store, &schedule, TRIGGER_MANUAL).expect("fire");
    let prepared: PreparedTask = fired.prepared.expect("prepared task");
    let task_id = prepared.task_id.clone();
    let session_id = prepared.task.session_id.clone();

    let run_store = Arc::new(Mutex::new(Store::open(&path).expect("runner store")));
    let provider = Arc::new(DirectProvider {
        config: prepared.provider_config.clone(),
        task_id: task_id.clone(),
    });
    let report = run_prepared_task_with_broker(
        run_store,
        prepared,
        Some(provider),
        Some(Arc::new(PromptBroker::new())),
    );
    assert_eq!(report.status, "success");
    assert_eq!(report.result.as_deref(), Some("scheduled answer"));
    assert!(
        task_prompts(&task_id).is_none(),
        "the runner unregisters its channel when the run ends"
    );

    let task = store
        .read_task(&task_id)
        .expect("read task")
        .expect("task row");
    assert_eq!(task.status, "success");
    assert_eq!(task.result, "scheduled answer");
    assert_eq!(task.session_id.as_deref(), Some(session_id.as_str()));

    let runs = store.list_schedule_runs(schedule_id, 200).expect("runs");
    let started = runs
        .iter()
        .find(|run| run.run_id == fired.run.run_id)
        .expect("the run row");
    assert_eq!(started.status, "started");
    assert_eq!(started.task_id, task_id);
    assert_eq!(started.task_status.as_deref(), Some("success"));
    assert_eq!(started.task_query.as_deref(), Some("巡检磁盘并汇报。"));

    let session = store
        .get_session(&session_id)
        .expect("read session")
        .expect("session row");
    assert!(
        session.name.contains("Scheduled run ") || session.name.starts_with(&schedule.name),
        "session title comes from the schedule: {}",
        session.name
    );
}

/// `spawn_scheduled_run` is what the window uses for the clock's fires: it must
/// run the prepared task on its own connection without touching the caller's.
#[test]
fn spawned_runs_do_not_keep_the_caller_waiting() {
    let data = fixture("schedule_run.json");
    let ready = data["cases"]
        .as_array()
        .expect("cases")
        .iter()
        .find(|case| case["name"] == "ready")
        .expect("the ready case");
    let directory = tempfile::tempdir().expect("temp dir");
    let path = directory.path().join("monitor_tasks.db");
    let connection = rusqlite::Connection::open(&path).expect("open fixture database");
    connection
        .execute_batch(ready["dump_sql"].as_str().expect("dump_sql"))
        .expect("dump replays");
    drop(connection);

    let store = Store::open(&path).expect("open store");
    let schedule_id = ready["schedule_id"].as_str().expect("schedule_id");
    let schedule = store
        .get_schedule(schedule_id)
        .expect("read schedule")
        .expect("row exists");
    let fired = fire_schedule(&store, &schedule, TRIGGER_MANUAL).expect("fire");
    let task_id = fired.run.task_id.clone();
    let prepared = fired.prepared.expect("prepared task");
    let provider = Arc::new(DirectProvider {
        config: prepared.provider_config.clone(),
        task_id: task_id.clone(),
    });
    // What matters is that the thread owns its connection, runs the prepared
    // task, and settles the task row instead of leaving it `running`.
    let handle = spawn_scheduled_run(path.clone(), prepared, Some(provider));
    handle.join().expect("scheduler thread joins");

    let after = Store::open(&path).expect("reopen store");
    let task = after
        .read_task(&task_id)
        .expect("read task")
        .expect("task row");
    assert_eq!(task.status, "success");
    assert_eq!(task.result, "scheduled answer");
}
