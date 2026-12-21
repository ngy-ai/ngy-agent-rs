use std::collections::HashMap;
use std::time::{Duration, Instant};

use terminal_rs::{
    AnsiColor, DEFAULT_COLS, DEFAULT_ROWS, FAMILY_CMD, FAMILY_POWERSHELL, PtyEvent, Shell,
    Terminal, TerminalScreen, Utf8Decoder, clamp_size, detect_shell, input_for_key,
    normalize_windows_input, terminal_env,
};

#[test]
fn normalizes_line_feeds_for_conpty() {
    assert_eq!(normalize_windows_input(b"a\nb\r\nc\r"), b"a\rb\rc\r");
    assert_eq!(normalize_windows_input(b"\r\n\n"), b"\r\r");
    assert_eq!(normalize_windows_input(b""), b"");
    assert_eq!(normalize_windows_input(b"plain"), b"plain");
}

#[test]
fn clamps_terminal_dimensions() {
    assert_eq!(clamp_size(None, DEFAULT_ROWS), DEFAULT_ROWS);
    assert_eq!(clamp_size(Some(0), DEFAULT_COLS), 2);
    assert_eq!(clamp_size(Some(1), DEFAULT_COLS), 2);
    assert_eq!(clamp_size(Some(120), DEFAULT_COLS), 120);
    assert_eq!(clamp_size(Some(9999), DEFAULT_COLS), 400);
    assert_eq!(clamp_size(Some(-5), DEFAULT_COLS), 2);
}

#[test]
fn terminal_env_matches_platform_contract() {
    let base = HashMap::from([("PATH".to_string(), "x".to_string())]);
    let windows = terminal_env(base.clone(), true);
    assert_eq!(
        windows.get("TERM_PROGRAM").map(String::as_str),
        Some("ngy-agent")
    );
    assert!(!windows.contains_key("TERM"));
    assert!(!windows.contains_key("COLORTERM"));

    let unix = terminal_env(base, false);
    assert_eq!(unix.get("TERM").map(String::as_str), Some("xterm-256color"));
    assert_eq!(unix.get("COLORTERM").map(String::as_str), Some("truecolor"));
    assert_eq!(unix.get("LANG").map(String::as_str), Some("C.UTF-8"));
    assert_eq!(
        unix.get("TERM_PROGRAM").map(String::as_str),
        Some("ngy-agent")
    );

    let custom = HashMap::from([
        ("TERM".to_string(), "dumb".to_string()),
        ("LANG".to_string(), "en_US.UTF-8".to_string()),
        ("TERM_PROGRAM".to_string(), "other".to_string()),
    ]);
    let kept = terminal_env(custom, false);
    assert_eq!(kept.get("TERM").map(String::as_str), Some("dumb"));
    assert_eq!(kept.get("LANG").map(String::as_str), Some("en_US.UTF-8"));
    assert_eq!(kept.get("TERM_PROGRAM").map(String::as_str), Some("other"));
}

#[test]
fn utf8_decoder_handles_split_and_invalid_sequences() {
    let mut decoder = Utf8Decoder::new();
    let bytes = "中a".as_bytes();
    assert_eq!(decoder.decode(&bytes[..2]), "");
    assert_eq!(decoder.decode(&bytes[2..]), "中a");
    assert_eq!(decoder.decode(b"ok\xffx"), "ok\u{fffd}x");
    let mut partial = Utf8Decoder::new();
    assert_eq!(partial.decode(&[0xE4, 0xB8]), "");
    assert_eq!(partial.finish(), "\u{fffd}");
}

#[test]
fn shell_interactive_argv_and_detection() {
    let powershell = Shell {
        family: FAMILY_POWERSHELL,
        executable: "pwsh".to_string(),
        display: "pwsh (PowerShell 7+)".to_string(),
    };
    assert_eq!(
        powershell.interactive_argv(),
        vec!["pwsh".to_string(), "-NoLogo".to_string()]
    );
    let cmd = Shell {
        family: FAMILY_CMD,
        executable: "cmd.exe".to_string(),
        display: "cmd.exe".to_string(),
    };
    assert_eq!(cmd.interactive_argv(), vec!["cmd.exe".to_string()]);
    assert!(!cmd.is_posix());

    let detected = detect_shell().expect("a shell should exist on the test machine");
    assert!(!detected.executable.is_empty());
    assert!(!detected.display.is_empty());
    assert!(!detected.interactive_argv().is_empty());
}

#[test]
fn screen_renders_text_cursor_moves_and_erase() {
    let mut screen = TerminalScreen::new(3, 20);
    screen.feed("hello\r\nworld");
    assert_eq!(screen.render_lines(), vec!["hello", "world"]);
    assert_eq!(screen.cursor(), (1, 5));

    screen.feed("\rX");
    assert_eq!(screen.render_lines()[1], "Xorld");

    let mut colors = TerminalScreen::new(2, 20);
    colors.feed("\x1b[31mred\x1b[0m\x1b[1;6H!");
    assert_eq!(colors.render_lines(), vec!["red  !"]);
    colors.feed("\x1b[2J");
    assert_eq!(colors.render_lines(), vec![""]);

    let mut erase = TerminalScreen::new(2, 20);
    erase.feed("abcdef\r\x1b[2C\x1b[K");
    assert_eq!(erase.render_lines(), vec!["ab"]);
}

#[test]
fn clearing_keeps_the_prompt_line_and_cursor_column() {
    let mut screen = TerminalScreen::new(3, 40);
    screen.feed("old output\r\nsecond line\r\nthird line\r\nPS E:\\projects\\ngy-lab-python> ");
    assert_eq!(screen.history_len(), 1);
    let cursor = screen.cursor();
    screen.clear_keeping_cursor_line();
    assert_eq!(screen.history_len(), 0);
    assert_eq!(
        screen.render_lines(),
        vec!["PS E:\\projects\\ngy-lab-python>"]
    );
    assert_eq!(screen.cursor(), (0, cursor.1));

    let mut styled = TerminalScreen::new(2, 20);
    styled.feed("\x1b[32mPS E:\\>\x1b[0m dir");
    styled.clear_keeping_cursor_line();
    let lines = styled.render_styled_lines();
    assert_eq!(lines[0].text, "PS E:\\> dir");
    assert_eq!(lines[0].spans[0].style.fg, AnsiColor::Indexed(2));
}

#[test]
fn screen_wraps_and_scrolls_into_history() {
    let mut wrapped = TerminalScreen::new(3, 5);
    wrapped.feed("abcde");
    assert_eq!(wrapped.render_lines(), vec!["abcde"]);
    wrapped.feed("f");
    assert_eq!(wrapped.render_lines(), vec!["abcde", "f"]);

    let mut scrolling = TerminalScreen::new(2, 5);
    scrolling.feed("1\r\n2\r\n3");
    assert_eq!(scrolling.history_len(), 1);
    assert_eq!(scrolling.render_lines(), vec!["1", "2", "3"]);
}

#[test]
fn screen_handles_wide_chars_alt_screen_and_resize() {
    let mut wide = TerminalScreen::new(2, 6);
    wide.feed("你好ab");
    assert_eq!(wide.render_lines(), vec!["你好ab"]);
    assert_eq!(wide.cursor(), (0, 5));

    let mut alt = TerminalScreen::new(3, 10);
    alt.feed("main\x1b[?1049halt");
    assert!(alt.is_alt_screen());
    assert_eq!(alt.render_lines(), vec!["alt"]);
    alt.feed("\x1b[?1049l");
    assert!(!alt.is_alt_screen());
    assert_eq!(alt.render_lines(), vec!["main"]);

    let mut resized = TerminalScreen::new(2, 5);
    resized.feed("abc");
    resized.resize(4, 12);
    assert_eq!(resized.rows(), 4);
    assert_eq!(resized.cols(), 12);
    assert_eq!(resized.render_lines(), vec!["abc"]);

    let mut title = TerminalScreen::new(2, 20);
    title.feed("\x1b]0;window title\x07ok");
    assert_eq!(title.render_lines(), vec!["ok"]);
}

#[test]
fn sgr_attributes_separate_typed_text_from_psreadline_prediction() {
    let mut screen = TerminalScreen::new(2, 40);
    screen.feed("\x1b[93ma\x1b[97m\x1b[2m\x1b[3mvr-gcc\x1b[1;2H");
    let lines = screen.render_styled_lines();
    assert_eq!(lines[0].text, "avr-gcc");
    assert_eq!(lines[0].spans.len(), 2);
    assert_eq!(lines[0].spans[0].text, "a");
    assert_eq!(lines[0].spans[0].style.fg, AnsiColor::Indexed(11));
    assert!(!lines[0].spans[0].style.dim);
    assert_eq!(lines[0].spans[1].text, "vr-gcc");
    assert_eq!(lines[0].spans[1].style.fg, AnsiColor::Indexed(15));
    assert!(lines[0].spans[1].style.dim);
    assert!(lines[0].spans[1].style.italic);
    assert_eq!(screen.cursor_render_position(), (0, 1));
    assert_eq!(screen.render_lines(), vec!["avr-gcc"]);
}

#[test]
fn sgr_resets_and_extended_colours_apply_to_following_cells() {
    let mut screen = TerminalScreen::new(1, 20);
    screen.feed("\x1b[31;4mred\x1b[0m \x1b[38;5;196m!\x1b[38;2;1;2;3m?\x1b[0;1;7mR");
    let spans = &screen.render_styled_lines()[0].spans;
    assert_eq!(spans[0].text, "red");
    assert_eq!(spans[0].style.fg, AnsiColor::Indexed(1));
    assert!(spans[0].style.underline);
    assert_eq!(spans[1].text, " ");
    assert_eq!(spans[1].style.fg, AnsiColor::Default);
    assert!(!spans[1].style.underline);
    assert_eq!(spans[2].text, "!");
    assert_eq!(spans[2].style.fg, AnsiColor::Indexed(196));
    assert_eq!(spans[3].text, "?");
    assert_eq!(spans[3].style.fg, AnsiColor::Rgb(1, 2, 3));
    assert_eq!(spans[4].text, "R");
    assert_eq!(spans[4].style.fg, AnsiColor::Default);
    assert!(spans[4].style.bold);
    assert!(spans[4].style.reverse);
}

#[test]
fn sgr_background_colours_paint_and_reset() {
    let mut screen = TerminalScreen::new(1, 40);
    screen.feed("\x1b[41mR\x1b[104mB\x1b[48;5;196mI\x1b[48;2;1;2;3mT\x1b[49;1mD\x1b[0mN");
    let spans = &screen.render_styled_lines()[0].spans;
    assert_eq!(spans.len(), 6);
    assert_eq!(spans[0].text, "R");
    assert_eq!(spans[0].style.bg, AnsiColor::Indexed(1));
    assert_eq!(spans[0].style.fg, AnsiColor::Default);
    assert_eq!(spans[1].text, "B");
    assert_eq!(spans[1].style.bg, AnsiColor::Indexed(12));
    assert_eq!(spans[2].text, "I");
    assert_eq!(spans[2].style.bg, AnsiColor::Indexed(196));
    assert_eq!(spans[3].text, "T");
    assert_eq!(spans[3].style.bg, AnsiColor::Rgb(1, 2, 3));
    assert_eq!(spans[4].text, "D");
    assert_eq!(spans[4].style.bg, AnsiColor::Default);
    assert!(spans[4].style.bold);
    assert_eq!(spans[5].text, "N");
    assert_eq!(spans[5].style.bg, AnsiColor::Default);
    assert!(!spans[5].style.bold);

    // Colon form (`48:5:196`) is flattened like the foreground's.
    let mut colon = TerminalScreen::new(1, 20);
    colon.feed("\x1b[48:5:196m!\x1b[48:2:1:2:3m?");
    let spans = &colon.render_styled_lines()[0].spans;
    assert_eq!(spans[0].style.bg, AnsiColor::Indexed(196));
    assert_eq!(spans[1].style.bg, AnsiColor::Rgb(1, 2, 3));
}

#[test]
fn painted_trailing_spaces_survive_row_trimming() {
    let mut painted = TerminalScreen::new(1, 12);
    painted.feed("\x1b[44mab  \x1b[0m");
    let line = &painted.render_styled_lines()[0];
    assert_eq!(line.text, "ab  ");
    assert_eq!(line.spans.len(), 1);
    assert_eq!(line.spans[0].style.bg, AnsiColor::Indexed(4));

    // Reverse video fills the cell with the foreground colour, so its trailing
    // spaces are painted too.
    let mut reversed = TerminalScreen::new(1, 12);
    reversed.feed("\x1b[7mab  \x1b[0m");
    assert_eq!(reversed.render_styled_lines()[0].text, "ab  ");

    // Default blank cells at the end are still trimmed.
    let mut plain = TerminalScreen::new(1, 12);
    plain.feed("ab  ");
    assert_eq!(plain.render_styled_lines()[0].text, "ab");
    assert_eq!(plain.render_lines(), vec!["ab"]);
}

#[test]
fn scrollback_keeps_styles() {
    let mut screen = TerminalScreen::new(1, 10);
    screen.feed("\x1b[44;97mfirst\x1b[0m\r\nsecond");
    let lines = screen.render_styled_lines();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0].text, "first");
    assert_eq!(lines[0].spans.len(), 1);
    assert_eq!(lines[0].spans[0].style.bg, AnsiColor::Indexed(4));
    assert_eq!(lines[0].spans[0].style.fg, AnsiColor::Indexed(15));
    assert_eq!(lines[1].text, "second");
    assert_eq!(lines[1].spans[0].style.bg, AnsiColor::Default);
    assert_eq!(screen.render_lines(), vec!["first", "second"]);
}

#[test]
fn erase_uses_the_current_background_colour() {
    let mut screen = TerminalScreen::new(2, 8);
    screen.feed("\x1b[44mab\x1b[K");
    let line = &screen.render_styled_lines()[0];
    assert_eq!(line.text, "ab      ");
    assert_eq!(line.spans.len(), 1);
    assert_eq!(line.spans[0].style.bg, AnsiColor::Indexed(4));

    let mut cleared = TerminalScreen::new(2, 4);
    cleared.feed("xy\x1b[42m\x1b[2J");
    let lines = cleared.render_styled_lines();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0].text, "    ");
    assert_eq!(lines[1].text, "    ");
    assert_eq!(lines[1].spans[0].style.bg, AnsiColor::Indexed(2));

    let mut erased = TerminalScreen::new(1, 6);
    erased.feed("abcdef\r\x1b[41m\x1b[2C\x1b[K");
    let line = &erased.render_styled_lines()[0];
    assert_eq!(line.text, "ab    ");
    assert_eq!(line.spans.len(), 2);
    assert_eq!(line.spans[0].text, "ab");
    assert_eq!(line.spans[0].style.bg, AnsiColor::Default);
    assert_eq!(line.spans[1].text, "    ");
    assert_eq!(line.spans[1].style.bg, AnsiColor::Indexed(1));
}

#[test]
fn cursor_render_position_counts_scrollback_and_trimmed_tail() {
    let mut screen = TerminalScreen::new(1, 10);
    screen.feed("abc\r\ndef");
    assert_eq!(screen.render_lines(), vec!["abc", "def"]);
    assert_eq!(screen.cursor_render_position(), (1, 3));

    let mut alt = TerminalScreen::new(2, 10);
    alt.feed("main\x1b[?1049hxy");
    assert_eq!(alt.render_lines(), vec!["xy"]);
    assert_eq!(alt.cursor_render_position(), (0, 2));

    let mut padded = TerminalScreen::new(2, 10);
    padded.feed("ab   \x1b[1;3H");
    assert_eq!(padded.render_lines(), vec!["ab"]);
    // Cursor inside the trimmed trailing spaces lands at the end of the text.
    assert_eq!(padded.cursor_render_position(), (0, 2));
}

#[test]
fn key_mapping_matches_terminal_input() {
    assert_eq!(
        input_for_key("enter", None, false, false),
        Some(b"\r".to_vec())
    );
    assert_eq!(
        input_for_key("backspace", None, false, false),
        Some(vec![0x7f])
    );
    assert_eq!(
        input_for_key("tab", None, false, false),
        Some(b"\t".to_vec())
    );
    assert_eq!(
        input_for_key("escape", None, false, false),
        Some(vec![0x1b])
    );
    assert_eq!(
        input_for_key("up", None, false, false),
        Some(b"\x1b[A".to_vec())
    );
    assert_eq!(
        input_for_key("down", None, false, false),
        Some(b"\x1b[B".to_vec())
    );
    assert_eq!(
        input_for_key("delete", None, false, false),
        Some(b"\x1b[3~".to_vec())
    );
    assert_eq!(input_for_key("c", None, true, false), Some(vec![0x03]));
    assert_eq!(input_for_key("C", None, true, false), Some(vec![0x03]));
    assert_eq!(input_for_key("l", None, true, false), Some(vec![0x0c]));
    assert_eq!(
        input_for_key("a", Some("a"), false, false),
        Some(b"a".to_vec())
    );
    assert_eq!(
        input_for_key("a", Some("中"), false, false),
        Some("中".as_bytes().to_vec())
    );
    assert_eq!(
        input_for_key("a", Some("a"), false, true),
        Some(b"\x1ba".to_vec())
    );
    assert_eq!(
        input_for_key("f5", None, false, false),
        Some(b"\x1b[15~".to_vec())
    );
    assert_eq!(input_for_key("f13", None, false, false), None);
}

#[cfg(windows)]
#[test]
fn conpty_runs_a_real_shell() {
    let Some(shell) = detect_shell() else {
        return;
    };
    let base = std::env::temp_dir().join(format!(
        "terminal-rs-live-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&base).unwrap();
    let env: HashMap<String, String> = std::env::vars().collect();
    let env = terminal_env(env, true);
    let mut terminal = Terminal::spawn(&shell.interactive_argv(), &base, &env, 30, 100)
        .expect("ConPTY spawn should succeed");
    assert!(terminal.pid().is_some());
    assert!(terminal.alive());

    let marker = base.join("NGY_MARKER.txt");
    terminal
        .write(b"echo ok > NGY_MARKER.txt\n")
        .expect("write should succeed");
    let mut decoder = Utf8Decoder::new();
    let mut collected = String::new();
    let deadline = Instant::now() + Duration::from_secs(30);
    while Instant::now() < deadline && !marker.exists() {
        if let Some(PtyEvent::Output(bytes)) = terminal.poll_timeout(Duration::from_millis(50)) {
            collected.push_str(&decoder.decode(&bytes));
        }
    }
    assert!(
        marker.exists(),
        "shell should have run the command; shell={} output={collected:?}",
        shell.display
    );
    assert!(marker.exists());

    terminal.resize(40, 120);
    terminal.terminate();
    terminal.close();
    let drain_deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < drain_deadline {
        match terminal.poll_timeout(Duration::from_millis(50)) {
            Some(PtyEvent::Closed) | None => break,
            Some(PtyEvent::Output(bytes)) => collected.push_str(&decoder.decode(&bytes)),
        }
    }
    let _ = std::fs::remove_dir_all(&base);
}

#[cfg(windows)]
#[test]
fn suspended_conpty_waits_for_resume() {
    let Some(shell) = detect_shell() else {
        return;
    };
    let base = std::env::temp_dir().join(format!(
        "terminal-rs-suspended-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&base).unwrap();
    let marker = base.join("NGY_SUSPENDED.txt");
    let env: HashMap<String, String> = std::env::vars().collect();
    let env = terminal_env(env, true);
    let mut terminal = Terminal::spawn_suspended(&shell.interactive_argv(), &base, &env, 30, 100)
        .expect("suspended ConPTY spawn should succeed");
    std::thread::sleep(Duration::from_millis(400));
    assert!(!marker.exists(), "the process ran before resume was called");
    terminal.resume().expect("resume should succeed");
    terminal
        .write(b"echo ok > NGY_SUSPENDED.txt\n")
        .expect("write should succeed");
    let deadline = Instant::now() + Duration::from_secs(15);
    while Instant::now() < deadline && !marker.exists() {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(marker.exists(), "the resumed process did not run");
    terminal.terminate();
    terminal.close();
    let _ = std::fs::remove_dir_all(&base);
}
