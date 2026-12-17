//! Runtime enforcement of the policy tables and the global file-access policy.
//!
//! The management pages edit SQLite rows; these tests check that a running tool
//! call actually consumes them: the hard deny-list runs before the permission gate
//! and fails closed, a remembered approval skips the ask dialog for its exact
//! target, and the file tools apply the global deny/allow lists (including to
//! `glob` / `grep` results).

use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};

use agent_rs::events::{EventEmitter, VecSink};
use agent_rs::file_access::display_absolute;
use agent_rs::tools::{PermissionMode, ToolEnv, ToolRegistry};
use dao_rs::{FileAccessConfig, Store};
use policy_rs::deny::{DenyArgumentDraft, DenyRuleDraft, build_rule};
use serde_json::{Map, Value, json};

const SETTINGS_SCHEMA: &str = "CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL,
                            updated_at TEXT NOT NULL);";

fn store() -> Arc<Mutex<Store>> {
    let store = Store::from_dump(SETTINGS_SCHEMA).expect("settings schema");
    store.ensure_policy_tables().expect("policy tables");
    Arc::new(Mutex::new(store))
}

fn make_registry(
    store: &Arc<Mutex<Store>>,
    base: &Path,
    mode: PermissionMode,
    policy: FileAccessConfig,
    tools: &[&str],
) -> ToolRegistry {
    let mut env = ToolEnv::new(Some(base.to_str().expect("utf8 path")), mode);
    env.store = Some(store.clone());
    env.access.set_policy(policy);
    ToolRegistry::new(
        Arc::new(env),
        tools.iter().map(|name| name.to_string()).collect(),
    )
}

fn args(value: Value) -> Map<String, Value> {
    value.as_object().cloned().expect("object arguments")
}

#[test]
fn deny_list_blocks_before_permission_and_even_under_auto_approve() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = store();
    let rule = build_rule(&DenyRuleDraft {
        id: "no-blocked".to_string(),
        tool: "write_file".to_string(),
        tool_match: "fixed".to_string(),
        args: vec![DenyArgumentDraft {
            field: "file_path".to_string(),
            match_kind: "fixed".to_string(),
            value: "blocked.txt".to_string(),
        }],
        reason: "No writes to this name.".to_string(),
    })
    .expect("valid rule");
    store
        .lock()
        .expect("store")
        .add_deny_rule(&rule)
        .expect("insert deny rule");

    let registry = make_registry(
        &store,
        dir.path(),
        PermissionMode::AutoApprove,
        FileAccessConfig::default(),
        &["write_file"],
    );
    let outcome = registry
        .execute_tool(
            "write_file",
            &args(json!({"file_path": "blocked.txt", "content": "x"})),
            &EventEmitter::disabled(),
        )
        .expect("tool call");
    assert_eq!(outcome.details["reason"], "denylist");
    assert_eq!(outcome.details["rule"], "no-blocked");
    assert_eq!(outcome.details["matched_fields"], json!(["file_path"]));
    assert_eq!(outcome.details["allowed"], false);
    assert!(
        outcome
            .model_text
            .contains("Tool call blocked: write_file matches deny rule 'no-blocked'.")
    );
    assert!(!dir.path().join("blocked.txt").exists());
}

#[test]
fn remembered_approval_skips_ask_for_the_exact_target_only() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = store();
    let env = ToolEnv::new(dir.path().to_str(), PermissionMode::Ask);
    let (target_path, _) = env
        .access
        .resolve_write_path("allowed.txt")
        .expect("resolve target");
    let target = display_absolute(&target_path);
    store
        .lock()
        .expect("store")
        .add_permission_rule("write_file", &target)
        .expect("remember approval");

    let sink = Arc::new(VecSink::new());
    let emitter = EventEmitter::new(Some("task-1".to_string()), Some(sink.clone()));
    let registry = make_registry(
        &store,
        dir.path(),
        PermissionMode::Ask,
        FileAccessConfig::default(),
        &["write_file"],
    );
    let allowed = registry
        .execute_tool(
            "write_file",
            &args(json!({"file_path": "allowed.txt", "content": "ok"})),
            &emitter,
        )
        .expect("tool call");
    assert!(!allowed.model_text.contains("Permission denied"));
    assert!(dir.path().join("allowed.txt").exists());

    let events = sink.snapshot();
    let decision = events
        .iter()
        .find(|event| event.category == "permission_decision")
        .expect("permission decision event");
    let data: Value = serde_json::from_str(&decision.data).expect("event data");
    assert_eq!(data["allowed"], true);
    assert_eq!(data["reason"], "persistent_rule");
    assert_eq!(data["scope"], "always");
    assert_eq!(data["target"], target);

    // A different target still reaches the ask path (and times out while the window
    // has no confirmation dialog yet).
    let other = registry
        .execute_tool(
            "write_file",
            &args(json!({"file_path": "other.txt", "content": "x"})),
            &EventEmitter::disabled(),
        )
        .expect("tool call");
    assert_eq!(other.details["reason"], "timeout");
    assert!(!dir.path().join("other.txt").exists());

    // Deny-all is checked before the remembered approval, as in the source.
    let denied_registry = make_registry(
        &store,
        dir.path(),
        PermissionMode::DenyAll,
        FileAccessConfig::default(),
        &["write_file"],
    );
    let denied = denied_registry
        .execute_tool(
            "write_file",
            &args(json!({"file_path": "allowed.txt", "content": "again"})),
            &EventEmitter::disabled(),
        )
        .expect("tool call");
    assert_eq!(denied.details["reason"], "deny_all");
}

#[test]
fn sensitive_reads_need_a_remembered_approval_in_ask_mode() {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::write(dir.path().join(".env"), "SECRET=1").expect("write .env");
    let store = store();

    let registry = make_registry(
        &store,
        dir.path(),
        PermissionMode::Ask,
        FileAccessConfig::default(),
        &["read_file"],
    );
    let blocked = registry
        .execute_tool(
            "read_file",
            &args(json!({"file_path": ".env"})),
            &EventEmitter::disabled(),
        )
        .expect("read");
    assert_eq!(blocked.details["reason"], "timeout");
    assert!(!blocked.model_text.contains("SECRET=1"));

    let env = ToolEnv::new(Some(dir.path().to_str().unwrap()), PermissionMode::Ask);
    let (target_path, _) = env.access.resolve_read_path(".env").expect("resolve");
    let target = display_absolute(&target_path);
    store
        .lock()
        .expect("store")
        .add_permission_rule("read_file", &target)
        .expect("allow .env");
    let allowed = registry
        .execute_tool(
            "read_file",
            &args(json!({"file_path": ".env"})),
            &EventEmitter::disabled(),
        )
        .expect("read");
    assert!(allowed.model_text.contains("SECRET=1"));
}

#[test]
fn global_file_policy_blocks_paths_and_hides_them_from_glob_and_grep() {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::create_dir_all(dir.path().join("blocked_dir")).expect("blocked dir");
    fs::write(dir.path().join("secret.txt"), "top secret").expect("secret");
    fs::write(dir.path().join("blocked_dir/inside.txt"), "hidden").expect("inside");
    fs::write(dir.path().join("visible.txt"), "hello world").expect("visible");

    let policy = FileAccessConfig {
        deny_dirs: vec![
            dir.path()
                .join("blocked_dir")
                .to_string_lossy()
                .into_owned(),
        ],
        deny_files: vec![dir.path().join("secret.txt").to_string_lossy().into_owned()],
        allow_dirs: Vec::new(),
    };
    let store = store();
    store
        .lock()
        .expect("store")
        .set_file_access_config(&policy)
        .expect("store policy");
    let loaded = store
        .lock()
        .expect("store")
        .file_access_config()
        .expect("load policy");
    assert_eq!(loaded, policy);

    let registry = make_registry(
        &store,
        dir.path(),
        PermissionMode::AutoApprove,
        loaded,
        &["read_file", "write_file", "glob", "grep"],
    );
    let secret = registry
        .execute_tool(
            "read_file",
            &args(json!({"file_path": "secret.txt"})),
            &EventEmitter::disabled(),
        )
        .expect("read");
    let secret_json: Value = serde_json::from_str(&secret.model_text).expect("json payload");
    assert_eq!(secret_json["reason"], "deny_file");

    let write = registry
        .execute_tool(
            "write_file",
            &args(json!({"file_path": "blocked_dir/new.txt", "content": "x"})),
            &EventEmitter::disabled(),
        )
        .expect("write");
    assert_eq!(write.details["reason"], "deny_dir");
    assert!(!dir.path().join("blocked_dir/new.txt").exists());

    let glob = registry
        .execute_tool(
            "glob",
            &args(json!({"pattern": "*", "path": "."})),
            &EventEmitter::disabled(),
        )
        .expect("glob");
    let glob_json: Value = serde_json::from_str(&glob.model_text).expect("glob payload");
    let names = glob_json["filenames"].as_array().expect("filenames");
    assert!(names.iter().any(|name| name == "visible.txt"));
    assert!(!names.iter().any(|name| name == "secret.txt"));
    assert!(!names.iter().any(|name| name == "blocked_dir/inside.txt"));

    let grep = registry
        .execute_tool(
            "grep",
            &args(json!({"pattern": "top", "path": "."})),
            &EventEmitter::disabled(),
        )
        .expect("grep");
    assert!(!grep.model_text.contains("secret.txt"));

    // A non-empty allow_dirs restricts both reads and writes; deny still wins.
    fs::create_dir_all(dir.path().join("allowed_dir")).expect("allowed dir");
    fs::write(dir.path().join("allowed_dir/ok.txt"), "allowed content").expect("ok");
    let allowed_policy = FileAccessConfig {
        deny_dirs: Vec::new(),
        deny_files: vec![
            dir.path()
                .join("allowed_dir/ok.txt")
                .to_string_lossy()
                .into_owned(),
        ],
        allow_dirs: vec![
            dir.path()
                .join("allowed_dir")
                .to_string_lossy()
                .into_owned(),
        ],
    };
    store
        .lock()
        .expect("store")
        .set_file_access_config(&allowed_policy)
        .expect("store allow policy");
    let registry = make_registry(
        &store,
        dir.path(),
        PermissionMode::AutoApprove,
        allowed_policy,
        &["read_file"],
    );
    let outside = registry
        .execute_tool(
            "read_file",
            &args(json!({"file_path": "visible.txt"})),
            &EventEmitter::disabled(),
        )
        .expect("read outside allow");
    let outside_json: Value = serde_json::from_str(&outside.model_text).expect("json");
    assert_eq!(outside_json["reason"], "outside_allow_dirs");

    let denied = registry
        .execute_tool(
            "read_file",
            &args(json!({"file_path": "allowed_dir/ok.txt"})),
            &EventEmitter::disabled(),
        )
        .expect("read denied file");
    let denied_json: Value = serde_json::from_str(&denied.model_text).expect("json");
    assert_eq!(denied_json["reason"], "deny_file");
}
