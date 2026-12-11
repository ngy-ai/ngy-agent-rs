//! The two write routes of the skills library, case by case.
//!
//! `fixtures/skills_write.json` is what `gen_skills_write.py` recorded from the real
//! `TestClient`: a seeded folder tree, the request, the status and body, and **the
//! whole tree afterwards** — folders, and every file's bytes in hex. Each case is
//! replayed in a temporary folder of its own, so a copied byte, a missing empty
//! folder and a skill that should have been deleted are all visible in one compare.

use serde_json::{Value, json};
use skill_rs::{SkillRoot, delete_skill_from_roots, import_into_roots, import_skill};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

fn fixture() -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/skills_write.json");
    let text = fs::read_to_string(&path).expect("skills_write.json");
    serde_json::from_str(&text).expect("skills_write.json parses")
}

/// Put `<base>` back and spell the separators the way this file system does.
fn substitute(text: &str, base: &Path) -> String {
    let base = base.to_string_lossy().into_owned();
    let replaced = text.replace("<base>", &base);
    let sep = std::path::MAIN_SEPARATOR;
    replaced.replace('/', &sep.to_string()).replace('\\', &sep.to_string())
}

/// The comparison itself is separator-blind: both sides are read as POSIX paths.
fn posix(text: &str) -> String {
    text.replace('\\', "/")
}

fn plant(base: &Path, tree: &Value) {
    // A case may plant folders only (`empty folder becomes an empty skill`), so
    // both halves are optional.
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
            other => {
                let hex = other["hex"].as_str().expect("hex content");
                (0..hex.len() / 2)
                    .map(|index| u8::from_str_radix(&hex[index * 2..index * 2 + 2], 16).expect("hex"))
                    .collect()
            }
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

#[test]
fn skill_writes_match_the_routes() {
    let fixture = fixture();
    let cases = fixture["cases"].as_array().expect("cases");
    assert!(!cases.is_empty(), "no cases");

    for case in cases {
        let label = case["label"].as_str().unwrap_or_default();
        let directory = tempfile::tempdir().expect("tempdir");
        let base = directory.path().join("tree");
        fs::create_dir_all(&base).expect("base");

        plant(&base, &case["tree"]);

        let roots: Vec<SkillRoot> = case["roots"]
            .as_array()
            .expect("roots")
            .iter()
            .map(|entry| SkillRoot {
                // The fixture names the roots `root0` / `root1`; they are folders of
                // the case's own base, so they move with it.
                path: base
                    .join(entry[0].as_str().unwrap_or_default())
                    .to_string_lossy()
                    .into_owned(),
                is_default: entry[1].as_bool().unwrap_or(false),
            })
            .collect();

        let request = &case["request"];
        let expected = &case["expected"];
        let got = match case["op"].as_str().expect("op") {
            "import" => {
                let source = substitute(request["source_path"].as_str().expect("source"), &base);
                let root = substitute(request["root"].as_str().unwrap_or(""), &base);
                match import_into_roots(&roots, &root, &source) {
                    Ok(skill) => json!({
                        "status": 200,
                        "value": {"name": skill.name, "path": posix(&skill.path)},
                    }),
                    Err(error) => json!({"status": error.status(), "reason": error.reason()}),
                }
            }
            "delete" => {
                let name = request["name"].as_str().expect("name");
                let root = substitute(request["root"].as_str().unwrap_or(""), &base);
                match delete_skill_from_roots(&roots, name, &root) {
                    Ok(()) => json!({
                        "status": 200,
                        "value": {"name": name, "deleted": true},
                    }),
                    Err(error) => json!({"status": error.status(), "reason": error.reason()}),
                }
            }
            other => panic!("{label}: unknown op {other}"),
        };

        assert_eq!(
            got["status"], expected["status"],
            "{label}: status (got {got})"
        );
        if expected["ok"].as_bool().unwrap_or(false) {
            let mut want = expected["value"].clone();
            if let Some(path) = want["path"].as_str() {
                want["path"] = Value::String(posix(&substitute(path, &base)));
            }
            assert_eq!(got["value"], want, "{label}: response");
        } else {
            // The route's sentence is English and the window's is Chinese; the
            // fixture keeps the former for the record, the port answers the latter.
            assert_eq!(got["reason"], expected["reason"], "{label}: reason");
        }

        assert_eq!(
            snapshot(&base),
            case["after"],
            "{label}: the tree afterwards"
        );
    }
}

/// The guards that a URL cannot express: the route never sees a name with a
/// separator, because Starlette does not match one, so only the function stands
/// between a caller and "delete the root's parent".
#[test]
fn a_skill_must_be_a_direct_child_of_its_root() {
    let directory = tempfile::tempdir().expect("tempdir");
    let root: PathBuf = directory.path().join("root");
    fs::create_dir_all(root.join("inside")).expect("inside");
    fs::write(root.join("loose.md"), "x").expect("file");
    let root = root.to_string_lossy().into_owned();
    let roots = vec![SkillRoot {
        path: root.clone(),
        is_default: true,
    }];

    assert!(skill_rs::resolve_skill_dir(&root, "inside").is_some());
    for name in ["..", ".", "", "a/b", "a\\b", "loose.md", "missing"] {
        assert!(
            skill_rs::resolve_skill_dir(&root, name).is_none(),
            "resolve_skill_dir accepted {name:?}"
        );
        assert_eq!(
            delete_skill_from_roots(&roots, name, ""),
            Err(skill_rs::DeleteError::NotFound),
            "delete accepted {name:?}"
        );
    }
    // Nothing above touched the folder.
    assert!(Path::new(&root).join("inside").is_dir());

    // A blank root is not "any root": it is the route's "no filter".
    assert!(skill_rs::find_skill_dir(&roots, "inside", "").is_some());
    assert!(skill_rs::find_skill_dir(&roots, "inside", "E:/other").is_none());
}

#[test]
fn refusals_speak_the_windows_language() {
    assert_eq!(import_skill("", "E:/x").unwrap_err().status(), 400);
    assert_eq!(import_into_roots(&[], "", "E:/x").unwrap_err().status(), 400);
    assert_eq!(
        import_skill("", "E:/x").unwrap_err().detail(),
        "没有配置技能根文件夹。"
    );
    assert_eq!(import_skill("E:/root", "E:/missing").unwrap_err().status(), 404);
    assert_eq!(
        import_skill("E:/root", "E:/missing").unwrap_err().detail(),
        "源文件夹不存在。"
    );
    assert_eq!(skill_rs::DeleteError::NotFound.status(), 404);
}
