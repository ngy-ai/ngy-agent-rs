//! The skills page and its writes: the root list, import, delete.
//!
//! This is the one feature whose evidence is a folder tree rather than a
//! table, so its actions touch the file system and never the store
//! (ADR-022/033/035).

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
    /// buttons (add, refresh, delete). What a flat list cannot say is kept: which
    /// root each skill came from, and which root an import would land in — hence a
    /// root panel first, then one section per root.
    ///
    /// The two `eli5` entries on this machine are the reason the grouping is not
    /// cosmetic: two roots hold a folder of that name, and a merged list would show
    /// one line and hide the other.
    ///
    /// Write mode adds the root editor's controls, an import box (a local folder
    /// copied into the default root — the source dialog's folder picker, ZIP and
    /// GitHub faces all end at the same route, and this window has no picker) and a
    /// two-step remove per row, armed by `(root, name)` so two roots holding the
    /// same folder name cannot be confused. Search and paging are still not here.
    pub(crate) fn skills_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let data = &self.data;
        let weak: WeakEntity<Self> = cx.weak_entity();

        // Write mode shows the **draft**, not the stored list. The page is a form there,
        // and a form showing a different list from the one a save would store is the
        // one thing worse than no form at all.
        let shown: Vec<(String, bool)> = if self.writable {
            self.skill_roots_draft
                .iter()
                .map(|root| (root.path.clone(), root.is_default))
                .collect()
        } else {
            data.skill_roots
                .iter()
                .map(|root| (root.path.clone(), root.is_default))
                .collect()
        };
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
        let filtering = !needle.is_empty();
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
            if self.writable {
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
            }
            roots_panel = roots_panel.child(line);
        }

        if self.writable {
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
        } else {
            roots_panel = roots_panel
                .child(div().text_xs().text_color(theme.muted_foreground).child(
                tr(self.lang, "guiSkillRootsReadOnly"),
            ));
        }

        let mut content = v_flex().gap_4().child(roots_panel);
        if shown.is_empty() {
            content = content.child(empty_note(theme, tr(self.lang, "guiSkillRootsEmpty")));
        }

        // Scope chips instead of a `<select>`, for the reason the memories page gives:
        // a desktop window has room to show four options, and a closed dropdown hides
        // which one is active. Both numbers because "3" alone cannot say whether 3 is
        // all of them — the source prints `matched/total` for the same reason.
        let mut scope_chips = h_flex().gap_1();
        for (scope, _) in SkillScope::OPTIONS {
            let label = scope.label(self.lang);
            let target = weak.clone();
            let active = self.skill_scope == scope;
            scope_chips = scope_chips.child(
                div()
                    .id(SharedString::from(format!("skill-scope-{}", scope.id())))
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(if active { theme.primary } else { theme.border })
                    .text_color(if active {
                        theme.primary
                    } else {
                        theme.muted_foreground
                    })
                    .text_xs()
                    .cursor_pointer()
                    .child(label)
                    .click(theme, move |_, _, app| {
                        let _ = target.update(app, |this, cx| {
                            this.skill_scope = scope;
                            cx.notify();
                        });
                    }),
            );
        }
        content = content.child(
            h_flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .w(px(300.))
                        .child(Input::new(&self.skill_search).cleanable(true)),
                )
                .child(scope_chips)
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(format!("{} / {}", visible.len(), data.skills.len())),
                ),
        );
        if filtering && visible.is_empty() {
            content = content.child(empty_note(theme, trf(self.lang, "guiSkillNoMatchFor", &[&needle])));
        }
        for root in &data.skill_roots {
            let skills: Vec<&Skill> = visible
                .iter()
                .copied()
                .filter(|skill| skill.root == root.path)
                .collect();
            // A filtered page carries no empty sections. Nothing is lost by dropping
            // them: the roots panel above still lists every root with its real count,
            // so a root this keyword misses is one line away.
            if filtering && skills.is_empty() {
                continue;
            }
            let mut rows = v_flex();
            if skills.is_empty() {
                rows = rows.child(empty_note(theme, tr(self.lang, "guiSkillRootEmpty")));
            }
            for skill in &skills {
                let action = if self.writable {
                    // Armed by the pair, so a rescan between the clicks cannot move
                    // the confirmation onto another root's skill of the same name.
                    let armed = self.confirm_skill_delete.as_ref()
                        == Some(&(root.path.clone(), skill.name.clone()));
                    let target = weak.clone();
                    let named_root = root.path.clone();
                    let name = skill.name.clone();
                    Some(
                        action_button(
                                theme,
                                if armed {
                                    tr(self.lang, "guiConfirmRemove")
                                } else {
                                    tr(self.lang, "skillRootRemove")
                                },
                                true,
                            )
                            .id(SharedString::from(format!(
                                "skill-delete-{}-{}",
                                root.path, skill.name
                            )))
                            .click(theme, move |_, _, app| {
                                let _ = target.update(app, |this, cx| {
                                    this.click_delete_skill(&named_root, &name);
                                    cx.notify();
                                });
                            })
                            .into_any_element(),
                    )
                } else {
                    None
                };
                rows = rows.child(skill_row(theme, skill, action));
            }
            let mut head = skill_header(theme, self.lang);
            if self.writable {
                head = head.child(
                    div()
                        .w(px(SKILL_ACTION_WIDTH))
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(""),
                );
            }
            content = content.child(
                v_flex()
                    .gap_2()
                    .child(
                        h_flex()
                            .items_center()
                            .justify_between()
                            .child(div().text_sm().child(root.path.clone()))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(skills.len().to_string()),
                            ),
                    )
                    .child(table_frame(theme).child(head).child(rows)),
            );
        }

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
        if !self.writable {
            self.skill_roots_error = Some(tr(self.lang, "guiReadOnlyNoWrite").to_string());
            return;
        }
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
        if !self.writable {
            self.skill_import_error = Some(tr(self.lang, "guiReadOnlyNoWrite").to_string());
            return;
        }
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

    /// `DELETE /api/skills/{name}?root=…`, in two clicks.
    ///
    /// The pair is what is remembered, because the folder name alone is ambiguous the
    /// moment two roots hold the same skill — which is exactly the case the page
    /// groups by root to show.
    pub(crate) fn click_delete_skill(&mut self, root: &str, name: &str) {
        self.skill_delete_error = None;
        if !self.writable {
            self.skill_delete_error = Some(tr(self.lang, "guiReadOnlyNoWrite").to_string());
            return;
        }
        let pair = (root.to_string(), name.to_string());
        if self.confirm_skill_delete.as_ref() != Some(&pair) {
            self.confirm_skill_delete = Some(pair);
            return;
        }
        self.confirm_skill_delete = None;
        match skill_rs::delete_skill_from_roots(&self.data.skill_roots, name, root) {
            Err(error) => self.skill_delete_error = Some(error.detail()),
            Ok(()) => {
                if let Err(error) = self.reload_skills() {
                    self.skill_delete_error = Some(error);
                }
            }
        }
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
