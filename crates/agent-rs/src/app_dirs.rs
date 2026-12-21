//! Per-user application data location shared by the window and the agent
//! runtime (ADR-285, ADR-287).
//!
//! A release build runs on machines that never had the Python repository next
//! to it, so anything that used to resolve `data/...` relative to that repo
//! falls back to `%LOCALAPPDATA%\ngy-rust-agent` (with the usual fallbacks).

use std::path::PathBuf;

/// Folder name under the platform's per-user data root.
pub const APP_DIR_NAME: &str = "ngy-rust-agent";

/// `%LOCALAPPDATA%\ngy-rust-agent` (Windows), `$XDG_DATA_HOME/ngy-rust-agent`
/// or `~/.local/share/ngy-rust-agent`.
pub fn user_data_dir() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("APPDATA"))
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("XDG_DATA_HOME").map(PathBuf::from))
        .or_else(|| {
            std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local").join("share"))
        })?;
    Some(base.join(APP_DIR_NAME))
}
