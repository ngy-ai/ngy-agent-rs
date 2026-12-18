//! 会话列的关键词搜索：会话名与任务文本立即筛，事件日志由后台只读查询补充。
//!
//! 事件日志可能很大，放在 UI 线程里查会卡住输入；这里在输入停顿片刻后开只读
//! 连接，按代次丢弃过期结果，并且只查事件日志，会话名 / 任务文本仍在内存里即时
//! 过滤。分组折叠与「查看更多」只在浏览态生效，搜索时所有命中都展开，清空查询
//! 后恢复原来的折叠状态。
//!
//! 两处搜索框各管一个分区（ADR-254）：顶部搜索框属于「工作空间」，只看有
//! workspace_id 的会话；「任务」分组标题下的搜索框只看无工作区的会话。两者的
//! 命中规则、命中优先级与事件日志检索完全一致，只是分区不同。

use std::time::Duration;

use crate::*;

/// 事件日志查询的防抖：输入停下来才扫库，连续打字不会每个字符都发起查询。
pub(crate) const SESSION_SEARCH_DEBOUNCE: Duration = Duration::from_millis(200);

/// 搜索框所属分区（ADR-254）：顶部搜索框筛工作空间分区，「任务」分组里的
/// 搜索框筛无工作区的会话。scoped 模式只会出现工作空间分区。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SessionSearchScope {
    Workspace,
    TaskGroup,
}

impl SessionSearchScope {
    pub(crate) fn matches(self, session: &Session) -> bool {
        match self {
            Self::Workspace => session.workspace_id.is_some(),
            Self::TaskGroup => session.workspace_id.is_none(),
        }
    }
}

/// 一个搜索框的后台状态（工作空间与任务分组各一份，ADR-254）：输入框与订阅挂在
/// `Shell` 上，这里只放后台事件日志检索的跨帧结果与代次。
#[derive(Default)]
pub(crate) struct SessionSearchState {
    pub(crate) event_matches: Vec<String>,
    pub(crate) event_query: String,
    pub(crate) event_busy: bool,
    pub(crate) event_error: Option<String>,
    pub(crate) event_generation: u64,
}

/// 搜索命中来自哪一层：会话标题本身、某轮任务，还是事件日志。
///
/// 任务文本命中时带一个短标签（任务短名，没有就取提示词开头），供行下说明
/// 「为什么这条会话出现了」；事件日志只给来源说明，标题仍保持会话自己的名字。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SessionSearchMatch {
    SessionName,
    Task(String),
    EventLog,
}

/// 一轮搜索的结果：按 session_id 索引的命中类型，加上搜索范围内的会话总数。
#[derive(Default)]
pub(crate) struct SessionSearchResults {
    hits: HashMap<String, SessionSearchMatch>,
    total: usize,
}

impl SessionSearchResults {
    pub(crate) fn build(
        sessions: &[&Session],
        tasks: &[Task],
        event_sessions: &[String],
        keyword: &str,
    ) -> Self {
        let mut results = Self {
            hits: HashMap::new(),
            total: sessions.len(),
        };
        let needle = keyword.trim();
        if needle.is_empty() {
            return results;
        }
        for session in sessions {
            if let Some(hit) = session_search_match(session, tasks, event_sessions, needle) {
                results.hits.insert(session.session_id.clone(), hit);
            }
        }
        results
    }

    /// 只统计属于指定分区的会话（ADR-254）。事件命中集合来自整库查询，包含其它
    /// 分区的 session_id，这里按传入会话逐个过滤，不会把别的分区算进命中或总数。
    pub(crate) fn build_scoped(
        scope: SessionSearchScope,
        sessions: &[&Session],
        tasks: &[Task],
        event_sessions: &[String],
        keyword: &str,
    ) -> Self {
        let scoped: Vec<&Session> = sessions
            .iter()
            .copied()
            .filter(|session| scope.matches(session))
            .collect();
        Self::build(&scoped, tasks, event_sessions, keyword)
    }

    pub(crate) fn hit(&self, session_id: &str) -> Option<&SessionSearchMatch> {
        self.hits.get(session_id)
    }

    pub(crate) fn matched(&self) -> usize {
        self.hits.len()
    }

    pub(crate) fn total(&self) -> usize {
        self.total
    }
}

/// 关键词是否命中一轮任务：沿用任务列表搜索的 ID / 提供商 / 状态 / 提示词 / 模型，
/// 再补任务短名与结果，这样在会话列搜任务 ID、模型名或答案也能找到对应会话。
pub(crate) fn task_matches_session_search(keyword: &str, task: &Task) -> bool {
    keyword_matches(
        keyword,
        &[
            task.task_id.as_str(),
            task.name.as_str(),
            task.query.as_str(),
            task.result.as_str(),
            task.provider.as_str(),
            task.status.as_str(),
            task.model_name.as_deref().unwrap_or(""),
        ],
    )
}

fn task_search_label(task: &Task) -> String {
    let name = task.name.trim();
    if !name.is_empty() {
        return shorten(name, 40);
    }
    let query = task.query.trim();
    if !query.is_empty() {
        return shorten(query, 40);
    }
    task.task_id.clone()
}

/// 一条会话的命中优先级：会话标题 → 最新一轮命中的任务 → 事件日志。
///
/// 任务按创建时间（数据库原文，ADR-014）取最新的一条；事件日志的命中集合来自
/// `dao-rs`，调用方已保证它与当前关键词对应。
pub(crate) fn session_search_match(
    session: &Session,
    tasks: &[Task],
    event_sessions: &[String],
    keyword: &str,
) -> Option<SessionSearchMatch> {
    let needle = keyword.trim();
    if needle.is_empty() {
        return None;
    }
    if keyword_matches(needle, &[session.name.as_str()]) {
        return Some(SessionSearchMatch::SessionName);
    }
    if let Some(task) = tasks
        .iter()
        .filter(|task| task.session_id.as_deref() == Some(session.session_id.as_str()))
        .filter(|task| task_matches_session_search(needle, task))
        .max_by(|left, right| {
            left.created_at
                .cmp(&right.created_at)
                .then_with(|| left.task_id.cmp(&right.task_id))
        })
    {
        return Some(SessionSearchMatch::Task(task_search_label(task)));
    }
    if event_sessions.iter().any(|id| id == &session.session_id) {
        return Some(SessionSearchMatch::EventLog);
    }
    None
}

impl Shell {
    fn event_search_state(&self, scope: SessionSearchScope) -> &SessionSearchState {
        match scope {
            SessionSearchScope::Workspace => &self.session_search_state,
            SessionSearchScope::TaskGroup => &self.task_group_search_state,
        }
    }

    fn event_search_state_mut(&mut self, scope: SessionSearchScope) -> &mut SessionSearchState {
        match scope {
            SessionSearchScope::Workspace => &mut self.session_search_state,
            SessionSearchScope::TaskGroup => &mut self.task_group_search_state,
        }
    }

    fn search_input_for(&self, scope: SessionSearchScope) -> &Entity<InputState> {
        match scope {
            SessionSearchScope::Workspace => &self.session_search,
            SessionSearchScope::TaskGroup => &self.task_group_search,
        }
    }

    pub(crate) fn session_search_needle(&self, cx: &App) -> String {
        self.session_search.read(cx).value().trim().to_string()
    }

    pub(crate) fn session_search_active(&self, cx: &App) -> bool {
        !self.session_search_needle(cx).is_empty()
    }

    pub(crate) fn task_group_search_needle(&self, cx: &App) -> String {
        self.task_group_search.read(cx).value().trim().to_string()
    }

    pub(crate) fn task_group_search_active(&self, cx: &App) -> bool {
        !self.task_group_search_needle(cx).is_empty()
    }

    fn reset_event_search(&mut self, scope: SessionSearchScope, cx: &mut Context<Self>) {
        let state = self.event_search_state_mut(scope);
        state.event_generation = state.event_generation.wrapping_add(1);
        state.event_matches.clear();
        state.event_query.clear();
        state.event_busy = false;
        state.event_error = None;
        cx.notify();
    }

    /// 新建会话 / 工作区后清空对应分区的筛选：刚建出来的那一行不一定命中当前
    /// 关键词，留着筛选会让用户以为会话没创建。`set_value` 不发 `InputEvent::Change`，
    /// 所以这里同时手动重置后台检索状态。
    pub(crate) fn clear_session_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.session_search
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.reset_event_search(SessionSearchScope::Workspace, cx);
    }

    pub(crate) fn clear_task_group_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.task_group_search
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.reset_event_search(SessionSearchScope::TaskGroup, cx);
    }

    pub(crate) fn on_session_search_changed(&mut self, cx: &mut Context<Self>) {
        self.on_search_changed(SessionSearchScope::Workspace, cx);
    }

    pub(crate) fn on_task_group_search_changed(&mut self, cx: &mut Context<Self>) {
        self.on_search_changed(SessionSearchScope::TaskGroup, cx);
    }

    fn on_search_changed(&mut self, scope: SessionSearchScope, cx: &mut Context<Self>) {
        let needle = match scope {
            SessionSearchScope::Workspace => self.session_search_needle(cx),
            SessionSearchScope::TaskGroup => self.task_group_search_needle(cx),
        };
        let generation = {
            let state = self.event_search_state_mut(scope);
            state.event_generation = state.event_generation.wrapping_add(1);
            state.event_matches.clear();
            state.event_query = needle.clone();
            state.event_busy = false;
            state.event_error = None;
            state.event_generation
        };
        if needle.is_empty() {
            cx.notify();
            return;
        }
        let Some(path) = self
            .store
            .as_ref()
            .and_then(|store| store.path().map(Path::to_path_buf))
        else {
            cx.notify();
            return;
        };
        self.event_search_state_mut(scope).event_busy = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(SESSION_SEARCH_DEBOUNCE)
                .await;
            let still_current = this
                .update(cx, |shell, _| {
                    let state = shell.event_search_state(scope);
                    state.event_generation == generation && state.event_query == needle
                })
                .unwrap_or(false);
            if !still_current {
                return;
            }
            let query = needle.clone();
            let matches = cx
                .background_executor()
                .spawn(async move {
                    dao_rs::Store::open_read_only(&path)
                        .and_then(|store| store.sessions_matching_events(&query))
                        .map_err(|error| error.to_string())
                })
                .await;
            if let Some(shell) = this.upgrade() {
                shell.update(cx, |this, cx| {
                    let lang = this.lang;
                    let state = this.event_search_state_mut(scope);
                    if state.event_generation != generation {
                        return;
                    }
                    state.event_busy = false;
                    match matches {
                        Ok(session_ids) => {
                            state.event_matches = session_ids;
                            state.event_error = None;
                        }
                        Err(error) => {
                            state.event_matches.clear();
                            state.event_error =
                                Some(trf(lang, "guiSessionSearchEventError", &[&error]));
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// 一个搜索框与一行状态：输入时显示事件日志扫描进度，结束后显示命中数；
    /// 事件日志查询失败时把错误留在框下，而不是假装没有命中。两处分区的框共用
    /// 这份画法，只换绑定的输入实体与后台状态（ADR-254）。
    fn session_search_bar_for(
        &self,
        input: &Entity<InputState>,
        state: &SessionSearchState,
        theme: &Theme,
        results: &SessionSearchResults,
        searching: bool,
    ) -> AnyElement {
        let lang = self.lang;
        let placeholder = tr(lang, "guiSessionSearchPlaceholder");
        let mut bar = v_flex().w_full().min_w(px(0.)).gap_1().pb_2().child(
            Input::new(input)
                .w_full()
                .cleanable(true)
                .aria_label(placeholder)
                .prefix(
                    Icon::new(gpui_kit::assets::IconName::Search)
                        .size(px(14.))
                        .text_color(theme.muted_foreground),
                ),
        );
        if searching {
            let (status, color) = if state.event_busy {
                (
                    tr(lang, "guiSessionSearchScanning").to_string(),
                    theme.muted_foreground,
                )
            } else if let Some(error) = &state.event_error {
                (error.clone(), theme.red)
            } else {
                (
                    format!(
                        "{} {}/{}",
                        tr(lang, "managerSearchResult"),
                        results.matched(),
                        results.total()
                    ),
                    theme.muted_foreground,
                )
            };
            bar = bar.child(
                div()
                    .w_full()
                    .min_w(px(0.))
                    .text_xs()
                    .text_color(color)
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(status),
            );
        }
        bar.into_any_element()
    }

    /// 「工作空间」分区顶部搜索框。
    pub(crate) fn session_search_bar(
        &self,
        theme: &Theme,
        results: &SessionSearchResults,
        searching: bool,
    ) -> AnyElement {
        let input = self.search_input_for(SessionSearchScope::Workspace);
        let state = self.event_search_state(SessionSearchScope::Workspace);
        self.session_search_bar_for(input, state, theme, results, searching)
    }

    /// 「任务」分组标题下的搜索框（ADR-254）。
    pub(crate) fn task_group_search_bar(
        &self,
        theme: &Theme,
        results: &SessionSearchResults,
        searching: bool,
    ) -> AnyElement {
        let input = self.search_input_for(SessionSearchScope::TaskGroup);
        let state = self.event_search_state(SessionSearchScope::TaskGroup);
        self.session_search_bar_for(input, state, theme, results, searching)
    }
}
