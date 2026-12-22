//! One-time import of the legacy `data/*.json` policy files (ADR-308).
//!
//! ADR-205 / ADR-209 moved the whitelist, blacklist and file-access policy
//! from JSON files into SQLite and imported the files once, guarded by two
//! `settings` markers. ADR-263 removed that import together with the runtime
//! readers, which left an upgrade gap: a database last written by the Python
//! app (or by a pre-ADR-205 Rust build) has no policy tables, so the current
//! build created them empty and the old rules were silently lost.
//!
//! This module restores a narrow one-time import for exactly that gap:
//!
//! * a database that has core tables (`tasks`) but neither policy table
//!   predates ADR-205 (or was last written by Python, which never created the
//!   Rust-only tables) — it imports all three files;
//! * a database with policy tables and the policy marker but no file-access
//!   marker is the ADR-205..208 window — it imports only `file_access.json`;
//! * a database with policy tables and no policy marker was created after
//!   ADR-263, when the JSON files were already frozen snapshots — it is left
//!   alone, so stale approvals cannot be resurrected into it;
//! * a fresh or empty database imports nothing.
//!
//! The caller must ask for the plan *before* `init_schema()` creates the
//! policy tables. Missing or corrupt files import zero rules and still write
//! the markers, the safe direction the source stores chose (ADR-205 / ADR-209).
//! The legacy files themselves are never modified.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use policy_rs::deny::DenyRule;
use policy_rs::file_access::FileAccessConfig;
use policy_rs::permission::PermissionRule;
use rusqlite::{OptionalExtension, params};
use serde_json::Value;

use crate::policies::{FILE_ACCESS_CONFIG_KEY, rule_args_json, spec_columns};
use crate::{Store, stamp_now};

/// `settings` key recording that the legacy whitelist / blacklist files were
/// imported (ADR-205).
pub const POLICY_IMPORT_KEY: &str = "policy_legacy_imported";
/// `settings` key recording that the legacy file-access file was imported
/// (ADR-209).
pub const FILE_ACCESS_IMPORT_KEY: &str = "file_access_legacy_imported";

/// Environment variable that relocated the whitelist file in the source.
pub const PERMISSION_RULES_ENV: &str = "PERMISSION_RULES_CONFIG";
/// Environment variable that relocated the blacklist file in the source.
pub const TOOL_DENYLIST_ENV: &str = "TOOL_DENYLIST_CONFIG";
/// Environment variable that relocated the file-access file in the source.
pub const FILE_ACCESS_ENV: &str = "FILE_ACCESS_CONFIG";

const DEFAULT_PERMISSION_RULES_PATH: &str = "data/permission_rules.json";
const DEFAULT_TOOL_DENYLIST_PATH: &str = "data/tool_denylist.json";
const DEFAULT_FILE_ACCESS_PATH: &str = "data/file_access.json";

/// What the one-time legacy import must do for one database.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LegacyPolicyImportPlan {
    /// Import `permission_rules.json` and `tool_denylist.json`.
    pub policies: bool,
    /// Import `file_access.json`.
    pub file_access: bool,
}

/// Where the three legacy files are read from. The environment overrides are
/// honoured only during this one-time import, exactly like ADR-205 / ADR-209.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyPolicyPaths {
    pub permission_rules: PathBuf,
    pub tool_denylist: PathBuf,
    pub file_access: PathBuf,
}

/// Resolve the three legacy paths under `root` (the database's directory).
pub fn legacy_policy_paths(root: &Path, env: impl Fn(&str) -> Option<String>) -> LegacyPolicyPaths {
    LegacyPolicyPaths {
        permission_rules: legacy_path(
            root,
            &env,
            PERMISSION_RULES_ENV,
            DEFAULT_PERMISSION_RULES_PATH,
        ),
        tool_denylist: legacy_path(root, &env, TOOL_DENYLIST_ENV, DEFAULT_TOOL_DENYLIST_PATH),
        file_access: legacy_path(root, &env, FILE_ACCESS_ENV, DEFAULT_FILE_ACCESS_PATH),
    }
}

fn legacy_path(
    root: &Path,
    env: &impl Fn(&str) -> Option<String>,
    key: &str,
    default_relative: &str,
) -> PathBuf {
    if let Some(text) = env(key) {
        let trimmed = text.trim();
        if !trimmed.is_empty() {
            return policy_rs::expand_user(trimmed);
        }
    }
    root.join(default_relative)
}

impl Store {
    /// Decide whether this database still needs the legacy JSON import.
    ///
    /// Must be called **before** `init_schema()`: that call creates the policy
    /// tables, which would erase the evidence that this database predates them.
    pub fn legacy_policy_import_plan(&self) -> rusqlite::Result<Option<LegacyPolicyImportPlan>> {
        let tables = self.table_names()?;
        if !tables.contains("tasks") {
            // Fresh / empty database: nothing to migrate. The old files are
            // frozen snapshots and must not seed a brand-new database.
            return Ok(None);
        }
        let has_settings = tables.contains("settings");
        let has_policy_marker = has_settings && self.has_setting(POLICY_IMPORT_KEY)?;
        let has_file_access_marker = has_settings && self.has_setting(FILE_ACCESS_IMPORT_KEY)?;
        let has_policy_tables =
            tables.contains("permission_rules") && tables.contains("deny_rules");
        if !has_policy_tables {
            // Pre-ADR-205 database (or one last written by the Python app).
            let policies = !has_policy_marker;
            let file_access = !has_file_access_marker;
            return Ok((policies || file_access).then_some(LegacyPolicyImportPlan {
                policies,
                file_access,
            }));
        }
        // Policy tables exist: either the database has been through ADR-205 or
        // it was created after ADR-263. Only the ADR-205..208 window (policies
        // imported, file access not yet) still needs an import.
        if has_policy_marker && !has_file_access_marker {
            return Ok(Some(LegacyPolicyImportPlan {
                policies: false,
                file_access: true,
            }));
        }
        Ok(None)
    }

    /// Import the legacy JSON files named by `plan` into the policy tables and
    /// `settings`, writing the markers in the same transaction as the rows.
    ///
    /// The files are read once and never modified. A missing or corrupt file
    /// contributes nothing and still writes its marker, matching ADR-205 /
    /// ADR-209: the safe direction is "no rule", never "widen access".
    pub fn import_legacy_policies(
        &self,
        root: &Path,
        plan: LegacyPolicyImportPlan,
    ) -> rusqlite::Result<()> {
        self.import_legacy_policies_with(root, plan, |key| std::env::var(key).ok())
    }

    pub(crate) fn import_legacy_policies_with(
        &self,
        root: &Path,
        plan: LegacyPolicyImportPlan,
        env: impl Fn(&str) -> Option<String>,
    ) -> rusqlite::Result<()> {
        let paths = legacy_policy_paths(root, env);
        if plan.policies {
            self.import_permission_and_deny_files(&paths)?;
        }
        if plan.file_access {
            self.import_file_access_file(&paths.file_access)?;
        }
        Ok(())
    }

    fn import_permission_and_deny_files(&self, paths: &LegacyPolicyPaths) -> rusqlite::Result<()> {
        let permission_rules = load_permission_rules(&paths.permission_rules);
        let deny_rules = load_deny_rules(&paths.tool_denylist);
        let transaction = self.conn.unchecked_transaction()?;
        for rule in &permission_rules {
            transaction.execute(
                "INSERT OR IGNORE INTO permission_rules (tool, target, kind, created_at)
                 VALUES (?1, ?2, ?3, ?4)",
                params![rule.tool, rule.target, rule.kind, rule.created_at],
            )?;
        }
        for rule in &deny_rules {
            let (tool_match, tool_value) = spec_columns(&rule.tool);
            let args = rule_args_json(&rule.args);
            transaction.execute(
                "INSERT OR IGNORE INTO deny_rules (id, tool_match, tool_value, args, reason)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![rule.id, tool_match, tool_value, args, rule.reason],
            )?;
        }
        let imported_at = stamp_now();
        transaction.execute(
            "INSERT OR IGNORE INTO settings (key, value, updated_at) VALUES (?1, ?2, ?3)",
            params![POLICY_IMPORT_KEY, &imported_at, &imported_at],
        )?;
        transaction.commit()
    }

    fn import_file_access_file(&self, path: &Path) -> rusqlite::Result<()> {
        let config = load_file_access_config(path);
        let value = config.to_json();
        let imported_at = stamp_now();
        let transaction = self.conn.unchecked_transaction()?;
        transaction.execute(
            "INSERT INTO settings (key, value, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
            params![FILE_ACCESS_CONFIG_KEY, &value, &imported_at],
        )?;
        transaction.execute(
            "INSERT OR IGNORE INTO settings (key, value, updated_at) VALUES (?1, ?2, ?3)",
            params![FILE_ACCESS_IMPORT_KEY, &imported_at, &imported_at],
        )?;
        transaction.commit()
    }

    fn table_names(&self) -> rusqlite::Result<HashSet<String>> {
        let mut statement = self.conn.prepare(
            "SELECT name FROM sqlite_master
             WHERE type = 'table' AND name NOT LIKE 'sqlite_%'",
        )?;
        let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
        let mut names = HashSet::new();
        for name in rows {
            names.insert(name?);
        }
        Ok(names)
    }

    fn has_setting(&self, key: &str) -> rusqlite::Result<bool> {
        let found = self
            .conn
            .query_row(
                "SELECT 1 FROM settings WHERE key = ?1 LIMIT 1",
                [key],
                |_| Ok(()),
            )
            .optional()?;
        Ok(found.is_some())
    }
}

fn read_json(path: &Path) -> Option<Value> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

fn load_permission_rules(path: &Path) -> Vec<PermissionRule> {
    read_json(path)
        .map(|payload| policy_rs::permission::parse(&payload))
        .unwrap_or_default()
}

fn load_deny_rules(path: &Path) -> Vec<DenyRule> {
    read_json(path)
        .map(|payload| policy_rs::deny::parse_rules(&payload).0)
        .unwrap_or_default()
}

fn load_file_access_config(path: &Path) -> FileAccessConfig {
    read_json(path)
        .map(|payload| FileAccessConfig::parse(&payload))
        .unwrap_or_default()
}
