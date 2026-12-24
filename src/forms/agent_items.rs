//! 智能体表单里三张勾选清单的数据：工具、技能、MCP（源 `AgentManager.jsx` 的
//! `toolItems` / `skillItems` / `mcpItems` 与 `agentMcpSelection.js`）。
//!
//! 每项除了标题、描述、徽章，还带着点「详情」时模态层要画的快照；这样点开之后
//! 列表再变，层里的内容仍是点下去那一刻的那一项（与 `agent_view` 同一口径）。

use std::collections::HashSet;

use crate::*;

/// 徽章色调：内置（主色）/ 技能库与传输方式（中性）/ 缺失（警告）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AgentBadgeTone {
    Builtin,
    Library,
    Warning,
}

/// 详情模态层的内容快照（源 `AgentDetail.jsx` 的三种 `detail.type`）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum AgentItemDetail {
    Tool {
        name: String,
    },
    Skill {
        builtin: bool,
        name: String,
        title: String,
        description: String,
        path: String,
        instruction: String,
    },
    Mcp {
        name: String,
        transport: String,
        target: String,
        description: String,
    },
}

impl AgentItemDetail {
    pub(crate) fn title(&self) -> &str {
        match self {
            Self::Tool { name } => name,
            Self::Skill { title, .. } => title,
            Self::Mcp { name, .. } => name,
        }
    }

    pub(crate) fn hint_key(&self) -> &'static str {
        match self {
            Self::Tool { .. } => "agentToolDetailHint",
            Self::Skill { .. } => "agentSkillDetailHint",
            Self::Mcp { .. } => "agentMcpDetailHint",
        }
    }
}

/// 勾选清单的一行（源 `AgentCheckList` 的 `item`）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AgentCheckItem {
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) description: String,
    pub(crate) badge: Option<String>,
    pub(crate) badge_tone: AgentBadgeTone,
    pub(crate) detail: AgentItemDetail,
}

/// 源 `toolItems`：注册表顺序，标题是工具名，描述是英文注册文本。
pub(crate) fn agent_tool_items() -> Vec<AgentCheckItem> {
    dao_rs::TOOLS
        .iter()
        .map(|tool| AgentCheckItem {
            id: tool.name.to_string(),
            title: tool.name.to_string(),
            description: tool.description.to_string(),
            badge: None,
            badge_tone: AgentBadgeTone::Builtin,
            detail: AgentItemDetail::Tool {
                name: tool.name.to_string(),
            },
        })
        .collect()
}

/// 源 `skillItems`：内置三个在前，技能库在后；同名时内置优先、库里先见到的优先。
pub(crate) fn agent_skill_items(library: &[Skill], lang: Lang) -> Vec<AgentCheckItem> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut items = Vec::new();
    for (name, label, instruction) in BUILTIN_SKILLS {
        seen.insert(name.to_string());
        items.push(AgentCheckItem {
            id: name.to_string(),
            title: label.to_string(),
            description: instruction.to_string(),
            badge: Some(tr(lang, "agentBuiltin").to_string()),
            badge_tone: AgentBadgeTone::Builtin,
            detail: AgentItemDetail::Skill {
                builtin: true,
                name: name.to_string(),
                title: label.to_string(),
                description: instruction.to_string(),
                path: String::new(),
                instruction: instruction.to_string(),
            },
        });
    }
    for skill in library {
        if !seen.insert(skill.name.clone()) {
            continue;
        }
        let title = if skill.display_name.is_empty() {
            skill.name.clone()
        } else {
            skill.display_name.clone()
        };
        items.push(AgentCheckItem {
            id: skill.name.clone(),
            title: title.clone(),
            description: skill.description.clone(),
            badge: Some(tr(lang, "agentSkillLibrary").to_string()),
            badge_tone: AgentBadgeTone::Library,
            detail: AgentItemDetail::Skill {
                builtin: false,
                name: skill.name.clone(),
                title,
                description: skill.description.clone(),
                path: skill.path.clone(),
                instruction: String::new(),
            },
        });
    }
    items
}

/// `mcpTransportLabel`（`shared.jsx`）：`http` 展开成 Streamable HTTP，其余原样，
/// 空串回退 `stdio`。
pub(crate) fn mcp_transport_label(transport: &str) -> String {
    match transport {
        "http" => "http (Streamable HTTP)".to_string(),
        "" => "stdio".to_string(),
        other => other.to_string(),
    }
}

fn mcp_description(transport: &str, target: &str) -> String {
    format!(
        "{} · {}",
        mcp_transport_label(transport),
        if target.is_empty() { "-" } else { target }
    )
}

/// 源 `buildMcpItems`：市场里的服务在前（徽章是原始 transport），再是市场里已
/// 不存在的旧快照（徽章 `agentMcpMissing`）。
pub(crate) fn agent_mcp_items(
    servers: &[McpServer],
    legacy: &[dao_rs::LegacyMcp],
    lang: Lang,
) -> Vec<AgentCheckItem> {
    let mut items: Vec<AgentCheckItem> = servers
        .iter()
        .map(|server| AgentCheckItem {
            id: server.mcp_id.clone(),
            title: server.name.clone(),
            description: mcp_description(&server.transport, &server.target),
            badge: Some(server.transport.clone()),
            badge_tone: AgentBadgeTone::Library,
            detail: AgentItemDetail::Mcp {
                name: server.name.clone(),
                transport: server.transport.clone(),
                target: server.target.clone(),
                description: server.description.clone(),
            },
        })
        .collect();
    for entry in legacy {
        items.push(AgentCheckItem {
            id: dao_rs::legacy_mcp_id(&entry.name),
            title: entry.name.clone(),
            description: mcp_description(&entry.transport, &entry.target),
            badge: Some(tr(lang, "agentMcpMissing").to_string()),
            badge_tone: AgentBadgeTone::Warning,
            detail: AgentItemDetail::Mcp {
                name: entry.name.clone(),
                transport: entry.transport.clone(),
                target: entry.target.clone(),
                description: String::new(),
            },
        });
    }
    items
}

/// 源 `toggleTool`：全选状态下取消一枚工具会转成「其余全选」的显式列表；
/// 其余情况按显式列表加 / 减，顺序保持首次勾选的先后。
pub(crate) fn toggled_tool(all_tools: bool, tools: &[String], name: &str) -> (bool, Vec<String>) {
    if all_tools {
        let kept = dao_rs::TOOLS
            .iter()
            .map(|tool| tool.name.to_string())
            .filter(|item| item != name)
            .collect();
        (false, kept)
    } else if let Some(index) = tools.iter().position(|item| item == name) {
        let mut next = tools.to_vec();
        next.remove(index);
        (false, next)
    } else {
        let mut next = tools.to_vec();
        next.push(name.to_string());
        (false, next)
    }
}

/// 技能 / MCP 的勾选切换：已在列表里就移除，否则追加（源 `toggleSkill` / `toggleMcp`）。
pub(crate) fn toggled_selection(selection: &[String], name: &str) -> Vec<String> {
    if let Some(index) = selection.iter().position(|item| item == name) {
        let mut next = selection.to_vec();
        next.remove(index);
        next
    } else {
        let mut next = selection.to_vec();
        next.push(name.to_string());
        next
    }
}
