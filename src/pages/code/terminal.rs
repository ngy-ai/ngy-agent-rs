//! 终端面板：在工作区根目录起一个真实交互 shell（ConPTY），后台线程把输出
//! 喂给 VT 屏幕；面板按行绘制，键盘输入经 `terminal_rs::input_for_key` 写回。

use std::time::Duration;

use crate::pages::code::{CODE_TERMINAL_COLS, CODE_TERMINAL_HEIGHT, CODE_TERMINAL_ROWS};
use gpui_kit::assets::IconName;

use crate::*;

impl Shell {
    pub(crate) fn toggle_code_terminal(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
            session.screen = terminal_rs::TerminalScreen::new(CODE_TERMINAL_ROWS, CODE_TERMINAL_COLS);
            session.lines = 0;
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
            .child(div().flex_1())
            .child(
                Button::new("code-terminal-clear")
                    .ghost()
                    .compact()
                    .icon(IconName::Trash)
                    .tooltip(tr(lang, "codeTerminalClear"))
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
        let body = if let Some(error) = &self.code.terminal_error {
            v_flex()
                .p_2()
                .child(div().text_xs().text_color(theme.red).child(error.clone()))
                .into_any_element()
        } else if let Some(session) = &self.code.terminal {
            let mut lines = v_flex().gap(px(0.)).px_2().py_1();
            for line in session.screen.render_lines() {
                let text = if line.is_empty() {
                    " ".to_string()
                } else {
                    line
                };
                lines = lines.child(
                    div()
                        .text_xs()
                        .text_color(theme.foreground)
                        .whitespace_nowrap()
                        .child(text),
                );
            }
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
                host = host.track_focus(&handle).click(theme, move |_, window, app| {
                    window.focus(&click_handle, app);
                });
            }
            host.into_any_element()
        } else {
            v_flex()
                .p_2()
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(tr(lang, "codeTerminalStarting")),
                )
                .into_any_element()
        };
        v_flex()
            .w_full()
            .min_h(px(0.))
            .bg(theme.background)
            .when(self.code.open, |pane| {
                pane.h(px(CODE_TERMINAL_HEIGHT)).flex_shrink_0()
            })
            .when(!self.code.open, |pane| pane.flex_1().h_full())
            .child(header)
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.))
                    .w_full()
                    .flex()
                    .child(body),
            )
            .into_any_element()
    }
}
