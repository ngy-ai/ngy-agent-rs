//! 独立结果窗口：结果标题栏「在新窗口打开」开出的第二个窗口（ADR-206）。
//!
//! 和事件 / 任务 / 归档窗口一样是快照式窗口：打开时抄下当前结果文本、当前
//! 渲染 / 源码视图与任务标题，之后不跟随主窗刷新；窗口内切页签只改这扇窗
//! 自己的状态。

use crate::pages::tasks::result::{task_result_body, task_result_view_tabs};
use crate::*;
use gpui_kit::FocusHandle;

const RESULT_WINDOW_WIDTH: f32 = 900.;
const RESULT_WINDOW_HEIGHT: f32 = 660.;

/// 独立窗口打开时抄下的一份结果快照。
pub(crate) struct TaskResultWindowPayload {
    pub(crate) task_title: String,
    pub(crate) text: String,
    pub(crate) view: TaskResultView,
    pub(crate) lang: Lang,
}

impl TaskResultWindowPayload {
    /// 结果为空时没有可读内容，不打开第二扇窗；结果文本沿用面板的 trim 口径。
    pub(crate) fn new(
        lang: Lang,
        task_title: String,
        result: Option<&str>,
        view: TaskResultView,
    ) -> Option<Self> {
        let text = result?.trim();
        if text.is_empty() {
            return None;
        }
        Some(Self {
            task_title,
            text: text.to_string(),
            view,
            lang,
        })
    }

    /// 窗口标题先写「结果」，再带任务名，方便同时开几扇结果窗口时在任务栏分辨。
    pub(crate) fn window_title(&self) -> String {
        let label = tr(self.lang, "detailResult");
        if self.task_title.is_empty() {
            label.to_string()
        } else {
            format!("{label} \u{2014} {}", self.task_title)
        }
    }
}

/// 一扇独立窗口里的结果阅读器。
pub(crate) struct TaskResultWindow {
    payload: TaskResultWindowPayload,
    view: TaskResultView,
    /// 阅读面的焦点句柄（ADR-295）：选中公式后 Ctrl+C 需要焦点链回到 `Root`。
    focus: Option<FocusHandle>,
}

impl TaskResultWindow {
    pub(crate) fn new(payload: TaskResultWindowPayload) -> Self {
        let view = payload.view;
        Self {
            payload,
            view,
            focus: None,
        }
    }

    pub(crate) fn with_focus(mut self, focus: FocusHandle) -> Self {
        self.focus = Some(focus);
        self
    }

    pub(crate) fn view(&self) -> TaskResultView {
        self.view
    }

    pub(crate) fn set_view(&mut self, view: TaskResultView) {
        self.view = view;
    }
}

impl Shell {
    /// 在新窗口中打开当前结果：只带一份快照，不跟着主窗切换任务、结果或页签。
    pub(crate) fn open_task_result_window(&mut self, cx: &mut Context<Self>) {
        let task_title = self
            .selected_task
            .as_deref()
            .and_then(|id| self.data.tasks.iter().find(|task| task.task_id == id))
            .map(|task| {
                if task.name.is_empty() {
                    shorten(&task.query, 60)
                } else {
                    task.name.clone()
                }
            })
            .unwrap_or_default();
        let Some(payload) = TaskResultWindowPayload::new(
            self.lang,
            task_title,
            self.task_pane.result.as_deref(),
            self.task_pane.result_view,
        ) else {
            return;
        };
        let title = payload.window_title();
        let bounds = Bounds::centered(
            None,
            size(px(RESULT_WINDOW_WIDTH), px(RESULT_WINDOW_HEIGHT)),
            cx,
        );
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some(title.into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, move |_window, cx| {
            cx.new(move |cx| TaskResultWindow::new(payload).with_focus(cx.focus_handle()))
        })
        .detach_and_log_err(cx);
    }
}

impl Render for TaskResultWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let lang = self.payload.lang;
        let view = self.view();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let tabs = task_result_view_tabs(lang, view, "window", move |view, _, app| {
            let target = weak.clone();
            let _ = target.update(app, |this, cx| {
                this.set_view(view);
                cx.notify();
            });
        });
        v_flex()
            .id("task-result-window")
            .size_full()
            .min_w(px(0.))
            .min_h(px(0.))
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(
                h_flex()
                    .flex_shrink_0()
                    .w_full()
                    .items_center()
                    .gap_3()
                    .px_4()
                    .py_2()
                    .border_b_1()
                    .border_color(theme.border)
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(tr(lang, "detailResult")),
                    )
                    .child(tabs),
            )
            .child(
                div()
                    .id("task-result-window-body")
                    .flex_1()
                    .min_h(px(0.))
                    .min_w(px(0.))
                    .w_full()
                    .overflow_y_scroll()
                    .p_4()
                    .child(task_result_body(
                        &theme,
                        &self.payload.text,
                        view,
                        true,
                        "window",
                        self.focus.as_ref(),
                    )),
            )
    }
}
