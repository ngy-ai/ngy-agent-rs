//! The memory page: the table with its search, the selection column and the
//! two switches above it.
//!
//! Only the page is here; the form and every write live in `forms/memory.rs`,
//! which is what keeps this file from being the largest one in the crate.
//!
//! 2026-12-14 按用户要求把搜索范围的五枚 chip 收成一枚下拉（ADR-081），位置从
//! 输入框**后边**挪到前边：收起时写着当前范围，「在搜哪一列」不点开也知道。
//!
//! 同日「新建记忆」也挪到标题行右端（ADR-082）：它与模型页/提供商页的「新建」
//! 是同一件事，留在页面内容里会掉到标题下方、从左边排起。

use std::rc::Rc;

use crate::*;

impl Shell {
    /// 标题行右端的「新建记忆」。
    ///
    /// 形状照模型页与提供商页（ADR-066）：标题与说明由壳层画，按钮挂在
    /// `chrome.rs::header_actions` 给的同一行右端。批量删除仍留在页面里——它随选中
    /// 数出现与消失，标题行不该跟着一块跳。
    pub(crate) fn memories_header_actions(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let create_target = weak;
        h_flex()
            .items_center()
            .gap_3()
            .child(
                action_button(theme, tr(self.lang, "memoryNew"), false)
                    .id("new-memory")
                    .click(theme, move |_, window, app| {
                        let _ = create_target.update(app, |this, cx| {
                            this.open_memory_create(window, cx);
                            cx.notify();
                        });
                    }),
            )
            .into_any_element()
    }

    /// The memory library: notes the agent kept, and the three switches that decide
    /// whether it keeps more.
    ///
    /// The source page edits a note in a dialog. This port reaches a note's body by
    /// opening its row instead, and in write mode the switches, the title row's
    /// "新建记忆" and the row editor are the same edits the source makes.
    pub(crate) fn memories_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let config = &self.data.memory_config;

        // Read, not stored: the input state owns the text, and the page only needs
        // the current value at paint time. Copying it into a field would mean two
        // sources for one string, which is how a search box ends up one keystroke
        // behind the list.
        let query = self.memory_search.read(cx).value().to_string();
        let visible: Vec<&Memory> = self
            .data
            .memories
            .iter()
            .filter(|memory| memory_matches(&query, self.memory_scope, memory))
            .collect();
        // What the header's 全选 acts on, and what the toolbar counts against. Both
        // are about the filtered list; the ticks themselves are not (see the field).
        let visible_ids: Vec<String> = visible
            .iter()
            .map(|memory| memory.memory_id.clone())
            .collect();
        let hidden_ticks = self
            .memory_selected
            .iter()
            .filter(|id| !visible_ids.contains(id))
            .count();
        // Empty means nothing to select, so the box is drawn unticked rather than
        // ticked-by-vacuous-truth for a list with no rows.
        let all_visible_ticked = !visible_ids.is_empty()
            && visible_ids
                .iter()
                .all(|id| self.memory_selected.contains(id));

        // The switches are one `settings` row (`memory_config`). In write mode the
        // panel carries the form; in read mode it keeps the facts and says where they
        // come from — a row of disabled controls would be a worse lie than none.
        let mut config_panel = v_flex()
            .gap_2()
            .p_4()
            .rounded_lg()
            .border_1()
            .border_color(theme.border)
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_6()
                    .child(fact(
                        theme,
                        tr(self.lang, "memoryEnabled"),
                        yes_no(config.enabled, self.lang),
                    ))
                    .child(fact(
                        theme,
                        tr(self.lang, "guiMemoryAutoExtract"),
                        yes_no(config.auto_extract, self.lang),
                    ))
                    .child(fact(
                        theme,
                        tr(self.lang, "guiMemoryIndexLimit"),
                        trf(
                            self.lang,
                            "guiCharCount",
                            &[&config.max_prompt_chars.to_string()],
                        ),
                    ))
                    .child(fact(theme, tr(self.lang, "memoryConfigSource"), config.source.clone())),
            );

        let on_off: Vec<(Option<String>, String)> = vec![
            (Some("on".to_string()), tr(self.lang, "agentsMdEnabledOn").to_string()),
            (Some("off".to_string()), tr(self.lang, "agentsMdEnabledOff").to_string()),
        ];
        let enabled_current = if self.memory_enabled {
            Some("on")
        } else {
            Some("off")
        };
        let extract_current = if self.memory_auto_extract {
            Some("on")
        } else {
            Some("off")
        };
        let target = weak.clone();
        let mut editor = h_flex()
            .flex_wrap()
            .items_end()
            .gap_4()
            .child(config_choice_row(
                theme,
                tr(self.lang, "guiMemoryUse"),
                ConfigChoice::MemoryEnabled,
                enabled_current,
                &on_off,
                weak.clone(),
            ))
            .child(config_choice_row(
                theme,
                tr(self.lang, "guiMemoryAutoExtract"),
                ConfigChoice::MemoryAutoExtract,
                extract_current,
                &on_off,
                weak.clone(),
            ))
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(tr(self.lang, "guiMemoryIndexLimitPlaceholder")),
                    )
                    .child(
                        div()
                            .w(px(160.))
                            .child(Input::new(&self.memory_chars_input).cleanable(true)),
                    ),
            )
            .child(
                action_button(theme, tr(self.lang, "webSearchSave"), false)
                    .id("save-memory-config")
                    .click(theme, move |_, _, app| {
                        let _ = target.update(app, |this, cx| {
                            this.save_memory_config(cx);
                            cx.notify();
                        });
                    }),
            );
        if let Some(error) = &self.memory_config_error {
            editor = editor.child(div().text_xs().text_color(theme.red).child(error.clone()));
        }
        config_panel = config_panel.child(editor);

        config_panel = config_panel
            .child(div().text_xs().text_color(theme.muted_foreground).child(
            tr(self.lang, "guiMemoryConfigHint"),
        ));

        // 搜索行：范围下拉在输入框**前边**（ADR-081）。收起时写的是当前范围，
        // 所以「我现在在搜哪一列」不用点开就知道；五枚 chip 与输入框、计数挤在
        // 同一行，长语言（俄/德）下必然折行。
        let current = self.memory_scope;
        let options: Vec<SelectOption> = MemoryScope::OPTIONS
            .into_iter()
            .map(|(scope, _)| {
                let target = weak.clone();
                SelectOption {
                    label: scope.label(self.lang).to_string(),
                    active: scope == current,
                    pick: Rc::new(move |_, _, cx| {
                        let _ = target.update(cx, |this, cx| {
                            this.memory_scope = scope;
                            cx.notify();
                        });
                    }),
                }
            })
            .collect();

        let search_bar = h_flex()
            .items_center()
            .flex_wrap()
            .gap_3()
            .child(dropdown_button(
                "memory-scope",
                current.label(self.lang).to_string(),
                options,
                // 向下展开：这一行在窗口顶部，向上会把菜单弹到窗口外。
                Anchor::TopLeft,
            ))
            .child(
                div()
                    .w(px(300.))
                    .child(Input::new(&self.memory_search).cleanable(true)),
            )
            // Both numbers, because "3" alone cannot say whether 3 is all of them:
            // the source prints `matched/total` for the same reason.
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(format!("{} / {}", visible.len(), self.data.memories.len())),
            );

        let mut rows = v_flex();
        if self.data.memories.is_empty() {
            rows = rows.child(empty_note(theme, tr(self.lang, "memoryListEmpty")));
        } else if visible.is_empty() {
            // Two different empties: no notes at all, versus notes that do not match.
            rows = rows.child(empty_note(
                theme,
                trf(self.lang, "guiMemoryNoMatchFor", &[query.trim()]),
            ));
        }
        for memory in &visible {
            let memory_id = memory.memory_id.clone();
            // Separate clones: the row's own handler takes `memory_id`, and the two
            // action buttons need one each — sharing would leave one of them without.
            let edit_id = memory.memory_id.clone();
            let delete_id = memory.memory_id.clone();
            let target = weak.clone();
            let open = self.open_memory.as_deref() == Some(memory_id.as_str());

            let mut row = h_flex()
                .id(SharedString::from(format!("memory-{memory_id}")))
                .items_start()
                .px_4()
                .py_2()
                .border_b_1()
                .border_color(theme.border)
                .cursor_pointer()
                .click(theme, move |_, _, app| {
                    let memory_id = memory_id.clone();
                    let _ = target.update(app, |this, cx| {
                        // Clicking the open note closes it, so one row is the whole
                        // interaction and there is no separate "close" affordance.
                        this.open_memory = if this.open_memory.as_deref() == Some(&memory_id) {
                            None
                        } else {
                            Some(memory_id)
                        };
                        cx.notify();
                    });
                });

            // The tick comes before the name so the row's own click target stays the
            // whole rest of the line. It stops propagation for the same reason the two
            // action buttons do: ticking a note must not also expand it.
            let tick = memory.memory_id.clone();
            let tick_target = weak.clone();
            let ticked = self.memory_selected.contains(&tick);
            row = row.child(
                div().w(px(MEMORY_SELECT_WIDTH)).flex_shrink_0().child(
                    Checkbox::new(SharedString::from(format!("pick-memory-{tick}")))
                        .checked(ticked)
                        // 复选框是组件，自己不管指针：给它一个手型，点击仍走 `on_click`
                        // （选中态由组件自己画，`ClickTo` 的底色会盖住那个方框）。
                        .cursor_pointer()
                        .on_click(move |_, _, app| {
                            app.stop_propagation();
                            let tick = tick.clone();
                            let _ = tick_target.update(app, |this, cx| {
                                this.toggle_memory_selected(tick);
                                cx.notify();
                            });
                        }),
                ),
            );
            row = row
                .child(
                    div()
                        .w(px(MEMORY_NAME_WIDTH))
                        .min_w(px(0.))
                        .text_sm()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .pr_4()
                        .child(memory.name.clone()),
                )
                .child(
                    div()
                        .w(px(MEMORY_TYPE_WIDTH))
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(memory_type_label(&memory.kind, self.lang)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .pr_4()
                        .child(dash_if_empty(&memory.description)),
                )
                .child(
                    div()
                        .w(px(MEMORY_UPDATED_WIDTH))
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(stamp_of(&memory.updated_at)),
                );

            // The two actions live on the row, and both stop the click from reaching
            // the row itself: without that, pressing 编辑 would open the editor *and*
            // toggle the note, and pressing 删除 twice would also expand a note that
            // is about to disappear.
            let edit_target = weak.clone();
            let delete_target = weak.clone();
            let armed = self.confirm_memory_delete.as_deref() == Some(delete_id.as_str());
            row = row.child(
                h_flex()
                    .w(px(MEMORY_ACTIONS_WIDTH))
                    .gap_2()
                    .items_center()
                    .justify_end()
                    .child(
                        div()
                            .id(SharedString::from(format!("edit-memory-{edit_id}")))
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .border_1()
                            .border_color(theme.border)
                            .text_xs()
                            .cursor_pointer()
                            .child(tr(self.lang, "scheduleEdit"))
                            .click(theme, move |_, window, app| {
                                app.stop_propagation();
                                let edit_id = edit_id.clone();
                                let _ = edit_target.update(app, |this, cx| {
                                    this.open_memory_editor(edit_id, window, cx);
                                    cx.notify();
                                });
                            }),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("delete-memory-{delete_id}")))
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .border_1()
                            .border_color(theme.danger)
                            .text_xs()
                            .text_color(theme.red)
                            .cursor_pointer()
                            // The armed label is the confirmation: deleting a note
                            // is not undoable, and a dialog for one row would be
                            // heavier than the row itself.
                            .child(if armed {
                                tr(self.lang, "guiConfirmDelete")
                            } else {
                                tr(self.lang, "taskDelete")
                            })
                            .click(theme, move |_, _, app| {
                                app.stop_propagation();
                                let delete_id = delete_id.clone();
                                let _ = delete_target.update(app, |this, cx| {
                                    this.click_delete_memory(delete_id);
                                    cx.notify();
                                });
                            }),
                    ),
            );

            let mut entry = v_flex().child(row);
            if open {
                // `source_task_id` is the one field that points somewhere: the note
                // was written by a conversation, and the console can open that
                // conversation. The memory row does not carry a session id, so it is
                // resolved from the already-loaded task list — no per-row query, and
                // a note whose task has been deleted stays plain text instead of
                // becoming a link that goes nowhere.
                let session_id = self
                    .data
                    .tasks
                    .iter()
                    .find(|task| {
                        !memory.source_task_id.is_empty() && task.task_id == memory.source_task_id
                    })
                    .and_then(|task| task.session_id.clone());

                let mut meta = h_flex().items_center().gap_2().child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(trf(
                            self.lang,
                            "guiSavedAt",
                            &[
                                memory_type_label(&memory.kind, self.lang),
                                &stamp_of(&memory.created_at),
                            ],
                        )),
                );
                match session_id {
                    Some(session_id) => {
                        let task_id = memory.source_task_id.clone();
                        let target = weak.clone();
                        meta = meta.child(
                            div()
                                .id(SharedString::from(format!("memory-task-{task_id}")))
                                .px_2()
                                .py_1()
                                .rounded_md()
                                .border_1()
                                .border_color(theme.border)
                                .text_xs()
                                .text_color(theme.primary)
                                .cursor_pointer()
                                .child(trf(
                                    self.lang,
                                    "guiOpenSourceTask",
                                    &[&short_id(&task_id)],
                                ))
                                .click(theme, move |_, _, app| {
                                    let session_id = session_id.clone();
                                    let task_id = task_id.clone();
                                    let _ = target.update(app, |this, cx| {
                                        this.open_task(session_id.clone(), task_id.clone());
                                        cx.notify();
                                    });
                                }),
                        );
                    }
                    None => {
                        meta = meta.child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(trf(
                                    self.lang,
                                    "guiTaskLabel",
                                    &[&dash_if_empty(&memory.source_task_id)],
                                )),
                        );
                    }
                }
                entry = entry.child(
                    v_flex()
                        .gap_2()
                        .px_4()
                        .py_3()
                        .border_b_1()
                        .border_color(theme.border)
                        .bg(theme.muted)
                        .child(meta)
                        .child(div().text_sm().child(memory.body.clone())),
                );
            }
            rows = rows.child(entry);
        }

        let table = table_frame(theme)
            .child(memory_header(
                theme,
                visible_ids,
                all_visible_ticked,
                weak.clone(),
                self.lang,
            ))
            .child(rows);

        // The strip above the table is now only about two things: the bulk delete
        // and where a refusal/notice lands. A message inside the form would vanish
        // with the form (a successful save closes it), and a delete refusal has no
        // form at all. 「新建记忆」不再在这里——它挂在标题行右端（ADR-082），所以
        // 没有选中也没有消息时整条不画，免得留一条空白把表格推下去。
        let mut strip: Vec<AnyElement> = Vec::new();
        // Bulk delete. It appears only once something is ticked, because a button
        // that does nothing is a button that teaches the wrong thing; the count is
        // in the label so the number being confirmed is visible at both clicks.
        let ticked = self.memory_selected.len();
        if ticked > 0 {
            let armed = self.confirm_memory_batch;
            let label = if armed {
                trf(self.lang, "guiConfirmDeleteCount", &[&ticked.to_string()])
            } else {
                trf(self.lang, "guiDeleteSelected", &[&ticked.to_string()])
            };
            let bulk_target = weak.clone();
            strip.push(
                action_button(theme, &label, true)
                    .id("delete-selected-memories")
                    .click(theme, move |_, _, app| {
                        let _ = bulk_target.update(app, |this, cx| {
                            this.click_delete_memories();
                            cx.notify();
                        });
                    })
                    .into_any_element(),
            );
            let clear_target = weak.clone();
            strip.push(
                action_button(theme, tr(self.lang, "guiClearSelection"), false)
                    .id("clear-memory-selection")
                    .click(theme, move |_, _, app| {
                        let _ = clear_target.update(app, |this, cx| {
                            this.clear_memory_selection();
                            cx.notify();
                        });
                    })
                    .into_any_element(),
            );
            // The ticks are not intersected with the filter (see the field's own
            // note), so a narrowed search can hide some of what is about to go.
            // Saying the number out loud is what makes that safe.
            if hidden_ticks > 0 {
                strip.push(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(trf(
                            self.lang,
                            "guiHiddenByFilter",
                            &[&hidden_ticks.to_string()],
                        ))
                        .into_any_element(),
                );
            }
        }
        if let Some(error) = &self.memory_write_error {
            strip.push(
                div()
                    .text_xs()
                    .text_color(theme.red)
                    .child(error.clone())
                    .into_any_element(),
            );
        }
        if let Some(notice) = &self.memory_notice {
            strip.push(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(notice.clone())
                    .into_any_element(),
            );
        }

        let mut page = v_flex()
            .id("memories-scroll")
            .flex_1()
            .gap_4()
            .overflow_y_scroll()
            .track_scroll(&self.memories_scroll)
            .child(config_panel);
        if !strip.is_empty() {
            page = page.child(h_flex().items_center().gap_3().children(strip));
        }
        if self.memory_form_open {
            page = page.child(self.memory_form(theme, weak));
        }
        page.child(search_bar).child(table).into_any_element()
    }
}
