//! Per-user application data location shared by the window and the agent
//! runtime (ADR-285, ADR-287), plus the portable-mode rule (ADR-290, ADR-292).
//!
//! A release build runs on machines that never had the Python repository next
//! to it, so anything that used to resolve `data/...` relative to that repo
//! falls back to `%LOCALAPPDATA%\ngy-rust-agent` (with the usual fallbacks).

use std::path::{Path, PathBuf};

/// Folder name under the platform's per-user data root.
pub const APP_DIR_NAME: &str = "ngy-rust-agent";

/// Marker file beside the executable that turns on portable mode (ADR-290).
pub const PORTABLE_MARKER: &str = "portable.txt";

/// SQLite database file name (source: `ROOT_DIR / "monitor_tasks.db"`).
pub const DATABASE_FILE: &str = "monitor_tasks.db";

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

/// Portable mode (ADR-290): the executable's own directory holds the database
/// file or the marker, so data lives beside the exe instead of under the
/// per-user directories. The window uses the same rule for `ui.json`,
/// `composer.json` and attachments, and the tokenizer cache sits under
/// `data/ds-tokenizer` inside it (ADR-292).
pub fn portable_dir_in(exe_dir: &Path) -> Option<PathBuf> {
    let database = exe_dir.join(DATABASE_FILE);
    if database.is_file() || exe_dir.join(PORTABLE_MARKER).is_file() {
        Some(exe_dir.to_path_buf())
    } else {
        None
    }
}

/// Portable directory for the running executable, if portable mode is on.
pub fn portable_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    portable_dir_in(exe.parent()?)
}
