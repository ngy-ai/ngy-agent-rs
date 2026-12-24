//! The task console: workspaces and their conversations in the workbench's left
//! dock column (ADR-125), and one merged panel on the right holding the
//! searchable task list, the task detail / log expanded underneath the selected
//! task row, and the composer pinned to the bottom (ADR-121).
//!
//! The log is read on click, not on load (ADR-016); an event's payload is read
//! when its row is expanded, for the same reason — the `data` column is a whole
//! tool result or model response and adds up to megabytes per task. The composer
//! sends through `agent-rs`: a turn is launched here and run on the background
//! executor; while it is in flight its events and status arrive on the in-process
//! live bus (ADR-261), with a one-second status-only tick as the safety net
//! (ADR-100, superseding ADR-041 for sending).
//!
//! Split by concern, mirroring the screen: `mod.rs` is the layout and the session
//! column, `task_list.rs` the turn list and its row menu, `composer.rs` the task
//! window underneath, `events.rs` the inline detail/log panel and its fullscreen
//! layer, `detail.rs` the 任务详情 tab, `result.rs` its result reader, `panels.rs`
//! the todo and task boards above it, `runtime.rs` the background run and the
//! poll that keeps a running turn fresh.

mod actions;
pub(crate) mod changes;
pub(crate) mod code_session_picker;
pub(crate) mod composer;
pub(crate) mod composer_draft;
pub(crate) mod composer_mention;
pub(crate) mod composer_pickers;
pub(crate) mod composer_rich;
pub(crate) mod composer_rich_ui;
pub(crate) mod console_selection;
pub(crate) mod detail;
pub(crate) mod event_detail;
pub(crate) mod event_detail_render;
pub(crate) mod event_log;
pub(crate) mod event_text;
pub(crate) mod event_toolbar;
mod events;
pub(crate) mod file_index;
pub(crate) mod live;
mod panels;
pub(crate) mod prompt;
pub(crate) mod prompt_parts;
pub(crate) mod result;
pub(crate) mod runtime;
pub(crate) mod session_menu;
pub(crate) mod session_search;
mod sessions;
mod task_list;
mod task_list_title;
pub(crate) mod translation;
pub(crate) use changes::TaskChangesState;
pub(crate) use console_selection::workspace_header_child_index;
#[cfg(test)]
pub(crate) use console_selection::{
    folded_workspaces_for, kept_workspace_for_restore, latest_task_id, newest_workspace_session,
    page_of_task,
};
pub(crate) use task_list::TaskRowLayout;
pub(crate) mod workspace_menu;

use session_menu::{ORPHAN_GROUP_KEY, fill_session_menu, visible_session_limit};
use session_search::{SessionSearchMatch, SessionSearchResults, SessionSearchScope};
use std::rc::Rc;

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
    /// 任务台左侧的「工作台」列（工作区与会话树，ADR-125）：它不再画在页面正文里，
    /// 而是像右侧停靠面板一样独占窗口一列，由 `shell/render.rs` 挂在正文左边，
    /// 从窗口顶部一直延伸到底部状态栏上方。
    pub(crate) fn workbench_session_column(
        &self,
        cx: &mut Context<Self>,
        viewport_width: f32,
        mins: WorkbenchMins,
    ) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let drag_target: WeakEntity<Self> = cx.weak_entity();
        let right_reserved = self.session_pane_right_budget(viewport_width, mins);
        let width = self.workbench_session_column_width(viewport_width, mins);

        // A workspace-scoped console shows that folder's conversations only. The
        // source compares `workspace_id or ""` against the scope, so a session
        // with no workspace never matches (`ensureWorkspaceSession`).
        let sessions = self.console_sessions();
        let scoped = self.workspace_scope.is_some();
        let workspace_needle = self.session_search_needle(cx);
        let workspace_searching = !workspace_needle.is_empty();
        let workspace_event_matches: &[String] =
            if self.session_search_state.event_query == workspace_needle {
                &self.session_search_state.event_matches
            } else {
                &[]
            };
        // 顶部搜索框只筛「工作空间」分区（ADR-254）；scoped 时会话本来就都属于
        // 当前工作区，build_scoped 仍只保留有 workspace_id 的会话。
        let workspace_results = if workspace_searching {
            SessionSearchResults::build_scoped(
                SessionSearchScope::Workspace,
                &sessions,
                &self.data.tasks,
                workspace_event_matches,
                &workspace_needle,
            )
        } else {
            SessionSearchResults::default()
        };
        // 「任务」分组自己的搜索框（ADR-254）：只在未 scoped 时出现，只筛无工作区
        // 的会话，但搜索范围与顶部框一致——会话名、任务字段与事件日志。
        let task_group_needle = self.task_group_search_needle(cx);
        let task_group_searching = !scoped && !task_group_needle.is_empty();
        let task_group_event_matches: &[String] =
            if self.task_group_search_state.event_query == task_group_needle {
                &self.task_group_search_state.event_matches
            } else {
                &[]
            };
        let task_group_results = if task_group_searching {
            SessionSearchResults::build_scoped(
                SessionSearchScope::TaskGroup,
                &sessions,
                &self.data.tasks,
                task_group_event_matches,
                &task_group_needle,
            )
        } else {
            SessionSearchResults::default()
        };

        // 列头固定（ADR-248）：工作台标题、工作区 / scope 条与搜索框不随会话树
        // 滚走，长列表滚到底部时仍能直接改关键词；滚动区只装分组与会话行。
        let mut header = v_flex()
            .w_full()
            .min_w(px(0.))
            .flex_shrink_0()
            .px_3()
            .pt_3()
            .gap_0()
            .child(self.session_pane_title(cx, theme));

        // 复制根路径的回执（ADR-112）：源把菜单项文案换成「已复制」1600ms，
        // 桌面菜单点击即收，改在会话列标题下写同一句，时长照旧。
        if let Some(notice) = &self.workspace_menu.notice {
            header = header.child(
                div()
                    .pb_1()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(notice.clone()),
            );
        }

        // 源 `SessionTabs.jsx` 的树：scoped 时列顶是 scope 条（当前工作区 + 查看全部），
        // 否则是「工作空间 N」标题行；工作区分组全部列出（没会话的分组写「暂无会话」），
        // 无工作区的分组只在未 scoped 时出现，每组默认十行、其余折进「查看更多」。
        if scoped {
            header = header.child(self.session_scope_bar(cx, theme));
        } else {
            header = header.child(self.session_workspaces_header(cx, theme));
        }
        header =
            header.child(self.session_search_bar(theme, &workspace_results, workspace_searching));

        // 行与行之间不留间距（ADR-090）：一行会话就是一列文字，`gap_1` 的四像素
        // 会让 17 条会话看起来散成一堆；上下留白由行自己的 `py_1` 提供。
        let mut session_column = v_flex()
            .id("console-sessions-list")
            .w_full()
            .min_h(px(0.))
            .flex_1()
            .gap_0()
            .px_3()
            .pb_3()
            .overflow_y_scroll()
            // 新建工作区后要把新组头滚进视口（ADR-171）：句柄由窗口持有，
            // 这里只把这一列交给它跟踪，子项索引由 `workspace_header_child_index` 算。
            .track_scroll(&self.session_scroll);
        let lang = self.lang;
        let workspaces: Vec<&Workspace> = match self.workspace_scope.as_deref() {
            Some(scope) => self
                .data
                .workspaces
                .iter()
                .filter(|workspace| workspace.workspace_id == scope)
                .collect(),
            None => self.data.workspaces.iter().collect(),
        };
        if workspaces.is_empty() && !scoped && !workspace_searching {
            session_column = session_column.child(empty_note(theme, tr(lang, "workspaceEmpty")));
        }
        for workspace in workspaces {
            let owned: Vec<&Session> = sessions
                .iter()
                .copied()
                .filter(|session| {
                    session.workspace_id.as_deref() == Some(workspace.workspace_id.as_str())
                })
                .filter(|session| {
                    !workspace_searching || workspace_results.hit(&session.session_id).is_some()
                })
                .collect();
            // 搜索时没有命中的工作区整组收起：分组只是上下文，不该让空标题占满
            // 一屏，也不该让用户误以为该组里还有结果。
            if workspace_searching && owned.is_empty() {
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
            ));
            if workspace_searching {
                for session in owned {
                    session_column = session_column.child(self.session_row(
                        theme,
                        weak.clone(),
                        session,
                        workspace_results.hit(&session.session_id),
                    ));
                }
            } else if !self.group_collapsed(Some(&workspace.workspace_id)) {
                let group_key = workspace.workspace_id.as_str();
                let expanded = self.session_group_expanded(group_key);
                let limit = visible_session_limit(expanded, owned.len());
                let hidden = owned.len() - limit;
                for session in owned.iter().take(limit) {
                    session_column =
                        session_column.child(self.session_row(theme, weak.clone(), session, None));
                }
                if owned.is_empty() {
                    session_column =
                        session_column.child(empty_note(theme, tr(lang, "workspaceNoSessions")));
                }
                if hidden > 0 {
                    session_column = session_column.child(session_more_button(
                        self,
                        theme,
                        weak.clone(),
                        group_key,
                        hidden,
                    ));
                }
            }
        }
        if workspace_searching
            && workspace_results.matched() == 0
            && !self.session_search_state.event_busy
            && self.session_search_state.event_error.is_none()
        {
            session_column =
                session_column.child(empty_note(theme, tr(lang, "guiSessionSearchNoMatch")));
        }
        if !scoped {
            let orphans: Vec<&Session> = sessions
                .iter()
                .copied()
                .filter(|session| session.workspace_id.is_none())
                .filter(|session| {
                    !task_group_searching || task_group_results.hit(&session.session_id).is_some()
                })
                .collect();
            // 「任务」组头始终保留（ADR-254）：搜索框就在它下面，分组里没有命中
            // 时也要让用户看得见并继续改关键词。
            session_column = session_column.child(self.session_group_header(
                cx,
                theme,
                None,
                tr(lang, "taskGroupTitle"),
            ));
            session_column = session_column.child(self.task_group_search_bar(
                theme,
                &task_group_results,
                task_group_searching,
            ));
            if task_group_searching {
                for session in orphans {
                    session_column = session_column.child(self.session_row(
                        theme,
                        weak.clone(),
                        session,
                        task_group_results.hit(&session.session_id),
                    ));
                }
                if task_group_results.matched() == 0
                    && !self.task_group_search_state.event_busy
                    && self.task_group_search_state.event_error.is_none()
                {
                    session_column = session_column
                        .child(empty_note(theme, tr(lang, "guiSessionSearchNoMatch")));
                }
            } else if !self.group_collapsed(None) {
                let expanded = self.session_group_expanded(ORPHAN_GROUP_KEY);
                let limit = visible_session_limit(expanded, orphans.len());
                let hidden = orphans.len() - limit;
                for session in orphans.iter().take(limit) {
                    session_column =
                        session_column.child(self.session_row(theme, weak.clone(), session, None));
                }
                if orphans.is_empty() {
                    session_column =
                        session_column.child(empty_note(theme, tr(lang, "taskGroupEmpty")));
                }
                if hidden > 0 {
                    session_column = session_column.child(session_more_button(
                        self,
                        theme,
                        weak.clone(),
                        ORPHAN_GROUP_KEY,
                        hidden,
                    ));
                }
            }
        }

        // 外层整列（ADR-136）：内容列在里侧滚动，外层保留固定宽与拖拽手柄；
        // 手柄排在正文之后，分隔线由它画在最右一列像素上（与停靠面板、文件列
        // 同形），悬停 / 拖动出指示条与 col-resize 光标。
        v_flex()
            .id("console-sessions")
            .relative()
            .w(px(width))
            .h_full()
            .min_h(px(0.))
            .flex_shrink_0()
            .bg(theme.background)
            .on_drag_move::<SessionPaneDrag>(move |event, window, cx| {
                // 会话列左边缘固定：指针位置减容器左边缘就是新宽度；右侧正文是
                // 同一行的弹性列，随会话列变宽 / 变窄自动让出 / 收回空间。
                let width = clamp_session_pane_width(
                    (event.event.position.x - event.bounds.left()).as_f32(),
                    viewport_width,
                    right_reserved,
                    mins,
                );
                let target = drag_target.clone();
                let _ = target.update(cx, |this, cx| {
                    if this.workbench.session_pane_width != width {
                        this.workbench.session_pane_width = width;
                        cx.notify();
                    }
                });
                window.refresh();
            })
            .child(header)
            .child(session_column)
            .child(
                resize_handle::<SessionPaneDrag, SessionPaneDrag>(
                    "workbench-session-handle",
                    Axis::Horizontal,
                )
                .inside(HandleEdge::Trailing)
                .on_drag(SessionPaneDrag, |drag, _, _, cx| cx.new(|_| drag.clone())),
            )
            .into_any_element()
    }

    /// The merged task panel in the middle column: the searchable turn list on
    /// top and the composer underneath. The session column is the workbench's
    /// own dock column now (ADR-125), not part of the page body.
    pub(crate) fn tasks_page(
        &self,
        cx: &mut Context<Self>,
        page_padding: f32,
        console_width: f32,
    ) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();

        // 「智能体」列窄到放不下标题与元信息并排时，行里的元信息组先收起，
        // 点开行首的展开箭头后在标题下一行显示（ADR-151）。
        let layout = if task_row_inline_meta(console_width, page_padding) {
            TaskRowLayout::Inline
        } else {
            TaskRowLayout::Narrow
        };
        let task_needle = self.task_search.read(cx).value().to_string();
        let task_column = self.task_column(
            theme,
            weak.clone(),
            &task_needle,
            page_padding,
            layout,
            false,
        );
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
        // 合并面板（ADR-121）：任务列表、任务详情与任务日志同在一块里，详情 / 日志
        // 直接展开在对应任务项下方；原第三列取消，面板吃下剩余宽度，下面的 composer
        // 仍贴着面板底边。
        let console_pane = v_flex()
            .id("console-pane")
            .flex_grow(1.)
            .flex_basis(px(0.))
            .min_w(px(0.))
            .h_full()
            .child(task_pane)
            .child(self.composer(cx, theme));

        // 状态栏左侧的智能体按钮独立开关合并后的任务面板（ADR-121/122）；
        // 会话列已改由外壳挂在正文左侧（ADR-125），不再在这里拼列。
        let mut console = h_flex()
            .flex_grow(1.)
            .flex_basis(px(0.))
            .min_h(px(0.))
            .gap_0();
        if self.workbench.console_pane_visible {
            console = console.child(console_pane);
        }
        console.into_any_element()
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
    /// 行尾的会话事件数徽标也已移除（用户要求）：只留标题与日期。
    /// 搜索命中任务或事件日志时，行下临时多一行来源提示（ADR-248）。
    pub(crate) fn session_row(
        &self,
        theme: &Theme,
        weak: WeakEntity<Self>,
        session: &Session,
        search_match: Option<&SessionSearchMatch>,
    ) -> AnyElement {
        let id = session.session_id.clone();
        let selected = self.selected_session.as_deref() == Some(id.as_str());
        let menu_weak = weak.clone();
        let target = weak;
        let lang = self.lang;
        let title = div()
            .flex_1()
            .min_w(px(0.))
            .text_sm()
            .whitespace_nowrap()
            .text_ellipsis()
            .child(session_title(session, lang));
        let line = h_flex()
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
                    .child(date_of_current_year(&session.updated_at)),
            );
        let mut body = v_flex().w_full().min_w(px(0.)).gap_0().child(line);
        if let Some(hit) = search_match {
            let hint = match hit {
                SessionSearchMatch::SessionName => None,
                SessionSearchMatch::Task(label) => {
                    Some(trf(lang, "guiSessionSearchHitTask", &[label.as_str()]))
                }
                SessionSearchMatch::EventLog => {
                    Some(tr(lang, "guiSessionSearchHitEvent").to_string())
                }
            };
            if let Some(hint) = hint {
                body = body.child(
                    div()
                        .w_full()
                        .min_w(px(0.))
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(hint),
                );
            }
        }
        let menu_session_id = Rc::new(id.clone());
        bare_row()
            .id(SharedString::from(format!("session-{id}")))
            .child(body)
            .click(theme, move |_, window, app| {
                let id = id.clone();
                let _ = target.update(app, |this, cx| {
                    this.select_console_session(id, window, cx);
                    cx.notify();
                });
            })
            .context_menu(move |menu, _, _| {
                fill_session_menu(menu, menu_weak.clone(), lang, menu_session_id.clone())
            })
            .into_any_element()
    }
}

/// 分组折行后的「查看更多 (N)」按钮（源 `session-more`）：点开该组全部行。
fn session_more_button(
    shell: &Shell,
    theme: &Theme,
    weak: WeakEntity<Shell>,
    group_key: &str,
    hidden: usize,
) -> AnyElement {
    let target = weak;
    let key_owned = group_key.to_string();
    Button::new(SharedString::from(format!("session-more-{group_key}")))
        .ghost()
        .compact()
        .text_xs()
        .text_color(theme.muted_foreground)
        .label(format!("{} ({hidden})", tr(shell.lang, "sessionShowMore")))
        .on_click(move |_, _, cx| {
            let target = target.clone();
            let key = key_owned.clone();
            let _ = target.update(cx, |this, cx| {
                this.expand_session_group(&key);
                cx.notify();
            });
        })
        .into_any_element()
}

// 源面板顶部还有一枚工作区筛选下拉（ADR-086 照搬过）。用户要求移除（ADR-090）：
// 一个工作区的会话本来就由分组标题分好了，`workspace_scope` 仍然只由「从工作区页
// 点进来」设定，列里不再有第二个入口，也不会出现「下拉说 A、列表按 B 筛」。
