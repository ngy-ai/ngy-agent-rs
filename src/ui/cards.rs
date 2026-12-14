//! The cards and badges: a task's status pill, a schedule's card, a config
//! panel, and the overview's two small cards.
//!
//! Colour decisions live with them. A badge's hue is a fill and its words are
//! body-coloured (ADR-052): the token chosen here is what a page inherits, so
//! the rule is enforced where the fill is picked, not at every call site.

use crate::*;

/// Column widths for the run history, shared by its header and rows.
pub(crate) const SCHEDULE_TIME_WIDTH: f32 = 190.;
pub(crate) const SCHEDULE_TRIGGER_WIDTH: f32 = 90.;
pub(crate) const SCHEDULE_STATE_WIDTH: f32 = 120.;

/// How deep the history goes. The source's `RUNS_LIMIT`, and the route's default:
/// enough for a week of an hourly schedule, small enough that the page never waits
/// on a year of rows.
pub(crate) const SCHEDULE_RUN_LIMIT: i64 = 50;

pub(crate) fn runs_table(theme: &Theme, body: Div) -> AnyElement {
    let mut head = h_flex()
        .flex_shrink_0()
        .px_4()
        .py_2()
        .border_b_1()
        .border_color(theme.border);
    for (label, width) in [
        ("开始时间", SCHEDULE_TIME_WIDTH),
        ("触发方式", SCHEDULE_TRIGGER_WIDTH),
        ("状态", SCHEDULE_STATE_WIDTH),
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
            .child("任务"),
    );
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
) -> Div {
    let mut head = h_flex()
        .flex_wrap()
        .gap_2()
        .items_center()
        .child(div().text_sm().child(schedule_name(schedule)))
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
                "已启用"
            } else {
                "已暂停"
            },
            if schedule.enabled {
                theme.success
            } else {
                theme.muted_foreground
            },
        ));
    if running {
        head = head.child(status_badge(theme, "运行中", theme.info));
    }
    if !schedule.recurring {
        head = head.child(status_badge(theme, "仅一次", theme.muted_foreground));
    }

    // "Only shown when pinned": following the global mode is the normal case and
    // would be noise on every card.
    let mut meta = h_flex().flex_wrap().gap_4();
    meta = meta
        .child(fact(theme, "下次运行", next_run_label(schedule)))
        .child(fact(
            theme,
            "上次运行",
            match &schedule.last_run_at {
                Some(stamp) => format!("{} (UTC)", stamp_of(stamp)),
                None => "从未".to_string(),
            },
        ));
    if !schedule.permission_mode.is_empty() {
        meta = meta.child(fact(
            theme,
            "确认方式",
            permission_mode_label(&schedule.permission_mode),
        ));
    }
    if let Some(run) = latest {
        let (status, _) = run_state_for(theme, &run.status, run.task_status.as_deref());
        meta = meta.child(fact(theme, "最近一次", status.to_string()));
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
                .child(format!("启动会失败：{error}"))
        }))
        .child(meta)
}

/// `schedule.name || scheduleUnnamed`.
pub(crate) fn schedule_name(schedule: &Schedule) -> String {
    if schedule.name.is_empty() {
        "未命名任务".to_string()
    } else {
        schedule.name.clone()
    }
}

pub(crate) fn schedule_name_of(run: &ScheduleRun) -> String {
    if run.schedule_name.is_empty() {
        "未命名任务".to_string()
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
pub(crate) fn next_run_label(schedule: &Schedule) -> String {
    if !schedule.enabled {
        return "已暂停".to_string();
    }
    let now = Local::now().naive_local();
    match cron_rs::next_fire_after(&schedule.cron, &now) {
        Ok(Some(fire)) => fire.format("%Y-%m-%d %H:%M:%S").to_string(),
        // Only a hand-edited row can fail to parse; the card must still render.
        Ok(None) => "从未".to_string(),
        Err(_) => "表达式无效".to_string(),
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
pub(crate) fn task_status_label(status: &str) -> &'static str {
    match normalize_status(status).as_str() {
        "running" => "进行中",
        "waiting" => "等待你的输入",
        "pending" => "等待中",
        "in_progress" | "processing" => "处理中",
        "started" => "已启动",
        "success" => "成功",
        "failed" => "失败",
        "stopped" => "已停止",
        "reverted" => "已撤销",
        "degraded" => "降级",
        _ => "未知",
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

pub(crate) fn trigger_label(trigger: &str) -> &'static str {
    match trigger {
        "manual" => "手动触发",
        // `TRIGGER_LABEL_KEYS[trigger] || "scheduleTriggerCron"` — an unknown value
        // is shown as a timed fire rather than as a blank.
        _ => "定时触发",
    }
}

/// `runState` from `ScheduleRunsPanel.jsx`: the launch outcome, except when a task
/// exists — then the task's own status is the answer.
pub(crate) fn run_state(theme: &Theme, run: &ScheduleRun) -> (&'static str, gpui_kit::Hsla) {
    run_state_for(theme, &run.status, run.task_status.as_deref())
}

pub(crate) fn run_state_for(
    theme: &Theme,
    status: &str,
    task_status: Option<&str>,
) -> (&'static str, gpui_kit::Hsla) {
    if status == "failed" {
        return ("启动失败", theme.danger);
    }
    if status == "skipped" {
        return ("已跳过", theme.muted_foreground);
    }
    match task_status {
        Some(task_status) => (
            task_status_label(task_status),
            task_status_color(theme, task_status),
        ),
        // A `started` run whose task is gone: the task was deleted, and its fate is
        // no longer recorded anywhere. The source prints `statusUnknown`.
        None => ("未知", theme.primary),
    }
}

/// One panel of the config page: title, the source the value came from, the values
/// themselves, the `settings` key behind them, and the sentence the source page puts
/// under the form.
///
/// The key is on the card because the panels differ only in which row they read:
/// without it, "why does this say 10,000" has no answer from the screen alone.
pub(crate) fn config_card(
    theme: &Theme,
    title: &'static str,
    source: &str,
    facts: &[(&'static str, String)],
    key: &'static str,
    hint: &'static str,
    editor: Option<AnyElement>,
) -> AnyElement {
    let mut rows = h_flex().flex_wrap().gap_6();
    for (label, value) in facts {
        rows = rows.child(fact(theme, label, value.clone()));
    }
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
                .child(source_badge(theme, source)),
        )
        .child(rows);
    // Between the facts and the prose: the form is the card's action, and the
    // sentence below it explains what the setting does rather than how to save it.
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

/// One network backend, shown the way the source's form shows it — except the key.
///
/// The source renders the key in a password input. A desktop window has no password
/// input here, and a screenshot would show the secret in full, so the panel says
/// whether one is set and how long it is instead (ADR-025). The other four facts are
/// exactly the three fields the form edits, plus the list the dropdown offers: that
/// list is also the loader's allow-list, so a reader can see which ids survive.
pub(crate) fn web_backend_panel(
    theme: &Theme,
    id: &'static str,
    title: &'static str,
    backend: &WebBackendConfig,
    providers: &[dao_rs::ProviderSpec],
    key_line: &'static str,
    hint: &'static str,
) -> AnyElement {
    let spec = dao_rs::provider_spec(providers, &backend.provider);
    let provider_label = spec
        .map(|spec| spec.label.to_string())
        .unwrap_or_else(|| backend.provider.clone());
    // The override, or what the backend would use anyway. The local fetcher has no
    // endpoint of its own, so "not overridden" there means "the built-in request".
    let endpoint = if !backend.base_url.is_empty() {
        backend.base_url.clone()
    } else {
        match spec.map(|spec| spec.endpoint) {
            Some("") => "（内置实现，无端点）".to_string(),
            Some(endpoint) => format!("未覆盖（{endpoint}）"),
            None => "未覆盖".to_string(),
        }
    };
    let offered: Vec<&str> = providers.iter().map(|spec| spec.name).collect();
    let needs_key = spec.is_some_and(|spec| spec.needs_key);
    let (note, note_color) = match (needs_key, backend.api_key.is_empty()) {
        (true, true) => ("该后端需要 API 密钥：未配置前每次调用都会失败。", theme.red),
        (true, false) => ("该后端需要 API 密钥，已配置。", theme.muted_foreground),
        (false, _) => ("该后端无需密钥。", theme.muted_foreground),
    };

    let mut facts = h_flex().flex_wrap().gap_6();
    for (label, value) in [
        ("后端", provider_label),
        ("后端 ID", backend.provider.clone()),
        ("API 密钥", masked_key(&backend.api_key)),
        ("端点", endpoint),
        (
            "可选后端",
            offered
                .iter()
                .map(|name| {
                    let needs_key =
                        dao_rs::provider_spec(providers, name).is_some_and(|spec| spec.needs_key);
                    if needs_key {
                        format!("{name}（需密钥）")
                    } else {
                        format!("{name}（无需密钥）")
                    }
                })
                .collect::<Vec<_>>()
                .join("、"),
        ),
    ] {
        facts = facts.child(fact(theme, label, value));
    }

    let card = v_flex()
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
                .child(source_badge(theme, &backend.source)),
        )
        .child(facts)
        .child(div().text_xs().text_color(note_color).child(note))
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(hint),
        )
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(key_line),
        );

    v_flex()
        .id(id)
        .flex_1()
        .gap_0()
        .overflow_y_scroll()
        .child(card)
        .into_any_element()
}

/// What the panel says instead of the key itself.
///
/// The length is not decoration: a key pasted with a stray newline or with the quotes
/// copied from a config file is the common failure, and "已配置（38 字符）" is enough
/// to notice it without putting the secret on screen.
pub(crate) fn masked_key(key: &str) -> String {
    if key.is_empty() {
        "未配置".to_string()
    } else {
        format!("已配置（{} 字符）", key.chars().count())
    }
}

/// `database` / `env` / `default`, said the way the source page says it.
///
/// The three are not decoration: `default` means nobody has chosen, `env` means a
/// variable did, and `database` means an operator did — and only the last one will
/// survive the next deployment.
pub(crate) fn source_badge(theme: &Theme, source: &str) -> impl IntoElement {
    match source {
        "database" => status_badge(theme, "数据库", theme.success),
        "env" => status_badge(theme, "环境变量", theme.primary),
        _ => status_badge(theme, "默认值", theme.muted_foreground),
    }
}

/// `PERMISSION_MODE_LABEL_KEYS` from `permissionOptions.js`; an unknown value (a
/// hand-edited row) is shown as itself rather than as a blank.
pub(crate) fn permission_mode_label(mode: &str) -> String {
    match mode {
        "ask" => "每次都确认".to_string(),
        "auto_approve" => "自动批准".to_string(),
        "deny_all" => "全部拒绝".to_string(),
        _ => mode.to_string(),
    }
}

/// `Div` rather than `impl IntoElement`: the overview attaches a click to it, and
/// an opaque return type cannot be asked for an id.
pub(crate) fn workspace_card(theme: &Theme, workspace: &Workspace) -> Div {
    v_flex()
        .w(px(300.))
        .gap_2()
        .p_4()
        .rounded_lg()
        .border_1()
        .border_color(theme.border)
        .child(
            div()
                .text_base()
                .whitespace_nowrap()
                .text_ellipsis()
                .pr_4()
                .child(workspace.name.clone()),
        )
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .whitespace_nowrap()
                .text_ellipsis()
                .pr_4()
                .child(workspace.root_path.clone()),
        )
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(format!("{} 个会话", workspace.session_count)),
        )
}

pub(crate) fn session_card(
    theme: &Theme,
    session: &Session,
    previews: Option<&Previews>,
) -> impl IntoElement {
    let preview = previews.map(Previews::query).unwrap_or_default();
    let line = if preview.is_empty() {
        "（暂无内容）".to_string()
    } else {
        shorten(&preview, 90)
    };
    v_flex()
        .w(px(300.))
        .gap_1()
        .p_3()
        .rounded_lg()
        .border_1()
        .border_color(theme.border)
        .child(
            div()
                .text_sm()
                .whitespace_nowrap()
                .text_ellipsis()
                .pr_4()
                .child(session.name.clone()),
        )
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .whitespace_nowrap()
                .text_ellipsis()
                .pr_4()
                .child(line),
        )
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(format!(
                    "{} 轮 · {}",
                    session.task_count,
                    date_of(&session.updated_at)
                )),
        )
}
