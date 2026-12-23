//! Self-update core (ADR-299): version ordering, manifest parsing and URL
//! resolution, verified downloads from a local release folder, the portable
//! zip swap, and the helper scripts that wait for this process to exit.

use std::cmp::Ordering;
use std::fs;
use std::io::Write;
use std::path::Path;

use agent_rs::update::{
    CheckOutcome, PUBLIC_KEY_ENV, SIGNER_ENV, UpdateArtifact, UpdateManifest, apply,
    artifact_file_name, artifact_for, check, check_pinned, check_verified, cleanup_old_exe,
    compare_versions, download_and_verify, extract_portable_exe, extract_portable_readme,
    fetch_manifest, generate_key_pair, installer_helper_script, normalize_public_key,
    normalize_signer, old_exe_path, parse_manifest, parse_public_key_pin, parse_signer_pin,
    parse_version, public_key_of_private_key, relaunch_helper_script, replace_portable_readme,
    resolve_update_signer, sha256_file, sign_manifest_file, sign_manifest_text, swap_portable_exe,
    verify_artifact_signature, verify_manifest_file, verify_manifest_signature,
    write_new_private_key,
};

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn write_zip(path: &Path, entries: &[(&str, &[u8])]) {
    let file = fs::File::create(path).expect("create zip");
    let mut writer = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, bytes) in entries {
        writer.start_file(*name, options).expect("start entry");
        writer.write_all(bytes).expect("write entry");
    }
    writer.finish().expect("finish zip");
}

fn write_portable_zip(path: &Path, exe_bytes: &[u8], readme_bytes: &[u8]) {
    write_zip(
        path,
        &[
            ("ngy-rust-agent.exe", exe_bytes),
            ("README.md", readme_bytes),
        ],
    );
}

#[test]
fn versions_order_by_number_then_prerelease() {
    let ordered = [
        "0.1.0-alpha",
        "0.1.0-alpha.1",
        "0.1.0-alpha.2",
        "0.1.0-beta",
        "0.1.0-beta.2",
        "0.1.0-beta.10",
        "0.1.0",
        "0.2.0",
        "0.10.0",
        "1.0.0",
        "v1.2.3",
    ];
    for pair in ordered.windows(2) {
        assert_eq!(
            compare_versions(pair[1], pair[0]).expect("valid versions"),
            Ordering::Greater,
            "{} should be newer than {}",
            pair[1],
            pair[0]
        );
    }
    assert_eq!(compare_versions("0.1.0", "0.1.0").unwrap(), Ordering::Equal);
    assert_eq!(
        compare_versions("0.1.0", "v0.1.0").unwrap(),
        Ordering::Equal
    );
    assert_eq!(compare_versions("0.1.0", "0.2.0").unwrap(), Ordering::Less);
    // Build metadata is ignored; three numeric parts are required.
    assert_eq!(
        compare_versions("1.2.3+abc", "1.2.3").unwrap(),
        Ordering::Equal
    );
    for bad in ["", "1", "1.2", "1.2.3.4", "1.2.x", "1.2.3-"] {
        assert!(parse_version(bad).is_none(), "{bad:?} should be rejected");
    }
    assert!(compare_versions("1.2.x", "0.1.0").is_err());
}

#[test]
fn manifest_parses_and_resolves_relative_artifacts() {
    let hash_a = "a".repeat(64);
    let hash_b = "b".repeat(64);
    let text = format!(
        r#"{{
        "version": "0.2.0",
        "notes": "修复若干问题",
        "installer": {{"url": "ngy-agent-0.2.0-windows-x64-setup.exe", "sha256": "{}", "size": 12}},
        "portable": {{"url": "https://cdn.example/ngy-agent-0.2.0-windows-x64.zip", "sha256": "{}"}}
    }}"#,
        hash_a.to_uppercase(),
        hash_b
    );
    let manifest = parse_manifest(&text, "https://example.test/releases/latest.json").unwrap();
    assert_eq!(manifest.version, "0.2.0");
    assert_eq!(manifest.notes.as_deref(), Some("修复若干问题"));
    let installer = manifest.installer.as_ref().unwrap();
    assert_eq!(
        installer.url,
        "https://example.test/releases/ngy-agent-0.2.0-windows-x64-setup.exe"
    );
    // Hashes are normalised to lowercase hex.
    assert_eq!(installer.sha256, hash_a);
    assert_eq!(installer.size, Some(12));
    let portable = manifest.portable.as_ref().unwrap();
    assert_eq!(
        portable.url,
        "https://cdn.example/ngy-agent-0.2.0-windows-x64.zip"
    );
    assert_eq!(portable.size, None);
}

#[test]
fn manifest_resolves_relative_artifacts_beside_a_local_file() {
    let text = format!(
        r#"{{"version": "0.2.0", "portable": {{"url": "dist/ngy.zip", "sha256": "{}"}}}}"#,
        "c".repeat(64)
    );
    let base = Path::new("E:/releases/latest.json");
    let manifest = parse_manifest(&text, &base.to_string_lossy()).unwrap();
    let portable = manifest.portable.as_ref().unwrap();
    assert_eq!(
        Path::new(&portable.url),
        Path::new("E:/releases").join("dist").join("ngy.zip")
    );
}

#[test]
fn manifest_rejects_broken_shapes() {
    let hash = "a".repeat(64);
    let ok = format!(r#"{{"version":"1.0.0","installer":{{"url":"a.exe","sha256":"{hash}"}}}}"#);
    assert!(parse_manifest(&ok, "https://x.test/latest.json").is_ok());

    let cases = [
        ("not json".to_string(), "not valid JSON"),
        ("[]".to_string(), "JSON object"),
        (
            r#"{"installer":{"url":"a.exe","sha256":"aa"}}"#.to_string(),
            "version",
        ),
        (
            r#"{"version":"banana","installer":{"url":"a.exe","sha256":"aa"}}"#.to_string(),
            "MAJOR.MINOR.PATCH",
        ),
        (r#"{"version":"1.0.0"}"#.to_string(), "neither"),
        (
            r#"{"version":"1.0.0","installer":{"sha256":"aa"}}"#.to_string(),
            "url",
        ),
        (
            r#"{"version":"1.0.0","installer":{"url":"a.exe"}}"#.to_string(),
            "sha256",
        ),
        (
            r#"{"version":"1.0.0","installer":{"url":"a.exe","sha256":"xyz"}}"#.to_string(),
            "64 hex",
        ),
        (
            format!(
                r#"{{"version":"1.0.0","installer":{{"url":"a.exe","sha256":"{hash}","size":0}}}}"#
            ),
            "positive",
        ),
        (
            r#"{"version":"1.0.0","notes":5,"portable":{"url":"a.zip","sha256":"aa"}}"#.to_string(),
            "notes",
        ),
    ];
    for (text, needle) in cases {
        let error = parse_manifest(&text, "https://x.test/latest.json")
            .expect_err(&format!("{text} should be rejected"));
        assert!(
            error.contains(needle),
            "{text}: error {error:?} should mention {needle:?}"
        );
    }
}

#[test]
fn manifest_parses_and_normalises_optional_signer() {
    let hash = "a".repeat(64);
    let thumbprint = "0123456789abcdef0123456789abcdef01234567";
    let expected = thumbprint.to_uppercase();
    let text = format!(
        r#"{{"version":"1.0.0","signer":"{}","portable":{{"url":"a.zip","sha256":"{hash}"}}}}"#,
        thumbprint.to_uppercase()
    );
    let manifest = parse_manifest(&text, "https://x.test/latest.json").unwrap();
    assert_eq!(manifest.signer.as_deref(), Some(expected.as_str()));

    // Lowercase hex, spaces, colons and dashes normalise; a blank signer is absent.
    assert_eq!(
        normalize_signer(thumbprint).as_deref(),
        Some(expected.as_str())
    );
    assert_eq!(
        normalize_signer("0123 4567 89ab cdef 0123 4567 89ab cdef 0123 4567").as_deref(),
        Some(expected.as_str())
    );
    assert_eq!(
        normalize_signer("01:23:45:67:89:ab:cd:ef:01:23:45:67:89:ab:cd:ef:01:23:45:67").as_deref(),
        Some(expected.as_str())
    );
    let blank = format!(
        r#"{{"version":"1.0.0","signer":"  ","portable":{{"url":"a.zip","sha256":"{hash}"}}}}"#
    );
    assert_eq!(
        parse_manifest(&blank, "https://x.test/latest.json")
            .unwrap()
            .signer,
        None
    );
    for bad in [r#""signer":"xyz""#, r#""signer":123"#] {
        let text = format!(
            r#"{{"version":"1.0.0",{bad},"portable":{{"url":"a.zip","sha256":"{hash}"}}}}"#
        );
        let error = parse_manifest(&text, "https://x.test/latest.json").unwrap_err();
        assert!(error.contains("signer"), "{error}");
    }
}

#[test]
fn app_signer_pin_requires_the_manifest_to_match() {
    let hash = "a".repeat(64);
    let thumbprint = "0123456789abcdef0123456789abcdef01234567";
    let expected = thumbprint.to_uppercase();
    let signed_text = format!(
        r#"{{"version":"1.0.0","signer":"{expected}","portable":{{"url":"a.zip","sha256":"{hash}"}}}}"#
    );
    let signed = parse_manifest(&signed_text, "https://x.test/latest.json").unwrap();
    let unsigned_text =
        format!(r#"{{"version":"1.0.0","portable":{{"url":"a.zip","sha256":"{hash}"}}}}"#);
    let unsigned = parse_manifest(&unsigned_text, "https://x.test/latest.json").unwrap();

    // Blank or absent pin keeps the manifest's own optional signer.
    assert_eq!(parse_signer_pin(None).unwrap(), None);
    assert_eq!(parse_signer_pin(Some("  ")).unwrap(), None);
    assert_eq!(
        parse_signer_pin(Some(thumbprint)).unwrap(),
        Some(expected.clone())
    );
    assert_eq!(
        resolve_update_signer(&signed, None).unwrap(),
        Some(expected.clone())
    );
    assert_eq!(resolve_update_signer(&unsigned, None).unwrap(), None);

    // A pin accepts the same thumbprint in any formatting...
    assert_eq!(
        resolve_update_signer(&signed, Some(thumbprint)).unwrap(),
        Some(expected.clone())
    );
    // ...and refuses a manifest that drops or changes it.
    let missing = resolve_update_signer(&unsigned, Some(&expected)).unwrap_err();
    assert!(
        missing.contains(SIGNER_ENV) && missing.contains("no \"signer\""),
        "{missing}"
    );
    let mismatch = resolve_update_signer(&signed, Some(&"B".repeat(40))).unwrap_err();
    assert!(
        mismatch.contains("does not match") && mismatch.contains(SIGNER_ENV),
        "{mismatch}"
    );
    let invalid = parse_signer_pin(Some("not-a-thumbprint")).unwrap_err();
    assert!(invalid.contains(SIGNER_ENV), "{invalid}");
}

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
fn check_pinned_rejects_a_manifest_without_the_pinned_signer() {
    let dir = tempfile::tempdir().unwrap();
    let hash = "a".repeat(64);
    let manifest_path = dir.path().join("latest.json");
    let source = manifest_path.to_string_lossy().into_owned();
    let unsigned =
        format!(r#"{{"version":"0.2.0","portable":{{"url":"a.zip","sha256":"{hash}"}}}}"#);
    fs::write(&manifest_path, &unsigned).unwrap();
    // Without a pin the manifest is still accepted.
    assert!(matches!(
        check(&source, "0.1.0").unwrap(),
        CheckOutcome::Available(_)
    ));
    // With a pin, a manifest that lacks `signer` is refused before any download.
    let pinned = "A".repeat(40);
    let error = check_pinned(&source, "0.1.0", Some(&pinned)).unwrap_err();
    assert!(error.contains(SIGNER_ENV), "{error}");

    let signed = format!(
        r#"{{"version":"0.2.0","signer":"{pinned}","portable":{{"url":"a.zip","sha256":"{hash}"}}}}"#
    );
    fs::write(&manifest_path, &signed).unwrap();
    assert!(matches!(
        check_pinned(&source, "0.1.0", Some(&pinned)).unwrap(),
        CheckOutcome::Available(_)
    ));
    let error = check_pinned(&source, "0.1.0", Some(&"B".repeat(40))).unwrap_err();
    assert!(error.contains("does not match"), "{error}");
    // An invalid pin fails before the manifest is even read.
    let error = check_pinned(&source, "0.1.0", Some("bogus")).unwrap_err();
    assert!(error.contains(SIGNER_ENV), "{error}");
    // Up-to-date manifests are validated against the pin as well.
    let error = check_pinned(&source, "0.2.0", Some(&"B".repeat(40))).unwrap_err();
    assert!(error.contains("does not match"), "{error}");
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

#[test]
fn manifest_with_only_one_artifact_serves_that_mode() {
    let manifest = UpdateManifest {
        version: "1.0.0".to_string(),
        notes: None,
        signer: None,
        installer: None,
        portable: Some(UpdateArtifact {
            url: "portable.zip".to_string(),
            sha256: "0".repeat(64),
            size: None,
        }),
    };
    assert!(artifact_for(&manifest, true).is_some());
    assert!(artifact_for(&manifest, false).is_none());
}

// ADR-335: the manifest itself is signed with Ed25519. The signature covers
// the canonical JSON of every field except "signature", so reordering keys or
// whitespace still verifies while any value change breaks it.
#[test]
fn manifest_signature_round_trips_and_detects_tampering() {
    let (private_key, public) = generate_key_pair().unwrap();
    assert_eq!(public.len(), 64);
    assert_eq!(public_key_of_private_key(&private_key).unwrap(), public);

    let hash = "a".repeat(64);
    let text = format!(
        r#"{{"version":"0.2.0","notes":"修复若干问题","portable":{{"url":"a.zip","sha256":"{hash}"}}}}"#
    );
    let (signed, signed_public) = sign_manifest_text(&text, &private_key).unwrap();
    assert_eq!(signed_public, public);
    assert!(signed.contains("\"signature\""));

    // The matching public key verifies; hex case and separators are normalised.
    assert!(verify_manifest_signature(&signed, &public).is_ok());
    assert!(verify_manifest_signature(&signed, &public.to_uppercase()).is_ok());

    // Key order and whitespace do not matter: the payload is canonical JSON.
    let value: serde_json::Value = serde_json::from_str(&signed).unwrap();
    let mut object = value.as_object().unwrap().clone();
    let signature = object.remove("signature").unwrap();
    let mut reordered = serde_json::Map::new();
    for key in ["portable", "notes", "version"] {
        reordered.insert(key.to_string(), object.remove(key).unwrap());
    }
    reordered.insert("signature".to_string(), signature);
    let reordered_text = serde_json::to_string(&serde_json::Value::Object(reordered)).unwrap();
    assert!(verify_manifest_signature(&reordered_text, &public).is_ok());

    // Changing any value breaks the signature.
    let tampered = signed.replace("修复若干问题", "篡改后的说明");
    assert!(verify_manifest_signature(&tampered, &public).is_err());
    let tampered = signed.replace("0.2.0", "0.2.1");
    assert!(verify_manifest_signature(&tampered, &public).is_err());

    // Missing, malformed and wrong-key signatures are rejected.
    let missing = verify_manifest_signature(&text, &public).unwrap_err();
    assert!(missing.contains("no \"signature\""), "{missing}");
    let mut value: serde_json::Value = serde_json::from_str(&signed).unwrap();
    value["signature"] = serde_json::json!("0".repeat(128));
    let error = verify_manifest_signature(&value.to_string(), &public).unwrap_err();
    assert!(error.contains(PUBLIC_KEY_ENV), "{error}");
    value["signature"] = serde_json::json!("abcd");
    let error = verify_manifest_signature(&value.to_string(), &public).unwrap_err();
    assert!(error.contains("128 hex"), "{error}");
    let (other_key, other_public) = generate_key_pair().unwrap();
    let (other_signed, _) = sign_manifest_text(&text, &other_key).unwrap();
    assert!(verify_manifest_signature(&other_signed, &public).is_err());
    assert!(verify_manifest_signature(&signed, &other_public).is_err());
}

#[test]
fn public_key_pin_parses_hex_with_separators() {
    let key = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    assert_eq!(normalize_public_key(key), Some(key.to_string()));
    assert_eq!(
        normalize_public_key(&key.to_uppercase()),
        Some(key.to_string())
    );
    assert_eq!(
        normalize_public_key(
            "01234567 89abcdef 01234567 89abcdef 01234567 89abcdef 01234567 89abcdef"
        )
        .as_deref(),
        Some(key)
    );
    assert_eq!(parse_public_key_pin(None).unwrap(), None);
    assert_eq!(parse_public_key_pin(Some("  ")).unwrap(), None);
    assert_eq!(
        parse_public_key_pin(Some(key)).unwrap(),
        Some(key.to_string())
    );
    for bad in ["bogus", &"a".repeat(63), &"g".repeat(64)] {
        let error = parse_public_key_pin(Some(bad)).unwrap_err();
        assert!(error.contains(PUBLIC_KEY_ENV), "{error}");
    }
    assert!(normalize_public_key(&"a".repeat(63)).is_none());
}

#[test]
fn check_verified_enforces_the_manifest_signature_pin() {
    let dir = tempfile::tempdir().unwrap();
    let (key, public) = generate_key_pair().unwrap();
    let hash = "a".repeat(64);
    let manifest_path = dir.path().join("latest.json");
    let source = manifest_path.to_string_lossy().into_owned();
    let unsigned =
        format!(r#"{{"version":"0.2.0","portable":{{"url":"a.zip","sha256":"{hash}"}}}}"#);
    fs::write(&manifest_path, &unsigned).unwrap();

    // Without a public key pin the unsigned manifest is still accepted.
    assert!(matches!(
        check_verified(&source, "0.1.0", None, None).unwrap(),
        CheckOutcome::Available(_)
    ));
    // With a pin, a manifest without "signature" is refused before any download.
    let error = check_verified(&source, "0.1.0", None, Some(&public)).unwrap_err();
    assert!(error.contains("signature"), "{error}");

    let (signed, _) = sign_manifest_text(&unsigned, &key).unwrap();
    fs::write(&manifest_path, &signed).unwrap();
    assert!(matches!(
        check_verified(&source, "0.1.0", None, Some(&public)).unwrap(),
        CheckOutcome::Available(_)
    ));
    let (_, other_public) = generate_key_pair().unwrap();
    let error = check_verified(&source, "0.1.0", None, Some(&other_public)).unwrap_err();
    assert!(error.contains("does not match"), "{error}");
    // An invalid pin fails before the manifest is read.
    let error = check_verified(&source, "0.1.0", None, Some("bogus")).unwrap_err();
    assert!(error.contains(PUBLIC_KEY_ENV), "{error}");
    // Up-to-date manifests are verified against the pin as well.
    let error = check_verified(&source, "0.2.0", None, Some(&other_public)).unwrap_err();
    assert!(error.contains("does not match"), "{error}");
    // Both pins can be combined: the signer pin is checked after the signature.
    let pinned_signer = "A".repeat(40);
    let with_signer = format!(
        r#"{{"version":"0.2.0","signer":"{pinned_signer}","portable":{{"url":"a.zip","sha256":"{hash}"}}}}"#
    );
    let (signed_with_signer, _) = sign_manifest_text(&with_signer, &key).unwrap();
    fs::write(&manifest_path, &signed_with_signer).unwrap();
    assert!(matches!(
        check_verified(&source, "0.1.0", Some(&pinned_signer), Some(&public)).unwrap(),
        CheckOutcome::Available(_)
    ));
    assert!(check_verified(&source, "0.1.0", Some(&"B".repeat(40)), Some(&public)).is_err());
}

#[test]
fn manifest_key_files_round_trip_and_refuse_overwrite() {
    let dir = tempfile::tempdir().unwrap();
    let key_path = dir.path().join("update-sign.key");
    let public = write_new_private_key(&key_path).unwrap();
    assert!(key_path.is_file());
    assert_eq!(public.len(), 64);
    assert!(write_new_private_key(&key_path).is_err());
    assert_eq!(
        public_key_of_private_key(&fs::read(&key_path).unwrap()).unwrap(),
        public
    );

    let manifest = dir.path().join("latest.json");
    let text = format!(
        r#"{{"version":"0.2.0","portable":{{"url":"a.zip","sha256":"{}"}}}}"#,
        "a".repeat(64)
    );
    fs::write(&manifest, &text).unwrap();
    assert_eq!(sign_manifest_file(&manifest, &key_path).unwrap(), public);
    verify_manifest_file(&manifest, &public).unwrap();
    // Signing again replaces the signature instead of signing the old one.
    assert_eq!(sign_manifest_file(&manifest, &key_path).unwrap(), public);
    verify_manifest_file(&manifest, &public).unwrap();
    let signed = fs::read_to_string(&manifest).unwrap();
    assert_eq!(signed.matches("\"signature\"").count(), 1, "{signed}");
}
