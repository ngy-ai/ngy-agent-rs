//! The session pane's title row and group headers: the sort menu, the
//! collapse toggle, and the per-group 「⋯」 menu (fold, new session, code mode).
//!
//! The source's `SessionTabs.jsx` puts three controls on this column: a sort
//! menu (created/updated, always newest first), a collapse button that hides
//! the whole column, and a `+` button per group that creates a conversation in
//! that workspace. The window keeps the sort and the per-group entry; the
//! per-group fold, add and programming-mode actions that used to sit as three
//! icon buttons on the header row now live in one 「⋯」 dropdown menu at the
//! row's right edge. Collapsing still folds each group's rows behind its header
//! instead of hiding the column, which a three-column layout cannot afford to
//! lose.
//!
//! gpui 的按钮回调拿到的是 `&mut App`（或 `&mut Window, &mut App`），不是实体上
//! 的 `&mut Context<Shell>`，所以每个闭包都得带一枚 `WeakEntity<Shell>` 自己
//! `update`——这正是 `IconName` 之外本文件最常出现的那行样板。

use std::rc::Rc;

use crate::*;

impl Shell {
    /// The pane title with its two controls on the right: the sort menu and the
    /// collapse-all toggle (`sessionSort` / `sessionCollapse` in the source).
    pub(crate) fn session_pane_title(&self, cx: &Context<Self>, theme: &Theme) -> AnyElement {
        let weak: WeakEntity<Self> = cx.weak_entity();
        let collapse_target = weak.clone();
        let collapse_all = self.all_groups_collapsed();
        h_flex()
            .items_center()
            .justify_between()
            .pb_1()
            .child(
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(tr(self.lang, "sessionTitle").to_string()),
            )
            .child(
                h_flex()
                    .gap_1()
                    .child(
                        Button::new("session-sort")
                            .ghost()
                            .compact()
                            .icon(gpui_kit::assets::IconName::SortDescending)
                            .tooltip(tr(self.lang, "sessionSort"))
                            .dropdown_menu_with_anchor(Anchor::BottomRight, move |menu, _, cx| {
                                fill_session_menu(menu, &sort_menu_options(&weak, cx))
                            }),
                    )
                    .child(
                        Button::new("session-collapse")
                            .ghost()
                            .compact()
                            .icon(if collapse_all {
                                gpui_kit::assets::IconName::ChevronDown
                            } else {
                                gpui_kit::assets::IconName::ChevronUp
                            })
                            .tooltip(if collapse_all {
                                tr(self.lang, "sessionExpand")
                            } else {
                                tr(self.lang, "sessionCollapse")
                            })
                            .on_click(move |_, _, cx| {
                                let target = collapse_target.clone();
                                let _ = target.update(cx, |this, cx| {
                                    this.toggle_all_groups();
                                    cx.notify();
                                });
                            }),
                    ),
            )
            .into_any_element()
    }

    /// 「工作空间」标题行：标题只是这一组的标签，既不再链接到工作区页，也不显示
    /// 工作区总数（用户要求 2026-12-16）。右端换成一枚 `+` 图标按钮，直接打开新建
    /// 工作空间模态——与工作区页标题行的「新建工作区」同一张表单。
    /// 只在不 scoped 时出现（scoped 时列顶是 scope 条）。
    pub(crate) fn session_workspaces_header(&self, cx: &Context<Self>, theme: &Theme) -> AnyElement {
        let lang = self.lang;
        let add_target: WeakEntity<Self> = cx.weak_entity();
        // 与列顶「工作台」标题同一左边界（ADR-144）：`bare_row` 自带的左右内边距
        // 会把分组头再往右推 8 px，悬停底色也停在标题左边以内；`px_0` 让组头、
        // 工作区行、任务行和标题都从 `session_column` 的 `p_3` 起排。
        // 行本身不再可点，`cursor_default` 把 `bare_row` 的手型收回默认箭头，
        // 免得它看起来还像一条链接（真正的动作由右端按钮承担）。
        bare_row()
            .px_0()
            .cursor_default()
            .id("session-workspaces-head")
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .w_full()
                    .min_w(px(0.))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(tr(lang, "workspaceGroupTitle").to_string()),
                    )
                    .child(
                        Button::new("session-workspace-add")
                            .ghost()
                            .compact()
                            .icon(gpui_kit::assets::IconName::Plus)
                            .tooltip(tr(lang, "workspaceFormCreate"))
                            .on_click(move |_, window, cx| {
                                let target = add_target.clone();
                                let _ = target.update(cx, |this, cx| {
                                    this.open_workspace_create_from_workbench(window, cx);
                                    cx.notify();
                                });
                            }),
                    ),
            )
            .into_any_element()
    }

    /// scoped 会话列顶部的「当前工作区 · 名称 / 查看全部」条（源 `workspace-scope-bar`）。
    pub(crate) fn session_scope_bar(&self, cx: &Context<Self>, theme: &Theme) -> AnyElement {
        let lang = self.lang;
        let Some(scope) = self.workspace_scope.as_deref() else {
            return div().into_any_element();
        };
        let name = self
            .data
            .workspaces
            .iter()
            .find(|workspace| workspace.workspace_id == scope)
            .map(|workspace| {
                if workspace.name.is_empty() {
                    workspace.workspace_id.clone()
                } else {
                    workspace.name.clone()
                }
            })
            .unwrap_or_else(|| scope.to_string());
        let target: WeakEntity<Self> = cx.weak_entity();
        h_flex()
            .items_center()
            .gap_2()
            .w_full()
            .min_w(px(0.))
            .pb_1()
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr(lang, "workspaceScopeLabel").to_string()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .text_xs()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(name),
            )
            .child(
                Button::new("workspace-scope-clear")
                    .ghost()
                    .compact()
                    .text_xs()
                    .label(tr(lang, "workspaceScopeClear"))
                    .on_click(move |_, _, cx| {
                        let target = target.clone();
                        let _ = target.update(cx, |this, cx| {
                            this.workspace_scope = None;
                            cx.notify();
                        });
                    }),
            )
            .into_any_element()
    }

    /// One group's header: the name on the left, and a 「⋯」 menu on the
    /// right that carries the fold toggle, 「新建会话」 and (for workspaces only)
    /// 编程模式. The three were separate icon buttons on this row; the row was
    /// too crowded at the pane's minimum width, so they live behind the menu.
    /// Clicking the caret folded the group's rows before (`collapsedWorkspaces`
    /// in the source — component memory there, shell memory here); now the fold
    /// entry in the menu does.
    ///
    /// 工作区组头还挂 `ContextMenu`（ADR-112）：源 `SessionTabs.jsx` 的
    /// `onContextMenu` 在同一处打开五项菜单；无工作区的「任务」组没有这层菜单。
    /// 主区域单击高亮当前工作区（源 `onSelectWorkspace` + 展开分组），双击进入该
    /// 工作区的 scoped 任务台（源 `onDoubleClick={onOpenWorkspace}`）。
    /// 组头不显示会话数（用户要求）：只保留名称与右侧菜单；列顶「工作空间」标题
    /// 也不再显示工作区总数（2026-12-16 用户要求）。
    pub(crate) fn session_group_header(
        &self,
        cx: &Context<Self>,
        theme: &Theme,
        workspace_id: Option<&str>,
        label: &str,
    ) -> AnyElement {
        let weak: WeakEntity<Self> = cx.weak_entity();
        let collapsed = self.group_collapsed(workspace_id);
        let owned = workspace_id.map(str::to_string);
        let menu_weak = weak.clone();
        let context_weak = weak.clone();
        let direction_weak = weak.clone();
        let main_target = weak.clone();
        let main_owned = owned.clone();
        let menu_owned = owned.clone();
        let context_owned = owned.clone();
        let menu_has_workspace = workspace_id.is_some();
        let group_menu_anchor = if self.session_menu.group_menu_upward {
            Anchor::BottomRight
        } else {
            Anchor::TopRight
        };
        let menu_lang = self.lang;
        let active = workspace_id.is_some()
            && self.session_menu.active_workspace_id.as_deref() == workspace_id;
        let folder = if collapsed {
            gpui_kit::assets::IconName::Folder
        } else {
            gpui_kit::assets::IconName::FolderOpen
        };
        let group_key = owned.as_deref().unwrap_or("-").to_string();
        // 组头与列顶标题对齐从同一左边界开始（ADR-144）：行容器去掉 `bare_row` 的
        // 左右 8 px 内边距，12 px 文件夹图标从列内边距就开始画，不再在左侧留出空白。
        let main = h_flex()
            .id(SharedString::from(format!("session-group-main-{group_key}")))
            .items_center()
            .gap_1()
            .flex_1()
            .min_w(px(0.))
            .cursor_pointer()
            .rounded_md()
            // 工作区节点是文件夹；无工作区的「任务」组与「工作空间」标题并列，
            // 不是工作区，不画文件夹图标（其余行样式与工作区行一致）。
            .when(workspace_id.is_some(), |this| {
                this.child(
                    Icon::new(folder)
                        .size(px(12.))
                        .text_color(theme.muted_foreground),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .text_xs()
                    .when(active, |this| {
                        this.text_color(theme.foreground)
                            .font_weight(FontWeight::SEMIBOLD)
                    })
                    .when(!active, |this| this.text_color(theme.muted_foreground))
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(label.to_string()),
            );
        let row = bare_row()
            .px_0()
            .id(SharedString::from(format!("session-group-{group_key}")))
            .when(active, |this| {
                this.bg(theme.primary.opacity(0.08)).rounded_md()
            })
            .child(
                h_flex()
                    .items_center()
                    .gap_1()
                    .w_full()
                    .min_w(px(0.))
                    .child(main.click(theme, move |event, window, cx| {
                        cx.stop_propagation();
                        let target = main_target.clone();
                        let owned = main_owned.clone();
                        let double_click = event.click_count() >= 2;
                        let _ = target.update(cx, |this, cx| {
                            if double_click {
                                if let Some(workspace_id) = owned.clone() {
                                    this.open_workspace(workspace_id, window, cx);
                                }
                            } else {
                                this.session_menu.active_workspace_id = owned.clone();
                                if let Some(workspace_id) = owned {
                                    this.collapsed_workspaces
                                        .retain(|folded| folded != &workspace_id);
                                } else {
                                    this.collapsed_orphans = false;
                                }
                            }
                            cx.notify();
                        });
                    }))
                    .child(
                        Button::new(SharedString::from(format!("session-menu-{group_key}")))
                            .ghost()
                            .compact()
                            .icon(gpui_kit::assets::IconName::Ellipsis)
                            .tooltip(tr(self.lang, "taskMoreActions"))
                            .dropdown_menu_with_anchor(group_menu_anchor, move |menu, _, _| {
                                fill_group_menu(
                                    menu,
                                    menu_weak.clone(),
                                    menu_lang,
                                    menu_owned.clone(),
                                    collapsed,
                                )
                            })
                            .on_open_change(move |open, window, cx| {
                                if !*open {
                                    return;
                                }
                                let upward = group_menu_opens_upward(
                                    window.mouse_position().y.as_f32(),
                                    window.viewport_size().height.as_f32(),
                                    menu_has_workspace,
                                );
                                let target = direction_weak.clone();
                                let _ = target.update(cx, |this, cx| {
                                    if this.session_menu.group_menu_upward != upward {
                                        this.session_menu.group_menu_upward = upward;
                                        cx.notify();
                                    }
                                });
                            }),
                    ),
            );
        match context_owned {
            Some(workspace_id) => {
                let menu_workspace_id = Rc::new(workspace_id);
                row.context_menu(move |menu, _, _| {
                    fill_workspace_menu(
                        menu,
                        context_weak.clone(),
                        menu_lang,
                        menu_workspace_id.clone(),
                    )
                })
                .into_any_element()
            }
            None => row.into_any_element(),
        }
    }
}

/// The sort menu's options, read from the shell so the check mark matches the
/// value in force. Built per expand: the menu builder runs again on every open
/// (`ui::select` 文件头的同一条理由)。
fn sort_menu_options(weak: &WeakEntity<Shell>, cx: &App) -> Rc<Vec<SelectOption>> {
    let (lang, current) = match weak.upgrade() {
        Some(shell) => {
            let this = shell.read(cx);
            (this.lang, this.session_sort)
        }
        None => (Lang::En, SessionSort::Updated),
    };
    Rc::new(
        [SessionSort::Updated, SessionSort::Created]
            .into_iter()
            .map(|sort| {
                let label = match sort {
                    SessionSort::Updated => tr(lang, "sessionSortUpdated").to_string(),
                    SessionSort::Created => tr(lang, "sessionSortCreated").to_string(),
                };
                let target = weak.clone();
                SelectOption {
                    label,
                    active: current == sort,
                    pick: Rc::new(move |_, _, cx| {
                        let target = target.clone();
                        let _ = target.update(cx, |this, cx| {
                            this.session_sort = sort;
                            cx.notify();
                        });
                    }),
                }
            })
            .collect::<Vec<_>>(),
    )
}

/// 分组头「⋯」菜单：折叠 / 展开该组、新建会话，以及工作区独有的一项编程模式。
/// 原来这三件事是三枚独立图标按钮，挤在分组行右端；收进菜单后行里只剩名称、计数与这枚按钮。
fn fill_group_menu(
    menu: PopupMenu,
    weak: WeakEntity<Shell>,
    lang: Lang,
    workspace_id: Option<String>,
    collapsed: bool,
) -> PopupMenu {
    let fold_key: &'static str = if collapsed {
        "detailSectionExpand"
    } else {
        "detailSectionCollapse"
    };
    let fold_target = weak.clone();
    let fold_owned = workspace_id.clone();
    let mut menu = menu.min_w(px(176.)).item(
        PopupMenuItem::new(tr(lang, fold_key).to_string()).on_click(move |_, _, cx| {
            let target = fold_target.clone();
            let owned = fold_owned.clone();
            let _ = target.update(cx, |this, cx| {
                this.toggle_group(owned.as_deref());
                cx.notify();
            });
        }),
    );
    let add_target = weak.clone();
    let add_owned = workspace_id.clone();
    menu = menu.item(
        PopupMenuItem::new(tr(lang, "sessionAdd").to_string()).on_click(move |_, window, cx| {
            let target = add_target.clone();
            let owned = add_owned.clone();
            let _ = target.update(cx, |this, cx| {
                this.add_session_to_group(owned.as_deref(), window, cx);
                cx.notify();
            });
        }),
    );
    if let Some(workspace_id) = workspace_id {
        let code_target = weak;
        menu = menu.item(
            PopupMenuItem::new(tr(lang, "workspaceOpenCodeMode").to_string()).on_click(
                move |_, window, cx| {
                    let target = code_target.clone();
                    let workspace_id = workspace_id.clone();
                    let _ = target.update(cx, |this, cx| {
                        this.open_code_mode(&workspace_id, window, cx);
                    });
                },
            ),
        );
    }
    menu
}

/// 菜单填充与 `ui::select::fill_menu` 同形（那一版是私有函数）：展开时重建全部项。
fn fill_session_menu(menu: PopupMenu, options: &Rc<Vec<SelectOption>>) -> PopupMenu {
    let menu = menu.min_w(px(176.)).max_w(px(240.));
    let mut menu = menu;
    for option in options.iter() {
        let pick = option.pick.clone();
        menu = menu.item(
            PopupMenuItem::new(option.label.clone())
                .checked(option.active)
                .on_click(move |event, window, cx| pick(event, window, cx)),
        );
    }
    menu
}
