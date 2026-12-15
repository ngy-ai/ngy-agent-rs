//! The skills page and its writes: the root list, import, delete.
//!
//! This is the one feature whose evidence is a folder tree rather than a
//! table, so its actions touch the file system and never the store
//! (ADR-022/033/035).

use std::rc::Rc;

use crate::*;

pub(crate) fn load_skills(
    store: &dao_rs::Store,
    lang: Lang,
) -> Result<SkillsLoad, String> {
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

impl Shell {
    /// The skills library: where the folders are, and what is in each of them.
    ///
    /// The source page is one table under a search bar, a root editor and three
    /// buttons (add, refresh, delete). What a flat list cannot say is kept above it:
    /// the root panel still lists every root, its count and the default root; the
    /// skills themselves are one merged table (ADR-104), with the absolute path in
    /// place of the folder name — the root is visible per row rather than as a
    /// section heading, so two roots holding a same-named folder both stay visible.
    ///
    /// Write mode adds the root editor's controls, an import box (a local folder
    /// copied into the default root — the source dialog's folder picker, ZIP and
    /// GitHub faces all end at the same route, and this window has no picker) and a
    /// remove per row that opens a window-level confirmation modal, armed by
    /// `(root, name)` so two roots holding the same folder name cannot be confused.
    /// Search and paging are still not here.
    pub(crate) fn skills_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let data = &self.data;
        let weak: WeakEntity<Self> = cx.weak_entity();

        // The page is a form, so it shows the **draft**, not the stored list: a form
        // showing a different list from the one a save would store is the one thing
        // worse than no form at all (ADR-069).
        let shown: Vec<(String, bool)> = self
            .skill_roots_draft
            .iter()
            .map(|root| (root.path.clone(), root.is_default))
            .collect();
        let shown_default = shown
            .iter()
            .find(|(_, is_default)| *is_default)
            .map(|(path, _)| path.clone())
            .unwrap_or_default();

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

        let mut roots_panel = v_flex()
            .flex_shrink_0()
            .gap_2()
            .p_4()
            .rounded_lg()
            .border_1()
            .border_color(theme.border)
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_6()
                    .child(fact(theme, tr(self.lang, "guiRootFolders"), shown.len().to_string()))
                    .child(fact(theme, tr(self.lang, "menuSkills"), data.skills.len().to_string()))
                    .child(fact(
                        theme,
                        tr(self.lang, "guiDefaultRoot"),
                        if shown_default.is_empty() {
                            "-".to_string()
                        } else {
                            shown_default.clone()
                        },
                    ))
                    .child(fact(
                        theme,
                        tr(self.lang, "memoryConfigSource"),
                        skill_root_source_label(data.skill_root_source, self.lang).to_string(),
                    )),
            );
        for (index, (path, is_default)) in shown.iter().enumerate() {
            let count = data
                .skills
                .iter()
                .filter(|skill| skill.root == *path)
                .count();
            let mut line = h_flex()
                .id(SharedString::from(format!("skill-root-{index}")))
                .gap_3()
                .items_center()
                .child(div().flex_1().text_sm().child(path.clone()));
            if *is_default {
                line = line.child(status_badge(theme, tr(self.lang, "skillRootDefault"), theme.primary).into_any_element());
            }
            line = line.child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(trf(
                        self.lang,
                        "guiSkillCount",
                        &[&count.to_string()],
                    )),
            );
            if !*is_default {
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
            roots_panel = roots_panel.child(line);
        }

        // One box, one button: adding a root is the only edit that needs typing, so
        // it gets the row, and "add" only stages the entry — the save below writes.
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
                .child(action_button(theme, tr(self.lang, "skillRootAdd"), false).id("skill-add").click(
                    theme,
                    move |_, window, app| {
                        let _ = add_target.update(app, |this, cx| {
                            this.add_skill_root(window, cx);
                            cx.notify();
                        });
                    },
                )),
        );
        let save_target = weak.clone();
        roots_panel = roots_panel.child(
            h_flex()
                .gap_3()
                .items_center()
                .child(
                    action_button(theme, tr(self.lang, "guiSaveSkillRoots"), false)
                        .id("skill-save")
                        .click(theme, move |_, _, app| {
                            let _ = save_target.update(app, |this, cx| {
                                this.save_skill_roots();
                                cx.notify();
                            });
                        }),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(tr(self.lang, "guiSkillRootsReplaceHint")),
                ),
        );
        if let Some(error) = &self.skill_roots_error {
            roots_panel =
                roots_panel.child(div().text_xs().text_color(theme.red).child(error.clone()));
        }

        // Import copies a folder into the default root, so the line says where it
        // will land: the answer changes the moment the save above is used.
        let import_target = weak.clone();
        roots_panel = roots_panel.child(
            v_flex()
                .gap_2()
                .child(
                    h_flex()
                        .gap_3()
                        .items_center()
                        .child(
                            div()
                                .flex_1()
                                .child(Input::new(&self.skill_import_input).cleanable(true)),
                        )
                        .child(
                            action_button(theme, tr(self.lang, "skillAddGithubImport"), false)
                                .id("skill-import")
                                .click(theme, move |_, window, app| {
                                    let _ = import_target.update(app, |this, cx| {
                                        this.import_skill(window, cx);
                                        cx.notify();
                                    });
                                }),
                        ),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(trf(
                            self.lang,
                            "guiSkillImportCopyHint",
                            &[if data.skill_default_root.is_empty() {
                                "-"
                            } else {
                                data.skill_default_root.as_str()
                            }],
                        )),
                ),
        );
        if let Some(error) = &self.skill_import_error {
            roots_panel =
                roots_panel.child(div().text_xs().text_color(theme.red).child(error.clone()));
        }
        if let Some(error) = &self.skill_delete_error {
            roots_panel =
                roots_panel.child(div().text_xs().text_color(theme.red).child(error.clone()));
        }

        let mut content = v_flex().gap_4().child(roots_panel);
        if shown.is_empty() {
            content = content.child(empty_note(theme, tr(self.lang, "guiSkillRootsEmpty")));
        }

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
        // with its absolute path as the third column. The root panel above still
        // says which roots exist and how many each holds.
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
                action_button(theme, tr(self.lang, "skillRootRemove"), true)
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

    /// Stage what the root box holds. Nothing is written until the save button.
    pub(crate) fn add_skill_root(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.skill_roots_error = None;
        let text = self.skill_root_input.read(cx).value().trim().to_string();
        if text.is_empty() {
            return;
        }
        if text.chars().count() > dao_rs::MAX_SKILL_ROOT_CHARS {
            self.skill_roots_error =
                Some(trf(
                    self.lang,
                    "guiSkillRootMaxChars",
                    &[&dao_rs::MAX_SKILL_ROOT_CHARS.to_string()],
                ));
            return;
        }
        // The route's own duplicate rule, asked before the save: the form should never
        // hold a row that a save would silently drop. `normalize` is the authority on
        // "same folder", so it is asked rather than a second string comparison.
        let mut probe = self.skill_roots_draft.clone();
        probe.push(dao_rs::SkillRoot {
            path: text.clone(),
            is_default: false,
        });
        if dao_rs::normalize_skill_roots(&probe).len() == self.skill_roots_draft.len() {
            self.skill_roots_error = Some(tr(self.lang, "guiSkillRootDuplicate").to_string());
            return;
        }
        // The first root is the default, because a list with none is what the route
        // refuses; starting the flag here keeps the form showing what a save stores.
        let is_default = self.skill_roots_draft.is_empty();
        self.skill_roots_draft.push(dao_rs::SkillRoot {
            path: text,
            is_default,
        });
        self.skill_root_input
            .update(cx, |state, cx| state.set_value("", window, cx));
    }

    /// Drop one staged root, promoting the first remaining one when it was the default.
    pub(crate) fn remove_skill_root(&mut self, index: usize) {
        self.skill_roots_error = None;
        if index >= self.skill_roots_draft.len() {
            return;
        }
        let was_default = self.skill_roots_draft[index].is_default;
        self.skill_roots_draft.remove(index);
        if was_default {
            if let Some(first) = self.skill_roots_draft.first_mut() {
                first.is_default = true;
            }
        }
    }

    /// Mark one staged root as the copy target; the others lose the flag.
    pub(crate) fn set_default_skill_root(&mut self, index: usize) {
        self.skill_roots_error = None;
        for (position, root) in self.skill_roots_draft.iter_mut().enumerate() {
            root.is_default = position == index;
        }
    }

    /// `PUT /api/admin/skills-roots`: the whole list, in one write.
    pub(crate) fn save_skill_roots(&mut self) {
        self.skill_roots_error = None;
        let draft = self.skill_roots_draft.clone();
        let written = match self.store.as_ref() {
            None => return,
            Some(store) => store.set_skill_roots(&draft),
        };
        match written {
            Err(error) => self.skill_roots_error = Some(error.detail()),
            Ok(roots) => {
                // What the store read back, not what was typed: normalization is the
                // answer, and the form should show it before the next save.
                self.skill_roots_draft = roots;
                if let Err(error) = self.reload_skills() {
                    self.skill_roots_error = Some(error);
                }
            }
        }
    }

    /// `POST /api/skills/import`: copy the folder the box names into the default root.
    ///
    /// The root is not a field here, because the route's default is the only one the
    /// source page ever uses too: its dialog installs, it never asks where.
    pub(crate) fn import_skill(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.skill_import_error = None;
        self.skill_delete_error = None;
        let source = self.skill_import_input.read(cx).value().trim().to_string();
        if source.is_empty() {
            self.skill_import_error = Some(tr(self.lang, "guiSkillImportRequired").to_string());
            return;
        }
        match skill_rs::import_into_roots(&self.data.skill_roots, "", &source) {
            Err(error) => self.skill_import_error = Some(error.detail()),
            Ok(_) => {
                self.skill_import_input
                    .update(cx, |state, cx| state.set_value("", window, cx));
                if let Err(error) = self.reload_skills() {
                    self.skill_import_error = Some(error);
                }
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
                            .child(div().text_sm().child(format!(
                                "{} ({name})",
                                tr(self.lang, "skillDeleteConfirm")
                            )))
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
                                        .click(theme, move |_, _, app| {
                                            let _ = cancel_target.update(app, |this, cx| {
                                                this.cancel_skill_delete();
                                                cx.notify();
                                            });
                                        }),
                                    )
                                    .child(
                                        action_button(
                                            theme,
                                            tr(self.lang, "guiConfirmDelete"),
                                            true,
                                        )
                                        .id("confirm-skill-delete")
                                        .click(theme, move |_, _, app| {
                                            let _ = confirm_target.update(app, |this, cx| {
                                                this.confirm_skill_delete();
                                                cx.notify();
                                            });
                                        }),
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
