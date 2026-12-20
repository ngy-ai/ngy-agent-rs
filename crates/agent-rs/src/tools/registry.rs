//! The tool registry: enabled tools, provider-shaped schemas, MCP/subagent/
//! workflow/team wiring and direct dispatch. Split out of `tools/mod.rs` so
//! the registry and the environment each stay below the file-size rule.

use std::collections::HashMap;
use std::sync::Arc;

use serde_json::{Map, Value};

use super::env::{ToolEnv, ToolError, ToolOutcome};
use super::{
    IMPLEMENTED_TOOLS, TOOL_SCHEMAS_JSON, ask_user_question, code_interpreter,
    computer_control, computer_observe, delete_file, edit_file, exec_command, glob, grep,
    mcp, memory_tools, read_file, skill_create, subagent, task_tools, team_port,
    team_protocol, team_send, team_shutdown, team_spawn, team_status, todo_write,
    vault_http, web_browser, web_fetch, web_search, workflow, write_file, write_stdin,
};
use crate::events::EventEmitter;

/// What the loop dispatches through: the real registry in production, a scripted
/// stand-in in loop tests.
pub trait ToolExecutor: Send + Sync {
    fn schemas(&self) -> Vec<Value>;
    fn execute_tool(
        &self,
        name: &str,
        arguments: &Map<String, Value>,
        emitter: &EventEmitter,
    ) -> Result<ToolOutcome, ToolError>;
}

impl ToolExecutor for ToolRegistry {
    fn schemas(&self) -> Vec<Value> {
        ToolRegistry::schemas(self)
    }

    fn execute_tool(
        &self,
        name: &str,
        arguments: &Map<String, Value>,
        emitter: &EventEmitter,
    ) -> Result<ToolOutcome, ToolError> {
        ToolRegistry::execute_tool(self, name, arguments, emitter)
    }
}

/// The parent-tool snapshot the team hub builds each teammate registry from.
pub(crate) struct TeamBlueprint {
    pub(crate) env: Arc<ToolEnv>,
    pub(crate) enabled: Vec<String>,
    pub(crate) schemas: HashMap<String, Value>,
    pub(crate) schema_key: &'static str,
    pub(crate) mcp: Option<Arc<mcp_probe::McpBridge>>,
    pub(crate) mcp_tools: Vec<String>,
}

impl TeamBlueprint {
    pub(crate) fn teammate_env(&self, name: &str) -> Arc<ToolEnv> {
        Arc::new(self.env.for_teammate(name))
    }

    pub(crate) fn teammate_registry(
        &self,
        hub: crate::team::TeamHub,
        name: &str,
        env: Arc<ToolEnv>,
    ) -> ToolRegistry {
        let enabled: Vec<String> = self
            .enabled
            .iter()
            .filter(|tool| !crate::team::is_excluded_from_teammate(tool))
            .cloned()
            .collect();
        let mut schemas = HashMap::new();
        for tool in enabled.iter().chain(self.mcp_tools.iter()) {
            if let Some(schema) = self.schemas.get(tool) {
                schemas.insert(tool.clone(), schema.clone());
            }
        }
        ToolRegistry {
            env,
            enabled,
            schemas,
            schema_key: self.schema_key,
            mcp: self.mcp.clone(),
            mcp_tools: self.mcp_tools.clone(),
            subagent: None,
            workflow: None,
            team: Some(Arc::new(hub)),
            team_hub: None,
            team_sender: name.to_string(),
        }
    }
}

/// The registry one run carries: enabled tool names, shared env and cached schemas.
pub struct ToolRegistry {
    pub env: Arc<ToolEnv>,
    pub enabled: Vec<String>,
    schemas: HashMap<String, Value>,
    schema_key: &'static str,
    mcp: Option<Arc<mcp_probe::McpBridge>>,
    mcp_tools: Vec<String>,
    pub(super) subagent: Option<Arc<dyn crate::subagent::SubagentRunner>>,
    pub(super) workflow: Option<Arc<dyn crate::tools::workflow::WorkflowToolRunner>>,
    pub(super) team: Option<Arc<dyn team_port::TeamPort>>,
    team_hub: Option<crate::team::TeamHub>,
    pub(super) team_sender: String,
}

/// The schema shape a configured provider protocol asks for
/// (`ToolRegistry.normalize_provider` plus `_ADAPTERS` in the source).
///
/// `None` is the source's `ValueError("Unsupported provider: ...")`; the loop then
/// falls back to OpenAI schemas (and, in the source, the OpenAI adapter).
pub fn schema_key_for(protocol: &str) -> Option<&'static str> {
    match dao_rs::canonical_protocol(protocol).as_str() {
        "openai" => Some("openai"),
        "anthropic" | "anthropic_compatible" => Some("anthropic"),
        "gemini" => Some("gemini"),
        "bedrock" => Some("bedrock"),
        "mcp" => Some("mcp"),
        _ => None,
    }
}

pub(crate) fn reshape_schema(openai_entry: &Value, key: &str) -> Value {
    let function = openai_entry.get("function").unwrap_or(&Value::Null);
    let name = function.get("name").cloned().unwrap_or(Value::Null);
    let description = function.get("description").cloned().unwrap_or(Value::Null);
    let parameters = function
        .get("parameters")
        .cloned()
        .unwrap_or_else(|| serde_json::json!({}));
    match key {
        "anthropic" => serde_json::json!({
            "name": name,
            "description": description,
            "input_schema": parameters,
        }),
        "gemini" => serde_json::json!({
            "name": name,
            "description": description,
            "parameters": parameters,
        }),
        "bedrock" => serde_json::json!({
            "toolSpec": {
                "name": name,
                "description": description,
                "inputSchema": {"json": parameters},
            }
        }),
        "mcp" => serde_json::json!({
            "name": name,
            "description": description,
            "inputSchema": parameters,
            "annotations": {},
        }),
        _ => openai_entry.clone(),
    }
}

impl ToolRegistry {
    pub fn new(env: Arc<ToolEnv>, enabled: Vec<String>) -> Self {
        Self::with_schema_protocol(env, enabled, "openai")
    }

    /// A registry whose `schemas()` returns the tool shape `protocol` speaks.
    /// An unknown protocol keeps the OpenAI shape, like the source's runtime does
    /// after its schema lookup raises `ValueError`.
    pub fn with_schema_protocol(
        env: Arc<ToolEnv>,
        enabled: Vec<String>,
        protocol: &str,
    ) -> Self {
        let schema_key = schema_key_for(protocol).unwrap_or("openai");
        let all: Map<String, Value> = serde_json::from_str(TOOL_SCHEMAS_JSON).unwrap_or_default();
        let mut schemas = HashMap::new();
        for name in &enabled {
            if let Some(schema) = all.get(name) {
                schemas.insert(name.clone(), reshape_schema(schema, schema_key));
            }
        }
        Self {
            env,
            enabled,
            schemas,
            schema_key,
            mcp: None,
            mcp_tools: Vec::new(),
            subagent: None,
            workflow: None,
            team: None,
            team_hub: None,
            team_sender: crate::tools::team_protocol::LEAD.to_string(),
        }
    }

    /// Give the `subagent` tool its nested-loop runner. The child registry is
    /// built here as a template carrying the parent's tools minus the source's
    /// exclusions, the same environment (workspace, gate, checkpoint, background)
    /// and the parent's dynamically registered MCP tools.
    pub fn attach_subagent(
        &mut self,
        provider: Arc<dyn crate::provider::ChatProvider>,
        emitter: EventEmitter,
        should_stop: Option<crate::loop_run::StopCheck>,
        stream: bool,
    ) {
        self.attach_subagent_with_steps(
            provider,
            emitter,
            should_stop,
            stream,
            crate::subagent::DEFAULT_SUBAGENT_MAX_STEPS,
        );
    }

    /// [`Self::attach_subagent`] with an explicit turn cap (the source's
    /// `make_subagent_runner(max_steps=...)`).
    pub fn attach_subagent_with_steps(
        &mut self,
        provider: Arc<dyn crate::provider::ChatProvider>,
        emitter: EventEmitter,
        should_stop: Option<crate::loop_run::StopCheck>,
        stream: bool,
        max_steps: usize,
    ) {
        if !self.has_tool(crate::subagent::SUBAGENT_TOOL_NAME) {
            return;
        }
        let child = self.child_registry();
        self.subagent = Some(Arc::new(crate::subagent::SubagentLoop::new(
            child,
            provider,
            emitter,
            should_stop,
            max_steps,
            stream,
        )));
    }

    /// Bind an arbitrary runner (tests); production uses [`Self::attach_subagent`].
    pub fn set_subagent_runner(&mut self, runner: Arc<dyn crate::subagent::SubagentRunner>) {
        self.subagent = Some(runner);
    }

    pub fn has_subagent_runner(&self) -> bool {
        self.subagent.is_some()
    }

    /// Give the `workflow` tool its runtime, when the run has the tool: the
    /// runtime needs the provider and the event sink, and a mode without the
    /// tool (`ask`, `plan`) must not pay for a runtime it cannot reach.
    pub fn attach_workflow(
        &mut self,
        provider: Arc<dyn crate::provider::ChatProvider>,
        emitter: EventEmitter,
        should_stop: Option<crate::loop_run::StopCheck>,
        base_dir: Option<&str>,
    ) {
        if !self.has_tool(crate::tools::workflow::WORKFLOW_TOOL_NAME) {
            return;
        }
        let runtime = crate::workflow::WorkflowRuntime::new(
            Arc::new(crate::workflow::ProviderAgentRunner::new(provider, false)),
            None,
            base_dir.map(str::to_string),
            emitter,
            should_stop,
        );
        self.workflow = Some(Arc::new(runtime));
    }

    /// Bind an arbitrary runner (tests); production uses [`Self::attach_workflow`].
    pub fn set_workflow_runner(
        &mut self,
        runner: Arc<dyn crate::tools::workflow::WorkflowToolRunner>,
    ) {
        self.workflow = Some(runner);
    }

    pub fn has_workflow_runner(&self) -> bool {
        self.workflow.is_some()
    }

    /// Give the `team_*` tools the hub that owns teammates and mailboxes. A
    /// mode without those tools (`ask`, `plan`) pays for no hub.
    pub fn attach_team(
        &mut self,
        provider: Arc<dyn crate::provider::ChatProvider>,
        emitter: EventEmitter,
        should_stop: Option<crate::loop_run::StopCheck>,
        stream: bool,
    ) {
        self.attach_team_with_limits(
            provider,
            emitter,
            should_stop,
            stream,
            crate::team::DEFAULT_TEAMMATE_MAX_STEPS,
            crate::team::IDLE_POLL_SECONDS,
        );
    }

    /// [`Self::attach_team`] with explicit teammate turn cap and idle poll.
    #[allow(clippy::too_many_arguments)]
    pub fn attach_team_with_limits(
        &mut self,
        provider: Arc<dyn crate::provider::ChatProvider>,
        emitter: EventEmitter,
        should_stop: Option<crate::loop_run::StopCheck>,
        stream: bool,
        max_steps: usize,
        idle_poll: f64,
    ) {
        let has_team = team_protocol::TEAM_TOOL_NAMES
            .iter()
            .any(|name| self.has_tool(name));
        if !has_team {
            return;
        }
        let blueprint = TeamBlueprint {
            env: self.env.clone(),
            enabled: self.enabled.clone(),
            schemas: self.schemas.clone(),
            schema_key: self.schema_key,
            mcp: self.mcp.clone(),
            mcp_tools: self.mcp_tools.clone(),
        };
        let hub = crate::team::TeamHub::new(
            blueprint,
            provider,
            emitter,
            should_stop,
            stream,
            max_steps,
            idle_poll,
        );
        self.team = Some(Arc::new(hub.clone()));
        self.team_hub = Some(hub);
    }

    /// Bind an arbitrary port (tests); production uses [`Self::attach_team`].
    pub fn set_team_port(&mut self, port: Arc<dyn team_port::TeamPort>, sender: &str) {
        self.team = Some(port);
        self.team_sender = team_port::sender_of(sender);
    }

    pub fn team_hub(&self) -> Option<crate::team::TeamHub> {
        self.team_hub.clone()
    }

    pub fn team_sender(&self) -> &str {
        &self.team_sender
    }

    /// `_build_child_registry`: the parent's tools minus `CHILD_EXCLUDED_TOOLS`,
    /// with the parent's MCP tools copied under their registered names.
    fn child_registry(&self) -> Self {
        let enabled: Vec<String> = self
            .enabled
            .iter()
            .filter(|name| !crate::subagent::is_excluded_from_child(name))
            .cloned()
            .collect();
        let mut schemas = HashMap::new();
        for name in enabled.iter().chain(self.mcp_tools.iter()) {
            if let Some(schema) = self.schemas.get(name) {
                schemas.insert(name.clone(), schema.clone());
            }
        }
        Self {
            env: self.env.clone(),
            enabled,
            schemas,
            schema_key: self.schema_key,
            mcp: self.mcp.clone(),
            mcp_tools: self.mcp_tools.clone(),
            subagent: None,
            workflow: None,
            team: None,
            team_hub: None,
            team_sender: crate::tools::team_protocol::LEAD.to_string(),
        }
    }

    /// Register the tools a run's MCP bridge connected. Their names are unique
    /// against the enabled built-ins, and their schemas use this registry's
    /// provider protocol shape.
    pub fn register_mcp(&mut self, bridge: Arc<mcp_probe::McpBridge>) {
        let registered = bridge.register(&self.enabled);
        for tool in registered {
            let schema = mcp::schema_entry(&tool, self.schema_key);
            self.schemas.insert(tool.name.clone(), schema);
            self.mcp_tools.push(tool.name);
        }
        self.mcp = Some(bridge);
    }

    pub fn has_tool(&self, name: &str) -> bool {
        self.enabled.iter().any(|enabled| enabled == name)
            || self.mcp_tools.iter().any(|tool| tool == name)
    }

    pub fn is_mcp_tool(&self, name: &str) -> bool {
        self.mcp_tools.iter().any(|tool| tool == name)
    }

    pub fn mcp_statuses(&self) -> Vec<Value> {
        self.mcp
            .as_ref()
            .map(|bridge| bridge.statuses_json())
            .unwrap_or_default()
    }

    /// Forward one dynamic MCP tool call and translate its decoded image files
    /// into the same attachment type the vision layer uses for user images.
    pub fn execute_mcp(
        &self,
        name: &str,
        arguments: &Map<String, Value>,
    ) -> Result<ToolOutcome, ToolError> {
        let Some(bridge) = self.mcp.as_ref() else {
            return Err(ToolError::new(format!("Tool '{name}' not found")));
        };
        let outcome = bridge
            .call(name, arguments)
            .map_err(|error| ToolError::new(error.message))?;
        Ok(ToolOutcome {
            model_text: outcome.model_text,
            event_category: None,
            event_title: String::new(),
            details: Value::Null,
            images: outcome
                .images
                .into_iter()
                .map(|image| crate::vision::ToolImage::new(image.path, image.mime_type))
                .collect(),
        })
    }

    /// The provider-shaped `tools` array in the configured order.
    pub fn schemas(&self) -> Vec<Value> {
        self.enabled
            .iter()
            .chain(self.mcp_tools.iter())
            .filter_map(|name| self.schemas.get(name).cloned())
            .collect()
    }

}

/// Whether this crate carries an executor for `name`.
pub fn is_implemented(name: &str) -> bool {
    IMPLEMENTED_TOOLS.contains(&name)
}

/// Dispatch an implemented tool without the registry's allow-list or permission
/// gate. The tool-test route needs exactly this: it bypasses the broker by design
/// (the window confirms gated tests before calling it), and every other name
/// answers `None` so callers can keep "not ported" distinct from a tool failure.
pub fn run_implemented(
    env: &ToolEnv,
    name: &str,
    arguments: &Map<String, Value>,
) -> Option<Result<ToolOutcome, ToolError>> {
    let args = Value::Object(arguments.clone());
    match name {
        "todo_write" => Some(todo_write::execute(env, &args)),
        "memory_search" => Some(Ok(memory_tools::search(env, arguments))),
        "memory_save" => Some(Ok(memory_tools::save(env, arguments))),
        "task_create" => Some(Ok(task_tools::create(env, arguments))),
        "task_update" => Some(Ok(task_tools::update(env, arguments))),
        "task_list" => Some(Ok(task_tools::list(env))),
        "task_get" => Some(Ok(task_tools::get(env, arguments))),
        "task_claim" => Some(Ok(task_tools::claim(env, arguments))),
        "task_complete" => Some(Ok(task_tools::complete(env, arguments))),
        "subagent" => Some(subagent::execute(arguments, None)),
        "workflow" => Some(workflow::execute(arguments, None)),
        "team_spawn" => Some(team_spawn::execute(arguments, None)),
        "team_send" => Some(team_send::execute(
            arguments,
            None,
            crate::tools::team_protocol::LEAD,
        )),
        "team_status" => Some(team_status::execute(arguments, None)),
        "team_shutdown" => Some(team_shutdown::execute(arguments, None)),
        "code_interpreter" => Some(code_interpreter::execute(arguments)),
        "glob" => Some(Ok(glob::execute(env, &args))),
        "grep" => Some(Ok(grep::execute(env, &args))),
        "web_search" => Some(Ok(web_search::execute(env, arguments))),
        "web_fetch" => Some(Ok(web_fetch::execute(env, arguments))),
        "web_browser" => Some(web_browser::execute(env, arguments)),
        "vault_http" => Some(Ok(vault_http::execute(env, arguments))),
        "read_file" => Some(Ok(read_file::execute(env, &args))),
        "edit_file" => Some(Ok(edit_file::execute(env, &args))),
        "write_file" => Some(Ok(write_file::execute(env, &args))),
        "delete_file" => Some(Ok(delete_file::execute(env, &args))),
        "exec_command" => Some(Ok(exec_command::execute(env, &args))),
        "write_stdin" => Some(Ok(write_stdin::execute(env, &args))),
        "computer_observe" => Some(Ok(computer_observe::execute(env, arguments))),
        "computer_control" => Some(Ok(computer_control::execute(env, arguments))),
        "ask_user_question" => Some(Ok(ask_user_question::execute(
            env,
            arguments,
            &EventEmitter::disabled(),
        ))),
        "skill_create" => Some(Ok(skill_create::execute(env, &args))),
        _ => None,
    }
}
