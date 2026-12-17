//! 音视频详细信息按钮与详情层（ADR-186 / ADR-187）。
//!
//! 详情层挂在窗口根上，不受编辑区宽度限制；页签只列出当前文件真实存在的
//! 轨道类型，所有流按 ffprobe 原始顺序展开，缺失字段不占位、存在的字段
//! 全部显示。页签与关闭按钮使用 gpui-kit 的 `TabBar` / `Button` 组件。

mod sections;

use gpui_kit::assets::IconName;
use gpui_kit::component::FocusTrapElement as _;
use gpui_kit::component::Selectable as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::tab::{Tab, TabBar};
use media_rs::MediaMetadata;

use crate::*;

use super::super::CodeMediaInfoTab;
use sections::{
    media_info_audio, media_info_general, media_info_other, media_info_subtitles, media_info_video,
};

const CODE_MEDIA_INFO_WIDTH: f32 = 640.;
const CODE_MEDIA_INFO_BODY_HEIGHT: f32 = 380.;

/// 当前文件可以展示的详情页签：没有对应轨道就不建空页签。
pub(crate) fn code_media_info_tabs(metadata: Option<&MediaMetadata>) -> Vec<CodeMediaInfoTab> {
    let mut tabs = vec![CodeMediaInfoTab::General];
    let Some(metadata) = metadata else {
        return tabs;
    };
    if metadata.has_video() {
        tabs.push(CodeMediaInfoTab::Video);
    }
    if metadata.has_audio() {
        tabs.push(CodeMediaInfoTab::Audio);
    }
    if !metadata.subtitle_streams.is_empty() {
        tabs.push(CodeMediaInfoTab::Subtitles);
    }
    if !metadata.cover_art_streams.is_empty()
        || !metadata.attachment_streams.is_empty()
        || !metadata.data_streams.is_empty()
    {
        tabs.push(CodeMediaInfoTab::Other);
    }
    tabs
}

/// 详情层标题跟媒体类型对应：音频页签说「音频详细信息」，视频页签说「视频详细信息」。
pub(crate) fn code_media_info_title_key(kind: CodeMediaKind) -> &'static str {
    match kind {
        CodeMediaKind::Audio => "codeAudioDetailsTitle",
        _ => "codeVideoInfoTitle",
    }
}

impl Shell {
    pub(super) fn code_video_info_button(
        &self,
        cx: &mut Context<Self>,
        session: &CodeMediaSession,
    ) -> AnyElement {
        self.code_media_info_button(cx, session, "code-video-info", "codeVideoInfoTitle")
    }

    pub(super) fn code_audio_info_button(
        &self,
        cx: &mut Context<Self>,
        session: &CodeMediaSession,
    ) -> AnyElement {
        self.code_media_info_button(cx, session, "code-audio-info", "codeAudioDetailsTitle")
    }

    fn code_media_info_button(
        &self,
        cx: &mut Context<Self>,
        session: &CodeMediaSession,
        id: &'static str,
        title_key: &'static str,
    ) -> AnyElement {
        let lang = self.lang;
        let open = session.info_open;
        let weak = cx.weak_entity();
        Button::new(id)
            .ghost()
            .small()
            .icon(IconName::Info)
            .tooltip(tr(lang, "codeMediaInfo"))
            .accessibility_label(tr(lang, title_key))
            .selected(open)
            .aria_expanded(open)
            .toggled(open)
            .on_click(move |_, window, app| {
                let target = weak.clone();
                let _ = target.update(app, |this, cx| {
                    this.toggle_code_media_info(window, cx);
                });
            })
            .into_any_element()
    }

    pub(crate) fn toggle_code_media_info(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let open = self
            .code
            .media
            .as_ref()
            .is_some_and(|session| session.info_open);
        if open {
            self.close_code_media_info(window, cx);
        } else {
            self.open_code_media_info(window, cx);
        }
    }

    fn open_code_media_info(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.code.media.as_mut() else {
            return;
        };
        if session.info_open {
            return;
        }
        session.info_return_focus = window.focused(cx);
        let focus = cx.focus_handle();
        session.info_focus = Some(focus.clone());
        session.info_open = true;
        session.info_tab = CodeMediaInfoTab::General;
        window.focus(&focus, cx);
        cx.notify();
    }

    fn close_code_media_info(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let return_focus = self.code.media.as_mut().and_then(|session| {
            session.info_open = false;
            session.info_focus = None;
            session.info_return_focus.take()
        });
        if let Some(focus) = return_focus {
            window.focus(&focus, cx);
        }
        cx.notify();
    }

    fn select_code_media_info_tab(&mut self, tab: CodeMediaInfoTab, cx: &mut Context<Self>) {
        let Some(session) = self.code.media.as_mut() else {
            return;
        };
        if session.info_tab != tab {
            session.info_tab = tab;
            cx.notify();
        }
    }

    pub(crate) fn code_media_info_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let lang = self.lang;
        let Some(session) = self.code.media.as_ref().filter(|session| session.info_open) else {
            return div().into_any_element();
        };
        let Some(focus_handle) = session.info_focus.clone() else {
            return div().into_any_element();
        };
        let Some(tab) = self.code.tabs.iter().find(|tab| tab.path == session.path) else {
            return div().into_any_element();
        };
        let tabs = code_media_info_tabs(session.metadata.as_ref());
        let selected_tab = if tabs.contains(&session.info_tab) {
            session.info_tab
        } else {
            CodeMediaInfoTab::General
        };
        let selected_index = tabs
            .iter()
            .position(|tab| *tab == selected_tab)
            .unwrap_or(0);
        let weak = cx.weak_entity();
        let name = tab.path.rsplit('/').next().unwrap_or(&tab.path).to_string();
        let title_key = code_media_info_title_key(session.effective_kind());

        let close_target = weak.clone();
        let close_button = Button::new("code-media-info-close")
            .ghost()
            .small()
            .icon(IconName::X)
            .tooltip(tr(lang, "dialogClose"))
            .accessibility_label(tr(lang, "dialogClose"))
            .on_click(move |_, window, app| {
                let target = close_target.clone();
                let _ = target.update(app, |this, cx| {
                    this.close_code_media_info(window, cx);
                });
            });

        let header = h_flex()
            .w_full()
            .items_center()
            .gap_2()
            .child(
                Icon::new(IconName::Info)
                    .size(px(18.))
                    .text_color(theme.primary),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w(px(0.))
                    .gap(px(1.))
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(tr(lang, title_key)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(name),
                    ),
            )
            .child(close_button);

        let tab_target = weak.clone();
        let clickable_tabs = tabs.clone();
        let tab_bar = TabBar::new("code-media-info-tabs")
            .segmented()
            .small()
            .selected_index(selected_index)
            .children(
                tabs.iter()
                    .map(|tab| Tab::new().label(tr(lang, media_info_tab_key(*tab)))),
            )
            .on_click(move |index, _window, app| {
                let Some(tab) = clickable_tabs.get(*index).copied() else {
                    return;
                };
                let target = tab_target.clone();
                let _ = target.update(app, |this, cx| {
                    this.select_code_media_info_tab(tab, cx);
                });
            });

        let body = match selected_tab {
            CodeMediaInfoTab::General => media_info_general(theme, lang, tab, session),
            CodeMediaInfoTab::Video => media_info_video(theme, lang, session.metadata.as_ref()),
            CodeMediaInfoTab::Audio => media_info_audio(theme, lang, session.metadata.as_ref()),
            CodeMediaInfoTab::Subtitles => {
                media_info_subtitles(theme, lang, session.metadata.as_ref())
            }
            CodeMediaInfoTab::Other => media_info_other(theme, lang, session.metadata.as_ref()),
        };

        let key_target = weak.clone();
        let backdrop_target = weak.clone();
        let card = v_flex()
            .id("code-media-info-card")
            .occlude()
            .w(px(CODE_MEDIA_INFO_WIDTH))
            .gap_3()
            .p_4()
            .rounded_lg()
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .on_key_down(move |event, window, app| {
                if event.keystroke.key.eq_ignore_ascii_case("escape") {
                    let target = key_target.clone();
                    let _ = target.update(app, |this, cx| {
                        this.close_code_media_info(window, cx);
                    });
                }
            })
            .child(header)
            .child(tab_bar)
            .child(
                div()
                    .id("code-media-info-body")
                    .w_full()
                    .max_h(px(CODE_MEDIA_INFO_BODY_HEIGHT))
                    .overflow_y_scroll()
                    .child(body),
            );

        div()
            .id("code-media-info-modal")
            .absolute()
            .inset_0()
            .occlude()
            .child(
                div()
                    .id("code-media-info-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(theme.overlay)
                    .on_any_mouse_down(move |_, window, app| {
                        let target = backdrop_target.clone();
                        let _ = target.update(app, |this, cx| {
                            this.close_code_media_info(window, cx);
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
                    .px_4()
                    .child(card.focus_trap("code-media-info-focus-trap", &focus_handle)),
            )
            .into_any_element()
    }
}

fn media_info_tab_key(tab: CodeMediaInfoTab) -> &'static str {
    match tab {
        CodeMediaInfoTab::General => "codeMediaInfoTabGeneral",
        CodeMediaInfoTab::Video => "codeMediaInfoTabVideo",
        CodeMediaInfoTab::Audio => "codeMediaInfoTabAudio",
        CodeMediaInfoTab::Subtitles => "codeMediaInfoTabSubtitles",
        CodeMediaInfoTab::Other => "codeMediaInfoTabOther",
    }
}
