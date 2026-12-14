//! The memory form and the write actions behind it: create, replace, delete,
//! the config switches, and the batch tick boxes.
//!
//! Two decisions live here rather than on the page: a tick survives a search
//! that narrows under it, and the header's select-all only touches what is
//! visible (ADR-040).

use crate::*;

impl Shell {
    /// The note form: name, kind, one-line description, body.
    ///
    /// One form for both modes — `memory_editing` decides which save it calls — because
    /// the four fields are the whole difference between "add" and "fix", and two forms
    /// would be two places for the limits to drift apart.
    pub(crate) fn memory_form(&self, theme: &Theme, weak: WeakEntity<Self>) -> AnyElement {
        let submit_target = weak.clone();
        let cancel_target = weak.clone();
        let title = match &self.memory_editing {
            None => tr(self.lang, "memoryNew").to_string(),
            Some(memory_id) => self
                .data
                .memories
                .iter()
                .find(|memory| &memory.memory_id == memory_id)
                .map(|memory| trf(self.lang, "guiEditingName", &[&memory.name]))
                .unwrap_or_else(|| tr(self.lang, "memoryEdit").to_string()),
        };
        let submit_label = if self.memory_editing.is_some() {
            tr(self.lang, "webSearchSave")
        } else {
            tr(self.lang, "guiCreate")
        };
        let caption = |text: &'static str| {
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(text)
        };

        v_flex()
            .gap_3()
            .p_4()
            .rounded_lg()
            .border_1()
            .border_color(theme.border)
            .bg(theme.muted)
            .child(div().text_sm().child(title))
            .child(
                h_flex()
                    .gap_3()
                    .items_end()
                    .child(
                        v_flex()
                            .gap_1()
                            .flex_1()
                            .child(caption(tr(self.lang, "guiMemoryNameLongPlaceholder")))
                            .child(Input::new(&self.memory_name_input).cleanable(true)),
                    )
                    .child(
                        v_flex()
                            .gap_1()
                            .flex_1()
                            .child(caption(tr(self.lang, "guiMemoryDescriptionShortPlaceholder")))
                            .child(Input::new(&self.memory_description_input).cleanable(true)),
                    ),
            )
            .child(memory_kind_row(theme, &self.memory_kind, weak.clone(), self.lang))
            .child(
                v_flex()
                    .gap_1()
                    .child(caption(tr(self.lang, "guiMemoryBodyLongPlaceholder")))
                    .child(Textarea::new(&self.memory_body_input).h(px(120.))),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        action_button(theme, submit_label, false)
                            .id("submit-memory")
                            .click(theme, move |_, _, app| {
                                let _ = submit_target.update(app, |this, cx| {
                                    this.submit_memory(cx);
                                    cx.notify();
                                });
                            }),
                    )
                    .child(
                        action_button(theme, tr(self.lang, "modelFormCancel"), false)
                            .id("cancel-memory")
                            .click(theme, move |_, _, app| {
                                let _ = cancel_target.update(app, |this, cx| {
                                    this.memory_form_open = false;
                                    this.memory_editing = None;
                                    this.memory_write_error = None;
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
        // A tick names a row that has to exist: dropping the ones that do not is what
        // keeps the toolbar's count equal to the number of boxes actually drawn.
        self.memory_selected.retain(|id| {
            self.data
                .memories
                .iter()
                .any(|memory| &memory.memory_id == id)
        });
        Ok(())
    }

    /// `PUT /api/admin/memory-config`, from the three controls beside the list.
    pub(crate) fn save_memory_config(&mut self, cx: &mut Context<Self>) {
        let lang = self.lang;
        self.memory_config_error = None;
        if !self.writable {
            self.memory_config_error = Some(tr(lang, "guiReadOnlyNoWrite").to_string());
            return;
        }
        let chars_text = self.memory_chars_input.read(cx).value().to_string();
        let enabled = self.memory_enabled;
        let auto_extract = self.memory_auto_extract;
        // The same decoding the config page uses, and for the same reason: the field is
        // text, the route wants a number, and `"3.5"` must be refused rather than
        // rounded by a second, private parser.
        let chars = match dao_rs::parse_int_input(&chars_text) {
            Ok(chars) => chars,
            Err(error) => {
                self.memory_config_error = Some(error.detail().to_string());
                return;
            }
        };
        let result = self
            .store
            .as_ref()
            .map(|store| store.set_memory_config(enabled, auto_extract, chars));
        match result {
            None => {}
            Some(Err(error)) => self.memory_config_error = Some(error.detail()),
            Some(Ok(_)) => {
                if let Err(error) = self.reload_memories() {
                    self.memory_config_error = Some(error);
                }
            }
        }
    }

    /// Open the note form on an empty draft.
    pub(crate) fn open_memory_create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.memory_form_open = true;
        self.memory_editing = None;
        self.memory_write_error = None;
        self.memory_notice = None;
        self.confirm_memory_delete = None;
        self.confirm_memory_batch = false;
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
        self.confirm_memory_delete = None;
        self.confirm_memory_batch = false;
        self.memory_kind = memory.kind.clone();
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
        let lang = self.lang;
        self.memory_write_error = None;
        self.memory_notice = None;
        if !self.writable {
            self.memory_write_error = Some(tr(lang, "guiReadOnlyNoWrite").to_string());
            return;
        }
        let name = self.memory_name_input.read(cx).value().to_string();
        let description = self.memory_description_input.read(cx).value().to_string();
        let body = self.memory_body_input.read(cx).value().to_string();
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
            Ok(Some(memory)) => {
                self.memory_form_open = false;
                self.memory_editing = None;
                // Leave the note open: it is what was just written, and the body is the
                // only place the operator can see what the slug and `one_line` made of
                // the text they typed.
                self.open_memory = Some(memory.memory_id.clone());
                if let Err(error) = self.reload_memories() {
                    self.memory_write_error = Some(error);
                }
            }
        }
    }

    /// Delete, on the second click. Arming another row re-arms that row instead of
    /// deleting the first one by accident — the schedule console's rule, same reason.
    pub(crate) fn click_delete_memory(&mut self, memory_id: String) {
        let lang = self.lang;
        self.memory_write_error = None;
        self.memory_notice = None;
        // A single delete and a bulk delete are two different confirmations; arming
        // one disarms the other, so a second click can never act on the wrong list.
        self.confirm_memory_batch = false;
        if self.confirm_memory_delete.as_deref() != Some(memory_id.as_str()) {
            self.confirm_memory_delete = Some(memory_id);
            return;
        }
        let result = self
            .store
            .as_ref()
            .map(|store| store.delete_memory(&memory_id));
        self.confirm_memory_delete = None;
        match result {
            None => {}
            Some(Err(error)) => self.memory_write_error = Some(trf(lang, "guiDeleteFailed", &[&error.to_string()])),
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

    /// Tick or untick one note. Ticking clears any armed bulk delete for the reason
    /// the label carries a count: the number being confirmed has changed.
    pub(crate) fn toggle_memory_selected(&mut self, memory_id: String) {
        self.memory_notice = None;
        self.confirm_memory_batch = false;
        toggle_selection_id(&mut self.memory_selected, memory_id);
    }

    /// The header's box: `select_every_visible`, with the two confirmations dropped
    /// first — the number behind the armed button changes either way.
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

    /// `POST /api/memories/batch-delete`, on the second click.
    ///
    /// One statement for the whole list, which is why the route exists: a loop of
    /// single deletes would commit per row and report the first failure instead of how
    /// many actually went. Ids the library no longer holds are ignored by the store, so
    /// a stale tick is not an error — but the count the page reports is the count that
    /// was really removed, not the count it asked for.
    pub(crate) fn click_delete_memories(&mut self) {
        let lang = self.lang;
        self.memory_write_error = None;
        self.memory_notice = None;
        if self.memory_selected.is_empty() {
            return;
        }
        if !self.confirm_memory_batch {
            self.confirm_memory_batch = true;
            return;
        }
        self.confirm_memory_batch = false;
        let requested = self.memory_selected.len();
        let result = self
            .store
            .as_ref()
            .map(|store| store.delete_memories(&self.memory_selected));
        match result {
            None => {}
            Some(Err(error)) => self.memory_write_error = Some(trf(lang, "guiDeleteFailed", &[&error.to_string()])),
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
