//! The whitelist and blacklist tables, and the one-time import from the two JSON
//! files they used to live in (ADR-205).
//!
//! `permission_rules` stores one remembered approval per `(tool, target)` pair;
//! `deny_rules` stores one rule per `id`. Both lists keep the order the file had
//! (`rowid`): an import inserts in document order, adding a permission appends,
//! and replacing a deny rule moves it to the end — the source's `retain + push`.
//!
//! A row that no longer parses — only a hand-edited database can produce one — is
//! reported in `list_deny_rules`'s problems list instead of silently matching
//! something the operator never wrote, the same way the file reader did.
//!
//! The first launch creates both tables and imports the legacy JSON files once. The
//! marker is a `settings` row (`policy_legacy_imported`), written in the same
//! transaction as the rows: a failed import leaves neither rows nor marker, so the
//! next launch retries; a missing or corrupt file imports zero rules, which is the
//! safe direction both source stores chose.

use std::path::Path;

use policy_rs::deny::{ArgumentMatcher, DenyRule, DenyRuleError, MatchSpec};
use policy_rs::permission::{PermissionRule, PermissionRuleError};
use rusqlite::{OptionalExtension, Row, params};
use serde_json::Value;

use crate::{Store, stamp_now};

/// `settings` key that records the one-time legacy JSON import.
pub const POLICY_IMPORT_KEY: &str = "policy_legacy_imported";

const POLICY_SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS permission_rules (
        tool TEXT NOT NULL,
        target TEXT NOT NULL,
        kind TEXT NOT NULL DEFAULT '',
        created_at TEXT NOT NULL DEFAULT '',
        PRIMARY KEY (tool, target)
    );
    CREATE TABLE IF NOT EXISTS deny_rules (
        id TEXT PRIMARY KEY,
        tool_match TEXT NOT NULL,
        tool_value TEXT NOT NULL,
        args TEXT NOT NULL DEFAULT '[]',
        reason TEXT NOT NULL DEFAULT ''
    );
";

impl Store {
    /// Create the two policy tables when they are missing.
    pub fn ensure_policy_tables(&self) -> rusqlite::Result<()> {
        self.conn.execute_batch(POLICY_SCHEMA)
    }

    /// Startup step (`prefs::open_store`): create the tables and, on the first
    /// launch after ADR-205, copy the legacy JSON files into them.
    ///
    /// `PERMISSION_RULES_CONFIG` / `TOOL_DENYLIST_CONFIG` are honoured only here,
    /// to find the files to import; afterwards the database is the only store.
    pub fn prepare_policy_storage(&self, root: &Path) -> rusqlite::Result<()> {
        self.ensure_policy_tables()?;
        if self.setting(POLICY_IMPORT_KEY)?.is_some() {
            return Ok(());
        }
        let permission_path = policy_rs::permission::resolve_path(root);
        let deny_path = policy_rs::deny::resolve_path(root);
        self.migrate_legacy_policies(&permission_path, &deny_path)
    }

    /// Import the two legacy files once and mark them imported, atomically.
    ///
    /// The paths are passed in rather than resolved here so tests can point at a
    /// fixture directory without touching the environment.
    pub(crate) fn migrate_legacy_policies(
        &self,
        permission_path: &Path,
        deny_path: &Path,
    ) -> rusqlite::Result<()> {
        self.ensure_policy_tables()?;
        if self.setting(POLICY_IMPORT_KEY)?.is_some() {
            return Ok(());
        }
        let permission = policy_rs::permission::load(permission_path);
        let deny = policy_rs::deny::load(deny_path);
        let transaction = self.conn.unchecked_transaction()?;
        for rule in &permission.rules {
            transaction.execute(
                "INSERT OR IGNORE INTO permission_rules (tool, target, kind, created_at)
                 VALUES (?1, ?2, ?3, ?4)",
                params![rule.tool, rule.target, rule.kind, rule.created_at],
            )?;
        }
        for rule in &deny.rules {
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
            params![POLICY_IMPORT_KEY, imported_at, imported_at],
        )?;
        transaction.commit()
    }

    /// `GET /api/admin/permission-rules`: every remembered approval, in file order.
    pub fn list_permission_rules(&self) -> rusqlite::Result<Vec<PermissionRule>> {
        let mut statement = self.conn.prepare(
            "SELECT tool, target, kind, created_at FROM permission_rules ORDER BY rowid ASC",
        )?;
        let rows = statement.query_map([], permission_from_row)?;
        rows.collect()
    }

    /// `POST /api/admin/permission-rules`: one tool plus one exact target.
    ///
    /// `tool` is stripped, `target` is not — the target is the string the dialog
    /// showed, and a leading space is part of it. A `tool` of spaces passes the
    /// schema (`min_length=1`) and then fails here, which is a 500 and not a 422.
    /// A pair that is already remembered returns the existing row, timestamp and
    /// all, without writing.
    pub fn add_permission_rule(
        &self,
        tool: &str,
        target: &str,
    ) -> Result<PermissionRule, PermissionRuleError> {
        if tool.is_empty() {
            return Err(PermissionRuleError::Invalid("tool"));
        }
        if target.is_empty() {
            return Err(PermissionRuleError::Invalid("target"));
        }
        let tool = tool.trim();
        if tool.is_empty() || target.is_empty() {
            return Err(PermissionRuleError::Store);
        }

        let created_at = policy_rs::now_utc_iso();
        self.conn
            .execute(
                "INSERT OR IGNORE INTO permission_rules (tool, target, kind, created_at)
                 VALUES (?1, ?2, '', ?3)",
                params![tool, target, created_at],
            )
            .map_err(|_| PermissionRuleError::Store)?;
        self.conn
            .query_row(
                "SELECT tool, target, kind, created_at FROM permission_rules
                 WHERE tool = ?1 AND target = ?2",
                params![tool, target],
                permission_from_row,
            )
            .map_err(|_| PermissionRuleError::Store)
    }

    /// 编辑一条已有的批准：把 `(old_tool, old_target)` 换成 `(new_tool, new_target)`。
    ///
    /// 原地替换，位置、`created_at` 与 `kind` 都跟着这条批准走（改的是它匹配的字符串，
    /// 不是重新批准一次）。改成另一条已有的批准时合并：保留已有的那一行，去掉被编辑的
    /// 这一行。新旧两对相同等于什么都没改，不写库。
    pub fn update_permission_rule(
        &self,
        old_tool: &str,
        old_target: &str,
        new_tool: &str,
        new_target: &str,
    ) -> Result<PermissionRule, PermissionRuleError> {
        if new_tool.is_empty() {
            return Err(PermissionRuleError::Invalid("tool"));
        }
        if new_target.is_empty() {
            return Err(PermissionRuleError::Invalid("target"));
        }
        let new_tool = new_tool.trim();
        if new_tool.is_empty() {
            return Err(PermissionRuleError::Store);
        }

        let transaction = self
            .conn
            .unchecked_transaction()
            .map_err(|_| PermissionRuleError::Store)?;
        let old = transaction
            .query_row(
                "SELECT tool, target, kind, created_at FROM permission_rules
                 WHERE tool = ?1 AND target = ?2",
                params![old_tool, old_target],
                permission_from_row,
            )
            .optional()
            .map_err(|_| PermissionRuleError::Store)?;
        let Some(old) = old else {
            return Err(PermissionRuleError::NotFound);
        };
        if old_tool == new_tool && old_target == new_target {
            return Ok(old);
        }

        let existing = transaction
            .query_row(
                "SELECT tool, target, kind, created_at FROM permission_rules
                 WHERE tool = ?1 AND target = ?2",
                params![new_tool, new_target],
                permission_from_row,
            )
            .optional()
            .map_err(|_| PermissionRuleError::Store)?;
        if let Some(existing) = existing {
            transaction
                .execute(
                    "DELETE FROM permission_rules WHERE tool = ?1 AND target = ?2",
                    params![old_tool, old_target],
                )
                .map_err(|_| PermissionRuleError::Store)?;
            transaction
                .commit()
                .map_err(|_| PermissionRuleError::Store)?;
            return Ok(existing);
        }

        transaction
            .execute(
                "UPDATE permission_rules SET tool = ?1, target = ?2
                 WHERE tool = ?3 AND target = ?4",
                params![new_tool, new_target, old_tool, old_target],
            )
            .map_err(|_| PermissionRuleError::Store)?;
        transaction
            .commit()
            .map_err(|_| PermissionRuleError::Store)?;
        Ok(PermissionRule {
            tool: new_tool.to_string(),
            target: new_target.to_string(),
            kind: old.kind,
            created_at: old.created_at,
        })
    }

    /// `DELETE /api/admin/permission-rules?tool=…&target=…`.
    ///
    /// The query parameters are `min_length=1` and are **not** stripped, so a rule
    /// is removed only by the exact pair it was stored under.
    pub fn remove_permission_rule(
        &self,
        tool: &str,
        target: &str,
    ) -> Result<(), PermissionRuleError> {
        if tool.is_empty() {
            return Err(PermissionRuleError::Invalid("tool"));
        }
        if target.is_empty() {
            return Err(PermissionRuleError::Invalid("target"));
        }
        let deleted = self
            .conn
            .execute(
                "DELETE FROM permission_rules WHERE tool = ?1 AND target = ?2",
                params![tool, target],
            )
            .map_err(|_| PermissionRuleError::Store)?;
        if deleted == 0 {
            Err(PermissionRuleError::NotFound)
        } else {
            Ok(())
        }
    }

    /// The blacklist in file order, plus the rows that no longer parse. The page
    /// shows the problems: a rule the user believes is enforced, but which the
    /// running tasks ignore, is worse than no rule.
    pub fn list_deny_rules(&self) -> rusqlite::Result<(Vec<DenyRule>, Vec<String>)> {
        let mut statement = self.conn.prepare(
            "SELECT id, tool_match, tool_value, args, reason
             FROM deny_rules ORDER BY rowid ASC",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
            ))
        })?;

        let mut rules = Vec::new();
        let mut problems = Vec::new();
        for row in rows {
            let (id, tool_match, tool_value, args, reason) = row?;
            let payload = match deny_row_payload(&id, &tool_match, &tool_value, &args, &reason) {
                Ok(payload) => payload,
                Err(problem) => {
                    problems.push(format!("deny rule {id}: {problem}"));
                    continue;
                }
            };
            let (parsed, found) = policy_rs::deny::parse_rules(&payload);
            if !found.is_empty() {
                for problem in found {
                    let rest = problem.strip_prefix("rules[0]").unwrap_or(&problem);
                    let rest = rest.trim_start_matches('.');
                    if rest.is_empty() {
                        problems.push(format!("deny rule {id}: invalid rule"));
                    } else {
                        problems.push(format!("deny rule {id}: {rest}"));
                    }
                }
                continue;
            }
            rules.extend(parsed);
        }
        Ok((rules, problems))
    }

    /// `POST /api/admin/denylist`: replace the entry with this id, or append it.
    ///
    /// Replace is delete + insert on purpose: the source rewrote the whole list as
    /// `retain + push`, so an edited rule moved to the end and the page kept the
    /// same order after saving.
    pub fn add_deny_rule(&self, rule: &DenyRule) -> Result<(), DenyRuleError> {
        let (tool_match, tool_value) = spec_columns(&rule.tool);
        let args = rule_args_json(&rule.args);
        let transaction = self
            .conn
            .unchecked_transaction()
            .map_err(|_| DenyRuleError::Store)?;
        transaction
            .execute("DELETE FROM deny_rules WHERE id = ?1", [&rule.id])
            .map_err(|_| DenyRuleError::Store)?;
        transaction
            .execute(
                "INSERT INTO deny_rules (id, tool_match, tool_value, args, reason)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![&rule.id, tool_match, &tool_value, &args, &rule.reason],
            )
            .map_err(|_| DenyRuleError::Store)?;
        transaction.commit().map_err(|_| DenyRuleError::Store)
    }

    /// `DELETE /api/admin/denylist?id=…`.
    ///
    /// `id` is `Query(min_length=1)`, so an empty one is a 422; a non-empty id is
    /// stripped, and a rule is removed only by its exact id.
    pub fn remove_deny_rule(&self, id: &str) -> Result<(), DenyRuleError> {
        if id.is_empty() {
            return Err(DenyRuleError::Invalid("id"));
        }
        let target = id.trim();
        if target.is_empty() {
            return Err(DenyRuleError::NotFound);
        }
        let deleted = self
            .conn
            .execute("DELETE FROM deny_rules WHERE id = ?1", [target])
            .map_err(|_| DenyRuleError::Store)?;
        if deleted == 0 {
            Err(DenyRuleError::NotFound)
        } else {
            Ok(())
        }
    }
}

fn permission_from_row(row: &Row<'_>) -> rusqlite::Result<PermissionRule> {
    Ok(PermissionRule {
        tool: row.get(0)?,
        target: row.get(1)?,
        kind: row.get(2)?,
        created_at: row.get(3)?,
    })
}

fn spec_columns(spec: &MatchSpec) -> (&'static str, String) {
    match spec {
        MatchSpec::Fixed(text) => ("fixed", text.clone()),
        MatchSpec::Regex(pattern) => ("regex", pattern.clone()),
    }
}

fn rule_args_json(args: &[ArgumentMatcher]) -> String {
    let values: Vec<Value> = args.iter().map(ArgumentMatcher::to_value).collect();
    serde_json::to_string(&Value::Array(values)).expect("argument matchers serialise")
}

/// Rebuild the payload `parse_rules` takes from one stored row.
fn deny_row_payload(
    id: &str,
    tool_match: &str,
    tool_value: &str,
    args_text: &str,
    reason: &str,
) -> Result<Value, String> {
    let tool = if tool_match.trim().eq_ignore_ascii_case("regex") {
        serde_json::json!({ "match": "regex", "pattern": tool_value })
    } else {
        serde_json::json!({ "match": tool_match, "value": tool_value })
    };
    let args: Value = serde_json::from_str(args_text)
        .map_err(|error| format!("invalid arguments JSON: {error}"))?;
    Ok(serde_json::json!({
        "rules": [{
            "id": id,
            "tool": tool,
            "args": args,
            "reason": reason,
        }]
    }))
}
