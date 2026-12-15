//! The three add-skill install surfaces, case by case.
//!
//! `fixtures/skills_install.json` is what `gen_skill_install.py` recorded from the
//! real `TestClient` (GitHub network calls replaced by a fake fetcher, everything
//! else real): seeded folder tree, request, status/body, and the whole tree
//! afterwards. Each case is replayed in its own temporary folder so a stray file,
//! a missing cleanup or a changed write is visible in one snapshot compare.

use serde_json::{Value, json};
use skill_rs::{
    SkillFile, SkillRoot, github_url_to_files_with, install_into_roots, install_skill_files,
    zip_bytes_to_files,
};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

fn fixture() -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/skills_install.json");
    let text = fs::read_to_string(&path).expect("skills_install.json");
    serde_json::from_str(&text).expect("skills_install.json parses")
}

fn substitute(text: &str, base: &Path) -> String {
    let base = base.to_string_lossy().into_owned();
    let replaced = text.replace("<base>", &base);
    let sep = std::path::MAIN_SEPARATOR;
    replaced.replace('/', &sep.to_string()).replace('\\', &sep.to_string())
}

fn posix(text: &str) -> String {
    text.replace('\\', "/")
}

fn decode_hex(hex: &str) -> Vec<u8> {
    (0..hex.len() / 2)
        .map(|index| u8::from_str_radix(&hex[index * 2..index * 2 + 2], 16).expect("hex"))
        .collect()
}

fn plant(base: &Path, tree: &Value) {
    let no_dirs = Vec::new();
    let no_files = serde_json::Map::new();
    for directory in tree["dirs"].as_array().unwrap_or(&no_dirs) {
        let relative = substitute(directory.as_str().unwrap_or_default(), base);
        fs::create_dir_all(base.join(relative)).expect("create dir");
    }
    for (name, content) in tree["files"].as_object().unwrap_or(&no_files) {
        let path = base.join(substitute(name, base));
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create parent");
        }
        let bytes = match content {
            Value::String(text) => text.clone().into_bytes(),
            other => decode_hex(other["hex"].as_str().expect("hex content")),
        };
        fs::write(&path, bytes).expect("write file");
    }
}

fn walk(path: &Path, base: &Path, dirs: &mut Vec<String>, files: &mut BTreeMap<String, String>) {
    let Ok(entries) = fs::read_dir(path) else {
        return;
    };
    for entry in entries.filter_map(Result::ok) {
        let child = entry.path();
        let relative = child
            .strip_prefix(base)
            .expect("inside base")
            .to_string_lossy()
            .replace('\\', "/");
        if child.is_dir() {
            dirs.push(relative);
            walk(&child, base, dirs, files);
        } else if child.is_file() {
            let bytes = fs::read(&child).expect("read file");
            let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
            files.insert(relative, hex);
        }
    }
}

fn snapshot(base: &Path) -> Value {
    let mut dirs = Vec::new();
    let mut files = BTreeMap::new();
    walk(base, base, &mut dirs, &mut files);
    dirs.sort();
    json!({"dirs": dirs, "files": files})
}

fn files_from_request(request: &Value) -> Vec<SkillFile> {
    request["files"]
        .as_array()
        .expect("files")
        .iter()
        .map(|entry| SkillFile {
            path: entry["path"].as_str().unwrap_or_default().to_string(),
            content: entry["content"].as_str().unwrap_or_default().to_string(),
        })
        .collect()
}

fn outcome(result: Result<skill_rs::InstalledSkill, skill_rs::SourceError>) -> Value {
    match result {
        Ok(skill) => json!({
            "status": 200,
            "value": {"name": skill.name, "path": posix(&skill.path), "file_count": skill.file_count},
        }),
        Err(error) => json!({"status": error.status(), "reason": error.reason()}),
    }
}

fn file_stem(filename: &str) -> String {
    Path::new(filename)
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default()
}

#[test]
fn skill_installs_match_the_routes() {
    let fixture = fixture();
    let cases = fixture["cases"].as_array().expect("cases");
    assert!(!cases.is_empty(), "no cases");

    for case in cases {
        let label = case["label"].as_str().unwrap_or_default();
        let op = case["op"].as_str().expect("op");
        let directory = tempfile::tempdir().expect("tempdir");
        let base = directory.path().join("tree");
        fs::create_dir_all(&base).expect("base");
        plant(&base, &case["tree"]);

        let roots: Vec<SkillRoot> = case["roots"]
            .as_array()
            .expect("roots")
            .iter()
            .map(|entry| SkillRoot {
                path: base
                    .join(entry[0].as_str().unwrap_or_default())
                    .to_string_lossy()
                    .into_owned(),
                is_default: entry[1].as_bool().unwrap_or(false),
            })
            .collect();

        let request = &case["request"];
        let expected = &case["expected"];
        let requests: RefCell<Vec<String>> = RefCell::new(Vec::new());
        let got = match op {
            "install" => {
                let files = files_from_request(request);
                let root = substitute(request["root"].as_str().unwrap_or(""), &base);
                outcome(install_into_roots(
                    &roots,
                    &root,
                    request["name"].as_str().unwrap_or(""),
                    &files,
                ))
            }
            "install_lib" => {
                let files = files_from_request(request);
                let root = substitute(request["root"].as_str().unwrap_or(""), &base);
                outcome(install_skill_files(
                    &root,
                    request["name"].as_str().unwrap_or(""),
                    &files,
                ))
            }
            "upload" => {
                let zip = decode_hex(case["zip_hex"].as_str().expect("zip_hex"));
                let filename = request["filename"].as_str().unwrap_or("");
                let root = substitute(request["root"].as_str().unwrap_or(""), &base);
                match zip_bytes_to_files(&zip, &file_stem(filename), "") {
                    Ok((name, files)) => outcome(install_into_roots(&roots, &root, &name, &files)),
                    Err(error) => json!({"status": error.status(), "reason": error.reason()}),
                }
            }
            "github" => {
                let responses = request["responses"].as_object().expect("responses");
                let raise = request["raise"].as_str().unwrap_or("");
                let fetcher = |url: &str| -> Result<(u16, Vec<u8>), String> {
                    requests.borrow_mut().push(url.to_string());
                    if !raise.is_empty() {
                        return Err(raise.to_string());
                    }
                    let entry = responses.get(url);
                    let status = entry
                        .and_then(|value| value[0].as_u64())
                        .map(|value| value as u16)
                        .unwrap_or(404);
                    let body = match entry.map(|value| &value[1]) {
                        Some(Value::String(text)) => text.clone().into_bytes(),
                        Some(other) => decode_hex(other["hex"].as_str().unwrap_or("")),
                        None => Vec::new(),
                    };
                    Ok((status, body))
                };
                let root = substitute(request["root"].as_str().unwrap_or(""), &base);
                match github_url_to_files_with(
                    request["url"].as_str().unwrap_or(""),
                    request["name"].as_str().unwrap_or(""),
                    request["ref"].as_str().unwrap_or(""),
                    request["subdirectory"].as_str().unwrap_or(""),
                    &fetcher,
                ) {
                    Ok(skill) => outcome(install_into_roots(
                        &roots,
                        &root,
                        &skill.name,
                        &skill.files,
                    )),
                    Err(error) => json!({"status": error.status(), "reason": error.reason()}),
                }
            }
            other => panic!("{label}: unknown op {other}"),
        };

        if op == "github" {
            let want: Vec<String> = case["requests"]
                .as_array()
                .expect("requests")
                .iter()
                .map(|entry| entry.as_str().unwrap_or_default().to_string())
                .collect();
            assert_eq!(*requests.borrow(), want, "{label}: fetched URLs");
        }
        assert_eq!(
            got["status"], expected["status"],
            "{label}: status (got {got}, want {expected})"
        );
        if expected["ok"].as_bool().unwrap_or(false) {
            let mut want = expected["value"].clone();
            if let Some(path) = want["path"].as_str() {
                want["path"] = Value::String(posix(&substitute(path, &base)));
            }
            assert_eq!(got["value"], want, "{label}: response");
        } else {
            assert_eq!(got["reason"], expected["reason"], "{label}: reason");
        }
        assert_eq!(
            snapshot(&base),
            case["after"],
            "{label}: the tree afterwards"
        );
    }
}

#[test]
fn library_refusals_keep_the_source_sentences() {
    let cases = fixture();
    for case in cases["cases"].as_array().expect("cases") {
        if case["op"].as_str() != Some("install_lib") {
            continue;
        }
        let request = &case["request"];
        let files = files_from_request(request);
        let error = install_skill_files(
            request["root"].as_str().unwrap_or(""),
            request["name"].as_str().unwrap_or(""),
            &files,
        )
        .expect_err("library case must refuse");
        assert_eq!(
            error.detail(),
            case["expected"]["detail"].as_str().unwrap_or(""),
            "{}: detail",
            case["label"].as_str().unwrap_or("")
        );
    }
}

/// The bounded-size guards need payloads too large to keep in the JSON fixture;
/// the fixture pins the smaller rules and these construct the edge sizes.
#[test]
fn size_limits_are_enforced() {
    let directory = tempfile::tempdir().expect("tempdir");
    let root = directory.path().to_string_lossy().into_owned();
    let skill_md = SkillFile {
        path: "SKILL.md".to_string(),
        content: "x".to_string(),
    };

    let big = SkillFile {
        path: "big.txt".to_string(),
        content: "a".repeat(256 * 1024 + 1),
    };
    let error = install_skill_files(&root, "fresh", &[skill_md.clone(), big]).expect_err("too big");
    assert_eq!(
        error.detail(),
        "File 'big.txt' is larger than the 256 KiB per-file limit."
    );

    let mut files = vec![skill_md.clone()];
    for index in 0..9 {
        files.push(SkillFile {
            path: format!("part{index}.txt"),
            content: "a".repeat(240 * 1024),
        });
    }
    let error = install_skill_files(&root, "fresh", &files).expect_err("too total");
    assert_eq!(
        error.detail(),
        "The skill exceeds the 2 MiB total size limit."
    );

    let at_limit = SkillFile {
        path: "limit.txt".to_string(),
        content: "a".repeat(256 * 1024),
    };
    let installed = install_skill_files(&root, "fresh", &[skill_md, at_limit]).expect("at limit");
    assert_eq!(installed.file_count, 2);
    assert!(Path::new(&installed.path).join("limit.txt").is_file());
}
