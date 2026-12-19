//! The local secret store ("vault") that `vault_http` reads keys from, from
//! `agent/tools/vault_store.py`.
//!
//! The file is a plain JSON mapping (`{"secrets": {...}}` or a bare mapping),
//! re-read on every lookup so a rotated credential takes effect immediately.
//! Errors never carry a value: a message may name the keys that exist, never a
//! secret. A missing or unreadable file is its own `vault_unavailable` error,
//! distinct from `secret_not_found`.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use dao_rs::Store;
use serde_json::{Map, Value, json};

use crate::file_access::expand_user;

pub const VAULT_FILE_ENV: &str = "VAULT_SECRETS_PATH";
pub const DEFAULT_VAULT_PATH: &str = "data/vault.json";

pub const REASON_VAULT_UNAVAILABLE: &str = "vault_unavailable";
pub const REASON_SECRET_NOT_FOUND: &str = "secret_not_found";

/// Longest key name accepted, matching the tool's `vault_auth_key` bound.
pub const MAX_KEY_CHARS: usize = 128;
/// How many existing key names an error message may list.
pub const MAX_LISTED_NAMES: usize = 20;

/// A lookup that could not be answered, with a reason the model can act on.
#[derive(Debug, Clone, PartialEq)]
pub struct VaultStoreError {
    pub message: String,
    pub reason: String,
    pub details: Map<String, Value>,
}

impl VaultStoreError {
    fn new(message: impl Into<String>, reason: &str) -> Self {
        Self {
            message: message.into(),
            reason: reason.to_string(),
            details: Map::new(),
        }
    }

    fn with(mut self, key: &str, value: Value) -> Self {
        self.details.insert(key.to_string(), value);
        self
    }

    pub fn to_dict(&self) -> Value {
        let mut out = Map::new();
        out.insert("error".to_string(), json!(self.message));
        out.insert("reason".to_string(), json!(self.reason));
        for (key, value) in &self.details {
            out.insert(key.clone(), value.clone());
        }
        Value::Object(out)
    }
}

impl std::fmt::Display for VaultStoreError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for VaultStoreError {}

fn posix_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// The repository folder the desktop app replaces; mirrors Python's
/// `Path(__file__).resolve().parents[2]`.
fn default_repo_root() -> Option<PathBuf> {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(3)
        .map(|root| root.join("ngy-py-agent"))
}

/// `default_vault_path`: `VAULT_SECRETS_PATH` wins, else `data/vault.json` next
/// to the database (the Python app's `ROOT_DIR/data/vault.json`).
pub fn default_vault_path(db_path: Option<&Path>) -> PathBuf {
    if let Ok(raw) = std::env::var(VAULT_FILE_ENV) {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            return expand_user(trimmed);
        }
    }
    if let Some(parent) = db_path.and_then(Path::parent) {
        return parent.join("data").join("vault.json");
    }
    default_repo_root()
        .map(|root| root.join(DEFAULT_VAULT_PATH))
        .unwrap_or_else(|| PathBuf::from(DEFAULT_VAULT_PATH))
}

/// The default vault file for a run bound to `store`.
pub fn default_vault_path_for_store(store: &Store) -> PathBuf {
    default_vault_path(store.path())
}

/// A `vault:<key>` resolver over one vault file. The error string is the
/// vault's own message: it names keys, never secret values.
pub fn vault_lookup(path: impl Into<PathBuf>) -> mcp_probe::VaultLookup {
    let path = path.into();
    Arc::new(move |key: &str| {
        VaultStore::new(&path)
            .get(key)
            .map_err(|error| error.message)
    })
}

/// The resolver the MCP runtime binds for a task database. The path is
/// resolved on every lookup so `VAULT_SECRETS_PATH` changes take effect the
/// way the source's per-lookup `VaultStore()` does.
pub fn default_vault_lookup(db_path: Option<&Path>) -> mcp_probe::VaultLookup {
    let db_path = db_path.map(Path::to_path_buf);
    Arc::new(move |key: &str| {
        let path = default_vault_path(db_path.as_deref());
        VaultStore::new(path)
            .get(key)
            .map_err(|error| error.message)
    })
}

/// Read-only view of the secret file.
#[derive(Debug, Clone)]
pub struct VaultStore {
    path: PathBuf,
}

impl VaultStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The key names that exist, sorted. Never the values.
    pub fn names(&self) -> Result<Vec<String>, VaultStoreError> {
        let secrets = self.read()?;
        Ok(secrets.keys().cloned().collect())
    }

    /// The secret for `name`, or an error when unavailable.
    pub fn get(&self, name: &str) -> Result<String, VaultStoreError> {
        let key = name.trim();
        if key.is_empty() || key.chars().count() > MAX_KEY_CHARS {
            return Err(VaultStoreError::new(
                format!("'{key}' is not a usable vault key name."),
                REASON_SECRET_NOT_FOUND,
            )
            .with("vault_key", json!(key))
            .with("max_key_chars", json!(MAX_KEY_CHARS)));
        }

        let secrets = self.read()?;
        match secrets.get(key) {
            Some(value) if !value.is_empty() => Ok(value.clone()),
            _ => Err(VaultStoreError::new(
                format!(
                    "The vault has no key named {}. {}",
                    pycompat::string_repr(key),
                    self.hint(&secrets)
                ),
                REASON_SECRET_NOT_FOUND,
            )
            .with("vault_key", json!(key))
            .with("available_keys", json!(self.listed_names(&secrets)))),
        }
    }

    fn hint(&self, secrets: &BTreeMap<String, String>) -> String {
        let names = self.listed_names(secrets);
        if names.is_empty() {
            return format!(
                "The vault is empty; add the key to {} (or set {VAULT_FILE_ENV}) before retrying.",
                posix_path(&self.path)
            );
        }
        format!("Keys that do exist: {}.", names.join(", "))
    }

    fn listed_names(&self, secrets: &BTreeMap<String, String>) -> Vec<String> {
        secrets.keys().take(MAX_LISTED_NAMES).cloned().collect()
    }

    fn read(&self) -> Result<BTreeMap<String, String>, VaultStoreError> {
        let raw = match fs::read_to_string(&self.path) {
            Ok(raw) => raw,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Err(VaultStoreError::new(
                    format!(
                        "The vault file does not exist: {}. Create it with {{\"secrets\": {{\"<key name>\": \"<secret>\"}}}} or point {VAULT_FILE_ENV} at an existing file.",
                        posix_path(&self.path)
                    ),
                    REASON_VAULT_UNAVAILABLE,
                )
                .with("vault_path", json!(posix_path(&self.path))));
            }
            Err(error) => {
                return Err(VaultStoreError::new(
                    format!(
                        "The vault file {} cannot be read: {error}",
                        posix_path(&self.path)
                    ),
                    REASON_VAULT_UNAVAILABLE,
                )
                .with("vault_path", json!(posix_path(&self.path))));
            }
        };

        let payload: Value = match serde_json::from_str(&raw) {
            Ok(payload) => payload,
            Err(error) => {
                return Err(VaultStoreError::new(
                    format!(
                        "The vault file {} is not valid JSON: {error}. Fix it before retrying; do not guess the secret.",
                        posix_path(&self.path)
                    ),
                    REASON_VAULT_UNAVAILABLE,
                )
                .with("vault_path", json!(posix_path(&self.path))));
            }
        };

        secret_mapping(&payload, &self.path)
    }
}

/// Normalize the file's JSON into `{name: secret}`; both the wrapped and the
/// bare shape are accepted, anything else is a configuration error.
fn secret_mapping(
    payload: &Value,
    path: &Path,
) -> Result<BTreeMap<String, String>, VaultStoreError> {
    let items: Option<&Map<String, Value>> = match payload.as_object() {
        Some(map) => match map.get("secrets") {
            Some(Value::Null) | None => {
                // Bare mapping: every key except `secrets` itself.
                return Ok(collect_secrets(
                    map.iter().filter(|(key, _)| key.as_str() != "secrets"),
                ));
            }
            Some(Value::Object(inner)) => Some(inner),
            Some(_) => None,
        },
        None => None,
    };
    let Some(items) = items else {
        return Err(VaultStoreError::new(
            format!(
                "The vault file {} must hold an object of name/value secrets.",
                posix_path(path)
            ),
            REASON_VAULT_UNAVAILABLE,
        )
        .with("vault_path", json!(posix_path(path))));
    };
    Ok(collect_secrets(items.iter()))
}

fn collect_secrets<'a>(
    items: impl Iterator<Item = (&'a String, &'a Value)>,
) -> BTreeMap<String, String> {
    let mut secrets = BTreeMap::new();
    for (name, value) in items {
        let Some(value) = value.as_str() else {
            continue;
        };
        if value.is_empty() {
            continue;
        }
        let key = name.trim();
        if key.is_empty() || key.chars().count() > MAX_KEY_CHARS {
            continue;
        }
        secrets.insert(key.to_string(), value.to_string());
    }
    secrets
}
