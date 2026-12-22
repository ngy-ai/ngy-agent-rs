//! `apply` (ADR-299 / ADR-311): perform the replacement for this process and
//! return the helper script that relaunches the app once this process exits.

use std::fs;
use std::path::Path;

use super::{
    EXE_NAME, README_NAME, extract_portable_exe, extract_portable_readme, installer_helper_script,
    relaunch_helper_script, replace_portable_readme, restore_portable_exe, swap_portable_exe,
};

/// Perform the replacement for this process and return the helper script that
/// relaunches the app once this process exits. The caller quits the app.
pub fn apply(
    portable: bool,
    current_exe: &Path,
    artifact: &Path,
    version: &str,
) -> Result<String, String> {
    let pid = std::process::id();
    if portable {
        let parent = current_exe.parent().ok_or("current exe has no directory")?;
        let staged_exe = parent.join(format!("{EXE_NAME}.{version}.new"));
        let staged_readme = parent.join(format!("{README_NAME}.{version}.new"));
        if let Err(error) = extract_portable_exe(artifact, &staged_exe) {
            let _ = fs::remove_file(&staged_exe);
            return Err(error);
        }
        if let Err(error) = extract_portable_readme(artifact, &staged_readme) {
            let _ = fs::remove_file(&staged_exe);
            let _ = fs::remove_file(&staged_readme);
            return Err(error);
        }
        let old = match swap_portable_exe(current_exe, &staged_exe) {
            Ok(old) => old,
            Err(error) => {
                let _ = fs::remove_file(&staged_exe);
                let _ = fs::remove_file(&staged_readme);
                return Err(error);
            }
        };
        if let Err(error) = replace_portable_readme(&parent.join(README_NAME), &staged_readme) {
            let _ = fs::remove_file(&staged_readme);
            return match restore_portable_exe(current_exe, &old) {
                Ok(()) => Err(error),
                Err(rollback) => Err(format!("{error}; rollback failed: {rollback}")),
            };
        }
        Ok(relaunch_helper_script(pid, current_exe))
    } else {
        Ok(installer_helper_script(pid, artifact, current_exe))
    }
}
