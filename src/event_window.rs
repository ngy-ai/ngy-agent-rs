//! The standalone event-detail window: 在新窗口打开's second window.
//!
//! The web version opened the same detail at its own URL
//! (`EventStandalonePage`); the window version opens a second, chrome-less
//! window holding a snapshot of what the console had selected. It does not
//! follow the console afterwards — the snapshot is the point, like the URL
//! page's fetch — and it carries the same views as the panel, as tabs:
//! 深度思考 (when the event has a trace), 友好展示, 原始文本. Switching tabs
//! only changes this window's own state.

use serde_json::Value;

use crate::pages::tasks::event_detail::raw_json_editor_filling;
use crate::*;

/// What one standalone window holds, copied from the shell at open time.
pub(crate) struct EventWindowPayload {
    pub(crate) event: EventMeta,
    pub(crate) data: Value,
    /// The raw text `getRawEventPayload` + `safeStringify` produced, not the
    /// whole `data` object: the raw view is the same one the console's tab shows.
    pub(crate) raw: String,
    pub(crate) lang: Lang,
}

pub(crate) struct EventWindow {
    payload: EventWindowPayload,
    raw_editor: Entity<EditorState>,
    tab: EventTab,
    /// 切到「原始文本」前窗口的视口高度；按内容缩窗后切走时恢复。
    restore_height: Option<f32>,
}

impl EventWindow {
    pub(crate) fn new(
        payload: EventWindowPayload,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let raw_editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language("json")
                .folding(true)
                .default_value(payload.raw.clone())
        });
        // 与面板事件详情同口径：有深度思考就先落在那一页，否则落在友好展示。
        let has_reasoning = crate::events::build_reasoning_view(
            &payload.event.category,
            &payload.event.title,
            &payload.data,
            payload.lang,
        )
        .is_some();
        let tab = if has_reasoning {
            EventTab::Reasoning
        } else {
            EventTab::Friendly
        };
        Self {
            payload,
            raw_editor,
            tab,
            restore_height: None,
        }
    }

    /// 切页签。切到「原始文本」时按实际内容行数定编辑框高度，并把窗口收缩到刚好
    /// 装下它，底部只留一点空白；切走时恢复进入前的高度。
    fn select_tab(&mut self, tab: EventTab, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab == tab {
            return;
        }
        self.tab = tab;
        match tab {
            EventTab::Raw => {
                if self.restore_height.is_none() {
                    self.restore_height = Some(window.viewport_size().height.as_f32());
                }
                let editor_height = raw_editor_fitted_height(
                    &self.payload.raw,
                    cx.theme().mono_font_size.as_f32(),
                    EVENT_RAW_LLM_HEIGHT,
                );
                let width = window.viewport_size().width;
                window.resize(size(
                    width,
                    px(event_window_raw_viewport_height(editor_height)),
                ));
            }
            EventTab::Reasoning | EventTab::Friendly => {
                if let Some(height) = self.restore_height.take() {
                    let width = window.viewport_size().width;
                    window.resize(size(width, px(height)));
                }
            }
        }
        cx.notify();
    }
}

impl Render for EventWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let lang = self.payload.lang;
        let view = crate::events::build_friendly_event(
            &self.payload.event.category,
            &self.payload.event.title,
            &self.payload.data,
            lang,
        );
        let reasoning = crate::events::build_reasoning_view(
            &self.payload.event.category,
            &self.payload.event.title,
            &self.payload.data,
            lang,
        );
        let mut tabs = h_flex().gap_1().flex_wrap().min_w(px(0.)).flex_shrink_0();
        for (tab, label, offered) in [
            (
                EventTab::Reasoning,
                tr(lang, "eventViewReasoning"),
                reasoning.is_some(),
            ),
            (EventTab::Friendly, tr(lang, "eventViewFriendly"), true),
            (EventTab::Raw, tr(lang, "eventViewRaw"), true),
        ] {
            if !offered {
                continue;
            }
            let active = self.tab == tab;
            let button = Button::new(SharedString::from(format!("event-window-tab-{tab:?}")))
                .compact()
                .text_xs()
                .label(label.to_string());
            let button = if active { button.outline() } else { button.ghost() };
            tabs = tabs.child(button.on_click(cx.listener(move |this, _, window, cx| {
                this.select_tab(tab, window, cx);
            })));
        }
        let content = match self.tab {
            EventTab::Reasoning => match reasoning {
                Some(section) => pages::tasks::event_detail::render_friendly_sections(
                    theme,
                    std::slice::from_ref(&section),
                    false,
                    lang,
                )
                .into_any_element(),
                None => empty_note(theme, tr(lang, "eventReasoningOriginal")).into_any_element(),
            },
            EventTab::Friendly => {
                pages::tasks::event_detail::render_friendly(theme, &view, lang).into_any_element()
            }
            EventTab::Raw => raw_json_editor_filling(&self.raw_editor, tr(lang, "eventViewRaw")),
        };
        let mut body = v_flex()
            .id("event-window-body")
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .gap_2()
            .p_4();
        // 「原始文本」的编辑器要吃掉窗口剩余高度、随 resize 一起变，外层不能再
        // 开滚动（那条轴由编辑器自己滚）；友好 / 深度思考仍是普通长文，照常滚动。
        if self.tab != EventTab::Raw {
            body = body.overflow_y_scroll();
        }
        body.child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .min_w(px(0.))
                    .flex_shrink_0()
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(clock_of(&self.payload.event.timestamp)),
                    )
                    .child(
                        div()
                            .px_1()
                            .rounded_sm()
                            .border_1()
                            .border_color(theme.border)
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(self.payload.event.category.clone()),
                    )
                    .child(
                        div()
                            .text_sm()
                            .min_w(px(0.))
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(self.payload.event.title.clone()),
                    ),
            )
            .child(tabs)
            .child(content)
    }
}
