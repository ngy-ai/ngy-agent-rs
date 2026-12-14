//! The detail panel's three views and the two layers they can grow into:
//! the fullscreen overlay and the turn-deletion confirmation.
//!
//! The views are `EventDetail.jsx`'s tabs: 深度思考 (only when the event
//! carries a trace), 友好展示 (`crate::events`' port of `friendlyEvent.js`),
//! 原始文本 (the payload the raw reader picked, pretty-printed). The overlay
//! is ADR-084's window-level modal: it hangs on the window root, so the
//! page's own scrolling containers cannot crop it.

use super::payload_block;
use crate::events::{FriendlyEvent, SectionKind, Tone};
use crate::*;

/// The tabs of one event, in the order the source shows them. `None` for the
/// reasoning tab is what hides it instead of opening it onto emptiness.
fn tab_items(shell: &Shell, event: &EventMeta) -> Vec<(EventTab, &'static str, bool)> {
    vec![
        (EventTab::Reasoning, tr(shell.lang, "eventViewReasoning"), shell.has_reasoning(&event.event_id)),
        (EventTab::Friendly, tr(shell.lang, "eventViewFriendly"), true),
        (EventTab::Raw, tr(shell.lang, "eventViewRaw"), true),
    ]
}

impl Shell {
    /// One expanded event's detail: the tab row, then the view it points at.
    /// `weak` is the card's handle — the tab row's buttons live on the shell's
    /// state, so their clicks come back through the entity.
    pub(crate) fn event_detail(
        &self,
        weak: WeakEntity<Self>,
        theme: &Theme,
        event: &EventMeta,
    ) -> AnyElement {
        let tabs = tab_items(self, event);
        let mut row = h_flex().gap_1().flex_wrap().min_w(px(0.));
        for (tab, label, offered) in tabs {
            if !offered {
                continue;
            }
            let active = self.event_tab == tab;
            let target = weak.clone();
            let mut button = Button::new(SharedString::from(format!(
                "event-tab-{}-{tab:?}",
                event.event_id
            )))
            .compact()
            .text_xs()
            .label(label.to_string());
            button = if active {
                button.outline()
            } else {
                button.ghost()
            };
            row = row.child(button.on_click(move |_, _, cx| {
                let target = target.clone();
                let _ = target.update(cx, |this, cx| {
                    this.event_tab = tab;
                    cx.notify();
                });
            }));
        }
        let content = match self.event_tab {
            EventTab::Reasoning => match self.reasoning_section(event) {
                Some(section) => {
                    render_sections(theme, std::slice::from_ref(&section), false).into_any_element()
                }
                None => empty_note(theme, tr(self.lang, "eventReasoningOriginal")).into_any_element(),
            },
            EventTab::Friendly => match self.friendly_view(event) {
                Some(view) => render_friendly(theme, &view).into_any_element(),
                None => payload_block(theme, &self.event_data.clone().unwrap_or_default())
                    .into_any_element(),
            },
            EventTab::Raw => {
                let payload = self
                    .event_data
                    .as_deref()
                    .map(|data| dao_rs::event_payload(&event.category, data))
                    .unwrap_or_default();
                payload_block(theme, &payload).into_any_element()
            }
        };
        v_flex()
            .w_full()
            .min_w(px(0.))
            .gap_1()
            .child(row)
            .child(content)
            .into_any_element()
    }

    /// The friendly view of the open event, or `None` when the payload is not
    /// JSON (the raw tab shows it verbatim instead — same split as the source).
    fn friendly_view(&self, event: &EventMeta) -> Option<FriendlyEvent> {
        let data = self.event_json.as_ref()?;
        Some(crate::events::build_friendly_event(
            &event.category,
            &event.title,
            data,
            self.lang,
        ))
    }

    fn reasoning_section(&self, event: &EventMeta) -> Option<crate::events::Section> {
        let data = self.event_json.as_ref()?;
        crate::events::build_reasoning_view(&event.category, &event.title, data, self.lang)
    }

    /// The 全屏 overlay: the same detail, the whole window, an × in the corner
    /// and a click-away backdrop (ADR-084's shape).
    pub(crate) fn event_fullscreen_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let dismiss_target = weak.clone();
        let close_target = weak.clone();
        let Some(event) = self
            .open_event
            .as_deref()
            .and_then(|id| self.events.iter().find(|event| event.event_id == id))
            .cloned()
        else {
            return div().into_any_element();
        };
        div()
            .id("event-fullscreen")
            .absolute()
            .inset_0()
            .occlude()
            .child(
                div()
                    .id("event-fullscreen-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(theme.overlay)
                    .on_any_mouse_down(move |_, _, cx| {
                        let target = dismiss_target.clone();
                        let _ = target.update(cx, |this, cx| {
                            this.close_event_fullscreen();
                            cx.notify();
                        });
                    }),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        v_flex()
                            .id("event-fullscreen-card")
                            .occlude()
                            .w_full()
                            .max_w(px(920.))
                            .max_h_full()
                            .overflow_y_scroll()
                            .gap_2()
                            .p_4()
                            .m_4()
                            .rounded_lg()
                            .border_1()
                            .border_color(theme.border)
                            .bg(theme.background)
                            .child(
                                h_flex()
                                    .items_center()
                                    .justify_between()
                                    .min_w(px(0.))
                                    .child(
                                        div()
                                            .text_sm()
                                            .text_ellipsis_middle()
                                            .min_w(px(0.))
                                            .child(event.title.clone()),
                                    )
                                    .child(
                                        Button::new("event-fullscreen-close")
                                            .ghost()
                                            .compact()
                                            .icon(gpui_kit::assets::IconName::Close)
                                            .tooltip(tr(self.lang, "eventFullscreenClose"))
                                            .on_click(move |_, _, cx| {
                                                cx.stop_propagation();
                                                let target = close_target.clone();
                                                let _ = target.update(cx, |this, cx| {
                                                    this.close_event_fullscreen();
                                                    cx.notify();
                                                });
                                            }),
                                    ),
                            )
                            .child(self.event_detail(weak.clone(), theme, &event)),
                    ),
            )
            .into_any_element()
    }

    /// The turn-deletion confirmation: one question with the prompt in it, two
    /// buttons (`window.confirm` in the source, ADR-084's modal here).
    pub(crate) fn task_delete_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let cancel_target: WeakEntity<Self> = cx.weak_entity();
        let confirm_target: WeakEntity<Self> = cx.weak_entity();
        let cancel_button_target = cancel_target.clone();
        let Some((_, name)) = &self.task_delete_pending else {
            return div().into_any_element();
        };
        div()
            .id("task-delete-modal")
            .absolute()
            .inset_0()
            .occlude()
            .child(
                div()
                    .id("task-delete-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(theme.overlay)
                    .on_any_mouse_down(move |_, _, cx| {
                        let target = cancel_target.clone();
                        let _ = target.update(cx, |this, cx| {
                            this.cancel_task_delete();
                            cx.notify();
                        });
                    }),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        v_flex()
                            .id("task-delete-card")
                            .occlude()
                            .w(px(420.))
                            .gap_3()
                            .p_4()
                            .rounded_lg()
                            .border_1()
                            .border_color(theme.border)
                            .bg(theme.background)
                            .child(
                                div().text_sm().child(trf(
                                    self.lang,
                                    "taskDeleteConfirm",
                                    &[name],
                                )),
                            )
                            .child(
                                h_flex()
                                    .gap_2()
                                    .justify_end()
                                    .child(
                                        Button::new("task-delete-cancel")
                                            .outline()
                                            .compact()
                                            .label(tr(self.lang, "modelFormCancel"))
                                            .on_click(move |_, _, cx| {
                                                let target = cancel_button_target.clone();
                                                let _ = target.update(cx, |this, cx| {
                                                    this.cancel_task_delete();
                                                    cx.notify();
                                                });
                                            }),
                                    )
                                    .child(
                                        Button::new("task-delete-confirm")
                                            .primary()
                                            .compact()
                                            .label(tr(self.lang, "guiConfirmDelete"))
                                            .on_click(move |_, _, cx| {
                                                let target = confirm_target.clone();
                                                let _ = target.update(cx, |this, cx| {
                                                    this.confirm_task_delete();
                                                    cx.notify();
                                                });
                                            }),
                                    ),
                            ),
                    ),
            )
            .into_any_element()
    }
}

/// The friendly view, laid out: a headline, a short table of facts, then the
/// sections. Plain text throughout — the source renders Markdown for prose,
/// which this window's renderer does not carry yet; the words are the same.
pub(crate) fn render_friendly(theme: &Theme, view: &FriendlyEvent) -> Div {
    let mut block = v_flex().w_full().min_w(px(0.)).gap_2();
    if !view.headline.is_empty() {
        let color = match view.tone {
            Tone::Success => theme.success,
            Tone::Danger => theme.red,
            Tone::Warning => theme.yellow,
            Tone::Info => theme.foreground,
        };
        block = block.child(
            div()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color)
                .min_w(px(0.))
                .child(view.headline.clone()),
        );
    }
    if !view.fields.is_empty() {
        block = block.child(render_rows(theme, &view.fields));
    }
    block.child(render_sections(theme, &view.sections, true))
}

fn render_rows(theme: &Theme, rows: &[crate::events::Field]) -> Div {
    let mut table = v_flex().w_full().min_w(px(0.)).gap_0().px_2();
    for row in rows {
        table = table.child(
            h_flex()
                .gap_2()
                .min_w(px(0.))
                .child(
                    div()
                        .flex_shrink_0()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(format!("{}：", row.label)),
                )
                .child(if row.mono {
                    // Ids、路径、命令这类值没有可断的词，正常折行而不是省略——
                    // 省略会把路径里最有信息量的中段藏掉。
                    div()
                        .text_xs()
                        .min_w(px(0.))
                        .whitespace_normal()
                        .child(row.value.clone())
                } else {
                    div()
                        .text_xs()
                        .min_w(px(0.))
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(row.value.clone())
                }),
        );
    }
    table
}

/// The sections, laid out under the headline. Also the standalone window's
/// renderer — that window shows the same sections without a tab row.
pub(crate) fn render_friendly_sections(
    theme: &Theme,
    sections: &[crate::events::Section],
    skip_thinking: bool,
) -> Div {
    render_sections(theme, sections, skip_thinking)
}

fn render_sections(theme: &Theme, sections: &[crate::events::Section], skip_thinking: bool) -> Div {
    let mut block = v_flex().w_full().min_w(px(0.)).gap_2();
    for section in sections {
        if skip_thinking && section.kind == SectionKind::Thinking {
            // The trace has its own tab; repeating it here is what the source
            // filters out (`EventFriendlyView.jsx` L69).
            continue;
        }
        block = block
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .min_w(px(0.))
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(section.title.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(section.meta.clone()),
                    ),
            )
            .child(match section.kind {
                SectionKind::Entries => render_rows(theme, &section.rows),
                SectionKind::Blocks => {
                    let mut items = v_flex().w_full().min_w(px(0.)).gap_1();
                    for item in &section.items {
                        items = items.child(
                            v_flex()
                                .w_full()
                                .min_w(px(0.))
                                .gap_0()
                                .p_2()
                                .rounded_md()
                                .border_1()
                                .border_color(theme.border)
                                .child(
                                    h_flex()
                                        .gap_2()
                                        .min_w(px(0.))
                                        .child(
                                            div()
                                                .text_xs()
                                                .min_w(px(0.))
                                                .whitespace_nowrap()
                                                .text_ellipsis()
                                                .child(item.title.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(theme.muted_foreground)
                                                .min_w(px(0.))
                                                .whitespace_nowrap()
                                                .text_ellipsis()
                                                .child(item.meta.clone()),
                                        ),
                                )
                                .child(payload_block(theme, &item.text)),
                        );
                    }
                    items
                }
                SectionKind::Text | SectionKind::Thinking => {
                    // `mono` marks raw-ish content (stdout, JSON dumps): keep
                    // the bordered line-split block for those, and set prose
                    // (a query, the model's answer) as a plain paragraph.
                    if section.mono {
                        payload_block(theme, &section.text)
                    } else {
                        div()
                            .text_xs()
                            .min_w(px(0.))
                            .whitespace_normal()
                            .child(section.text.clone())
                    }
                }
            });
    }
    block
}
