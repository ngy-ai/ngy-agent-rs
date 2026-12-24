//! The cards and badges: a task's status pill, a schedule's card, a config
//! panel. The overview's two small cards live in `overview_cards.rs`.
//!
//! Colour decisions live with them. A badge's hue is a fill and its words are
//! body-coloured (ADR-052): the token chosen here is what a page inherits, so
//! the rule is enforced where the fill is picked, not at every call site.

use crate::*;

/// Column widths for the run history, shared by its header and rows.
pub(crate) const SCHEDULE_TIME_WIDTH: f32 = 190.;
pub(crate) const SCHEDULE_TRIGGER_WIDTH: f32 = 90.;
/// 190 给俄语 `Не удалось запустить` 留够宽度；120 时徽章会压到任务列。
pub(crate) const SCHEDULE_STATE_WIDTH: f32 = 190.;
/// 运行记录最后一列的「打开」按钮；源表头是空列（只带 aria-label），这里留同宽。
pub(crate) const SCHEDULE_ACTION_WIDTH: f32 = 80.;

/// How deep the history goes. The source's `RUNS_LIMIT`, and the route's default:
/// enough for a week of an hourly schedule, small enough that the page never waits
/// on a year of rows.
pub(crate) const SCHEDULE_RUN_LIMIT: i64 = 50;

pub(crate) fn runs_table(theme: &Theme, body: Div, lang: Lang) -> AnyElement {
    let mut head = h_flex()
        .flex_shrink_0()
        .px_4()
        .py_2()
        .border_b_1()
        .border_color(theme.border);
    for (label, width) in [
        (tr(lang, "scheduleRunsStartedAt"), SCHEDULE_TIME_WIDTH),
        (tr(lang, "scheduleRunsTrigger"), SCHEDULE_TRIGGER_WIDTH),
        (tr(lang, "scheduleRunsStatus"), SCHEDULE_STATE_WIDTH),
    ] {
        head = head.child(
            div()
                .w(px(width))
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(label),
        );
    }
    head = head.child(
        div()
            .flex_1()
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(tr(lang, "scheduleRunsTask")),
    );
    head = head.child(div().w(px(SCHEDULE_ACTION_WIDTH)).flex_shrink_0());
    table_frame(theme)
        .child(head)
        .child(body)
        .into_any_element()
}

/// One schedule: name, expression, its three badges, the prompt, and the four
/// facts an operator checks first.
pub(crate) fn schedule_card(
    theme: &Theme,
    schedule: &Schedule,
    running: bool,
    latest: Option<&ScheduleRun>,
    blocker: Option<&str>,
    selected: bool,
    lang: Lang,
) -> Div {
    let mut head = h_flex()
        .flex_wrap()
        .gap_2()
        .items_center()
        .child(div().text_sm().child(schedule_name(schedule, lang)))
        .child(
            div()
                .px_1()
                .rounded_sm()
                .border_1()
                .border_color(theme.border)
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(schedule.cron.clone()),
        )
        .child(status_badge(
            theme,
            if schedule.enabled {
                tr(lang, "scheduleEnabledOn")
            } else {
                tr(lang, "scheduleEnabledOff")
            },
            if schedule.enabled {
                theme.success
            } else {
                theme.muted_foreground
            },
        ));
    if running {
        head = head.child(status_badge(
            theme,
            tr(lang, "scheduleRunningBadge"),
            theme.info,
        ));
    }
    if !schedule.recurring {
        head = head.child(status_badge(
            theme,
            tr(lang, "scheduleOnceBadge"),
            theme.muted_foreground,
        ));
    }

    // "Only shown when pinned": following the global mode is the normal case and
    // would be noise on every card.
    let mut meta = h_flex().flex_wrap().gap_4();
    meta = meta
        .child(fact(
            theme,
            tr(lang, "scheduleNextRun"),
            next_run_label(schedule, lang),
        ))
        .child(fact(
            theme,
            tr(lang, "scheduleLastRun"),
            match &schedule.last_run_at {
                Some(stamp) => format!("{} (UTC)", stamp_of(stamp)),
                None => tr(lang, "scheduleNever").to_string(),
            },
        ));
    if !schedule.permission_mode.is_empty() {
        meta = meta.child(fact(
            theme,
            tr(lang, "scheduleFormPermission"),
            permission_mode_label(&schedule.permission_mode, lang),
        ));
    }
    if let Some(run) = latest {
        let (status, _) = run_state_for(theme, &run.status, run.task_status.as_deref(), lang);
        meta = meta.child(fact(
            theme,
            tr(lang, "scheduleLatestRun"),
            status.to_string(),
        ));
    }

    v_flex()
        .gap_2()
        .p_4()
        .rounded_lg()
        .border_1()
        .border_color(if selected {
            theme.primary
        } else {
            theme.border
        })
        .child(head)
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(schedule.prompt.clone()),
        )
        .children(blocker.map(|error| {
            // The sentence `launch_task` would write into a `failed` run row, said
            // before the clock says it: at 09:00 nobody is watching the history.
            div()
                .text_xs()
                .text_color(theme.red)
                .child(trf(lang, "scheduleWillFail", &[error]))
        }))
        .child(meta)
}

/// `schedule.name || scheduleUnnamed`.
pub(crate) fn schedule_name(schedule: &Schedule, lang: Lang) -> String {
    if schedule.name.is_empty() {
        tr(lang, "scheduleUnnamed").to_string()
    } else {
        schedule.name.clone()
    }
}

pub(crate) fn schedule_name_of(run: &ScheduleRun, lang: Lang) -> String {
    if run.schedule_name.is_empty() {
        tr(lang, "scheduleUnnamed").to_string()
    } else {
        run.schedule_name.clone()
    }
}

/// When the scheduler will fire this next, in local time.
///
/// A paused schedule has no next run, and an expression that never matches
/// (`0 9 31 2 *`) answers "never" — both are real states the page has to tell
/// apart, and `_next_run_at` returns `None` for the first while the second comes
/// back as no match.
pub(crate) fn next_run_label(schedule: &Schedule, lang: Lang) -> String {
    if !schedule.enabled {
        return tr(lang, "schedulePaused").to_string();
    }
    let now = Local::now().naive_local();
    match cron_rs::next_fire_after(&schedule.cron, &now) {
        Ok(Some(fire)) => fire.format("%Y-%m-%d %H:%M:%S").to_string(),
        // Only a hand-edited row can fail to parse; the card must still render.
        Ok(None) => tr(lang, "scheduleNever").to_string(),
        Err(_) => tr(lang, "scheduleCronInvalid").to_string(),
    }
}

/// How much of the hue the pill's fill takes. 0.20 over white is a pale tint
/// (1.14:1 against the page — a soft badge, not a button), but the same 0.20 over
/// `#0a0a0a` is already a filled slab (1.74:1 on the neutral pill, words down to
/// 10.9:1), because a black page moves much less before an alpha stops reading as
/// a tint. Dark therefore takes 0.12: fills 1.14–1.33:1, words ≥14.3:1.
/// Both numbers are pixel-measured; `badge_pill` carries the table.
pub(crate) const BADGE_TINT_LIGHT: f32 = 0.20;
pub(crate) const BADGE_TINT_DARK: f32 = 0.12;

pub(crate) fn badge_tint(theme: &Theme) -> f32 {
    if theme.is_dark() {
        BADGE_TINT_DARK
    } else {
        BADGE_TINT_LIGHT
    }
}

/// A pill: the page's badges are all the same shape with different meanings, and
/// the colour is what carries the meaning.
///
/// The colour is a *fill* token — `warning` is yellow-500, which is 1.92:1 on
/// white: fine behind words, unreadable as `text_xs` words. So the hue lives in
/// the fill and the border and the words stay body colour, which reads the same
/// in both modes without deriving a shade per token.
pub(crate) fn status_badge(theme: &Theme, text: &str, color: gpui_kit::Hsla) -> impl IntoElement {
    div()
        .px_2()
        .py(px(1.))
        .rounded_full()
        .border_1()
        .border_color(color)
        .bg(color.opacity(badge_tint(theme)))
        .text_xs()
        .text_color(theme.foreground)
        .child(text.to_string())
}

/// `TASK_STATUS_TEXT_KEYS` from `i18n.js`, `zh-CN` values.
pub(crate) fn task_status_label(status: &str, lang: Lang) -> &'static str {
    match normalize_status(status).as_str() {
        "running" => tr(lang, "statusRunning"),
        "waiting" => tr(lang, "statusWaiting"),
        "pending" => tr(lang, "statusPending"),
        "in_progress" | "processing" => tr(lang, "statusInProgress"),
        "started" => tr(lang, "statusStarted"),
        "success" => tr(lang, "statusSuccess"),
        "failed" => tr(lang, "statusFailed"),
        "stopped" => tr(lang, "statusStopped"),
        "reverted" => tr(lang, "statusReverted"),
        "degraded" => tr(lang, "statusDegraded"),
        _ => tr(lang, "statusUnknown"),
    }
}

/// `getTaskStatusClass`: the state a colour is chosen for, not a second label.
pub(crate) fn task_status_color(theme: &Theme, status: &str) -> gpui_kit::Hsla {
    match normalize_status(status).as_str() {
        "running" | "waiting" | "pending" | "in_progress" | "processing" | "started" => theme.info,
        "success" => theme.success,
        "failed" | "degraded" => theme.danger,
        _ => theme.muted_foreground,
    }
}

/// `normalizeTaskStatus`: lower case, trimmed, spaces to underscores.
pub(crate) fn normalize_status(status: &str) -> String {
    status.trim().to_ascii_lowercase().replace(' ', "_")
}

pub(crate) fn trigger_label(trigger: &str, lang: Lang) -> &'static str {
    match trigger {
        "manual" => tr(lang, "scheduleTriggerManual"),
        // `TRIGGER_LABEL_KEYS[trigger] || "scheduleTriggerCron"` — an unknown value
        // is shown as a timed fire rather than as a blank.
        _ => tr(lang, "scheduleTriggerCron"),
    }
}

/// 运行记录里没有任务摘要时显示任务 id 的前 8 个字符：源 `slice(0, 8)` 不补省略号。
pub(crate) fn task_id_prefix(task_id: &str) -> String {
    task_id.chars().take(8).collect()
}

/// `runState` from `ScheduleRunsPanel.jsx`: the launch outcome, except when a task
/// exists — then the task's own status is the answer.
pub(crate) fn run_state(
    theme: &Theme,
    run: &ScheduleRun,
    lang: Lang,
) -> (&'static str, gpui_kit::Hsla) {
    run_state_for(theme, &run.status, run.task_status.as_deref(), lang)
}

pub(crate) fn run_state_for(
    theme: &Theme,
    status: &str,
    task_status: Option<&str>,
    lang: Lang,
) -> (&'static str, gpui_kit::Hsla) {
    if status == "failed" {
        return (tr(lang, "scheduleRunFailed"), theme.danger);
    }
    if status == "skipped" {
        return (tr(lang, "scheduleRunSkipped"), theme.muted_foreground);
    }
    match task_status {
        Some(task_status) => (
            task_status_label(task_status, lang),
            task_status_color(theme, task_status),
        ),
        // A `started` run whose task is gone: the task was deleted, and its fate is
        // no longer recorded anywhere. The source prints `statusUnknown`.
        None => (tr(lang, "statusUnknown"), theme.primary),
    }
}

/// One panel of the config page: title, the source the value came from, the editable
/// control seeded with the current value, the `settings` key behind it, and the
/// sentence the source page puts under the form.
///
/// The key is on the card because the panels differ only in which row they read:
/// without it, "why does this say 10,000" has no answer from the screen alone.
pub(crate) fn config_card(
    theme: &Theme,
    title: &'static str,
    source: &str,
    key: &'static str,
    hint: &'static str,
    editor: Option<AnyElement>,
    lang: Lang,
) -> AnyElement {
    let mut card = v_flex()
        .flex_shrink_0()
        .gap_2()
        .p_4()
        .rounded_lg()
        .border_1()
        .border_color(theme.border)
        .child(
            h_flex()
                .items_center()
                .justify_between()
                .child(div().text_base().child(title))
                .child(source_badge(theme, source, lang)),
        );
    // Before the prose: the control is the card's action, and the sentence below it
    // explains what the setting does rather than how to save it.
    if let Some(editor) = editor {
        card = card.child(editor);
    }
    card.child(
        div()
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(hint),
    )
    .child(
        div()
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(key),
    )
    .into_any_element()
}

/// One of the five database settings panels from `SettingsPanels.jsx`: the source's
/// `panel-titlebar` (title + `当前来源: …` on the left, refresh on the right) over the
/// form and hint.
///
/// Kept separate from `config_card`: the window-preference card at the top is a
/// desktop addition (ADR-139) with a source badge and no refresh, while these five
/// follow the web panel's titlebar and refresh button one for one.
pub(crate) fn config_panel(
    theme: &Theme,
    title: &'static str,
    source_line: String,
    refresh: AnyElement,
    editor: AnyElement,
    hint: &'static str,
) -> AnyElement {
    v_flex()
        .flex_shrink_0()
        .rounded_lg()
        .border_1()
        .border_color(theme.border)
        .child(
            h_flex()
                .items_center()
                .justify_between()
                .gap_3()
                .px_4()
                .py_3()
                .border_b_1()
                .border_color(theme.border)
                .child(
                    v_flex()
                        .min_w_0()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(title),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(source_line),
                        ),
                )
                .child(refresh),
        )
        .child(
            v_flex().gap_3().p_4().child(editor).child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(hint),
            ),
        )
        .into_any_element()
}

/// `database` / `env` / `default`, said the way the source page says it.
///
/// The three are not decoration: `default` means nobody has chosen, `env` means a
/// variable did, and `database` means an operator did — and only the last one will
/// survive the next deployment.
///
/// `ui` is the window's own `ui.json` preference (ADR-139): a card added to the
/// config page that describes this window rather than the Python store.
pub(crate) fn source_badge(theme: &Theme, source: &str, lang: Lang) -> impl IntoElement {
    match source {
        "database" => status_badge(theme, tr(lang, "retentionSourceDb"), theme.success),
        "env" => status_badge(theme, tr(lang, "webSearchSourceEnv"), theme.primary),
        "ui" => status_badge(theme, tr(lang, "guiPrefsSourceWindow"), theme.info),
        _ => status_badge(
            theme,
            tr(lang, "retentionSourceDefault"),
            theme.muted_foreground,
        ),
    }
}

/// `PERMISSION_MODE_LABEL_KEYS` from `permissionOptions.js`; an unknown value (a
/// hand-edited row) is shown as itself rather than as a blank.
pub(crate) fn permission_mode_label(mode: &str, lang: Lang) -> String {
    match mode {
        "ask" => tr(lang, "permissionModeAsk").to_string(),
        "auto_approve" => tr(lang, "permissionModeAuto").to_string(),
        "deny_all" => tr(lang, "permissionModeDenyAll").to_string(),
        _ => mode.to_string(),
    }
}
