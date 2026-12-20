//! The skills page and its writes: the root list, the add-skill dialog entry,
//! refresh and delete.
//!
//! This is the one feature whose evidence is a folder tree rather than a
//! table, so its actions touch the file system and never the store
//! (ADR-022/033/035/104/105).

use std::rc::Rc;

use crate::*;

pub(crate) fn load_skills(store: &dao_rs::Store, lang: Lang) -> Result<SkillsLoad, String> {
    // `stored_skill_roots` returns `None` for "never configured" and `Some([])` for
    // "configured empty", and `resolve_roots` needs both cases to stay distinct —
    // the empty list still falls through to `SKILLS_ROOT`, as the source does.
    let stored = store
        .stored_skill_roots()
        .map_err(|error| trf(lang, "guiLoadSkillRootsFailed", &[&error.to_string()]))?;
    let stored: Option<Vec<skill_rs::SkillRoot>> = stored.map(|roots| {
        roots
            .into_iter()
            .map(|root| skill_rs::SkillRoot {
                path: root.path,
                is_default: root.is_default,
            })
            .collect()
    });
    // `state.ROOT_DIR / "skills"` is the last resort. `ROOT_DIR` is the folder the
    // database sits in, which is why the database's parent is the equivalent here.
    let fallback_root = database_path()
        .parent()
        .map(|dir| dir.join("skills"))
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let skills_env = std::env::var("SKILLS_ROOT").ok();
    // `_skills_root_source`, in its order: a stored non-empty list wins, then the
    // environment variable, then the built-in folder. `Some([])` is not "database" —
    // the source tests truthiness, so an empty list has no source of its own.
    let source = match &stored {
        Some(roots) if !roots.is_empty() => "database",
        _ if skills_env
            .as_deref()
            .is_some_and(|value| !value.trim().is_empty()) =>
        {
            "env"
        }
        _ => "default",
    };
    let roots = skill_rs::resolve_roots(stored.as_deref(), skills_env.as_deref(), &fallback_root);
    Ok(SkillsLoad {
        default_root: skill_rs::resolve_root(&roots),
        skills: skill_rs::list_skills_in_roots(&roots),
        roots,
        source,
    })
}

/// What 添加 can refuse: a path over the schema's 1024-character limit, or one
/// already in the list (the source compares lower-cased, so a case-only variant
/// is the same folder).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SkillRootAddError {
    TooLong,
    Duplicate,
}

/// `SkillManager.jsx`'s `addRoot`: trim (blank is a silent no-op), refuse a
/// case-insensitive duplicate, append, and let the very first root be the default.
pub(crate) fn added_skill_root(
    roots: &[skill_rs::SkillRoot],
    raw: &str,
) -> Result<Option<Vec<skill_rs::SkillRoot>>, SkillRootAddError> {
    let path = raw.trim();
    if path.is_empty() {
        return Ok(None);
    }
    if path.chars().count() > dao_rs::MAX_SKILL_ROOT_CHARS {
        return Err(SkillRootAddError::TooLong);
    }
    if roots
        .iter()
        .any(|root| root.path.to_lowercase() == path.to_lowercase())
    {
        return Err(SkillRootAddError::Duplicate);
    }
    let mut next = roots.to_vec();
    let is_default = next.is_empty();
    next.push(skill_rs::SkillRoot {
        path: path.to_string(),
        is_default,
    });
    Ok(Some(next))
}

/// `SkillManager.jsx`'s `removeRoot`: the last root is kept (the button is
/// disabled at one root), and when the default leaves, the first survivor takes
/// the flag.
pub(crate) fn removed_skill_root(
    roots: &[skill_rs::SkillRoot],
    index: usize,
) -> Option<Vec<skill_rs::SkillRoot>> {
    if index >= roots.len() || roots.len() <= 1 {
        return None;
    }
    let mut next: Vec<skill_rs::SkillRoot> = roots
        .iter()
        .enumerate()
        .filter(|(position, _)| *position != index)
        .map(|(_, root)| root.clone())
        .collect();
    if !next.iter().any(|root| root.is_default) {
        // At least two roots were present and one was removed, so one remains.
        next[0].is_default = true;
    }
    Some(next)
}

/// `SkillManager.jsx`'s `makeDefault`: exactly the clicked root carries the flag.
pub(crate) fn default_skill_root(
    roots: &[skill_rs::SkillRoot],
    index: usize,
) -> Vec<skill_rs::SkillRoot> {
    roots
        .iter()
        .enumerate()
        .map(|(position, root)| skill_rs::SkillRoot {
            path: root.path.clone(),
            is_default: position == index,
        })
        .collect()
}

impl Shell {
    /// Title-row actions: 刷新技能 and 添加技能, the source `panel-titlebar` pair.
    ///
    /// Refresh rereads the roots and rescans them; 添加技能 opens the window-level
    /// add-skill dialog (`AddSkillDialog.jsx`), whose three paths live in
    /// `pages/skills_add.rs`.
    pub(crate) fn skills_header_actions(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let refresh_target = weak.clone();
        let add_target = weak;
        h_flex()
            .items_center()
            .gap_3()
            .child(
                action_button(theme, tr(self.lang, "skillListRefresh"), false)
                    .id("refresh-skills")
                    .click(theme, move |_, _, app| {
                        let _ = refresh_target.update(app, |this, cx| {
                            this.skill_roots_error = None;
                            this.skill_delete_error = None;
                            if let Err(error) = this.reload_skills() {
                                this.skill_roots_error = Some(error);
                            }
                            cx.notify();
                        });
                    }),
            )
            .child(
                action_button(theme, tr(self.lang, "skillAdd"), false)
                    .id("add-skill")
                    .click(theme, move |_, window, app| {
                        let _ = add_target.update(app, |this, cx| {
                            this.open_skill_add(window, cx);
                            cx.notify();
                        });
                    }),
            )
            .into_any_element()
    }

    /// The skills library: where the folders are, and what is in each of them.
    ///
    /// The page mirrors `SkillManager.jsx`: a root-folder panel, a search bar
    /// (scope + box) and one merged table. The root panel lists the stored roots
    /// — path, 默认 badge or 设为默认, 移除 — above an add box whose placeholder is
    /// 例如 E:/skills. Every root action writes the whole list immediately (the
    /// source has no save button; ADR-105 supersedes the draft editor of
    /// ADR-033/069). The skills themselves are one merged table (ADR-104), with
    /// the absolute path per row so two roots holding the same folder name both
    /// stay visible.
    pub(crate) fn skills_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let data = &self.data;
        let weak: WeakEntity<Self> = cx.weak_entity();

        let roots: Vec<(String, bool)> = data
            .skill_roots
            .iter()
            .map(|root| (root.path.clone(), root.is_default))
            .collect();

        // The source panel's `.skill-search-bar`: a scope and a box, filtering the list
        // already loaded. Read, not stored — the input owns the text, and copying it
        // into a field is how a search box ends up one keystroke behind the list.
        let query = self.skill_search.read(cx).value().to_string();
        let needle = query.trim().to_string();
        let visible: Vec<&Skill> = data
            .skills
            .iter()
            .filter(|skill| skill_matches(&query, self.skill_scope, skill))
            .collect();

        // The root folder card: heading, hint, one row per root, the add form and
        // the last error. Its shape is the source's `.skill-root-*` block.
        let mut roots_panel = v_flex()
            .flex_shrink_0()
            .gap_2()
            .p_4()
            .rounded_lg()
            .border_1()
            .border_color(theme.border)
            .child(div().text_sm().child(tr(self.lang, "skillRootTitle")))
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr(self.lang, "skillRootsHint")),
            );
        if roots.is_empty() {
            roots_panel = roots_panel.child(empty_note(theme, tr(self.lang, "guiSkillRootsEmpty")));
        } else {
            let mut list = v_flex().gap_2();
            for (index, (path, is_default)) in roots.iter().enumerate() {
                let mut line = h_flex()
                    .id(SharedString::from(format!("skill-root-{index}")))
                    .gap_3()
                    .items_center()
                    .px_3()
                    .py_2()
                    .rounded_md()
                    .border_1()
                    .border_color(theme.border)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .font_family(theme.mono_font_family.clone())
                            .child(path.clone()),
                    );
                if *is_default {
                    line = line.child(status_badge(
                        theme,
                        tr(self.lang, "skillRootDefault"),
                        theme.primary,
                    ));
                } else {
                    let target = weak.clone();
                    let chosen = index;
                    line = line.child(
                        action_button(theme, tr(self.lang, "skillRootSetDefault"), false)
                            .id(SharedString::from(format!("skill-default-{index}")))
                            .click(theme, move |_, _, app| {
                                let _ = target.update(app, |this, cx| {
                                    this.set_default_skill_root(chosen);
                                    cx.notify();
                                });
                            }),
                    );
                }
                // The last root cannot be removed: the source disables that button
                // while only one root remains, and the route refuses an empty list.
                if roots.len() <= 1 {
                    line = line.child(
                        div()
                            .flex_shrink_0()
                            .px_3()
                            .py_1()
                            .rounded_md()
                            .border_1()
                            .border_color(theme.border)
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(tr(self.lang, "skillRootRemove")),
                    );
                } else {
                    let target = weak.clone();
                    let removed = index;
                    line = line.child(
                        action_button(theme, tr(self.lang, "skillRootRemove"), true)
                            .id(SharedString::from(format!("skill-remove-{index}")))
                            .click(theme, move |_, _, app| {
                                let _ = target.update(app, |this, cx| {
                                    this.remove_skill_root(removed);
                                    cx.notify();
                                });
                            }),
                    );
                }
                list = list.child(line);
            }
            roots_panel = roots_panel.child(list);
        }

        let add_target = weak.clone();
        roots_panel = roots_panel.child(
            h_flex()
                .gap_2()
                .items_center()
                .child(
                    div()
                        .flex_1()
                        .child(Input::new(&self.skill_root_input).cleanable(true)),
                )
                .child(
                    action_button(theme, tr(self.lang, "skillRootAdd"), false)
                        .id("skill-add")
                        .click(theme, move |_, window, app| {
                            let _ = add_target.update(app, |this, cx| {
                                this.add_skill_root(window, cx);
                                cx.notify();
                            });
                        }),
                ),
        );
        if let Some(error) = &self.skill_roots_error {
            roots_panel =
                roots_panel.child(div().text_xs().text_color(theme.red).child(error.clone()));
        }
        if let Some(error) = &self.skill_delete_error {
            roots_panel =
                roots_panel.child(div().text_xs().text_color(theme.red).child(error.clone()));
        }

        let mut content = v_flex().gap_4().child(roots_panel);

        // Scope is a dropdown ahead of the box (ADR-104), the same move the memories
        // page made (ADR-081): closed it names the active scope, so "which field is
        // being searched" is visible without opening it, and the row stays on one
        // line in the longer languages. Both numbers because "3" alone cannot say
        // whether 3 is all of them — the source prints `matched/total` for the same
        // reason.
        let current_scope = self.skill_scope;
        let scope_options: Vec<SelectOption> = SkillScope::OPTIONS
            .into_iter()
            .map(|(scope, _)| {
                let target = weak.clone();
                SelectOption {
                    label: scope.label(self.lang).to_string(),
                    active: scope == current_scope,
                    pick: Rc::new(move |_, _, cx| {
                        let _ = target.update(cx, |this, cx| {
                            this.skill_scope = scope;
                            cx.notify();
                        });
                    }),
                }
            })
            .collect();
        content = content.child(
            h_flex()
                .items_center()
                .gap_2()
                .child(dropdown_button(
                    "skill-scope",
                    current_scope.label(self.lang).to_string(),
                    scope_options,
                    // 向下展开：这一行在窗口顶部，向上会把菜单弹到窗口外。
                    Anchor::TopLeft,
                ))
                .child(
                    div()
                        .w(px(300.))
                        .child(Input::new(&self.skill_search).cleanable(true)),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(format!("{} / {}", visible.len(), data.skills.len())),
                ),
        );

        // One merged table (ADR-104): every skill from every root, in root order,
        // with its absolute path as the third column.
        let mut rows = v_flex();
        if data.skills.is_empty() {
            rows = rows.child(empty_note(theme, tr(self.lang, "skillListEmpty")));
        } else if visible.is_empty() {
            rows = rows.child(empty_note(
                theme,
                trf(self.lang, "guiSkillNoMatchFor", &[&needle]),
            ));
        }
        for skill in &visible {
            // Armed by the pair, so a rescan between the clicks cannot move the
            // confirmation onto another root's skill of the same name.
            let target = weak.clone();
            let named_root = skill.root.clone();
            let name = skill.name.clone();
            let action = Some(
                action_button(theme, tr(self.lang, "modelDelete"), true)
                    .id(SharedString::from(format!(
                        "skill-delete-{}-{}",
                        skill.root, skill.name
                    )))
                    .click(theme, move |_, _, app| {
                        let _ = target.update(app, |this, cx| {
                            this.open_skill_delete(&named_root, &name);
                            cx.notify();
                        });
                    })
                    .into_any_element(),
            );
            rows = rows.child(skill_row(theme, skill, action));
        }
        content = content.child(
            table_frame(theme)
                .child(skill_header(theme, self.lang))
                .child(rows),
        );

        v_flex()
            .id("skills-scroll")
            .flex_1()
            .gap_4()
            .overflow_y_scroll()
            .track_scroll(&self.skills_scroll)
            .child(content)
            .into_any_element()
    }

    /// Add the typed root and save the whole list immediately.
    ///
    /// The source's `addRoot`: trim, refuse a case-insensitive duplicate
    /// (`skillRootDuplicate`), append as the default only when the list was empty,
    /// PUT the list, and clear the box only once the write succeeded.
    pub(crate) fn add_skill_root(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.skill_roots_error = None;
        self.skill_delete_error = None;
        let raw = self.skill_root_input.read(cx).value().to_string();
        match added_skill_root(&self.data.skill_roots, &raw) {
            Ok(None) => {}
            Ok(Some(next)) => {
                if self.save_skill_roots(next) {
                    self.skill_root_input
                        .update(cx, |state, cx| state.set_value("", window, cx));
                }
            }
            Err(SkillRootAddError::TooLong) => {
                self.skill_roots_error = Some(trf(
                    self.lang,
                    "guiSkillRootMaxChars",
                    &[&dao_rs::MAX_SKILL_ROOT_CHARS.to_string()],
                ));
            }
            Err(SkillRootAddError::Duplicate) => {
                self.skill_roots_error = Some(tr(self.lang, "skillRootDuplicate").to_string());
            }
        }
    }

    /// Remove one root and save; the first remaining root becomes the default
    /// when the removed one carried the flag. The last root is never removed.
    pub(crate) fn remove_skill_root(&mut self, index: usize) {
        self.skill_roots_error = None;
        self.skill_delete_error = None;
        if let Some(next) = removed_skill_root(&self.data.skill_roots, index) {
            self.save_skill_roots(next);
        }
    }

    /// Mark one root as the default and save the whole list.
    pub(crate) fn set_default_skill_root(&mut self, index: usize) {
        self.skill_roots_error = None;
        self.skill_delete_error = None;
        if index >= self.data.skill_roots.len() {
            return;
        }
        let next = default_skill_root(&self.data.skill_roots, index);
        self.save_skill_roots(next);
    }

    /// `PUT /api/admin/skills-roots`: the whole list, in one write, then rescan.
    fn save_skill_roots(&mut self, next: Vec<skill_rs::SkillRoot>) -> bool {
        let draft: Vec<dao_rs::SkillRoot> = next
            .iter()
            .map(|root| dao_rs::SkillRoot {
                path: root.path.clone(),
                is_default: root.is_default,
            })
            .collect();
        let written = match self.store.as_ref() {
            None => return false,
            Some(store) => store.set_skill_roots(&draft),
        };
        match written {
            Err(error) => {
                self.skill_roots_error = Some(error.detail());
                false
            }
            Ok(_roots) => {
                if let Err(error) = self.reload_skills() {
                    self.skill_roots_error = Some(error);
                }
                true
            }
        }
    }

    /// 点行上的「移除」：只挂起确认层，不写盘（ADR-104）。
    ///
    /// 记住的是 `(root, name)` 这一对，不是行号：两个根文件夹可以有同名技能，重新扫描
    /// 也会改行序，这一对才是技能的唯一身份（删除路由也按它定位）。
    pub(crate) fn open_skill_delete(&mut self, root: &str, name: &str) {
        self.skill_delete_error = None;
        self.skill_delete_pending = Some((root.to_string(), name.to_string()));
    }

    /// 取消 / 点遮罩：收起确认层，什么都不做。
    pub(crate) fn cancel_skill_delete(&mut self) {
        self.skill_delete_pending = None;
    }

    /// 确认层里按下「确认」：按挂起的那一对删文件夹。
    ///
    /// 失败时先收层、红字留在页内——遮罩还盖着的话那句话没人看得见（ADR-070）。
    pub(crate) fn confirm_skill_delete(&mut self) {
        let Some((root, name)) = self.skill_delete_pending.take() else {
            return;
        };
        self.skill_delete_error = None;
        match skill_rs::delete_skill_from_roots(&self.data.skill_roots, &name, &root) {
            Err(error) => self.skill_delete_error = Some(error.detail()),
            Ok(()) => {
                if let Err(error) = self.reload_skills() {
                    self.skill_delete_error = Some(error);
                }
            }
        }
    }

    /// 删除技能的确认层（ADR-104）：一句问话、两枚按钮。遮罩可以点掉，卡片自己
    /// `occlude`（与模型页 ADR-079 / 工作区页 ADR-083 同一形状）。
    pub(crate) fn skill_delete_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let Some((_, name)) = &self.skill_delete_pending else {
            // `render` 只在 `Some` 时挂这一层；这里留一个空元素而不是 panic。
            return div().into_any_element();
        };
        let dismiss_target = weak.clone();
        let cancel_target = weak.clone();
        let confirm_target = weak;
        div()
            .id("skill-delete-modal")
            .absolute()
            .inset_0()
            .occlude()
            .child(
                div()
                    .id("skill-delete-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(theme.overlay)
                    .on_any_mouse_down(move |_, _, app| {
                        let _ = dismiss_target.update(app, |this, cx| {
                            this.cancel_skill_delete();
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
                            .id("skill-delete-card")
                            .occlude()
                            .w(px(SKILL_CONFIRM_WIDTH))
                            .gap_3()
                            .p_4()
                            .rounded_lg()
                            .border_1()
                            .border_color(theme.border)
                            .bg(theme.background)
                            .child(
                                div().text_sm().child(format!(
                                    "{} ({name})",
                                    tr(self.lang, "skillDeleteConfirm")
                                )),
                            )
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
                                        .id("cancel-skill-delete")
                                        .click(
                                            theme,
                                            move |_, _, app| {
                                                let _ = cancel_target.update(app, |this, cx| {
                                                    this.cancel_skill_delete();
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
                                        .id("confirm-skill-delete")
                                        .click(
                                            theme,
                                            move |_, _, app| {
                                                let _ = confirm_target.update(app, |this, cx| {
                                                    this.confirm_skill_delete();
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

    /// Re-read the roots and rescan them after a write.
    ///
    /// Scoped to the skills page, like `reload_memories`: a failed reread must not turn
    /// a saved list into an error on some other page.
    pub(crate) fn reload_skills(&mut self) -> Result<(), String> {
        let loaded = match self.store.as_ref() {
            None => return Ok(()),
            Some(store) => load_skills(store, self.lang)?,
        };
        self.data.skill_roots = loaded.roots;
        self.data.skills = loaded.skills;
        self.data.skill_default_root = loaded.default_root;
        self.data.skill_root_source = loaded.source;
        Ok(())
    }
}
