//! The window's own value types: what a page is, and the shape of the data
//! each page renders.
//!
//! These were interleaved with the pages they serve. They are here because
//! a page's data outlives any one page: the shell loads it once, and several
//! modules read the same `OverviewData` or form draft.

use crate::*;

/// The source app's sidebar, verbatim: four groups, fourteen entries
/// (`web-admin/src/components/shell/navigation.js`). Coding mode is absent on
/// purpose — the web admin opens it from a workspace's menu, not from a menu
/// entry, so it gets an entry once the workspaces page exists to open it from.
/// 侧栏四组。第一项是**语言包键**（`navGroupWorkspace` 等）而不是组名：分组标题也要
/// 跟着语言换，而 `SidebarGroup` 只在建的时候收一次字符串（ADR-061）。
pub(crate) const NAV_GROUPS: [(&str, &[Page]); 4] = [
    (
        "navGroupWorkspace",
        &[
            Page::Overview,
            Page::Tasks,
            Page::Schedules,
            Page::Workspaces,
        ],
    ),
    (
        "navGroupBuild",
        &[
            Page::Agents,
            Page::Tools,
            Page::Skills,
            Page::Memories,
            Page::Mcp,
        ],
    ),
    ("navGroupModels", &[Page::Models, Page::Providers]),
    (
        "navGroupSystem",
        &[
            Page::Config,
            Page::Permissions,
            Page::Denylist,
            Page::Appearance,
            Page::FileEditors,
        ],
    ),
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Page {
    Overview,
    Tasks,
    Schedules,
    Workspaces,
    Agents,
    Tools,
    Skills,
    Memories,
    Mcp,
    Models,
    Providers,
    Config,
    Permissions,
    Denylist,
    Appearance,
    FileEditors,
}

impl Page {
    /// The strings are the `zh-CN.json` values the source app shows, so the same
    /// entry reads the same in both.
    /// 菜单与页面标题用的是同一个键：侧栏点「概览」进去，标题就是「概览」，两处必须
    /// 一起换（`menuOverview` 在六份语言包里都有）。
    pub(crate) fn label(self, lang: Lang) -> &'static str {
        tr(lang, self.label_key())
    }

    pub(crate) fn label_key(self) -> &'static str {
        match self {
            Page::Overview => "menuOverview",
            Page::Tasks => "menuTasks",
            Page::Schedules => "menuSchedules",
            Page::Workspaces => "menuWorkspaces",
            Page::Agents => "menuAgents",
            Page::Tools => "menuTools",
            Page::Skills => "menuSkills",
            Page::Memories => "menuMemories",
            Page::Mcp => "menuMcp",
            Page::Models => "menuModels",
            Page::Providers => "menuProviders",
            Page::Config => "menuConfig",
            Page::Permissions => "menuPermissionRules",
            Page::Denylist => "menuDenyList",
            Page::Appearance => "guiAppearanceAndLanguage",
            Page::FileEditors => "guiFileEditorConfig",
        }
    }

    pub(crate) fn id(self) -> &'static str {
        match self {
            Page::Overview => "page-overview",
            Page::Tasks => "page-tasks",
            Page::Schedules => "page-schedules",
            Page::Workspaces => "page-workspaces",
            Page::Agents => "page-agents",
            Page::Tools => "page-tools",
            Page::Skills => "page-skills",
            Page::Memories => "page-memories",
            Page::Mcp => "page-mcp",
            Page::Models => "page-models",
            Page::Providers => "page-providers",
            Page::Config => "page-config",
            Page::Permissions => "page-permissions",
            Page::Denylist => "page-denylist",
            Page::Appearance => "page-appearance",
            Page::FileEditors => "page-file-editors",
        }
    }

    /// 标题下面那一行。原 Web 端这些句子散在各页的 `*ManagerHint` 里，措辞比这里长；
    /// 窗口这几句是重写时收短过的，所以它们进的是语言包的 `guiSummary*` 那批键
    /// （ADR-061），不是去复用 `*ManagerHint`——复用会让中文界面也换一遍句子。
    pub(crate) fn summary(self, lang: Lang) -> &'static str {
        tr(lang, self.summary_key())
    }

    pub(crate) fn summary_key(self) -> &'static str {
        match self {
            Page::Overview => "guiSummaryOverview",
            Page::Tasks => "guiSummaryTasks",
            Page::Schedules => "guiSummarySchedules",
            Page::Workspaces => "guiSummaryWorkspaces",
            Page::Agents => "guiSummaryAgents",
            Page::Tools => "guiSummaryTools",
            Page::Skills => "guiSummarySkills",
            Page::Memories => "guiSummaryMemories",
            Page::Mcp => "guiSummaryMcp",
            Page::Models => "guiSummaryModels",
            Page::Providers => "guiSummaryProviders",
            Page::Config => "guiSummaryConfig",
            Page::Permissions => "guiSummaryPermissions",
            Page::Denylist => "guiSummaryDenylist",
            Page::Appearance => "guiSummaryAppearance",
            Page::FileEditors => "guiSummaryFileEditors",
        }
    }
}

/// The tools page's three tabs, from `ToolsPage.jsx`: the inventory, and the two
/// network backends. They are tabs rather than two more sidebar entries because the
/// source advertises one "tools" entry — and because "where does `web_search` go"
/// only makes sense beside the tool that asks it.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum ToolsTab {
    #[default]
    Catalog,
    WebSearch,
    WebFetch,
}

impl ToolsTab {
    pub(crate) const ALL: [ToolsTab; 3] =
        [ToolsTab::Catalog, ToolsTab::WebSearch, ToolsTab::WebFetch];

    /// The `zh-CN.json` values: `toolManagerTitle` / `menuWebSearch` / `menuWebFetch`.
    pub(crate) fn label(self, lang: Lang) -> &'static str {
        tr(lang, self.label_key())
    }

    pub(crate) fn label_key(self) -> &'static str {
        match self {
            ToolsTab::Catalog => "toolManagerTitle",
            ToolsTab::WebSearch => "menuWebSearch",
            ToolsTab::WebFetch => "menuWebFetch",
        }
    }

    pub(crate) fn id(self) -> &'static str {
        match self {
            ToolsTab::Catalog => "tools-tab-catalog",
            ToolsTab::WebSearch => "tools-tab-websearch",
            ToolsTab::WebFetch => "tools-tab-webfetch",
        }
    }
}

/// The scheduled-task page's three tabs, from `TABS` in `ScheduledTasksPage.jsx`.
/// `Definitions` is the source's default: it is the only tab that can create or
/// edit, and the other two are read-only reports about those.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) enum ScheduleTab {
    Running,
    #[default]
    Definitions,
    Runs,
}

impl ScheduleTab {
    pub(crate) const ALL: [ScheduleTab; 3] =
        [ScheduleTab::Definitions, ScheduleTab::Running, ScheduleTab::Runs];

    /// The same three keys the source's `TABS` array translates.
    pub(crate) fn label(self, lang: Lang) -> &'static str {
        tr(lang, self.label_key())
    }

    pub(crate) fn label_key(self) -> &'static str {
        match self {
            ScheduleTab::Running => "scheduleRunningTitle",
            ScheduleTab::Definitions => "schedulesTitle",
            ScheduleTab::Runs => "scheduleRunsTitle",
        }
    }

    pub(crate) fn id(self) -> &'static str {
        match self {
            ScheduleTab::Running => "schedules-tab-running",
            ScheduleTab::Definitions => "schedules-tab-definitions",
            ScheduleTab::Runs => "schedules-tab-runs",
        }
    }
}

/// What the overview page needs. `previews` reproduces the two strings
/// `routes/workspace_api.py` builds for `GET /api/sessions`: every task's query and
/// every non-empty result, joined with one space. They are kept as vectors and
/// joined on read because Python's `" ".join` does not skip empty entries.
///
/// `tools` is a count because that is all the page shows: the catalog is a list
/// of `build_spec` functions in the source, not rows, and `dao_rs::TOOL_NAMES`
/// carries its names (see ADR-015).
#[derive(Default)]
pub(crate) struct OverviewData {
    pub(crate) workspaces: Vec<Workspace>,
    pub(crate) sessions: Vec<Session>,
    pub(crate) tasks: Vec<Task>,
    pub(crate) agents: Vec<Agent>,
    pub(crate) tools: usize,
    pub(crate) models: Vec<Model>,
    pub(crate) providers: Vec<Provider>,
    pub(crate) mcp_servers: Vec<McpServer>,
    /// The memory library and the four switches the page shows beside it. They are
    /// loaded with everything else: 19 notes is a few kilobytes, not the 2 MB a log
    /// costs, so there is no reason to defer them.
    pub(crate) memories: Vec<Memory>,
    pub(crate) memory_config: MemoryConfig,
    /// The global-config page's five switches. They are loaded with everything else:
    /// five settings rows and one model-name lookup, not a per-page request.
    pub(crate) config: ConfigView,
    /// The tools page's two network backends. Same shape as the five switches: a
    /// value plus the source that decided it, because "the backend I chose" and
    /// "whatever `.env` happens to say" look identical in a dropdown.
    pub(crate) network: NetworkBackends,
    /// The scheduled-task console's three read models: the definitions, the runs
    /// in flight, and each definition's latest run. They are loaded with the page
    /// because they are a handful of rows; only the per-schedule history is read on
    /// demand, the way the source's `fetchScheduleRuns` reads it when a schedule is
    /// selected.
    pub(crate) schedules: Vec<Schedule>,
    pub(crate) running_runs: Vec<ScheduleRun>,
    pub(crate) latest_runs: HashMap<String, ScheduleRun>,
    /// What the manual trigger would refuse, per schedule: the sentence its run
    /// history would carry if it fired. This window has no executor, so it answers
    /// that question instead of firing (ADR-041) — and a broken schedule is exactly
    /// what an unattended 09:00 fire would hide until someone read the history.
    pub(crate) schedule_blockers: HashMap<String, String>,
    /// The skills library: roots after normalization, each root's folders, and which
    /// root is the default. The roots are kept apart from the skills because an empty
    /// root is a fact worth showing — "E:\...\data\skills, 0 个技能" says the folder is
    /// configured and waiting, which one merged list cannot say. Two roots may also
    /// hold a folder of the same name (`eli5` does on this machine), and that is
    /// visible only while each root keeps its own list.
    pub(crate) skill_roots: Vec<skill_rs::SkillRoot>,
    pub(crate) skills: Vec<Skill>,
    pub(crate) skill_default_root: String,
    /// `database` / `env` / `default`: which of the three decided the roots. The page
    /// shows it because "the folders are the ones I set" and "these are the built-in
    /// ones" look identical otherwise.
    pub(crate) skill_root_source: &'static str,
    /// The whitelist: approvals the permission gate remembers, one tool plus one
    /// exact target each, read from the `permission_rules` table (ADR-205).
    pub(crate) permission_rules: Vec<PermissionRule>,
    /// The blacklist, plus the stored rows that no longer parse. The problems are
    /// shown on the page: a rule the user believes is enforced, but which the
    /// running tasks silently ignore, is worse than no rule.
    pub(crate) deny_rules: Vec<DenyRule>,
    pub(crate) deny_problems: Vec<String>,
    pub(crate) previews: HashMap<String, Previews>,
    pub(crate) health: Health,
}

/// The five global switches the config page shows, each with the source the panel
/// prints beside it.
///
/// `Default` is the code's own defaults, not zeroes: a shell that failed to open the
/// database still has to say something true about these features, and "0 steps" or
/// "AGENTS.md off" would claim a setting nobody chose. The source says `default`, so
/// the page also says nobody has chosen.
pub(crate) struct ConfigView {
    pub(crate) max_steps: MaxStepsConfig,
    pub(crate) agents_md: AgentsMdConfig,
    pub(crate) permission_mode: PermissionModeConfig,
    pub(crate) translation: TranslationConfig,
    pub(crate) retention: RetentionConfig,
}

impl Default for ConfigView {
    fn default() -> Self {
        Self {
            max_steps: MaxStepsConfig {
                max_steps: dao_rs::DEFAULT_MAX_STEPS,
                source: "default".to_string(),
            },
            agents_md: AgentsMdConfig {
                enabled: true,
                max_bytes: dao_rs::DEFAULT_AGENTS_MD_MAX_BYTES,
                source: "default".to_string(),
            },
            permission_mode: PermissionModeConfig {
                mode: dao_rs::DEFAULT_PERMISSION_MODE.to_string(),
                source: "default".to_string(),
            },
            translation: TranslationConfig {
                model_id: String::new(),
                model_name: String::new(),
                source: "default".to_string(),
            },
            retention: RetentionConfig {
                retention_days: dao_rs::DEFAULT_RETENTION_DAYS,
                source: "default".to_string(),
            },
        }
    }
}

/// The tools page's two network backends. They are not tabs of the config page even
/// though they are `settings` rows: in the source they are tabs of *this* page
/// (`ToolsPage.jsx`), because the question "where does `web_search` go" belongs beside
/// the tool that asks it.
///
/// `Default` names the keyless backend rather than an empty id, so a shell that could
/// not open the database still prints something that could run, and the `default`
/// source says nobody chose it.
pub(crate) struct NetworkBackends {
    pub(crate) search: WebBackendConfig,
    pub(crate) fetch: WebBackendConfig,
}

impl Default for NetworkBackends {
    fn default() -> Self {
        Self {
            search: WebBackendConfig {
                provider: dao_rs::DEFAULT_SEARCH_PROVIDER.to_string(),
                api_key: String::new(),
                base_url: String::new(),
                source: "default".to_string(),
            },
            fetch: WebBackendConfig {
                provider: dao_rs::DEFAULT_FETCH_PROVIDER.to_string(),
                api_key: String::new(),
                base_url: String::new(),
                source: "default".to_string(),
            },
        }
    }
}

/// The web admin's `/api/healthz` answers `ok` whenever the process is serving.
/// A GUI has no socket to fail on, so the equivalent is "the store opened and
/// answered" — which is exactly what loading this page proves.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Health {
    #[default]
    Unavailable,
    Ok,
}

impl Health {
    pub(crate) fn label(self, lang: Lang) -> &'static str {
        match self {
            Health::Ok => tr(lang, "healthOk"),
            Health::Unavailable => tr(lang, "healthUnavailable"),
        }
    }
}

#[derive(Default)]
pub(crate) struct Previews {
    pub(crate) queries: Vec<String>,
    pub(crate) results: Vec<String>,
}

impl Previews {
    pub(crate) fn query(&self) -> String {
        self.queries.join(" ")
    }
}

/// One argument condition being edited: the field name, the matcher kind, and the
/// value — the same three boxes the source's form shows per row.
///
/// Two `InputState`s rather than strings because a row is an input while it is being
/// typed; a `String` copy would be one notify behind the caret. The kind is a chip
/// pair, so it stays a `String`.
pub(crate) struct DenyArgRow {
    pub(crate) field: Entity<InputState>,
    pub(crate) match_kind: String,
    pub(crate) value: Entity<InputState>,
}

impl DenyArgRow {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Shell>, lang: Lang) -> Self {
        Self {
            field: cx.new(|cx| {
                InputState::new(window, cx).placeholder(tr(lang, "denyArgFieldPlaceholder"))
            }),
            match_kind: policy_rs::deny::MATCH_FIXED.to_string(),
            value: cx.new(|cx| {
                InputState::new(window, cx).placeholder(tr(lang, "denyArgValuePlaceholder"))
            }),
        }
    }
}

/// Which chip row a matcher kind click belongs to: the tool's, or one argument's.
///
/// A single handler with a slot, instead of two closures per chip row, because the
/// two rows differ only in where the answer lands.
#[derive(Clone, Copy)]
pub(crate) enum DenyMatchSlot {
    Tool,
    Argument(usize),
}

/// Which picker a name click belongs to: the tool box, or one argument row's field.
#[derive(Clone, Copy)]
pub(crate) enum DenyPickSlot {
    Tool,
    Argument(usize),
}

/// The ten text fields of the provider, model and MCP forms, in one place because
/// they are built together and rebuilt never: the pages are re-rendered on each
/// notify, and an `InputState` local to a render would lose its text.
pub(crate) struct LlmFormInputs {
    pub(crate) provider_name: Entity<InputState>,
    pub(crate) provider_base_url: Entity<InputState>,
    pub(crate) provider_key: Entity<InputState>,
    pub(crate) provider_rpm: Entity<InputState>,
    pub(crate) model_name: Entity<InputState>,
    pub(crate) model_input_tokens: Entity<InputState>,
    pub(crate) model_output_tokens: Entity<InputState>,
    pub(crate) mcp_name: Entity<InputState>,
    pub(crate) mcp_description: Entity<InputState>,
    pub(crate) mcp_target: Entity<InputState>,
}

/// Which panel a save belongs to.
///
/// A save writes one `settings` row, and the five rows are independent — so the
/// result has to name the panel it came from. A single "save failed" line at the top
/// of the page would leave the operator guessing which of five buttons did nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ConfigSection {
    MaxSteps,
    Translation,
    AgentsMd,
    Permission,
    Retention,
}

/// Which chip row a click belongs to.
///
/// The rows differ only in which field they write, which is exactly what an enum can say
/// and a closure cannot without three copies of the same twenty lines. The two memory
/// switches share the helper for the same reason: one control, one place to fix it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ConfigChoice {
    Translation,
    Permission,
    AgentsMdToggle,
    MemoryEnabled,
    MemoryAutoExtract,
}

/// Which shell field a schedule dropdown writes. Four rows, one shape.
#[derive(Clone, Copy)]
pub(crate) enum ScheduleChoice {
    Model,
    Workspace,
    Permission,
    Recurring,
}

/// The skills page's data: stored roots, then the file scan over them.
///
/// One function because two callers need the same answer — the initial load and the
/// reload after a roots write — and because the three fallbacks are an **order**
/// rather than three independent defaults. A reload that rebuilt only part of it
/// would leave the page showing roots from the database and skills from a folder
/// that no longer belongs to them.
pub(crate) struct SkillsLoad {
    pub(crate) roots: Vec<skill_rs::SkillRoot>,
    pub(crate) skills: Vec<skill_rs::Skill>,
    pub(crate) default_root: String,
    pub(crate) source: &'static str,
}

/// Which step the add-skill dialog is showing: the three choices, or one of the
/// three ways to install (`AddSkillDialog.jsx`'s `step` state).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum SkillAddStep {
    #[default]
    Choose,
    Agent,
    Local,
    Github,
}

/// MCP 页连接测试的进行时状态。`None` 是没有层开着。
///
/// 探测在后台线程跑（一次冷 `npx` 可以要一分钟），层先画「连接中…」；线程跑完
/// 按 shell 上的 `mcp_probe_epoch` 回填——那是开始新一轮测试时递增的计数，层已经
/// 被关掉或同一行又测了一轮的迟到结果据此丢弃，不会把旧答案写进新问题。
pub(crate) struct McpProbeState {
    pub(crate) mcp_id: String,
    pub(crate) name: String,
    pub(crate) running: bool,
    pub(crate) result: Option<mcp_probe::McpProbeResult>,
}

/// 工具详情里的测试表单与结果（ADR-101）。
///
/// 每个参数一枚输入实体：`ParameterInput` 的三条分支（枚举/布尔下拉、对象/数组
/// 多行、其余单行）在打开详情时按 schema 选一次，所以切回同一条工具会重新给默认值。
/// `epoch` 与 MCP 探测同一用途：关掉详情或另开一轮后，迟到的后台结果按代号丢弃。
#[derive(Default)]
pub(crate) struct ToolTestState {
    pub(crate) tool: Option<String>,
    pub(crate) fields: Vec<ToolTestField>,
    pub(crate) running: bool,
    pub(crate) result: Option<agent_rs::tool_test::ToolTestResult>,
    pub(crate) input_error: Option<String>,
    pub(crate) confirm: Option<ToolTestPending>,
    pub(crate) epoch: u64,
}

pub(crate) struct ToolTestField {
    pub(crate) param: &'static ToolParam,
    pub(crate) value: ToolTestFieldValue,
}

pub(crate) enum ToolTestFieldValue {
    Input(Entity<InputState>),
    Textarea(Entity<TextareaState>),
    /// 下拉当前值；空串是源里的「（不设置）」选项。
    Choice(String),
}

pub(crate) struct ToolTestPending {
    pub(crate) tool: String,
    pub(crate) arguments: serde_json::Map<String, serde_json::Value>,
}

/// 任务窗口的后台执行与定时刷新状态（ADR-100）。
///
/// 窗口自己发起的任务在 GPUI 后台执行器上跑 `agent_rs::runner::run_prepared_task`；
/// 跑着的时候发送按钮换成停止按钮（源 `TaskComposer` 的 `composerRunning`），而任务行
/// 与当前日志靠一条 `background_executor().timer` 循环每秒重读一次 —— 源是服务端经
/// WebSocket 推帧，桌面窗口没有那条连接。
#[derive(Default)]
pub(crate) struct TaskRuntimeState {
    /// 这个窗口发起、仍未收尾的任务。停止之后清空，但后台线程可能还会跑一会儿才看到
    /// 取消标志。
    pub(crate) active: Option<ActiveTaskRun>,
    /// 运行中刷新循环是否在跑。只在有活着的工作（自己的后台任务或选中的任务还在跑）
    /// 时开着；没活时循环自己把 `polling` 清掉，界面静止时不会每秒醒来一次。
    pub(crate) polling: bool,
    /// 每次启动刷新循环递增的代号；旧循环看到代号变了就退出，避免两次点击叠出两条循环。
    pub(crate) poll_generation: u64,
    /// 运行中的确认 / 提问弹窗状态（ADR-210）。后台线程等在 `PromptBroker` 上，
    /// 这里保存界面当前展示的那一条请求、选项与自由输入框。
    pub(crate) prompt: TaskPromptState,
    /// 确认弹窗的快速刷新循环是否在跑。
    pub(crate) prompt_polling: bool,
    /// 与 `poll_generation` 同义：停止后再开一轮，旧循环自动退出。
    pub(crate) prompt_generation: u64,
}

/// 选中的任务在当前界面语言下的深度思考翻译（ADR-234，对应源
/// `web-admin/src/events/reasoningTranslation.js` 的 hook 状态）。
pub(crate) struct ReasoningTranslationState {
    /// 当前 items 属于哪个任务、哪种语言。
    pub(crate) task_id: String,
    pub(crate) locale: String,
    /// event_id -> 译文；只由数据库里的 event_translations 读回。
    pub(crate) items: HashMap<String, String>,
    pub(crate) translating: bool,
    /// 工具栏状态行的 i18n 键；`None` 不显示。
    pub(crate) notice: Option<&'static str>,
    /// 这一轮是不是用户点击发起的：只有点击才需要念「完成 / 无内容 / 部分延后」。
    pub(crate) manual: bool,
    /// 已经自动请求过的 `task|locale`：轮询重绘不能变成第二次请求。
    pub(crate) auto_key: String,
    pub(crate) polling: bool,
    pub(crate) poll_generation: u64,
    pub(crate) notice_generation: u64,
    /// 「尚未指定翻译模型」模态层是否开着。
    pub(crate) needs_model: bool,
    /// 展开的事件明细里，深度思考页签显示译文还是原文；有译文时默认译文。
    pub(crate) show_translation: bool,
}

impl Default for ReasoningTranslationState {
    fn default() -> Self {
        Self {
            task_id: String::new(),
            locale: String::new(),
            items: HashMap::new(),
            translating: false,
            notice: None,
            manual: false,
            auto_key: String::new(),
            polling: false,
            poll_generation: 0,
            notice_generation: 0,
            needs_model: false,
            show_translation: true,
        }
    }
}

/// 一次由本窗口发起、尚未收尾的后台任务：任务 id 与协作式停止标志。
pub(crate) struct ActiveTaskRun {
    pub(crate) task_id: String,
    pub(crate) cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub(crate) prompts: std::sync::Arc<agent_rs::prompts::PromptBroker>,
}

#[derive(Default)]
pub(crate) struct TaskPromptState {
    pub(crate) permission: Option<PermissionPromptState>,
    pub(crate) question: Option<QuestionPromptState>,
}

pub(crate) struct PermissionPromptState {
    pub(crate) request: agent_rs::prompts::PermissionRequest,
    pub(crate) error: Option<String>,
}

pub(crate) struct QuestionPromptState {
    pub(crate) request: agent_rs::prompts::QuestionRequest,
    /// Question id -> chosen option label, or the free-form sentinel.
    pub(crate) selected: HashMap<String, String>,
    /// One free-form input per question, created when the request arrives.
    pub(crate) notes: HashMap<String, Entity<InputState>>,
    /// Focus subscriptions: the free-form input selecting "Other" is an event.
    pub(crate) _subscriptions: Vec<Subscription>,
    pub(crate) error: Option<String>,
}

/// 任务台会话列里工作区右键菜单的窗口级状态（ADR-112）。
///
/// 源 `SessionTabs.jsx` 的 `wsMenu` 既是弹层也是「点哪一项」的载荷；桌面端弹层
/// 由 gpui-component 的 `ContextMenu` 挂在分组头的元素状态上，开合与位置不经过
/// 这里。这里只放菜单项点下去以后还要跨帧存在的东西：重命名的输入层、查看根路径
/// 的展示层，以及复制根路径后在会话列顶上亮 1600ms 的回执。
#[derive(Default)]
pub(crate) struct WorkspaceMenuState {
    /// 正在重命名的工作区 id；`Some` 时 `workspace_rename_modal` 挂到窗口根上。
    pub(crate) rename_workspace: Option<String>,
    pub(crate) rename_input: Option<Entity<InputState>>,
    pub(crate) rename_subscription: Option<Subscription>,
    pub(crate) rename_error: Option<String>,
    /// 「查看根路径」层：点开时快照 `(工作区名, 根路径)`（源 `rootPathDialog` 同形）；
    /// `None` 就是没有这一层。
    pub(crate) root_view: Option<(String, String)>,
    pub(crate) root_input: Option<Entity<InputState>>,
    /// 复制根路径的回执（源把菜单项文案换成「已复制」1600ms，桌面菜单点完即收，
    /// 改在会话列标题下写同一句）。
    pub(crate) notice: Option<String>,
    /// 回执代号：1600ms 后只有仍是这一轮的回执才被清掉（源 `clearTimeout` 同义）。
    pub(crate) notice_generation: u64,
}

/// 任务台会话列的会话右键菜单与「查看更多」展开状态。
///
/// 源 `SessionTabs.jsx` 的 `menu` 打开「重命名 / 删除会话」两项，重命名是树下的
/// 行内输入（桌面端收进窗口级模态层，与工作区重命名同形）；`expandedGroups`
/// 记录哪些分组点过「查看更多」。
#[derive(Default)]
pub(crate) struct SessionUiState {
    pub(crate) rename_session: Option<String>,
    pub(crate) rename_input: Option<Entity<InputState>>,
    pub(crate) rename_subscription: Option<Subscription>,
    pub(crate) rename_error: Option<String>,
    /// 待确认删除的会话：`(session_id, name)`。
    pub(crate) delete_pending: Option<(String, String)>,
    /// 已展开全部分组行的分组键（工作区 id 或 `__orphan__`）。
    pub(crate) expanded_groups: Vec<String>,
    /// 源 `activeWorkspaceId`：点会话或工作区组头时高亮的那一行。
    pub(crate) active_workspace_id: Option<String>,
    /// 分组头「⋯」菜单这次展开的方向：`false` 向下（`Anchor::TopRight`），`true` 向上
    /// （`Anchor::BottomRight`）。菜单打开时按点击位置与窗口高度算好写进来，只有下方
    /// 放不下才翻上去（ADR-152）。
    pub(crate) group_menu_upward: bool,
}
