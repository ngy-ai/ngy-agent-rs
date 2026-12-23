//! Cleanup of the parked portable exe (`<exe>.old`, ADR-299 / ADR-315).

use std::fs;
use std::path::{Path, PathBuf};

/// Where the previous exe is parked while the new one takes its place.
pub fn old_exe_path(current_exe: &Path) -> PathBuf {
    let mut name = current_exe.file_name().unwrap_or_default().to_os_string();
    name.push(".old");
    current_exe.with_file_name(name)
}

/// Remove `<exe>.old` left behind by a portable update. The new instance calls
/// this once at startup. Windows can keep the parked copy locked for a moment
/// after the old process exits (or while an antivirus scan reads the freshly
/// written exe), so a failed first attempt is retried in the background for up
/// to a minute instead of leaving `.old` behind until the next start.
pub fn cleanup_old_exe(current_exe: &Path) -> bool {
    cleanup_old_exe_with(
        current_exe,
        |path| fs::remove_file(path).is_ok(),
        120,
        std::time::Duration::from_millis(500),
    )
}

fn cleanup_old_exe_with<F>(
    current_exe: &Path,
    mut remove: F,
    retries: u32,
    delay: std::time::Duration,
) -> bool
where
    F: FnMut(&Path) -> bool + Send + 'static,
{
    let old = old_exe_path(current_exe);
    if !old.is_file() {
        return false;
    }
    if remove(&old) {
        return true;
    }
    std::thread::spawn(move || {
        for _ in 0..retries {
            std::thread::sleep(delay);
            if !old.is_file() || remove(&old) {
                break;
            }
        }
    });
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn retries_in_the_background_when_the_old_exe_is_briefly_locked() {
        let dir = tempfile::tempdir().unwrap();
        let current = dir.path().join("ngy-rust-agent.exe");
        fs::write(&current, b"new exe").unwrap();
        let old = old_exe_path(&current);
        fs::write(&old, b"old exe").unwrap();

        let calls = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&calls);
        let removed = cleanup_old_exe_with(
            &current,
            move |path| {
                // The first two attempts hit the transient lock; the third wins.
                if counter.fetch_add(1, Ordering::SeqCst) < 2 {
                    return false;
                }
                fs::remove_file(path).is_ok()
            },
            20,
            std::time::Duration::from_millis(10),
        );
        assert!(
            !removed,
            "a locked first attempt is deferred, not reported as removed"
        );
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while old.exists() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(
            !old.exists(),
            "the background retry should remove the parked exe"
        );
        assert!(calls.load(Ordering::SeqCst) >= 3);
    }

    #[test]
    fn removes_immediately_and_reports_when_there_is_nothing_to_clean() {
        let dir = tempfile::tempdir().unwrap();
        let current = dir.path().join("ngy-rust-agent.exe");
        let old = old_exe_path(&current);
        assert!(!cleanup_old_exe(&current));
        fs::write(&old, b"old exe").unwrap();
        assert!(cleanup_old_exe(&current));
        assert!(!old.exists());
    }
}
