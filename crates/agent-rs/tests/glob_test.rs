//! The `glob` tool's scan bounds and ranking: the first call on a real
//! workspace must not spend its budget inside `.venv`, and the payload must
//! say when a list is incomplete.

use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime};

use agent_rs::tools::{PermissionMode, ToolEnv, ToolOutcome, glob};
use serde_json::{Value, json};

const TRUNCATED_HINT: &str = "Only the newest matches are returned. Use a more specific 'pattern' or a narrower 'path' to see the rest.";

fn env_for(root: &Path) -> ToolEnv {
    ToolEnv::new(
        Some(root.to_str().expect("utf8 workspace")),
        PermissionMode::AutoApprove,
    )
}

fn set_mtime(path: &Path, seconds: u64) {
    let handle = fs::File::options().write(true).open(path).expect("open");
    let stamp = SystemTime::UNIX_EPOCH + Duration::from_secs(seconds);
    handle
        .set_times(fs::FileTimes::new().set_modified(stamp))
        .expect("set mtime");
}

fn payload(outcome: &ToolOutcome) -> Value {
    serde_json::from_str(&outcome.model_text).expect("glob payload")
}

#[test]
fn project_files_rank_before_newer_installed_dependencies() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    fs::create_dir_all(root.join(".venv/Lib/site-packages/torch")).expect("venv");
    fs::create_dir_all(root.join("pkg")).expect("pkg");
    fs::write(root.join("main.py"), "x").expect("main");
    fs::write(root.join("pkg/app.py"), "x").expect("app");
    fs::write(root.join(".venv/Lib/site-packages/torch/hub.py"), "x").expect("hub");
    fs::write(root.join(".venv/Lib/site-packages/torch/fx.py"), "x").expect("fx");
    set_mtime(&root.join("main.py"), 100);
    set_mtime(&root.join("pkg/app.py"), 200);
    set_mtime(&root.join(".venv/Lib/site-packages/torch/fx.py"), 300);
    set_mtime(&root.join(".venv/Lib/site-packages/torch/hub.py"), 400);

    let outcome = glob::execute(&env_for(root), &json!({"pattern": "*.py"}));
    let body = payload(&outcome);
    assert_eq!(
        body["filenames"],
        json!([
            "pkg/app.py",
            "main.py",
            ".venv/Lib/site-packages/torch/hub.py",
            ".venv/Lib/site-packages/torch/fx.py"
        ])
    );
    assert_eq!(body["num_files"], json!(4));
    assert_eq!(body["path"], json!("."));
    assert_eq!(body["truncated"], json!(false));
    assert!(body.get("hint").is_none());
    assert!(body.get("scan_truncated").is_none());
}

#[test]
fn a_file_named_build_is_project_source_not_build_output() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    fs::write(root.join("build"), "script").expect("build script");
    fs::write(root.join("z.py"), "x").expect("z");
    set_mtime(&root.join("build"), 200);
    set_mtime(&root.join("z.py"), 100);

    let outcome = glob::execute(&env_for(root), &json!({"pattern": "*"}));
    let body = payload(&outcome);
    assert_eq!(body["filenames"], json!(["build", "z.py"]));
}

#[test]
fn glob_returns_at_most_one_hundred_paths_and_says_so() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    for index in 0..105 {
        fs::write(root.join(format!("f{index:03}.txt")), "x").expect("file");
    }

    let outcome = glob::execute(&env_for(root), &json!({"pattern": "*.txt"}));
    let body = payload(&outcome);
    assert_eq!(body["num_files"], json!(100));
    assert_eq!(body["filenames"].as_array().expect("filenames").len(), 100);
    assert_eq!(body["truncated"], json!(true));
    assert_eq!(body["hint"], json!(TRUNCATED_HINT));
    assert!(body.get("scan_truncated").is_none());
}
