//! The window: its state, the navigation that moves between pages, and the one
//! `Render` impl.
//!
//! `Shell` holds every loaded row and every draft a form is editing — the
//! source kept that in a process-wide `state` module, and a window has exactly
//! one of these, so it is a struct instead of a global.

pub(crate) mod chrome;
pub(crate) mod construct;

use crate::*;

/// The session pane's two sort keys, newest first either way (`sessionSort`
/// / `sessionSortCreated` / `sessionSortUpdated`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum SessionSort {
    #[default]
    Updated,
    Created,
}

/// Which of the detail panel's three views is showing. 深度思考 is only
/// offered when the event carries one — opening onto an empty panel is what
/// the source avoids (`buildReasoningView` returning `None` hides the tab).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EventTab {
    Reasoning,
    Friendly,
    Raw,
}

impl Default for EventTab {
    fn default() -> Self {
        Self::Friendly
    }
}

pub(crate) struct Shell {
    pub(crate) page: Page,
    pub(crate) data: OverviewData,
    /// Kept open for the whole run: the console reads one task's log when it is
    /// selected, and reopening the database per click would re-run the file
    /// resolution and the SQLite handshake for every row.
    pub(crate) store: Option<dao_rs::Store>,
    pub(crate) error: Option<String>,
    /// Where the two policy files are resolved from: the database's folder, i.e. the
    /// source's `ROOT_DIR`. Both stores honour their own environment override, so the
    /// path is resolved again on every write instead of being remembered as a string.
    pub(crate) policy_root: PathBuf,
    /// The last refusal on the whitelist page.
    pub(crate) permission_write_error: Option<String>,
    /// 白名单的写表单（ADR-077）：表单开着、正在编辑哪一对、两个字段、以及待确认删除的
    /// 那一对。`permission_editing` 存的是 `(tool, target)` 而不是 id——这个文件没有
    /// id，这一对就是身份（`policy_rs::permission::update` 按它找行）。
    ///
    /// 表单与删除确认都是窗口级模态层（ADR-075 的形状），`render` 按这两个标志决定
    /// 挂不挂 `permission_modal` / `permission_delete_modal`。
    pub(crate) permission_form_open: bool,
    pub(crate) permission_editing: Option<(String, String)>,
    pub(crate) permission_tool_input: Entity<InputState>,
    /// 目标是**原文**：它可以是一段多行代码，所以它是 `TextareaState`，而按钮那段
    /// 单行输入框会把换行吃掉。
    pub(crate) permission_target_input: Entity<TextareaState>,
    pub(crate) permission_delete_pending: Option<(String, String)>,
    /// The whitelist's search box, its tool filter and its page. The three belong to
    /// one another because the source resets the page whenever either of the others
    /// changes: page 2 of the old list means nothing in the new one.
    pub(crate) permission_search: Entity<InputState>,
    /// Load-bearing like the memories page's: dropping it stops the repaint a
    /// keystroke needs, and the list would lag one character behind.
    pub(crate) _permission_search_subscription: Subscription,
    /// `None` is the source's empty option — every tool.
    pub(crate) permission_tool: Option<String>,
    /// 1-based, like `page` in the .jsx, and *not* clamped here: the list can shrink
    /// under it (a removal, a refresh), and the source clamps only for display. The
    /// unclamped value is what makes clearing a filter land back where it was.
    pub(crate) permission_page: usize,
    /// The blacklist form: the tool matcher, the argument rows, and the reason. Every
    /// row is an input entity, which is why adding one needs a window.
    ///
    /// 表单与删除确认都是**窗口级模态层**（ADR-075）：`render` 按这两个标志决定
    /// 要不要挂 `deny_modal` / `deny_delete_modal`。
    pub(crate) deny_form_open: bool,
    /// 正在编辑的规则 id，`None` 是新建。`policy_rs::deny::add` 本来就是「同 id
    /// 替换」，所以编辑不需要第二条写路径，只需要把 id 带上（ADR-075）。
    pub(crate) deny_editing: Option<String>,
    pub(crate) deny_tool_input: Entity<InputState>,
    /// The tool box's keystrokes repaint the page: the argument pickers and the tool
    /// picker both read its value, and a name typed in regex mode still selects a
    /// schema (`deny_parameter_names`).
    pub(crate) _deny_tool_input_subscription: Subscription,
    pub(crate) deny_tool_match: String,
    pub(crate) deny_reason_input: Entity<InputState>,
    pub(crate) deny_args: Vec<DenyArgRow>,
    pub(crate) deny_write_error: Option<String>,
    /// 待确认删除的规则：`(id, 工具匹配器的显示文字)`。
    ///
    /// 删除走模态层而不是行内两击（ADR-075），与 `provider_delete_pending` 同形：
    /// 同一行里「编辑 / 确认」只差一圈红边框，用户点错的那次在截图中发生过；
    /// 存下文字是为了让问句指着用户点的那一行，即使文件被别的进程改过。
    pub(crate) deny_delete_pending: Option<(String, String)>,
    /// The agent editor: one form for both modes, `agent_editing` deciding which
    /// route it calls. `agent_all_tools` is a third state on purpose — `tool_names:
    /// null` means "every registered tool", and an empty allow list means the
    /// opposite, so a checkbox cannot carry it.
    pub(crate) agent_form_open: bool,
    pub(crate) agent_editing: Option<String>,
    pub(crate) agent_name_input: Entity<InputState>,
    pub(crate) agent_icon_input: Entity<InputState>,
    pub(crate) agent_description_input: Entity<InputState>,
    pub(crate) agent_prompt_input: Entity<TextareaState>,
    pub(crate) agent_all_tools: bool,
    pub(crate) agent_tools: Vec<String>,
    pub(crate) agent_skills: Vec<String>,
    /// MCP 勾选：集市里的行按 `mcp_id`，集市已删的孤儿按 `legacy::<name>`；
    /// 提交时 `resolve_mcp_servers` 把它们还原成列里那张快照。
    pub(crate) agent_mcp_selection: Vec<String>,
    pub(crate) agent_mcp_legacy: Vec<dao_rs::LegacyMcp>,
    pub(crate) agent_write_error: Option<String>,
    /// The agent whose 删除 button was clicked once.
    pub(crate) confirm_agent_delete: Option<String>,
    /// 工作区页。一个工作区是两个字段：名称与根路径。表单与移除确认都是**窗口级
    /// 模态层**（ADR-082，形状同 ADR-079）：`render` 按这两个标志决定挂不挂
    /// `workspace_modal` / `workspace_delete_modal`，遮罩点一下就收。
    ///
    /// `workspace_editing` 存的是被编辑的 `workspace_id`，`None` 是新建；表单开着时
    /// 它决定标题、按钮文案与调用哪条写路径。
    pub(crate) workspace_form_open: bool,
    pub(crate) workspace_editing: Option<String>,
    pub(crate) workspace_name_input: Entity<InputState>,
    pub(crate) workspace_root_input: Entity<InputState>,
    pub(crate) workspace_write_error: Option<String>,
    /// 待确认删除的工作区：`(workspace_id, name)`。
    ///
    /// 移除走**模态层**而不是行内两击（ADR-070/075/077/079 的同一个理由）：源面板用
    /// `window.confirm(`${workspaceDeleteConfirm} (${name})`)` 问一句带名字的话；名字
    /// 存下来是为了让问句指着用户点的那一行，列表刷新后 id 可能已经不在了，
    /// `None` 就是「没有确认层」。
    pub(crate) workspace_delete_pending: Option<(String, String)>,
    /// 提供商页：一张表单两种模式（新建 / 编辑同一行），`provider_editing` 决定走哪个
    /// 方法。`provider_protocol` 是 chip 行的当前值，`provider_key_length` 只在编辑时
    /// 有值——密钥本身不读出来，表单只报「已配置（N 字符）」。
    ///
    /// 表单是**窗口级模态层**（ADR-068）：`render` 按这个标志决定要不要挂
    /// `provider_modal`，所以它同时是「表单开着」与「遮罩画着」两件事。遮罩可点、
    /// 点掉即收起（ADR-091），走 `cancel_provider_form`——与表单里的取消按钮同一条路。
    pub(crate) provider_form_open: bool,
    pub(crate) provider_editing: Option<String>,
    pub(crate) provider_protocol: String,
    /// 编辑时把密钥清成空串。留空输入框是「不改」，只有这个开关能表达「清掉」。
    pub(crate) provider_clear_key: bool,
    pub(crate) provider_key_length: Option<i64>,
    pub(crate) provider_write_error: Option<String>,
    /// 待确认删除的提供商：`(provider_id, name)`。
    ///
    /// 删除走**模态层**而不是行内两击（ADR-070）：源面板用 `window.confirm` 问一句
    /// 带名字的话，行内按钮变红只改了自己的边框——同一行里「编辑 / 确认」并排时，
    /// 用户以为自己在点编辑的情况在截图里就发生过。名字存下来是为了把对话框写成
    /// 「确认删除该 Provider？ (名字)」，与源那句一字不差；列表刷新后这个 id 可能
    /// 已经不在了，`None` 就是「没有对话框」。
    pub(crate) provider_delete_pending: Option<(String, String)>,
    /// 模型页。提供商是 chip 选择（一行必须挂在某个端点上），三个开关是布尔，
    /// 两个上限是文本输入。
    ///
    /// 表单是**窗口级模态层**（ADR-079）：`render` 按这个标志决定要不要挂
    /// `model_modal`，所以它同时是「表单开着」与「遮罩画着」两件事。
    pub(crate) model_form_open: bool,
    pub(crate) model_editing: Option<String>,
    pub(crate) model_provider_choice: Option<String>,
    pub(crate) model_tools: bool,
    pub(crate) model_image: bool,
    pub(crate) model_thinking: bool,
    pub(crate) model_write_error: Option<String>,
    /// 待确认删除的模型：`(model_id, name)`。
    ///
    /// 移除走**模态层**而不是行内两击（ADR-079），与 `provider_delete_pending` 同形：
    /// 同一行里「编辑 / 移除」并排，两击确认只差一圈红边框（ADR-070/075/077 的同一个
    /// 理由）。名字存下来是为了把问句写成「确认删除该模型？ (名字)」；列表刷新后这个
    /// id 可能已经不在了，`None` 就是「没有确认层」。
    pub(crate) model_delete_pending: Option<(String, String)>,
    /// MCP 页。transport 是三个 chip，其余是输入框。
    ///
    /// 表单与移除确认都是**窗口级模态层**，遮罩可以点（与模型页 ADR-079 同一形状，
    /// 用户指定）：`render` 按这两个标志决定挂不挂 `mcp_modal` / `mcp_delete_modal`。
    pub(crate) mcp_form_open: bool,
    pub(crate) mcp_editing: Option<String>,
    pub(crate) mcp_transport: String,
    pub(crate) mcp_write_error: Option<String>,
    /// 待确认删除的 MCP：`(mcp_id, name)`，与 `model_delete_pending` 同形。
    pub(crate) mcp_delete_pending: Option<(String, String)>,
    /// 三张表各自的滚动条：几十行就会超过窗口。
    pub(crate) providers_scroll: ScrollHandle,
    pub(crate) models_scroll: ScrollHandle,
    pub(crate) mcp_scroll: ScrollHandle,
    /// 三张表各自的搜索框。源面板每页一个 `ManagerSearch`，都是「一个输入框 + 清除 +
    /// 匹配数」，没有范围下拉——所以这里也没有 chip，只有输入框。
    /// 两个例外都是 GUI 端补的：提供商页的 `provider_scope`（见 `ProviderScope`）、
    /// 模型页的四档属性过滤（见 `ModelFlagFilter`），输入框本身仍是同一个
    /// `ManagerSearch`。
    pub(crate) provider_search: Entity<InputState>,
    pub(crate) provider_scope: ProviderScope,
    /// 提供商表的页码，1 起。表是 GUI 端补的分页（ADR-068）：关键词或范围一变就回
    /// 第一页，删掉最后一行只夹回边界、不改写这里——显示用的页由 `provider_view` 夹。
    pub(crate) provider_page: usize,
    pub(crate) model_search: Entity<InputState>,
    /// 模型页的属性过滤：Provider 选当前端点之一（`None` = 全部），三个布尔列
    /// 各自三态。与关键词框同形状：都在手头的数据上筛，不落库。
    pub(crate) model_filter_provider: Option<String>,
    pub(crate) model_filter_tools: ModelFlagFilter,
    pub(crate) model_filter_image: ModelFlagFilter,
    pub(crate) model_filter_thinking: ModelFlagFilter,
    pub(crate) mcp_search: Entity<InputState>,
    /// MCP 页搜索框**前边**的两枚下拉（用户指定）：传输方式三档加「全部」，搜索范围
    /// 四档（全部 / 名称 / 命令或 URL / 描述）。与提供商页、模型页的过滤同一性质：
    /// 都在手头的数据上筛，不落库。
    pub(crate) mcp_filter_transport: Option<String>,
    pub(crate) mcp_search_scope: McpSearchScope,
    /// 连接测试的进行时状态，形状见 `types.rs::McpProbeState`。`render` 按它挂着
    /// `mcp_probe_modal`，与表单、确认层互斥（开始一次测试会收起另外两层）。
    pub(crate) mcp_probe: Option<McpProbeState>,
    /// 开始新一轮测试时递增的计数。后台线程按它回填：层关了再开、同一行连测两轮，
    /// 迟到的旧答案都不会写进新问题。
    pub(crate) mcp_probe_epoch: u64,
    pub(crate) _provider_search_subscription: Subscription,
    pub(crate) _model_search_subscription: Subscription,
    pub(crate) _mcp_search_subscription: Subscription,
    /// 智能体页与工作区页的搜索框。源里同样是 `ManagerSearch`，但这两页的桩不在
    /// fixture 里，而在 `agentDisplayName` 里——见 ADR-045。
    pub(crate) agent_search: Entity<InputState>,
    pub(crate) workspace_search: Entity<InputState>,
    pub(crate) _agent_search_subscription: Subscription,
    pub(crate) _workspace_search_subscription: Subscription,
    /// 工具页的搜索框，以及源页面标题栏上那个「切换描述语言」开关。开关只改
    /// **显示**哪种语言，不改搜索——两种语言始终都能被搜到（`ToolManager.jsx`
    /// 在这个 useMemo 上方把这条写死了）。
    pub(crate) tool_search: Entity<InputState>,
    pub(crate) _tool_search_subscription: Subscription,
    pub(crate) show_english: bool,
    /// 哪一条工具的详情是展开的（按名字，不按行对象：目录是常量，名字才是键）。
    /// 源的详情是模态框并记 `detailName`，本端在行下方就地展开，理由见 ADR-048。
    pub(crate) tool_detail: Option<String>,
    pub(crate) llm_form_inputs: LlmFormInputs,
    pub(crate) agents_scroll: ScrollHandle,
    /// Where the overview was scrolled to. The page is taller than the window
    /// (four workspace cards, then the session list), so it scrolls instead of
    /// being clipped at the last panel.
    pub(crate) overview_scroll: ScrollHandle,
    /// The console's selection: a session, then one of its tasks, then that
    /// task's log. `events` is loaded on selection rather than up front — 7,681
    /// rows is 2 MB of metadata for a page that shows one task at a time.
    pub(crate) selected_session: Option<String>,
    pub(crate) selected_task: Option<String>,
    pub(crate) events: Vec<EventMeta>,
    pub(crate) tasks_scroll: ScrollHandle,
    pub(crate) events_scroll: ScrollHandle,
    /// Set when the console was opened from a workspace: the session column then
    /// shows only that folder's conversations (`openWorkspaceConsole` in
    /// `App.jsx` does the same with `workspaceScopeId`).
    pub(crate) workspace_scope: Option<String>,
    /// The task list's search box, and the page it reads. The two belong together:
    /// a keystroke is a new question, so it starts at page one — the same reset the
    /// source does in its `changeSearch` effect.
    pub(crate) task_search: Entity<InputState>,
    pub(crate) _task_search_subscription: Subscription,
    pub(crate) task_page: usize,
    /// Which event's detail is expanded, and the payload read for it. Read on
    /// click, not on load: a whole task log can be megabytes of `data`, and the
    /// console shows one event at a time. `event_json` is the same payload
    /// parsed, for the friendly view; a payload that is not JSON stays `None`
    /// there and shows verbatim in the raw tab.
    pub(crate) open_event: Option<String>,
    pub(crate) event_data: Option<String>,
    pub(crate) event_json: Option<serde_json::Value>,
    /// 原始文本页签的只读 JSON 编辑器。`EditorState::new` 要窗口，所以点页签时建、
    /// 存在这里跨帧复用（折叠/滚动/选中不随重绘丢掉）；收起或换事件时清空。
    pub(crate) event_raw_editor: Option<Entity<EditorState>>,
    /// The detail tab in force (`EventDetail.jsx`'s three views): 深度思考 only
    /// exists when the turn carries one, 友好展示 and 原始文本 always do.
    pub(crate) event_tab: EventTab,
    /// 全屏查看 is the overlay form of the same detail (ADR-084's shape):
    /// `render` hangs the overlay when this is set.
    pub(crate) event_fullscreen: bool,
    /// The session pane's sort (`sessionSortKey` in `SessionTabs.jsx`): newest
    /// first either way, only the field differs. Component memory in the source;
    /// shell memory here, for the same reason every other view state is.
    pub(crate) session_sort: SessionSort,
    /// The workspace groups whose rows are folded behind their header, plus the
    /// 任务 group's own switch (`collapsedWorkspaces` in the source — memory
    /// there, memory here).
    pub(crate) collapsed_workspaces: Vec<String>,
    pub(crate) collapsed_orphans: bool,
    /// The one-line outcome under the turn list: a copy, a fork, a refusal —
    /// the console's answers that are neither an edit nor an error.
    pub(crate) task_notice: Option<String>,
    /// The turn whose 删除 was clicked once. Deleting is not undoable and the
    /// events go with it, so the second click is the confirmation — the same
    /// window-level modal every other page deletes through.
    pub(crate) task_delete_pending: Option<(String, String)>,
    /// The context reading the composer's meter shows, cached rather than
    /// queried per frame: the read walks five tasks' events, and render runs
    /// on every notify. `refresh_context_usage` re-reads it at the points
    /// that can change the answer.
    pub(crate) context_usage: Option<dao_rs::ContextUsage>,
    /// The composer under the task list: the query being typed, the model, agent
    /// and confirmation mode it would run with, and the turn an edit filled it
    /// from (`Some(task_id)` puts it in "编辑任务" mode). `composer_error` is the
    /// send button's outcome: a launch refusal, a task failure, or why an edited
    /// turn cannot be replaced here (ADR-100 supersedes ADR-041 for sending: the
    /// window now runs the turn through `agent-rs`).
    pub(crate) composer_query: Entity<TextareaState>,
    pub(crate) composer_model: Option<String>,
    pub(crate) composer_agent: Option<String>,
    pub(crate) composer_permission: Option<String>,
    pub(crate) composer_editing: Option<String>,
    pub(crate) composer_error: Option<String>,
    /// 任务窗口的后台执行与运行中定时刷新（ADR-100）：见 `pages/tasks/runtime.rs`。
    pub(crate) task_runtime: TaskRuntimeState,
    /// The skills picked from the composer's 技能 button (the source's
    /// `pickedSkills`): only a count for the badge and a dedupe set — the pick
    /// itself appends a 「使用技能 …」 line to the query, which is what the model
    /// actually sees.
    pub(crate) composer_skills: Vec<String>,
    /// The memory page's open note. The list shows the one-line index; the body is
    /// the note, so expanding is how the page shows what the source's edit dialog
    /// showed.
    pub(crate) open_memory: Option<String>,
    pub(crate) memories_scroll: ScrollHandle,
    /// The memory search box. A state entity rather than a string, because the input
    /// handling (IME included) belongs to `InputState`; the page only reads the value
    /// back on every paint. Kept on the shell for the same reason as `tools_tab`: the
    /// page is rebuilt on each notify, and a local would lose the text.
    pub(crate) memory_search: Entity<InputState>,
    /// The `_` is load-bearing: dropping the subscription stops the repaint that a
    /// keystroke needs, which would make the list lag one character behind.
    pub(crate) _memory_search_subscription: Subscription,
    pub(crate) memory_scope: MemoryScope,
    /// The three switches beside the list, as the page's forms hold them: two booleans
    /// and one text field. The text is text because the input owns the characters; the
    /// conversion to the integer the route wants happens in `save_memory_config`.
    pub(crate) memory_chars_input: Entity<InputState>,
    pub(crate) memory_enabled: bool,
    pub(crate) memory_auto_extract: bool,
    pub(crate) memory_config_error: Option<String>,
    /// The note form. One form for both modes, like the schedule editor: `None` in
    /// `memory_editing` creates, `Some(id)` patches that row.
    ///
    /// 表单是**窗口级模态层**（ADR-084）：`render` 按这个标志决定挂不挂
    /// `memories_modal`，所以它同时是「表单开着」与「遮罩画着」两件事。
    pub(crate) memory_form_open: bool,
    pub(crate) memory_editing: Option<String>,
    pub(crate) memory_name_input: Entity<InputState>,
    pub(crate) memory_description_input: Entity<InputState>,
    pub(crate) memory_body_input: Entity<TextareaState>,
    /// The kind chip row's selection. A `String` rather than an enum: the column is
    /// plain text and the four values are the tool's vocabulary, not this page's.
    pub(crate) memory_kind: String,
    pub(crate) memory_write_error: Option<String>,
    /// 待确认删除的记忆：`(memory_id, name)`（ADR-084）。
    ///
    /// 移除走**模态层**而不是行内两击，与提供商 ADR-071 / 工作区 ADR-083 同一形状：
    /// 名字存下来是为了让问句指着用户点的那一行，列表刷新后这个 id 可能已经不在了，
    /// `None` 就是「没有确认层」。
    pub(crate) memory_delete_pending: Option<(String, String)>,
    /// The ids ticked for a bulk delete, in the order they were ticked.
    ///
    /// Deliberately *not* intersected with the search: ticking three notes and then
    /// narrowing the box to one of them must not silently drop the other two, and
    /// widening it again must not resurrect anything. The toolbar says how many of
    /// the ticks the current filter hides, which is the cost of that choice.
    pub(crate) memory_selected: Vec<String>,
    /// 批量删除的确认层开着（ADR-084）。与 `memory_delete_pending` 互斥——两者是
    /// 同一层里两个不同的问句，同时开着就没有哪个「确认」知道自己在确认哪一份列表。
    pub(crate) confirm_memory_batch: bool,
    /// 「记忆设置」的模态层（ADR-084）。三个开关原本画在页面顶端，现在挂在标题行
    /// 右端那枚按钮后面：`render` 按这个标志决定挂不挂 `memories_config_modal`。
    pub(crate) memory_config_open: bool,
    /// The last bulk outcome. A sentence rather than an error: deleting three of the
    /// five ids asked for is a success, and the page should still say which happened.
    pub(crate) memory_notice: Option<String>,
    /// The skills roots as the write form is editing them. A copy rather than a
    /// reference into `data`: a save that fails must leave the form holding what the
    /// operator typed, and a save that succeeds replaces this with what the store
    /// read back.
    pub(crate) skill_roots_draft: Vec<dao_rs::SkillRoot>,
    pub(crate) skill_root_input: Entity<InputState>,
    pub(crate) skill_roots_error: Option<String>,
    /// The import box: a local folder copied into the default root. The source page's
    /// dialog offers a folder picker, a ZIP and a GitHub URL — none of which a desktop
    /// window can hand to a browser, and the route behind them takes a path anyway.
    pub(crate) skill_import_input: Entity<InputState>,
    pub(crate) skill_import_error: Option<String>,
    /// Deleting a skill removes folders from disk, so the first click arms and the
    /// second removes. Armed by **root and name**, not by row: the same folder name
    /// can exist under two roots, and a rescan between the clicks renumbers the rows.
    pub(crate) confirm_skill_delete: Option<(String, String)>,
    pub(crate) skill_delete_error: Option<String>,
    /// The skills page's search box and scope, the same arrangement as the memories
    /// one: the input state owns the text, the shell only remembers which scope reads
    /// it, and dropping the subscription would make the list lag one keystroke.
    pub(crate) skill_search: Entity<InputState>,
    pub(crate) _skill_search_subscription: Subscription,
    pub(crate) skill_scope: SkillScope,
    /// The scheduled-task page's selection, and the history read for it. Loaded on
    /// click rather than up front: the page shows one schedule's history at a time.
    pub(crate) selected_schedule: Option<String>,
    pub(crate) schedule_runs: Vec<ScheduleRun>,
    /// Which of the three views the scheduled-task page shows. On the shell for the
    /// same reason `tools_tab` is: the page is rebuilt on each notify.
    pub(crate) schedule_tab: ScheduleTab,
    pub(crate) schedules_scroll: ScrollHandle,
    /// The skills page is a list of roots, each with its own table; it scrolls for
    /// the same reason the others do — four roots and 28 folders outrun the window.
    pub(crate) skills_scroll: ScrollHandle,
    /// The two policy pages: one scroll each, because both lists are longer than
    /// the window once the file has a few dozen entries.
    pub(crate) permissions_scroll: ScrollHandle,
    pub(crate) denylist_scroll: ScrollHandle,
    /// Five cards of prose plus their facts: taller than the window at the default
    /// size, so the config page scrolls like the rest.
    pub(crate) config_scroll: ScrollHandle,
    /// Which tab the tools page is on. Kept on the shell rather than inside the page
    /// because the page is rebuilt on every notify, and a local would reset the tab
    /// the moment the window resized.
    pub(crate) tools_tab: ToolsTab,
    pub(crate) tools_scroll: ScrollHandle,
    /// Where the launch-time backup went, shown on the schedules page so it can be
    /// found later. Writing is not conditional on it (ADR-069).
    pub(crate) backup_path: Option<String>,
    /// Why the backup failed. The window still opens read-write — there is no
    /// read-only mode to fall back to — but it says so in red instead of staying
    /// silent about a safety net that did not deploy.
    pub(crate) write_error: Option<String>,
    /// The schedule form: whether it is open, which row it edits (`None` = new), its
    /// four fields, and the last rejection. The fields live on the shell for the same
    /// reason the memory search does — the page is rebuilt on every notify, and locals
    /// would lose the text.
    pub(crate) schedule_form_open: bool,
    /// `Some(id)` when the open form edits that row instead of creating one. The four
    /// fields are the only thing the two modes share, so the checker is the only thing
    /// that differs: create builds a draft from nothing, edit patches a stored row.
    pub(crate) schedule_editing: Option<String>,
    pub(crate) schedule_name_input: Entity<InputState>,
    pub(crate) schedule_cron_input: Entity<InputState>,
    pub(crate) schedule_prompt_input: Entity<TextareaState>,
    pub(crate) schedule_agent_input: Entity<InputState>,
    pub(crate) schedule_write_error: Option<String>,
    /// The editor's three optional bindings, held as ids. `None` means "follow the
    /// default" in all three: no model override, no workspace, and the global
    /// confirmation mode. They live beside the text fields because the form is one
    /// object — a half-restored form would be worse than a stale one.
    pub(crate) schedule_model_choice: Option<String>,
    pub(crate) schedule_workspace_choice: Option<String>,
    /// `Some("ask")` / `Some("auto_approve")` / `Some("deny_all")` pins this
    /// schedule's runs; `None` follows the global setting.
    pub(crate) schedule_permission_choice: Option<String>,
    /// Whether it fires more than once.
    pub(crate) schedule_recurring: bool,
    /// 待确认删除的定时任务 id；`None` 就是「没有确认层」。
    pub(crate) schedule_delete_pending: Option<String>,
    /// The config page's three numeric fields. They live on the shell for the reason
    /// every other form does: the page is rebuilt on each notify, so a local would be
    /// erased on the first keystroke. Their initial text is what the loaders answered,
    /// not a constant — the page's job is to show the value in force and let it be
    /// edited, so starting from anything else would be a second source of truth.
    pub(crate) config_max_steps_input: Entity<InputState>,
    pub(crate) config_agents_md_bytes_input: Entity<InputState>,
    pub(crate) config_retention_days_input: Entity<InputState>,
    /// The three choices that are not text: which model translates reasoning (or
    /// none), which permission mode is global, and whether AGENTS.md is read. The
    /// source's forms use a select and a pair of radios for these; the window uses
    /// chips, the same control the schedule editor uses, so one page does not have
    /// two ways to pick a value from five.
    pub(crate) config_translation_choice: Option<String>,
    pub(crate) config_permission_choice: Option<String>,
    pub(crate) config_agents_md_enabled: bool,
    /// Which panel's last save failed, and why. Per panel because the five are five
    /// independent `settings` rows: a refusal on the step cap says nothing about the
    /// retention window, and a message under the wrong card would look like the other
    /// write had failed.
    pub(crate) config_write_error: Option<(ConfigSection, String)>,
    /// 外观选择（ADR-051）。`System` 时窗口外观一变就重装主题；手动选过之后本次运行
    /// 不再跟随。默认 `System`，因为浅色只是 `gpui_component::init` 的默认，不是这个
    /// 应用对一套深色桌面的回答。
    pub(crate) theme_choice: ThemeChoice,
    /// 界面语言（ADR-061）。六档之一，侧栏脚下点一下就换；首帧就按它建，不留一帧
    /// 中文再翻成英文的闪动。
    pub(crate) lang: Lang,
    /// 系统外观的订阅。只有「跟随系统」用得上，但不能不收：丢掉它，窗口这一辈子停在
    /// 启动时那一套，而那条路径没有编译错误也没有测试会红。
    pub(crate) _appearance_subscription: Subscription,
    /// 窗口比 1280 窄（ADR-055）。表格按 977 设计，而窄窗里「侧栏 + 977 + 留白」放
    /// 不下，所以侧栏让位：offcanvas 收起，页面拿回那 255。这个标志只在尺寸事件里改，
    /// `render` 里读——它决定的是结构，不是样式。
    pub(crate) narrow: bool,
    /// 窄窗下侧栏是否被用户临时拉开。宽窗里没有意义（永远展开）。
    pub(crate) sidebar_open: bool,
    /// 尺寸订阅。拖窗口不会重跑 `render`，没有它这个标志会永远停在启动时那一档。
    pub(crate) _bounds_subscription: Subscription,
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // 颜色先取出来（`Hsla` 是 Copy）：下面 `sidebar` / `body` 要 `cx` 的可变借用，
        // 与 `cx.theme()` 借出的那一个不能同时活着。
        let background = cx.theme().background;
        let foreground = cx.theme().foreground;
        // 这一层不是窗口根：真正的窗口根是 gpui-kit `Root`（gpui-base）包在外面的
        // `div().size_full()`，`stretch_auto_size_to_fill` 只够得到那个根，够不到
        // 这里。这一层留空（auto）会退化成「按内容」高度，下面 `h_flex().size_full()`
        // 的 `height: 100%` 就没有确定的父尺寸可解析，整棵树的 `flex_1` / `h_full`
        // 链条全部失效（任务台的 composer 就是这么被推出窗外的）。所以直接注入视口
        // 像素尺寸，给这层一个确定的高度；窗口尺寸一变 `render` 会重跑（见
        // `follow_window_width`），像素尺寸跟着视口一起更新。
        let viewport = window.viewport_size();
        let mut frame = div()
            .relative()
            .w(viewport.width)
            .h(viewport.height)
            .bg(background)
            .text_color(foreground)
            .child(
                h_flex()
                    .size_full()
                    .items_stretch()
                    .child(self.sidebar(cx))
                    .child(self.body(cx)),
            );
        // 模态层挂在窗口**根**上（ADR-068）：页面自己的 `overflow` 容器会把
        // `absolute` 的子元素裁在自己那一块里，只有这一层是整扇窗。
        if self.provider_form_open {
            frame = frame.child(self.provider_modal(cx));
        }
        // 删除确认也是模态层，且挂在表单之后：两个都开时它在上层。
        if self.provider_delete_pending.is_some() {
            frame = frame.child(self.provider_delete_modal(cx));
        }
        // 黑名单的同一对层（ADR-075）：表单开着就不该有删除确认，所以两者互斥，
        // 顺序只是与上面保持一致。遮罩可以点，卡片自己 `occlude`（ADR-091 同一形状）。
        if self.deny_form_open {
            frame = frame.child(self.deny_modal(cx));
        }
        if self.deny_delete_pending.is_some() {
            frame = frame.child(self.deny_delete_modal(cx));
        }
        // 白名单的同一对层（ADR-077）。顺序与上面一致：表单在下、确认在上，两者互斥；
        // 遮罩可以点，卡片自己 `occlude`（ADR-091 同一形状）。
        if self.permission_form_open {
            frame = frame.child(self.permission_modal(cx));
        }
        if self.permission_delete_pending.is_some() {
            frame = frame.child(self.permission_delete_modal(cx));
        }
        // 模型页的同一对层（ADR-079）。顺序与上面一致：表单在下、确认在上，两者互斥。
        // 这两层的遮罩可以点：点卡片以外的地方即收起（用户指定），卡片自己 `occlude`。
        if self.model_form_open {
            frame = frame.child(self.model_modal(cx));
        }
        if self.model_delete_pending.is_some() {
            frame = frame.child(self.model_delete_modal(cx));
        }
        // MCP 页的同一对层（用户指定模态交互）：表单在下、确认在上，两者互斥；
        // 遮罩可以点，卡片自己 `occlude`。连接测试的结果层画在最上面。
        if self.mcp_form_open {
            frame = frame.child(self.mcp_modal(cx));
        }
        if self.mcp_delete_pending.is_some() {
            frame = frame.child(self.mcp_delete_modal(cx));
        }
        if self.mcp_probe.is_some() {
            frame = frame.child(self.mcp_probe_modal(cx));
        }
        // 工作区页的同一对层（ADR-082）：表单在下、确认在上，两者互斥；遮罩可以点，
        // 卡片自己 `occlude`（与模型页 ADR-079 同一形状）。
        if self.workspace_form_open {
            frame = frame.child(self.workspace_modal(cx));
        }
        if self.workspace_delete_pending.is_some() {
            frame = frame.child(self.workspace_delete_modal(cx));
        }
        // 记忆页的三层（ADR-084）：表单、移除确认、记忆设置。遮罩都可以点，卡片自己
        // `occlude`；三者互斥（开一个会收起另外两个），顺序只是与上面保持一致。
        if self.memory_form_open {
            frame = frame.child(self.memories_modal(cx));
        }
        if self.memory_delete_pending.is_some() || self.confirm_memory_batch {
            frame = frame.child(self.memories_delete_modal(cx));
        }
        if self.memory_config_open {
            frame = frame.child(self.memories_config_modal(cx));
        }
        // 任务台的两层：删除确认、事件明细的全屏查看。遮罩都可以点，卡片自己
        // `occlude`；删除确认在上（全屏开着时先处理确认层）。
        if self.task_delete_pending.is_some() {
            frame = frame.child(self.task_delete_modal(cx));
        }
        if self.event_fullscreen {
            frame = frame.child(self.event_fullscreen_modal(cx));
        }
        // 定时任务页的两层：表单与删除确认，遮罩都可以点，卡片自己 `occlude`；
        // 表单在下、确认在上，两者互斥。
        if self.schedule_form_open {
            frame = frame.child(self.schedule_modal(cx));
        }
        if self.schedule_delete_pending.is_some() {
            frame = frame.child(self.schedule_delete_modal(cx));
        }
        frame
    }
}

impl Shell {
    pub(crate) fn session_tasks(&self) -> Vec<&Task> {
        let Some(session_id) = self.selected_session.as_deref() else {
            return Vec::new();
        };
        self.data
            .tasks
            .iter()
            .filter(|task| task.session_id.as_deref() == Some(session_id))
            .collect()
    }

    /// Select a task and read its log. A failed read is reported, not swallowed:
    /// an empty transcript and a broken one look the same otherwise.
    pub(crate) fn select_task(&mut self, task_id: String) {
        self.events = match &self.store {
            Some(store) => match store.list_events(&task_id) {
                Ok(events) => events,
                Err(error) => {
                    self.error = Some(trf(self.lang, "guiLoadEventsFailed", &[&error.to_string()]));
                    Vec::new()
                }
            },
            None => Vec::new(),
        };
        self.selected_task = Some(task_id);
        self.events_scroll = ScrollHandle::default();
        // The expanded detail belongs to the turn it was opened from: a stale
        // payload under a different task would read as if it belonged to it.
        self.open_event = None;
        self.event_data = None;
        self.event_raw_editor = None;
    }

    /// Toggle one event's detail. Opening reads its payload through the store;
    /// closing just forgets both, so the row collapses without a second read.
    /// The parsed copy feeds the friendly view, and the tab that opens first is
    /// 深度思考 when the event carries one, else 友好展示 (`EventDetail.jsx`).
    pub(crate) fn toggle_event_detail(&mut self, event_id: String) {
        if self.open_event.as_deref() == Some(event_id.as_str()) {
            self.open_event = None;
            self.event_data = None;
            self.event_json = None;
            self.event_raw_editor = None;
            return;
        }
        self.event_data = match &self.store {
            Some(store) => match store.get_event_data(&event_id) {
                Ok(Some(data)) => Some(data),
                Ok(None) => None,
                Err(error) => {
                    self.error = Some(trf(self.lang, "guiLoadEventsFailed", &[&error.to_string()]));
                    None
                }
            },
            None => None,
        };
        self.event_json = self
            .event_data
            .as_deref()
            .and_then(|data| serde_json::from_str(data).ok());
        self.event_raw_editor = None;
        self.event_tab = if self.has_reasoning(&event_id) {
            EventTab::Reasoning
        } else {
            EventTab::Friendly
        };
        self.open_event = Some(event_id);
    }

    /// Does this event carry a reasoning trace? The tab is only offered when it
    /// does — the source hides it rather than opening onto an empty panel.
    pub(crate) fn has_reasoning(&self, event_id: &str) -> bool {
        let Some(data) = self.event_json.as_ref() else {
            return false;
        };
        let Some(event) = self.events.iter().find(|event| event.event_id == event_id) else {
            return false;
        };
        crate::events::build_reasoning_view(&event.category, &event.title, data, self.lang).is_some()
    }

    /// Fill the composer from a task row (`buildTaskEditDraft` in `taskEditFlow.js`):
    /// the prompt comes back, and so do the agent and model, but only when they still
    /// exist — a removed one is left empty so the picker keeps its own default.
    pub(crate) fn edit_composer_task(&mut self, task_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let task = self.data.tasks.iter().find(|task| task.task_id == task_id).cloned();
        let Some(task) = task else {
            self.composer_error = Some("Task not found.".to_string());
            return;
        };
        let agent_known = self.data.agents.iter().any(|agent| agent.agent_id == task.agent_id);
        let model_known = task
            .model_id
            .as_deref()
            .is_some_and(|id| self.data.models.iter().any(|model| model.model_id == id));
        self.composer_query.update(cx, |state, cx| {
            state.set_value(task.query, window, cx)
        });
        self.composer_agent = if agent_known { Some(task.agent_id) } else { None };
        self.composer_model = if model_known { task.model_id } else { None };
        self.composer_permission = None;
        self.composer_editing = Some(task_id);
        self.composer_error = None;
    }

    /// Leave edit mode and empty the query, so the next draft does not start from a
    /// turn it is not editing.
    pub(crate) fn cancel_composer_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.composer_editing = None;
        self.composer_error = None;
        self.composer_query.update(cx, |state, cx| state.set_value("", window, cx));
    }

    /// Selecting a schedule reads its history. `None` closes it: the source keeps
    /// the runs tab on whatever is selected, and a selection the page cannot see
    /// would be a trap.
    pub(crate) fn select_schedule(&mut self, schedule_id: String) {
        self.schedule_runs = match &self.store {
            Some(store) => match store.list_schedule_runs(&schedule_id, SCHEDULE_RUN_LIMIT) {
                Ok(runs) => runs,
                Err(error) => {
                    // A history that failed to read is not the same as one that is
                    // empty, so it is reported instead of shown as "never ran".
                    self.error = Some(trf(self.lang, "guiLoadScheduleRunsFailed", &[&error.to_string()]));
                    Vec::new()
                }
            },
            None => Vec::new(),
        };
        self.selected_schedule = Some(schedule_id);
        self.schedules_scroll = ScrollHandle::default();
    }

    /// A scheduled run's "打开": the console on the conversation and turn that run
    /// created (`onOpenRun` does the same). The workspace scope is cleared, because
    /// the console would otherwise filter the session out and land on nothing.
    pub(crate) fn open_task(&mut self, session_id: String, task_id: String) {
        self.page = Page::Tasks;
        self.workspace_scope = None;
        self.selected_session = Some(session_id);
        self.select_task(task_id);
    }

    /// Opening a workspace lands on that folder's most recently active
    /// conversation, the same place `openWorkspaceConsole` lands. The source
    /// creates a session when the folder has none; a read-only port cannot, so the
    /// empty state says so instead of inventing a conversation.
    pub(crate) fn open_workspace(&mut self, workspace_id: String) {
        self.selected_session = self
            .data
            .sessions
            .iter()
            .filter(|session| session.workspace_id.as_deref() == Some(workspace_id.as_str()))
            .max_by(|left, right| left.updated_at.cmp(&right.updated_at))
            .map(|session| session.session_id.clone());
        self.workspace_scope = Some(workspace_id);
        self.page = Page::Tasks;
        clear_task_selection(self);
    }
}
