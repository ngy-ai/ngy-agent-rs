//! 外观与语言页（ADR-127/128）：侧栏「系统」分组下的一个 Tab，右栏用面板摊开
//! 全部选项，点选即应用并写入 `ui.json`。

use gpui_kit::assets::IconName;

use crate::*;

/// 每个选项面板的宽度：977 的内容宽里三枚一排（3×280 + 2×12 = 864）。
pub(crate) const APPEARANCE_OPTION_WIDTH: f32 = 280.;
/// 带说明文字的语言面板统一高度，避免说明折行数不同导致面板高矮不一。
const APPEARANCE_OPTION_HEIGHT: f32 = 100.;

impl Shell {
    pub(crate) fn appearance_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let lang = self.lang;
        let weak: WeakEntity<Self> = cx.weak_entity();
        let choice = self.theme_choice;

        let mut appearance_options = h_flex().flex_wrap().gap_3();
        for option in [ThemeChoice::System, ThemeChoice::Light, ThemeChoice::Dark] {
            let target = weak.clone();
            appearance_options = appearance_options.child(option_panel(
                &theme,
                SharedString::from(format!("appearance-theme-{}", option.saved())),
                option.label(lang).to_string(),
                None,
                option == choice,
                move |_, window, cx| {
                    let _ = target.update(cx, |this, cx| {
                        this.theme_choice = option;
                        apply_appearance(option, window, cx);
                        save_ui_prefs(&this.ui_prefs());
                        cx.notify();
                    });
                },
            ));
        }

        let mut language_options = h_flex().flex_wrap().gap_3();
        for option in i18n::LOCALES {
            let target = weak.clone();
            language_options = language_options.child(option_panel(
                &theme,
                SharedString::from(format!("appearance-lang-{}", option.code())),
                option.native().to_string(),
                Some(option.other_language_notes()),
                option == lang,
                move |_, _, cx| {
                    let _ = target.update(cx, |this, cx| {
                        if this.lang == option {
                            return;
                        }
                        this.lang = option;
                        save_ui_prefs(&this.ui_prefs());
                        this.maybe_auto_translate_reasoning(cx);
                        cx.notify();
                    });
                },
            ));
        }

        // 更新（ADR-330）：窗口自己的偏好，和外观 / 语言一样落 `ui.json`。
        let mut update_options = h_flex().flex_wrap().gap_3();
        for auto in [true, false] {
            let target = weak.clone();
            update_options = update_options.child(option_panel(
                &theme,
                SharedString::from(if auto {
                    "appearance-update-auto"
                } else {
                    "appearance-update-manual"
                }),
                tr(
                    lang,
                    if auto {
                        "guiUpdateAutoCheck"
                    } else {
                        "guiUpdateManualCheck"
                    },
                )
                .to_string(),
                Some(
                    tr(
                        lang,
                        if auto {
                            "guiUpdateAutoCheckHint"
                        } else {
                            "guiUpdateManualCheckHint"
                        },
                    )
                    .to_string(),
                ),
                self.update_check == auto,
                move |_, _, cx| {
                    let _ = target.update(cx, |this, cx| {
                        if this.update_check == auto {
                            return;
                        }
                        this.update_check = auto;
                        save_ui_prefs(&this.ui_prefs());
                        cx.notify();
                    });
                },
            ));
        }

        v_flex()
            .id("appearance-scroll")
            .flex_1()
            .min_w(px(0.))
            .gap_3()
            .overflow_y_scroll()
            .child(section_heading(&theme, tr(lang, "guiAppearance")))
            .child(appearance_options)
            .child(section_heading(&theme, tr(lang, "languageLabel")))
            .child(language_options)
            .child(section_heading(&theme, tr(lang, "guiUpdateSection")))
            .child(update_options)
            .into_any_element()
    }
}

fn section_heading(theme: &Theme, label: &'static str) -> Div {
    div()
        .pt_2()
        .text_base()
        .text_color(theme.foreground)
        .child(label)
}

fn option_panel(
    theme: &Theme,
    id: SharedString,
    label: String,
    detail: Option<String>,
    selected: bool,
    pick: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let fixed_height = detail.is_some();
    let mut body = v_flex().flex_1().min_w(px(0.)).gap_1().child(
        div()
            .min_w(px(0.))
            .when(selected, |this| this.font_weight(FontWeight::SEMIBOLD))
            .child(label),
    );
    if let Some(detail) = detail {
        body = body.child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(detail),
        );
    }
    let mut panel = h_flex()
        .id(id)
        .w(px(APPEARANCE_OPTION_WIDTH))
        .when(fixed_height, |this| this.h(px(APPEARANCE_OPTION_HEIGHT)))
        .items_center()
        .justify_between()
        .gap_2()
        .px_4()
        .py_3()
        .rounded_lg()
        .border_1()
        .border_color(if selected {
            theme.primary
        } else {
            theme.border
        })
        .text_sm()
        .child(body)
        .click(theme, pick);
    if selected {
        panel = panel.bg(theme.accent).child(
            Icon::new(IconName::Check)
                .size(px(16.))
                .text_color(theme.primary),
        );
    }
    panel.into_any_element()
}
