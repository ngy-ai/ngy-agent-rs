//! Drawing for the tool detail's test form: the ParameterInput choices, the Test
//! button and the result box (`ToolDetailBody.jsx` + `ParameterInput.jsx`).
//!
//! This file knows the controls only; state and execution live in
//! `pages/tool_test.rs`. The output blocks follow the event payload block: lines
//! are split so a pretty-printed JSON body keeps its shape in GPUI.

use std::rc::Rc;

use crate::tool_test::*;
use crate::*;

/// One `ParameterInput`: a dropdown for options/booleans, a JSON textarea for
/// object/array, and a single-line input for everything else.
pub(crate) fn tool_test_field(
    field: &ToolTestField,
    index: usize,
    weak: WeakEntity<Shell>,
    lang: Lang,
) -> AnyElement {
    match &field.value {
        ToolTestFieldValue::Input(entity) => v_flex()
            .w_full()
            .child(Input::new(entity).cleanable(true))
            .into_any_element(),
        ToolTestFieldValue::Textarea(entity) => v_flex()
            .w_full()
            .child(Textarea::new(entity).h(px(84.)))
            .into_any_element(),
        ToolTestFieldValue::Choice(current) => {
            let current = current.clone();
            let label = if current.is_empty() {
                tr(lang, "toolTestValueUnset").to_string()
            } else {
                current.clone()
            };
            let choices = input_options(field.param);
            let mut options = Vec::with_capacity(choices.len() + 1);
            {
                let target = weak.clone();
                options.push(SelectOption {
                    label: tr(lang, "toolTestValueUnset").to_string(),
                    active: current.is_empty(),
                    pick: Rc::new(move |_, _, cx| {
                        let _ = target.update(cx, |this, cx| {
                            this.set_tool_test_choice(index, String::new(), cx);
                        });
                    }),
                });
            }
            for choice in choices {
                let target = weak.clone();
                let value = choice.to_string();
                options.push(SelectOption {
                    label: value.clone(),
                    active: current == value,
                    pick: Rc::new(move |_, _, cx| {
                        let picked = value.clone();
                        let _ = target.update(cx, |this, cx| {
                            this.set_tool_test_choice(index, picked, cx);
                        });
                    }),
                });
            }
            v_flex()
                .w_full()
                .child(dropdown_button(
                    SharedString::from(format!("tool-test-choice-{}", field.param.name)),
                    label,
                    options,
                    Anchor::TopLeft,
                ))
                .into_any_element()
        }
    }
}

/// The primary Test button heading the form. Running disables it in place and
/// swaps the label for `toolTestRunning`; it is not clickable until the result
/// comes back.
pub(crate) fn tool_test_run_button(
    theme: &Theme,
    running: bool,
    weak: WeakEntity<Shell>,
    lang: Lang,
) -> AnyElement {
    let label = tr(
        lang,
        if running {
            "toolTestRunning"
        } else {
            "toolTest"
        },
    );
    let mut button = div()
        .id("tool-test-run")
        .flex_shrink_0()
        .px_3()
        .py_1()
        .rounded_md()
        .border_1()
        .border_color(if running { theme.border } else { theme.primary })
        .text_xs()
        .text_color(if running {
            theme.muted_foreground
        } else {
            theme.primary
        })
        .child(label);
    if !running {
        button = button.click(theme, move |_, _, app| {
            let _ = weak.update(app, |this, cx| {
                this.open_tool_test(cx);
            });
        });
    }
    button.into_any_element()
}

/// One output block: bordered inset, lines split like `payload_block`, capped at
/// the source's 240px with the box scrolling instead of stretching the page.
fn output_block(theme: &Theme, text: &str, color: gpui_kit::Hsla, id: &'static str) -> AnyElement {
    let mut block = v_flex()
        .id(id)
        .w_full()
        .min_w(px(0.))
        .gap_0()
        .p_2()
        .rounded_md()
        .border_1()
        .border_color(theme.border)
        .bg(theme.background)
        .max_h(px(220.))
        .overflow_y_scroll();
    for line in text.split('\n') {
        let shown = if line.is_empty() { " " } else { line };
        block = block.child(
            div()
                .text_xs()
                .min_w(px(0.))
                .whitespace_normal()
                .text_color(color)
                .child(shown.to_string()),
        );
    }
    block.into_any_element()
}

/// The form error, result heading/badge/duration, and the result box. Sits under
/// the parameter cards and uses the same `TestResultBody` rules as the source:
/// no result -> hint, failure -> red error, success -> result (or `-`), details,
/// and the truncation hint.
pub(crate) fn tool_test_result_section(
    theme: &Theme,
    tool: &ToolSpec,
    test: &ToolTestState,
    lang: Lang,
) -> AnyElement {
    let mut section = v_flex().w_full().gap_2();

    if tool.params.is_empty() {
        section = section.child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(tr(lang, "toolTestNoParams")),
        );
    }
    if let Some(error) = &test.input_error {
        section = section.child(div().text_xs().text_color(theme.red).child(error.clone()));
    }

    let mut result_head = h_flex()
        .items_center()
        .gap_2()
        .child(div().text_sm().child(tr(lang, "toolTestResult")));
    if let Some(result) = &test.result {
        result_head = result_head
            .child(status_badge(
                theme,
                tr(
                    lang,
                    if result.ok {
                        "toolTestOk"
                    } else {
                        "toolTestFailed"
                    },
                ),
                if result.ok {
                    theme.green
                } else {
                    theme.warning
                },
            ))
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(format!("{} ms", result.duration_ms)),
            );
    }
    section = section.child(result_head);

    let mut body = v_flex().w_full().gap_2();
    if test.running {
        body = body.child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(tr(lang, "toolTestRunning")),
        );
    } else if let Some(result) = &test.result {
        if !result.ok {
            body = body.child(output_block(
                theme,
                &result.error,
                theme.red,
                "tool-test-error-output",
            ));
        } else {
            let result_text = if result.result.is_empty() {
                "-"
            } else {
                result.result.as_str()
            };
            body = body.child(output_block(
                theme,
                result_text,
                theme.foreground,
                "tool-test-result-output",
            ));
            if !result.details.is_empty() {
                body = body.child(output_block(
                    theme,
                    &result.details,
                    theme.foreground,
                    "tool-test-details-output",
                ));
            }
            if result.truncated {
                body = body.child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(tr(lang, "toolTestTruncated")),
                );
            }
        }
    } else {
        body = body.child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(tr(lang, "toolTestEmpty")),
        );
    }

    section
        .child(
            v_flex()
                .id("tool-test-result-box")
                .w_full()
                .min_h(px(84.))
                .gap_2()
                .p_3()
                .rounded_md()
                .border_1()
                .border_color(theme.border)
                .bg(theme.muted)
                .child(body),
        )
        .into_any_element()
}
