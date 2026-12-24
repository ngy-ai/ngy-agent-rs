//! The memory page: the table with its search, the selection column and the
//! batch switch above it.
//!
//! Only the page is here; the form and every write live in `forms/memory.rs`, the
//! three switches in `forms/memory_config.rs`, and the three window-level layers in
//! `pages/memories_modal.rs` — which is what keeps this file from being the largest
//! one in the crate.
//!
//! 2026-12-14 按用户要求把搜索范围的五枚 chip 收成一枚下拉（ADR-081），位置从
//! 输入框**后边**挪到前边：收起时写着当前范围，「在搜哪一列」不点开也知道。
//!
//! 同日「新建记忆」也挪到标题行右端（ADR-082）：它与模型页/提供商页的「新建」
//! 是同一件事，留在页面内容里会掉到标题下方、从左边排起。
//!
//! 同日再按用户要求收掉页内的两处浮层（ADR-084）：新建/编辑进模态层、移除改确认层，
//! 三个开关从页面顶端单独提出来，挂到标题行右端那枚「记忆设置」后面。页面本身从此
//! 只有三行：搜索行、表格、以及有话说时才出现的那一条回执。

use std::rc::Rc;

use crate::*;

impl Shell {
    /// 标题行右端的「刷新记忆 / 记忆设置 / 新建记忆」。
    ///
    /// 形状照模型页与提供商页（ADR-066）：标题与说明由壳层画，按钮挂在
    /// `chrome.rs::header_actions` 给的同一行右端。刷新照源 `MemoryManager.jsx`
    /// 的 `onRefresh` 重读记忆与设置；批量删除仍留在页面里——它随选中数出现与
    /// 消失，标题行不该跟着一块跳。
    ///
    /// 「记忆设置」在左、「新建记忆」在右：后者是这一页最常按的那一枚，留在最右端
    /// 与另外几页的「新建」同一个位置（ADR-082 定下的那个点）。
    pub(crate) fn memories_header_actions(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let refresh_target = weak.clone();
        let config_target = weak.clone();
        let create_target = weak;
        h_flex()
            .items_center()
            .gap_3()
            .child(
                action_button(theme, tr(self.lang, "memoryListRefresh"), false)
                    .id("refresh-memories")
                    .click(theme, move |_, window, app| {
                        let _ = refresh_target.update(app, |this, cx| {
                            this.memory_write_error = this.reload_memories().err();
                            this.memory_delete_pending = None;
                            this.confirm_memory_batch = false;
                            this.memory_notice = None;
                            this.memory_config_saved = false;
                            if this.memory_write_error.is_none() {
                                this.sync_memory_config_editor(window, cx);
                            }
                            cx.notify();
                        });
                    }),
            )
            .child(
                action_button(theme, tr(self.lang, "memoryConfigTitle"), false)
                    .id("memory-config")
                    .click(theme, move |_, window, app| {
                        let _ = config_target.update(app, |this, cx| {
                            this.open_memory_config(window, cx);
                            cx.notify();
                        });
                    }),
            )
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

    /// The memory library: notes the agent kept, and the switch that decides whether
    /// it keeps more.
    ///
    /// The source page edits a note in a dialog. This port reaches a note's body by
    /// opening its row when it is not being edited, and the title row's two buttons open
    /// the same dialogs the source has (ADR-082/084).
    pub(crate) fn memories_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();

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

        // 搜索行：范围下拉在输入框**前边**（ADR-081）。收起时写的是当前范围，
        // 所以「我现在在搜哪一列」不用点开就知道；源 `MemoryManager.jsx` 这里只有
        // 范围与输入框，没有「匹配 / 总数」计数。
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
                div().w(px(300.)).child(
                    Input::new(&self.memory_search).cleanable(true).prefix(
                        Icon::new(gpui_kit::assets::IconName::Search)
                            .size(px(14.))
                            .text_color(theme.muted_foreground),
                    ),
                ),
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
            // Separate clones: the row's own handler takes `memory_id`, and the three
            // action buttons need one each — sharing would leave one of them without.
            let view_id = memory.memory_id.clone();
            let edit_id = memory.memory_id.clone();
            let delete_id = memory.memory_id.clone();
            let target = weak.clone();

            let mut row = h_flex()
                .id(SharedString::from(format!("memory-{memory_id}")))
                .items_center()
                .px_4()
                .py_2()
                .border_b_1()
                .border_color(theme.border)
                .cursor_pointer()
                .click(theme, move |_, _, app| {
                    let memory_id = memory_id.clone();
                    let _ = target.update(app, |this, cx| {
                        // 点行是查看（ADR-321）：正文不再就地展开，改由窗口根上的
                        // 只读查看层显示完整内容。
                        this.open_memory_view(memory_id);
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
                        .accessibility_label(tr(self.lang, "memorySelectRow"))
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
                        .flex_shrink_0()
                        .min_w(px(0.))
                        .text_sm()
                        .font_family(theme.mono_font_family.clone())
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .pr_4()
                        .child(memory.name.clone()),
                )
                .child(
                    div()
                        .w(px(MEMORY_TYPE_WIDTH))
                        .flex_shrink_0()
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
                        .flex_shrink_0()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(stamp_of(&memory.updated_at)),
                );

            // The three actions live on the row, and all stop the click from reaching
            // the row itself: without that, pressing 查看 / 编辑 would open that layer
            // *and* the view layer, and pressing 删除 would also open the view layer.
            let view_target = weak.clone();
            let edit_target = weak.clone();
            let delete_target = weak.clone();
            row = row.child(
                h_flex()
                    .w(px(MEMORY_ACTIONS_WIDTH))
                    .flex_shrink_0()
                    .gap_2()
                    .items_center()
                    .justify_end()
                    .child(
                        row_action_chip(
                            theme,
                            "view",
                            "memory",
                            &view_id,
                            tr(self.lang, "guiView"),
                            false,
                            false,
                        )
                        .click(theme, move |_, _, app| {
                            app.stop_propagation();
                            let view_id = view_id.clone();
                            let _ = view_target.update(app, |this, cx| {
                                this.open_memory_view(view_id);
                                cx.notify();
                            });
                        }),
                    )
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
                            .child(tr(self.lang, "memoryEditAction"))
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
                            // 删除不是行内两击了（ADR-084）：点一下就开确认层，问句
                            // 带名字。行内那圈红边框在截图里被误读成「已经在确认」。
                            .child(tr(self.lang, "modelDelete"))
                            .click(theme, move |_, _, app| {
                                app.stop_propagation();
                                let delete_id = delete_id.clone();
                                let _ = delete_target.update(app, |this, cx| {
                                    this.open_memory_delete(delete_id);
                                    cx.notify();
                                });
                            }),
                    ),
            );

            rows = rows.child(row);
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
        // form at all. 「新建记忆」与「记忆设置」都不在这里——它们挂在标题行右端
        // （ADR-082/084），所以没有选中也没有消息时整条不画，免得留一条空白把表格推下去。
        let mut strip: Vec<AnyElement> = Vec::new();
        // Bulk delete. It appears only once something is ticked, because a button
        // that does nothing is a button that teaches the wrong thing; the count is
        // written beside it (source `memorySelectedCount`) and repeated in the
        // confirmation layer.
        let ticked = self.memory_selected.len();
        if ticked > 0 {
            let bulk_target = weak.clone();
            strip.push(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(replace_count(tr(self.lang, "memorySelectedCount"), ticked))
                    .into_any_element(),
            );
            strip.push(
                action_button(theme, tr(self.lang, "memoryDeleteSelected"), true)
                    .id("delete-selected-memories")
                    .click(theme, move |_, _, app| {
                        let _ = bulk_target.update(app, |this, cx| {
                            this.open_memory_batch_delete();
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
        }
        // 表单开着时错误显示在表单里（源 `formError`），不要同时藏在遮罩后面。
        if !self.memory_form_open
            && let Some(error) = &self.memory_write_error
        {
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
            .track_scroll(&self.memories_scroll);
        if !strip.is_empty() {
            page = page.child(h_flex().items_center().gap_3().children(strip));
        }
        page.child(search_bar)
            .child(table)
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr(self.lang, "memoryHint")),
            )
            .into_any_element()
    }
}
