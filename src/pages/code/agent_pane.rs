//! 编程模式最右侧的「智能体」列（源 `CodeModePage.jsx` 的 AI 列）：从上到下
//! 是标题、任务列表（含展开的任务详情 / 日志）与任务窗口，与任务台共用
//! `task_column` / `composer`，列表行用两行紧凑排布适配窄列（源 `TaskList`
//! 的形状）。列左缘是拖动分隔线，宽度夹在面板下限与编辑器保底之间。

use super::{
    CODE_ACTIVITY_WIDTH, CODE_AI_MAX_WIDTH, CODE_AI_MIN_WIDTH, CODE_EDITOR_MIN_WIDTH,
    CODE_SIDE_MAX_WIDTH, CODE_SIDE_MIN_WIDTH,
};
use crate::*;

/// 把拖动给出的宽度夹在「智能体列最窄 280」「最宽 640」与「编辑器至少 320」
/// 之间；`side_width` 是左侧面板当前占用的宽度（收起时为 0），活动栏始终占
/// `CODE_ACTIVITY_WIDTH`。窗口窄到连最窄都放不下时先保面板最窄（与停靠面板
/// `clamp_dock_width` 的取舍一致）。
pub(crate) fn clamp_code_ai_width(width: f32, viewport_width: f32, side_width: f32) -> f32 {
    let available = viewport_width - CODE_ACTIVITY_WIDTH - side_width - CODE_EDITOR_MIN_WIDTH;
    let ceiling = available.clamp(CODE_AI_MIN_WIDTH, CODE_AI_MAX_WIDTH);
    width.clamp(CODE_AI_MIN_WIDTH, ceiling)
}

/// 把左侧面板拖动给出的宽度夹在 200–480 与「编辑器至少 320」之间；智能体列
/// 展开时也要给它让出宽度（源 `startSideResize` 的 `ceiling`）。
pub(crate) fn clamp_code_side_width(
    width: f32,
    viewport_width: f32,
    ai_open: bool,
    ai_width: f32,
) -> f32 {
    let reserved = if ai_open { ai_width + 6. } else { 0. } + 6. + CODE_ACTIVITY_WIDTH;
    let ceiling = (viewport_width - reserved - CODE_EDITOR_MIN_WIDTH)
        .clamp(CODE_SIDE_MIN_WIDTH, CODE_SIDE_MAX_WIDTH);
    width.clamp(CODE_SIDE_MIN_WIDTH, ceiling)
}

/// 拖动智能体列左侧分隔线时的拖拽载荷（`ResizeHandle::on_drag` 要一个
/// `T: Clone`），同时也是它生成的拖拽预览实体（`Render` 什么都不画）。
#[derive(Clone)]
pub(crate) struct CodeAiDrag;

impl Render for CodeAiDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// 拖动左侧面板右缘时的拖拽载荷（与 `CodeAiDrag` 同形）。
#[derive(Clone)]
pub(crate) struct CodeSideDrag;

impl Render for CodeSideDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

impl Shell {
    /// 把智能体列绑到工作区：按源 `ensureWorkspaceSession` 取该工作区最近更新的
    /// 会话，一个都没有时新建一条（任务窗口发送需要会话）；同时同步 `workspace_scope`
    /// 与分组高亮，并清空任务搜索、回到任务详情页签。
    pub(crate) fn bind_code_workspace_session(
        &mut self,
        workspace_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let newest = self
            .data
            .sessions
            .iter()
            .filter(|session| session.workspace_id.as_deref() == Some(workspace_id))
            .max_by(|left, right| left.updated_at.cmp(&right.updated_at))
            .map(|session| session.session_id.clone());
        let mut created = false;
        let session_id = match newest {
            Some(session_id) => Some(session_id),
            None => {
                let created_session = self.store.as_ref().and_then(|store| {
                    store
                        .create_session(None, Some(workspace_id))
                        .ok()
                        .map(|session| session.session_id)
                });
                created = created_session.is_some();
                created_session
            }
        };
        if created {
            let _ = self.reload_console();
        }
        match session_id {
            Some(session_id) => self.select_console_session(session_id, window, cx),
            None => {
                self.selected_session = None;
                self.task_page = 1;
                clear_task_selection(self);
                self.refresh_context_usage();
                self.remember_open_session();
                self.sync_composer_for_selection(window, cx);
            }
        }
        self.workspace_scope = Some(workspace_id.to_string());
        self.session_menu.active_workspace_id = Some(workspace_id.to_string());
        self.task_search
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.task_search_query.clear();
        self.task_page = 1;
        self.follow_selected_task_page();
        self.task_pane.tab = TaskTab::Detail;
    }

    /// 编程模式最右侧的智能体列：标题「智能体」、任务列表（复用 `task_column`
    /// 与任务台同一个滚动句柄）与任务窗口。宽度来自 `CodeMode::ai_width`，
    /// 渲染时按当前视口宽再夹一次；左缘挂 `resize_handle`，拖动由 `code_page`
    /// 的行容器接收 `on_drag_move`。
    pub(crate) fn code_agent_pane(
        &self,
        cx: &mut Context<Self>,
        theme: &Theme,
        viewport_width: f32,
    ) -> AnyElement {
        let lang = self.lang;
        let side_width = if self.code.side_open {
            self.code.side_width
        } else {
            0.
        };
        let width = clamp_code_ai_width(self.code.ai_width, viewport_width, side_width);
        let weak = cx.weak_entity();
        let needle = self.task_search.read(cx).value().to_string();
        let task_column = self.task_column(theme, weak, &needle, 0., TaskRowLayout::Compact, true);
        let task_pane = v_flex()
            .relative()
            .flex_1()
            .min_h(px(0.))
            .min_w(px(0.))
            .child(task_column)
            .child(Scrollbar::vertical(&self.tasks_scroll).mode(ScrollbarMode::Always));
        v_flex()
            .id("code-ai-panel")
            .relative()
            .w(px(width))
            .h_full()
            .min_h(px(0.))
            .min_w(px(0.))
            .flex_shrink_0()
            .bg(theme.background)
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .flex_shrink_0()
                    .border_b_1()
                    .border_color(theme.border)
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(tr(lang, "guiAgentWorkbenchTitle")),
                    ),
            )
            .child(task_pane)
            .child(self.composer(cx, theme))
            // 手柄排在正文之后：正文自己铺底色，先画的绝对定位手柄会被它盖住
            // （与工作台停靠面板、文件列同形）。
            .child(
                resize_handle::<CodeAiDrag, CodeAiDrag>("code-ai-handle", Axis::Horizontal)
                    .inside(HandleEdge::Leading)
                    .on_drag(CodeAiDrag, |drag, _, _, cx| cx.new(|_| drag.clone())),
            )
            .into_any_element()
    }
}
