//! Background command notifications and `write_stdin` rules replayed from the
//! real Python source, plus live pipe sessions started through `exec_command`.

use std::sync::Arc;
use std::time::{Duration, Instant};

use agent_rs::events::{EventEmitter, EventSink, VecSink};
use agent_rs::tools::background::{
    BackgroundCommand, BackgroundResult, BackgroundTasks, command_label, inject_background_results,
    tail_text,
};
use agent_rs::tools::process_group::{
    JobLimits, PASS_SECRET_ENV_FLAG, containment_value, is_secret_env_name,
};
use agent_rs::tools::process_sessions;
use agent_rs::tools::pty::{normalize_line_endings, normalize_windows_input};
use agent_rs::tools::write_stdin::{
    CTRL_C, DEFAULT_MAX_OUTPUT_TOKENS, DEFAULT_YIELD_MS, POLL_MAX_YIELD_MS, POLL_MIN_YIELD_MS,
    WRITE_MAX_YIELD_MS, WriteStdinError, as_chars, effective_yield_ms, fit_output, output_budget,
    render_result, render_result_with_tty,
};
use agent_rs::tools::{PermissionMode, ToolEnv, exec_command, write_stdin};
use serde_json::{Value, json};
use tempfile::TempDir;

const FIXTURE: &str = include_str!("../fixtures/shell_tools.json");

fn fixture() -> Value {
    serde_json::from_str(FIXTURE).expect("shell tools fixture is JSON")
}

fn error_json(error: &WriteStdinError) -> Value {
    let mut details = serde_json::Map::new();
    details.insert("error".to_string(), json!(error.message));
    details.insert("reason".to_string(), json!(error.reason));
    for (key, value) in &error.details {
        details.insert((*key).to_string(), value.clone());
    }
    json!({
        "message": error.message,
        "reason": error.reason,
        "details": Value::Object(details),
    })
}

#[test]
fn write_stdin_rules_match_the_source() {
    let data = fixture();
    let constants = &data["rules"]["constants"];
    assert_eq!(
        DEFAULT_YIELD_MS,
        constants["default_yield_ms"].as_i64().unwrap()
    );
    assert_eq!(
        POLL_MIN_YIELD_MS,
        constants["poll_min_yield_ms"].as_i64().unwrap()
    );
    assert_eq!(
        POLL_MAX_YIELD_MS,
        constants["poll_max_yield_ms"].as_i64().unwrap()
    );
    assert_eq!(
        WRITE_MAX_YIELD_MS,
        constants["write_max_yield_ms"].as_i64().unwrap()
    );
    assert_eq!(
        DEFAULT_MAX_OUTPUT_TOKENS,
        constants["default_max_output_tokens"].as_i64().unwrap()
    );
    assert_eq!(CTRL_C, constants["ctrl_c"].as_str().unwrap());

    for case in data["rules"]["as_chars"].as_array().unwrap() {
        let value = &case["value"];
        let actual = if value.is_null() {
            as_chars(None)
        } else {
            as_chars(Some(value))
        };
        let expected = &case["expected"];
        if let Some(expected_error) = expected.get("error") {
            match actual {
                Ok(text) => panic!("{}: expected error, got {text:?}", case["name"]),
                Err(error) => {
                    assert_eq!(error_json(&error), *expected_error, "{}", case["name"])
                }
            }
        } else {
            assert_eq!(
                json!(actual.expect("chars")),
                expected["ok"],
                "{}",
                case["name"]
            );
        }
    }

    for case in data["rules"]["yield_ms"].as_array().unwrap() {
        let value = &case["value"];
        let is_write = case["is_write"].as_bool().unwrap();
        let actual = if value.is_null() {
            effective_yield_ms(None, is_write)
        } else {
            effective_yield_ms(Some(value), is_write)
        };
        let expected = &case["expected"];
        if let Some(error) = expected.get("error") {
            match actual {
                Ok(number) => panic!("{}: expected error, got {number}", case["value"]),
                Err(actual) => assert_eq!(error_json(&actual), error.clone(), "{}", case["value"]),
            }
        } else {
            assert_eq!(
                json!(actual.expect("yield")),
                expected["ok"],
                "{} write={is_write}",
                case["value"]
            );
        }
    }

    for case in data["rules"]["output_budget"].as_array().unwrap() {
        let requested = &case["requested"];
        let configured = case["configured"].as_i64().unwrap();
        let actual = if requested.is_null() {
            output_budget(None, configured)
        } else {
            output_budget(Some(requested), configured)
        };
        let expected = &case["expected"];
        if let Some(error) = expected.get("error") {
            match actual {
                Ok(value) => panic!("{}: expected error, got {value}", case["requested"]),
                Err(actual) => {
                    assert_eq!(error_json(&actual), error.clone(), "{}", case["requested"])
                }
            }
        } else {
            assert_eq!(
                json!(actual.expect("budget")),
                expected["ok"],
                "{} configured={configured}",
                case["requested"]
            );
        }
    }
}

#[test]
fn fit_output_matches_the_source() {
    let data = fixture();
    let stem_pattern = regex::Regex::new(r"\d{8}-\d{6}-[0-9a-f]{6}-stdin\.txt").unwrap();
    for case in data["fit_output"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let text = case["text"].as_str().unwrap();
        let budget = case["budget"].as_i64().unwrap();
        let directory = TempDir::new().unwrap();
        let directory_text = directory.path().to_string_lossy().replace('\\', "/");
        let use_directory = name != "over_budget_without_directory";
        let (rendered, tokens, truncated, persisted) = fit_output(
            text,
            budget,
            use_directory
                .then(|| directory.path().to_path_buf())
                .as_ref(),
            "",
            "",
        );
        let expected = &case["expected"];
        let rendered = stem_pattern
            .replace(
                &rendered.replace(&directory_text, "<dir>"),
                "<stem>-stdin.txt",
            )
            .to_string();
        let persisted = persisted.map(|path| {
            stem_pattern
                .replace(&path.replace(&directory_text, "<dir>"), "<stem>-stdin.txt")
                .to_string()
        });
        let expected_rendered = stem_pattern
            .replace(expected["rendered"].as_str().unwrap(), "<stem>-stdin.txt")
            .to_string();
        let expected_persisted = expected["persisted"]
            .as_str()
            .map(|path| stem_pattern.replace(path, "<stem>-stdin.txt").to_string());
        assert_eq!(rendered, expected_rendered, "{name}: rendered");
        assert_eq!(json!(tokens), expected["tokens"], "{name}: tokens");
        assert_eq!(json!(truncated), expected["truncated"], "{name}: truncated");
        assert_eq!(
            json!(persisted),
            json!(expected_persisted),
            "{name}: persisted"
        );
    }
}

#[test]
fn background_notifications_match_the_source() {
    let data = fixture();
    for case in data["background"]["labels"].as_array().unwrap() {
        assert_eq!(
            command_label(
                case["command"].as_str().unwrap(),
                case["description"].as_str().unwrap()
            ),
            case["expected"].as_str().unwrap(),
            "label"
        );
    }
    let directory = TempDir::new().unwrap();
    for case in data["background"]["tails"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let path = directory.path().join(format!("{name}.log"));
        if let Some(bytes) = case["bytes"].as_array() {
            let raw: Vec<u8> = bytes
                .iter()
                .map(|value| value.as_u64().unwrap() as u8)
                .collect();
            std::fs::write(&path, raw).unwrap();
        }
        let path_text = path.to_string_lossy().replace('\\', "/");
        assert_eq!(
            tail_text(&path_text),
            case["expected"].as_str().unwrap(),
            "{name}: tail"
        );
    }
    let records = data["background"]["records"].as_array().unwrap();
    for (index, case) in data["background"]["notifications"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
    {
        let source = &records[index];
        let record = BackgroundCommand {
            session_id: source["session_id"].as_str().unwrap().to_string(),
            pid: source["pid"].as_u64().unwrap() as u32,
            command: source["command"].as_str().unwrap().to_string(),
            description: source["description"].as_str().unwrap().to_string(),
            log_path: source["log_path"].as_str().unwrap().to_string(),
            tty: source["tty"].as_bool().unwrap(),
        };
        let exit_code = case["exit_code"].as_i64().map(|code| code as i32);
        let result = BackgroundResult {
            record,
            exit_code,
            tail: case["tail"].as_str().unwrap().to_string(),
        };
        assert_eq!(
            result.as_notification(),
            case["expected"].as_str().unwrap(),
            "notification {index}"
        );
    }
}

#[test]
fn write_stdin_render_matches_the_source() {
    let data = fixture();
    let render = &data["render"];
    let running = render["running"]["details"].as_object().unwrap();
    let (model_text, details) = render_result(
        "ab12cd34",
        true,
        None,
        "hello output",
        12,
        false,
        None,
        0.123456,
        "",
        5000,
    );
    let normalized = regex::Regex::new(r"Chunk ID: [0-9a-f]{6}")
        .unwrap()
        .replace(&model_text, "Chunk ID: <chunk>")
        .to_string();
    assert_eq!(normalized, render["running"]["model_text"]);
    assert_eq!(details, render["running"]["details"], "running details");
    assert_eq!(
        details["wall_time_seconds"].as_f64().unwrap(),
        running["wall_time_seconds"].as_f64().unwrap()
    );
    let (stopped_text, stopped_details) = render_result(
        "ab12cd34",
        false,
        Some(2),
        "bye",
        3,
        false,
        None,
        1.0,
        CTRL_C,
        250,
    );
    let normalized = regex::Regex::new(r"Chunk ID: [0-9a-f]{6}")
        .unwrap()
        .replace(&stopped_text, "Chunk ID: <chunk>")
        .to_string();
    assert_eq!(normalized, render["exited"]["model_text"]);
    assert_eq!(
        stopped_details, render["exited"]["details"],
        "exited details"
    );
    let (tty_text, tty_details) = render_result_with_tty(
        "ab12cd34",
        true,
        None,
        "hello output",
        12,
        false,
        None,
        0.123456,
        "",
        5000,
        true,
    );
    let normalized = regex::Regex::new(r"Chunk ID: [0-9a-f]{6}")
        .unwrap()
        .replace(&tty_text, "Chunk ID: <chunk>")
        .to_string();
    assert_eq!(normalized, render["running_tty"]["model_text"]);
    assert_eq!(tty_details, render["running_tty"]["details"], "tty details");
}

#[test]
fn process_group_rules_match_the_source() {
    let data = fixture();
    let process = &data["process"];
    assert_eq!(
        process["pass_secret_env_flag"].as_str().unwrap(),
        PASS_SECRET_ENV_FLAG
    );
    for case in process["newlines"].as_array().unwrap() {
        let input: Vec<u8> = case["input"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_u64().unwrap() as u8)
            .collect();
        let expected: Vec<u8> = case["expected"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_u64().unwrap() as u8)
            .collect();
        assert_eq!(normalize_windows_input(&input), expected);
    }
    for case in process["line_endings"].as_array().unwrap() {
        assert_eq!(
            normalize_line_endings(case["input"].as_str().unwrap()),
            case["expected"].as_str().unwrap()
        );
    }
    for case in process["containments"].as_array().unwrap() {
        let kind = case["kind"].as_str().unwrap();
        let limits = case["limits"].as_object().and_then(|map| {
            Some(JobLimits {
                active_process_limit: map.get("active_process_limit")?.as_u64()? as u32,
                job_memory_limit_mb: map.get("job_memory_limit_mb")?.as_u64()?,
            })
        });
        let actual = containment_value(
            kind,
            limits.as_ref(),
            case["disabled_by_caller"].as_bool().unwrap(),
        );
        assert_eq!(actual, case["expected"], "{kind}");
    }
    for case in process["secrets"].as_array().unwrap() {
        assert_eq!(
            is_secret_env_name(case["name"].as_str().unwrap()),
            case["expected"].as_bool().unwrap(),
            "{}",
            case["name"]
        );
    }
}

fn background_env(directory: &TempDir, task_id: &str) -> (ToolEnv, Arc<BackgroundTasks>) {
    let workspace = directory.path().join("workspace");
    std::fs::create_dir_all(&workspace).unwrap();
    let mut env = ToolEnv::new(
        Some(&workspace.to_string_lossy()),
        PermissionMode::AutoApprove,
    );
    env.task_id = task_id.to_string();
    env.session_id = "session-bg-test".to_string();
    env.scratch_dir = Some(directory.path().join("output"));
    let ledger = Arc::new(BackgroundTasks::new(task_id));
    env.background = Some(ledger.clone());
    (env, ledger)
}

fn wait_for<F: FnMut() -> bool>(mut check: F, label: &str) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if check() {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("timed out waiting for {label}");
}

#[test]
fn background_command_reads_and_writes_through_write_stdin() {
    let directory = TempDir::new().unwrap();
    let task_id = format!("task-bg-{}", uuid::Uuid::new_v4());
    let (env, ledger) = background_env(&directory, &task_id);
    #[cfg(windows)]
    let script = r#"$l = [Console]::In.ReadLine(); Write-Output ("got:" + $l)"#;
    #[cfg(not(windows))]
    let script = r#"read line; echo "got:$line""#;
    let started = exec_command::execute(
        &env,
        &json!({"command": script, "run_in_background": true, "description": "echo a line"}),
    );
    let details = &started.details;
    assert_eq!(started.event_category.as_deref(), Some("exec"));
    assert_eq!(started.event_title, "exec_command : echo a line");
    assert_eq!(details["success"], true, "{details}");
    assert_eq!(details["background"], true);
    let session_id = details["session_id"]
        .as_str()
        .expect("session_id")
        .to_string();
    assert_eq!(session_id.len(), 8);
    assert_eq!(ledger.pending(), 1);
    let log_path = details["persistedOutputPath"].as_str().unwrap().to_string();
    assert!(log_path.ends_with(".log"));
    assert!(details["pidFile"].as_str().unwrap().ends_with(".pid.json"));

    let wrote = write_stdin::execute(
        &env,
        &json!({"session_id": session_id, "chars": "hello\n", "yield_time_ms": 5000}),
    );
    assert_eq!(wrote.details["success"], true, "{}", wrote.details);
    let mut combined = wrote.details["output"].as_str().unwrap_or("").to_string();
    let mut running = wrote.details["running"].as_bool().unwrap_or(true);
    let deadline = Instant::now() + Duration::from_secs(5);
    while running && Instant::now() < deadline {
        let polled = write_stdin::execute(
            &env,
            &json!({"session_id": session_id, "chars": "", "yield_time_ms": 5000}),
        );
        assert_eq!(polled.details["success"], true);
        combined.push_str(polled.details["output"].as_str().unwrap_or(""));
        running = polled.details["running"].as_bool().unwrap_or(false);
        if !running {
            assert_eq!(polled.details["exit_code"], 0);
        }
    }
    assert!(!running, "command did not exit");
    assert!(combined.contains("got:hello"), "output was {combined:?}");
    assert!(write_stdin::execute(
        &env,
        &json!({"session_id": "ffffffff", "chars": ""}),
    )
    .details["reason"]
        .as_str()
        .is_some_and(|reason| reason == "unknown_session"));
    assert!(!process_sessions::stop(&session_id));
}

#[test]
fn finished_background_commands_become_a_task_notification() {
    let directory = TempDir::new().unwrap();
    let task_id = format!("task-notify-{}", uuid::Uuid::new_v4());
    let (env, ledger) = background_env(&directory, &task_id);
    let started = exec_command::execute(
        &env,
        &json!({"command": "Write-Output done; exit 3", "run_in_background": true}),
    );
    let session_id = started.details["session_id"].as_str().unwrap().to_string();
    wait_for(
        || {
            process_sessions::get(&session_id, Some(&task_id), None)
                .is_some_and(|session| !session.running())
        },
        "background command exit",
    );
    let sink = Arc::new(VecSink::new());
    let emitter = EventEmitter::new(
        Some(task_id.clone()),
        Some(sink.clone() as Arc<dyn EventSink>),
    );
    let mut messages = vec![json!({"role": "user", "content": "hi"})];
    let count = inject_background_results(&mut messages, Some(ledger.as_ref()), &emitter, 2);
    assert_eq!(count, 1);
    let content = messages[1]["content"].as_str().unwrap();
    assert!(content.starts_with("<task_notification>"));
    assert!(content.contains("exit code 3"), "{content}");
    assert!(content.contains("done"), "{content}");
    let events = sink.snapshot();
    let event = events
        .iter()
        .find(|event| event.title == "Background command finished")
        .expect("background event");
    assert_eq!(event.category, "debug");
    let data: Value = serde_json::from_str(&event.data).unwrap();
    assert_eq!(data["step"], 2);
    assert_eq!(data["count"], 1);
    assert_eq!(data["commands"][0]["session_id"], json!(session_id));
    assert_eq!(data["commands"][0]["exit_code"], 3);
    assert_eq!(
        inject_background_results(&mut messages, Some(ledger.as_ref()), &emitter, 3),
        0
    );
}

#[test]
fn write_stdin_rejects_foreign_sessions_and_bad_arguments() {
    let directory = TempDir::new().unwrap();
    let task_id = format!("task-owner-{}", uuid::Uuid::new_v4());
    let (env, _ledger) = background_env(&directory, &task_id);
    let started = exec_command::execute(
        &env,
        &json!({"command": "Write-Output hold", "run_in_background": true}),
    );
    let session_id = started.details["session_id"].as_str().unwrap().to_string();
    let foreign = write_stdin::execute(&env, &json!({"session_id": session_id, "chars": ""}));
    // Same task and workspace is allowed; change the task in a second env.
    assert_eq!(foreign.details["success"], true, "{}", foreign.details);
    let mut other = ToolEnv::new(
        env.access.workspace.as_deref().and_then(|p| p.to_str()),
        PermissionMode::AutoApprove,
    );
    other.task_id = format!("{task_id}-other");
    other.scratch_dir = env.scratch_dir.clone();
    let denied = write_stdin::execute(&other, &json!({"session_id": session_id, "chars": ""}));
    assert_eq!(denied.details["success"], false);
    assert_eq!(denied.details["reason"], "unknown_session");
    assert_eq!(denied.event_title, "write_stdin rejected");
    for arguments in [
        json!({"session_id": ""}),
        json!({"session_id": 7}),
        json!({"session_id": session_id, "chars": 5}),
        json!({"session_id": session_id, "yield_time_ms": true}),
        json!({"session_id": session_id, "max_output_tokens": 0}),
    ] {
        let outcome = write_stdin::execute(&env, &arguments);
        assert_eq!(outcome.details["success"], false, "{arguments}");
    }
    process_sessions::stop_task(&task_id);
}

#[test]
fn a_task_may_hold_at_most_eight_background_sessions() {
    let directory = TempDir::new().unwrap();
    let task_id = format!("task-limit-{}", uuid::Uuid::new_v4());
    let (env, _ledger) = background_env(&directory, &task_id);
    #[cfg(windows)]
    let sleep = "Start-Sleep -Milliseconds 1500";
    #[cfg(not(windows))]
    let sleep = "sleep 1.5";
    let mut sessions = Vec::new();
    for index in 0..8 {
        let outcome = exec_command::execute(
            &env,
            &json!({"command": sleep, "run_in_background": true, "description": format!("hold {index}")}),
        );
        assert_eq!(outcome.details["success"], true, "{}", outcome.details);
        sessions.push(outcome.details["session_id"].as_str().unwrap().to_string());
    }
    let refused =
        exec_command::execute(&env, &json!({"command": sleep, "run_in_background": true}));
    assert_eq!(refused.details["success"], false);
    assert_eq!(refused.details["reason"], "too_many_sessions");
    assert_eq!(refused.details["limit"], 8);
    assert_eq!(process_sessions::stop_task(&task_id), 8);
    assert!(process_sessions::for_task(&task_id).is_empty());
}

#[test]
fn another_tasks_start_does_not_sweep_a_finished_session_before_its_poll() {
    let directory = TempDir::new().unwrap();
    let task_a = format!("task-keep-a-{}", uuid::Uuid::new_v4());
    let task_b = format!("task-keep-b-{}", uuid::Uuid::new_v4());
    let (env_a, _ledger_a) = background_env(&directory, &task_a);
    let (env_b, _ledger_b) = background_env(&directory, &task_b);
    #[cfg(windows)]
    let quick = "Write-Output done; exit 0";
    #[cfg(not(windows))]
    let quick = "echo done; exit 0";
    let started = exec_command::execute(
        &env_a,
        &json!({"command": quick, "run_in_background": true}),
    );
    let session_a = started.details["session_id"].as_str().unwrap().to_string();
    wait_for(
        || {
            process_sessions::get(&session_a, Some(&task_a), None)
                .is_some_and(|session| !session.running())
        },
        "task A session exit",
    );

    #[cfg(windows)]
    let hold = "Start-Sleep -Milliseconds 1500";
    #[cfg(not(windows))]
    let hold = "sleep 1.5";
    let started_b =
        exec_command::execute(&env_b, &json!({"command": hold, "run_in_background": true}));
    let session_b = started_b.details["session_id"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        process_sessions::get(&session_a, Some(&task_a), None).is_some(),
        "task B's registration swept task A's finished session"
    );

    let polled = write_stdin::execute(
        &env_a,
        &json!({"session_id": session_a, "chars": "", "yield_time_ms": 100}),
    );
    assert_eq!(polled.details["success"], true, "{}", polled.details);
    assert_eq!(polled.details["running"], false, "{}", polled.details);
    assert!(
        polled.details["output"]
            .as_str()
            .unwrap_or("")
            .contains("done"),
        "{}",
        polled.details
    );
    process_sessions::stop_task(&task_b);
    assert!(process_sessions::get(&session_b, Some(&task_b), None).is_none());
}
