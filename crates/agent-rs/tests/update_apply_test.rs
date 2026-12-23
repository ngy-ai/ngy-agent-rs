//! Self-update download and apply tests (ADR-299 / ADR-312 / ADR-314): verified
//! downloads from a local release folder, the portable zip swap, the installer
//! / relaunch helper scripts, and signer enforcement on downloaded artifacts.

use std::fs;
use std::path::Path;

use agent_rs::update::{
    CheckOutcome, UpdateArtifact, apply, artifact_file_name, artifact_for, check, cleanup_old_exe,
    download_and_verify, extract_portable_exe, extract_portable_readme, fetch_manifest,
    installer_helper_script, old_exe_path, relaunch_helper_script, replace_portable_readme,
    sha256_file, swap_portable_exe, verify_artifact_signature,
};

mod update_common;

use update_common::{sha256_hex, write_portable_zip, write_zip};

#[test]
fn verify_artifact_signature_without_signer_is_a_noop() {
    let dir = tempfile::tempdir().unwrap();
    let zip = dir.path().join("ngy.zip");
    write_portable_zip(&zip, b"exe", b"readme");
    assert!(verify_artifact_signature(&zip, true, None).is_ok());
    assert!(verify_artifact_signature(&zip, false, None).is_ok());
}

#[test]
fn pinned_signer_rejects_unsigned_artifacts_without_touching_files() {
    let dir = tempfile::tempdir().unwrap();
    let current = dir.path().join("ngy-rust-agent.exe");
    fs::write(&current, b"old exe").unwrap();
    let thumbprint = "A".repeat(40);

    // Installer: an unsigned setup must be refused before any helper script is returned.
    let setup = dir.path().join("ngy-agent-0.2.0-setup.exe");
    fs::write(&setup, b"not a signed installer").unwrap();
    let error = apply(false, &current, &setup, "0.2.0", Some(&thumbprint)).unwrap_err();
    assert!(
        error.contains("signature") || error.contains("signed") || error.contains("Authenticode"),
        "{error}"
    );
    assert_eq!(fs::read(&current).unwrap(), b"old exe");

    // Portable: the extracted exe is refused before the swap; nothing is staged.
    let zip = dir.path().join("ngy-agent-0.2.0-windows-x64.zip");
    write_portable_zip(&zip, b"unsigned exe", b"new readme");
    let readme = dir.path().join("README.md");
    fs::write(&readme, b"old readme").unwrap();
    let error = apply(true, &current, &zip, "0.2.0", Some(&thumbprint)).unwrap_err();
    assert!(
        error.contains("signature") || error.contains("signed") || error.contains("Authenticode"),
        "{error}"
    );
    assert_eq!(fs::read(&current).unwrap(), b"old exe");
    assert_eq!(fs::read(&readme).unwrap(), b"old readme");
    assert!(!dir.path().join("ngy-rust-agent.exe.0.2.0.new").exists());
    assert!(!dir.path().join("ngy-rust-agent.exe.old").exists());
}

#[test]
fn local_release_folder_checks_downloads_and_verifies() {
    let dir = tempfile::tempdir().unwrap();
    let artifact_bytes = b"new installer bytes";
    let zip_bytes = b"new portable zip bytes";
    fs::write(dir.path().join("setup.exe"), artifact_bytes).unwrap();
    fs::write(dir.path().join("portable.zip"), zip_bytes).unwrap();
    let manifest = format!(
        r#"{{
            "version": "0.2.0",
            "notes": "notes",
            "installer": {{"url": "setup.exe", "sha256": "{}", "size": {}}},
            "portable": {{"url": "portable.zip", "sha256": "{}"}}
        }}"#,
        sha256_hex(artifact_bytes),
        artifact_bytes.len(),
        sha256_hex(zip_bytes)
    );
    let manifest_path = dir.path().join("latest.json");
    fs::write(&manifest_path, &manifest).unwrap();
    let source = manifest_path.to_string_lossy().into_owned();

    let parsed = fetch_manifest(&source).unwrap();
    assert_eq!(parsed.version, "0.2.0");
    assert!(artifact_for(&parsed, false).is_some());
    assert!(artifact_for(&parsed, true).is_some());

    assert!(matches!(
        check(&source, "0.1.0").unwrap(),
        CheckOutcome::Available(manifest) if manifest.version == "0.2.0"
    ));
    assert_eq!(
        check(&source, "0.2.0").unwrap(),
        CheckOutcome::UpToDate {
            latest: "0.2.0".to_string()
        }
    );
    assert!(matches!(
        check(&source, "0.3.0").unwrap(),
        CheckOutcome::UpToDate { .. }
    ));

    // A file:// URL for the same manifest works too.
    let file_url = url::Url::from_file_path(&manifest_path)
        .unwrap()
        .to_string();
    assert_eq!(fetch_manifest(&file_url).unwrap().version, "0.2.0");

    let installer = artifact_for(&parsed, false).unwrap();
    assert_eq!(artifact_file_name(installer, "fallback.exe"), "setup.exe");
    let downloads = dir.path().join("downloads");
    let saved = download_and_verify(installer, &downloads, "setup.exe").unwrap();
    assert_eq!(fs::read(&saved).unwrap(), artifact_bytes);
    assert_eq!(sha256_file(&saved).unwrap(), sha256_hex(artifact_bytes));
    assert!(!downloads.join("setup.exe.part").exists());
    // Second call reuses the verified file instead of writing it again.
    assert_eq!(
        download_and_verify(installer, &downloads, "setup.exe").unwrap(),
        saved
    );

    // Tampered artifact: SHA-256 refuses it and no `.part` survives.
    fs::write(dir.path().join("portable.zip"), b"tampered").unwrap();
    let portable = artifact_for(&parsed, true).unwrap();
    let error = download_and_verify(portable, &downloads, "portable.zip").unwrap_err();
    assert!(error.contains("sha256 mismatch"), "{error}");
    assert!(!downloads.join("portable.zip").exists());
    assert!(!downloads.join("portable.zip.part").exists());

    // Wrong size: refused before the hash is even compared.
    let too_big = UpdateArtifact {
        url: dir.path().join("setup.exe").to_string_lossy().into_owned(),
        sha256: sha256_hex(artifact_bytes),
        size: Some(3),
    };
    let error = download_and_verify(&too_big, &downloads, "big.exe").unwrap_err();
    assert!(error.contains("larger than the manifest size"), "{error}");
    let too_small = UpdateArtifact {
        size: Some(999),
        ..too_big
    };
    let error = download_and_verify(&too_small, &downloads, "small.exe").unwrap_err();
    assert!(error.contains("size mismatch"), "{error}");
    assert!(!downloads.join("small.exe.part").exists());
}

#[test]
fn artifact_file_name_never_escapes_the_download_folder() {
    let http = UpdateArtifact {
        url: "https://example.test/releases/ngy-agent-0.2.0.zip?token=1".to_string(),
        sha256: String::new(),
        size: None,
    };
    assert_eq!(
        artifact_file_name(&http, "fallback.zip"),
        "ngy-agent-0.2.0.zip"
    );
    let traversal = UpdateArtifact {
        url: "https://example.test/releases/..".to_string(),
        sha256: String::new(),
        size: None,
    };
    assert_eq!(
        artifact_file_name(&traversal, "fallback.zip"),
        "fallback.zip"
    );
    let local = UpdateArtifact {
        url: r"E:\releases\ngy.zip".to_string(),
        sha256: String::new(),
        size: None,
    };
    assert_eq!(artifact_file_name(&local, "fallback.zip"), "ngy.zip");
}

#[test]
fn portable_zip_extracts_swaps_and_cleans_up() {
    let dir = tempfile::tempdir().unwrap();
    let zip_path = dir.path().join("ngy-agent-0.2.0-windows-x64.zip");
    let new_exe = b"new exe bytes";
    let new_readme = b"new readme bytes";
    write_portable_zip(&zip_path, new_exe, new_readme);

    let current = dir.path().join("ngy-rust-agent.exe");
    fs::write(&current, b"old exe bytes").unwrap();
    let staged = dir.path().join("ngy-rust-agent.exe.0.2.0.new");
    extract_portable_exe(&zip_path, &staged).unwrap();
    assert_eq!(fs::read(&staged).unwrap(), new_exe);

    let staged_readme = dir.path().join("README.md.0.2.0.new");
    extract_portable_readme(&zip_path, &staged_readme).unwrap();
    assert_eq!(fs::read(&staged_readme).unwrap(), new_readme);
    let current_readme = dir.path().join("README.md");
    fs::write(&current_readme, b"old readme bytes").unwrap();
    replace_portable_readme(&current_readme, &staged_readme).unwrap();
    assert_eq!(fs::read(&current_readme).unwrap(), new_readme);
    assert!(!staged_readme.exists());

    let old = swap_portable_exe(&current, &staged).unwrap();
    assert_eq!(old, old_exe_path(&current));
    assert_eq!(fs::read(&current).unwrap(), new_exe);
    assert_eq!(fs::read(&old).unwrap(), b"old exe bytes");
    assert!(!staged.exists());

    // The next instance removes the parked copy once; a second call is a no-op.
    assert!(cleanup_old_exe(&current));
    assert!(!old.exists());
    assert!(!cleanup_old_exe(&current));

    // A zip without the exe or README is refused instead of producing an empty file.
    let bad_zip = dir.path().join("bad.zip");
    write_zip(&bad_zip, &[("README.md", b"readme")]);
    let error = extract_portable_exe(&bad_zip, &dir.path().join("x.exe")).unwrap_err();
    assert!(
        error.contains("does not contain ngy-rust-agent.exe"),
        "{error}"
    );
    let exe_only = dir.path().join("exe-only.zip");
    write_zip(&exe_only, &[("ngy-rust-agent.exe", b"exe")]);
    let error = extract_portable_readme(&exe_only, &dir.path().join("README.md")).unwrap_err();
    assert!(error.contains("does not contain README.md"), "{error}");
}

#[test]
fn helper_scripts_wait_for_the_pid_and_quote_paths() {
    let exe = Path::new(r"C:\Users\o'brien\AppData\Local\Programs\ngy agent\ngy-rust-agent.exe");
    let setup = Path::new(
        r"C:\Users\o'brien\AppData\Local\ngy-rust-agent\updates\ngy-agent-0.2.0-setup.exe",
    );
    let relaunch = relaunch_helper_script(4242, exe);
    assert!(relaunch.contains("Wait-Process -Id 4242"), "{relaunch}");
    assert!(
        relaunch
            .contains(r"'C:\Users\o''brien\AppData\Local\Programs\ngy agent\ngy-rust-agent.exe'"),
        "{relaunch}"
    );
    assert!(relaunch.contains("Start-Process -FilePath"), "{relaunch}");

    let installer = installer_helper_script(4242, setup, exe);
    assert!(installer.contains("Wait-Process -Id 4242"), "{installer}");
    assert!(installer.contains("Start-Process -FilePath"), "{installer}");
    assert!(
        installer.contains(r"'/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART'"),
        "{installer}"
    );
    // The elevated relaunch of the installer is waited out by process name.
    assert!(
        installer.contains(r"Get-Process -Name 'ngy-agent-0.2.0-setup'"),
        "{installer}"
    );
    assert!(
        installer.contains(r"Start-Process -FilePath 'C:\Users\o''brien\AppData\Local\Programs\ngy agent\ngy-rust-agent.exe'"),
        "{installer}"
    );
}

#[test]
fn apply_picks_installer_or_portable_swap() {
    let dir = tempfile::tempdir().unwrap();
    let current = dir.path().join("ngy-rust-agent.exe");
    fs::write(&current, b"old exe").unwrap();

    // Installed copy: the helper runs the downloaded setup silently and the exe
    // stays untouched until that installer replaces it.
    let setup = dir.path().join("ngy-agent-0.2.0-setup.exe");
    fs::write(&setup, b"setup").unwrap();
    let script = apply(false, &current, &setup, "0.2.0", None).unwrap();
    assert!(script.contains("Wait-Process -Id"), "{script}");
    assert!(script.contains("ngy-agent-0.2.0-setup.exe"), "{script}");
    assert_eq!(fs::read(&current).unwrap(), b"old exe");

    // Portable copy: the exe is swapped in place and the helper only relaunches.
    let zip = dir.path().join("ngy-agent-0.2.0-windows-x64.zip");
    write_portable_zip(&zip, b"new exe", b"new readme");
    let readme = dir.path().join("README.md");
    let marker = dir.path().join("portable.txt");
    let database = dir.path().join("monitor_tasks.db");
    fs::write(&readme, b"old readme").unwrap();
    fs::write(&marker, b"marker").unwrap();
    fs::write(&database, b"database").unwrap();
    let script = apply(true, &current, &zip, "0.2.0", None).unwrap();
    assert!(script.contains("Wait-Process -Id"), "{script}");
    assert!(!script.contains("VERYSILENT"), "{script}");
    assert_eq!(fs::read(&current).unwrap(), b"new exe");
    assert_eq!(fs::read(&readme).unwrap(), b"new readme");
    assert_eq!(fs::read(&marker).unwrap(), b"marker");
    assert_eq!(fs::read(&database).unwrap(), b"database");
    assert!(!dir.path().join("README.md.0.2.0.new").exists());
    assert_eq!(fs::read(old_exe_path(&current)).unwrap(), b"old exe");
}

#[test]
fn portable_apply_rolls_back_exe_when_readme_cannot_be_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let current = dir.path().join("ngy-rust-agent.exe");
    fs::write(&current, b"old exe").unwrap();
    // A directory at README.md makes the final rename fail after the exe swap.
    fs::create_dir(dir.path().join("README.md")).unwrap();
    let zip = dir.path().join("ngy-agent-0.2.0-windows-x64.zip");
    write_portable_zip(&zip, b"new exe", b"new readme");

    let error = apply(true, &current, &zip, "0.2.0", None).unwrap_err();
    assert!(error.contains("README.md"), "{error}");
    assert_eq!(fs::read(&current).unwrap(), b"old exe");
    assert!(!old_exe_path(&current).exists());
    assert!(!dir.path().join("ngy-rust-agent.exe.0.2.0.new").exists());
    assert!(!dir.path().join("README.md.0.2.0.new").exists());
    assert!(dir.path().join("README.md").is_dir());
}

#[test]
fn portable_apply_requires_readme_before_swapping_exe() {
    let dir = tempfile::tempdir().unwrap();
    let current = dir.path().join("ngy-rust-agent.exe");
    fs::write(&current, b"old exe").unwrap();
    let zip = dir.path().join("ngy-agent-0.2.0-windows-x64.zip");
    write_zip(&zip, &[("ngy-rust-agent.exe", b"new exe")]);

    let error = apply(true, &current, &zip, "0.2.0", None).unwrap_err();
    assert!(error.contains("does not contain README.md"), "{error}");
    assert_eq!(fs::read(&current).unwrap(), b"old exe");
    assert!(!old_exe_path(&current).exists());
    assert!(!dir.path().join("ngy-rust-agent.exe.0.2.0.new").exists());
}
