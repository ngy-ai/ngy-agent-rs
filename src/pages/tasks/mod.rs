//! The task console, three columns: workspaces and their conversations on the
//! left, a searchable task list with a composer underneath in the middle, and the
//! selected turn's log with per-event detail on the right.
//!
//! The log is read on click, not on load (ADR-016); an event's payload is read
//! when its row is expanded, for the same reason — the `data` column is a whole
//! tool result or model response and adds up to megabytes per task. The composer
//! sends through `agent-rs`: a turn is launched here and run on the background
//! executor, and while it is in flight a timer re-reads its row and log once a
//! second (ADR-100, superseding ADR-041 for sending).
//!
//! Split by column, mirroring the screen: `mod.rs` is the layout and the session
//! column, `task_list.rs` the turn list and its row menu, `composer.rs` the task
//! window underneath, `events.rs` the right-hand tabbed panel, `detail.rs` the
//! 任务详情 tab, `result.rs` its result reader, `panels.rs` the todo and task
//! boards above it, `runtime.rs` the background run and the poll that keeps a
//! running turn fresh.

mod actions;
mod composer;
pub(crate) mod detail;
pub(crate) mod event_detail;
mod events;
mod panels;
mod result;
pub(crate) mod runtime;
mod sessions;
mod task_list;
pub(crate) mod workspace_menu;

use crate::*;

/// `TASK_PAGE_SIZE` from `App.jsx`: twelve turns per page.
pub(crate) const TASK_PAGE_SIZE: usize = 12;

/// The pager writes the page straight back to the shell.
fn apply_task_page(shell: &mut Shell, page: usize) {
    shell.task_page = page;
}

/// A grouped list's section header: the name on the left, the count on the
/// right. Superseded by `session_group_header` on the shell, which carries the
/// fold chevron and the 「添加会话」 button.
#[allow(dead_code)]
fn group_header(theme: &Theme, label: &str, count: usize) -> impl IntoElement {
    h_flex()
        .items_center()
        .justify_between()
        .pt_2()
        .pb_1()
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(label.to_string()),
        )
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(count.to_string()),
        )
}

/// One event's payload, split into lines so the pretty-printed JSON keeps its
/// shape. Each line wraps on its own, like the source editor's `wordWrap: "on"`.
pub(crate) fn payload_block(theme: &Theme, payload: &str) -> Div {
    let mut block = v_flex()
        .w_full()
        .min_w(px(0.))
        .gap_0()
        .p_2()
        .rounded_md()
        .border_1()
        .border_color(theme.border)
        .bg(theme.muted);
    for line in payload.split('\n') {
        let text = if line.is_empty() { " " } else { line };
        block = block.child(div().text_xs().min_w(px(0.)).child(text.to_string()));
    }
    block
}

impl Shell {
    /// The console, three columns side by side: conversations, turns, and one
    /// turn's log. They are three different questions ("what have I run", "what
    /// happened in this conversation", "what happened in this turn"), so they
    /// stack side by side rather than as tabs.
    pub(crate) fn tasks_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();

        // A workspace-scoped console shows that folder's conversations only. The
        // source compares `workspace_id or ""` against the scope, so a session
        // with no workspace never matches (`ensureWorkspaceSession`).
        let sessions = self.console_sessions();
        let scoped = self.workspace_scope.is_some();
        // 行与行之间不留间距（ADR-090）：一行会话就是一列文字，`gap_1` 的四像素
        // 会让 17 条会话看起来散成一堆；上下留白由行自己的 `py_1` 提供。
        let mut session_column = v_flex()
            .id("console-sessions")
            .w(px(SESSION_PANE_WIDTH))
            .h_full()
            .gap_0()
            .p_3()
            .border_r_1()
            .border_color(theme.border)
            .overflow_y_scroll()
            .child(self.session_pane_title(cx, theme));

        // 复制根路径的回执（ADR-112）：源把菜单项文案换成「已复制」1600ms，
        // 桌面菜单点击即收，改在会话列标题下写同一句，时长照旧。
        if let Some(notice) = &self.workspace_menu.notice {
            session_column = session_column.child(
                div()
                    .pb_1()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(notice.clone()),
            );
        }

        if sessions.is_empty() {
            let hint = if scoped {
                tr(self.lang, "guiWorkspaceNoSessions")
            } else {
                tr(self.lang, "guiNoSessions")
            };
            session_column = session_column.child(empty_note(theme, hint));
        } else if scoped {
            for session in &sessions {
                session_column = session_column.child(self.session_row(theme, weak.clone(), session));
            }
        } else {
            // Un-scoped, the source groups by workspace and leaves the sessions no
            // workspace owns under a "任务" group (`SessionTabs.jsx`).
            for workspace in &self.data.workspaces {
                let owned: Vec<&Session> = sessions
                    .iter()
                    .copied()
                    .filter(|session| {
                        session.workspace_id.as_deref() == Some(workspace.workspace_id.as_str())
                    })
                    .collect();
                if owned.is_empty() {
                    continue;
                }
                let name = if workspace.name.is_empty() {
                    workspace.workspace_id.clone()
                } else {
                    workspace.name.clone()
                };
                session_column = session_column.child(self.session_group_header(
                    cx,
                    theme,
                    Some(&workspace.workspace_id),
                    &name,
                    owned.len(),
                ));
                if !self.group_collapsed(Some(&workspace.workspace_id)) {
                    for session in owned {
                        session_column = session_column
                            .child(self.session_row(theme, weak.clone(), session));
                    }
                }
            }
            let orphans: Vec<&Session> = sessions
                .iter()
                .copied()
                .filter(|session| session.workspace_id.is_none())
                .collect();
            if !orphans.is_empty() {
                session_column = session_column.child(self.session_group_header(
                    cx,
                    theme,
                    None,
                    tr(self.lang, "taskGroupTitle"),
                    orphans.len(),
                ));
                if !self.group_collapsed(None) {
                    for session in orphans {
                        session_column = session_column
                            .child(self.session_row(theme, weak.clone(), session));
                    }
                }
            }
        }

        // The middle column: the task list on top, the composer underneath.
        let task_needle = self.task_search.read(cx).value().to_string();
        let task_column = self.task_column(theme, weak.clone(), &task_needle);
        // 常显的竖直滚动条叠在任务列表自己的视口上（同工具页那条）：`Scrollbar` 读的是
        // handle 的 bounds，所以只要它是这个盒子的兄弟节点，位置就自动对。gpui 的
        // `overflow_y_scroll` 只裁不画，一页十二行在 800 高的窗口里本来就放不下，没有
        // 这条，下面几行看上去就是「没有了」。外面必须是 `v_flex`（`div()` 默认 block，
        // 里面的 `flex_1` 不起作用，列表会按内容撑高）。
        // `min_h(px(0.))` 是这三列的滚动能不能成立的前提：flex 的默认 `min-height: auto`
        // 让这一行按最高的那一列撑开，于是三列的 `h_full()` 拿到的是「内容高度」而不是
        // 「窗口剩下的高度」，各自的 `overflow_y_scroll` 永远不触发——列表被页面下沿硬裁，
        // 滚不动也看不见滚动条（2026-12-14 实拍）。压底的 composer 必须紧凑（ADR-093）：
        // 它超出行的部分正好是工具行——按钮不是没画，是画在了窗口外面。
        let task_pane = v_flex()
            .relative()
            .flex_grow(1.)
            .flex_basis(px(0.))
            .min_h(px(0.))
            .child(task_column)
            .child(Scrollbar::vertical(&self.tasks_scroll).mode(ScrollbarMode::Always));
        let middle_column = v_flex()
            .id("console-middle")
            .w(px(TASK_PANE_WIDTH))
            .h_full()
            .border_r_1()
            .border_color(theme.border)
            .child(task_pane)
            .child(self.composer(cx, theme));

        let event_column = self.event_column(theme, weak.clone());

        h_flex()
            .flex_grow(1.)
            .flex_basis(px(0.))
            .min_h(px(0.))
            .gap_0()
            .child(session_column)
            .child(middle_column)
            .child(event_column)
            .into_any_element()
    }

    /// The conversations the console shows, filtered by the workspace scope and
    /// sorted by the pane's sort button (the source's `sessionSortKey`, newest
    /// first either way).
    pub(crate) fn console_sessions(&self) -> Vec<&Session> {
        let mut sessions: Vec<&Session> = self
            .data
            .sessions
            .iter()
            .filter(|session| match self.workspace_scope.as_deref() {
                None => true,
                Some(scope) => session.workspace_id.as_deref() == Some(scope),
            })
            .collect();
        match self.session_sort {
            SessionSort::Updated => sessions.sort_by(|left, right| {
                right
                    .updated_at
                    .cmp(&left.updated_at)
                    .then_with(|| right.created_at.cmp(&left.created_at))
            }),
            SessionSort::Created => sessions.sort_by(|left, right| {
                right
                    .created_at
                    .cmp(&left.created_at)
                    .then_with(|| right.updated_at.cmp(&left.updated_at))
            }),
        }
        sessions
    }

    /// Is a group's row list hidden? Collapsing is a view state, not data: the
    /// source keeps it in component memory (`collapsedWorkspaces`) and so does
    /// this window. `None` is the 任务 group of sessions with no workspace.
    pub(crate) fn group_collapsed(&self, workspace_id: Option<&str>) -> bool {
        match workspace_id {
            Some(id) => self.collapsed_workspaces.contains(&id.to_string()),
            None => self.collapsed_orphans,
        }
    }

    /// One conversation row: the title on the left, the day it was last touched
    /// on the right. Selecting it also clears the turn and the log, and starts
    /// the task list on page one — a new session is a new question.
    ///
    /// 源的行是两行（标题一行、「{} 轮 · {}」一行，ADR-086）。窄栏里两行只放得下
    /// 六七个会话，而扫视时先要回答的是「有哪些会话」，轮数在中间栏任务列表的
    /// 标题上就有；日期贴右端后与参考的会话历史列表同形（ADR-088）。
    /// 行本身不带框、比表格密度更紧（`bare_row`，ADR-089）：一条会话就是一列文字。
    /// 当前会话用**加粗**而不是一圈描边（ADR-090）——描边在无框的列表里太跳，
    /// 而字重变化正好落在扫视时盯的那个位置。
    pub(crate) fn session_row(
        &self,
        theme: &Theme,
        weak: WeakEntity<Self>,
        session: &Session,
    ) -> Stateful<Div> {
        let id = session.session_id.clone();
        let selected = self.selected_session.as_deref() == Some(id.as_str());
        let target = weak;
        let title = div()
            .flex_1()
            .min_w(px(0.))
            .text_sm()
            .whitespace_nowrap()
            .text_ellipsis()
            .child(session_title(session, self.lang));
        bare_row()
            .id(SharedString::from(format!("session-{id}")))
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .w_full()
                    // `min_w(px(0.))` 让省略号真的出现：这一行是 `flex` 子项，默认
                    // `min-width: auto` 会按标题的整行宽度撑开（ADR-049/056）。
                    .min_w(px(0.))
                    .child(if selected {
                        title.font_weight(FontWeight::SEMIBOLD)
                    } else {
                        title
                    })
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(date_of(&session.updated_at)),
                    ),
            )
            .click(theme, move |_, _, app| {
                let id = id.clone();
                let _ = target.update(app, |this, cx| {
                    this.selected_session = Some(id);
                    this.task_page = 1;
                    clear_task_selection(this);
                    cx.notify();
                });
            })
    }
}

// 源面板顶部还有一枚工作区筛选下拉（ADR-086 照搬过）。用户要求移除（ADR-090）：
// 一个工作区的会话本来就由分组标题分好了，`workspace_scope` 仍然只由「从工作区页
// 点进来」设定，列里不再有第二个入口，也不会出现「下拉说 A、列表按 B 筛」。
