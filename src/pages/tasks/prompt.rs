//! The window-level confirmation and question dialogs for a running task
//! (ADR-210): the port of `PermissionPrompt.jsx` and `QuestionPrompt.jsx`.
//!
//! Both dialogs are modal because the task thread is parked inside
//! `PromptBroker` until the user answers. They are not dismissible through the
//! backdrop: the close button says what closing means (拒絶 / 跳过), matching the
//! source's `dismissible={false}` and its explicit `closeLabel`.

use serde_json::Value;

use crate::*;

/// Sentinel for the free-form row; it is never a label the model sent.
pub(crate) const QUESTION_OTHER: &str = "__other__";

/// Build the answers a `QuestionPrompt` submit sends. Kept pure so the mapping
/// rule (picked label first, then the trimmed note) is testable without a window.
pub(crate) fn question_answers(
    questions: &[agent_rs::prompts::Question],
    selected: &HashMap<String, String>,
    notes: &HashMap<String, String>,
) -> Vec<(String, Vec<String>)> {
    questions
        .iter()
        .map(|question| {
            let mut list = Vec::new();
            if let Some(picked) = selected.get(&question.id)
                && picked != QUESTION_OTHER
            {
                list.push(picked.clone());
            }
            if let Some(note) = notes.get(&question.id) {
                let note = note.trim();
                if !note.is_empty() {
                    list.push(note.to_string());
                }
            }
            (question.id.clone(), list)
        })
        .collect()
}

fn prompt_primary_button(theme: &Theme, label: &str) -> Div {
    action_button(theme, label, false)
        .bg(theme.primary)
        .border_color(theme.primary)
        .text_color(theme.primary_foreground)
}

fn prompt_text(theme: &Theme, text: &str) -> Div {
    let mut block = v_flex()
        .w_full()
        .min_w(px(0.))
        .gap_0()
        .p_2()
        .rounded_md()
        .border_1()
        .border_color(theme.border)
        .bg(theme.muted);
    for line in text.split('\n') {
        let shown = if line.is_empty() { " " } else { line };
        block = block.child(
            div()
                .text_xs()
                .min_w(px(0.))
                .whitespace_normal()
                .child(shown.to_string()),
        );
    }
    block
}

fn radio_circle(theme: &Theme, selected: bool) -> Div {
    let ring = div()
        .size(px(14.))
        .flex_shrink_0()
        .rounded_full()
        .border_1()
        .border_color(if selected {
            theme.primary
        } else {
            theme.border
        })
        .flex()
        .items_center()
        .justify_center();
    if selected {
        ring.child(div().size(px(6.)).rounded_full().bg(theme.primary))
    } else {
        ring
    }
}

fn detail_label(key: &str) -> &str {
    match key {
        "command" => "command",
        "description" => "description",
        "code" => "code",
        "content" => "content",
        "content_bytes" => "content_bytes",
        "old_string" => "old_string",
        "new_string" => "new_string",
        "reason" => "reason",
        "gitDiff" => "diff",
        "match_count" => "matches",
        "encoding" => "encoding",
        "action" => "action",
        "pid" => "pid",
        "window_id" => "window",
        "element_token" => "element",
        "text" => "text",
        "key" => "key",
        "keys" => "keys",
        "delivery_mode" => "delivery",
        "purpose" => "purpose",
        "url" => "url",
        "method" => "method",
        "vault_auth_key" => "vault key",
        "auth_scheme" => "auth",
        "auth_header_name" => "header",
        "content_type" => "content type",
        other => other,
    }
}

fn detail_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        Value::Bool(flag) => (if *flag { "true" } else { "false" }).to_string(),
        Value::Null => String::new(),
        Value::Array(items) => items.iter().map(detail_text).collect::<Vec<_>>().join(","),
        Value::Object(_) => serde_json::to_string(value).unwrap_or_default(),
    }
}

impl Shell {
    /// Whether the pending prompt belongs to the selected, window-run task.
    /// The source reads `selectedTask?.pending_permission` / `pending_question`.
    pub(crate) fn task_prompt_visible(&self) -> bool {
        let Some(active) = self.task_runtime.active.as_ref() else {
            return false;
        };
        self.selected_task.as_deref() == Some(active.task_id.as_str())
            && (self.task_runtime.prompt.permission.is_some()
                || self.task_runtime.prompt.question.is_some())
    }

    pub(crate) fn task_prompt_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let card = if let Some(prompt) = &self.task_runtime.prompt.permission {
            self.permission_prompt_card(theme, weak, prompt)
        } else if let Some(prompt) = &self.task_runtime.prompt.question {
            self.question_prompt_card(theme, weak, prompt)
        } else {
            return div().into_any_element();
        };
        div()
            .id("task-prompt-modal")
            .absolute()
            .inset_0()
            .occlude()
            .child(
                div()
                    .id("task-prompt-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(theme.overlay),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(card),
            )
            .into_any_element()
    }

    fn permission_prompt_card(
        &self,
        theme: &Theme,
        weak: WeakEntity<Self>,
        prompt: &PermissionPromptState,
    ) -> AnyElement {
        let lang = self.lang;
        let request = &prompt.request;
        let title = if request.summary.trim().is_empty() {
            request.tool.clone()
        } else {
            request.summary.clone()
        };
        let deny_target = weak.clone();
        let deny_id = request.request_id.clone();
        let mut card = v_flex()
            .id("task-permission-card")
            .occlude()
            .w(px(TASK_PROMPT_WIDTH))
            .max_h_full()
            .overflow_y_scroll()
            .gap_3()
            .p_4()
            .rounded_lg()
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .child(
                h_flex()
                    .items_start()
                    .justify_between()
                    .gap_3()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w(px(0.))
                            .gap_1()
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .whitespace_normal()
                                    .child(title),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(tr(lang, "permissionHint")),
                            ),
                    )
                    .child(
                        action_button(theme, tr(lang, "permissionDeny"), true)
                            .id("task-permission-close")
                            .click(theme, move |_, _, app| {
                                let target = deny_target.clone();
                                let request_id = deny_id.clone();
                                let _ = target.update(app, |this, cx| {
                                    this.answer_permission_prompt(&request_id, false, "once");
                                    cx.notify();
                                });
                            }),
                    ),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(tr(lang, "permissionTool")),
                    )
                    .child(div().text_sm().child(request.tool.clone())),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(tr(lang, "permissionTarget")),
                    )
                    .child(prompt_text(theme, &request.target)),
            );

        let detail_entries: Vec<(String, String)> = request
            .details
            .as_object()
            .map(|object| {
                object
                    .iter()
                    .filter(|(key, _)| key.as_str() != "kind")
                    .map(|(key, value)| (key.clone(), detail_text(value)))
                    .filter(|(_, value)| !value.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        if !detail_entries.is_empty() {
            card = card.child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr(lang, "permissionDetails")),
            );
            for (key, value) in detail_entries {
                card = card.child(
                    v_flex()
                        .gap_1()
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(detail_label(&key).to_string()),
                        )
                        .child(prompt_text(theme, &value)),
                );
            }
        }
        if let Some(error) = &prompt.error {
            card = card.child(div().text_xs().text_color(theme.red).child(error.clone()));
        }

        let mut actions = h_flex().gap_2().justify_end().flex_wrap();
        let once_target = weak.clone();
        let once_id = request.request_id.clone();
        actions = actions.child(
            prompt_primary_button(theme, tr(lang, "permissionAllowOnce"))
                .id("task-permission-allow-once")
                .click_with(theme, theme.primary.opacity(0.9), move |_, _, app| {
                    let target = once_target.clone();
                    let request_id = once_id.clone();
                    let _ = target.update(app, |this, cx| {
                        this.answer_permission_prompt(&request_id, true, "once");
                        cx.notify();
                    });
                }),
        );
        if request.scopes.iter().any(|scope| scope == "session") {
            let target = weak.clone();
            let request_id = request.request_id.clone();
            actions = actions.child(
                action_button(theme, tr(lang, "permissionAllowSession"), false)
                    .id("task-permission-allow-session")
                    .click(theme, move |_, _, app| {
                        let target = target.clone();
                        let request_id = request_id.clone();
                        let _ = target.update(app, |this, cx| {
                            this.answer_permission_prompt(&request_id, true, "session");
                            cx.notify();
                        });
                    }),
            );
        }
        if request.scopes.iter().any(|scope| scope == "always") {
            let target = weak.clone();
            let request_id = request.request_id.clone();
            actions = actions.child(
                action_button(theme, tr(lang, "permissionAllowAlways"), false)
                    .id("task-permission-allow-always")
                    .click(theme, move |_, _, app| {
                        let target = target.clone();
                        let request_id = request_id.clone();
                        let _ = target.update(app, |this, cx| {
                            this.answer_permission_prompt(&request_id, true, "always");
                            cx.notify();
                        });
                    }),
            );
        }
        let deny_footer_target = weak;
        let deny_footer_id = request.request_id.clone();
        actions = actions.child(
            action_button(theme, tr(lang, "permissionDeny"), true)
                .id("task-permission-deny")
                .click(theme, move |_, _, app| {
                    let target = deny_footer_target.clone();
                    let request_id = deny_footer_id.clone();
                    let _ = target.update(app, |this, cx| {
                        this.answer_permission_prompt(&request_id, false, "once");
                        cx.notify();
                    });
                }),
        );
        card.child(actions).into_any_element()
    }

    fn question_prompt_card(
        &self,
        theme: &Theme,
        weak: WeakEntity<Self>,
        prompt: &QuestionPromptState,
    ) -> AnyElement {
        let lang = self.lang;
        let request = &prompt.request;
        let prompt_request_id = request.request_id.clone();
        let skip_target = weak.clone();
        let mut card = v_flex()
            .id("task-question-card")
            .occlude()
            .w(px(TASK_PROMPT_WIDTH))
            .max_h_full()
            .overflow_y_scroll()
            .gap_3()
            .p_4()
            .rounded_lg()
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .child(
                h_flex()
                    .items_start()
                    .justify_between()
                    .gap_3()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w(px(0.))
                            .gap_1()
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(tr(lang, "questionTitle")),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(tr(lang, "questionHint")),
                            ),
                    )
                    .child(
                        action_button(theme, tr(lang, "questionSkip"), false)
                            .id("task-question-close")
                            .click(theme, move |_, _, app| {
                                let target = skip_target.clone();
                                let _ = target.update(app, |this, cx| {
                                    this.skip_question_prompt();
                                    cx.notify();
                                });
                            }),
                    ),
            );

        for (question_index, question) in request.questions.iter().enumerate() {
            let selected_value = prompt.selected.get(&question.id).cloned();
            let mut block = v_flex()
                .gap_2()
                .p_3()
                .rounded_md()
                .border_1()
                .border_color(theme.border)
                .child(
                    h_flex()
                        .items_start()
                        .gap_2()
                        .child(
                            div()
                                .flex_shrink_0()
                                .px_2()
                                .py_1()
                                .rounded_sm()
                                .bg(theme.muted)
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(if question.header.trim().is_empty() {
                                    question.id.clone()
                                } else {
                                    question.header.clone()
                                }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .whitespace_normal()
                                .child(question.question.clone()),
                        ),
                );

            let mut options = v_flex().gap_1();
            for (option_index, option) in question.options.iter().enumerate() {
                let selected = selected_value.as_deref() == Some(option.label.as_str());
                let target = weak.clone();
                let qid = question.id.clone();
                let label = option.label.clone();
                let watched_request = prompt_request_id.clone();
                let row = h_flex()
                    .id(SharedString::from(format!(
                        "task-question-{question_index}-{option_index}"
                    )))
                    .items_start()
                    .gap_2()
                    .p_2()
                    .rounded_md()
                    .border_1()
                    .border_color(if selected {
                        theme.primary
                    } else {
                        theme.border
                    })
                    .child(radio_circle(theme, selected))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w(px(0.))
                            .gap_1()
                            .child(div().text_sm().child(option.label.clone()))
                            .when(!option.description.trim().is_empty(), |el| {
                                el.child(
                                    div()
                                        .text_xs()
                                        .text_color(theme.muted_foreground)
                                        .whitespace_normal()
                                        .child(option.description.clone()),
                                )
                            }),
                    )
                    .click(theme, move |_, _, app| {
                        let target = target.clone();
                        let qid = qid.clone();
                        let label = label.clone();
                        let watched_request = watched_request.clone();
                        let _ = target.update(app, |this, cx| {
                            if let Some(prompt) = this.task_runtime.prompt.question.as_mut()
                                && prompt.request.request_id == watched_request
                            {
                                prompt.selected.insert(qid.clone(), label.clone());
                                cx.notify();
                            }
                        });
                    });
                options = options.child(row);
            }

            let other_selected = selected_value.as_deref() == Some(QUESTION_OTHER);
            let other_target = weak.clone();
            let other_qid = question.id.clone();
            let watched_request = prompt_request_id.clone();
            let other_header = h_flex()
                .id(SharedString::from(format!(
                    "task-question-{question_index}-other"
                )))
                .items_center()
                .gap_2()
                .child(radio_circle(theme, other_selected))
                .child(div().text_sm().child(tr(lang, "questionOther")))
                .click(theme, move |_, _, app| {
                    let target = other_target.clone();
                    let qid = other_qid.clone();
                    let watched_request = watched_request.clone();
                    let _ = target.update(app, |this, cx| {
                        if let Some(prompt) = this.task_runtime.prompt.question.as_mut()
                            && prompt.request.request_id == watched_request
                        {
                            prompt
                                .selected
                                .insert(qid.clone(), QUESTION_OTHER.to_string());
                            cx.notify();
                        }
                    });
                });
            let mut other = v_flex()
                .gap_2()
                .p_2()
                .rounded_md()
                .border_1()
                .border_color(if other_selected {
                    theme.primary
                } else {
                    theme.border
                })
                .child(other_header);
            if let Some(input) = prompt.notes.get(&question.id) {
                other = other.child(div().w_full().child(Input::new(input)));
            }
            options = options.child(other);
            block = block.child(options);
            card = card.child(block);
        }

        if let Some(error) = &prompt.error {
            card = card.child(div().text_xs().text_color(theme.red).child(error.clone()));
        }
        let submit_target = weak.clone();
        let skip_footer_target = weak;
        card.child(
            h_flex()
                .gap_2()
                .justify_end()
                .flex_wrap()
                .child(
                    prompt_primary_button(theme, tr(lang, "questionSubmit"))
                        .id("task-question-submit")
                        .click_with(theme, theme.primary.opacity(0.9), move |_, _, app| {
                            let target = submit_target.clone();
                            let _ = target.update(app, |this, cx| {
                                this.submit_question_prompt(cx);
                                cx.notify();
                            });
                        }),
                )
                .child(
                    action_button(theme, tr(lang, "questionSkip"), false)
                        .id("task-question-skip")
                        .click(theme, move |_, _, app| {
                            let target = skip_footer_target.clone();
                            let _ = target.update(app, |this, cx| {
                                this.skip_question_prompt();
                                cx.notify();
                            });
                        }),
                ),
        )
        .into_any_element()
    }

    pub(crate) fn answer_permission_prompt(
        &mut self,
        request_id: &str,
        allowed: bool,
        scope: &str,
    ) {
        let Some(active) = self.task_runtime.active.as_ref() else {
            return;
        };
        let resolved = active
            .prompts
            .resolve_permission(request_id, allowed, scope);
        if resolved {
            if self
                .task_runtime
                .prompt
                .permission
                .as_ref()
                .is_some_and(|prompt| prompt.request.request_id == request_id)
            {
                self.task_runtime.prompt.permission = None;
            }
        } else if let Some(prompt) = self
            .task_runtime
            .prompt
            .permission
            .as_mut()
            .filter(|prompt| prompt.request.request_id == request_id)
        {
            prompt.error = Some(tr(self.lang, "permissionFailed").to_string());
        }
    }

    pub(crate) fn submit_question_prompt(&mut self, cx: &mut Context<Self>) {
        let Some(prompt) = self.task_runtime.prompt.question.as_ref() else {
            return;
        };
        let request_id = prompt.request.request_id.clone();
        let questions = prompt.request.questions.clone();
        let selected = prompt.selected.clone();
        let inputs: Vec<(String, Entity<InputState>)> = prompt
            .notes
            .iter()
            .map(|(id, input)| (id.clone(), input.clone()))
            .collect();
        let mut notes = HashMap::new();
        for (id, input) in inputs {
            notes.insert(id, input.read(cx).value().trim().to_string());
        }
        let answers = question_answers(&questions, &selected, &notes);
        self.resolve_question_prompt(request_id, answers);
    }

    pub(crate) fn skip_question_prompt(&mut self) {
        let Some(request_id) = self
            .task_runtime
            .prompt
            .question
            .as_ref()
            .map(|prompt| prompt.request.request_id.clone())
        else {
            return;
        };
        self.resolve_question_prompt(request_id, Vec::new());
    }

    fn resolve_question_prompt(&mut self, request_id: String, answers: Vec<(String, Vec<String>)>) {
        let Some(active) = self.task_runtime.active.as_ref() else {
            return;
        };
        let resolved = active.prompts.resolve_question(&request_id, answers);
        if resolved {
            if self
                .task_runtime
                .prompt
                .question
                .as_ref()
                .is_some_and(|prompt| prompt.request.request_id == request_id)
            {
                self.task_runtime.prompt.question = None;
            }
        } else if let Some(prompt) = self
            .task_runtime
            .prompt
            .question
            .as_mut()
            .filter(|prompt| prompt.request.request_id == request_id)
        {
            prompt.error = Some(tr(self.lang, "questionFailed").to_string());
        }
    }
}
