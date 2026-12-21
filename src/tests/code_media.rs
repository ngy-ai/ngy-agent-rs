//! 媒体分类、MIME / 字节格式化与终端显示样式（从 `code.rs` 拆出）。

use crate::pages::code::model::{
    CodeMediaKind, code_format_bytes, code_media_kind_for_path, code_mime_for_path,
};
use crate::pages::code::terminal::terminal_display;
use gpui_kit::component::{Theme, ThemeColor};
use terminal_rs::TerminalScreen;

/// 媒体分类与 `utils/media.js` 同源：扩展名决定，大小写不敏感，路径前的目录
/// 不参与；`.ts` 是 TypeScript、`.svg` 是可编辑文本、不认识的扩展名回退文本。
#[test]
fn media_kind_matches_the_extension_lists() {
    assert_eq!(
        code_media_kind_for_path("logo.PNG"),
        Some(CodeMediaKind::Image)
    );
    assert_eq!(
        code_media_kind_for_path("assets/photo.avif"),
        Some(CodeMediaKind::Image)
    );
    assert_eq!(
        code_media_kind_for_path("audio/song.mp3"),
        Some(CodeMediaKind::Audio)
    );
    assert_eq!(
        code_media_kind_for_path("audio/voice.m4a"),
        Some(CodeMediaKind::Audio)
    );
    assert_eq!(
        code_media_kind_for_path("clips/demo.mp4"),
        Some(CodeMediaKind::Video)
    );
    assert_eq!(
        code_media_kind_for_path("clips/demo.MKV"),
        Some(CodeMediaKind::Video)
    );
    assert_eq!(
        code_media_kind_for_path("src/app.ts"),
        None,
        "ts 不是 video"
    );
    assert_eq!(code_media_kind_for_path("src/app.tsx"), None);
    assert_eq!(code_media_kind_for_path("icon.svg"), None, "svg 走文本编辑");
    assert_eq!(code_media_kind_for_path("README.md"), None);
    assert_eq!(code_media_kind_for_path("noextension"), None);
    assert_eq!(
        code_media_kind_for_path("dir.mp4/readme"),
        None,
        "只看文件名"
    );
}

#[test]
fn mime_and_byte_size_read_without_the_service() {
    assert_eq!(code_mime_for_path("photo.webp"), "image/webp");
    assert_eq!(code_mime_for_path("song.mp3"), "audio/mpeg");
    assert_eq!(code_mime_for_path("movie.mp4"), "video/mp4");
    assert_eq!(code_mime_for_path("tool.exe"), "application/x-msdownload");
    assert_eq!(
        code_mime_for_path("blob.unknown"),
        "application/octet-stream"
    );

    assert_eq!(code_format_bytes(0), "0 B");
    assert_eq!(code_format_bytes(1023), "1023 B");
    assert_eq!(code_format_bytes(1024), "1.0 KB");
    assert_eq!(code_format_bytes(1536), "1.5 KB");
    assert_eq!(code_format_bytes(1024 * 1024), "1.0 MB");
    assert_eq!(code_format_bytes(3 * 1024 * 1024 * 1024), "3.0 GB");
}

#[test]
fn terminal_display_marks_cursor_and_styles_psreadline_prediction() {
    let theme = Theme::default();
    let mut screen = TerminalScreen::new(2, 20);
    // PSReadLine colours the typed character and draws the rest of its
    // suggestion dim/italic before parking the cursor right after the input.
    screen.feed("\x1b[93ma\x1b[97m\x1b[2m\x1b[3mvr-gcc\x1b[1;2H");
    let display = terminal_display(&screen, true, &theme);
    assert_eq!(display.text, "avr-gcc");
    let typed = display
        .highlights
        .iter()
        .find(|(range, _)| *range == (0..1))
        .expect("typed character run");
    assert_eq!(typed.1.color, Some(theme.yellow.opacity(0.85)));
    let cursor = display
        .highlights
        .iter()
        .find(|(_, style)| style.background_color == Some(theme.foreground))
        .expect("cursor cell");
    assert_eq!(cursor.0, 1..2);
    assert_eq!(cursor.1.color, Some(theme.background));
    let suggestion = display
        .highlights
        .iter()
        .find(|(range, _)| *range == (2..7))
        .expect("prediction run");
    assert_eq!(suggestion.1.font_style, Some(gpui_kit::FontStyle::Italic));
    assert!(suggestion.1.color.is_some_and(|color| color.a < 1.0));

    // Cursor past a trimmed line end gets a placeholder cell; a dead shell
    // shows no cursor at all.
    let mut end = TerminalScreen::new(2, 20);
    end.feed("ab");
    let display = terminal_display(&end, true, &theme);
    assert_eq!(display.text, "ab ");
    assert!(
        display
            .highlights
            .iter()
            .any(|(range, style)| *range == (2..3)
                && style.background_color == Some(theme.foreground))
    );
    let dead = terminal_display(&end, false, &theme);
    assert_eq!(dead.text, "ab");
    assert!(
        dead.highlights
            .iter()
            .all(|(_, style)| style.background_color != Some(theme.foreground))
    );
}

#[test]
fn terminal_display_paints_backgrounds_and_swaps_them_under_reverse() {
    // `Theme::default()` 的 token 全透明，读真实浅色主题才能区分各档颜色。
    let theme = Theme::from(&*ThemeColor::light());
    let mut screen = TerminalScreen::new(1, 40);
    screen.feed("\x1b[44mblue\x1b[48;2;10;20;30mrgb\x1b[49mplain\x1b[0m\x1b[31;44;7mrev\x1b[0m");
    let display = terminal_display(&screen, false, &theme);
    assert_eq!(display.text, "bluergbplainrev");
    let style = |range: std::ops::Range<usize>| {
        display
            .highlights
            .iter()
            .find(|(candidate, _)| *candidate == range)
            .map(|(_, style)| style)
            .expect("highlight range")
    };
    let blue = style(0..4);
    assert_eq!(blue.background_color, Some(theme.blue.opacity(0.85)));
    assert_eq!(blue.color, Some(theme.foreground));
    let rgb_bg = style(4..7);
    assert_eq!(
        rgb_bg.background_color,
        Some(gpui_kit::Hsla::from(gpui_kit::rgb(
            (10u32 << 16) | (20u32 << 8) | 30u32
        )))
    );
    let plain = style(7..12);
    assert_eq!(plain.background_color, None);
    let reversed = style(12..15);
    assert_eq!(reversed.color, Some(theme.blue.opacity(0.85)));
    assert_eq!(reversed.background_color, Some(theme.red.opacity(0.85)));
}
