//! The skills search box, judged against the JavaScript it replaces.

use crate::*;

/// The skills page's search box, judged against the JavaScript it replaces.
///
/// The same oracle as the memories box: the source filters in the browser, so
/// `gen_skill_search.mjs` pulls `matchesKeyword` and `SkillManager.jsx`'s
/// `SEARCH_SCOPE_FIELDS` out of the .jsx by text, evaluates them in node, and records
/// what they returned for the 28 skills the real scanner found on this machine. Four
/// scopes times 32 needles — the empty one, a whitespace-only one, case-only
/// differences, a needle that lives only in a description, one that lives only in a
/// path, a folder name two roots share, and text that would be a pattern in a regex
/// engine but is plain here.
#[cfg(test)]
mod skill_search {
    use super::*;
    use std::path::PathBuf;

    fn fixture() -> serde_json::Value {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("dao-rs")
            .join("fixtures")
            .join("skill_search.json");
        let text = std::fs::read_to_string(path).expect("dao-rs/fixtures/skill_search.json");
        serde_json::from_str(&text).expect("fixture is JSON")
    }

    fn skill_from(value: &serde_json::Value) -> Skill {
        let text = |field: &str| value[field].as_str().unwrap_or_default().to_string();
        Skill {
            name: text("name"),
            display_name: text("display_name"),
            description: text("description"),
            path: text("path"),
            root: text("root"),
        }
    }

    fn corpus(fixture: &serde_json::Value) -> Vec<Skill> {
        fixture["skills"]
            .as_array()
            .expect("skills")
            .iter()
            .map(skill_from)
            .collect()
    }

    #[test]
    fn keyword_results_match_the_javascript() {
        let fixture = fixture();
        let skills = corpus(&fixture);

        // The scope ids and their field lists come from the fixture, not from the
        // enum, so a scope added on one side and not the other fails here rather than
        // silently reading the wrong field.
        let scopes = fixture["scopes"].as_array().expect("scopes");
        assert_eq!(scopes.len(), SkillScope::OPTIONS.len());
        for (scope, recorded) in SkillScope::OPTIONS.iter().zip(scopes) {
            assert_eq!(scope.0.id(), recorded["id"].as_str().unwrap_or(""));
            let fields: Vec<&str> = recorded["fields"]
                .as_array()
                .expect("fields")
                .iter()
                .map(|field| field.as_str().unwrap_or(""))
                .collect();
            assert_eq!(
                scope.0.field_names(),
                fields.as_slice(),
                "scope {}",
                scope.0.id()
            );
        }

        let mut seen = 0;
        for case in fixture["cases"].as_array().expect("cases") {
            let keyword = case["keyword"].as_str().expect("keyword");
            let scope = SkillScope::from_id(case["scope"].as_str().expect("scope"));
            let expected: Vec<&str> = case["hits"]
                .as_array()
                .expect("hits")
                .iter()
                .map(|hit| hit.as_str().unwrap_or(""))
                .collect();
            let got: Vec<&str> = skills
                .iter()
                .filter(|skill| skill_matches(keyword, scope, skill))
                .map(|skill| skill.path.as_str())
                .collect();
            assert_eq!(
                got,
                expected,
                "keyword {keyword:?} scope {}",
                case["scope"].as_str().unwrap_or("")
            );
            seen += 1;
        }
        assert_eq!(
            seen,
            fixture["keywords"].as_array().expect("keywords").len() * SkillScope::OPTIONS.len()
        );
    }

    /// A scope id the enum does not know falls back to `all`, which is what a chip row
    /// does when its stored value is gone: it falls back to the first option.
    #[test]
    fn unknown_scope_ids_fall_back_to_all() {
        for id in ["", "NAME", "root", " path "] {
            assert_eq!(SkillScope::from_id(id), SkillScope::All, "{id:?}");
        }
        for (scope, _) in SkillScope::OPTIONS {
            assert_eq!(SkillScope::from_id(scope.id()), scope);
        }
    }

    /// `all` lists `root`, and every scanned path is that root plus the folder — so
    /// the field can never change an answer. Pinned rather than dropped: the day the
    /// scanner produces a path outside its root, this fails and the `all` list has to
    /// be read again.
    #[test]
    fn the_root_field_cannot_change_an_answer() {
        let fixture = fixture();
        let skills = corpus(&fixture);
        assert!(!skills.is_empty());
        for skill in &skills {
            assert!(
                skill.path.starts_with(&skill.root),
                "{} is not under {}",
                skill.path,
                skill.root
            );
        }
        for case in fixture["cases"].as_array().expect("cases") {
            let keyword = case["keyword"].as_str().expect("keyword");
            for skill in &skills {
                let with_root = skill_matches(keyword, SkillScope::All, skill);
                let without_root = keyword_matches(
                    keyword,
                    &[
                        skill.display_name.as_str(),
                        skill.name.as_str(),
                        skill.description.as_str(),
                        skill.path.as_str(),
                    ],
                );
                assert_eq!(with_root, without_root, "{keyword:?} {}", skill.path);
            }
        }
    }
}
