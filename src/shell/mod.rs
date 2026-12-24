//! The window: its state, the navigation that moves between pages, and the one
//! `Render` impl.
//!
//! `Shell` holds every loaded row and every draft a form is editing — the
//! source kept that in a process-wide `state` module, and a window has exactly
//! one of these, so it is a struct instead of a global.

pub(crate) mod chrome;
pub(crate) mod construct;
mod construct_empty;
mod render;
mod selection;
pub(crate) mod task_pane;
pub(crate) mod workbench;

use std::collections::BTreeMap;

use crate::pages::tasks::composer_draft::{ComposerDraft, ComposerStore};
use crate::pages::tasks::composer_rich::{ComposerMention, ComposerToken};
use crate::pages::tasks::event_detail::RawEditorFit;
use crate::pages::tasks::event_text::EventCleanState;
use crate::*;
use gpui_kit::FocusHandle;
pub(crate) use task_pane::*;
pub(crate) use workbench::*;

pub(crate) struct Shell {
    pub(crate) page: Page,
    pub(crate) workbench: WorkbenchState,
    pub(crate) data: OverviewData,
    /// Kept open for the whole run: the console reads one task's log when it is
    /// selected, and reopening the database per click would re-run the file
    /// resolution and the SQLite handshake for every row.
    pub(crate) store: Option<dao_rs::Store>,
    pub(crate) error: Option<String>,
    /// 编程模式（ADR-111）：整页盖住侧栏与任务台的状态。关闭时 `open = false`。
    pub(crate) code: CodeMode,
    /// The database's folder, i.e. the source's `ROOT_DIR`. The policy tables live in
    /// the database since ADR-205; the legacy JSON files are resolved from here only
    /// during the one-time import. The code pages still use it as a fallback folder.
    pub(crate) policy_root: PathBuf,
    /// The last refusal on the whitelist page.
    pub(crate) permission_write_error: Option<String>,
    /// 白名单的写表单（ADR-077）：表单开着、正在编辑哪一对、两个字段、以及待确认删除的
    /// 那一对。`permission_editing` 存的是 `(tool, target)` 而不是 id——这张表没有
    /// id，这一对就是身份（`Store::update_permission_rule` 按它找行）。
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
    /// 白名单表单两个输入框的订阅：工具框回车提交，两个框变化都重画保存按钮
    /// （源页面没有表单，见 ADR-353 的桌面扩展说明）。
    pub(crate) _permission_form_subscriptions: [Subscription; 2],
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
    /// 正在编辑的规则 id，`None` 是新建。`Store::add_deny_rule` 本来就是「同 id
    /// 替换」，所以编辑不需要第二条写路径，只需要把 id 带上（ADR-075）。
    pub(crate) deny_editing: Option<String>,
    pub(crate) deny_tool_input: Entity<InputState>,
    /// The tool and reason boxes: typing repaints the form, and Enter submits it
    /// (the source wraps both in `<form onSubmit>`).
    pub(crate) _deny_form_subscriptions: [Subscription; 2],
    pub(crate) deny_tool_match: String,
    pub(crate) deny_reason_input: Entity<InputState>,
    pub(crate) deny_args: Vec<DenyArgRow>,
    /// One `[field, value]` subscription per argument row: Enter in either single-line
    /// input submits the form, like the source's `<form onSubmit>`.
    pub(crate) deny_arg_subscriptions: Vec<[Subscription; 2]>,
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
    pub(crate) agent_description_input: Entity<InputState>,
    pub(crate) agent_prompt_input: Entity<TextareaState>,
    /// 名称 / 描述框里按回车提交（源表单的 `onSubmit`，ADR-346）。
    pub(crate) _agent_name_input_subscription: Subscription,
    pub(crate) _agent_description_input_subscription: Subscription,
    /// 图标键（源 `AGENT_ICON_KEYS` 之一，空串表示沿用默认 / 内置图标）。
    pub(crate) agent_icon: String,
    pub(crate) agent_all_tools: bool,
    pub(crate) agent_tools: Vec<String>,
    pub(crate) agent_skills: Vec<String>,
    /// MCP 勾选：集市里的行按 `mcp_id`，集市已删的孤儿按 `legacy::<name>`；
    /// 提交时 `resolve_mcp_servers` 把它们还原成列里那张快照。
    pub(crate) agent_mcp_selection: Vec<String>,
    pub(crate) agent_mcp_legacy: Vec<dao_rs::LegacyMcp>,
    pub(crate) agent_write_error: Option<String>,
    /// 待确认删除的智能体：`(agent_id, name)`，与 `workspace_delete_pending`
    /// 同形——移除走模态层而不是行内两击（ADR-108）。
    pub(crate) agent_delete_pending: Option<(String, String)>,
    /// 正在查看的智能体（只读详情模态层）。点行末「查看」时抄一份快照，
    /// 之后列表刷新不会换掉层里的内容。
    pub(crate) agent_view: Option<Agent>,
    /// 表单里某个工具 / 技能 / MCP 的「详情」模态层（源 `detail` 状态，ADR-346）。
    pub(crate) agent_item_detail: Option<AgentItemDetail>,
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
    /// 只有从工作台会话列的「+」新建时才置位：保存后落一条空会话并切过去
    /// （ADR-168）。工作区管理页的同名表单不置位，保存后不碰会话与选中态。
    pub(crate) workspace_create_binds_session: bool,
    /// 新建表单里最后一次从根路径自动填进名称的值；用户自己写过名字就不再覆盖
    /// （ADR-169）。编辑态不使用。
    pub(crate) workspace_auto_name: Option<String>,
    /// 根路径输入变化接到 `fill_workspace_name_from_root`（ADR-169）。
    pub(crate) _workspace_root_input_subscription: Subscription,
    /// 名称框的回车提交（源表单的 `onSubmit`，ADR-344）。
    pub(crate) _workspace_name_input_subscription: Subscription,
    /// 待确认删除的工作区：`(workspace_id, name)`。
    ///
    /// 移除走**模态层**而不是行内两击（ADR-070/075/077/079 的同一个理由）。源有两
    /// 处问句：工作区页 `WorkspaceManager.jsx` 问带名字的
    /// `workspaceDeleteConfirm (name)`，任务台右键菜单经 `App.jsx::deleteWorkspaceHandler`
    /// 问不带名字的那一句（ADR-112）。`Some(name)` 是前者，`None` 是后者；外层 `None`
    /// 仍是「没有确认层」。
    pub(crate) workspace_delete_pending: Option<(String, Option<String>)>,
    /// 正在查看的工作区（只读详情模态层）；点行末「查看」时抄一份快照。
    pub(crate) workspace_view: Option<Workspace>,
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
    /// 正在查看的提供商（只读详情模态层）与点开那一刻的 API Key 长度。
    /// 密钥本身不回显，查看层只显示「已配置（N 字符）」或「未配置」。
    pub(crate) provider_view: Option<Provider>,
    pub(crate) provider_view_key_length: Option<i64>,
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
    /// 正在查看的模型（只读详情模态层，ADR-326）。点行末「查看」时抄一份快照，
    /// 之后列表刷新不会换掉层里的内容（同 `workspace_menu.root_view`）。
    pub(crate) model_view: Option<Model>,
    /// MCP 页。transport 是一个下拉，其余是输入框。
    ///
    /// 表单与移除确认都是**窗口级模态层**，遮罩可以点（与模型页 ADR-079 同一形状，
    /// 用户指定）：`render` 按这两个标志决定挂不挂 `mcp_modal` / `mcp_delete_modal`。
    pub(crate) mcp_form_open: bool,
    pub(crate) mcp_editing: Option<String>,
    pub(crate) mcp_transport: String,
    pub(crate) mcp_write_error: Option<String>,
    /// 待确认删除的 MCP：`(mcp_id, name)`，与 `model_delete_pending` 同形。
    pub(crate) mcp_delete_pending: Option<(String, String)>,
    /// 正在查看的 MCP 服务（只读详情模态层）。点行末「查看」时抄一份快照，
    /// 之后列表刷新不会换掉层里的内容。
    pub(crate) mcp_view: Option<McpServer>,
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
    /// 连接测试的进行时状态，形状见 `pages/mcp_tool_test.rs::McpProbeState`。`render` 按它挂着
    /// `mcp_probe_modal`，与表单、确认层互斥（开始一次测试会收起另外两层）。
    pub(crate) mcp_probe: Option<McpProbeState>,
    /// 开始新一轮测试时递增的计数。后台线程按它回填：层关了再开、同一行连测两轮，
    /// 迟到的旧答案都不会写进新问题。
    pub(crate) mcp_probe_epoch: u64,
    pub(crate) _provider_search_subscription: Subscription,
    pub(crate) _model_search_subscription: Subscription,
    /// 提供商表单四个单行框的回车提交订阅（源 `<form onSubmit>`，ADR-351）。
    pub(crate) _provider_form_subscriptions: [Subscription; 4],
    /// 模型表单的名称 / Token 输入订阅：回车提交与 Token 只留数字（ADR-349）。
    pub(crate) _model_form_subscriptions: [Subscription; 3],
    pub(crate) _mcp_search_subscription: Subscription,
    /// MCP 表单三个单行框的回车提交订阅（源 `<form onSubmit>`，ADR-350）。
    pub(crate) _mcp_form_subscriptions: [Subscription; 3],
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
    /// 联网搜索 / 网页抓取两档的表单状态（ADR-343）。provider 是下拉当前选中的
    /// id；两个输入框各一个，API 密钥默认遮挡（源 `type=password`）。
    pub(crate) web_search_provider: String,
    pub(crate) web_fetch_provider: String,
    pub(crate) web_search_key_input: Entity<InputState>,
    pub(crate) web_search_base_input: Entity<InputState>,
    pub(crate) web_fetch_key_input: Entity<InputState>,
    pub(crate) web_fetch_base_input: Entity<InputState>,
    pub(crate) _web_backend_subscriptions: [Subscription; 4],
    /// 工具页写失败的那一句（源放在全局错误条，桌面端落在表单下方）。
    pub(crate) tools_write_error: Option<String>,
    /// 哪一条工具的详情模态层是打开的（按名字，不按行对象：目录是常量，名字才是键）。
    /// 源 `ToolDetailDialog` 记 `detailName`；本端照源做成带遮罩的模态层（ADR-110），
    /// 行末「查看」按钮打开，遮罩或关闭按钮收起。
    pub(crate) tool_detail: Option<String>,
    /// 工具详情的测试表单与结果（ADR-101）。只在 `tool_detail` 指向已移植执行器的
    /// 工具时有字段；未移植的工具仍显示详情，但测试入口只留一句说明。
    pub(crate) tool_test: ToolTestState,
    pub(crate) llm_form_inputs: LlmFormInputs,
    pub(crate) agents_scroll: ScrollHandle,
    /// Where the overview was scrolled to. The page is taller than the window
    /// (four workspace cards, then the session list), so it scrolls instead of
    /// being clipped at the last panel.
    pub(crate) overview_scroll: ScrollHandle,
    /// 结果阅读面（Markdown）的键盘焦点句柄（ADR-295）：拖选公式后按 Ctrl+C 时，
    /// 按键沿焦点链冒泡到窗口根（`Root` 上下文）才会触发「复制」绑定，所以
    /// 在阅读面上按下鼠标要先把焦点放到这里。
    pub(crate) markdown_focus: FocusHandle,
    /// 窗口级全屏层（任务面板 / 结果 / 事件明细）的焦点：打开时取得焦点，
    /// Esc 才能沿焦点路径冒泡到各层自己的关闭处理。
    pub(crate) overlay_focus: FocusHandle,
    /// The console's selection: a session, then one of its tasks, then that
    /// task's log. `events` is loaded on selection rather than up front — 7,681
    /// rows is 2 MB of metadata for a page that shows one task at a time.
    pub(crate) selected_session: Option<String>,
    pub(crate) selected_task: Option<String>,
    pub(crate) events: Vec<EventMeta>,
    /// 任务面板的详情状态（展开的任务项 + 任务详情 / 任务日志，ADR-121）。与 `events` 一起在选中时刷新。
    pub(crate) task_pane: TaskPaneState,
    pub(crate) tasks_scroll: ScrollHandle,
    pub(crate) events_scroll: ScrollHandle,
    /// 任务详情 / 任务日志全屏层的滚动位置（滚动条常显在内容区右沿，ADR-121）。
    pub(crate) task_panel_scroll: ScrollHandle,
    /// 工作台左侧会话列的滚动位置（ADR-171）：从列头「+」新建工作区后，折叠其它组，
    /// 再把新工作区的组头滚进视口；`.track_scroll` 由 `workbench_session_column` 挂上。
    pub(crate) session_scroll: ScrollHandle,
    /// Set when the console was opened from a workspace: the session column then
    /// shows only that folder's conversations (`openWorkspaceConsole` in
    /// `App.jsx` does the same with `workspaceScopeId`).
    pub(crate) workspace_scope: Option<String>,
    /// 会话列工作区组的右键菜单留下的状态（ADR-112）：重命名 / 查看根路径两层
    /// 模态层与复制回执；菜单本身是 `ContextMenu` 的元素状态。
    pub(crate) workspace_menu: WorkspaceMenuState,
    /// 会话右键菜单（重命名 / 删除会话层）与分组展开状态。
    pub(crate) session_menu: SessionUiState,
    /// 任务列表批量删除的勾选集合（源 `selectedTaskIds`）。
    pub(crate) selected_task_ids: Vec<String>,
    /// 批量删除确认层开着（源 `window.confirm(taskListBatchDeleteConfirm (N))`）。
    pub(crate) task_batch_delete_pending: bool,
    /// The task list's search box, and the page it reads. The two belong together:
    /// a keystroke is a new question, so it starts at page one — the same reset the
    /// source does in its `changeSearch` effect.
    pub(crate) task_search: Entity<InputState>,
    pub(crate) _task_search_subscription: Subscription,
    /// 任务搜索框文本的副本：`select_task` / 刷新没有 `cx`，页码跟随要用它。
    pub(crate) task_search_query: String,
    pub(crate) task_page: usize,
    /// 复制提示词后的 1600ms 菜单回执（源 `TaskRowActions` 的 `copyState`）。
    pub(crate) task_copy_feedback: Option<String>,
    pub(crate) task_copy_generation: u64,
    /// 会话列「工作空间」分区的关键词搜索框与后台事件日志检索状态（ADR-248）：
    /// 会话名与任务文本在内存里即时过滤，事件日志由只读连接补查后合并；查询代次
    /// 用来丢弃过期结果。
    pub(crate) session_search: Entity<InputState>,
    pub(crate) _session_search_subscription: Subscription,
    pub(crate) session_search_state: SessionSearchState,
    /// 会话列「任务」分组的关键词搜索框与后台事件日志检索状态（ADR-254）：与
    /// 顶部工作空间搜索框互相独立，只筛无工作区的会话，搜索范围仍是会话 / 任务 /
    /// 事件日志。
    pub(crate) task_group_search: Entity<InputState>,
    pub(crate) _task_group_search_subscription: Subscription,
    pub(crate) task_group_search_state: SessionSearchState,
    /// 任务日志分页（ADR-273）：`events` 是已加载的前几页，这里记总条数、下一页
    /// 起点与是否还有更多；每页 30 条（源 `EVENT_PAGE_SIZE`）。
    pub(crate) events_total: usize,
    pub(crate) events_next_offset: usize,
    pub(crate) events_has_more: bool,
    /// 事件类别多选过滤与搜索框（空集合 = 全部类别；空查询 = 不过滤文本）。
    pub(crate) event_filter_categories: Vec<String>,
    pub(crate) event_filter_query: String,
    pub(crate) event_filter_search: Entity<InputState>,
    pub(crate) _event_filter_search_subscription: Subscription,
    pub(crate) event_filter_menu_open: bool,
    /// 切换任务时把搜索框文本也清掉：`select_task` 没有窗口参数，所以留给下一帧
    /// `render` 处理（`InputState::set_value` 要 `window`）。
    pub(crate) event_filter_reset_pending: bool,
    /// 每个事件的搜索文本（`build_event_search_text`），第一次搜索时按当前已加载的
    /// 事件构建，之后随加载更多增量补齐。
    pub(crate) event_search_index: HashMap<String, String>,
    /// 每个事件的显式折叠状态（源 `collapsedMap`，`true` = 折叠）：没有条目时
    /// 按 `defaultCollapsed` 判断，运行中的 `llm_response` 默认展开。
    pub(crate) event_collapsed: HashMap<String, bool>,
    /// 展开事件各自的 payload / JSON / 页签 / 原始文本编辑器（按事件 id 缓存）。
    /// payload 仍按需读：一个任务的日志可能是几 MB 的 `data`。
    pub(crate) event_data: HashMap<String, String>,
    pub(crate) event_json: HashMap<String, serde_json::Value>,
    pub(crate) event_tabs: HashMap<String, EventTab>,
    /// 原始文本页签的只读 JSON 编辑器。`EditorState::new` 要窗口，所以点页签时建、
    /// 存在这里跨帧复用（折叠/滚动/选中不随重绘丢掉）。
    pub(crate) event_raw_editors: HashMap<String, Entity<EditorState>>,
    /// 每个事件原始文本编辑器的实测状态（红框可用高度 + 可见显示行数），由编辑器
    /// 外层的 `on_children_prepainted` 写入，下一次 render 据此定高（ADR-324）。
    pub(crate) event_raw_fits: HashMap<String, RawEditorFit>,
    /// 全屏查看 is the overlay form of the same detail (ADR-084's shape):
    /// `render` hangs the overlay when this is set.
    pub(crate) event_fullscreen: Option<String>,
    /// 事件文本工具的显示副本与清洗模态（ADR-274）：只影响界面，不写回事件。
    pub(crate) event_text_overrides: HashMap<String, String>,
    pub(crate) event_text_expanded: HashSet<String>,
    pub(crate) event_clean: Option<EventCleanState>,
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
    /// 任务检查点列表：展开时按任务读取变更文件，内容 / diff 在编辑区打开，
    /// 撤销与结果回显留在结果区的内联面板里。
    pub(crate) task_changes: Option<TaskChangesState>,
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
    /// 输入框里每个 chip 指向的真实对象（文件 / 图片 / 技能），按 token id 查找。
    /// 文本与范围归 `TextareaState`，这里只存「它是什么」，删掉 chip 后由订阅
    /// 顺手剪枝（ADR-190）。
    pub(crate) composer_refs: HashMap<String, ComposerToken>,
    /// 草稿与模型记忆（ADR-276）：`composer.json` 里按会话存的草稿、按会话 /
    /// 工作区两档记住的模型；`composer_pre_edit_draft` 是进入编辑前的草稿，
    /// 取消编辑时放回输入框。
    pub(crate) composer_store: ComposerStore,
    pub(crate) composer_draft_session: Option<Option<String>>,
    pub(crate) composer_model_scope: Option<(Option<String>, Option<String>)>,
    pub(crate) composer_pre_edit_draft: Option<ComposerDraft>,
    /// 技能选择器的搜索框与弹出层开关（源 `SkillPicker` 的搜索 / 导入入口）。
    pub(crate) composer_skill_picker: ComposerSkillPickerState,
    /// 光标前正在输入的 `@` / `/` 面板；`None` 就是没有面板。
    pub(crate) composer_mention: Option<ComposerMention>,
    /// `@` 候选的工作区文件索引缓存：同一根目录只走一次盘。
    pub(crate) composer_mention_root: Option<PathBuf>,
    pub(crate) composer_mention_files: Vec<String>,
    /// 输入框每次变化都同步触发词与 chip 剪枝；丢掉订阅面板就不再更新。
    pub(crate) _composer_query_subscription: Subscription,
    /// `@` / `/` 面板开着时的按键拦截（ADR-190）。注册在应用级而不是输入框
    /// 祖先上：`Textarea` 自己先吃掉 Enter/方向键，祖先的 `capture_key_down`
    /// 在实拍里收不到。拦截器只在本输入框聚焦时消费，其他输入照常。
    pub(crate) _composer_key_interceptor: Subscription,
    /// 任务窗口的后台执行与运行中定时刷新（ADR-100）：见 `pages/tasks/runtime.rs`。
    pub(crate) task_runtime: TaskRuntimeState,
    /// 选中任务的深度思考翻译状态（ADR-234）：见 `pages/tasks/translation.rs`。
    pub(crate) reasoning_translation: ReasoningTranslationState,
    /// The memory shown in the view modal (`Shell::memory_view_modal`, ADR-321).
    /// Clicking a memory row or a name in `Recalled memories` sets this; `None`
    /// means no view layer is open.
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
    /// 源 `configSaved`：保存成功后显示「已保存，下一个任务生效。」。
    pub(crate) memory_config_saved: bool,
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
    /// 名称 / 描述框的回车提交（源 `<form onSubmit>`，ADR-348）。
    pub(crate) _memory_name_input_subscription: Subscription,
    pub(crate) _memory_description_input_subscription: Subscription,
    /// The kind dropdown's selection. A `String` rather than an enum: the column is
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
    /// The skills root box, and what the last root action answered. The roots
    /// themselves live in `data.skill_roots`, not in a draft: the source page's
    /// 添加 / 移除 / 设为默认 each save immediately, so the stored list is what the
    /// panel shows (ADR-105).
    pub(crate) skill_root_input: Entity<InputState>,
    pub(crate) _skill_root_input_subscription: Subscription,
    pub(crate) skill_roots_error: Option<String>,
    /// The add-skill dialog (`AddSkillDialog.jsx`): whether it is open, which step
    /// it shows, the two step inputs, its error/busy line, and the epoch that
    /// discards a late GitHub import after the dialog was closed (ADR-105).
    pub(crate) skill_add_open: bool,
    pub(crate) skill_add_step: SkillAddStep,
    pub(crate) skill_add_error: Option<String>,
    pub(crate) skill_add_busy: bool,
    pub(crate) skill_add_brief_input: Entity<TextareaState>,
    pub(crate) _skill_add_brief_subscription: Subscription,
    pub(crate) skill_add_github_input: Entity<InputState>,
    pub(crate) _skill_add_github_subscription: Subscription,
    pub(crate) skill_add_epoch: u64,
    /// 待确认删除的技能：`(root, name)`（ADR-104）。移除走窗口级模态层（与模型页
    /// ADR-079 / 工作区页 ADR-083 同一形状），记住这一对而不是行号：同一个文件夹名
    /// 可以在两个根文件夹下各有一份，重新扫描也会改行序。`None` 就是「没有确认层」。
    pub(crate) skill_delete_pending: Option<(String, String)>,
    pub(crate) skill_delete_error: Option<String>,
    /// 正在查看的技能（只读详情模态层）；按 `(root, name)` 从列表抄下整行快照。
    pub(crate) skill_view: Option<Skill>,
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
    /// fields, and the last rejection. The fields live on the shell for the same
    /// reason the memory search does — the page is rebuilt on every notify, and locals
    /// would lose the text.
    pub(crate) schedule_form_open: bool,
    /// `Some(id)` when the open form edits that row instead of creating one. The
    /// fields are the only thing the two modes share, so the checker is the only thing
    /// that differs: create builds a draft from nothing, edit patches a stored row.
    pub(crate) schedule_editing: Option<String>,
    pub(crate) schedule_name_input: Entity<InputState>,
    pub(crate) schedule_cron_input: Entity<InputState>,
    /// 仅一次时的本地运行时间（`YYYY-MM-DD HH:MM`），提交前换算成一次性 cron。
    pub(crate) schedule_once_input: Entity<InputState>,
    pub(crate) schedule_prompt_input: Entity<TextareaState>,
    /// 打字时让 crontab 的校验 / 接下来三次运行跟着重画。
    pub(crate) _schedule_cron_subscription: Subscription,
    /// 打字时让单次运行时间的格式 / 未来时间提示跟着重画。
    pub(crate) _schedule_once_subscription: Subscription,
    pub(crate) schedule_write_error: Option<String>,
    /// 表单里的五个下拉都持有 id：智能体留空时由 `effective_schedule_agent` 回落到
    /// 列表里的第一个（与源 `effectiveAgentId` 一致）；工作区 / 权限留空分别表示
    /// 不指定工作区和跟随全局设置；模型是必填项（ADR-331），`None` 只表示还没选，
    /// 提交前会被拦住。它们与文本框放在一起，因为表单是一个整体。
    pub(crate) schedule_agent_choice: Option<String>,
    pub(crate) schedule_model_choice: Option<String>,
    pub(crate) schedule_workspace_choice: Option<String>,
    /// `Some("ask")` / `Some("auto_approve")` / `Some("deny_all")` pins this
    /// schedule's runs; `None` follows the global setting.
    pub(crate) schedule_permission_choice: Option<String>,
    /// Whether it fires more than once.
    pub(crate) schedule_recurring: bool,
    /// 待确认删除的定时任务 id；`None` 就是「没有确认层」。
    pub(crate) schedule_delete_pending: Option<String>,
    /// 正在查看的定时任务（只读详情模态层）；点行末「查看」时抄一份快照。
    pub(crate) schedule_view: Option<Schedule>,
    /// The config page's three numeric fields. They live on the shell for the reason
    /// every other form does: the page is rebuilt on each notify, so a local would be
    /// erased on the first keystroke. Their initial text is what the loaders answered,
    /// not a constant — the page's job is to show the value in force and let it be
    /// edited, so starting from anything else would be a second source of truth.
    pub(crate) config_max_steps_input: Entity<InputState>,
    pub(crate) config_agents_md_bytes_input: Entity<InputState>,
    pub(crate) config_retention_days_input: Entity<InputState>,
    /// 三个数字框的输入订阅：变化让「未变更禁用」重画，回车提交（源 `<form onSubmit>`）。
    pub(crate) _config_max_steps_subscription: Subscription,
    pub(crate) _config_agents_md_bytes_subscription: Subscription,
    pub(crate) _config_retention_days_subscription: Subscription,
    /// The three choices that are not text: which model translates reasoning (or
    /// none), which permission mode is global, and whether AGENTS.md is read. The
    /// source's forms use a `<select>`; the window uses the shared dropdown (ADR-073),
    /// so one page does not have two ways to pick a value from five.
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
    /// 版本控制面板打开时的默认视图（ADR-139）。全局配置页可改，写进 `ui.json`；
    /// 面板菜单里的切换只改当前这次的 `code.git_tree_view`，不改这个默认值。
    pub(crate) git_view_default: GitViewChoice,
    /// 编辑器按文件类别记住的默认打开方式（ADR-218），来自 `ui.json` 的
    /// `openWith`；打开可预览文件时用它决定初始 `CodeTab.open_mode`。
    pub(crate) open_with_defaults: BTreeMap<CodeOpenFamily, CodeOpenMode>,
    /// 用户通过「文件编辑器配置」页添加的自定义后缀规则（ADR-233），来自
    /// `ui.json` 的 `openWithSuffixes`；打开文件时优先于内置类别。
    pub(crate) open_with_suffixes: BTreeMap<String, CodeOpenRule>,
    /// 文件编辑器配置页的添加模态层草稿；`None` 表示未打开。
    pub(crate) file_editor_form: Option<FileEditorForm>,
    /// 是否已允许直接打开工作区外文件（ADR-181）：工作区外文件的确认层里勾选
    /// 「记住我对所有工作区的决定」并点打开后为真，写进 `ui.json`；之后拖入的
    /// 工作区外文件不再逐次询问。
    pub(crate) open_outside: bool,
    /// 启动时自动检查更新（ADR-330），来自 `ui.json` 的 `updateCheck`；默认开启。
    pub(crate) update_check: bool,
    /// 系统外观的订阅。只有「跟随系统」用得上，但不能不收：丢掉它，窗口这一辈子停在
    /// 启动时那一套，而那条路径没有编译错误也没有测试会红。
    pub(crate) _appearance_subscription: Subscription,
    /// 窗口比 1280 窄（ADR-055）。表格按 977 设计，而窄窗里「侧栏 + 977 + 留白」放
    /// 不下，所以侧栏让位：offcanvas 收起，页面拿回那 255。这个标志只在尺寸事件里改，
    /// `render` 里读——它决定的是结构，不是样式。
    pub(crate) narrow: bool,
    /// 窄窗下侧栏是否被用户临时拉开。宽窗里没有意义（永远展开）。
    pub(crate) sidebar_open: bool,
    /// 宽窗里侧栏是否收成图标栏（源 `sidebarCollapsed`）。
    pub(crate) nav_collapsed: bool,
    /// 导航分组折叠：存 `NAV_GROUPS` 的下标，默认全展开（源 `openGroups`）。
    pub(crate) closed_nav_groups: Vec<usize>,
    /// 侧栏脚部的系统时间文字，每秒刷新一次（源 `systemTime`）。
    pub(crate) now_text: String,
    /// 自动更新（ADR-299）：`NGY_UPDATE_URL` 指向的清单，见 `update.rs`。
    pub(crate) update: UpdatePhase,
    /// 每次检查 / 下载递增：迟到的后台结果发现代数不对就丢掉。
    pub(crate) update_epoch: u64,
    /// 「查看更新说明」模态层的内容快照（ADR-330）；`None` 表示未打开。
    pub(crate) update_notes: Option<agent_rs::update::UpdateManifest>,
    /// 尺寸订阅。拖窗口不会重跑 `render`，没有它这个标志会永远停在启动时那一档。
    pub(crate) _bounds_subscription: Subscription,
}
