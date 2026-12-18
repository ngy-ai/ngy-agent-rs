//! 文件编辑器配置页（ADR-229）：侧栏「系统」分组下按文件类别设置默认
//! 打开方式。选择即写入 `ui.json`，本次运行新打开的文件和下次启动
//! 都使用这里的默认值；已打开的页签保留各自的当前读法。

use std::rc::Rc;

use crate::*;

/// 后缀列宽：`*.{md,markdown}` 这类最长范围在默认字号下也能完整显示。
const FILE_EDITOR_PATTERN_WIDTH: f32 = 220.;
/// 默认编辑器列宽：容纳俄语等较长译文的下拉按钮，同时给文件类型列留出弹性。
const FILE_EDITOR_MODE_WIDTH: f32 = 300.;

impl Shell {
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
            .child(
                div()
                    .w(px(FILE_EDITOR_PATTERN_WIDTH))
                    .flex_shrink_0()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr(lang, "guiFileEditorsSuffix")),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr(lang, "guiFileEditorsKind")),
            )
            .child(
                div()
                    .w(px(FILE_EDITOR_MODE_WIDTH))
                    .flex_shrink_0()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr(lang, "guiFileEditorsDefault")),
            );

        let mut rows = v_flex();
        for family in CodeOpenFamily::ALL {
            let current = code_default_open_mode_for_family(family, &self.open_with_defaults);
            let options: Vec<SelectOption> = family
                .modes()
                .iter()
                .copied()
                .map(|mode| {
                    let target = weak.clone();
                    SelectOption {
                        label: tr(lang, mode.label_key()).to_string(),
                        active: mode == current,
                        pick: Rc::new(move |_, _, cx| {
                            let target = target.clone();
                            let _ = target.update(cx, |this, cx| {
                                this.remember_code_default_open_mode(family, mode, cx);
                            });
                        }),
                    }
                })
                .collect();
            rows = rows.child(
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
                            .child(family.pattern()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .text_sm()
                            .child(tr(lang, family.label_key())),
                    )
                    .child(
                        div()
                            .w(px(FILE_EDITOR_MODE_WIDTH))
                            .flex_shrink_0()
                            .child(dropdown_button(
                                SharedString::from(format!(
                                    "file-editor-default-{}",
                                    family.saved()
                                )),
                                tr(lang, current.label_key()).to_string(),
                                options,
                                Anchor::TopRight,
                            )),
                    ),
            );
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
}
