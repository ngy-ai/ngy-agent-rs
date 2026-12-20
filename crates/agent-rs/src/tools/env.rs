//! Tool outcomes, errors, permission mode and the shared per-run
//! environment (`agent/tools/registry.py` types). Split out of `tools/mod.rs`
//! so the registry and the environment each stay below the file-size rule.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use dao_rs::Store;
use serde_json::Value;

use super::background;
use crate::file_access::FileAccess;
use crate::jsonutil::dumps_ascii;

/// What a tool returns to the loop: text for the model plus the event a dedicated
/// tool outcome wants published right after `tool_result`.
#[derive(Debug, Clone)]
pub struct ToolOutcome {
    pub model_text: String,
    pub event_category: Option<String>,
    pub event_title: String,
    pub details: Value,
    pub images: Vec<crate::vision::ToolImage>,
}

impl ToolOutcome {
    /// A plain dict result: rendered with `json.dumps` (ASCII escapes), no event.
    pub fn from_payload(payload: &Value) -> Self {
        Self {
            model_text: dumps_ascii(payload),
            event_category: None,
            event_title: String::new(),
            details: Value::Null,
            images: Vec::new(),
        }
    }

    pub fn with_event(model_text: String, category: &str, title: String, details: Value) -> Self {
        Self {
            model_text,
            event_category: Some(category.to_string()),
            event_title: title,
            details,
            images: Vec::new(),
        }
    }
}

/// A tool raised; the loop turns it into `Error: {message}` and an error event.
#[derive(Debug, Clone)]
pub struct ToolError {
    pub message: String,
    pub reason: Option<String>,
}

impl ToolError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            reason: None,
        }
    }

    pub fn with_reason(message: impl Into<String>, reason: &str) -> Self {
        Self {
            message: message.into(),
            reason: Some(reason.to_string()),
        }
    }
}

impl From<std::io::Error> for ToolError {
    fn from(error: std::io::Error) -> Self {
        Self::new(error.to_string())
    }
}

/// The window's composer permission mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionMode {
    Ask,
    AutoApprove,
    DenyAll,
}

impl PermissionMode {
    pub fn parse(value: &str) -> Self {
        match value.trim() {
            "auto_approve" => Self::AutoApprove,
            "deny_all" => Self::DenyAll,
            _ => Self::Ask,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ask => "ask",
            Self::AutoApprove => "auto_approve",
            Self::DenyAll => "deny_all",
        }
    }
}

/// A confirmed full read recorded for the write/edit/delete guard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReadStamp {
    pub modified_ns: u128,
    pub size: u64,
}

/// Shared state a run's tools read and write.
pub struct ToolEnv {
    pub access: FileAccess,
    pub ledger: Mutex<HashMap<String, ReadStamp>>,
    pub store: Option<Arc<Mutex<Store>>>,
    /// In-memory memory library when no `Store` is bound (the tool tester and
    /// library callers); the source's `InMemoryMemoryStore`.
    pub memories: Arc<Mutex<Vec<dao_rs::Memory>>>,
    /// In-memory task board when no `Store` is bound.
    pub board_tasks: Arc<Mutex<Vec<dao_rs::BoardTask>>>,
    /// The deployment's memory switch at run start (`MemoryBook.enabled`).
    pub memory_enabled: bool,
    /// Output token budget for one tool result; 0 resolves to the default.
    pub max_tokens: i64,
    /// The run's provider protocol and model name, for the tokenizer backends
    /// (`agent/tools/tokenizers.py`): DeepSeek models use the HuggingFace
    /// tokenizer, everything else tiktoken with the foreign-model penalty.
    pub provider: String,
    pub model: String,
    /// Scratch directory for large tool output; `None` derives the default tree.
    pub scratch_dir: Option<PathBuf>,
    /// Where `skill_create` installs a skill. `None` keeps the tool but answers
    /// "not configured" (the source's `ToolRegistry(skills_root=None)`).
    pub skills_root: Option<String>,
    /// The window's confirmation/question channel. `None` means nobody can be
    /// asked: confirmations fail closed with `timeout`, questions answer
    /// `no_client` (the source's library-caller shape).
    pub prompts: Option<Arc<crate::prompts::PromptBroker>>,
    /// "Allow for this task" approvals, keyed on `(tool, target)`.
    pub session_rules: Arc<Mutex<Vec<(String, String)>>>,
    pub session_id: String,
    pub task_id: String,
    /// The task-board claimant; `None` keeps the conversation's session id.
    /// A teammate uses the parent's board with its own name.
    pub board_owner: Option<String>,
    /// A teammate's checklist is its own; it never overwrites the lead's row.
    pub todo_private: bool,
    /// The private git history this run's mutating tool calls are recorded in.
    pub checkpoint: Option<Arc<checkpoint_rs::CheckpointStore>>,
    /// The run's background-command ledger (ADR-235).
    pub background: Option<Arc<background::BackgroundTasks>>,
    pub should_stop: Option<Arc<AtomicBool>>,
    pub permission_mode: PermissionMode,
}

impl ToolEnv {
    pub fn new(base_dir: Option<&str>, permission_mode: PermissionMode) -> Self {
        Self {
            access: FileAccess::new(base_dir),
            ledger: Mutex::new(HashMap::new()),
            store: None,
            memories: Arc::new(Mutex::new(Vec::new())),
            board_tasks: Arc::new(Mutex::new(Vec::new())),
            memory_enabled: true,
            max_tokens: 0,
            provider: String::new(),
            model: String::new(),
            scratch_dir: None,
            skills_root: None,
            prompts: None,
            session_rules: Arc::new(Mutex::new(Vec::new())),
            session_id: String::new(),
            task_id: String::new(),
            board_owner: None,
            todo_private: false,
            checkpoint: None,
            background: None,
            should_stop: None,
            permission_mode,
        }
    }

    /// The environment a teammate sees: same workspace, policy, store, memory
    /// library, board, checkpoint and background ledger; its own read ledger,
    /// task-board claimant and private checklist.
    pub fn for_teammate(&self, name: &str) -> Self {
        Self {
            access: self.access.clone(),
            ledger: Mutex::new(HashMap::new()),
            store: self.store.clone(),
            memories: self.memories.clone(),
            board_tasks: self.board_tasks.clone(),
            memory_enabled: self.memory_enabled,
            max_tokens: self.max_tokens,
            provider: self.provider.clone(),
            model: self.model.clone(),
            scratch_dir: self.scratch_dir.clone(),
            skills_root: self.skills_root.clone(),
            prompts: self.prompts.clone(),
            session_rules: self.session_rules.clone(),
            session_id: self.session_id.clone(),
            task_id: self.task_id.clone(),
            board_owner: Some(name.to_string()),
            todo_private: true,
            checkpoint: self.checkpoint.clone(),
            background: self.background.clone(),
            should_stop: self.should_stop.clone(),
            permission_mode: self.permission_mode,
        }
    }

    pub fn record_read(&self, key: &str, stamp: ReadStamp) {
        if let Ok(mut ledger) = self.ledger.lock() {
            ledger.insert(key.to_string(), stamp);
        }
    }

    pub fn has_full_read(&self, key: &str, stamp: ReadStamp) -> bool {
        self.ledger
            .lock()
            .map(|ledger| ledger.get(key).is_some_and(|recorded| *recorded == stamp))
            .unwrap_or(false)
    }

    /// The stamp recorded for a path, if this run has read it in full.
    pub fn recorded_read(&self, key: &str) -> Option<ReadStamp> {
        self.ledger
            .lock()
            .ok()
            .and_then(|ledger| ledger.get(key).copied())
    }

    pub fn is_stopped(&self) -> bool {
        self.should_stop
            .as_ref()
            .is_some_and(|flag| flag.load(Ordering::SeqCst))
    }

    /// The workspace string a session is stamped with (`bindings.base_dir or ""`).
    pub fn workspace_string(&self) -> String {
        self.access
            .workspace
            .as_ref()
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    pub fn has_session_rule(&self, tool: &str, target: &str) -> bool {
        self.session_rules
            .lock()
            .map(|rules| {
                rules
                    .iter()
                    .any(|(tool_name, tool_target)| tool_name == tool && tool_target == target)
            })
            .unwrap_or(false)
    }

    pub fn add_session_rule(&self, tool: &str, target: &str) {
        if let Ok(mut rules) = self.session_rules.lock()
            && !rules
                .iter()
                .any(|(tool_name, tool_target)| tool_name == tool && tool_target == target)
        {
            rules.push((tool.to_string(), target.to_string()));
        }
    }

    /// `max_tokens` for the tools' output budget: the run's configured
    /// `max_input_tokens`, or 0 so `resolve_max_tokens` falls back to the
    /// environment override / default (source `registry.py` passes the same
    /// value to every tool).
    pub fn read_max_tokens(&self) -> i64 {
        self.max_tokens
    }

    /// Where large tool output goes: the bound scratch tree, or the source layout
    /// derived from the workspace and session ids.
    pub fn output_directory(&self) -> PathBuf {
        if let Some(directory) = &self.scratch_dir {
            return directory.clone();
        }
        let workspace = self
            .access
            .workspace
            .as_ref()
            .map(|path| path.to_string_lossy().into_owned());
        crate::output_store::output_root_path(workspace.as_deref(), &self.session_id)
    }
}
