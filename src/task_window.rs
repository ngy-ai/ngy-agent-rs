//! 独立任务详情窗口：「在新窗口中打开」开出的第二个窗口（ADR-121）。
//!
//! 和 `event_window.rs` 一样是快照式窗口：打开时抄一份当前任务行、用量、结果与
//! 日志元数据，之后不跟随主窗刷新。窗口内保留「任务详情 / 任务日志」两个页签，切
//! 页签只改这个窗口自己的状态。

use crate::pages::tasks::detail::{
    detail_duration_ms, detail_row, detail_section, format_duration_ms, format_token_total,
};
use crate::*;

/// 打开时从 `Shell` 抄下的一份任务快照。
pub(crate) struct TaskWindowPayload {
    pub(crate) task: Task,
    pub(crate) agent_name: String,
    pub(crate) usage: dao_rs::TaskUsage,
    pub(crate) result: Option<String>,
    pub(crate) events: Vec<EventMeta>,
    pub(crate) tab: TaskTab,
    pub(crate) lang: Lang,
}

pub(crate) struct TaskWindow {
    payload: TaskWindowPayload,
    tab: TaskTab,
}

impl TaskWindow {
    pub(crate) fn new(payload: TaskWindowPayload) -> Self {
        let tab = payload.tab;
        Self { payload, tab }
    }

    fn detail_body(&self, theme: &Theme) -> AnyElement {
        let payload = &self.payload;
        let task = &payload.task;
        let lang = payload.lang;
        let model = task
            .model_name
            .clone()
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| {
                if task.provider.is_empty() {
                    "-".to_string()
                } else {
                    task.provider.clone()
                }
            });
        let status_color = task_status_color(theme, &task.status);
        let basic = detail_section(theme, tr(lang, "taskDetailBasic"))
            .child(detail_row(
                theme,
                tr(lang, "detailTaskId"),
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .whitespace_normal()
                    .child(task.task_id.clone())
                    .into_any_element(),
            ))
            .child(detail_row(
                theme,
                tr(lang, "detailProvider"),
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(task.provider.clone())
                    .into_any_element(),
            ))
            .child(detail_row(
                theme,
                tr(lang, "detailAgent"),
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .whitespace_normal()
                    .child(payload.agent_name.clone())
                    .into_any_element(),
            ))
            .child(detail_row(
                theme,
                tr(lang, "detailModel"),
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .whitespace_normal()
                    .child(model)
                    .into_any_element(),
            ))
            .child(detail_row(
                theme,
                tr(lang, "detailStatus"),
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(status_color)
                    .child(task_status_label(&task.status, lang))
                    .into_any_element(),
            ));
        let runtime = detail_section(theme, tr(lang, "taskDetailRuntime"))
            .child(detail_row(
                theme,
                tr(lang, "detailSession"),
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .whitespace_normal()
                    .child(if task.session_id.as_deref().unwrap_or("").is_empty() {
                        "-".to_string()
                    } else {
                        task.session_id.clone().unwrap_or_default()
                    })
                    .into_any_element(),
            ))
            .child(detail_row(
                theme,
                tr(lang, "detailCreated"),
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(stamp_of(&task.created_at))
                    .into_any_element(),
            ))
            .child(detail_row(
                theme,
                tr(lang, "detailUpdated"),
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(stamp_of(&task.updated_at))
                    .into_any_element(),
            ))
            .child(detail_row(
                theme,
                tr(lang, "detailEventsCount"),
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(task.event_count.to_string())
                    .into_any_element(),
            ));

        let duration_ms = detail_duration_ms(task, &payload.usage);
        // 独立窗口与主面板同读法：用量是标题旁的灰字元信息，正文有单独的阅读面。
        let usage = h_flex()
            .items_center()
            .gap_2()
            .flex_wrap()
            .min_w(px(0.))
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(format!(
                        "{}{}",
                        tr(lang, "detailTokens"),
                        format_token_total(payload.usage.total_tokens)
                    )),
            )
            .child(div().text_xs().text_color(theme.muted_foreground).child("·"))
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(format!(
                        "{}{}",
                        tr(lang, "detailDuration"),
                        format_duration_ms(duration_ms)
                    )),
            );

        let result = payload
            .result
            .as_deref()
            .map(str::trim)
            .filter(|text| !text.is_empty());
        let result_body = match result {
            Some(text) => markdown_view(theme, text, false).into_any_element(),
            None => div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(tr(lang, "detailNoResult"))
                .into_any_element(),
        };

        v_flex()
            .w_full()
            .min_w(px(0.))
            .gap_0()
            .child(
                h_flex()
                    .w_full()
                    .min_w(px(0.))
                    .flex_wrap()
                    .items_start()
                    .gap_6()
                    .pt_3()
                    .child(basic)
                    .child(runtime),
            )
            .child(
                v_flex()
                    .w_full()
                    .min_w(px(0.))
                    .gap_2()
                    .pt_3()
                    .border_t_1()
                    .border_color(theme.border)
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.muted_foreground)
                            .child(tr(lang, "taskDetailPrompt")),
                    )
                    .child(code_block(theme, &task.query, false)),
            )
            .child(
                v_flex()
                    .w_full()
                    .min_w(px(0.))
                    .gap_2()
                    .pt_3()
                    .border_t_1()
                    .border_color(theme.border)
                    .child(
                        h_flex()
                            .w_full()
                            .min_w(px(0.))
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.muted_foreground)
                                    .child(tr(lang, "detailResult")),
                            )
                            .child(div().flex_1())
                            .child(usage),
                    )
                    .child(
                        div()
                            .w_full()
                            .min_w(px(0.))
                            .rounded_md()
                            .border_1()
                            .border_color(theme.border)
                            .bg(theme.muted.opacity(0.25))
                            .p_3()
                            .child(result_body),
                    ),
            )
            .into_any_element()
    }

    fn events_body(&self, theme: &Theme) -> AnyElement {
        let payload = &self.payload;
        let lang = payload.lang;
        let mut body = v_flex()
            .w_full()
            .min_w(px(0.))
            .gap_2()
            .child(pane_title(
                theme,
                tr(lang, "guiExecutionLog"),
                payload.events.len(),
            ))
            .child(
                div()
                    .text_sm()
                    .min_w(px(0.))
                    .child(shorten(&payload.task.query, 120)),
            );
        if payload.events.is_empty() {
            body = body.child(empty_note(theme, tr(lang, "guiRoundNoEvents")));
        }
        for event in &payload.events {
            body = body.child(
                v_flex()
                    .w_full()
                    .min_w(px(0.))
                    .gap_1()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(theme.border)
                    .child(
                        // 时间 / 分类 / 标题同一行，且不再显示恒为 `agent` 的 source
                        // （与 ADR-154 的任务台日志行同口径）。
                        h_flex()
                            .gap_2()
                            .items_center()
                            .min_w(px(0.))
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(clock_of(&event.timestamp)),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .px_1()
                                    .rounded_sm()
                                    .border_1()
                                    .border_color(theme.border)
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(event.category.clone()),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .text_sm()
                                    .min_w(px(0.))
                                    .whitespace_nowrap()
                                    .text_ellipsis_middle()
                                    .child(event.title.clone()),
                            ),
                    ),
            );
        }
        body.into_any_element()
    }
}

impl Render for TaskWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let lang = self.payload.lang;
        let title = if self.payload.task.name.is_empty() {
            shorten(&self.payload.task.query, 60)
        } else {
            self.payload.task.name.clone()
        };
        let title = if title.is_empty() {
            tr(lang, "taskDetailTitle").to_string()
        } else {
            title
        };
        let detail_active = self.tab == TaskTab::Detail;
        let detail_button = if detail_active {
            Button::new("task-window-tab-detail").outline()
        } else {
            Button::new("task-window-tab-detail").ghost()
        };
        let detail_button = detail_button
            .compact()
            .text_xs()
            .label(tr(lang, "taskDetailTitle").to_string())
            .on_click(cx.listener(|this, _, _, cx| {
                this.tab = TaskTab::Detail;
                cx.notify();
            }));
        let events_button = if self.tab == TaskTab::Events {
            Button::new("task-window-tab-events").outline()
        } else {
            Button::new("task-window-tab-events").ghost()
        };
        let events_button = events_button
            .compact()
            .text_xs()
            .label(tr(lang, "taskEventsTitle").to_string())
            .on_click(cx.listener(|this, _, _, cx| {
                this.tab = TaskTab::Events;
                cx.notify();
            }));
        let body = match self.tab {
            TaskTab::Detail => self.detail_body(&theme),
            TaskTab::Events => self.events_body(&theme),
        };
        v_flex()
            .id("task-window")
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(
                v_flex()
                    .flex_shrink_0()
                    .gap_2()
                    .px_4()
                    .py_3()
                    .border_b_1()
                    .border_color(theme.border)
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_ellipsis()
                            .child(title),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1()
                            .child(detail_button)
                            .child(events_button),
                    ),
            )
            .child(
                div()
                    .id("task-window-body")
                    .flex_1()
                    .min_h(px(0.))
                    .min_w(px(0.))
                    .w_full()
                    .overflow_y_scroll()
                    .p_4()
                    .child(body),
            )
    }
}
