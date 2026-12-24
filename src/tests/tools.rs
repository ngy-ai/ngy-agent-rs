//! The tools page: what its search can find, and the read-only detail block's
//! every printed sentence.

use crate::*;

/// 工具页的搜索，比对的是源里 `const filtered = useMemo(...)` 的返回值。
///
/// 夹具由 `dao-rs/fixtures/gen_tool_search.py` 生成：行来自真路由 `GET /api/tools`
/// （跑在真库的**副本**上，副本保 id，所以与 `tools.json` 是同一批行），过滤器是
/// node 求值的真 `.jsx`（`matchesKeyword` 抽自 `shared.jsx`，`localizedText` 抽自
/// `toolMeta.js`，`locale` 读真的 `zh-CN.json`）。
///
/// 四列里有两条容易读漏的事实，这里各有一句话钉住：
/// - 两种语言的描述**都**参与匹配，语言开关只改显示；
/// - 最后一列是智能体的 **id**，不是名字——所以按名字搜不到（夹具里 `学习` 0 条）。
#[cfg(test)]
mod tool_search {
    use super::*;
    use std::path::PathBuf;

    fn fixture() -> serde_json::Value {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("dao-rs")
            .join("fixtures")
            .join("tool_search.json");
        let text = std::fs::read_to_string(path).expect("dao-rs/fixtures/tool_search.json");
        serde_json::from_str(&text).expect("fixture is JSON")
    }

    fn strings(value: &serde_json::Value) -> Vec<String> {
        value
            .as_array()
            .expect("an array")
            .iter()
            .map(|item| item.as_str().unwrap_or("").to_string())
            .collect()
    }

    fn hits(keyword: &str) -> Vec<String> {
        dao_rs::TOOLS
            .iter()
            .filter(|tool| tool_matches(keyword, tool))
            .map(|tool| tool.name.to_string())
            .collect()
    }

    #[test]
    fn filters_match_the_javascript() {
        let fixture = fixture();

        let fields: Vec<String> = TOOL_SEARCH_FIELDS.iter().map(|f| f.to_string()).collect();
        assert_eq!(strings(&fixture["fields"]), fields, "the four arguments");

        // 夹具的行来自真路由，catalog 来自同一次 dump：两边必须是同一批行，否则
        // 下面逐例比对的就是两份不同的数据。
        let rows = fixture["rows"].as_array().expect("rows");
        assert_eq!(rows.len(), dao_rs::TOOLS.len(), "tool count");
        for (index, row) in rows.iter().enumerate() {
            let tool = &dao_rs::TOOLS[index];
            assert_eq!(tool.name, row["name"].as_str().expect("name"));
            assert_eq!(
                tool.description,
                row["description_en"].as_str().expect("description_en"),
                "{} english",
                tool.name
            );
            assert_eq!(
                tool.description_zh,
                row["description_zh"].as_str().expect("description_zh"),
                "{} translation",
                tool.name
            );
            let ids: Vec<String> = tool.agent_ids.iter().map(|id| id.to_string()).collect();
            assert_eq!(ids, strings(&row["agent_ids"]), "{} agent_ids", tool.name);
        }

        let cases = fixture["cases"].as_array().expect("cases");
        assert!(!cases.is_empty(), "the fixture must carry cases");
        for case in cases {
            let keyword = case["keyword"].as_str().expect("keyword");
            assert_eq!(hits(keyword), strings(&case["hits"]), "{keyword:?}");
        }
    }

    #[test]
    fn a_blank_needle_keeps_every_row() {
        for keyword in ["", "   ", "\t\n "] {
            assert_eq!(
                hits(keyword).len(),
                dao_rs::TOOLS.len(),
                "{keyword:?} should keep all rows"
            );
        }
    }

    /// 去掉一列重算：至少有一个例子的答案会变。这条不做，`TOOL_SEARCH_FIELDS` 里
    /// 多写一个标签、`tool_fields` 里漏接一个值，都不会有人发现。
    #[test]
    fn every_column_changes_an_answer() {
        let fixture = fixture();
        let cases = fixture["cases"].as_array().expect("cases");

        for field in TOOL_SEARCH_FIELDS {
            let changed = cases.iter().any(|case| {
                let keyword = case["keyword"].as_str().expect("keyword");
                let all = hits(keyword);
                let without: Vec<String> = dao_rs::TOOLS
                    .iter()
                    .filter(|tool| {
                        let kept: Vec<(&'static str, String)> = tool_fields(
                            tool.name,
                            tool.description,
                            tool.description_zh,
                            tool.agent_ids,
                        )
                        .into_iter()
                        .filter(|(label, _)| *label != field)
                        .collect();
                        keyword_matches(keyword, &field_values(&kept))
                    })
                    .map(|tool| tool.name.to_string())
                    .collect();
                all != without
            });
            assert!(changed, "dropping {field:?} changed no answer");
        }
    }

    /// 两处容易读漏的事实，用一条行在这里写一遍：语言开关只改显示，两种语言都在
    /// 被搜的语料里；智能体列装的是 id，按名字搜不到。
    #[test]
    fn the_toggle_changes_the_text_not_the_needles() {
        let tool = dao_rs::TOOLS
            .iter()
            .find(|tool| tool.name == "todo_write")
            .expect("todo_write is in the catalog");

        // 开关两态：中文 / 英文，各是各的文本。
        assert_eq!(tool.shown_description(false), tool.description_zh);
        assert_eq!(tool.shown_description(true), tool.description);
        assert_ne!(tool.description, tool.description_zh);

        // 两种语言的词都能搜到，与开关无关。`durable` 只在英文源里，
        // `有序清单` 只在中文里——各挑一个，就不是「碰巧两边都有」。
        assert!(tool_matches("有序清单", tool), "中文描述里的词");
        let memory_save = dao_rs::TOOLS
            .iter()
            .find(|tool| tool.name == "memory_save")
            .expect("memory_save is in the catalog");
        assert!(tool_matches("durable", memory_save), "只在英文源里的词");
        assert!(tool_matches("Create", tool), "英文描述里的词");

        // 没有译名的工具，两态都显示英文（真目录 32/32 都有译名，所以造一条）。
        let bare = ToolSpec {
            name: "bare",
            description: "English only",
            description_zh: "",
            permission: "none",
            scopes: &[],
            category: "other",
            has_preview: false,
            source: "",
            params: &[],
            empty_schema_json: None,
            agent_ids: &[],
        };
        assert_eq!(bare.shown_description(false), "English only");
        assert_eq!(bare.shown_description(true), "English only");

        // 智能体列是 id：传 id 能中，传名字不中。
        let fields = tool_fields("grep", "Search file contents", "搜索文件内容", &["plan"]);
        let values = field_values(&fields);
        assert!(keyword_matches("plan", &values));
        assert!(!keyword_matches("学习", &values), "名字不在任何一列");
        assert!(hits("学习").is_empty(), "源也是 0 条：名字不是可搜的那一列");
    }
}

/// 工具详情（只读的那半页），比对的是源对话框上半截印出来的每一句话。
///
/// 夹具 `tool_detail.json` 由 `dao-rs/fixtures/gen_tool_detail.mjs` 生成：行来自
/// `tools.json`（真路由 `GET /api/tools` 在真库副本上的输出），文本由源自己的表达式
/// 算出来——`normalizeParameters` 与 `ParamSchema`（`AgentDetail.jsx`）、
/// `ToolDescription`（`ToolDetailBody.jsx`）、`permissionLabel` / `scopeSummary` /
/// `localizedText`（`toolMeta.js`），语言表读真的 `zh-CN.json`。
///
/// 对话框下半截是测试输入与执行，需要工具运行时，不在这一轮：这里没有一条断言碰
/// 输入框、`buildArguments` 或 `/api/tools/{name}/test`。
#[cfg(test)]
mod tool_detail {
    use super::*;
    use std::path::PathBuf;

    fn fixture() -> serde_json::Value {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("dao-rs")
            .join("fixtures")
            .join("tool_detail.json");
        let text = std::fs::read_to_string(path).expect("dao-rs/fixtures/tool_detail.json");
        serde_json::from_str(&text).expect("fixture is JSON")
    }

    fn cases(fixture: &serde_json::Value) -> &Vec<serde_json::Value> {
        fixture["cases"].as_array().expect("cases")
    }

    fn case<'a>(fixture: &'a serde_json::Value, name: &str) -> &'a serde_json::Value {
        cases(fixture)
            .iter()
            .find(|case| case["name"] == name)
            .unwrap_or_else(|| panic!("{name} is in tool_detail.json"))
    }

    fn tool(name: &str) -> &'static ToolSpec {
        dao_rs::TOOLS
            .iter()
            .find(|tool| tool.name == name)
            .unwrap_or_else(|| panic!("{name} is in TOOLS"))
    }

    fn strings(value: &serde_json::Value) -> Vec<String> {
        value
            .as_array()
            .expect("an array")
            .iter()
            .map(|item| item.as_str().unwrap_or("").to_string())
            .collect()
    }

    /// 一个能过 `enabled_by` 的智能体：`None` 是全选，`Some([])` 是一个都不选。
    fn agent(name: &str, tool_names: Option<Vec<String>>) -> Agent {
        Agent {
            agent_id: format!("id-{name}"),
            name: name.to_string(),
            icon: String::new(),
            description: String::new(),
            system_prompt: String::new(),
            tool_names,
            skill_names: Vec::new(),
            mcp_servers: Vec::new(),
            is_builtin: false,
            created_at: "2026-01-01 00:00:00".to_string(),
            updated_at: "2026-01-01 00:00:00".to_string(),
        }
    }

    /// 五条元信息与描述的两态，逐字等于源。
    #[test]
    fn the_metadata_and_description_are_the_dialog_texts() {
        let fixture = fixture();
        assert_eq!(
            cases(&fixture).len(),
            dao_rs::TOOLS.len(),
            "每一行工具都有一例"
        );
        for case in cases(&fixture) {
            let name = case["name"].as_str().expect("name");
            let spec = tool(name);
            assert_eq!(
                permission_label(spec.permission, Lang::ZhCn),
                case["permission"].as_str().expect("permission"),
                "{name} 权限门禁"
            );
            assert_eq!(
                scope_summary(spec, Lang::ZhCn),
                case["scopes"].as_str().expect("scopes"),
                "{name} 答复"
            );
            assert_eq!(
                preview_label(spec.has_preview, Lang::ZhCn),
                case["preview"].as_str().expect("preview"),
                "{name} 预演"
            );
            assert_eq!(
                spec.source,
                case["source"].as_str().expect("source"),
                "{name} 实现文件"
            );
            assert_eq!(
                shown_tool_description(spec, true, Lang::ZhCn),
                case["description_en"].as_str().expect("description_en"),
                "{name} 英文态"
            );
            assert_eq!(
                shown_tool_description(spec, false, Lang::ZhCn),
                case["description_zh"].as_str().expect("description_zh"),
                "{name} 中文态"
            );
        }
    }

    /// 每个参数：名字、类型、必填徽标、以及它自己那句说明。
    #[test]
    fn every_argument_prints_its_type_and_its_own_sentence() {
        let fixture = fixture();
        let mut total = 0;
        let mut required = 0;
        let mut types: Vec<String> = Vec::new();
        for case in cases(&fixture) {
            let name = case["name"].as_str().expect("name");
            let spec = tool(name);
            let expected = case["params"].as_array().expect("params");
            assert_eq!(spec.params.len(), expected.len(), "{name} 参数个数");
            for (param, expected) in spec.params.iter().zip(expected) {
                assert_eq!(param.name, expected["name"].as_str().expect("name"));
                assert_eq!(
                    param.ty,
                    expected["type"].as_str().expect("type"),
                    "{name}.{} 类型",
                    param.name
                );
                assert_eq!(
                    param.required,
                    expected["required"].as_bool().expect("required"),
                    "{name}.{} 必填",
                    param.name
                );
                assert_eq!(
                    param_description(param, Lang::ZhCn),
                    expected["shown_zh"].as_str().expect("shown_zh"),
                    "{name}.{} 说明",
                    param.name
                );
                // 源在 `bilingual={false}` 时只贴一种语言，而注册表里没有一个参数译文
                // （下面 `translated_param_total` 是 0），所以两态是同一句。
                assert_eq!(
                    expected["shown_en"], expected["shown_zh"],
                    "{} 没有参数译文",
                    param.name
                );
                types.push(param.ty.to_string());
                total += 1;
                required += usize::from(param.required);
            }
        }
        assert_eq!(
            total,
            fixture["param_total"].as_u64().expect("param_total") as usize
        );
        assert_eq!(total, 115, "注册表一共 115 个参数");
        assert_eq!(
            required,
            cases(&fixture)
                .iter()
                .flat_map(|case| case["params"].as_array().expect("params"))
                .filter(|param| param["required"].as_bool().expect("required"))
                .count(),
            "必填数"
        );
        assert_eq!(fixture["translated_param_total"], 0, "没有参数译文");
        types.sort();
        types.dedup();
        assert_eq!(types, strings(&fixture["types"]), "出现过的类型");
    }

    /// `task_list` 声明了 `{"type": "object", "properties": {}}`：源在那一支贴的是
    /// `JSON.stringify(parameters, null, 2)`，不是一句「没有参数」——一支是「有声明、
    /// 没东西可填」，另一支是「根本没写」。
    #[test]
    fn an_empty_schema_prints_its_own_text() {
        let fixture = fixture();
        let task_list = tool("task_list");
        assert!(task_list.params.is_empty());
        let expected = case(&fixture, "task_list")["empty_schema"]
            .as_str()
            .expect("task_list 有一份 schema 原文");
        assert_eq!(task_list.empty_schema_json, Some(expected));
        assert!(
            expected.contains("\"properties\": {}"),
            "原文里那对空括号要留着，它才是「声明了、没属性」的样子"
        );

        // 「根本没写」那一支在真目录里没有一行：每个工具要么有参数，要么有可以贴
        // 的 schema。留着那句文案是照着源的两个分支写，不是因为有人会走到。
        for spec in &dao_rs::TOOLS {
            assert!(
                !spec.params.is_empty() || spec.empty_schema_json.is_some(),
                "{} 既没有参数也没有 schema",
                spec.name
            );
        }
    }

    /// 语言开关只动描述。参数一句译文都没有，所以详情里只有一颗按钮：源里参数标题
    /// 旁那颗按下去改的也是描述，自己那一栏什么都不变（ADR-048）。
    #[test]
    fn the_toggle_moves_the_description_and_nothing_else() {
        let fixture = fixture();
        let mut translated = 0;
        for case in cases(&fixture) {
            let name = case["name"].as_str().expect("name");
            let spec = tool(name);
            let english = shown_tool_description(spec, true, Lang::ZhCn);
            let chinese = shown_tool_description(spec, false, Lang::ZhCn);
            if case["has_translation"].as_bool().expect("has_translation") {
                assert_ne!(english, chinese, "{name} 有译名，两态必须不同");
                translated += 1;
            } else {
                assert_eq!(english, chinese, "{name} 没有译名，两态都是英文源");
            }
        }
        assert_eq!(translated, 32, "真目录 32/32 都有译名");

        // 只有英文的工具两态都英文；一句都没有的工具两态都是「暂无描述」——
        // 后者是本轮修的：早先英文态会画一个空白行，源在那里退到 `agentToolNoDescription`。
        let english_only = ToolSpec {
            name: "english_only",
            description: "English only",
            description_zh: "",
            permission: "none",
            scopes: &[],
            category: "other",
            has_preview: false,
            source: "",
            params: &[],
            empty_schema_json: None,
            agent_ids: &[],
        };
        assert_eq!(
            shown_tool_description(&english_only, true, Lang::ZhCn),
            "English only"
        );
        assert_eq!(
            shown_tool_description(&english_only, false, Lang::ZhCn),
            "English only"
        );

        let silent = ToolSpec {
            description: "",
            name: "silent",
            ..english_only
        };
        assert_eq!(
            shown_tool_description(&silent, true, Lang::ZhCn),
            "暂无描述"
        );
        assert_eq!(
            shown_tool_description(&silent, false, Lang::ZhCn),
            "暂无描述"
        );
        // 六档里只有简繁两档有中文描述，法德俄三档的「跟着界面语言」也是英文——
        // 所以工具页那颗图标开关在这三档下不画（`descriptions_follow_chinese`）。
        assert!(descriptions_follow_chinese(Lang::ZhCn));
        assert!(descriptions_follow_chinese(Lang::ZhTw));
        assert!(!descriptions_follow_chinese(Lang::Fr));
        assert!(description_in_english(Lang::De, false));
        assert!(!description_in_english(Lang::ZhCn, false));
        assert!(description_in_english(Lang::ZhCn, true));
        // 门禁那句话六档不同（不是六份都写同一句中文）。
        assert_eq!(
            permission_label("read", Lang::En),
            "Confirms sensitive reads"
        );
    }

    /// 第四列与详情里的标签是同一份名单：`tool_names == None` 是全选，显式列表只算
    /// 列出的，一个都没读到时不编一个名字出来。
    #[test]
    fn the_agent_names_come_from_the_live_rows() {
        let agents = [
            agent("build", None),
            agent("reader", Some(vec!["grep".to_string()])),
            agent("idle", Some(Vec::new())),
        ];
        assert_eq!(
            agent_names(tool("grep"), &agents, Lang::ZhCn),
            vec!["build", "reader"]
        );
        assert_eq!(
            agent_names(tool("todo_write"), &agents, Lang::ZhCn),
            vec!["build"]
        );
        assert!(
            agent_names(tool("grep"), &[], Lang::ZhCn).is_empty(),
            "没有行就没有名字，不拿 id 充数"
        );
    }

    /// 分类标题带命中数（ADR-070）：`桌面操作（2）`。数由标题自己带，页面上不再
    /// 有右端那一列；括号只跟语言走，中文全角、其余 ASCII。
    #[test]
    fn the_category_title_carries_the_hit_count() {
        assert_eq!(
            category_title("toolCategoryComputer", Lang::ZhCn, 2),
            "桌面操作（2）"
        );
        assert_eq!(
            category_title("toolCategoryComputer", Lang::ZhTw, 2),
            "桌面控制（2）"
        );
        assert_eq!(
            category_title("toolCategoryComputer", Lang::En, 2),
            "Desktop control (2)"
        );
        assert_eq!(
            category_title("toolCategoryComputer", Lang::De, 1),
            "Desktop-Steuerung (1)"
        );
        // 目录里长出来的分类没有键：标题退回分类名，数量照样挂上。
        assert_eq!(category_title("brand_new", Lang::ZhCn, 3), "brand_new（3）");

        // 数字与页面同源：该类别在目录里的行数。
        let computer = dao_rs::TOOLS
            .iter()
            .filter(|tool| tool.category == "computer")
            .count();
        assert_eq!(
            computer, 2,
            "桌面操作两条（computer_observe / computer_control）"
        );
        assert_eq!(
            category_title("toolCategoryComputer", Lang::En, computer),
            "Desktop control (2)"
        );
    }

    /// 工具行末操作按钮（ADR-337）：中文界面叫「查看」，不再叫「详情」；
    /// 模态层标题仍是「工具详情」，两处不混用。
    #[test]
    fn the_row_action_button_says_view() {
        assert_eq!(i18n::tr(Lang::ZhCn, "toolDetail"), "查看");
        assert_eq!(i18n::tr(Lang::ZhCn, "toolDetailHint"), "工具详情");

        let tools = crate::tests::source::FILES
            .iter()
            .find(|(name, _)| *name == "ui/tools.rs")
            .map(|(_, text)| *text)
            .expect("source table has ui/tools.rs");
        assert!(
            tools.contains(r#"tr(lang, "toolDetail")"#),
            "行末按钮仍从 toolDetail 取文案"
        );
    }
}
