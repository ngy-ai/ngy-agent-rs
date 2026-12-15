//! Tool detail modal drawing (ADR-110): the masked full-window layer, the
//! centered title bar + body, and the source two-column detail layout.
//!
//! State and test execution live in `tool_test.rs`; this module only renders
//! `Shell::tool_detail_modal`.

use crate::*;

impl Shell {
    /// The tool detail modal layer (ADR-110): a full-window overlay whose
    /// backdrop dismisses the modal on any press, a centered card that
    /// `occlude`s clicks, and the source's two-column detail body inside. Only
    /// the implemented tools get the result/test column (ADR-101).
    pub(crate) fn tool_detail_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let Some(name) = self.tool_detail.as_deref() else {
            return div().into_any_element();
        };
        let Some(tool) = dao_rs::TOOLS.iter().find(|tool| tool.name == name) else {
            return div().into_any_element();
        };
        let weak: WeakEntity<Self> = cx.weak_entity();
        let dismiss_target = weak.clone();
        let close_target = weak.clone();
        let english = description_in_english(self.lang, self.show_english);
        div()
            .id("tool-detail-modal")
            .absolute()
            .inset_0()
            .occlude()
            .child(
                div()
                    .id("tool-detail-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(theme.overlay)
                    .on_any_mouse_down(move |_, _, app| {
                        let _ = dismiss_target.update(app, |this, cx| {
                            this.close_tool_detail(cx);
                        });
                    }),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .p_4()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        v_flex()
                            .id("tool-detail-card")
                            .occlude()
                            .w(px(TOOL_DETAIL_WIDTH))
                            .h(px(TOOL_DETAIL_HEIGHT))
                            .max_h_full()
                            .rounded_lg()
                            .border_1()
                            .border_color(theme.border)
                            .bg(theme.background)
                            .child(tool_detail_header(
                                theme,
                                tool,
                                close_target,
                                self.lang,
                            ))
                            .child(tool_detail_body(
                                theme,
                                tool,
                                &self.data.agents,
                                english,
                                &self.tool_test,
                                weak,
                                self.lang,
                            )),
                    ),
            )
            .into_any_element()
    }

}

/// The modal's title bar: primary dot, tool name over the「工具详情」hint, and
/// the「关闭」button (source `Modal.jsx`'s titlebar toolbar).
fn tool_detail_header(
    theme: &Theme,
    tool: &ToolSpec,
    weak: WeakEntity<Shell>,
    lang: Lang,
) -> AnyElement {
    h_flex()
        .w_full()
        .flex_shrink_0()
        .items_center()
        .justify_between()
        .gap_3()
        .px_5()
        .py_4()
        .border_b_1()
        .border_color(theme.border)
        .child(
            v_flex()
                .gap_1()
                .min_w(px(0.))
                .child(
                    h_flex()
                        .items_center()
                        .gap_2()
                        .child(div().size(px(6.)).rounded_full().bg(theme.primary))
                        .child(
                            div()
                                .text_base()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(tool.name),
                        ),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(tr(lang, "toolDetailHint")),
                ),
        )
        .child(
            action_button(theme, tr(lang, "dialogClose"), false)
                .id("tool-detail-close")
                .click(theme, move |_, _, app| {
                    let _ = weak.update(app, |this, cx| {
                        this.close_tool_detail(cx);
                    });
                }),
        )
        .into_any_element()
}

/// The modal body's scroll viewport: left column = metadata, description and
/// parameter schema; right column = result box, Test button and test inputs.
/// The two columns flow independently so the test form stays visible beside a
/// long description, as in the reference layout. The 24 unported tools still
/// show their full schema in one column plus the unavailable note.
fn tool_detail_body(
    theme: &Theme,
    tool: &ToolSpec,
    agents: &[Agent],
    show_english: bool,
    test: &ToolTestState,
    weak: WeakEntity<Shell>,
    lang: Lang,
) -> AnyElement {
    let implemented = agent_rs::tools::is_implemented(tool.name);
    let mut scroll = v_flex()
        .id("tool-detail-scroll")
        .flex_1()
        .min_h(px(0.))
        .w_full()
        .gap_4()
        .p_5()
        .overflow_y_scroll();

    if implemented {
        let mut left = v_flex()
            .flex_1()
            .min_w(px(0.))
            .gap_4()
            .child(tool_detail_main(
                theme,
                tool,
                agents,
                show_english,
                weak.clone(),
                lang,
            ))
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::MEDIUM)
                    .child(tr(lang, "agentToolParams")),
            );
        if tool.params.is_empty() {
            left = left.child(
                tool_param_card(theme)
                    .w_full()
                    .child(tool_schema_body(theme, tool, lang)),
            );
        } else {
            for param in tool.params {
                left = left.child(
                    tool_param_card(theme)
                        .w_full()
                        .child(tool_param_head(theme, param, lang))
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(param_description(param, lang).to_string()),
                        ),
                );
            }
        }

        let mut right = v_flex()
            .w(px(TOOL_DETAIL_TEST_WIDTH))
            .flex_shrink_0()
            .gap_3()
            .child(tool_test_result_cell(theme, test, lang))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .child(tr(lang, "toolTestPanel")),
                    )
                    .child(tool_test_run_button(
                        test.running,
                        weak.clone(),
                        lang,
                    )),
            );
        if tool.params.is_empty() {
            right = right.child(
                tool_param_card(theme).w_full().child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(tr(lang, "toolTestNoParams")),
                ),
            );
        } else {
            for (index, param) in tool.params.iter().enumerate() {
                let mut input_card = tool_param_card(theme)
                    .w_full()
                    .gap_2()
                    .child(tool_param_head(theme, param, lang));
                if let Some(field) = test
                    .fields
                    .get(index)
                    .filter(|field| field.param.name == param.name)
                {
                    input_card = input_card
                        .child(tool_test_field(field, index, weak.clone(), lang));
                }
                right = right.child(input_card);
            }
        }
        if let Some(error) = &test.input_error {
            right = right.child(
                div()
                    .text_xs()
                    .text_color(theme.red)
                    .child(error.clone()),
            );
        }

        scroll = scroll.child(
            h_flex()
                .w_full()
                .items_start()
                .gap_4()
                .child(left)
                .child(right),
        );
    } else {
        scroll = scroll.child(tool_detail_main(
            theme,
            tool,
            agents,
            show_english,
            weak,
            lang,
        ));
        scroll = scroll.child(
            div()
                .text_sm()
                .font_weight(FontWeight::MEDIUM)
                .child(tr(lang, "agentToolParams")),
        );
        if tool.params.is_empty() {
            scroll = scroll.child(
                tool_param_card(theme)
                    .w_full()
                    .child(tool_schema_body(theme, tool, lang)),
            );
        } else {
            for param in tool.params {
                scroll = scroll.child(
                    tool_param_card(theme)
                        .w_full()
                        .child(tool_param_head(theme, param, lang))
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(param_description(param, lang).to_string()),
                        ),
                );
            }
        }
        scroll = scroll.child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(tr(lang, "toolTestNotAvailable")),
        );
    }
    scroll.into_any_element()
}

/// Shared shell of a parameter card: source `.agent-param` is a bordered tinted
/// box in both the schema column and the test-input column.
fn tool_param_card(theme: &Theme) -> Div {
    v_flex()
        .gap_1()
        .p_3()
        .rounded_md()
        .border_1()
        .border_color(theme.border)
        .bg(theme.secondary_hover)
}

/// One parameter's name, type and required badge, printed at the top of both
/// its schema card and its input card.
fn tool_param_head(theme: &Theme, param: &ToolParam, lang: Lang) -> AnyElement {
    let mut head = h_flex()
        .min_w(px(0.))
        .flex_wrap()
        .items_center()
        .gap_2()
        .child(
            div()
                .text_sm()
                .font_weight(FontWeight::MEDIUM)
                .child(param.name.to_string()),
        )
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(param.ty.to_string()),
        );
    if param.required {
        head = head.child(status_badge(
            theme,
            tr(lang, "agentToolRequired"),
            theme.primary,
        ));
    }
    head.into_any_element()
}

/// The left column's top block: metadata rows above the description with its
/// language toggle (source `ToolMeta` + `ToolDescription`).
fn tool_detail_main(
    theme: &Theme,
    tool: &ToolSpec,
    agents: &[Agent],
    show_english: bool,
    weak: WeakEntity<Shell>,
    lang: Lang,
) -> AnyElement {
    let gate_color = if tool.permission == "none" {
        theme.muted_foreground
    } else {
        theme.warning
    };
    let names = agent_names(tool, agents);
    let mut who = h_flex().flex_wrap().gap_1();
    if names.is_empty() {
        who = who.child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(tr(lang, "toolNoAgents")),
        );
    } else {
        for name in names {
            who = who.child(status_badge(theme, name, theme.primary));
        }
    }
    let meta = v_flex()
        .gap_1()
        .child(detail_row(
            theme,
            tr(lang, "toolDetailPermission"),
            div()
                .text_xs()
                .text_color(gate_color)
                .child(permission_label(tool.permission, lang))
                .into_any_element(),
        ))
        .child(detail_row(
            theme,
            tr(lang, "toolDetailScopes"),
            div()
                .text_xs()
                .child(scope_summary(tool, lang))
                .into_any_element(),
        ))
        .child(detail_row(
            theme,
            tr(lang, "toolDetailSource"),
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(tool.source.to_string())
                .into_any_element(),
        ))
        .child(detail_row(
            theme,
            tr(lang, "toolDetailPreview"),
            status_badge(
                theme,
                preview_label(tool.has_preview, lang),
                if tool.has_preview {
                    theme.green
                } else {
                    theme.muted_foreground
                },
            )
            .into_any_element(),
        ))
        .child(detail_row(
            theme,
            tr(lang, "toolDetailAgents"),
            who.into_any_element(),
        ));
    let description = v_flex()
        .gap_1()
        .child(
            h_flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM)
                        .child(tr(lang, "toolDetailDescription")),
                )
                .child(div().flex_1())
                .children(description_toggle(
                    theme,
                    lang,
                    show_english,
                    SharedString::from(format!("tool-detail-language-{}", tool.name)),
                    weak,
                )),
        )
        .child(
            div()
                .text_sm()
                .min_w(px(0.))
                .child(shown_tool_description(tool, show_english, lang).to_string()),
        );
    v_flex()
        .w_full()
        .gap_3()
        .child(meta)
        .child(description)
        .into_any_element()
}

/// A tool with no declared properties prints its raw schema JSON, or「该工具没有
/// 参数」when it has no schema at all (source `ToolParams.jsx`).
fn tool_schema_body(theme: &Theme, tool: &ToolSpec, lang: Lang) -> AnyElement {
    match tool.empty_schema_json {
        Some(json) => div()
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(json.to_string())
            .into_any_element(),
        None => div()
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(tr(lang, "toolNoParams"))
            .into_any_element(),
    }
}
