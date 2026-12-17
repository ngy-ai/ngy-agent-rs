//! 打开工作区之外的文件（ADR-181）：确认层、记住决定与按绝对路径读写。
//!
//! 工作区内的路径照旧只能经 `code_rs::resolve_in_workspace` 进入沙箱；唯一的
//! 例外来自系统拖放：Windows 给的 `CF_HDROP` 是绝对路径，文件落在工作区外时
//! 照 VS Code 的「不受信任的文件」先弹确认层，点「打开」才把绝对路径（正斜
//! 杠）记成页签路径。勾选「记住我对所有工作区的决定」后写进 `ui.json`，之后
//! 同一份偏好下再拖入工作区外文件就直接打开，不再逐次询问。
//!
//! 受限模式没有对应物：这个窗口没有工作区信任模型，画一枚没有执行器的「在受
//! 限模式中打开」只会让人点到一个空按钮，所以确认层只有取消 / 打开两枚。

use gpui_kit::assets::IconName;

use crate::*;

/// 等待确认的工作区外文件（正斜杠绝对路径，来自 `code_rs::absolute_code_path`）
/// 与「记住」复选框此刻是否勾着。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CodeOutsidePrompt {
    pub(crate) paths: Vec<String>,
    pub(crate) remember: bool,
}

const CODE_OUTSIDE_WIDTH: f32 = 460.;

/// 页签路径是工作区外的绝对路径；工作区内的相对路径一律回答 false。
pub(crate) fn code_path_is_outside(path: &str) -> bool {
    code_rs::is_absolute_code_path(path)
}

/// 切换工作区时保留旧页签的路径写法：旧工作区里的相对路径转成绝对路径，
/// 从此走 ADR-181 的工作区外页签分支；本来就是绝对路径的页签原样留下。
/// 不转的话，切走后保存会按新根拼出同名路径，写进另一个工作区。
pub(crate) fn code_tab_path_after_workspace_change(root: &Path, path: &str) -> String {
    if code_path_is_outside(path) {
        return path.to_string();
    }
    code_rs::absolute_code_path(&root.join(path)).unwrap_or_else(|| path.to_string())
}

/// 页签与要打开的文件是不是同一份：相对路径按当前根拼，绝对路径直接用，
/// 两边都过 `resolve_path`。切过工作区留下的绝对页签不会与同名的新文件混淆。
pub(crate) fn code_tab_matches_path(root: &Path, tab_path: &str, path: &str) -> bool {
    if tab_path == path {
        return true;
    }
    let resolve = |candidate: &str| {
        if code_path_is_outside(candidate) {
            code_rs::paths::resolve_path(Path::new(candidate))
        } else {
            code_rs::paths::resolve_path(&root.join(candidate))
        }
    };
    resolve(tab_path) == resolve(path)
}

/// 下面五个小函数按页签路径选沙箱内 / 工作区外那一份实现：工作区内外只差这
/// 一处分支，页面里其余调用点不用各自记住 `if`。
pub(crate) fn code_stat(
    root: &Path,
    path: &str,
) -> Result<code_rs::CodeFileStat, code_rs::CodeError> {
    if code_path_is_outside(path) {
        code_rs::stat_absolute_file(path)
    } else {
        code_rs::stat_file(root, path)
    }
}

pub(crate) fn code_read(root: &Path, path: &str) -> Result<code_rs::CodeFile, code_rs::CodeError> {
    if code_path_is_outside(path) {
        code_rs::read_absolute_file(path)
    } else {
        code_rs::read_file(root, path)
    }
}

pub(crate) fn code_write(
    root: &Path,
    path: &str,
    content: &str,
) -> Result<code_rs::CodeFileWrite, code_rs::CodeError> {
    if code_path_is_outside(path) {
        code_rs::write_absolute_file(path, content)
    } else {
        code_rs::write_file(root, path, content)
    }
}

pub(crate) fn code_open_default(root: &Path, path: &str) -> Result<(), code_rs::CodeError> {
    if code_path_is_outside(path) {
        code_rs::open_absolute_in_default_app(path)
    } else {
        code_rs::open_in_default_app(root, path)
    }
}

pub(crate) fn code_reveal(root: &Path, path: &str) -> Result<(), code_rs::CodeError> {
    if code_path_is_outside(path) {
        code_rs::reveal_absolute_in_file_manager(path)
    } else {
        code_rs::reveal_in_file_manager(root, path)
    }
}

impl Shell {
    /// 工作区外文件进入页签前的唯一入口（ADR-181）：已经记住允许就直接开，
    /// 否则挂确认层、用户点「打开」之前什么也不读。
    pub(crate) fn request_open_outside_files(
        &mut self,
        paths: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if paths.is_empty() {
            return;
        }
        if self.open_outside {
            eprintln!("[code] outside open remembered ({} files)", paths.len());
            self.open_confirmed_outside_files(&paths, window, cx);
            return;
        }
        eprintln!("[code] outside open asks first ({} files)", paths.len());
        self.code.outside_prompt = Some(CodeOutsidePrompt {
            paths,
            remember: false,
        });
        self.code.file_error = None;
        cx.notify();
    }

    /// 确认层的复选框：切换「记住我对所有工作区的决定」。
    pub(crate) fn toggle_code_outside_remember(&mut self, cx: &mut Context<Self>) {
        if let Some(prompt) = self.code.outside_prompt.as_mut() {
            prompt.remember = !prompt.remember;
            cx.notify();
        }
    }

    /// 确认层的「打开」：勾了记住就写 `ui.json`，再把待确认的文件逐个打开。
    pub(crate) fn confirm_code_outside_prompt(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(prompt) = self.code.outside_prompt.take() else {
            return;
        };
        if prompt.remember && !self.open_outside {
            self.open_outside = true;
            save_ui_prefs(&self.ui_prefs());
        }
        eprintln!(
            "[code] outside open confirmed ({} files, remembered={})",
            prompt.paths.len(),
            prompt.remember
        );
        self.open_confirmed_outside_files(&prompt.paths, window, cx);
        cx.notify();
    }

    /// 确认层的「取消」与点遮罩：丢掉待确认列表，不打开、也不记任何决定。
    pub(crate) fn dismiss_code_outside_prompt(&mut self, cx: &mut Context<Self>) {
        if let Some(prompt) = self.code.outside_prompt.take() {
            eprintln!(
                "[code] outside open cancelled ({} files)",
                prompt.paths.len()
            );
            cx.notify();
        }
    }

    fn open_confirmed_outside_files(
        &mut self,
        paths: &[String],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.code.file_error = None;
        for path in paths {
            eprintln!("[code] open outside {path}");
            self.open_code_file(path, window, cx);
        }
        cx.notify();
    }

    pub(crate) fn code_outside_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let lang = self.lang;
        let Some(prompt) = &self.code.outside_prompt else {
            return div().into_any_element();
        };
        let paths = prompt.paths.clone();
        let remember = prompt.remember;
        let weak = cx.weak_entity();
        let dismiss_target = weak.clone();
        let cancel_target = weak.clone();
        let checkbox_target = weak.clone();
        let remember_target = weak.clone();
        let confirm_target = weak;
        let mut list = v_flex()
            .id("code-outside-file-list")
            .w_full()
            .max_h(px(140.))
            .overflow_y_scroll()
            .gap_1()
            .p_2()
            .rounded_md()
            .bg(theme.muted);
        for path in &paths {
            list = list.child(
                div()
                    .min_w(px(0.))
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_xs()
                    .child(path.clone()),
            );
        }
        let card = v_flex()
            .id("code-outside-card")
            .occlude()
            .w(px(CODE_OUTSIDE_WIDTH))
            .gap_3()
            .p_4()
            .rounded_lg()
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(
                        Icon::new(IconName::Info)
                            .size(px(18.))
                            .text_color(theme.primary),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(tr(lang, "codeOutsideTitle")),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr(lang, "codeOutsideMessage")),
            )
            .child(list)
            .child(
                h_flex()
                    .id("code-outside-remember-row")
                    .items_center()
                    .gap_2()
                    .rounded_md()
                    .px_1()
                    .py_1()
                    .child(
                        Checkbox::new("code-outside-remember")
                            .checked(remember)
                            .cursor_pointer()
                            .on_click(move |_, _, app| {
                                app.stop_propagation();
                                let target = checkbox_target.clone();
                                let _ = target.update(app, |this, cx| {
                                    this.toggle_code_outside_remember(cx);
                                });
                            }),
                    )
                    .child(div().text_xs().child(tr(lang, "codeOutsideRemember")))
                    .click(theme, move |_, _, app| {
                        let target = remember_target.clone();
                        let _ = target.update(app, |this, cx| {
                            this.toggle_code_outside_remember(cx);
                        });
                    }),
            )
            .child(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(
                        action_button(theme, tr(lang, "modelFormCancel"), false)
                            .id("code-outside-cancel")
                            .click(theme, move |_, _, app| {
                                let target = cancel_target.clone();
                                let _ = target.update(app, |this, cx| {
                                    this.dismiss_code_outside_prompt(cx);
                                });
                            }),
                    )
                    .child(
                        action_button(theme, tr(lang, "codeOutsideOpen"), false)
                            .id("code-outside-open")
                            .click(theme, move |_, window, app| {
                                let target = confirm_target.clone();
                                let _ = target.update(app, |this, cx| {
                                    this.confirm_code_outside_prompt(window, cx);
                                });
                            }),
                    ),
            );
        div()
            .id("code-outside-modal")
            .absolute()
            .inset_0()
            .occlude()
            .child(
                div()
                    .id("code-outside-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(theme.overlay)
                    .on_any_mouse_down(move |_, _, app| {
                        let target = dismiss_target.clone();
                        let _ = target.update(app, |this, cx| {
                            this.dismiss_code_outside_prompt(cx);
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
                    .child(card),
            )
            .into_any_element()
    }
}
