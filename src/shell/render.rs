//! The window's `Render` impl: takes colors before borrowing `cx` mutably, sizes
//! the frame to the viewport, draws sidebar and body, and hangs every window-level
//! modal layer on the root (ADR-068/101).

use crate::*;

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // 切换任务后把日志搜索框清空（`select_task` 没有窗口参数，留到这一帧）。
        self.apply_event_filter_reset(window, cx);
        // HTML 预览是压在 GPUI 画布上的原生子窗口（ADR-147）：只要这一帧不画
        // 它（切回源码 / 别的页签 / 收起文件列 / 离开代码页），就显式藏起来。
        if !self.code_html_preview_shown() {
            self.hide_code_html_preview();
        }
        // 颜色先取出来（`Hsla` 是 Copy）：下面 `sidebar` / `body` 要 `cx` 的可变借用，
        // 与 `cx.theme()` 借出的那一个不能同时活着。
        let background = cx.theme().background;
        let foreground = cx.theme().foreground;
        // 这一层不是窗口根：真正的窗口根是 gpui-kit `Root`（gpui-base）包在外面的
        // `div().size_full()`，`stretch_auto_size_to_fill` 只够得到那个根，够不到
        // 这里。这一层留空（auto）会退化成「按内容」高度，下面 `h_flex().size_full()`
        // 的 `height: 100%` 就没有确定的父尺寸可解析，整棵树的 `flex_1` / `h_full`
        // 链条全部失效（任务台的 composer 就是这么被推出窗外的）。所以直接注入视口
        // 像素尺寸，给这层一个确定的高度；窗口尺寸一变 `render` 会重跑（见
        // `follow_window_width`），像素尺寸跟着视口一起更新。
        let viewport = window.viewport_size();
        // 中间任务台 / 文件列 / 停靠面板的最小宽度都按屏幕物理像素 300 算
        // （ADR-143/147）：高 DPI 下 gpui 的逻辑像素会被放大，夹取前按窗口缩放因子
        // 折成逻辑像素。
        let mins = workbench_mins(window.scale_factor());
        // 编程模式（ADR-111）：整页盖住侧栏与任务台，模态层由 `code_page` 自带，
        // 不挂下面的窗口级模态层。
        if self.code.open {
            let mut frame = div()
                .relative()
                .w(viewport.width)
                .h(viewport.height)
                .bg(background)
                .text_color(foreground)
                .child(self.code_page(viewport.width.as_f32(), window, cx));
            if self.task_prompt_visible() {
                frame = frame.child(self.task_prompt_modal(cx));
            }
            if self.reasoning_translation.needs_model {
                frame = frame.child(self.translation_needs_model_modal(cx));
            }
            return frame;
        }
        let show_sidebar = self.workbench.management_view;
        let show_dock = !self.workbench.management_view && self.workbench.right_panel.is_some();
        let show_session_column = workbench_session_column_visible(
            self.workbench.management_view,
            self.page,
            self.workbench.session_pane_visible,
        );
        let mut content = h_flex().flex_1().min_h(px(0.)).w_full().items_stretch();
        if show_sidebar {
            content = content.child(self.sidebar(cx));
        }
        // 工作台列（ADR-125）：像右侧停靠面板一样独占窗口一列，画在页面正文之外，
        // 整列从窗口顶部延伸到底部状态栏上方；页面标题只覆盖中间的任务台区域。
        if show_session_column {
            content =
                content.child(self.workbench_session_column(cx, viewport.width.as_f32(), mins));
        }
        // 中间任务台（「智能体」面板）的实际宽度：整窗扣掉左侧栏（管理页才有）、
        // 工作台会话列、文件列与停靠面板。任务行据此决定元信息内联还是收起（ADR-151）。
        let viewport_width = viewport.width.as_f32();
        let sidebar_width = if show_sidebar { SIDEBAR_WIDTH } else { 0. };
        let session_width = if show_session_column {
            self.workbench_session_column_width(viewport_width, mins)
        } else {
            0.
        };
        // 工作台与任务台都画正文：会话列已改由上面单独挂列，正文只剩任务台面板。
        if show_dock {
            // 正文、文件列与停靠面板同在一个行容器里：拖分隔线时用容器的右边缘减
            // 指针，就是停靠面板的新宽度（ADR-118）。行容器自己带 `on_drag_move`，
            // 指针拖出窗口也照样收到后续移动。
            // 文件列打开时它和停靠面板同在一行：先扣掉文件列宽度，停靠面板上限才不会
            // 把中间任务台压垮（ADR-146）。
            let file_reserved =
                self.workbench_file_column_reserved(viewport_width, session_width, mins);
            let dock_width = clamp_dock_width(
                self.workbench.dock_width,
                viewport_width,
                session_width,
                mins,
                file_reserved,
            );
            let file_visible = workbench_file_column_visible(
                self.workbench.management_view,
                self.workbench.right_panel,
                self.workbench.dock_note.as_deref(),
                self.active_tab_ref().is_some(),
                self.workbench.file_pane_visible,
            );
            let file_width = if file_visible {
                self.workbench_file_pane_width(viewport_width, session_width, dock_width, mins)
            } else {
                0.
            };
            let console_width =
                (viewport_width - sidebar_width - session_width - file_width - dock_width).max(0.);
            let body = self.body(cx, console_width);
            let file_column = if file_visible {
                Some(self.workbench_file_column(
                    cx,
                    viewport_width,
                    session_width,
                    dock_width,
                    mins,
                ))
            } else {
                None
            };
            let dock = self.workbench_dock(cx, viewport_width, session_width, mins);
            let weak: WeakEntity<Self> = cx.weak_entity();
            let mut row = h_flex()
                .id("workbench-dock-row")
                .flex_grow(1.)
                .flex_basis(px(0.))
                .min_w(px(0.))
                .min_h(px(0.))
                .h_full()
                .items_stretch()
                .on_drag_move::<DockDrag>(move |event, window, cx| {
                    // `event.bounds` 是这个行容器自己的边界，不代表整窗宽：会话列
                    // （ADR-125）挂在行容器外面，拿行宽当窗口宽会让 `clamp_dock_width`
                    // 再扣一次会话列，中间任务台就停在 590 而不是 350 / 300（ADR-140/142）。
                    // 夹取按整窗宽度算，与渲染时的 `dock_width` 保持同一基准。
                    let width = clamp_dock_width(
                        (event.bounds.right() - event.event.position.x).as_f32(),
                        viewport_width,
                        session_width,
                        mins,
                        file_reserved,
                    );
                    let target = weak.clone();
                    let _ = target.update(cx, |this, cx| {
                        if this.workbench.dock_width != width {
                            this.workbench.dock_width = width;
                            cx.notify();
                        }
                    });
                    window.refresh();
                })
                .child(body);
            if let Some(file_column) = file_column {
                row = row.child(file_column);
            }
            content = content.child(row.child(dock));
        } else {
            let console_width = (viewport_width - sidebar_width - session_width).max(0.);
            content = content.child(self.body(cx, console_width));
        }
        let mut frame = div()
            .relative()
            .w(viewport.width)
            .h(viewport.height)
            .bg(background)
            .text_color(foreground)
            .child(
                v_flex()
                    .size_full()
                    .min_h(px(0.))
                    .child(content)
                    .child(self.workbench_status_bar(cx)),
            );
        // 模态层挂在窗口**根**上（ADR-068）：页面自己的 `overflow` 容器会把
        // `absolute` 的子元素裁在自己那一块里，只有这一层是整扇窗。
        if self.provider_form_open {
            frame = frame.child(self.provider_modal(cx));
        }
        // 删除确认也是模态层，且挂在表单之后：两个都开时它在上层。
        if self.provider_delete_pending.is_some() {
            frame = frame.child(self.provider_delete_modal(cx));
        }
        if self.provider_view.is_some() {
            frame = frame.child(self.provider_view_modal(cx));
        }
        // 黑名单的同一对层（ADR-075）：表单开着就不该有删除确认，所以两者互斥，
        // 顺序只是与上面保持一致。遮罩可以点，卡片自己 `occlude`（ADR-091 同一形状）。
        if self.deny_form_open {
            frame = frame.child(self.deny_modal(cx));
        }
        if self.deny_delete_pending.is_some() {
            frame = frame.child(self.deny_delete_modal(cx));
        }
        // 白名单的同一对层（ADR-077）。顺序与上面一致：表单在下、确认在上，两者互斥；
        // 遮罩可以点，卡片自己 `occlude`（ADR-091 同一形状）。
        if self.permission_form_open {
            frame = frame.child(self.permission_modal(cx));
        }
        if self.permission_delete_pending.is_some() {
            frame = frame.child(self.permission_delete_modal(cx));
        }
        // 模型页的三层（ADR-079 / ADR-326）：表单、移除确认、只读查看。三者互斥；
        // 遮罩都可以点，点卡片以外的地方即收起（用户指定），卡片自己 `occlude`。
        if self.model_form_open {
            frame = frame.child(self.model_modal(cx));
        }
        if self.model_delete_pending.is_some() {
            frame = frame.child(self.model_delete_modal(cx));
        }
        if self.model_view.is_some() {
            frame = frame.child(self.model_view_modal(cx));
        }
        // MCP 页的窗口层（用户指定模态交互）：表单、确认与只读查看互斥；
        // 遮罩可以点，卡片自己 `occlude`。连接测试的结果层画在最上面。
        if self.mcp_form_open {
            frame = frame.child(self.mcp_modal(cx));
        }
        if self.mcp_delete_pending.is_some() {
            frame = frame.child(self.mcp_delete_modal(cx));
        }
        if self.mcp_view.is_some() {
            frame = frame.child(self.mcp_view_modal(cx));
        }
        if self.mcp_probe.is_some() {
            frame = frame.child(self.mcp_probe_modal(cx));
        }
        // 智能体页的同一对层（ADR-108）：表单在下、确认在上，两者互斥；遮罩可以点，
        // 卡片自己 `occlude`（与工作区页 ADR-083 同一形状）。
        if self.agent_form_open {
            frame = frame.child(self.agent_modal(cx));
        }
        if self.agent_item_detail.is_some() {
            frame = frame.child(self.agent_item_detail_modal(cx));
        }
        if self.agent_delete_pending.is_some() {
            frame = frame.child(self.agent_delete_modal(cx));
        }
        if self.agent_view.is_some() {
            frame = frame.child(self.agent_view_modal(cx));
        }
        // 工作区页的同一对层（ADR-082）：表单在下、确认在上，两者互斥；遮罩可以点，
        // 卡片自己 `occlude`（与模型页 ADR-079 同一形状）。
        if self.workspace_form_open {
            frame = frame.child(self.workspace_modal(cx));
        }
        if self.workspace_delete_pending.is_some() {
            frame = frame.child(self.workspace_delete_modal(cx));
        }
        if self.workspace_view.is_some() {
            frame = frame.child(self.workspace_view_modal(cx));
        }
        // 任务台会话列的工作区右键菜单两层（ADR-112）：重命名输入、查看根路径。
        // 遮罩可以点，卡片自己 `occlude`，与工作区页的模态层同一形状。
        if self.workspace_menu.rename_workspace.is_some() {
            frame = frame.child(self.workspace_rename_modal(cx));
        }
        if self.workspace_menu.root_view.is_some() {
            frame = frame.child(self.workspace_root_view_modal(cx));
        }
        // 会话树的重命名 / 删除会话两层（源 `SessionTabs.jsx`）。
        if self.session_menu.rename_session.is_some() {
            frame = frame.child(self.session_rename_modal(cx));
        }
        if self.session_menu.delete_pending.is_some() {
            frame = frame.child(self.session_delete_modal(cx));
        }
        // 任务列表的批量删除确认层（源 `deleteTaskSelection` 的 window.confirm）。
        if self.task_batch_delete_pending {
            frame = frame.child(self.task_batch_delete_modal(cx));
        }
        // 记忆页的三层（ADR-084）：表单、移除确认、记忆设置。遮罩都可以点，卡片自己
        // `occlude`；三者互斥（开一个会收起另外两个），顺序只是与上面保持一致。
        if self.memory_form_open {
            frame = frame.child(self.memories_modal(cx));
        }
        if self.memory_delete_pending.is_some() || self.confirm_memory_batch {
            frame = frame.child(self.memories_delete_modal(cx));
        }
        if self.memory_config_open {
            frame = frame.child(self.memories_config_modal(cx));
        }
        // 技能页的添加模态层（ADR-105）：添加技能按钮打开，三条安装路径同层切换；
        // 遮罩可以点掉，卡片自己 `occlude`。它与移除确认层互斥。
        if self.skill_add_open {
            frame = frame.child(self.skill_add_modal(cx));
        }
        // 技能页的移除确认层（ADR-104）：遮罩可以点掉，卡片自己 `occlude`。
        if self.skill_delete_pending.is_some() {
            frame = frame.child(self.skill_delete_modal(cx));
        }
        if self.skill_view.is_some() {
            frame = frame.child(self.skill_view_modal(cx));
        }
        // 任务台的两层：删除确认、事件明细的全屏查看。遮罩都可以点，卡片自己
        // `occlude`；删除确认在上（全屏开着时先处理确认层）。
        if self.task_delete_pending.is_some() {
            frame = frame.child(self.task_delete_modal(cx));
        }
        if self.event_fullscreen.is_some() {
            frame = frame.child(self.event_fullscreen_modal(cx));
        }
        if self.event_clean.is_some() {
            frame = frame.child(self.event_clean_modal(cx));
        }
        // 任务结果的全屏阅读层（`TaskResultPanel` 的 `ResultOverlay`）：挂在
        // 窗口根上，盖住整条任务台；它的状态在切任务时复位，所以不会指向旧答案。
        if self.task_pane.result_fullscreen {
            frame = frame.child(self.task_result_fullscreen_modal(cx));
        }
        // 合并任务面板的全屏查看层（ADR-121）：任务详情 / 任务日志盖满整窗。
        if self.task_pane.panel_fullscreen {
            frame = frame.child(self.task_panel_fullscreen_modal(cx));
        }
        // 记忆查看层（ADR-321）：记忆页点行、任务日志 `Recalled memories`
        // 友好展示点记忆名都会打开它。放在事件全屏 / 任务面板全屏之后，才能盖住
        // 全屏里的日志；它与记忆页表单、删除确认、记忆设置互斥。
        if self.open_memory.is_some() {
            frame = frame.child(self.memory_view_modal(cx));
        }
        // 定时任务页的三层：表单、删除确认与只读查看，遮罩都可以点，卡片自己
        // `occlude`；三者互斥。
        if self.schedule_form_open {
            frame = frame.child(self.schedule_modal(cx));
        }
        if self.schedule_delete_pending.is_some() {
            frame = frame.child(self.schedule_delete_modal(cx));
        }
        if self.schedule_view.is_some() {
            frame = frame.child(self.schedule_view_modal(cx));
        }
        // 文件编辑器配置页的「添加」模态层（ADR-233）：遮罩点一下收起，卡片
        // 自己 `occlude`，与其它管理页表单同一形状。
        if self.file_editor_form.is_some() {
            frame = frame.child(self.file_editor_modal(cx));
        }
        // 工具详情模态层（ADR-110）：遮罩 + 居中卡片，卡片内是元信息、参数、
        // 测试输入与结果；点遮罩或关闭按钮收起。
        if self.tool_detail.is_some() {
            frame = frame.child(self.tool_detail_modal(cx));
        }
        // 工具测试的门禁确认（ADR-101）：源用 `window.confirm`，桌面端用窗口根
        // 模态层问同一句，确认前不进入运行态。
        if self.tool_test.confirm.is_some() {
            frame = frame.child(self.tool_test_confirm_modal(cx));
        }
        // 更新说明层（ADR-330）：更新条点「查看更新说明」打开，整篇 notes 在
        // 窗口根上只读展示；遮罩可点，卡片自己 `occlude`。
        if self.update_notes.is_some() {
            frame = frame.child(self.update_notes_modal(cx));
        }
        // 工作台右侧停靠面板复用了代码页的面板，新建/重命名与删除确认层同样
        // 挂在窗口根上（整页编程模式自己挂，这里只在停靠态补挂）。
        if !self.code.open && self.workbench.right_panel.is_some() {
            if self.code.prompt.is_some() {
                frame = frame.child(self.code_prompt_modal(cx));
            }
            if self.code.delete_pending.is_some() {
                frame = frame.child(self.code_delete_modal(cx));
            }
            // 工作区外文件的确认层（ADR-181 / ADR-183）也属于停靠态：红框里的编辑区
            // 与整页编程模式共用 `code_editor_pane`，拖入工作区外文件时
            // `outside_prompt` 会在这里挂上；只挂在 `code_page` 上时，停靠态
            // 的确认层会被静默吞掉，用户只看到页签没有出现。
            if self.code.outside_prompt.is_some() {
                frame = frame.child(self.code_outside_modal(cx));
            }
            // 音视频详情层同样属于停靠态编辑区；它画在窗口根上，不随窄列裁切。
            if self
                .code
                .media
                .as_ref()
                .is_some_and(|session| session.info_open)
            {
                frame = frame.child(self.code_media_info_modal(cx));
            }
        }
        // 运行中任务的确认 / 提问弹窗（ADR-210）：任务线程停在 `PromptBroker`
        // 上等用户回答，所以这一层画在所有页面模态层之上。
        if self.task_prompt_visible() {
            frame = frame.child(self.task_prompt_modal(cx));
        }
        if self.reasoning_translation.needs_model {
            frame = frame.child(self.translation_needs_model_modal(cx));
        }
        frame
    }
}
