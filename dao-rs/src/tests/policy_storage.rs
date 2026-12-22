//! The policy tables themselves: insertion order, update semantics and the
//! problems reported for rows a hand-edited database no longer parses.

use super::*;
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

#[test]
fn policy_runtime_has_no_legacy_json_readers() {
    let sources = [
        ("dao-rs/src/policies.rs", include_str!("../policies.rs")),
        (
            "policy-rs/src/permission.rs",
            include_str!("../../../crates/policy-rs/src/permission.rs"),
        ),
        (
            "policy-rs/src/deny/mod.rs",
            include_str!("../../../crates/policy-rs/src/deny/mod.rs"),
        ),
        (
            "policy-rs/src/file_access.rs",
            include_str!("../../../crates/policy-rs/src/file_access.rs"),
        ),
    ];
    for (name, source) in sources {
        let runtime = source.split("#[cfg(test)]").next().unwrap_or(source);
        for legacy in [
            "\"PERMISSION_RULES_CONFIG\"",
            "\"TOOL_DENYLIST_CONFIG\"",
            "\"FILE_ACCESS_CONFIG\"",
            "policy_legacy_imported",
            "file_access_legacy_imported",
            "std::fs::read_to_string",
        ] {
            assert!(
                !runtime.contains(legacy),
                "{name} still contains legacy policy reader token {legacy}"
            );
        }
    }
}

// ADR-308: the only place that reads the legacy JSON files is the one-time
// upgrade import; the storage and rule modules stay free of them.
#[test]
fn legacy_policy_import_is_isolated_in_its_own_module() {
    let import = include_str!("../legacy_policy_import.rs");
    for token in [
        "\"PERMISSION_RULES_CONFIG\"",
        "\"TOOL_DENYLIST_CONFIG\"",
        "\"FILE_ACCESS_CONFIG\"",
        "\"policy_legacy_imported\"",
        "\"file_access_legacy_imported\"",
        "std::fs::read_to_string",
    ] {
        assert!(
            import.contains(token),
            "legacy_policy_import.rs is missing the legacy token {token}"
        );
    }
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
    assert!(
        store
            .match_deny_rule("exec_command", &safe)
            .expect("match")
            .is_none()
    );
}
