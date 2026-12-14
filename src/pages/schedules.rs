//! The scheduled-task page: running runs on top, the schedule cards, and the
//! chosen task's run history.
//!
//! `next_run_at` is not a column — it is computed from the expression and the
//! host clock (`cron-rs`), so it cannot be in any fixture (ADR-021).

use crate::*;

impl Shell {
    /// The scheduled-task console: what is running now, the definitions, and the
    /// history of the selected one.
    ///
    /// The source puts these three behind a tab strip inside one panel; here they
    /// are stacked, because a desktop window has the vertical room and hiding two
    /// thirds of a five-row console behind tabs costs a click to answer "what is
    /// running". The order is the source's: running, definitions, history.
    pub(crate) fn schedules_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let data = &self.data;

        let mut running_rows = v_flex();
        if data.running_runs.is_empty() {
            running_rows = running_rows.child(empty_note(theme, tr(self.lang, "scheduleRunningEmpty")));
        }
        for run in &data.running_runs {
            let session_id = run.session_id.clone();
            let task_id = run.task_id.clone();
            let target = weak.clone();
            let mut line = v_flex()
                .id(SharedString::from(format!("running-{}", run.run_id)))
                .gap_1()
                .px_4()
                .py_2()
                .border_b_1()
                .border_color(theme.border)
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(div().text_sm().child(schedule_name_of(run, self.lang)))
                        .child(status_badge(
                            theme,
                            task_status_label(run.task_status.as_deref().unwrap_or(""), self.lang),
                            task_status_color(theme, run.task_status.as_deref().unwrap_or("")),
                        )),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .pr_4()
                        .child(run.task_query.clone().unwrap_or_default()),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        // The stored value is UTC and shown unshifted; the web page
                        // runs it through `toLocaleString`. Naming the unit is what
                        // keeps the two from looking eight hours apart.
                        .child(format!("{} (UTC)", stamp_of(&run.created_at))),
                );
            if !session_id.is_empty() && !task_id.is_empty() {
                line = line.cursor_pointer().click(theme, move |_, _, app| {
                    let session_id = session_id.clone();
                    let task_id = task_id.clone();
                    let _ = target.update(app, |this, cx| {
                        this.open_task(session_id, task_id);
                        cx.notify();
                    });
                });
            }
            running_rows = running_rows.child(line);
        }
        let running_panel = table_frame(theme).child(running_rows);

        let mut cards = v_flex().gap_2();
        if data.schedules.is_empty() {
            cards = cards.child(empty_note(theme, tr(self.lang, "schedulesEmpty")));
        }
        for schedule in &data.schedules {
            let schedule_id = schedule.schedule_id.clone();
            let target = weak.clone();
            // `has_active_schedule_run` is the same question as "is this schedule
            // in the running list", and the list is already loaded, so it is read
            // from there instead of per-row.
            let running = data
                .running_runs
                .iter()
                .any(|run| run.schedule_id == schedule.schedule_id);
            let selected = self.selected_schedule.as_deref() == Some(schedule_id.as_str());
            let mut card = schedule_card(
                theme,
                schedule,
                running,
                data.latest_runs.get(&schedule.schedule_id),
                data.schedule_blockers
                    .get(&schedule.schedule_id)
                    .map(String::as_str),
                selected,
                self.lang,
            )
            .id(SharedString::from(format!("schedule-{schedule_id}")))
            .cursor_pointer()
            .click(theme, move |_, _, app| {
                let schedule_id = schedule_id.clone();
                let _ = target.update(app, |this, cx| {
                    this.select_schedule(schedule_id);
                    cx.notify();
                });
            });
            // The action row exists only in write mode: a read-only window that
            // paints disabled buttons is advertising something it cannot do.
            if self.writable {
                let toggle_id = schedule.schedule_id.clone();
                let toggle_target = weak.clone();
                let enabled = schedule.enabled;
                let delete_id = schedule.schedule_id.clone();
                let delete_target = weak.clone();
                let edit_id = schedule.schedule_id.clone();
                let edit_target = weak.clone();
                let armed = self.confirm_delete.as_deref() == Some(schedule.schedule_id.as_str());
                card = card.child(
                    h_flex()
                        .gap_2()
                        .px_4()
                        .pb_3()
                        .child(
                            action_button(theme, tr(self.lang, "scheduleEdit"), false)
                                .id(SharedString::from(format!("edit-{edit_id}")))
                                // `update_in` looks like the right call here (it hands
                                // the entity a `Window`), but it resolves the window
                                // through `App::window_handle()` and comes back `Err`
                                // inside a click listener — and `let _ =` hides that, so
                                // the button silently did nothing (2026-12-14, found by
                                // clicking it in a Russian write-mode walkthrough). The
                                // listener already carries the window: use it.
                                .click(theme, move |_, window, app| {
                                    let edit_id = edit_id.clone();
                                    let _ = edit_target.update(app, |this, cx| {
                                        this.open_schedule_editor(edit_id, window, cx);
                                        cx.notify();
                                    });
                                }),
                        )
                        .child(
                            action_button(theme, if enabled { tr(self.lang, "schedulePause") } else { tr(self.lang, "scheduleResume") }, false)
                                .id(SharedString::from(format!("toggle-{toggle_id}")))
                                .click(theme, move |_, _, app| {
                                    let toggle_id = toggle_id.clone();
                                    let _ = toggle_target.update(app, |this, cx| {
                                        this.set_schedule_enabled(toggle_id, !enabled);
                                        cx.notify();
                                    });
                                }),
                        )
                        .child(
                            action_button(theme, if armed { tr(self.lang, "guiConfirmDelete") } else { tr(self.lang, "taskDelete") }, true)
                                .id(SharedString::from(format!("delete-{delete_id}")))
                                .click(theme, move |_, _, app| {
                                    let delete_id = delete_id.clone();
                                    let _ = delete_target.update(app, |this, cx| {
                                        this.click_delete_schedule(delete_id);
                                        cx.notify();
                                    });
                                }),
                        ),
                );
            }
            cards = cards.child(card);
        }

        let mut runs_body = v_flex();
        match self.selected_schedule.as_deref() {
            None => {
                runs_body = runs_body.child(empty_note(theme, tr(self.lang, "scheduleRunsSelectHint")))
            }
            Some(_) if self.schedule_runs.is_empty() => {
                runs_body = runs_body.child(empty_note(theme, tr(self.lang, "scheduleRunsEmpty")))
            }
            Some(_) => {
                for run in &self.schedule_runs {
                    runs_body = runs_body.child(self.run_row(theme, run, weak.clone()));
                }
            }
        }
        let runs_hint = self
            .selected_schedule
            .as_deref()
            .and_then(|schedule_id| {
                data.schedules
                    .iter()
                    .find(|schedule| schedule.schedule_id == schedule_id)
            })
            // The tab strip carried the selected schedule in its hint
            // (`tabHintFor`); the section title does the same here.
            .map(|schedule| {
                format!(
                    "{} — {}",
                    if schedule.name.is_empty() {
                        tr(self.lang, "scheduleUnnamed").to_string()
                    } else {
                        schedule.name.clone()
                    },
                    schedule.cron
                )
            });

        let mut header = h_flex()
            .items_center()
            .justify_between()
            .gap_4()
            .child(section_title(
                theme,
                tr(self.lang, "schedulesTitle"),
                tr(self.lang, "guiSchedulesListHint"),
            ));
        if self.writable {
            let target = weak.clone();
            header = header.child(
                action_button(theme, self.schedule_button_label(), false)
                    .id("new-schedule")
                    .click(theme, move |_, window, app| {
                        let _ = target.update(app, |this, cx| {
                            if this.schedule_form_open {
                                this.schedule_form_open = false;
                                this.schedule_editing = None;
                                this.schedule_write_error = None;
                            } else {
                                this.reset_schedule_form(window, cx);
                            }
                            cx.notify();
                        });
                    }),
            );
        }

        let mut page = v_flex()
            .id("schedules-scroll")
            .flex_1()
            .gap_4()
            .overflow_y_scroll()
            .track_scroll(&self.schedules_scroll)
            .child(write_bar(
                theme,
                self.writable,
                self.backup_path.as_deref(),
                self.write_error.as_deref(),
                self.lang,
            ));
        if let Some(error) = &self.schedule_write_error {
            page = page.child(div().text_xs().text_color(theme.red).child(error.clone()));
        }
        page = page
            .child(section_title(
                theme,
                tr(self.lang, "scheduleRunningTitle"),
                tr(self.lang, "guiScheduleRunningHint"),
            ))
            .child(running_panel)
            .child(header);
        if self.schedule_form_open {
            page = page.child(self.schedule_form(theme, weak.clone()));
        }
        page.child(cards)
            .child(section_title(
                theme,
                tr(self.lang, "scheduleRunsTitle"),
                runs_hint.as_deref().unwrap_or_else(|| tr(self.lang, "guiLatest50Runs")),
            ))
            .child(runs_table(theme, runs_body, self.lang))
            .into_any_element()
    }

    /// One run of the selected schedule: when, how it was triggered, how it ended,
    /// and the task it created. The status shown is the **task's** whenever a task
    /// exists — the run row only records that a task could be started — so this
    /// table never disagrees with the console.
    pub(crate) fn run_row(
        &self,
        theme: &Theme,
        run: &ScheduleRun,
        weak: WeakEntity<Self>,
    ) -> gpui_kit::Stateful<Div> {
        let (status, color) = run_state(theme, run, self.lang);
        let task_cell = if run.task_id.is_empty() {
            // No task means the launch itself failed; the reason is what the cell
            // has room for, and it is the only place it is written down.
            run.error.clone()
        } else {
            run.task_query
                .clone()
                .unwrap_or_else(|| shorten(&run.task_id, 8))
        };
        let mut row = h_flex()
            .id(SharedString::from(format!("run-{}", run.run_id)))
            .px_4()
            .py_2()
            .border_b_1()
            .border_color(theme.border)
            .child(
                div()
                    .w(px(SCHEDULE_TIME_WIDTH))
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .whitespace_nowrap()
                    .child(format!("{} (UTC)", stamp_of(&run.created_at))),
            )
            .child(
                div()
                    .w(px(SCHEDULE_TRIGGER_WIDTH))
                    .text_xs()
                    .whitespace_nowrap()
                    .child(trigger_label(&run.trigger, self.lang)),
            )
            .child(
                h_flex()
                    .items_center()
                    .w(px(SCHEDULE_STATE_WIDTH))
                    .child(status_badge(theme, status, color)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .text_xs()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .pr_4()
                    .text_color(if run.task_id.is_empty() {
                        theme.red
                    } else {
                        theme.muted_foreground
                    })
                    .child(task_cell),
            );
        if !run.session_id.is_empty() && !run.task_id.is_empty() {
            let session_id = run.session_id.clone();
            let task_id = run.task_id.clone();
            row = row.cursor_pointer().click(theme, move |_, _, app| {
                let session_id = session_id.clone();
                let task_id = task_id.clone();
                let _ = weak.update(app, |this, cx| {
                    this.open_task(session_id, task_id);
                    cx.notify();
                });
            });
        }
        row
    }

    /// Re-read the three schedule queries after a write.
    ///
    /// A write invalidates the definitions, the running list and each one's latest
    /// run — not the agents, models or tools the page also shows. Re-running
    /// `load_overview` would let a failed skills read break a schedule edit, so the
    /// refresh is scoped to what changed.
    pub(crate) fn reload_schedules(&mut self) -> Result<(), String> {
        // 先取出语言：下面几个 `map_err` 闭包与 `&self.store` 同时活着，
        // 在闭包里读 `self.lang` 会和写 `self.data` 撞借用。
        let lang = self.lang;
        let Some(store) = &self.store else {
            return Ok(());
        };
        let schedules = store
            .list_schedules()
            .map_err(|error| trf(lang, "guiLoadSchedulesFailed", &[&error.to_string()]))?;
        let running_runs = store
            .list_running_schedule_runs()
            .map_err(|error| trf(lang, "guiLoadRunningSchedulesFailed", &[&error.to_string()]))?;
        let mut latest_runs = HashMap::new();
        for schedule in &schedules {
            if let Some(run) = store
                .list_schedule_runs(&schedule.schedule_id, 1)
                .map_err(|error| trf(lang, "guiLoadScheduleRunsFailed", &[&error.to_string()]))?
                .into_iter()
                .next()
            {
                latest_runs.insert(schedule.schedule_id.clone(), run);
            }
        }
        self.data.schedules = schedules;
        self.data.running_runs = running_runs;
        self.data.latest_runs = latest_runs;
        self.data.schedule_blockers = schedule_blockers(store, &self.data.schedules, lang)?;
        match self.selected_schedule.clone() {
            None => {}
            Some(schedule_id)
                if !self
                    .data
                    .schedules
                    .iter()
                    .any(|schedule| schedule.schedule_id == schedule_id) =>
            {
                // Deleted (or never existed): the history pane would be a dead link.
                self.selected_schedule = None;
                self.schedule_runs.clear();
            }
            Some(schedule_id) => {
                self.schedule_runs = store
                    .list_schedule_runs(&schedule_id, 50)
                    .map_err(|error| trf(lang, "guiLoadScheduleRunsFailed", &[&error.to_string()]))?;
            }
        }
        Ok(())
    }
}
