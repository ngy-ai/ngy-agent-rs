//! The detail panel's three views and the two layers they can grow into:
//! the fullscreen overlay and the turn-deletion confirmation.
//!
//! The views are `EventDetail.jsx`'s tabs: 深度思考 (only when the event
//! carries a trace), 友好展示 (`crate::events`' port of `friendlyEvent.js`),
//! 原始文本 (the payload the raw reader picked, in a read-only JSON editor). The overlay
//! is ADR-084's window-level modal: it hangs on the window root, so the
//! page's own scrolling containers cannot crop it.

pub(crate) use super::event_detail_render::*;
use super::event_text::EventTextContext;
use super::payload_block;
use crate::events::FriendlyEvent;
use crate::*;
use gpui_kit::assets::IconName;
use gpui_kit::component::FocusTrapElement as _;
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
        viewport: Option<&ScrollHandle>,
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
                    let recalled = self.recalled_memory_names(event);
                    let loaded_agents_root = self.loaded_agents_md_root(event);
                    let context = EventTextContext {
                        event_id: &event.event_id,
                        overrides: &self.event_text_overrides,
                        expanded: &self.event_text_expanded,
                        weak: weak.clone(),
                        recalled_memory_names: recalled.as_deref(),
                        loaded_agents_md_root: loaded_agents_root.as_deref(),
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
                        // 一起变。
                        raw_json_editor_filling(editor, tr(self.lang, "eventViewRaw"))
                    } else {
                        // 内联任务日志按红框定高：短内容贴合显示行，长内容占满
                        // 编辑器顶到日志视口底边的剩余高度并自己滚动（ADR-324）。
                        let fit = self.event_raw_fits.get(&event.event_id).cloned();
                        let fallback_max = raw_editor_height(&event.category);
                        let rows = match fit.as_ref() {
                            Some(fit) => fit.rows_or_raw(),
                            None => self.raw_event_payload(event).split('\n').count().max(1),
                        };
                        let available = fit
                            .as_ref()
                            .and_then(RawEditorFit::available)
                            .unwrap_or(fallback_max);
                        let height = raw_editor_inline_height(
                            rows,
                            theme.mono_font_size.as_f32(),
                            available,
                        );
                        raw_json_editor(
                            editor,
                            height,
                            tr(self.lang, "eventViewRaw"),
                            fit,
                            viewport.cloned(),
                            weak.clone(),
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
        let raw_rows = raw.split('\n').count();
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language("json")
                .folding(true)
                .default_value(raw)
        });
        self.event_raw_editors.insert(event_id.to_string(), editor);
        self.event_raw_fits
            .insert(event_id.to_string(), RawEditorFit::new(raw_rows));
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

    /// `Recalled memories` 事件里那串记忆名（ADR-321）。只有 debug 且标题匹配时才认，
    /// 友好展示据此把 `Names` 列表画成可点开查看的记忆行。
    fn recalled_memory_names(&self, event: &EventMeta) -> Option<Vec<String>> {
        if !crate::events::is_recalled_memories_event(&event.category, &event.title) {
            return None;
        }
        self.event_json
            .get(&event.event_id)
            .and_then(crate::events::recalled_memory_names)
    }

    fn loaded_agents_md_root(&self, event: &EventMeta) -> Option<String> {
        if !crate::events::is_loaded_agents_md_event(&event.category, &event.title) {
            return None;
        }
        self.event_json
            .get(&event.event_id)
            .and_then(crate::events::loaded_agents_md_root)
    }

    /// 点击任务日志 `Loaded AGENTS.md` 的 Root 文本按钮（ADR-323）：在任务所属
    /// 工作区的编辑区打开这个文件；若事件全屏层正盖着编辑区，先收起它。
    pub(crate) fn open_event_workspace_file(
        &mut self,
        event_id: &str,
        path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(task_id) = self
            .events
            .iter()
            .find(|event| event.event_id == event_id)
            .map(|event| event.task_id.clone())
        else {
            return;
        };
        self.event_fullscreen = None;
        self.task_pane.panel_fullscreen = false;
        match self.ensure_task_editor(&task_id, window, cx) {
            Ok(()) => {
                self.show_workbench_file_pane();
                self.open_code_file(path, window, cx);
            }
            Err(error) => {
                self.task_notice = Some(error);
            }
        }
        cx.notify();
    }

    /// The 全屏 overlay: the same detail filling the whole window, an × in the
    /// corner. The card-in-backdrop shape (ADR-084) left the sidebar and the
    /// docked panel visible, which read as "没全屏"; here the layer itself is
    /// opaque and laid out like ADR-121's panel overlay (header + scroll body).
    pub(crate) fn event_fullscreen_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let close_target = weak.clone();
        let key_target = weak.clone();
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
            .aria_label(event.title.clone())
            .focus_trap("event-fullscreen", &self.overlay_focus)
            .on_key_down(move |event, _, app| {
                if event.keystroke.key.eq_ignore_ascii_case("escape") {
                    let target = key_target.clone();
                    let _ = target.update(app, |this, cx| {
                        this.close_event_fullscreen();
                        cx.notify();
                    });
                }
            })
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
                                    .gap_2()
                                    .min_w(px(0.))
                                    .child(event_category_badge(theme, &event.category))
                                    .child(
                                        div()
                                            .flex_1()
                                            .text_sm()
                                            .text_ellipsis_middle()
                                            .min_w(px(0.))
                                            .child(event.title.clone()),
                                    )
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .text_xs()
                                            .text_color(theme.muted_foreground)
                                            .child(clock_of(&event.timestamp)),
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
                            .child(self.event_detail(weak, theme, &event, true, None)),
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
