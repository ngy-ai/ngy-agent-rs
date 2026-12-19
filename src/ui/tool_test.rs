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

/// The primary Test button heading the form. Running makes it inert in place
/// (loading state) and swaps the label for `toolTestRunning`; it is not
/// clickable until the result comes back. Uses the shared gpui-component Button
/// so the filled primary style matches the reference's filled「测试」button.
pub(crate) fn tool_test_run_button(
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
    let mut button = Button::new("tool-test-run")
        .primary()
        .compact()
        .text_xs()
        .loading(running)
        .label(label);
    if !running {
        button = button.on_click(move |_, _, app| {
            let _ = weak.update(app, |this, cx| {
                this.open_tool_test(cx);
            });
        });
    }
    button.into_any_element()
}

/// One output block: bordered inset, lines split like `payload_block`. The
/// surrounding result box scrolls as a whole, matching the source's single
/// scrolling `.tool-test-result`.
pub(crate) fn output_block(theme: &Theme, text: &str, color: gpui_kit::Hsla) -> Div {
    let mut block = v_flex()
        .w_full()
        .min_w(px(0.))
        .gap_0()
        .p_2()
        .rounded_md()
        .border_1()
        .border_color(theme.border)
        .bg(theme.background);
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
    block
}

/// The right column's first block: result heading (with badge and duration when
/// a result exists) over a fixed-height scrolling box using the source's
/// `TestResultBody` rules — no result -> hint, failure -> red error, success ->
/// result (or `-`), details, and the truncation hint.
pub(crate) fn tool_test_result_cell(theme: &Theme, test: &ToolTestState, lang: Lang) -> AnyElement {
    let mut result_head = h_flex().items_center().gap_2().child(
        div()
            .text_sm()
            .font_weight(FontWeight::MEDIUM)
            .child(tr(lang, "toolTestResult")),
    );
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
            body = body.child(output_block(theme, &result.error, theme.red));
        } else {
            let result_text = if result.result.is_empty() {
                "-"
            } else {
                result.result.as_str()
            };
            body = body.child(output_block(theme, result_text, theme.foreground));
            if !result.details.is_empty() {
                body = body.child(output_block(theme, &result.details, theme.foreground));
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

    v_flex()
        .w(px(TOOL_DETAIL_TEST_WIDTH))
        .flex_shrink_0()
        .gap_2()
        .child(result_head)
        .child(
            v_flex()
                .id("tool-test-result-box")
                .w_full()
                .h(px(210.))
                .gap_2()
                .p_3()
                .rounded_md()
                .border_1()
                .border_color(theme.border)
                .bg(theme.muted)
                .overflow_y_scroll()
                .child(body),
        )
        .into_any_element()
}
