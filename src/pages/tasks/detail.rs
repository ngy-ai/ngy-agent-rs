//! The 任务详情 tab of the right-hand task console: derived readings, the basic
//! and runtime fact grid, the prompt, and the result reader.
//!
//! Everything the tab renders was already in the database — usage and result
//! are extracted from the turn's events (`dao_rs::task_usage` / `task_result`),
//! todos and board come from the session's rows. Only the view state lives on
//! `TaskPaneState`; this module reads it and handles the toggles.
//!
//! 事实、提示词、结果与上面两块看板共用一层表面，靠上边缘发丝线分组（ADR-165）。

use crate::pages::tasks::runtime::task_running_status;
use crate::*;
use gpui_kit::component::collapsible::Collapsible;

impl Shell {
    /// `GET /api/tasks/{id}`'s derived halves, re-read at every point the turn
    /// could have changed (selection and the one-second running poll).
    pub(crate) fn refresh_task_detail(&mut self) {
        let Some(task_id) = self.selected_task.clone() else {
            return;
        };
        let session_id = self
            .data
            .tasks
            .iter()
            .find(|task| task.task_id == task_id)
            .and_then(|task| task.session_id.clone());
        let read = (|| -> Result<_, String> {
            let Some(store) = &self.store else {
                return Ok((dao_rs::TaskUsage::default(), None, Vec::new(), Vec::new()));
            };
            let usage = store
                .task_usage(&task_id)
                .map_err(|error| error.to_string())?
                .unwrap_or_default();
            let result = store
                .task_result(&task_id)
                .map_err(|error| error.to_string())?;
            let todos = match session_id.as_deref() {
                Some(id) => store.session_todos(id).map_err(|error| error.to_string())?,
                None => Vec::new(),
            };
            let board = store
                .session_board(session_id.as_deref())
                .map_err(|error| error.to_string())?;
            Ok((usage, result, todos, board))
        })();
        match read {
            Ok((usage, result, todos, board)) => {
                self.task_pane.usage = usage;
                self.task_pane.result = result;
                self.task_pane.todos = todos;
                self.task_pane.board = board;
            }
            Err(error) => {
                self.error = Some(trf(self.lang, "guiLoadTasksFailed", &[&error]));
            }
        }
        // 结果区「查看变更」要在点开前就显示文件数（ADR-222）。运行中的任务
        // 还在写检查点，等这一轮停下再读一次；读到后打上 checked，轮询不会
        // 每秒再跑两次 git。
        let running = self
            .data
            .tasks
            .iter()
            .find(|task| task.task_id == task_id)
            .is_some_and(|task| task_running_status(&task.status));
        if !running && !self.task_pane.changes_checked {
            self.task_pane.changes_checked = true;
            self.task_pane.changes_count = self.store.as_ref().and_then(|store| {
                agent_rs::checkpoints::task_changes(store, &task_id)
                    .ok()
                    .filter(|payload| payload.available)
                    .map(|payload| payload.files.len())
            });
        }
    }

    /// 清空待办: the session's plan is deleted and the panel disappears with
    /// the next detail read (the route answers `cleared` either way).
    pub(crate) fn clear_selected_task_todos(&mut self) {
        let Some(session_id) = self
            .selected_task
            .as_deref()
            .and_then(|task_id| self.data.tasks.iter().find(|task| task.task_id == task_id))
            .and_then(|task| task.session_id.clone())
        else {
            return;
        };
        let Some(store) = &self.store else {
            return;
        };
        match store.clear_session_todos(&session_id) {
            Ok(_) => self.refresh_task_detail(),
            Err(error) => self.task_notice = Some(error.to_string()),
        }
    }

    pub(crate) fn toggle_task_prompt(&mut self) {
        self.task_pane.prompt_open = !self.task_pane.prompt_open;
    }

    pub(crate) fn toggle_task_result(&mut self) {
        self.task_pane.result_open = !self.task_pane.result_open;
    }

    pub(crate) fn toggle_task_usage(&mut self) {
        self.task_pane.usage_open = !self.task_pane.usage_open;
    }

    pub(crate) fn set_task_result_view(&mut self, view: TaskResultView) {
        self.task_pane.result_view = view;
    }

    pub(crate) fn close_task_result_fullscreen(&mut self) {
        self.task_pane.result_fullscreen = false;
    }

    /// The basic + runtime fact grid and the two collapsible sections.
    pub(crate) fn task_detail_body(
        &self,
        theme: &Theme,
        weak: WeakEntity<Self>,
        task: &Task,
    ) -> AnyElement {
        let lang = self.lang;
        let agent_name = self.task_agent_name(&task.agent_id);
        let model = task
            .model_name
            .clone()
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| {
                if task.provider.is_empty() {
                    "-".to_string()
                } else {
                    task.provider.clone()
                }
            });
        let status_color = task_status_color(theme, &task.status);

        let basic = detail_section(theme, tr(lang, "taskDetailBasic"))
            .child(detail_row(
                theme,
                tr(lang, "detailTaskId"),
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .whitespace_normal()
                    .child(task.task_id.clone())
                    .into_any_element(),
            ))
            .child(detail_row(
                theme,
                tr(lang, "detailProvider"),
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(task.provider.clone())
                    .into_any_element(),
            ))
            .child(detail_row(
                theme,
                tr(lang, "detailAgent"),
                h_flex()
                    .items_center()
                    .gap_1()
                    .child(agent_icon(
                        super::task_list::task_agent_icon_key(self, task),
                        14.,
                        theme.foreground,
                    ))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .whitespace_normal()
                            .child(agent_name),
                    )
                    .into_any_element(),
            ))
            .child(detail_row(
                theme,
                tr(lang, "detailModel"),
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .whitespace_normal()
                    .child(model)
                    .into_any_element(),
            ))
            .child(detail_row(
                theme,
                tr(lang, "detailStatus"),
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(status_color)
                    .child(task_status_label(&task.status, lang))
                    .into_any_element(),
            ));

        let runtime = detail_section(theme, tr(lang, "taskDetailRuntime"))
            .child(detail_row(
                theme,
                tr(lang, "detailSession"),
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .whitespace_normal()
                    .child(if task.session_id.as_deref().unwrap_or("").is_empty() {
                        "-".to_string()
                    } else {
                        task.session_id.clone().unwrap_or_default()
                    })
                    .into_any_element(),
            ))
            .child(detail_row(
                theme,
                tr(lang, "detailCreated"),
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(stamp_of(&task.created_at))
                    .into_any_element(),
            ))
            .child(detail_row(
                theme,
                tr(lang, "detailUpdated"),
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(stamp_of(&task.updated_at))
                    .into_any_element(),
            ))
            .child(detail_row(
                theme,
                tr(lang, "detailEventsCount"),
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(
                        if task.event_count > 0 {
                            task.event_count
                        } else {
                            self.events_total as i64
                        }
                        .to_string(),
                    )
                    .into_any_element(),
            ));

        v_flex()
            .w_full()
            .min_w(px(0.))
            .gap_3()
            .pb_2()
            .child(
                h_flex()
                    .w_full()
                    .min_w(px(0.))
                    .flex_wrap()
                    .items_start()
                    .gap_6()
                    .pt_3()
                    .border_t_1()
                    .border_color(theme.border)
                    .child(basic)
                    .child(runtime),
            )
            .child(self.task_prompt_panel(theme, weak.clone(), task))
            .child(self.task_result_panel(theme, weak))
            .into_any_element()
    }

    fn task_prompt_panel(&self, theme: &Theme, weak: WeakEntity<Self>, task: &Task) -> AnyElement {
        let lang = self.lang;
        let open = self.task_pane.prompt_open;
        let mut panel = Collapsible::new()
            .open(open)
            .w_full()
            .min_w(px(0.))
            .gap_2()
            .pt_3()
            .border_t_1()
            .border_color(theme.border)
            .child(
                h_flex()
                    .w_full()
                    .min_w(px(0.))
                    .items_center()
                    .gap_2()
                    .child(collapsible_title(
                        theme,
                        weak,
                        "prompt",
                        tr(lang, "taskDetailPrompt"),
                        open,
                        lang,
                        |shell| shell.toggle_task_prompt(),
                    )),
            );
        // 折叠时不构造正文，避免每帧重新按行拆提示词；展开后由 Collapsible 的
        // content 槽承载，标题始终是可见的触发行。
        if open {
            panel = panel.content(code_block(theme, &task.query, false));
        }
        panel.into_any_element()
    }

    /// `resolveAgentName(task.agent_id, agents, translate)`: a known agent
    /// shows its display name (built-ins are translated); an unknown id falls
    /// back to the mode label, defaulting to 构建.
    pub(crate) fn task_agent_name(&self, agent_id: &str) -> String {
        if let Some(agent) = self
            .data
            .agents
            .iter()
            .find(|agent| agent.agent_id == agent_id)
        {
            return agent_display_name(agent, self.lang);
        }
        let key = match agent_id {
            "build" => "modeBuild",
            "ask" => "modeAsk",
            "plan" => "modePlan",
            _ => "modeBuild",
        };
        tr(self.lang, key).to_string()
    }
}

fn agent_display_name(agent: &Agent, lang: Lang) -> String {
    if agent.is_builtin {
        match agent.agent_id.as_str() {
            "build" => return tr(lang, "modeBuild").to_string(),
            "ask" => return tr(lang, "modeAsk").to_string(),
            "plan" => return tr(lang, "modePlan").to_string(),
            _ => {}
        }
    }
    agent.name.clone()
}

/// 任务详情里「基础信息 / 运行信息」两格共用的分组壳；独立任务窗口也复用这层。
/// 边框 / 底色交给外层那一个面板，这里只留标题与行距，避免卡片套卡片（ADR-165）。
pub(crate) fn detail_section(theme: &Theme, title: &'static str) -> Div {
    v_flex().flex_1().min_w(px(230.)).gap_2().child(
        div()
            .text_xs()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(theme.muted_foreground)
            .pb_1()
            .child(title),
    )
}

/// 标签 + 值的一行（标签固定 86 px）；详情页签与独立任务窗口共用。
pub(crate) fn detail_row(theme: &Theme, label: &'static str, value: AnyElement) -> Div {
    h_flex()
        .items_start()
        .gap_2()
        .w_full()
        .min_w(px(0.))
        .child(
            div()
                .w(px(86.))
                .flex_shrink_0()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(label),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .text_xs()
                .text_color(theme.foreground)
                .child(value),
        )
}

pub(super) fn collapsible_title(
    _theme: &Theme,
    weak: WeakEntity<Shell>,
    id: &'static str,
    title: &'static str,
    open: bool,
    lang: Lang,
    toggle: fn(&mut Shell),
) -> Button {
    Button::new(SharedString::from(format!("task-detail-toggle-{id}")))
        .ghost()
        .compact()
        .text_xs()
        .icon(if open {
            gpui_kit::assets::IconName::ChevronDown
        } else {
            gpui_kit::assets::IconName::ChevronRight
        })
        .tooltip(tr(
            lang,
            if open {
                "detailSectionCollapse"
            } else {
                "detailSectionExpand"
            },
        ))
        .label(title.to_string())
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            let target = weak.clone();
            let _ = target.update(cx, |this, cx| {
                toggle(this);
                cx.notify();
            });
        })
}

/// `formatTokenTotal` from `utils/contextUsage.js`: 1 049 576 is "1.0M",
/// 1 536 is "1.5K", below a thousand it is the raw count.
pub(crate) fn format_token_total(tokens: i64) -> String {
    let count = tokens.max(0);
    if count >= 1_048_576 {
        format!("{}M", fixed_one(count as f64 / 1_048_576.0))
    } else if count >= 1024 {
        format!("{}K", fixed_one(count as f64 / 1024.0))
    } else {
        count.to_string()
    }
}

/// `Number.prototype.toFixed(1)` for a non-negative value: ties go up (1.25 →
/// "1.3"), unlike Rust's round-half-to-even `{:.1}`.
pub(crate) fn fixed_one(value: f64) -> String {
    let tenths = (value * 10.0 + 0.5).floor() as i64;
    format!("{}.{}", tenths / 10, tenths % 10)
}

/// `formatDuration` from `utils/format.js`: tenths under 10 s, whole seconds
/// under a minute, then `Xm SSs`, then `Xh YYm`.
pub(crate) fn format_duration_ms(ms: i64) -> String {
    let ms = ms.max(0);
    if ms < 10_000 {
        return format!("{}s", fixed_one(ms as f64 / 1000.0));
    }
    let total = (ms as f64 / 1000.0).round() as i64;
    if total < 60 {
        return format!("{total}s");
    }
    let minutes = total / 60;
    let seconds = total % 60;
    if minutes < 60 {
        return format!("{minutes}m {seconds:02}s");
    }
    let hours = minutes / 60;
    format!("{hours}h {:02}m", minutes % 60)
}

/// A running turn's clock counts from `created_at`; a finished one reads the
/// backend's `duration_ms` (ADR-100-settled task rows keep that sum final).
pub(crate) fn detail_duration_ms(task: &Task, usage: &dao_rs::TaskUsage) -> i64 {
    if task_running_status(&task.status) {
        dao_rs::elapsed_since_now(&task.created_at)
    } else {
        usage.duration_ms
    }
}
