//! 定时任务的重复规则与单次运行时间。
//!
//! 周期运行才显示 crontab：常用时间一键填入，表达式旁实时给出校验和接下来三次运行；
//! 仅一次改为填本地时间，提交前换算成只触发一次的 cron，后端仍按原语义落库。

use chrono::{Datelike, NaiveDateTime, Timelike};

use crate::*;

/// 常用周期：标签键与表达式一一对应，顺序按使用频率从密到疏。
pub(crate) const CRON_PRESETS: [(&str, &str); 6] = [
    ("guiCronPresetEvery5Min", "*/5 * * * *"),
    ("guiCronPresetHourly", "0 * * * *"),
    ("guiCronPresetDaily", "0 9 * * *"),
    ("guiCronPresetWeekdays", "0 9 * * 1-5"),
    ("guiCronPresetWeekly", "0 9 * * 1"),
    ("guiCronPresetMonthly", "0 9 1 * *"),
];

/// 新建周期任务时的默认表达式，与原 Web 端 `DEFAULT_CRON` 一致。
pub(crate) const DEFAULT_CRON: &str = "0 9 * * *";

/// 与后端 `_checked_cron` 一样折叠空白，让预览与保存看到同一个表达式。
pub(crate) fn normalize_cron(expression: &str) -> String {
    expression.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// 从 `after` 之后数 `count` 次触发；一年内没有下一次时返回空表。
pub(crate) fn next_fire_times(
    expression: &str,
    after: NaiveDateTime,
    count: usize,
) -> Result<Vec<NaiveDateTime>, String> {
    let mut fires = Vec::with_capacity(count);
    let mut cursor = after;
    for _ in 0..count {
        match cron_rs::next_fire_after(expression, &cursor) {
            Ok(Some(fire)) => {
                fires.push(fire);
                cursor = fire;
            }
            Ok(None) => break,
            Err(error) => return Err(error.to_string()),
        }
    }
    Ok(fires)
}

/// crontab 输入框下面的即时反馈。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CronFeedback {
    Empty,
    Invalid(String),
    Never,
    Next(Vec<NaiveDateTime>),
}

pub(crate) fn cron_feedback(expression: &str, now: NaiveDateTime) -> CronFeedback {
    let expression = normalize_cron(expression);
    if expression.is_empty() {
        return CronFeedback::Empty;
    }
    if let Some(error) = cron_rs::validate(&expression) {
        return CronFeedback::Invalid(error);
    }
    match next_fire_times(&expression, now, 3) {
        Ok(fires) if !fires.is_empty() => CronFeedback::Next(fires),
        Ok(_) => CronFeedback::Never,
        Err(error) => CronFeedback::Invalid(error),
    }
}

/// 单次运行时间换算成 cron：只固定月、日、时、分，周字段保持任意。
pub(crate) fn once_datetime_to_cron(moment: NaiveDateTime) -> String {
    format!(
        "{} {} {} {} *",
        moment.minute(),
        moment.hour(),
        moment.day(),
        moment.month()
    )
}

pub(crate) fn parse_once_at(text: &str) -> Result<NaiveDateTime, OnceAtError> {
    NaiveDateTime::parse_from_str(text.trim(), "%Y-%m-%d %H:%M").map_err(|_| OnceAtError::Format)
}

/// 把已存的一次性 cron 还原成下一次触发时间，供编辑表单预填。
pub(crate) fn once_at_from_cron(expression: &str, now: NaiveDateTime) -> Option<String> {
    cron_rs::next_fire_after(expression, &now)
        .ok()
        .flatten()
        .map(|moment| moment.format("%Y-%m-%d %H:%M").to_string())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OnceAtError {
    Format,
    Past,
    OutOfRange,
}

impl OnceAtError {
    pub(crate) fn message_key(self) -> &'static str {
        match self {
            Self::Format => "guiOnceAtInvalid",
            Self::Past => "guiOnceAtPast",
            Self::OutOfRange => "guiOnceAtRange",
        }
    }
}

/// 校验并换算一次运行时间；`next_fire_after` 同时把「一年内」的边界交给同一个
/// 调度实现，避免界面能存下、调度器却永远找不到下一次的情况。
pub(crate) fn check_once_at(
    text: &str,
    now: NaiveDateTime,
) -> Result<(NaiveDateTime, String), OnceAtError> {
    let moment = parse_once_at(text)?;
    if moment <= now {
        return Err(OnceAtError::Past);
    }
    let cron = once_datetime_to_cron(moment);
    match cron_rs::next_fire_after(&cron, &now) {
        Ok(Some(fire)) if fire == moment => Ok((moment, cron)),
        _ => Err(OnceAtError::OutOfRange),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum OnceFeedback {
    Empty,
    Invalid(OnceAtError),
    Valid(NaiveDateTime),
}

pub(crate) fn once_feedback(value: &str, now: NaiveDateTime) -> OnceFeedback {
    if value.trim().is_empty() {
        return OnceFeedback::Empty;
    }
    match check_once_at(value, now) {
        Ok((moment, _)) => OnceFeedback::Valid(moment),
        Err(error) => OnceFeedback::Invalid(error),
    }
}

/// 提交时选哪个 cron：周期用输入框原文，单次把日期时间换算成一次性表达式。
pub(crate) fn submitted_cron(
    recurring: bool,
    cron: &str,
    once_at: &str,
    now: NaiveDateTime,
) -> Result<String, OnceAtError> {
    if recurring {
        Ok(normalize_cron(cron))
    } else {
        check_once_at(once_at, now).map(|(_, cron)| cron)
    }
}

/// 周期运行时的 crontab 编辑器：直接放在「重复」下面，不另开一层模态。
pub(crate) fn cron_editor(
    theme: &Theme,
    lang: Lang,
    input: &Entity<InputState>,
    expression: &str,
    weak: WeakEntity<Shell>,
) -> AnyElement {
    let normalized = normalize_cron(expression);
    let mut presets = h_flex().flex_wrap().items_center().gap_1().child(
        div()
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(tr(lang, "guiCronPresets")),
    );
    for (index, (label_key, preset)) in CRON_PRESETS.iter().enumerate() {
        let target = weak.clone();
        let value = (*preset).to_string();
        let active = normalized == *preset;
        presets = presets.child(
            div()
                .id(SharedString::from(format!("schedule-cron-preset-{index}")))
                .px_2()
                .py_1()
                .rounded_md()
                .border_1()
                .border_color(if active { theme.primary } else { theme.border })
                .text_color(if active {
                    theme.primary
                } else {
                    theme.foreground
                })
                .text_xs()
                .child(tr(lang, label_key).to_string())
                .click(theme, move |_, window, app| {
                    let value = value.clone();
                    let _ = target.update(app, |this, cx| {
                        this.schedule_cron_input.update(cx, |state, cx| {
                            state.set_value(value, window, cx);
                        });
                        cx.notify();
                    });
                }),
        );
    }

    let reset_target = weak;
    v_flex()
        .gap_2()
        .child(
            h_flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(tr(lang, "scheduleFormCron")),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child("·"),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .whitespace_normal()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(tr(lang, "guiCronFieldsHint")),
                ),
        )
        .child(
            h_flex()
                .items_center()
                .gap_2()
                .child(
                    div().flex_1().min_w_0().child(
                        Input::new(input)
                            .cleanable(true)
                            .aria_label(tr(lang, "scheduleFormCron"))
                            .font_family(theme.mono_font_family.clone()),
                    ),
                )
                .child(
                    action_button(theme, tr(lang, "guiCronReset"), false)
                        .id("reset-schedule-cron")
                        .click(theme, move |_, window, app| {
                            let _ = reset_target.update(app, |this, cx| {
                                this.schedule_cron_input.update(cx, |state, cx| {
                                    state.set_value(DEFAULT_CRON, window, cx);
                                });
                                cx.notify();
                            });
                        }),
                ),
        )
        .child(presets)
        .child(cron_feedback_view(
            theme,
            lang,
            cron_feedback(expression, Local::now().naive_local()),
        ))
        .into_any_element()
}

/// 仅一次时的本地运行时间输入，crontab 不在这一支出现。
pub(crate) fn once_editor(
    theme: &Theme,
    lang: Lang,
    input: &Entity<InputState>,
    value: &str,
    now: NaiveDateTime,
) -> AnyElement {
    v_flex()
        .gap_1()
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(tr(lang, "guiOnceAt")),
        )
        .child(
            Input::new(input)
                .cleanable(true)
                .aria_label(tr(lang, "guiOnceAt")),
        )
        .child(once_feedback_view(theme, lang, once_feedback(value, now)))
        .into_any_element()
}

fn cron_feedback_view(theme: &Theme, lang: Lang, feedback: CronFeedback) -> AnyElement {
    let (text, color) = match feedback {
        CronFeedback::Empty => (
            tr(lang, "scheduleFormCronRequired").to_string(),
            theme.muted_foreground,
        ),
        CronFeedback::Invalid(error) => (trf(lang, "guiCronInvalid", &[&error]), theme.red),
        CronFeedback::Never => (tr(lang, "guiCronNoNextRun").to_string(), theme.red),
        CronFeedback::Next(fires) => {
            let joined = fires
                .iter()
                .map(|fire| fire.format("%Y-%m-%d %H:%M").to_string())
                .collect::<Vec<_>>()
                .join(" · ");
            (
                trf(lang, "guiCronNextRuns", &[&joined]),
                theme.muted_foreground,
            )
        }
    };
    div()
        .text_xs()
        .text_color(color)
        .child(text)
        .into_any_element()
}

fn once_feedback_view(theme: &Theme, lang: Lang, feedback: OnceFeedback) -> AnyElement {
    let (text, color) = match feedback {
        OnceFeedback::Empty => (
            tr(lang, "guiOnceAtHint").to_string(),
            theme.muted_foreground,
        ),
        OnceFeedback::Invalid(error) => (tr(lang, error.message_key()).to_string(), theme.red),
        OnceFeedback::Valid(moment) => (
            trf(
                lang,
                "guiOnceAtPreview",
                &[&moment.format("%Y-%m-%d %H:%M").to_string()],
            ),
            theme.muted_foreground,
        ),
    };
    div()
        .text_xs()
        .text_color(color)
        .child(text)
        .into_any_element()
}
