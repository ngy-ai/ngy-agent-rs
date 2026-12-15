//! 任务详情里的结果阅读器：渲染 / 源码两个视图、用量提示、复制与全屏阅读层。
//!
//! 从 `detail.rs` 拆出（ADR-109，守住单文件上限）：状态仍住在 `TaskPaneState`，
//! 这里只画结果面板本身与它自己的全屏窗口层。

use super::detail::{
    collapsible_title, detail_duration_ms, format_duration_ms, format_token_total,
};
use crate::*;

impl Shell {
    pub(crate) fn task_result_panel(&self, theme: &Theme, weak: WeakEntity<Self>) -> AnyElement {
        let lang = self.lang;
        let open = self.task_pane.result_open;
        let fullscreen = self.task_pane.result_fullscreen;
        let result = self
            .task_pane
            .result
            .as_deref()
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_string);
        let empty = result.is_none();
        let copied = self.task_pane.result_copied;
        let total = self.task_pane.usage.total_tokens;
        let duration_ms = self
            .selected_task
            .as_deref()
            .and_then(|id| self.data.tasks.iter().find(|task| task.task_id == id))
            .map(|task| detail_duration_ms(task, &self.task_pane.usage))
            .unwrap_or(self.task_pane.usage.duration_ms);
        let input = self.task_pane.usage.input_tokens;
        let output = self.task_pane.usage.output_tokens;

        let mut actions = h_flex().items_center().flex_wrap().gap_1().min_w(px(0.));
        actions = actions.child(self.result_usage_chip(
            theme,
            weak.clone(),
            total,
            duration_ms,
            input,
            output,
        ));
        if open && !empty {
            actions = actions.child(self.result_view_tabs(theme, weak.clone(), "panel"));
        }
        if open {
            let is_empty = empty;
            let copy_text = result.clone().unwrap_or_default();
            let copy_target = weak.clone();
            let mut copy = Button::new("task-result-copy")
                .ghost()
                .compact()
                .icon(if copied {
                    gpui_kit::assets::IconName::Check
                } else {
                    gpui_kit::assets::IconName::Copy
                })
                .tooltip(tr(
                    lang,
                    if copied {
                        "detailResultCopyDone"
                    } else {
                        "detailResultCopy"
                    },
                ));
            if is_empty {
                copy = copy.opacity(0.4);
            } else {
                copy = copy.on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    cx.write_to_clipboard(ClipboardItem::new_string(copy_text.clone()));
                    let target = copy_target.clone();
                    let _ = target.update(cx, |this, cx| {
                        this.task_pane.result_copied = true;
                        cx.notify();
                    });
                });
            }
            actions = actions.child(copy);

            let fullscreen_target = weak.clone();
            let mut expand = Button::new("task-result-fullscreen")
                .ghost()
                .compact()
                .icon(gpui_kit::assets::IconName::Maximize)
                .tooltip(tr(lang, "detailResultFullscreen"));
            if is_empty {
                expand = expand.opacity(0.4);
            } else {
                expand = expand.on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    let target = fullscreen_target.clone();
                    let _ = target.update(cx, |this, cx| {
                        this.task_pane.result_fullscreen = true;
                        cx.notify();
                    });
                });
            }
            actions = actions.child(expand);
        }
        let changes_target = weak.clone();
        actions = actions.child(
            Button::new("task-result-changes")
                .outline()
                .compact()
                .text_xs()
                .label(tr(lang, "taskChangesView"))
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    let target = changes_target.clone();
                    let _ = target.update(cx, |this, cx| {
                        this.task_changes_unavailable();
                        cx.notify();
                    });
                }),
        );

        let mut panel = v_flex()
            .w_full()
            .min_w(px(0.))
            .gap_2()
            .p_3()
            .rounded_lg()
            .border_1()
            .border_color(theme.border)
            .bg(theme.muted.opacity(0.25))
            .child(
                h_flex()
                    .w_full()
                    .min_w(px(0.))
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .flex_wrap()
                    .child(collapsible_title(
                        theme,
                        weak,
                        "result",
                        tr(lang, "detailResult"),
                        open,
                        lang,
                        |shell| shell.toggle_task_result(),
                    ))
                    .child(actions),
            );

        if open {
            panel = if let Some(text) = result {
                if fullscreen {
                    panel
                } else {
                    panel.child(self.result_body(theme, &text, false))
                }
            } else {
                panel.child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(tr(lang, "detailNoResult")),
                )
            };
        }
        panel.into_any_element()
    }

    fn result_usage_chip(
        &self,
        theme: &Theme,
        weak: WeakEntity<Self>,
        total: i64,
        duration_ms: i64,
        input: i64,
        output: i64,
    ) -> AnyElement {
        let lang = self.lang;
        let open = self.task_pane.usage_open;
        let toggle_target = weak;
        let mut chip = h_flex()
            .items_center()
            .gap_1()
            .child(
                div()
                    .id("task-result-usage-toggle")
                    .px_2()
                    .py(px(2.))
                    .rounded_full()
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.muted)
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .cursor_pointer()
                    .child(format!(
                        "{}{}",
                        tr(lang, "detailTokens"),
                        format_token_total(total)
                    ))
                    .when(open, |this| {
                        this.border_color(theme.primary).text_color(theme.primary)
                    })
                    .click(theme, move |_, _, app| {
                        let target = toggle_target.clone();
                        let _ = target.update(app, |this, cx| {
                            this.toggle_task_usage();
                            cx.notify();
                        });
                    }),
            )
            .child(
                div()
                    .px_2()
                    .py(px(2.))
                    .rounded_full()
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.muted)
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(format!(
                        "{}{}",
                        tr(lang, "detailDuration"),
                        format_duration_ms(duration_ms)
                    )),
            );
        if open {
            let tip = v_flex()
                .absolute()
                .top_full()
                .right_0()
                .mt_1()
                .w(px(190.))
                .gap_1()
                .p_2()
                .rounded_md()
                .border_1()
                .border_color(theme.border)
                .bg(theme.background)
                .occlude()
                .child(usage_tip_row(
                    theme,
                    tr(lang, "composerContextInput"),
                    input,
                    false,
                ))
                .child(usage_tip_row(
                    theme,
                    tr(lang, "composerContextOutput"),
                    output,
                    false,
                ))
                .child(usage_tip_row(
                    theme,
                    tr(lang, "detailTokensTotal"),
                    total,
                    true,
                ));
            chip = chip.child(tip);
        }
        chip.relative().into_any_element()
    }

    fn result_view_tabs(&self, theme: &Theme, weak: WeakEntity<Self>, scope: &'static str) -> AnyElement {
        let lang = self.lang;
        h_flex()
            .items_center()
            .gap_1()
            .child(result_view_tab(
                theme,
                weak.clone(),
                scope,
                "rendered",
                tr(lang, "detailResultRendered"),
                self.task_pane.result_view == TaskResultView::Rendered,
                TaskResultView::Rendered,
            ))
            .child(result_view_tab(
                theme,
                weak,
                scope,
                "source",
                tr(lang, "detailResultSource"),
                self.task_pane.result_view == TaskResultView::Source,
                TaskResultView::Source,
            ))
            .into_any_element()
    }

    fn result_body(&self, theme: &Theme, text: &str, fullscreen: bool) -> AnyElement {
        match self.task_pane.result_view {
            TaskResultView::Rendered => div()
                .w_full()
                .min_w(px(0.))
                .child(markdown_view(theme, text, fullscreen))
                .into_any_element(),
            TaskResultView::Source => div()
                .w_full()
                .min_w(px(0.))
                .child(code_block(theme, text, !fullscreen))
                .into_any_element(),
        }
    }

    /// The full-screen reader: whole-window layer above the console, closed by
    /// its X (the source's overlay also closes on Esc; this frame's modals do
    /// not register window key handlers).
    pub(crate) fn task_result_fullscreen_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let lang = self.lang;
        let Some(text) = self
            .task_pane
            .result
            .as_deref()
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_string)
        else {
            return div().into_any_element();
        };
        let weak = cx.weak_entity();
        let close_target = weak.clone();
        div()
            .id("task-result-fullscreen")
            .absolute()
            .inset_0()
            .occlude()
            .bg(theme.background)
            .child(
                v_flex()
                    .size_full()
                    .min_w(px(0.))
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .gap_3()
                            .px_4()
                            .py_2()
                            .border_b_1()
                            .border_color(theme.border)
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(tr(lang, "detailResult")),
                            )
                            .child(self.result_view_tabs(theme, weak, "fullscreen"))
                            .child(div().flex_1())
                            .child(
                                Button::new("task-result-fullscreen-close")
                                    .ghost()
                                    .compact()
                                    .icon(gpui_kit::assets::IconName::Close)
                                    .tooltip(tr(lang, "detailResultExitFullscreen"))
                                    .on_click(move |_, _, cx| {
                                        cx.stop_propagation();
                                        let target = close_target.clone();
                                        let _ = target.update(cx, |this, cx| {
                                            this.close_task_result_fullscreen();
                                            cx.notify();
                                        });
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .id("task-result-fullscreen-body")
                            .flex_1()
                            .min_h(px(0.))
                            .min_w(px(0.))
                            .w_full()
                            .overflow_y_scroll()
                            .p_4()
                            .child(self.result_body(theme, &text, true)),
                    ),
            )
            .into_any_element()
    }
}

fn result_view_tab(
    theme: &Theme,
    weak: WeakEntity<Shell>,
    scope: &'static str,
    key: &'static str,
    label: &'static str,
    active: bool,
    view: TaskResultView,
) -> Stateful<Div> {
    div()
        .id(SharedString::from(format!("task-result-tab-{scope}-{key}")))
        .px_2()
        .py(px(2.))
        .rounded_sm()
        .border_1()
        .border_color(if active { theme.primary } else { theme.border })
        .when(active, |this| this.bg(theme.primary.opacity(0.12)))
        .text_xs()
        .text_color(if active {
            theme.primary
        } else {
            theme.muted_foreground
        })
        .cursor_pointer()
        .child(label)
        .click(theme, move |_, _, app| {
            let target = weak.clone();
            let _ = target.update(app, |this, cx| {
                this.set_task_result_view(view);
                cx.notify();
            });
        })
}

fn usage_tip_row(theme: &Theme, label: &'static str, value: i64, total: bool) -> Div {
    h_flex()
        .items_center()
        .justify_between()
        .w_full()
        .gap_2()
        .text_xs()
        .text_color(theme.muted_foreground)
        .child(label)
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.foreground)
                .child(format_count(value)),
        )
        .when(total, |this| {
            this.border_t_1().border_color(theme.border).pt_1()
        })
}

fn format_count(value: i64) -> String {
    let digits = value.unsigned_abs().to_string();
    let mut grouped = String::new();
    for (index, ch) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(ch);
    }
    if value < 0 {
        format!("-{grouped}")
    } else {
        grouped
    }
}
