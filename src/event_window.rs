//! The standalone event-detail window: 在新窗口打开's second window.
//!
//! The web version opened the same detail at its own URL
//! (`EventStandalonePage`); the window version opens a second, chrome-less
//! window holding a snapshot of what the console had selected. It does not
//! follow the console afterwards — the snapshot is the point, like the URL
//! page's fetch — and it carries the same three views, top to bottom: a
//! standalone window has no tab state worth keeping, so it reads them all.

use serde_json::Value;

use crate::pages::tasks::event_detail::{raw_editor_height, raw_json_editor};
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
        Self {
            payload,
            raw_editor,
        }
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
        v_flex()
            .id("event-window-body")
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .gap_2()
            .p_4()
            .overflow_y_scroll()
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .min_w(px(0.))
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
            .child(div().text_sm().child(tr(lang, "eventStandaloneSubtitle")))
            .children(reasoning.map(|section| {
                v_flex()
                    .gap_1()
                    .child(section_title(theme, tr(lang, "eventViewReasoning")))
                    .child(pages::tasks::event_detail::render_friendly_sections(
                        theme,
                        std::slice::from_ref(&section),
                        false,
                    ))
            }))
            .child(
                v_flex()
                    .gap_1()
                    .child(section_title(theme, tr(lang, "eventViewFriendly")))
                    .child(pages::tasks::event_detail::render_friendly(theme, &view)),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(section_title(theme, tr(lang, "eventViewRaw")))
                    .child(raw_json_editor(
                        &self.raw_editor,
                        raw_editor_height(&self.payload.event.category),
                        tr(lang, "eventViewRaw"),
                    )),
            )
    }
}

fn section_title(theme: &Theme, label: &'static str) -> Div {
    div()
        .text_xs()
        .text_color(theme.muted_foreground)
        .child(label.to_string())
}
