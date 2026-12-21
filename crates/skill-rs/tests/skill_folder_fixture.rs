//! The add-skill folder filter, case by case.
//!
//! `fixtures/skill_folder.json` is what `gen_skill_folder.mjs` recorded from the
//! real `AddSkillDialog.jsx` helper source running against fake browser files:
//! which relative paths are read, skipped or ignored, how text is decoded, and
//! when the dialog reports no readable files.

use serde_json::Value;
use skill_rs::{FolderReadError, read_folder_source};
use std::fs;
use std::path::Path;

fn fixture() -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/skill_folder.json");
    let text = fs::read_to_string(&path).expect("skill_folder.json");
    serde_json::from_str(&text).expect("skill_folder.json parses")
}

fn decode_hex(hex: &str) -> Vec<u8> {
    (0..hex.len() / 2)
        .map(|index| u8::from_str_radix(&hex[index * 2..index * 2 + 2], 16).expect("hex"))
        .collect()
}

#[test]
fn folder_reading_matches_the_dialog_filter() {
    let fixture = fixture();
    let cases = fixture["cases"].as_array().expect("cases");
    assert!(!cases.is_empty(), "no cases");

    for case in cases {
        let label = case["label"].as_str().unwrap_or_default();
        let directory = tempfile::tempdir().expect("tempdir");
        let top = case["top"].as_str().unwrap_or("demo");
        let folder = directory.path().join(top);
        fs::create_dir_all(&folder).expect("folder");
        for file in case["files"].as_array().expect("files") {
            let relative = file[0].as_str().expect("relative");
            let path = folder.join(relative);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).expect("parent");
            }
            fs::write(&path, decode_hex(file[1].as_str().expect("hex"))).expect("write");
        }

        let expected = &case["expected"];
        let got = read_folder_source(&folder.to_string_lossy());
        if expected.is_null() {
            assert!(
                matches!(got, Ok(None)),
                "{label}: expected no files, got {got:?}"
            );
            continue;
        }
        if let Some(error) = expected.get("error").and_then(Value::as_str) {
            assert_eq!(error, "no-readable-files", "{label}: fixture error");
            assert_eq!(
                got,
                Err(FolderReadError::NoTextFiles),
                "{label}: expected no readable files"
            );
            continue;
        }
        let source = got
            .unwrap_or_else(|error| panic!("{label}: unexpected error {error:?}"))
            .unwrap_or_else(|| panic!("{label}: expected files"));
        assert_eq!(
            source.name,
            expected["name"].as_str().unwrap_or_default(),
            "{label}: skill name"
        );
        let mut got_files: Vec<(String, String)> = source
            .files
            .iter()
            .map(|file| (file.path.clone(), file.content.clone()))
            .collect();
        got_files.sort();
        let want_files: Vec<(String, String)> = expected["files"]
            .as_array()
            .expect("expected files")
            .iter()
            .map(|file| {
                (
                    file["path"].as_str().unwrap_or_default().to_string(),
                    file["content"].as_str().unwrap_or_default().to_string(),
                )
            })
            .collect();
        assert_eq!(got_files, want_files, "{label}: files");
    }
}
