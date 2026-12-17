//! 任务台会话树的右键菜单与两层确认层：重命名会话、删除会话。
//!
//! 源 `SessionTabs.jsx` 的会话行 `onContextMenu` 打开两项菜单（重命名 / 删除会话）。
//! 重命名在源里是树下的行内输入，桌面端收进窗口根模态层（与工作区重命名同形）；
//! 删除仍是 `window.confirm(sessionDeleteConfirm)`，桌面端照 ADR-084 的模态层问。
//! 删除后的选会话规则照抄 `deleteSessionHandler`：删的是当前会话就落到剩余列表的
//! 第一条（scoped 时只在该工作区的会话里找），找不到就清空选中与任务。

use std::rc::Rc;

use super::workspace_menu::workspace_rename_value;
use crate::*;

/// 源 `SESSION_PREVIEW_LIMIT`：每个分组默认只铺十行会话，其余折在「查看更多」。
pub(crate) const SESSION_PREVIEW_LIMIT: usize = 10;

/// 源里无工作区的分组键（`renderSessionGroup("__orphan__", ...)`）。
pub(crate) const ORPHAN_GROUP_KEY: &str = "__orphan__";

/// 分组当前露出多少行：展开后全给，否则截到十行。
pub(crate) fn visible_session_limit(expanded: bool, total: usize) -> usize {
    if expanded {
        total
    } else {
        total.min(SESSION_PREVIEW_LIMIT)
    }
}

/// 批量删除确认的问句：源 ``${translate("taskListBatchDeleteConfirm")} (${ids.length})``。
pub(crate) fn batch_delete_question(lang: Lang, count: usize) -> String {
    format!("{} ({count})", tr(lang, "taskListBatchDeleteConfirm"))
}

/// 会话右键菜单两项，按源 `menu` 分支顺序。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SessionMenuEntry {
    Rename,
    Delete,
}

impl SessionMenuEntry {
    pub(crate) const ALL: [Self; 2] = [Self::Rename, Self::Delete];

    pub(crate) fn locale_key(self) -> &'static str {
        match self {
            Self::Rename => "sessionRename",
            Self::Delete => "sessionDelete",
        }
    }

    pub(crate) fn is_danger(self) -> bool {
        matches!(self, Self::Delete)
    }
}

/// 把两项填进 `ContextMenu` 的 `PopupMenu`；builder 是 `Fn`，每次展开重跑，
/// 所以 id 与 weak 在每次调用里现 clone（`fill_workspace_menu` 同形）。
pub(crate) fn fill_session_menu(
    menu: PopupMenu,
    weak: WeakEntity<Shell>,
    lang: Lang,
    session_id: Rc<String>,
) -> PopupMenu {
    let mut menu = menu.min_w(px(150.));
    for entry in SessionMenuEntry::ALL {
        let mut item = PopupMenuItem::new(tr(lang, entry.locale_key()).to_string());
        if entry.is_danger() {
            item = item.danger();
        }
        let target = weak.clone();
        let id = session_id.clone();
        let item = item.on_click(move |_, window, cx| {
            let session_id = id.as_str().to_string();
            let _ = target.update(cx, |this, cx| {
                match entry {
                    SessionMenuEntry::Rename => {
                        this.open_session_rename(session_id, window, cx);
                    }
                    SessionMenuEntry::Delete => {
                        let name = this
                            .data
                            .sessions
                            .iter()
                            .find(|session| session.session_id == session_id)
                            .map(|session| session.name.clone())
                            .unwrap_or_default();
                        this.open_session_delete(session_id, name);
                    }
                }
                cx.notify();
            });
        });
        menu = menu.item(item);
    }
    menu
}

impl Shell {
    pub(crate) fn session_group_expanded(&self, key: &str) -> bool {
        self.session_menu
            .expanded_groups
            .iter()
            .any(|item| item == key)
    }

    pub(crate) fn expand_session_group(&mut self, key: &str) {
        if !self.session_group_expanded(key) {
            self.session_menu.expanded_groups.push(key.to_string());
        }
    }

    /// 打开重命名模态层：默认值取当前名字（源 `current?.name || ""`），回车提交。
    pub(crate) fn open_session_rename(
        &mut self,
        session_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let initial = self
            .data
            .sessions
            .iter()
            .find(|session| session.session_id == session_id)
            .map(|session| session.name.clone())
            .unwrap_or_default();
        let input = match &self.session_menu.rename_input {
            Some(input) => input.clone(),
            None => cx.new(|cx| InputState::new(window, cx)),
        };
        input.update(cx, |state, cx| {
            state.set_value(initial, window, cx);
            state.focus(window, cx);
        });
        if self.session_menu.rename_subscription.is_none() {
            let subscription = cx.subscribe(&input, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.submit_session_rename(cx);
                }
                cx.notify();
            });
            self.session_menu.rename_subscription = Some(subscription);
        }
        self.session_menu.rename_input = Some(input);
        self.session_menu.rename_session = Some(session_id);
        self.session_menu.rename_error = None;
    }

    pub(crate) fn cancel_session_rename(&mut self) {
        self.session_menu.rename_session = None;
        self.session_menu.rename_error = None;
    }

    /// 提交重命名：trim 后为空什么都不做（源 `if (!value) return` 保留输入）；
    /// 写失败留在层内红字，成功收层并重读会话（`updated_at` 变了，排序跟着变）。
    pub(crate) fn submit_session_rename(&mut self, _cx: &mut Context<Self>) {
        let Some(session_id) = self.session_menu.rename_session.clone() else {
            return;
        };
        let Some(input) = self.session_menu.rename_input.clone() else {
            return;
        };
        let draft = input.read(_cx).value().to_string();
        let Some(name) = workspace_rename_value(&draft) else {
            return;
        };
        self.session_menu.rename_error = None;
        let result = self
            .store
            .as_ref()
            .map(|store| store.rename_session(&session_id, &name));
        match result {
            None => {}
            Some(Err(error)) => self.session_menu.rename_error = Some(error.detail()),
            Some(Ok(_)) => {
                self.cancel_session_rename();
                if let Err(error) = self.reload_console() {
                    self.error = Some(error);
                }
            }
        }
    }

    pub(crate) fn open_session_delete(&mut self, session_id: String, name: String) {
        self.session_menu.delete_pending = Some((session_id, name));
    }

    pub(crate) fn cancel_session_delete(&mut self) {
        self.session_menu.delete_pending = None;
    }

    /// 确认删除会话：最后一个会话的守卫在 `dao-rs` 里（源先 fetchSessions 再判
    /// `list.length <= 1`），拒绝时把源全局错误句写进任务列回执。
    pub(crate) fn confirm_session_delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((session_id, _)) = self.session_menu.delete_pending.take() else {
            return;
        };
        let Some(store) = &self.store else {
            return;
        };
        match store.delete_session(&session_id) {
            Ok(()) => {
                let _ = self.reload_console();
                if self.selected_session.as_deref() == Some(session_id.as_str()) {
                    let next = self
                        .data
                        .sessions
                        .iter()
                        .find(|session| match self.workspace_scope.as_deref() {
                            None => true,
                            Some(scope) => session.workspace_id.as_deref() == Some(scope),
                        })
                        .map(|session| session.session_id.clone());
                    match next {
                        Some(session_id) => {
                            self.select_console_session(session_id, window, cx)
                        }
                        None => {
                            self.selected_session = None;
                            clear_task_selection(self);
                            self.refresh_context_usage();
                            self.remember_open_session();
                        }
                    }
                }
            }
            Err(dao_rs::SessionWriteError::Last(_)) => {
                self.task_notice = Some(tr(self.lang, "sessionDeleteLast").to_string());
            }
            Err(error) => {
                self.task_notice = Some(error.detail());
            }
        }
    }

    /// 会话重命名模态层：输入、回车提交、取消 / 点遮罩只收层。
    pub(crate) fn session_rename_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let lang = self.lang;
        if self.session_menu.rename_session.is_none() {
            return div().into_any_element();
        }
        let weak = cx.weak_entity();
        let dismiss_target = weak.clone();
        let cancel_target = weak.clone();
        let submit_target = weak;
        let mut card = v_flex()
            .id("session-rename-card")
            .occlude()
            .w(px(420.))
            .gap_3()
            .p_4()
            .rounded_lg()
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .child(
                div()
                    .text_sm()
                    .child(tr(lang, "sessionRename").to_string()),
            );
        if let Some(input) = &self.session_menu.rename_input {
            card = card.child(Input::new(input).w_full());
        }
        if let Some(error) = &self.session_menu.rename_error {
            card = card.child(div().text_xs().text_color(theme.red).child(error.clone()));
        }
        let card = card.child(
            h_flex()
                .gap_2()
                .justify_end()
                .child(
                    Button::new("session-rename-cancel")
                        .outline()
                        .compact()
                        .label(tr(lang, "modelFormCancel"))
                        .on_click(move |_, _, cx| {
                            let target = cancel_target.clone();
                            let _ = target.update(cx, |this, cx| {
                                this.cancel_session_rename();
                                cx.notify();
                            });
                        }),
                )
                .child(
                    Button::new("session-rename-submit")
                        .primary()
                        .compact()
                        .label(tr(lang, "sessionAddConfirm"))
                        .on_click(move |_, _, cx| {
                            let target = submit_target.clone();
                            let _ = target.update(cx, |this, cx| {
                                this.submit_session_rename(cx);
                                cx.notify();
                            });
                        }),
                ),
        );
        div()
            .id("session-rename-modal")
            .absolute()
            .inset_0()
            .occlude()
            .child(
                div()
                    .id("session-rename-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(theme.overlay)
                    .on_any_mouse_down(move |_, _, cx| {
                        let target = dismiss_target.clone();
                        let _ = target.update(cx, |this, cx| {
                            this.cancel_session_rename();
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
                    .child(card),
            )
            .into_any_element()
    }

    /// 删除会话确认层。
    pub(crate) fn session_delete_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let lang = self.lang;
        if self.session_menu.delete_pending.is_none() {
            return div().into_any_element();
        }
        let weak = cx.weak_entity();
        let dismiss_target = weak.clone();
        let cancel_target = weak.clone();
        let confirm_target = weak;
        div()
            .id("session-delete-modal")
            .absolute()
            .inset_0()
            .occlude()
            .child(
                div()
                    .id("session-delete-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(theme.overlay)
                    .on_any_mouse_down(move |_, _, cx| {
                        let target = dismiss_target.clone();
                        let _ = target.update(cx, |this, cx| {
                            this.cancel_session_delete();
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
                            .id("session-delete-card")
                            .occlude()
                            .w(px(420.))
                            .gap_3()
                            .p_4()
                            .rounded_lg()
                            .border_1()
                            .border_color(theme.border)
                            .bg(theme.background)
                            .child(
                                div()
                                    .text_sm()
                                    .child(tr(lang, "sessionDeleteConfirm").to_string()),
                            )
                            .child(
                                h_flex()
                                    .gap_2()
                                    .justify_end()
                                    .child(
                                        Button::new("session-delete-cancel")
                                            .outline()
                                            .compact()
                                            .label(tr(lang, "modelFormCancel"))
                                            .on_click(move |_, _, cx| {
                                                let target = cancel_target.clone();
                                                let _ = target.update(cx, |this, cx| {
                                                    this.cancel_session_delete();
                                                    cx.notify();
                                                });
                                            }),
                                    )
                                    .child(
                                        Button::new("session-delete-confirm")
                                            .primary()
                                            .compact()
                                            .label(tr(lang, "guiConfirmDelete"))
                                            .on_click(move |_, window, cx| {
                                                let target = confirm_target.clone();
                                                let _ = target.update(cx, |this, cx| {
                                                    this.confirm_session_delete(window, cx);
                                                    cx.notify();
                                                });
                                            }),
                                    ),
                            ),
                    ),
            )
            .into_any_element()
    }

    /// 批量删除确认层（`deleteTaskSelection` 的 `window.confirm`）。
    pub(crate) fn task_batch_delete_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let lang = self.lang;
        if !self.task_batch_delete_pending {
            return div().into_any_element();
        }
        let question = batch_delete_question(lang, self.selected_task_ids.len());
        let weak = cx.weak_entity();
        let dismiss_target = weak.clone();
        let cancel_target = weak.clone();
        let confirm_target = weak;
        div()
            .id("task-batch-delete-modal")
            .absolute()
            .inset_0()
            .occlude()
            .child(
                div()
                    .id("task-batch-delete-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(theme.overlay)
                    .on_any_mouse_down(move |_, _, cx| {
                        let target = dismiss_target.clone();
                        let _ = target.update(cx, |this, cx| {
                            this.task_batch_delete_pending = false;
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
                            .id("task-batch-delete-card")
                            .occlude()
                            .w(px(420.))
                            .gap_3()
                            .p_4()
                            .rounded_lg()
                            .border_1()
                            .border_color(theme.border)
                            .bg(theme.background)
                            .child(div().text_sm().child(question))
                            .child(
                                h_flex()
                                    .gap_2()
                                    .justify_end()
                                    .child(
                                        Button::new("task-batch-delete-cancel")
                                            .outline()
                                            .compact()
                                            .label(tr(lang, "modelFormCancel"))
                                            .on_click(move |_, _, cx| {
                                                let target = cancel_target.clone();
                                                let _ = target.update(cx, |this, cx| {
                                                    this.task_batch_delete_pending = false;
                                                    cx.notify();
                                                });
                                            }),
                                    )
                                    .child(
                                        Button::new("task-batch-delete-confirm")
                                            .primary()
                                            .compact()
                                            .label(tr(lang, "guiConfirmDelete"))
                                            .on_click(move |_, _, cx| {
                                                let target = confirm_target.clone();
                                                let _ = target.update(cx, |this, cx| {
                                                    this.confirm_task_batch_delete();
                                                    cx.notify();
                                                });
                                            }),
                                    ),
                            ),
                    ),
            )
            .into_any_element()
    }
}
