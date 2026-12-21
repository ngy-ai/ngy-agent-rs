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
        .map(|(index, _)| {
            base.join(format!("root{index}"))
                .to_string_lossy()
                .into_owned()
        })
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
    assert_eq!(
        resolve_root(&resolve_roots(None, None, "E:/default")),
        "E:/default"
    );
}

fn tree_response(tree: &Value) -> (u16, Vec<u8>) {
    (200, tree.to_string().into_bytes())
}

/// The real shape reported for `.../longbridge/gpui-kit/tree/main/skills/`:
/// several skill folders under one directory, each with its own SKILL.md.
#[test]
fn github_directory_with_multiple_skills_imports_each() {
    let tree = serde_json::json!({
        "tree": [
            {"path": "skills/gpui-kit/SKILL.md", "type": "blob"},
            {"path": "skills/gpui-kit/assets/icon.txt", "type": "blob"},
            {"path": "skills/gpui-kit-design-guides/SKILL.md", "type": "blob"},
            {"path": "skills/gpui-kit-design-guides/guides/button.md", "type": "blob"},
            {"path": "README.md", "type": "blob"}
        ]
    });
    let fetcher = |url: &str| -> Result<(u16, Vec<u8>), String> {
        Ok(match url {
            "https://api.github.com/repos/longbridge/gpui-kit/git/trees/main?recursive=1" => {
                tree_response(&tree)
            }
            "https://raw.githubusercontent.com/longbridge/gpui-kit/main/skills/gpui-kit/SKILL.md" => {
                (200, b"kit".to_vec())
            }
            "https://raw.githubusercontent.com/longbridge/gpui-kit/main/skills/gpui-kit/assets/icon.txt" => {
                (200, b"icon".to_vec())
            }
            "https://raw.githubusercontent.com/longbridge/gpui-kit/main/skills/gpui-kit-design-guides/SKILL.md" => {
                (200, b"guides".to_vec())
            }
            "https://raw.githubusercontent.com/longbridge/gpui-kit/main/skills/gpui-kit-design-guides/guides/button.md" => {
                (200, b"button".to_vec())
            }
            _ => (404, Vec::new()),
        })
    };
    let skills = github_url_to_skills_with(
        "https://github.com/longbridge/gpui-kit/tree/main/skills/",
        "",
        "",
        "",
        &fetcher,
    )
    .expect("both skills resolve");
    assert_eq!(skills.len(), 2);
    assert_eq!(skills[0].name, "gpui-kit");
    assert_eq!(skills[0].source_ref, "main");
    assert_eq!(
        skills[0].files,
        vec![
            SkillFile {
                path: "SKILL.md".to_string(),
                content: "kit".to_string(),
            },
            SkillFile {
                path: "assets/icon.txt".to_string(),
                content: "icon".to_string(),
            },
        ]
    );
    assert_eq!(skills[1].name, "gpui-kit-design-guides");
    assert_eq!(
        skills[1].files,
        vec![
            SkillFile {
                path: "SKILL.md".to_string(),
                content: "guides".to_string(),
            },
            SkillFile {
                path: "guides/button.md".to_string(),
                content: "button".to_string(),
            },
        ]
    );
}

#[test]
fn github_directory_with_one_skill_keeps_the_name_override() {
    let tree = serde_json::json!({
        "tree": [
            {"path": "skills/demo/SKILL.md", "type": "blob"},
            {"path": "skills/demo/docs/a.md", "type": "blob"}
        ]
    });
    let fetcher = |url: &str| -> Result<(u16, Vec<u8>), String> {
        Ok(match url {
            "https://api.github.com/repos/owner/repo/git/trees/main?recursive=1" => {
                tree_response(&tree)
            }
            "https://raw.githubusercontent.com/owner/repo/main/skills/demo/SKILL.md" => {
                (200, b"demo".to_vec())
            }
            "https://raw.githubusercontent.com/owner/repo/main/skills/demo/docs/a.md" => {
                (200, b"a".to_vec())
            }
            _ => (404, Vec::new()),
        })
    };
    let skills = github_url_to_skills_with(
        "https://github.com/owner/repo/tree/main/skills",
        "chosen-name",
        "",
        "",
        &fetcher,
    )
    .expect("one skill");
    assert_eq!(skills.len(), 1);
    assert_eq!(skills[0].name, "chosen-name");
    assert_eq!(skills[0].files.len(), 2);
}

#[test]
fn github_directory_without_a_skill_keeps_the_refusal() {
    let tree = serde_json::json!({
        "tree": [{"path": "skills/README.md", "type": "blob"}]
    });
    let fetcher = |url: &str| -> Result<(u16, Vec<u8>), String> {
        Ok(match url {
            "https://api.github.com/repos/owner/repo/git/trees/main?recursive=1" => {
                tree_response(&tree)
            }
            _ => (404, Vec::new()),
        })
    };
    let error = github_url_to_skills_with(
        "https://github.com/owner/repo/tree/main/skills",
        "",
        "",
        "",
        &fetcher,
    )
    .expect_err("no SKILL.md");
    assert_eq!(
        error.detail(),
        "The directory does not resolve to exactly one skill; open the specific \
         skill subdirectory (the one that contains its SKILL.md) and import that."
    );
}

#[test]
fn installing_several_skills_writes_all_or_rolls_back() {
    let directory = tempfile::tempdir().expect("tempdir");
    let root = directory.path().to_string_lossy().into_owned();
    let roots = vec![SkillRoot {
        path: root.clone(),
        is_default: true,
    }];
    let skill = |text: &str| {
        vec![SkillFile {
            path: "SKILL.md".to_string(),
            content: text.to_string(),
        }]
    };
    let a = skill("a");
    let b = skill("b");
    let c = skill("c");

    // A pre-existing b makes the second install conflict; the first a must not stay.
    install_into_roots(&roots, "", "b", &b).expect("seed b");
    let error = install_skills_into_roots(&roots, "", &[("a", &a), ("b", &b)])
        .expect_err("b already exists");
    assert_eq!(error.detail(), "Skill 'b' already exists.");
    assert!(!Path::new(&root).join("a").exists(), "a was rolled back");
    assert!(Path::new(&root).join("b").join("SKILL.md").is_file());

    let installed =
        install_skills_into_roots(&roots, "", &[("a", &a), ("c", &c)]).expect("no conflict");
    assert_eq!(installed.len(), 2);
    assert!(Path::new(&root).join("a").join("SKILL.md").is_file());
    assert!(Path::new(&root).join("c").join("SKILL.md").is_file());
}

#[test]
fn multi_skill_install_rolls_back_when_one_skill_holds_a_nested_skill_file() {
    let tree = serde_json::json!({
        "tree": [
            {"path": "skills/a-ok/SKILL.md", "type": "blob"},
            {"path": "skills/z-nested/SKILL.md", "type": "blob"},
            {"path": "skills/z-nested/docs/SKILL.md", "type": "blob"}
        ]
    });
    let fetcher = |url: &str| -> Result<(u16, Vec<u8>), String> {
        Ok(match url {
            "https://api.github.com/repos/owner/repo/git/trees/main?recursive=1" => {
                tree_response(&tree)
            }
            "https://raw.githubusercontent.com/owner/repo/main/skills/a-ok/SKILL.md" => {
                (200, b"a".to_vec())
            }
            "https://raw.githubusercontent.com/owner/repo/main/skills/z-nested/SKILL.md" => {
                (200, b"z".to_vec())
            }
            "https://raw.githubusercontent.com/owner/repo/main/skills/z-nested/docs/SKILL.md" => {
                (200, b"nested".to_vec())
            }
            _ => (404, Vec::new()),
        })
    };
    let skills = github_url_to_skills_with(
        "https://github.com/owner/repo/tree/main/skills",
        "",
        "",
        "",
        &fetcher,
    )
    .expect("two skill directories");
    assert_eq!(skills.len(), 2);

    let directory = tempfile::tempdir().expect("tempdir");
    let root = directory.path().to_string_lossy().into_owned();
    let roots = vec![SkillRoot {
        path: root.clone(),
        is_default: true,
    }];
    let entries: Vec<(&str, &[SkillFile])> = skills
        .iter()
        .map(|skill| (skill.name.as_str(), skill.files.as_slice()))
        .collect();
    let error = install_skills_into_roots(&roots, "", &entries).expect_err("z-nested is invalid");
    assert_eq!(error.status(), 400);
    assert!(
        !Path::new(&root).join("a-ok").exists(),
        "a-ok was rolled back"
    );
    assert!(!Path::new(&root).join("z-nested").exists());
}
