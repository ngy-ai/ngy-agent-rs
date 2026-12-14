//! The write half of the scheduled-task module: the patch shapes the edit form
//! sends, the checks the route ran before storing, and the stores that apply them.
//!
//! Patch<T> lives here because only a write needs three states; llm/ borrows
//! the same type, which is why it is pub rather than private.

use super::*;

/// A three-state patch field.
///
/// `None` is often a real value (detach the model), so it cannot also mean
/// "unchanged" — the same reason the Python source has an `UNSET` marker. `Null`
/// is what an explicit JSON `null` becomes; the checker decides, per column,
/// whether that means "clear" or "refuse".
#[derive(Debug, Clone, PartialEq, Eq)]
/// The three states a `PATCH`-shaped field can be in.
///
/// Two modules need it: a schedule's `PATCH` (nine optional fields) and an agent's
/// `PUT` (three list fields). `Null` is a real value in both — "unbind the model" for
/// a schedule, "every tool" for `tool_names` — which is why `Option<T>` will not do.
pub enum Patch<T> {
    Unset,
    Null,
    Value(T),
}

impl<T> Default for Patch<T> {
    fn default() -> Self {
        Self::Unset
    }
}

/// What the new-schedule form collects, before checking (`ScheduleCreate`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScheduleInput {
    /// Empty means "derive from the prompt".
    pub name: String,
    pub cron: String,
    pub prompt: String,
    /// Blank / `None` means the default agent.
    pub agent_id: Option<String>,
    pub model_id: Option<String>,
    pub workspace_id: Option<String>,
    /// Empty means "follow the global confirmation mode".
    pub permission_mode: Option<String>,
    pub enabled: bool,
    pub recurring: bool,
}

/// A checked input: every field has its final stored spelling (`ScheduleCreate`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NewSchedule {
    pub name: String,
    pub cron: String,
    pub prompt: String,
    pub agent_id: String,
    pub model_id: Option<String>,
    pub workspace_id: Option<String>,
    pub permission_mode: String,
    pub enabled: bool,
    pub recurring: bool,
}

/// A checked update. `Patch::Null` never survives checking: it is either refused
/// (cron / prompt / enabled) or turned into `Value`/`Unset` (model, workspace).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SchedulePatch {
    pub name: Patch<String>,
    pub cron: Patch<String>,
    pub prompt: Patch<String>,
    pub agent_id: Patch<String>,
    pub model_id: Patch<Option<String>>,
    pub workspace_id: Patch<Option<String>>,
    pub permission_mode: Patch<String>,
    pub enabled: Patch<bool>,
    pub recurring: Patch<bool>,
}

/// A rejected form. The variant is what the window shows; `detail` is the route's
/// own sentence, so a user comparing the two applications reads one wording.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScheduleInputError {
    Cron(String),
    PromptEmpty,
    PromptTooLong { length: usize, limit: usize },
    UnknownAgent(String),
    UnknownModel(String),
    UnknownWorkspace(String),
    PermissionMode { raw: String, allowed: String },
    NotFound,
    CronRequired,
    PromptRequired,
    EnabledRequired,
}

impl ScheduleInputError {
    /// The route's `detail`, verbatim (`routes/schedule_api.py`).
    pub fn detail(&self) -> String {
        match self {
            Self::Cron(message) => format!("Invalid cron expression: {message}"),
            Self::PromptEmpty => "A scheduled task needs a prompt.".to_string(),
            Self::PromptTooLong { length, limit } => {
                format!("Prompt is too long: {length} characters, the limit is {limit}.")
            }
            Self::UnknownAgent(agent_id) => format!("Unknown agent '{agent_id}'."),
            Self::UnknownModel(model_id) => format!("Unknown model '{model_id}'."),
            Self::UnknownWorkspace(workspace_id) => {
                format!("Unknown workspace '{workspace_id}'.")
            }
            Self::PermissionMode { raw, allowed } => format!(
                "Unknown permission mode '{raw}'. Expected {allowed}, or empty for the global mode."
            ),
            Self::NotFound => "Scheduled task not found.".to_string(),
            Self::CronRequired => "A cron expression cannot be cleared.".to_string(),
            Self::PromptRequired => "A prompt cannot be cleared.".to_string(),
            Self::EnabledRequired => "'enabled' must be true or false.".to_string(),
        }
    }

    /// The HTTP status the route answers with. Only the window uses it — to know
    /// whether a miss means "the row vanished" rather than "fix your input".
    pub fn status(&self) -> u16 {
        match self {
            Self::NotFound => 404,
            _ => 400,
        }
    }
}

impl fmt::Display for ScheduleInputError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.detail())
    }
}

impl std::error::Error for ScheduleInputError {}

/// `" ".join(text.split())`: any run of whitespace becomes one space, and the
/// ends are trimmed. Python's `split()` is Unicode-aware, so is `split_whitespace`.
fn collapse_whitespace(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `_default_name`: collapse, then cut to 40 **characters** (not bytes).
fn default_name(prompt: &str) -> String {
    collapse_whitespace(prompt)
        .chars()
        .take(SCHEDULE_NAME_CHARS)
        .collect()
}

/// `_checked_cron`: collapse the whitespace, then ask the ported validator.
fn check_cron(raw: &str) -> Result<String, ScheduleInputError> {
    let expression = collapse_whitespace(raw);
    match cron_rs::validate(&expression) {
        Some(error) => Err(ScheduleInputError::Cron(error)),
        None => Ok(expression),
    }
}

/// `_checked_prompt`: trim, refuse empty, refuse longer than the message cap.
fn check_prompt(raw: &str) -> Result<String, ScheduleInputError> {
    let text = raw.trim();
    if text.is_empty() {
        return Err(ScheduleInputError::PromptEmpty);
    }
    let length = text.chars().count();
    if length > MAX_SCHEDULE_PROMPT_CHARS {
        return Err(ScheduleInputError::PromptTooLong {
            length,
            limit: MAX_SCHEDULE_PROMPT_CHARS,
        });
    }
    Ok(text.to_string())
}

impl Store {
    /// `_checked_agent`: trim, fall back to the default, then require the row.
    fn check_agent(&self, raw: Option<&str>) -> Result<String, ScheduleInputError> {
        let agent_id = raw.map(str::trim).unwrap_or("").to_string();
        let agent_id = if agent_id.is_empty() {
            DEFAULT_AGENT_ID.to_string()
        } else {
            agent_id
        };
        if !self
            .row_exists("SELECT 1 FROM agents WHERE agent_id = ?", &agent_id)
            .unwrap_or(false)
        {
            return Err(ScheduleInputError::UnknownAgent(agent_id));
        }
        Ok(agent_id)
    }

    /// `_checked_model`: blank becomes `None` (provider default), a name must exist.
    fn check_model(&self, raw: Option<&str>) -> Result<Option<String>, ScheduleInputError> {
        let model_id = raw.map(str::trim).unwrap_or("").to_string();
        if model_id.is_empty() {
            return Ok(None);
        }
        if !self
            .row_exists("SELECT 1 FROM models WHERE model_id = ?", &model_id)
            .unwrap_or(false)
        {
            return Err(ScheduleInputError::UnknownModel(model_id));
        }
        Ok(Some(model_id))
    }

    /// `_checked_workspace`: same shape as the model check.
    fn check_workspace(&self, raw: Option<&str>) -> Result<Option<String>, ScheduleInputError> {
        let workspace_id = raw.map(str::trim).unwrap_or("").to_string();
        if workspace_id.is_empty() {
            return Ok(None);
        }
        if !self
            .row_exists(
                "SELECT 1 FROM workspaces WHERE workspace_id = ?",
                &workspace_id,
            )
            .unwrap_or(false)
        {
            return Err(ScheduleInputError::UnknownWorkspace(workspace_id));
        }
        Ok(Some(workspace_id))
    }

    /// `_checked_permission_mode`: strip, lowercase, hyphens become underscores.
    ///
    /// The error quotes the **raw** value, not the normalised one, which is what
    /// the source does; a form that echoes its own spelling back is easier to fix.
    fn check_permission_mode(&self, raw: Option<&str>) -> Result<String, ScheduleInputError> {
        let text = raw.unwrap_or("").trim().to_lowercase().replace('-', "_");
        if text.is_empty() {
            return Ok(String::new());
        }
        if PERMISSION_MODES.contains(&text.as_str()) {
            return Ok(text);
        }
        Err(ScheduleInputError::PermissionMode {
            raw: raw.unwrap_or("").to_string(),
            allowed: PERMISSION_MODES.join(" / "),
        })
    }

    /// Validate a create form in the route's own order, then hand back what the
    /// store will write. Prompt first: it is the field the route checks before
    /// anything else, so a form with two mistakes reports the prompt one.
    pub fn check_schedule_create(
        &self,
        input: ScheduleInput,
    ) -> Result<NewSchedule, ScheduleInputError> {
        let prompt = check_prompt(&input.prompt)?;
        let name = input.name.trim();
        let name = if name.is_empty() {
            default_name(&prompt)
        } else {
            name.to_string()
        };
        let cron = check_cron(&input.cron)?;
        let agent_id = self.check_agent(input.agent_id.as_deref())?;
        let model_id = self.check_model(input.model_id.as_deref())?;
        let workspace_id = self.check_workspace(input.workspace_id.as_deref())?;
        let permission_mode = self.check_permission_mode(input.permission_mode.as_deref())?;
        Ok(NewSchedule {
            name,
            cron,
            prompt,
            agent_id,
            model_id,
            workspace_id,
            permission_mode,
            enabled: input.enabled,
            recurring: input.recurring,
        })
    }

    /// Validate a patch against the row it will rewrite.
    ///
    /// The order matters twice: `prompt` is checked before `name` because a blank
    /// name is re-derived from the *new* prompt, and an explicit `null` is refused
    /// for the columns the route will not clear. `model_id`/`workspace_id` are the
    /// opposite — there `null` is the way to detach.
    pub fn check_schedule_update(
        &self,
        current: &Schedule,
        patch: SchedulePatch,
    ) -> Result<SchedulePatch, ScheduleInputError> {
        let mut checked = SchedulePatch::default();
        let prompt = match patch.prompt {
            Patch::Null => return Err(ScheduleInputError::PromptRequired),
            Patch::Value(raw) => {
                let text = check_prompt(&raw)?;
                checked.prompt = Patch::Value(text.clone());
                Some(text)
            }
            Patch::Unset => None,
        };
        match patch.cron {
            Patch::Null => return Err(ScheduleInputError::CronRequired),
            Patch::Value(raw) => checked.cron = Patch::Value(check_cron(&raw)?),
            Patch::Unset => {}
        }
        match patch.name {
            Patch::Unset => {}
            Patch::Null | Patch::Value(_) => {
                let raw = match &patch.name {
                    Patch::Value(text) => text.clone(),
                    _ => String::new(),
                };
                let trimmed = raw.trim();
                checked.name = Patch::Value(if trimmed.is_empty() {
                    default_name(prompt.as_deref().unwrap_or(&current.prompt))
                } else {
                    trimmed.to_string()
                });
            }
        }
        match patch.agent_id {
            Patch::Unset => {}
            Patch::Null | Patch::Value(_) => {
                let raw = match &patch.agent_id {
                    Patch::Value(text) => Some(text.as_str()),
                    _ => None,
                };
                checked.agent_id = Patch::Value(self.check_agent(raw)?);
            }
        }
        match patch.model_id {
            Patch::Unset => {}
            Patch::Null => checked.model_id = Patch::Value(None),
            Patch::Value(raw) => {
                checked.model_id = Patch::Value(self.check_model(raw.as_deref())?);
            }
        }
        match patch.workspace_id {
            Patch::Unset => {}
            Patch::Null => checked.workspace_id = Patch::Value(None),
            Patch::Value(raw) => {
                checked.workspace_id = Patch::Value(self.check_workspace(raw.as_deref())?);
            }
        }
        match patch.permission_mode {
            Patch::Unset => {}
            Patch::Null | Patch::Value(_) => {
                let raw = match &patch.permission_mode {
                    Patch::Value(text) => Some(text.as_str()),
                    _ => None,
                };
                checked.permission_mode = Patch::Value(self.check_permission_mode(raw)?);
            }
        }
        match patch.enabled {
            Patch::Null => return Err(ScheduleInputError::EnabledRequired),
            Patch::Value(flag) => checked.enabled = Patch::Value(flag),
            Patch::Unset => {}
        }
        // `if payload.recurring is not None`: an explicit null leaves it alone.
        if let Patch::Value(flag) = patch.recurring {
            checked.recurring = Patch::Value(flag);
        }
        Ok(checked)
    }
}
