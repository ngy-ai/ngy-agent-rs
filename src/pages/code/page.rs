//! 编程模式的整页装配与上下文生命周期：从任务台工作区进入 / 离开、准备文件树 /
//! 搜索 / 终端上下文，以及整页顶栏、活动栏 / 侧栏 / 编辑区（含终端）/ 智能体列、
//! 状态栏与模态层的挂载。
//!
//! 从 `mod.rs` 拆出（守住单文件行数上限）：状态类型与常量仍住在 `mod.rs`，各面板
//! 的画法在各自模块里。

use super::agent_pane::{CodeAiDrag, CodeSideDrag, clamp_code_ai_width, clamp_code_side_width};
use super::*;

impl Shell {
    /// 从任务台的工作区入口打开编程模式：解析根目录、读根列表、备好搜索输入
    /// 与终端并进入整页。原网页由工作区下拉菜单的「编程模式」触发。
    pub(crate) fn open_code_mode(
        &mut self,
        workspace_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.workbench.right_panel = None;
        self.workbench.dock_note = None;
        if let Err(error) = self.prepare_code_context(workspace_id, true, true, window, cx) {
            eprintln!("[code] open workspace {workspace_id} failed: {error}");
            self.code.notice = Some(error);
            cx.notify();
            return;
        }
        // 源 `bindCodeWorkspace`：进入编程模式时把智能体列绑到该工作区的最新会话
        // （没有就建一个），清空任务搜索、回任务详情页签，任务列表才显示当前工作区。
        self.bind_code_workspace_session(workspace_id, window, cx);
        cx.notify();
    }

    /// 解析工作区并备好代码面板上下文（文件树、搜索框、终端焦点句柄）。
    /// `open` 为整页编程模式（含终端）；工作台右侧停靠面板传 `open=false`、
    /// `with_terminal=false`，终端由点终端按钮时再启动。
    pub(crate) fn prepare_code_context(
        &mut self,
        workspace_id: &str,
        open: bool,
        with_terminal: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let Some(workspace) = self
            .data
            .workspaces
            .iter()
            .find(|workspace| workspace.workspace_id == workspace_id)
            .cloned()
        else {
            return Err(tr(self.lang, "workspaceListEmpty").to_string());
        };
        let lang = self.lang;
        let base = std::env::current_dir().unwrap_or_else(|_| self.policy_root.clone());
        let root =
            code_rs::workspace_root(&workspace.root_path, &base).map_err(|error| error.detail)?;
        eprintln!(
            "[code] open workspace={} name={} root={}",
            workspace.workspace_id,
            workspace.name,
            root.display()
        );
        self.release_code_context();
        let mut code = CodeMode {
            open,
            workspace_id: workspace.workspace_id.clone(),
            workspace_name: workspace.name.clone(),
            root_path: workspace.root_path.clone(),
            root: Some(root.clone()),
            view: CodeView::Explorer,
            side_open: open,
            side_width: CODE_SIDE_WIDTH,
            ai_open: open,
            ai_width: CODE_AI_WIDTH,
            terminal_open: with_terminal,
            // 新建代码上下文时取窗口偏好里的默认视图（ADR-139）；面板菜单里的
            // 切换只改本次的 `git_tree_view`，不回写 `ui.json`。
            git_tree_view: self.git_view_default.tree(),
            ..CodeMode::default()
        };
        match code_rs::read_tree(&root, "") {
            Ok(listing) => {
                code.explorer
                    .children
                    .insert(String::new(), listing.entries);
            }
            Err(error) => code.explorer.error = Some(error.detail),
        }
        let search_input =
            cx.new(|cx| InputState::new(window, cx).placeholder(tr(lang, "codeSearchPlaceholder")));
        let search_subscription = cx.subscribe(&search_input, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.run_code_search(cx);
            }
            cx.notify();
        });
        code.search_input = Some(search_input);
        code.search_subscription = Some(search_subscription);
        code.terminal_focus = Some(cx.focus_handle());
        code.file_editor_focus = Some(cx.focus_handle());
        let terminal_focus = code.terminal_focus.clone();
        self.code = code;
        if open && let Some(focus) = terminal_focus {
            window.focus(&focus, cx);
        }
        if with_terminal {
            self.start_code_terminal(cx);
        }
        Ok(())
    }

    /// 释放代码面板上下文：关终端、丢弃迟到回调并回到默认值。
    pub(crate) fn release_code_context(&mut self) {
        self.code.terminal_generation += 1;
        self.code.search_gen += 1;
        self.code.git_generation += 1;
        self.code.html_preview_generation += 1;
        self.code.media_generation += 1;
        self.code.media = None;
        if let Some(session) = self.code.terminal.as_mut() {
            session.terminal.close();
        }
        if let Some(preview) = &self.code.html_preview {
            preview.hide();
        }
        self.hide_all_code_web_views();
        self.code = CodeMode::default();
    }

    /// 离开编程模式前先看有没有未保存页签；有则弹确认层。
    pub(crate) fn request_close_code_mode(&mut self, cx: &mut Context<Self>) {
        if self.code_has_dirty_tabs(cx) {
            self.code.leave_action = Some(CodeLeaveAction::Exit);
        } else {
            self.close_code_mode(cx);
        }
    }

    /// 顶栏工作区下拉切换（源 `handleSwitchWorkspace`）：选中的就是当前工作区
    /// 时什么也不做；有未保存页签先问 `codeLeaveWithChanges`，确认后才换上下文。
    pub(crate) fn request_switch_code_workspace(
        &mut self,
        workspace_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if workspace_id.is_empty() || workspace_id == self.code.workspace_id {
            return;
        }
        if self.code_has_dirty_tabs(cx) {
            self.code.leave_action =
                Some(CodeLeaveAction::SwitchWorkspace(workspace_id.to_string()));
            cx.notify();
            return;
        }
        self.open_code_mode(workspace_id, window, cx);
    }

    /// 离开确认层点「确认」后的落点：退出编程模式，或换到刚才选中的工作区。
    pub(crate) fn confirm_code_leave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.code.leave_action.take() {
            Some(CodeLeaveAction::Exit) => self.close_code_mode(cx),
            Some(CodeLeaveAction::SwitchWorkspace(workspace_id)) => {
                self.open_code_mode(&workspace_id, window, cx);
            }
            None => {}
        }
    }

    pub(crate) fn close_code_mode(&mut self, cx: &mut Context<Self>) {
        eprintln!("[code] close workspace={}", self.code.workspace_id);
        self.release_code_context();
        cx.notify();
    }

    pub(crate) fn code_has_dirty_tabs(&self, cx: &Context<Self>) -> bool {
        self.code.tabs.iter().any(|tab| match &tab.content {
            CodeTabContent::Text { editor } => {
                code_tab_dirty(editor.read(cx).value().as_ref(), &tab.saved)
            }
            _ => false,
        })
    }

    pub(crate) fn select_code_view(&mut self, view: CodeView, cx: &mut Context<Self>) {
        // 源 `changeView`：再点一次已展开的当前视图就把侧栏折回活动栏宽度；
        // 侧栏收起时点同一视图重新展开。终端是独立开关，不经过这里。
        let (next_view, side_open) =
            code_select_view_target(self.code.view, self.code.side_open, view);
        self.code.view = next_view;
        self.code.side_open = side_open;
        if side_open && next_view == CodeView::Source {
            self.refresh_code_git(cx);
        }
        cx.notify();
    }

    /// 编程模式的整页：顶栏、活动栏 / 侧栏 / 编辑区（含终端）/ 智能体列、状态栏与模态层。
    pub(crate) fn code_page(
        &self,
        viewport_width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let key_target = cx.weak_entity();
        let side_width = if self.code.side_open {
            self.code.side_width
        } else {
            0.
        };
        let ai_side_width = side_width;
        let ai_drag_target: WeakEntity<Self> = cx.weak_entity();
        let side_drag_target: WeakEntity<Self> = cx.weak_entity();
        let side_ai_open = self.code.ai_open;
        let side_ai_width = self.code.ai_width;
        let mut root = v_flex()
            .id("code-mode-root")
            .relative()
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .on_key_down(move |event, window, app| {
                let modifiers = event.keystroke.modifiers;
                if !(modifiers.control || modifiers.platform) {
                    return;
                }
                let key = event.keystroke.key.to_ascii_lowercase();
                if key == "s" {
                    let target = key_target.clone();
                    let _ = target.update(app, |this, cx| this.save_active_code_tab(window, cx));
                }
            })
            .child(self.code_top_bar(window, cx, &theme))
            .child(
                h_flex()
                    .flex_1()
                    .min_h(px(0.))
                    .w_full()
                    .items_stretch()
                    .on_drag_move::<CodeAiDrag>(move |event, window, cx| {
                        // 智能体列在最右：行容器右边缘减指针就是新宽度；编辑器由
                        // 同一行的弹性列吸收变化（与工作台停靠面板同形）。
                        let width = clamp_code_ai_width(
                            (event.bounds.right() - event.event.position.x).as_f32(),
                            viewport_width,
                            ai_side_width,
                        );
                        let target = ai_drag_target.clone();
                        let _ = target.update(cx, |this, cx| {
                            if this.code.ai_width != width {
                                this.code.ai_width = width;
                                cx.notify();
                            }
                        });
                        window.refresh();
                    })
                    .on_drag_move::<CodeSideDrag>(move |event, window, cx| {
                        // 左侧面板在最左：指针位置减行容器左缘就是新宽度。
                        let width = clamp_code_side_width(
                            (event.event.position.x - event.bounds.left()).as_f32(),
                            viewport_width,
                            side_ai_open,
                            side_ai_width,
                        );
                        let target = side_drag_target.clone();
                        let _ = target.update(cx, |this, cx| {
                            if this.code.side_width != width {
                                this.code.side_width = width;
                                cx.notify();
                            }
                        });
                        window.refresh();
                    })
                    .child(self.code_activity_bar(cx, &theme))
                    .when(self.code.side_open, |el| {
                        el.child(
                            div()
                                .relative()
                                .w(px(self.code.side_width))
                                .h_full()
                                .flex_shrink_0()
                                .border_r_1()
                                .border_color(theme.border)
                                .child(self.code_side_panel(cx, &theme))
                                .child(
                                    resize_handle::<CodeSideDrag, CodeSideDrag>(
                                        "code-side-handle",
                                        Axis::Horizontal,
                                    )
                                    .inside(HandleEdge::Trailing)
                                    .on_drag(CodeSideDrag, |drag, _, _, cx| {
                                        cx.new(|_| drag.clone())
                                    }),
                                ),
                        )
                    })
                    .child(self.code_work_area(cx, &theme))
                    .when(self.code.ai_open, |el| {
                        el.child(self.code_agent_pane(cx, &theme, viewport_width))
                    }),
            )
            .child(self.code_status_bar(cx, &theme));
        if self.code.prompt.is_some() {
            root = root.child(self.code_prompt_modal(cx));
        }
        if self.code.delete_pending.is_some() {
            root = root.child(self.code_delete_modal(cx));
        }
        if self.code.pending_close.is_some() {
            root = root.child(self.code_close_modal(cx));
        }
        if self.code.leave_action.is_some() {
            root = root.child(self.code_leave_modal(cx));
        }
        if self.workspace_form_open {
            root = root.child(self.workspace_modal(cx));
        }
        if self.code.outside_prompt.is_some() {
            root = root.child(self.code_outside_modal(cx));
        }
        if self
            .code
            .media
            .as_ref()
            .is_some_and(|session| session.info_open)
        {
            root = root.child(self.code_media_info_modal(cx));
        }
        // 智能体列里的任务列表 / 详情 / 日志复用任务台的面板，它们打开的模态层
        // （删除确认、批量删除、全屏日志 / 结果）同样挂在编程模式根上：整页模式
        // 不再经过 `render.rs` 的窗口级模态层。
        if self.task_delete_pending.is_some() {
            root = root.child(self.task_delete_modal(cx));
        }
        if self.event_fullscreen.is_some() {
            root = root.child(self.event_fullscreen_modal(cx));
        }
        if self.event_clean.is_some() {
            root = root.child(self.event_clean_modal(cx));
        }
        if self.task_pane.result_fullscreen {
            root = root.child(self.task_result_fullscreen_modal(cx));
        }
        if self.task_pane.panel_fullscreen {
            root = root.child(self.task_panel_fullscreen_modal(cx));
        }
        if self.task_batch_delete_pending {
            root = root.child(self.task_batch_delete_modal(cx));
        }
        root.into_any_element()
    }

    fn code_work_area(&self, cx: &mut Context<Self>, theme: &Theme) -> AnyElement {
        v_flex()
            .flex_1()
            .min_w(px(0.))
            .h_full()
            .min_h(px(0.))
            .child(self.code_editor_pane(cx, theme))
            .when(self.code.terminal_open, |el| {
                el.child(self.code_terminal_pane(cx, theme))
            })
            .into_any_element()
    }

    fn code_side_panel(&self, cx: &mut Context<Self>, theme: &Theme) -> AnyElement {
        match self.code.view {
            CodeView::Explorer => self.code_explorer_panel(cx, theme),
            CodeView::Search => self.code_search_panel(cx, theme),
            CodeView::Source => self.code_source_panel(cx, theme),
        }
    }
}
