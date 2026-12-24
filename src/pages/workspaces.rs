//! 工作区页：每个工作区是任务的运行目录。
//!
//! 源里这一页是 `WorkspaceManager.jsx`：标题行一个「新建」，行上一个「编辑」和一个
//! 「移除」，表单是对话框，移除用 `window.confirm`。窗口照同一套做：表单与确认都进
//! 模态层（ADR-082），遮罩点一下就收。
//!
//! 一行仍然是任务台的入口（源 `onOpenTasks`），所以行整条可点；操作列的两枚按钮
//! 自己 `stop_propagation`，点编辑不该顺手跳到任务台去。

use crate::*;

impl Shell {
    /// 标题行右端的「刷新工作空间 / 新建工作空间」。位置照模型页 / 提供商页
    /// （ADR-066/082）：按钮挂在标题行上，而不是页面内容的第一行——后者会把它从
    /// 左边排起、还随滚动跑掉。
    ///
    /// 刷新照源 `WorkspaceManager.jsx` 的 `onRefresh` 重读列表（ADR-344）；本端
    /// `reload_workspaces` 同时重读会话，删工作区会解绑会话，只重读一边会让任务台
    /// 的 scope 指向已经解绑的目录（ADR-083）。重读之后待确认的 id 可能已经不在了，
    /// 清掉它，免得确认层指着一行已经消失的工作区。
    pub(crate) fn workspaces_header_actions(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let refresh_target = weak.clone();
        let create_target = weak;
        h_flex()
            .items_center()
            .gap_3()
            .child(
                action_button(theme, tr(self.lang, "workspaceListRefresh"), false)
                    .id("refresh-workspaces")
                    .click(theme, move |_, _, app| {
                        let _ = refresh_target.update(app, |this, cx| {
                            this.workspace_write_error = this.reload_workspaces().err();
                            this.workspace_delete_pending = None;
                            cx.notify();
                        });
                    }),
            )
            .child(
                action_button(theme, tr(self.lang, "workspaceFormCreate"), false)
                    .id("new-workspace")
                    .click(theme, move |_, window, app| {
                        let _ = create_target.update(app, |this, cx| {
                            this.open_workspace_create(window, cx);
                            cx.notify();
                        });
                    }),
            )
            .into_any_element()
    }

    pub(crate) fn workspaces_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let data = &self.data;
        // 与智能体页同一条线：搜索只决定画哪些行，计数栏报的是同一个列表。
        let keyword = self.workspace_search.read(cx).value();
        let matched: Vec<&Workspace> = data
            .workspaces
            .iter()
            .filter(|workspace| workspace_matches(&keyword, workspace))
            .collect();
        let total = data.workspaces.len();

        // 写失败的红字留在页内第一行。新建按钮已经挪到标题行（ADR-083），所以这条
        // 只在有话说时出现——空着一条工具栏只会把表格往下推。
        let mut page = v_flex()
            .id("workspaces-scroll")
            .flex_1()
            .gap_4()
            .overflow_y_scroll();
        if let Some(error) = &self.workspace_write_error {
            page = page.child(div().text_xs().text_color(theme.red).child(error.clone()));
        }

        let mut rows = v_flex();
        if total == 0 {
            rows = rows.child(empty_note(theme, tr(self.lang, "workspaceListEmpty")));
        } else if matched.is_empty() {
            rows = rows.child(empty_note(theme, tr(self.lang, "managerSearchNoMatch")));
        }
        for workspace in &matched {
            let workspace_id = workspace.workspace_id.clone();
            let view_id = workspace.workspace_id.clone();
            let edit_id = workspace.workspace_id.clone();
            let delete_id = workspace.workspace_id.clone();
            let open_target = weak.clone();
            let view_target = weak.clone();
            let edit_target = weak.clone();
            let delete_target = weak.clone();
            let row = h_flex()
                .items_center()
                .px_4()
                .py_2()
                .border_b_1()
                .border_color(theme.border)
                .child(
                    div()
                        .w(px(WORKSPACE_NAME_WIDTH))
                        .flex_shrink_0()
                        .text_sm()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .pr_4()
                        .child(workspace.name.clone()),
                )
                .child(
                    // 根路径是弹性列：一行路径可以很长，截断点交给它自己；`min_w(0)`
                    // 让省略号真的出现（ADR-049/056）。
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .text_xs()
                        .font_family(theme.mono_font_family.clone())
                        .text_color(theme.muted_foreground)
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .pr_4()
                        .child(workspace.root_path.clone()),
                )
                .child(
                    div()
                        .w(px(WORKSPACE_SESSIONS_WIDTH))
                        .flex_shrink_0()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(workspace.session_count.to_string()),
                )
                .child(row_actions_with_view(
                    theme,
                    self.lang,
                    "workspace",
                    &workspace_id,
                    WORKSPACE_ACTIONS_WIDTH,
                    move |_, app| {
                        app.stop_propagation();
                        let _ = view_target.update(app, |this, cx| {
                            this.open_workspace_view(&view_id);
                            cx.notify();
                        });
                    },
                    move |window, app| {
                        // 行整条是任务台的入口；点编辑不该顺手跳过去。
                        app.stop_propagation();
                        let _ = edit_target.update(app, |this, cx| {
                            this.open_workspace_editor(edit_id.clone(), window, cx);
                            cx.notify();
                        });
                    },
                    move |_, app| {
                        app.stop_propagation();
                        let workspace_id = delete_id.clone();
                        let _ = delete_target.update(app, |this, cx| {
                            this.open_workspace_delete(workspace_id);
                            cx.notify();
                        });
                    },
                ))
                .id(SharedString::from(format!("workspace-{workspace_id}")))
                .cursor_pointer()
                .click(theme, move |_, window, app| {
                    let workspace_id = workspace_id.clone();
                    let _ = open_target.update(app, |this, cx| {
                        this.open_workspace(workspace_id, window, cx);
                        cx.notify();
                    });
                });
            rows = rows.child(row);
        }

        page.child(manager_search_bar(
            theme,
            &self.workspace_search,
            matched.len(),
            total,
            self.lang,
        ))
        .child(
            table_frame(theme)
                .child(workspace_header(theme, self.lang))
                .child(rows),
        )
        .into_any_element()
    }

    /// 新建 / 编辑工作区的模态层（ADR-083）。
    ///
    /// 形状照模型页（ADR-079）：挂在窗口根上，页面自己的滚动容器会把 `absolute` 的
    /// 子元素裁在表格那一格里；卡片自己 `occlude`，遮罩是它的兄弟节点、画在下面，
    /// 点遮罩即收起，点卡片则断在卡片那一层。
    pub(crate) fn workspace_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let dismiss_target = weak.clone();
        div()
            .id("workspace-modal")
            .absolute()
            .inset_0()
            .occlude()
            .child(
                div()
                    .id("workspace-modal-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(theme.overlay)
                    .on_any_mouse_down(move |_, _, app| {
                        let _ = dismiss_target.update(app, |this, cx| {
                            this.cancel_workspace_form();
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
                        div()
                            .id("workspace-modal-card")
                            .occlude()
                            .w(px(WORKSPACE_MODAL_WIDTH))
                            .max_h_full()
                            .overflow_y_scroll()
                            .p_4()
                            .rounded_lg()
                            .border_1()
                            .border_color(theme.border)
                            .bg(theme.background)
                            .child(self.workspace_form(theme, weak)),
                    ),
            )
            .into_any_element()
    }

    /// 移除确认的模态层（ADR-083 / ADR-112）。
    ///
    /// 工作区页的问句照 `WorkspaceManager.jsx` 带名字：`workspaceDeleteConfirm (name)`；
    /// 任务台右键菜单传进来的是 `None`，问句照 `App.jsx::deleteWorkspaceHandler`
    /// 不带名字。删除会解绑这个目录下的会话，所以问句和两个按钮都得说清：取消什么
    /// 都不做，确认才落库。
    pub(crate) fn workspace_delete_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let Some((_, name)) = &self.workspace_delete_pending else {
            // `render` 只在 `Some` 时挂这一层；这里留一个空元素而不是 panic。
            return div().into_any_element();
        };
        let question = workspace_delete_question(self.lang, name.as_deref());
        let dismiss_target = weak.clone();
        let cancel_target = weak.clone();
        let confirm_target = weak;
        div()
            .id("workspace-delete-modal")
            .absolute()
            .inset_0()
            .occlude()
            .child(
                div()
                    .id("workspace-delete-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(theme.overlay)
                    .on_any_mouse_down(move |_, _, app| {
                        let _ = dismiss_target.update(app, |this, cx| {
                            this.cancel_workspace_delete();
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
                            .id("workspace-delete-card")
                            .occlude()
                            .w(px(WORKSPACE_CONFIRM_WIDTH))
                            .gap_3()
                            .p_4()
                            .rounded_lg()
                            .border_1()
                            .border_color(theme.border)
                            .bg(theme.background)
                            .child(div().text_sm().child(question))
                            .child(
                                h_flex()
                                    .gap_2()
                                    .justify_end()
                                    .child(
                                        action_button(
                                            theme,
                                            tr(self.lang, "modelFormCancel"),
                                            false,
                                        )
                                        .id("cancel-workspace-delete")
                                        .click(
                                            theme,
                                            move |_, _, app| {
                                                let _ = cancel_target.update(app, |this, cx| {
                                                    this.cancel_workspace_delete();
                                                    cx.notify();
                                                });
                                            },
                                        ),
                                    )
                                    .child(
                                        action_button(
                                            theme,
                                            tr(self.lang, "guiConfirmDelete"),
                                            true,
                                        )
                                        .id("confirm-workspace-delete")
                                        .click(
                                            theme,
                                            move |_, _, app| {
                                                let _ = confirm_target.update(app, |this, cx| {
                                                    this.confirm_workspace_delete();
                                                    cx.notify();
                                                });
                                            },
                                        ),
                                    ),
                            ),
                    ),
            )
            .into_any_element()
    }

    /// 查看工作区的只读模态层：名称、ID、根路径、会话数与创建 / 更新时间。
    ///
    /// 形状照同页的表单 / 移除确认层：挂在窗口根上，遮罩可点即收，卡片自己
    /// `occlude`。内容抄的是点「查看」那一刻的快照。
    pub(crate) fn workspace_view_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let Some(workspace) = &self.workspace_view else {
            return div().into_any_element();
        };
        let weak: WeakEntity<Self> = cx.weak_entity();
        let dismiss_target = weak.clone();
        let close_target = weak;
        let basic = v_flex()
            .w_full()
            .gap_2()
            .child(view_section(theme, tr(self.lang, "taskDetailBasic")))
            .child(detail_row(
                theme,
                tr(self.lang, "workspaceListName"),
                view_value(&workspace.name),
            ))
            .child(detail_row(
                theme,
                tr(self.lang, "guiWorkspaceId"),
                view_mono_value(theme, &workspace.workspace_id),
            ))
            .child(detail_row(
                theme,
                tr(self.lang, "workspaceListRoot"),
                view_mono_value(theme, &workspace.root_path),
            ))
            .child(detail_row(
                theme,
                tr(self.lang, "workspaceListSessions"),
                view_value(&workspace.session_count.to_string()),
            ));
        let timestamps = v_flex()
            .w_full()
            .gap_2()
            .child(view_section(theme, tr(self.lang, "guiTimestamps")))
            .child(detail_row(
                theme,
                tr(self.lang, "taskListColumnCreated"),
                view_value(&view_time(&workspace.created_at)),
            ))
            .child(detail_row(
                theme,
                tr(self.lang, "memoryListUpdated"),
                view_value(&view_time(&workspace.updated_at)),
            ));
        let title = if workspace.name.trim().is_empty() {
            "-"
        } else {
            workspace.name.trim()
        };
        let card = v_flex()
            .id("workspace-view-card")
            .occlude()
            .w(px(WORKSPACE_VIEW_WIDTH))
            .max_h_full()
            .overflow_y_scroll()
            .p_4()
            .rounded_lg()
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .pb_3()
                    .border_b_1()
                    .border_color(theme.border)
                    .child(
                        v_flex()
                            .gap_1()
                            .min_w(px(0.))
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .whitespace_normal()
                                    .child(title.to_string()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(tr(self.lang, "guiWorkspaceViewHint")),
                            ),
                    )
                    .child(
                        action_button(theme, tr(self.lang, "dialogClose"), false)
                            .id("close-workspace-view")
                            .click(theme, move |_, _, app| {
                                let _ = close_target.update(app, |this, cx| {
                                    this.cancel_workspace_view();
                                    cx.notify();
                                });
                            }),
                    ),
            )
            .child(
                v_flex()
                    .w_full()
                    .gap_4()
                    .pt_4()
                    .child(basic)
                    .child(timestamps),
            );
        div()
            .id("workspace-view-modal")
            .absolute()
            .inset_0()
            .occlude()
            .child(
                div()
                    .id("workspace-view-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(theme.overlay)
                    .on_any_mouse_down(move |_, _, app| {
                        let _ = dismiss_target.update(app, |this, cx| {
                            this.cancel_workspace_view();
                            cx.notify();
                        });
                    }),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .p_4()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(card),
            )
            .into_any_element()
    }

    /// 点「查看」：把这一行抄进只读模态层；找不到就什么都不开。
    pub(crate) fn open_workspace_view(&mut self, workspace_id: &str) {
        let Some(workspace) = workspace_view_snapshot(&self.data.workspaces, workspace_id) else {
            return;
        };
        self.workspace_view = Some(workspace);
        self.workspace_form_open = false;
        self.workspace_editing = None;
        self.workspace_delete_pending = None;
        self.workspace_write_error = None;
        self.workspace_create_binds_session = false;
    }

    /// 关闭查看层 / 点遮罩：只收层，不写库。
    pub(crate) fn cancel_workspace_view(&mut self) {
        self.workspace_view = None;
    }
}

/// 打开查看层前先抄下这一行：之后列表刷新不会换掉层里的内容。
pub(crate) fn workspace_view_snapshot(
    workspaces: &[Workspace],
    workspace_id: &str,
) -> Option<Workspace> {
    workspaces
        .iter()
        .find(|workspace| workspace.workspace_id == workspace_id)
        .cloned()
}

/// 工作区表的表头：四列与行里的四个格子一一对位。
///
/// 手写而不是抽成 helper：只有这一页的列宽是 200 / 弹性 / 90 / 160，另外三张表各有
/// 各的固定列；一个「第一列 200、其余 flex」的通用表头在带操作列的页面上会把操作列
/// 也拉成弹性列。
fn workspace_header(theme: &Theme, lang: Lang) -> AnyElement {
    let cell = |width: Option<f32>, label: &str| {
        let cell = div()
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(label.to_string());
        match width {
            Some(width) => cell.w(px(width)).flex_shrink_0(),
            None => cell.flex_1().min_w(px(0.)),
        }
    };
    h_flex()
        .flex_shrink_0()
        .px_4()
        .py_2()
        .border_b_1()
        .border_color(theme.border)
        .child(cell(
            Some(WORKSPACE_NAME_WIDTH),
            tr(lang, "workspaceListName"),
        ))
        .child(cell(None, tr(lang, "workspaceListRoot")))
        .child(cell(
            Some(WORKSPACE_SESSIONS_WIDTH),
            tr(lang, "workspaceListSessions"),
        ))
        .child(cell(
            Some(WORKSPACE_ACTIONS_WIDTH),
            tr(lang, "modelListActions"),
        ))
        .into_any_element()
}
