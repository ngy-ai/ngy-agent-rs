//! Deterministic `cua-driver` stand-in used by the computer-tool integration
//! tests. It reads one JSON request from stdin, answers like the real driver
//! for the observation tools, echoes control requests, and supports a few
//! failure modes through the `fixture_mode` field.

use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};

fn main() {
    let tool = std::env::args().nth(1).unwrap_or_default();
    let mut input = String::new();
    let _ = std::io::stdin().read_to_string(&mut input);
    let request: Value = serde_json::from_str(input.trim()).unwrap_or(Value::Null);

    if let Ok(log_path) = std::env::var("CUA_FIXTURE_LOG") {
        if !log_path.trim().is_empty() {
            if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&log_path) {
                let line = json!({"tool": tool, "request": request}).to_string();
                let _ = writeln!(file, "{line}");
            }
        }
    }

    let mode = request
        .get("fixture_mode")
        .and_then(Value::as_str)
        .unwrap_or("");
    match mode {
        "sleep" => {
            thread::sleep(Duration::from_secs(5));
            print_json(&json!({"ok": true}));
            return;
        }
        "plain" => {
            println!("driver says hello");
            return;
        }
        "logline" => {
            println!("starting driver");
            print_json(&json!({"ok": true, "mode": "logline"}));
            return;
        }
        "fail" => {
            print_json(&json!({
                "ok": false,
                "error": {"code": "background_unavailable", "message": "target is occluded"},
            }));
            std::process::exit(3);
        }
        "failure_payload" => {
            print_json(&json!({
                "ok": false,
                "error": {"code": "stale_element_token", "message": "token expired"},
            }));
            return;
        }
        "crash" => {
            eprintln!("panic: no daemon");
            std::process::exit(9);
        }
        _ => {}
    }

    let screenshot = request
        .get("screenshot_out_file")
        .and_then(Value::as_str)
        .map(str::to_string);
    if let Some(path) = &screenshot {
        let _ = std::fs::write(path, b"\x89PNG\r\n\x1a\nfake");
    }

    let answer = match tool.as_str() {
        "list_apps" => json!({
            "ok": true,
            "apps": [
                {"pid": 111, "name": "notepad", "title": "Untitled - Notepad"},
                {"pid": 222, "name": "calc", "title": "Calculator"},
            ],
        }),
        "list_windows" => json!({
            "ok": true,
            "windows": [{"pid": request.get("pid").cloned().unwrap_or(Value::Null), "window_id": 2}],
        }),
        "get_window_state" => json!({
            "ok": true,
            "app": {"name": "Notepad"},
            "tree": [
                {
                    "role": "Window",
                    "title": "Untitled - Notepad",
                    "children": [
                        {"role": "Button", "name": "Save", "element_token": "e1"},
                        {"role": "Edit", "name": "Text editor", "value": "hello", "element_token": "e2"},
                    ],
                }
            ],
        }),
        "get_desktop_state" => json!({"ok": true}),
        "get_browser_state" => json!({
            "ok": true,
            "tree": [{"role": "Document", "name": "Example"}],
        }),
        _ => json!({"ok": true, "received": request}),
    };
    print_json(&answer);
}

fn print_json(value: &Value) {
    println!(
        "{}",
        serde_json::to_string(value).expect("encode fixture reply")
    );
    let _ = std::io::stdout().flush();
}
