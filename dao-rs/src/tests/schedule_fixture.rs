//! The scheduled-task page. Its fixture is not read from the production database:
//! that file has no schedules, so an empty list would agree with a port that
//! cannot read the tables at all. `fixtures/gen_schedules.py` builds a fresh
//! database with the real writes and records both the rows (as a SQL dump, so the
//! queries run against real tables) and what the real reads answered.
use super::*;
use std::path::PathBuf;

fn fixture() -> serde_json::Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join("schedules.json");
    let text = std::fs::read_to_string(path).expect("fixtures/schedules.json is readable");
    serde_json::from_str(&text).expect("fixture is JSON")
}

/// A store over the fixture's rows. In memory: replaying a 10 KB dump is
/// faster than creating and deleting a file per test, and the dump is complete
/// (`iterdump` writes the schema too), so nothing else has to be set up.
fn store() -> Store {
    let dump = fixture()["dump_sql"]
        .as_str()
        .expect("dump_sql is a string")
        .to_string();
    let conn = rusqlite::Connection::open_in_memory().expect("in-memory database");
    conn.execute_batch(&dump).expect("the fixture dump replays");
    Store { conn }
}

fn to_json<T: Serialize + ?Sized>(value: &T) -> serde_json::Value {
    serde_json::to_value(value).expect("serialises")
}

#[test]
fn schedules_match_the_python_store() {
    let got = to_json(&store().list_schedules().expect("list_schedules"));
    assert_eq!(got, fixture()["schedules"]);
}

/// The history of every schedule, at the page's depth and at depth 1: the
/// limit is what decides "the latest run" in `_schedule_response`, so both the
/// ordering and the cap have to agree.
#[test]
fn schedule_runs_match_the_python_store() {
    let store = store();
    let fixture = fixture();
    let by_schedule = fixture["runs_by_schedule"].as_object().expect("a map");
    assert!(!by_schedule.is_empty(), "the fixture must carry schedules");
    for (schedule_id, expected) in by_schedule {
        let got = to_json(
            &store
                .list_schedule_runs(schedule_id, 50)
                .expect("list_schedule_runs"),
        );
        assert_eq!(&got, expected, "schedule {schedule_id}");
        let got = to_json(
            &store
                .list_schedule_runs(schedule_id, 1)
                .expect("list_schedule_runs"),
        );
        assert_eq!(
            &got, &fixture["runs_limit_one"][schedule_id],
            "schedule {schedule_id} limit 1"
        );
    }
}

/// The runs in flight. `running` is a task state, not a run state: a run row
/// that says `started` is only "running now" while its task has not settled.
#[test]
fn running_schedule_runs_match_the_python_store() {
    let got = to_json(&store().list_running_schedule_runs().expect("running"));
    assert_eq!(got, fixture()["running"]);
}

#[test]
fn active_schedule_runs_match_the_python_store() {
    let store = store();
    let fixture = fixture();
    for (schedule_id, expected) in fixture["active"].as_object().expect("a map") {
        let got = store
            .has_active_schedule_run(schedule_id)
            .expect("has_active_schedule_run");
        assert_eq!(serde_json::Value::Bool(got), *expected, "{schedule_id}");
    }
}

/// The cron search, case by case. `next_fire_after` decides what the page's
/// "下次运行" says, so a port that is off by a day or a weekday is caught here
/// rather than by someone reading a plausible-looking timestamp.
#[test]
fn next_fire_matches_the_python_scheduler() {
    let fixture = fixture();
    let cases = fixture["cron"]["next_fires"].as_array().expect("an array");
    assert!(!cases.is_empty(), "the fixture must carry cron cases");
    for case in cases {
        let expression = case["expression"].as_str().expect("expression");
        let after = case["after"].as_str().expect("after");
        let moment = chrono::NaiveDateTime::parse_from_str(after, "%Y-%m-%dT%H:%M:%S")
            .unwrap_or_else(|error| panic!("after {after}: {error}"));
        let got = cron_rs::next_fire_after(expression, &moment)
            .unwrap_or_else(|error| panic!("{expression}: {error}"))
            .map(|fire| fire.format("%Y-%m-%dT%H:%M:%S").to_string());
        assert_eq!(
            serde_json::Value::from(got.clone()),
            case["next"],
            "{expression} after {after}"
        );
        let matched = cron_rs::matches(expression, &moment)
            .unwrap_or_else(|error| panic!("{expression}: {error}"));
        assert_eq!(
            serde_json::Value::Bool(matched),
            case["matches"],
            "{expression} at {after}"
        );
    }
}

/// The sentences the create form shows, verbatim.
#[test]
fn cron_validation_matches_the_python_validator() {
    let fixture = fixture();
    let cases = fixture["cron"]["validation"].as_array().expect("an array");
    for case in cases {
        let expression = case["expression"].as_str().expect("expression");
        let got = cron_rs::validate(expression);
        assert_eq!(
            serde_json::Value::from(got.clone()),
            case["error"],
            "{expression}"
        );
    }
}
