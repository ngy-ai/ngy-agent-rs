//! Nudging the model back to its plan when it stops updating it, from
//! `agent/agent_loop/todo_reminder.py`.

use serde_json::Value;

pub const TODO_WRITE_TOOL_NAME: &str = "todo_write";
pub const REMINDER_TEXT: &str = "<reminder>Update your todos.</reminder>";
pub const EVERY: usize = 3;

/// Counts tool rounds that did not update the plan and reports when it is due.
#[derive(Debug, Clone)]
pub struct TodoReminder {
    pub every: usize,
    pub rounds_since_todo: usize,
}

impl Default for TodoReminder {
    fn default() -> Self {
        Self::new(EVERY)
    }
}

impl TodoReminder {
    pub fn new(every: usize) -> Self {
        Self {
            every: every.max(1),
            rounds_since_todo: 0,
        }
    }

    /// Account for one tool round; returns the reminder text when due.
    pub fn record<'a>(&mut self, tool_names: impl IntoIterator<Item = &'a str>) -> Option<String> {
        let mut updated = false;
        for name in tool_names {
            if name == TODO_WRITE_TOOL_NAME {
                updated = true;
                break;
            }
        }
        if updated {
            self.rounds_since_todo = 0;
            return None;
        }
        self.rounds_since_todo += 1;
        if self.rounds_since_todo < self.every {
            return None;
        }
        // Reset before returning: the next reminder is due `every` rounds later,
        // not on the very next one.
        self.rounds_since_todo = 0;
        Some(REMINDER_TEXT.to_string())
    }
}

/// Append `text` to the last `tool` message at or after `start`.
pub fn append_to_last_tool_message(messages: &mut [Value], start: usize, text: &str) -> bool {
    if messages.is_empty() {
        return false;
    }
    let lower = start;
    for index in (lower..messages.len()).rev() {
        let Some(object) = messages[index].as_object_mut() else {
            continue;
        };
        if object.get("role").and_then(Value::as_str) != Some("tool") {
            continue;
        }
        let previous = match object.get("content") {
            Some(Value::String(text)) => text.clone(),
            Some(other) if crate::jsonutil::truthy(other) => pycompat::str_of(other),
            _ => String::new(),
        };
        object.insert(
            "content".to_string(),
            Value::String(format!("{previous}\n\n{text}")),
        );
        return true;
    }
    false
}
