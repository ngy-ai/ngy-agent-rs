//! The `ask_user_question` tool: put one to three questions to the user and
//! wait for the answers, from `agent/tools/ask_user_question/`.
//!
//! The channel is the run's [`PromptBroker`](crate::prompts::PromptBroker); a
//! run without one answers `no_client` instead of blocking, which is the
//! source's rule for library callers (ADR 0010 D4). The tool publishes no
//! event of its own: `user_question` / `user_answer` come from the broker.

use serde_json::{Map, Value, json};

use crate::events::EventEmitter;
use crate::jsonutil::dumps;
use crate::prompts::{Question, QuestionResult, STATUS_NO_CLIENT, normalize_questions};
use crate::tools::{ToolEnv, ToolOutcome};

pub fn execute(
    env: &ToolEnv,
    arguments: &Map<String, Value>,
    emitter: &EventEmitter,
) -> ToolOutcome {
    let raw = arguments.get("questions").cloned().unwrap_or(Value::Null);
    let questions = match normalize_questions(&raw) {
        Ok(questions) => questions,
        Err(message) => return invalid_argument(message),
    };

    let result = match env.prompts.as_ref() {
        Some(broker) => broker.wait_question(
            &env.task_id,
            questions.clone(),
            emitter,
            env.should_stop.as_deref(),
        ),
        None => QuestionResult {
            answers: Vec::new(),
            status: STATUS_NO_CLIENT.to_string(),
        },
    };

    let mut model_text = dumps(&result.response());
    let note = result.note();
    if !note.is_empty() {
        model_text.push_str("\n\n");
        model_text.push_str(note);
    }
    let details = json!({
        "success": true,
        "status": result.status,
        "answers": result.answers_payload(),
        "questions": questions.iter().map(Question::to_value).collect::<Vec<Value>>(),
        "answered_count": result.answers.len(),
        "question_count": questions.len(),
    });
    ToolOutcome {
        model_text,
        event_category: None,
        event_title: String::new(),
        details,
        images: Vec::new(),
    }
}

fn invalid_argument(message: String) -> ToolOutcome {
    ToolOutcome {
        model_text: format!("Error: {message}"),
        event_category: None,
        event_title: String::new(),
        details: json!({
            "success": false,
            "error": message,
            "reason": "invalid_argument",
            "argument": "questions",
        }),
        images: Vec::new(),
    }
}
