//! Startup wiring for crash recovery, retention and the runner's background
//! naming / memory-extraction threads (ADR-225).

#[test]
fn startup_runs_recovery_and_retention_services() {
    let scheduler = include_str!("../scheduler.rs");
    assert!(scheduler.contains("resume_interrupted_tasks(&store)"));
    assert!(scheduler.contains("spawn_prepared_task"));
    assert!(scheduler.contains("purge_expired_tasks_with_log"));
    assert!(scheduler.contains("PURGE_INTERVAL_SECONDS"));

    let construct = include_str!("../shell/construct.rs");
    let services = construct
        .find("shell.start_runtime_services(cx);")
        .expect("startup services are called");
    let env_task = construct.find("NGY_TASK").expect("NGY_TASK hook");
    let watch = construct
        .find("shell.watch_selected_task(window, cx);")
        .expect("selected-task watch is started");
    assert!(services < env_task);
    assert!(
        env_task < watch,
        "a forced running selection must still start polls"
    );

    let runner = include_str!("../../crates/agent-rs/src/runner.rs");
    assert!(runner.contains("spawn_task_naming"));
    assert!(runner.contains("spawn_session_renaming"));
    assert!(runner.contains("spawn_after_task"));
    assert!(runner.contains("has_provider_override"));
}
