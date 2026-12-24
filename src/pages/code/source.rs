//! 版本控制面板：后台跑 `git status --porcelain -b`，显示当前分支与改动，
//! 支持树形 / 列表两种排布（初始取全局配置的默认值，ADR-139），点改动打开文件。

use gpui_kit::assets::IconName;

use super::model::code_git_change_badge;
use crate::*;

impl Shell {
    pub(crate) fn refresh_code_git(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.code.root.clone() else {
            return;
        };
        self.code.git_generation += 1;
        let generation = self.code.git_generation;
        self.code.git_busy = true;
        self.code.git_error = None;
        eprintln!("[code] git status root={}", self.code.root_path);
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { code_rs::git_status(&root) })
                .await;
            if let Some(shell) = this.upgrade() {
                shell.update(cx, |this, _cx| {
                    if this.code.git_generation != generation || this.code.root.is_none() {
                        return;
                    }
                    this.code.git_busy = false;
                    eprintln!(
                        "[code] git is_repo={} branch={} changes={} message={}",
                        result.is_repo,
                        result.branch,
                        result.changes.len(),
                        result.message
                    );
                    this.code.git = Some(result);
                });
            }
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn code_source_panel(&self, cx: &mut Context<Self>, theme: &Theme) -> AnyElement {
        let lang = self.lang;
        let tree_view = self.code.git_tree_view;
        let weak = cx.weak_entity();
        let menu_target = weak;
        let header = h_flex()
            .items_center()
            .justify_between()
            .px_2()
            .py_1()
            .flex_shrink_0()
            .child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr(lang, "codeViewSource")),
            )
            .child(
                Button::new("code-source-more")
                    .ghost()
                    .compact()
                    .icon(IconName::Ellipsis)
                    .tooltip(tr(lang, "codeSourceMore"))
                    .dropdown_menu_with_anchor(Anchor::BottomRight, move |menu, _, _| {
                        let mut menu = menu.min_w(px(180.));
                        let w = menu_target.clone();
                        menu = menu.item(
                            PopupMenuItem::new(tr(lang, "codeRefresh").to_string()).on_click(
                                move |_, _, cx| {
                                    let target = w.clone();
                                    let _ = target.update(cx, |this, cx| {
                                        this.refresh_code_git(cx);
                                    });
                                },
                            ),
                        );
                        let w = menu_target.clone();
                        menu = menu.item(
                            PopupMenuItem::new(tr(lang, "codeGitTreeView").to_string())
                                .checked(tree_view)
                                .on_click(move |_, _, cx| {
                                    let target = w.clone();
                                    let _ = target.update(cx, |this, cx| {
                                        this.code.git_tree_view = true;
                                        cx.notify();
                                    });
                                }),
                        );
                        let w = menu_target.clone();
                        menu = menu.item(
                            PopupMenuItem::new(tr(lang, "codeGitListView").to_string())
                                .checked(!tree_view)
                                .on_click(move |_, _, cx| {
                                    let target = w.clone();
                                    let _ = target.update(cx, |this, cx| {
                                        this.code.git_tree_view = false;
                                        cx.notify();
                                    });
                                }),
                        );
                        menu
                    }),
            );
        let panel = v_flex().size_full().min_h(px(0.)).child(header);
        // 源 `CodeSourceControl` 只在还没有任何结果时显示加载提示；点刷新时
        // 保留旧分支与改动列表，避免面板闪空。
        let body = if self.code.git_busy && self.code.git.is_none() {
            self.code_source_note(theme, tr(lang, "codeLoading"))
        } else if let Some(error) = &self.code.git_error {
            v_flex()
                .p_2()
                .child(div().text_xs().text_color(theme.red).child(error.clone()))
        } else if let Some(git) = &self.code.git {
            if !git.is_repo {
                let mut block = self.code_source_note(theme, tr(lang, "codeGitNoRepo"));
                if !git.message.is_empty() {
                    block = block.child(
                        div()
                            .mt_1()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(git.message.clone()),
                    );
                }
                block
            } else {
                let branch = code_git_branch_label(git);
                let mut block = v_flex().p_2().gap_2().w_full().child(
                    h_flex().items_center().gap_2().child(
                        h_flex()
                            .items_center()
                            .gap_1()
                            .flex_1()
                            .min_w(px(0.))
                            .child(
                                Icon::new(IconName::GitBranch)
                                    .size(px(12.))
                                    .text_color(theme.muted_foreground),
                            )
                            .child(div().text_xs().whitespace_nowrap().text_ellipsis().child(
                                if branch.is_empty() {
                                    tr(lang, "codeGitBranch").to_string()
                                } else {
                                    branch.to_string()
                                },
                            )),
                    ),
                );
                if !git.message.is_empty() {
                    block = block.child(
                        div()
                            .text_xs()
                            .text_color(theme.red)
                            .child(git.message.clone()),
                    );
                }
                if git.changes.is_empty() {
                    block = block.child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(tr(lang, "codeGitClean")),
                    );
                } else if self.code.git_tree_view {
                    block = block.child(self.code_git_tree(cx, theme, &git.changes));
                } else {
                    block = block.child(self.code_git_list(cx, theme, &git.changes));
                }
                block
            }
        } else {
            v_flex()
                .p_2()
                .child(div().text_xs().text_color(theme.muted_foreground).child(""))
        };
        panel
            .child(
                div()
                    .id("code-source-scroll")
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_y_scroll()
                    .child(body),
            )
            .into_any_element()
    }

    fn code_source_note(&self, theme: &Theme, text: &str) -> Div {
        v_flex().p_2().child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(text.to_string()),
        )
    }

    fn code_git_list(
        &self,
        cx: &mut Context<Self>,
        theme: &Theme,
        changes: &[code_rs::CodeGitChange],
    ) -> AnyElement {
        let mut list = v_flex().gap(px(1.)).w_full();
        for (index, change) in changes.iter().enumerate() {
            // 源列表视图显示完整路径（树形视图才只显示文件名）。
            let label = change.path.clone();
            list = list.child(self.code_git_change_row(cx, theme, index, 0, &label, change));
        }
        list.into_any_element()
    }

    fn code_git_tree(
        &self,
        cx: &mut Context<Self>,
        theme: &Theme,
        changes: &[code_rs::CodeGitChange],
    ) -> AnyElement {
        let rows = code_git_tree_rows(changes, &self.code.git_collapsed);
        let mut list = v_flex().gap(px(1.)).w_full().p_1();
        let mut index = 0usize;
        for row in rows {
            match row {
                GitTreeRow::Folder {
                    path,
                    name,
                    depth,
                    count,
                    collapsed,
                } => {
                    let weak = cx.weak_entity();
                    let folder_toggle = path.clone();
                    let chevron = if collapsed {
                        IconName::ChevronRight
                    } else {
                        IconName::ChevronDown
                    };
                    // 版本控制也走 Material Icon Theme（ADR-133）：文件夹按名字与
                    // 展开态选图标，颜色由 SVG 自带（不挂 `text_color`）。
                    let folder_icon = crate::assets::material_icons::icon_path(
                        crate::assets::material_icons::folder_icon_id(&name, !collapsed),
                    );
                    list = list.child(
                        h_flex()
                            .id(SharedString::from(format!("code-git-folder-{path}")))
                            .items_center()
                            .gap_1()
                            .w_full()
                            .pl(px(8. + depth as f32 * 12.))
                            .pr_1()
                            .py(px(2.))
                            .rounded_md()
                            .child(
                                Icon::new(chevron)
                                    .size(px(12.))
                                    .text_color(theme.muted_foreground),
                            )
                            .child(gpui_kit::img(folder_icon).size(px(15.)).into_any_element())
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
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(count.to_string()),
                            )
                            .click(theme, move |_, _, app| {
                                let target = weak.clone();
                                let folder = folder_toggle.clone();
                                let _ = target.update(app, |this, cx| {
                                    if !this.code.git_collapsed.remove(&folder) {
                                        this.code.git_collapsed.insert(folder);
                                    }
                                    cx.notify();
                                });
                            }),
                    );
                }
                GitTreeRow::File { depth, change } => {
                    let label = change
                        .path
                        .rsplit('/')
                        .next()
                        .unwrap_or(&change.path)
                        .to_string();
                    list = list
                        .child(self.code_git_change_row(cx, theme, index, depth, &label, &change));
                    index += 1;
                }
            }
        }
        list.into_any_element()
    }

    fn code_git_change_row(
        &self,
        cx: &mut Context<Self>,
        theme: &Theme,
        index: usize,
        depth: usize,
        label: &str,
        change: &code_rs::CodeGitChange,
    ) -> Stateful<Div> {
        let weak = cx.weak_entity();
        let path = change.path.clone();
        let status = change.status.trim().to_string();
        let tone = git_change_tone(&status);
        let color = match tone {
            GitChangeTone::Untracked => theme.muted_foreground,
            GitChangeTone::Deleted => theme.red,
            GitChangeTone::Added => theme.primary,
            GitChangeTone::Modified => theme.foreground,
        };
        // 源徽标直接显示 `file.status`（可能是 `??`、`MM` 两个字符）。
        let badge = code_git_change_badge(&status);
        let name = path.rsplit('/').next().unwrap_or(&path).to_string();
        let label = label.to_string();
        h_flex()
            .id(SharedString::from(format!(
                "code-git-change-{path}-{index}"
            )))
            .items_center()
            .gap_2()
            .w_full()
            .pl(px(8. + depth as f32 * 12.))
            .pr_1()
            .py(px(2.))
            .rounded_md()
            .child(
                div()
                    .flex_shrink_0()
                    .w(px(22.))
                    .py(px(1.))
                    .rounded_sm()
                    .bg(theme.muted)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_xs()
                    .font_weight(FontWeight::BOLD)
                    .text_color(color)
                    .child(badge),
            )
            .child(
                // 文件名取路径末段再选图标，`web/package.json` 才能命中 npm 图标。
                gpui_kit::img(crate::assets::material_icons::icon_path(
                    crate::assets::material_icons::file_icon_id(&name),
                ))
                .size(px(15.))
                .into_any_element(),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .text_xs()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(label),
            )
            .click(theme, move |_, window, app| {
                let target = weak.clone();
                let path = path.clone();
                let _ = target.update(app, |this, cx| {
                    this.open_code_file(&path, window, cx);
                    cx.notify();
                });
            })
    }
}
