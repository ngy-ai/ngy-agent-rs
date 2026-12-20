//! The three search boxes whose needles are enumerated in the source: memory,
//! skills, and the three manager tables. Each compares its page's hits to the
//! JavaScript's own answer, case by case.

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

/// The three manager tables' search boxes, judged against the JavaScript they replace.
///
/// `gen_manager_search.py` is the only generator here that needs both halves: the rows
/// come from the three real list routes on a seeded temporary database, and the filter
/// is the real `matchesKeyword` run in node over the real argument list. That argument
/// list is the interesting part — dropping `protocol` or `base_url` from it changes no
/// code, only which rows a person can find — so the fixture records it per page and
/// this test compares it to the constant the page filters with.
#[cfg(test)]
mod manager_search {
    use super::*;
    use std::path::PathBuf;

    fn fixture() -> serde_json::Value {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("dao-rs")
            .join("fixtures")
            .join("manager_search.json");
        let text = std::fs::read_to_string(path).expect("dao-rs/fixtures/manager_search.json");
        serde_json::from_str(&text).expect("fixture is JSON")
    }

    fn text(value: &serde_json::Value, field: &str) -> String {
        value[field].as_str().unwrap_or_default().to_string()
    }

    /// Only the columns the filter reads are recorded; the rest are given the values a
    /// row with no data would have, because inventing them would suggest the test
    /// checks them.
    fn provider_from(value: &serde_json::Value) -> Provider {
        Provider {
            provider_id: text(value, "provider_id"),
            name: text(value, "name"),
            protocol: text(value, "protocol"),
            base_url: text(value, "base_url"),
            rpm_limit: 0,
            model_count: 0,
            created_at: String::new(),
            updated_at: String::new(),
        }
    }

    fn model_from(value: &serde_json::Value) -> Model {
        Model {
            model_id: text(value, "model_id"),
            name: text(value, "name"),
            provider_id: String::new(),
            provider_name: text(value, "provider_name"),
            protocol: text(value, "protocol"),
            base_url: text(value, "base_url"),
            supports_tool_calls: false,
            supports_image_input: false,
            thinking_mode: false,
            max_input_tokens: 0,
            max_output_tokens: 0,
            created_at: String::new(),
            updated_at: String::new(),
        }
    }

    fn server_from(value: &serde_json::Value) -> McpServer {
        McpServer {
            mcp_id: text(value, "mcp_id"),
            name: text(value, "name"),
            description: text(value, "description"),
            transport: text(value, "transport"),
            target: text(value, "target"),
            created_at: String::new(),
            updated_at: String::new(),
        }
    }

    fn strings(value: &serde_json::Value) -> Vec<String> {
        value
            .as_array()
            .expect("an array")
            .iter()
            .map(|item| item.as_str().unwrap_or("").to_string())
            .collect()
    }

    #[test]
    fn filters_match_the_javascript() {
        let fixture = fixture();
        let keywords = strings(&fixture["keywords"]);
        assert!(!keywords.is_empty());

        let mut providers: Vec<Provider> = Vec::new();
        let mut models: Vec<Model> = Vec::new();
        let mut servers: Vec<McpServer> = Vec::new();
        let mut seen = 0;

        for page in fixture["pages"].as_array().expect("pages") {
            let name = page["page"].as_str().expect("page");
            let rows = page["rows"].as_array().expect("rows");
            let expected_fields: &[&str] = match name {
                "providers" => &PROVIDER_SEARCH_FIELDS,
                "models" => &MODEL_SEARCH_FIELDS,
                "mcp" => &MCP_SEARCH_FIELDS,
                other => panic!("unknown page {other}"),
            };
            let recorded: Vec<String> = strings(&page["fields"]);
            assert_eq!(
                expected_fields,
                recorded.as_slice(),
                "{name}: the argument list the source passes, in its order"
            );

            match name {
                "providers" => providers = rows.iter().map(provider_from).collect(),
                "models" => models = rows.iter().map(model_from).collect(),
                _ => servers = rows.iter().map(server_from).collect(),
            }
            assert!(!rows.is_empty(), "{name}: the fixture carries the rows too");

            for case in page["cases"].as_array().expect("cases") {
                let keyword = case["keyword"].as_str().expect("keyword");
                let expected = strings(&case["hits"]);
                let hits: Vec<String> = match name {
                    "providers" => providers
                        .iter()
                        .filter(|provider| {
                            // The fixture records the source's keyword search, which has
                            // no scope; `All` is the scope that contains it. The extra
                            // `rpm` column cannot pull a row in on these cases — every
                            // fixture row has no budget, and none of the needles is
                            // "unlimited".
                            provider_matches(keyword, ProviderScope::All, Lang::En, provider)
                        })
                        .map(|provider| provider.provider_id.clone())
                        .collect(),
                    "models" => models
                        .iter()
                        .filter(|model| model_matches(keyword, model))
                        .map(|model| model.model_id.clone())
                        .collect(),
                    _ => servers
                        .iter()
                        .filter(|server| mcp_matches(keyword, server))
                        .map(|server| server.mcp_id.clone())
                        .collect(),
                };
                assert_eq!(hits, expected, "{name} {keyword:?}");
                seen += 1;
            }
        }

        assert_eq!(
            seen,
            keywords.len() * fixture["pages"].as_array().expect("pages").len()
        );
    }

    /// 提供商页的范围是 GUI 补的一层（源的 `matchesKeyword` 只认名字、协议、地址）。
    /// 这里钉住三件事：每一档只看自己那一列、`All` 是四列之和、RPM 一列按**显示**
    /// 匹配——0 在页面上写的是「不限」，搜 `0` 不该把它找出来。
    #[test]
    fn the_provider_scope_picks_the_column() {
        let provider = Provider {
            provider_id: "p".into(),
            name: "agnes-ai.com".into(),
            protocol: "openai".into(),
            base_url: "https://apihub.agnes-ai.com/v1".into(),
            rpm_limit: 10,
            model_count: 1,
            created_at: String::new(),
            updated_at: String::new(),
        };

        // 同一个词，四档给出四个答案——这就是范围存在的理由。
        assert!(!provider_matches(
            "openai",
            ProviderScope::Name,
            Lang::En,
            &provider
        ));
        assert!(provider_matches(
            "openai",
            ProviderScope::Protocol,
            Lang::En,
            &provider
        ));
        assert!(!provider_matches(
            "openai",
            ProviderScope::Url,
            Lang::En,
            &provider
        ));
        assert!(!provider_matches(
            "openai",
            ProviderScope::Rpm,
            Lang::En,
            &provider
        ));

        assert!(provider_matches(
            "agnes",
            ProviderScope::Name,
            Lang::En,
            &provider
        ));
        assert!(!provider_matches(
            "agnes",
            ProviderScope::Rpm,
            Lang::En,
            &provider
        ));
        assert!(provider_matches(
            "agnes",
            ProviderScope::Url,
            Lang::En,
            &provider
        ));
        assert!(provider_matches(
            "10",
            ProviderScope::Rpm,
            Lang::En,
            &provider
        ));

        for needle in ["agnes", "openai", "apihub", "10"] {
            assert!(
                provider_matches(needle, ProviderScope::All, Lang::En, &provider),
                "All should read every column: {needle}"
            );
        }
        assert!(!provider_matches(
            "anthropic",
            ProviderScope::All,
            Lang::En,
            &provider
        ));

        let unlimited = Provider {
            rpm_limit: 0,
            ..provider
        };
        assert!(provider_matches(
            "unlimited",
            ProviderScope::Rpm,
            Lang::En,
            &unlimited
        ));
        assert!(
            !provider_matches("0", ProviderScope::Rpm, Lang::En, &unlimited),
            "the page never prints 0, so 0 must not find the row"
        );
        // 俄语页面上它是「без лимита」：搜看得见的那句，而不是「0」。
        assert!(provider_matches(
            "без лимита",
            ProviderScope::Rpm,
            Lang::Ru,
            &unlimited
        ));
    }

    /// MCP 页的范围与传输过滤也是 GUI 补的一层（用户指定，2026-12-14）。这里钉住
    /// 三件事：每一档只看自己那一列、`All` 是源的四列之和、transport 过滤比对
    /// **原值**——行里写的是什么就比什么，下拉的「全部」不筛。
    #[test]
    fn the_mcp_scope_and_transport_pick_the_column() {
        let server = McpServer {
            mcp_id: "m".into(),
            name: "rain-check".into(),
            description: "tells drizzle apart".into(),
            transport: "stdio".into(),
            target: "npx -y @modelcontextprotocol/server-bucket".into(),
            created_at: String::new(),
            updated_at: String::new(),
        };

        // 同一个词，四档给出四个答案——这就是范围存在的理由。
        assert!(mcp_scope_matches("rain", McpSearchScope::Name, &server));
        assert!(!mcp_scope_matches("rain", McpSearchScope::Target, &server));
        assert!(!mcp_scope_matches(
            "rain",
            McpSearchScope::Description,
            &server
        ));
        assert!(mcp_scope_matches("bucket", McpSearchScope::Target, &server));
        assert!(!mcp_scope_matches("bucket", McpSearchScope::Name, &server));
        assert!(mcp_scope_matches(
            "drizzle",
            McpSearchScope::Description,
            &server
        ));
        assert!(!mcp_scope_matches(
            "drizzle",
            McpSearchScope::Target,
            &server
        ));

        for needle in ["rain", "bucket", "drizzle", "stdio"] {
            assert!(
                mcp_scope_matches(needle, McpSearchScope::All, &server),
                "All is the source's four columns: {needle}"
            );
        }

        assert!(mcp_transport_matches(Some("stdio"), &server));
        assert!(!mcp_transport_matches(Some("sse"), &server));
        assert!(mcp_transport_matches(None, &server), "全部不筛");
    }

    /// 提供商表的分页也是 GUI 补的一层（ADR-068）：源面板一次全画，窗口十行一页。
    ///
    /// 四件事各有理由：一页十行；页码夹在两端（删掉最后一行时停在空中那页会比
    /// 空表更难解释）；空列表仍是**一页**（否则页码写成「1 / 0」）；命中数与页数
    /// 和切出来的行来自同一趟过滤。
    #[test]
    fn the_provider_list_pages_ten_rows_at_a_time() {
        assert_eq!(PROVIDER_PAGE_SIZE, 10);
        let providers: Vec<Provider> = (0..23)
            .map(|index| Provider {
                provider_id: format!("p{index}"),
                name: format!("provider-{index:02}"),
                protocol: "openai".into(),
                base_url: "https://example.com/v1".into(),
                rpm_limit: 0,
                model_count: 1,
                created_at: String::new(),
                updated_at: String::new(),
            })
            .collect();
        let ids = |rows: Vec<&Provider>| -> Vec<String> {
            rows.iter().map(|row| row.provider_id.clone()).collect()
        };

        let first = provider_view(&providers, "", ProviderScope::All, Lang::En, 1);
        assert_eq!(first.matched, 23);
        assert_eq!(first.total, 23);
        assert_eq!(first.total_pages, 3);
        assert_eq!(
            ids(first.rows),
            (0..10).map(|i| format!("p{i}")).collect::<Vec<_>>()
        );

        let third = provider_view(&providers, "", ProviderScope::All, Lang::En, 3);
        assert_eq!(third.page, 3);
        assert_eq!(ids(third.rows), vec!["p20", "p21", "p22"]);

        // 越界（删掉最后几行、或者刷新后列表变短）夹回最后一页，与白名单同一条规矩。
        let beyond = provider_view(&providers, "", ProviderScope::All, Lang::En, 9);
        assert_eq!(beyond.page, 3);
        assert_eq!(beyond.rows.len(), 3);

        // 空列表仍是一页：`0 / 0` 不是页码。
        let empty = provider_view(&[], "", ProviderScope::All, Lang::En, 4);
        assert_eq!(empty.matched, 0);
        assert_eq!(empty.total_pages, 1);
        assert_eq!(empty.page, 1);
        assert!(empty.rows.is_empty());

        // 范围与关键词在同一趟里收窄：`provider-2*` 只剩 3 行（20 / 21 / 22，
        // `provider-02` 里没有 `provider-2` 这一段），页码从 3 夹回 1。
        let narrowed = provider_view(&providers, "provider-2", ProviderScope::Name, Lang::En, 3);
        assert_eq!(narrowed.matched, 3);
        assert_eq!(narrowed.total_pages, 1);
        assert_eq!(narrowed.page, 1);
    }

    /// An empty or blank needle matches every row, on all three pages — which is what
    /// makes clearing the box the same thing as not searching.
    #[test]
    fn a_blank_needle_keeps_every_row() {
        let fixture = fixture();
        let mut checked = 0;
        for page in fixture["pages"].as_array().expect("pages") {
            let rows = page["rows"].as_array().expect("rows");
            for case in page["cases"].as_array().expect("cases") {
                let keyword = case["keyword"].as_str().expect("keyword");
                if !keyword.trim().is_empty() {
                    continue;
                }
                assert_eq!(strings(&case["hits"]).len(), rows.len(), "{keyword:?}");
                checked += 1;
            }
        }
        assert!(
            checked >= 6,
            "the fixture carries the empty and the blank needle on every page"
        );
    }

    /// 模型页的属性过滤是 GUI 补的一层（源的 `matchesKeyword` 只认关键词）。这里
    /// 钉住三件事：三个布尔列各是三态、Provider 按 `provider_id` 比对、四档全开
    /// 时是「与」——每档各自收窄，而不是谁覆盖谁。
    #[test]
    fn the_model_filter_picks_the_attributes() {
        let model = Model {
            model_id: "m".into(),
            name: "qwen3:0.6b".into(),
            provider_id: "p1".into(),
            provider_name: "openai".into(),
            protocol: "openai".into(),
            base_url: "http://localhost:11434/v1".into(),
            supports_tool_calls: true,
            supports_image_input: false,
            thinking_mode: false,
            max_input_tokens: 32000,
            max_output_tokens: 8000,
            created_at: String::new(),
            updated_at: String::new(),
        };
        let hits = |provider: Option<&str>, tools, image, thinking| {
            model_filter_matches(provider, tools, image, thinking, &model)
        };
        assert_eq!(ModelFlagFilter::OPTIONS.len(), 3, "any, yes, no");

        // Any 三档都放行：不过滤就是不筛。
        assert!(hits(
            None,
            ModelFlagFilter::Any,
            ModelFlagFilter::Any,
            ModelFlagFilter::Any
        ));

        // 同一个模型，三态给出三个答案——第三档是「撤销」的回去之处。
        assert!(hits(
            None,
            ModelFlagFilter::Yes,
            ModelFlagFilter::Any,
            ModelFlagFilter::Any
        ));
        assert!(!hits(
            None,
            ModelFlagFilter::No,
            ModelFlagFilter::Any,
            ModelFlagFilter::Any
        ));
        assert!(!hits(
            None,
            ModelFlagFilter::Any,
            ModelFlagFilter::Yes,
            ModelFlagFilter::Any
        ));
        assert!(hits(
            None,
            ModelFlagFilter::Any,
            ModelFlagFilter::No,
            ModelFlagFilter::Any
        ));

        // Provider 按 id 比对：别的端点找不着它。
        assert!(hits(
            Some("p1"),
            ModelFlagFilter::Any,
            ModelFlagFilter::Any,
            ModelFlagFilter::Any
        ));
        assert!(!hits(
            Some("p2"),
            ModelFlagFilter::Any,
            ModelFlagFilter::Any,
            ModelFlagFilter::Any
        ));

        // 全开是与：一档不合就不见。
        assert!(!hits(
            Some("p1"),
            ModelFlagFilter::Yes,
            ModelFlagFilter::Yes,
            ModelFlagFilter::Yes
        ));
    }
}
