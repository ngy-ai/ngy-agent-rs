//! The scheduled-task page: three tabs over one panel, as the source has it.
//!
//! `next_run_at` is not a column — it is computed from the expression and the
//! host clock (`cron-rs`), so it cannot be in any fixture (ADR-021).

use crate::*;

impl Shell {
    /// The scheduled-task console: what is running now, the definitions, and the
    /// history of the selected one.
    ///
    /// The source stacks these three behind a tab strip (`TABS` in
    /// `ScheduledTasksPage.jsx`) and mounts only the active one; this page does the
    /// same. `Definitions` is the default — it is the tab that can create or edit,
    /// and the other two are read-only reports about those.
    pub(crate) fn schedules_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();

        // ---- Tab strip (`tab-strip`), the per-tab hint carried beside it. ----
        let mut strip = h_flex().items_center().gap_2();
        for tab in ScheduleTab::ALL {
            let target = weak.clone();
            let active = self.schedule_tab == tab;
            strip = strip.child(
                div()
                    .id(tab.id())
                    .px_3()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(if active { theme.primary } else { theme.border })
                    .text_color(if active {
                        theme.primary
                    } else {
                        theme.muted_foreground
                    })
                    .text_sm()
                    .cursor_pointer()
                    .child(tab.label(self.lang))
                    .click(theme, move |_, _, app| {
                        let _ = target.update(app, |this, cx| {
                            // A tab switch starts at the top: keeping the previous
                            // tab's offset would drop the reader halfway into a list.
                            this.schedule_tab = tab;
                            this.schedules_scroll = ScrollHandle::default();
                            cx.notify();
                        });
                    }),
            );
        }
        // The tab strip carries the hint the old stacked panels each had in their
        // titlebar (`tabHintFor`); an empty hint (runs, nothing selected) renders
        // nothing — the empty state below already explains it.
        let hint = self.schedule_tab_hint();
        if !hint.is_empty() {
            strip = strip.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .pr_4()
                    .child(hint),
            );
        }

        // ---- The active tab's body. ----
        let body = match self.schedule_tab {
            ScheduleTab::Running => self.schedule_running_panel(theme, weak.clone()),
            ScheduleTab::Definitions => self.schedule_definitions_panel(theme, weak.clone()),
            ScheduleTab::Runs => self.schedule_runs_panel(theme, weak.clone()),
        };

        let mut page = v_flex()
            .id("schedules-scroll")
            .flex_1()
            .gap_4()
            .overflow_y_scroll()
            .track_scroll(&self.schedules_scroll);
        // 有备份或者备份失败时才画这行：写模式是唯一模式之后，「我能写」不再值得
        // 单独说一句，值得说的是「写之前留了副本」（ADR-069）。
        if self.backup_path.is_some() || self.write_error.is_some() {
            page = page.child(write_bar(
                theme,
                self.backup_path.as_deref(),
                self.write_error.as_deref(),
                self.lang,
            ));
        }
        // The error line sits above the tabs' content: a failed write is not a
        // property of the one tab that happened to trigger it.
        if let Some(error) = &self.schedule_write_error {
            page = page.child(div().text_xs().text_color(theme.red).child(error.clone()));
        }
        page.child(strip).child(body).into_any_element()
    }

    /// 标题行右端的动作位：刷新与新建，只在「定时任务」这一档出现——源页面
    /// `activeTab === "schedules"` 才渲染 `schedule-titlebar-actions`，运行中与
    /// 运行记录是只读报表，没有可刷新或新建的东西（ADR-066 的形状）。
    pub(crate) fn schedules_header_actions(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.schedule_tab != ScheduleTab::Definitions {
            return None;
        }
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let refresh_target = weak.clone();
        let create_target = weak;
        Some(
            h_flex()
                .items_center()
                .gap_3()
                .child(
                    // 刷新重读三个查询（定义、在飞、选中任务的历史）：别的进程
                    // （web 端与调度时钟）也在写这个库，所以它一直在。
                    action_button(theme, tr(self.lang, "sidebarQuickRefresh"), false)
                        .id("refresh-schedules")
                        .click(theme, move |_, _, app| {
                            let _ = refresh_target.update(app, |this, cx| {
                                this.schedule_write_error = this.reload_schedules().err();
                                cx.notify();
                            });
                        }),
                )
                .child(
                    // 源的新建总是指向 FORM_NEW：表单开着时点它等于放弃当前编辑、
                    // 从空表单开始，而不是收起。
                    action_button(theme, tr(self.lang, "scheduleNew"), false)
                        .id("new-schedule")
                        .click(theme, move |_, window, app| {
                            let _ = create_target.update(app, |this, cx| {
                                this.reset_schedule_form(window, cx);
                                cx.notify();
                            });
                        }),
                )
                .into_any_element(),
        )
    }

    /// `tabHintFor`: the hint each tab carries in the strip.
    fn schedule_tab_hint(&self) -> String {
        match self.schedule_tab {
            // `${translate("scheduleRunningHint")} (${runningCount})` — the count is
            // the running tab's whole extra information.
            ScheduleTab::Running => format!(
                "{} ({})",
                tr(self.lang, "scheduleRunningHint"),
                self.data.running_runs.len()
            ),
            ScheduleTab::Runs => self
                .selected_schedule
                .as_deref()
                .and_then(|schedule_id| {
                    self.data
                        .schedules
                        .iter()
                        .find(|schedule| schedule.schedule_id == schedule_id)
                })
                .map(|schedule| {
                    format!("{} — {}", schedule_name(schedule, self.lang), schedule.cron)
                })
                .unwrap_or_default(),
            ScheduleTab::Definitions => tr(self.lang, "schedulesHint").to_string(),
        }
    }

    /// 运行中的任务：由定时任务启动、仍在执行的任务（等待确认也算）。
    fn schedule_running_panel(&self, theme: &Theme, weak: WeakEntity<Self>) -> AnyElement {
        let mut running_rows = v_flex();
        if self.data.running_runs.is_empty() {
            running_rows =
                running_rows.child(empty_note(theme, tr(self.lang, "scheduleRunningEmpty")));
        }
        for run in &self.data.running_runs {
            running_rows = running_rows.child(self.running_run_row(theme, run, weak.clone()));
        }
        table_frame(theme).child(running_rows).into_any_element()
    }

    /// 定时任务：新建表单（开着才画）与任务卡片。
    fn schedule_definitions_panel(&self, theme: &Theme, weak: WeakEntity<Self>) -> AnyElement {
        let mut cards = v_flex().gap_2();
        if self.data.schedules.is_empty() {
            cards = cards.child(empty_note(theme, tr(self.lang, "schedulesEmpty")));
        }
        for schedule in &self.data.schedules {
            let schedule_id = schedule.schedule_id.clone();
            let target = weak.clone();
            // `has_active_schedule_run` is the same question as "is this schedule
            // in the running list", and the list is already loaded, so it is read
            // from there instead of per-row.
            let running = self
                .data
                .running_runs
                .iter()
                .any(|run| run.schedule_id == schedule.schedule_id);
            let selected = self.selected_schedule.as_deref() == Some(schedule_id.as_str());
            let mut card = schedule_card(
                theme,
                schedule,
                running,
                self.data.latest_runs.get(&schedule.schedule_id),
                self.data
                    .schedule_blockers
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
            // A card and its history are one click apart: this button switches the
            // tab itself (`showRuns`), so "select a schedule, then find the runs
            // tab" is not a two-step guess.
            let runs_id = schedule.schedule_id.clone();
            let runs_target = weak.clone();
            let toggle_id = schedule.schedule_id.clone();
            let toggle_target = weak.clone();
            let enabled = schedule.enabled;
            let delete_id = schedule.schedule_id.clone();
            let delete_target = weak.clone();
            let edit_id = schedule.schedule_id.clone();
            let edit_target = weak.clone();
            let run_id = schedule.schedule_id.clone();
            let run_target = weak.clone();
            card = card.child(
                h_flex()
                    .gap_2()
                    .px_4()
                    .pb_3()
                    .child(
                        action_button(theme, tr(self.lang, "scheduleRunNow"), false)
                            .id(SharedString::from(format!("run-{run_id}")))
                            .click(theme, move |_, _, app| {
                                let run_id = run_id.clone();
                                let _ = run_target.update(app, |this, cx| {
                                    this.run_schedule_now(run_id, cx);
                                });
                            }),
                    )
                    .child(
                        action_button(theme, tr(self.lang, "scheduleRunsTitle"), false)
                            .id(SharedString::from(format!("runs-{runs_id}")))
                            .click(theme, move |_, _, app| {
                                let runs_id = runs_id.clone();
                                let _ = runs_target.update(app, |this, cx| {
                                    this.select_schedule(runs_id);
                                    this.schedule_tab = ScheduleTab::Runs;
                                    cx.notify();
                                });
                            }),
                    )
                    .child(
                        action_button(theme, tr(self.lang, "scheduleEdit"), false)
                            .id(SharedString::from(format!("edit-{edit_id}")))
                            // `update_in` looks like the right call here (it hands
                            // the entity a `Window`), but it resolves the window
                            // through `App::window_handle()` and comes back `Err`
                            // inside a click listener — and `let _ =` hides that, so
                            // the button silently did nothing (2026-12-14, found by
                            // clicking it in a Russian walkthrough). The listener
                            // already carries the window: use it.
                            .click(theme, move |_, window, app| {
                                let edit_id = edit_id.clone();
                                let _ = edit_target.update(app, |this, cx| {
                                    this.open_schedule_editor(edit_id, window, cx);
                                    cx.notify();
                                });
                            }),
                    )
                    .child(
                        action_button(
                            theme,
                            if enabled {
                                tr(self.lang, "schedulePause")
                            } else {
                                tr(self.lang, "scheduleResume")
                            },
                            false,
                        )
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
                        action_button(theme, tr(self.lang, "taskDelete"), true)
                            .id(SharedString::from(format!("delete-{delete_id}")))
                            .click(theme, move |_, _, app| {
                                let delete_id = delete_id.clone();
                                let _ = delete_target.update(app, |this, cx| {
                                    this.open_schedule_delete(delete_id);
                                    cx.notify();
                                });
                            }),
                    ),
            );
            cards = cards.child(card);
        }
        cards.into_any_element()
    }

    /// 新建 / 编辑定时任务的模态层。
    ///
    /// 形状照工作区页（ADR-082/083）：挂在窗口根上，卡片自己 `occlude`，遮罩是它的
    /// 兄弟节点、画在下面，点遮罩即收起。
    pub(crate) fn schedule_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let cron_value = self.schedule_cron_input.read(cx).value().to_string();
        let once_value = self.schedule_once_input.read(cx).value().to_string();
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let dismiss_target = weak.clone();
        div()
            .id("schedule-modal")
            .absolute()
            .inset_0()
            .occlude()
            .child(
                div()
                    .id("schedule-modal-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(theme.overlay)
                    .on_any_mouse_down(move |_, _, app| {
                        let _ = dismiss_target.update(app, |this, cx| {
                            this.cancel_schedule_form();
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
                        div()
                            .id("schedule-modal-card")
                            .occlude()
                            .w(px(SCHEDULE_MODAL_WIDTH))
                            .max_h_full()
                            .overflow_y_scroll()
                            .p_4()
                            .rounded_lg()
                            .border_1()
                            .border_color(theme.border)
                            .bg(theme.background)
                            .child(self.schedule_form(theme, weak, cron_value, once_value)),
                    ),
            )
            .into_any_element()
    }

    /// 删除确认的模态层：遮罩点一下就收，确认才落库。
    pub(crate) fn schedule_delete_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        if self.schedule_delete_pending.is_none() {
            return div().into_any_element();
        }
        let dismiss_target = weak.clone();
        let cancel_target = weak.clone();
        let confirm_target = weak;
        div()
            .id("schedule-delete-modal")
            .absolute()
            .inset_0()
            .occlude()
            .child(
                div()
                    .id("schedule-delete-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(theme.overlay)
                    .on_any_mouse_down(move |_, _, app| {
                        let _ = dismiss_target.update(app, |this, cx| {
                            this.cancel_schedule_delete();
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
                            .id("schedule-delete-card")
                            .occlude()
                            .w(px(SCHEDULE_CONFIRM_WIDTH))
                            .gap_3()
                            .p_4()
                            .rounded_lg()
                            .border_1()
                            .border_color(theme.border)
                            .bg(theme.background)
                            .child(
                                div()
                                    .text_sm()
                                    .child(tr(self.lang, "scheduleDeleteConfirm")),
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
                                        .id("cancel-schedule-delete")
                                        .click(
                                            theme,
                                            move |_, _, app| {
                                                let _ = cancel_target.update(app, |this, cx| {
                                                    this.cancel_schedule_delete();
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
                                        .id("confirm-schedule-delete")
                                        .click(
                                            theme,
                                            move |_, _, app| {
                                                let _ = confirm_target.update(app, |this, cx| {
                                                    this.confirm_schedule_delete();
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

    /// 运行记录：选中任务的历史；没选中就只有一句空态。
    fn schedule_runs_panel(&self, theme: &Theme, weak: WeakEntity<Self>) -> AnyElement {
        let mut runs_body = v_flex();
        match self.selected_schedule.as_deref() {
            None => {
                runs_body =
                    runs_body.child(empty_note(theme, tr(self.lang, "scheduleRunsSelectHint")))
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
        runs_table(theme, runs_body, self.lang).into_any_element()
    }

    /// One row of the running tab: name, live task status, query, created at.
    fn running_run_row(
        &self,
        theme: &Theme,
        run: &ScheduleRun,
        weak: WeakEntity<Self>,
    ) -> gpui_kit::Stateful<Div> {
        let session_id = run.session_id.clone();
        let task_id = run.task_id.clone();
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
                    .min_w(px(0.))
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
            let target = weak;
            line = line.cursor_pointer().click(theme, move |_, window, app| {
                let session_id = session_id.clone();
                let task_id = task_id.clone();
                let _ = target.update(app, |this, cx| {
                    this.open_task(session_id, task_id, window, cx);
                    this.watch_selected_task(window, cx);
                    cx.notify();
                });
            });
        }
        line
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
            row = row.cursor_pointer().click(theme, move |_, window, app| {
                let session_id = session_id.clone();
                let task_id = task_id.clone();
                let _ = weak.update(app, |this, cx| {
                    this.open_task(session_id, task_id, window, cx);
                    this.watch_selected_task(window, cx);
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
                self.schedule_runs =
                    store
                        .list_schedule_runs(&schedule_id, 50)
                        .map_err(|error| {
                            trf(lang, "guiLoadScheduleRunsFailed", &[&error.to_string()])
                        })?;
            }
        }
        Ok(())
    }
}
