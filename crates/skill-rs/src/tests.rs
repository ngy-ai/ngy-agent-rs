//! The module's tests: the roots, the frontmatter, and the three write paths.
//!
//! Split out of lib.rs by the size rule; the module itself is unchanged.

use super::*;
use serde_json::Value;

/// `dao-rs/fixtures/skills.json`, produced by `fixtures/gen_skills.py` from the
/// real scanner.
fn fixture() -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../dao-rs/fixtures/skills.json");
    let text = fs::read_to_string(&path).expect("skills.json");
    serde_json::from_str(&text).expect("skills.json parses")
}

fn to_json<T: Serialize>(value: &T) -> Value {
    serde_json::to_value(value).expect("serializes")
}

/// Rebuild a recorded tree under `base` and answer the substituted roots.
///
/// The fixture keys paths as `<rootN>/…`; the scan has to see real folders, so
/// every key is mapped onto `base` before it is created. Returns the roots with
/// their real spelling, which is what `list_skills_in_roots` is handed.
fn plant(base: &Path, tree: &Value) -> Vec<SkillRoot> {
    let roots: Vec<String> = tree["roots"]
        .as_array()
        .expect("roots")
        .iter()
        .map(|root| root.as_str().unwrap_or_default().to_string())
        .collect();
    let planted: Vec<String> = roots
        .iter()
        .enumerate()
        .map(|(index, _)| base.join(format!("root{index}")).to_string_lossy().into_owned())
        .collect();

    // Empty roots are recorded because a folder that exists and holds nothing
    // answers differently from one that does not exist — in the log, not in the
    // answer, so a test that skipped it could not tell the two apart.
    for dir in tree["dirs"].as_array().expect("dirs") {
        let dir = dir.as_str().unwrap_or_default();
        let target = to_local(&substitute(dir, &roots, &planted));
        assert!(
            !target.is_empty() && !target.contains('<'),
            "dir {dir:?} became {target:?}"
        );
        fs::create_dir_all(&target).expect("create dir");
    }
    for (key, text) in tree["files"].as_object().expect("files") {
        let relative = to_local(&substitute(key, &roots, &planted));
        let path = Path::new(&relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create parent");
        }
        fs::write(path, text.as_str().unwrap_or_default()).expect("write file");
    }
    // A skill folder with no candidate file (`epsilon`) is a skill too: its name
    // is the display name and its description is empty.
    for skill in tree["skills"].as_array().expect("skills") {
        let path = to_local(&substitute(
            skill["path"].as_str().unwrap_or_default(),
            &roots,
            &planted,
        ));
        fs::create_dir_all(path).expect("create skill dir");
    }

    planted
        .into_iter()
        .enumerate()
        .map(|(index, path)| SkillRoot {
            path,
            is_default: index == 0,
        })
        .collect()
}

/// The fixture records Windows-style paths because that is what the dump saw;
/// a test on another platform has to spell them the way its own file system does.
fn to_local(path: &str) -> String {
    let sep = std::path::MAIN_SEPARATOR;
    path.replace('/', &sep.to_string())
        .replace('\\', &sep.to_string())
}

fn substitute(text: &str, from: &[String], to: &[String]) -> String {
    for (index, prefix) in from.iter().enumerate() {
        if text == prefix.as_str() {
            return to[index].clone();
        }
        for sep in ['\\', '/'] {
            let head = format!("{prefix}{sep}");
            if let Some(tail) = text.strip_prefix(&head) {
                return format!("{}{sep}{tail}", to[index]);
            }
        }
    }
    text.to_string()
}

/// Put the planted prefix back, so the answer is comparable with the fixture.
fn unplant(skills: &[Skill], planted: &[String], roots: &[String]) -> Vec<Value> {
    skills
        .iter()
        .map(|skill| {
            let mut row = to_json(skill);
            for (index, prefix) in planted.iter().enumerate() {
                if skill.root == *prefix {
                    row["root"] = Value::String(roots[index].clone());
                }
                for sep in ['\\', '/'] {
                    let head = format!("{prefix}{sep}");
                    if let Some(tail) = skill.path.strip_prefix(&head) {
                        row["path"] = Value::String(format!("{}{sep}{tail}", roots[index]));
                    }
                }
            }
            row
        })
        .collect()
}

#[test]
fn normalize_matches_python() {
    let fixture = fixture();
    for case in fixture["normalize_cases"].as_array().expect("cases") {
        let entries: Vec<SkillRoot> = case["entries"]
            .as_array()
            .expect("entries")
            .iter()
            .map(|entry| SkillRoot {
                path: entry["path"].as_str().unwrap_or_default().to_string(),
                is_default: entry["is_default"].as_bool().unwrap_or(false),
            })
            .collect();
        assert_eq!(
            to_json(&normalize_roots(&entries)),
            case["expected"],
            "{}",
            case["label"].as_str().unwrap_or_default()
        );
    }
}

/// Plant one recorded tree, scan it, and compare every field the fixture holds.
fn assert_scan(tree: &Value, label: &str) {
    let base = tempfile::tempdir().expect("tempdir");
    let planted = plant(base.path(), tree);
    let planted_paths: Vec<String> = planted.iter().map(|root| root.path.clone()).collect();
    let roots: Vec<String> = tree["roots"]
        .as_array()
        .expect("roots")
        .iter()
        .map(|root| root.as_str().unwrap_or_default().to_string())
        .collect();
    let skills = list_skills_in_roots(&planted);
    assert_eq!(
        Value::Array(unplant(&skills, &planted_paths, &roots)),
        tree["skills"],
        "{label}"
    );
}

#[test]
fn live_scan_matches_python() {
    let fixture = fixture();
    assert_scan(&fixture["live"], "live tree");
}

#[test]
fn synthetic_scan_matches_python() {
    let fixture = fixture();
    assert_scan(&fixture["synthetic"], "synthetic tree");
}

#[test]
fn frontmatter_edges() {
    // An unterminated block discards the mapping and keeps the document, so the
    // first body line is the opening delimiter.
    let (meta, body) = split_frontmatter("---\nname: x\n\nbody\n");
    assert!(meta.is_empty());
    assert_eq!(first_body_line(&body), "---");
    // Values lose surrounding quotes of either style, keys are lower-cased, and
    // only the first colon separates.
    let (meta, _) = split_frontmatter("---\nName: \"A: b\"\ndescription: 'x'\n---\n");
    assert_eq!(meta.get("name").map(String::as_str), Some("A: b"));
    assert_eq!(meta.get("description").map(String::as_str), Some("x"));
    // A heading is never the description, and neither is an empty line.
    assert_eq!(first_body_line("\n\n# Title\n\nreal line\n"), "real line");
}

#[test]
fn resolution_order() {
    let stored = vec![SkillRoot {
        path: "E:/stored".to_string(),
        is_default: true,
    }];
    assert_eq!(
        resolve_roots(Some(&stored), Some("E:/env"), "E:/default")[0].path,
        "E:/stored"
    );
    // `[]` is falsy in the source, so the environment variable wins next.
    assert_eq!(
        resolve_roots(Some(&[]), Some("E:/a;E:/b"), "E:/default")[0].path,
        "E:/a"
    );
    assert_eq!(
        resolve_roots(None, Some("   "), "E:/default")[0].path,
        "E:/default"
    );
    assert_eq!(resolve_root(&resolve_roots(None, None, "E:/default")), "E:/default");
}
