//! One-time legacy policy import (ADR-308): only databases that predate the
//! SQLite policy tables (ADR-205 / ADR-209) read `data/*.json`; databases
//! created after ADR-263 keep the frozen files out.

use std::path::Path;

use rusqlite::Connection;

use crate::Store;
use crate::legacy_policy_import::{
    FILE_ACCESS_IMPORT_KEY, LegacyPolicyImportPlan, POLICY_IMPORT_KEY, legacy_policy_paths,
};
use crate::policies::FILE_ACCESS_CONFIG_KEY;

const OLD_SCHEMA: &str = "
    CREATE TABLE tasks (
        task_id TEXT PRIMARY KEY,
        query TEXT NOT NULL,
        provider TEXT NOT NULL,
        status TEXT NOT NULL,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL
    );
    CREATE TABLE settings (
        key TEXT PRIMARY KEY,
        value TEXT NOT NULL,
        updated_at TEXT NOT NULL
    );
";

const PERMISSION_RULES: &str = r#"{
  "rules": [
    {"tool": "exec_command", "target": "ls -la", "kind": "exec", "created_at": "2026-01-01T00:00:00+00:00"},
    {"tool": "write_file", "target": "E:/example/out.txt", "kind": "write", "created_at": "2026-01-02T00:00:00+00:00"},
    {"tool": "exec_command", "target": "ls -la", "kind": "exec", "created_at": "2026-01-03T00:00:00+00:00"}
  ]
}"#;

const TOOL_DENYLIST: &str = r#"{
  "rules": [
    {"id": "no-rm-root", "tool": "exec_command",
     "args": [{"field": "command", "match": "fixed", "value": "rm -rf /"}],
     "reason": "Never."},
    {"id": "broken", "tool": {"match": "regex", "pattern": "("}},
    {"id": "no-rm-root", "tool": "exec_command",
     "args": [{"field": "command", "match": "fixed", "value": "rm -rf /"}],
     "reason": "duplicate id is ignored"},
    {"id": "no-computer", "tool": {"match": "regex", "pattern": "^computer_"},
     "args": [{"field": "x", "match": "regex", "pattern": "a.*b"}]}
  ]
}"#;

const FILE_ACCESS: &str = r#"{
  "deny_dirs": [" /blocked ", ""],
  "deny_files": ["/secret.txt"],
  "allow_dirs": ["/allowed"]
}"#;

fn old_database(root: &Path) -> Store {
    let path = root.join("monitor_tasks.db");
    let connection = Connection::open(&path).expect("create old database");
    connection.execute_batch(OLD_SCHEMA).expect("old schema");
    drop(connection);
    Store::open(&path).expect("open old database")
}

fn write_legacy_files(root: &Path, permission: &str, deny: &str, file_access: &str) {
    let data = root.join("data");
    std::fs::create_dir_all(&data).expect("data dir");
    std::fs::write(data.join("permission_rules.json"), permission).expect("permission rules");
    std::fs::write(data.join("tool_denylist.json"), deny).expect("deny list");
    std::fs::write(data.join("file_access.json"), file_access).expect("file access");
}

fn no_env(_: &str) -> Option<String> {
    None
}

#[test]
fn pre_adr205_database_imports_all_three_files_once() {
    let directory = tempfile::tempdir().expect("temp dir");
    let root = directory.path();
    write_legacy_files(root, PERMISSION_RULES, TOOL_DENYLIST, FILE_ACCESS);
    let store = old_database(root);

    let plan = store
        .legacy_policy_import_plan()
        .expect("plan")
        .expect("old database needs the import");
    assert_eq!(
        plan,
        LegacyPolicyImportPlan {
            policies: true,
            file_access: true,
        }
    );
    store.init_schema().expect("init schema");
    store
        .import_legacy_policies_with(root, plan, no_env)
        .expect("import");

    let permissions = store.list_permission_rules().expect("permission rules");
    let pairs: Vec<(&str, &str, &str, &str)> = permissions
        .iter()
        .map(|rule| {
            (
                rule.tool.as_str(),
                rule.target.as_str(),
                rule.kind.as_str(),
                rule.created_at.as_str(),
            )
        })
        .collect();
    assert_eq!(
        pairs,
        vec![
            (
                "exec_command",
                "ls -la",
                "exec",
                "2026-01-01T00:00:00+00:00"
            ),
            (
                "write_file",
                "E:/example/out.txt",
                "write",
                "2026-01-02T00:00:00+00:00"
            ),
        ],
        "duplicates keep the first row; file order is preserved"
    );

    let (deny, problems) = store.list_deny_rules().expect("deny rules");
    assert!(problems.is_empty(), "problems: {problems:?}");
    let ids: Vec<&str> = deny.iter().map(|rule| rule.id.as_str()).collect();
    assert_eq!(ids, vec!["no-rm-root", "no-computer"]);
    assert_eq!(deny[0].reason, "Never.");
    assert_eq!(deny[0].args.len(), 1);
    assert_eq!(deny[0].args[0].field, "command");
    assert_eq!(deny[1].args[0].field, "x");

    let config = store.file_access_config().expect("file access");
    assert_eq!(config.deny_dirs, vec!["/blocked".to_string()]);
    assert_eq!(config.deny_files, vec!["/secret.txt".to_string()]);
    assert_eq!(config.allow_dirs, vec!["/allowed".to_string()]);

    assert!(store.setting(POLICY_IMPORT_KEY).expect("marker").is_some());
    assert!(
        store
            .setting(FILE_ACCESS_IMPORT_KEY)
            .expect("marker")
            .is_some()
    );
    assert_eq!(
        store.legacy_policy_import_plan().expect("second plan"),
        None,
        "the import runs once"
    );
}

#[test]
fn adr205_to_208_database_imports_only_file_access() {
    let directory = tempfile::tempdir().expect("temp dir");
    let root = directory.path();
    write_legacy_files(root, PERMISSION_RULES, TOOL_DENYLIST, FILE_ACCESS);
    let store = old_database(root);
    store.init_schema().expect("init schema");
    // Simulate ADR-205: the policy tables and the policy marker exist, the
    // file-access marker does not yet (ADR-209 had not shipped).
    store
        .conn
        .execute(
            "INSERT INTO settings (key, value, updated_at) VALUES (?1, '2026-01-01', '2026-01-01')",
            [POLICY_IMPORT_KEY],
        )
        .expect("policy marker");

    let plan = store
        .legacy_policy_import_plan()
        .expect("plan")
        .expect("file access still needs the import");
    assert_eq!(
        plan,
        LegacyPolicyImportPlan {
            policies: false,
            file_access: true,
        }
    );
    store
        .import_legacy_policies_with(root, plan, no_env)
        .expect("import");
    assert!(store.list_permission_rules().expect("rules").is_empty());
    assert!(store.list_deny_rules().expect("deny").0.is_empty());
    assert_eq!(
        store.file_access_config().expect("config").allow_dirs,
        vec!["/allowed".to_string()]
    );
    assert!(
        store
            .setting(FILE_ACCESS_IMPORT_KEY)
            .expect("marker")
            .is_some()
    );
}

#[test]
fn post_adr263_database_without_markers_is_left_alone() {
    let directory = tempfile::tempdir().expect("temp dir");
    let root = directory.path();
    write_legacy_files(root, PERMISSION_RULES, TOOL_DENYLIST, FILE_ACCESS);
    let store = old_database(root);
    store.init_schema().expect("init schema");

    assert_eq!(
        store.legacy_policy_import_plan().expect("plan"),
        None,
        "policy tables exist: the frozen JSON files must not be resurrected"
    );
}

#[test]
fn fresh_and_unrelated_databases_import_nothing() {
    let directory = tempfile::tempdir().expect("temp dir");
    let root = directory.path();
    write_legacy_files(root, PERMISSION_RULES, TOOL_DENYLIST, FILE_ACCESS);

    let fresh = Store::open(root.join("fresh.db")).expect("open fresh");
    assert_eq!(fresh.legacy_policy_import_plan().expect("plan"), None);

    let other_path = root.join("other.db");
    let connection = Connection::open(&other_path).expect("open other");
    connection
        .execute_batch("CREATE TABLE notes (id INTEGER PRIMARY KEY, text TEXT NOT NULL);")
        .expect("unrelated table");
    drop(connection);
    let other = Store::open(&other_path).expect("open other");
    assert_eq!(other.legacy_policy_import_plan().expect("plan"), None);
}

#[test]
fn missing_or_corrupt_files_import_nothing_and_write_markers() {
    let directory = tempfile::tempdir().expect("temp dir");
    let root = directory.path();
    let store = old_database(root);
    let plan = store
        .legacy_policy_import_plan()
        .expect("plan")
        .expect("old database");
    store.init_schema().expect("init schema");
    store
        .import_legacy_policies_with(root, plan, no_env)
        .expect("missing files are not an error");
    assert!(store.list_permission_rules().expect("rules").is_empty());
    assert!(store.list_deny_rules().expect("deny").0.is_empty());
    assert!(store.file_access_config().expect("config").is_empty());
    assert!(store.setting(POLICY_IMPORT_KEY).expect("marker").is_some());
    assert!(
        store
            .setting(FILE_ACCESS_IMPORT_KEY)
            .expect("marker")
            .is_some()
    );

    let corrupt_dir = tempfile::tempdir().expect("temp dir");
    let corrupt_root = corrupt_dir.path();
    write_legacy_files(corrupt_root, "{broken", "[", "not json");
    let corrupt = old_database(corrupt_root);
    let plan = corrupt
        .legacy_policy_import_plan()
        .expect("plan")
        .expect("old database");
    corrupt.init_schema().expect("init schema");
    corrupt
        .import_legacy_policies_with(corrupt_root, plan, no_env)
        .expect("corrupt files are not an error");
    assert!(corrupt.list_permission_rules().expect("rules").is_empty());
    assert!(corrupt.list_deny_rules().expect("deny").0.is_empty());
    assert!(corrupt.file_access_config().expect("config").is_empty());
    assert!(
        corrupt
            .setting(POLICY_IMPORT_KEY)
            .expect("marker")
            .is_some()
    );
}

#[test]
fn legacy_env_overrides_resolve_paths() {
    let root = Path::new("E:/db-root");
    let paths = legacy_policy_paths(root, |key| match key {
        "PERMISSION_RULES_CONFIG" => Some("  E:/custom/rules.json  ".to_string()),
        "TOOL_DENYLIST_CONFIG" => Some("   ".to_string()),
        "FILE_ACCESS_CONFIG" => Some("E:/custom/access.json".to_string()),
        _ => None,
    });
    assert_eq!(
        paths.permission_rules,
        Path::new("E:/custom/rules.json").to_path_buf()
    );
    assert_eq!(
        paths.tool_denylist,
        root.join("data/tool_denylist.json"),
        "blank override falls back to the default"
    );
    assert_eq!(
        paths.file_access,
        Path::new("E:/custom/access.json").to_path_buf()
    );

    let directory = tempfile::tempdir().expect("temp dir");
    let custom = directory.path().join("elsewhere");
    std::fs::create_dir_all(&custom).expect("custom dir");
    std::fs::write(custom.join("rules.json"), PERMISSION_RULES).expect("rules");
    std::fs::write(custom.join("deny.json"), TOOL_DENYLIST).expect("deny");
    std::fs::write(custom.join("access.json"), FILE_ACCESS).expect("access");
    let db_root = directory.path().join("db");
    std::fs::create_dir_all(&db_root).expect("db root");
    let store = old_database(&db_root);
    let plan = store
        .legacy_policy_import_plan()
        .expect("plan")
        .expect("old database");
    store.init_schema().expect("init schema");
    store
        .import_legacy_policies_with(&db_root, plan, |key| match key {
            "PERMISSION_RULES_CONFIG" => Some(custom.join("rules.json").display().to_string()),
            "TOOL_DENYLIST_CONFIG" => Some(custom.join("deny.json").display().to_string()),
            "FILE_ACCESS_CONFIG" => Some(custom.join("access.json").display().to_string()),
            _ => None,
        })
        .expect("import from overridden paths");
    assert_eq!(store.list_permission_rules().expect("rules").len(), 2);
    assert_eq!(store.list_deny_rules().expect("deny").0.len(), 2);
    assert_eq!(
        store.file_access_config().expect("config").allow_dirs,
        vec!["/allowed".to_string()]
    );
}

#[test]
fn failed_import_rolls_back_rows_and_marker() {
    let directory = tempfile::tempdir().expect("temp dir");
    let root = directory.path();
    write_legacy_files(root, PERMISSION_RULES, TOOL_DENYLIST, FILE_ACCESS);
    let store = old_database(root);
    let plan = store
        .legacy_policy_import_plan()
        .expect("plan")
        .expect("old database");
    store.init_schema().expect("init schema");
    store
        .conn
        .execute_batch(
            "CREATE TRIGGER fail_policy_marker BEFORE INSERT ON settings
             WHEN NEW.key = 'policy_legacy_imported'
             BEGIN SELECT RAISE(ABORT, 'boom'); END;",
        )
        .expect("failing trigger");

    let error = store
        .import_legacy_policies_with(root, plan, no_env)
        .expect_err("the trigger must abort the import");
    assert!(error.to_string().contains("boom"), "{error}");
    assert!(store.list_permission_rules().expect("rules").is_empty());
    assert!(store.list_deny_rules().expect("deny").0.is_empty());
    assert_eq!(store.setting(POLICY_IMPORT_KEY).expect("marker"), None);

    store
        .conn
        .execute_batch("DROP TRIGGER fail_policy_marker;")
        .expect("drop trigger");
    store
        .import_legacy_policies_with(root, plan, no_env)
        .expect("retry succeeds");
    assert_eq!(store.list_permission_rules().expect("rules").len(), 2);
    assert!(store.setting(POLICY_IMPORT_KEY).expect("marker").is_some());
    assert_eq!(
        store
            .setting(FILE_ACCESS_CONFIG_KEY)
            .expect("config row")
            .as_deref()
            .map(|text| text.contains("/allowed")),
        Some(true)
    );
}
