//! Per-mode agent configuration, from `agent/modes.py`.
//!
//! The mode table (build / ask / plan) carries the base system prompt, the skills
//! block and which tools a mode may see. A stored agent preset wins over the mode
//! table: it names its own prompt, skills and (optionally) tool allow-list.

use crate::tools::IMPLEMENTED_TOOLS;

/// One registered skill; a skill contributes an instruction line to the prompt.
#[derive(Debug, Clone, Copy)]
pub struct Skill {
    pub name: &'static str,
    pub label: &'static str,
    pub instruction: &'static str,
}

pub const SKILLS: [Skill; 3] = [
    Skill {
        name: "step_by_step",
        label: "Step-by-step reasoning",
        instruction: "Break complex requests into explicit numbered steps before acting.",
    },
    Skill {
        name: "self_reflect",
        label: "Self-reflection",
        instruction: "After each tool result, briefly reflect on whether it moves you toward the goal.",
    },
    Skill {
        name: "cite_sources",
        label: "Cite sources",
        instruction: "When you use information from a tool, cite which tool produced it.",
    },
];

pub const DEFAULT_MODE: &str = "build";
pub const DIRECT_ANSWER_PROMPT: &str =
    "You are a helpful assistant. Answer the user request directly and clearly.";

/// One task mode's configuration.
#[derive(Debug, Clone, Copy)]
pub struct ModeConfig {
    pub id: &'static str,
    pub label: &'static str,
    pub icon: &'static str,
    pub description: &'static str,
    pub system_prompt: &'static str,
    /// `None` means every registered tool; `Some(&[])` means none.
    pub tool_names: Option<&'static [&'static str]>,
    pub skills: &'static [&'static str],
}

pub const BUILD: ModeConfig = ModeConfig {
    id: "build",
    label: "Build",
    icon: "wrench",
    description: "Implement solutions end-to-end using all available tools.",
    system_prompt: "You are a Build agent operating in a ReAct loop. Your job is to implement the user's request end-to-end: reason about the goal, use the available tools to gather information and perform actions, observe the results, and continue until the task is complete. When done, summarize what you built and the outcome.",
    tool_names: None,
    skills: &["step_by_step", "self_reflect"],
};

pub const ASK: ModeConfig = ModeConfig {
    id: "ask",
    label: "Ask",
    icon: "message",
    description: "Answer questions clearly using read-only tools when helpful.",
    system_prompt: "You are an Ask agent. Answer the user's question clearly and accurately. You may use read-only tools (such as the code interpreter) to verify facts, but do not perform side-effecting actions. If the question is ambiguous, state your assumptions before answering.",
    tool_names: Some(&[
        "code_interpreter",
        "glob",
        "grep",
        "read_file",
        "web_fetch",
        "web_browser",
        "web_search",
        "memory_search",
        "ask_user_question",
    ]),
    skills: &["cite_sources"],
};

pub const PLAN: ModeConfig = ModeConfig {
    id: "plan",
    label: "Plan",
    icon: "clipboard",
    description: "Produce a concrete plan without performing actions.",
    system_prompt: "You are a Plan agent. Do NOT execute the task. Instead, produce a concrete, ordered plan that another agent could follow: goals, milestones, required tools or information, risks, and acceptance criteria. Reason carefully and avoid calling tools that change state.",
    tool_names: Some(&[]),
    skills: &["step_by_step"],
};

/// `get_mode_config`: an unknown id falls back to the default mode.
pub fn get_mode_config(agent_id: &str) -> &'static ModeConfig {
    match agent_id {
        "ask" => &ASK,
        "plan" => &PLAN,
        _ => &BUILD,
    }
}

fn find_skill(name: &str) -> Option<&'static Skill> {
    SKILLS.iter().find(|skill| skill.name == name)
}

fn compose_prompt(prompt: &str, skill_names: &[String], enable_tools: bool) -> String {
    if !enable_tools {
        return DIRECT_ANSWER_PROMPT.to_string();
    }
    let skills: Vec<&Skill> = skill_names
        .iter()
        .filter_map(|name| find_skill(name))
        .collect();
    if skills.is_empty() {
        return prompt.to_string();
    }
    let mut lines = vec![String::new(), "## Active skills".to_string()];
    for skill in skills {
        lines.push(format!("- {}: {}", skill.label, skill.instruction));
    }
    format!("{prompt}{}", lines.join("\n"))
}

/// `build_system_prompt_from_agent`: the prompt a stored agent preset runs with.
pub fn build_system_prompt_from_agent(agent: &dao_rs::Agent, enable_tools: bool) -> String {
    compose_prompt(&agent.system_prompt, &agent.skill_names, enable_tools)
}

/// `build_system_prompt`: the prompt a mode id runs with.
pub fn build_system_prompt(agent_id: &str, enable_tools: bool) -> String {
    let config = get_mode_config(agent_id);
    let skills: Vec<String> = config.skills.iter().map(|name| name.to_string()).collect();
    compose_prompt(config.system_prompt, &skills, enable_tools)
}

/// The base prompt the loop uses: the stored preset when there is one, else the
/// mode table; no tools (or disabled tools) answer directly.
pub fn system_prompt_for(
    agent: Option<&dao_rs::Agent>,
    agent_id: &str,
    enable_tools: bool,
) -> String {
    if !enable_tools {
        return DIRECT_ANSWER_PROMPT.to_string();
    }
    match agent {
        Some(agent) => build_system_prompt_from_agent(agent, enable_tools),
        None => build_system_prompt(agent_id, enable_tools),
    }
}

/// The tools one run registers: the agent's allow-list (or the mode's) filtered to
/// the tools this crate implements, in registration order.
///
/// This is the deliberate narrowing of the executor: the source's build mode offers
/// all 32 tools, and this crate executes the subset in [`IMPLEMENTED_TOOLS`].
/// Offering a schema it cannot run would teach the model to call tools that only
/// answer "not found".
pub fn allowed_tool_names(
    agent: Option<&dao_rs::Agent>,
    agent_id: &str,
    enable_tools: bool,
) -> Vec<String> {
    if !enable_tools {
        return Vec::new();
    }
    let requested: Option<Vec<String>> = match agent {
        Some(agent) => agent.tool_names.clone(),
        None => get_mode_config(agent_id)
            .tool_names
            .map(|names| names.iter().map(|name| name.to_string()).collect()),
    };
    let allowed: Vec<String> = match requested {
        None => IMPLEMENTED_TOOLS
            .iter()
            .map(|name| name.to_string())
            .collect(),
        Some(names) => {
            // Keep the registry's registration order, like the source: it
            // builds a registry then drops the names not on the allow-list.
            IMPLEMENTED_TOOLS
                .iter()
                .filter(|implemented| names.iter().any(|name| name == *implemented))
                .map(|name| name.to_string())
                .collect()
        }
    };
    allowed
}
