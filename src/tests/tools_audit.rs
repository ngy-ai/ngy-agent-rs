//! 工具页对照源 `ToolsPage.jsx` / `ToolManager.jsx` / `WebSearchManager.jsx` /
//! `WebFetchManager.jsx` 后补齐的细节（ADR-343）。

use crate::*;

fn spec(name: &str) -> &'static ToolSpec {
    dao_rs::TOOLS
        .iter()
        .find(|tool| tool.name == name)
        .unwrap_or_else(|| panic!("{name} is in TOOLS"))
}

fn agent(id: &str, name: &str, is_builtin: bool) -> Agent {
    Agent {
        agent_id: id.to_string(),
        name: name.to_string(),
        icon: String::new(),
        description: String::new(),
        system_prompt: String::new(),
        tool_names: None,
        skill_names: Vec::new(),
        mcp_servers: Vec::new(),
        is_builtin,
        created_at: "2026-01-01 00:00:00".to_string(),
        updated_at: "2026-01-01 00:00:00".to_string(),
    }
}

#[test]
fn web_backend_changed_matches_the_source_rule() {
    let config = WebBackendConfig {
        provider: "tavily".to_string(),
        api_key: "k".to_string(),
        base_url: "https://gateway.example/search".to_string(),
        source: "database".to_string(),
    };
    assert!(!web_backend_changed(
        &config,
        "tavily",
        "k",
        "https://gateway.example/search"
    ));
    assert!(web_backend_changed(
        &config,
        "serper",
        "k",
        &config.base_url
    ));
    assert!(web_backend_changed(
        &config,
        "tavily",
        "k2",
        &config.base_url
    ));
    assert!(web_backend_changed(&config, "tavily", "k", ""));
}

#[test]
fn web_backend_key_missing_only_for_keyed_providers() {
    assert!(web_backend_key_missing(
        &dao_rs::SEARCH_PROVIDERS,
        "tavily",
        ""
    ));
    assert!(web_backend_key_missing(
        &dao_rs::SEARCH_PROVIDERS,
        "tavily",
        "   "
    ));
    assert!(!web_backend_key_missing(
        &dao_rs::SEARCH_PROVIDERS,
        "tavily",
        " k "
    ));
    assert!(!web_backend_key_missing(
        &dao_rs::SEARCH_PROVIDERS,
        "duckduckgo",
        ""
    ));
    assert!(web_backend_key_missing(
        &dao_rs::FETCH_PROVIDERS,
        "deepseek",
        ""
    ));
    assert!(!web_backend_key_missing(
        &dao_rs::FETCH_PROVIDERS,
        "builtin",
        ""
    ));
}

#[test]
fn web_backend_source_label_follows_the_source_expression() {
    assert_eq!(
        web_backend_source_label(Lang::ZhCn, ToolsTab::WebSearch, "database"),
        "数据库"
    );
    assert_eq!(
        web_backend_source_label(Lang::ZhCn, ToolsTab::WebSearch, "env"),
        "环境变量"
    );
    assert_eq!(
        web_backend_source_label(Lang::ZhCn, ToolsTab::WebFetch, "database"),
        "数据库"
    );
    assert_eq!(
        web_backend_source_label(Lang::ZhCn, ToolsTab::WebFetch, "env"),
        "环境变量"
    );
    assert_eq!(
        web_backend_source_label(Lang::En, ToolsTab::WebSearch, "env"),
        "environment"
    );
}

/// 下拉选项文案照抄源 JSX（英文固定串，不随界面语言变）。
#[test]
fn provider_dropdown_labels_match_the_source_jsx() {
    let search: Vec<&str> = dao_rs::SEARCH_PROVIDERS.iter().map(|s| s.label).collect();
    assert_eq!(
        search,
        vec![
            "DuckDuckGo (keyless)",
            "DeepSeek Search",
            "Tavily",
            "Serper (Google)",
            "Bing Web Search",
        ]
    );
    let fetch: Vec<&str> = dao_rs::FETCH_PROVIDERS.iter().map(|s| s.label).collect();
    assert_eq!(
        fetch,
        vec!["Built-in (local HTTP + Markdown)", "DeepSeek Fetch",]
    );
}

/// 表头顺序照源 `ToolGroup`：工具 / 权限门禁 / 参数数 / 使用智能体 / 操作。
#[test]
fn tool_header_column_order_matches_the_source() {
    assert_eq!(
        tool_header_labels(Lang::ZhCn),
        ["工具", "权限门禁", "参数数", "使用智能体", "操作"]
    );
    let source = include_str!("../ui/tools.rs");
    let agents = source.find(".child(labels[3])").expect("agents header");
    let actions = source.find(".child(labels[4])").expect("actions header");
    assert!(agents < actions, "使用智能体列在操作列之前");
}

/// 内置智能体走 `modeBuild` / `modeAsk` / `modePlan` 翻译，自定义智能体用名字。
#[test]
fn builtin_agents_use_their_translated_display_names() {
    let agents = [
        agent("build", "Build", true),
        agent("ask", "Ask", true),
        agent("custom", "学习", false),
    ];
    let names = agent_names(spec("grep"), &agents, Lang::ZhCn);
    assert_eq!(names, vec!["构建", "问答", "学习"]);
    let names = agent_names(spec("grep"), &agents, Lang::En);
    assert_eq!(names, vec!["Build", "Ask", "学习"]);
}

/// 工具页接线：标题栏刷新、两档表单、保存走 store 写接口。
#[test]
fn tools_page_wires_refresh_and_editable_backends() {
    let page = include_str!("../pages/tools.rs");
    for needle in [
        "toolListRefresh",
        "webSearchRefresh",
        "webFetchRefresh",
        "toolbar_icon_button",
        "refresh_tools_tab",
        "sync_web_backend_form",
        "web_backend_form",
    ] {
        assert!(page.contains(needle), "pages/tools.rs missing {needle}");
    }
    let backends = include_str!("../pages/tools_backends.rs");
    for needle in [
        "set_web_search_config",
        "set_web_fetch_config",
        "webSearchSave",
        "webFetchSave",
        "webSearchCurrentSource",
        "webSearchSourceDb",
        "webSearchKeyMissing",
        "webFetchDeepseekHint",
        "webSearchApiKeyPlaceholder",
        "mask_toggle()",
        ".disabled(!changed)",
    ] {
        assert!(
            backends.contains(needle),
            "pages/tools_backends.rs missing {needle}"
        );
    }
}

/// 详情模态层照源：无智能体用 `toolDetailNoAgents`、预览是纯文本、只有有译名才给
/// 描述语言开关；测试结果框运行中显示空态（`toolTestRunning` 只在按钮上）。
#[test]
fn detail_modal_aligns_with_the_source_keys() {
    let detail = include_str!("../pages/tool_detail_modal.rs");
    assert!(detail.contains("toolDetailNoAgents"));
    assert!(!detail.contains("toolNoAgents"));
    assert!(detail.contains("tool.description_zh.is_empty()"));
    assert!(detail.contains("preview_label(tool.has_preview, lang)"));
    let result = include_str!("../ui/tool_test.rs");
    let cell = result
        .split("pub(crate) fn tool_test_result_cell")
        .nth(1)
        .expect("result cell");
    assert!(!cell.contains("toolTestRunning"), "运行中只在按钮上");
}
