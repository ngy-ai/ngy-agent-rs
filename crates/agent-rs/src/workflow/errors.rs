//! Errors the workflow runtime raises, and the one it records instead, from
//! `agent/workflows/errors.py`.
//!
//! Two kinds, because the caller does two different things with them:
//!
//! - an **input** error (unknown workflow, a bad run id, a script handing
//!   `agent()` something it cannot use) is raised: the tool layer turns it into a
//!   failed tool result and the model corrects the call;
//! - a **stop** is raised too, but the runtime catches it and closes the run as
//!   `stopped` rather than `failed`: the user ending a run is not a defect.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkflowError {
    pub message: String,
    pub reason: String,
    /// The Python exception class the source would have raised; `run` uses it
    /// for the `WorkflowInputError`-versus-`<Type>: message` split.
    pub name: &'static str,
}

impl WorkflowError {
    /// `WorkflowInputError(message, reason="invalid_argument")`.
    pub fn input(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            reason: "invalid_argument".to_string(),
            name: "WorkflowInputError",
        }
    }

    /// `WorkflowStopped()`: the task's stop was requested while running.
    pub fn stopped() -> Self {
        Self {
            message: "Workflow stopped by user.".to_string(),
            reason: "stopped".to_string(),
            name: "WorkflowStopped",
        }
    }

    /// A non-input failure (a provider error, a script raisin a Python builtin
    /// exception). `name` is the class name `_describe_failure` prints.
    pub fn other(name: &'static str, message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            reason: "invalid_argument".to_string(),
            name,
        }
    }

    pub fn is_stopped(&self) -> bool {
        self.name == "WorkflowStopped"
    }

    pub fn is_input(&self) -> bool {
        self.name == "WorkflowInputError"
    }

    /// `_describe_failure`: input errors keep only their message; every other
    /// exception is prefixed with its class name.
    pub fn describe_failure(&self) -> String {
        let message = self.message.trim();
        if self.is_input() {
            return message.to_string();
        }
        if message.is_empty() {
            self.name.to_string()
        } else {
            format!("{}: {message}", self.name)
        }
    }
}
