//! The window's `Render` impl: takes colors before borrowing `cx` mutably, sizes
//! the frame to the viewport, draws sidebar and body, and hangs every window-level
//! modal layer on the root (ADR-068/101).

use crate::*;

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
        // 编程模式（ADR-111）：整页盖住侧栏与任务台，模态层由 `code_page` 自带，
        // 不挂下面的窗口级模态层。
        if self.code.open {
            return div()
                .relative()
                .w(viewport.width)
                .h(viewport.height)
                .bg(background)
                .text_color(foreground)
                .child(self.code_page(cx));
        }
        let show_sidebar = self.workbench.management_view;
        let show_dock = !self.workbench.management_view && self.workbench.right_panel.is_some();
        let mut content = h_flex()
            .flex_1()
            .min_h(px(0.))
            .w_full()
            .items_stretch();
        if show_sidebar {
            content = content.child(self.sidebar(cx));
        }
        // 工作台与任务台都画正文：左侧会话列的显隐由任务台内部按
        // `workbench.session_pane_visible` 决定，状态栏按钮不再收起整页。
        if show_dock {
            // 正文与停靠面板同在一个行容器里：拖分隔线时用容器的右边缘减指针，
            // 就是停靠面板的新宽度（ADR-118）。行容器自己带 `on_drag_move`，
            // 指针拖出窗口也照样收到后续移动。
            let body = self.body(cx);
            let dock = self.workbench_dock(cx, viewport.width.as_f32());
            let weak: WeakEntity<Self> = cx.weak_entity();
            content = content.child(
                h_flex()
                    .id("workbench-dock-row")
                    .flex_grow(1.)
                    .flex_basis(px(0.))
                    .min_w(px(0.))
                    .min_h(px(0.))
                    .h_full()
                    .items_stretch()
                    .on_drag_move::<DockDrag>(move |event, window, cx| {
                        let width = clamp_dock_width(
                            (event.bounds.right() - event.event.position.x).as_f32(),
                            event.bounds.size.width.as_f32(),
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
                    .child(body)
                    .child(dock),
            );
        } else {
            content = content.child(self.body(cx));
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
        // 模型页的同一对层（ADR-079）。顺序与上面一致：表单在下、确认在上，两者互斥。
        // 这两层的遮罩可以点：点卡片以外的地方即收起（用户指定），卡片自己 `occlude`。
        if self.model_form_open {
            frame = frame.child(self.model_modal(cx));
        }
        if self.model_delete_pending.is_some() {
            frame = frame.child(self.model_delete_modal(cx));
        }
        // MCP 页的同一对层（用户指定模态交互）：表单在下、确认在上，两者互斥；
        // 遮罩可以点，卡片自己 `occlude`。连接测试的结果层画在最上面。
        if self.mcp_form_open {
            frame = frame.child(self.mcp_modal(cx));
        }
        if self.mcp_delete_pending.is_some() {
            frame = frame.child(self.mcp_delete_modal(cx));
        }
        if self.mcp_probe.is_some() {
            frame = frame.child(self.mcp_probe_modal(cx));
        }
        // 智能体页的同一对层（ADR-108）：表单在下、确认在上，两者互斥；遮罩可以点，
        // 卡片自己 `occlude`（与工作区页 ADR-083 同一形状）。
        if self.agent_form_open {
            frame = frame.child(self.agent_modal(cx));
        }
        if self.agent_delete_pending.is_some() {
            frame = frame.child(self.agent_delete_modal(cx));
        }
        // 工作区页的同一对层（ADR-082）：表单在下、确认在上，两者互斥；遮罩可以点，
        // 卡片自己 `occlude`（与模型页 ADR-079 同一形状）。
        if self.workspace_form_open {
            frame = frame.child(self.workspace_modal(cx));
        }
        if self.workspace_delete_pending.is_some() {
            frame = frame.child(self.workspace_delete_modal(cx));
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
        // 任务台的两层：删除确认、事件明细的全屏查看。遮罩都可以点，卡片自己
        // `occlude`；删除确认在上（全屏开着时先处理确认层）。
        if self.task_delete_pending.is_some() {
            frame = frame.child(self.task_delete_modal(cx));
        }
        if self.event_fullscreen {
            frame = frame.child(self.event_fullscreen_modal(cx));
        }
        // 任务结果的全屏阅读层（`TaskResultPanel` 的 `ResultOverlay`）：挂在
        // 窗口根上，盖住整条任务台；它的状态在切任务时复位，所以不会指向旧答案。
        if self.task_pane.result_fullscreen {
            frame = frame.child(self.task_result_fullscreen_modal(cx));
        }
        // 定时任务页的两层：表单与删除确认，遮罩都可以点，卡片自己 `occlude`；
        // 表单在下、确认在上，两者互斥。
        if self.schedule_form_open {
            frame = frame.child(self.schedule_modal(cx));
        }
        if self.schedule_delete_pending.is_some() {
            frame = frame.child(self.schedule_delete_modal(cx));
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
        // 工作台右侧停靠面板复用了代码页的面板，新建/重命名与删除确认层同样
        // 挂在窗口根上（整页编程模式自己挂，这里只在停靠态补挂）。
        if !self.code.open && self.workbench.right_panel.is_some() {
            if self.code.prompt.is_some() {
                frame = frame.child(self.code_prompt_modal(cx));
            }
            if self.code.delete_pending.is_some() {
                frame = frame.child(self.code_delete_modal(cx));
            }
        }
        frame
    }
}
