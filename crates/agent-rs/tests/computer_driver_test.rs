//! The `cua-driver` process boundary: request on stdin, JSON on stdout,
//! structured failures, crash stderr, timeouts and binary resolution. The
//! driver is the deterministic `cua_driver_fixture` binary so no real desktop
//! is touched.

use std::env;
use std::time::Instant;

use agent_rs::tools::computer_driver::{
    DRIVER_BINARY_ENV, call_tool_with_binary, driver_binary, error_from_payload,
};
use serde_json::{Map, Value, json};

fn args(value: Value) -> Map<String, Value> {
    value.as_object().cloned().expect("arguments object")
}

#[test]
fn driver_process_boundary_matches_the_source() {
    let binary = env!("CARGO_BIN_EXE_cua_driver_fixture");

    let listed = call_tool_with_binary(binary, "list_apps", &Map::new(), "task-1", 45.0)
        .expect("list_apps succeeds");
    assert_eq!(listed["ok"], true);
    assert_eq!(listed["apps"].as_array().unwrap().len(), 2);

    // Session first, payload merged, nulls and a payload `session` dropped.
    let echoed = call_tool_with_binary(
        binary,
        "echo_tool",
        &args(json!({"pid": 10, "window_id": 2, "session": "hijack", "skip": null})),
        "task-1",
        45.0,
    )
    .expect("echo succeeds");
    assert_eq!(
        echoed["received"],
        json!({"session": "task-1", "pid": 10, "window_id": 2})
    );
    let defaulted =
        call_tool_with_binary(binary, "echo_tool", &Map::new(), "", 45.0).expect("echo succeeds");
    assert_eq!(defaulted["received"]["session"], "ngy-default");

    let logline = call_tool_with_binary(
        binary,
        "list_apps",
        &args(json!({"fixture_mode": "logline"})),
        "task-1",
        45.0,
    )
    .expect("log line tolerated");
    assert_eq!(logline, json!({"ok": true, "mode": "logline"}));

    let plain = call_tool_with_binary(
        binary,
        "list_apps",
        &args(json!({"fixture_mode": "plain"})),
        "task-1",
        45.0,
    )
    .expect("plain text wrapped");
    assert_eq!(plain, json!({"output": "driver says hello"}));

    let failed = call_tool_with_binary(
        binary,
        "click",
        &args(json!({"fixture_mode": "fail"})),
        "task-1",
        45.0,
    )
    .expect_err("structured failure");
    assert_eq!(failed.code, "background_unavailable");
    assert!(failed.hint.contains("foreground"));
    assert_eq!(failed.details["exit_code"], 3);
    assert_eq!(failed.details["tool"], "click");

    let payload_failure = call_tool_with_binary(
        binary,
        "click",
        &args(json!({"fixture_mode": "failure_payload"})),
        "task-1",
        45.0,
    )
    .expect("ok:false is a payload, not a process failure");
    let mapped = error_from_payload(&payload_failure).expect("payload error");
    assert_eq!(mapped.code, "stale_element_token");
    assert!(mapped.hint.contains("get_window_state"));

    let crashed = call_tool_with_binary(
        binary,
        "list_apps",
        &args(json!({"fixture_mode": "crash"})),
        "task-1",
        45.0,
    )
    .expect_err("crash");
    assert_eq!(crashed.code, "driver_failed");
    assert!(crashed.message.contains('9'));
    assert_eq!(crashed.details["stderr"], "panic: no daemon");
    assert_eq!(crashed.details["exit_code"], 9);

    let started = Instant::now();
    let timed_out = call_tool_with_binary(
        binary,
        "list_apps",
        &args(json!({"fixture_mode": "sleep"})),
        "task-1",
        0.3,
    )
    .expect_err("timeout");
    assert_eq!(timed_out.code, "timeout");
    assert!(timed_out.message.contains("0.3"));
    assert!(timed_out.message.contains("did not finish"));
    assert!(started.elapsed().as_secs_f64() < 3.0);

    let missing = call_tool_with_binary(
        "Z:/definitely/missing/cua-driver.exe",
        "list_apps",
        &Map::new(),
        "task-1",
        45.0,
    )
    .expect_err("missing binary");
    assert_eq!(missing.code, "not_installed");
    assert!(missing.hint.contains("cua-driver"));

    // Binary resolution: explicit override wins, a bad override fails closed.
    unsafe {
        env::set_var(DRIVER_BINARY_ENV, binary);
    }
    assert_eq!(driver_binary().expect("override"), binary);
    unsafe {
        env::set_var(DRIVER_BINARY_ENV, "Z:/definitely/missing/cua-driver.exe");
    }
    let bad = driver_binary().expect_err("bad override");
    assert_eq!(bad.code, "not_installed");
    assert!(bad.message.contains(DRIVER_BINARY_ENV));
    unsafe {
        env::remove_var(DRIVER_BINARY_ENV);
    }
}
