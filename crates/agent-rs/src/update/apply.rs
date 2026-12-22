//! `apply` (ADR-299 / ADR-311 / ADR-312): perform the replacement for this
//! process and return the helper script that relaunches the app once this
//! process exits. When the manifest pins a signer, the artifact must carry a
//! matching Authenticode signature before anything is swapped or spawned.

use std::fs;
use std::path::Path;

use super::{
    EXE_NAME, README_NAME, extract_portable_exe, extract_portable_readme, installer_helper_script,
    relaunch_helper_script, replace_portable_readme, restore_portable_exe, swap_portable_exe,
    verify_signed_file,
};

/// Perform the replacement for this process and return the helper script that
/// relaunches the app once this process exits. The caller quits the app.
pub fn apply(
    portable: bool,
    current_exe: &Path,
    artifact: &Path,
    version: &str,
    signer: Option<&str>,
) -> Result<String, String> {
    apply_with(
        portable,
        current_exe,
        artifact,
        version,
        signer,
        verify_signed_file,
    )
}

fn apply_with<F>(
    portable: bool,
    current_exe: &Path,
    artifact: &Path,
    version: &str,
    signer: Option<&str>,
    verify: F,
) -> Result<String, String>
where
    F: Fn(&Path, &str) -> Result<(), String>,
{
    let pid = std::process::id();
    if portable {
        let parent = current_exe.parent().ok_or("current exe has no directory")?;
        let staged_exe = parent.join(format!("{EXE_NAME}.{version}.new"));
        let staged_readme = parent.join(format!("{README_NAME}.{version}.new"));
        if let Err(error) = extract_portable_exe(artifact, &staged_exe) {
            let _ = fs::remove_file(&staged_exe);
            return Err(error);
        }
        if let Some(signer) = signer
            && let Err(error) = verify(&staged_exe, signer)
        {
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
        if let Some(signer) = signer {
            verify(artifact, signer)?;
        }
        Ok(installer_helper_script(pid, artifact, current_exe))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn write_portable_zip(path: &Path, exe: &[u8], readme: &[u8]) {
        let file = fs::File::create(path).expect("create zip");
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, bytes) in [(EXE_NAME, exe), (README_NAME, readme)] {
            writer.start_file(name, options).expect("start entry");
            writer.write_all(bytes).expect("write entry");
        }
        writer.finish().expect("finish zip");
    }

    #[test]
    fn portable_apply_verifies_the_staged_exe_before_swapping() {
        let dir = tempfile::tempdir().unwrap();
        let current = dir.path().join("ngy-rust-agent.exe");
        fs::write(&current, b"old exe").unwrap();
        fs::write(dir.path().join("README.md"), b"old readme").unwrap();
        let zip = dir.path().join("ngy.zip");
        write_portable_zip(&zip, b"new exe", b"new readme");

        let seen = std::cell::RefCell::new(Vec::new());
        let error = apply_with(
            true,
            &current,
            &zip,
            "0.2.0",
            Some("PIN"),
            |path, signer| {
                seen.borrow_mut()
                    .push((path.to_path_buf(), signer.to_string()));
                Err("pinned signer mismatch".to_string())
            },
        )
        .unwrap_err();
        assert!(error.contains("pinned signer mismatch"), "{error}");
        let seen = seen.into_inner();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].0, dir.path().join("ngy-rust-agent.exe.0.2.0.new"));
        assert_eq!(seen[0].1, "PIN");
        assert_eq!(fs::read(&current).unwrap(), b"old exe");
        assert_eq!(
            fs::read(dir.path().join("README.md")).unwrap(),
            b"old readme"
        );
        assert!(!dir.path().join("ngy-rust-agent.exe.0.2.0.new").exists());
        assert!(!dir.path().join("ngy-rust-agent.exe.old").exists());
        assert!(!dir.path().join("README.md.0.2.0.new").exists());
    }

    #[test]
    fn installer_apply_verifies_the_setup_before_returning_a_helper() {
        let dir = tempfile::tempdir().unwrap();
        let current = dir.path().join("ngy-rust-agent.exe");
        let setup = dir.path().join("ngy-agent-0.2.0-setup.exe");
        fs::write(&setup, b"setup").unwrap();
        let seen = std::cell::RefCell::new(None);
        let error = apply_with(
            false,
            &current,
            &setup,
            "0.2.0",
            Some("PIN"),
            |path, signer| {
                *seen.borrow_mut() = Some((path.to_path_buf(), signer.to_string()));
                Err("unsigned installer".to_string())
            },
        )
        .unwrap_err();
        assert!(error.contains("unsigned installer"), "{error}");
        assert_eq!(seen.into_inner(), Some((setup, "PIN".to_string())));
    }

    #[test]
    fn apply_without_signer_skips_verification() {
        let dir = tempfile::tempdir().unwrap();
        let current = dir.path().join("ngy-rust-agent.exe");
        let setup = dir.path().join("setup.exe");
        fs::write(&setup, b"setup").unwrap();
        let script = apply_with(false, &current, &setup, "0.2.0", None, |_, _| {
            panic!("verification must be skipped when no signer is pinned")
        })
        .unwrap();
        assert!(script.contains("VERYSILENT"), "{script}");
    }
}
