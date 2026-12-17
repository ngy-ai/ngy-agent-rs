//! Prompt composition, from `agent/agent_loop/prompt.py`.
//!
//! Order matters and is kept: the mode or stored preset prompt, the working
//! directory block, the workspace's `AGENTS.md`, the plan an earlier task left,
//! then earlier turns and this task's query. Blocks this slice has no runtime for
//! (MCP server status, recalled memory notes) are absent because their subsystems
//! are not ported yet; nothing here invents an empty section for them.

use dao_rs::Agent;
use serde_json::{Value, json};

use crate::agents_md::{AgentsMdInstructions, AgentsMdSettings, load_instructions};
use crate::events::EventEmitter;
use crate::messages::{with_base_dir, with_history};
use crate::modes::system_prompt_for;
use crate::tools::todo_write::render_todos;

pub const PLAIN_SYSTEM_PROMPT: &str =
    "You are a helpful assistant. Answer the user request directly and clearly.";

const TODO_SECTION: &str = "\n\n## Plan left by an earlier task\nThis conversation already has a plan; it is what the user sees as the current progress. Continue it instead of starting over: update the statuses with ``todo_write`` (sending the complete list), keep the items that still apply, and ignore the rest.\n";

/// Everything the composer reads for one run.
pub struct PromptInputs<'a> {
    pub initial_messages: Option<&'a [Value]>,
    pub history_messages: Option<&'a [Value]>,
    pub append_user_query: bool,
    pub user_query: &'a str,
    /// Absolute paths of composer image chips; empty for ordinary turns.
    pub user_images: &'a [String],
    /// Whether the configured model accepts `image_url` parts.
    pub supports_image_input: bool,
    pub agent: Option<&'a Agent>,
    pub agent_id: &'a str,
    pub enable_tools: bool,
    pub base_dir: Option<&'a str>,
    pub agents_md_settings: Option<AgentsMdSettings>,
    pub session_todos: &'a [Value],
    pub warning: Option<&'a str>,
}

/// The starting conversation plus what the log should report about it.
pub struct ComposedPrompt {
    pub messages: Vec<Value>,
    pub instructions: Option<AgentsMdInstructions>,
}

/// The mode id used when a run does not name one.
pub const DEFAULT_MODE: &str = "build";

fn normalized_mode(agent_id: &str) -> &str {
    if agent_id.trim().is_empty() {
        DEFAULT_MODE
    } else {
        agent_id
    }
}

/// Assemble the starting conversation and emit `Loaded AGENTS.md` when present.
pub fn compose_prompt(inputs: &PromptInputs<'_>, emitter: &EventEmitter) -> ComposedPrompt {
    let mut instructions: Option<AgentsMdInstructions> = None;
    let mut messages: Vec<Value>;
    if let Some(initial) = inputs.initial_messages {
        // A rebuilt transcript or caller-owned conversation is used verbatim.
        messages = initial.to_vec();
    } else {
        instructions = load_instructions(inputs.base_dir, inputs.agents_md_settings);
        let mut prompt = system_prompt_for(
            inputs.agent,
            normalized_mode(inputs.agent_id),
            inputs.enable_tools,
        );
        prompt = with_base_dir(&prompt, inputs.base_dir);
        if let Some(found) = &instructions {
            prompt = crate::agents_md::append_project_instructions(&prompt, found);
        }
        let items: Vec<Value> = inputs
            .session_todos
            .iter()
            .filter(|item| item.is_object())
            .cloned()
            .collect();
        if !items.is_empty() {
            prompt = format!("{prompt}{TODO_SECTION}\n{}", render_todos(&items));
        }
        if let Some(warning) = inputs.warning {
            if !warning.is_empty() {
                prompt = format!("{prompt}\n\n## Model settings\n{warning}");
            }
        }
        messages = vec![json!({"role": "system", "content": prompt})];
    }
    if let Some(history) = inputs.history_messages {
        if !history.is_empty() {
            messages = with_history(&messages, history);
        }
    }
    if inputs.append_user_query {
        messages.push(json!({
            "role": "user",
            "content": crate::vision::user_content(
                inputs.user_query,
                inputs.user_images,
                inputs.supports_image_input,
            ),
        }));
    }
    if let Some(found) = &instructions {
        emitter.debug("Loaded AGENTS.md", found.describe());
    }
    ComposedPrompt {
        messages,
        instructions,
    }
}

/// `append_todo_context`: keep the composer's text block available to tests.
pub fn append_todo_context(system_prompt: &str, todos: &[Value]) -> String {
    let items: Vec<Value> = todos
        .iter()
        .filter(|item| item.is_object())
        .cloned()
        .collect();
    if items.is_empty() {
        return system_prompt.to_string();
    }
    format!("{system_prompt}{TODO_SECTION}\n{}", render_todos(&items))
}

/// The plain prompt used when tools are disabled.
pub fn plain_system_prompt() -> &'static str {
    PLAIN_SYSTEM_PROMPT
}
