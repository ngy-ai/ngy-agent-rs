//! Tool-handler fixture tests: same scenario scripts as the Python fixture,
//! replayed on a temporary workspace, comparing model-facing text, event details
//! and the resulting files on disk.
//!
//! Known deviations (ADR-100) are stripped before comparison: process-containment
//! and shell metadata (`containment`, `shell`, `shell_family`,
//! `withheld_env_vars`) are not generated in this slice.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use agent_rs::file_access::FileAccess;
use agent_rs::tools::{
    PermissionMode, ToolEnv, ToolOutcome, delete_file, edit_file, exec_command, glob, grep,
    read_file, todo_write, write_file,
};
use base64::Engine;
use serde_json::{Map, Value, json};

const TOOLS: &str = include_str!("../fixtures/tools.json");
const IGNORED_KEYS: [&str; 4] = ["containment", "shell", "shell_family", "withheld_env_vars"];

fn parse_json(text: &str) -> Value {
    serde_json::from_str(text).expect("fixture is valid JSON")
}

fn decode_base64(text: &str) -> Vec<u8> {
    let mut out = Vec::new();
    let mut buffer = 0_u32;
    let mut bits = 0_u32;
    for byte in text.bytes() {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' | b'\r' | b'\n' => continue,
            _ => panic!("invalid base64 byte {byte}"),
        };
        buffer = (buffer << 6) | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buffer >> bits) & 0xff) as u8);
        }
    }
    out
}

fn write_files(root: &Path, files: &Value) {
    if let Some(obj) = files.as_object() {
        let mut entries: Vec<(&String, &Value)> = obj.iter().collect();
        entries.sort_by(|left, right| left.0.cmp(right.0));
        for (index, (relative, encoded)) in entries.into_iter().enumerate() {
            let path = root.join(relative);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).expect("create parent");
            }
            let raw = decode_base64(encoded.as_str().unwrap_or(""));
            fs::write(&path, raw).expect("write fixture file");
            let stamp =
                SystemTime::UNIX_EPOCH + Duration::from_secs(1_600_000_000 + index as u64 * 100);
            let handle = fs::File::options()
                .write(true)
                .open(&path)
                .expect("open fixture file");
            let _ = handle.set_times(std::fs::FileTimes::new().set_modified(stamp));
        }
    }
}

fn run_tool(env: &ToolEnv, tool: &str, args: &Value) -> ToolOutcome {
    match tool {
        "read_file" => read_file::execute(env, args),
        "write_file" => write_file::execute(env, args),
        "edit_file" => edit_file::execute(env, args),
        "delete_file" => delete_file::execute(env, args),
        "glob" => glob::execute(env, args),
        "grep" => grep::execute(env, args),
        "todo_write" => todo_write::execute(env, args).unwrap_or_else(|error| ToolOutcome {
            model_text: error.message,
            event_category: None,
            event_title: String::new(),
            details: Value::Null,
            images: Vec::new(),
        }),
        "exec_command" => exec_command::execute(env, args),
        other => panic!("no runner for {other}"),
    }
}

fn normalize(value: &Value, root: &Path) -> Value {
    let parent = root.parent().unwrap_or(root);
    let tokens = [
        (
            root.to_string_lossy().replace('\\', "/"),
            "<ws>".to_string(),
        ),
        (root.to_string_lossy().to_string(), "<ws>".to_string()),
        (
            format!("{}/", parent.to_string_lossy().replace('\\', "/")),
            "<parent>/".to_string(),
        ),
        (
            format!("{}\\", parent.to_string_lossy()),
            "<parent>/".to_string(),
        ),
    ];
    match value {
        Value::Object(map) => {
            let mut out = Map::new();
            for (key, item) in map {
                if IGNORED_KEYS.contains(&key.as_str()) {
                    continue;
                }
                if key == "duration_ms" || key == "first_token_ms" {
                    out.insert(key.clone(), json!(0));
                } else if key == "suggested_encodings" {
                    out.insert(key.clone(), normalize_suggestions(item));
                } else {
                    out.insert(key.clone(), normalize(item, root));
                }
            }
            Value::Object(out)
        }
        Value::Array(items) => {
            Value::Array(items.iter().map(|item| normalize(item, root)).collect())
        }
        Value::String(text) => {
            let mut replaced = text.clone();
            for (needle, token) in &tokens {
                if replaced.contains(needle) {
                    replaced = replaced.replace(needle, token);
                }
            }
            Value::String(replaced)
        }
        other => other.clone(),
    }
}

/// ADR-270: Python's trial decodes use CPython codecs, while Rust uses
/// `encoding_rs` WHATWG mappings whose Big5 / EUC-KR / Shift_JIS accept wider
/// byte ranges. Compare the deterministic BOM entries and the trial codecs both
/// sides agree on; the full contract is pinned by `text_encoding_test`.
fn normalize_suggestions(value: &Value) -> Value {
    let Some(items) = value.as_array() else {
        return value.clone();
    };
    Value::Array(
        items
            .iter()
            .filter(|item| {
                item["source"] == "bom"
                    || matches!(
                        item["encoding"].as_str(),
                        Some("gb18030" | "cp1252" | "iso8859-1")
                    )
            })
            .cloned()
            .collect(),
    )
}

fn temp_workspace() -> PathBuf {
    let base = std::env::temp_dir()
        .join(format!("agent-rs-tools-{}", uuid::Uuid::new_v4()))
        .join("ws");
    fs::create_dir_all(&base).expect("create temp workspace");
    base
}

fn snapshot_tree(root: &Path) -> Value {
    fn walk(root: &Path, directory: &Path, files: &mut Vec<(String, String)>) {
        let mut entries: Vec<_> = fs::read_dir(directory)
            .expect("read directory")
            .map(|entry| entry.expect("directory entry").path())
            .collect();
        entries.sort();
        for path in entries {
            if path.is_dir() {
                walk(root, &path, files);
            } else if path.is_file() {
                let relative = path
                    .strip_prefix(root)
                    .expect("path below root")
                    .to_string_lossy()
                    .replace('\\', "/");
                let bytes = fs::read(&path).expect("read file");
                files.push((
                    relative,
                    base64::engine::general_purpose::STANDARD.encode(bytes),
                ));
            }
        }
    }

    let mut files = Vec::new();
    walk(root, root, &mut files);
    let mut map = Map::new();
    for (path, bytes) in files {
        map.insert(path, Value::String(bytes));
    }
    Value::Object(map)
}

#[test]
fn tool_scenarios_match_the_source() {
    let fixture = parse_json(TOOLS);
    let mut failures = Vec::new();
    for scenario in fixture["scenarios"].as_array().unwrap() {
        let name = scenario["name"].as_str().unwrap();
        let root = temp_workspace();
        write_files(&root, &scenario["initial_files"]);
        let env = ToolEnv {
            access: FileAccess::new(Some(&root.to_string_lossy())),
            ledger: std::sync::Mutex::new(HashMap::new()),
            store: None,
            memories: Arc::new(std::sync::Mutex::new(Vec::new())),
            board_tasks: Arc::new(std::sync::Mutex::new(Vec::new())),
            memory_enabled: true,
            max_tokens: 0,
            provider: String::new(),
            model: String::new(),
            scratch_dir: None,
            skills_root: None,
            prompts: None,
            session_rules: Arc::new(std::sync::Mutex::new(Vec::new())),
            session_id: String::new(),
            task_id: String::new(),
            board_owner: None,
            todo_private: false,
            checkpoint: None,
            background: None,
            should_stop: None,
            permission_mode: PermissionMode::AutoApprove,
        };
        for call in scenario["calls"].as_array().unwrap() {
            let tool = call["tool"].as_str().unwrap();
            let args = &call["args"];
            let expect = &call["answer"];
            let kind = expect["kind"].as_str().unwrap_or("outcome");
            let outcome = run_tool(&env, tool, args);
            let actual = if kind == "payload" {
                serde_json::from_str::<Value>(&outcome.model_text).unwrap_or(Value::Null)
            } else {
                json!({
                    "kind": "outcome",
                    "model_text": outcome.model_text,
                    "category": outcome.event_category,
                    "title": outcome.event_title,
                    "details": outcome.details,
                })
            };
            let actual = normalize(&actual, &root);
            let expect_norm = normalize(expect, &root);
            let mismatch = if kind == "payload" {
                actual != expect_norm["payload"]
            } else {
                actual != expect_norm
            };
            if mismatch {
                failures.push(format!(
                    "{name} {tool} {args}:\n  expect {}\n  actual {}",
                    if kind == "payload" {
                        &expect_norm["payload"]
                    } else {
                        &expect_norm
                    },
                    actual
                ));
            }
        }
        let actual_files = snapshot_tree(&root);
        let expected_files = normalize(&scenario["after_files"], &root);
        if actual_files != expected_files {
            failures.push(format!(
                "{name}: after_files\n  expect {expected_files}\n  actual {actual_files}"
            ));
        }
        let _ = fs::remove_dir_all(&root);
    }
    if !failures.is_empty() {
        panic!(
            "{} tool mismatches:\n{}",
            failures.len(),
            failures.join("\n\n")
        );
    }
}
