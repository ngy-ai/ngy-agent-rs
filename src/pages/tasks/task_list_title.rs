//! 任务列表的标题栏：标题 + 数量在左，折叠全部、刷新与批量删除在右
//! （源 `TaskToolbarActions.jsx`；没勾选时删除按钮禁用）。
//!
//! 从 `task_list.rs` 拆出（单文件体量规则）：任务列表本体在 `task_list.rs`，
//! 标题栏的控件与后续的编程模式会话切换器都在这里。

use crate::*;

impl Shell {
    pub(crate) fn task_list_title(
        &self,
        theme: &Theme,
        weak: WeakEntity<Self>,
        total: usize,
    ) -> AnyElement {
        let lang = self.lang;
        let collapse_target = weak.clone();
        let refresh_target = weak.clone();
        let delete_target = weak;
        let has_expanded = self.task_pane.expanded_task.is_some();
        h_flex()
            .items_center()
            .justify_between()
            .gap_2()
            .pb_1()
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(tr(lang, "taskListTitle")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(total.to_string()),
                    ),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap_1()
                    .child(
                        Button::new("task-collapse-all")
                            .ghost()
                            .compact()
                            .icon(gpui_kit::assets::IconName::ChevronsDownUp)
                            .tooltip(tr(lang, "detailSectionCollapse"))
                            .opacity(if has_expanded { 1. } else { 0.4 })
                            .on_click(move |_, _, cx| {
                                let target = collapse_target.clone();
                                let _ = target.update(cx, |this, cx| {
                                    this.collapse_all_task_details();
                                    cx.notify();
                                });
                            }),
                    )
                    .child(
                        Button::new("task-refresh")
                            .ghost()
                            .compact()
                            .icon(gpui_kit::assets::IconName::RefreshCw)
                            .tooltip(tr(lang, "taskListRefresh"))
                            .on_click(move |_, _, cx| {
                                let target = refresh_target.clone();
                                let _ = target.update(cx, |this, cx| {
                                    this.refresh_tasks();
                                    cx.notify();
                                });
                            }),
                    )
                    .child(
                        Button::new("task-batch-delete")
                            .ghost()
                            .compact()
                            .icon(gpui_kit::assets::IconName::Trash)
                            .tooltip(tr(lang, "taskListBatchDelete"))
                            .on_click(move |_, _, cx| {
                                let target = delete_target.clone();
                                let _ = target.update(cx, |this, cx| {
                                    this.open_task_batch_delete();
                                    cx.notify();
                                });
                            }),
                    ),
            )
            .into_any_element()
    }
}
