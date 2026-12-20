//! The turn list: search box, twelve turns per page, and each turn's
//! 「更多操作」 menu at the right end of the row (`TaskRowActions.jsx`).
//!
//! The source's menu has six entries: copying the prompt, editing, re-running,
//! forking, reverting and deleting. Editing / re-running truncate from the turn
//! first; reverting opens the checkpoint-changes dialog (ADR-222).

use super::runtime::task_running_status;
use super::{TASK_PAGE_SIZE, apply_task_page};
use crate::*;
use gpui_kit::StyleRefinement;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::accordion::Accordion;

/// Statuses whose turn is still being written: the source disables edit, rerun,
/// fork and revert for them (copy and delete stay available).
fn in_flight(status: &str) -> bool {
    task_running_status(status)
}

/// 任务行的排布：任务台按「智能体」列当前宽度在宽 / 窄之间切换（ADR-151），
/// 编程模式最右智能体列固定用紧凑两行（ADR-149）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TaskRowLayout {
    /// 宽任务台：标题与元信息组同行（ADR-122）。
    Inline,
    /// 窄任务台：元信息组收起，只在展开时显示在标题下一行。
    Narrow,
    /// 编程模式智能体列：元信息组固定在第二行并可换行。
    Compact,
}

impl Shell {
    /// The turn list: a search box over the five columns the source searches, then
    /// twelve turns per page, oldest first.
    pub(crate) fn task_column(
        &self,
        theme: &Theme,
        weak: WeakEntity<Self>,
        needle: &str,
        page_padding: f32,
        layout: TaskRowLayout,
    ) -> Stateful<Div> {
        let mut tasks: Vec<&Task> = self
            .session_tasks()
            .into_iter()
            .filter(|task| task_matches(needle, task))
            .collect();
        // Oldest first, like the source: a turn created now lands at the bottom.
        tasks.sort_by(|left, right| left.created_at.cmp(&right.created_at));

        let total_pages = tasks.len().div_ceil(TASK_PAGE_SIZE).max(1);
        let page = self.task_page.min(total_pages);
        let start = (page - 1) * TASK_PAGE_SIZE;
        let end = (start + TASK_PAGE_SIZE).min(tasks.len());
        let visible = &tasks[start..end];

        // 页面不再套外层 padding（任务窗口要贴边），列表内容自行保留原左右留白。
        let side = px(task_column_side_padding(page_padding));
        let mut column = v_flex()
            .id("console-tasks")
            .flex_1()
            .min_h(px(0.))
            .gap_1()
            .pt_3()
            .pb_3()
            .pl(side)
            .pr(side)
            .overflow_y_scroll()
            .track_scroll(&self.tasks_scroll)
            .child(self.task_list_title(theme, weak.clone(), tasks.len()))
            .child(
                div()
                    .w_full()
                    .child(Input::new(&self.task_search).cleanable(true)),
            );

        if let Some(notice) = &self.task_notice {
            column = column.child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(notice.clone()),
            );
        }

        let page_ids: Vec<String> = visible.iter().map(|task| task.task_id.clone()).collect();
        if visible.is_empty() {
            column = column.child(empty_note(theme, tr(self.lang, "taskNoTasks")));
        } else {
            column =
                column.child(self.task_accordion(theme, weak.clone(), visible, &page_ids, layout));
        }
        if total_pages > 1 {
            column = column.child(pager(
                theme,
                weak.clone(),
                "task",
                page,
                total_pages,
                self.lang,
                apply_task_page,
            ));
        }
        if !visible.is_empty() {
            column = column.child(self.task_selection_footer(theme, weak, &page_ids));
        }
        column
    }

    /// 任务列表用 gpui-kit 的 Accordion：整页一个组件、单开（`multiple(false)`），
    /// 打开项即当前选中并展开的任务，详情 / 日志挂在对应项的折叠面板里。
    fn task_accordion(
        &self,
        theme: &Theme,
        weak: WeakEntity<Self>,
        visible: &[&Task],
        page_ids: &[String],
        layout: TaskRowLayout,
    ) -> Accordion {
        let toggle_target = weak.clone();
        let toggle_ids = page_ids.to_vec();
        let mut accordion = Accordion::new("console-task-list")
            .multiple(false)
            .small()
            .h_auto()
            // `Accordion` 默认带外框与 `overflow_hidden`，又先设了 `size_full()`：作为
            // 滚动列里的 flex 子项，不禁止收缩就会被压到可视高度，展开的详情 / 日志
            // 被裁掉，外层列表也就没有可滚动的高度、滚动条不会出现。
            .flex_none()
            .w_full()
            .on_toggle_click(move |open, window, cx| {
                let target = toggle_target.clone();
                let task_id = accordion_open_task_id(open, &toggle_ids);
                let _ = target.update(cx, |this, cx| {
                    match task_id {
                        // 点击面板内的正文 / 页签也会冒泡到 Accordion 根节点，此时
                        // open_indices 没变；只有打开下标真的换到另一项时才选中并展开。
                        Some(task_id) if !this.task_pane.is_task_expanded(&task_id) => {
                            this.toggle_task_expanded(task_id, window, cx);
                        }
                        Some(_) => {}
                        None => this.collapse_all_task_details(),
                    }
                    cx.notify();
                });
            });
        for task in visible.iter().copied() {
            let expanded = self.task_pane.is_task_expanded(&task.task_id);
            let selected = self.selected_task.as_deref() == Some(task.task_id.as_str());
            let title = self.task_row_title(theme, weak.clone(), task, layout, expanded);
            let detail = expanded.then(|| self.task_detail_panel(theme, weak.clone(), task));
            let title_style = task_row_title_style(theme, selected);
            accordion = accordion.item(move |item| {
                let item = item
                    .title(title)
                    .open(expanded)
                    .title_style(title_style)
                    .hover(move |style| style.bg(theme.accent));
                match detail {
                    Some(detail) => item.child(detail),
                    None => item,
                }
            });
        }
        accordion
    }

    /// 任务列表标题栏：标题 + 数量在左，刷新与批量删除两枚图标在右
    /// （源 `TaskToolbarActions.jsx`；没勾选时删除按钮禁用）。
    fn task_list_title(&self, theme: &Theme, weak: WeakEntity<Self>, total: usize) -> AnyElement {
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

    /// 列表页尾的「选择」全选行与已选中计数（源 `session-task-head`，排在分页条后）。
    fn task_selection_footer(
        &self,
        theme: &Theme,
        weak: WeakEntity<Self>,
        page_ids: &[String],
    ) -> AnyElement {
        let lang = self.lang;
        let all_selected = !page_ids.is_empty()
            && page_ids
                .iter()
                .all(|id| self.selected_task_ids.contains(id));
        let ids = page_ids.to_vec();
        let target = weak;
        let checkbox = checkbox_box(theme, all_selected);
        h_flex()
            .items_center()
            .justify_between()
            .gap_2()
            .pt_1()
            .child(
                h_flex()
                    .id("task-select-all")
                    .items_center()
                    .gap_2()
                    .cursor_pointer()
                    .click(theme, move |_, _, cx| {
                        let target = target.clone();
                        let ids = ids.clone();
                        let _ = target.update(cx, |this, cx| {
                            this.toggle_page_selection(&ids);
                            cx.notify();
                        });
                    })
                    .child(checkbox)
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(tr(lang, "taskListColumnSelect")),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(format!(
                        "{}: {}",
                        tr(lang, "taskListSelected"),
                        self.selected_task_ids.len()
                    )),
            )
            .into_any_element()
    }

    /// One turn's Accordion title: checkbox, title, meta and menu without the
    /// disclosure arrow — Accordion owns the trigger and its chevron. 宽任务台
    /// 单行（ADR-122）；窄任务台把元信息组收起，展开后在标题下一行显示
    /// （ADR-151）；编程模式智能体列固定两行排布（ADR-149）。
    fn task_row_title(
        &self,
        theme: &Theme,
        weak: WeakEntity<Self>,
        task: &Task,
        layout: TaskRowLayout,
        expanded: bool,
    ) -> AnyElement {
        let id = task.task_id.clone();
        let checked = self.selected_task_ids.contains(&id);
        let model = match task.model_name.as_deref() {
            Some(name) if !name.is_empty() => name.to_string(),
            _ => task.provider.clone(),
        };
        let title = if task.name.is_empty() {
            task.query.as_str()
        } else {
            task.name.as_str()
        };
        let agent_label = task_agent_label(self, task);
        let toggle_target = weak.clone();
        let toggle_id = id.clone();
        let menu = self.task_row_menu(weak, task);
        let check = div()
            .id(SharedString::from(format!("task-select-{id}")))
            .flex_shrink_0()
            .cursor_pointer()
            .click(theme, move |_, _, cx| {
                cx.stop_propagation();
                let target = toggle_target.clone();
                let task_id = toggle_id.clone();
                let _ = target.update(cx, |this, cx| {
                    this.toggle_task_selected(&task_id);
                    cx.notify();
                });
            })
            .child(checkbox_box(theme, checked));
        let title_el = div()
            .flex_1()
            .min_w(px(0.))
            .text_sm()
            .whitespace_nowrap()
            .text_ellipsis()
            .child(shorten(title, 90));
        let body = match layout {
            TaskRowLayout::Compact => v_flex()
                .w_full()
                .min_w(px(0.))
                .gap_1()
                .child(
                    h_flex()
                        .items_center()
                        .gap_1p5()
                        .w_full()
                        .min_w(px(0.))
                        .child(check)
                        .child(title_el),
                )
                .child(
                    task_row_meta_fields(theme, self.lang, task, &model, &agent_label)
                        .child(menu)
                        .flex_wrap()
                        .min_w(px(0.)),
                ),
            TaskRowLayout::Narrow => {
                let mut row = v_flex().w_full().min_w(px(0.)).gap_1().child(
                    h_flex()
                        .items_center()
                        .gap_1p5()
                        .w_full()
                        .min_w(px(0.))
                        .child(check)
                        .child(title_el)
                        .child(h_flex().flex_shrink_0().child(menu)),
                );
                if expanded {
                    row = row.child(
                        task_row_meta_fields(theme, self.lang, task, &model, &agent_label)
                            .flex_wrap()
                            .min_w(px(0.)),
                    );
                }
                row
            }
            TaskRowLayout::Inline => h_flex()
                .items_center()
                .gap_1p5()
                .w_full()
                .min_w(px(0.))
                .child(check)
                .child(title_el)
                .child(
                    task_row_meta_fields(theme, self.lang, task, &model, &agent_label)
                        .child(menu)
                        .flex_shrink_0(),
                ),
        };
        body.into_any_element()
    }

    /// The row's 「⋯」 menu, six entries in the source's order. Like the source
    /// (`TaskRowActions.jsx`), edit, rerun, fork and revert are disabled while
    /// the turn is still writing; copy and delete stay available. The click
    /// guards keep refusing a frozen action as a fail-closed second layer.
    pub(crate) fn task_row_menu(&self, weak: WeakEntity<Shell>, task: &Task) -> AnyElement {
        use std::rc::Rc;

        let lang = self.lang;
        let task_id = task.task_id.clone();
        let frozen = in_flight(&task.status);

        // The menu builder runs again on every open, and the menu builder's
        // closure is an `Fn`: it cannot hand its captures out by value. So each
        // entry's payload travels in an `Rc`, cloned once per open and once per
        // click — the same shape `ui::select` uses for its options.
        let copy = Rc::new((weak.clone(), task.query.clone()));
        let edit = Rc::new((weak.clone(), task_id.clone(), frozen));
        let rerun = Rc::new((weak.clone(), task_id.clone(), frozen));
        let fork = Rc::new((weak.clone(), task_id.clone(), frozen));
        let revert = Rc::new((weak.clone(), task_id.clone(), frozen));
        let delete = Rc::new((weak, task_id.clone(), shorten(&task.query, 40)));

        Button::new(SharedString::from(format!("task-menu-{task_id}")))
            .ghost()
            .small()
            .compact()
            .icon(gpui_kit::assets::IconName::Ellipsis)
            .tooltip(tr(lang, "taskMoreActions"))
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                let copy = copy.clone();
                let edit = edit.clone();
                let rerun = rerun.clone();
                let fork = fork.clone();
                let revert = revert.clone();
                let delete = delete.clone();
                menu.min_w(px(220.))
                    .item(
                        PopupMenuItem::new(tr(lang, "taskCopyPrompt").to_string()).on_click(
                            move |_, _, cx| {
                                let (target, prompt) = copy.as_ref().clone();
                                cx.write_to_clipboard(ClipboardItem::new_string(prompt));
                                let _ = target.update(cx, |this, cx| {
                                    this.copy_task_prompt();
                                    cx.notify();
                                });
                            },
                        ),
                    )
                    .item(
                        PopupMenuItem::new(tr(lang, "taskEdit").to_string())
                            .disabled(frozen)
                            .on_click(move |_, window, cx| {
                                let (target, task_id, frozen) = edit.as_ref().clone();
                                let _ = target.update(cx, |this, cx| {
                                    if frozen {
                                        this.frozen_task_refused();
                                    } else {
                                        this.edit_composer_task(task_id, window, cx);
                                    }
                                    cx.notify();
                                });
                            }),
                    )
                    .item(
                        PopupMenuItem::new(tr(lang, "taskRerun").to_string())
                            .disabled(frozen)
                            .on_click(move |_, window, cx| {
                                let (target, task_id, frozen) = rerun.as_ref().clone();
                                let _ = target.update(cx, |this, cx| {
                                    if frozen {
                                        this.frozen_task_refused();
                                    } else {
                                        this.rerun_task(task_id, window, cx);
                                    }
                                    cx.notify();
                                });
                            }),
                    )
                    .item(
                        PopupMenuItem::new(tr(lang, "taskFork").to_string())
                            .disabled(frozen)
                            .on_click(move |_, window, cx| {
                                let (target, task_id, frozen) = fork.as_ref().clone();
                                let _ = target.update(cx, |this, cx| {
                                    if frozen {
                                        this.frozen_task_refused();
                                    } else {
                                        this.fork_task(task_id, window, cx);
                                    }
                                    cx.notify();
                                });
                            }),
                    )
                    .item(
                        PopupMenuItem::new(tr(lang, "taskRevert").to_string())
                            .disabled(frozen)
                            .on_click(move |_, _, cx| {
                                let (target, task_id, frozen) = revert.as_ref().clone();
                                let _ = target.update(cx, |this, cx| {
                                    if frozen {
                                        this.frozen_task_refused();
                                    } else {
                                        this.open_task_changes(task_id);
                                    }
                                    cx.notify();
                                });
                            }),
                    )
                    .separator()
                    .item(
                        PopupMenuItem::new(tr(lang, "taskDelete").to_string()).on_click(
                            move |_, _, cx| {
                                let (target, task_id, name) = delete.as_ref().clone();
                                let _ = target.update(cx, |this, cx| {
                                    this.task_delete_pending = Some((task_id, name));
                                    cx.notify();
                                });
                            },
                        ),
                    )
            })
            .into_any_element()
    }
}

/// 任务行的元信息组：状态徽标 / 创建时间 / 模型 / 智能体徽标（不含「⋯」菜单，
/// 菜单由调用方决定放同一行还是留在收起后的第一行）。
fn task_row_meta_fields(
    theme: &Theme,
    lang: Lang,
    task: &Task,
    model: &str,
    agent_label: &str,
) -> Div {
    h_flex()
        .items_center()
        .gap_1p5()
        .child(status_badge(
            theme,
            task_status_label(&task.status, lang),
            task_status_color(theme, &task.status),
        ))
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(stamp_of(&task.created_at)),
        )
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(if model.is_empty() {
                    "-".to_string()
                } else {
                    model.to_string()
                }),
        )
        .child(
            div()
                .rounded_full()
                .px_1()
                .bg(theme.muted)
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(agent_label.to_string()),
        )
}

/// 当前选中项原先用主色边框标出；改由 Accordion 统一外框后换成整行底色，
/// 指针保持手型（ADR-050）。悬停底色由 AccordionItem 的 hover 钩子使用 `theme.accent`。
fn task_row_title_style(theme: &Theme, selected: bool) -> StyleRefinement {
    let style = StyleRefinement::default().cursor_pointer();
    if selected {
        style.bg(theme.sidebar_accent)
    } else {
        style
    }
}

/// Accordion 是单开组（`multiple(false)`），打开下标最多一个；映射回本页任务
/// id。空数组（收起当前项）或越界下标返回 `None`，由调用方折叠详情。
fn accordion_open_task_id(open: &[usize], task_ids: &[String]) -> Option<String> {
    open.first().and_then(|index| task_ids.get(*index)).cloned()
}

/// 任务行的复选框外观：勾上时蓝底白勾，未勾是一圈边。
fn checkbox_box(theme: &Theme, checked: bool) -> Div {
    let base = div()
        .size(px(14.))
        .rounded_sm()
        .border_1()
        .border_color(if checked { theme.primary } else { theme.border })
        .flex()
        .items_center()
        .justify_center();
    if checked {
        base.bg(theme.primary).child(
            Icon::new(gpui_kit::assets::IconName::Check)
                .size(px(10.))
                .text_color(theme.primary_foreground),
        )
    } else {
        base
    }
}

/// 任务行的智能体徽标文字：`resolveAgentName`（内置 build/ask/plan 走
/// `modeBuild/modeAsk/modePlan` 文案，自定义智能体用它的名字，认不出的 id 原样）。
fn task_agent_label(shell: &Shell, task: &Task) -> String {
    if let Some(agent) = shell
        .data
        .agents
        .iter()
        .find(|agent| agent.agent_id == task.agent_id)
    {
        if agent.is_builtin {
            if let Some(key) = match agent.agent_id.as_str() {
                "build" => Some("modeBuild"),
                "ask" => Some("modeAsk"),
                "plan" => Some("modePlan"),
                _ => None,
            } {
                return tr(shell.lang, key).to_string();
            }
        }
        if !agent.name.is_empty() {
            return agent.name.clone();
        }
    }
    match task.agent_id.as_str() {
        "build" => tr(shell.lang, "modeBuild").to_string(),
        "ask" => tr(shell.lang, "modeAsk").to_string(),
        "plan" => tr(shell.lang, "modePlan").to_string(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Accordion 是单开组，回报的打开下标映射回本页任务 id；空数组（收起当前项）
    /// 或越界下标返回 None，由调用方折叠详情。
    #[test]
    fn accordion_open_indices_map_to_visible_task_ids() {
        let ids = vec!["a".to_string(), "b".to_string(), "c".to_string()];
        assert_eq!(accordion_open_task_id(&[1], &ids).as_deref(), Some("b"));
        assert_eq!(accordion_open_task_id(&[], &ids), None);
        assert_eq!(accordion_open_task_id(&[3], &ids), None);
        assert_eq!(accordion_open_task_id(&[2, 0], &ids).as_deref(), Some("c"));
    }
}
