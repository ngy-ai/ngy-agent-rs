//! `ask_user_question`'s request/answer shapes, validation and event payload.
//! Split from `prompts.rs` to keep both files under the 700-line rule.

use serde_json::{Map, Value, json};

use super::{py_text_or_empty, repr_text};

pub const STATUS_ANSWERED: &str = "answered";
pub const STATUS_STOPPED: &str = "stopped";
pub const STATUS_NO_CLIENT: &str = "no_client";

pub const NO_CLIENT_NOTE: &str = "No client is connected that can answer questions, so nothing was asked. Decide yourself with the information you have, and state the assumption you made.";
pub const STOPPED_NOTE: &str = "The task was stopped while the questions were pending, so there are no answers. Do not ask again; continue only if the remaining work does not depend on them.";

const HEADER_FALLBACK_CHARS: usize = 40;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuestionOption {
    pub label: String,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    pub id: String,
    pub header: String,
    pub question: String,
    pub options: Vec<QuestionOption>,
}

impl Question {
    /// The normalized question as stored in the tool's details (no `is_other`).
    pub fn to_value(&self) -> Value {
        let options: Vec<Value> = self
            .options
            .iter()
            .map(|option| {
                json!({
                    "label": option.label,
                    "description": option.description,
                })
            })
            .collect();
        json!({
            "id": self.id,
            "header": self.header,
            "question": self.question,
            "options": options,
        })
    }

    /// A question as the event payload hands it to the client: every question
    /// carries `is_other: true`, because the free-form row is the client's.
    fn to_payload_value(&self) -> Value {
        let options: Vec<Value> = self
            .options
            .iter()
            .map(|option| {
                json!({
                    "label": option.label,
                    "description": option.description,
                })
            })
            .collect();
        json!({
            "id": self.id,
            "header": self.header,
            "question": self.question,
            "options": options,
            "is_other": true,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct QuestionRequest {
    pub request_id: String,
    pub task_id: String,
    pub questions: Vec<Question>,
    pub created_at: f64,
}

impl QuestionRequest {
    pub fn to_payload(&self) -> Value {
        let questions: Vec<Value> = self
            .questions
            .iter()
            .map(Question::to_payload_value)
            .collect();
        json!({
            "request_id": self.request_id,
            "task_id": self.task_id,
            "questions": questions,
            "created_at": self.created_at,
        })
    }

    pub fn question_ids(&self) -> Vec<String> {
        self.questions
            .iter()
            .map(|question| question.id.clone())
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuestionResult {
    /// `question_id -> answer strings`, in the order the answers arrived.
    pub answers: Vec<(String, Vec<String>)>,
    pub status: String,
}

pub(super) fn answers_map(answers: &[(String, Vec<String>)]) -> Map<String, Value> {
    let mut map = Map::new();
    for (question_id, items) in answers {
        map.insert(question_id.clone(), json!({"answers": items}));
    }
    map
}

impl QuestionResult {
    pub fn answered(&self) -> bool {
        self.status == STATUS_ANSWERED
    }

    pub fn note(&self) -> &'static str {
        if self.status == STATUS_ANSWERED {
            ""
        } else if self.status == STATUS_STOPPED {
            STOPPED_NOTE
        } else {
            NO_CLIENT_NOTE
        }
    }

    /// The source's event-facing dict: `{"<id>": {"answers": [...]}}`.
    pub fn answers_payload(&self) -> Value {
        Value::Object(answers_map(&self.answers))
    }

    /// The model-facing output contract: `{"answers": {...}}`.
    pub fn response(&self) -> Value {
        json!({"answers": self.answers_payload()})
    }
}

/// `normalize_questions` from `agent/tools/ask_user_question/questions.py`.
pub fn normalize_questions(raw: &Value) -> Result<Vec<Question>, String> {
    let Value::Array(items) = raw else {
        return Err("'questions' must be a non-empty array of questions.".to_string());
    };
    if items.is_empty() {
        return Err("'questions' must be a non-empty array of questions.".to_string());
    }

    let mut questions = Vec::with_capacity(items.len());
    let mut seen = Vec::new();
    for (offset, item) in items.iter().enumerate() {
        let index = offset + 1;
        let Value::Object(object) = item else {
            return Err(format!("Question {index} must be an object."));
        };
        let question_id = py_text_or_empty(object.get("id")).trim().to_string();
        if question_id.is_empty() {
            return Err(format!("Question {index} needs a non-empty 'id'."));
        }
        if seen.iter().any(|seen_id| seen_id == &question_id) {
            return Err(format!(
                "Duplicate question id: {}. Ids key the answers, so each question needs its own.",
                repr_text(&question_id)
            ));
        }
        seen.push(question_id.clone());

        let prompt = py_text_or_empty(object.get("question")).trim().to_string();
        if prompt.is_empty() {
            return Err(format!(
                "Question {} needs a non-empty 'question'.",
                repr_text(&question_id)
            ));
        }

        let options = normalize_options(object.get("options"), &question_id)?;
        let header = {
            let raw_header = py_text_or_empty(object.get("header")).trim().to_string();
            if raw_header.is_empty() {
                prompt.chars().take(HEADER_FALLBACK_CHARS).collect()
            } else {
                raw_header
            }
        };
        questions.push(Question {
            id: question_id,
            header,
            question: prompt,
            options,
        });
    }
    Ok(questions)
}

fn normalize_options(
    raw: Option<&Value>,
    question_id: &str,
) -> Result<Vec<QuestionOption>, String> {
    let Some(Value::Array(items)) = raw else {
        return Err(format!(
            "Question {} needs at least one option: a question with no options gives the user nothing to pick.",
            repr_text(question_id)
        ));
    };
    if items.is_empty() {
        return Err(format!(
            "Question {} needs at least one option: a question with no options gives the user nothing to pick.",
            repr_text(question_id)
        ));
    }
    let mut options = Vec::with_capacity(items.len());
    for (offset, item) in items.iter().enumerate() {
        let index = offset + 1;
        let Value::Object(object) = item else {
            return Err(format!(
                "Option {index} of question {} must be an object.",
                repr_text(question_id)
            ));
        };
        let label = py_text_or_empty(object.get("label")).trim().to_string();
        if label.is_empty() {
            return Err(format!(
                "Option {index} of question {} needs a non-empty 'label'.",
                repr_text(question_id)
            ));
        }
        let description = py_text_or_empty(object.get("description"))
            .trim()
            .to_string();
        options.push(QuestionOption { label, description });
    }
    Ok(options)
}

/// `validate_answers` from `agent.tools.user_question`.
pub fn validate_answers(
    request: &QuestionRequest,
    payload: &Value,
) -> Result<Vec<(String, Vec<String>)>, String> {
    let Value::Object(object) = payload else {
        return Err("The request body must be a JSON object with an 'answers' field.".to_string());
    };
    let raw = object.get("answers");
    let empty = Map::new();
    let raw_map = match raw {
        None | Some(Value::Null) => &empty,
        Some(Value::Object(map)) => map,
        Some(_) => return Err("'answers' must be an object keyed by question id.".to_string()),
    };
    let known = request.question_ids();
    let mut answers = Vec::new();
    for (question_id, value) in raw_map {
        if !known.iter().any(|known_id| known_id == question_id) {
            return Err(format!("Unknown question id: {}.", repr_text(question_id)));
        }
        let Value::Object(answer_object) = value else {
            return Err(format!(
                "The answer for {} must be an object.",
                repr_text(question_id)
            ));
        };
        let items = match answer_object.get("answers") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(items)) => {
                let mut strings = Vec::new();
                for item in items {
                    let Value::String(text) = item else {
                        return Err(format!(
                            "'answers' for {} must contain only strings.",
                            repr_text(question_id)
                        ));
                    };
                    strings.push(text.clone());
                }
                strings
            }
            Some(_) => {
                return Err(format!(
                    "'answers' for {} must be a list of strings.",
                    repr_text(question_id)
                ));
            }
        };
        answers.push((question_id.clone(), items));
    }
    Ok(answers)
}

pub(super) fn question_title(request: &QuestionRequest) -> String {
    let count = request.questions.len();
    if count == 0 {
        return "Question".to_string();
    }
    let first = &request.questions[0];
    let label = if !first.header.trim().is_empty() {
        first.header.trim()
    } else {
        first.question.trim()
    };
    if count == 1 {
        format!("Question: {}", label.chars().take(60).collect::<String>())
    } else {
        format!(
            "{count} questions: {}",
            label.chars().take(40).collect::<String>()
        )
    }
}
