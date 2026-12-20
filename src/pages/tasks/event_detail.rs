//! The detail panel's three views and the two layers they can grow into:
//! the fullscreen overlay and the turn-deletion confirmation.
//!
//! The views are `EventDetail.jsx`'s tabs: 深度思考 (only when the event
//! carries a trace), 友好展示 (`crate::events`' port of `friendlyEvent.js`),
//! 原始文本 (the payload the raw reader picked, in a read-only JSON editor). The overlay
//! is ADR-084's window-level modal: it hangs on the window root, so the
//! page's own scrolling containers cannot crop it.

use super::payload_block;
use super::event_text::{EventTextContext, event_text_block};
use crate::events::{FriendlyEvent, SectionKind, Tone};
use crate::*;
use gpui_kit::assets::IconName;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::tab::{Tab, TabBar};

/// The tabs of one event, in the order the source shows them. `Reasoning` is
/// left out when the event carries no trace instead of opening onto emptiness.
pub(crate) fn event_tabs(has_reasoning: bool, lang: Lang) -> Vec<(EventTab, &'static str)> {
    let mut tabs = Vec::with_capacity(3);
    if has_reasoning {
        tabs.push((EventTab::Reasoning, tr(lang, "eventViewReasoning")));
    }
    tabs.push((EventTab::Friendly, tr(lang, "eventViewFriendly")));
    tabs.push((EventTab::Raw, tr(lang, "eventViewRaw")));
    tabs
}

/// The `TabBar` selected index for the current tab. A stale selection (for
/// example a reasoning tab that is no longer offered) falls back to the first
/// tab rather than pointing past the end of the bar.
pub(crate) fn selected_event_tab_index(
    tabs: &[(EventTab, &'static str)],
    selected: EventTab,
) -> usize {
    tabs.iter()
        .position(|(tab, _)| *tab == selected)
        .unwrap_or(0)
}

impl Shell {
    /// One expanded event's detail: the tab row, then the view it points at.
    /// `weak` is the card's handle — the tab bar's selection lives on the
    /// shell's state, so its clicks come back through the entity.
    pub(crate) fn event_detail(
        &self,
        weak: WeakEntity<Self>,
        theme: &Theme,
        event: &EventMeta,
        fullscreen: bool,
    ) -> AnyElement {
        let tabs = event_tabs(self.has_reasoning(&event.event_id), self.lang);
        let tab = self
            .event_tabs
            .get(&event.event_id)
            .copied()
            .unwrap_or(EventTab::Friendly);
        let selected_index = selected_event_tab_index(&tabs, tab);
        let translation = self
            .reasoning_translation_for(&event.event_id)
            .map(str::to_string);
        let reasoning = self.reasoning_section(event);
        let translated_trace = translation.is_some() && reasoning.is_some();
        let show_translation = self.reasoning_translation.show_translation;
        let clickable_tabs = tabs.clone();
        let tab_target = weak.clone();
        let tab_event_id = event.event_id.clone();
        let tab_scope = if fullscreen { "fullscreen" } else { "inline" };
        let tab_bar = TabBar::new(SharedString::from(format!(
            "event-tabs-{tab_scope}-{}",
            event.event_id
        )))
        .underline()
        .small()
        .flex_1()
        .min_w(px(0.))
        .selected_index(selected_index)
        .children(tabs.iter().map(|(_, label)| Tab::new().label(*label)))
        .on_click(move |index, window, app| {
            let Some((tab, _)) = clickable_tabs.get(*index) else {
                return;
            };
            let tab = *tab;
            let target = tab_target.clone();
            let event_id = tab_event_id.clone();
            let _ = target.update(app, |this, cx| {
                this.select_event_tab(&event_id, tab, window, cx);
            });
        });
        let mut row = h_flex()
            .w_full()
            .items_center()
            .gap_2()
            .min_w(px(0.))
            .flex_shrink_0()
            .child(tab_bar);
        if translated_trace {
            let toggle_target = weak.clone();
            let event_id = event.event_id.clone();
            let label = if show_translation {
                tr(self.lang, "eventReasoningOriginal")
            } else {
                tr(self.lang, "languageName")
            };
            let tooltip = if show_translation {
                tr(self.lang, "eventReasoningShowOriginal")
            } else {
                tr(self.lang, "eventReasoningShowTranslation")
            };
            row = row.child(
                Button::new(SharedString::from(format!(
                    "event-translation-toggle-{event_id}"
                )))
                .ghost()
                .compact()
                .icon(IconName::Languages)
                .label(label.to_string())
                .tooltip(tooltip)
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    let target = toggle_target.clone();
                    let _ = target.update(cx, |this, cx| {
                        this.reasoning_translation.show_translation =
                            !this.reasoning_translation.show_translation;
                        cx.notify();
                    });
                }),
            );
        }
        let content = match tab {
            EventTab::Reasoning => match reasoning {
                Some(section) => {
                    let section = if show_translation && let Some(text) = translation {
                        let mut translated = section;
                        translated.text = text;
                        translated.meta = String::new();
                        translated
                    } else {
                        section
                    };
                    render_sections(
                        theme,
                        std::slice::from_ref(&section),
                        false,
                        self.lang,
                        None,
                    )
                        .into_any_element()
                }
                None => {
                    empty_note(theme, tr(self.lang, "eventReasoningOriginal")).into_any_element()
                }
            },
            EventTab::Friendly => match self.friendly_view(event) {
                Some(view) => {
                    let context = EventTextContext {
                        event_id: &event.event_id,
                        overrides: &self.event_text_overrides,
                        expanded: &self.event_text_expanded,
                        weak: weak.clone(),
                    };
                    render_friendly_with(theme, &view, self.lang, Some(&context)).into_any_element()
                }
                None => payload_block(
                    theme,
                    &self
                        .event_data
                        .get(&event.event_id)
                        .cloned()
                        .unwrap_or_default(),
                )
                .into_any_element(),
            },
            EventTab::Raw => match self.event_raw_editors.get(&event.event_id) {
                Some(editor) => {
                    if fullscreen {
                        // 全屏层的编辑器吃掉页签行以下的全部高度，随窗口缩放
                        // 一起变；内联卡片仍按内容定高（150 / 450），不撑列表。
                        raw_json_editor_filling(editor, tr(self.lang, "eventViewRaw"))
                    } else {
                        raw_json_editor(
                            editor,
                            raw_editor_height(&event.category),
                            tr(self.lang, "eventViewRaw"),
                        )
                    }
                }
                // Defensive: a Raw tab always creates the editor on click; before
                // that (or if the event vanished) the old text block still shows.
                None => payload_block(theme, &self.raw_event_payload(event)).into_any_element(),
            },
        };
        let mut root = v_flex().w_full().min_w(px(0.)).gap_1();
        if fullscreen {
            root = root.h_full().min_h(px(0.));
        }
        root.child(row).child(content).into_any_element()
    }

    /// Switch the detail tab. Picking 原始文本 also builds its JSON editor once:
    /// `EditorState::new` needs a window, and retaining the entity keeps folding,
    /// scroll and selection across repaints.
    pub(crate) fn select_event_tab(
        &mut self,
        event_id: &str,
        tab: EventTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.event_tabs.insert(event_id.to_string(), tab);
        if tab == EventTab::Raw {
            self.ensure_event_raw_editor(event_id, window, cx);
        }
        cx.notify();
    }

    /// The payload the raw tab shows, from `event_payload` (`getRawEventPayload`
    /// + `safeStringify`). Empty when the open event has no loaded data.
    pub(crate) fn raw_event_payload(&self, event: &EventMeta) -> String {
        self.event_data
            .get(&event.event_id)
            .map(String::as_str)
            .map(|data| dao_rs::event_payload(&event.category, data))
            .unwrap_or_default()
    }

    fn ensure_event_raw_editor(
        &mut self,
        event_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.event_raw_editors.contains_key(event_id) {
            return;
        }
        let Some(event) = self
            .events
            .iter()
            .find(|event| event.event_id == event_id)
            .cloned()
        else {
            return;
        };
        let raw = self.raw_event_payload(&event);
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language("json")
                .folding(true)
                .default_value(raw)
        });
        self.event_raw_editors.insert(event_id.to_string(), editor);
    }

    /// The friendly view of the open event, or `None` when the payload is not
    /// JSON (the raw tab shows it verbatim instead — same split as the source).
    fn friendly_view(&self, event: &EventMeta) -> Option<FriendlyEvent> {
        let data = self.event_json.get(&event.event_id)?;
        Some(crate::events::build_friendly_event(
            &event.category,
            &event.title,
            data,
            self.lang,
        ))
    }

    fn reasoning_section(&self, event: &EventMeta) -> Option<crate::events::Section> {
        let data = self.event_json.get(&event.event_id)?;
        crate::events::build_reasoning_view(&event.category, &event.title, data, self.lang)
    }

    /// The 全屏 overlay: the same detail filling the whole window, an × in the
    /// corner. The card-in-backdrop shape (ADR-084) left the sidebar and the
    /// docked panel visible, which read as "没全屏"; here the layer itself is
    /// opaque and laid out like ADR-121's panel overlay (header + scroll body).
    pub(crate) fn event_fullscreen_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let close_target = weak.clone();
        let Some(event) = self
            .event_fullscreen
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
            .bg(theme.background)
            .child(
                v_flex()
                    .size_full()
                    .min_w(px(0.))
                    .min_h(px(0.))
                    .child(
                        div()
                            .w_full()
                            .min_w(px(0.))
                            .px_4()
                            .py_2()
                            .border_b_1()
                            .border_color(theme.border)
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
                            ),
                    )
                    .child(
                        v_flex()
                            .id("event-fullscreen-body")
                            .flex_1()
                            .min_h(px(0.))
                            .min_w(px(0.))
                            .w_full()
                            .p_4()
                            .child(self.event_detail(weak, theme, &event, true)),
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
                            .child(div().text_sm().child(trf(
                                self.lang,
                                "taskDeleteConfirm",
                                &[name],
                            )))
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

/// `RawEventView` height: LLM payloads get the taller window
/// (`LLM_EDITOR_HEIGHT`, 450), everything else `DEFAULT_EDITOR_HEIGHT` (150).
pub(crate) fn raw_editor_height(category: &str) -> f32 {
    if category.eq_ignore_ascii_case("llm_request") || category.eq_ignore_ascii_case("llm_response")
    {
        EVENT_RAW_LLM_HEIGHT
    } else {
        EVENT_RAW_DEFAULT_HEIGHT
    }
}

/// The read-only JSON editor the 原始文本 tab renders: line numbers, folding,
/// word wrap and copy/selection, no edits. It sits outside the event card's
/// clickable header, so selecting inside it never toggles the card.
pub(crate) fn raw_json_editor(
    editor: &Entity<EditorState>,
    height: f32,
    label: &'static str,
) -> AnyElement {
    div()
        .w_full()
        .min_w(px(0.))
        .child(
            Editor::new(editor)
                .readonly(true)
                .aria_label(label)
                .w_full()
                .min_w(px(0.))
                .h(px(height)),
        )
        .into_any_element()
}

/// 全屏层的只读 JSON 编辑器：高度不写死，`flex_1` 吃掉页签行以下的全部
/// 剩余空间，窗口尺寸变化时随根布局重算（gpui 每次 resize 都重跑 render）。
/// 与 `raw_json_editor` 共用同一份 `EditorState`，折叠 / 滚动 / 选中都在。
pub(crate) fn raw_json_editor_filling(
    editor: &Entity<EditorState>,
    label: &'static str,
) -> AnyElement {
    div()
        .w_full()
        .min_w(px(0.))
        .flex_1()
        .min_h(px(0.))
        .child(
            Editor::new(editor)
                .readonly(true)
                .aria_label(label)
                .w_full()
                .min_w(px(0.))
                .h_full()
                .min_h(px(0.)),
        )
        .into_any_element()
}

/// The friendly view, laid out: a headline, a short table of facts, then the
/// sections. Plain text throughout — the source renders Markdown for prose,
/// which this window's renderer does not carry yet; the words are the same.
pub(crate) fn render_friendly(theme: &Theme, view: &FriendlyEvent, lang: Lang) -> Div {
    render_friendly_with(theme, view, lang, None)
}

/// 带事件文本工具的友好展示（ADR-274）：事件详情传 `Some(context)`，独立窗口传
/// `None` 保持只读渲染。
pub(crate) fn render_friendly_with(
    theme: &Theme,
    view: &FriendlyEvent,
    lang: Lang,
    context: Option<&EventTextContext<'_>>,
) -> Div {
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
        block = block.child(render_rows(theme, &view.fields, lang));
    }
    block.child(render_sections(theme, &view.sections, true, lang, context))
}

fn render_rows(theme: &Theme, rows: &[crate::events::Field], lang: Lang) -> Div {
    let caption = |text: &'static str| {
        div()
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(text)
    };
    let mut table = table_frame(theme).w_full().min_w(px(0.));
    // 两列表头让这一块读作字段表，而不是一串 `Key：Value` 文本。列宽与数据行
    // 共用 EVENT_FIELD_LABEL_WIDTH，标签与值不会在表头/行之间错开。
    table = table.child(
        h_flex()
            .flex_shrink_0()
            .px_3()
            .py_1()
            .border_b_1()
            .border_color(theme.border)
            .child(
                div()
                    .w(px(EVENT_FIELD_LABEL_WIDTH))
                    .flex_shrink_0()
                    .border_r_1()
                    .border_color(theme.border)
                    .pr_3()
                    .child(caption(tr(lang, "guiEventField"))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .child(caption(tr(lang, "guiEventValue"))),
            ),
    );
    for (index, row) in rows.iter().enumerate() {
        let mut line = h_flex().w_full().min_w(px(0.)).px_3().py_1().gap_3();
        if index > 0 {
            line = line.border_t_1().border_color(theme.border);
        }
        line = line
            .child(
                div()
                    .w(px(EVENT_FIELD_LABEL_WIDTH))
                    .flex_shrink_0()
                    .border_r_1()
                    .border_color(theme.border)
                    .pr_3()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .whitespace_normal()
                    .child(row.label.clone()),
            )
            .child(if row.mono {
                // Ids、路径、命令这类值没有可断的词，正常折行而不是省略——
                // 省略会把路径里最有信息量的中段藏掉。
                div()
                    .flex_1()
                    .text_xs()
                    .min_w(px(0.))
                    .whitespace_normal()
                    .child(row.value.clone())
            } else {
                div()
                    .flex_1()
                    .text_xs()
                    .min_w(px(0.))
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(row.value.clone())
            });
        table = table.child(line);
    }
    table
}

/// The sections, laid out under the headline. Also the standalone window's
/// renderer — that window shows the same sections without a tab row.
pub(crate) fn render_friendly_sections(
    theme: &Theme,
    sections: &[crate::events::Section],
    skip_thinking: bool,
    lang: Lang,
) -> Div {
    render_sections(theme, sections, skip_thinking, lang, None)
}

fn render_sections(
    theme: &Theme,
    sections: &[crate::events::Section],
    skip_thinking: bool,
    lang: Lang,
    context: Option<&EventTextContext<'_>>,
) -> Div {
    let mut block = v_flex().w_full().min_w(px(0.)).gap_2();
    for (section_index, section) in sections.iter().enumerate() {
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
                SectionKind::Entries => render_rows(theme, &section.rows, lang),
                SectionKind::Blocks => {
                    let mut items = v_flex().w_full().min_w(px(0.)).gap_1();
                    for (item_index, item) in section.items.iter().enumerate() {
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
                                .child(event_text_block(
                                    theme,
                                    &item.text,
                                    &format!("s{section_index}-b{item_index}"),
                                    lang,
                                    context,
                                    true,
                                )),
                        );
                    }
                    items
                }
                SectionKind::Text | SectionKind::Thinking => {
                    event_text_block(
                        theme,
                        &section.text,
                        &format!("s{section_index}"),
                        lang,
                        context,
                        section.mono,
                    )
                }
            });
    }
    block
}

