//! 工作台壳层（默认首页）：底部状态栏、左下「工作台」开关、右侧停靠面板与配置入口。
//!
//! 默认进入任务台且不显示左侧导航，最右侧默认展开资源管理面板；状态栏左侧的
//! 工作台按钮显示或隐藏任务台的左侧会话列（会话列表），智能体按钮显隐任务面板
//! （任务列表与任务窗口），文件编辑区按钮显隐停靠态的文件列；智能体按钮后面的
//! 配置按钮切到管理页（左侧导航 + 概览），再次点击回到任务台工作台；工具按钮在
//! 窗口最右侧挂起对应面板，再次点击隐藏。

use gpui_kit::Hsla;
use gpui_kit::assets::IconName;
use gpui_kit::component::Sizable as _;

mod geometry;
mod state;

use crate::pages::code::CodeView;
use crate::*;

pub(crate) use geometry::*;
pub(crate) use state::*;

/// 状态栏右侧可打开的四个面板，图标与标题复用编程模式的同一套文案键。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum WorkbenchPanel {
    #[default]
    Explorer,
    Search,
    Source,
    Terminal,
}

impl WorkbenchPanel {
    pub(crate) fn id(self) -> &'static str {
        match self {
            WorkbenchPanel::Explorer => "status-panel-explorer",
            WorkbenchPanel::Search => "status-panel-search",
            WorkbenchPanel::Source => "status-panel-source",
            WorkbenchPanel::Terminal => "status-panel-terminal",
        }
    }

    pub(crate) fn icon(self) -> IconName {
        match self {
            WorkbenchPanel::Explorer => IconName::FolderOpen,
            WorkbenchPanel::Search => IconName::Search,
            WorkbenchPanel::Source => IconName::GitBranch,
            WorkbenchPanel::Terminal => IconName::SquareTerminal,
        }
    }

    pub(crate) fn label(self, lang: Lang) -> &'static str {
        tr(
            lang,
            match self {
                WorkbenchPanel::Explorer => "codeViewExplorer",
                WorkbenchPanel::Search => "codeViewSearch",
                WorkbenchPanel::Source => "codeViewSource",
                WorkbenchPanel::Terminal => "codeViewTerminal",
            },
        )
    }
}

fn status_bar_button(
    id: &'static str,
    icon: IconName,
    tooltip: &'static str,
    active: bool,
    active_color: Hsla,
    listener: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Button {
    // 26px 高的状态栏按工具栏用 small（24px）图标按钮；默认 medium 是 32px，
    // 会撑出状态栏并被窗口底边裁掉。激活态只换图标颜色，不铺填充块。
    let button = Button::new(id)
        .small()
        .compact()
        .ghost()
        .icon(icon)
        .tooltip(tooltip);
    let button = if active {
        button.text_color(active_color)
    } else {
        button
    };
    button.on_click(listener)
}

impl Shell {
    /// 任务台里切换工作区 / 会话后，把右侧停靠面板的代码上下文跟到当前工作区。
    /// 只有根目录真的换了才换（同工作区切会话不重读），并按当前打开的面板
    /// 补上需要随根目录刷新的东西（版本控制的 git 状态、终端会话）；编辑区
    /// 页签跟着搬过去，不因换工作区关闭（ADR-185）。整页编程模式有自己的
    /// 工作区上下文，不在这里动。
    pub(crate) fn sync_workbench_workspace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.code.open {
            return;
        }
        let Some(panel) = self.workbench.right_panel else {
            return;
        };
        let Some(workspace) = self.workbench_workspace() else {
            return;
        };
        if self.code.root.is_some() && self.code.workspace_id == workspace.workspace_id {
            return;
        }
        match self.retarget_docked_code_workspace(&workspace.workspace_id, window, cx) {
            Ok(()) => {
                self.workbench.dock_note = None;
                match panel {
                    WorkbenchPanel::Source => self.refresh_code_git(cx),
                    WorkbenchPanel::Terminal => {
                        self.code.terminal_open = true;
                        if self.code.terminal.is_none() {
                            self.start_code_terminal(cx);
                        }
                    }
                    WorkbenchPanel::Explorer | WorkbenchPanel::Search => {}
                }
            }
            Err(error) => {
                // 新根打不开时保留旧上下文与编辑区，只把原因写进提示；切回
                // 能打开的工作区仍会正常换根。
                self.workbench.dock_note = Some(error);
            }
        }
        cx.notify();
    }

    /// 状态栏右侧工具按钮：打开对应面板，或再次点击收起。
    pub(crate) fn toggle_workbench_panel(
        &mut self,
        panel: WorkbenchPanel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.workbench.management_view {
            self.enter_task_workbench();
        }
        if self.workbench.right_panel == Some(panel) {
            self.workbench.right_panel = None;
            self.workbench.dock_note = None;
            cx.notify();
            return;
        }
        let Some(workspace) = self.workbench_workspace() else {
            self.release_code_context();
            self.workbench.right_panel = Some(panel);
            self.workbench.dock_note = Some(tr(self.lang, "workspaceListEmpty").to_string());
            cx.notify();
            return;
        };
        let need_prepare = self.code.open
            || self.code.root.is_none()
            || self.code.workspace_id != workspace.workspace_id;
        if need_prepare
            && let Err(error) =
                self.prepare_code_context(&workspace.workspace_id, false, false, window, cx)
        {
            self.workbench.right_panel = Some(panel);
            self.workbench.dock_note = Some(error);
            cx.notify();
            return;
        }
        self.workbench.dock_note = None;
        self.workbench.right_panel = Some(panel);
        match panel {
            WorkbenchPanel::Explorer => self.code.view = CodeView::Explorer,
            WorkbenchPanel::Search => self.code.view = CodeView::Search,
            WorkbenchPanel::Source => {
                self.code.view = CodeView::Source;
                self.refresh_code_git(cx);
            }
            WorkbenchPanel::Terminal => {
                self.code.terminal_open = true;
                if self.code.terminal.is_none() {
                    self.start_code_terminal(cx);
                }
                if let Some(focus) = self.code.terminal_focus.clone() {
                    window.focus(&focus, cx);
                }
            }
        }
        cx.notify();
    }

    /// 窗口底部状态栏：左侧工作台开关、智能体、文件编辑区与配置入口，右侧工具面板按钮。
    pub(crate) fn workbench_status_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let lang = self.lang;
        let management = self.workbench.management_view;
        let session_pane_active = !management && self.workbench.session_pane_visible;
        let file_pane_active = workbench_file_column_visible(
            management,
            self.workbench.right_panel,
            self.workbench.dock_note.as_deref(),
            self.active_tab_ref().is_some(),
            self.workbench.file_pane_visible,
        );

        let home_target = weak.clone();
        let home_active = !management && self.page == Page::Tasks;
        let home_button = status_bar_button(
            "status-home",
            IconName::House,
            tr(lang, "menuTasks"),
            home_active,
            theme.primary,
            move |_, _, cx| {
                let target = home_target.clone();
                let _ = target.update(cx, |this, cx| {
                    this.open_task_home(cx);
                });
            },
        );

        let workbench_target = weak.clone();
        let workbench_button = status_bar_button(
            "status-workbench",
            IconName::LayoutDashboard,
            tr(lang, "navGroupWorkspace"),
            session_pane_active,
            theme.primary,
            move |_, _, cx| {
                let target = workbench_target.clone();
                let _ = target.update(cx, |this, cx| {
                    this.toggle_workbench_session_pane(cx);
                });
            },
        );

        let agents_target = weak.clone();
        let agents_button = status_bar_button(
            "status-agents",
            IconName::Sparkles,
            tr(lang, "menuAgents"),
            !management && self.workbench.console_pane_visible,
            theme.primary,
            move |_, _, cx| {
                let target = agents_target.clone();
                let _ = target.update(cx, |this, cx| {
                    this.toggle_workbench_console_pane(cx);
                });
            },
        );

        let file_target = weak.clone();
        let file_button = status_bar_button(
            "status-file-pane",
            IconName::FileText,
            tr(lang, "guiFileEditorPane"),
            file_pane_active,
            theme.primary,
            move |_, window, cx| {
                let target = file_target.clone();
                let _ = target.update(cx, |this, cx| {
                    this.toggle_workbench_file_pane(window, cx);
                });
            },
        );

        let config_target = weak.clone();
        let config_button = status_bar_button(
            "status-config",
            IconName::Settings,
            tr(lang, "menuOverview"),
            management,
            theme.primary,
            move |_, _, cx| {
                let target = config_target.clone();
                let _ = target.update(cx, |this, cx| {
                    this.toggle_management_overview(cx);
                });
            },
        );

        let mut right = h_flex().items_center().gap_1();
        for panel in [
            WorkbenchPanel::Explorer,
            WorkbenchPanel::Search,
            WorkbenchPanel::Source,
            WorkbenchPanel::Terminal,
        ] {
            let target = weak.clone();
            let active = !management && self.workbench.right_panel == Some(panel);
            right = right.child(status_bar_button(
                panel.id(),
                panel.icon(),
                panel.label(lang),
                active,
                theme.primary,
                move |_, window, cx| {
                    let target = target.clone();
                    let _ = target.update(cx, |this, cx| {
                        this.toggle_workbench_panel(panel, window, cx);
                    });
                },
            ));
        }

        h_flex()
            .w_full()
            .h(px(WORKBENCH_STATUS_BAR_HEIGHT))
            .flex_shrink_0()
            .items_center()
            .justify_between()
            .gap_2()
            .px_2()
            .border_t_1()
            .border_color(theme.status_bar_border)
            .bg(theme.status_bar)
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(
                h_flex()
                    .items_center()
                    .gap_1()
                    .child(home_button)
                    .child(workbench_button)
                    .child(agents_button)
                    .child(file_button)
                    .child(config_button),
            )
            .child(right)
            .into_any_element()
    }

    /// 会话列当前实际宽度：按当前窗口与右侧停靠面板 / 文件列夹一次。渲染
    /// 和拖动夹取都用这同一个值；`render` 还要拿它算中间任务台剩下的宽度。
    pub(crate) fn workbench_session_column_width(
        &self,
        viewport_width: f32,
        mins: WorkbenchMins,
    ) -> f32 {
        let right_reserved = self.session_pane_right_budget(viewport_width, mins);
        clamp_session_pane_width(
            self.workbench.session_pane_width,
            viewport_width,
            right_reserved,
            mins,
        )
    }

    /// 会话列右侧已经占用的固定列宽（停靠面板 + 文件列，按当前窗口夹一次）。
    /// 会话列拖动夹取时用它，跟随右侧两列当前的实际宽度（ADR-136）。
    pub(crate) fn session_pane_right_budget(
        &self,
        viewport_width: f32,
        mins: WorkbenchMins,
    ) -> f32 {
        let management_view = self.workbench.management_view;
        // 这里在求会话列自己的上限，会话列不属于「右侧固定列」，夹取时按 0 计：
        // 扣掉它会把上限再缩一圈，拖动会话列时反而先撞到自己的下限（ADR-188）。
        let file_reserved = self.workbench_file_column_reserved(viewport_width, 0., mins);
        let dock_width = if !management_view && self.workbench.right_panel.is_some() {
            clamp_dock_width(
                self.workbench.dock_width,
                viewport_width,
                0.,
                mins,
                file_reserved,
            )
        } else {
            0.
        };
        let file_visible = dock_width > 0.
            && workbench_file_column_visible(
                management_view,
                self.workbench.right_panel,
                self.workbench.dock_note.as_deref(),
                self.active_tab_ref().is_some(),
                self.workbench.file_pane_visible,
            );
        if file_visible {
            let file_width = match self.workbench.file_column_width {
                // 自动 1:1 模式下文件列会跟着会话列增宽一起缩到最窄；上限只预留它
                // 的最窄宽度，否则拿当前一半算会话列上限会把上限算死（ADR-237）。
                None => mins.file,
                Some(width) => clamp_file_column_width(width, viewport_width, 0., dock_width, mins),
            };
            dock_width + file_width
        } else {
            dock_width
        }
    }

    /// 停靠态文件列当前实际占用的宽度（不可见时为 0）。文件列宽度先按停靠面板最窄
    /// 夹一次，剩下的宽度再交给 `clamp_dock_width` 从停靠面板上限里扣掉：文件列打开时
    /// 拖停靠分隔线，中间任务台仍保住 `mins.console`（ADR-146）。自动 1:1 模式会
    /// 随剩余空间缩到最窄，预留它自己的下限即可（ADR-237）。
    pub(crate) fn workbench_file_column_reserved(
        &self,
        viewport_width: f32,
        session_width: f32,
        mins: WorkbenchMins,
    ) -> f32 {
        if workbench_file_column_visible(
            self.workbench.management_view,
            self.workbench.right_panel,
            self.workbench.dock_note.as_deref(),
            self.active_tab_ref().is_some(),
            self.workbench.file_pane_visible,
        ) {
            file_column_reserved_for_panels(
                self.workbench.file_column_width,
                viewport_width,
                session_width,
                mins.dock,
                mins,
            )
        } else {
            0.
        }
    }

    /// 停靠态文件列当前实际宽度（ADR-237）：默认 `None` 自动与智能体区 1:1 平分
    /// 剩余空间，拖动或最大化后定下的 `Some(width)` 按窗口夹取。
    pub(crate) fn workbench_file_pane_width(
        &self,
        viewport_width: f32,
        session_width: f32,
        dock_width: f32,
        mins: WorkbenchMins,
    ) -> f32 {
        center_file_pane_width(
            self.workbench.file_column_width,
            viewport_width,
            session_width,
            dock_width,
            mins,
        )
    }

    /// 窗口变宽（包括右上角最大化）时重分中间两栏（ADR-237）：最左侧工作台面板与
    /// 最右侧资源管理面板的宽度保持不变，智能体区与文件编辑区拿剩余空间——两栏都
    /// 不超过新剩余一半时各占一半；原本已超过一半的那一栏保持宽度，其余给另一栏。
    /// 文件编辑区不可见（没有页签或被收起）时没有两栏比例可分，保留原状态。
    pub(crate) fn rebalance_workbench_center_panes(
        &mut self,
        old_width: f32,
        new_width: f32,
        scale_factor: f32,
    ) {
        if self.workbench.management_view {
            return;
        }
        let file_visible = workbench_file_column_visible(
            self.workbench.management_view,
            self.workbench.right_panel,
            self.workbench.dock_note.as_deref(),
            self.active_tab_ref().is_some(),
            self.workbench.file_pane_visible,
        );
        if !file_visible {
            return;
        }
        let mins = workbench_mins(scale_factor);
        let session_visible =
            workbench_session_column_visible(false, self.page, self.workbench.session_pane_visible);
        let old_session = if session_visible {
            self.workbench_session_column_width(old_width, mins)
        } else {
            0.
        };
        let old_file_reserved = self.workbench_file_column_reserved(old_width, old_session, mins);
        let old_dock = clamp_dock_width(
            self.workbench.dock_width,
            old_width,
            old_session,
            mins,
            old_file_reserved,
        );
        let old_file = self.workbench_file_pane_width(old_width, old_session, old_dock, mins);
        let old_console = (old_width - old_session - old_file - old_dock).max(0.);
        // 左右固定列保持旧宽度：新增空间只分给中间的智能体区与文件编辑区。
        let available_new = (new_width - old_session - old_dock).max(0.);
        self.workbench.file_column_width =
            file_column_after_center_rebalance(old_console, old_file, available_new, mins);
    }

    /// 停靠面板左侧的文件列（ADR-124）：宽度按当前窗口与停靠面板夹取，
    /// 内容复用 `code_editor_pane`（页签、文本编辑器、媒体预览与文件信息卡）；
    /// Ctrl+S 在这一列里同样生效，不依赖整页编程模式的 root 监听；Ctrl+W 由
    /// `code_editor_pane` 自己处理，只在焦点位于文件编辑区时关闭当前页签。
    pub(crate) fn workbench_file_column(
        &self,
        cx: &mut Context<Self>,
        viewport_width: f32,
        session_width: f32,
        dock_width: f32,
        mins: WorkbenchMins,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let width = self.workbench_file_pane_width(viewport_width, session_width, dock_width, mins);
        let key_target = cx.weak_entity();
        let drag_target: WeakEntity<Self> = cx.weak_entity();
        v_flex()
            .id("workbench-file-column")
            .relative()
            .w(px(width))
            .h_full()
            .min_h(px(0.))
            .min_w(px(0.))
            .flex_shrink_0()
            .bg(theme.background)
            .on_drag_move::<FileColumnDrag>(move |event, window, cx| {
                // 文件列的右边缘与停靠面板的左边缘相邻：容器右边缘减指针就是
                // 文件列的新宽度，左侧任务台由同一行的弹性正文吸收变化（ADR-135）。
                let width = clamp_file_column_width(
                    (event.bounds.right() - event.event.position.x).as_f32(),
                    viewport_width,
                    session_width,
                    dock_width,
                    mins,
                );
                let target = drag_target.clone();
                let _ = target.update(cx, |this, cx| {
                    if this.workbench.file_column_width != Some(width) {
                        this.workbench.file_column_width = Some(width);
                        cx.notify();
                    }
                });
                window.refresh();
            })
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
            .child(self.code_editor_pane(cx, &theme))
            // 手柄排在正文之后，和停靠面板同形：分隔线由它画、悬停出可拖指示，
            // 拖动改写 `file_column_width`。
            .child(
                resize_handle::<FileColumnDrag, FileColumnDrag>(
                    "workbench-file-handle",
                    Axis::Horizontal,
                )
                .inside(HandleEdge::Leading)
                .on_drag(FileColumnDrag, |drag, _, _, cx| cx.new(|_| drag.clone())),
            )
            .into_any_element()
    }

    /// 右侧停靠面板：资源管理 / 搜索 / 版本控制 / 终端。
    ///
    /// 宽度来自 `workbench.dock_width`，渲染时再按当前窗口宽夹一次（窗口缩小时
    /// 停靠面板跟着让出空间，不必等下一次拖动）。左边缘挂着 `resize_handle`
    /// （ADR-118）：分隔线由它画，悬停出可拖指示，拖动由 `render.rs` 的
    /// `on_drag_move` 换算成宽度。
    pub(crate) fn workbench_dock(
        &self,
        cx: &mut Context<Self>,
        viewport_width: f32,
        session_width: f32,
        mins: WorkbenchMins,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let Some(panel) = self.workbench.right_panel else {
            return div().into_any_element();
        };
        let body: AnyElement = if let Some(note) = &self.workbench.dock_note {
            v_flex()
                .p_3()
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(note.clone()),
                )
                .into_any_element()
        } else {
            match panel {
                WorkbenchPanel::Explorer => self.code_explorer_panel(cx, &theme),
                WorkbenchPanel::Search => self.code_search_panel(cx, &theme),
                WorkbenchPanel::Source => self.code_source_panel(cx, &theme),
                WorkbenchPanel::Terminal => self.code_terminal_pane(cx, &theme),
            }
        };
        let file_reserved =
            self.workbench_file_column_reserved(viewport_width, session_width, mins);
        let width = clamp_dock_width(
            self.workbench.dock_width,
            viewport_width,
            session_width,
            mins,
            file_reserved,
        );
        v_flex()
            .id("workbench-dock")
            .relative()
            .w(px(width))
            .h_full()
            .min_h(px(0.))
            .flex_shrink_0()
            .bg(theme.background)
            .child(body)
            // 手柄排在正文之后：面板正文自己铺 `bg(theme.background)`，先画的手柄
            // 会被它的底色盖住（实拍里分隔线没出现）；绝对定位只管位置，不管层级。
            .child(
                resize_handle::<DockDrag, DockDrag>("workbench-dock-handle", Axis::Horizontal)
                    .inside(HandleEdge::Leading)
                    .on_drag(DockDrag, |drag, _, _, cx| cx.new(|_| drag.clone())),
            )
            .into_any_element()
    }
}
