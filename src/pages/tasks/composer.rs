//! The task window under the turn list: the query, its agent / model / skills
//! controls, and the two controls at the toolbar's right — the context meter and
//! the create-task icon button.
//!
//! The layout mirrors the source composer (`TaskComposer.jsx`): the confirmation
//! override is pinned to the panel header, and one toolbar row carries the agent,
//! the model, the skills button, then — flush right — the meter and the send
//! button. The meter is the source's `ContextMeter`: how full the selected
//! model's window already is, read back from the log (the newest turn that
//! reported usage) rather than guessed. The send button is an icon here, like the
//! source's composer; it launches the turn through `agent-rs` on the background
//! executor, and while that run is active it swaps to the stop button (ADR-100,
//! superseding ADR-041 for sending).

use gpui_kit::component::Disableable as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::progress::ProgressCircle;
use gpui_kit::component::tooltip::Tooltip;

use super::detail::{fixed_one, format_token_total};
use crate::*;

impl Shell {
    /// The task window. Editing a turn pre-fills it and titles it 「编辑任务」.
    pub(crate) fn composer(&self, cx: &Context<Self>, theme: &Theme) -> AnyElement {
        let lang = self.lang;
        let weak: WeakEntity<Self> = cx.weak_entity();
        let picked_skills = self.composer_skill_count(cx);
        let prompt_state = composer_prompt_state(&self.composer_prompt(cx).0);
        let editing = self.composer_editing.is_some();
        let title = if editing {
            tr(lang, "taskComposerEditTitle")
        } else {
            tr(lang, "taskComposerTitle")
        };
        let cancel_target = weak.clone();

        // The header owns the confirmation override, like the source's
        // `composer-permission-select` beside the title: the pick is per task,
        // not per keystroke, and keeping it out of the toolbar leaves the whole
        // bottom row for the pickers and the send button.
        let mut header_right = h_flex().items_center().gap_1().flex_shrink_0();
        header_right = header_right.child(self.permission_dropdown(weak.clone()));
        header_right = header_right.children(editing.then(|| {
            Button::new("composer-cancel-edit")
                .ghost()
                .compact()
                .icon(gpui_kit::assets::IconName::Close)
                .tooltip(tr(lang, "taskComposerEditCancel"))
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    let target = cancel_target.clone();
                    let _ = target.update(cx, |this, cx| {
                        this.cancel_composer_edit(window, cx);
                        cx.notify();
                    });
                })
                .into_any_element()
        }));

        let header = h_flex()
            .items_center()
            .justify_between()
            .gap_2()
            .min_w(px(0.))
            .child(
                v_flex()
                    .min_w(px(0.))
                    .gap_0()
                    .child(div().text_sm().child(title))
                    .child(if editing {
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(tr(lang, "composerEditNotice"))
                    } else {
                        div()
                    }),
            )
            .child(header_right);

        // One toolbar row, the source's `composer-toolbar`: pickers and the
        // skills button on the left, the meter and send flush right. `flex_wrap`
        // on the left group lets long model names wrap instead of squeezing the
        // actions out of the pane.
        let mut left = h_flex()
            .items_center()
            .gap_1()
            .min_w(px(0.))
            .flex_wrap()
            .child(self.agent_dropdown(weak.clone()));
        if !self.data.models.is_empty() {
            left = left.child(self.model_dropdown(weak.clone()));
        }
        left = left
            .child(self.skills_button(weak.clone(), picked_skills, theme))
            .child(self.attach_button(weak.clone()));
        let right = h_flex()
            .items_center()
            .gap_1()
            .flex_shrink_0()
            .child(self.context_meter(theme))
            .child(self.send_button(weak.clone(), prompt_state.send_disabled));

        // The pane's height budget is tight at the default window size (the turn
        // list's `flex_1` gives the composer what is left), so every vertical
        // spend here is deliberate: compact padding, a 56 px textarea. A taller
        // draft box once pushed the toolbar row below the pane edge, and a
        // clipped send button reads as a missing one.
        // `gap_1_5` 不是 6px：带下划线的 `_1_5` 是分数（`relative(0.2)` = 容器高的 20%），
        // 间距刻度才是 `gap_1p5`（`rems(0.375)` = 6px）。百分比 gap 在 intrinsic
        // sizing 里按 0 计、渲染时又按容器高展开，composer 的 flex-basis 因此被算小
        // 整整两个 gap，工具行被挤出窗口（2026-12-15 实拍确认）。
        let paste_target = weak.clone();
        let token_click_target = weak.clone();
        let textarea = Textarea::new(&self.composer_query)
            .h(px(56.))
            .token(|context, _, _| super::composer_rich_ui::composer_token_chip(context))
            .on_token_click(move |event, window, cx| {
                let target = token_click_target.clone();
                let id = event.token().id().to_string();
                let _ = target.update(cx, |this, cx| {
                    this.open_composer_token(&id, window, cx);
                });
            })
            .on_paste(move |item: &ClipboardItem, window, cx| {
                paste_target
                    .update(cx, |this, cx| this.composer_paste(item, window, cx))
                    .unwrap_or(false)
            });

        let mut composer = v_flex()
            .id("console-composer")
            .flex_shrink_0()
            .gap_1p5()
            .p_2()
            .border_t_1()
            .border_color(theme.border)
            .bg(theme.muted)
            .child(header);
        if self.composer_mention.is_some() {
            composer = composer.child(self.composer_mention_panel(theme, weak.clone()));
        }
        composer = composer.child(textarea);
        if prompt_state.too_long {
            composer = composer.child(div().text_xs().text_color(theme.red).child(format!(
                "{} ({}/{})",
                tr(lang, "taskFormQueryTooLong"),
                prompt_state.chars,
                agent_rs::history::MAX_MESSAGE_CHARS
            )));
        }
        composer = composer.child(
            h_flex()
                .items_center()
                .justify_between()
                .gap_2()
                .min_w(px(0.))
                .child(left)
                .child(right),
        );

        if let Some(error) = &self.composer_error {
            composer = composer.child(div().text_xs().text_color(theme.red).child(error.clone()));
        }
        if self.composer_has_images(cx) && !self.composer_model_supports_images() {
            composer = composer.child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr(lang, "composerImageModelUnsupported").to_string()),
            );
        }
        composer.into_any_element()
    }

    /// The create-task button, or the stop button while this window's own run is in
    /// flight — the source composer swaps the same two icons on `composerRunning`.
    /// Sending launches through `agent-rs`; stopping asks the run to stop and settles
    /// the row at the click (ADR-100).
    fn send_button(&self, weak: WeakEntity<Self>, disabled: bool) -> AnyElement {
        let lang = self.lang;
        if self.task_runtime.active.is_some() {
            return Button::new("composer-stop")
                .ghost()
                .compact()
                .icon(gpui_kit::assets::IconName::Square)
                .tooltip(tr(lang, "taskStop"))
                .on_click(move |_, _, cx| {
                    let target = weak.clone();
                    let _ = target.update(cx, |this, cx| {
                        this.stop_composer_task();
                        cx.notify();
                    });
                })
                .into_any_element();
        }
        Button::new("composer-send")
            .primary()
            .compact()
            .icon(gpui_kit::assets::IconName::SendHorizontal)
            .tooltip(tr(lang, "taskFormCreate"))
            .disabled(disabled)
            .on_click(move |_, window, cx| {
                let target = weak.clone();
                let _ = target.update(cx, |this, cx| {
                    this.send_composer(window, cx);
                    cx.notify();
                });
            })
            .into_any_element()
    }

    /// 发送按钮旁的上下文读数徽章：gpui-kit `ProgressCircle` 按占比着色
    /// （≥80% 黄、≥95% 红），旁边保留紧凑的整数百分比；悬停时由
    /// `context_meter_view` 弹出 Token 明细。
    pub(crate) fn context_meter(&self, theme: &Theme) -> AnyElement {
        context_meter_view(theme, self.lang, self.context_usage.as_ref())
    }
}

/// 上下文徽章本体与悬停明细。抽成自由函数，测试可以直接钉住文案，窗口只负责
/// 把已经缓存的 `ContextUsage` 交进来。
pub(crate) fn context_meter_view(
    theme: &Theme,
    lang: Lang,
    usage: Option<&dao_rs::ContextUsage>,
) -> AnyElement {
    let (color, fill, label, tip) = match usage {
        Some(usage) => {
            let color = if usage.percent >= 95.0 {
                theme.red
            } else if usage.percent >= 80.0 {
                theme.yellow
            } else {
                theme.foreground
            };
            let fill = usage.percent.clamp(0.0, 100.0);
            let label = format!("{fill:.0}%");
            (
                color,
                fill,
                Some(label),
                Some(context_meter_tip(usage, lang)),
            )
        }
        // 未读会话画一个空的静默圆环，而不是有色的零。`ProgressCircle` 的轨道是
        // 传入颜色的 20% 透明度，用 `foreground` 与正常读数的轨道一致；值是 0 时
        // 组件跳过进度弧。
        None => (theme.foreground, 0.0, None, None),
    };
    let aria_label: SharedString = tip
        .as_ref()
        .map(|tip| tip.summary.clone())
        .unwrap_or_else(|| tr(lang, "composerContextUsed").to_string())
        .into();
    h_flex()
        .id("composer-context-meter")
        .items_center()
        .gap_1()
        .flex_shrink_0()
        .child(
            ProgressCircle::new("composer-context")
                .value(fill as f32)
                .color(color)
                .small()
                .accessibility_label(aria_label),
        )
        .when_some(label, |this, label| {
            this.child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(label),
            )
        })
        .when_some(tip, |this, tip| {
            let summary: SharedString = tip.summary.into();
            let breakdown: SharedString = tip.breakdown.into();
            let limit: Option<SharedString> = tip.limit.map(Into::into);
            this.tooltip(move |window, cx| {
                let summary = summary.clone();
                let breakdown = breakdown.clone();
                let limit = limit.clone();
                Tooltip::element(move |_, cx| {
                    let theme = cx.theme();
                    let mut content = v_flex()
                        .gap_1()
                        .max_w(px(360.))
                        .child(div().child(summary.clone()))
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .whitespace_normal()
                                .child(breakdown.clone()),
                        );
                    if let Some(limit) = limit.clone() {
                        content = content.child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .whitespace_normal()
                                .child(limit),
                        );
                    }
                    content
                })
                .p_2()
                .build(window, cx)
            })
        })
        .into_any_element()
}

/// 悬停面板的三行文本：首行对齐 CodeBuddy 的
/// `76.3% · 229.0K / 300.0K 上下文已使用`，其余两行照搬 Web 端
/// `ContextMeter.jsx` 的输入 / 输出明细与上限来源。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ContextMeterTip {
    pub(crate) summary: String,
    pub(crate) breakdown: String,
    pub(crate) limit: Option<String>,
}

pub(crate) fn context_meter_tip(usage: &dao_rs::ContextUsage, lang: Lang) -> ContextMeterTip {
    let used = format_token_total(usage.used_tokens);
    let has_limit = usage.max_tokens > 0;
    let reading = if has_limit {
        format!(
            "{} · {} / {}",
            format_context_percent(usage.percent),
            used,
            format_token_total(usage.max_tokens)
        )
    } else {
        used
    };
    let summary = format!("{} {}", reading, tr(lang, "composerContextUsed"));
    let breakdown = format!(
        "{} {} · {} {}",
        tr(lang, "composerContextInput"),
        format_token_total(usage.input_tokens),
        tr(lang, "composerContextOutput"),
        format_token_total(usage.output_tokens)
    );
    let limit = has_limit.then(|| {
        let source = if usage.limit_source == "loop" {
            tr(lang, "composerContextLimitLoop")
        } else {
            tr(lang, "composerContextLimitModel")
        };
        let mut line = format!("{} {}", tr(lang, "composerContextLimit"), source);
        if !usage.model_name.is_empty() {
            line.push_str(" · ");
            line.push_str(&usage.model_name);
        }
        line
    });
    ContextMeterTip {
        summary,
        breakdown,
        limit,
    }
}

/// `resolveModelId` from `composerModelMemory.js`: keep the picked model when it
/// still exists, otherwise fall back to the first model the picker shows.
pub(crate) fn effective_model_id(models: &[Model], picked: Option<&str>) -> Option<String> {
    super::composer_draft::resolve_remembered_model(models, picked)
}

/// The composer's send gate, shared by the rendered button and `send_composer` so
/// the two can never disagree: blank prompts and prompts over the message limit
/// stay unsent, and the live error can show the same count the server checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ComposerPromptState {
    pub(crate) chars: usize,
    pub(crate) too_long: bool,
    pub(crate) send_disabled: bool,
}

pub(crate) fn composer_prompt_state(prompt: &str) -> ComposerPromptState {
    let chars = prompt.chars().count();
    let too_long = chars > agent_rs::history::MAX_MESSAGE_CHARS;
    ComposerPromptState {
        chars,
        too_long,
        send_disabled: prompt.trim().is_empty() || too_long,
    }
}

/// `formatContextPercent` from `utils/contextUsage.js`: always one decimal, and
/// zero / non-finite readings collapse to `0.0%`.
pub(crate) fn format_context_percent(percent: f64) -> String {
    if !percent.is_finite() || percent <= 0.0 {
        "0.0%".to_string()
    } else {
        format!("{}%", fixed_one(percent))
    }
}

/// What a picker row and the appended line call the skill: the frontmatter
/// `display_name`, falling back to the folder name (`applySkill`'s
/// `display_name || name`).
pub(crate) fn skill_label(skill: &Skill) -> String {
    if skill.display_name.is_empty() {
        skill.name.clone()
    } else {
        skill.display_name.clone()
    }
}
