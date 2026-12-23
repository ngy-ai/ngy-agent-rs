//! 提供商 / 技能 / 智能体 / 工作区四页只读查看层的快照与显示口径。

use crate::pages::agents::{agent_mcp_summary, agent_tools_summary, agent_view_snapshot};
use crate::pages::providers_modal::{provider_key_state, provider_view_snapshot};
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
fn view_time_marks_utc_and_keeps_empty_as_dash() {
    assert_eq!(
        view_time("2026-12-23T08:00:00+00:00"),
        "2026-12-23 08:00:00 (UTC)"
    );
    assert_eq!(view_time(""), "-");
    assert_eq!(view_time("   "), "-");
}
