//! MCP 页对照源 `McpServerManager.jsx` / `McpProbeDialog.jsx` /
//! `McpToolTestView.jsx` 的收尾（ADR-350）。

use crate::forms::mcp::{McpDraftError, mcp_target_placeholder, normalize_mcp_draft};
use crate::pages::mcp_probe_modal::{
    mcp_probe_hint, mcp_probe_protocol_label, mcp_probe_server_label,
};
use crate::*;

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

fn between<'a>(source: &'a str, start: &str, end: &str) -> &'a str {
    let start = source
        .find(start)
        .unwrap_or_else(|| panic!("missing {start}"));
    let rest = &source[start..];
    let end = rest.find(end).unwrap_or_else(|| panic!("missing {end}"));
    &rest[..end]
}

fn free_function_source<'a>(source: &'a str, signature: &str) -> &'a str {
    let start = source
        .find(signature)
        .unwrap_or_else(|| panic!("missing {signature}"));
    let rest = &source[start..];
    let end = rest
        .find("\n}\n")
        .map(|index| index + 3)
        .unwrap_or(rest.len());
    &rest[..end]
}

#[test]
fn draft_normalization_trims_and_checks_name_before_target() {
    let draft = normalize_mcp_draft(
        "  filesystem  ",
        "  local files  ",
        "stdio",
        "  npx -y @modelcontextprotocol/server-filesystem  ",
    )
    .expect("valid draft");
    assert_eq!(draft.name, "filesystem");
    assert_eq!(draft.description, "local files");
    assert_eq!(draft.transport, "stdio");
    assert_eq!(
        draft.target,
        "npx -y @modelcontextprotocol/server-filesystem"
    );

    assert_eq!(
        normalize_mcp_draft("   ", "", "stdio", "   "),
        Err(McpDraftError::NameRequired)
    );
    assert_eq!(
        normalize_mcp_draft("filesystem", "", "stdio", "   "),
        Err(McpDraftError::TargetRequired)
    );
    assert_eq!(
        normalize_mcp_draft("filesystem", "   ", "http", " https://example.test/mcp "),
        Ok(dao_rs::McpServerInput {
            name: "filesystem".to_string(),
            description: String::new(),
            transport: "http".to_string(),
            target: "https://example.test/mcp".to_string(),
        })
    );
    assert_eq!(
        mcp_target_placeholder("stdio", Lang::ZhCn),
        tr(Lang::ZhCn, "mcpFormTargetPlaceholder")
    );
    assert_eq!(
        mcp_target_placeholder("http", Lang::ZhCn),
        "https://example.com/mcp"
    );
}

#[test]
fn header_actions_has_refresh_then_create_like_the_source() {
    let page = include_str!("../pages/mcp.rs");
    let header = function_source(page, "pub(crate) fn mcp_header_actions");
    let refresh = header
        .find("mcpListRefresh")
        .expect("刷新按钮用源键 mcpListRefresh");
    let create = header
        .find("mcpFormCreate")
        .expect("新增按钮用源键 mcpFormCreate");
    assert!(refresh < create, "刷新在新增左边，与源标题栏一致");
    for needle in ["refresh-mcp", "new-mcp", "reload_mcp", "open_mcp_create"] {
        assert!(header.contains(needle), "header missing {needle}");
    }
}

#[test]
fn search_and_list_match_source_with_desktop_filters() {
    let page = include_str!("../pages/mcp.rs");
    let body = function_source(page, "pub(crate) fn mcp_page");
    for needle in [
        "mcp_scope_matches",
        "mcp_transport_matches",
        "mcp_transport_label",
        "mcpListEmpty",
        "managerSearchNoMatch",
        "MCP_NAME_WIDTH",
        "MCP_TRANSPORT_WIDTH",
    ] {
        assert!(body.contains(needle), "mcp_page missing {needle}");
    }
    let filter = function_source(page, "fn mcp_filter_bar");
    assert!(filter.contains("managerSearchResult"));
    assert!(filter.contains("mcp_filter_transport"));
    assert!(filter.contains("mcp_search_scope"));
    assert!(
        filter.contains("IconName::Search"),
        "ManagerSearch 的输入框带搜索图标"
    );
    let actions = free_function_source(page, "fn mcp_row_actions");
    for needle in ["guiView", "mcpProbeRun", "modelEdit", "modelDelete"] {
        assert!(actions.contains(needle), "mcp_row_actions missing {needle}");
    }
    assert!(
        body.contains("!self.window_modal_open()"),
        "模态打开时页内错误条不与模态内错误重复"
    );
    assert!(!page.contains("memoryNameRequired"));
}

#[test]
fn form_matches_source_order_labels_and_validation() {
    let form = include_str!("../forms/mcp.rs");
    let form_fn = function_source(form, "pub(crate) fn mcp_form");
    let name = form_fn
        .find("Input::new(&self.llm_form_inputs.mcp_name)")
        .expect("name field");
    let description = form_fn
        .find("Input::new(&self.llm_form_inputs.mcp_description)")
        .expect("description field");
    let transport = form_fn.find("mcp-transport").expect("transport dropdown");
    let target = form_fn
        .find("Input::new(&self.llm_form_inputs.mcp_target)")
        .expect("target field");
    assert!(
        name < description && description < transport && transport < target,
        "字段顺序应与源一致：名称 → 描述 → 传输方式 → 命令或 URL"
    );
    for needle in [
        "mcpFormName",
        "mcpFormDescription",
        "mcpFormTransport",
        "mcpFormTarget",
        "mcpFormCreate",
        "mcpFormEdit",
        "mcpFormSave",
        "mcpFormUpdate",
        "modelFormCancel",
        "mcp_write_error",
        "dropdown_button(",
        "mcp_transport_label",
    ] {
        assert!(form.contains(needle), "forms/mcp.rs missing {needle}");
    }
    for stale in [
        "guiMcpNamePlaceholder",
        "guiMcpDescriptionLongPlaceholder",
        "guiMcpTargetLongPlaceholder",
        "guiCreate",
        "guiEditingName",
    ] {
        assert!(!form_fn.contains(stale), "form still uses {stale}");
    }

    let page = include_str!("../pages/mcp.rs");
    let submit = function_source(page, "pub(crate) fn submit_mcp");
    assert!(submit.contains("normalize_mcp_draft"));
    assert!(submit.contains("mcpNameRequired"));
    assert!(submit.contains("mcpTargetRequired"));
    let create = function_source(page, "pub(crate) fn open_mcp_create");
    let edit = function_source(page, "pub(crate) fn open_mcp_editor");
    for source in [create, edit] {
        assert!(source.contains("mcpFormNamePlaceholder"));
        assert!(source.contains("mcpFormDescriptionPlaceholder"));
        assert!(source.contains("mcp_target_placeholder"));
        assert!(source.contains("state.focus(window, cx)"));
    }
}

#[test]
fn form_enter_subscriptions_are_wired() {
    for source in [
        include_str!("../shell/construct.rs"),
        include_str!("../shell/construct_empty.rs"),
    ] {
        assert!(source.contains("mcp_submit_on_enter"));
        assert!(source.contains("_mcp_form_subscriptions"));
    }
    let forms = include_str!("../forms/mod.rs");
    assert!(forms.contains("mcpFormNamePlaceholder"));
    assert!(forms.contains("mcpFormDescriptionPlaceholder"));
    assert!(forms.contains("mcpFormTargetPlaceholder"));
    let mcp = include_str!("../forms/mcp.rs");
    assert!(mcp.contains("pub(crate) fn mcp_submit_on_enter"));
    assert!(mcp.contains("InputEvent::PressEnter"));
    assert!(mcp.contains("this.submit_mcp(cx)"));
}

#[test]
fn probe_dialog_and_tool_test_match_source_states() {
    assert_eq!(MCP_PROBE_WIDTH, 920.);
    assert_eq!(
        mcp_probe_server_label("filesystem", "1.2.0"),
        "filesystem 1.2.0"
    );
    assert_eq!(mcp_probe_server_label("", "1.2.0"), "- 1.2.0");
    assert_eq!(mcp_probe_server_label("filesystem", ""), "filesystem");
    assert_eq!(mcp_probe_server_label("", ""), "-");
    assert_eq!(mcp_probe_protocol_label("2025-06-18"), "2025-06-18");
    assert_eq!(mcp_probe_protocol_label(""), "-");
    assert_eq!(
        mcp_probe_hint("filesystem", "http", "https://example.test/mcp"),
        "filesystem · http (Streamable HTTP) · https://example.test/mcp"
    );

    let probe = include_str!("../pages/mcp_probe_modal.rs");
    for needle in [
        "mcpProbeHint",
        "mcpProbeRunning",
        "mcpProbeStatus",
        "mcpProbeServer",
        "mcpProbeProtocol",
        "mcpProbeTools",
        "mcpProbeToolsEmpty",
        "mcpProbeToolName",
        "mcpProbeToolDescription",
        "mcpToolTestPickHint",
        "dialogClose",
        "mcp_probe_server_label",
        "mcp_probe_hint",
    ] {
        assert!(
            probe.contains(needle),
            "mcp_probe_modal.rs missing {needle}"
        );
    }
    assert!(!probe.contains("guiEditingName"));
    assert!(!probe.contains("mcpListTransport"));

    let tool_test = include_str!("../pages/mcp_tool_test.rs");
    let body = between(
        tool_test,
        "pub(crate) fn mcp_tool_test_body",
        "fn mcp_tool_test_run_button",
    );
    assert!(body.contains("toolTestEmpty"));
    assert!(body.contains("min_h(px(120.))"));
    assert!(body.contains("max_h(px(320.))"));
    assert!(
        !body.contains("toolTestRunning"),
        "源试调视图运行中仍显示空结果，不把「运行中」写进结果框"
    );
}

#[test]
fn view_and_remove_layers_keep_desktop_extensions() {
    let modal = include_str!("../pages/mcp_modal.rs");
    for needle in [
        "mcpDeleteConfirm",
        "mcp_view_modal",
        "mcp_view_snapshot",
        "mcp_transport_label",
        "guiMcpViewHint",
    ] {
        assert!(modal.contains(needle), "mcp_modal.rs missing {needle}");
    }
    let tables = include_str!("../ui/tables.rs");
    let header = between(tables, "pub(crate) fn mcp_header", "/// Tick or untick");
    assert!(header.contains("mcpListName"));
}

#[test]
fn ngy_page_hook_reaches_the_mcp_page() {
    let construct = include_str!("../shell/construct.rs");
    assert!(construct.contains("\"mcp\" => Some(Page::Mcp)"));
}
