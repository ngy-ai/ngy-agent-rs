//! The agents and workspaces pages' search. Both pages now filter exactly the way
//! the source does — the agent's first needle is `agentDisplayName` (ADR-346).

use crate::*;

/// 智能体页与工作区页的搜索，比对的是源里那两个 `useMemo` 的返回值。
///
/// 夹具由 `dao-rs/fixtures/gen_agent_workspace_search.py` 生成：行来自临时库上的真
/// 路由，过滤器是 node 求值的真 `.jsx`（`agentDisplayName` 从 `shared.jsx` 抽出，
/// `translate` 读真的 `zh-CN.json`）。所以这里断的不是「看起来像」，是同一句话在两
/// 边命中了同一批行。
#[cfg(test)]
mod agent_workspace_search {
    use super::*;
    use std::path::PathBuf;

    fn fixture() -> serde_json::Value {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("dao-rs")
            .join("fixtures")
            .join("agent_workspace_search.json");
        let text =
            std::fs::read_to_string(path).expect("dao-rs/fixtures/agent_workspace_search.json");
        serde_json::from_str(&text).expect("fixture is JSON")
    }

    fn text(value: &serde_json::Value, field: &str) -> String {
        value[field].as_str().unwrap_or_default().to_string()
    }

    fn strings(value: &serde_json::Value) -> Vec<String> {
        value
            .as_array()
            .expect("an array")
            .iter()
            .map(|item| item.as_str().unwrap_or("").to_string())
            .collect()
    }

    /// `NULL` is "every registered tool", and the source joins it to nothing — the
    /// same empty string this row gets, which is why `null` is kept rather than
    /// flattened to `[]`.
    fn agent_from(value: &serde_json::Value) -> Agent {
        // 夹具把源 `agentDisplayName(agent, translate)` 的结果单独记成 `display_name`：
        // 内置三档的 id 被掩码成 `<a0>` 后，Rust 侧无法再按 id 翻译，所以用这一列
        // 还原表格里看见的名字（ADR-346）。
        let display_name = value["display_name"].as_str().unwrap_or_default();
        Agent {
            agent_id: text(value, "agent_id"),
            name: if display_name.is_empty() {
                text(value, "name")
            } else {
                display_name.to_string()
            },
            icon: String::new(),
            description: text(value, "description"),
            system_prompt: String::new(),
            tool_names: if value["tool_names"].is_null() {
                None
            } else {
                Some(strings(&value["tool_names"]))
            },
            skill_names: strings(&value["skill_names"]),
            mcp_servers: Vec::new(),
            is_builtin: value["is_builtin"].as_bool().unwrap_or(false),
            created_at: String::new(),
            updated_at: String::new(),
        }
    }

    fn workspace_from(value: &serde_json::Value) -> Workspace {
        Workspace {
            workspace_id: text(value, "workspace_id"),
            name: text(value, "name"),
            root_path: text(value, "root_path"),
            created_at: String::new(),
            updated_at: String::new(),
            session_count: 0,
        }
    }

    fn hits_of(
        keyword: &str,
        agents: &[Agent],
        workspaces: &[Workspace],
        page: &str,
    ) -> Vec<String> {
        match page {
            "agents" => agents
                .iter()
                .filter(|agent| agent_matches(keyword, agent, Lang::ZhCn))
                .map(|agent| agent.agent_id.clone())
                .collect(),
            _ => workspaces
                .iter()
                .filter(|workspace| workspace_matches(keyword, workspace))
                .map(|workspace| workspace.workspace_id.clone())
                .collect(),
        }
    }

    #[test]
    fn filters_match_the_javascript() {
        let fixture = fixture();
        let mut checked_fields = 0;
        let mut checked_cases = 0;

        for page in fixture["pages"].as_array().expect("pages") {
            let name = page["page"].as_str().expect("page");
            let rows = page["rows"].as_array().expect("rows");
            let (agents, workspaces): (Vec<Agent>, Vec<Workspace>) = if name == "agents" {
                (rows.iter().map(agent_from).collect(), Vec::new())
            } else {
                (Vec::new(), rows.iter().map(workspace_from).collect())
            };

            let expected: &[&str] = match name {
                "agents" => &AGENT_SEARCH_FIELDS,
                "workspaces" => &WORKSPACE_SEARCH_FIELDS,
                other => panic!("unknown page {other}"),
            };
            let recorded = strings(&page["fields"]);
            // 源的第一条参数是 `agentDisplayName(agent, translate)`，夹具按它的角色记
            // 成 `display_name`；本端读的是 `name`（ADR-017 的列口径，ADR-045 记下）。
            if name == "agents" {
                assert_eq!(
                    recorded.first().map(String::as_str),
                    Some("display_name"),
                    "源的第一条不是列，是函数——这个标签不能被抹平"
                );
            }
            let mapped: Vec<&str> = recorded
                .iter()
                .map(|field| {
                    if name == "agents" && field == "display_name" {
                        "name"
                    } else {
                        field.as_str()
                    }
                })
                .collect();
            assert_eq!(expected, mapped.as_slice(), "{name}: 参数表");
            checked_fields += expected.len();

            let keywords = strings(&page["keywords"]);
            assert_eq!(
                page["cases"].as_array().expect("cases").len(),
                keywords.len(),
                "{name}: 每个关键词一例"
            );
            for case in page["cases"].as_array().expect("cases") {
                let keyword = case["keyword"].as_str().expect("keyword");
                // ADR-346 起本端与源一样按 `agentDisplayName` 过滤，所以主比对直接
                // 读源自己的 `hits`；`hits_with_name` 仍留在夹具里，是 ADR-045 时期
                // 那一处偏离的历史证据。
                let expected_hits = strings(&case["hits"]);
                let hits = hits_of(keyword, &agents, &workspaces, name);
                assert_eq!(hits, expected_hits, "{name} {keyword:?}");
                checked_cases += 1;
            }
        }

        assert_eq!(
            checked_fields,
            AGENT_SEARCH_FIELDS.len() + WORKSPACE_SEARCH_FIELDS.len()
        );
        assert!(checked_cases >= 35, "两页的关键词都跑过了：{checked_cases}");
    }

    /// 空针（含只有空白的）在两页都保留全部行——清空输入框与没有搜索是同一件事。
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
        assert!(checked >= 6, "两页各带三种空针：{checked}");
    }

    /// 每一列都真的在起作用：去掉它，至少有一个关键词的答案会变。
    ///
    /// 这条比「字段表一致」强——字段表可以照抄，而一个从不影响结果的列（比如恒为
    /// 空串）在两边都一样没用。断言的对象是本端的行为，不借夹具的期望。
    #[test]
    fn every_column_changes_an_answer() {
        let fixture = fixture();
        for page in fixture["pages"].as_array().expect("pages") {
            let name = page["page"].as_str().expect("page");
            let rows = page["rows"].as_array().expect("rows");
            let (agents, workspaces): (Vec<Agent>, Vec<Workspace>) = if name == "agents" {
                (rows.iter().map(agent_from).collect(), Vec::new())
            } else {
                (Vec::new(), rows.iter().map(workspace_from).collect())
            };
            let fields: &[&str] = match name {
                "agents" => &AGENT_SEARCH_FIELDS,
                _ => &WORKSPACE_SEARCH_FIELDS,
            };

            for field in fields {
                let changed = page["cases"].as_array().expect("cases").iter().any(|case| {
                    let keyword = case["keyword"].as_str().expect("keyword");
                    let all = hits_of(keyword, &agents, &workspaces, name);
                    let without: Vec<String> = match name {
                        "agents" => agents
                            .iter()
                            .filter(|agent| {
                                let kept: Vec<(&'static str, String)> =
                                    agent_fields(agent, Lang::ZhCn)
                                        .into_iter()
                                        .filter(|(label, _)| label != field)
                                        .collect();
                                keyword_matches(keyword, &field_values(&kept))
                            })
                            .map(|agent| agent.agent_id.clone())
                            .collect(),
                        _ => workspaces
                            .iter()
                            .filter(|workspace| {
                                let kept: Vec<(&'static str, String)> = workspace_fields(workspace)
                                    .into_iter()
                                    .filter(|(label, _)| label != field)
                                    .collect();
                                keyword_matches(keyword, &field_values(&kept))
                            })
                            .map(|workspace| workspace.workspace_id.clone())
                            .collect(),
                    };
                    all != without
                });
                assert!(changed, "{name}: 去掉 {field} 后没有任何一词的答案改变");
            }
        }
    }

    /// 译名在表格与搜索里一致（ADR-346）；夹具的 `hits` 是源答案，本端照它比对。
    ///
    /// 源：`build` 命中 0 行，`构建` 命中内置 build 那一行——因为第一条参数是
    /// `agentDisplayName`，英文 `name` 根本不参与匹配。ADR-346 起本端也一样：
    /// 表格显示「构建」，搜「构建」就命中，搜 `build` 不中。夹具里的
    /// `hits_with_name` 是 ADR-045 时期那一处偏离的历史记录，保留但不再当期望。
    #[test]
    fn builtin_names_are_translated_in_both_table_and_search() {
        let fixture = fixture();
        let page = fixture["pages"]
            .as_array()
            .expect("pages")
            .iter()
            .find(|page| page["page"] == "agents")
            .expect("the agents page");
        let agents: Vec<Agent> = page["rows"]
            .as_array()
            .expect("rows")
            .iter()
            .map(agent_from)
            .collect();
        let fixture_build = agents
            .iter()
            .find(|agent| agent.is_builtin && agent.agent_id == "<a0>")
            .expect("the first built-in row is build");
        assert_eq!(fixture_build.name, "构建", "夹具已按源译名还原这一行");

        let expected = |keyword: &str| {
            page["cases"]
                .as_array()
                .expect("cases")
                .iter()
                .find(|case| case["keyword"] == keyword)
                .map(|case| strings(&case["hits"]))
                .expect("the fixture carries both needles")
        };
        assert_eq!(expected("build"), Vec::<String>::new(), "源搜不到英文名");
        assert_eq!(expected("构建"), vec!["<a0>".to_string()], "源搜的是译名");

        // 真实 id 下（夹具的 id 被掩码，测不到按 id 翻译这条分支）：
        let mut build = fixture_build.clone();
        build.agent_id = "build".to_string();
        build.name = "Build".to_string();
        assert_eq!(agent_display_name(&build, Lang::ZhCn), "构建");
        assert_eq!(agent_display_name(&build, Lang::En), "Build");
        assert!(agent_matches("构建", &build, Lang::ZhCn), "本端认译名");
        assert!(
            !agent_matches("build", &build, Lang::ZhCn),
            "英文 name 不再参与匹配"
        );
    }
}
