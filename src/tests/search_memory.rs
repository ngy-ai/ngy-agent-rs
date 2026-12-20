//! The memories search box, judged against the JavaScript it replaces.

use crate::*;

/// The memories search box, judged against the JavaScript it replaces.
///
/// The filter runs in the browser in the source app (`matchesKeyword` over the
/// list already loaded), so the oracle cannot be a Python loader: `gen_memory_search.mjs`
/// evaluates the two .jsx declarations and records what they returned for the same
/// 19 real notes. Five scopes times 28 needles, including an empty needle, a
/// whitespace-only one, and needles that would be a pattern in a regex engine.
#[cfg(test)]
mod memory_search {
    use super::*;

    fn fixture() -> serde_json::Value {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("dao-rs")
            .join("fixtures")
            .join("memory_search.json");
        let text = std::fs::read_to_string(path).expect("dao-rs/fixtures/memory_search.json");
        serde_json::from_str(&text).expect("fixture is JSON")
    }

    /// The fixture records what the five fields held; the search reads no other
    /// column, so the timestamps are left empty rather than invented.
    fn memory_from(value: &serde_json::Value) -> Memory {
        let text = |field: &str| value[field].as_str().unwrap_or_default().to_string();
        Memory {
            memory_id: text("memory_id"),
            name: text("name"),
            kind: text("type"),
            description: text("description"),
            body: text("body"),
            source_task_id: String::new(),
            created_at: String::new(),
            updated_at: String::new(),
        }
    }

    #[test]
    fn keyword_results_match_the_javascript() {
        let fixture = fixture();
        let memories: Vec<Memory> = fixture["memories"]
            .as_array()
            .expect("memories")
            .iter()
            .map(memory_from)
            .collect();

        // The scope ids and their field lists come from the fixture, not from the
        // enum, so a scope added on one side and not the other fails here rather
        // than silently reading the wrong column.
        let scopes = fixture["scopes"].as_array().expect("scopes");
        assert_eq!(scopes.len(), MemoryScope::OPTIONS.len());
        for (scope, recorded) in MemoryScope::OPTIONS.iter().zip(scopes) {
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
            let scope = MemoryScope::from_id(case["scope"].as_str().expect("scope"));
            let expected: Vec<&str> = case["hits"]
                .as_array()
                .expect("hits")
                .iter()
                .map(|hit| hit.as_str().unwrap_or(""))
                .collect();
            let got: Vec<&str> = memories
                .iter()
                .filter(|memory| memory_matches(keyword, scope, memory))
                .map(|memory| memory.memory_id.as_str())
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
            fixture["keywords"].as_array().expect("keywords").len() * MemoryScope::OPTIONS.len()
        );
    }

    /// A scope id the enum does not know falls back to `all`, which is what the
    /// dropdown does when its stored value is gone: it selects the first option.
    #[test]
    fn unknown_scope_ids_fall_back_to_all() {
        for id in ["", "NAME", "kind", " title "] {
            assert_eq!(MemoryScope::from_id(id), MemoryScope::All, "{id:?}");
        }
        for (scope, _) in MemoryScope::OPTIONS {
            assert_eq!(MemoryScope::from_id(scope.id()), scope);
        }
    }

    /// The task button shows eight characters so a UUID does not set the row's
    /// width. A byte slice would panic on the multibyte case below.
    #[test]
    fn short_ids_count_characters_not_bytes() {
        assert_eq!(
            short_id("7f3329d4-099c-40bf-b940-41f8d9b8d7ba"),
            "7f3329d4…"
        );
        assert_eq!(short_id("abc"), "abc");
        assert_eq!(short_id(""), "");
        assert_eq!(short_id("记忆任务标识"), "记忆任务标识");
        assert_eq!(short_id("记忆任务标识abc"), "记忆任务标识ab…");
    }
}
