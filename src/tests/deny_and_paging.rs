//! The blacklist form's two linked pickers, and the whitelist's paging —
//! the only panel in the source that pages (ADR-044).

use crate::*;

/// 黑名单表单的两级联动，比对的是源里三个表达式的返回值。
///
/// 夹具 `deny_form.json` 由 `dao-rs/fixtures/gen_deny_form.mjs` 生成：把
/// `DenyListManager.jsx` 里的状态块（`toolNames` … `parameterNames`）、`chooseTool`
/// 闭包、以及参数行里那段 `fieldChoices` 三元表达式按文本切出来，在 node 里注入
/// 每一例的初值跑一遍。工具行来自 `tools.json`，也就是真注册表的 dump。
///
/// 两件只在对照里才看得见的事：
/// - **参数名不看匹配方式**：`selectedTool` 只按 `toolNames.includes(tool)` 找，
///   所以正则模式下打一个恰好等于注册名的模式（`grep`）仍会给出它的参数名；
/// - **不认识的名字不丢**：两个选择器都把当前值排在列表最前面 —— 切回精确匹配时
///   不会把刚打的模式改写掉，手改过的文件里那条名字也不会被静默抹掉。
#[cfg(test)]
mod deny_form {
    use super::*;
    use std::path::PathBuf;

    fn fixture() -> serde_json::Value {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("dao-rs")
            .join("fixtures")
            .join("deny_form.json");
        let text = std::fs::read_to_string(path).expect("dao-rs/fixtures/deny_form.json");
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

    fn tool_names() -> Vec<&'static str> {
        dao_rs::TOOLS.iter().map(|tool| tool.name).collect()
    }

    fn declared(tool: &str) -> Vec<String> {
        deny_parameter_names(tool)
            .iter()
            .map(|param| param.name.to_string())
            .collect()
    }

    /// 每一例：工具与匹配方式 → 选择器里有什么、给不给选择器、参数名是什么。
    #[test]
    fn the_pickers_offer_what_the_source_offered() {
        let fixture = fixture();
        let names = tool_names();
        let mut checked = 0;
        for case in fixture["parameter_cases"].as_array().expect("cases") {
            let tool = case["tool"].as_str().expect("tool");
            let kind = case["tool_match"].as_str().expect("tool_match");
            let choices = deny_tool_choices(tool, &names);
            assert_eq!(choices, strings(&case["tool_choices"]), "{tool:?} {kind}");
            assert_eq!(
                deny_pick_tool(kind, &choices),
                case["pick_tool"].as_bool().expect("pick_tool"),
                "{tool:?} {kind}"
            );
            assert_eq!(
                declared(tool),
                strings(&case["parameter_names"]),
                "{tool:?} {kind}"
            );
            checked += 1;
        }
        assert_eq!(checked, 72, "32 个工具 × 2 种匹配 + 4 个模式 × 2");
    }

    /// 参数行的选择器：声明的名字按声明顺序；未声明的名字排在最前，不消失。
    #[test]
    fn an_undeclared_argument_stays_in_the_list() {
        let fixture = fixture();
        let ghost = fixture["ghost_field"].as_str().expect("ghost_field");
        let mut ghosts = 0;
        for case in fixture["field_cases"].as_array().expect("cases") {
            let tool = case["tool"].as_str().expect("tool");
            let field = case["field"].as_str().expect("field");
            let got = deny_field_choices(field, deny_parameter_names(tool));
            assert_eq!(got, strings(&case["field_choices"]), "{tool} {field:?}");
            if field == ghost {
                if deny_parameter_names(tool).is_empty() {
                    // 没有 schema 的工具连当前值都不提供：那个字段是一个文本框。
                    assert!(got.is_empty(), "{tool}");
                } else {
                    ghosts += 1;
                    assert_eq!(got.first().map(String::as_str), Some(ghost), "{tool}");
                }
            }
        }
        assert!(ghosts >= 30, "每个带参数的工具都记了一例未声明的名字");
    }

    /// 选一个工具会把新工具不认识的参数名清掉——就地清空，不删行。
    #[test]
    fn picking_a_tool_clears_the_names_it_does_not_declare() {
        let fixture = fixture();
        let mut blanked = 0;
        for case in fixture["prune_cases"].as_array().expect("cases") {
            let target = case["to_tool"].as_str().expect("to_tool");
            let fields = strings(&case["fields"]);
            let expected = strings(&case["fields_after"]);
            let got = deny_prune_fields(&fields, deny_parameter_names(target));
            assert_eq!(got, expected, "{target}");
            assert_eq!(got.len(), fields.len(), "行数不变：{target}");
            if got.iter().any(String::is_empty) {
                blanked += 1;
            }
        }
        assert!(blanked >= 30, "夹具里绝大多数目标工具都会清掉至少一行");
    }

    /// 新工具一个参数都不声明时，行**原样**留着。
    ///
    /// 这是源里那个提前 `return`。看起来更顺的写法是「一行都不对，那就全清」，
    /// 但那会把操作者刚填的条件抹掉，而且切回原工具时拿不回来 —— 夹具里
    /// `task_list`（零参数）和未注册的名字都属于这一支。
    #[test]
    fn a_tool_without_a_schema_leaves_the_rows_alone() {
        let fields = vec![
            "todos".to_string(),
            "ghost_argument".to_string(),
            String::new(),
        ];
        assert_eq!(deny_prune_fields(&fields, &[]), fields);
        // A one-argument schema, to say "this name is not declared here": the answer
        // must not depend on the rest of that tool's schema.
        let path_only = [ToolParam {
            name: "path",
            ty: "string",
            required: true,
            description: "",
            default_value: None,
            options: &[],
        }];
        assert_eq!(
            deny_prune_fields(&["todos".to_string()], &path_only),
            vec![String::new()],
            "有 schema 时照常清"
        );

        // 夹具里每一条「目标工具没有 schema」的例子都必须是原样；反过来不成立 ——
        // 切回同一个工具时，字段本来就全都声明过，也原样。
        let fixture = fixture();
        let mut untouched = 0;
        for case in fixture["prune_cases"].as_array().expect("cases") {
            let target = case["to_tool"].as_str().expect("to_tool");
            if !deny_parameter_names(target).is_empty() {
                continue;
            }
            assert_eq!(
                strings(&case["fields_after"]),
                strings(&case["fields"]),
                "{target}"
            );
            untouched += 1;
        }
        assert!(untouched >= 3, "task_list 与未注册的名字都在夹具里");
    }

    /// 两处「顺手优化」会弄错的地方，以及夹具对它们的说法。
    #[test]
    fn the_two_places_a_tidy_reading_is_wrong() {
        let names = tool_names();
        let ghost = "web_";

        // 一：未注册的名字排在最前，注册名一个不多一个不少。
        let choices = deny_tool_choices(ghost, &names);
        assert_eq!(choices.len(), names.len() + 1);
        assert_eq!(choices.first().map(String::as_str), Some(ghost));
        assert_eq!(
            deny_tool_choices("grep", &names),
            names.iter().map(|n| n.to_string()).collect::<Vec<_>>()
        );
        assert_eq!(
            deny_tool_choices("", &names),
            names.iter().map(|n| n.to_string()).collect::<Vec<_>>(),
            "空串不是名字，不往列表里插"
        );

        // 二：正则模式关掉的是**工具选择器**，不是参数名。
        assert!(!deny_pick_tool("regex", &choices));
        assert!(declared("grep").contains(&"pattern".to_string()));
        assert!(declared(ghost).is_empty(), "没注册的名字没有 schema");
    }
}

/// The whitelist's search, tool filter and pagination, judged against the panel that
/// performs them.
///
/// `PermissionRulesManager.jsx` is the only admin panel in the source that pages, and
/// the fixture runs the component itself: one render per case, with the state injected.
/// So these assertions are not "does this look like the .jsx" but "same needle, same
/// filter, same page number, same ten rows".
#[cfg(test)]
mod permission_paging {
    use super::*;
    use std::path::PathBuf;

    fn fixture() -> serde_json::Value {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("dao-rs")
            .join("fixtures")
            .join("permission_search.json");
        let text = std::fs::read_to_string(path).expect("dao-rs/fixtures/permission_search.json");
        serde_json::from_str(&text).expect("fixture is JSON")
    }

    fn text(value: &serde_json::Value, field: &str) -> String {
        value[field].as_str().unwrap_or_default().to_string()
    }

    /// The rule as the file spells it: `kind` and `created_at` are not read by the
    /// filter or the page, so they are carried only because the struct has them.
    fn rule_from(value: &serde_json::Value) -> PermissionRule {
        PermissionRule {
            tool: text(value, "tool"),
            target: text(value, "target"),
            kind: text(value, "kind"),
            created_at: text(value, "created_at"),
        }
    }

    fn rules_of(fixture: &serde_json::Value) -> Vec<PermissionRule> {
        let rules: Vec<PermissionRule> = fixture["rules"]
            .as_array()
            .expect("rules")
            .iter()
            .map(rule_from)
            .collect();
        assert!(rules.len() > PERMISSION_PAGE_SIZE, "two pages is the point");
        rules
    }

    fn indices(value: &serde_json::Value) -> Vec<usize> {
        value
            .as_array()
            .expect("an array of indices")
            .iter()
            .map(|index| index.as_u64().expect("an index") as usize)
            .collect()
    }

    #[test]
    fn every_case_pages_the_same_way() {
        let fixture = fixture();
        assert_eq!(
            PERMISSION_PAGE_SIZE,
            fixture["page_size"].as_u64().expect("page_size") as usize,
            "the constant the .jsx prints"
        );
        let rules = rules_of(&fixture);
        let expected_options: Vec<(String, usize)> = fixture["tool_options"]
            .as_array()
            .expect("tool_options")
            .iter()
            .map(|pair| {
                (
                    pair[0].as_str().expect("tool").to_string(),
                    pair[1].as_u64().expect("count") as usize,
                )
            })
            .collect();

        let mut seen = 0;
        for case in fixture["cases"].as_array().expect("cases") {
            let keyword = case["keyword"].as_str().expect("keyword");
            let filter = case["filter"].as_str().expect("filter");
            // The source's "all tools" is the empty string; here it is `None`, which is
            // also what a dropped filter becomes.
            let filter = if filter.is_empty() {
                None
            } else {
                Some(filter)
            };
            let page = case["page"].as_u64().expect("page") as usize;

            let view = permission_view(&rules, keyword, filter, page);
            let where_ = format!("{keyword:?} {filter:?} p{page}");

            let options: Vec<(String, usize)> = view
                .options
                .iter()
                .map(|(tool, count)| ((*tool).to_string(), *count))
                .collect();
            assert_eq!(options, expected_options, "{where_}: the tool counts");
            assert_eq!(view.total, rules.len(), "{where_}: the unfiltered total");
            assert_eq!(
                view.matched,
                indices(&case["filtered"]).len(),
                "{where_}: how many the needle left"
            );
            assert_eq!(
                view.total_pages,
                case["total_pages"].as_u64().expect("total_pages") as usize,
                "{where_}: pages"
            );
            assert_eq!(
                view.page,
                case["current_page"].as_u64().expect("current_page") as usize,
                "{where_}: the clamped page"
            );

            // Compared by position: two rules can share a tool and a target, so the
            // pair is not an identity here — the row's place in the file is.
            let rows: Vec<usize> = view
                .rows
                .iter()
                .map(|row| {
                    rules
                        .iter()
                        .position(|rule| std::ptr::eq(rule, *row))
                        .expect("a row is one of the list")
                })
                .collect();
            assert_eq!(rows, indices(&case["rows"]), "{where_}: the rows on it");
            seen += 1;
        }

        assert_eq!(
            seen,
            fixture["keywords"].as_array().expect("keywords").len()
                * fixture["filters"].as_array().expect("filters").len()
                * fixture["pages"].as_array().expect("pages").len(),
            "every keyword × filter × page"
        );
    }

    /// 确认层里那句点名的文字（ADR-077）：目标可以是一段代码，问句只取第一行；
    /// 超长截断、多行的目标加省略号，恰好 60 个字符不加。
    #[test]
    fn the_confirm_line_names_one_rule() {
        assert_eq!(
            permission_rule_label("exec_command", "ls -la"),
            "exec_command · ls -la"
        );
        assert_eq!(permission_rule_label("write_file", ""), "write_file");
        assert_eq!(
            permission_rule_label("write_file", "line one\nline two"),
            "write_file · line one…"
        );
        assert_eq!(
            permission_rule_label("exec_command", &"x".repeat(80)),
            format!("exec_command · {}…", "x".repeat(60))
        );
        let sixty = "y".repeat(60);
        assert_eq!(permission_rule_label("t", &sixty), format!("t · {sixty}"));
    }

    /// The one place the port answers differently, and the chip toggle that is the
    /// only way out of a filter.
    ///
    /// The source keeps `toolFilter` after a refresh removes the last rule of a tool;
    /// a `<select>` whose value has no option then *displays* the first option, so the
    /// control says "all" while the list still filters by a tool that no longer exists.
    /// The filter is dropped instead — the filter logic is the same, the control simply
    /// stops lying.
    #[test]
    fn a_filter_that_lost_its_tool_is_dropped() {
        let fixture = fixture();
        let rules = rules_of(&fixture);
        let present = Some("write_file".to_string());
        let gone = Some("ghost_tool".to_string());
        assert_eq!(
            prune_permission_tool(present.as_ref(), &rules),
            present,
            "a tool with rules keeps its filter"
        );
        assert_eq!(prune_permission_tool(gone.as_ref(), &rules), None);
        assert_eq!(prune_permission_tool(None, &rules), None);

        // Clicking the active chip is what clears it; the "全部命令" chip is the other
        // way out, and both land on `None`.
        assert_eq!(
            toggle_permission_tool(Some("write_file"), "write_file"),
            None
        );
        assert_eq!(
            toggle_permission_tool(Some("write_file"), "edit_file"),
            Some("edit_file".to_string())
        );
        assert_eq!(
            toggle_permission_tool(None, "edit_file"),
            Some("edit_file".to_string())
        );

        // A filter that names a tool with no rules left matches nothing but is still a
        // one-page list, not an empty one: the page has rows, they just all failed.
        let ghost = permission_view(&rules, "", gone.as_deref(), 1);
        assert_eq!(ghost.matched, 0);
        assert_eq!(ghost.total_pages, 1);
        assert_eq!(ghost.page, 1);
        assert!(ghost.rows.is_empty());
        assert_eq!(ghost.total, rules.len());
    }
}
