//! The writing half the two policy files share.
//!
//! Both stores replace the whole file rather than patching it, and both spell the
//! same body: `json.dumps({"rules": [...]}, indent=2, ensure_ascii=False)` written
//! through `write_bytes_atomic`. Reproducing the bytes exactly matters for one
//! reason beyond fidelity: a fixture can then compare the file a Python store left
//! behind with the file this crate leaves behind, character for character, instead
//! of comparing parsed shapes and hoping the formatting never drifts.
//!
//! `ensure_ascii=False` is what makes `serde_json::to_string_pretty` the right
//! printer: both keep non-ASCII raw and escape the same control characters (`\n`,
//! `\t`, `\u0001`). Python's `indent=2` and serde's pretty printer also agree on
//! the punctuation — two spaces per level, `[]` and `{}` for empty containers, no
//! trailing newline — which is why no custom serializer lives here.

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::Value;

/// `datetime.now(timezone.utc).isoformat()`: microseconds are printed only when
/// they are not zero, which is when Python omits the `.000000` entirely.
pub fn now_utc_iso() -> String {
    let now = chrono::Utc::now();
    let base = now.format("%Y-%m-%dT%H:%M:%S").to_string();
    let micros = now.timestamp_subsec_micros();
    if micros == 0 {
        format!("{base}+00:00")
    } else {
        format!("{base}.{micros:06}+00:00")
    }
}

/// `uuid4().hex[:8]`, the id the admin route gives a rule posted without one.
pub fn rule_token() -> String {
    uuid::Uuid::new_v4().simple().to_string()[..8].to_string()
}

/// Replace `path` with `body`, the way `write_bytes_atomic` does: a temporary file
/// beside the target, then a rename — so a reader never sees half a policy file.
///
/// The parent is created first; the source relies on `mkdir(parents=True,
/// exist_ok=True)` for the same reason (a fresh checkout has no `data/`).
pub fn replace_file(path: &Path, body: &str) -> std::io::Result<()> {
    let parent = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    std::fs::create_dir_all(parent)?;
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let temp = parent.join(format!(
        ".write-{}-{}.tmp",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::write(&temp, body.as_bytes())?;
    // `DEFAULT_NEW_FILE_MODE` is 0o644. Best effort: the source ignores a failed
    // chmod too, because the mode is a nicety rather than the promise.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&temp, std::fs::Permissions::from_mode(0o644));
    }
    match std::fs::rename(&temp, path) {
        Ok(()) => Ok(()),
        Err(error) => {
            let _ = std::fs::remove_file(&temp);
            Err(error)
        }
    }
}

/// The body both files are written with: `{"rules": [...]}`, two-space indent.
pub fn rules_body(rules: &[Value]) -> String {
    serde_json::to_string_pretty(&serde_json::json!({ "rules": rules }))
        .expect("a policy body is always serialisable")
}
