//! 编程模式任务列表标题栏的会话切换器（源 `CodeSessionPicker.jsx`）。
//!
//! 标题旁显示当前会话名；时钟按钮打开同一工作区的会话菜单（最新在前、
//! 当前带勾、有任务数的带计数），末尾分隔线后是「新建会话」。过滤与排序
//! 的纯规则在 `code_sessions_for_workspace` / `code_session_menu_items`。

use std::rc::Rc;

use crate::*;

fn session_instant(session: &Session) -> Option<chrono::DateTime<chrono::FixedOffset>> {
    let raw = if session.updated_at.is_empty() {
        &session.created_at
    } else {
        &session.updated_at
    };
    chrono::DateTime::parse_from_rfc3339(raw).ok()
}

fn session_time(session: &Session) -> &str {
    if session.updated_at.is_empty() {
        &session.created_at
    } else {
        &session.updated_at
    }
}

fn sort_session_refs(list: &mut [&Session]) {
    list.sort_by(|left, right| match (session_instant(left), session_instant(right)) {
        (Some(left_time), Some(right_time)) => right_time.cmp(&left_time),
        _ => session_time(right).cmp(session_time(left)),
    });
}

/// 全部会话按 `updated_at || created_at` 降序（源 `CodeSessionPicker` 的排序）。
/// 同时间的条目保持输入顺序（JS `Array.prototype.sort` 稳定）。
#[cfg(test)]
pub(crate) fn order_code_sessions(sessions: &[Session]) -> Vec<&Session> {
    let mut list: Vec<&Session> = sessions.iter().collect();
    sort_session_refs(&mut list);
    list
}

/// 同一工作区的会话，最新在前。
pub(crate) fn code_sessions_for_workspace<'a>(
    sessions: &'a [Session],
    workspace_id: &str,
) -> Vec<&'a Session> {
    let mut list: Vec<&Session> = sessions
        .iter()
        .filter(|session| session.workspace_id.as_deref().unwrap_or("") == workspace_id)
        .collect();
    sort_session_refs(&mut list);
    list
}

/// 菜单里的一行：会话 id、显示名（空名用 `sessionUntitled` 兜底）、任务数、
/// 是否是当前会话。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CodeSessionMenuItem {
    pub(crate) session_id: String,
    pub(crate) label: String,
    pub(crate) task_count: i64,
    pub(crate) active: bool,
}

pub(crate) fn code_session_menu_items(
    sessions: &[Session],
    workspace_id: &str,
    active_session_id: Option<&str>,
    lang: Lang,
) -> Vec<CodeSessionMenuItem> {
    code_sessions_for_workspace(sessions, workspace_id)
        .into_iter()
        .map(|session| CodeSessionMenuItem {
            session_id: session.session_id.clone(),
            label: session_title(session, lang),
            task_count: session.task_count,
            active: active_session_id == Some(session.session_id.as_str()),
        })
        .collect()
}

impl Shell {
    pub(crate) fn code_session_picker(&self, weak: WeakEntity<Self>) -> AnyElement {
        let lang = self.lang;
        let workspace_id = self.code.workspace_id.clone();
        let items = code_session_menu_items(
            &self.data.sessions,
            &workspace_id,
            self.selected_session.as_deref(),
            lang,
        );
        let target = Rc::new(weak);
        Button::new("code-session-picker")
            .ghost()
            .compact()
            .icon(gpui_kit::assets::IconName::Clock)
            .tooltip(tr(lang, "codeSessionPick"))
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                let mut menu = menu.min_w(px(260.));
                if items.is_empty() {
                    menu = menu.item(
                        PopupMenuItem::new(tr(lang, "codeSessionEmpty")).disabled(true),
                    );
                }
                for item in &items {
                    let session_id = item.session_id.clone();
                    let label = if item.task_count > 0 {
                        format!("{}  {}", item.label, item.task_count)
                    } else {
                        item.label.clone()
                    };
                    let target = target.clone();
                    menu = menu.item(
                        PopupMenuItem::new(label)
                            .checked(item.active)
                            .on_click(move |_, window, cx| {
                                let session_id = session_id.clone();
                                let _ = target.update(cx, |this, cx| {
                                    this.select_console_session(session_id, window, cx);
                                    this.task_pane.tab = TaskTab::Detail;
                                    cx.notify();
                                });
                            }),
                    );
                }
                let create_target = target.clone();
                let workspace = workspace_id.clone();
                menu.separator().item(
                    PopupMenuItem::new(tr(lang, "sessionAdd")).on_click(move |_, window, cx| {
                        let workspace = workspace.clone();
                        let _ = create_target.update(cx, |this, cx| {
                            this.add_session_to_group(Some(&workspace), window, cx);
                            this.task_pane.tab = TaskTab::Detail;
                            cx.notify();
                        });
                    }),
                )
            })
            .into_any_element()
    }
}
