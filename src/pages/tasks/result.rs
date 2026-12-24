//! 任务详情里的结果阅读器：渲染 / 源码两个视图、用量提示、复制、全屏阅读层，
//! 以及把当前结果放进独立窗口。
//!
//! 从 `detail.rs` 拆出（ADR-109，守住单文件上限）：状态仍住在 `TaskPaneState`，
//! 这里只画结果面板本身、它的全屏窗口层，以及与独立结果窗口共用的阅读视图。
//!
//! 面板按「标题行 / 元信息行 / 阅读面」三段排，渲染 / 源码由 `ButtonGroup` 分段控件承担（ADR-165）。

use super::changes::task_changes_button_label;
use super::detail::{
    collapsible_title, detail_duration_ms, format_duration_ms, format_token_total,
};
use crate::*;
use gpui_kit::FocusHandle;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::FocusTrapElement as _;
use gpui_kit::component::Selectable as _;
use gpui_kit::component::button::ButtonGroup;
use gpui_kit::component::collapsible::Collapsible;
use gpui_kit::component::popover::Popover;

impl Shell {
    pub(crate) fn task_result_panel(&self, theme: &Theme, weak: WeakEntity<Self>) -> AnyElement {
        let lang = self.lang;
        let open = self.task_pane.result_open;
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

        // 标题行只放「结果」与改变阅读方式的控件：渲染 / 源码合成一个分段选择，
        // 复制、全屏与在新窗口打开是结果自己的图标命令。用量与「查看变更」退到
        // 下一行元信息，不再和标题挤在同一条脊柱上（ADR-165）。
        let mut header = h_flex()
            .w_full()
            .min_w(px(0.))
            .items_center()
            .gap_2()
            .child(collapsible_title(
                theme,
                weak.clone(),
                "result",
                tr(lang, "detailResult"),
                open,
                lang,
                |shell| shell.toggle_task_result(),
            ))
            .child(div().flex_1());
        if open && !empty {
            header = header.child(self.result_view_tabs(weak.clone(), "panel"));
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
                copy = copy.disabled(true);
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
            header = header.child(copy);

            let fullscreen_target = weak.clone();
            let mut expand = Button::new("task-result-fullscreen")
                .ghost()
                .compact()
                .icon(gpui_kit::assets::IconName::Maximize)
                .tooltip(tr(lang, "detailResultFullscreen"));
            if is_empty {
                expand = expand.disabled(true);
            } else {
                expand = expand.on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    let target = fullscreen_target.clone();
                    let _ = target.update(cx, |this, cx| {
                        this.task_pane.result_fullscreen = true;
                        window.focus(&this.overlay_focus, cx);
                        cx.notify();
                    });
                });
            }
            header = header.child(expand);
            header = header.child(result_open_window_button(
                lang,
                weak.clone(),
                "task-result-open-window",
                is_empty,
            ));
        }

        // 用量是元信息，不是徽章：token 数仍点得开明细，但读起来只是一行灰字。
        // 「查看变更」是对这条结果的次级动作，落在元信息行右端，跟标题分开；
        // 按钮带文件数、点开 / 收起结果区下面的变更列表（ADR-222）。
        let changes_open = self
            .task_changes
            .as_ref()
            .is_some_and(|state| Some(state.task_id.as_str()) == self.selected_task.as_deref());
        let changes_label = task_changes_button_label(lang, self.task_pane.changes_count);
        let changes_target = weak.clone();
        let usage_target = weak.clone();
        let meta = h_flex()
            .w_full()
            .min_w(px(0.))
            .items_center()
            .gap_2()
            .child(self.result_usage_chip(theme, usage_target, total, input, output))
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child("·"),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(format!(
                        "{}{}",
                        tr(lang, "detailDuration"),
                        format_duration_ms(duration_ms)
                    )),
            )
            .child(div().flex_1())
            .child(
                Button::new("task-result-changes")
                    .ghost()
                    .compact()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .icon(if changes_open {
                        gpui_kit::assets::IconName::ChevronDown
                    } else {
                        gpui_kit::assets::IconName::ChevronRight
                    })
                    .label(changes_label)
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        let target = changes_target.clone();
                        let _ = target.update(cx, |this, cx| {
                            this.toggle_selected_task_changes();
                            cx.notify();
                        });
                    }),
            );

        let mut panel = Collapsible::new()
            .open(open)
            .w_full()
            .min_w(px(0.))
            .gap_2()
            .pt_3()
            .border_t_1()
            .border_color(theme.border)
            .child(header)
            .child(meta);
        if changes_open {
            panel = panel.child(self.task_changes_panel(theme, weak));
        }
        // 折叠时不构造正文，避免每帧重新解析 Markdown；标题操作行与用量 /
        // 耗时 / 查看变更元信息行始终留在 Collapsible 的可见子节点里。
        if open {
            let body = if let Some(text) = result {
                task_result_body(
                    theme,
                    &text,
                    self.task_pane.result_view,
                    false,
                    "panel",
                    Some(&self.markdown_focus),
                )
            } else {
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr(lang, "detailNoResult"))
                    .into_any_element()
            };
            panel = panel.content(
                div()
                    .w_full()
                    .min_w(px(0.))
                    .rounded_md()
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.muted.opacity(0.25))
                    .p_3()
                    .child(body),
            );
        }
        panel.into_any_element()
    }

    fn result_usage_chip(
        &self,
        theme: &Theme,
        weak: WeakEntity<Self>,
        total: i64,
        input: i64,
        output: i64,
    ) -> AnyElement {
        let lang = self.lang;
        let open = self.task_pane.usage_open;
        let toggle_target = weak;
        // 明细仍由 Popover 画在延迟浮层里：滚动容器会裁掉 absolute 子元素，
        // 框架的 Popup 有独立绘制优先级（ADR-163）。触发器改成一行灰字按钮，
        // 用量与耗时因此是同一条元信息，而不是两枚抢眼的药丸徽章（ADR-165）。
        Popover::new("task-result-usage-popover")
            .open(open)
            .on_open_change(move |next, _, app| {
                let next = *next;
                let _ = toggle_target.update(app, |this, cx| {
                    if this.task_pane.usage_open != next {
                        this.toggle_task_usage();
                        cx.notify();
                    }
                });
            })
            .offset(px(4.))
            .w(px(190.))
            .p_2()
            .trigger(
                Button::new("task-result-usage-toggle")
                    .ghost()
                    .compact()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .tooltip(tr(lang, "detailTokensHint"))
                    .label(format!(
                        "{}{}",
                        tr(lang, "detailTokens"),
                        format_token_total(total)
                    )),
            )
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
            ))
            .into_any_element()
    }

    fn result_view_tabs(&self, weak: WeakEntity<Self>, scope: &'static str) -> AnyElement {
        let target = weak;
        task_result_view_tabs(
            self.lang,
            self.task_pane.result_view,
            scope,
            move |view, _, app| {
                let target = target.clone();
                let _ = target.update(app, |this, cx| {
                    this.set_task_result_view(view);
                    cx.notify();
                });
            },
        )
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
        let open_window_target = weak.clone();
        let key_target = weak.clone();
        div()
            .id("task-result-fullscreen")
            .absolute()
            .inset_0()
            .occlude()
            .bg(theme.background)
            .aria_label(tr(lang, "detailResult"))
            .focus_trap("task-result-fullscreen", &self.overlay_focus)
            .on_key_down(move |event, _, app| {
                if event.keystroke.key.eq_ignore_ascii_case("escape") {
                    let target = key_target.clone();
                    let _ = target.update(app, |this, cx| {
                        this.close_task_result_fullscreen();
                        cx.notify();
                    });
                }
            })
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
                            .child(self.result_view_tabs(weak, "fullscreen"))
                            .child(div().flex_1())
                            .child(result_open_window_button(
                                lang,
                                open_window_target,
                                "task-result-fullscreen-open-window",
                                false,
                            ))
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
                            .child(task_result_body(
                                theme,
                                &text,
                                self.task_pane.result_view,
                                true,
                                "fullscreen",
                                Some(&self.markdown_focus),
                            )),
                    ),
            )
            .into_any_element()
    }
}

/// 结果面板、全屏层与独立结果窗口共用同一排「渲染 / 源码」分段按钮；`scope`
/// 只用来区分同一窗口内不同位置的控件身份。一个 `ButtonGroup` 就是一个分段
/// 控件：首尾贴容器圆角、中间只有一条分隔线，选中态由组件自己画，键盘也能在
/// 两个选项间走（ADR-165）。
pub(crate) fn task_result_view_tabs(
    lang: Lang,
    view: TaskResultView,
    scope: &'static str,
    on_change: impl Fn(TaskResultView, &mut Window, &mut App) + 'static,
) -> AnyElement {
    ButtonGroup::new(SharedString::from(format!("task-result-view-{scope}")))
        .outline()
        .compact()
        .child(
            Button::new(SharedString::from(format!(
                "task-result-tab-{scope}-rendered"
            )))
            .text_xs()
            .label(tr(lang, "detailResultRendered"))
            .selected(view == TaskResultView::Rendered),
        )
        .child(
            Button::new(SharedString::from(format!(
                "task-result-tab-{scope}-source"
            )))
            .text_xs()
            .label(tr(lang, "detailResultSource"))
            .selected(view == TaskResultView::Source),
        )
        .on_click(move |selected, window, app| {
            let next = if selected.first() == Some(&0) {
                TaskResultView::Rendered
            } else {
                TaskResultView::Source
            };
            on_change(next, window, app);
        })
        .into_any_element()
}

/// 结果正文的唯一渲染口径：面板、全屏层与独立结果窗口共用；独立阅读界面按
/// `fullscreen = true` 使用更大的正文与代码字号。
pub(crate) fn task_result_body(
    theme: &Theme,
    text: &str,
    view: TaskResultView,
    fullscreen: bool,
    scope: &'static str,
    focus: Option<&FocusHandle>,
) -> AnyElement {
    match view {
        TaskResultView::Rendered => div()
            .w_full()
            .min_w(px(0.))
            .child(markdown_view(theme, text, fullscreen, scope, focus))
            .into_any_element(),
        TaskResultView::Source => div()
            .w_full()
            .min_w(px(0.))
            .child(code_block(theme, text, !fullscreen))
            .into_any_element(),
    }
}

/// 结果标题栏的「在新窗口打开」按钮：面板与全屏层各用独立 ID（同一窗口里不能
/// 重号）；结果为空时只留禁用外观，与复制 / 全屏同一口径。
fn result_open_window_button(
    lang: Lang,
    weak: WeakEntity<Shell>,
    id: &'static str,
    empty: bool,
) -> Button {
    let mut button = Button::new(id)
        .ghost()
        .compact()
        .icon(gpui_kit::assets::IconName::ExternalLink)
        .tooltip(tr(lang, "eventOpenInNewTab"));
    if empty {
        button = button.disabled(true);
    } else {
        button = button.on_click(move |_, _, cx| {
            cx.stop_propagation();
            let target = weak.clone();
            let _ = target.update(cx, |this, cx| {
                this.open_task_result_window(cx);
                cx.notify();
            });
        });
    }
    button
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
