//! 终端面板：在工作区根目录起一个真实交互 shell（ConPTY），后台线程把输出
//! 喂给 VT 屏幕；面板按行绘制，键盘输入经 `terminal_rs::input_for_key` 写回。

use std::ops::Range;
use std::time::Duration;

use crate::pages::code::{CODE_TERMINAL_COLS, CODE_TERMINAL_HEIGHT, CODE_TERMINAL_ROWS};
use gpui_kit::assets::IconName;
use gpui_kit::base::SelectableText;
use gpui_kit::{FontStyle, HighlightStyle, Hsla, UnderlineStyle, rgb};

use crate::*;

impl Shell {
    pub(crate) fn toggle_code_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.code.terminal_open = !self.code.terminal_open;
        if self.code.terminal_open {
            if self.code.terminal.is_none() {
                self.start_code_terminal(cx);
            }
            if let Some(focus) = self.code.terminal_focus.clone() {
                window.focus(&focus, cx);
            }
        }
        cx.notify();
    }

    pub(crate) fn start_code_terminal(&mut self, cx: &mut Context<Self>) {
        self.code.terminal_generation += 1;
        let generation = self.code.terminal_generation;
        if let Some(session) = self.code.terminal.as_mut() {
            session.terminal.close();
        }
        self.code.terminal = None;
        self.code.terminal_error = None;
        let Some(root) = self.code.root.clone() else {
            return;
        };
        let Some(shell) = terminal_rs::detect_shell() else {
            eprintln!("[code] terminal unavailable: no shell found");
            self.code.terminal_error = Some(tr(self.lang, "codeTerminalFailed").to_string());
            cx.notify();
            return;
        };
        let argv = shell.interactive_argv();
        let env = terminal_rs::terminal_env(std::env::vars().collect(), cfg!(windows));
        match terminal_rs::Terminal::spawn(
            &argv,
            &root,
            &env,
            CODE_TERMINAL_ROWS as u16,
            CODE_TERMINAL_COLS as u16,
        ) {
            Ok(terminal) => {
                eprintln!(
                    "[code] terminal spawn {} cwd={}",
                    shell.display,
                    root.display()
                );
                self.code.terminal = Some(CodeTerminalSession {
                    terminal,
                    screen: terminal_rs::TerminalScreen::new(
                        CODE_TERMINAL_ROWS,
                        CODE_TERMINAL_COLS,
                    ),
                    decoder: terminal_rs::Utf8Decoder::new(),
                    shell: shell.display.clone(),
                    alive: true,
                    exit_code: None,
                    scroll: ScrollHandle::default(),
                    lines: 0,
                });
                self.spawn_code_terminal_poll(cx, generation);
            }
            Err(error) => {
                eprintln!("[code] terminal spawn failed: {}", error.message);
                self.code.terminal_error = Some(format!(
                    "{}: {}",
                    tr(self.lang, "codeTerminalFailed"),
                    error.message
                ));
            }
        }
        cx.notify();
    }

    fn spawn_code_terminal_poll(&mut self, cx: &mut Context<Self>, generation: u64) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(40))
                    .await;
                let mut running = false;
                if let Some(shell) = this.upgrade() {
                    shell.update(cx, |this, cx| {
                        if this.code.root.is_none() || this.code.terminal_generation != generation {
                            return;
                        }
                        if this.pump_code_terminal() {
                            cx.notify();
                        }
                        running = this
                            .code
                            .terminal
                            .as_ref()
                            .is_some_and(|session| session.alive);
                    });
                }
                if !running {
                    break;
                }
            }
        })
        .detach();
    }

    /// 把终端队列里的事件全部消费掉，更新 VT 屏幕；有变化返回 `true`。
    pub(crate) fn pump_code_terminal(&mut self) -> bool {
        let Some(session) = self.code.terminal.as_mut() else {
            return false;
        };
        let mut changed = false;
        loop {
            match session.terminal.poll() {
                Some(terminal_rs::PtyEvent::Output(bytes)) => {
                    let text = session.decoder.decode(&bytes);
                    if !text.is_empty() {
                        session.screen.feed(&text);
                        changed = true;
                    }
                }
                Some(terminal_rs::PtyEvent::Closed) => {
                    let tail = session.decoder.finish();
                    if !tail.is_empty() {
                        session.screen.feed(&tail);
                    }
                    session.alive = false;
                    session.exit_code = session.terminal.exit_code();
                    eprintln!("[code] terminal closed exit={:?}", session.exit_code);
                    changed = true;
                    break;
                }
                None => break,
            }
        }
        if changed {
            let lines = session.screen.render_lines().len();
            if lines != session.lines {
                session.lines = lines;
                session.scroll.scroll_to_bottom();
            }
        }
        changed
    }

    pub(crate) fn code_terminal_press(
        &mut self,
        key: &str,
        key_char: Option<&str>,
        ctrl: bool,
        alt: bool,
    ) -> bool {
        let Some(bytes) = terminal_rs::input_for_key(key, key_char, ctrl, alt) else {
            return false;
        };
        let Some(session) = self.code.terminal.as_mut() else {
            return false;
        };
        if !session.alive {
            return false;
        }
        match session.terminal.write(&bytes) {
            Ok(()) => true,
            Err(error) => {
                eprintln!("[code] terminal write failed: {}", error.message);
                self.code.terminal_error = Some(error.message);
                false
            }
        }
    }

    pub(crate) fn code_terminal_clear(&mut self, cx: &mut Context<Self>) {
        if let Some(session) = self.code.terminal.as_mut() {
            session.screen.clear_keeping_cursor_line();
            session.lines = session.screen.render_lines().len();
            session.scroll.set_offset(gpui_kit::point(px(0.), px(0.)));
        }
        cx.notify();
    }

    pub(crate) fn code_terminal_pane(&self, cx: &mut Context<Self>, theme: &Theme) -> AnyElement {
        let lang = self.lang;
        let weak = cx.weak_entity();
        let clear_target = weak.clone();
        let restart_target = weak.clone();
        let hide_target = weak.clone();
        let title = self
            .code
            .terminal
            .as_ref()
            .map(|session| session.shell.clone())
            .unwrap_or_default();
        // 源 `CodeTerminal` 头部状态：启动中 / 已退出 / 启动失败；活着时不显示。
        let status = if self.code.terminal_error.is_some() {
            Some((tr(lang, "codeTerminalFailed"), theme.red))
        } else if let Some(session) = &self.code.terminal {
            (!session.alive).then(|| (tr(lang, "codeTerminalClosed"), theme.yellow))
        } else {
            Some((tr(lang, "codeTerminalStarting"), theme.muted_foreground))
        };
        let header = h_flex()
            .items_center()
            .gap_2()
            .px_2()
            .py_1()
            .flex_shrink_0()
            .border_t_1()
            .border_color(theme.border)
            .child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr(lang, "codeViewTerminal")),
            )
            .when(!title.is_empty(), |el| {
                el.child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .whitespace_nowrap()
                        .child(title),
                )
            })
            .when_some(status, |el, (text, color)| {
                el.child(
                    h_flex()
                        .items_center()
                        .gap_1()
                        .text_xs()
                        .text_color(color)
                        .child(div().size(px(6.)).rounded_full().bg(color))
                        .child(text),
                )
            })
            .child(div().flex_1())
            .child(
                Button::new("code-terminal-clear")
                    .ghost()
                    .compact()
                    .icon(IconName::Trash)
                    .tooltip(tr(lang, "codeTerminalClear"))
                    .accessibility_label(tr(lang, "codeTerminalClear"))
                    .on_click(move |_, _, cx| {
                        let target = clear_target.clone();
                        let _ = target.update(cx, |this, cx| {
                            this.code_terminal_clear(cx);
                        });
                    }),
            )
            .child(
                Button::new("code-terminal-restart")
                    .ghost()
                    .compact()
                    .icon(IconName::RefreshCw)
                    .tooltip(tr(lang, "codeTerminalRestart"))
                    .accessibility_label(tr(lang, "codeTerminalRestart"))
                    .on_click(move |_, _, cx| {
                        let target = restart_target.clone();
                        let _ = target.update(cx, |this, cx| {
                            this.start_code_terminal(cx);
                        });
                    }),
            )
            .child(
                Button::new("code-terminal-hide")
                    .ghost()
                    .compact()
                    .icon(IconName::X)
                    .tooltip(tr(lang, "codeTerminalHide"))
                    .accessibility_label(tr(lang, "codeTerminalHide"))
                    .on_click(move |_, _, cx| {
                        let target = hide_target.clone();
                        let _ = target.update(cx, |this, cx| {
                            if this.code.open {
                                this.code.terminal_open = false;
                            } else {
                                this.workbench.right_panel = None;
                            }
                            cx.notify();
                        });
                    }),
            );
        let mut body = v_flex().flex_1().min_h(px(0.)).w_full();
        if let Some(error) = &self.code.terminal_error {
            body = body.child(
                div()
                    .px_2()
                    .py_1()
                    .flex_shrink_0()
                    .text_xs()
                    .text_color(theme.red)
                    .child(error.clone()),
            );
        }
        if let Some(session) = &self.code.terminal {
            let display = terminal_display(&session.screen, session.alive, theme);
            let mut lines = v_flex().px_2().py_1().whitespace_nowrap().child(
                SelectableText::new("code-terminal-text", display.text)
                    .highlights(display.highlights),
            );
            if !session.alive {
                lines = lines.child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(tr(lang, "codeTerminalClosed")),
                );
            }
            let mut host = div()
                .id("code-terminal-grid")
                .flex_1()
                .min_h(px(0.))
                .w_full()
                .overflow_y_scroll()
                .track_scroll(&session.scroll)
                .font_family(theme.mono_font_family.clone())
                .text_xs()
                .text_color(theme.foreground)
                .child(lines)
                .on_key_down({
                    let key_target = weak;
                    move |event, _, app| {
                        let key = event.keystroke.key.clone();
                        let key_char = event.keystroke.key_char.clone();
                        let ctrl = event.keystroke.modifiers.control;
                        let alt = event.keystroke.modifiers.alt;
                        let target = key_target.clone();
                        let _ = target.update(app, |this, cx| {
                            if this.code_terminal_press(&key, key_char.as_deref(), ctrl, alt) {
                                cx.notify();
                            }
                        });
                    }
                });
            if let Some(focus) = &self.code.terminal_focus {
                let handle = focus.clone();
                let click_handle = handle.clone();
                host = host
                    .track_focus(&handle)
                    .click(theme, move |_, window, app| {
                        window.focus(&click_handle, app);
                    });
            }
            body = body.child(host);
        } else if self.code.terminal_error.is_none() {
            body = body.child(
                v_flex().p_2().child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(tr(lang, "codeTerminalStarting")),
                ),
            );
        }
        v_flex()
            .w_full()
            .min_h(px(0.))
            .bg(theme.background)
            .when(self.code.open, |pane| {
                pane.h(px(CODE_TERMINAL_HEIGHT)).flex_shrink_0()
            })
            .when(!self.code.open, |pane| pane.flex_1().h_full())
            .child(header)
            .child(body)
            .into_any_element()
    }
}

/// The text the terminal draws plus the byte ranges that need styling and the
/// block cursor cell. Kept free of gpui elements so tests can drive it with a
/// real [`terminal_rs::TerminalScreen`].
pub(crate) struct TerminalDisplay {
    pub(crate) text: String,
    pub(crate) highlights: Vec<(Range<usize>, HighlightStyle)>,
}

pub(crate) fn terminal_display(
    screen: &terminal_rs::TerminalScreen,
    alive: bool,
    theme: &Theme,
) -> TerminalDisplay {
    let lines = screen.render_styled_lines();
    let cursor = (alive && screen.cursor_visible()).then(|| screen.cursor_render_position());
    let cursor_highlight = HighlightStyle {
        color: Some(theme.background),
        background_color: Some(theme.foreground),
        ..Default::default()
    };
    let mut text = String::new();
    let mut highlights: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
    for (line_index, line) in lines.iter().enumerate() {
        if line_index > 0 {
            text.push('\n');
        }
        let line_start = text.len();
        let mut line_text = line.text.clone();
        let mut cursor_range: Option<Range<usize>> = None;
        if let Some((cursor_line, cursor_char)) = cursor
            && cursor_line == line_index
        {
            let char_count = line_text.chars().count();
            let start = if cursor_char >= char_count {
                let start = line_text.len();
                line_text.push(' ');
                start
            } else {
                line_text
                    .char_indices()
                    .nth(cursor_char)
                    .map(|(index, _)| index)
                    .unwrap_or(line_text.len())
            };
            let end = line_text[start..]
                .chars()
                .next()
                .map(|ch| start + ch.len_utf8())
                .unwrap_or(start);
            cursor_range = Some(start..end);
        }
        let mut offset = 0usize;
        for span in &line.spans {
            let start = offset;
            let end = start + span.text.len();
            offset = end;
            let base = style_highlight(span.style, theme);
            match cursor_range.as_ref() {
                Some(cursor) if cursor.start >= start && cursor.end <= end => {
                    if start < cursor.start {
                        highlights.push((line_start + start..line_start + cursor.start, base));
                    }
                    highlights.push((
                        line_start + cursor.start..line_start + cursor.end,
                        cursor_highlight,
                    ));
                    if cursor.end < end {
                        highlights.push((line_start + cursor.end..line_start + end, base));
                    }
                }
                _ => highlights.push((line_start + start..line_start + end, base)),
            }
        }
        if let Some(cursor) = cursor_range.as_ref()
            && cursor.start >= offset
        {
            highlights.push((
                line_start + cursor.start..line_start + cursor.end,
                cursor_highlight,
            ));
        }
        text.push_str(&line_text);
    }
    if text.is_empty() {
        text.push(' ');
    }
    TerminalDisplay { text, highlights }
}

fn style_highlight(style: terminal_rs::CellStyle, theme: &Theme) -> HighlightStyle {
    let fg = ansi_color(style.fg, theme);
    let bg = match style.bg {
        terminal_rs::AnsiColor::Default => None,
        color => Some(ansi_color(color, theme)),
    };
    let (foreground, background) = if style.reverse {
        (bg.unwrap_or(theme.background), Some(fg))
    } else {
        let color = if style.dim { fg.opacity(0.55) } else { fg };
        (color, bg)
    };
    HighlightStyle {
        color: Some(foreground),
        font_weight: style.bold.then_some(FontWeight::BOLD),
        font_style: style.italic.then_some(FontStyle::Italic),
        background_color: background,
        underline: style.underline.then(|| UnderlineStyle {
            thickness: px(1.),
            color: Some(foreground),
            wavy: false,
        }),
        strikethrough: None,
        fade_out: None,
    }
}

fn ansi_color(color: terminal_rs::AnsiColor, theme: &Theme) -> Hsla {
    use terminal_rs::AnsiColor;
    match color {
        AnsiColor::Default => theme.foreground,
        AnsiColor::Indexed(index) => indexed_color(index, theme),
        AnsiColor::Rgb(red, green, blue) => Hsla::from(rgb(((red as u32) << 16)
            | ((green as u32) << 8)
            | blue as u32)),
    }
}

fn indexed_color(index: u8, theme: &Theme) -> Hsla {
    match index {
        0 => theme.muted_foreground.opacity(0.7),
        1 => theme.red.opacity(0.85),
        2 => theme.green.opacity(0.85),
        3 => theme.yellow.opacity(0.85),
        4 => theme.blue.opacity(0.85),
        5 => theme.magenta.opacity(0.85),
        6 => theme.cyan.opacity(0.85),
        7 => theme.foreground.opacity(0.85),
        8 => theme.muted_foreground,
        9 => theme.red,
        10 => theme.green,
        11 => theme.yellow,
        12 => theme.blue,
        13 => theme.magenta,
        14 => theme.cyan,
        15 => theme.foreground,
        16..=231 => {
            let value = index as u32 - 16;
            let red = xterm_level(value / 36);
            let green = xterm_level((value % 36) / 6);
            let blue = xterm_level(value % 6);
            Hsla::from(rgb((red << 16) | (green << 8) | blue))
        }
        232..=255 => {
            let level = 8 + (index as u32 - 232) * 10;
            Hsla::from(rgb((level << 16) | (level << 8) | level))
        }
    }
}

fn xterm_level(value: u32) -> u32 {
    if value == 0 { 0 } else { 55 + value * 40 }
}
