//! 智能体页对照源 `AgentManager.jsx` / `AgentCheckList.jsx` / `AgentDetail.jsx`
//! 后补齐的细节（ADR-346）。

use crate::*;

/// 从一个函数签名切到它的收尾 `    }`：这一页的方法都在 `impl Shell` 里，
/// 内部块缩进更深，所以第一个四空格收尾就是方法边界。
fn function_source<'a>(source: &'a str, signature: &str) -> &'a str {
    let start = source
        .find(signature)
        .unwrap_or_else(|| panic!("missing {signature}"));
    let rest = &source[start..];
    let end = rest
        .find("\n    }\n")
        .map(|index| index + 6)
        .unwrap_or(rest.len());
    &rest[..end]
}

fn agent(agent_id: &str, name: &str, is_builtin: bool) -> Agent {
    Agent {
        agent_id: agent_id.to_string(),
        name: name.to_string(),
        icon: String::new(),
        description: String::new(),
        system_prompt: String::new(),
        tool_names: None,
        skill_names: Vec::new(),
        mcp_servers: Vec::new(),
        is_builtin,
        created_at: String::new(),
        updated_at: String::new(),
    }
}

fn skill(name: &str, display_name: &str, path: &str) -> Skill {
    Skill {
        name: name.to_string(),
        display_name: display_name.to_string(),
        description: format!("{name} description"),
        path: path.to_string(),
        root: "E:/skills".to_string(),
    }
}

/// 源 `AgentManager.jsx` 的标题栏是「刷新 + 新建」：刷新在左，新建在右。
#[test]
fn header_actions_has_refresh_then_create_like_the_source() {
    let page = include_str!("../pages/agents.rs");
    let header = function_source(page, "pub(crate) fn agents_header_actions");
    let refresh = header
        .find("agentListRefresh")
        .expect("刷新按钮用源键 agentListRefresh");
    let create = header
        .find("agentFormCreate")
        .expect("新建按钮用源键 agentFormCreate");
    assert!(refresh < create, "刷新在新建左边，与源标题栏一致");
    for needle in [
        "refresh-agents",
        "new-agent",
        "reload_agents",
        "reload_skills",
    ] {
        assert!(header.contains(needle), "header missing {needle}");
    }
}

/// 表格的名称列显示翻译名 + 图标（源 `agentDisplayName` + `AgentIcon`），
/// 工具 / 技能 / MCP 三列是等宽字（源 `className="mono"`）。
#[test]
fn table_uses_display_name_icon_and_mono_cells() {
    let page = include_str!("../pages/agents.rs");
    let body = function_source(page, "pub(crate) fn agents_page");
    assert!(body.contains("agent_display_name(agent, self.lang)"));
    assert!(body.contains("agent_icon_key(agent)"));
    assert!(body.contains("agent_matches(&keyword, agent, self.lang)"));
    assert_eq!(
        body.matches("font_family(theme.mono_font_family.clone())")
            .count(),
        3,
        "工具 / 技能 / MCP 三列都应是等宽字"
    );
}

/// 表单用源的那批键：标题 / 字段 / 三张清单 / 错误 / 按钮，并画出图标选择器
/// 与三张勾选清单（不再是 chip）。
#[test]
fn form_uses_source_labels_icon_picker_and_check_lists() {
    let form = include_str!("../forms/agent.rs");
    for key in [
        "agentFormCreate",
        "agentFormEdit",
        "agentFormSave",
        "agentFormUpdate",
        "agentFormIcon",
        "agentFormName",
        "agentFormDescription",
        "agentFormPrompt",
        "agentFormTools",
        "agentFormAllTools",
        "agentFormSkills",
        "agentFormMcp",
        "agentMcpManage",
        "agentSkillHint",
        "agentMcpHint",
        "agentNameRequired",
        "agentToolDetail",
        "dialogClose",
        "modelFormCancel",
    ] {
        assert!(
            form.contains(&format!("\"{key}\"")),
            "forms/agent.rs missing {key}"
        );
    }
    assert!(form.contains("AGENT_ICON_KEYS"));
    assert!(form.contains("agent_check_list("));
    assert!(form.contains("AgentCheckKind::Tool"));
    assert!(form.contains("AgentCheckKind::Skill"));
    assert!(form.contains("AgentCheckKind::Mcp"));
    assert_eq!(
        form.matches("state.focus(window, cx)").count(),
        2,
        "新建与编辑都要把焦点放到名称框（源 autoFocus）"
    );
    assert!(!form.contains("agent_icon_input"));
}

/// 源表单的 `<form onSubmit>`：两个单行输入（名称 / 描述）回车提交；系统提示词
/// 是 textarea，回车仍换行。
#[test]
fn form_submits_on_enter_from_single_line_inputs() {
    for source in [
        include_str!("../shell/construct.rs"),
        include_str!("../shell/construct_empty.rs"),
    ] {
        assert!(source.contains("_agent_name_input_subscription"));
        assert!(source.contains("_agent_description_input_subscription"));
        assert!(source.contains("agent_submit_on_enter(window, cx, &agent_name_input)"));
        assert!(source.contains("agent_submit_on_enter(window, cx, &agent_description_input)"));
    }
    let helper = include_str!("../forms/mod.rs");
    assert!(helper.contains("InputEvent::PressEnter"));
    assert!(helper.contains("this.submit_agent(cx)"));
}

/// 工具 / 技能 / MCP 的「详情」打开第二层模态（源 `AgentDetail.jsx`），挂在
/// 窗口根上且与表单互斥关系清楚：点遮罩只收这一层。
#[test]
fn item_detail_modal_is_wired_for_tools_skills_and_mcp() {
    let modal = include_str!("../pages/agents_modal.rs");
    assert!(modal.contains("pub(crate) fn agent_item_detail_modal"));
    assert!(modal.contains("agent_tool_detail("));
    assert!(modal.contains("agent_skill_detail("));
    assert!(modal.contains("agent_mcp_detail("));
    assert!(modal.contains("agentToolParams"));
    assert!(modal.contains("agentSkillIdentifier"));
    assert!(modal.contains("agentSkillInstruction"));
    assert!(modal.contains("mcpListTransport"));
    assert!(modal.contains("tool_param_head"));
    assert!(modal.contains("tool_schema_body"));

    let items = include_str!("../forms/agent_items.rs");
    for key in [
        "agentToolDetailHint",
        "agentSkillDetailHint",
        "agentMcpDetailHint",
    ] {
        assert!(
            items.contains(&format!("\"{key}\"")),
            "agent_items.rs missing {key}"
        );
    }

    let render = include_str!("../shell/render.rs");
    assert!(render.contains("agent_item_detail_modal"));
    let preview = include_str!("../pages/code/doc_preview.rs");
    assert!(preview.contains("self.agent_item_detail.is_some()"));
}

/// 图标键与显示名：认得的 icon 键优先，内置三档按 id 兜底，其余 `bot`；显示名
/// 内置三档走 `modeBuild/modeAsk/modePlan`。
#[test]
fn builtin_icons_and_display_names_follow_the_source() {
    assert_eq!(AGENT_ICON_KEYS.len(), 8);
    let build = agent("build", "Build", true);
    let ask = agent("ask", "Ask", true);
    let plan = agent("plan", "Plan", true);
    let custom = agent("c1", "巡检助手", false);
    assert_eq!(agent_icon_key(&build), "wrench");
    assert_eq!(agent_icon_key(&ask), "message");
    assert_eq!(agent_icon_key(&plan), "clipboard");
    assert_eq!(agent_icon_key(&custom), "bot");

    let mut explicit = custom.clone();
    explicit.icon = "zap".to_string();
    assert_eq!(agent_icon_key(&explicit), "zap");
    explicit.icon = "not-an-icon".to_string();
    assert_eq!(agent_icon_key(&explicit), "bot");

    assert_eq!(agent_display_name(&build, Lang::ZhCn), "构建");
    assert_eq!(agent_display_name(&ask, Lang::ZhCn), "问答");
    assert_eq!(agent_display_name(&plan, Lang::ZhCn), "规划");
    assert_eq!(agent_display_name(&custom, Lang::ZhCn), "巡检助手");

    for key in AGENT_ICON_KEYS {
        assert_ne!(key, "");
        let _ = agent_icon_name(key);
    }
}

/// 三张清单的数据照源：工具顺序 = 注册表顺序；技能内置在前、库里同名去重；
/// MCP 市场行在前、缺失旧快照在后，描述与徽章照 `agentMcpSelection.js`。
#[test]
fn check_list_items_match_the_source() {
    let tools = agent_tool_items();
    assert_eq!(tools.len(), dao_rs::TOOLS.len());
    assert_eq!(tools[0].title, dao_rs::TOOLS[0].name);
    assert!(
        tools
            .iter()
            .all(|item| matches!(item.detail, AgentItemDetail::Tool { .. }))
    );

    let library = vec![
        skill("step_by_step", "Shadowed", "E:/skills/step_by_step"),
        skill("review", "Review", "E:/skills/review"),
        skill("review", "Review again", "E:/skills2/review"),
    ];
    let skills = agent_skill_items(&library, Lang::ZhCn);
    assert_eq!(skills.len(), 4, "内置三个 + 技能库一个（同名只留第一个）");
    assert_eq!(skills[0].id, "step_by_step");
    assert_eq!(skills[0].badge.as_deref(), Some("内置"));
    assert_eq!(skills[3].id, "review");
    assert_eq!(skills[3].title, "Review");
    assert_eq!(skills[3].badge.as_deref(), Some("技能库"));

    let servers = vec![McpServer {
        mcp_id: "m1".to_string(),
        name: "filesystem".to_string(),
        description: "files".to_string(),
        transport: "http".to_string(),
        target: "https://example.test/mcp".to_string(),
        created_at: String::new(),
        updated_at: String::new(),
    }];
    let legacy = vec![dao_rs::LegacyMcp {
        name: "old".to_string(),
        transport: "stdio".to_string(),
        target: String::new(),
    }];
    let items = agent_mcp_items(&servers, &legacy, Lang::ZhCn);
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].badge.as_deref(), Some("http"));
    assert_eq!(
        items[0].description,
        "http (Streamable HTTP) · https://example.test/mcp"
    );
    assert_eq!(items[1].id, "legacy::old");
    assert_eq!(items[1].badge.as_deref(), Some("不在市场中"));
    assert_eq!(items[1].description, "stdio · -");
    assert_eq!(mcp_transport_label(""), "stdio");
    assert_eq!(mcp_transport_label("sse"), "sse");
}

/// 源 `toggleTool` / `toggleSkill` / `toggleMcp` 的语义：全选状态下取消一枚
/// 工具会转成「其余全选」；技能 / MCP 只切换自己那一项。
#[test]
fn toggles_follow_the_source_semantics() {
    let all = dao_rs::TOOLS
        .iter()
        .map(|tool| tool.name.to_string())
        .collect::<Vec<_>>();
    let first = dao_rs::TOOLS[0].name.to_string();
    let (all_tools, tools) = toggled_tool(true, &[], &first);
    assert!(!all_tools);
    assert_eq!(tools.len(), all.len() - 1);
    assert!(!tools.contains(&first));
    assert!(tools.contains(&dao_rs::TOOLS[1].name.to_string()));

    let (all_tools, tools) = toggled_tool(false, &tools, &first);
    assert!(!all_tools);
    assert_eq!(tools.len(), all.len(), "再勾回来恢复全部");

    let (all_tools, tools) = toggled_tool(false, &tools, &first);
    assert!(!all_tools);
    assert_eq!(tools.len(), all.len() - 1, "显式列表里再取消一次");

    let selection = toggled_selection(&[], "review");
    assert_eq!(selection, vec!["review".to_string()]);
    let selection = toggled_selection(&selection, "review");
    assert!(selection.is_empty());
}
