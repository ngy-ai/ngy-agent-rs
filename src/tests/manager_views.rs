//! 提供商 / 技能 / 智能体 / 工作区四页只读查看层的快照与显示口径。

use crate::pages::agents::{agent_mcp_summary, agent_tools_summary, agent_view_snapshot};
use crate::pages::mcp_modal::mcp_view_snapshot;
use crate::pages::providers_modal::{provider_key_state, provider_view_snapshot};
use crate::pages::schedules_modal::{
    schedule_agent_display, schedule_model_display, schedule_permission_display,
    schedule_view_snapshot, schedule_workspace_display,
};
use crate::pages::skills_modal::skill_view_snapshot;
use crate::pages::workspaces::workspace_view_snapshot;
use crate::*;

fn provider(provider_id: &str, name: &str) -> Provider {
    Provider {
        provider_id: provider_id.to_string(),
        name: name.to_string(),
        protocol: "openai".to_string(),
        base_url: "http://127.0.0.1:12434/v1".to_string(),
        rpm_limit: 60,
        model_count: 3,
        created_at: "2026-12-23T08:00:00+00:00".to_string(),
        updated_at: "2026-12-23T09:00:00+00:00".to_string(),
    }
}

fn skill(root: &str, name: &str, path: &str) -> Skill {
    Skill {
        name: name.to_string(),
        display_name: name.to_string(),
        description: "技能说明".to_string(),
        path: path.to_string(),
        root: root.to_string(),
    }
}

fn agent(agent_id: &str, name: &str) -> Agent {
    Agent {
        agent_id: agent_id.to_string(),
        name: name.to_string(),
        icon: "wrench".to_string(),
        description: "说明".to_string(),
        system_prompt: "你是助手".to_string(),
        tool_names: Some(vec!["read_file".to_string()]),
        skill_names: vec!["coding".to_string()],
        mcp_servers: Vec::new(),
        is_builtin: false,
        created_at: "2026-12-23T08:00:00+00:00".to_string(),
        updated_at: "2026-12-23T09:00:00+00:00".to_string(),
    }
}

fn workspace(workspace_id: &str, name: &str) -> Workspace {
    Workspace {
        workspace_id: workspace_id.to_string(),
        name: name.to_string(),
        root_path: "E:/projects/demo".to_string(),
        created_at: "2026-12-23T08:00:00+00:00".to_string(),
        updated_at: "2026-12-23T09:00:00+00:00".to_string(),
        session_count: 2,
    }
}

fn builtin_agent(agent_id: &str) -> Agent {
    let mut agent = agent(agent_id, "");
    agent.is_builtin = true;
    agent
}

fn model(model_id: &str, name: &str) -> Model {
    Model {
        model_id: model_id.to_string(),
        name: name.to_string(),
        provider_id: "provider-1".to_string(),
        provider_name: "Local".to_string(),
        protocol: "openai".to_string(),
        base_url: "http://127.0.0.1:11434/v1".to_string(),
        supports_tool_calls: true,
        supports_image_input: false,
        thinking_mode: true,
        max_input_tokens: 0,
        max_output_tokens: 0,
        created_at: String::new(),
        updated_at: String::new(),
    }
}

fn mcp(mcp_id: &str, name: &str) -> McpServer {
    McpServer {
        mcp_id: mcp_id.to_string(),
        name: name.to_string(),
        description: "文件系统".to_string(),
        transport: "stdio".to_string(),
        target: "npx -y @modelcontextprotocol/server-filesystem".to_string(),
        created_at: "2026-12-23T08:00:00+00:00".to_string(),
        updated_at: "2026-12-23T09:00:00+00:00".to_string(),
    }
}

fn schedule(schedule_id: &str, name: &str) -> Schedule {
    Schedule {
        schedule_id: schedule_id.to_string(),
        name: name.to_string(),
        cron: "0 9 * * *".to_string(),
        prompt: "巡检磁盘".to_string(),
        agent_id: "build".to_string(),
        model_id: Some("m1".to_string()),
        workspace_id: Some("w1".to_string()),
        permission_mode: "auto_approve".to_string(),
        enabled: true,
        recurring: true,
        last_fired: String::new(),
        last_run_at: None,
        created_at: "2026-12-23T08:00:00+00:00".to_string(),
        updated_at: "2026-12-23T09:00:00+00:00".to_string(),
    }
}

#[test]
fn provider_view_copies_the_clicked_row_and_ignores_missing_ids() {
    let providers = vec![provider("p1", "本地 Ollama"), provider("p2", "线上网关")];
    assert_eq!(
        provider_view_snapshot(&providers, "p2"),
        Some(provider("p2", "线上网关"))
    );
    assert_eq!(provider_view_snapshot(&providers, "missing"), None);
}

#[test]
fn provider_key_state_only_reports_configuration_and_length() {
    assert_eq!(provider_key_state(None, Lang::En), "No key configured");
    assert_eq!(provider_key_state(Some(0), Lang::En), "No key configured");
    assert_eq!(
        provider_key_state(Some(12), Lang::En),
        "Key set (12 characters)"
    );
}

#[test]
fn skill_view_uses_root_and_name_as_identity() {
    let skills = vec![
        skill("E:/skills-a", "review", "E:/skills-a/review"),
        skill("E:/skills-b", "review", "E:/skills-b/review"),
    ];
    let picked = skill_view_snapshot(&skills, "E:/skills-b", "review").expect("skill");
    assert_eq!(picked.path, "E:/skills-b/review");
    assert_eq!(skill_view_snapshot(&skills, "E:/skills-c", "review"), None);
}

#[test]
fn agent_view_copies_the_clicked_row_and_summarizes_configuration() {
    let agents = vec![agent("a1", "构建"), agent("a2", "问答")];
    assert_eq!(
        agent_view_snapshot(&agents, "a2"),
        Some(agent("a2", "问答"))
    );
    assert_eq!(agent_view_snapshot(&agents, "missing"), None);

    assert_eq!(agent_tools_summary(None, Lang::En), "All tools");
    assert_eq!(agent_tools_summary(Some(&[]), Lang::En), "-");
    assert_eq!(
        agent_tools_summary(
            Some(&["read_file".to_string(), "write_file".to_string()]),
            Lang::En
        ),
        "read_file, write_file"
    );
}

#[test]
fn agent_mcp_summary_keeps_name_transport_and_target() {
    let servers = vec![
        serde_json::json!({
            "name": "filesystem",
            "transport": "stdio",
            "target": "npx -y @modelcontextprotocol/server-filesystem"
        }),
        serde_json::json!({"name": "docs", "transport": "http"}),
        serde_json::json!("ignored"),
        serde_json::json!({"transport": "stdio"}),
    ];
    assert_eq!(
        agent_mcp_summary(&servers),
        "filesystem · stdio · npx -y @modelcontextprotocol/server-filesystem\ndocs · http"
    );
    assert_eq!(agent_mcp_summary(&[]), "-");
}

#[test]
fn workspace_view_copies_the_clicked_row_and_ignores_missing_ids() {
    let workspaces = vec![workspace("w1", "demo"), workspace("w2", "docs")];
    assert_eq!(
        workspace_view_snapshot(&workspaces, "w2"),
        Some(workspace("w2", "docs"))
    );
    assert_eq!(workspace_view_snapshot(&workspaces, "missing"), None);
}

#[test]
fn mcp_view_copies_the_clicked_row_and_ignores_missing_ids() {
    let servers = vec![mcp("m1", "filesystem"), mcp("m2", "docs")];
    assert_eq!(mcp_view_snapshot(&servers, "m2"), Some(mcp("m2", "docs")));
    assert_eq!(mcp_view_snapshot(&servers, "missing"), None);
}

#[test]
fn schedule_view_copies_the_clicked_row_and_resolves_bindings() {
    let schedules = vec![schedule("s1", "巡检"), schedule("s2", "")];
    assert_eq!(
        schedule_view_snapshot(&schedules, "s2"),
        Some(schedule("s2", ""))
    );
    assert_eq!(schedule_view_snapshot(&schedules, "missing"), None);

    let agents = vec![builtin_agent("build"), agent("custom", "巡检助手")];
    assert_eq!(schedule_agent_display(&agents, "build", Lang::ZhCn), "构建");
    assert_eq!(
        schedule_agent_display(&agents, "custom", Lang::En),
        "巡检助手"
    );
    assert_eq!(
        schedule_agent_display(&agents, "missing", Lang::En),
        "missing"
    );
    assert_eq!(schedule_agent_display(&agents, "  ", Lang::En), "-");

    let models = vec![model("m1", "模型 A"), model("m2", "")];
    assert_eq!(
        schedule_model_display(&models, Some("m1"), Lang::En),
        "模型 A"
    );
    assert_eq!(schedule_model_display(&models, Some("m2"), Lang::En), "m2");
    assert_eq!(
        schedule_model_display(&models, Some("missing"), Lang::En),
        "missing"
    );
    assert_eq!(
        schedule_model_display(&models, None, Lang::En),
        tr(Lang::En, "scheduleFormModelDefault")
    );
    assert_eq!(
        schedule_model_display(&models, Some("   "), Lang::En),
        tr(Lang::En, "scheduleFormModelDefault")
    );

    let workspaces = vec![workspace("w1", "demo"), workspace("w2", "")];
    assert_eq!(
        schedule_workspace_display(&workspaces, Some("w1"), Lang::En),
        "demo"
    );
    assert_eq!(
        schedule_workspace_display(&workspaces, Some("w2"), Lang::En),
        "w2"
    );
    assert_eq!(
        schedule_workspace_display(&workspaces, Some("missing"), Lang::En),
        "missing"
    );
    assert_eq!(
        schedule_workspace_display(&workspaces, None, Lang::En),
        tr(Lang::En, "scheduleFormWorkspaceNone")
    );

    assert_eq!(
        schedule_permission_display("auto_approve", Lang::ZhCn),
        "自动批准"
    );
    assert_eq!(
        schedule_permission_display("", Lang::En),
        tr(Lang::En, "scheduleFormPermissionGlobal")
    );
    assert_eq!(schedule_permission_display("custom", Lang::En), "custom");
}

#[test]
fn mcp_memory_and_schedule_pages_have_view_entries_and_windows() {
    let mcp_page = include_str!("../pages/mcp.rs");
    assert!(mcp_page.contains("guiView"));
    assert!(mcp_page.contains("open_mcp_view"));
    let mcp_modal = include_str!("../pages/mcp_modal.rs");
    for needle in [
        "pub(crate) fn mcp_view_modal",
        "guiMcpViewHint",
        "close-mcp-view",
        "mcp_view_snapshot",
    ] {
        assert!(mcp_modal.contains(needle), "mcp_modal.rs missing {needle}");
    }

    let memories = include_str!("../pages/memories.rs");
    let view = memories.find("guiView").expect("memory view button");
    let edit = memories
        .find("\"memoryEditAction\"")
        .expect("memory edit button");
    assert!(view < edit, "查看按钮应紧挨在编辑按钮前");
    assert!(memories.contains("open_memory_view(view_id)"));

    let schedules = include_str!("../pages/schedules.rs");
    let view = schedules.find("guiView").expect("schedule view button");
    let edit = schedules
        .find("\"scheduleEdit\"")
        .expect("schedule edit button");
    assert!(view < edit, "查看按钮应紧挨在编辑按钮前");
    assert!(schedules.contains("open_schedule_view"));
    let schedules_modal = include_str!("../pages/schedules_modal.rs");
    for needle in [
        "pub(crate) fn schedule_view_modal",
        "guiScheduleViewHint",
        "close-schedule-view",
        "schedule_view_snapshot",
    ] {
        assert!(
            schedules_modal.contains(needle),
            "schedules_modal.rs missing {needle}"
        );
    }

    let render = include_str!("../shell/render.rs");
    assert!(render.contains("self.mcp_view_modal(cx)"));
    assert!(render.contains("self.schedule_view_modal(cx)"));
    let doc_preview = include_str!("../pages/code/doc_preview.rs");
    assert!(doc_preview.contains("|| self.mcp_view.is_some()"));
    assert!(doc_preview.contains("|| self.schedule_view.is_some()"));
}

#[test]
fn view_time_marks_utc_and_keeps_empty_as_dash() {
    assert_eq!(
        view_time("2026-12-23T08:00:00+00:00"),
        "2026-12-23 08:00:00 (UTC)"
    );
    assert_eq!(view_time(""), "-");
    assert_eq!(view_time("   "), "-");
}
