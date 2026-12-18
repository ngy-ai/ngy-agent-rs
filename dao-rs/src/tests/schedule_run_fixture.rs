//! The manual trigger, judged against the route that performs it.
//!
//! `gen_schedule_run.py` runs `POST /api/schedules/{id}/run` once per case on a fresh
//! database, with the real `launch_task` and only its thread stubbed out — so a
//! `failed` row is a real refusal and a `started` row is a real success. This port
//! does not fire anything: `plan_manual_run` answers the same question as a read,
//! and the comparison is sentence for sentence, because those sentences are what an
//! operator sees in the run history long after the request is gone.
use super::*;
use std::path::PathBuf;

fn fixture() -> serde_json::Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join("schedule_run.json");
    let text = std::fs::read_to_string(path).expect("fixtures/schedule_run.json is readable");
    serde_json::from_str(&text).expect("fixture is JSON")
}

/// The rows as they were **before** the route fired: the dump is taken at that
/// moment, so replaying it gives the plan exactly the world the route saw.
fn store(case: &serde_json::Value) -> Store {
    let dump = case["dump_sql"]
        .as_str()
        .expect("dump_sql is a string")
        .to_string();
    let conn = rusqlite::Connection::open_in_memory().expect("in-memory database");
    conn.execute_batch(&dump).expect("the fixture dump replays");
    Store { conn, path: None }
}

fn count(store: &Store, table: &str) -> i64 {
    store
        .conn
        .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
            row.get(0)
        })
        .expect("count")
}

#[test]
fn plans_match_what_the_route_did() {
    let data = fixture();
    let cases = data["cases"].as_array().expect("cases");
    assert!(cases.len() >= 12, "every case runs: {}", cases.len());

    for case in cases {
        let label = case["name"].as_str().expect("name");
        let store = store(case);
        let outcome = &case["outcome"];
        let schedule_id = case["schedule_id"].as_str().expect("schedule_id");
        let schedule = store
            .get_schedule(schedule_id)
            .expect("read runs")
            .expect("the fixture's row replays");

        // The plan is a read model: it may not create the session the route
        // creates (that write is the executor's, and this window has none).
        let before = (
            count(&store, "sessions"),
            count(&store, "tasks"),
            count(&store, "schedule_runs"),
        );
        let plan = store.plan_manual_run(&schedule).expect("plan runs");
        let after = (
            count(&store, "sessions"),
            count(&store, "tasks"),
            count(&store, "schedule_runs"),
        );
        assert_eq!(before, after, "{label}: the plan writes nothing");

        // A manual trigger is `manual` even when it never reaches the launch.
        assert_eq!(
            outcome["trigger"],
            serde_json::json!("manual"),
            "{label}: trigger"
        );
        let error = || outcome["error"].as_str().unwrap_or("").to_string();
        // What the card prints: only a refusal gets a line. A skip is already a
        // badge ("运行中"), and a ready schedule has nothing to warn about.
        let expected_line = match outcome["status"].as_str().expect("status") {
            "failed" => Some(error()),
            _ => None,
        };
        assert_eq!(
            plan.blocker().map(str::to_string),
            expected_line,
            "{label}: the card's line"
        );
        match outcome["status"].as_str().expect("status") {
            "skipped" => {
                assert_eq!(
                    plan,
                    ManualRunPlan::Skipped { error: error() },
                    "{label}: a run in flight is skipped, not launched"
                );
                assert_eq!(outcome["sessions_created"], 0, "{label}: no session");
            }
            "failed" => {
                assert_eq!(
                    plan,
                    ManualRunPlan::Blocked { error: error() },
                    "{label}: the sentence the run history would show"
                );
                // The route still opened a session before the launch failed; the
                // port cannot, which is why it refuses to pretend.
                assert_eq!(outcome["sessions_created"], 1, "{label}: session first");
                assert_eq!(outcome["task_created"], false, "{label}: no task");
            }
            "started" => {
                let ManualRunPlan::Ready {
                    agent_id,
                    model_id,
                    provider_id,
                } = plan
                else {
                    panic!("{label}: every check passed, so the plan must be ready: {plan:?}");
                };
                let launched = &outcome["launched"];
                assert_eq!(
                    agent_id,
                    launched["agent_id"].as_str().expect("agent_id"),
                    "{label}: agent"
                );
                assert_eq!(
                    Some(model_id.as_str()),
                    launched["model_id"].as_str(),
                    "{label}: model"
                );
                assert_eq!(
                    provider_id,
                    outcome["provider_id"].as_str().unwrap_or(""),
                    "{label}: provider"
                );
                assert_eq!(outcome["sessions_created"], 1, "{label}: session first");
                assert_eq!(outcome["task_created"], true, "{label}: task created");
            }
            other => panic!("{label}: unknown status {other}"),
        }
    }
}

/// The pause switch is about the clock, not about this question: a paused
/// schedule still fires manually, so its plan is `Ready` like any other.
#[test]
fn a_paused_schedule_is_still_ready() {
    let data = fixture();
    for case in data["cases"].as_array().expect("cases") {
        if case["name"] != "ready-paused" {
            continue;
        }
        assert_eq!(case["schedule"]["enabled"], false);
        let store = store(case);
        let schedule = store
            .get_schedule(case["schedule_id"].as_str().expect("id"))
            .expect("read runs")
            .expect("row");
        assert!(
            matches!(
                store.plan_manual_run(&schedule).expect("plan runs"),
                ManualRunPlan::Ready { .. }
            ),
            "a paused schedule can still be fired by hand"
        );
        return;
    }
    panic!("the fixture must carry the paused case");
}
