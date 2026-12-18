//! The policy tables themselves: legacy import, order, update semantics and the
//! problems reported for rows a hand-edited database no longer parses.

use super::*;
use crate::policies::FILE_ACCESS_IMPORT_KEY;
use policy_rs::deny::{ArgumentMatcher, DenyRule, MatchSpec};
use policy_rs::file_access::FileAccessConfig;
use policy_rs::permission::{PermissionRule, PermissionRuleError};
use rusqlite::params;

const SETTINGS_SCHEMA: &str = "CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL,
                            updated_at TEXT NOT NULL);";

fn store() -> Store {
    let conn = rusqlite::Connection::open_in_memory().expect("in-memory database");
    conn.execute_batch(SETTINGS_SCHEMA)
        .expect("settings schema");
    let store = Store { conn, path: None };
    store.ensure_policy_tables().expect("policy tables");
    store
}

fn write_legacy(
    dir: &std::path::Path,
    permission: Option<&str>,
    deny: Option<&str>,
) -> (std::path::PathBuf, std::path::PathBuf) {
    let permission_path = dir.join("permission_rules.json");
    let deny_path = dir.join("tool_denylist.json");
    if let Some(text) = permission {
        std::fs::write(&permission_path, text).expect("write permission seed");
    }
    if let Some(text) = deny {
        std::fs::write(&deny_path, text).expect("write deny seed");
    }
    (permission_path, deny_path)
}

fn seed_permission(store: &Store, tool: &str, target: &str, kind: &str, created_at: &str) {
    store
        .conn
        .execute(
            "INSERT INTO permission_rules (tool, target, kind, created_at)
             VALUES (?1, ?2, ?3, ?4)",
            params![tool, target, kind, created_at],
        )
        .expect("seed permission rule");
}

#[test]
fn legacy_import_keeps_fields_and_order_and_runs_only_once() {
    let store = store();
    let dir = tempfile::tempdir().expect("tempdir");
    let (permission_path, deny_path) = write_legacy(
        dir.path(),
        Some(
            r#"{"rules":[
                {"tool":"exec_command","target":"ls -la","kind":"exec","created_at":"2026-01-01T00:00:00+00:00"},
                {"tool":"write_file","target":" a.txt ","kind":"write","created_at":"2026-01-02T00:00:00+00:00"}
            ]}"#,
        ),
        Some(
            r#"{"rules":[
                {"id":"first","tool":{"match":"fixed","value":"exec_command"},
                 "args":[{"field":"command","match":"fixed","value":"rm -rf /"}],"reason":"never"},
                {"id":"second","tool":{"match":"regex","pattern":"^computer_"},
                 "args":[{"field":"x","match":"regex","pattern":"a.*b"}],"reason":"why"}
            ]}"#,
        ),
    );

    store
        .migrate_legacy_policies(&permission_path, &deny_path)
        .expect("first import");
    assert_eq!(
        store.list_permission_rules().expect("permission list"),
        vec![
            PermissionRule {
                tool: "exec_command".into(),
                target: "ls -la".into(),
                kind: "exec".into(),
                created_at: "2026-01-01T00:00:00+00:00".into(),
            },
            PermissionRule {
                tool: "write_file".into(),
                target: " a.txt ".into(),
                kind: "write".into(),
                created_at: "2026-01-02T00:00:00+00:00".into(),
            },
        ]
    );
    let (deny_rules, problems) = store.list_deny_rules().expect("deny list");
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(
        deny_rules,
        vec![
            DenyRule {
                id: "first".into(),
                tool: MatchSpec::Fixed("exec_command".into()),
                args: vec![ArgumentMatcher {
                    field: "command".into(),
                    spec: MatchSpec::Fixed("rm -rf /".into()),
                }],
                reason: "never".into(),
            },
            DenyRule {
                id: "second".into(),
                tool: MatchSpec::Regex("^computer_".into()),
                args: vec![ArgumentMatcher {
                    field: "x".into(),
                    spec: MatchSpec::Regex("a.*b".into()),
                }],
                reason: "why".into(),
            },
        ]
    );
    assert!(
        store
            .setting(crate::policies::POLICY_IMPORT_KEY)
            .expect("setting lookup")
            .is_some()
    );

    // A later edit of the JSON files must not be imported again.
    std::fs::write(
        &permission_path,
        r#"{"rules":[{"tool":"late","target":"arrival"}]}"#,
    )
    .expect("rewrite permission file");
    std::fs::write(
        &deny_path,
        r#"{"rules":[{"id":"late","tool":"exec_command"}]}"#,
    )
    .expect("rewrite deny file");
    store
        .add_permission_rule("local", "rule")
        .expect("local write after import");
    store
        .migrate_legacy_policies(&permission_path, &deny_path)
        .expect("second import is a no-op");
    let rules = store.list_permission_rules().expect("permission list");
    assert_eq!(rules.len(), 3, "{rules:?}");
    assert_eq!(rules[2].tool, "local");
    let (deny_rules, _) = store.list_deny_rules().expect("deny list");
    assert_eq!(deny_rules.len(), 2, "{deny_rules:?}");
}

#[test]
fn missing_or_corrupt_legacy_files_import_no_rules_and_mark_done() {
    let dir = tempfile::tempdir().expect("tempdir");

    let absent = store();
    let (permission_path, deny_path) = write_legacy(dir.path(), None, None);
    absent
        .migrate_legacy_policies(&permission_path, &deny_path)
        .expect("missing files import as empty");
    assert!(absent.list_permission_rules().expect("list").is_empty());
    assert!(absent.list_deny_rules().expect("list").0.is_empty());
    assert!(
        absent
            .setting(crate::policies::POLICY_IMPORT_KEY)
            .expect("setting")
            .is_some()
    );

    let corrupt_dir = tempfile::tempdir().expect("tempdir");
    let corrupt = store();
    let (permission_path, deny_path) =
        write_legacy(corrupt_dir.path(), Some(r#"{"rules": ["#), Some("not json"));
    corrupt
        .migrate_legacy_policies(&permission_path, &deny_path)
        .expect("corrupt files import as empty");
    assert!(corrupt.list_permission_rules().expect("list").is_empty());
    let (deny_rules, problems) = corrupt.list_deny_rules().expect("list");
    assert!(deny_rules.is_empty());
    assert!(
        problems.is_empty(),
        "the problems belonged to the file, not the table"
    );

    // Even a valid file that shows up later is not imported: the one-time marker
    // means the database is authoritative from the first launch on.
    std::fs::write(
        &permission_path,
        r#"{"rules":[{"tool":"late","target":"arrival"}]}"#,
    )
    .expect("write valid permission file");
    corrupt
        .migrate_legacy_policies(&permission_path, &deny_path)
        .expect("second import is a no-op");
    assert!(corrupt.list_permission_rules().expect("list").is_empty());
}

#[test]
fn duplicate_legacy_entries_keep_the_first() {
    let store = store();
    let dir = tempfile::tempdir().expect("tempdir");
    let (permission_path, deny_path) = write_legacy(
        dir.path(),
        Some(
            r#"{"rules":[
                {"tool":"t","target":"x","created_at":"first"},
                {"tool":"t","target":"y","created_at":"second"},
                {"tool":"t","target":"x","created_at":"third"}
            ]}"#,
        ),
        Some(
            r#"{"rules":[
                {"id":"dup","tool":"exec_command","reason":"first"},
                {"id":"other","tool":"write_file"},
                {"id":"dup","tool":"write_file","reason":"second"}
            ]}"#,
        ),
    );
    store
        .migrate_legacy_policies(&permission_path, &deny_path)
        .expect("import");
    let rules = store.list_permission_rules().expect("permission list");
    assert_eq!(
        rules
            .iter()
            .map(|rule| (rule.target.as_str(), rule.created_at.as_str()))
            .collect::<Vec<_>>(),
        vec![("x", "first"), ("y", "second")]
    );
    let (deny_rules, _) = store.list_deny_rules().expect("deny list");
    assert_eq!(
        deny_rules
            .iter()
            .map(|rule| (rule.id.as_str(), rule.reason.as_str()))
            .collect::<Vec<_>>(),
        vec![("dup", "first"), ("other", "")]
    );
}

#[test]
fn a_failed_import_leaves_neither_rows_nor_marker_and_retries() {
    let store = store();
    store
        .conn
        .execute_batch(
            "CREATE TRIGGER fail_deny BEFORE INSERT ON deny_rules
             BEGIN SELECT RAISE(ABORT, 'disk full'); END;",
        )
        .expect("trigger");
    let dir = tempfile::tempdir().expect("tempdir");
    let (permission_path, deny_path) = write_legacy(
        dir.path(),
        Some(r#"{"rules":[{"tool":"t","target":"x"}]}"#),
        Some(r#"{"rules":[{"id":"d","tool":"exec_command"}]}"#),
    );
    assert!(
        store
            .migrate_legacy_policies(&permission_path, &deny_path)
            .is_err()
    );
    assert!(
        store.list_permission_rules().expect("list").is_empty(),
        "the permission inserts rolled back with the failed deny insert"
    );
    assert!(
        store
            .setting(crate::policies::POLICY_IMPORT_KEY)
            .expect("setting")
            .is_none()
    );

    store
        .conn
        .execute_batch("DROP TRIGGER fail_deny;")
        .expect("drop trigger");
    store
        .migrate_legacy_policies(&permission_path, &deny_path)
        .expect("retry succeeds");
    assert_eq!(store.list_permission_rules().expect("list").len(), 1);
    assert_eq!(store.list_deny_rules().expect("list").0.len(), 1);
    assert!(
        store
            .setting(crate::policies::POLICY_IMPORT_KEY)
            .expect("setting")
            .is_some()
    );
}

#[test]
fn permission_edit_replaces_in_place_and_keeps_fields() {
    let store = store();
    seed_permission(
        &store,
        "exec_command",
        "ls -la",
        "exec",
        "2026-12-01T00:00:00+00:00",
    );
    seed_permission(
        &store,
        "write_file",
        "a.txt",
        "write",
        "2026-12-02T00:00:00+00:00",
    );

    let got = store
        .update_permission_rule("write_file", "a.txt", "write_file", "b.txt")
        .expect("update");
    assert_eq!(
        got,
        PermissionRule {
            tool: "write_file".into(),
            target: "b.txt".into(),
            kind: "write".into(),
            created_at: "2026-12-02T00:00:00+00:00".into(),
        }
    );
    let rules = store.list_permission_rules().expect("list");
    assert_eq!(rules.len(), 2);
    assert_eq!(rules[0].target, "ls -la");
    assert_eq!(rules[1].target, "b.txt", "the edited row kept its position");
    assert_eq!(rules[1].created_at, "2026-12-02T00:00:00+00:00");
    assert_eq!(rules[1].kind, "write");

    // `tool` is trimmed, `target` is not.
    store
        .update_permission_rule("exec_command", "ls -la", "  exec_command  ", "  ls  -la  ")
        .expect("update trims only the tool");
    let rules = store.list_permission_rules().expect("list");
    assert_eq!(rules[0].tool, "exec_command");
    assert_eq!(rules[0].target, "  ls  -la  ");

    // Updating onto an existing pair collapses into that existing row and keeps
    // its timestamp.
    let got = store
        .update_permission_rule("exec_command", "  ls  -la  ", "write_file", "b.txt")
        .expect("collapse");
    assert_eq!(got.created_at, "2026-12-02T00:00:00+00:00");
    let rules = store.list_permission_rules().expect("list");
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0].target, "b.txt");

    // Updating to itself writes nothing.
    let before = rules.clone();
    let got = store
        .update_permission_rule("write_file", "b.txt", "write_file", "b.txt")
        .expect("identity");
    assert_eq!(got, before[0]);
    assert_eq!(store.list_permission_rules().expect("list"), before);
}

#[test]
fn permission_refusals_keep_the_three_layers_and_the_table_unchanged() {
    let store = store();
    seed_permission(
        &store,
        "write_file",
        "a.txt",
        "write",
        "2026-12-02T00:00:00+00:00",
    );

    assert_eq!(
        store.update_permission_rule("ghost", "nothing", "write_file", "b.txt"),
        Err(PermissionRuleError::NotFound)
    );
    assert_eq!(
        store.update_permission_rule("write_file", "a.txt", "", "b.txt"),
        Err(PermissionRuleError::Invalid("tool"))
    );
    assert_eq!(
        store.update_permission_rule("write_file", "a.txt", "write_file", ""),
        Err(PermissionRuleError::Invalid("target"))
    );
    assert_eq!(
        store.update_permission_rule("write_file", "a.txt", "   ", "b.txt"),
        Err(PermissionRuleError::Store)
    );
    assert_eq!(
        store.add_permission_rule("   ", "b.txt"),
        Err(PermissionRuleError::Store)
    );
    assert_eq!(
        store.add_permission_rule("", "b.txt"),
        Err(PermissionRuleError::Invalid("tool"))
    );
    assert_eq!(
        store.add_permission_rule("t", ""),
        Err(PermissionRuleError::Invalid("target"))
    );
    assert_eq!(
        store.remove_permission_rule("write_file", " a.txt"),
        Err(PermissionRuleError::NotFound),
        "remove compares the exact pair"
    );
    assert_eq!(store.list_permission_rules().expect("list").len(), 1);
}

#[test]
fn adding_an_existing_permission_returns_its_original_timestamp() {
    let store = store();
    seed_permission(
        &store,
        "write_file",
        "a.txt",
        "write",
        "2026-12-02T00:00:00+00:00",
    );
    let got = store
        .add_permission_rule("  write_file  ", "a.txt")
        .expect("existing pair");
    assert_eq!(got.created_at, "2026-12-02T00:00:00+00:00");
    assert_eq!(got.kind, "write");
    assert_eq!(store.list_permission_rules().expect("list").len(), 1);

    let added = store
        .add_permission_rule("  exec_command ", " ls ")
        .expect("new pair");
    assert_eq!(added.tool, "exec_command");
    assert_eq!(added.target, " ls ");
    assert_eq!(added.kind, "");
    assert!(!added.created_at.is_empty());
}

#[test]
fn deny_rows_that_no_longer_parse_are_reported_and_skipped() {
    let store = store();
    store
        .add_deny_rule(&DenyRule {
            id: "good".into(),
            tool: MatchSpec::Fixed("exec_command".into()),
            args: Vec::new(),
            reason: "keep".into(),
        })
        .expect("add good rule");
    store
        .conn
        .execute_batch(
            "INSERT INTO deny_rules (id, tool_match, tool_value, args, reason)
             VALUES ('bad-regex', 'regex', '((', '[]', ''),
                    ('bad-args', 'fixed', 'exec_command', '{not json', ''),
                    ('bad-tool', 'glob', 'x', '[]', '');",
        )
        .expect("seed corrupt rows");

    let (rules, problems) = store.list_deny_rules().expect("list");
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0].id, "good");
    assert_eq!(problems.len(), 3, "{problems:?}");
    assert!(problems[0].starts_with("deny rule bad-regex: tool: invalid regex"));
    assert!(problems[1].starts_with("deny rule bad-args: invalid arguments JSON:"));
    assert_eq!(
        problems[2],
        "deny rule bad-tool: tool: unsupported match kind 'glob'"
    );
}

#[test]
fn deny_remove_strips_the_id_and_add_moves_a_replaced_rule_to_the_end() {
    let store = store();
    for id in ["a", "b"] {
        store
            .add_deny_rule(&DenyRule {
                id: id.into(),
                tool: MatchSpec::Fixed("exec_command".into()),
                args: Vec::new(),
                reason: String::new(),
            })
            .expect("seed rule");
    }
    store
        .add_deny_rule(&DenyRule {
            id: "a".into(),
            tool: MatchSpec::Fixed("write_file".into()),
            args: Vec::new(),
            reason: "replaced".into(),
        })
        .expect("replace rule");
    let (rules, _) = store.list_deny_rules().expect("list");
    assert_eq!(
        rules
            .iter()
            .map(|rule| rule.id.as_str())
            .collect::<Vec<_>>(),
        vec!["b", "a"],
        "a replaced rule moves to the end, like the source's retain + push"
    );

    assert!(store.remove_deny_rule("  a  ").is_ok());
    let (rules, _) = store.list_deny_rules().expect("list");
    assert_eq!(rules.len(), 1);
    assert_eq!(
        store.remove_deny_rule("a"),
        Err(policy_rs::deny::DenyRuleError::NotFound)
    );
    assert_eq!(
        store.remove_deny_rule(""),
        Err(policy_rs::deny::DenyRuleError::Invalid("id"))
    );
}

#[test]
fn file_access_imports_even_when_the_policy_marker_already_exists() {
    let store = store();
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::create_dir_all(dir.path().join("data")).expect("data dir");
    std::fs::write(
        dir.path().join("data/file_access.json"),
        r#"{"deny_dirs":[" /blocked "],"deny_files":["/secret.txt"],"allow_dirs":[]}"#,
    )
    .expect("write file access");
    store
        .conn
        .execute(
            "INSERT INTO settings (key, value, updated_at)
             VALUES ('policy_legacy_imported', '2026-01-01T00:00:00+00:00', '2026-01-01T00:00:00+00:00')",
            [],
        )
        .expect("mark ADR-205 import done");

    store.prepare_policy_storage(dir.path()).expect("import");
    let config = store.file_access_config().expect("file access config");
    assert_eq!(
        config,
        FileAccessConfig {
            deny_dirs: vec!["/blocked".into()],
            deny_files: vec!["/secret.txt".into()],
            allow_dirs: Vec::new(),
        }
    );
    assert!(store.setting(FILE_ACCESS_IMPORT_KEY).expect("marker").is_some());
    assert!(store.list_permission_rules().expect("permissions").is_empty());
    assert!(store.list_deny_rules().expect("denylist").0.is_empty());

    // Changing the legacy file afterwards must not rewrite the database row.
    std::fs::write(
        dir.path().join("data/file_access.json"),
        r#"{"deny_dirs":["/changed"]}"#,
    )
    .expect("rewrite legacy");
    store.prepare_policy_storage(dir.path()).expect("second call");
    assert_eq!(
        store.file_access_config().expect("config").deny_dirs,
        vec!["/blocked".to_string()]
    );
}

#[test]
fn file_access_imports_empty_on_missing_or_corrupt_file_and_marks_done() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("file_access.json");

    let missing = store();
    missing.migrate_legacy_file_access(&path).expect("missing import");
    assert_eq!(
        missing.file_access_config().expect("config"),
        FileAccessConfig::default()
    );
    assert!(missing.setting(FILE_ACCESS_IMPORT_KEY).expect("marker").is_some());

    std::fs::write(&path, "{broken").expect("write corrupt");
    let corrupt = store();
    corrupt.migrate_legacy_file_access(&path).expect("corrupt import");
    assert_eq!(
        corrupt.file_access_config().expect("config"),
        FileAccessConfig::default()
    );
}

#[test]
fn file_access_config_degrades_to_empty_for_a_bad_settings_row() {
    let store = store();
    store
        .conn
        .execute(
            "INSERT INTO settings (key, value, updated_at) VALUES ('file_access_config', '{broken', '')",
            [],
        )
        .expect("seed bad row");
    assert_eq!(
        store.file_access_config().expect("config"),
        FileAccessConfig::default()
    );

    let config = FileAccessConfig {
        deny_dirs: vec!["/a".into()],
        deny_files: vec!["/b".into()],
        allow_dirs: vec!["/c".into()],
    };
    store.set_file_access_config(&config).expect("set config");
    assert_eq!(store.file_access_config().expect("config"), config);
}

#[test]
fn runtime_queries_match_permission_and_deny_rules() {
    let store = store();
    store
        .add_permission_rule("write_file", "E:/out.txt")
        .expect("permission rule");
    assert!(
        store
            .has_permission_rule("write_file", "E:/out.txt")
            .expect("query")
    );
    assert!(
        !store
            .has_permission_rule("write_file", "e:/out.txt")
            .expect("exact match")
    );

    store
        .add_deny_rule(&DenyRule {
            id: "no-force".into(),
            tool: MatchSpec::Fixed("exec_command".into()),
            args: vec![ArgumentMatcher {
                field: "command".into(),
                spec: MatchSpec::Regex("git\\s+push.*--force".into()),
            }],
            reason: "Force pushing rewrites history.".into(),
        })
        .expect("deny rule");
    let arguments = serde_json::json!({"command": "git push origin --force"})
        .as_object()
        .cloned()
        .expect("object");
    let hit = store
        .match_deny_rule("exec_command", &arguments)
        .expect("match")
        .expect("rule matches");
    assert_eq!(hit.rule_id, "no-force");
    assert_eq!(hit.reason, "Force pushing rewrites history.");
    assert_eq!(hit.fields, vec!["command".to_string()]);

    let safe = serde_json::json!({"command": "git status"})
        .as_object()
        .cloned()
        .expect("object");
    assert!(store.match_deny_rule("exec_command", &safe).expect("match").is_none());
}
