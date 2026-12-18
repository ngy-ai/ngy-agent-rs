//! Live ConPTY / pty and process-tree tests: a terminal really sees a TTY,
//! foreground timeouts and task stops terminate the tree, background terminals
//! pump into their log and answer `write_stdin`, and a refused start does not
//! leak sessions.

use std::collections::HashMap;
use std::fs;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use agent_rs::tools::process_sessions;
use agent_rs::tools::pty::{PtyProcess, PtySink};
use agent_rs::tools::write_stdin::CTRL_C;
use agent_rs::tools::{PermissionMode, ToolEnv, exec_command, write_stdin};
use serde_json::{Value, json};
use tempfile::TempDir;

fn tool_env(directory: &TempDir, task_id: &str) -> ToolEnv {
    let workspace = directory.path().join("workspace");
    fs::create_dir_all(&workspace).expect("workspace");
    let mut env = ToolEnv::new(
        Some(&workspace.to_string_lossy()),
        PermissionMode::AutoApprove,
    );
    env.task_id = task_id.to_string();
    env.session_id = format!("session-{task_id}");
    env.scratch_dir = Some(directory.path().join("output"));
    env
}

fn wait_until<F: FnMut() -> bool>(mut check: F, label: &str, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if check() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = label;
    false
}

#[test]
fn empty_argv_is_refused_before_touching_the_os() {
    let directory = TempDir::new().unwrap();
    let error = match PtyProcess::spawn(&[], directory.path(), &HashMap::new(), PtySink::memory()) {
        Ok(_) => panic!("empty argv must not start a terminal"),
        Err(error) => error,
    };
    assert_eq!(error.reason, "tty_spawn_failed");
    assert!(error.message.contains("could not be attached"));
}

#[test]
fn containment_and_foreground_tty_are_real() {
    let directory = TempDir::new().unwrap();
    let task_id = format!("tty-fg-{}", uuid::Uuid::new_v4());
    let env = tool_env(&directory, &task_id);

    #[cfg(windows)]
    let pipe_command = "Write-Output 'pipe'; [Console]::IsOutputRedirected";
    #[cfg(not(windows))]
    let pipe_command = "echo pipe; if [ -t 1 ]; then echo terminal; else echo redirected; fi";
    let pipe = exec_command::execute(&env, &json!({ "command": pipe_command }));
    assert_eq!(pipe.details["success"], true, "{}", pipe.details);
    assert_eq!(pipe.details["tty"], false);
    let containment = &pipe.details["containment"];
    if cfg!(windows) {
        assert_eq!(containment["process_tree"], "job-object", "{containment}");
        assert_eq!(containment["resource_limits"]["active_process_limit"], 64);
        assert_eq!(containment["resource_limits"]["job_memory_limit_mb"], 2048);
    } else {
        assert_eq!(
            containment["process_tree"], "process-group",
            "{containment}"
        );
        assert!(containment["resource_limits"].is_null());
    }
    assert_eq!(containment["integrity_level"], "unchanged");
    assert!(
        pipe.details["stdout"]
            .as_str()
            .unwrap_or("")
            .to_ascii_lowercase()
            .contains("true")
            || pipe.details["stdout"]
                .as_str()
                .unwrap_or("")
                .contains("redirected"),
        "{}",
        pipe.details
    );

    #[cfg(windows)]
    let tty_command = "if ([Console]::IsOutputRedirected) { 'redirected' } else { 'terminal' }; [Console]::Error.WriteLine('trouble'); Write-Output 'visible'";
    #[cfg(not(windows))]
    let tty_command =
        "if [ -t 1 ]; then echo terminal; else echo redirected; fi; echo trouble >&2; echo visible";
    let tty = exec_command::execute(
        &env,
        &json!({ "command": tty_command, "tty": true, "description": "terminal check" }),
    );
    assert_eq!(tty.details["success"], true, "{}", tty.details);
    assert_eq!(tty.details["tty"], true);
    assert_eq!(tty.details["stderr"], "", "{}", tty.details);
    let stdout = tty.details["stdout"].as_str().unwrap_or("");
    assert!(stdout.contains("terminal"), "{stdout:?}");
    assert!(stdout.contains("trouble"), "{stdout:?}");
    assert!(stdout.contains("visible"), "{stdout:?}");
    assert!(!tty.model_text.contains('\r'), "{}", tty.model_text);
    let containment = &tty.details["containment"];
    if cfg!(windows) {
        assert_eq!(containment["process_tree"], "job-object", "{containment}");
        assert_eq!(containment["resource_limits"]["active_process_limit"], 64);
    } else {
        assert_eq!(
            containment["process_tree"], "process-group",
            "{containment}"
        );
    }
}

#[test]
fn foreground_tty_honors_exit_code_timeout_and_stop() {
    let directory = TempDir::new().unwrap();
    let task_id = format!("tty-exit-{}", uuid::Uuid::new_v4());
    let mut env = tool_env(&directory, &task_id);

    let exited = exec_command::execute(&env, &json!({ "command": "exit 2", "tty": true }));
    assert_eq!(exited.details["success"], true, "{}", exited.details);
    assert_eq!(exited.details["exit_code"], 2, "{}", exited.details);
    assert_eq!(exited.details["tty"], true);

    #[cfg(windows)]
    let sleep_30 = "Start-Sleep -Seconds 30";
    #[cfg(not(windows))]
    let sleep_30 = "sleep 30";
    let started = Instant::now();
    let timed_out = exec_command::execute(
        &env,
        &json!({ "command": sleep_30, "tty": true, "timeout": 1500 }),
    );
    assert_eq!(
        timed_out.details["interrupted"], true,
        "{}",
        timed_out.details
    );
    assert_eq!(timed_out.details["interrupted_by"], "timeout");
    assert_eq!(timed_out.details["tty"], true);
    assert!(started.elapsed() < Duration::from_secs(15));

    #[cfg(windows)]
    let sleep_60 = "Start-Sleep -Seconds 60";
    #[cfg(not(windows))]
    let sleep_60 = "sleep 60";
    let stop = Arc::new(AtomicBool::new(false));
    env.should_stop = Some(stop.clone());
    let stopper = stop.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(900));
        stopper.store(true, Ordering::SeqCst);
    });
    let started = Instant::now();
    let stopped = exec_command::execute(
        &env,
        &json!({ "command": sleep_60, "tty": true, "timeout": 60000 }),
    );
    assert_eq!(stopped.details["interrupted"], true, "{}", stopped.details);
    assert_eq!(stopped.details["interrupted_by"], "task_stop");
    assert!(started.elapsed() < Duration::from_secs(15));
}

#[test]
fn background_tty_pumps_into_log_and_answers_write_stdin() {
    let directory = TempDir::new().unwrap();
    let task_id = format!("tty-bg-{}", uuid::Uuid::new_v4());
    let env = tool_env(&directory, &task_id);
    #[cfg(windows)]
    let script = "$l = [Console]::In.ReadLine(); Write-Output ('echo:' + $l); Start-Sleep -Milliseconds 150; exit 0";
    #[cfg(not(windows))]
    let script = "read line; echo \"echo:$line\"; sleep 0.15; exit 0";

    let started = exec_command::execute(
        &env,
        &json!({
            "command": script,
            "run_in_background": true,
            "tty": true,
            "description": "echo one line on a terminal"
        }),
    );
    assert_eq!(started.details["success"], true, "{}", started.details);
    assert_eq!(started.details["background"], true);
    assert_eq!(started.details["tty"], true);
    assert!(
        started
            .model_text
            .contains("Started in the background on a pseudo terminal"),
        "{}",
        started.model_text
    );
    let session_id = started.details["session_id"]
        .as_str()
        .expect("session_id")
        .to_string();
    let log_path = started.details["persistedOutputPath"]
        .as_str()
        .expect("log path")
        .to_string();
    let pid_file: Value = serde_json::from_str(
        &fs::read_to_string(started.details["pidFile"].as_str().unwrap()).unwrap(),
    )
    .unwrap();
    assert_eq!(pid_file["tty"], true);
    if cfg!(windows) {
        assert_eq!(pid_file["kind"], "windows-job");
        assert_eq!(started.details["containment"]["process_tree"], "job-object");
        assert!(
            started.details["containment"]["resource_limits"].is_object(),
            "{}",
            started.details
        );
    }

    let wrote = write_stdin::execute(
        &env,
        &json!({ "session_id": session_id, "chars": "hello\n", "yield_time_ms": 8000 }),
    );
    assert_eq!(wrote.details["success"], true, "{}", wrote.details);
    assert_eq!(wrote.details["tty"], true);
    let mut combined = wrote.details["output"].as_str().unwrap_or("").to_string();
    let mut running = wrote.details["running"].as_bool().unwrap_or(true);
    let deadline = Instant::now() + Duration::from_secs(8);
    while running && Instant::now() < deadline {
        let polled = write_stdin::execute(
            &env,
            &json!({ "session_id": session_id, "chars": "", "yield_time_ms": 5000 }),
        );
        assert_eq!(polled.details["success"], true, "{}", polled.details);
        combined.push_str(polled.details["output"].as_str().unwrap_or(""));
        running = polled.details["running"].as_bool().unwrap_or(false);
        if !running {
            assert_eq!(polled.details["exit_code"], 0, "{}", polled.details);
        }
    }
    assert!(
        !running,
        "terminal command did not exit; output {combined:?}"
    );
    assert!(combined.contains("echo:hello"), "output was {combined:?}");
    let log = fs::read_to_string(&log_path).unwrap_or_default();
    assert!(log.contains("echo:hello"), "log was {log:?}");
    let again = write_stdin::execute(&env, &json!({ "session_id": session_id, "chars": "" }));
    assert_eq!(again.details["reason"], "unknown_session");
}

#[test]
fn tty_ctrl_c_and_task_stop_remove_sessions() {
    let directory = TempDir::new().unwrap();
    let task_id = format!("tty-stop-{}", uuid::Uuid::new_v4());
    let env = tool_env(&directory, &task_id);
    #[cfg(windows)]
    let sleep_60 = "Start-Sleep -Seconds 60";
    #[cfg(not(windows))]
    let sleep_60 = "sleep 60";

    let started = exec_command::execute(
        &env,
        &json!({ "command": sleep_60, "run_in_background": true, "tty": true }),
    );
    assert_eq!(started.details["success"], true, "{}", started.details);
    let session_id = started.details["session_id"].as_str().unwrap().to_string();
    let interrupted = write_stdin::execute(
        &env,
        &json!({ "session_id": session_id, "chars": CTRL_C, "yield_time_ms": 5000 }),
    );
    assert_eq!(
        interrupted.details["success"], true,
        "{}",
        interrupted.details
    );
    assert_eq!(interrupted.details["interrupted"], true);
    assert_eq!(
        interrupted.details["running"], false,
        "{}",
        interrupted.details
    );
    assert!(interrupted.details["exit_code"].is_number());
    assert!(process_sessions::get(&session_id, None, None).is_none());

    let second = exec_command::execute(
        &env,
        &json!({ "command": sleep_60, "run_in_background": true, "tty": true }),
    );
    let second_id = second.details["session_id"].as_str().unwrap().to_string();
    assert_eq!(process_sessions::stop_task(&task_id), 1);
    assert!(process_sessions::get(&second_id, None, None).is_none());
}

#[test]
fn task_stop_terminates_descendants() {
    let directory = TempDir::new().unwrap();
    let task_id = format!("tty-tree-{}", uuid::Uuid::new_v4());
    let env = tool_env(&directory, &task_id);
    let workspace = env.access.workspace.clone().unwrap();
    let started_marker = directory.path().join("child-started.txt");
    let finished_marker = directory.path().join("child-finished.txt");

    #[cfg(windows)]
    let command = {
        let script_path = workspace.join("child.ps1");
        fs::write(
            &script_path,
            format!(
                "Set-Content -LiteralPath '{}' -Value started\nStart-Sleep -Seconds 2\nSet-Content -LiteralPath '{}' -Value done\n",
                started_marker.display(),
                finished_marker.display()
            ),
        )
        .unwrap();
        format!(
            "$p = Start-Process -FilePath 'powershell' -ArgumentList '-NoProfile -File \"{}\"' -PassThru -WindowStyle Hidden; Start-Sleep -Seconds 30",
            script_path.display()
        )
    };
    #[cfg(not(windows))]
    let command = {
        let script_path = workspace.join("child.sh");
        fs::write(
            &script_path,
            format!(
                "#!/bin/sh\ntouch '{}'\nsleep 2\ntouch '{}'\n",
                started_marker.display(),
                finished_marker.display()
            ),
        )
        .unwrap();
        format!("sh '{}' & sleep 30", script_path.display())
    };

    let started = exec_command::execute(
        &env,
        &json!({ "command": command, "run_in_background": true }),
    );
    assert_eq!(started.details["success"], true, "{}", started.details);
    if !wait_until(
        || started_marker.exists(),
        "grandchild marker",
        Duration::from_secs(10),
    ) {
        process_sessions::stop_task(&task_id);
        panic!("the grandchild never started");
    }
    assert_eq!(process_sessions::stop_task(&task_id), 1);
    std::thread::sleep(Duration::from_secs(3));
    assert!(
        !finished_marker.exists(),
        "the grandchild survived the job/process-group termination"
    );
}
