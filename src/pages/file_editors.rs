//! 文件编辑器配置页（ADR-229 / ADR-233）：侧栏「系统」分组下按文件后缀设置
//! 默认打开方式。内置 HTML / Markdown / SVG 三类固定列出，标题栏右端「添加」
//! 可为其它后缀新增规则；选择即写入 `ui.json`，本次运行新打开的文件和下次
//! 启动都使用这里的默认值，已打开的页签保留各自的当前读法。

use std::rc::Rc;

use crate::*;

/// 添加模态层里的草稿：后缀输入框、文件类型、默认编辑器与校验错误。
pub(crate) struct FileEditorForm {
    pub(crate) suffix_input: Entity<InputState>,
    pub(crate) kind: CodeOpenKind,
    pub(crate) mode: CodeOpenMode,
    pub(crate) error: Option<String>,
}

impl Shell {
    /// 标题行右端的「添加」：打开窗口级模态层（与其它管理页的新建按钮同一位置）。
    pub(crate) fn file_editors_header_actions(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        action_button(theme, tr(self.lang, "guiFileEditorsAdd"), false)
            .id("new-file-editor")
            .click(theme, move |_, window, app| {
                let _ = weak.update(app, |this, cx| {
                    this.open_file_editor_form(window, cx);
                    cx.notify();
                });
            })
            .into_any_element()
    }

    pub(crate) fn file_editors_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let lang = self.lang;
        let weak: WeakEntity<Self> = cx.weak_entity();

        let header = h_flex()
            .flex_shrink_0()
            .px_4()
            .py_2()
            .border_b_1()
            .border_color(theme.border)
            .child(file_editor_header_cell(
                &theme,
                Some(FILE_EDITOR_PATTERN_WIDTH),
                tr(lang, "guiFileEditorsSuffix"),
            ))
            .child(file_editor_header_cell(
                &theme,
                None,
                tr(lang, "guiFileEditorsKind"),
            ))
            .child(file_editor_header_cell(
                &theme,
                Some(FILE_EDITOR_MODE_WIDTH),
                tr(lang, "guiFileEditorsDefault"),
            ))
            .child(file_editor_header_cell(
                &theme,
                Some(FILE_EDITOR_ACTIONS_WIDTH),
                tr(lang, "guiFileEditorsActions"),
            ));

        let mut rows = v_flex();
        for family in CodeOpenFamily::ALL {
            let current = code_default_open_mode_for_family(family, &self.open_with_defaults);
            let pick: Rc<dyn Fn(&mut Shell, CodeOpenMode, &mut Context<Shell>)> =
                Rc::new(move |this, mode, cx| {
                    this.remember_code_default_open_mode(family, mode, cx);
                });
            let options =
                file_editor_mode_options(lang, family.modes(), current, weak.clone(), pick);
            rows = rows.child(file_editor_row(
                &theme,
                lang,
                family.pattern().to_string(),
                family.label_key(),
                SharedString::from(format!("file-editor-default-{}", family.saved())),
                current,
                options,
                None,
            ));
        }
        for (suffix, rule) in &self.open_with_suffixes {
            let current = if rule.kind.modes().contains(&rule.mode) {
                rule.mode
            } else {
                CodeOpenMode::Text
            };
            let suffix_for_pick = suffix.clone();
            let pick: Rc<dyn Fn(&mut Shell, CodeOpenMode, &mut Context<Shell>)> =
                Rc::new(move |this, mode, cx| {
                    this.set_code_open_suffix_mode(&suffix_for_pick, mode, cx);
                });
            let options =
                file_editor_mode_options(lang, rule.kind.modes(), current, weak.clone(), pick);
            rows = rows.child(file_editor_row(
                &theme,
                lang,
                format!("*.{suffix}"),
                rule.kind.label_key(),
                SharedString::from(format!("file-editor-default-{suffix}")),
                current,
                options,
                Some((
                    SharedString::from(format!("remove-file-editor-{suffix}")),
                    weak.clone(),
                    suffix.clone(),
                )),
            ));
        }

        v_flex()
            .id("file-editors-scroll")
            .flex_1()
            .gap_3()
            .overflow_y_scroll()
            .child(table_frame(&theme).child(header).child(rows))
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr(lang, "guiFileEditorsHint")),
            )
            .into_any_element()
    }

    pub(crate) fn open_file_editor_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let lang = self.lang;
        let suffix_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(lang, "guiFileEditorSuffixPlaceholder"))
        });
        self.file_editor_form = Some(FileEditorForm {
            suffix_input,
            kind: CodeOpenKind::Text,
            mode: CodeOpenMode::Text,
            error: None,
        });
    }

    pub(crate) fn cancel_file_editor_form(&mut self) {
        self.file_editor_form = None;
    }

    pub(crate) fn submit_file_editor_form(&mut self, cx: &mut Context<Self>) {
        let Some((raw, kind, mode)) = self.file_editor_form.as_ref().map(|form| {
            (
                form.suffix_input.read(cx).value().to_string(),
                form.kind,
                form.mode,
            )
        }) else {
            return;
        };
        match self.add_code_open_suffix(&raw, kind, mode, cx) {
            Ok(_) => {
                self.file_editor_form = None;
                cx.notify();
            }
            Err(error) => {
                if let Some(form) = &mut self.file_editor_form {
                    form.error = Some(tr(self.lang, error.message_key()).to_string());
                }
                cx.notify();
            }
        }
    }

    /// 添加文件编辑器规则的模态层：遮罩点一下收起，卡片自己 `occlude`。
    pub(crate) fn file_editor_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let lang = self.lang;
        let weak: WeakEntity<Self> = cx.weak_entity();
        let Some(form) = &self.file_editor_form else {
            return div().into_any_element();
        };
        let suffix_input = form.suffix_input.clone();
        let kind = form.kind;
        let mode = form.mode;
        let error = form.error.clone();
        let dismiss_target = weak.clone();
        let cancel_target = weak.clone();
        let submit_target = weak.clone();

        let mut kind_chips = h_flex().flex_wrap().gap_1();
        for option in CodeOpenKind::ALL {
            let selected = option == kind;
            let target = weak.clone();
            kind_chips = kind_chips.child(
                div()
                    .id(SharedString::from(format!(
                        "file-editor-kind-{}",
                        option.saved()
                    )))
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(if selected {
                        theme.primary
                    } else {
                        theme.border
                    })
                    .text_color(if selected {
                        theme.primary
                    } else {
                        theme.muted_foreground
                    })
                    .text_xs()
                    .cursor_pointer()
                    .child(tr(lang, option.label_key()))
                    .click(&theme, move |_, _, app| {
                        let _ = target.update(app, |this, cx| {
                            if let Some(form) = &mut this.file_editor_form {
                                form.kind = option;
                                if !option.modes().contains(&form.mode) {
                                    form.mode = CodeOpenMode::Text;
                                }
                                form.error = None;
                            }
                            cx.notify();
                        });
                    }),
            );
        }

        let pick_mode: Rc<dyn Fn(&mut Shell, CodeOpenMode, &mut Context<Shell>)> =
            Rc::new(move |this, picked, cx| {
                if let Some(form) = &mut this.file_editor_form {
                    if form.kind.modes().contains(&picked) {
                        form.mode = picked;
                        form.error = None;
                        cx.notify();
                    }
                }
            });
        let mode_options =
            file_editor_mode_options(lang, kind.modes(), mode, weak.clone(), pick_mode);

        let caption = |text: &str| {
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(text.to_string())
        };
        let mut card = v_flex()
            .id("file-editor-modal-card")
            .occlude()
            .w(px(FILE_EDITOR_MODAL_WIDTH))
            .gap_3()
            .p_4()
            .rounded_lg()
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .child(div().text_sm().child(tr(lang, "guiFileEditorAddTitle")))
            .child(
                v_flex()
                    .gap_1()
                    .child(caption(tr(lang, "guiFileEditorsSuffix")))
                    .child(Input::new(&suffix_input).cleanable(true)),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(caption(tr(lang, "guiFileEditorsKind")))
                    .child(kind_chips),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(caption(tr(lang, "guiFileEditorsDefault")))
                    .child(dropdown_button(
                        "file-editor-new-mode",
                        tr(lang, mode.label_key()).to_string(),
                        mode_options,
                        Anchor::TopLeft,
                    )),
            );
        if let Some(error) = error {
            card = card.child(div().text_xs().text_color(theme.red).child(error));
        }
        let card = card.child(
            h_flex()
                .gap_2()
                .child(
                    action_button(&theme, tr(lang, "guiFileEditorsAdd"), false)
                        .id("submit-file-editor")
                        .click(&theme, move |_, _, app| {
                            let _ = submit_target.update(app, |this, cx| {
                                this.submit_file_editor_form(cx);
                            });
                        }),
                )
                .child(
                    action_button(&theme, tr(lang, "modelFormCancel"), false)
                        .id("cancel-file-editor")
                        .click(&theme, move |_, _, app| {
                            let _ = cancel_target.update(app, |this, cx| {
                                this.cancel_file_editor_form();
                                cx.notify();
                            });
                        }),
                ),
        );
        div()
            .id("file-editor-modal")
            .absolute()
            .inset_0()
            .occlude()
            .child(
                div()
                    .id("file-editor-modal-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(theme.overlay)
                    .on_any_mouse_down(move |_, _, app| {
                        let _ = dismiss_target.update(app, |this, cx| {
                            this.cancel_file_editor_form();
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
                    .child(card),
            )
            .into_any_element()
    }
}

fn file_editor_header_cell(theme: &Theme, width: Option<f32>, label: &str) -> Div {
    let mut cell = div()
        .text_xs()
        .text_color(theme.muted_foreground)
        .child(label.to_string());
    match width {
        Some(width) => cell = cell.w(px(width)).flex_shrink_0(),
        None => cell = cell.flex_1().min_w(px(0.)),
    }
    cell
}

fn file_editor_mode_options(
    lang: Lang,
    modes: &'static [CodeOpenMode],
    current: CodeOpenMode,
    weak: WeakEntity<Shell>,
    pick: Rc<dyn Fn(&mut Shell, CodeOpenMode, &mut Context<Shell>)>,
) -> Vec<SelectOption> {
    modes
        .iter()
        .copied()
        .map(|mode| {
            let target = weak.clone();
            let pick = pick.clone();
            SelectOption {
                label: tr(lang, mode.label_key()).to_string(),
                active: mode == current,
                pick: Rc::new(move |_, _, cx| {
                    let target = target.clone();
                    let pick = pick.clone();
                    let _ = target.update(cx, |this, cx| {
                        pick(this, mode, cx);
                    });
                }),
            }
        })
        .collect()
}

fn file_editor_row(
    theme: &Theme,
    lang: Lang,
    pattern: String,
    kind_label_key: &'static str,
    dropdown_id: SharedString,
    current: CodeOpenMode,
    options: Vec<SelectOption>,
    remove: Option<(SharedString, WeakEntity<Shell>, String)>,
) -> AnyElement {
    let mut actions = h_flex()
        .w(px(FILE_EDITOR_ACTIONS_WIDTH))
        .flex_shrink_0()
        .justify_end();
    if let Some((id, target, suffix)) = remove {
        actions = actions.child(
            div()
                .id(id)
                .px_2()
                .py_1()
                .rounded_md()
                .border_1()
                .border_color(theme.border)
                .text_xs()
                .text_color(theme.muted_foreground)
                .cursor_pointer()
                .child(tr(lang, "permissionRulesRemove"))
                .click(theme, move |_, _, app| {
                    let _ = target.update(app, |this, cx| {
                        this.remove_code_open_suffix(&suffix, cx);
                    });
                }),
        );
    }
    h_flex()
        .items_center()
        .px_4()
        .py_3()
        .border_b_1()
        .border_color(theme.border)
        .child(
            div()
                .w(px(FILE_EDITOR_PATTERN_WIDTH))
                .flex_shrink_0()
                .text_sm()
                .font_family(theme.mono_font_family.clone())
                .child(pattern),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .text_sm()
                .child(tr(lang, kind_label_key)),
        )
        .child(
            div()
                .w(px(FILE_EDITOR_MODE_WIDTH))
                .flex_shrink_0()
                .child(dropdown_button(
                    dropdown_id,
                    tr(lang, current.label_key()).to_string(),
                    options,
                    Anchor::TopRight,
                )),
        )
        .child(actions)
        .into_any_element()
}
