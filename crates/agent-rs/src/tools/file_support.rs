//! Shared helpers of the file tools: stamps for the read ledger, display-path
//! keys and the error payload shape.

use std::fs;
use std::path::Path;
use std::time::UNIX_EPOCH;

use serde_json::{Value, json};

use crate::file_access::{FileAccess, display_path};
use crate::tools::ReadStamp;

/// The ledger key: the resolved path as posix text.
pub fn ledger_key(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// Current `(modified_ns, size)` of a file, if it exists.
pub fn file_stamp(path: &Path) -> Option<ReadStamp> {
    let metadata = fs::metadata(path).ok()?;
    if !metadata.is_file() {
        return None;
    }
    let modified_ns = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    Some(ReadStamp {
        modified_ns,
        size: metadata.len(),
    })
}

pub fn display_for(access: &FileAccess, path: &Path) -> String {
    display_path(path, access.workspace.as_deref())
}

/// File-tool error payload (`error`, `reason`, plus the tool's detail keys).
pub fn error_payload(
    message: &str,
    reason: &str,
    path: Option<&str>,
    extra: Vec<(&str, Value)>,
) -> Value {
    let mut map = serde_json::Map::new();
    map.insert("error".to_string(), json!(message));
    map.insert("reason".to_string(), json!(reason));
    if let Some(path) = path {
        map.insert("path".to_string(), json!(path));
    }
    for (key, value) in extra {
        map.insert(key.to_string(), value);
    }
    Value::Object(map)
}

/// Replace a file through a sibling temporary file. The destination's
/// permissions are carried over on a best-effort basis, matching the source's
/// `write_bytes_atomic` (a crash never leaves a half-written file behind).
pub fn write_atomically(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| "file".to_string());
    let temp = parent.join(format!(".{file_name}.{}.tmp", uuid::Uuid::new_v4()));
    fs::write(&temp, bytes)?;
    if let Ok(metadata) = fs::metadata(path) {
        let _ = fs::set_permissions(&temp, metadata.permissions());
    }
    match fs::rename(&temp, path) {
        Ok(()) => Ok(()),
        Err(error) => {
            let _ = fs::remove_file(&temp);
            Err(error)
        }
    }
}
