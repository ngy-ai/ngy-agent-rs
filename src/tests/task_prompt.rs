//! The question prompt's answer mapping: picked label first, then the trimmed
//! free-form note; `QUESTION_OTHER` itself is never sent as an answer.

use crate::pages::tasks::prompt::{QUESTION_OTHER, question_answers};
use agent_rs::prompts::{Question, QuestionOption};
use std::collections::HashMap;

fn questions() -> Vec<Question> {
    vec![
        Question {
            id: "approach".to_string(),
            header: "Approach".to_string(),
            question: "Which way?".to_string(),
            options: vec![
                QuestionOption {
                    label: "Rewrite (Recommended)".to_string(),
                    description: String::new(),
                },
                QuestionOption {
                    label: "Patch it".to_string(),
                    description: String::new(),
                },
            ],
        },
        Question {
            id: "scope".to_string(),
            header: "Scope".to_string(),
            question: "How wide?".to_string(),
            options: vec![QuestionOption {
                label: "Minimal".to_string(),
                description: String::new(),
            }],
        },
    ]
}

#[test]
fn picked_label_and_trimmed_note_are_both_kept_in_order() {
    let mut selected = HashMap::new();
    selected.insert("approach".to_string(), "Patch it".to_string());
    selected.insert("scope".to_string(), QUESTION_OTHER.to_string());
    let mut notes = HashMap::new();
    notes.insert("approach".to_string(), "  only the parser  ".to_string());
    notes.insert("scope".to_string(), "  one file \n".to_string());

    assert_eq!(
        question_answers(&questions(), &selected, &notes),
        vec![
            (
                "approach".to_string(),
                vec!["Patch it".to_string(), "only the parser".to_string()]
            ),
            ("scope".to_string(), vec!["one file".to_string()]),
        ]
    );
}

#[test]
fn other_without_text_is_an_empty_answer_and_no_other_token_is_sent() {
    let mut selected = HashMap::new();
    selected.insert("approach".to_string(), QUESTION_OTHER.to_string());
    let notes = HashMap::new();
    let answers = question_answers(&questions(), &selected, &notes);
    assert_eq!(answers[0], ("approach".to_string(), Vec::new()));
    assert_eq!(answers[1], ("scope".to_string(), Vec::new()));
}
