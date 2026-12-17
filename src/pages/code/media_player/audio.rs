//! 音频页签上方的文件与音频信息面板。

use gpui_kit::assets::IconName;
use media_rs::{format_bitrate, format_channels, format_duration, format_sample_rate};

use crate::*;

use super::controls::{code_media_error_box, code_media_error_text, session_subtitle};

impl Shell {
    pub(super) fn code_audio_info_panel(
        &self,
        cx: &mut Context<Self>,
        theme: &Theme,
        tab: &CodeTab,
        session: &CodeMediaSession,
    ) -> AnyElement {
        let lang = self.lang;
        let name = tab.path.rsplit('/').next().unwrap_or(&tab.path).to_string();
        let mut facts: Vec<(&'static str, String)> = Vec::new();
        if let Some(metadata) = &session.metadata {
            if metadata.duration > 0.0 {
                facts.push(("codeMediaInfoDuration", format_duration(metadata.duration)));
            }
            let format = metadata.format_label();
            if !format.is_empty() {
                facts.push(("codeMediaInfoFormat", format));
            }
            if let Some(audio) = &metadata.audio {
                let codec = if audio.codec_long.trim().is_empty() {
                    audio.codec.clone()
                } else {
                    audio.codec_long.clone()
                };
                if !codec.is_empty() {
                    facts.push(("codeMediaInfoCodec", codec));
                }
                if let Some(rate) = format_bitrate(metadata.bit_rate.or(audio.bit_rate)) {
                    facts.push(("codeMediaInfoBitrate", rate));
                }
                if let Some(rate) = format_sample_rate(audio.sample_rate) {
                    facts.push(("codeMediaInfoSampleRate", rate));
                }
                if let Some(channels) = format_channels(audio.channels, &audio.channel_layout) {
                    facts.push(("codeMediaInfoChannels", channels));
                }
                if let Some(bits) = audio.bits_per_sample {
                    facts.push(("codeMediaInfoBitDepth", format!("{bits} bit")));
                }
            }
            let tags = &metadata.tags;
            for (key, value) in [
                ("codeMediaInfoTitle", &tags.title),
                ("codeMediaInfoArtist", &tags.artist),
                ("codeMediaInfoAlbum", &tags.album),
                ("codeMediaInfoAlbumArtist", &tags.album_artist),
                ("codeMediaInfoGenre", &tags.genre),
                ("codeMediaInfoYear", &tags.year),
                ("codeMediaInfoTrack", &tags.track),
                ("codeMediaInfoComment", &tags.comment),
            ] {
                if let Some(value) = value
                    && !value.trim().is_empty()
                {
                    facts.push((key, value.clone()));
                }
            }
        }
        let bytes = if tab.size > 0 {
            tab.size
        } else {
            session
                .metadata
                .as_ref()
                .map(|metadata| metadata.file_size)
                .unwrap_or(0)
        };
        facts.push(("codeMediaInfoBytes", code_format_bytes(bytes)));
        facts.push(("codeBlockedType", code_mime_for_path(&tab.path).to_string()));

        let mut grid = h_flex().w_full().flex_wrap().gap_x_6().gap_y_3();
        for (key, value) in facts {
            grid = grid.child(
                v_flex()
                    .min_w(px(118.))
                    .max_w(px(320.))
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(tr(lang, key)),
                    )
                    .child(
                        div()
                            .text_sm()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(value),
                    ),
            );
        }

        let mut panel = v_flex()
            .id("code-audio-info")
            .flex_1()
            .min_h(px(0.))
            .min_w(px(0.))
            .w_full()
            .overflow_y_scroll()
            .p_4()
            .gap_4()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap_3()
                    .child(
                        Icon::new(IconName::Music)
                            .size(px(22.))
                            .text_color(theme.primary),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w(px(0.))
                            .gap(px(2.))
                            .child(
                                div()
                                    .text_lg()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .child(name),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .child(session_subtitle(tab, session)),
                            ),
                    )
                    .child(self.code_audio_info_button(cx, session))
                    .child(self.code_media_reveal_button(cx, tab)),
            )
            .child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.muted_foreground)
                    .child(tr(lang, "codeAudioInfoTitle")),
            );

        if session.phase == CodeMediaPhase::Loading {
            panel = panel.child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr(lang, "codeMediaProbing")),
            );
        }
        if let Some(error) = code_media_error_text(self.lang, session) {
            panel = panel.child(code_media_error_box(theme, error));
        }

        panel
            .child(grid)
            .child(
                v_flex()
                    .w_full()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(tr(lang, "codeMediaInfoPath")),
                    )
                    .child(
                        div()
                            .text_sm()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(tab.path.clone()),
                    ),
            )
            .into_any_element()
    }
}
