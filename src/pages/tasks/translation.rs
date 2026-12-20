//! 任务深度思考翻译的窗口侧状态与入口（ADR-234）。
//!
//! 对应源 `web-admin/src/events/reasoningTranslation.js` 与
//! `TranslationModelDialog.jsx`：打开任务时只读已存译文；任务结束后配置了
//! 翻译模型就自动起一轮；工具栏按钮手动触发并显示「已开始 / 翻译完成 /
//! 无内容 / 因 RPM 延后」；深度思考页签在有译文时默认显示译文并可切回原文。
//! 真正的模型调用在 `agent_rs::reasoning_translate`，这里只轮询数据库与任务状态。

use std::time::Duration;

use agent_rs::reasoning_translate::{TranslationErrorKind, translation_status};
use gpui_kit::assets::IconName;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::alert::Alert;

use super::runtime::task_running_status;
use crate::*;

/// 与源 hook 的 `POLL_INTERVAL_MS` 一致：一轮后台翻译 1.5 秒读一次结果。
pub(crate) const TRANSLATION_POLL_INTERVAL: Duration = Duration::from_millis(1500);
/// 完成类提示自己消失的时长（源里 8 秒）。
const TRANSLATION_NOTICE_MS: u64 = 8000;

/// 选中任务与已加载译文对得上：任务相同、语言相同（源 hook 的 `inScope`）。
pub(crate) fn translation_scope_matches(
    selected: Option<&str>,
    state_task: &str,
    state_locale: &str,
    locale: &str,
) -> bool {
    selected == Some(state_task) && state_locale == locale
}

/// 点击发起的一轮结束后工具栏该说的那一句（源 `finish`）：
/// 有延后先说 RPM 限制，其次翻译成功，否则「没有需要翻译的内容」。
pub(crate) fn translation_finish_notice_key(translated: usize, deferred: usize) -> &'static str {
    if deferred > 0 {
        "eventsTranslateDeferred"
    } else if translated > 0 {
        "eventsTranslateDone"
    } else {
        "eventsTranslateEmpty"
    }
}

/// 翻译提示在内容顶部用哪种 Alert 语气：完成成功、RPM 延后警告，
/// 其余进度与无内容用信息。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TranslationNoticeLevel {
    Info,
    Success,
    Warning,
}

pub(crate) fn translation_notice_level(notice: &str) -> TranslationNoticeLevel {
    match notice {
        "eventsTranslateDone" => TranslationNoticeLevel::Success,
        "eventsTranslateDeferred" => TranslationNoticeLevel::Warning,
        _ => TranslationNoticeLevel::Info,
    }
}

impl Shell {
    /// 选中的任务当前语言下是否有译文可读。
    pub(crate) fn translation_in_scope(&self) -> bool {
        translation_scope_matches(
            self.selected_task.as_deref(),
            &self.reasoning_translation.task_id,
            &self.reasoning_translation.locale,
            self.lang.code(),
        )
    }

    pub(crate) fn reasoning_translation_for(&self, event_id: &str) -> Option<&str> {
        if !self.translation_in_scope() {
            return None;
        }
        self.reasoning_translation
            .items
            .get(event_id)
            .map(String::as_str)
    }

    /// 全局翻译模型是否已配置（模型被删后 `translation_config` 会报未配置）。
    pub(crate) fn translation_model_configured(&self) -> bool {
        self.store.as_ref().is_some_and(|store| {
            store
                .translation_config()
                .map(|config| !config.model_id.is_empty())
                .unwrap_or(false)
        })
    }

    /// 只读已存译文：切任务 / 切语言 / 展开日志时调用，绝不触发模型调用。
    pub(crate) fn load_reasoning_translations(&mut self) {
        let task_id = self.selected_task.clone().unwrap_or_default();
        let locale = self.lang.code().to_string();
        if self.reasoning_translation.task_id != task_id
            || self.reasoning_translation.locale != locale
        {
            self.reasoning_translation.task_id = task_id.clone();
            self.reasoning_translation.locale = locale.clone();
            self.reasoning_translation.items.clear();
            self.reasoning_translation.notice = None;
            self.reasoning_translation.manual = false;
            self.reasoning_translation.polling = false;
            self.reasoning_translation.poll_generation =
                self.reasoning_translation.poll_generation.wrapping_add(1);
            self.reasoning_translation.show_translation = true;
        }
        if task_id.is_empty() {
            self.reasoning_translation.translating = false;
            return;
        }
        let rows = self
            .store
            .as_ref()
            .and_then(|store| store.list_reasoning_translations(&task_id, &locale).ok())
            .unwrap_or_default();
        self.reasoning_translation.items = rows
            .into_iter()
            .map(|row| (row.event_id, row.text))
            .collect();
        self.reasoning_translation.translating = translation_status(&task_id, &locale).running;
    }

    /// 源 hook 的三个 effect 在窗口里的对应：打开任务 / 任务刚结束 / 切换语言时
    /// 读已存译文，并在配置了模型且任务不在跑时自动起一轮（每个 task+locale 一次）。
    pub(crate) fn maybe_auto_translate_reasoning(&mut self, cx: &mut Context<Self>) {
        let Some(task_id) = self.selected_task.clone() else {
            return;
        };
        let locale = self.lang.code().to_string();
        if self.reasoning_translation.task_id != task_id
            || self.reasoning_translation.locale != locale
        {
            self.load_reasoning_translations();
        }
        if self.reasoning_translation.translating {
            self.ensure_translation_poll(cx);
        }
        if self.selected_task_reasoning_running() {
            return;
        }
        if !self.translation_model_configured() {
            return;
        }
        let key = format!("{task_id}|{locale}");
        if self.reasoning_translation.auto_key == key {
            if self.reasoning_translation.translating {
                self.ensure_translation_poll(cx);
            }
            return;
        }
        self.reasoning_translation.auto_key = key;
        self.reasoning_translation.manual = false;
        self.start_reasoning_translation_pass(cx);
    }

    fn selected_task_reasoning_running(&self) -> bool {
        let Some(task_id) = self.selected_task.as_deref() else {
            return false;
        };
        self.data
            .tasks
            .iter()
            .find(|task| task.task_id == task_id)
            .is_some_and(|task| task_running_status(&task.status))
    }

    /// 工具栏的语言按钮：翻译当前任务的深度思考。没有模型时弹出配置引导层。
    pub(crate) fn translate_selected_reasoning(&mut self, cx: &mut Context<Self>) {
        if self.selected_task.is_none() {
            return;
        }
        if !self.translation_model_configured() {
            self.reasoning_translation.needs_model = true;
            cx.notify();
            return;
        }
        self.reasoning_translation.manual = true;
        self.reasoning_translation.show_translation = true;
        self.start_reasoning_translation_pass(cx);
    }

    fn start_reasoning_translation_pass(&mut self, cx: &mut Context<Self>) {
        let Some(task_id) = self.selected_task.clone() else {
            return;
        };
        let locale = self.lang.code().to_string();
        let Some(store) = &self.store else {
            return;
        };
        let path = database_path();
        let result = agent_rs::reasoning_translate::start_reasoning_translation(
            store, path, &task_id, &locale, false,
        );
        match result {
            Ok(started) => {
                self.reasoning_translation.translating = started.running;
                if self.reasoning_translation.manual {
                    self.reasoning_translation.notice = Some(if started.started {
                        "eventsTranslateStarted"
                    } else {
                        "eventsTranslateWorking"
                    });
                    self.reasoning_translation.notice_generation =
                        self.reasoning_translation.notice_generation.wrapping_add(1);
                }
                if started.running {
                    self.ensure_translation_poll(cx);
                } else {
                    self.finish_translation_notice(cx, &started);
                }
                cx.notify();
            }
            Err(error) if error.kind == TranslationErrorKind::NotConfigured => {
                self.reasoning_translation.manual = false;
                self.reasoning_translation.needs_model = true;
                cx.notify();
            }
            Err(error) => {
                self.reasoning_translation.manual = false;
                self.reasoning_translation.translating = false;
                self.error = Some(error.message);
                cx.notify();
            }
        }
    }

    /// 后台翻译在跑时轮询读取结果；结束就停掉循环并按需写完成提示。
    pub(crate) fn ensure_translation_poll(&mut self, cx: &mut Context<Self>) {
        if self.reasoning_translation.polling {
            return;
        }
        self.reasoning_translation.polling = true;
        self.reasoning_translation.poll_generation =
            self.reasoning_translation.poll_generation.wrapping_add(1);
        let generation = self.reasoning_translation.poll_generation;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(TRANSLATION_POLL_INTERVAL)
                    .await;
                let Some(shell) = this.upgrade() else {
                    break;
                };
                let keep_going = shell.update(cx, |this, cx| {
                    if !this.reasoning_translation.polling
                        || this.reasoning_translation.poll_generation != generation
                    {
                        return false;
                    }
                    let task_id = this.reasoning_translation.task_id.clone();
                    let locale = this.reasoning_translation.locale.clone();
                    let status = translation_status(&task_id, &locale);
                    if this.selected_task.as_deref() == Some(task_id.as_str())
                        && locale == this.lang.code()
                    {
                        if let Some(store) = &this.store
                            && let Ok(rows) = store.list_reasoning_translations(&task_id, &locale)
                        {
                            for row in rows {
                                let is_new =
                                    !this.reasoning_translation.items.contains_key(&row.event_id);
                                this.reasoning_translation
                                    .items
                                    .insert(row.event_id.clone(), row.text);
                                let expanded = this
                                    .events
                                    .iter()
                                    .find(|event| event.event_id == row.event_id)
                                    .is_some_and(|event| this.event_is_expanded(event));
                                if is_new
                                    && expanded
                                {
                                    this.reasoning_translation.show_translation = true;
                                }
                            }
                        }
                        this.reasoning_translation.translating = status.running;
                        if !status.running {
                            this.finish_translation_notice_with(cx, &status);
                        }
                    }
                    cx.notify();
                    if status.running {
                        true
                    } else {
                        this.reasoning_translation.polling = false;
                        false
                    }
                });
                if !keep_going {
                    break;
                }
            }
        })
        .detach();
    }

    fn finish_translation_notice(
        &mut self,
        cx: &mut Context<Self>,
        started: &agent_rs::reasoning_translate::TranslationStart,
    ) {
        if !self.reasoning_translation.manual {
            return;
        }
        let status = agent_rs::reasoning_translate::TranslationStatus {
            running: started.running,
            translated: started.translated,
            skipped: started.skipped,
            failed: started.failed,
            deferred: started.deferred,
        };
        self.finish_translation_notice_with(cx, &status);
    }

    /// 源 `finish`：只有点击发起的翻译才报完成状态，自动轮次静默填日志。
    fn finish_translation_notice_with(
        &mut self,
        cx: &mut Context<Self>,
        status: &agent_rs::reasoning_translate::TranslationStatus,
    ) {
        if !self.reasoning_translation.manual {
            return;
        }
        self.reasoning_translation.manual = false;
        let notice = translation_finish_notice_key(status.translated, status.deferred);
        self.reasoning_translation.notice = Some(notice);
        self.reasoning_translation.notice_generation =
            self.reasoning_translation.notice_generation.wrapping_add(1);
        let generation = self.reasoning_translation.notice_generation;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(TRANSLATION_NOTICE_MS))
                .await;
            let Some(shell) = this.upgrade() else {
                return;
            };
            shell.update(cx, |this, cx| {
                if this.reasoning_translation.notice_generation == generation
                    && !matches!(
                        this.reasoning_translation.notice,
                        Some("eventsTranslateStarted" | "eventsTranslateWorking")
                    )
                {
                    this.reasoning_translation.notice = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// 任务面板标题栏右端的翻译按钮（ADR-250）：位于全屏 / 新窗口按钮左侧。
    /// 内联面板与全屏层会同时挂载，`scope` 保证两层 ElementId 不串。
    pub(crate) fn reasoning_translation_button(
        &self,
        weak: WeakEntity<Self>,
        scope: &'static str,
    ) -> AnyElement {
        let lang = self.lang;
        let translating = self.reasoning_translation.translating;
        let target = weak;
        Button::new(SharedString::from(format!(
            "{scope}-task-translate-reasoning"
        )))
        .ghost()
        .compact()
        .disabled(translating)
        .icon(IconName::Languages)
        .tooltip(tr(lang, "eventsTranslateReasoning"))
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            let target = target.clone();
            let _ = target.update(cx, |this, cx| {
                this.translate_selected_reasoning(cx);
            });
        })
        .into_any_element()
    }

    /// 点击翻译后的状态提示（已开始 / 正在翻译 / 完成 / 无内容 / 部分延后），
    /// 用 gpui-kit Alert 放在内容区顶部（ADR-253）；无提示时不渲染、不占位。
    pub(crate) fn reasoning_translation_alert(&self, scope: &'static str) -> Option<AnyElement> {
        let notice = self.reasoning_translation.notice?;
        let id = SharedString::from(format!("{scope}-task-translate-reasoning-alert"));
        let message = tr(self.lang, notice);
        let alert = match translation_notice_level(notice) {
            TranslationNoticeLevel::Success => Alert::success(id, message),
            TranslationNoticeLevel::Warning => Alert::warning(id, message),
            TranslationNoticeLevel::Info => Alert::info(id, message),
        };
        Some(alert.small().into_any_element())
    }

    /// 「尚未指定翻译模型」引导层：去配置或取消（`TranslationModelDialog.jsx`）。
    pub(crate) fn translation_needs_model_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        if !self.reasoning_translation.needs_model {
            return div().into_any_element();
        }
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let backdrop_target = weak.clone();
        let dialog_cancel_target = weak.clone();
        let configure_target = weak;
        let lang = self.lang;
        div()
            .id("translation-no-model-modal")
            .absolute()
            .inset_0()
            .occlude()
            .child(
                div()
                    .id("translation-no-model-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(theme.overlay)
                    .on_any_mouse_down(move |_, _, cx| {
                        let target = backdrop_target.clone();
                        let _ = target.update(cx, |this, cx| {
                            this.reasoning_translation.needs_model = false;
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
                    .child(
                        v_flex()
                            .id("translation-no-model-card")
                            .occlude()
                            .w(px(420.))
                            .gap_3()
                            .p_4()
                            .rounded_lg()
                            .border_1()
                            .border_color(theme.border)
                            .bg(theme.background)
                            .child(
                                v_flex()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_base()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(tr(lang, "translationNoModelTitle")),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(theme.muted_foreground)
                                            .child(tr(lang, "translationNoModelHint")),
                                    ),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .whitespace_normal()
                                    .child(tr(lang, "translationNoModelBody")),
                            )
                            .child(
                                h_flex()
                                    .gap_2()
                                    .justify_end()
                                    .child(
                                        Button::new("translation-no-model-cancel")
                                            .outline()
                                            .compact()
                                            .label(tr(lang, "translationNoModelCancel"))
                                            .on_click(move |_, _, cx| {
                                                let target = dialog_cancel_target.clone();
                                                let _ = target.update(cx, |this, cx| {
                                                    this.reasoning_translation.needs_model = false;
                                                    cx.notify();
                                                });
                                            }),
                                    )
                                    .child(
                                        Button::new("translation-no-model-configure")
                                            .primary()
                                            .compact()
                                            .label(tr(lang, "translationNoModelConfigure"))
                                            .on_click(move |_, _, cx| {
                                                let target = configure_target.clone();
                                                let _ = target.update(cx, |this, cx| {
                                                    this.reasoning_translation.needs_model = false;
                                                    this.workbench.management_view = true;
                                                    this.page = Page::Config;
                                                    cx.notify();
                                                });
                                            }),
                                    ),
                            ),
                    ),
            )
            .into_any_element()
    }
}
