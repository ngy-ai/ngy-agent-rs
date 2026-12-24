//! The memory form and the write actions behind it: create, replace, delete and
//! the batch tick boxes. 三个开关的卡片搬去了 `forms/memory_config.rs`（ADR-084）：
//! 它是一组全局设置，跟着模态层走，不再和列表挤在同一列。
//!
//! Two decisions live here rather than on the page: a tick survives a search
//! that narrows under it, and the header's select-all only touches what is
//! visible (ADR-040).
//!
//! 这一块只画内容：边框、底色与遮罩由 `Shell::memories_modal` 的卡片给（ADR-084，
//! 与 `forms/workspace.rs` 同一形状）。

use std::rc::Rc;

use crate::*;

/// 记忆表单里先校验名称、再校验正文；空白按源端 `.trim()` 处理后才算空。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MemoryDraftError {
    NameRequired,
    BodyRequired,
}

/// `MemoryManager.jsx::submit` 在发请求前的三步：name / body 必填，三项文本都 trim。
pub(crate) fn normalize_memory_draft(
    name: &str,
    description: &str,
    body: &str,
) -> Result<(String, String, String), MemoryDraftError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(MemoryDraftError::NameRequired);
    }
    let body = body.trim();
    if body.is_empty() {
        return Err(MemoryDraftError::BodyRequired);
    }
    Ok((
        name.to_string(),
        description.trim().to_string(),
        body.to_string(),
    ))
}

/// 源端 `draftFrom` 对空类型的兜底：`memory.type || "user"`。
pub(crate) fn memory_kind_or_default(kind: &str) -> String {
    if kind.is_empty() {
        "user".to_string()
    } else {
        kind.to_string()
    }
}

impl Shell {
    /// The note form: name, kind, one-line description, body.
    ///
    /// One form for both modes — `memory_editing` decides which save it calls — because
    /// the four fields are the whole difference between "add" and "fix", and two forms
    /// would be two places for the limits to drift apart.
    pub(crate) fn memory_form(&self, theme: &Theme, weak: WeakEntity<Self>) -> AnyElement {
        let submit_target = weak.clone();
        let cancel_target = weak.clone();
        let title = if self.memory_editing.is_some() {
            tr(self.lang, "memoryEdit")
        } else {
            tr(self.lang, "memoryNew")
        };
        let caption = |text: &'static str| {
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(text)
        };
        let kind_label = memory_type_label(&self.memory_kind, self.lang).to_string();
        let kind_options: Vec<SelectOption> = dao_rs::MEMORY_TYPES
            .into_iter()
            .map(|kind| {
                let target = weak.clone();
                let picked = kind.to_string();
                SelectOption {
                    label: memory_type_label(kind, self.lang).to_string(),
                    active: self.memory_kind.as_str() == kind,
                    pick: Rc::new(move |_, _, cx| {
                        let picked = picked.clone();
                        let _ = target.update(cx, |this, cx| {
                            this.memory_kind = picked;
                            cx.notify();
                        });
                    }),
                }
            })
            .collect();

        let mut form = v_flex()
            .gap_3()
            .child(div().text_sm().child(title))
            .child(
                v_flex()
                    .gap_1()
                    .child(caption(tr(self.lang, "memoryName")))
                    .child(Input::new(&self.memory_name_input).cleanable(true)),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(caption(tr(self.lang, "memoryType")))
                    .child(dropdown_button(
                        "memory-kind",
                        kind_label,
                        kind_options,
                        Anchor::TopLeft,
                    )),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(caption(tr(self.lang, "memoryDescription")))
                    .child(Input::new(&self.memory_description_input).cleanable(true)),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(caption(tr(self.lang, "memoryBody")))
                    .child(Textarea::new(&self.memory_body_input).h(px(120.))),
            );
        if let Some(error) = &self.memory_write_error {
            form = form.child(div().text_xs().text_color(theme.red).child(error.clone()));
        }
        form.child(
            h_flex()
                .gap_2()
                .child(
                    action_button(theme, tr(self.lang, "memorySave"), false)
                        .id("submit-memory")
                        .click(theme, move |_, _, app| {
                            let _ = submit_target.update(app, |this, cx| {
                                this.submit_memory(cx);
                                cx.notify();
                            });
                        }),
                )
                .child(
                    action_button(theme, tr(self.lang, "memoryCancel"), false)
                        .id("cancel-memory")
                        .click(theme, move |_, _, app| {
                            let _ = cancel_target.update(app, |this, cx| {
                                this.cancel_memory_form();
                                cx.notify();
                            });
                        }),
                ),
        )
        .into_any_element()
    }

    /// Re-read the library and its three switches after a write.
    ///
    /// Scoped to what changed, for the reason `reload_schedules` gives: a failed skills
    /// read must not turn a saved note into an error message.
    pub(crate) fn reload_memories(&mut self) -> Result<(), String> {
        let lang = self.lang;
        let Some(store) = &self.store else {
            return Ok(());
        };
        let memories = store
            .list_memories()
            .map_err(|error| trf(lang, "guiLoadMemoriesFailed", &[&error.to_string()]))?;
        let config = store
            .memory_config()
            .map_err(|error| trf(lang, "guiLoadMemoryConfigFailed", &[&error.to_string()]))?;
        self.data.memories = memories;
        self.data.memory_config = config;
        self.memory_enabled = self.data.memory_config.enabled;
        self.memory_auto_extract = self.data.memory_config.auto_extract;
        self.memory_config_saved = false;
        // A tick names a row that has to exist: dropping the ones that do not is what
        // keeps the toolbar's count equal to the number of boxes actually drawn.
        self.memory_selected.retain(|id| {
            self.data
                .memories
                .iter()
                .any(|memory| &memory.memory_id == id)
        });
        if let Some((pending, _)) = &self.memory_delete_pending {
            let still_there = self
                .data
                .memories
                .iter()
                .any(|memory| &memory.memory_id == pending);
            if !still_there {
                self.memory_delete_pending = None;
            }
        }
        // A view modal names a row that has to exist: a reload after an external
        // delete should not leave it pointing at a memory that is gone.
        if let Some(open) = self.open_memory.clone() {
            let still_there = self
                .data
                .memories
                .iter()
                .any(|memory| memory.memory_id == open);
            if !still_there {
                self.open_memory = None;
            }
        }
        Ok(())
    }

    /// Open the note form on an empty draft.
    pub(crate) fn open_memory_create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.memory_form_open = true;
        self.memory_editing = None;
        self.memory_write_error = None;
        self.memory_notice = None;
        // 三层互斥：开表单就收起另外两层（ADR-084），否则遮罩会叠在一起。
        self.memory_delete_pending = None;
        self.confirm_memory_batch = false;
        self.memory_config_open = false;
        self.open_memory = None;
        self.memory_kind = "user".to_string();
        self.memory_name_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.memory_description_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.memory_body_input
            .update(cx, |state, cx| state.set_value("", window, cx));
    }

    /// Open the same form on a stored note. The loaded list is the source: it is what
    /// the page shows, and a fresh read would let the form disagree with the row above.
    pub(crate) fn open_memory_editor(
        &mut self,
        memory_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let memory = self
            .data
            .memories
            .iter()
            .find(|memory| memory.memory_id == memory_id)
            .cloned();
        let Some(memory) = memory else {
            self.memory_write_error = Some("Memory not found.".to_string());
            return;
        };
        self.memory_form_open = true;
        self.memory_editing = Some(memory.memory_id.clone());
        self.memory_write_error = None;
        self.memory_notice = None;
        self.memory_delete_pending = None;
        self.confirm_memory_batch = false;
        self.memory_config_open = false;
        self.open_memory = None;
        self.memory_kind = memory_kind_or_default(&memory.kind);
        self.memory_name_input.update(cx, |state, cx| {
            state.set_value(memory.name.clone(), window, cx)
        });
        self.memory_description_input.update(cx, |state, cx| {
            state.set_value(memory.description.clone(), window, cx)
        });
        self.memory_body_input.update(cx, |state, cx| {
            state.set_value(memory.body.clone(), window, cx)
        });
    }

    /// Save the form: create when it opened empty, patch when it opened on a note.
    ///
    /// Every field is sent, `Some`-wrapped, in edit mode: the form displays all four, so
    /// a save says "make it this", not "I did not look at these" — the same reasoning as
    /// the schedule editor's `Value(None)` for a detached model.
    pub(crate) fn submit_memory(&mut self, cx: &mut Context<Self>) {
        self.memory_write_error = None;
        self.memory_notice = None;
        let raw_name = self.memory_name_input.read(cx).value().to_string();
        let raw_description = self.memory_description_input.read(cx).value().to_string();
        let raw_body = self.memory_body_input.read(cx).value().to_string();
        let (name, description, body) =
            match normalize_memory_draft(&raw_name, &raw_description, &raw_body) {
                Ok(fields) => fields,
                Err(MemoryDraftError::NameRequired) => {
                    self.memory_write_error = Some(tr(self.lang, "memoryNameRequired").to_string());
                    return;
                }
                Err(MemoryDraftError::BodyRequired) => {
                    self.memory_write_error = Some(tr(self.lang, "memoryBodyRequired").to_string());
                    return;
                }
            };
        let kind = self.memory_kind.clone();
        let editing = self.memory_editing.clone();

        let written = {
            let Some(store) = &self.store else {
                return;
            };
            match editing {
                None => store
                    .create_memory(dao_rs::MemoryInput {
                        name,
                        kind,
                        description,
                        body,
                    })
                    .map(Some),
                Some(memory_id) => store
                    .update_memory(
                        &memory_id,
                        dao_rs::MemoryPatch {
                            name: Some(name),
                            kind: Some(kind),
                            description: Some(description),
                            body: Some(body),
                        },
                    )
                    .map(Some),
            }
        };
        match written {
            Err(error) => self.memory_write_error = Some(error.detail()),
            Ok(None) => {}
            Ok(Some(_)) => {
                self.memory_form_open = false;
                self.memory_editing = None;
                // 保存后回到列表：查看改成模态层，不再自动弹一层挡住刚保存完的页面。
                self.open_memory = None;
                if let Err(error) = self.reload_memories() {
                    self.memory_write_error = Some(error);
                }
            }
        }
    }

    /// 取消 / 点遮罩：只收层，什么都不写。字段留着，下次打开会重新填。
    pub(crate) fn cancel_memory_form(&mut self) {
        self.memory_form_open = false;
        self.memory_editing = None;
        self.memory_write_error = None;
    }

    /// 点行上的「删除」：不写库，只把这一行挂到确认层上（ADR-084）。
    ///
    /// 名字一起存下来，问句就指着用户点的那一行；批量删除那条确认同时收起——两者
    /// 是同一层里两个不同的问句，不能同时开着。
    pub(crate) fn open_memory_delete(&mut self, memory_id: String) {
        self.memory_write_error = None;
        self.memory_notice = None;
        self.confirm_memory_batch = false;
        self.open_memory = None;
        let name = self
            .data
            .memories
            .iter()
            .find(|memory| memory.memory_id == memory_id)
            .map(|memory| memory.name.clone())
            .unwrap_or_default();
        self.memory_delete_pending = Some((memory_id, name));
    }

    /// 取消 / 点遮罩：确认层收起，什么都不做。单条与批量共用一个收层动作。
    pub(crate) fn cancel_memory_delete(&mut self) {
        self.memory_delete_pending = None;
        self.confirm_memory_batch = false;
    }

    /// 确认删除单条：按 `memory_delete_pending` 里那个 id 落库。
    ///
    /// 失败时先收层、红字留在页内——遮罩还盖着的话那句话没人看得见（ADR-070）。
    pub(crate) fn confirm_memory_delete(&mut self) {
        let Some((memory_id, _)) = self.memory_delete_pending.take() else {
            return;
        };
        let lang = self.lang;
        self.memory_write_error = None;
        let result = self
            .store
            .as_ref()
            .map(|store| store.delete_memory(&memory_id));
        match result {
            None => {}
            Some(Err(error)) => {
                self.memory_write_error = Some(trf(lang, "guiDeleteFailed", &[&error.to_string()]))
            }
            Some(Ok(false)) => self.memory_write_error = Some("Memory not found.".to_string()),
            Some(Ok(true)) => {
                if self.open_memory.as_deref() == Some(memory_id.as_str()) {
                    self.open_memory = None;
                }
                // The row is gone, so its tick has nothing left to describe.
                self.memory_selected.retain(|id| *id != memory_id);
                if let Err(error) = self.reload_memories() {
                    self.memory_write_error = Some(error);
                }
            }
        }
    }

    /// Tick or untick one note. Ticking closes a batch confirm that is already open
    /// for the same reason the question carries a count: the number just changed.
    pub(crate) fn toggle_memory_selected(&mut self, memory_id: String) {
        self.memory_notice = None;
        self.confirm_memory_batch = false;
        toggle_selection_id(&mut self.memory_selected, memory_id);
    }

    /// The header's box: `select_every_visible`, with any open confirm dropped first
    /// — the number in the question changes either way.
    pub(crate) fn toggle_memory_selected_all(&mut self, visible_ids: &[String]) {
        self.memory_notice = None;
        self.confirm_memory_batch = false;
        select_every_visible(&mut self.memory_selected, visible_ids);
    }

    pub(crate) fn clear_memory_selection(&mut self) {
        self.memory_selected.clear();
        self.confirm_memory_batch = false;
        self.memory_notice = None;
    }

    /// 点「删除选中」：不写库，只把确认层挂起来（ADR-084）。
    ///
    /// 页面上那枚按钮不再改写自己的文字（原来第一击变成「确认删除 N 条」）：问句搬进
    /// 层里，按钮只负责开层，数字由层里的问句念。
    pub(crate) fn open_memory_batch_delete(&mut self) {
        self.memory_write_error = None;
        self.memory_notice = None;
        if self.memory_selected.is_empty() {
            return;
        }
        // 单条那条确认同时收起：同一层里只有一个问句。
        self.memory_delete_pending = None;
        self.open_memory = None;
        self.confirm_memory_batch = true;
    }

    /// 打开一条记忆的查看层（ADR-321）。与表单、删除确认、记忆设置互斥：同一时刻
    /// 只留一张遮罩，否则点一次遮罩不知道该收哪一层。
    pub(crate) fn open_memory_view(&mut self, memory_id: String) {
        self.memory_form_open = false;
        self.memory_editing = None;
        self.memory_delete_pending = None;
        self.confirm_memory_batch = false;
        self.memory_config_open = false;
        self.open_memory = Some(memory_id);
    }

    /// 按名字打开记忆查看层：`Recalled memories` 事件只带名字，名字来自记忆库。
    pub(crate) fn open_memory_view_by_name(&mut self, name: &str) {
        if let Some(memory_id) = memory_id_by_name(&self.data.memories, name) {
            self.open_memory_view(memory_id);
        }
    }

    pub(crate) fn close_memory_view(&mut self) {
        self.open_memory = None;
    }

    /// `POST /api/memories/batch-delete`，确认层里按下「确认」。
    ///
    /// One statement for the whole list, which is why the route exists: a loop of
    /// single deletes would commit per row and report the first failure instead of how
    /// many actually went. Ids the library no longer holds are ignored by the store, so
    /// a stale tick is not an error — but the count the page reports is the count that
    /// was really removed, not the count it asked for.
    pub(crate) fn confirm_memory_batch_delete(&mut self) {
        let lang = self.lang;
        self.memory_write_error = None;
        self.memory_notice = None;
        self.confirm_memory_batch = false;
        if self.memory_selected.is_empty() {
            return;
        }
        let requested = self.memory_selected.len();
        let result = self
            .store
            .as_ref()
            .map(|store| store.delete_memories(&self.memory_selected));
        match result {
            None => {}
            Some(Err(error)) => {
                self.memory_write_error = Some(trf(lang, "guiDeleteFailed", &[&error.to_string()]))
            }
            Some(Ok(deleted)) => {
                self.memory_selected.clear();
                if let Err(error) = self.reload_memories() {
                    self.memory_write_error = Some(error);
                    return;
                }
                // The open note may have been one of them; the reloaded list is the
                // only authority on whether it survived.
                if let Some(open) = self.open_memory.clone() {
                    let still_there = self
                        .data
                        .memories
                        .iter()
                        .any(|memory| memory.memory_id == open);
                    if !still_there {
                        self.open_memory = None;
                    }
                }
                self.memory_notice = Some(batch_delete_notice(deleted, requested, self.lang));
            }
        }
    }
}

/// 记忆名 → `memory_id`。事件日志里 `Recalled memories` 只记录名字，查看层用这个
/// 反查当前库里的行；名字不在库里（已删除或未加载）就不打开。
pub(crate) fn memory_id_by_name(memories: &[Memory], name: &str) -> Option<String> {
    memories
        .iter()
        .find(|memory| memory.name == name)
        .map(|memory| memory.memory_id.clone())
}
