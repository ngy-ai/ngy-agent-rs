//! The application shell: one window, a sidebar, and the three pages the web
//! admin used to serve.
//!
//! The overview page reads the same SQLite file the Python server owns, through
//! the read-only `dao-rs` port, so what it shows is the real store rather than a
//! mock. The other two pages are still skeletons.

use chrono::Local;
use dao_rs::{
    Agent, AgentsMdConfig, EventMeta, MaxStepsConfig, McpServer, Memory, MemoryConfig, Model,
    PermissionModeConfig, Provider, RetentionConfig, Schedule, ScheduleRun, Session, Task,
    ToolParam, ToolSpec, TranslationConfig, WebBackendConfig, WebEnv, Workspace,
};
use skill_rs::Skill;
use policy_rs::deny::{DenyArgumentDraft, DenyRule, DenyRuleDraft};
use policy_rs::permission::PermissionRule;
use gpui_kit::component::sidebar::{
    Sidebar, SidebarCollapsible, SidebarGroup, SidebarMenuItem, SidebarToggleButton,
};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::{ActiveTheme as _, Theme, ThemeMode, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, AppContext as _, Bounds, ClickEvent, Context, Div, Entity, InteractiveElement,
    FontWeight, IntoElement, ParentElement as _, Render, ScrollHandle, SharedString, Stateful,
    StatefulInteractiveElement, Styled, Subscription, TaskExt as _, TitlebarOptions,
    WeakEntity, Window, WindowAppearance, WindowBounds, WindowOptions, div, px, size,
};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

mod i18n;

use i18n::{Lang, tr};

/// 可点元素的三种状态，只在一个地方装配（ADR-050）。
///
/// 2026-12-13 的窗口走查里，卡片、表格行、操作按钮、chip 全都没有悬停反馈：鼠标
/// 移上去窗口毫无变化，只有指针形状是线索，而这些元素里有一半连 `cursor_pointer`
/// 都没写。逐个调用点补三行，迟早有一处漏——漏掉的那处不会编译错，也不会测试红，
/// 只会在一周后又变成一条「这里点得动吗」的疑问。
///
/// 所以把三件事收进一个方法：手型（`cursor_pointer`）、悬停底色（`accent`，亮色下
/// `#f5f5f5`——shadcn 里就是「悬停」这个角色）、按下底色（`secondary_active`，
/// `#d4d4d4`，与应用里按下的 secondary 按钮同色）。四种状态都量过：静止 `#ffffff`、
/// 悬停 `#f5f5f5`、展开的详情块 `#e5e5e5`、按下 `#d4d4d4`，互不相等。`click` 是可点
/// 元素唯一该用的装配点，调用点只写一次，不需要再手写 `on_click`。
///
/// 只实现在 `Stateful<Div>`（即 `.id()` 之后的 `div()`）上：悬停与按下态都由元素
/// 自己的交互状态驱动，没有 id 的元素拿不到按下态，与其给一个只有一半效果的方法，
/// 不如让类型系统要求先给一个 id。
///
/// 不改变字色的原因：`text_color` 由各元素自己决定（状态徽标、危险按钮、只读灰
/// 各有各的），悬停时统一改字色会把「这个按钮是危险的」这类信息盖掉。
trait ClickTo {
    /// 手型 + 悬停 + 按下 + 点击，一次装好。
    fn click(
        self,
        theme: &Theme,
        listener: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self;
}

impl ClickTo for Stateful<Div> {
    fn click(
        self,
        theme: &Theme,
        listener: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.cursor_pointer()
            .hover(|style| style.bg(theme.accent))
            .active(|style| style.bg(theme.secondary_active))
            .on_click(listener)
    }
}

/// 外观三态：跟随系统、固定浅色、固定深色（ADR-051）。
///
/// 为什么默认是 `System`：`gpui_component::theme::init` 里写死了
/// `Theme::change(ThemeMode::Light, …)`，所以应用在深色桌面上也一直是白的——那不是
/// 「浅色是默认」，是没人问过系统。Windows 后端在窗口创建时用
/// `UISettings.GetColorValue(Foreground)` 读真实值（`gpui-fast-windows/src/util.rs`），
/// 系统广播 `WM_SETTINGCHANGE("ImmersiveColorSet")` 时还会把新值推出来
/// （`events.rs` 的 `handle_system_theme_changed`），所以「跟随」两端都是平台给的，
/// 不需要自己读注册表。
///
/// 手动选过之后本次运行不再跟随：用户刚点了「深色」，系统恰好在这时广播一次变化就
/// 把界面掀回去，是最难受的一种「智能」。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ThemeChoice {
    System,
    Light,
    Dark,
}

impl ThemeChoice {
    /// 点一下往下走：跟随系统 → 浅色 → 深色 → 跟随系统。
    ///
    /// 循环而不是两态，是因为「回到跟随系统」得有个入口；脚注写的是**当前值**，
    /// 所以走到哪一步是看得见的，不是三个猜谜按钮。
    fn next(self) -> Self {
        match self {
            Self::System => Self::Light,
            Self::Light => Self::Dark,
            Self::Dark => Self::System,
        }
    }

    /// 侧栏脚下那行字的后半句。
    fn label(self, lang: Lang) -> &'static str {
        match self {
            Self::System => tr(lang, "guiFollowSystem"),
            Self::Light => tr(lang, "themeLight"),
            Self::Dark => tr(lang, "themeDark"),
        }
    }

    /// 要装哪一套主题。`System` 的答案只有窗口知道，所以由调用方传进来。
    fn mode(self, system: WindowAppearance) -> ThemeMode {
        match self {
            Self::System => match system {
                WindowAppearance::Dark | WindowAppearance::VibrantDark => ThemeMode::Dark,
                WindowAppearance::Light | WindowAppearance::VibrantLight => ThemeMode::Light,
            },
            Self::Light => ThemeMode::Light,
            Self::Dark => ThemeMode::Dark,
        }
    }

    /// 落盘的写法：固定的英文词，不用 `Debug` 的名字——`Debug` 不是格式，改一次变体名
    /// 就会悄悄读不回自己写的文件（ADR-054）。
    fn saved(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    /// 从盘上读回来。认不出的值落到「跟随系统」——那是这条设置的默认，也是唯一不需要
    /// 再解释的状态。
    fn from_saved(text: &str) -> Self {
        match text {
            "light" => Self::Light,
            "dark" => Self::Dark,
            _ => Self::System,
        }
    }
}

/// 窗口自己的两档偏好：外观与语言（ADR-054 / ADR-061）。
///
/// 合成一个结构而不是两个文件：两件事的读取时机完全相同（首帧之前），写的时候也必须
/// 一起写——分成两份文件就会出现「换了语言、外观丢了」这种只在磁盘满的时候发作的错。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct UiPrefs {
    theme: ThemeChoice,
    lang: Lang,
}

impl UiPrefs {
    /// 第一次启动（没有文件）时的默认：跟随系统外观、系统语言。
    fn fallback() -> Self {
        Self {
            theme: ThemeChoice::System,
            lang: i18n::from_os(),
        }
    }

    fn load() -> Self {
        let mut prefs = match ui_state_path() {
            Some(path) => read_ui_prefs(&path),
            None => Self::fallback(),
        };
        // `NGY_LANG` 盖过盘上的选择（与 `NGY_DB` / `NGY_UI` 同一个规矩）：它说的是
        // 「这一次跑成哪种语言」，文件说的是「以后默认哪种」。截图和走查靠这条钉住一档。
        if let Some(lang) = i18n::forced() {
            prefs.lang = lang;
        }
        prefs
    }
}

/// 偏好文件长这样：`{"theme":"dark","lang":"zh-TW"}`。
///
/// 一个键也写成对象，因为下一件要记的偏好（窗口尺寸、上次停在那一页）迟早会来，换格式
/// 就要迁移；而多一层花括号是免费的。旧的只有 `theme` 的那份照样读得动：缺 `lang` 就
/// 落到系统语言。
fn ui_prefs_state(prefs: UiPrefs) -> String {
    format!(
        "{{\"theme\":\"{}\",\"lang\":\"{}\"}}\n",
        prefs.theme.saved(),
        prefs.lang.code()
    )
}

/// 读回偏好。字段坏掉只影响它自己：`theme` 认不出就跟随系统，`lang` 认不出就系统语言，
/// 整份不是 JSON 就都回默认——这是启动路径上最不重要的一件事，不该拦住窗口。
fn ui_prefs_from_state(text: &str) -> UiPrefs {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else {
        return UiPrefs::fallback();
    };
    let field = |name: &str| value.get(name).and_then(serde_json::Value::as_str);
    UiPrefs {
        theme: field("theme")
            .map(ThemeChoice::from_saved)
            .unwrap_or(ThemeChoice::System),
        lang: field("lang").map(Lang::from_saved).unwrap_or_else(i18n::from_os),
    }
}

/// The source app's sidebar, verbatim: four groups, fourteen entries
/// (`web-admin/src/components/shell/navigation.js`). Coding mode is absent on
/// purpose — the web admin opens it from a workspace's menu, not from a menu
/// entry, so it gets an entry once the workspaces page exists to open it from.
/// 侧栏四组。第一项是**语言包键**（`navGroupWorkspace` 等）而不是组名：分组标题也要
/// 跟着语言换，而 `SidebarGroup` 只在建的时候收一次字符串（ADR-061）。
const NAV_GROUPS: [(&str, &[Page]); 4] = [
    (
        "navGroupWorkspace",
        &[Page::Overview, Page::Tasks, Page::Schedules, Page::Workspaces],
    ),
    (
        "navGroupBuild",
        &[Page::Agents, Page::Tools, Page::Skills, Page::Memories, Page::Mcp],
    ),
    ("navGroupModels", &[Page::Models, Page::Providers]),
    (
        "navGroupSystem",
        &[Page::Config, Page::Permissions, Page::Denylist],
    ),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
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
}

impl Page {
    /// The strings are the `zh-CN.json` values the source app shows, so the same
    /// entry reads the same in both.
    /// 菜单与页面标题用的是同一个键：侧栏点「概览」进去，标题就是「概览」，两处必须
    /// 一起换（`menuOverview` 在六份语言包里都有）。
    fn label(self, lang: Lang) -> &'static str {
        tr(lang, self.label_key())
    }

    fn label_key(self) -> &'static str {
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
        }
    }

    fn id(self) -> &'static str {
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
        }
    }

    /// 标题下面那一行。原 Web 端这些句子散在各页的 `*ManagerHint` 里，措辞比这里长；
    /// 窗口这几句是重写时收短过的，所以它们进的是语言包的 `guiSummary*` 那批键
    /// （ADR-061），不是去复用 `*ManagerHint`——复用会让中文界面也换一遍句子。
    fn summary(self, lang: Lang) -> &'static str {
        tr(lang, self.summary_key())
    }

    fn summary_key(self) -> &'static str {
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
        }
    }
}

/// The tools page's three tabs, from `ToolsPage.jsx`: the inventory, and the two
/// network backends. They are tabs rather than two more sidebar entries because the
/// source advertises one "tools" entry — and because "where does `web_search` go"
/// only makes sense beside the tool that asks it.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum ToolsTab {
    #[default]
    Catalog,
    WebSearch,
    WebFetch,
}

impl ToolsTab {
    const ALL: [ToolsTab; 3] = [ToolsTab::Catalog, ToolsTab::WebSearch, ToolsTab::WebFetch];

    /// The `zh-CN.json` values: `toolManagerTitle` / `menuWebSearch` / `menuWebFetch`.
    fn label(self) -> &'static str {
        match self {
            ToolsTab::Catalog => "工具管理",
            ToolsTab::WebSearch => "联网搜索",
            ToolsTab::WebFetch => "网页抓取",
        }
    }

    fn id(self) -> &'static str {
        match self {
            ToolsTab::Catalog => "tools-tab-catalog",
            ToolsTab::WebSearch => "tools-tab-websearch",
            ToolsTab::WebFetch => "tools-tab-webfetch",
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
struct OverviewData {
    workspaces: Vec<Workspace>,
    sessions: Vec<Session>,
    tasks: Vec<Task>,
    agents: Vec<Agent>,
    tools: usize,
    models: Vec<Model>,
    providers: Vec<Provider>,
    mcp_servers: Vec<McpServer>,
    /// The memory library and the four switches the page shows beside it. They are
    /// loaded with everything else: 19 notes is a few kilobytes, not the 2 MB a log
    /// costs, so there is no reason to defer them.
    memories: Vec<Memory>,
    memory_config: MemoryConfig,
    /// The global-config page's five switches. They are loaded with everything else:
    /// five settings rows and one model-name lookup, not a per-page request.
    config: ConfigView,
    /// The tools page's two network backends. Same shape as the five switches: a
    /// value plus the source that decided it, because "the backend I chose" and
    /// "whatever `.env` happens to say" look identical in a dropdown.
    network: NetworkBackends,
    /// The scheduled-task console's three read models: the definitions, the runs
    /// in flight, and each definition's latest run. They are loaded with the page
    /// because they are a handful of rows; only the per-schedule history is read on
    /// demand, the way the source's `fetchScheduleRuns` reads it when a schedule is
    /// selected.
    schedules: Vec<Schedule>,
    running_runs: Vec<ScheduleRun>,
    latest_runs: HashMap<String, ScheduleRun>,
    /// What the manual trigger would refuse, per schedule: the sentence its run
    /// history would carry if it fired. This window has no executor, so it answers
    /// that question instead of firing (ADR-041) — and a broken schedule is exactly
    /// what an unattended 09:00 fire would hide until someone read the history.
    schedule_blockers: HashMap<String, String>,
    /// The skills library: roots after normalization, each root's folders, and which
    /// root is the default. The roots are kept apart from the skills because an empty
    /// root is a fact worth showing — "E:\...\data\skills, 0 个技能" says the folder is
    /// configured and waiting, which one merged list cannot say. Two roots may also
    /// hold a folder of the same name (`eli5` does on this machine), and that is
    /// visible only while each root keeps its own list.
    skill_roots: Vec<skill_rs::SkillRoot>,
    skills: Vec<Skill>,
    skill_default_root: String,
    /// `database` / `env` / `default`: which of the three decided the roots. The page
    /// shows it because "the folders are the ones I set" and "these are the built-in
    /// ones" look identical otherwise.
    skill_root_source: &'static str,
    /// The whitelist: approvals the permission gate remembers, one tool plus one
    /// exact target each. It is a JSON file beside the database, not a table, so it
    /// is read next to the store rather than through it. `present` separates "no
    /// approvals yet" from "no file at all" — the source's `_read()` treats both as
    /// "no rules", but only one of them means the gate has never been answered.
    permission_rules: Vec<PermissionRule>,
    permission_rules_path: String,
    permission_rules_present: bool,
    /// The blacklist, plus the entries the file's own parser dropped. The problems
    /// are shown on the page: a rule the user believes is enforced, but which the
    /// running tasks silently ignore, is worse than no rule.
    deny_rules: Vec<DenyRule>,
    deny_problems: Vec<String>,
    deny_path: String,
    deny_present: bool,
    previews: HashMap<String, Previews>,
    health: Health,
}

/// The five global switches the config page shows, each with the source the panel
/// prints beside it.
///
/// `Default` is the code's own defaults, not zeroes: a shell that failed to open the
/// database still has to say something true about these features, and "0 steps" or
/// "AGENTS.md off" would claim a setting nobody chose. The source says `default`, so
/// the page also says nobody has chosen.
struct ConfigView {
    max_steps: MaxStepsConfig,
    agents_md: AgentsMdConfig,
    permission_mode: PermissionModeConfig,
    translation: TranslationConfig,
    retention: RetentionConfig,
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
struct NetworkBackends {
    search: WebBackendConfig,
    fetch: WebBackendConfig,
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
enum Health {
    #[default]
    Unavailable,
    Ok,
}

impl Health {
    fn label(self) -> &'static str {
        match self {
            Health::Ok => "正常",
            Health::Unavailable => "不可用",
        }
    }
}

#[derive(Default)]
struct Previews {
    queries: Vec<String>,
    results: Vec<String>,
}

impl Previews {
    fn query(&self) -> String {
        self.queries.join(" ")
    }
}

/// One argument condition being edited: the field name, the matcher kind, and the
/// value — the same three boxes the source's form shows per row.
///
/// Two `InputState`s rather than strings because a row is an input while it is being
/// typed; a `String` copy would be one notify behind the caret. The kind is a chip
/// pair, so it stays a `String`.
struct DenyArgRow {
    field: Entity<InputState>,
    match_kind: String,
    value: Entity<InputState>,
}

impl DenyArgRow {
    fn new(window: &mut Window, cx: &mut Context<Shell>) -> Self {
        Self {
            field: cx.new(|cx| {
                InputState::new(window, cx).placeholder("参数名，如 command")
            }),
            match_kind: policy_rs::deny::MATCH_FIXED.to_string(),
            value: cx.new(|cx| {
                InputState::new(window, cx).placeholder("要拒绝的完整值，或正则表达式")
            }),
        }
    }
}

/// Which chip row a matcher kind click belongs to: the tool's, or one argument's.
///
/// A single handler with a slot, instead of two closures per chip row, because the
/// two rows differ only in where the answer lands.
#[derive(Clone, Copy)]
enum DenyMatchSlot {
    Tool,
    Argument(usize),
}

/// Which picker a name click belongs to: the tool box, or one argument row's field.
#[derive(Clone, Copy)]
enum DenyPickSlot {
    Tool,
    Argument(usize),
}

/// The tool names the blacklist form's exact-match picker offers.
///
/// `DenyListManager.jsx`:
///
/// ```js
/// const toolNames = (tools || []).map((item) => item.name).filter(Boolean)
/// const exactChoices = tool && !toolNames.includes(tool) ? [tool, ...toolNames] : toolNames
/// ```
///
/// A value the registry does not know — typed as a pattern and then switched to exact,
/// or left behind by a hand-edited file — is kept at the head of the list instead of
/// being dropped, so switching the matcher never silently rewrites what the operator
/// wrote. The list itself is the same in both match kinds; only the control differs
/// (`deny_pick_tool`).
fn deny_tool_choices(tool: &str, names: &[&'static str]) -> Vec<String> {
    let mut choices: Vec<String> = names.iter().map(|name| name.to_string()).collect();
    if !tool.is_empty() && !names.contains(&tool) {
        choices.insert(0, tool.to_string());
    }
    choices
}

/// `pickTool`: the picker replaces the text box only when there is something to pick.
///
/// A regex stays free text — a pattern is not a name, and offering 32 `<option>`s for
/// `^computer_` would be offering the wrong control.
fn deny_pick_tool(tool_match: &str, choices: &[String]) -> bool {
    tool_match == policy_rs::deny::MATCH_FIXED && !choices.is_empty()
}

/// The argument names the form offers for a tool: the schema's `properties` keys.
///
/// `selectedTool` is looked up by name alone (`toolNames.includes(tool)`) with no
/// regard for the match kind, so a regex that happens to spell a registered name —
/// `grep`, which as a pattern matches exactly that one tool — does offer its
/// arguments. An unknown name has no schema, and that empty answer is what turns the
/// field back into a text box.
fn deny_parameter_names(tool: &str) -> &'static [ToolParam] {
    dao_rs::TOOLS
        .iter()
        .find(|spec| spec.name == tool)
        .map_or(&[], |spec| spec.params)
}

/// One argument row's picker: the declared names, with an undeclared value kept at
/// the head so a stale name stays visible instead of blanking mid-edit.
///
/// ```js
/// fieldChoices = parameterNames.length > 0
///   ? (item.field && !parameterNames.includes(item.field) ? [item.field, ...parameterNames] : parameterNames)
///   : []
/// ```
///
/// The empty answer is the third branch above, and it means "no schema, no picker".
fn deny_field_choices(field: &str, declared: &[ToolParam]) -> Vec<String> {
    // The outer branch of that ternary is `parameterNames.length > 0`: a tool without
    // a schema has no picker, and the current value is not offered as one either.
    if declared.is_empty() {
        return Vec::new();
    }
    let mut choices: Vec<String> = declared
        .iter()
        .map(|param| param.name.to_string())
        .collect();
    if !field.is_empty() && !declared.iter().any(|param| param.name == field) {
        choices.insert(0, field.to_string());
    }
    choices
}

/// What `chooseTool` does to the draft's argument rows when a different tool is
/// picked: a name the new tool does not declare is cleared, not removed, so the row
/// stays where the operator put it and the value box keeps its contents.
///
/// A tool that declares nothing leaves every row alone. Clearing them all — the
/// obvious reading of "the new tool has no parameters" — would erase work that
/// switching back does not bring back, which is why the source returns early.
fn deny_prune_fields(fields: &[String], declared: &[ToolParam]) -> Vec<String> {
    if declared.is_empty() {
        return fields.to_vec();
    }
    fields
        .iter()
        .map(|field| {
            if declared.iter().any(|param| param.name == field.as_str()) {
                field.clone()
            } else {
                String::new()
            }
        })
        .collect()
}

fn deny_matcher_row(
    theme: &Theme,
    current: &str,
    prefix: impl Into<SharedString>,
    slot: DenyMatchSlot,
    weak: WeakEntity<Shell>,
) -> AnyElement {
    const KINDS: [(&str, &str); 2] = [("fixed", "精确"), ("regex", "正则")];
    let prefix: SharedString = prefix.into();
    let mut chips = h_flex().gap_1();
    for (kind, label) in KINDS {
        let target = weak.clone();
        let slot = match slot {
            DenyMatchSlot::Tool => DenyMatchSlot::Tool,
            DenyMatchSlot::Argument(index) => DenyMatchSlot::Argument(index),
        };
        let active = current == kind;
        chips = chips.child(
            div()
                .id(SharedString::from(format!("{prefix}-{kind}")))                .px_2()
                .py_1()
                .rounded_md()
                .border_1()
                .border_color(if active { theme.primary } else { theme.border })
                .text_color(if active {
                    theme.primary
                } else {
                    theme.muted_foreground
                })
                .text_xs()
                .cursor_pointer()
                .child(label)
                .click(theme, move |_, _, app| {
                    let _ = target.update(app, |this, cx| {
                        match slot {
                            DenyMatchSlot::Tool => this.deny_tool_match = kind.to_string(),
                            DenyMatchSlot::Argument(index) => {
                                if let Some(row) = this.deny_args.get_mut(index) {
                                    row.match_kind = kind.to_string();
                                }
                            }
                        }
                        cx.notify();
                    });
                }),
        );
    }
    chips.into_any_element()
}

/// One name the form offers, as a chip — the port's translation of a `<select>`'s
/// `<option>`, the same way the whitelist page turned its tool `<select>` into
/// counting chips (ADR-044). A closed dropdown hides 32 names; a chip row shows them.
///
/// `name` is what gets written into the field, `label` what it reads as; they differ
/// only for the empty choice, which the source spells as `<option value="">`.
fn deny_name_chip(
    theme: &Theme,
    prefix: &str,
    name: &str,
    label: &str,
    active: bool,
    slot: DenyPickSlot,
    weak: WeakEntity<Shell>,
) -> AnyElement {
    let target = weak;
    let value = name.to_string();
    let id = format!("{prefix}-{}", if name.is_empty() { "none" } else { name });
    div()
        .id(SharedString::from(id))
        .px_2()
        .py_1()
        .rounded_md()
        .border_1()
        .border_color(if active { theme.primary } else { theme.border })
        .text_color(if active {
            theme.primary
        } else {
            theme.muted_foreground
        })
        .text_xs()
        .cursor_pointer()
        .child(label.to_string())
        .click(theme, move |_, window, app| {
            let value = value.clone();
            let _ = target.update(app, |this, cx| {
                this.pick_deny_name(value, slot, window, cx);
            });
        })
        .into_any_element()
}

/// The database the Python server writes. `NGY_DB` overrides it for a checkout
/// that keeps its data somewhere else.
fn database_path() -> PathBuf {
    if let Ok(path) = std::env::var("NGY_DB") {
        return PathBuf::from(path);
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("ngy-py-agent")
        .join("monitor_tasks.db")
}

/// 窗口自己的偏好存在这里，而不是数据库里。
///
/// 数据库是 Python 端写的真身：桌面壳默认只读打开（ADR-028 的 `--write` 只管源数据），
/// 也没有权利往里塞自己的行。`%APPDATA%` 是「这一份用户」的地方，换个 Windows 账户就
/// 该有自己的一套外观。`NGY_UI` 覆盖路径，与 `NGY_DB` 同一个形状。
const UI_STATE_FILE: &str = "ui.json";

fn ui_state_path() -> Option<PathBuf> {
    if let Ok(path) = std::env::var("NGY_UI") {
        return Some(PathBuf::from(path));
    }
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from))
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))?;
    Some(base.join("ngy-rust-agent").join(UI_STATE_FILE))
}

fn read_ui_prefs(path: &Path) -> UiPrefs {
    match std::fs::read_to_string(path) {
        Ok(text) => ui_prefs_from_state(&text),
        Err(_) => UiPrefs::fallback(),
    }
}

/// 存偏好，尽力而为：写不进去（只读的 `%APPDATA%`、路径被占）时窗口照常工作，只是下次
/// 启动回到默认。不弹错误——失败的是「记住」，不是用户刚要求的那件事。
fn save_ui_prefs(prefs: UiPrefs) {
    let Some(path) = ui_state_path() else { return };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(&path, ui_prefs_state(prefs));
}

/// The four fields the new-schedule form collects.
///
/// `prompt` is a `TextareaState`: a scheduled prompt is a paragraph, and a
/// single-line field would hide everything after the first screenful. The other
/// three are one-line; no IME work is done by hand, so composition survives.
fn schedule_inputs(
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> (
    Entity<InputState>,
    Entity<InputState>,
    Entity<TextareaState>,
    Entity<InputState>,
) {
    let name = cx.new(|cx| {
        InputState::new(window, cx).placeholder("名称（留空则取提示词首行，最多 40 字）")
    });
    let cron = cx.new(|cx| {
        InputState::new(window, cx).placeholder("cron：分 时 日 月 周，例如 0 9 * * *")
    });
    let prompt = cx.new(|cx| TextareaState::new(window, cx).placeholder("每次运行要执行的提示词"));
    let agent = cx.new(|cx| InputState::new(window, cx).placeholder("智能体 id（留空用 build）"));
    (name, cron, prompt, agent)
}

/// The note form's three text fields, one per column a person writes.
///
/// The name is a `InputState` and not a slug preview: the route is what slugs it, and
/// showing a normalised copy would let the operator believe an invalid name was fine.
fn memory_inputs(
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> (Entity<InputState>, Entity<InputState>, Entity<TextareaState>) {
    let name = cx.new(|cx| {
        InputState::new(window, cx).placeholder("名称：保存同一个名称会替换旧内容")
    });
    let description = cx.new(|cx| {
        InputState::new(window, cx).placeholder("一行描述（用于提示词索引，可留空）")
    });
    let body = cx.new(|cx| TextareaState::new(window, cx).placeholder("正文"));
    (name, description, body)
}

/// The agent editor's four text fields.
///
/// The tool and skill selections are not inputs: they are chips over a known list
/// (`agent_tools` / `agent_skills` on the shell), because `tool_names` is matched
/// against registered names at run time and a typo there is a tool that silently
/// never runs.
fn agent_inputs(
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> (
    Entity<InputState>,
    Entity<InputState>,
    Entity<InputState>,
    Entity<TextareaState>,
) {
    let name = cx.new(|cx| InputState::new(window, cx).placeholder("名称（必填，120 字内）"));
    let icon =
        cx.new(|cx| InputState::new(window, cx).placeholder("图标键，如 wrench（可留空）"));
    let description = cx.new(|cx| {
        InputState::new(window, cx).placeholder("一行说明，显示在智能体名字下面（可留空）")
    });
    let prompt = cx.new(|cx| TextareaState::new(window, cx).placeholder("系统提示词"));
    (name, icon, description, prompt)
}

/// The three skills `agent/modes.py::SKILLS` registers, in its order.
///
/// A skill contributes an instruction block to the system prompt, and the runtime
/// resolves `skill_names` against **this** namespace only (`if name in SKILLS`). The
/// library folders the skills page lists are not part of it, which is why the editor
/// offers these three and merely keeps any other stored name visible.
const BUILTIN_SKILLS: [(&str, &str); 3] = [
    ("step_by_step", "Step-by-step reasoning"),
    ("self_reflect", "Self-reflection"),
    ("cite_sources", "Cite sources"),
];

/// The ten text fields of the provider, model and MCP forms, in one place because
/// they are built together and rebuilt never: the pages are re-rendered on each
/// notify, and an `InputState` local to a render would lose its text.
struct LlmFormInputs {
    provider_name: Entity<InputState>,
    provider_base_url: Entity<InputState>,
    provider_key: Entity<InputState>,
    provider_rpm: Entity<InputState>,
    model_name: Entity<InputState>,
    model_input_tokens: Entity<InputState>,
    model_output_tokens: Entity<InputState>,
    mcp_name: Entity<InputState>,
    mcp_description: Entity<InputState>,
    mcp_target: Entity<InputState>,
}

fn llm_form_inputs(window: &mut Window, cx: &mut Context<Shell>) -> LlmFormInputs {
    LlmFormInputs {
        provider_name: cx.new(|cx| {
            InputState::new(window, cx).placeholder("显示名，如 本地 Ollama（必填，120 字内）")
        }),
        provider_base_url: cx
            .new(|cx| InputState::new(window, cx).placeholder("https://…（留空用协议默认端点）")),
        // The key is never read back — an edit that leaves this empty keeps the
        // stored one, and the clear chip is the only way to empty it (ADR-037).
        provider_key: cx
            .new(|cx| InputState::new(window, cx).placeholder("API Key（留空表示不改动）")),
        provider_rpm: cx.new(|cx| {
            InputState::new(window, cx).placeholder("每分钟请求数，0 表示不限（上限 6000）")
        }),
        model_name: cx.new(|cx| {
            InputState::new(window, cx).placeholder("模型名，如 qwen3:0.6b（必填，200 字内）")
        }),
        model_input_tokens: cx
            .new(|cx| InputState::new(window, cx).placeholder("输入上限，0 表示未知")),
        model_output_tokens: cx
            .new(|cx| InputState::new(window, cx).placeholder("输出上限，0 表示未知")),
        mcp_name: cx
            .new(|cx| InputState::new(window, cx).placeholder("服务名（必填，200 字内）")),
        mcp_description: cx
            .new(|cx| InputState::new(window, cx).placeholder("一句话说明它提供什么（可留空）")),
        mcp_target: cx.new(|cx| {
            InputState::new(window, cx).placeholder("命令（stdio）或 URL（sse / http）")
        }),
    }
}

/// The three manager tables' search boxes.
///
/// The source gives each page one `ManagerSearch`: an input, a clear button and a
/// `matched/total` count — no scope dropdown, unlike the skills and memories pages.
/// The placeholders are the source's own sentences (`providerSearchPlaceholder` …),
/// which is also the only thing that says what the box reads without opening it.
fn manager_search_inputs(
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> (
    Entity<InputState>,
    Entity<InputState>,
    Entity<InputState>,
    [Subscription; 3],
) {
    let provider = cx.new(|cx| InputState::new(window, cx).placeholder("搜索名称、协议或地址"));
    let model = cx.new(|cx| InputState::new(window, cx).placeholder("搜索名称、Provider 或协议"));
    let mcp = cx.new(|cx| {
        InputState::new(window, cx).placeholder("搜索名称、描述、传输方式或目标")
    });
    let subscriptions = [
        cx.subscribe(&provider, |_, _, _: &InputEvent, cx| cx.notify()),
        cx.subscribe(&model, |_, _, _: &InputEvent, cx| cx.notify()),
        cx.subscribe(&mcp, |_, _, _: &InputEvent, cx| cx.notify()),
    ];
    (provider, model, mcp, subscriptions)
}

/// 智能体页与工作区页的搜索框。
///
/// 源里这两页也各有一个 `ManagerSearch`，与三张表用的是同一个组件；占位符同样取自
/// `zh-CN.json`（`agentSearchPlaceholder` = 「搜索名称、描述、工具或技能」，
/// `workspaceSearchPlaceholder` = 「搜索名称或根路径」），所以读它的人不必先打开筛选
/// 逻辑才知道能搜什么。
fn agent_workspace_search_inputs(
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> (Entity<InputState>, Entity<InputState>, [Subscription; 2]) {
    let agent =
        cx.new(|cx| InputState::new(window, cx).placeholder("搜索名称、描述、工具或技能"));
    let workspace = cx.new(|cx| InputState::new(window, cx).placeholder("搜索名称或根路径"));
    let subscriptions = [
        cx.subscribe(&agent, |_, _, _: &InputEvent, cx| cx.notify()),
        cx.subscribe(&workspace, |_, _, _: &InputEvent, cx| cx.notify()),
    ];
    (agent, workspace, subscriptions)
}

/// 工具页的搜索框。占位符是 `zh-CN.json` 的 `toolSearchPlaceholder`：源页面
/// 明说能搜的是「工具名、描述或智能体」，四种语料（两种语言的描述、使用它的
/// 智能体）都在这一句里露出了名字。
fn tool_search_input(window: &mut Window, cx: &mut Context<Shell>) -> (Entity<InputState>, Subscription) {
    let search = cx.new(|cx| InputState::new(window, cx).placeholder("搜索工具名、描述或智能体"));
    let subscription = cx.subscribe(&search, |_, _, _: &InputEvent, cx| cx.notify());
    (search, subscription)
}

/// The config page's three numbers, seeded with the values the loaders answered.
///
/// `default_value` rather than `placeholder`: a placeholder is grey text that looks
/// like a hint and saves nothing, while these fields are the actual value an operator
/// confirms or changes. The bounds are enforced by the setters, so the fields only
/// carry text — a second copy of the ranges here would be a second place to drift.
fn config_inputs(
    window: &mut Window,
    cx: &mut Context<Shell>,
    config: &ConfigView,
) -> (Entity<InputState>, Entity<InputState>, Entity<InputState>) {
    let steps = cx.new(|cx| {
        InputState::new(window, cx)
            .default_value(config.max_steps.max_steps.to_string())
            .placeholder("1–10000")
    });
    let bytes = cx.new(|cx| {
        InputState::new(window, cx)
            .default_value(config.agents_md.max_bytes.to_string())
            .placeholder("1024–1048576")
    });
    let days = cx.new(|cx| {
        InputState::new(window, cx)
            .default_value(config.retention.retention_days.to_string())
            .placeholder("0 表示保留全部")
    });
    (steps, bytes, days)
}

/// Which panel a save belongs to.
///
/// A save writes one `settings` row, and the five rows are independent — so the
/// result has to name the panel it came from. A single "save failed" line at the top
/// of the page would leave the operator guessing which of five buttons did nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ConfigSection {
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
enum ConfigChoice {
    Translation,
    Permission,
    AgentsMdToggle,
    MemoryEnabled,
    MemoryAutoExtract,
}

/// Whether the window was asked to write.
///
/// A flag rather than a preference because the source of truth is the database the
/// Python server still owns: read-only has to be the default, and turning it on
/// has to be a deliberate act at launch.
fn write_requested() -> bool {
    if std::env::args().skip(1).any(|argument| argument == "--write") {
        return true;
    }
    matches!(
        std::env::var("NGY_ALLOW_WRITE").as_deref(),
        Ok("1") | Ok("true") | Ok("TRUE")
    )
}

/// Open the database the way the window was asked to.
///
/// Read-write only after a backup succeeds. A failed backup is not a reason to
/// exit: it is a reason to stay read-only, because writing without one is exactly
/// what the check exists to prevent.
fn open_store(
    path: &Path,
) -> Result<(dao_rs::Store, bool, Option<String>, Option<String>), String> {
    let open_read_only = || {
        dao_rs::Store::open_read_only(path)
            .map_err(|error| format!("无法打开 {}：{error}", path.display()))
    };
    if !write_requested() {
        return Ok((open_read_only()?, false, None, None));
    }
    let store = dao_rs::Store::open(path)
        .map_err(|error| format!("无法以可写方式打开 {}：{error}", path.display()))?;
    match backup_database(&store, path) {
        Ok(target) => Ok((store, true, Some(target.display().to_string()), None)),
        Err(error) => Ok((
            open_read_only()?,
            false,
            None,
            Some(format!("备份失败，已退回只读模式：{error}")),
        )),
    }
}

/// Put a copy of the database beside itself, named for the moment it was taken.
///
/// The directory is `<db dir>/backups` so the copy travels with the file it
/// protects. Nothing is pruned here: a backup that silently disappears is not a
/// backup, and the user can see the folder.
fn backup_database(store: &dao_rs::Store, path: &Path) -> Result<PathBuf, String> {
    let directory = path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("backups");
    std::fs::create_dir_all(&directory)
        .map_err(|error| format!("创建 {} 失败：{error}", directory.display()))?;
    let stem = path
        .file_stem()
        .and_then(|name| name.to_str())
        .unwrap_or("monitor_tasks");
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S-%3f");
    let target = directory.join(format!("{stem}-{stamp}.db"));
    store
        .backup_to(&target)
        .map_err(|error| format!("写入 {} 失败：{error}", target.display()))?;
    Ok(target)
}


/// The three labels of the header button, as a function so a test can check that the
/// wording never claims "新建" while the form is editing a row.
fn schedule_button_label(open: bool, editing: bool) -> &'static str {
    if !open {
        "新建定时任务"
    } else if editing {
        "收起编辑"
    } else {
        "收起新建"
    }
}

/// Which shell field a chip row writes. Four rows, one shape.
#[derive(Clone, Copy)]
enum ScheduleChoice {
    Model,
    Workspace,
    Permission,
    Recurring,
}

/// One chip row for an optional binding.
///
/// All four are "pick one of these" over an `Option<String>`, so they are painted by the
/// same function: `None` is whatever that binding calls its default — the followed
/// model, no workspace, the global permission mode, fire once. Three of them are ids and
/// the fourth is the literal `"period"`; the mapping to the shell's `bool` lives in the
/// click handler, which keeps the row itself unaware of which one it is.
///
/// Chips rather than a `<select>` for the same reason the memory scope uses them: the
/// window has room to show every option, and the current one stays visible without a
/// click.
fn schedule_choice_row(
    theme: &Theme,
    label: &'static str,
    field: ScheduleChoice,
    current: Option<&str>,
    options: &[(Option<String>, String)],
    weak: WeakEntity<Shell>,
) -> AnyElement {
    let mut chips = h_flex().flex_wrap().gap_1();
    for (index, (value, text)) in options.iter().enumerate() {
        let target = weak.clone();
        let picked = value.clone();
        let active = current == value.as_deref();
        chips = chips.child(
            div()
                .id(SharedString::from(format!("choice-{label}-{index}")))
                .px_2()
                .py_1()
                .rounded_md()
                .border_1()
                .border_color(if active { theme.primary } else { theme.border })
                .text_color(if active {
                    theme.primary
                } else {
                    theme.muted_foreground
                })
                .text_xs()
                .cursor_pointer()
                .child(text.clone())
                .click(theme, move |_, _, app| {
                    let picked = picked.clone();
                    let _ = target.update(app, |this, cx| {
                        match field {
                            ScheduleChoice::Model => this.schedule_model_choice = picked,
                            ScheduleChoice::Workspace => this.schedule_workspace_choice = picked,
                            ScheduleChoice::Permission => this.schedule_permission_choice = picked,
                            ScheduleChoice::Recurring => {
                                this.schedule_recurring = picked.as_deref() == Some("period")
                            }
                        }
                        cx.notify();
                    });
                }),
        );
    }
    v_flex()
        .gap_1()
        .child(div().text_xs().text_color(theme.muted_foreground).child(label))
        .child(chips)
        .into_any_element()
}

/// One chip row of the config page.
///
/// The same control as `schedule_choice_row`, and deliberately not the same function:
/// these rows write three shell fields that are not a form's draft — a config choice is
/// saved only when its card's button is pressed, while a schedule choice is part of the
/// draft the form submits. Sharing the widget would need a shared draft type, and the
/// two pages would then save each other's fields.
fn config_choice_row(
    theme: &Theme,
    label: &'static str,
    field: ConfigChoice,
    current: Option<&str>,
    options: &[(Option<String>, String)],
    weak: WeakEntity<Shell>,
) -> AnyElement {
    let mut chips = h_flex().flex_wrap().gap_1();
    for (index, (value, text)) in options.iter().enumerate() {
        let target = weak.clone();
        let picked = value.clone();
        let active = current == value.as_deref();
        chips = chips.child(
            div()
                .id(SharedString::from(format!("config-choice-{label}-{index}")))
                .px_2()
                .py_1()
                .rounded_md()
                .border_1()
                .border_color(if active { theme.primary } else { theme.border })
                .text_color(if active {
                    theme.primary
                } else {
                    theme.muted_foreground
                })
                .text_xs()
                .cursor_pointer()
                .child(text.clone())
                .click(theme, move |_, _, app| {
                    let picked = picked.clone();
                    let _ = target.update(app, |this, cx| {
                        match field {
                            ConfigChoice::Translation => this.config_translation_choice = picked,
                            ConfigChoice::Permission => this.config_permission_choice = picked,
                            // The chip says "读取"/"不读取"; the row stores a bool, and
                            // "on" is this page's word for it — the same trick the
                            // repeat row plays with "period".
                            ConfigChoice::AgentsMdToggle => {
                                this.config_agents_md_enabled = picked.as_deref() == Some("on")
                            }
                            ConfigChoice::MemoryEnabled => {
                                this.memory_enabled = picked.as_deref() == Some("on")
                            }
                            ConfigChoice::MemoryAutoExtract => {
                                this.memory_auto_extract = picked.as_deref() == Some("on")
                            }
                        }
                        cx.notify();
                    });
                }),
        );
    }
    v_flex()
        .gap_1()
        .child(div().text_xs().text_color(theme.muted_foreground).child(label))
        .child(chips)
        .into_any_element()
}

/// The patch an edit submits: every field the form has, all as `Value`.
///
/// The one field it does not have is `enabled` — pausing is a card button, not a form
/// control — so that stays `Unset`. `Unset` and `Null` are different instructions here,
/// not two spellings: `Null` on `enabled` is an error, and leaving it `Unset` is the
/// only way to say "the button owns this, not the form".
fn schedule_form_patch(
    name: String,
    cron: String,
    prompt: String,
    agent_id: String,
    model_id: Option<String>,
    workspace_id: Option<String>,
    permission_mode: String,
    recurring: bool,
) -> dao_rs::SchedulePatch {
    dao_rs::SchedulePatch {
        name: dao_rs::Patch::Value(name),
        cron: dao_rs::Patch::Value(cron),
        prompt: dao_rs::Patch::Value(prompt),
        agent_id: dao_rs::Patch::Value(agent_id),
        // `Value(None)` is deliberate: the form shows "跟随默认" for an unbound model,
        // so saving it says "unbind", not "I did not look". `Unset` would be right for
        // a widget the form does not have — and after this change it has all of them
        // except the pause switch, which stays a card button.
        model_id: dao_rs::Patch::Value(model_id),
        workspace_id: dao_rs::Patch::Value(workspace_id),
        permission_mode: dao_rs::Patch::Value(permission_mode),
        recurring: dao_rs::Patch::Value(recurring),
        // The only field the form has no widget for: pausing is the card's button, and
        // `Null` here would be an error rather than a no-op.
        enabled: dao_rs::Patch::Unset,
    }
}

/// The three variables one network-backend loader reads, read once.
///
/// Nothing is normalised here: an unset variable and one set to whitespace arrive as
/// `None` and `Some("")`/`Some("   ")`, and the loader already treats both as "not
/// set". Doing the trimming twice would make a test that pins one side disagree with
/// the other.
fn env_triplet(names: [&str; 3]) -> (Option<String>, Option<String>, Option<String>) {
    let read = |name: &str| std::env::var(name).ok();
    (read(names[0]), read(names[1]), read(names[2]))
}

/// The skills page's data: stored roots, then the file scan over them.
///
/// One function because two callers need the same answer — the initial load and the
/// reload after a roots write — and because the three fallbacks are an **order**
/// rather than three independent defaults. A reload that rebuilt only part of it
/// would leave the page showing roots from the database and skills from a folder
/// that no longer belongs to them.
struct SkillsLoad {
    roots: Vec<skill_rs::SkillRoot>,
    skills: Vec<skill_rs::Skill>,
    default_root: String,
    source: &'static str,
}

fn load_skills(store: &dao_rs::Store) -> Result<SkillsLoad, String> {
    // `stored_skill_roots` returns `None` for "never configured" and `Some([])` for
    // "configured empty", and `resolve_roots` needs both cases to stay distinct —
    // the empty list still falls through to `SKILLS_ROOT`, as the source does.
    let stored = store
        .stored_skill_roots()
        .map_err(|error| format!("读取技能根文件夹失败：{error}"))?;
    let stored: Option<Vec<skill_rs::SkillRoot>> = stored.map(|roots| {
        roots
            .into_iter()
            .map(|root| skill_rs::SkillRoot {
                path: root.path,
                is_default: root.is_default,
            })
            .collect()
    });
    // `state.ROOT_DIR / "skills"` is the last resort. `ROOT_DIR` is the folder the
    // database sits in, which is why the database's parent is the equivalent here.
    let fallback_root = database_path()
        .parent()
        .map(|dir| dir.join("skills"))
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let skills_env = std::env::var("SKILLS_ROOT").ok();
    // `_skills_root_source`, in its order: a stored non-empty list wins, then the
    // environment variable, then the built-in folder. `Some([])` is not "database" —
    // the source tests truthiness, so an empty list has no source of its own.
    let source = match &stored {
        Some(roots) if !roots.is_empty() => "database",
        _ if skills_env
            .as_deref()
            .is_some_and(|value| !value.trim().is_empty()) =>
        {
            "env"
        }
        _ => "default",
    };
    let roots = skill_rs::resolve_roots(stored.as_deref(), skills_env.as_deref(), &fallback_root);
    Ok(SkillsLoad {
        default_root: skill_rs::resolve_root(&roots),
        skills: skill_rs::list_skills_in_roots(&roots),
        roots,
        source,
    })
}

fn load_overview(store: &dao_rs::Store, database: &Path) -> Result<OverviewData, String> {
    let workspaces = store
        .list_workspaces()
        .map_err(|error| format!("读取工作区失败：{error}"))?;
    let sessions = store
        .list_sessions()
        .map_err(|error| format!("读取会话失败：{error}"))?;
    let tasks = store
        .list_tasks(None)
        .map_err(|error| format!("读取任务失败：{error}"))?;
    let agents = store
        .list_agents()
        .map_err(|error| format!("读取智能体失败：{error}"))?;
    let models = store
        .list_models()
        .map_err(|error| format!("读取模型失败：{error}"))?;
    let providers = store
        .list_providers()
        .map_err(|error| format!("读取提供商失败：{error}"))?;
    let mcp_servers = store
        .list_mcp_servers()
        .map_err(|error| format!("读取 MCP 服务失败：{error}"))?;
    let memories = store
        .list_memories()
        .map_err(|error| format!("读取记忆失败：{error}"))?;
    let memory_config = store
        .memory_config()
        .map_err(|error| format!("读取记忆设置失败：{error}"))?;
    // The five global switches. Each carries its own `source`, and
    // `permission_mode` also reads `PERMISSION_MODE` — the environment is passed in
    // so the resolution order (row, then variable, then `ask`) stays in one place.
    let permission_mode_env = std::env::var("PERMISSION_MODE").ok();
    let config = ConfigView {
        max_steps: store
            .max_steps_config()
            .map_err(|error| format!("读取最大步数设置失败：{error}"))?,
        agents_md: store
            .agents_md_config()
            .map_err(|error| format!("读取 AGENTS.md 设置失败：{error}"))?,
        permission_mode: store
            .permission_mode_config(permission_mode_env.as_deref())
            .map_err(|error| format!("读取工具确认设置失败：{error}"))?,
        translation: store
            .translation_config()
            .map_err(|error| format!("读取翻译模型设置失败：{error}"))?,
        retention: store
            .retention_config()
            .map_err(|error| format!("读取保留设置失败：{error}"))?,
    };
    // The tools page's two network backends. Each loader reads one `settings` row and
    // falls back to `WEB_SEARCH_*` / `WEB_FETCH_*`, so the six variables are read here
    // and handed in — that keeps "row, then variable, then keyless default" in one
    // place instead of split across the shell and the store.
    let (search_provider, search_key, search_base) = env_triplet([
        "WEB_SEARCH_PROVIDER",
        "WEB_SEARCH_API_KEY",
        "WEB_SEARCH_BASE_URL",
    ]);
    let search = store
        .web_search_config(&WebEnv {
            provider: search_provider.as_deref(),
            api_key: search_key.as_deref(),
            base_url: search_base.as_deref(),
        })
        .map_err(|error| format!("读取联网搜索设置失败：{error}"))?;
    let (fetch_provider, fetch_key, fetch_base) = env_triplet([
        "WEB_FETCH_PROVIDER",
        "WEB_FETCH_API_KEY",
        "WEB_FETCH_BASE_URL",
    ]);
    let fetch = store
        .web_fetch_config(&WebEnv {
            provider: fetch_provider.as_deref(),
            api_key: fetch_key.as_deref(),
            base_url: fetch_base.as_deref(),
        })
        .map_err(|error| format!("读取网页抓取设置失败：{error}"))?;
    let network = NetworkBackends { search, fetch };

    let schedules = store
        .list_schedules()
        .map_err(|error| format!("读取定时任务失败：{error}"))?;
    let running_runs = store
        .list_running_schedule_runs()
        .map_err(|error| format!("读取运行中的定时任务失败：{error}"))?;
    // `_schedule_response` asks for one run per schedule to report "the last run".
    // It is the same question here, asked once at load instead of once per frame.
    let mut latest_runs = HashMap::new();
    for schedule in &schedules {
        if let Some(run) = store
            .list_schedule_runs(&schedule.schedule_id, 1)
            .map_err(|error| format!("读取定时任务运行记录失败：{error}"))?
            .into_iter()
            .next()
        {
            latest_runs.insert(schedule.schedule_id.clone(), run);
        }
    }
    let schedule_blockers = schedule_blockers(store, &schedules)?;
    let tools = dao_rs::tool_count();

    // The skills library: rows decide the roots, the file system answers the rest.
    let skills_view = load_skills(store)?;

    // The two policy files sit in `data/` beside the database: the source reads
    // them from `ROOT_DIR`, which is where `monitor_tasks.db` lives. Each has its
    // own override variable, so the paths are resolved rather than joined here.
    let root_dir = database.parent().unwrap_or_else(|| Path::new("."));
    let permission = policy_rs::permission::load(policy_rs::permission::resolve_path(root_dir));
    let permission_rules_path = permission.posix_path();
    let deny = policy_rs::deny::load(policy_rs::deny::resolve_path(root_dir));
    let deny_path = deny.posix_path();

    let mut previews: HashMap<String, Previews> = HashMap::new();
    for task in &tasks {
        let Some(session_id) = task.session_id.as_ref() else {
            continue;
        };
        let entry = previews.entry(session_id.clone()).or_default();
        entry.queries.push(task.query.clone());
        if !task.result.is_empty() {
            entry.results.push(task.result.clone());
        }
    }

    Ok(OverviewData {
        workspaces,
        sessions,
        tasks,
        agents,
        tools,
        models,
        providers,
        mcp_servers,
        memories,
        memory_config,
        config,
        network,
        schedules,
        running_runs,
        latest_runs,
        schedule_blockers,
        skill_roots: skills_view.roots,
        skills: skills_view.skills,
        skill_default_root: skills_view.default_root,
        skill_root_source: skills_view.source,
        permission_rules: permission.rules,
        permission_rules_path,
        permission_rules_present: permission.present,
        deny_rules: deny.rules,
        deny_problems: deny.problems,
        deny_path,
        deny_present: deny.present,
        previews,
        health: Health::Ok,
    })
}

/// The refusal each schedule's manual trigger would carry, keyed by id.
///
/// `plan_manual_run` answers three things and only one of them belongs on a card: a
/// `Skipped` plan is a run in flight (the card already says "运行中"), and `Ready`
/// is a schedule with nothing to warn about. What is left is the sentence a
/// `failed` run row would hold — the one an operator would otherwise read only
/// after an unattended fire.
fn schedule_blockers(
    store: &dao_rs::Store,
    schedules: &[Schedule],
) -> Result<HashMap<String, String>, String> {
    let mut blockers = HashMap::new();
    for schedule in schedules {
        let plan = store
            .plan_manual_run(schedule)
            .map_err(|error| format!("读取定时任务启动预检失败：{error}"))?;
        if let Some(error) = plan.blocker() {
            blockers.insert(schedule.schedule_id.clone(), error.to_string());
        }
    }
    Ok(blockers)
}

struct Shell {
    page: Page,
    data: OverviewData,
    /// Kept open for the whole run: the console reads one task's log when it is
    /// selected, and reopening the database per click would re-run the file
    /// resolution and the SQLite handshake for every row.
    store: Option<dao_rs::Store>,
    error: Option<String>,
    /// Where the two policy files are resolved from: the database's folder, i.e. the
    /// source's `ROOT_DIR`. Both stores honour their own environment override, so the
    /// path is resolved again on every write instead of being remembered as a string.
    policy_root: PathBuf,
    /// The last refusal on the whitelist page, and the pair whose remove button was
    /// clicked once. Removing a remembered approval is not undoable — the agent will
    /// ask again — so the second click is the confirmation, the same two-step the
    /// memories page uses.
    permission_write_error: Option<String>,
    confirm_permission_delete: Option<(String, String)>,
    /// The whitelist's search box, its tool filter and its page. The three belong to
    /// one another because the source resets the page whenever either of the others
    /// changes: page 2 of the old list means nothing in the new one.
    permission_search: Entity<InputState>,
    /// Load-bearing like the memories page's: dropping it stops the repaint a
    /// keystroke needs, and the list would lag one character behind.
    _permission_search_subscription: Subscription,
    /// `None` is the source's empty option — every tool.
    permission_tool: Option<String>,
    /// 1-based, like `page` in the .jsx, and *not* clamped here: the list can shrink
    /// under it (a removal, a refresh), and the source clamps only for display. The
    /// unclamped value is what makes clearing a filter land back where it was.
    permission_page: usize,
    /// The blacklist form: the tool matcher, the argument rows, and the reason. Every
    /// row is an input entity, which is why adding one needs a window.
    deny_form_open: bool,
    deny_tool_input: Entity<InputState>,
    /// The tool box's keystrokes repaint the page: the argument pickers and the tool
    /// picker both read its value, and a name typed in regex mode still selects a
    /// schema (`deny_parameter_names`).
    _deny_tool_input_subscription: Subscription,
    deny_tool_match: String,
    deny_reason_input: Entity<InputState>,
    deny_args: Vec<DenyArgRow>,
    deny_write_error: Option<String>,
    /// The deny rule id whose remove button was clicked once.
    confirm_deny_delete: Option<String>,
    /// The agent editor: one form for both modes, `agent_editing` deciding which
    /// route it calls. `agent_all_tools` is a third state on purpose — `tool_names:
    /// null` means "every registered tool", and an empty allow list means the
    /// opposite, so a checkbox cannot carry it.
    agent_form_open: bool,
    agent_editing: Option<String>,
    agent_name_input: Entity<InputState>,
    agent_icon_input: Entity<InputState>,
    agent_description_input: Entity<InputState>,
    agent_prompt_input: Entity<TextareaState>,
    agent_all_tools: bool,
    agent_tools: Vec<String>,
    agent_skills: Vec<String>,
    /// MCP 勾选：集市里的行按 `mcp_id`，集市已删的孤儿按 `legacy::<name>`；
    /// 提交时 `resolve_mcp_servers` 把它们还原成列里那张快照。
    agent_mcp_selection: Vec<String>,
    agent_mcp_legacy: Vec<dao_rs::LegacyMcp>,
    agent_write_error: Option<String>,
    /// The agent whose 删除 button was clicked once.
    confirm_agent_delete: Option<String>,
    /// 提供商页：一张表单两种模式（新建 / 编辑同一行），`provider_editing` 决定走哪个
    /// 方法。`provider_protocol` 是 chip 行的当前值，`provider_key_length` 只在编辑时
    /// 有值——密钥本身不读出来，表单只报「已配置（N 字符）」。
    provider_form_open: bool,
    provider_editing: Option<String>,
    provider_protocol: String,
    /// 编辑时把密钥清成空串。留空输入框是「不改」，只有这个开关能表达「清掉」。
    provider_clear_key: bool,
    provider_key_length: Option<i64>,
    provider_write_error: Option<String>,
    confirm_provider_delete: Option<String>,
    /// 模型页。提供商是 chip 选择（一行必须挂在某个端点上），三个开关是布尔，
    /// 两个上限是文本输入。
    model_form_open: bool,
    model_editing: Option<String>,
    model_provider_choice: Option<String>,
    model_tools: bool,
    model_image: bool,
    model_thinking: bool,
    model_write_error: Option<String>,
    confirm_model_delete: Option<String>,
    /// MCP 页。transport 是三个 chip，其余是输入框。
    mcp_form_open: bool,
    mcp_editing: Option<String>,
    mcp_transport: String,
    mcp_write_error: Option<String>,
    confirm_mcp_delete: Option<String>,
    /// 三张表各自的滚动条：几十行就会超过窗口。
    providers_scroll: ScrollHandle,
    models_scroll: ScrollHandle,
    mcp_scroll: ScrollHandle,
    /// 三张表各自的搜索框。源面板每页一个 `ManagerSearch`，都是「一个输入框 + 清除 +
    /// 匹配数」，没有范围下拉——所以这里也没有 chip，只有输入框。
    provider_search: Entity<InputState>,
    model_search: Entity<InputState>,
    mcp_search: Entity<InputState>,
    _provider_search_subscription: Subscription,
    _model_search_subscription: Subscription,
    _mcp_search_subscription: Subscription,
    /// 智能体页与工作区页的搜索框。源里同样是 `ManagerSearch`，但这两页的桩不在
    /// fixture 里，而在 `agentDisplayName` 里——见 ADR-045。
    agent_search: Entity<InputState>,
    workspace_search: Entity<InputState>,
    _agent_search_subscription: Subscription,
    _workspace_search_subscription: Subscription,
    /// 工具页的搜索框，以及源页面标题栏上那个「切换描述语言」开关。开关只改
    /// **显示**哪种语言，不改搜索——两种语言始终都能被搜到（`ToolManager.jsx`
    /// 在这个 useMemo 上方把这条写死了）。
    tool_search: Entity<InputState>,
    _tool_search_subscription: Subscription,
    show_english: bool,
    /// 哪一条工具的详情是展开的（按名字，不按行对象：目录是常量，名字才是键）。
    /// 源的详情是模态框并记 `detailName`，本端在行下方就地展开，理由见 ADR-048。
    tool_detail: Option<String>,
    llm_form_inputs: LlmFormInputs,
    agents_scroll: ScrollHandle,
    /// Where the overview was scrolled to. The page is taller than the window
    /// (four workspace cards, then the session list), so it scrolls instead of
    /// being clipped at the last panel.
    overview_scroll: ScrollHandle,
    /// The console's selection: a session, then one of its tasks, then that
    /// task's log. `events` is loaded on selection rather than up front — 7,681
    /// rows is 2 MB of metadata for a page that shows one task at a time.
    selected_session: Option<String>,
    selected_task: Option<String>,
    events: Vec<EventMeta>,
    tasks_scroll: ScrollHandle,
    events_scroll: ScrollHandle,
    /// Set when the console was opened from a workspace: the session column then
    /// shows only that folder's conversations (`openWorkspaceConsole` in
    /// `App.jsx` does the same with `workspaceScopeId`).
    workspace_scope: Option<String>,
    /// The memory page's open note. The list shows the one-line index; the body is
    /// the note, so a read-only viewer has to be able to show it — expanding is the
    /// read-only equivalent of the source's edit dialog.
    open_memory: Option<String>,
    memories_scroll: ScrollHandle,
    /// The memory search box. A state entity rather than a string, because the input
    /// handling (IME included) belongs to `InputState`; the page only reads the value
    /// back on every paint. Kept on the shell for the same reason as `tools_tab`: the
    /// page is rebuilt on each notify, and a local would lose the text.
    memory_search: Entity<InputState>,
    /// The `_` is load-bearing: dropping the subscription stops the repaint that a
    /// keystroke needs, which would make the list lag one character behind.
    _memory_search_subscription: Subscription,
    memory_scope: MemoryScope,
    /// The three switches beside the list, as the page's forms hold them: two booleans
    /// and one text field. The text is text because the input owns the characters; the
    /// conversion to the integer the route wants happens in `save_memory_config`.
    memory_chars_input: Entity<InputState>,
    memory_enabled: bool,
    memory_auto_extract: bool,
    memory_config_error: Option<String>,
    /// The note form. One form for both modes, like the schedule editor: `None` in
    /// `memory_editing` creates, `Some(id)` patches that row.
    memory_form_open: bool,
    memory_editing: Option<String>,
    memory_name_input: Entity<InputState>,
    memory_description_input: Entity<InputState>,
    memory_body_input: Entity<TextareaState>,
    /// The kind chip row's selection. A `String` rather than an enum: the column is
    /// plain text and the four values are the tool's vocabulary, not this page's.
    memory_kind: String,
    memory_write_error: Option<String>,
    /// The note whose delete button was clicked once. Deleting a note a conversation
    /// learned is not undoable, so the second click is the confirmation.
    confirm_memory_delete: Option<String>,
    /// The ids ticked for a bulk delete, in the order they were ticked.
    ///
    /// Deliberately *not* intersected with the search: ticking three notes and then
    /// narrowing the box to one of them must not silently drop the other two, and
    /// widening it again must not resurrect anything. The toolbar says how many of
    /// the ticks the current filter hides, which is the cost of that choice.
    memory_selected: Vec<String>,
    /// The bulk button's first click. Kept apart from `confirm_memory_delete`
    /// because the two confirmations must not be armed at the same time.
    confirm_memory_batch: bool,
    /// The last bulk outcome. A sentence rather than an error: deleting three of the
    /// five ids asked for is a success, and the page should still say which happened.
    memory_notice: Option<String>,
    /// The skills roots as the write form is editing them. A copy rather than a
    /// reference into `data`: a save that fails must leave the form holding what the
    /// operator typed, and a save that succeeds replaces this with what the store
    /// read back.
    skill_roots_draft: Vec<dao_rs::SkillRoot>,
    skill_root_input: Entity<InputState>,
    skill_roots_error: Option<String>,
    /// The import box: a local folder copied into the default root. The source page's
    /// dialog offers a folder picker, a ZIP and a GitHub URL — none of which a desktop
    /// window can hand to a browser, and the route behind them takes a path anyway.
    skill_import_input: Entity<InputState>,
    skill_import_error: Option<String>,
    /// Deleting a skill removes folders from disk, so the first click arms and the
    /// second removes. Armed by **root and name**, not by row: the same folder name
    /// can exist under two roots, and a rescan between the clicks renumbers the rows.
    confirm_skill_delete: Option<(String, String)>,
    skill_delete_error: Option<String>,
    /// The skills page's search box and scope, the same arrangement as the memories
    /// one: the input state owns the text, the shell only remembers which scope reads
    /// it, and dropping the subscription would make the list lag one keystroke.
    skill_search: Entity<InputState>,
    _skill_search_subscription: Subscription,
    skill_scope: SkillScope,
    /// The scheduled-task page's selection, and the history read for it. Loaded on
    /// click rather than up front: the page shows one schedule's history at a time.
    selected_schedule: Option<String>,
    schedule_runs: Vec<ScheduleRun>,
    schedules_scroll: ScrollHandle,
    /// The skills page is a list of roots, each with its own table; it scrolls for
    /// the same reason the others do — four roots and 28 folders outrun the window.
    skills_scroll: ScrollHandle,
    /// The two policy pages: one scroll each, because both lists are longer than
    /// the window once the file has a few dozen entries.
    permissions_scroll: ScrollHandle,
    denylist_scroll: ScrollHandle,
    /// Five cards of prose plus their facts: taller than the window at the default
    /// size, so the config page scrolls like the rest.
    config_scroll: ScrollHandle,
    /// Which tab the tools page is on. Kept on the shell rather than inside the page
    /// because the page is rebuilt on every notify, and a local would reset the tab
    /// the moment the window resized.
    tools_tab: ToolsTab,
    tools_scroll: ScrollHandle,
    /// Whether the database is open read-write. Off unless `--write` (or
    /// `NGY_ALLOW_WRITE=1`) asked for it: a half-ported window must not be the thing
    /// that first writes the file the Python server still owns. The open path backs
    /// the file up before handing back a writable handle.
    writable: bool,
    /// Where that backup went, shown beside the mode so it can be found later.
    backup_path: Option<String>,
    /// Why write mode was refused (backup failed). The window stays open, read-only,
    /// instead of exiting — losing the viewer over a full disk would be worse.
    write_error: Option<String>,
    /// The schedule form: whether it is open, which row it edits (`None` = new), its
    /// four fields, and the last rejection. The fields live on the shell for the same
    /// reason the memory search does — the page is rebuilt on every notify, and locals
    /// would lose the text.
    schedule_form_open: bool,
    /// `Some(id)` when the open form edits that row instead of creating one. The four
    /// fields are the only thing the two modes share, so the checker is the only thing
    /// that differs: create builds a draft from nothing, edit patches a stored row.
    schedule_editing: Option<String>,
    schedule_name_input: Entity<InputState>,
    schedule_cron_input: Entity<InputState>,
    schedule_prompt_input: Entity<TextareaState>,
    schedule_agent_input: Entity<InputState>,
    schedule_write_error: Option<String>,
    /// The editor's three optional bindings, held as ids. `None` means "follow the
    /// default" in all three: no model override, no workspace, and the global
    /// confirmation mode. They live beside the text fields because the form is one
    /// object — a half-restored form would be worse than a stale one.
    schedule_model_choice: Option<String>,
    schedule_workspace_choice: Option<String>,
    /// `Some("ask")` / `Some("auto_approve")` / `Some("deny_all")` pins this
    /// schedule's runs; `None` follows the global setting.
    schedule_permission_choice: Option<String>,
    /// Whether it fires more than once.
    schedule_recurring: bool,
    /// The schedule whose delete button was clicked once. Deleting is not undoable
    /// and the runs go with it, so the second click is the confirmation.
    confirm_delete: Option<String>,
    /// The config page's three numeric fields. They live on the shell for the reason
    /// every other form does: the page is rebuilt on each notify, so a local would be
    /// erased on the first keystroke. Their initial text is what the loaders answered,
    /// not a constant — the page's job is to show the value in force and let it be
    /// edited, so starting from anything else would be a second source of truth.
    config_max_steps_input: Entity<InputState>,
    config_agents_md_bytes_input: Entity<InputState>,
    config_retention_days_input: Entity<InputState>,
    /// The three choices that are not text: which model translates reasoning (or
    /// none), which permission mode is global, and whether AGENTS.md is read. The
    /// source's forms use a select and a pair of radios for these; the window uses
    /// chips, the same control the schedule editor uses, so one page does not have
    /// two ways to pick a value from five.
    config_translation_choice: Option<String>,
    config_permission_choice: Option<String>,
    config_agents_md_enabled: bool,
    /// Which panel's last save failed, and why. Per panel because the five are five
    /// independent `settings` rows: a refusal on the step cap says nothing about the
    /// retention window, and a message under the wrong card would look like the other
    /// write had failed.
    config_write_error: Option<(ConfigSection, String)>,
    /// 外观选择（ADR-051）。`System` 时窗口外观一变就重装主题；手动选过之后本次运行
    /// 不再跟随。默认 `System`，因为浅色只是 `gpui_component::init` 的默认，不是这个
    /// 应用对一套深色桌面的回答。
    theme_choice: ThemeChoice,
    /// 界面语言（ADR-061）。六档之一，侧栏脚下点一下就换；首帧就按它建，不留一帧
    /// 中文再翻成英文的闪动。
    lang: Lang,
    /// 系统外观的订阅。只有「跟随系统」用得上，但不能不收：丢掉它，窗口这一辈子停在
    /// 启动时那一套，而那条路径没有编译错误也没有测试会红。
    _appearance_subscription: Subscription,
    /// 窗口比 1280 窄（ADR-055）。表格按 977 设计，而窄窗里「侧栏 + 977 + 留白」放
    /// 不下，所以侧栏让位：offcanvas 收起，页面拿回那 255。这个标志只在尺寸事件里改，
    /// `render` 里读——它决定的是结构，不是样式。
    narrow: bool,
    /// 窄窗下侧栏是否被用户临时拉开。宽窗里没有意义（永远展开）。
    sidebar_open: bool,
    /// 尺寸订阅。拖窗口不会重跑 `render`，没有它这个标志会永远停在启动时那一档。
    _bounds_subscription: Subscription,
}

/// 接上外观：装当前该装的那一套，并在「跟随系统」时订阅窗口外观变化（ADR-051）。
///
/// 必须在第一帧之前做完：`gpui_component::theme::init` 已经装过一次浅色，晚一步就是
/// 一帧白闪。回调里先看 `theme_choice`：手动选过深色之后，系统再广播也不该把界面掀
/// 回去——用户刚点的那一下比他没做的事更该被尊重。
fn follow_appearance(
    choice: ThemeChoice,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Subscription {
    apply_appearance(choice, window, cx);
    cx.observe_window_appearance(window, |this, window, cx| {
        if this.theme_choice == ThemeChoice::System {
            apply_appearance(this.theme_choice, window, cx);
        }
    })
}

/// 窗口一跨过断点就换结构，而不是等到下一次点按才换（ADR-055）。
///
/// 崩掉的写法是「render 里读一次窗口宽度」：gpui 只在 `cx.notify()` 时重跑
/// `render`，拖窗口边框不在其中，于是把窗口拉窄之后界面还是宽窗的样子，
/// 拉到 1024 才发现内容被裁——而且再点任何东西都恢复正常，看起来像「偶发」。
fn follow_window_width(window: &mut Window, cx: &mut Context<Shell>) -> Subscription {
    cx.observe_window_bounds(window, move |this, window, cx| {
        let narrow = is_narrow(f32::from(window.viewport_size().width));
        if narrow == this.narrow {
            return;
        }
        this.narrow = narrow;
        // 换了结构就把临时拉开的那一下收回去：宽窗里它是常驻的，窄窗里它是例外。
        this.sidebar_open = false;
        cx.notify();
    })
}

/// 装一套外观，连原生标题栏一起（ADR-051）。
///
/// 拆出来是因为有三个调用点（首帧、系统广播、脚注点击），而漏掉标题栏这件事不会
/// 编译错、不会测试红：黑底上顶着一条白标题栏，只有看得见。
fn apply_appearance(choice: ThemeChoice, window: &mut Window, cx: &mut App) {
    let mode = choice.mode(window.appearance());
    Theme::change(mode, Some(&mut *window), cx);
    paint_native_titlebar(window, mode == ThemeMode::Dark);
}

/// 让原生标题栏跟着主题走。
///
/// `gpui` 只在窗口创建时按**系统**外观设一次 DWM 属性（`gpui-fast-windows/src/util.rs`
/// 的 `configure_dwm_dark_mode`），系统广播 `ImmersiveColorSet` 时再设一次。手动在
/// 脚注里选深色，这两条路都不经过，标题栏就留在浅色——2026-12-13 的走查里，它比正文
/// 还显眼。
///
/// 不为一行调用引入 `windows` crate：一个 `#[link(name = "dwmapi")]` 的 `extern` 就
/// 够了，句柄从 `Window` 的 `HasWindowHandle` 取（`raw-window-handle` 本来就在树里）。
#[cfg(windows)]
fn paint_native_titlebar(window: &Window, dark: bool) {
    use raw_window_handle::RawWindowHandle;

    /// `DWMWA_USE_IMMERSIVE_DARK_MODE`；20H1 起是 20，预览版用的是 19。
    const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;

    #[link(name = "dwmapi")]
    unsafe extern "system" {
        fn DwmSetWindowAttribute(
            hwnd: isize,
            attribute: u32,
            value: *const core::ffi::c_void,
            size: u32,
        ) -> i32;
    }

    // `Window::window_handle()` 是 gpui 自己的 `AnyWindowHandle`，会盖住 trait 上那个；
    // 这里要的是平台的原始句柄，所以显式走 `HasWindowHandle`。
    let Ok(handle) = raw_window_handle::HasWindowHandle::window_handle(window) else {
        return;
    };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return;
    };
    let enabled: i32 = i32::from(dark);
    let size = std::mem::size_of::<i32>() as u32;
    // SAFETY: `handle` 属于这扇窗且窗口还活着；`enabled` 是一个 BOOL 的地址，长度对得上。
    unsafe {
        DwmSetWindowAttribute(
            handle.hwnd.get(),
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &enabled as *const i32 as *const core::ffi::c_void,
            size,
        );
    }
}

#[cfg(not(windows))]
fn paint_native_titlebar(_window: &Window, _dark: bool) {}

impl Shell {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let path = database_path();
        let (store, writable, backup_path, write_error) = match open_store(&path) {
            Ok(opened) => opened,
            Err(error) => return Self::failed(window, cx, error),
        };
        let data = match load_overview(&store, &path) {
            Ok(data) => data,
            Err(error) => return Self::failed_with_store(window, cx, store, error),
        };
        // The console opens on the most recently touched conversation, which is
        // what the operator would click first anyway.
        let selected_session = data
            .sessions
            .iter()
            .max_by(|left, right| left.updated_at.cmp(&right.updated_at))
            .map(|session| session.session_id.clone());
        let memory_search = cx.new(|cx| {
            InputState::new(window, cx).placeholder("搜索记忆：名称、类型、描述、正文")
        });
        let subscription = cx.subscribe(&memory_search, |_, _, _: &InputEvent, cx| cx.notify());
        let (schedule_name_input, schedule_cron_input, schedule_prompt_input, schedule_agent_input) =
            schedule_inputs(window, cx);
        // The config page starts from what the loaders answered. Copying the loaded
        // values into the fields here, once, is what lets the page show "9 steps"
        // before the operator types anything; a placeholder saying "9" would look the
        // same and save nothing.
        let (config_max_steps_input, config_agents_md_bytes_input, config_retention_days_input) =
            config_inputs(window, cx, &data.config);
        let config_translation_choice = if data.config.translation.model_id.is_empty() {
            None
        } else {
            Some(data.config.translation.model_id.clone())
        };
        let config_permission_choice = Some(data.config.permission_mode.mode.clone());
        let config_agents_md_enabled = data.config.agents_md.enabled;
        let (memory_name_input, memory_description_input, memory_body_input) =
            memory_inputs(window, cx);
        let memory_chars_input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(data.memory_config.max_prompt_chars.to_string())
                .placeholder("0–12000")
        });
        let memory_enabled = data.memory_config.enabled;
        let memory_auto_extract = data.memory_config.auto_extract;
        // The roots start as the ones the reader answered, so the first thing the
        // form shows is what is in force rather than an empty list.
        let skill_roots_draft: Vec<dao_rs::SkillRoot> = data
            .skill_roots
            .iter()
            .map(|root| dao_rs::SkillRoot {
                path: root.path.clone(),
                is_default: root.is_default,
            })
            .collect();
        let skill_root_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("技能根文件夹，如 E:/skills"));
        let skill_import_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("本地技能文件夹，如 E:/incoming/my-skill")
        });
        let skill_search = cx.new(|cx| {
            InputState::new(window, cx).placeholder("搜索技能：名称、描述、路径")
        });
        let skill_search_subscription =
            cx.subscribe(&skill_search, |_, _, _: &InputEvent, cx| cx.notify());
        // The blacklist form opens on one empty argument row, the way the source's
        // form starts: a rule with no arguments blocks the whole tool, and an empty
        // row is how the page says "no condition".
        let deny_tool_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("工具名；填正则时是一段模式")
        });
        let deny_reason_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("拒绝时告诉模型的理由（可留空）"));
        let deny_tool_input_subscription =
            cx.subscribe(&deny_tool_input, |_, _, _: &InputEvent, cx| cx.notify());
        let permission_search = cx.new(|cx| {
            InputState::new(window, cx).placeholder("搜索工具或目标")
        });
        // Typing is a new question, so it starts at page one — the same reset the
        // source does in `changeSearch`, which is the only place it is observable.
        let permission_search_subscription =
            cx.subscribe(&permission_search, |this, _, _: &InputEvent, cx| {
                this.permission_page = 1;
                cx.notify();
            });
        let deny_args = vec![DenyArgRow::new(window, cx)];
        let (agent_name_input, agent_icon_input, agent_description_input, agent_prompt_input) =
            agent_inputs(window, cx);
        let llm_form_inputs = llm_form_inputs(window, cx);
        let (provider_search, model_search, mcp_search, [provider_search_sub, model_search_sub, mcp_search_sub]) =
            manager_search_inputs(window, cx);
        let (agent_search, workspace_search, [agent_search_sub, workspace_search_sub]) =
            agent_workspace_search_inputs(window, cx);
        let (tool_search, tool_search_sub) = tool_search_input(window, cx);
        let policy_root = path.parent().map(Path::to_path_buf).unwrap_or_default();
        let prefs = UiPrefs::load();
        let theme_choice = prefs.theme;
        let appearance_subscription = follow_appearance(theme_choice, window, cx);
        let narrow = is_narrow(f32::from(window.viewport_size().width));
        let bounds_subscription = follow_window_width(window, cx);
        Self {
            page: Page::Overview,
            data,
            store: Some(store),
            error: None,
            policy_root,
            permission_write_error: None,
            confirm_permission_delete: None,
            permission_search,
            _permission_search_subscription: permission_search_subscription,
            permission_tool: None,
            permission_page: 1,
            deny_form_open: false,
            deny_tool_input,
            _deny_tool_input_subscription: deny_tool_input_subscription,
            deny_tool_match: policy_rs::deny::MATCH_FIXED.to_string(),
            deny_reason_input,
            deny_args,
            deny_write_error: None,
            confirm_deny_delete: None,
            agent_form_open: false,
            agent_editing: None,
            agent_name_input,
            agent_icon_input,
            agent_description_input,
            agent_prompt_input,
            agent_all_tools: true,
            agent_tools: Vec::new(),
            agent_skills: Vec::new(),
            agent_mcp_selection: Vec::new(),
            agent_mcp_legacy: Vec::new(),
            agent_write_error: None,
            confirm_agent_delete: None,
            provider_form_open: false,
            provider_editing: None,
            provider_protocol: "openai".to_string(),
            provider_clear_key: false,
            provider_key_length: None,
            provider_write_error: None,
            confirm_provider_delete: None,
            model_form_open: false,
            model_editing: None,
            model_provider_choice: None,
            model_tools: true,
            model_image: false,
            model_thinking: false,
            model_write_error: None,
            confirm_model_delete: None,
            mcp_form_open: false,
            mcp_editing: None,
            mcp_transport: "stdio".to_string(),
            mcp_write_error: None,
            confirm_mcp_delete: None,
            providers_scroll: ScrollHandle::default(),
            models_scroll: ScrollHandle::default(),
            mcp_scroll: ScrollHandle::default(),
            provider_search,
            model_search,
            mcp_search,
            _provider_search_subscription: provider_search_sub,
            _model_search_subscription: model_search_sub,
            _mcp_search_subscription: mcp_search_sub,
            agent_search,
            workspace_search,
            _agent_search_subscription: agent_search_sub,
            _workspace_search_subscription: workspace_search_sub,
            tool_search,
            _tool_search_subscription: tool_search_sub,
            show_english: false,
            tool_detail: None,
            llm_form_inputs,
            agents_scroll: ScrollHandle::default(),
            overview_scroll: ScrollHandle::default(),
            selected_session,
            selected_task: None,
            events: Vec::new(),
            tasks_scroll: ScrollHandle::default(),
            events_scroll: ScrollHandle::default(),
            workspace_scope: None,
            open_memory: None,
            memories_scroll: ScrollHandle::default(),
            memory_search,
            _memory_search_subscription: subscription,
            memory_scope: MemoryScope::All,
            memory_chars_input,
            memory_enabled,
            memory_auto_extract,
            memory_config_error: None,
            memory_form_open: false,
            memory_editing: None,
            memory_name_input,
            memory_description_input,
            memory_body_input,
            memory_kind: "user".to_string(),
            memory_write_error: None,
            confirm_memory_delete: None,
            memory_selected: Vec::new(),
            confirm_memory_batch: false,
            memory_notice: None,
            skill_roots_draft,
            skill_root_input,
            skill_roots_error: None,
            skill_import_input,
            skill_import_error: None,
            confirm_skill_delete: None,
            skill_delete_error: None,
            skill_search,
            _skill_search_subscription: skill_search_subscription,
            skill_scope: SkillScope::All,
            selected_schedule: None,
            schedule_runs: Vec::new(),
            schedules_scroll: ScrollHandle::default(),
            skills_scroll: ScrollHandle::default(),
            permissions_scroll: ScrollHandle::default(),
            denylist_scroll: ScrollHandle::default(),
            config_scroll: ScrollHandle::default(),
            tools_tab: ToolsTab::default(),
            tools_scroll: ScrollHandle::default(),
            writable,
            backup_path,
            write_error,
            schedule_form_open: false,
            schedule_editing: None,
            schedule_name_input,
            schedule_cron_input,
            schedule_prompt_input,
            schedule_agent_input,
            schedule_write_error: None,
            schedule_model_choice: None,
            schedule_workspace_choice: None,
            schedule_permission_choice: None,
            schedule_recurring: true,
            confirm_delete: None,
            config_max_steps_input,
            config_agents_md_bytes_input,
            config_retention_days_input,
            config_translation_choice,
            config_permission_choice,
            config_agents_md_enabled,
            config_write_error: None,
            theme_choice,
            lang: prefs.lang,
            _appearance_subscription: appearance_subscription,
            narrow,
            sidebar_open: false,
            _bounds_subscription: bounds_subscription,
        }
    }

    fn failed(window: &mut Window, cx: &mut Context<Self>, error: String) -> Self {
        Self {
            error: Some(error),
            ..Self::empty(window, cx)
        }
    }

    fn failed_with_store(
        window: &mut Window,
        cx: &mut Context<Self>,
        store: dao_rs::Store,
        error: String,
    ) -> Self {
        Self {
            store: Some(store),
            error: Some(error),
            ..Self::empty(window, cx)
        }
    }

    /// The shell with no data. Still needs a window: the search box is an input
    /// state, and an input state cannot be built without one.
    fn empty(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let memory_search = cx.new(|cx| {
            InputState::new(window, cx).placeholder("搜索记忆：名称、类型、描述、正文")
        });
        let subscription = cx.subscribe(&memory_search, |_, _, _: &InputEvent, cx| cx.notify());
        let (schedule_name_input, schedule_cron_input, schedule_prompt_input, schedule_agent_input) =
            schedule_inputs(window, cx);
        // The code defaults, for the reason `ConfigView::default` explains: a shell
        // without a database still has to show something true, and the empty text
        // would look like "nobody configured this" — which is a different sentence.
        let (config_max_steps_input, config_agents_md_bytes_input, config_retention_days_input) =
            config_inputs(window, cx, &ConfigView::default());
        let (memory_name_input, memory_description_input, memory_body_input) =
            memory_inputs(window, cx);
        let memory_chars_input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(dao_rs::DEFAULT_MAX_PROMPT_CHARS.to_string())
                .placeholder("0–12000")
        });
        let skill_root_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("技能根文件夹，如 E:/skills"));
        let skill_import_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("本地技能文件夹，如 E:/incoming/my-skill")
        });
        let skill_search = cx.new(|cx| {
            InputState::new(window, cx).placeholder("搜索技能：名称、描述、路径")
        });
        let skill_search_subscription =
            cx.subscribe(&skill_search, |_, _, _: &InputEvent, cx| cx.notify());
        let deny_tool_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("工具名；填正则时是一段模式")
        });
        let deny_reason_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("拒绝时告诉模型的理由（可留空）"));
        let deny_tool_input_subscription =
            cx.subscribe(&deny_tool_input, |_, _, _: &InputEvent, cx| cx.notify());
        let permission_search = cx.new(|cx| {
            InputState::new(window, cx).placeholder("搜索工具或目标")
        });
        // Typing is a new question, so it starts at page one — the same reset the
        // source does in `changeSearch`, which is the only place it is observable.
        let permission_search_subscription =
            cx.subscribe(&permission_search, |this, _, _: &InputEvent, cx| {
                this.permission_page = 1;
                cx.notify();
            });
        let deny_args = vec![DenyArgRow::new(window, cx)];
        let (agent_name_input, agent_icon_input, agent_description_input, agent_prompt_input) =
            agent_inputs(window, cx);
        let llm_form_inputs = llm_form_inputs(window, cx);
        let (provider_search, model_search, mcp_search, [provider_search_sub, model_search_sub, mcp_search_sub]) =
            manager_search_inputs(window, cx);
        let (agent_search, workspace_search, [agent_search_sub, workspace_search_sub]) =
            agent_workspace_search_inputs(window, cx);
        let (tool_search, tool_search_sub) = tool_search_input(window, cx);
        let memory_enabled = true;
        let memory_auto_extract = true;
        let prefs = UiPrefs::load();
        let theme_choice = prefs.theme;
        let appearance_subscription = follow_appearance(theme_choice, window, cx);
        let narrow = is_narrow(f32::from(window.viewport_size().width));
        let bounds_subscription = follow_window_width(window, cx);
        Self {
            page: Page::Overview,
            data: OverviewData::default(),
            store: None,
            error: None,
            overview_scroll: ScrollHandle::default(),
            selected_session: None,
            selected_task: None,
            events: Vec::new(),
            tasks_scroll: ScrollHandle::default(),
            events_scroll: ScrollHandle::default(),
            workspace_scope: None,
            open_memory: None,
            memories_scroll: ScrollHandle::default(),
            memory_search,
            _memory_search_subscription: subscription,
            memory_scope: MemoryScope::All,
            memory_chars_input,
            memory_enabled,
            memory_auto_extract,
            memory_config_error: None,
            memory_form_open: false,
            memory_editing: None,
            memory_name_input,
            memory_description_input,
            memory_body_input,
            memory_kind: "user".to_string(),
            memory_write_error: None,
            confirm_memory_delete: None,
            memory_selected: Vec::new(),
            confirm_memory_batch: false,
            memory_notice: None,
            skill_roots_draft: Vec::new(),
            skill_root_input,
            skill_roots_error: None,
            skill_import_input,
            skill_import_error: None,
            confirm_skill_delete: None,
            skill_delete_error: None,
            skill_search,
            _skill_search_subscription: skill_search_subscription,
            skill_scope: SkillScope::All,
            policy_root: PathBuf::new(),
            permission_write_error: None,
            confirm_permission_delete: None,
            permission_search,
            _permission_search_subscription: permission_search_subscription,
            permission_tool: None,
            permission_page: 1,
            deny_form_open: false,
            deny_tool_input,
            _deny_tool_input_subscription: deny_tool_input_subscription,
            deny_tool_match: policy_rs::deny::MATCH_FIXED.to_string(),
            deny_reason_input,
            deny_args,
            deny_write_error: None,
            confirm_deny_delete: None,
            agent_form_open: false,
            agent_editing: None,
            agent_name_input,
            agent_icon_input,
            agent_description_input,
            agent_prompt_input,
            agent_all_tools: true,
            agent_tools: Vec::new(),
            agent_skills: Vec::new(),
            agent_mcp_selection: Vec::new(),
            agent_mcp_legacy: Vec::new(),
            agent_write_error: None,
            confirm_agent_delete: None,
            provider_form_open: false,
            provider_editing: None,
            provider_protocol: "openai".to_string(),
            provider_clear_key: false,
            provider_key_length: None,
            provider_write_error: None,
            confirm_provider_delete: None,
            model_form_open: false,
            model_editing: None,
            model_provider_choice: None,
            model_tools: true,
            model_image: false,
            model_thinking: false,
            model_write_error: None,
            confirm_model_delete: None,
            mcp_form_open: false,
            mcp_editing: None,
            mcp_transport: "stdio".to_string(),
            mcp_write_error: None,
            confirm_mcp_delete: None,
            providers_scroll: ScrollHandle::default(),
            models_scroll: ScrollHandle::default(),
            mcp_scroll: ScrollHandle::default(),
            provider_search,
            model_search,
            mcp_search,
            _provider_search_subscription: provider_search_sub,
            _model_search_subscription: model_search_sub,
            _mcp_search_subscription: mcp_search_sub,
            agent_search,
            workspace_search,
            _agent_search_subscription: agent_search_sub,
            _workspace_search_subscription: workspace_search_sub,
            tool_search,
            _tool_search_subscription: tool_search_sub,
            show_english: false,
            tool_detail: None,
            llm_form_inputs,
            agents_scroll: ScrollHandle::default(),
            selected_schedule: None,
            schedule_runs: Vec::new(),
            schedules_scroll: ScrollHandle::default(),
            skills_scroll: ScrollHandle::default(),
            permissions_scroll: ScrollHandle::default(),
            denylist_scroll: ScrollHandle::default(),
            config_scroll: ScrollHandle::default(),
            tools_tab: ToolsTab::default(),
            tools_scroll: ScrollHandle::default(),
            writable: false,
            backup_path: None,
            write_error: None,
            schedule_form_open: false,
            schedule_editing: None,
            schedule_name_input,
            schedule_cron_input,
            schedule_prompt_input,
            schedule_agent_input,
            schedule_write_error: None,
            schedule_model_choice: None,
            schedule_workspace_choice: None,
            schedule_permission_choice: None,
            schedule_recurring: true,
            confirm_delete: None,
            config_max_steps_input,
            config_agents_md_bytes_input,
            config_retention_days_input,
            // `None` for the model is "不翻译", the same state a fresh install shows;
            // the mode and the toggle come from the defaults above.
            config_translation_choice: None,
            config_permission_choice: Some(ConfigView::default().permission_mode.mode),
            config_agents_md_enabled: ConfigView::default().agents_md.enabled,
            config_write_error: None,
            theme_choice,
            lang: prefs.lang,
            _appearance_subscription: appearance_subscription,
            narrow,
            sidebar_open: false,
            _bounds_subscription: bounds_subscription,
        }
    }


    fn session_tasks(&self) -> Vec<&Task> {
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
    fn select_task(&mut self, task_id: String) {
        self.events = match &self.store {
            Some(store) => match store.list_events(&task_id) {
                Ok(events) => events,
                Err(error) => {
                    self.error = Some(format!("读取事件失败：{error}"));
                    Vec::new()
                }
            },
            None => Vec::new(),
        };
        self.selected_task = Some(task_id);
        self.events_scroll = ScrollHandle::default();
    }

    /// Selecting a schedule reads its history. `None` closes it: the source keeps
    /// the runs tab on whatever is selected, and a selection the page cannot see
    /// would be a trap.
    fn select_schedule(&mut self, schedule_id: String) {
        self.schedule_runs = match &self.store {
            Some(store) => match store.list_schedule_runs(&schedule_id, SCHEDULE_RUN_LIMIT) {
                Ok(runs) => runs,
                Err(error) => {
                    // A history that failed to read is not the same as one that is
                    // empty, so it is reported instead of shown as "never ran".
                    self.error = Some(format!("读取定时任务运行记录失败：{error}"));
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
    fn open_task(&mut self, session_id: String, task_id: String) {
        self.page = Page::Tasks;
        self.workspace_scope = None;
        self.selected_session = Some(session_id);
        self.select_task(task_id);
    }

    /// The workspace name behind the current scope, for the chip that clears it.
    fn scope_label(&self) -> Option<String> {
        let scope = self.workspace_scope.as_deref()?;
        Some(
            self.data
                .workspaces
                .iter()
                .find(|workspace| workspace.workspace_id == scope)
                .map(|workspace| workspace.name.clone())
                // A workspace row can be gone from a stale read while a session
                // still points at it; show the id rather than dropping the filter.
                .unwrap_or_else(|| scope.to_string()),
        )
    }

    /// Opening a workspace lands on that folder's most recently active
    /// conversation, the same place `openWorkspaceConsole` lands. The source
    /// creates a session when the folder has none; a read-only port cannot, so the
    /// empty state says so instead of inventing a conversation.
    fn open_workspace(&mut self, workspace_id: String) {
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

    fn sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let weak: WeakEntity<Self> = cx.weak_entity();
        let current = self.page;
        // Four groups, as in the source app. `SidebarGroup` draws the heading and
        // owns the items, which is why the groups are the sidebar's children
        // rather than a flat menu with heading rows wedged in.
        let mut groups = Vec::new();
        let lang = self.lang;
        for (group, pages) in NAV_GROUPS {
            let mut items = SidebarGroup::new(tr(lang, group));
            for &page in pages {
                let target = weak.clone();
                items = items.child(
                    SidebarMenuItem::new(page.label(lang))
                        .id(page.id())
                        .active(page == current)
                        // 侧栏菜单项自带悬停态（`sidebar/menu.rs` 用
                        // `sidebar_accent.opacity(0.8)`），所以这里直接用 `on_click`，
                        // 不经过 `Clickable`——再过一遍会把组件的选中态底色盖掉。
                        .on_click(move |_, _, app| {
                            let _ = target.update(app, |this, cx| {
                                this.page = page;
                                // Entering the console from the sidebar means "all
                                // conversations"; a workspace scope is set only by
                                // opening a workspace.
                                if page == Page::Tasks {
                                    this.workspace_scope = None;
                                }
                                // 窄窗里侧栏是临时拉开的：选完一页就该收回去，
                                // 否则页面还没看，先被它占了 255（ADR-055）。
                                this.sidebar_open = false;
                                cx.notify();
                            });
                        }),
                );
            }
            groups.push(items);
        }

        let theme = cx.theme();
        let header = v_flex()
            .px_3()
            .py_2()
            .gap_1()
            .child(div().text_base().child("ngy agent"))
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr(lang, "guiLocalRun")),
            );

        // 外观是这扇窗里唯一一个「设置」级的选择，所以放在导航脚下，而不是另开一页：
        // 它得在任何页面都点得到，而它改的正是整扇窗的底（ADR-051）。点一下走一档
        // （跟随系统 → 浅色 → 深色），标签写**当前值**——「跟随系统」不是藏起来的
        // 默认，是循环里的一档，所以不用再解释「怎么回到自动」。
        let choice = self.theme_choice;
        let theme_weak = weak.clone();
        let theme_toggle = div()
            .id("theme-toggle")
            .w_full()
            .px_2()
            .py_1()
            .rounded(theme.radius)
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(format!(
                "{} · {}",
                tr(lang, "guiAppearance"),
                choice.label(lang)
            ))
            .click(theme, move |_, window, cx| {
                let target = theme_weak.clone();
                let _ = target.update(cx, |this, cx| {
                    this.theme_choice = this.theme_choice.next();
                    apply_appearance(this.theme_choice, window, cx);
                    save_ui_prefs(UiPrefs {
                        theme: this.theme_choice,
                        lang: this.lang,
                    });
                    cx.notify();
                });
            });

        // 语言：六档摊成两行 chip，不做下拉。这扇窗里已经有一个同样的先例（工具页的
        // 「描述：中文 / English」），而下拉要弹出层、要焦点、要「点外面关掉」——为一个
        // 六选一的东西把这些引进来不值。每枚写的是**那门语言自己的名字**，一个只读得懂
        // 俄语的人不用先认得「Russian」才知道点哪个（ADR-061）。
        let mut languages = h_flex().flex_wrap().gap_1().px_2().child(
            div()
                .w_full()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(tr(lang, "languageLabel")),
        );
        for option in i18n::LOCALES {
            let active = option == lang;
            let target = weak.clone();
            languages = languages.child(
                div()
                    .id(SharedString::from(format!("lang-chip-{}", option.code())))
                    .px_2()
                    .py(px(2.))
                    .rounded(theme.radius)
                    .border_1()
                    .border_color(if active { theme.primary } else { theme.border })
                    .text_xs()
                    .text_color(if active {
                        theme.primary
                    } else {
                        theme.muted_foreground
                    })
                    .cursor_pointer()
                    .child(option.native())
                    .click(theme, move |_, _, cx| {
                        let _ = target.update(cx, |this, cx| {
                            if this.lang == option {
                                return;
                            }
                            this.lang = option;
                            save_ui_prefs(UiPrefs {
                                theme: this.theme_choice,
                                lang: this.lang,
                            });
                            cx.notify();
                        });
                    }),
            );
        }

        let footer = v_flex()
            .w_full()
            .gap_1()
            .pb_2()
            .child(theme_toggle)
            .child(languages);

        let mut sidebar = Sidebar::new("shell-nav")
            .collapsible(if self.narrow {
                SidebarCollapsible::Offcanvas
            } else {
                SidebarCollapsible::None
            })
            .collapsed(self.narrow && !self.sidebar_open)
            .header(header);
        for group in groups {
            sidebar = sidebar.child(group);
        }
        sidebar.footer(footer)
    }

    /// 页面标题那一行。窄窗里侧栏是收起的，必须留一个看得见的入口把它拉回来，
    /// 否则导航就只剩启动时那一页——收起来省下的宽度会把「怎么回去」一起收走
    /// （ADR-055）。宽窗没有这个按钮：侧栏一直在，按钮只会是个多余的方块。
    fn page_title(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut row = h_flex().items_center().gap_3();
        if self.narrow {
            let weak: WeakEntity<Self> = cx.weak_entity();
            row = row.child(
                SidebarToggleButton::new()
                    .collapsed(!self.sidebar_open)
                    .accessibility_label(tr(self.lang, "guiSidebar"))
                    .on_click(move |_, _, app| {
                        let _ = weak.update(app, |this, cx| {
                            this.sidebar_open = !this.sidebar_open;
                            cx.notify();
                        });
                    }),
            );
        }
        row.child(div().text_2xl().child(self.page.label(self.lang)))
            .into_any_element()
    }

    fn body(&self, cx: &mut Context<Self>) -> AnyElement {
        // 标题行先建：它要 `cx` 的可变借用（按钮的回调），而 `theme` 拿的是不可变借用，
        // 两者不能同时活着。
        let title = self.page_title(cx);
        let theme = cx.theme();
        // A failed load is a banner over an otherwise empty page, not a different
        // page: the web admin keeps rendering the overview with zeroed counters
        // and an "unavailable" health, and that is the state an operator can act
        // on (it still says where the data should have come from).
        // 表格按 977 设计（`CONTENT`）。窗口窄于它时，整页横向滚动，而不是把右边
        // 一列裁掉：裁掉的那一列用户既看不见也点不到，滚一下至少还在（ADR-049）。
        //
        // 窄窗（< 1280）先把侧栏让出去，页面拿回那 255（ADR-055）：从 1280 掉到 1024
        // 时，少的是侧栏而不是表格的右列。留白同时收到 16，多留一点给内容。
        let padding = if self.narrow {
            NARROW_PAGE_PADDING
        } else {
            PAGE_PADDING
        };
        let mut page = v_flex()
            .flex_1()
            .h_full()
            .min_w(px(CONTENT_MIN_WIDTH))
            .p(px(padding))
            .gap_4()
            .child(title)
            .child(
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(self.page.summary(self.lang)),
            );
        if let Some(error) = &self.error {
            page = page.child(
                div()
                    .p_4()
                    .rounded_lg()
                    .border_1()
                    .border_color(theme.danger)
                    .text_sm()
                    .child(error.clone()),
            );
        }

        let content = match self.page {
            Page::Overview => self.overview(cx),
            Page::Tasks => self.tasks_page(cx),
            Page::Schedules => self.schedules_page(cx),
            Page::Tools => self.tools_page(cx),
            Page::Config => self.config_page(cx),
            Page::Skills => self.skills_page(cx),
            Page::Permissions => self.permissions_page(cx),
            Page::Denylist => self.denylist_page(cx),
            Page::Memories => self.memories_page(cx),
            Page::Agents => self.agents_page(cx),
            Page::Models => self.models_page(cx),
            Page::Providers => self.providers_page(cx),
            Page::Mcp => self.mcp_page(cx),
            Page::Workspaces => self.settings_table(cx),
        };
        // 横向滚动在这里没有可见的滚动条：gpui 只为它预留布局宽度，不画它；会画的是
        // gpui-component 的 `overflow_x_scrollbar`，但它把内容改成 `w_auto`，1280 下
        // 卡片就拉成一排不再换行（ADR-059 有实拍）。所以下限仍钉在 1009。
        //
        // 纵向同理：`overflow_y_scroll` 只裁不画，内容比窗口高时界面上没有「下面还有」
        // 的线索。
        v_flex()
            .id("page-scroll")
            .flex_1()
            .h_full()
            .overflow_x_scroll()
            .child(page.child(content))
            .into_any_element()
    }

    fn overview(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let data = &self.data;

        // The five tiles are the five things the shell loads beside the session
        // list. They are readouts, not links, until the pages behind them exist.
        let stats = h_flex()
            .gap_3()
            .child(stat_card(theme, "会话", data.sessions.len()))
            .child(stat_card(theme, "智能体", data.agents.len()))
            .child(stat_card(theme, "工具", data.tools))
            .child(stat_card(theme, "模型", data.models.len()))
            .child(stat_card(theme, "提供商", data.providers.len()));

        let weak: WeakEntity<Self> = cx.weak_entity();
        // 同一行的卡片拉到一样高：一段多行预览会把邻居的下边框留在半空（走查所见）。
        let mut workspace_grid = h_flex().flex_wrap().items_stretch().gap_3();
        if data.workspaces.is_empty() {
            workspace_grid = workspace_grid.child(empty_note(theme, "还没有工作区"));
        } else {
            for workspace in &data.workspaces {
                let workspace_id = workspace.workspace_id.clone();
                let target = weak.clone();
                workspace_grid = workspace_grid.child(
                    workspace_card(theme, workspace)
                        .id(SharedString::from(format!("card-{workspace_id}")))
                        .cursor_pointer()
                        .click(theme, move |_, _, app| {
                            let workspace_id = workspace_id.clone();
                            let _ = target.update(app, |this, cx| {
                                this.open_workspace(workspace_id);
                                cx.notify();
                            });
                        }),
                );
            }
        }

        // "Global tasks" is the session-level view: the conversations no workspace
        // owns and that have run at least once, most recently active first. The
        // stored timestamps share one format, so their text order is time order.
        let mut global: Vec<&Session> = data
            .sessions
            .iter()
            .filter(|session| session.workspace_id.is_none() && session.task_count > 0)
            .collect();
        global.sort_by(|left, right| right.updated_at.cmp(&left.updated_at));

        let mut session_list = h_flex().flex_wrap().items_stretch().gap_3();
        if global.is_empty() {
            session_list = session_list.child(empty_note(theme, "没有独立的全局会话"));
        } else {
            for session in &global {
                session_list = session_list.child(session_card(
                    theme,
                    session,
                    data.previews.get(&session.session_id),
                ));
            }
        }

        // Order follows the source page: the workspaces are the entry point, the
        // KPIs and the environment readout sit underneath them
        // (`pages/OverviewPage.jsx`).
        v_flex()
            .id("overview-scroll")
            .flex_1()
            .gap_4()
            .overflow_y_scroll()
            .track_scroll(&self.overview_scroll)
            .child(section_title(
                theme,
                "工作区",
                "每个卡片对应会话开始时所在的文件夹",
            ))
            .child(workspace_grid)
            .child(section_title(
                theme,
                "全局会话",
                "未被工作区归属、且已运行过的会话",
            ))
            .child(session_list)
            .child(stats)
            .child(section_title(theme, "运行环境", "数据来源与外部服务的连接情况"))
            .child(system_panel(theme, data))
            .into_any_element()
    }

    /// The console, three columns: every conversation, the selected one's turns,
    /// and the selected turn's log. They are three different questions ("what
    /// have I run", "what happened in this conversation", "what happened in this
    /// turn"), so they stack side by side rather than as tabs.
    ///
    /// The log is read when a turn is clicked, not up front: 7,681 event lines is
    /// 2 MB of metadata for a page that shows one turn at a time.
    fn tasks_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();

        // A workspace-scoped console shows that folder's conversations only. The
        // source compares `workspace_id or ""` against the scope, so a session
        // with no workspace never matches (`ensureWorkspaceSession`).
        let mut sessions: Vec<&Session> = self
            .data
            .sessions
            .iter()
            .filter(|session| match self.workspace_scope.as_deref() {
                None => true,
                Some(scope) => session.workspace_id.as_deref() == Some(scope),
            })
            .collect();
        sessions.sort_by(|left, right| right.updated_at.cmp(&left.updated_at));

        let mut session_column = v_flex()
            .id("console-sessions")
            .w(px(SESSION_PANE_WIDTH))
            .h_full()
            .gap_1()
            .p_3()
            .border_r_1()
            .border_color(theme.border)
            .overflow_y_scroll()
            .child(pane_title(theme, "会话", sessions.len()));

        // The scope is a filter, and a filter the user cannot see is a trap: the
        // chip names the folder and clears it on click.
        if let Some(label) = self.scope_label() {
            let target = weak.clone();
            session_column = session_column.child(
                h_flex()
                    .id("clear-workspace-scope")
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(theme.primary)
                    .cursor_pointer()
                    .child(
                        div()
                            .text_xs()
                            .text_ellipsis()
                            .pr_4()
                            .child(format!("工作区：{label}")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child("×"),
                    )
                    .click(theme, move |_, _, app| {
                        let _ = target.update(app, |this, cx| {
                            this.workspace_scope = None;
                            cx.notify();
                        });
                    }),
            );
        }
        if sessions.is_empty() {
            let hint = if self.workspace_scope.is_some() {
                "这个工作区还没有会话"
            } else {
                "还没有会话"
            };
            session_column = session_column.child(empty_note(theme, hint));
        }
        for session in &sessions {
            let id = session.session_id.clone();
            let selected = self.selected_session.as_deref() == Some(id.as_str());
            let target = weak.clone();
            session_column = session_column.child(
                row(theme, selected)
                    .id(SharedString::from(format!("session-{id}")))
                    .child(
                        div()
                            .text_sm()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .pr_4()
                            .child(session_title(session)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(format!(
                                "{} 轮 · {}",
                                session.task_count,
                                date_of(&session.updated_at)
                            )),
                    )
                    .click(theme, move |_, _, app| {
                        let id = id.clone();
                        let _ = target.update(app, |this, cx| {
                            this.selected_session = Some(id);
                            clear_task_selection(this);
                            cx.notify();
                        });
                    }),
            );
        }

        let tasks = self.session_tasks();
        let mut task_column = v_flex()
            .id("console-tasks")
            .w(px(TASK_PANE_WIDTH))
            .h_full()
            .gap_1()
            .p_3()
            .border_r_1()
            .border_color(theme.border)
            .overflow_y_scroll()
            .track_scroll(&self.tasks_scroll)
            .child(pane_title(theme, "对话", tasks.len()));
        if tasks.is_empty() {
            task_column = task_column.child(empty_note(theme, "这个会话还没有对话"));
        }
        for task in &tasks {
            let id = task.task_id.clone();
            let selected = self.selected_task.as_deref() == Some(id.as_str());
            let dot = match task.status.as_str() {
                "success" => theme.success,
                "failed" => theme.danger,
                "running" | "waiting" => theme.info,
                _ => theme.muted_foreground,
            };
            let target = weak.clone();
            task_column = task_column.child(
                row(theme, selected)
                    .id(SharedString::from(format!("task-{id}")))
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(div().w(px(6.)).h(px(6.)).rounded_full().bg(dot))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(task.status.clone()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(format!("{} 条事件", task.event_count)),
                            ),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_ellipsis()
                            .pr_4()
                            .child(shorten(&task.query, 80)),
                    )
                    .click(theme, move |_, _, app| {
                        let id = id.clone();
                        let _ = target.update(app, |this, cx| {
                            this.select_task(id);
                            cx.notify();
                        });
                    }),
            );
        }

        let selected_task = self
            .selected_task
            .as_deref()
            .and_then(|id| self.data.tasks.iter().find(|task| task.task_id == id));

        let mut event_column = v_flex()
            .id("console-events")
            .flex_1()
            // 日志栏是这一行里唯一的弹性列，而它的内容（整条 URL）没有可断的位置：
            // 不放开 min-width，`flex_1` 会被 min-content 顶宽，把整页撑出窗口（ADR-056）。
            .min_w(px(0.))
            .h_full()
            .gap_1()
            .p_3()
            .overflow_y_scroll()
            .track_scroll(&self.events_scroll);
        match selected_task {
            None => {
                event_column = event_column.child(empty_note(theme, "选择一个对话，查看它的执行日志"));
            }
            Some(task) => {
                event_column = event_column
                    .child(pane_title(theme, "执行日志", self.events.len()))
                    .child(
                        div()
                            .pb_2()
                            .text_sm()
                            .child(shorten(&task.query, 120)),
                    );
                if self.events.is_empty() {
                    event_column = event_column.child(empty_note(theme, "这一轮没有记录事件"));
                }
                for event in &self.events {
                    event_column = event_column.child(event_row(theme, event));
                }
            }
        }

        h_flex()
            .flex_1()
            .gap_0()
            .child(session_column)
            .child(task_column)
            .child(event_column)
            .into_any_element()
    }

    /// The tools page: three tabs over one panel, as the source has it.
    ///
    /// The inventory is code, not rows (`dao_rs::TOOLS`); the two backend tabs are one
    /// `settings` row each. They share a page because the sidebar advertises one
    /// "tools" entry (`ToolsPage.jsx`), and because the two forms only make sense
    /// beside the tools they configure.
    fn tools_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        // 只读一次：列表与计数必须问同一个问题（`InputState::value` 不能在渲染中
        // 来回读两次而期望它不变）。
        let keyword = self.tool_search.read(cx).value().to_string();

        let mut strip = h_flex().gap_2();
        for tab in ToolsTab::ALL {
            let target = weak.clone();
            let active = self.tools_tab == tab;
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
                    .child(tab.label())
                    .click(theme, move |_, _, app| {
                        let _ = target.update(app, |this, cx| {
                            // A tab switch starts at the top: keeping the catalog's
                            // offset would drop the reader halfway into the list.
                            this.tools_tab = tab;
                            this.tools_scroll = ScrollHandle::default();
                            cx.notify();
                        });
                    }),
            );
        }

        // 语言开关照源放在标题栏，且只在清单这一档出现：网络两档没有描述可切
        // （`canToggleLanguage = tab.key === "tools" && locale !== "en"`）。它只
        // 改**显示**哪种语言，不改搜索——行下方的注释与 ADR-046 说的是同一件事。
        if self.tools_tab == ToolsTab::Catalog {
            let target = weak.clone();
            let english = self.show_english;
            strip = strip
                .child(div().flex_1())
                .child(
                    div()
                        .id("tools-language-toggle")
                        .px_3()
                        .py_1()
                        .rounded_md()
                        .border_1()
                        .border_color(if english { theme.primary } else { theme.border })
                        .text_color(if english {
                            theme.primary
                        } else {
                            theme.muted_foreground
                        })
                        .text_sm()
                        .cursor_pointer()
                        .child(if english {
                            "描述：English"
                        } else {
                            "描述：中文"
                        })
                        .click(theme, move |_, _, app| {
                            let _ = target.update(app, |this, cx| {
                                this.show_english = !this.show_english;
                                cx.notify();
                            });
                        }),
                );
        }

        let body = match self.tools_tab {
            ToolsTab::Catalog => self.tool_catalog(theme, &keyword, weak.clone()),
            ToolsTab::WebSearch => web_backend_panel(
                theme,
                "tools-websearch-scroll",
                "联网搜索",
                &self.data.network.search,
                &dao_rs::SEARCH_PROVIDERS,
                "WEB_SEARCH_*",
                "页面上的设置优先于 .env 里的 WEB_SEARCH_*。只读视图：写入由 web 端的联网搜索面板完成。",
            ),
            ToolsTab::WebFetch => web_backend_panel(
                theme,
                "tools-webfetch-scroll",
                "网页抓取",
                &self.data.network.fetch,
                &dao_rs::FETCH_PROVIDERS,
                "WEB_FETCH_*",
                "页面上的设置优先于 .env 里的 WEB_FETCH_*。只读视图：写入由 web 端的网页抓取面板完成。",
            ),
        };

        v_flex()
            .flex_1()
            .min_h(px(0.))
            .gap_4()
            .child(strip)
            .child(body)
            .into_any_element()
    }

    /// The inventory tab. It is code, not rows (`dao_rs::TOOLS`), and the admin
    /// groups it by category instead of listing 32 names flat — a reader looking
    /// for "what can touch the network" should not have to scan file tools first.
    ///
    /// 与源页面同形：一句提示、一条搜索栏，然后按类别分组。筛掉的组整组不画，
    /// 组头数字是该组**命中**的行数——`groupTools` 只把有行的类别放进桶里，所以
    /// 源也不会留下空组标题。
    ///
    /// Descriptions are cut at 140 characters, like the source row; the full text and
    /// the parameter schema are a click away, in the row's detail block (ADR-048).
    /// 一行一画、展开的那一行带底色：桌面端的表格都点行，源每行末尾那颗「详情」
    /// 按钮在这里没有第二次必要。
    fn tool_catalog(&self, theme: &Theme, keyword: &str, weak: WeakEntity<Self>) -> AnyElement {
        let matched = dao_rs::TOOLS
            .iter()
            .filter(|tool| tool_matches(keyword, tool))
            .count();
        let total = dao_rs::TOOLS.len();

        let mut content = v_flex().gap_4();

        for (category, label) in tool_categories() {
            let tools: Vec<&dao_rs::ToolSpec> = dao_rs::TOOLS
                .iter()
                .filter(|tool| tool.category == category && tool_matches(&keyword, tool))
                .collect();
            if tools.is_empty() {
                continue;
            }
            let mut rows = v_flex();
            for tool in &tools {
                let agents = agent_names(tool, &self.data.agents);
                let open = self.tool_detail.as_deref() == Some(tool.name);
                rows = rows.child(tool_row(
                    theme,
                    tool,
                    &agents,
                    self.show_english,
                    open,
                    weak.clone(),
                ));
                if open {
                    rows = rows.child(tool_detail_block(
                        theme,
                        tool,
                        &self.data.agents,
                        self.show_english,
                        weak.clone(),
                    ));
                }
            }
            content = content.child(
                v_flex()
                    .gap_2()
                    .child(
                        h_flex()
                            .items_center()
                            .justify_between()
                            .child(div().text_sm().child(label))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(tools.len().to_string()),
                            ),
                    )
                    .child(table_frame(theme).child(tool_header(theme)).child(rows)),
            );
        }

        // `toolListEmpty` 与 `managerSearchNoMatch` 是两句不同的话：前者说清单本身
        // 是空的，后者说筛选把行都筛掉了——把后者说成「暂无」，会让人去查注册表，
        // 而问题在搜索框里。
        let list: AnyElement = if matched == 0 {
            empty_note(
                theme,
                if total == 0 {
                    "暂无工具"
                } else {
                    "没有匹配结果"
                },
            )
            .into_any_element()
        } else {
            content.into_any_element()
        };

        // 常显的竖直滚动条叠在列表自己的视口上（`Scrollbar` 读的是 handle 的
        // bounds，所以只要它是这个盒子的兄弟节点，位置就自动对）。gpui 的
        // `overflow_y_scroll` 只裁不画，没有这条，下面的分类看上去就是「没有了」。
        // 外面这层必须是 `v_flex`：`div()` 默认 `display: Block`，block 容器里
        // 的 `flex_1` 不起作用，列表又会按内容撑高、什么也滚不动。
        v_flex()
            .relative()
            .flex_1()
            .min_h(px(0.))
            .child(
                v_flex()
                    .id("tools-catalog-scroll")
                    .flex_1()
                    .min_h(px(0.))
                    .gap_4()
                    .overflow_y_scroll()
                    .track_scroll(&self.tools_scroll)
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child("列出智能体可调用的全部工具，可查看权限门禁与参数结构。"),
                    )
                    .child(manager_search_bar(theme, &self.tool_search, matched, total))
                    .child(list),
            )
            .child(Scrollbar::vertical(&self.tools_scroll).mode(ScrollbarMode::Always))
            .into_any_element()
    }

    /// Stage what the root box holds. Nothing is written until the save button.
    fn add_skill_root(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.skill_roots_error = None;
        let text = self.skill_root_input.read(cx).value().trim().to_string();
        if text.is_empty() {
            return;
        }
        if text.chars().count() > dao_rs::MAX_SKILL_ROOT_CHARS {
            self.skill_roots_error =
                Some(format!("路径最长 {} 字。", dao_rs::MAX_SKILL_ROOT_CHARS));
            return;
        }
        // The route's own duplicate rule, asked before the save: the form should never
        // hold a row that a save would silently drop. `normalize` is the authority on
        // "same folder", so it is asked rather than a second string comparison.
        let mut probe = self.skill_roots_draft.clone();
        probe.push(dao_rs::SkillRoot {
            path: text.clone(),
            is_default: false,
        });
        if dao_rs::normalize_skill_roots(&probe).len() == self.skill_roots_draft.len() {
            self.skill_roots_error = Some("这个文件夹已经在列表里。".to_string());
            return;
        }
        // The first root is the default, because a list with none is what the route
        // refuses; starting the flag here keeps the form showing what a save stores.
        let is_default = self.skill_roots_draft.is_empty();
        self.skill_roots_draft.push(dao_rs::SkillRoot {
            path: text,
            is_default,
        });
        self.skill_root_input
            .update(cx, |state, cx| state.set_value("", window, cx));
    }

    /// Drop one staged root, promoting the first remaining one when it was the default.
    fn remove_skill_root(&mut self, index: usize) {
        self.skill_roots_error = None;
        if index >= self.skill_roots_draft.len() {
            return;
        }
        let was_default = self.skill_roots_draft[index].is_default;
        self.skill_roots_draft.remove(index);
        if was_default {
            if let Some(first) = self.skill_roots_draft.first_mut() {
                first.is_default = true;
            }
        }
    }

    /// Mark one staged root as the copy target; the others lose the flag.
    fn set_default_skill_root(&mut self, index: usize) {
        self.skill_roots_error = None;
        for (position, root) in self.skill_roots_draft.iter_mut().enumerate() {
            root.is_default = position == index;
        }
    }

    /// `PUT /api/admin/skills-roots`: the whole list, in one write.
    fn save_skill_roots(&mut self) {
        self.skill_roots_error = None;
        if !self.writable {
            self.skill_roots_error = Some("只读模式，无法写入。".to_string());
            return;
        }
        let draft = self.skill_roots_draft.clone();
        let written = match self.store.as_ref() {
            None => return,
            Some(store) => store.set_skill_roots(&draft),
        };
        match written {
            Err(error) => self.skill_roots_error = Some(error.detail()),
            Ok(roots) => {
                // What the store read back, not what was typed: normalization is the
                // answer, and the form should show it before the next save.
                self.skill_roots_draft = roots;
                if let Err(error) = self.reload_skills() {
                    self.skill_roots_error = Some(error);
                }
            }
        }
    }

    /// `POST /api/skills/import`: copy the folder the box names into the default root.
    ///
    /// The root is not a field here, because the route's default is the only one the
    /// source page ever uses too: its dialog installs, it never asks where.
    fn import_skill(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.skill_import_error = None;
        self.skill_delete_error = None;
        if !self.writable {
            self.skill_import_error = Some("只读模式，无法写入。".to_string());
            return;
        }
        let source = self.skill_import_input.read(cx).value().trim().to_string();
        if source.is_empty() {
            self.skill_import_error = Some("请填写要导入的本地文件夹。".to_string());
            return;
        }
        match skill_rs::import_into_roots(&self.data.skill_roots, "", &source) {
            Err(error) => self.skill_import_error = Some(error.detail()),
            Ok(_) => {
                self.skill_import_input
                    .update(cx, |state, cx| state.set_value("", window, cx));
                if let Err(error) = self.reload_skills() {
                    self.skill_import_error = Some(error);
                }
            }
        }
    }

    /// `DELETE /api/skills/{name}?root=…`, in two clicks.
    ///
    /// The pair is what is remembered, because the folder name alone is ambiguous the
    /// moment two roots hold the same skill — which is exactly the case the page
    /// groups by root to show.
    fn click_delete_skill(&mut self, root: &str, name: &str) {
        self.skill_delete_error = None;
        if !self.writable {
            self.skill_delete_error = Some("只读模式，无法写入。".to_string());
            return;
        }
        let pair = (root.to_string(), name.to_string());
        if self.confirm_skill_delete.as_ref() != Some(&pair) {
            self.confirm_skill_delete = Some(pair);
            return;
        }
        self.confirm_skill_delete = None;
        match skill_rs::delete_skill_from_roots(&self.data.skill_roots, name, root) {
            Err(error) => self.skill_delete_error = Some(error.detail()),
            Ok(()) => {
                if let Err(error) = self.reload_skills() {
                    self.skill_delete_error = Some(error);
                }
            }
        }
    }

    /// Re-read the roots and rescan them after a write.
    ///
    /// Scoped to the skills page, like `reload_memories`: a failed reread must not turn
    /// a saved list into an error on some other page.
    fn reload_skills(&mut self) -> Result<(), String> {
        let loaded = match self.store.as_ref() {
            None => return Ok(()),
            Some(store) => load_skills(store)?,
        };
        self.data.skill_roots = loaded.roots;
        self.data.skills = loaded.skills;
        self.data.skill_default_root = loaded.default_root;
        self.data.skill_root_source = loaded.source;
        Ok(())
    }

    /// Re-read both policy files after a write.
    ///
    /// Both, not just the one that changed: they are two files read by one page pair,
    /// and a reload that touched only one would leave the other page showing rules a
    /// write had just removed from disk.
    fn reload_policies(&mut self) -> Result<(), String> {
        let root = self.policy_root.clone();
        let permission = policy_rs::permission::load(policy_rs::permission::resolve_path(&root));
        self.data.permission_rules_path = permission.posix_path();
        self.data.permission_rules_present = permission.present;
        self.data.permission_rules = permission.rules;
        // A filter that names a tool with no rules left is dropped here rather than
        // kept: the source keeps it and its `<select>` then *displays* "all" while
        // still filtering by the vanished tool (see `prune_permission_tool`).
        self.permission_tool = prune_permission_tool(self.permission_tool.as_ref(), &self.data.permission_rules);

        let deny = policy_rs::deny::load(policy_rs::deny::resolve_path(&root));
        self.data.deny_path = deny.posix_path();
        self.data.deny_present = deny.present;
        self.data.deny_rules = deny.rules;
        self.data.deny_problems = deny.problems;
        Ok(())
    }

    /// `DELETE /api/admin/permission-rules?tool=…&target=…`, two clicks.
    ///
    /// The pair is the identity, so the armed state is the pair and not an index: a
    /// reload between the two clicks must not make the second click delete a different
    /// row. Removing an approval only makes the gate ask again, but the click is
    /// destructive all the same, and the source has no undo either.
    fn click_remove_permission_rule(&mut self, tool: String, target: String) {
        self.permission_write_error = None;
        if !self.writable {
            self.permission_write_error = Some("只读模式，无法写入。".to_string());
            return;
        }
        let key = (tool.clone(), target.clone());
        if self.confirm_permission_delete.as_ref() != Some(&key) {
            self.confirm_permission_delete = Some(key);
            return;
        }
        self.confirm_permission_delete = None;
        let path = policy_rs::permission::resolve_path(&self.policy_root);
        match policy_rs::permission::remove(&path, &tool, &target) {
            Ok(()) => {
                if let Err(error) = self.reload_policies() {
                    self.permission_write_error = Some(error);
                }
            }
            Err(error) => self.permission_write_error = Some(error.detail()),
        }
    }

    /// Open the blacklist form on an empty draft.
    fn open_deny_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.deny_form_open = true;
        self.deny_write_error = None;
        self.confirm_deny_delete = None;
        self.deny_tool_match = policy_rs::deny::MATCH_FIXED.to_string();
        self.deny_tool_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.deny_reason_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.deny_args = vec![DenyArgRow::new(window, cx)];
    }

    /// Add one argument condition box. A row cannot be added without a window: its
    /// inputs are entities.
    fn add_deny_arg(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.deny_write_error = None;
        self.deny_args.push(DenyArgRow::new(window, cx));
    }

    fn remove_deny_arg(&mut self, index: usize) {
        self.deny_write_error = None;
        if index < self.deny_args.len() && self.deny_args.len() > 1 {
            self.deny_args.remove(index);
        }
    }

    /// A name clicked in one of the form's two pickers.
    ///
    /// The pickers write into the same `InputState` the text box would have owned, so
    /// the value has one home and `submit_deny_rule` needs no second path. Picking a
    /// tool also runs `chooseTool`'s pruning: a row whose field the new tool does not
    /// declare is cleared in place, because a rule naming an argument the tool never
    /// receives is a rule that never matches.
    fn pick_deny_name(
        &mut self,
        value: String,
        slot: DenyPickSlot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.deny_write_error = None;
        match slot {
            DenyPickSlot::Tool => {
                self.deny_tool_input
                    .update(cx, |state, cx| state.set_value(value.clone(), window, cx));
                let declared = deny_parameter_names(&value);
                let fields: Vec<String> = self
                    .deny_args
                    .iter()
                    .map(|row| row.field.read(cx).value().to_string())
                    .collect();
                for (row, field) in self
                    .deny_args
                    .iter()
                    .zip(deny_prune_fields(&fields, declared))
                {
                    if row.field.read(cx).value().as_ref() != field {
                        row.field
                            .update(cx, |state, cx| state.set_value(field, window, cx));
                    }
                }
            }
            DenyPickSlot::Argument(index) => {
                if let Some(row) = self.deny_args.get_mut(index) {
                    row.field
                        .update(cx, |state, cx| state.set_value(value, window, cx));
                }
            }
        }
        cx.notify();
    }

    /// `POST /api/admin/denylist`, from the form.
    ///
    /// The page's two checks come first, in the same order the source's `submit` does
    /// them: a blank tool is a message, and a half-filled argument row is refused
    /// instead of being sent as "one condition with an empty value" — the prefix that
    /// would then block every call of that tool.
    fn submit_deny_rule(&mut self, cx: &mut Context<Self>) {
        self.deny_write_error = None;
        if !self.writable {
            self.deny_write_error = Some("只读模式，无法写入。".to_string());
            return;
        }
        let tool = self.deny_tool_input.read(cx).value().to_string();
        if tool.trim().is_empty() {
            self.deny_write_error = Some("工具名不能为空。".to_string());
            return;
        }

        let mut args = Vec::new();
        for row in &self.deny_args {
            let field = row.field.read(cx).value().to_string();
            let value = row.value.read(cx).value().to_string();
            if field.trim().is_empty() && value.trim().is_empty() {
                continue;
            }
            if field.trim().is_empty() || value.trim().is_empty() {
                self.deny_write_error =
                    Some("参数条件的字段和值要么都填，要么都不填。".to_string());
                return;
            }
            args.push(DenyArgumentDraft {
                field,
                match_kind: row.match_kind.clone(),
                value,
            });
        }

        let draft = DenyRuleDraft {
            // Empty, so the route invents the `ui-` id; the desktop form has no id box.
            id: String::new(),
            tool,
            tool_match: self.deny_tool_match.clone(),
            args,
            reason: self.deny_reason_input.read(cx).value().to_string(),
        };
        let rule = match policy_rs::deny::build_rule(&draft) {
            Ok(rule) => rule,
            Err(error) => {
                self.deny_write_error = Some(error.detail());
                return;
            }
        };
        let path = policy_rs::deny::resolve_path(&self.policy_root);
        match policy_rs::deny::add(&path, &rule) {
            Ok(()) => {
                self.deny_form_open = false;
                if let Err(error) = self.reload_policies() {
                    self.deny_write_error = Some(error);
                }
            }
            Err(error) => self.deny_write_error = Some(error.detail()),
        }
    }

    /// `DELETE /api/admin/denylist?id=…`, two clicks. The id is what the file keys on,
    /// so it is the armed state.
    fn click_remove_deny_rule(&mut self, id: String) {
        self.deny_write_error = None;
        if !self.writable {
            self.deny_write_error = Some("只读模式，无法写入。".to_string());
            return;
        }
        if self.confirm_deny_delete.as_deref() != Some(id.as_str()) {
            self.confirm_deny_delete = Some(id);
            return;
        }
        self.confirm_deny_delete = None;
        let path = policy_rs::deny::resolve_path(&self.policy_root);
        match policy_rs::deny::remove(&path, &id) {
            Ok(()) => {
                if let Err(error) = self.reload_policies() {
                    self.deny_write_error = Some(error);
                }
            }
            Err(error) => self.deny_write_error = Some(error.detail()),
        }
    }

    /// The skills library: where the folders are, and what is in each of them.
    ///
    /// The source page is one table under a search bar, a root editor and three
    /// buttons (add, refresh, delete). What a flat list cannot say is kept: which
    /// root each skill came from, and which root an import would land in — hence a
    /// root panel first, then one section per root.
    ///
    /// The two `eli5` entries on this machine are the reason the grouping is not
    /// cosmetic: two roots hold a folder of that name, and a merged list would show
    /// one line and hide the other.
    ///
    /// Write mode adds the root editor's controls, an import box (a local folder
    /// copied into the default root — the source dialog's folder picker, ZIP and
    /// GitHub faces all end at the same route, and this window has no picker) and a
    /// two-step remove per row, armed by `(root, name)` so two roots holding the
    /// same folder name cannot be confused. Search and paging are still not here.
    fn skills_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let data = &self.data;
        let weak: WeakEntity<Self> = cx.weak_entity();

        // Write mode shows the **draft**, not the stored list. The page is a form there,
        // and a form showing a different list from the one a save would store is the
        // one thing worse than no form at all.
        let shown: Vec<(String, bool)> = if self.writable {
            self.skill_roots_draft
                .iter()
                .map(|root| (root.path.clone(), root.is_default))
                .collect()
        } else {
            data.skill_roots
                .iter()
                .map(|root| (root.path.clone(), root.is_default))
                .collect()
        };
        let shown_default = shown
            .iter()
            .find(|(_, is_default)| *is_default)
            .map(|(path, _)| path.clone())
            .unwrap_or_default();

        // The source panel's `.skill-search-bar`: a scope and a box, filtering the list
        // already loaded. Read, not stored — the input owns the text, and copying it
        // into a field is how a search box ends up one keystroke behind the list.
        let query = self.skill_search.read(cx).value().to_string();
        let needle = query.trim().to_string();
        let filtering = !needle.is_empty();
        let visible: Vec<&Skill> = data
            .skills
            .iter()
            .filter(|skill| skill_matches(&query, self.skill_scope, skill))
            .collect();

        let mut roots_panel = v_flex()
            .flex_shrink_0()
            .gap_2()
            .p_4()
            .rounded_lg()
            .border_1()
            .border_color(theme.border)
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_6()
                    .child(fact(theme, "根文件夹", shown.len().to_string()))
                    .child(fact(theme, "技能", data.skills.len().to_string()))
                    .child(fact(
                        theme,
                        "默认根",
                        if shown_default.is_empty() {
                            "-".to_string()
                        } else {
                            shown_default.clone()
                        },
                    ))
                    .child(fact(
                        theme,
                        "来源",
                        skill_root_source_label(data.skill_root_source).to_string(),
                    )),
            );
        for (index, (path, is_default)) in shown.iter().enumerate() {
            let count = data.skills.iter().filter(|skill| skill.root == *path).count();
            let mut line = h_flex()
                .id(SharedString::from(format!("skill-root-{index}")))
                .gap_3()
                .items_center()
                .child(div().flex_1().text_sm().child(path.clone()));
            if *is_default {
                line = line.child(status_badge(theme, "默认", theme.primary).into_any_element());
            }
            line = line.child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(format!("{count} 个技能")),
            );
            if self.writable {
                if !*is_default {
                    let target = weak.clone();
                    let chosen = index;
                    line = line.child(
                        action_button(theme, "设为默认", false)
                            .id(SharedString::from(format!("skill-default-{index}")))
                            .click(theme, move |_, _, app| {
                                let _ = target.update(app, |this, cx| {
                                    this.set_default_skill_root(chosen);
                                    cx.notify();
                                });
                            }),
                    );
                }
                let target = weak.clone();
                let removed = index;
                line = line.child(
                    action_button(theme, "移除", true)
                        .id(SharedString::from(format!("skill-remove-{index}")))
                        .click(theme, move |_, _, app| {
                            let _ = target.update(app, |this, cx| {
                                this.remove_skill_root(removed);
                                cx.notify();
                            });
                        }),
                );
            }
            roots_panel = roots_panel.child(line);
        }

        if self.writable {
            // One box, one button: adding a root is the only edit that needs typing, so
            // it gets the row, and "add" only stages the entry — the save below writes.
            let add_target = weak.clone();
            roots_panel = roots_panel
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(
                            div()
                                .flex_1()
                                .child(Input::new(&self.skill_root_input).cleanable(true)),
                        )
                        .child(
                            action_button(theme, "添加", false)
                                .id("skill-add")
                                .click(theme, move |_, window, app| {
                                    let _ = add_target.update(app, |this, cx| {
                                        this.add_skill_root(window, cx);
                                        cx.notify();
                                    });
                                }),
                        ),
                );
            let save_target = weak.clone();
            roots_panel = roots_panel.child(
                h_flex()
                    .gap_3()
                    .items_center()
                    .child(
                        action_button(theme, "保存技能根", false)
                            .id("skill-save")
                            .click(theme, move |_, _, app| {
                                let _ = save_target.update(app, |this, cx| {
                                    this.save_skill_roots();
                                    cx.notify();
                                });
                            }),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child("保存会整体替换列表，并按新列表重新扫描技能。"),
                    ),
            );
            if let Some(error) = &self.skill_roots_error {
                roots_panel = roots_panel.child(
                    div()
                        .text_xs()
                        .text_color(theme.red)
                        .child(error.clone()),
                );
            }

            // Import copies a folder into the default root, so the line says where it
            // will land: the answer changes the moment the save above is used.
            let import_target = weak.clone();
            roots_panel = roots_panel.child(
                v_flex()
                    .gap_2()
                    .child(
                        h_flex()
                            .gap_3()
                            .items_center()
                            .child(
                                div()
                                    .flex_1()
                                    .child(Input::new(&self.skill_import_input).cleanable(true)),
                            )
                            .child(
                                action_button(theme, "导入", false)
                                    .id("skill-import")
                                    .click(theme, move |_, window, app| {
                                        let _ = import_target.update(app, |this, cx| {
                                            this.import_skill(window, cx);
                                            cx.notify();
                                        });
                                    }),
                            ),
                    )
                    .child(div().text_xs().text_color(theme.muted_foreground).child(format!(
                        "复制到这个文件夹：{}；源文件夹名就是技能名，同名不覆盖。",
                        if data.skill_default_root.is_empty() {
                            "-"
                        } else {
                            data.skill_default_root.as_str()
                        }
                    ))),
            );
            if let Some(error) = &self.skill_import_error {
                roots_panel = roots_panel.child(
                    div()
                        .text_xs()
                        .text_color(theme.red)
                        .child(error.clone()),
                );
            }
            if let Some(error) = &self.skill_delete_error {
                roots_panel = roots_panel.child(
                    div()
                        .text_xs()
                        .text_color(theme.red)
                        .child(error.clone()),
                );
            }
        } else {
            roots_panel = roots_panel.child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child("只读视图：根文件夹存在 settings 的 skills_roots 行，技能是根文件夹下的子文件夹。"),
            );
        }

        let mut content = v_flex().gap_4().child(roots_panel);
        if shown.is_empty() {
            content = content.child(empty_note(theme, "没有配置技能根文件夹。"));
        }

        // Scope chips instead of a `<select>`, for the reason the memories page gives:
        // a desktop window has room to show four options, and a closed dropdown hides
        // which one is active. Both numbers because "3" alone cannot say whether 3 is
        // all of them — the source prints `matched/total` for the same reason.
        let mut scope_chips = h_flex().gap_1();
        for (scope, label) in SkillScope::OPTIONS {
            let target = weak.clone();
            let active = self.skill_scope == scope;
            scope_chips = scope_chips.child(
                div()
                    .id(SharedString::from(format!("skill-scope-{}", scope.id())))
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(if active { theme.primary } else { theme.border })
                    .text_color(if active {
                        theme.primary
                    } else {
                        theme.muted_foreground
                    })
                    .text_xs()
                    .cursor_pointer()
                    .child(label)
                    .click(theme, move |_, _, app| {
                        let _ = target.update(app, |this, cx| {
                            this.skill_scope = scope;
                            cx.notify();
                        });
                    }),
            );
        }
        content = content.child(
            h_flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .w(px(300.))
                        .child(Input::new(&self.skill_search).cleanable(true)),
                )
                .child(scope_chips)
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(format!("{} / {}", visible.len(), data.skills.len())),
                ),
        );
        if filtering && visible.is_empty() {
            content = content.child(empty_note(theme, format!("没有匹配「{needle}」的技能。")));
        }
        for root in &data.skill_roots {
            let skills: Vec<&Skill> = visible
                .iter()
                .copied()
                .filter(|skill| skill.root == root.path)
                .collect();
            // A filtered page carries no empty sections. Nothing is lost by dropping
            // them: the roots panel above still lists every root with its real count,
            // so a root this keyword misses is one line away.
            if filtering && skills.is_empty() {
                continue;
            }
            let mut rows = v_flex();
            if skills.is_empty() {
                rows = rows.child(empty_note(theme, "这个根文件夹里没有技能。"));
            }
            for skill in &skills {
                let action = if self.writable {
                    // Armed by the pair, so a rescan between the clicks cannot move
                    // the confirmation onto another root's skill of the same name.
                    let armed = self.confirm_skill_delete.as_ref()
                        == Some(&(root.path.clone(), skill.name.clone()));
                    let target = weak.clone();
                    let named_root = root.path.clone();
                    let name = skill.name.clone();
                    Some(
                        action_button(theme, if armed { "确认移除" } else { "移除" }, true)
                            .id(SharedString::from(format!(
                                "skill-delete-{}-{}",
                                root.path, skill.name
                            )))
                            .click(theme, move |_, _, app| {
                                let _ = target.update(app, |this, cx| {
                                    this.click_delete_skill(&named_root, &name);
                                    cx.notify();
                                });
                            })
                            .into_any_element(),
                    )
                } else {
                    None
                };
                rows = rows.child(skill_row(theme, skill, action));
            }
            let mut head = skill_header(theme);
            if self.writable {
                head = head.child(
                    div()
                        .w(px(SKILL_ACTION_WIDTH))
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(""),
                );
            }
            content = content.child(
                v_flex()
                    .gap_2()
                    .child(
                        h_flex()
                            .items_center()
                            .justify_between()
                            .child(div().text_sm().child(root.path.clone()))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(skills.len().to_string()),
                            ),
                    )
                    .child(table_frame(theme).child(head).child(rows)),
            );
        }

        v_flex()
            .id("skills-scroll")
            .flex_1()
            .gap_4()
            .overflow_y_scroll()
            .track_scroll(&self.skills_scroll)
            .child(content)
            .into_any_element()
    }

    /// The whitelist: approvals the permission gate remembers, one tool plus one
    /// exact target each.
    ///
    /// The source page is one table with a search box, a tool dropdown and ten rules
    /// per page; this view keeps all three. It used to group the rules by tool instead
    /// — that is what the dropdown offered — but a page of a grouped list is either a
    /// page per section (which no one asked for) or a page over a list that is not
    /// rendered in that order, and the counting chips say what the section headers
    /// said. The timestamp is shown although the source table omits it: a remembered
    /// approval has no other way of looking stale.
    fn permissions_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let data = &self.data;
        let weak: WeakEntity<Self> = cx.weak_entity();

        let keyword = self.permission_search.read(cx).value();
        // Built once per paint, like the source's `useMemo`: it owns the filtered rows
        // and the page that survived them, so the render below never asks the list a
        // second question with a different answer.
        let view = permission_view(
            &data.permission_rules,
            &keyword,
            self.permission_tool.as_deref(),
            self.permission_page,
        );

        let mut panel = v_flex()
            .flex_shrink_0()
            .gap_2()
            .p_4()
            .rounded_lg()
            .border_1()
            .border_color(theme.border)
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_6()
                    .child(fact(theme, "记住的许可", format!("{} 条", view.total)))
                    .child(fact(theme, "工具", format!("{} 个", view.options.len())))
                    .child(fact(theme, "规则文件", data.permission_rules_path.clone())),
            );
        if !data.permission_rules_present {
            panel = panel.child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(
                        "文件不存在。缺失或无法解析都按「没有规则」处理：Agent 会重新询问，\
                         而不是自动放行。",
                    ),
            );
        }

        let mut content = v_flex().gap_4().child(panel);
        if let Some(error) = &self.permission_write_error {
            content = content.child(
                div()
                    .text_xs()
                    .text_color(theme.red)
                    .child(error.clone()),
            );
        }

        // The search box and the tool chips: the source's `ManagerSearch` here, its
        // `<select>` of tools-and-counts there. The chips read from `view.options`,
        // which counts the whole list — a tool whose rules the needle just hid still
        // says how many it has, and that number is how the page answers "did I hide
        // everything, or is this tool empty?".
        content = content.child(manager_search_bar(
            theme,
            &self.permission_search,
            view.matched,
            view.total,
        ));
        let mut chips = h_flex().gap_1().flex_wrap();
        chips = chips.child(permission_tool_chip(
            theme,
            weak.clone(),
            None,
            format!("全部命令 ({})", view.total),
            self.permission_tool.is_none(),
        ));
        for (tool, count) in &view.options {
            chips = chips.child(permission_tool_chip(
                theme,
                weak.clone(),
                Some((*tool).to_string()),
                format!("{tool} ({count})"),
                self.permission_tool.as_deref() == Some(*tool),
            ));
        }
        content = content.child(chips);

        if view.total == 0 {
            content = content.child(empty_note(theme, "暂无记住的许可。"));
        } else if view.rows.is_empty() {
            // The source's second branch: a list with rows that none of them matched is
            // not an empty list, and saying "暂无" there would send the operator looking
            // for a file problem that does not exist.
            content = content.child(empty_note(theme, "没有匹配结果"));
        } else {
            let mut rows = v_flex();
            for rule in &view.rows {
                // One handler per row, armed on the pair: the pair is the identity the
                // file keys on, so a refresh between the two clicks cannot move the
                // confirmation to another rule.
                let action = if self.writable {
                    let remove_tool = rule.tool.clone();
                    let remove_target = rule.target.clone();
                    let armed = self
                        .confirm_permission_delete
                        .as_ref()
                        .is_some_and(|(tool, target)| {
                            tool == &rule.tool && target == &rule.target
                        });
                    let target_weak = weak.clone();
                    Some(
                        div()
                            .id(SharedString::from(format!(
                                "remove-permission-{}-{}",
                                rule.tool, rule.target
                            )))
                            .w(px(PERMISSION_ACTION_WIDTH))
                            .flex_shrink_0()
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .border_1()
                            .border_color(theme.danger)
                            .text_xs()
                            .text_color(theme.red)
                            .cursor_pointer()
                            .child(if armed { "确认移除" } else { "移除" })
                            .click(theme, move |_, _, app| {
                                app.stop_propagation();
                                let tool = remove_tool.clone();
                                let target = remove_target.clone();
                                let _ = target_weak.update(app, |this, cx| {
                                    this.click_remove_permission_rule(tool, target);
                                    cx.notify();
                                });
                            })
                            .into_any_element(),
                    )
                } else {
                    None
                };
                rows = rows.child(permission_rule_row(theme, rule, action));
            }
            content = content.child(table_frame(theme).child(rows));
        }

        if view.total_pages > 1 {
            content = content.child(permission_pager(
                theme,
                weak.clone(),
                view.page,
                view.total_pages,
            ));
        }
        content = content.child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(if self.writable {
                    "一条规则只记住「一个工具 + 一个精确目标」，因此不会悄悄覆盖到别的命令或文件。\
                     移除后 Agent 会重新询问。目标按记录时的原文显示，不裁剪空白。"
                } else {
                    "只读视图：规则由 web 管理端（或授权弹窗的「总是允许」）写入 \
                     data/permission_rules.json。"
                }),
        );

        v_flex()
            .id("permissions-scroll")
            .flex_1()
            .gap_4()
            .overflow_y_scroll()
            .track_scroll(&self.permissions_scroll)
            .child(content)
            .into_any_element()
    }

    /// The blacklist: tool calls that never run and never ask. The source page
    /// leads with the entries that failed to parse, and so does this one — those
    /// are the rules the user thinks are enforced but which the tasks ignore.
    ///
    /// In write mode the page gains the add form and a remove button per rule. The
    /// form is the source's, minus two pickers: the tool is typed instead of chosen
    /// from a `select` of registered names, and an argument's field is typed instead
    /// of chosen from that tool's schema. Both are free text on the route anyway, and
    /// a dropdown of one entry ("no tool selected") teaches nothing.
    fn denylist_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let data = &self.data;
        let weak: WeakEntity<Self> = cx.weak_entity();

        let mut content = v_flex().gap_4().child(
            v_flex()
                .flex_shrink_0()
                .gap_2()
                .p_4()
                .rounded_lg()
                .border_1()
                .border_color(theme.border)
                .child(
                    h_flex()
                        .flex_wrap()
                        .gap_6()
                        .child(fact(
                            theme,
                            "规则",
                            format!("{} 条", data.deny_rules.len()),
                        ))
                        .child(fact(
                            theme,
                            "无法解析",
                            format!("{} 条", data.deny_problems.len()),
                        ))
                        .child(fact(theme, "规则文件", data.deny_path.clone())),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(
                            "命中的「工具 + 参数组合」不会执行，也不会弹出确认。精确匹配比较整个值，\
                             正则使用搜索；多个参数条件必须同时满足。改动在下一次工具调用时生效。",
                        ),
                ),
        );

        if !data.deny_present {
            content = content.child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(
                        "文件不存在。缺失按「没有规则」处理，这是源实现的选择：黑名单只能收回权限、\
                         不能放宽，所以退化到空是安全的；确认流程仍然生效。",
                    ),
            );
        }

        if !data.deny_problems.is_empty() {
            let mut list = v_flex().gap_1();
            for problem in &data.deny_problems {
                list = list.child(div().text_xs().child(problem.clone()));
            }
            content = content.child(
                v_flex()
                    .gap_2()
                    .p_4()
                    .rounded_lg()
                    .border_1()
                    .border_color(theme.danger)
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.red)
                            .child("以下条目无法解析，已被忽略："),
                    )
                    .child(list),
            );
        }

        // The toolbar opens the form; the error line sits beside it because a refusal
        // can come from a delete, which has no form to hold a message.
        let mut toolbar = h_flex().items_center().gap_3();
        if self.writable && !self.deny_form_open {
            let target = weak.clone();
            toolbar = toolbar.child(
                action_button(theme, "新增规则", false)
                    .id("new-deny-rule")
                    .click(theme, move |_, window, app| {
                        let _ = target.update(app, |this, cx| {
                            this.open_deny_form(window, cx);
                            cx.notify();
                        });
                    }),
            );
        }
        if let Some(error) = &self.deny_write_error {
            toolbar = toolbar.child(
                div()
                    .text_xs()
                    .text_color(theme.red)
                    .child(error.clone()),
            );
        }
        content = content.child(toolbar);

        if self.deny_form_open {
            content = content.child(self.deny_form(theme, weak.clone(), cx));
        }

        if data.deny_rules.is_empty() {
            content = content.child(empty_note(theme, "暂无黑名单规则。"));
        }
        for rule in &data.deny_rules {
            let action = if self.writable {
                let remove_id = rule.id.clone();
                let armed = self.confirm_deny_delete.as_deref() == Some(remove_id.as_str());
                let target = weak.clone();
                Some(
                    div()
                        .id(SharedString::from(format!("remove-deny-{remove_id}")))
                        .flex_shrink_0()
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .border_1()
                        .border_color(theme.danger)
                        .text_xs()
                        .text_color(theme.red)
                        .cursor_pointer()
                        .child(if armed { "确认移除" } else { "移除" })
                        .click(theme, move |_, _, app| {
                            let remove_id = remove_id.clone();
                            let _ = target.update(app, |this, cx| {
                                this.click_remove_deny_rule(remove_id);
                                cx.notify();
                            });
                        })
                        .into_any_element(),
                )
            } else {
                None
            };
            content = content.child(deny_rule_card(theme, rule, action));
        }

        content = content.child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(if self.writable {
                    "规则写在 data/tool_denylist.json，保存后下一次工具调用即生效。\
                     无法解析的条目在保存时会被丢弃——它本来就拦不住任何调用。"
                } else {
                    "只读视图：规则由 web 管理端写入 data/tool_denylist.json。"
                }),
        );

        v_flex()
            .id("denylist-scroll")
            .flex_1()
            .gap_4()
            .overflow_y_scroll()
            .track_scroll(&self.denylist_scroll)
            .child(content)
            .into_any_element()
    }

    /// The add form: tool, matcher kind, argument rows, reason.
    ///
    /// One row of arguments is the minimum the source form keeps; dropping the last
    /// one is refused by disabling its button rather than by an error message, because
    /// "remove this condition" and "block the whole tool" are easy to confuse when the
    /// list is empty.
    ///
    /// Two of the five fields are pickers rather than text boxes, because a name the
    /// registry never heard of makes a rule that can never match (ADR-047): the tool,
    /// in exact-match mode, and each argument's field, from the selected tool's
    /// schema. Both write into the same `InputState` the text box would, so
    /// `submit_deny_rule` still reads one place per value.
    fn deny_form(&self, theme: &Theme, weak: WeakEntity<Self>, cx: &Context<Self>) -> AnyElement {
        let caption = |text: &'static str| {
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(text)
        };

        let names: Vec<&'static str> = dao_rs::TOOLS.iter().map(|tool| tool.name).collect();
        let tool = self.deny_tool_input.read(cx).value().to_string();
        let choices = deny_tool_choices(&tool, &names);
        let pick_tool = deny_pick_tool(&self.deny_tool_match, &choices);
        let declared = deny_parameter_names(&tool);

        // The tool: every registered name, or the text box when a pattern is being
        // typed. `choices` already carries a value the registry does not know.
        let tool_field: AnyElement = if pick_tool {
            let mut chips = h_flex().flex_wrap().gap_1().child(deny_name_chip(
                theme,
                "deny-tool",
                "",
                "选择工具",
                tool.is_empty(),
                DenyPickSlot::Tool,
                weak.clone(),
            ));
            for name in &choices {
                chips = chips.child(deny_name_chip(
                    theme,
                    "deny-tool",
                    name,
                    name,
                    tool == *name,
                    DenyPickSlot::Tool,
                    weak.clone(),
                ));
            }
            chips.into_any_element()
        } else {
            div()
                .w(px(360.))
                .child(Input::new(&self.deny_tool_input).cleanable(true))
                .into_any_element()
        };

        let mut rows = v_flex().gap_2();
        for (index, row) in self.deny_args.iter().enumerate() {
            // The field: the declared names, or the text box when the tool has no
            // schema (a pattern, or a tool that takes no arguments).
            let field: AnyElement = if declared.is_empty() {
                div()
                    .w(px(220.))
                    .child(Input::new(&row.field).cleanable(true))
                    .into_any_element()
            } else {
                let value = row.field.read(cx).value().to_string();
                let mut chips = h_flex().flex_wrap().gap_1().child(deny_name_chip(
                    theme,
                    &format!("deny-field-{index}"),
                    "",
                    "选择参数",
                    value.is_empty(),
                    DenyPickSlot::Argument(index),
                    weak.clone(),
                ));
                for name in deny_field_choices(&value, declared) {
                    chips = chips.child(deny_name_chip(
                        theme,
                        &format!("deny-field-{index}"),
                        &name,
                        &name,
                        value == name,
                        DenyPickSlot::Argument(index),
                        weak.clone(),
                    ));
                }
                chips.into_any_element()
            };

            let mut block = v_flex()
                .gap_2()
                .p_3()
                .rounded_md()
                .border_1()
                .border_color(theme.border)
                .child(
                    h_flex()
                        .items_center()
                        .gap_2()
                        .child(caption("参数名"))
                        .child(field),
                )
                .child(
                    h_flex()
                        .items_center()
                        .gap_2()
                        .child(deny_matcher_row(
                            theme,
                            &row.match_kind,
                            format!("deny-arg-kind-{index}"),
                            DenyMatchSlot::Argument(index),
                            weak.clone(),
                        ))
                        .child(div().flex_1().child(Input::new(&row.value).cleanable(true))),
                );
            if self.deny_args.len() > 1 {
                let target = weak.clone();
                block = block.child(
                    h_flex().child(
                        div()
                            .id(SharedString::from(format!("remove-deny-arg-{index}")))
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .border_1()
                            .border_color(theme.border)
                            .text_xs()
                            .cursor_pointer()
                            .child("删除这个条件")
                            .click(theme, move |_, _, app| {
                                let _ = target.update(app, |this, cx| {
                                    this.remove_deny_arg(index);
                                    cx.notify();
                                });
                            }),
                    ),
                );
            }
            rows = rows.child(block);
        }

        let add_arg_target = weak.clone();
        let add_arg = action_button(theme, "添加参数条件", false)
            .id("add-deny-arg")
            .click(theme, move |_, window, app| {
                let _ = add_arg_target.update(app, |this, cx| {
                    this.add_deny_arg(window, cx);
                    cx.notify();
                });
            });

        let submit_target = weak.clone();
        let cancel_target = weak.clone();
        v_flex()
            .gap_3()
            .p_4()
            .rounded_lg()
            .border_1()
            .border_color(theme.border)
            .bg(theme.muted)
            .child(div().text_sm().child("新增黑名单规则"))
            .child(
                v_flex()
                    .gap_1()
                    .child(caption(if pick_tool {
                        "工具（必填；从注册表选，写不进一个不存在的工具名）"
                    } else {
                        "工具名（必填；正则不按名字校验，切回精确后才需要是注册表里的名字）"
                    }))
                    .child(tool_field),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .items_end()
                    .gap_4()
                    .child(
                        v_flex()
                            .gap_1()
                            .child(caption("工具匹配"))
                            .child(deny_matcher_row(
                                theme,
                                &self.deny_tool_match,
                                "deny-tool-kind",
                                DenyMatchSlot::Tool,
                                weak.clone(),
                            )),
                    )
                    .child(
                        v_flex()
                            .gap_1()
                            .flex_1()
                            .child(caption("理由（写进拒绝结果，可留空）"))
                            .child(Input::new(&self.deny_reason_input).cleanable(true)),
                    ),
            )
            .child(
                v_flex()
                    .gap_2()
                    .child(caption("参数条件（全部满足才拒绝；留空则拒绝该工具的所有调用）"))
                    .child(rows)
                    .child(add_arg),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        action_button(theme, "保存", false)
                            .id("submit-deny-rule")
                            .click(theme, move |_, _, app| {
                                let _ = submit_target.update(app, |this, cx| {
                                    this.submit_deny_rule(cx);
                                    cx.notify();
                                });
                            }),
                    )
                    .child(
                        action_button(theme, "取消", false)
                            .id("cancel-deny-rule")
                            .click(theme, move |_, _, app| {
                                let _ = cancel_target.update(app, |this, cx| {
                                    this.deny_form_open = false;
                                    this.deny_write_error = None;
                                    cx.notify();
                                });
                            }),
                    ),
            )
            .into_any_element()
    }

    /// Re-read the five config values after a write.
    ///
    /// The loaders, not the saved values: a write can be normalised (the permission
    /// mode's spelling) or re-derived (a translation model id that no longer names a
    /// row), and the page has to show what the next task will actually obey. The scope
    /// is these five rows — re-running `load_overview` would let an unrelated read
    /// failure turn a successful save into an error message.
    fn reload_config(&mut self) -> Result<(), String> {
        let Some(store) = &self.store else {
            return Ok(());
        };
        let permission_mode_env = std::env::var("PERMISSION_MODE").ok();
        let config = ConfigView {
            max_steps: store
                .max_steps_config()
                .map_err(|error| format!("读取最大步数失败：{error}"))?,
            agents_md: store
                .agents_md_config()
                .map_err(|error| format!("读取 AGENTS.md 配置失败：{error}"))?,
            permission_mode: store
                .permission_mode_config(permission_mode_env.as_deref())
                .map_err(|error| format!("读取工具确认模式失败：{error}"))?,
            translation: store
                .translation_config()
                .map_err(|error| format!("读取翻译模型失败：{error}"))?,
            retention: store
                .retention_config()
                .map_err(|error| format!("读取保留设置失败：{error}"))?,
        };
        self.data.config = config;
        Ok(())
    }

    /// Save one panel.
    ///
    /// The window re-implements no rule: the text becomes an integer here, and every
    /// bound, the permission-mode spelling and the model-existence check belong to the
    /// store (ADR-031). What lands on the page is the store's own sentence, except for
    /// the text-to-integer step, which the source does in the browser and the window
    /// has to do somewhere.
    fn save_config(&mut self, section: ConfigSection, cx: &mut Context<Self>) {
        self.config_write_error = None;
        if !self.writable {
            self.config_write_error = Some((section, "只读模式，无法写入。".to_string()));
            return;
        }
        let steps_text = self.config_max_steps_input.read(cx).value().to_string();
        let bytes_text = self.config_agents_md_bytes_input.read(cx).value().to_string();
        let days_text = self.config_retention_days_input.read(cx).value().to_string();
        let enabled = self.config_agents_md_enabled;
        let translation = self.config_translation_choice.clone();
        let permission = self.config_permission_choice.clone();

        // The store borrow ends before `reload_config` needs `&mut self`.
        let result = {
            let Some(store) = &self.store else {
                return;
            };
            match section {
                ConfigSection::MaxSteps => dao_rs::parse_int_input(&steps_text)
                    .and_then(|steps| store.set_max_steps(steps))
                    .map(|_| ()),
                ConfigSection::Translation => store
                    .set_translation_model(translation.as_deref().unwrap_or(""))
                    .map(|_| ()),
                ConfigSection::AgentsMd => dao_rs::parse_int_input(&bytes_text)
                    .and_then(|bytes| store.set_agents_md(enabled, bytes))
                    .map(|_| ()),
                // `None` is not a mode the request schema accepts, and the chip row
                // always has one selected — so reaching `None` is a window bug, not an
                // operator mistake, and saying so is more useful than sending "ask".
                ConfigSection::Permission => match permission {
                    Some(mode) => store.set_permission_mode(&mode).map(|_| ()),
                    None => Err(dao_rs::ConfigWriteError::Rejected(
                        "请选择一种工具确认模式。".to_string(),
                    )),
                },
                ConfigSection::Retention => dao_rs::parse_int_input(&days_text)
                    .and_then(|days| store.set_retention_days(days))
                    .map(|_| ()),
            }
        };
        match result {
            Ok(()) => {
                if let Err(error) = self.reload_config() {
                    self.config_write_error = Some((section, error));
                }
            }
            Err(error) => {
                self.config_write_error = Some((section, error.detail().to_string()));
            }
        }
    }

    /// The controls under one config card, in write mode only.
    ///
    /// A read-only window would otherwise show five forms whose buttons all refuse —
    /// which is a worse lie than showing no form at all. The fields are seeded from the
    /// loaders (see `config_inputs`), so the first thing an operator does is confirm or
    /// correct a value they can already read on the card above.
    fn config_editor(
        &self,
        section: ConfigSection,
        theme: &Theme,
        weak: &WeakEntity<Self>,
    ) -> AnyElement {
        let caption = |text: &'static str| {
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(text)
        };
        let mut row = h_flex().flex_wrap().items_end().gap_3();
        match section {
            ConfigSection::MaxSteps => {
                row = row.child(
                    v_flex()
                        .gap_1()
                        .child(caption("最大步数（1–10000）"))
                        .child(
                            div()
                                .w(px(160.))
                                .child(Input::new(&self.config_max_steps_input).cleanable(true)),
                        ),
                );
            }
            ConfigSection::Translation => {
                // The model list is the same one the schedule editor offers, plus
                // "不翻译" first: an empty id is how the feature is turned off, and
                // that is a state worth being able to click rather than type.
                let mut options: Vec<(Option<String>, String)> =
                    vec![(None, "不翻译".to_string())];
                options.extend(self.data.models.iter().map(|model| {
                    (
                        Some(model.model_id.clone()),
                        if model.name.is_empty() {
                            model.model_id.clone()
                        } else {
                            model.name.clone()
                        },
                    )
                }));
                row = row.child(config_choice_row(
                    theme,
                    "翻译模型",
                    ConfigChoice::Translation,
                    self.config_translation_choice.as_deref(),
                    &options,
                    weak.clone(),
                ));
            }
            ConfigSection::AgentsMd => {
                let options: Vec<(Option<String>, String)> = vec![
                    (Some("on".to_string()), "读取".to_string()),
                    (Some("off".to_string()), "不读取".to_string()),
                ];
                let current = if self.config_agents_md_enabled {
                    Some("on")
                } else {
                    Some("off")
                };
                row = row
                    .child(config_choice_row(
                        theme,
                        "是否读取",
                        ConfigChoice::AgentsMdToggle,
                        current,
                        &options,
                        weak.clone(),
                    ))
                    .child(
                        v_flex()
                            .gap_1()
                            .child(caption("单文件字节上限（1024–1048576）"))
                            .child(
                                div()
                                    .w(px(180.))
                                    .child(Input::new(&self.config_agents_md_bytes_input).cleanable(true)),
                            ),
                    );
            }
            ConfigSection::Permission => {
                let options: Vec<(Option<String>, String)> = vec![
                    (Some("ask".to_string()), "询问".to_string()),
                    (Some("auto_approve".to_string()), "自动批准".to_string()),
                    (Some("deny_all".to_string()), "全部拒绝".to_string()),
                ];
                row = row.child(config_choice_row(
                    theme,
                    "全局模式",
                    ConfigChoice::Permission,
                    self.config_permission_choice.as_deref(),
                    &options,
                    weak.clone(),
                ));
            }
            ConfigSection::Retention => {
                row = row.child(
                    v_flex()
                        .gap_1()
                        .child(caption("保留天数（0 表示保留全部）"))
                        .child(
                            div()
                                .w(px(160.))
                                .child(Input::new(&self.config_retention_days_input).cleanable(true)),
                        ),
                );
            }
        }

        let target = weak.clone();
        row = row.child(
            action_button(theme, "保存", false)
                .id(SharedString::from(format!("save-{section:?}")))
                .click(theme, move |_, _, app| {
                    let _ = target.update(app, |this, cx| {
                        this.save_config(section, cx);
                        cx.notify();
                    });
                }),
        );

        let mut editor = v_flex().gap_2().child(row);
        if let Some((failed, message)) = &self.config_write_error {
            if *failed == section {
                editor = editor.child(
                    div()
                        .text_xs()
                        .text_color(theme.red)
                        .child(message.clone()),
                );
            }
        }
        editor.into_any_element()
    }

    /// The global settings page: five panels from `SettingsPanels.jsx`.
    ///
    /// Each card keeps the two things a form's input box cannot show: the value in
    /// force and the **source** that decided it. In write mode the card also carries
    /// the form — the same value pre-filled, a save button, and the store's refusal
    /// under the card that produced it. Read-only keeps just the facts, because five
    /// forms whose buttons all refuse would be a worse lie than no forms at all.
    fn config_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let config = &self.data.config;

        let translation_value = if config.translation.model_name.is_empty() {
            "不翻译".to_string()
        } else {
            config.translation.model_name.clone()
        };
        let translation_id = if config.translation.model_id.is_empty() {
            "—".to_string()
        } else {
            config.translation.model_id.clone()
        };
        let retention_value = if config.retention.retention_days == 0 {
            "0 天（保留全部）".to_string()
        } else {
            format!("{} 天", config.retention.retention_days)
        };
        let editor = |section: ConfigSection| {
            if self.writable {
                Some(self.config_editor(section, theme, &weak))
            } else {
                None
            }
        };

        let cards = v_flex()
            .gap_4()
            .child(config_card(
                theme,
                "全局最大步数",
                &config.max_steps.source,
                &[
                    ("最大步数", format!("{} 步", config.max_steps.max_steps)),
                    ("取值范围", "1–10000，超出直接拒绝".to_string()),
                ],
                "settings.agent_max_steps",
                "设置全局 ReAct 最大步数，对所有新创建的任务生效。",
                editor(ConfigSection::MaxSteps),
            ))
            .child(config_card(
                theme,
                "深度思考翻译",
                &config.translation.source,
                &[
                    ("翻译模型", translation_value),
                    ("模型 ID", translation_id),
                ],
                "settings.translation_model_id",
                "任务完成后，用这个模型把深度思考内容翻译成当前界面语言；不指定模型就不翻译。\
                 选了模型又被删除的，按未配置处理。",
                editor(ConfigSection::Translation),
            ))
            .child(config_card(
                theme,
                "AGENTS.md 项目指令",
                &config.agents_md.source,
                &[
                    ("读取工作区 AGENTS.md", yes_no(config.agents_md.enabled)),
                    (
                        "单文件字节上限",
                        format!(
                            "{} 字节（{} KB）",
                            config.agents_md.max_bytes,
                            config.agents_md.max_bytes / 1024
                        ),
                    ),
                ],
                "settings.agents_md_config",
                "工作区根目录的 AGENTS.md 会全文进入系统提示词，子目录的只列成索引。\
                 单文件 1024–1048576 字节。",
                editor(ConfigSection::AgentsMd),
            ))
            .child(config_card(
                theme,
                "工具确认",
                &config.permission_mode.source,
                &[
                    (
                        "模式",
                        permission_mode_label(&config.permission_mode.mode),
                    ),
                    ("模式值", config.permission_mode.mode.clone()),
                ],
                "settings.permission_mode（未设置时读 PERMISSION_MODE）",
                "自动批准会关闭确认弹窗；全部拒绝会拒绝所有受门禁的工具调用。\
                 除非弹窗确实妨碍你，否则保持每次都确认。",
                editor(ConfigSection::Permission),
            ))
            .child(config_card(
                theme,
                "保留设置",
                &config.retention.source,
                &[("保留天数", retention_value)],
                "settings.task_retention_days",
                "设置为 0 表示保留全部任务记录；清理由后台每小时扫一次，不在保存时执行。",
                editor(ConfigSection::Retention),
            ));

        let note = if self.writable {
            "写模式：五项各自是一个 settings 行，保存后立刻对下一个任务生效，不等重启。\
             来源一栏说明当前值是谁定的——数据库里没有行时才会读环境变量或代码默认值。"
        } else {
            "只读视图：这五项存在 settings 表里，由 web 端的全局配置面板写入。\
             来源一栏说明当前值是谁定的——数据库里没有行时才会读环境变量或代码默认值。"
        };

        v_flex()
            .id("config-scroll")
            .flex_1()
            .gap_4()
            .overflow_y_scroll()
            .track_scroll(&self.config_scroll)
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(note),
            )
            .child(cards)
            .into_any_element()
    }

    /// The memory library: notes the agent kept, and the three switches that decide
    /// whether it keeps more.
    ///
    /// The source page edits a note in a dialog. This port reaches a note's body by
    /// opening its row instead, and in write mode the switches, the toolbar's
    /// "新建记忆" and the row editor are the same edits the source makes.
    fn memories_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let config = &self.data.memory_config;

        // Read, not stored: the input state owns the text, and the page only needs
        // the current value at paint time. Copying it into a field would mean two
        // sources for one string, which is how a search box ends up one keystroke
        // behind the list.
        let query = self.memory_search.read(cx).value().to_string();
        let visible: Vec<&Memory> = self
            .data
            .memories
            .iter()
            .filter(|memory| memory_matches(&query, self.memory_scope, memory))
            .collect();
        // What the header's 全选 acts on, and what the toolbar counts against. Both
        // are about the filtered list; the ticks themselves are not (see the field).
        let visible_ids: Vec<String> = visible
            .iter()
            .map(|memory| memory.memory_id.clone())
            .collect();
        let hidden_ticks = self
            .memory_selected
            .iter()
            .filter(|id| !visible_ids.contains(id))
            .count();
        // Empty means nothing to select, so the box is drawn unticked rather than
        // ticked-by-vacuous-truth for a list with no rows.
        let all_visible_ticked = !visible_ids.is_empty()
            && visible_ids
                .iter()
                .all(|id| self.memory_selected.contains(id));

        // The switches are one `settings` row (`memory_config`). In write mode the
        // panel carries the form; in read mode it keeps the facts and says where they
        // come from — a row of disabled controls would be a worse lie than none.
        let mut config_panel = v_flex()
            .gap_2()
            .p_4()
            .rounded_lg()
            .border_1()
            .border_color(theme.border)
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_6()
                    .child(fact(theme, "跨会话使用记忆", yes_no(config.enabled)))
                    .child(fact(
                        theme,
                        "任务结束时自动提取",
                        yes_no(config.auto_extract),
                    ))
                    .child(fact(
                        theme,
                        "索引上限",
                        format!("{} 字符", config.max_prompt_chars),
                    ))
                    .child(fact(theme, "来源", config.source.clone())),
            );

        if self.writable {
            let on_off: Vec<(Option<String>, String)> = vec![
                (Some("on".to_string()), "开启".to_string()),
                (Some("off".to_string()), "关闭".to_string()),
            ];
            let enabled_current = if self.memory_enabled { Some("on") } else { Some("off") };
            let extract_current = if self.memory_auto_extract {
                Some("on")
            } else {
                Some("off")
            };
            let target = weak.clone();
            let mut editor = h_flex()
                .flex_wrap()
                .items_end()
                .gap_4()
                .child(config_choice_row(
                    theme,
                    "使用记忆",
                    ConfigChoice::MemoryEnabled,
                    enabled_current,
                    &on_off,
                    weak.clone(),
                ))
                .child(config_choice_row(
                    theme,
                    "结束时自动提取",
                    ConfigChoice::MemoryAutoExtract,
                    extract_current,
                    &on_off,
                    weak.clone(),
                ))
                .child(
                    v_flex()
                        .gap_1()
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child("索引上限（0–12000 字符）"),
                        )
                        .child(
                            div()
                                .w(px(160.))
                                .child(Input::new(&self.memory_chars_input).cleanable(true)),
                        ),
                )
                .child(
                    action_button(theme, "保存", false)
                        .id("save-memory-config")
                        .click(theme, move |_, _, app| {
                            let _ = target.update(app, |this, cx| {
                                this.save_memory_config(cx);
                                cx.notify();
                            });
                        }),
                );
            if let Some(error) = &self.memory_config_error {
                editor = editor.child(
                    div()
                        .text_xs()
                        .text_color(theme.red)
                        .child(error.clone()),
                );
            }
            config_panel = config_panel.child(editor);
        }

        config_panel = config_panel.child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(if self.writable {
                    "开关存在 settings 表的 memory_config 行，保存后立即对新任务生效。"
                } else {
                    "只读视图：开关存在 settings 表的 memory_config 行，由 web 端的「记忆设置」写入。"
                }),
        );

        // The search bar is the source panel's `.skill-search-bar`: a scope selector
        // then the box. The selector is five chips instead of a `<select>` because a
        // desktop window has room to show the options, and the current scope is
        // otherwise invisible until opened.
        let mut scope_chips = h_flex().gap_1();
        for (scope, label) in MemoryScope::OPTIONS {
            let target = weak.clone();
            let active = self.memory_scope == scope;
            scope_chips = scope_chips.child(
                div()
                    .id(SharedString::from(format!("memory-scope-{}", scope.id())))
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(if active { theme.primary } else { theme.border })
                    .text_color(if active {
                        theme.primary
                    } else {
                        theme.muted_foreground
                    })
                    .text_xs()
                    .cursor_pointer()
                    .child(label)
                    .click(theme, move |_, _, app| {
                        let _ = target.update(app, |this, cx| {
                            this.memory_scope = scope;
                            cx.notify();
                        });
                    }),
            );
        }

        let search_bar = h_flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .w(px(300.))
                    .child(Input::new(&self.memory_search).cleanable(true)),
            )
            .child(scope_chips)
            // Both numbers, because "3" alone cannot say whether 3 is all of them:
            // the source prints `matched/total` for the same reason.
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(format!("{} / {}", visible.len(), self.data.memories.len())),
            );

        let mut rows = v_flex();
        if self.data.memories.is_empty() {
            rows = rows.child(empty_note(theme, "暂无记忆"));
        } else if visible.is_empty() {
            // Two different empties: no notes at all, versus notes that do not match.
            rows = rows.child(empty_note(
                theme,
                format!("没有匹配「{}」的记忆。", query.trim()),
            ));
        }
        for memory in &visible {
            let memory_id = memory.memory_id.clone();
            // Separate clones: the row's own handler takes `memory_id`, and the two
            // action buttons need one each — sharing would leave one of them without.
            let edit_id = memory.memory_id.clone();
            let delete_id = memory.memory_id.clone();
            let target = weak.clone();
            let open = self.open_memory.as_deref() == Some(memory_id.as_str());

            let mut row = h_flex()
                .id(SharedString::from(format!("memory-{memory_id}")))
                .items_start()
                .px_4()
                .py_2()
                .border_b_1()
                .border_color(theme.border)
                .cursor_pointer()
                .click(theme, move |_, _, app| {
                    let memory_id = memory_id.clone();
                    let _ = target.update(app, |this, cx| {
                        // Clicking the open note closes it, so one row is the whole
                        // interaction and there is no separate "close" affordance.
                        this.open_memory = if this.open_memory.as_deref() == Some(&memory_id) {
                            None
                        } else {
                            Some(memory_id)
                        };
                        cx.notify();
                    });
                });

            // The tick comes before the name so the row's own click target stays the
            // whole rest of the line. It stops propagation for the same reason the two
            // action buttons do: ticking a note must not also expand it.
            if self.writable {
                let tick = memory.memory_id.clone();
                let tick_target = weak.clone();
                let ticked = self.memory_selected.contains(&tick);
                row = row.child(
                    div().w(px(MEMORY_SELECT_WIDTH)).flex_shrink_0().child(
                        Checkbox::new(SharedString::from(format!("pick-memory-{tick}")))
                            .checked(ticked)
                            // 复选框是组件，自己不管指针：给它一个手型，点击仍走 `on_click`
                            // （选中态由组件自己画，`ClickTo` 的底色会盖住那个方框）。
                            .cursor_pointer()
                            .on_click(move |_, _, app| {
                                app.stop_propagation();
                                let tick = tick.clone();
                                let _ = tick_target.update(app, |this, cx| {
                                    this.toggle_memory_selected(tick);
                                    cx.notify();
                                });
                            }),
                    ),
                );
            }
            row = row
                .child(
                    div()
                        .w(px(MEMORY_NAME_WIDTH))
                        .min_w(px(0.))
                        .text_sm()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .pr_4()
                        .child(memory.name.clone()),
                )
                .child(
                    div()
                        .w(px(MEMORY_TYPE_WIDTH))
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(memory_type_label(&memory.kind)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .pr_4()
                        .child(dash_if_empty(&memory.description)),
                )
                .child(
                    div()
                        .w(px(MEMORY_UPDATED_WIDTH))
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(stamp_of(&memory.updated_at)),
                );

            // The two actions live on the row, and both stop the click from reaching
            // the row itself: without that, pressing 编辑 would open the editor *and*
            // toggle the note, and pressing 删除 twice would also expand a note that
            // is about to disappear.
            if self.writable {
                let edit_target = weak.clone();
                let delete_target = weak.clone();
                let armed = self.confirm_memory_delete.as_deref() == Some(delete_id.as_str());
                row = row.child(
                    h_flex()
                        .w(px(MEMORY_ACTIONS_WIDTH))
                        .gap_2()
                        .items_center()
                        .justify_end()
                        .child(
                            div()
                                .id(SharedString::from(format!("edit-memory-{edit_id}")))
                                .px_2()
                                .py_1()
                                .rounded_md()
                                .border_1()
                                .border_color(theme.border)
                                .text_xs()
                                .cursor_pointer()
                                .child("编辑")
                                .click(theme, move |_, window, app| {
                                    app.stop_propagation();
                                    let edit_id = edit_id.clone();
                                    let _ = edit_target.update(app, |this, cx| {
                                        this.open_memory_editor(edit_id, window, cx);
                                        cx.notify();
                                    });
                                }),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("delete-memory-{delete_id}")))
                                .px_2()
                                .py_1()
                                .rounded_md()
                                .border_1()
                                .border_color(theme.danger)
                                .text_xs()
                                .text_color(theme.red)
                                .cursor_pointer()
                                // The armed label is the confirmation: deleting a note
                                // is not undoable, and a dialog for one row would be
                                // heavier than the row itself.
                                .child(if armed { "确认删除" } else { "删除" })
                                .click(theme, move |_, _, app| {
                                    app.stop_propagation();
                                    let delete_id = delete_id.clone();
                                    let _ = delete_target.update(app, |this, cx| {
                                        this.click_delete_memory(delete_id);
                                        cx.notify();
                                    });
                                }),
                        ),
                );
            }

            let mut entry = v_flex().child(row);
            if open {
                // `source_task_id` is the one field that points somewhere: the note
                // was written by a conversation, and the console can open that
                // conversation. The memory row does not carry a session id, so it is
                // resolved from the already-loaded task list — no per-row query, and
                // a note whose task has been deleted stays plain text instead of
                // becoming a link that goes nowhere.
                let session_id = self
                    .data
                    .tasks
                    .iter()
                    .find(|task| {
                        !memory.source_task_id.is_empty()
                            && task.task_id == memory.source_task_id
                    })
                    .and_then(|task| task.session_id.clone());

                let mut meta = h_flex().items_center().gap_2().child(
                    div().text_xs().text_color(theme.muted_foreground).child(format!(
                        "{} · 保存于 {}",
                        memory_type_label(&memory.kind),
                        stamp_of(&memory.created_at)
                    )),
                );
                match session_id {
                    Some(session_id) => {
                        let task_id = memory.source_task_id.clone();
                        let target = weak.clone();
                        meta = meta.child(
                            div()
                                .id(SharedString::from(format!("memory-task-{task_id}")))
                                .px_2()
                                .py_1()
                                .rounded_md()
                                .border_1()
                                .border_color(theme.border)
                                .text_xs()
                                .text_color(theme.primary)
                                .cursor_pointer()
                                .child(format!("打开来源任务 {}", short_id(&task_id)))
                                .click(theme, move |_, _, app| {
                                    let session_id = session_id.clone();
                                    let task_id = task_id.clone();
                                    let _ = target.update(app, |this, cx| {
                                        this.open_task(session_id.clone(), task_id.clone());
                                        cx.notify();
                                    });
                                }),
                        );
                    }
                    None => {
                        meta = meta.child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(format!("任务 {}", dash_if_empty(&memory.source_task_id))),
                        );
                    }
                }
                entry = entry.child(
                    v_flex()
                        .gap_2()
                        .px_4()
                        .py_3()
                        .border_b_1()
                        .border_color(theme.border)
                        .bg(theme.muted)
                        .child(meta)
                        .child(div().text_sm().child(memory.body.clone())),
                );
            }
            rows = rows.child(entry);
        }

        let table = table_frame(theme)
            .child(memory_header(
                theme,
                self.writable,
                visible_ids,
                all_visible_ticked,
                weak.clone(),
            ))
            .child(rows);

        // The toolbar exists for two reasons: it is where a new note starts, and it is
        // where a refusal lands. A message inside the form would vanish with the form
        // (a successful save closes it), and a delete refusal has no form at all.
        let mut toolbar = h_flex().items_center().gap_3();
        if self.writable {
            let target = weak.clone();
            toolbar = toolbar.child(
                action_button(theme, "新增记忆", false)
                    .id("new-memory")
                    .click(theme, move |_, window, app| {
                        let _ = target.update(app, |this, cx| {
                            this.open_memory_create(window, cx);
                            cx.notify();
                        });
                    }),
            );
            // Bulk delete. It appears only once something is ticked, because a button
            // that does nothing is a button that teaches the wrong thing; the count is
            // in the label so the number being confirmed is visible at both clicks.
            let ticked = self.memory_selected.len();
            if ticked > 0 {
                let armed = self.confirm_memory_batch;
                let label = if armed {
                    format!("确认删除 {ticked} 条")
                } else {
                    format!("删除选中 {ticked}")
                };
                let bulk_target = weak.clone();
                toolbar = toolbar.child(
                    action_button(theme, &label, true)
                        .id("delete-selected-memories")
                        .click(theme, move |_, _, app| {
                            let _ = bulk_target.update(app, |this, cx| {
                                this.click_delete_memories();
                                cx.notify();
                            });
                        }),
                );
                let clear_target = weak.clone();
                toolbar = toolbar.child(
                    action_button(theme, "清除选择", false)
                        .id("clear-memory-selection")
                        .click(theme, move |_, _, app| {
                            let _ = clear_target.update(app, |this, cx| {
                                this.clear_memory_selection();
                                cx.notify();
                            });
                        }),
                );
                // The ticks are not intersected with the filter (see the field's own
                // note), so a narrowed search can hide some of what is about to go.
                // Saying the number out loud is what makes that safe.
                if hidden_ticks > 0 {
                    toolbar = toolbar.child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(format!("其中 {hidden_ticks} 条不在当前筛选内")),
                    );
                }
            }
        }
        if let Some(error) = &self.memory_write_error {
            toolbar = toolbar.child(
                div()
                    .text_xs()
                    .text_color(theme.red)
                    .child(error.clone()),
            );
        }
        if let Some(notice) = &self.memory_notice {
            toolbar = toolbar.child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(notice.clone()),
            );
        }

        let mut page = v_flex()
            .id("memories-scroll")
            .flex_1()
            .gap_4()
            .overflow_y_scroll()
            .track_scroll(&self.memories_scroll)
            .child(config_panel)
            .child(toolbar);
        if self.memory_form_open {
            page = page.child(self.memory_form(theme, weak));
        }
        page.child(search_bar).child(table).into_any_element()
    }

    /// The note form: name, kind, one-line description, body.
    ///
    /// One form for both modes — `memory_editing` decides which save it calls — because
    /// the four fields are the whole difference between "add" and "fix", and two forms
    /// would be two places for the limits to drift apart.
    fn memory_form(&self, theme: &Theme, weak: WeakEntity<Self>) -> AnyElement {
        let submit_target = weak.clone();
        let cancel_target = weak.clone();
        let title = match &self.memory_editing {
            None => "新建记忆".to_string(),
            Some(memory_id) => self
                .data
                .memories
                .iter()
                .find(|memory| &memory.memory_id == memory_id)
                .map(|memory| format!("编辑：{}", memory.name))
                .unwrap_or_else(|| "编辑记忆".to_string()),
        };
        let submit_label = if self.memory_editing.is_some() {
            "保存"
        } else {
            "创建"
        };
        let caption = |text: &'static str| {
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(text)
        };

        v_flex()
            .gap_3()
            .p_4()
            .rounded_lg()
            .border_1()
            .border_color(theme.border)
            .bg(theme.muted)
            .child(div().text_sm().child(title))
            .child(
                h_flex()
                    .gap_3()
                    .items_end()
                    .child(
                        v_flex()
                            .gap_1()
                            .flex_1()
                            .child(caption("名称（必填，48 字内；同名保存会替换旧内容）"))
                            .child(Input::new(&self.memory_name_input).cleanable(true)),
                    )
                    .child(
                        v_flex()
                            .gap_1()
                            .flex_1()
                            .child(caption("描述（一行，可留空）"))
                            .child(Input::new(&self.memory_description_input).cleanable(true)),
                    ),
            )
            .child(memory_kind_row(theme, &self.memory_kind, weak.clone()))
            .child(
                v_flex()
                    .gap_1()
                    .child(caption("正文（必填，4000 字内；原样保存，不 trim）"))
                    .child(Textarea::new(&self.memory_body_input).h(px(120.))),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        action_button(theme, submit_label, false)
                            .id("submit-memory")
                            .click(theme, move |_, _, app| {
                                let _ = submit_target.update(app, |this, cx| {
                                    this.submit_memory(cx);
                                    cx.notify();
                                });
                            }),
                    )
                    .child(
                        action_button(theme, "取消", false)
                            .id("cancel-memory")
                            .click(theme, move |_, _, app| {
                                let _ = cancel_target.update(app, |this, cx| {
                                    this.memory_form_open = false;
                                    this.memory_editing = None;
                                    this.memory_write_error = None;
                                    cx.notify();
                                });
                            }),
                    ),
            )
            .into_any_element()
    }

    /// Re-read the library and its three switches after a write.
    ///
    /// Scoped to what changed, for the reason `reload_schedules` gives: a failed skills
    /// read must not turn a saved note into an error message.
    fn reload_memories(&mut self) -> Result<(), String> {
        let Some(store) = &self.store else {
            return Ok(());
        };
        let memories = store
            .list_memories()
            .map_err(|error| format!("读取记忆失败：{error}"))?;
        let config = store
            .memory_config()
            .map_err(|error| format!("读取记忆设置失败：{error}"))?;
        self.data.memories = memories;
        self.data.memory_config = config;
        // A tick names a row that has to exist: dropping the ones that do not is what
        // keeps the toolbar's count equal to the number of boxes actually drawn.
        self.memory_selected
            .retain(|id| self.data.memories.iter().any(|memory| &memory.memory_id == id));
        Ok(())
    }

    /// `PUT /api/admin/memory-config`, from the three controls beside the list.
    fn save_memory_config(&mut self, cx: &mut Context<Self>) {
        self.memory_config_error = None;
        if !self.writable {
            self.memory_config_error = Some("只读模式，无法写入。".to_string());
            return;
        }
        let chars_text = self.memory_chars_input.read(cx).value().to_string();
        let enabled = self.memory_enabled;
        let auto_extract = self.memory_auto_extract;
        // The same decoding the config page uses, and for the same reason: the field is
        // text, the route wants a number, and `"3.5"` must be refused rather than
        // rounded by a second, private parser.
        let chars = match dao_rs::parse_int_input(&chars_text) {
            Ok(chars) => chars,
            Err(error) => {
                self.memory_config_error = Some(error.detail().to_string());
                return;
            }
        };
        let result = self
            .store
            .as_ref()
            .map(|store| store.set_memory_config(enabled, auto_extract, chars));
        match result {
            None => {}
            Some(Err(error)) => self.memory_config_error = Some(error.detail()),
            Some(Ok(_)) => {
                if let Err(error) = self.reload_memories() {
                    self.memory_config_error = Some(error);
                }
            }
        }
    }

    /// Open the note form on an empty draft.
    fn open_memory_create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.memory_form_open = true;
        self.memory_editing = None;
        self.memory_write_error = None;
        self.memory_notice = None;
        self.confirm_memory_delete = None;
        self.confirm_memory_batch = false;
        self.memory_kind = "user".to_string();
        self.memory_name_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.memory_description_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.memory_body_input
            .update(cx, |state, cx| state.set_value("", window, cx));
    }

    /// Open the same form on a stored note. The loaded list is the source: it is what
    /// the page shows, and a fresh read would let the form disagree with the row above.
    fn open_memory_editor(
        &mut self,
        memory_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let memory = self
            .data
            .memories
            .iter()
            .find(|memory| memory.memory_id == memory_id)
            .cloned();
        let Some(memory) = memory else {
            self.memory_write_error = Some("Memory not found.".to_string());
            return;
        };
        self.memory_form_open = true;
        self.memory_editing = Some(memory.memory_id.clone());
        self.memory_write_error = None;
        self.memory_notice = None;
        self.confirm_memory_delete = None;
        self.confirm_memory_batch = false;
        self.memory_kind = memory.kind.clone();
        self.memory_name_input
            .update(cx, |state, cx| state.set_value(memory.name.clone(), window, cx));
        self.memory_description_input.update(cx, |state, cx| {
            state.set_value(memory.description.clone(), window, cx)
        });
        self.memory_body_input
            .update(cx, |state, cx| state.set_value(memory.body.clone(), window, cx));
    }

    /// Save the form: create when it opened empty, patch when it opened on a note.
    ///
    /// Every field is sent, `Some`-wrapped, in edit mode: the form displays all four, so
    /// a save says "make it this", not "I did not look at these" — the same reasoning as
    /// the schedule editor's `Value(None)` for a detached model.
    fn submit_memory(&mut self, cx: &mut Context<Self>) {
        self.memory_write_error = None;
        self.memory_notice = None;
        if !self.writable {
            self.memory_write_error = Some("只读模式，无法写入。".to_string());
            return;
        }
        let name = self.memory_name_input.read(cx).value().to_string();
        let description = self.memory_description_input.read(cx).value().to_string();
        let body = self.memory_body_input.read(cx).value().to_string();
        let kind = self.memory_kind.clone();
        let editing = self.memory_editing.clone();

        let written = {
            let Some(store) = &self.store else {
                return;
            };
            match editing {
                None => store
                    .create_memory(dao_rs::MemoryInput {
                        name,
                        kind,
                        description,
                        body,
                    })
                    .map(Some),
                Some(memory_id) => store
                    .update_memory(
                        &memory_id,
                        dao_rs::MemoryPatch {
                            name: Some(name),
                            kind: Some(kind),
                            description: Some(description),
                            body: Some(body),
                        },
                    )
                    .map(Some),
            }
        };
        match written {
            Err(error) => self.memory_write_error = Some(error.detail()),
            Ok(None) => {}
            Ok(Some(memory)) => {
                self.memory_form_open = false;
                self.memory_editing = None;
                // Leave the note open: it is what was just written, and the body is the
                // only place the operator can see what the slug and `one_line` made of
                // the text they typed.
                self.open_memory = Some(memory.memory_id.clone());
                if let Err(error) = self.reload_memories() {
                    self.memory_write_error = Some(error);
                }
            }
        }
    }

    /// Delete, on the second click. Arming another row re-arms that row instead of
    /// deleting the first one by accident — the schedule console's rule, same reason.
    fn click_delete_memory(&mut self, memory_id: String) {
        self.memory_write_error = None;
        self.memory_notice = None;
        // A single delete and a bulk delete are two different confirmations; arming
        // one disarms the other, so a second click can never act on the wrong list.
        self.confirm_memory_batch = false;
        if self.confirm_memory_delete.as_deref() != Some(memory_id.as_str()) {
            self.confirm_memory_delete = Some(memory_id);
            return;
        }
        let result = self
            .store
            .as_ref()
            .map(|store| store.delete_memory(&memory_id));
        self.confirm_memory_delete = None;
        match result {
            None => {}
            Some(Err(error)) => self.memory_write_error = Some(format!("删除失败：{error}")),
            Some(Ok(false)) => self.memory_write_error = Some("Memory not found.".to_string()),
            Some(Ok(true)) => {
                if self.open_memory.as_deref() == Some(memory_id.as_str()) {
                    self.open_memory = None;
                }
                // The row is gone, so its tick has nothing left to describe.
                self.memory_selected.retain(|id| *id != memory_id);
                if let Err(error) = self.reload_memories() {
                    self.memory_write_error = Some(error);
                }
            }
        }
    }

    /// Tick or untick one note. Ticking clears any armed bulk delete for the reason
    /// the label carries a count: the number being confirmed has changed.
    fn toggle_memory_selected(&mut self, memory_id: String) {
        self.memory_notice = None;
        self.confirm_memory_batch = false;
        toggle_selection_id(&mut self.memory_selected, memory_id);
    }

    /// The header's box: `select_every_visible`, with the two confirmations dropped
    /// first — the number behind the armed button changes either way.
    fn toggle_memory_selected_all(&mut self, visible_ids: &[String]) {
        self.memory_notice = None;
        self.confirm_memory_batch = false;
        select_every_visible(&mut self.memory_selected, visible_ids);
    }

    fn clear_memory_selection(&mut self) {
        self.memory_selected.clear();
        self.confirm_memory_batch = false;
        self.memory_notice = None;
    }

    /// `POST /api/memories/batch-delete`, on the second click.
    ///
    /// One statement for the whole list, which is why the route exists: a loop of
    /// single deletes would commit per row and report the first failure instead of how
    /// many actually went. Ids the library no longer holds are ignored by the store, so
    /// a stale tick is not an error — but the count the page reports is the count that
    /// was really removed, not the count it asked for.
    fn click_delete_memories(&mut self) {
        self.memory_write_error = None;
        self.memory_notice = None;
        if self.memory_selected.is_empty() {
            return;
        }
        if !self.confirm_memory_batch {
            self.confirm_memory_batch = true;
            return;
        }
        self.confirm_memory_batch = false;
        let requested = self.memory_selected.len();
        let result = self
            .store
            .as_ref()
            .map(|store| store.delete_memories(&self.memory_selected));
        match result {
            None => {}
            Some(Err(error)) => self.memory_write_error = Some(format!("删除失败：{error}")),
            Some(Ok(deleted)) => {
                self.memory_selected.clear();
                if let Err(error) = self.reload_memories() {
                    self.memory_write_error = Some(error);
                    return;
                }
                // The open note may have been one of them; the reloaded list is the
                // only authority on whether it survived.
                if let Some(open) = self.open_memory.clone() {
                    let still_there = self
                        .data
                        .memories
                        .iter()
                        .any(|memory| memory.memory_id == open);
                    if !still_there {
                        self.open_memory = None;
                    }
                }
                self.memory_notice = Some(batch_delete_notice(deleted, requested));
            }
        }
    }

    /// Re-read the three schedule queries after a write.
    ///
    /// A write invalidates the definitions, the running list and each one's latest
    /// run — not the agents, models or tools the page also shows. Re-running
    /// `load_overview` would let a failed skills read break a schedule edit, so the
    /// refresh is scoped to what changed.
    fn reload_schedules(&mut self) -> Result<(), String> {
        let Some(store) = &self.store else {
            return Ok(());
        };
        let schedules = store
            .list_schedules()
            .map_err(|error| format!("读取定时任务失败：{error}"))?;
        let running_runs = store
            .list_running_schedule_runs()
            .map_err(|error| format!("读取运行中的定时任务失败：{error}"))?;
        let mut latest_runs = HashMap::new();
        for schedule in &schedules {
            if let Some(run) = store
                .list_schedule_runs(&schedule.schedule_id, 1)
                .map_err(|error| format!("读取定时任务运行记录失败：{error}"))?
                .into_iter()
                .next()
            {
                latest_runs.insert(schedule.schedule_id.clone(), run);
            }
        }
        self.data.schedules = schedules;
        self.data.running_runs = running_runs;
        self.data.latest_runs = latest_runs;
        self.data.schedule_blockers = schedule_blockers(store, &self.data.schedules)?;
        match self.selected_schedule.clone() {
            None => {}
            Some(schedule_id) if !self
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
                    .map_err(|error| format!("读取定时任务运行记录失败：{error}"))?;
            }
        }
        Ok(())
    }

    /// Load a stored schedule into the form.
    ///
    /// The four fields come from what the page already loaded, cron included — an
    /// operator editing a task should see the row as stored, not a normalised version
    /// of it. A hand-edited cron that never passed through the form is exactly the case
    /// worth being able to see.
    ///
    /// Filling an input needs the window (the text system lives there), so the callers
    /// pass it down instead of reaching for a `WeakEntity` that has no window.
    fn open_schedule_editor(
        &mut self,
        schedule_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let schedule = self
            .data
            .schedules
            .iter()
            .find(|schedule| schedule.schedule_id == schedule_id)
            .cloned();
        let Some(schedule) = schedule else {
            self.schedule_write_error = Some("Scheduled task not found.".to_string());
            return;
        };
        self.schedule_form_open = true;
        self.schedule_editing = Some(schedule_id);
        self.schedule_write_error = None;
        self.confirm_delete = None;
        self.schedule_prompt_input
            .update(cx, |state, cx| state.set_value(schedule.prompt.clone(), window, cx));
        self.schedule_cron_input
            .update(cx, |state, cx| state.set_value(schedule.cron.clone(), window, cx));
        self.schedule_name_input
            .update(cx, |state, cx| state.set_value(schedule.name.clone(), window, cx));
        self.schedule_agent_input
            .update(cx, |state, cx| state.set_value(schedule.agent_id.clone(), window, cx));
        // The three optional bindings are ids, so they are restored as choices rather
        // than as text: a wrong id would silently fall back to the default on save, and
        // an empty `permission_mode` means "follow the global setting", not "ask".
        self.schedule_model_choice = schedule.model_id.clone();
        self.schedule_workspace_choice = schedule.workspace_id.clone();
        self.schedule_permission_choice = if schedule.permission_mode.is_empty() {
            None
        } else {
            Some(schedule.permission_mode.clone())
        };
        self.schedule_recurring = schedule.recurring;
    }

    /// Empty the form and point it at "new".
    ///
    /// The header button and a cancel both land here: the next "新建" must not start
    /// from the last task's text, which would look like an edit and quietly create a
    /// second copy of it.
    fn reset_schedule_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.schedule_form_open = true;
        self.schedule_editing = None;
        self.schedule_write_error = None;
        self.confirm_delete = None;
        self.schedule_prompt_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.schedule_cron_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.schedule_name_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.schedule_agent_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.schedule_model_choice = None;
        self.schedule_workspace_choice = None;
        self.schedule_permission_choice = None;
        self.schedule_recurring = true;
    }

    /// What the header button says. Three states, because the form can be open on a new
    /// task or on a stored one and "收起" should say which.
    fn schedule_button_label(&self) -> &'static str {
        schedule_button_label(self.schedule_form_open, self.schedule_editing.is_some())
    }

    /// Read the form, let the ported checker decide, then write.
    ///
    /// Creating and editing share the four fields, so they share this function; only the
    /// checker differs (`check_schedule_create` turns a blank form into a draft,
    /// `check_schedule_update` patches a stored row). The window still re-implements no
    /// rule — an empty prompt, a bad cron and an unknown agent all come back as the
    /// route's own sentence.
    ///
    /// On success the form closes but keeps its text: reopening it with the last draft is
    /// more useful than an empty form, and the closed panel is the signal that it stored.
    fn submit_schedule(&mut self, cx: &mut Context<Self>) {
        self.schedule_write_error = None;
        if !self.writable {
            self.schedule_write_error = Some("只读模式，无法写入。".to_string());
            return;
        }
        let text = |input: &Entity<InputState>| input.read(cx).value().to_string();
        let prompt = self.schedule_prompt_input.read(cx).value().to_string();
        let cron = text(&self.schedule_cron_input);
        let name = text(&self.schedule_name_input);
        // `Some("")` rather than `None`: the checker already treats blank and missing the
        // same, and the form always has a value for this field.
        let agent_id = text(&self.schedule_agent_input);
        // Copied out before the store borrow: `check_schedule_*` needs `&self.store`,
        // and holding `&self.schedule_model_choice` across it would borrow the whole
        // shell twice.
        let model_id = self.schedule_model_choice.clone();
        let workspace_id = self.schedule_workspace_choice.clone();
        let permission_mode = self.schedule_permission_choice.clone();
        let recurring = self.schedule_recurring;

        let editing = self.schedule_editing.clone();
        let written = {
            let Some(store) = &self.store else {
                return;
            };
            match editing {
                None => match store.check_schedule_create(dao_rs::ScheduleInput {
                    name,
                    cron,
                    prompt,
                    agent_id: Some(agent_id),
                    model_id,
                    workspace_id,
                    permission_mode,
                    enabled: true,
                    recurring,
                }) {
                    Ok(draft) => store.create_schedule(&draft).map(Some),
                    Err(error) => {
                        self.schedule_write_error = Some(error.detail());
                        return;
                    }
                },
                Some(schedule_id) => {
                    // The row comes from what the page loaded, not a fresh read: the
                    // checker wants the *current* prompt (a blank name is derived from
                    // it) and the current agent (a repeated field keeps it), and the
                    // loaded list is exactly that.
                    let current = self
                        .data
                        .schedules
                        .iter()
                        .find(|schedule| schedule.schedule_id == schedule_id)
                        .cloned();
                    let Some(current) = current else {
                        self.schedule_write_error = Some("Scheduled task not found.".to_string());
                        return;
                    };
                    let patch = schedule_form_patch(
                        name,
                        cron,
                        prompt,
                        agent_id,
                        model_id,
                        workspace_id,
                        // The checker wants `""` for "follow the global mode", which is
                        // also what the column stores; an `Option` here would make the
                        // page's "跟随全局" and the row's empty string two spellings of
                        // one thing, one of which nobody could write.
                        permission_mode.unwrap_or_default(),
                        recurring,
                    );
                    match store.check_schedule_update(&current, patch) {
                        Ok(checked) => store.update_schedule(&schedule_id, &checked),
                        Err(error) => {
                            self.schedule_write_error = Some(error.detail());
                            return;
                        }
                    }
                }
            }
        };
        match written {
            Err(error) => self.schedule_write_error = Some(format!("写入失败：{error}")),
            Ok(None) => {
                self.schedule_write_error = Some("Scheduled task not found.".to_string())
            }
            Ok(Some(schedule)) => {
                self.schedule_form_open = false;
                self.schedule_editing = None;
                self.confirm_delete = None;
                self.selected_schedule = Some(schedule.schedule_id);
                if let Err(error) = self.reload_schedules() {
                    self.schedule_write_error = Some(error);
                }
            }
        }
    }

    /// The pause switch. One row, one column; the page then re-reads.
    fn set_schedule_enabled(&mut self, schedule_id: String, enabled: bool) {
        self.schedule_write_error = None;
        let result = self
            .store
            .as_ref()
            .map(|store| store.set_schedule_enabled(&schedule_id, enabled));
        match result {
            None => {}
            Some(Err(error)) => self.schedule_write_error = Some(format!("写入失败：{error}")),
            Some(Ok(false)) => {
                self.schedule_write_error = Some("Scheduled task not found.".to_string())
            }
            Some(Ok(true)) => {
                if let Err(error) = self.reload_schedules() {
                    self.schedule_write_error = Some(error);
                }
            }
        }
    }

    /// Delete, on the second click.
    ///
    /// The runs go with the definition and nothing restores them, so the first
    /// click only arms the button; clicking another row's delete re-arms that row
    /// instead of deleting the first one by accident.
    fn click_delete_schedule(&mut self, schedule_id: String) {
        self.schedule_write_error = None;
        if self.confirm_delete.as_deref() != Some(schedule_id.as_str()) {
            self.confirm_delete = Some(schedule_id);
            return;
        }
        let result = self
            .store
            .as_ref()
            .map(|store| store.delete_schedule(&schedule_id));
        self.confirm_delete = None;
        match result {
            None => {}
            Some(Err(error)) => self.schedule_write_error = Some(format!("删除失败：{error}")),
            Some(Ok(false)) => {
                self.schedule_write_error = Some("Scheduled task not found.".to_string())
            }
            Some(Ok(true)) => {
                if let Err(error) = self.reload_schedules() {
                    self.schedule_write_error = Some(error);
                }
            }
        }
    }

    /// The scheduled-task console: what is running now, the definitions, and the
    /// history of the selected one.
    ///
    /// The source puts these three behind a tab strip inside one panel; here they
    /// are stacked, because a desktop window has the vertical room and hiding two
    /// thirds of a five-row console behind tabs costs a click to answer "what is
    /// running". The order is the source's: running, definitions, history.
    fn schedules_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let data = &self.data;

        let mut running_rows = v_flex();
        if data.running_runs.is_empty() {
            running_rows = running_rows.child(empty_note(theme, "当前没有运行中的定时任务。"));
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
                        .child(div().text_sm().child(schedule_name_of(run)))
                        .child(status_badge(
                            theme,
                            task_status_label(run.task_status.as_deref().unwrap_or("")),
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
            cards = cards.child(empty_note(theme, "还没有定时任务。"));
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
                            action_button(theme, "编辑", false)
                                .id(SharedString::from(format!("edit-{edit_id}")))
                                .click(theme, move |_, _, app| {
                                    let edit_id = edit_id.clone();
                                    let _ = edit_target.update_in(app, |this, window, cx| {
                                        this.open_schedule_editor(edit_id, window, cx);
                                        cx.notify();
                                    });
                                }),
                        )
                        .child(
                            action_button(theme, if enabled { "暂停" } else { "启用" }, false)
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
                            action_button(theme, if armed { "确认删除" } else { "删除" }, true)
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
            None => runs_body = runs_body.child(empty_note(theme, "选择一个定时任务查看它的运行记录。")),
            Some(_) if self.schedule_runs.is_empty() => {
                runs_body = runs_body.child(empty_note(theme, "这个任务还没有运行过。"))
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
                        "未命名任务".to_string()
                    } else {
                        schedule.name.clone()
                    },
                    schedule.cron
                )
            });

        let mut header = h_flex()
            .items_center()
            .justify_between()
            .child(section_title(
                theme,
                "定时任务",
                "点一行查看它的运行记录；执行由执行器负责，本窗口只写定义，会让启动失败的原因标在卡片上",
            ));
        if self.writable {
            let target = weak.clone();
            header = header.child(
                action_button(theme, self.schedule_button_label(), false)
                    .id("new-schedule")
                    .click(theme, move |_, _, app| {
                        let _ = target.update_in(app, |this, window, cx| {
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
            ));
        if let Some(error) = &self.schedule_write_error {
            page = page.child(
                div()
                    .text_xs()
                    .text_color(theme.red)
                    .child(error.clone()),
            );
        }
        page = page
            .child(section_title(
                theme,
                "运行中的任务",
                "由定时任务启动、仍在执行的任务（等待确认也算在执行中）",
            ))
            .child(running_panel)
            .child(header);
        if self.schedule_form_open {
            page = page.child(self.schedule_form(theme, weak.clone()));
        }
        page.child(cards)
            .child(section_title(
                theme,
                "运行记录",
                runs_hint.as_deref().unwrap_or("最近 50 次"),
            ))
            .child(runs_table(theme, runs_body))
            .into_any_element()
    }

    /// The new-schedule form.
    ///
    /// Four fields, in the order the route checks them: prompt, cron, agent, name.
    /// The name is last because it is the optional one — leaving it empty derives a
    /// label from the prompt, which is what an operator expects when they skip it.
    fn schedule_form(&self, theme: &Theme, weak: WeakEntity<Self>) -> AnyElement {
        let submit_target = weak.clone();
        let cancel_target = weak.clone();

        let editing = self.schedule_editing.as_deref();
        let title = match editing {
            None => "新建定时任务".to_string(),
            Some(id) => self
                .data
                .schedules
                .iter()
                .find(|schedule| schedule.schedule_id == id)
                .map(|schedule| {
                    if schedule.name.is_empty() {
                        "编辑：未命名任务".to_string()
                    } else {
                        format!("编辑：{}", schedule.name)
                    }
                })
                .unwrap_or_else(|| "编辑定时任务".to_string()),
        };
        let submit_label = if editing.is_some() { "保存" } else { "创建" };

        // A model or workspace with no name is shown by its id: an unnamed row is a
        // hand-edited one, and a blank chip would be unclickable in practice.
        let model_options: Vec<(Option<String>, String)> =
            std::iter::once((None, "跟随默认".to_string()))
                .chain(self.data.models.iter().map(|model| {
                    (
                        Some(model.model_id.clone()),
                        if model.name.is_empty() {
                            model.model_id.clone()
                        } else {
                            model.name.clone()
                        },
                    )
                }))
                .collect();
        let workspace_options: Vec<(Option<String>, String)> =
            std::iter::once((None, "不指定".to_string()))
                .chain(self.data.workspaces.iter().map(|workspace| {
                    (
                        Some(workspace.workspace_id.clone()),
                        if workspace.name.is_empty() {
                            workspace.workspace_id.clone()
                        } else {
                            workspace.name.clone()
                        },
                    )
                }))
                .collect();
        let permission_options: Vec<(Option<String>, String)> = vec![
            (None, "跟随全局".to_string()),
            (Some("ask".to_string()), "询问".to_string()),
            (Some("auto_approve".to_string()), "自动批准".to_string()),
            (Some("deny_all".to_string()), "全部拒绝".to_string()),
        ];
        // `"period"` is not an id, it is this row's word for "the bool is true"; the
        // mapping happens in `schedule_choice_row`.
        let repeat_options: Vec<(Option<String>, String)> = vec![
            (Some("period".to_string()), "周期".to_string()),
            (None, "仅一次".to_string()),
        ];
        let repeat_current = if self.schedule_recurring {
            Some("period")
        } else {
            None
        };

        v_flex()
            .gap_3()
            .p_4()
            .rounded_lg()
            .border_1()
            .border_color(theme.border)
            .bg(theme.muted)
            .child(div().text_sm().child(title))
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child("提示词（必填，最多 8000 字）"),
                    )
                    .child(Textarea::new(&self.schedule_prompt_input).h(px(88.))),
            )
            .child(
                h_flex()
                    .gap_3()
                    .items_end()
                    .child(
                        v_flex()
                            .gap_1()
                            .flex_1()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child("cron（分 时 日 月 周）"),
                            )
                            .child(Input::new(&self.schedule_cron_input).cleanable(true)),
                    )
                    .child(
                        v_flex()
                            .gap_1()
                            .flex_1()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child("智能体 id（留空用 build）"),
                            )
                            .child(Input::new(&self.schedule_agent_input).cleanable(true)),
                    ),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child("名称（可选）"),
                    )
                    .child(Input::new(&self.schedule_name_input).cleanable(true)),
            )
            .child(
                h_flex()
                    .gap_4()
                    .child(
                        div().flex_1().child(schedule_choice_row(
                            theme,
                            "模型（可选）",
                            ScheduleChoice::Model,
                            self.schedule_model_choice.as_deref(),
                            &model_options,
                            weak.clone(),
                        )),
                    )
                    .child(
                        div().flex_1().child(schedule_choice_row(
                            theme,
                            "工作区（可选）",
                            ScheduleChoice::Workspace,
                            self.schedule_workspace_choice.as_deref(),
                            &workspace_options,
                            weak.clone(),
                        )),
                    ),
            )
            .child(
                h_flex()
                    .gap_4()
                    .child(
                        div().flex_1().child(schedule_choice_row(
                            theme,
                            "权限模式",
                            ScheduleChoice::Permission,
                            self.schedule_permission_choice.as_deref(),
                            &permission_options,
                            weak.clone(),
                        )),
                    )
                    .child(
                        div().flex_1().child(schedule_choice_row(
                            theme,
                            "重复",
                            ScheduleChoice::Recurring,
                            repeat_current,
                            &repeat_options,
                            weak.clone(),
                        )),
                    ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        action_button(theme, submit_label, false)
                            .id("submit-schedule")
                            .click(theme, move |_, _, app| {
                                let _ = submit_target.update(app, |this, cx| {
                                    this.submit_schedule(cx);
                                    cx.notify();
                                });
                            }),
                    )
                    .child(
                        action_button(theme, "取消", false)
                            .id("cancel-schedule")
                            .click(theme, move |_, _, app| {
                                let _ = cancel_target.update(app, |this, cx| {
                                    this.schedule_form_open = false;
                                    this.schedule_editing = None;
                                    this.schedule_write_error = None;
                                    cx.notify();
                                });
                            }),
                    ),
            )
            .into_any_element()
    }

    /// One run of the selected schedule: when, how it was triggered, how it ended,
    /// and the task it created. The status shown is the **task's** whenever a task
    /// exists — the run row only records that a task could be started — so this
    /// table never disagrees with the console.
    fn run_row(
        &self,
        theme: &Theme,
        run: &ScheduleRun,
        weak: WeakEntity<Self>,
    ) -> gpui_kit::Stateful<Div> {
        let (status, color) = run_state(theme, run);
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
                    .child(trigger_label(&run.trigger)),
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

    /// The pages whose rows are already in `dao-rs`: agents, models, providers,
    /// MCP servers and workspaces. The source app renders these as CRUD managers;
    /// these are the same tables without the edit/delete column, because a read
    /// that cannot write is the honest first step — it cannot half-apply a change.
    /// The agent presets: what each one runs with, and — in write mode — the form
    /// that creates and edits them.
    ///
    /// The four columns are the source table's (`AgentManager.jsx`): name with the
    /// built-in badge, the tool allow list, the skills, the MCP count. What the table
    /// cannot say is the rest of the configuration — the whole system prompt, and
    /// *which* tools when the column says 全部工具 — so the form shows it.
    ///
    /// A built-in row has no remove button: the store refuses it with a sentence, and
    /// a button whose only outcome is that sentence is worse than no button.
    fn agents_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let data = &self.data;

        let mut toolbar = h_flex().items_center().gap_3();
        if self.writable {
            let target = weak.clone();
            toolbar = toolbar.child(
                action_button(theme, "新建智能体", false)
                    .id("new-agent")
                    .click(theme, move |_, window, app| {
                        let _ = target.update(app, |this, cx| {
                            this.open_agent_create(window, cx);
                            cx.notify();
                        });
                    }),
            );
        }
        if let Some(error) = &self.agent_write_error {
            toolbar = toolbar.child(
                div()
                    .text_xs()
                    .text_color(theme.red)
                    .child(error.clone()),
            );
        }

        let keyword = self.agent_search.read(cx).value();
        // 与源一样：筛选只影响「画哪些行」，计数栏的分子分母都来自同一个列表。
        let matched: Vec<&Agent> = data
            .agents
            .iter()
            .filter(|agent| agent_matches(&keyword, agent))
            .collect();
        let total = data.agents.len();

        let mut rows = v_flex();
        // 两种空是两个意思：没有配置，和「筛掉了所有行」。源在这里也分两支
        // （`agentListEmpty` / `managerSearchNoMatch`），后者若说成「暂无」，
        // 会让人去查库而问题在搜索框里。
        if total == 0 {
            rows = rows.child(empty_note(theme, "暂无智能体配置"));
        } else if matched.is_empty() {
            rows = rows.child(empty_note(theme, "没有匹配结果"));
        }
        for agent in &matched {
            let mut name_cell = h_flex()
                .gap_2()
                .items_center()
                .child(
                    div()
                        .text_sm()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .pr_4()
                        .child(agent.name.clone()),
                );
            if agent.is_builtin {
                name_cell = name_cell.child(status_badge(theme, "内置", theme.muted_foreground));
            }

            let mut row = h_flex()
                .items_center()
                .px_4()
                .py_2()
                .border_b_1()
                .border_color(theme.border)
                .child(div().w(px(AGENT_NAME_WIDTH)).flex_shrink_0().child(name_cell))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .pr_4()
                        .child(match &agent.tool_names {
                            // `NULL` is "every registered tool", not "none".
                            None => "全部工具".to_string(),
                            Some(names) => join_or_dash(names),
                        }),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .pr_4()
                        .child(join_or_dash(&agent.skill_names)),
                )
                .child(
                    div()
                        .w(px(AGENT_MCP_WIDTH))
                        .flex_shrink_0()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(count_or_dash(agent.mcp_servers.len())),
                );

            if self.writable {
                let agent_id = agent.agent_id.clone();
                let edit_id = agent.agent_id.clone();
                let edit_target = weak.clone();
                let delete_target = weak.clone();
                let armed = self.confirm_agent_delete.as_deref() == Some(agent_id.as_str());
                let mut actions = h_flex()
                    .w(px(AGENT_ACTIONS_WIDTH))
                    .flex_shrink_0()
                    .gap_2()
                    .items_center()
                    .justify_end()
                    .child(
                        div()
                            .id(SharedString::from(format!("edit-agent-{edit_id}")))
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .border_1()
                            .border_color(theme.border)
                            .text_xs()
                            .cursor_pointer()
                            .child("编辑")
                            .click(theme, move |_, window, app| {
                                let _ = edit_target.update(app, |this, cx| {
                                    this.open_agent_editor(edit_id.clone(), window, cx);
                                    cx.notify();
                                });
                            }),
                    );
                if !agent.is_builtin {
                    actions = actions.child(
                        div()
                            .id(SharedString::from(format!("delete-agent-{agent_id}")))
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .border_1()
                            .border_color(if armed { theme.danger } else { theme.border })
                            .text_xs()
                            .text_color(if armed {
                                theme.red
                            } else {
                                theme.muted_foreground
                            })
                            .cursor_pointer()
                            .child(if armed { "确认删除" } else { "移除" })
                            .click(theme, move |_, _, app| {
                                let agent_id = agent_id.clone();
                                let _ = delete_target.update(app, |this, cx| {
                                    this.click_delete_agent(agent_id);
                                    cx.notify();
                                });
                            }),
                    );
                }
                row = row.child(actions);
            }
            rows = rows.child(row);
        }

        let mut page = v_flex()
            .id("agents-scroll")
            .flex_1()
            .gap_4()
            .overflow_y_scroll()
            .track_scroll(&self.agents_scroll)
            .child(toolbar)
            .child(manager_search_bar(
                theme,
                &self.agent_search,
                matched.len(),
                total,
            ));
        if self.agent_form_open {
            page = page.child(self.agent_form(theme, weak));
        }
        page        .child(
            table_frame(theme)
                .child(agent_header(theme, self.writable))
                .child(rows),
        )
        .into_any_element()
    }

    /// 提供商：一个端点一行。列表沿用源面板的列（协议 / Base URL / RPM / 模型数），
    /// 写模式下多一列操作与一张新建／编辑表单。
    fn providers_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let data = &self.data;

        let mut toolbar = h_flex().items_center().gap_3();
        if self.writable {
            let target = weak.clone();
            toolbar = toolbar.child(
                action_button(theme, "新建提供商", false)
                    .id("new-provider")
                    .click(theme, move |_, window, app| {
                        let _ = target.update(app, |this, cx| {
                            this.open_provider_create(window, cx);
                            cx.notify();
                        });
                    }),
            );
        }
        if let Some(error) = &self.provider_write_error {
            toolbar = toolbar.child(
                div()
                    .text_xs()
                    .text_color(theme.red)
                    .child(error.clone()),
            );
        }

        let mut rows = v_flex();
        // The box filters the list already in hand, so the count and the rows come from
        // the same pass — no second query, and no chance of the two disagreeing.
        let query = self.provider_search.read(cx).value().to_string();
        let visible: Vec<&Provider> = data
            .providers
            .iter()
            .filter(|provider| provider_matches(&query, provider))
            .collect();
        if data.providers.is_empty() {
            rows = rows.child(empty_note(theme, "暂无 Provider 配置"));
        } else if visible.is_empty() {
            rows = rows.child(empty_note(theme, "没有匹配结果"));
        }
        for provider in &visible {
            let mut row = h_flex()
                .items_center()
                .px_4()
                .py_2()
                .border_b_1()
                .border_color(theme.border)
                .child(
                    div()
                        .w(px(PROVIDER_NAME_WIDTH))
                        .min_w(px(0.))
                        .flex_shrink_0()
                        .text_sm()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .pr_4()
                        .child(provider.name.clone()),
                )
                .child(
                    div()
                        .w(px(PROVIDER_PROTOCOL_WIDTH))
                        .flex_shrink_0()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(provider.protocol.clone()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .pr_4()
                        .child(dash_if_empty(&provider.base_url)),
                )
                .child(
                    div()
                        .w(px(PROVIDER_RPM_WIDTH))
                        .flex_shrink_0()
                        .text_xs()
                        .child(if provider.rpm_limit > 0 {
                            provider.rpm_limit.to_string()
                        } else {
                            "不限".to_string()
                        }),
                )
                .child(
                    div()
                        .w(px(PROVIDER_MODELS_WIDTH))
                        .flex_shrink_0()
                        .text_xs()
                        .child(provider.model_count.to_string()),
                );

            if self.writable {
                let provider_id = provider.provider_id.clone();
                let edit_id = provider.provider_id.clone();
                let delete_id = provider.provider_id.clone();
                let edit_target = weak.clone();
                let delete_target = weak.clone();
                let armed = self.confirm_provider_delete.as_deref() == Some(provider_id.as_str());
                row = row.child(row_actions(
                    theme,
                    "provider",
                    &provider_id,
                    armed,
                    PROVIDER_ACTIONS_WIDTH,
                    move |window, app| {
                        let _ = edit_target.update(app, |this, cx| {
                            this.open_provider_editor(edit_id.clone(), window, cx);
                            cx.notify();
                        });
                    },
                    move |_, app| {
                        let provider_id = delete_id.clone();
                        let _ = delete_target.update(app, |this, cx| {
                            this.click_delete_provider(provider_id);
                            cx.notify();
                        });
                    },
                ));
            }
            rows = rows.child(row);
        }

        let mut page = v_flex()
            .id("providers-scroll")
            .flex_1()
            .gap_4()
            .overflow_y_scroll()
            .track_scroll(&self.providers_scroll)
            .child(toolbar)
            .child(manager_search_bar(
                theme,
                &self.provider_search,
                visible.len(),
                data.providers.len(),
            ));
        if self.provider_form_open {
            page = page.child(self.provider_form(theme, weak.clone()));
        }
        page.child(
            table_frame(theme)
                .child(provider_header(theme, self.writable))
                .child(rows),
        )
        .into_any_element()
    }

    /// 提供商的表单。协议是四个 chip（源面板的 `PROVIDER_PROTOCOL_OPTIONS`），
    /// 加上一个「库里已有的、不在选项里的值」的 chip——`bedrock` 能建出来但源面板
    /// 没列它，把它藏起来会让一次保存静默换掉协议。
    fn provider_form(&self, theme: &Theme, weak: WeakEntity<Self>) -> AnyElement {
        let submit_target = weak.clone();
        let cancel_target = weak.clone();
        let title = match &self.provider_editing {
            None => "新建提供商".to_string(),
            Some(provider_id) => self
                .data
                .providers
                .iter()
                .find(|provider| &provider.provider_id == provider_id)
                .map(|provider| format!("编辑：{}", provider.name))
                .unwrap_or_else(|| "编辑提供商".to_string()),
        };
        let submit_label = if self.provider_editing.is_some() {
            "保存"
        } else {
            "创建"
        };
        let caption = |text: &'static str| {
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(text)
        };

        let mut protocols: Vec<String> = dao_rs::PROVIDER_PROTOCOL_OPTIONS
            .iter()
            .map(|name| (*name).to_string())
            .collect();
        if !protocols.iter().any(|name| name == &self.provider_protocol) {
            protocols.push(self.provider_protocol.clone());
        }
        let mut protocol_chips = h_flex().flex_wrap().gap_1();
        for protocol in protocols {
            let selected = protocol == self.provider_protocol;
            let target = weak.clone();
            let clicked = protocol.clone();
            protocol_chips = protocol_chips.child(
                div()
                    .id(SharedString::from(format!("provider-protocol-{protocol}")))
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(if selected { theme.primary } else { theme.border })
                    .text_color(if selected {
                        theme.primary
                    } else {
                        theme.muted_foreground
                    })
                    .text_xs()
                    .cursor_pointer()
                    .child(protocol)
                    .click(theme, move |_, _, app| {
                        let clicked = clicked.clone();
                        let _ = target.update(app, |this, cx| {
                            this.provider_protocol = clicked;
                            cx.notify();
                        });
                    }),
            );
        }

        // The stored key is never read back. On an edit the field starts empty and
        // means "leave it"; the chip is the only way to say "empty it" (ADR-037).
        let key_state = match (self.provider_editing.is_some(), self.provider_key_length) {
            (true, Some(length)) if length > 0 => format!("已配置（{length} 字符）"),
            (true, _) => "未配置密钥".to_string(),
            _ => "密钥存进库后不再回显".to_string(),
        };
        let mut key_line = h_flex().items_center().gap_2().child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(if self.provider_clear_key {
                    "保存时清空密钥".to_string()
                } else {
                    key_state
                }),
        );
        if self.provider_editing.is_some() && self.provider_key_length.unwrap_or(0) > 0 {
            let target = weak.clone();
            key_line = key_line.child(
                div()
                    .id("provider-clear-key")
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(if self.provider_clear_key {
                        theme.danger
                    } else {
                        theme.border
                    })
                    .text_color(if self.provider_clear_key {
                        theme.red
                    } else {
                        theme.muted_foreground
                    })
                    .text_xs()
                    .cursor_pointer()
                    .child(if self.provider_clear_key {
                        "取消清除"
                    } else {
                        "清除密钥"
                    })
                    .click(theme, move |_, _, app| {
                        let _ = target.update(app, |this, cx| {
                            this.provider_clear_key = !this.provider_clear_key;
                            cx.notify();
                        });
                    }),
            );
        }

        v_flex()
            .gap_3()
            .p_4()
            .rounded_lg()
            .border_1()
            .border_color(theme.border)
            .bg(theme.muted)
            .child(div().text_sm().child(title))
            .child(
                h_flex()
                    .gap_3()
                    .items_end()
                    .child(
                        v_flex()
                            .gap_1()
                            .flex_1()
                            .child(caption("名称（必填，120 字内）"))
                            .child(Input::new(&self.llm_form_inputs.provider_name).cleanable(true)),
                    )
                    .child(
                        v_flex()
                            .gap_1()
                            .w(px(220.))
                            .child(caption("RPM 上限（0 = 不限）"))
                            .child(Input::new(&self.llm_form_inputs.provider_rpm).cleanable(true)),
                    ),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(caption("协议"))
                    .child(protocol_chips),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(caption("Base URL（anthropic_compatible 必填；留空用协议默认）"))
                    .child(Input::new(&self.llm_form_inputs.provider_base_url).cleanable(true)),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(caption("API Key"))
                    .child(Input::new(&self.llm_form_inputs.provider_key).cleanable(true)),
            )
            .child(key_line)
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        action_button(theme, submit_label, false)
                            .id("submit-provider")
                            .click(theme, move |_, _, app| {
                                let _ = submit_target.update(app, |this, cx| {
                                    this.submit_provider(cx);
                                    cx.notify();
                                });
                            }),
                    )
                    .child(
                        action_button(theme, "取消", false)
                            .id("cancel-provider")
                            .click(theme, move |_, _, app| {
                                let _ = cancel_target.update(app, |this, cx| {
                                    this.provider_form_open = false;
                                    this.provider_editing = None;
                                    this.provider_write_error = None;
                                    this.provider_clear_key = false;
                                    cx.notify();
                                });
                            }),
                    ),
            )
            .into_any_element()
    }

    /// 模型：一行是「某个端点上的一个模型名」。提供商只能从已有端点里选——模型离开
    /// 端点就无法构建，源路由也会以 400 拒绝。
    fn models_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let data = &self.data;

        let mut toolbar = h_flex().items_center().gap_3();
        if self.writable {
            let target = weak.clone();
            toolbar = toolbar.child(
                action_button(theme, "新建模型", false)
                    .id("new-model")
                    .click(theme, move |_, window, app| {
                        let _ = target.update(app, |this, cx| {
                            this.open_model_create(window, cx);
                            cx.notify();
                        });
                    }),
            );
        }
        if let Some(error) = &self.model_write_error {
            toolbar = toolbar.child(
                div()
                    .text_xs()
                    .text_color(theme.red)
                    .child(error.clone()),
            );
        }

        let mut rows = v_flex();
        let query = self.model_search.read(cx).value().to_string();
        let visible: Vec<&Model> = data
            .models
            .iter()
            .filter(|model| model_matches(&query, model))
            .collect();
        if data.models.is_empty() {
            rows = rows.child(empty_note(theme, "暂无模型配置"));
        } else if visible.is_empty() {
            rows = rows.child(empty_note(theme, "没有匹配结果"));
        }
        for model in &visible {
            let provider = if model.provider_name.is_empty() {
                "-".to_string()
            } else if model.protocol.is_empty() {
                model.provider_name.clone()
            } else {
                format!("{} · {}", model.provider_name, model.protocol)
            };
            let mut row = h_flex()
                .items_center()
                .px_4()
                .py_2()
                .border_b_1()
                .border_color(theme.border)
                .child(
                    div()
                        .w(px(MODEL_NAME_WIDTH))
                        .min_w(px(0.))
                        .flex_shrink_0()
                        .text_sm()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .pr_4()
                        .child(model.name.clone()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .pr_4()
                        .child(provider),
                )
                .child(flag_cell(theme, MODEL_FLAG_WIDTH, model.supports_tool_calls))
                .child(flag_cell(theme, MODEL_FLAG_WIDTH, model.supports_image_input))
                .child(flag_cell(theme, MODEL_THINKING_WIDTH, model.thinking_mode))
                .child(
                    div()
                        .w(px(MODEL_CONTEXT_WIDTH))
                        .flex_shrink_0()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(format!(
                            "{}/{}",
                            token_count(model.max_input_tokens),
                            token_count(model.max_output_tokens)
                        )),
                );

            if self.writable {
                let model_id = model.model_id.clone();
                let edit_id = model.model_id.clone();
                let delete_id = model.model_id.clone();
                let edit_target = weak.clone();
                let delete_target = weak.clone();
                let armed = self.confirm_model_delete.as_deref() == Some(model_id.as_str());
                row = row.child(row_actions(
                    theme,
                    "model",
                    &model_id,
                    armed,
                    MODEL_ACTIONS_WIDTH,
                    move |window, app| {
                        let _ = edit_target.update(app, |this, cx| {
                            this.open_model_editor(edit_id.clone(), window, cx);
                            cx.notify();
                        });
                    },
                    move |_, app| {
                        let model_id = delete_id.clone();
                        let _ = delete_target.update(app, |this, cx| {
                            this.click_delete_model(model_id);
                            cx.notify();
                        });
                    },
                ));
            }
            rows = rows.child(row);
        }

        let mut page = v_flex()
            .id("models-scroll")
            .flex_1()
            .gap_4()
            .overflow_y_scroll()
            .track_scroll(&self.models_scroll)
            .child(toolbar)
            .child(manager_search_bar(
                theme,
                &self.model_search,
                visible.len(),
                data.models.len(),
            ));
        if self.model_form_open {
            page = page.child(self.model_form(theme, weak.clone()));
        }
        page.child(
            table_frame(theme)
                .child(model_header(theme, self.writable))
                .child(rows),
        )
        .into_any_element()
    }

    fn model_form(&self, theme: &Theme, weak: WeakEntity<Self>) -> AnyElement {
        let submit_target = weak.clone();
        let cancel_target = weak.clone();
        let title = match &self.model_editing {
            None => "新建模型".to_string(),
            Some(model_id) => self
                .data
                .models
                .iter()
                .find(|model| &model.model_id == model_id)
                .map(|model| format!("编辑：{}", model.name))
                .unwrap_or_else(|| "编辑模型".to_string()),
        };
        let submit_label = if self.model_editing.is_some() {
            "保存"
        } else {
            "创建"
        };
        let caption = |text: &'static str| {
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(text)
        };

        // A model has to hang off an endpoint; when there is none the form says so
        // instead of offering an empty chip row (`modelProviderRequired` in the source).
        let mut provider_chips = h_flex().flex_wrap().gap_1();
        if self.data.providers.is_empty() {
            provider_chips = provider_chips.child(
                div()
                    .text_xs()
                    .text_color(theme.red)
                    .child("还没有提供商，先去「提供商」页建一个。"),
            );
        }
        for provider in &self.data.providers {
            let selected = self.model_provider_choice.as_deref() == Some(provider.provider_id.as_str());
            let target = weak.clone();
            let provider_id = provider.provider_id.clone();
            provider_chips = provider_chips.child(
                div()
                    .id(SharedString::from(format!("model-provider-{provider_id}")))
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(if selected { theme.primary } else { theme.border })
                    .text_color(if selected {
                        theme.primary
                    } else {
                        theme.muted_foreground
                    })
                    .text_xs()
                    .cursor_pointer()
                    .child(format!("{} · {}", provider.name, provider.protocol))
                    .click(theme, move |_, _, app| {
                        let provider_id = provider_id.clone();
                        let _ = target.update(app, |this, cx| {
                            this.model_provider_choice = Some(provider_id);
                            cx.notify();
                        });
                    }),
            );
        }

        let mut flag_chips = h_flex().flex_wrap().gap_1();
        for (label, on, key) in [
            ("工具调用", self.model_tools, 0usize),
            ("图片输入", self.model_image, 1),
            ("思考", self.model_thinking, 2),
        ] {
            let target = weak.clone();
            flag_chips = flag_chips.child(
                div()
                    .id(SharedString::from(format!("model-flag-{key}")))
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(if on { theme.primary } else { theme.border })
                    .text_color(if on {
                        theme.primary
                    } else {
                        theme.muted_foreground
                    })
                    .text_xs()
                    .cursor_pointer()
                    .child(label)
                    .click(theme, move |_, _, app| {
                        let _ = target.update(app, |this, cx| {
                            match key {
                                0 => this.model_tools = !this.model_tools,
                                1 => this.model_image = !this.model_image,
                                _ => this.model_thinking = !this.model_thinking,
                            }
                            cx.notify();
                        });
                    }),
            );
        }

        v_flex()
            .gap_3()
            .p_4()
            .rounded_lg()
            .border_1()
            .border_color(theme.border)
            .bg(theme.muted)
            .child(div().text_sm().child(title))
            .child(
                v_flex()
                    .gap_1()
                    .child(caption("模型名（必填，200 字内；这是发给提供商的字符串）"))
                    .child(Input::new(&self.llm_form_inputs.model_name).cleanable(true)),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(caption("提供商"))
                    .child(provider_chips),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(caption("能力"))
                    .child(flag_chips),
            )
            .child(
                h_flex()
                    .gap_3()
                    .items_end()
                    .child(
                        v_flex()
                            .gap_1()
                            .flex_1()
                            .child(caption("输入上限（0 = 未知）"))
                            .child(
                                Input::new(&self.llm_form_inputs.model_input_tokens).cleanable(true),
                            ),
                    )
                    .child(
                        v_flex()
                            .gap_1()
                            .flex_1()
                            .child(caption("输出上限（0 = 未知）"))
                            .child(
                                Input::new(&self.llm_form_inputs.model_output_tokens)
                                    .cleanable(true),
                            ),
                    ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        action_button(theme, submit_label, false)
                            .id("submit-model")
                            .click(theme, move |_, _, app| {
                                let _ = submit_target.update(app, |this, cx| {
                                    this.submit_model(cx);
                                    cx.notify();
                                });
                            }),
                    )
                    .child(
                        action_button(theme, "取消", false)
                            .id("cancel-model")
                            .click(theme, move |_, _, app| {
                                let _ = cancel_target.update(app, |this, cx| {
                                    this.model_form_open = false;
                                    this.model_editing = None;
                                    this.model_write_error = None;
                                    cx.notify();
                                });
                            }),
                    ),
            )
            .into_any_element()
    }

    /// MCP 集市。连接测试与工具试调（`/probe`、`/tools/{name}/test`）不在这里：
    /// 那两条要起子进程并说一个协议，桌面端这一轮还没接（ADR-038）。
    fn mcp_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let data = &self.data;

        let mut toolbar = h_flex().items_center().gap_3();
        if self.writable {
            let target = weak.clone();
            toolbar = toolbar.child(
                action_button(theme, "新建服务", false)
                    .id("new-mcp")
                    .click(theme, move |_, window, app| {
                        let _ = target.update(app, |this, cx| {
                            this.open_mcp_create(window, cx);
                            cx.notify();
                        });
                    }),
            );
        }
        if let Some(error) = &self.mcp_write_error {
            toolbar = toolbar.child(
                div()
                    .text_xs()
                    .text_color(theme.red)
                    .child(error.clone()),
            );
        }

        let mut rows = v_flex();
        let query = self.mcp_search.read(cx).value().to_string();
        let visible: Vec<&McpServer> = data
            .mcp_servers
            .iter()
            .filter(|server| mcp_matches(&query, server))
            .collect();
        if data.mcp_servers.is_empty() {
            rows = rows.child(empty_note(theme, "暂无 MCP 配置"));
        } else if visible.is_empty() {
            rows = rows.child(empty_note(theme, "没有匹配结果"));
        }
        for server in &visible {
            let mut row = h_flex()
                .items_center()
                .px_4()
                .py_2()
                .border_b_1()
                .border_color(theme.border)
                .child(
                    div()
                        .w(px(MCP_NAME_WIDTH))
                        .min_w(px(0.))
                        .flex_shrink_0()
                        .text_sm()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .pr_4()
                        .child(server.name.clone()),
                )
                .child(
                    div()
                        .w(px(MCP_TRANSPORT_WIDTH))
                        .flex_shrink_0()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(server.transport.clone()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .pr_4()
                        .child(dash_if_empty(&server.target)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .pr_4()
                        .child(dash_if_empty(&server.description)),
                );

            if self.writable {
                let mcp_id = server.mcp_id.clone();
                let edit_id = server.mcp_id.clone();
                let delete_id = server.mcp_id.clone();
                let edit_target = weak.clone();
                let delete_target = weak.clone();
                let armed = self.confirm_mcp_delete.as_deref() == Some(mcp_id.as_str());
                row = row.child(row_actions(
                    theme,
                    "mcp",
                    &mcp_id,
                    armed,
                    MCP_ACTIONS_WIDTH,
                    move |window, app| {
                        let _ = edit_target.update(app, |this, cx| {
                            this.open_mcp_editor(edit_id.clone(), window, cx);
                            cx.notify();
                        });
                    },
                    move |_, app| {
                        let mcp_id = delete_id.clone();
                        let _ = delete_target.update(app, |this, cx| {
                            this.click_delete_mcp(mcp_id);
                            cx.notify();
                        });
                    },
                ));
            }
            rows = rows.child(row);
        }

        let mut page = v_flex()
            .id("mcp-scroll")
            .flex_1()
            .gap_4()
            .overflow_y_scroll()
            .track_scroll(&self.mcp_scroll)
            .child(toolbar)
            .child(manager_search_bar(
                theme,
                &self.mcp_search,
                visible.len(),
                data.mcp_servers.len(),
            ));
        if self.mcp_form_open {
            page = page.child(self.mcp_form(theme, weak.clone()));
        }
        page.child(
            table_frame(theme)
                .child(mcp_header(theme, self.writable))
                .child(rows),
        )
        .into_any_element()
    }

    fn mcp_form(&self, theme: &Theme, weak: WeakEntity<Self>) -> AnyElement {
        let submit_target = weak.clone();
        let cancel_target = weak.clone();
        let title = match &self.mcp_editing {
            None => "新建 MCP 服务".to_string(),
            Some(mcp_id) => self
                .data
                .mcp_servers
                .iter()
                .find(|server| &server.mcp_id == mcp_id)
                .map(|server| format!("编辑：{}", server.name))
                .unwrap_or_else(|| "编辑 MCP 服务".to_string()),
        };
        let submit_label = if self.mcp_editing.is_some() {
            "保存"
        } else {
            "创建"
        };
        let caption = |text: &'static str| {
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(text)
        };

        let mut transport_chips = h_flex().flex_wrap().gap_1();
        for transport in dao_rs::MCP_TRANSPORTS {
            let selected = transport == self.mcp_transport;
            let target = weak.clone();
            let clicked = transport.to_string();
            transport_chips = transport_chips.child(
                div()
                    .id(SharedString::from(format!("mcp-transport-{transport}")))
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(if selected { theme.primary } else { theme.border })
                    .text_color(if selected {
                        theme.primary
                    } else {
                        theme.muted_foreground
                    })
                    .text_xs()
                    .cursor_pointer()
                    .child(transport)
                    .click(theme, move |_, _, app| {
                        let clicked = clicked.clone();
                        let _ = target.update(app, |this, cx| {
                            this.mcp_transport = clicked;
                            cx.notify();
                        });
                    }),
            );
        }

        v_flex()
            .gap_3()
            .p_4()
            .rounded_lg()
            .border_1()
            .border_color(theme.border)
            .bg(theme.muted)
            .child(div().text_sm().child(title))
            .child(
                v_flex()
                    .gap_1()
                    .child(caption("名称（必填，200 字内）"))
                    .child(Input::new(&self.llm_form_inputs.mcp_name).cleanable(true)),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(caption("Transport"))
                    .child(transport_chips),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(caption("Target（stdio 是命令行，sse / http 是 URL）"))
                    .child(Input::new(&self.llm_form_inputs.mcp_target).cleanable(true)),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(caption("描述（1024 字内，可留空）"))
                    .child(Input::new(&self.llm_form_inputs.mcp_description).cleanable(true)),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        action_button(theme, submit_label, false)
                            .id("submit-mcp")
                            .click(theme, move |_, _, app| {
                                let _ = submit_target.update(app, |this, cx| {
                                    this.submit_mcp(cx);
                                    cx.notify();
                                });
                            }),
                    )
                    .child(
                        action_button(theme, "取消", false)
                            .id("cancel-mcp")
                            .click(theme, move |_, _, app| {
                                let _ = cancel_target.update(app, |this, cx| {
                                    this.mcp_form_open = false;
                                    this.mcp_editing = None;
                                    this.mcp_write_error = None;
                                    cx.notify();
                                });
                            }),
                    ),
            )
            .into_any_element()
    }

    /// The agent editor: name, icon, description, system prompt, then the two
    /// selections.
    ///
    /// One form for both modes, like the note form. `agent_editing` decides which
    /// method it calls, because the seven fields are the whole difference between
    /// "add" and "fix".
    fn agent_form(&self, theme: &Theme, weak: WeakEntity<Self>) -> AnyElement {
        let submit_target = weak.clone();
        let cancel_target = weak.clone();
        let title = match &self.agent_editing {
            None => "新建智能体".to_string(),
            Some(agent_id) => self
                .data
                .agents
                .iter()
                .find(|agent| &agent.agent_id == agent_id)
                .map(|agent| format!("编辑：{}", agent.name))
                .unwrap_or_else(|| "编辑智能体".to_string()),
        };
        let submit_label = if self.agent_editing.is_some() {
            "保存"
        } else {
            "创建"
        };
        let caption = |text: &'static str| {
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(text)
        };

        // The tool chips. While 全部工具 is on every chip reads as selected, and
        // clicking one switches the form to an explicit list that keeps the rest —
        // the source's `toggleTool`, so unchecking one tool never means "no tools".
        let mut tool_chips = h_flex().flex_wrap().gap_1();
        {
            let target = weak.clone();
            tool_chips = tool_chips.child(
                div()
                    .id("agent-chip-all-tools")
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(if self.agent_all_tools {
                        theme.primary
                    } else {
                        theme.border
                    })
                    .text_color(if self.agent_all_tools {
                        theme.primary
                    } else {
                        theme.muted_foreground
                    })
                    .text_xs()
                    .cursor_pointer()
                    .child("全部工具")
                    .click(theme, move |_, _, app| {
                        let _ = target.update(app, |this, cx| {
                            this.agent_all_tools = true;
                            this.agent_tools.clear();
                            cx.notify();
                        });
                    }),
            );
        }
        let all_tool_names: Vec<String> = dao_rs::TOOLS
            .iter()
            .map(|tool| tool.name.to_string())
            .collect();
        for tool in dao_rs::TOOLS.iter() {
            let name = tool.name.to_string();
            let selected = self.agent_all_tools || self.agent_tools.iter().any(|item| *item == name);
            let target = weak.clone();
            let clicked = name.clone();
            // One copy per chip: the handler is `'static` and moves what it captures,
            // so sharing one vector would leave the second chip without.
            let every = all_tool_names.clone();
            tool_chips = tool_chips.child(
                div()
                    .id(SharedString::from(format!("agent-tool-{name}")))
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(if selected { theme.primary } else { theme.border })
                    .text_color(if selected {
                        theme.primary
                    } else {
                        theme.muted_foreground
                    })
                    .text_xs()
                    .cursor_pointer()
                    .child(name)
                    .click(theme, move |_, _, app| {
                        let clicked = clicked.clone();
                        let every = every.clone();
                        let _ = target.update(app, |this, cx| {
                            if this.agent_all_tools {
                                // Everything except the one just unchecked.
                                this.agent_all_tools = false;
                                this.agent_tools = every
                                    .into_iter()
                                    .filter(|item| *item != clicked)
                                    .collect();
                            } else if let Some(index) =
                                this.agent_tools.iter().position(|item| *item == clicked)
                            {
                                this.agent_tools.remove(index);
                            } else {
                                this.agent_tools.push(clicked);
                            }
                            cx.notify();
                        });
                    }),
            );
        }

        // Skills: the three the runtime knows, then any stored name it does not —
        // dropping those silently would make saving an edit lose configuration the
        // operator never saw (`AgentManager.jsx` keeps the same rows visible).
        let mut skill_chips = h_flex().flex_wrap().gap_1();
        let mut skill_names: Vec<(String, &'static str)> = BUILTIN_SKILLS
            .iter()
            .map(|(name, label)| (name.to_string(), *label))
            .collect();
        for name in &self.agent_skills {
            if !skill_names.iter().any(|(known, _)| known == name) {
                skill_names.push((name.clone(), "非内置"));
            }
        }
        for (name, label) in skill_names {
            let selected = self.agent_skills.iter().any(|item| *item == name);
            let target = weak.clone();
            let clicked = name.clone();
            skill_chips = skill_chips.child(
                div()
                    .id(SharedString::from(format!("agent-skill-{name}")))
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(if selected { theme.primary } else { theme.border })
                    .text_color(if selected {
                        theme.primary
                    } else {
                        theme.muted_foreground
                    })
                    .text_xs()
                    .cursor_pointer()
                    .child(format!("{label}（{name}）"))
                    .click(theme, move |_, _, app| {
                        let clicked = clicked.clone();
                        let _ = target.update(app, |this, cx| {
                            if let Some(index) =
                                this.agent_skills.iter().position(|item| *item == clicked)
                            {
                                this.agent_skills.remove(index);
                            } else {
                                this.agent_skills.push(clicked);
                            }
                            cx.notify();
                        });
                    }),
            );
        }

        // MCP: the column is a copy of each tick, not a foreign key, so the list has
        // two halves. The marketplace rows come first; a row the column holds but the
        // marketplace no longer has stays selectable and is marked 缺失 — dropping it
        // on the next save would silently change a preset nobody edited.
        let mut mcp_chips = h_flex().flex_wrap().gap_1();
        if self.data.mcp_servers.is_empty() && self.agent_mcp_legacy.is_empty() {
            mcp_chips = mcp_chips.child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child("集市里还没有 MCP 服务"),
            );
        }
        for server in &self.data.mcp_servers {
            let id = server.mcp_id.clone();
            let selected = self.agent_mcp_selection.iter().any(|item| *item == id);
            let target = weak.clone();
            let clicked = id.clone();
            mcp_chips = mcp_chips.child(
                div()
                    .id(SharedString::from(format!("agent-mcp-{id}")))
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(if selected { theme.primary } else { theme.border })
                    .text_color(if selected {
                        theme.primary
                    } else {
                        theme.muted_foreground
                    })
                    .text_xs()
                    .cursor_pointer()
                    .child(server.name.clone())
                    .click(theme, move |_, _, app| {
                        let clicked = clicked.clone();
                        let _ = target.update(app, |this, cx| {
                            toggle_selection_id(&mut this.agent_mcp_selection, clicked);
                            cx.notify();
                        });
                    }),
            );
        }
        for entry in &self.agent_mcp_legacy {
            let id = dao_rs::legacy_mcp_id(&entry.name);
            let selected = self.agent_mcp_selection.iter().any(|item| *item == id);
            let label = format!("{}（缺失）", entry.name);
            let target = weak.clone();
            let clicked = id.clone();
            mcp_chips = mcp_chips.child(
                div()
                    .id(SharedString::from(format!("agent-mcp-{id}")))
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(if selected { theme.primary } else { theme.danger })
                    .text_color(if selected {
                        theme.primary
                    } else {
                        theme.red
                    })
                    .text_xs()
                    .cursor_pointer()
                    .child(label)
                    .click(theme, move |_, _, app| {
                        let clicked = clicked.clone();
                        let _ = target.update(app, |this, cx| {
                            toggle_selection_id(&mut this.agent_mcp_selection, clicked);
                            cx.notify();
                        });
                    }),
            );
        }

        v_flex()
            .gap_3()
            .p_4()
            .rounded_lg()
            .border_1()
            .border_color(theme.border)
            .bg(theme.muted)
            .child(div().text_sm().child(title))
            .child(
                h_flex()
                    .gap_3()
                    .items_end()
                    .child(
                        v_flex()
                            .gap_1()
                            .flex_1()
                            .child(caption("名称（必填，120 字内）"))
                            .child(Input::new(&self.agent_name_input).cleanable(true)),
                    )
                    .child(
                        v_flex()
                            .gap_1()
                            .w(px(220.))
                            .child(caption("图标（小写字母/数字/_/-，可留空）"))
                            .child(Input::new(&self.agent_icon_input).cleanable(true)),
                    ),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(caption("描述（2000 字内，可留空）"))
                    .child(Input::new(&self.agent_description_input).cleanable(true)),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(caption("系统提示词"))
                    .child(Textarea::new(&self.agent_prompt_input).h(px(110.))),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(caption("允许的工具（关掉「全部工具」后只留勾选的那些）"))
                    .child(tool_chips),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(caption("技能（只有内置的三个会进入提示词）"))
                    .child(skill_chips),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(caption(
                        "MCP 服务（选中即写入快照；「缺失」是集市里已删除、这条仍存着的副本）",
                    ))
                    .child(mcp_chips),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        action_button(theme, submit_label, false)
                            .id("submit-agent")
                            .click(theme, move |_, _, app| {
                                let _ = submit_target.update(app, |this, cx| {
                                    this.submit_agent(cx);
                                    cx.notify();
                                });
                            }),
                    )
                    .child(
                        action_button(theme, "取消", false)
                            .id("cancel-agent")
                            .click(theme, move |_, _, app| {
                                let _ = cancel_target.update(app, |this, cx| {
                                    this.agent_form_open = false;
                                    this.agent_editing = None;
                                    this.agent_write_error = None;
                                    cx.notify();
                                });
                            }),
                    ),
            )
            .into_any_element()
    }

    /// Open the editor on an empty draft: every tool on, no skills, no MCP.
    fn open_agent_create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.agent_form_open = true;
        self.agent_editing = None;
        self.agent_write_error = None;
        self.confirm_agent_delete = None;
        self.agent_all_tools = true;
        self.agent_tools.clear();
        self.agent_skills.clear();
        self.agent_mcp_selection.clear();
        self.agent_mcp_legacy.clear();
        self.agent_name_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.agent_icon_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.agent_description_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.agent_prompt_input
            .update(cx, |state, cx| state.set_value("", window, cx));
    }

    /// Open the same form on a stored agent. The loaded list is the source, as on the
    /// memories page: a fresh read could disagree with the row the click came from.
    fn open_agent_editor(
        &mut self,
        agent_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let agent = self
            .data
            .agents
            .iter()
            .find(|agent| agent.agent_id == agent_id)
            .cloned();
        let Some(agent) = agent else {
            self.agent_write_error = Some("Agent not found.".to_string());
            return;
        };
        self.agent_form_open = true;
        self.agent_editing = Some(agent.agent_id.clone());
        self.agent_write_error = None;
        self.confirm_agent_delete = None;
        self.agent_all_tools = agent.tool_names.is_none();
        self.agent_tools = agent.tool_names.clone().unwrap_or_default();
        self.agent_skills = agent.skill_names.clone();
        let selection = dao_rs::split_mcp_servers(&agent.mcp_servers, &self.data.mcp_servers);
        self.agent_mcp_selection = selection.selection;
        self.agent_mcp_legacy = selection.legacy;
        self.agent_name_input
            .update(cx, |state, cx| state.set_value(agent.name.clone(), window, cx));
        self.agent_icon_input
            .update(cx, |state, cx| state.set_value(agent.icon.clone(), window, cx));
        self.agent_description_input.update(cx, |state, cx| {
            state.set_value(agent.description.clone(), window, cx)
        });
        self.agent_prompt_input.update(cx, |state, cx| {
            state.set_value(agent.system_prompt.clone(), window, cx)
        });
    }

    /// Save the form: create when it opened empty, patch when it opened on an agent.
    ///
    /// Every field is sent, because the form shows all of them: there is a difference
    /// between "I changed this" and "I did not look", and this form always looked. The
    /// MCP column is rewritten from the ticks, orphans included, which is the one place
    /// the window and `AgentManager.jsx` agree byte for byte (ADR-039).
    fn submit_agent(&mut self, cx: &mut Context<Self>) {
        self.agent_write_error = None;
        if !self.writable {
            self.agent_write_error = Some("只读模式，无法写入。".to_string());
            return;
        }
        // `form.name.trim()` in `AgentManager.jsx`: the dialog sends the name without
        // its surrounding spaces, and the other three fields raw. Matching that keeps
        // the two front ends from storing differently-spelled copies of one name.
        let name = self.agent_name_input.read(cx).value().trim().to_string();
        let icon = self.agent_icon_input.read(cx).value().to_string();
        let description = self.agent_description_input.read(cx).value().to_string();
        let system_prompt = self.agent_prompt_input.read(cx).value().to_string();
        // The source refuses an empty name in the browser before it posts
        // (`agentNameRequired`), and the route would answer 422 anyway — the same
        // check here saves a round trip and says the same thing.
        if name.is_empty() {
            self.agent_write_error = Some("名称不能为空。".to_string());
            return;
        }
        let all_tools = self.agent_all_tools;
        let tools = self.agent_tools.clone();
        let skills = self.agent_skills.clone();
        // Each tick becomes a copy of the marketplace row, as `resolveMcpServers` builds
        // it: the id, the name and the endpoint are frozen at save time, so the preset
        // keeps working after the row is renamed or removed. Rebuilding it on every save
        // is also what normalises a column somebody edited by hand.
        let mcp_servers = dao_rs::resolve_mcp_servers(
            &self.agent_mcp_selection,
            &self.data.mcp_servers,
            &self.agent_mcp_legacy,
        );
        let editing = self.agent_editing.clone();

        let written = self.store.as_ref().map(|store| match &editing {
            None => store.create_agent(dao_rs::AgentInput {
                name,
                icon,
                description,
                system_prompt,
                tool_names: if all_tools { None } else { Some(tools) },
                skill_names: skills,
                mcp_servers,
            }),
            Some(agent_id) => store.update_agent(
                agent_id,
                dao_rs::AgentPatch {
                    name: Some(name),
                    icon: Some(icon),
                    description: Some(description),
                    system_prompt: Some(system_prompt),
                    // `Null` is "every registered tool", which is why the empty
                    // allow list cannot stand in for it.
                    tool_names: if all_tools {
                        dao_rs::Patch::Null
                    } else {
                        dao_rs::Patch::Value(tools)
                    },
                    skill_names: dao_rs::Patch::Value(skills),
                    mcp_servers: dao_rs::Patch::Value(mcp_servers),
                },
            ),
        });
        match written {
            None => {}
            Some(Err(error)) => self.agent_write_error = Some(error.detail()),
            Some(Ok(_)) => {
                self.agent_form_open = false;
                self.agent_editing = None;
                if let Err(error) = self.reload_agents() {
                    self.agent_write_error = Some(error);
                }
            }
        }
    }

    /// Delete on the second click. Arming another row re-arms that row instead of
    /// deleting the first one by accident — the rule the other three pages use.
    fn click_delete_agent(&mut self, agent_id: String) {
        self.agent_write_error = None;
        if self.confirm_agent_delete.as_deref() != Some(agent_id.as_str()) {
            self.confirm_agent_delete = Some(agent_id);
            return;
        }
        let result = self
            .store
            .as_ref()
            .map(|store| store.delete_agent(&agent_id));
        self.confirm_agent_delete = None;
        match result {
            None => {}
            Some(Err(error)) => self.agent_write_error = Some(error.detail()),
            Some(Ok(())) => {
                if self.agent_editing.as_deref() == Some(agent_id.as_str()) {
                    self.agent_form_open = false;
                    self.agent_editing = None;
                }
                if let Err(error) = self.reload_agents() {
                    self.agent_write_error = Some(error);
                }
            }
        }
    }

    /// Re-read the presets after a write. Scoped like `reload_memories`: a failed
    /// skills read must not turn a saved agent into an error message.
    fn reload_agents(&mut self) -> Result<(), String> {
        let Some(store) = &self.store else {
            return Ok(());
        };
        self.data.agents = store
            .list_agents()
            .map_err(|error| format!("读取智能体失败：{error}"))?;
        Ok(())
    }

    /// Re-read both LLM tables together: a provider edit changes `provider_name` and
    /// `protocol` on every model row, and those two are joined at read time.
    fn reload_llm(&mut self) -> Result<(), String> {
        let Some(store) = &self.store else {
            return Ok(());
        };
        self.data.providers = store
            .list_providers()
            .map_err(|error| format!("读取提供商失败：{error}"))?;
        self.data.models = store
            .list_models()
            .map_err(|error| format!("读取模型失败：{error}"))?;
        Ok(())
    }

    fn reload_mcp(&mut self) -> Result<(), String> {
        let Some(store) = &self.store else {
            return Ok(());
        };
        self.data.mcp_servers = store
            .list_mcp_servers()
            .map_err(|error| format!("读取 MCP 服务失败：{error}"))?;
        Ok(())
    }

    fn open_provider_create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.provider_form_open = true;
        self.provider_editing = None;
        self.provider_write_error = None;
        self.confirm_provider_delete = None;
        self.provider_protocol = "openai".to_string();
        self.provider_clear_key = false;
        self.provider_key_length = None;
        for input in [
            &self.llm_form_inputs.provider_name,
            &self.llm_form_inputs.provider_base_url,
            &self.llm_form_inputs.provider_key,
            &self.llm_form_inputs.provider_rpm,
        ] {
            input.update(cx, |state, cx| state.set_value("", window, cx));
        }
    }

    /// Open the form on a stored endpoint. The key field starts **empty** and the
    /// page reports only its length: reading it back would put a credential on the
    /// screen, where a screenshot would capture it (ADR-037).
    fn open_provider_editor(
        &mut self,
        provider_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let provider = self
            .data
            .providers
            .iter()
            .find(|provider| provider.provider_id == provider_id)
            .cloned();
        let Some(provider) = provider else {
            self.provider_write_error = Some("Provider not found.".to_string());
            return;
        };
        self.provider_form_open = true;
        self.provider_editing = Some(provider.provider_id.clone());
        self.provider_write_error = None;
        self.confirm_provider_delete = None;
        self.provider_protocol = provider.protocol.clone();
        self.provider_clear_key = false;
        self.provider_key_length = self
            .store
            .as_ref()
            .and_then(|store| store.provider_api_key_length(&provider.provider_id).ok().flatten());
        self.llm_form_inputs.provider_name.update(cx, |state, cx| {
            state.set_value(provider.name.clone(), window, cx)
        });
        self.llm_form_inputs.provider_base_url.update(cx, |state, cx| {
            state.set_value(provider.base_url.clone(), window, cx)
        });
        self.llm_form_inputs.provider_key.update(cx, |state, cx| {
            state.set_value("", window, cx)
        });
        // `providerToForm` prints `""` for a zero budget, so the field shows empty
        // rather than a misleading "0".
        self.llm_form_inputs.provider_rpm.update(cx, |state, cx| {
            state.set_value(
                if provider.rpm_limit > 0 {
                    provider.rpm_limit.to_string()
                } else {
                    String::new()
                },
                window,
                cx,
            )
        });
    }

    fn submit_provider(&mut self, cx: &mut Context<Self>) {
        self.provider_write_error = None;
        if !self.writable {
            self.provider_write_error = Some("只读模式，无法写入。".to_string());
            return;
        }
        let name = self
            .llm_form_inputs
            .provider_name
            .read(cx)
            .value()
            .trim()
            .to_string();
        let base_url = self
            .llm_form_inputs
            .provider_base_url
            .read(cx)
            .value()
            .trim()
            .to_string();
        let key = self
            .llm_form_inputs
            .provider_key
            .read(cx)
            .value()
            .to_string();
        let rpm_text = self
            .llm_form_inputs
            .provider_rpm
            .read(cx)
            .value()
            .to_string();
        let protocol = self.provider_protocol.clone();
        if name.is_empty() {
            self.provider_write_error = Some("名称不能为空。".to_string());
            return;
        }
        // `providerBaseUrlRequired`: the source dialog refuses this before posting,
        // and the route would answer 400 with the same sentence.
        if protocol == "anthropic_compatible" && base_url.is_empty() {
            self.provider_write_error = Some("这个协议必须填 Base URL。".to_string());
            return;
        }
        // `Number(form.rpm_limit) || 0`: anything unparsable is 0, i.e. unlimited.
        // A negative or over-large number is left for the route to refuse.
        let rpm_limit = rpm_text.trim().parse::<i64>().unwrap_or(0);
        let editing = self.provider_editing.clone();
        let clear_key = self.provider_clear_key;

        let written = self.store.as_ref().map(|store| match &editing {
            None => store
                .create_provider(dao_rs::ProviderInput {
                    name,
                    protocol,
                    base_url,
                    api_key: key,
                    rpm_limit,
                })
                .map(|_| ()),
            Some(provider_id) => store
                .update_provider(
                    provider_id,
                    dao_rs::ProviderPatch {
                        name: Some(name),
                        protocol: dao_rs::Patch::Value(protocol),
                        base_url: dao_rs::Patch::Value(base_url),
                        // The form never shows the key, so an empty field means "keep
                        // it"; only the clear chip sends an empty string.
                        api_key: if clear_key {
                            Some(String::new())
                        } else if key.is_empty() {
                            None
                        } else {
                            Some(key)
                        },
                        rpm_limit: dao_rs::Patch::Value(rpm_limit),
                    },
                )
                .map(|_| ()),
        });
        match written {
            None => {}
            Some(Err(error)) => self.provider_write_error = Some(error.detail()),
            Some(Ok(())) => {
                self.provider_form_open = false;
                self.provider_editing = None;
                self.provider_clear_key = false;
                if let Err(error) = self.reload_llm() {
                    self.provider_write_error = Some(error);
                }
            }
        }
    }

    /// Two clicks, and arming another row re-arms that row — the rule every other
    /// page uses. A provider with models is refused by the store with a 409.
    fn click_delete_provider(&mut self, provider_id: String) {
        self.provider_write_error = None;
        if self.confirm_provider_delete.as_deref() != Some(provider_id.as_str()) {
            self.confirm_provider_delete = Some(provider_id);
            return;
        }
        let result = self
            .store
            .as_ref()
            .map(|store| store.delete_provider(&provider_id));
        self.confirm_provider_delete = None;
        match result {
            None => {}
            Some(Err(error)) => self.provider_write_error = Some(error.detail()),
            Some(Ok(())) => {
                if self.provider_editing.as_deref() == Some(provider_id.as_str()) {
                    self.provider_form_open = false;
                    self.provider_editing = None;
                }
                if let Err(error) = self.reload_llm() {
                    self.provider_write_error = Some(error);
                }
            }
        }
    }

    fn open_model_create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.model_form_open = true;
        self.model_editing = None;
        self.model_write_error = None;
        self.confirm_model_delete = None;
        self.model_provider_choice = self
            .data
            .providers
            .first()
            .map(|provider| provider.provider_id.clone());
        self.model_tools = true;
        self.model_image = false;
        self.model_thinking = false;
        for input in [
            &self.llm_form_inputs.model_name,
            &self.llm_form_inputs.model_input_tokens,
            &self.llm_form_inputs.model_output_tokens,
        ] {
            input.update(cx, |state, cx| state.set_value("", window, cx));
        }
    }

    fn open_model_editor(
        &mut self,
        model_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let model = self
            .data
            .models
            .iter()
            .find(|model| model.model_id == model_id)
            .cloned();
        let Some(model) = model else {
            self.model_write_error = Some("Model not found.".to_string());
            return;
        };
        self.model_form_open = true;
        self.model_editing = Some(model.model_id.clone());
        self.model_write_error = None;
        self.confirm_model_delete = None;
        // A stored model whose provider is gone keeps its id here; the save then
        // reports the same 400 the route does, which is better than silently
        // re-pointing the row at whichever endpoint happens to be first.
        self.model_provider_choice = Some(model.provider_id.clone());
        self.model_tools = model.supports_tool_calls;
        self.model_image = model.supports_image_input;
        self.model_thinking = model.thinking_mode;
        self.llm_form_inputs.model_name.update(cx, |state, cx| {
            state.set_value(model.name.clone(), window, cx)
        });
        self.llm_form_inputs.model_input_tokens.update(cx, |state, cx| {
            state.set_value(
                if model.max_input_tokens > 0 {
                    model.max_input_tokens.to_string()
                } else {
                    String::new()
                },
                window,
                cx,
            )
        });
        self.llm_form_inputs
            .model_output_tokens
            .update(cx, |state, cx| {
                state.set_value(
                    if model.max_output_tokens > 0 {
                        model.max_output_tokens.to_string()
                    } else {
                        String::new()
                    },
                    window,
                    cx,
                )
            });
    }

    fn submit_model(&mut self, cx: &mut Context<Self>) {
        self.model_write_error = None;
        if !self.writable {
            self.model_write_error = Some("只读模式，无法写入。".to_string());
            return;
        }
        let name = self
            .llm_form_inputs
            .model_name
            .read(cx)
            .value()
            .trim()
            .to_string();
        if name.is_empty() {
            self.model_write_error = Some("名称不能为空。".to_string());
            return;
        }
        let Some(provider_id) = self.model_provider_choice.clone() else {
            self.model_write_error = Some("先选择一个提供商。".to_string());
            return;
        };
        let input_tokens = self
            .llm_form_inputs
            .model_input_tokens
            .read(cx)
            .value()
            .trim()
            .parse::<i64>()
            .unwrap_or(0);
        let output_tokens = self
            .llm_form_inputs
            .model_output_tokens
            .read(cx)
            .value()
            .trim()
            .parse::<i64>()
            .unwrap_or(0);
        let tools = self.model_tools;
        let images = self.model_image;
        let thinking = self.model_thinking;
        let editing = self.model_editing.clone();

        let written = self.store.as_ref().map(|store| match &editing {
            None => store
                .create_model(dao_rs::ModelInput {
                    name,
                    provider_id,
                    supports_tool_calls: tools,
                    supports_image_input: images,
                    thinking_mode: thinking,
                    max_input_tokens: input_tokens,
                    max_output_tokens: output_tokens,
                })
                .map(|_| ()),
            Some(model_id) => store
                .update_model(
                    model_id,
                    dao_rs::ModelPatch {
                        name: Some(name),
                        provider_id: Some(provider_id),
                        supports_tool_calls: Some(tools),
                        supports_image_input: Some(images),
                        thinking_mode: Some(thinking),
                        max_input_tokens: Some(input_tokens),
                        max_output_tokens: Some(output_tokens),
                    },
                )
                .map(|_| ()),
        });
        match written {
            None => {}
            Some(Err(error)) => self.model_write_error = Some(error.detail()),
            Some(Ok(())) => {
                self.model_form_open = false;
                self.model_editing = None;
                if let Err(error) = self.reload_llm() {
                    self.model_write_error = Some(error);
                }
            }
        }
    }

    fn click_delete_model(&mut self, model_id: String) {
        self.model_write_error = None;
        if self.confirm_model_delete.as_deref() != Some(model_id.as_str()) {
            self.confirm_model_delete = Some(model_id);
            return;
        }
        let result = self
            .store
            .as_ref()
            .map(|store| store.delete_model(&model_id));
        self.confirm_model_delete = None;
        match result {
            None => {}
            Some(Err(error)) => self.model_write_error = Some(error.detail()),
            Some(Ok(())) => {
                if self.model_editing.as_deref() == Some(model_id.as_str()) {
                    self.model_form_open = false;
                    self.model_editing = None;
                }
                if let Err(error) = self.reload_llm() {
                    self.model_write_error = Some(error);
                }
            }
        }
    }

    fn open_mcp_create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.mcp_form_open = true;
        self.mcp_editing = None;
        self.mcp_write_error = None;
        self.confirm_mcp_delete = None;
        self.mcp_transport = "stdio".to_string();
        for input in [
            &self.llm_form_inputs.mcp_name,
            &self.llm_form_inputs.mcp_description,
            &self.llm_form_inputs.mcp_target,
        ] {
            input.update(cx, |state, cx| state.set_value("", window, cx));
        }
    }

    fn open_mcp_editor(&mut self, mcp_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let server = self
            .data
            .mcp_servers
            .iter()
            .find(|server| server.mcp_id == mcp_id)
            .cloned();
        let Some(server) = server else {
            self.mcp_write_error = Some("MCP server not found.".to_string());
            return;
        };
        self.mcp_form_open = true;
        self.mcp_editing = Some(server.mcp_id.clone());
        self.mcp_write_error = None;
        self.confirm_mcp_delete = None;
        self.mcp_transport = server.transport.clone();
        self.llm_form_inputs.mcp_name.update(cx, |state, cx| {
            state.set_value(server.name.clone(), window, cx)
        });
        self.llm_form_inputs
            .mcp_description
            .update(cx, |state, cx| {
                state.set_value(server.description.clone(), window, cx)
            });
        self.llm_form_inputs.mcp_target.update(cx, |state, cx| {
            state.set_value(server.target.clone(), window, cx)
        });
    }

    fn submit_mcp(&mut self, cx: &mut Context<Self>) {
        self.mcp_write_error = None;
        if !self.writable {
            self.mcp_write_error = Some("只读模式，无法写入。".to_string());
            return;
        }
        // `McpServerManager.jsx` refuses a blank name before posting; the create
        // route has `min_length=1` too (the update route does not, but the form is
        // the same one, so an edit cannot clear it either).
        let name = self
            .llm_form_inputs
            .mcp_name
            .read(cx)
            .value()
            .trim()
            .to_string();
        if name.is_empty() {
            self.mcp_write_error = Some("名称不能为空。".to_string());
            return;
        }
        let description = self
            .llm_form_inputs
            .mcp_description
            .read(cx)
            .value()
            .to_string();
        let target = self
            .llm_form_inputs
            .mcp_target
            .read(cx)
            .value()
            .to_string();
        let transport = self.mcp_transport.clone();
        let editing = self.mcp_editing.clone();

        let written = self.store.as_ref().map(|store| match &editing {
            None => store
                .create_mcp_server(dao_rs::McpServerInput {
                    name,
                    description,
                    transport,
                    target,
                })
                .map(|_| ()),
            Some(mcp_id) => store
                .update_mcp_server(
                    mcp_id,
                    dao_rs::McpServerPatch {
                        name: Some(name),
                        description: Some(description),
                        transport: Some(transport),
                        target: Some(target),
                    },
                )
                .map(|_| ()),
        });
        match written {
            None => {}
            Some(Err(error)) => self.mcp_write_error = Some(error.detail()),
            Some(Ok(())) => {
                self.mcp_form_open = false;
                self.mcp_editing = None;
                if let Err(error) = self.reload_mcp() {
                    self.mcp_write_error = Some(error);
                }
            }
        }
    }

    fn click_delete_mcp(&mut self, mcp_id: String) {
        self.mcp_write_error = None;
        if self.confirm_mcp_delete.as_deref() != Some(mcp_id.as_str()) {
            self.confirm_mcp_delete = Some(mcp_id);
            return;
        }
        let result = self
            .store
            .as_ref()
            .map(|store| store.delete_mcp_server(&mcp_id));
        self.confirm_mcp_delete = None;
        match result {
            None => {}
            Some(Err(error)) => self.mcp_write_error = Some(error.detail()),
            Some(Ok(())) => {
                if self.mcp_editing.as_deref() == Some(mcp_id.as_str()) {
                    self.mcp_form_open = false;
                    self.mcp_editing = None;
                }
                if let Err(error) = self.reload_mcp() {
                    self.mcp_write_error = Some(error);
                }
            }
        }
    }

    fn settings_table(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let data = &self.data;
        let body = match self.page {
            // The source makes the workspace row the entry point to its console
            // (`WorkspaceManager.jsx` → `onOpenTasks`), so this row clicks through
            // instead of only reporting numbers.
            Page::Workspaces => {
                // 与智能体页同一条线：搜索只决定画哪些行，计数栏报的是同一个列表。
                // 空态同样分两支，源的两句文案各归其位。
                let keyword = self.workspace_search.read(cx).value();
                let matched: Vec<&Workspace> = data
                    .workspaces
                    .iter()
                    .filter(|workspace| workspace_matches(&keyword, workspace))
                    .collect();
                let total = data.workspaces.len();

                let mut rows = v_flex();
                if total == 0 {
                    rows = rows.child(empty_note(theme, "暂无工作空间配置"));
                } else if matched.is_empty() {
                    rows = rows.child(empty_note(theme, "没有匹配结果"));
                }
                for workspace in &matched {
                    let workspace_id = workspace.workspace_id.clone();
                    let target = weak.clone();
                    rows = rows.child(
                        table_row(
                            theme,
                            vec![
                                workspace.name.clone(),
                                workspace.root_path.clone(),
                                workspace.session_count.to_string(),
                            ],
                        )
                        .id(SharedString::from(format!("workspace-{workspace_id}")))
                        .cursor_pointer()
                        .click(theme, move |_, _, app| {
                            let workspace_id = workspace_id.clone();
                            let _ = target.update(app, |this, cx| {
                                this.open_workspace(workspace_id);
                                cx.notify();
                            });
                        }),
                    );
                }
                v_flex()
                    .gap_4()
                    .child(manager_search_bar(
                        theme,
                        &self.workspace_search,
                        matched.len(),
                        total,
                    ))
                    .child(
                        table_frame(theme)
                            .child(table_header(theme, &["名称", "根目录", "会话数"]))
                            .child(rows),
                    )
                    .into_any_element()
            }
            // The dispatcher sends only these four pages here, so anything else is a
            // dispatch mistake. Failing loudly beats rendering a blank table that
            // looks like "no rows".
            _ => unreachable!("settings_table does not serve this page"),
        };
        // A long list can outgrow the window; scrolling the table as one unit keeps
        // the header attached to the rows instead of letting it float away.
        v_flex()
            .id("settings-scroll")
            .flex_1()
            .gap_0()
            .overflow_y_scroll()
            .child(body)
            .into_any_element()
    }
}

/// The rounded border around a table. Split out so a page can put clickable rows
/// between the same header and frame (`Page::Workspaces`).
fn table_frame(theme: &Theme) -> Div {
    v_flex()
        .flex_shrink_0()
        .rounded_lg()
        .border_1()
        .border_color(theme.border)
}

fn table_header(theme: &Theme, headers: &[&'static str]) -> AnyElement {
    let mut head = h_flex()
        .flex_shrink_0()
        .px_4()
        .py_2()
        .border_b_1()
        .border_color(theme.border);
    for (index, header) in headers.iter().enumerate() {
        let cell = div()
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(*header);
        let cell = if index == 0 { cell.w(px(200.)) } else { cell.flex_1() };
        head = head.child(cell);
    }
    head.into_any_element()
}

fn table_row(theme: &Theme, cells: Vec<String>) -> Div {
    let mut line = h_flex()
        .px_4()
        .py_2()
        .border_b_1()
        .border_color(theme.border);
    for (index, cell) in cells.into_iter().enumerate() {
        let element = div()
            .text_sm()
            .whitespace_nowrap()
            .text_ellipsis()
            .pr_4()
            .child(cell);
        let element = if index == 0 { element.w(px(200.)) } else { element.flex_1() };
        line = line.child(element);
    }
    line
}

/// `CATEGORY_ORDER` and `CATEGORY_LABEL_KEYS` from
/// `components/admin/toolMeta.js`, then any category the catalog grew without
/// telling this list — shown by its raw name, which is what the admin does too.
fn tool_categories() -> Vec<(&'static str, &'static str)> {
    const KNOWN: [(&str, &str); 8] = [
        ("file", "文件读写"),
        ("network", "网络访问"),
        ("shell", "命令与进程"),
        ("computer", "桌面操作"),
        ("compute", "计算与代码"),
        ("interaction", "用户交互"),
        ("task", "任务管理"),
        ("other", "其他"),
    ];
    let mut out = KNOWN.to_vec();
    for tool in &dao_rs::TOOLS {
        if out.iter().any(|(category, _)| *category == tool.category) {
            continue;
        }
        out.push((tool.category, tool.category));
    }
    out
}

/// Column widths shared by the tool header and its rows, so the two cannot drift
/// apart: the name column carries a second line of description, hence its width.
const TOOL_NAME_WIDTH: f32 = 420.;
const TOOL_PERMISSION_WIDTH: f32 = 200.;
const TOOL_PARAMS_WIDTH: f32 = 80.;

fn tool_header(theme: &Theme) -> AnyElement {
    let mut head = h_flex()
        .flex_shrink_0()
        .px_4()
        .py_2()
        .border_b_1()
        .border_color(theme.border);
    for (label, width) in [
        ("工具", TOOL_NAME_WIDTH),
        ("权限门禁", TOOL_PERMISSION_WIDTH),
        ("参数数", TOOL_PARAMS_WIDTH),
    ] {
        head = head.child(
            div()
                .w(px(width))
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(label),
        );
    }
    head.child(
        div()
            .flex_1()
            .text_xs()
            .text_color(theme.muted_foreground)
            .child("使用智能体"),
    )
    .into_any_element()
}

/// One tool: name over its truncated description, the gate, the arity, and who
/// may call it.
///
/// 整行可点：源的每行末尾有一个「详情」按钮，本端的表格（会话、记忆、定时运行）
/// 一律点行，多开一列按钮只为重复这件事。展开的那一行带底色，理由见 ADR-048。
fn tool_row(
    theme: &Theme,
    tool: &ToolSpec,
    agents: &[&str],
    show_english: bool,
    open: bool,
    weak: WeakEntity<Shell>,
) -> AnyElement {
    let name = tool.name;
    // 展开态不再靠整行底色：那一档灰和悬停底色是同一个 `secondary_hover`，两个都
    // 要就没有一个看得清。开着的那一行写名字加粗，证据是紧贴在下面的详情块——它本身
    // 有底色，行与块连在一起就说明这块是从哪一行开的（ADR-050）。
    let mut name_cell = div().text_sm().child(tool.name);
    if open {
        name_cell = name_cell.font_weight(FontWeight::MEDIUM);
    }
    h_flex()
        .id(SharedString::from(format!("tool-{}", tool.name)))
        .px_4()
        .py_2()
        .border_b_1()
        .border_color(theme.border)
        .cursor_pointer()
    .child(
        v_flex()
            .w(px(TOOL_NAME_WIDTH))
            .gap_1()
            .child(name_cell)
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .pr_4()
                    // 源 `ToolRow`：语言开关关着时显示译名，开着时显示英文源，
                    // 没有译名的工具两种状态都显示英文——`shown_description`
                    // 就是这条规则，行里不再各写一遍。空串再退到「暂无描述」，
                    // 与源表达式末尾那半截 `|| translate("agentToolNoDescription")` 一致。
                    .child(shorten(shown_tool_description(tool, show_english), 140)),
            ),
    )
    .child(
        h_flex()
            .items_center()
            .w(px(TOOL_PERMISSION_WIDTH))
            .text_xs()
            // Only gates that ask for confirmation are marked: a column where every
            // row is highlighted highlights nothing. The mark is the same pill the
            // detail panel uses, so the amber reads as a fill instead of as 1.92:1
            // words — and 无需确认 stays plain grey text.
            .child(if tool.permission == "none" {
                div()
                    .text_color(theme.muted_foreground)
                    .child(permission_label(tool.permission))
                    .into_any_element()
            } else {
                status_badge(theme, permission_label(tool.permission), theme.warning)
                    .into_any_element()
            }),
    )
    .child(
        div()
            .w(px(TOOL_PARAMS_WIDTH))
            .text_sm()
            .child(tool.parameter_count().to_string()),
    )
    .child(
        div()
            .flex_1()
            .min_w(px(0.))
            .text_xs()
            .text_color(theme.muted_foreground)
            .whitespace_nowrap()
            .text_ellipsis()
            .pr_4()
            .child(if agents.is_empty() {
                "-".to_string()
            } else {
                agents.join(", ")
            }),
    )
    .click(theme, move |_, _, app| {
        let _ = weak.update(app, |this, cx| {
            // 再点一次收起：源里关掉对话框是同一个意思。
            this.tool_detail = if this.tool_detail.as_deref() == Some(name) {
                None
            } else {
                Some(name.to_string())
            };
            cx.notify();
        });
    })
    .into_any_element()
}

/// `PERMISSION_LABEL_KEYS` from `toolMeta.js`; `none` is the fallback, matching
/// the store's `PERMISSION_NONE` default.
fn permission_label(permission: &str) -> &'static str {
    match permission {
        "read" => "敏感读取需确认",
        "write" => "写入需确认",
        "exec" => "命令执行需确认",
        "computer" => "桌面操作需确认",
        "vault" => "携带保险柜密钥的请求需确认",
        _ => "无需确认",
    }
}

/// `SCOPE_LABEL_KEYS` from `toolMeta.js`, `zh-CN` values. An unknown scope prints
/// itself, the way `translate(SCOPE_LABEL_KEYS[scope] || scope)` does there.
fn scope_label(scope: &str) -> &str {
    match scope {
        "once" => "仅本次",
        "session" => "本任务",
        "always" => "永久",
        other => other,
    }
}

/// `scopeSummary`: the answers a confirmation dialog may offer, or `-` when the tool
/// never asks — an empty cell would read as "unknown", which is a different claim.
fn scope_summary(tool: &ToolSpec) -> String {
    if tool.scopes.is_empty() {
        return "-".to_string();
    }
    tool.scopes
        .iter()
        .map(|scope| scope_label(scope))
        .collect::<Vec<&str>>()
        .join(" / ")
}

/// `tool.has_preview ? translate("yes") : translate("no")`.
fn preview_label(has_preview: bool) -> &'static str {
    if has_preview { "是" } else { "否" }
}

/// A tool's description as both readers show it: `ToolSpec::shown_description`
/// picks the language, and the page's own fallback handles a tool with neither —
/// `ToolRow` and `ToolDescription` both end their expression with
/// `|| translate("agentToolNoDescription")`, so an empty string is never printed.
fn shown_tool_description(tool: &ToolSpec, show_english: bool) -> &'static str {
    let text = tool.shown_description(show_english);
    if text.is_empty() {
        "暂无描述"
    } else {
        text
    }
}

/// `ParamSchema`'s sentence for one argument. Every argument in the registry has
/// one (115/115), so this fallback is the rule rather than a row — kept because the
/// source's rule has it, and a hand-added tool may not.
fn param_description(param: &ToolParam) -> &str {
    if param.description.is_empty() {
        "暂无描述"
    } else {
        param.description
    }
}

/// Who may call this tool, by name: the same list the row's last column shows.
///
/// The source derives it from `tool.agent_ids` and falls back to the id when the
/// agent page has not loaded that row (`resolveAgentNames`). Here both sides come
/// from one read of the store, so an id without a row cannot happen — but the ids in
/// the catalog are a compile-time snapshot, and printing a since-deleted agent's id
/// as if it were one would be the stale answer, so the live rows win.
fn agent_names<'a>(tool: &ToolSpec, agents: &'a [Agent]) -> Vec<&'a str> {
    agents
        .iter()
        .filter(|agent| tool.enabled_by(agent))
        .map(|agent| agent.name.as_str())
        .collect()
}

/// One label/value line of the detail's metadata block.
fn detail_row(theme: &Theme, label: &'static str, value: AnyElement) -> AnyElement {
    h_flex()
        .gap_2()
        .items_start()
        .child(
            div()
                .w(px(160.))
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(label),
        )
        // 值这一栏是行不是块：块会把里面那枚徽标拉到整行宽（走查所见：门禁标签
        // 变成一条横贯面板的胶囊）。
        .child(h_flex().flex_1().min_w(px(0.)).child(value))
        .into_any_element()
}

/// The dialog's read-only half, expanded under the row it belongs to.
///
/// `ToolDetailDialog` 上半截是 `ToolMeta` + `ToolDescription` + 参数表，下半截是测试
/// 表单（`ParameterInput` + `buildArguments` + `POST /api/tools/{name}/test`）。下半
/// 截要能执行工具，本端没有运行时，所以这一轮只做上半截（ADR-048）。
fn tool_detail_block(
    theme: &Theme,
    tool: &ToolSpec,
    agents: &[Agent],
    show_english: bool,
    weak: WeakEntity<Shell>,
) -> AnyElement {
    let gate_color = if tool.permission == "none" {
        theme.muted_foreground
    } else {
        theme.warning
    };

    // 使用该工具的智能体：一枚小标签一个名字，没有就是一句解释——空着会让人以为是
    // 没查到，而这里查过了。
    let names = agent_names(tool, agents);
    let mut who = h_flex().flex_wrap().gap_1();
    if names.is_empty() {
        who = who.child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child("没有智能体启用该工具"),
        );
    } else {
        for name in names {
            who = who.child(
                div()
                    .px_1()
                    .rounded_sm()
                    .border_1()
                    .border_color(theme.border)
                    .text_xs()
                    .child(name.to_string()),
            );
        }
    }

    let meta = v_flex()
        .gap_1()
        .child(detail_row(
            theme,
            "权限门禁",
            status_badge(theme, permission_label(tool.permission), gate_color).into_any_element(),
        ))
        .child(detail_row(
            theme,
            "确认框可提供的答复",
            div()
                .text_sm()
                .child(scope_summary(tool))
                .into_any_element(),
        ))
        .child(detail_row(
            theme,
            "实现文件",
            div()
                .text_xs()
                .child(tool.source.to_string())
                .into_any_element(),
        ))
        .child(detail_row(
            theme,
            "确认前预演",
            div()
                .text_sm()
                .child(preview_label(tool.has_preview))
                .into_any_element(),
        ))
        .child(detail_row(
            theme,
            "使用该工具的智能体",
            who.into_any_element(),
        ));

    // 语言开关照源重复一次：窗口顶部那个在滚动后看不见，而详情里换语言时读的就是
    // 这一段。两个开关是同一个状态，源里的两个按钮也是这样（它那边还有一颗在参数
    // 标题旁，那颗只改描述语言、自己那一栏什么都不动，所以本端只画一颗）。
    let target = weak;
    let toggle = div()
        .id(SharedString::from(format!(
            "tool-detail-language-{}",
            tool.name
        )))
        .px_3()
        .py_1()
        .rounded_md()
        .border_1()
        .border_color(if show_english {
            theme.primary
        } else {
            theme.border
        })
        .text_color(if show_english {
            theme.primary
        } else {
            theme.muted_foreground
        })
        .text_sm()
        .cursor_pointer()
        .child(if show_english {
            "语言：English"
        } else {
            "语言：中文"
        })
        .click(theme, move |_, _, app| {
            let _ = target.update(app, |this, cx| {
                this.show_english = !this.show_english;
                cx.notify();
            });
        });

    let description = v_flex()
        .gap_1()
        .child(
            h_flex()
                .items_center()
                .justify_between()
                .child(div().text_sm().child("工具描述"))
                .child(toggle),
        )
        .child(
            div()
                .text_sm()
                .child(shown_tool_description(tool, show_english)),
        );

    let mut params = v_flex().gap_2().child(
        h_flex()
            .items_center()
            .gap_2()
            .child(div().text_sm().child("参数")),
    );
    if tool.params.is_empty() {
        // `ToolDetailBody` 的两支：声明了 schema 但没有可填的属性时把原文贴出来，
        // 连 schema 都没有时才说「没有参数」——后者是「不用填」，前者是「有声明但
        // 没有东西可填」，混成一句会让读者以为注册表里什么都没写。
        params = match tool.empty_schema_json {
            Some(json) => params.child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(json.to_string()),
            ),
            None => params.child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child("该工具没有参数。"),
            ),
        };
    } else {
        for param in tool.params {
            let mut head = h_flex()
                .items_center()
                .gap_2()
                .child(div().text_sm().child(param.name.to_string()))
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(param.ty.to_string()),
                );
            if param.required {
                head = head.child(status_badge(theme, "必填", theme.primary));
            }
            params = params.child(
                v_flex().gap_1().child(head).child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(param_description(param).to_string()),
                ),
            );
        }
    }

    v_flex()
        .gap_3()
        .px_4()
        .py_3()
        .border_b_1()
        .border_color(theme.border)
        .bg(theme.secondary_hover)
        .child(meta)
        .child(description)
        .child(params)
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child("测试输入不在桌面端：它要真的执行工具，而这里没有工具运行时。"),
        )
        .into_any_element()
}

/// The window the app opens with, and the frame the layout budget is checked
/// against. Named because two places compute with it: `main` opens the window, and
/// the `layout_budget` test asks whether a page's fixed columns still fit inside it.
const WINDOW_SIZE: (f32, f32) = (1280., 800.);

/// `SidebarCollapsible::None`, so the sidebar is always at its default 255 px
/// (`gpui-component/src/sidebar/mod.rs::DEFAULT_WIDTH`, private to that crate).
/// Test-only: the sidebar has no public width setter, so this is a number read out
/// of the component, not a knob the app turns.
#[cfg(test)]
const SIDEBAR_WIDTH: f32 = 255.;

/// `p_6` on the page body. Both sides, hence two of them in the budget.
const PAGE_PADDING: f32 = 24.;

/// 表格按这个宽度设计（= 默认窗口减侧栏与页面留白，见 `layout_budget`）。页面以它
/// 为宽度下限：窗口更窄时整页横向滚动，而不是把最右一列裁在窗口外（ADR-049）。
const CONTENT_MIN_WIDTH: f32 = 977.;

/// 窄窗的断点就是设计宽度本身（ADR-055）。1280 以下是「977 的表格 + 255 的侧栏 +
/// 两侧留白」算不平的区间——不是某张表超预算，而是三样加起来必然超。所以门槛取在
/// 1280 而不是某个更小的整数：只要窗口比它窄，页面就没有它被设计时的宽度。
const NARROW_BELOW: f32 = WINDOW_SIZE.0;

/// 窄窗下页面的留白。24 是宽窗的呼吸感，窄窗下省下来的是实打实的内容宽度。
const NARROW_PAGE_PADDING: f32 = 16.;

/// 窗口能缩到的最小宽度：再窄，977 的表格就装不下了。往下走只能靠横向滚动，而
/// gpui 0.1.22 不画滚动条（ADR-059 试过两种接法都不行），屏幕上就变成「表格好像
/// 少了一列」。所以这条数由下面两行推出来，不是拍的。
const NARROW_MIN_WIDTH: f32 = CONTENT_MIN_WIDTH + NARROW_PAGE_PADDING * 2.;

fn is_narrow(width: f32) -> bool {
    width < NARROW_BELOW
}

/// The task console's two fixed panes; the log pane takes the rest.
const SESSION_PANE_WIDTH: f32 = 240.;
const TASK_PANE_WIDTH: f32 = 320.;

/// Column widths for the memory table, shared by header and rows: the note name is
/// the longest stable field, `description` absorbs the rest because it is prose.
const MEMORY_NAME_WIDTH: f32 = 320.;
const MEMORY_TYPE_WIDTH: f32 = 96.;
const MEMORY_UPDATED_WIDTH: f32 = 170.;
/// The action column exists only in write mode; the budget test includes it anyway,
/// because a table has to fit in the mode where it is widest.
const MEMORY_ACTIONS_WIDTH: f32 = 120.;
/// The tick column, also write mode only: one 16 px box and the gap before the name.
const MEMORY_SELECT_WIDTH: f32 = 36.;

/// The whitelist row: the target is elastic, the timestamp is a fixed column so a
/// long code snippet does not push it around, and the remove button is the same width
/// as the memories page's single-action column (the label becomes 确认移除 when armed).
const PERMISSION_TIME_WIDTH: f32 = 190.;
const PERMISSION_ACTION_WIDTH: f32 = 96.;
/// The whitelist's tool column. It exists because the page stopped grouping by tool:
/// a flat table has to say on every row what the section header used to say once.
const PERMISSION_TOOL_WIDTH: f32 = 160.;

/// The skills table: the display name is what a person scans for, the folder name is
/// the id and the only stable thing when two roots disagree about a display name, and
/// the description takes whatever is left.
const SKILL_NAME_WIDTH: f32 = 260.;
const SKILL_DIR_WIDTH: f32 = 240.;
/// The remove column, only in write mode. One button, so the whitelist's width —
/// the memories page's column carries two and is wider.
const SKILL_ACTION_WIDTH: f32 = 96.;

/// The agents table: the name column carries the built-in badge, the two allow lists
/// share what is left, the MCP count is a number, and 操作 only exists in write mode.
const AGENT_NAME_WIDTH: f32 = 200.;
const AGENT_MCP_WIDTH: f32 = 60.;
const AGENT_ACTIONS_WIDTH: f32 = 120.;

/// 提供商表的列宽：名称是稳定字段，Base URL 是弹性列（长得像 URL，允许被压缩），
/// RPM 与模型数是两位数，操作列只在写模式出现。
const PROVIDER_NAME_WIDTH: f32 = 200.;
const PROVIDER_PROTOCOL_WIDTH: f32 = 120.;
const PROVIDER_RPM_WIDTH: f32 = 80.;
const PROVIDER_MODELS_WIDTH: f32 = 70.;
const PROVIDER_ACTIONS_WIDTH: f32 = 120.;

/// 模型表：名称 + 弹性提供商列 + 三个是/否徽标 + `in/out` 上下文列。
const MODEL_NAME_WIDTH: f32 = 200.;
const MODEL_FLAG_WIDTH: f32 = 80.;
const MODEL_THINKING_WIDTH: f32 = 70.;
const MODEL_CONTEXT_WIDTH: f32 = 130.;
const MODEL_ACTIONS_WIDTH: f32 = 120.;

/// MCP 表：名称与 transport 是固定列，target 与描述共享剩下的宽度。
const MCP_NAME_WIDTH: f32 = 200.;
const MCP_TRANSPORT_WIDTH: f32 = 90.;
const MCP_ACTIONS_WIDTH: f32 = 120.;

/// The 编辑 / 两击 移除 pair every editable row carries in write mode.
///
/// The ids carry the page's `prefix` so three pages can use the same helper without
/// colliding, and the two handlers are the page's own — they need its `WeakEntity`
/// and the row's id.
fn row_actions(
    theme: &Theme,
    prefix: &'static str,
    row_id: &str,
    armed: bool,
    width: f32,
    on_edit: impl Fn(&mut Window, &mut App) + 'static,
    on_delete: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    h_flex()
        .w(px(width))
        .flex_shrink_0()
        .gap_2()
        .items_center()
        .justify_end()
        .child(
            div()
                .id(SharedString::from(format!("edit-{prefix}-{row_id}")))
                .px_2()
                .py_1()
                .rounded_md()
                .border_1()
                .border_color(theme.border)
                .text_xs()
                .cursor_pointer()
                .child("编辑")
                .click(theme, move |_, window, app| on_edit(window, app)),
        )
        .child(
            div()
                .id(SharedString::from(format!("delete-{prefix}-{row_id}")))
                .px_2()
                .py_1()
                .rounded_md()
                .border_1()
                .border_color(if armed { theme.danger } else { theme.border })
                .text_xs()
                .text_color(if armed {
                    theme.red
                } else {
                    theme.muted_foreground
                })
                .cursor_pointer()
                .child(if armed { "确认删除" } else { "移除" })
                .click(theme, move |_, window, app| on_delete(window, app)),
        )
        .into_any_element()
}

/// A 是/否 cell: fixed width, secondary colour, so three flags line up in a column.
fn flag_cell(theme: &Theme, width: f32, value: bool) -> AnyElement {
    div()
        .w(px(width))
        .flex_shrink_0()
        .text_xs()
        .text_color(if value {
            theme.foreground
        } else {
            theme.muted_foreground
        })
        .child(yes_no(value))
        .into_any_element()
}

fn provider_header(theme: &Theme, writable: bool) -> Div {
    let caption = |text: &'static str| {
        div()
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(text)
    };
    let mut head = h_flex()
        .flex_shrink_0()
        .px_4()
        .py_2()
        .border_b_1()
        .border_color(theme.border)
        .child(div().w(px(PROVIDER_NAME_WIDTH)).child(caption("名称")))
        .child(div().w(px(PROVIDER_PROTOCOL_WIDTH)).child(caption("协议")))
        .child(div().flex_1().child(caption("Base URL")))
        .child(div().w(px(PROVIDER_RPM_WIDTH)).child(caption("RPM")))
        .child(
            div()
                .w(px(PROVIDER_MODELS_WIDTH))
                .child(caption("模型数")),
        );
    if writable {
        head = head.child(div().w(px(PROVIDER_ACTIONS_WIDTH)).child(caption("操作")));
    }
    head
}

fn model_header(theme: &Theme, writable: bool) -> Div {
    let caption = |text: &'static str| {
        div()
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(text)
    };
    let mut head = h_flex()
        .flex_shrink_0()
        .px_4()
        .py_2()
        .border_b_1()
        .border_color(theme.border)
        .child(div().w(px(MODEL_NAME_WIDTH)).child(caption("名称")))
        .child(div().flex_1().child(caption("提供商")))
        .child(div().w(px(MODEL_FLAG_WIDTH)).child(caption("工具调用")))
        .child(div().w(px(MODEL_FLAG_WIDTH)).child(caption("图片输入")))
        .child(div().w(px(MODEL_THINKING_WIDTH)).child(caption("思考")))
        .child(div().w(px(MODEL_CONTEXT_WIDTH)).child(caption("上下文")));
    if writable {
        head = head.child(div().w(px(MODEL_ACTIONS_WIDTH)).child(caption("操作")));
    }
    head
}

fn mcp_header(theme: &Theme, writable: bool) -> Div {
    let caption = |text: &'static str| {
        div()
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(text)
    };
    let mut head = h_flex()
        .flex_shrink_0()
        .px_4()
        .py_2()
        .border_b_1()
        .border_color(theme.border)
        .child(div().w(px(MCP_NAME_WIDTH)).child(caption("名称")))
        .child(div().w(px(MCP_TRANSPORT_WIDTH)).child(caption("Transport")))
        .child(div().flex_1().child(caption("Target")))
        .child(div().flex_1().child(caption("描述")));
    if writable {
        head = head.child(div().w(px(MCP_ACTIONS_WIDTH)).child(caption("操作")));
    }
    head
}

/// Tick or untick one row in a list of ids.
///
/// Two pages share it. In the agent editor it is `toggleMcp` from `AgentManager.jsx`,
/// which filters *every* match on deselect, so a column that stored one server twice
/// loses both copies at once. On the memory table the same rule is what keeps the
/// toolbar's count equal to the number of boxes drawn.
fn toggle_selection_id(selection: &mut Vec<String>, id: String) {
    if selection.iter().any(|item| *item == id) {
        selection.retain(|item| *item != id);
    } else {
        selection.push(id);
    }
}

/// The header box on the memory table: tick every row the filter shows, or — when
/// they are all ticked — untick exactly those.
///
/// Rows the filter hides are left alone in both directions. That is the reading that
/// cannot lose work: ticking after a search must not add the invisible rows, and
/// unticking after a search must not clear them either.
fn select_every_visible(selection: &mut Vec<String>, visible_ids: &[String]) {
    let all_ticked = !visible_ids.is_empty()
        && visible_ids
            .iter()
            .all(|id| selection.iter().any(|item| item == id));
    if all_ticked {
        selection.retain(|id| !visible_ids.contains(id));
    } else {
        for id in visible_ids {
            if !selection.iter().any(|item| item == id) {
                selection.push(id.clone());
            }
        }
    }
}

/// What the toolbar says after a bulk delete. The store ignores ids that are already
/// gone, so the two numbers can differ and both are worth printing: "3" alone would
/// leave the operator unsure whether the other two are still there.
fn batch_delete_notice(deleted: usize, requested: usize) -> String {
    if deleted >= requested {
        format!("已删除 {deleted} 条。")
    } else {
        format!("已删除 {deleted} 条；其余 {} 条已不存在。", requested - deleted)
    }
}

fn agent_header(theme: &Theme, writable: bool) -> Div {
    let caption = |text: &'static str| {
        div()
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(text)
    };
    let mut head = h_flex()
        .flex_shrink_0()
        .px_4()
        .py_2()
        .border_b_1()
        .border_color(theme.border)
        .child(div().w(px(AGENT_NAME_WIDTH)).child(caption("名称")))
        .child(div().flex_1().child(caption("工具")))
        .child(div().flex_1().child(caption("技能")))
        .child(div().w(px(AGENT_MCP_WIDTH)).child(caption("MCP")));
    if writable {
        head = head.child(div().w(px(AGENT_ACTIONS_WIDTH)).child(caption("操作")));
    }
    head
}

fn skill_header(theme: &Theme) -> Div {
    h_flex()
        .flex_shrink_0()
        .px_4()
        .py_2()
        .border_b_1()
        .border_color(theme.border)
        .child(
            div()
                .w(px(SKILL_NAME_WIDTH))
                .text_xs()
                .text_color(theme.muted_foreground)
                .child("名称"),
        )
        .child(
            div()
                .flex_1()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child("说明"),
        )
        .child(
            div()
                .w(px(SKILL_DIR_WIDTH))
                .text_xs()
                .text_color(theme.muted_foreground)
                .child("文件夹名"),
        )
}

/// One skill. The action is passed in rather than built here: a read-only window
/// gives nothing, and the write table gives the two-step remove.
fn skill_row(theme: &Theme, skill: &Skill, action: Option<AnyElement>) -> Div {
    let mut row = h_flex()
        .px_4()
        .py_2()
        .border_b_1()
        .border_color(theme.border)
        .child(
            div()
                .w(px(SKILL_NAME_WIDTH))
                .min_w(px(0.))
                .text_sm()
                .whitespace_nowrap()
                .text_ellipsis()
                .pr_4()
                .child(skill.display_name.clone()),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .text_xs()
                .text_color(theme.muted_foreground)
                .whitespace_nowrap()
                .text_ellipsis()
                .pr_4()
                .child(dash_if_empty(&skill.description)),
        )
        .child(
            div()
                .w(px(SKILL_DIR_WIDTH))
                .min_w(px(0.))
                .text_xs()
                .text_color(theme.muted_foreground)
                .whitespace_nowrap()
                .text_ellipsis()
                .pr_4()
                .child(skill.name.clone()),
        );
    if let Some(action) = action {
        row = row.child(div().w(px(SKILL_ACTION_WIDTH)).flex_shrink_0().child(action));
    }
    row
}

/// `_skills_root_source`'s three answers, as the page spells them.
fn skill_root_source_label(source: &str) -> &'static str {
    match source {
        "database" => "数据库 skills_roots 行",
        "env" => "SKILLS_ROOT 环境变量",
        _ => "内置 skills 目录",
    }
}

/// One remembered approval: the target as the dialog showed it, the kind the gate
/// recorded, and when. The target can be a snippet of code, so it is drawn line by
/// line instead of being run through `whitespace_nowrap` — a rule the user cannot
/// read is a rule they cannot judge.
///
/// The action is passed in rather than built here: the row draws what it is given,
/// and a read-only window simply gives nothing.
fn permission_rule_row(
    theme: &Theme,
    rule: &PermissionRule,
    action: Option<AnyElement>,
) -> Div {
    let mut target = v_flex().flex_1().gap_1();
    for line in rule.target.split('\n') {
        target = target.child(div().text_sm().child(if line.is_empty() {
            " ".to_string()
        } else {
            line.to_string()
        }));
    }

    let mut line = h_flex()
        .gap_3()
        .items_start()
        .px_4()
        .py_2()
        .border_b_1()
        .border_color(theme.border)
        // The tool the row approves. It used to live in a section header; the page is
        // flat now (`permission_view` pages one list), so every row carries its own.
        .child(
            div()
                .w(px(PERMISSION_TOOL_WIDTH))
                .min_w(px(0.))
                .flex_shrink_0()
                .text_sm()
                .whitespace_nowrap()
                .text_ellipsis()
                .pr_4()
                .child(rule.tool.clone()),
        )
        .child(target);
    if !rule.kind.is_empty() {
        line = line.child(status_badge(theme, &rule.kind, theme.muted_foreground).into_any_element());
    }
    line = line.child(
        div()
            .w(px(PERMISSION_TIME_WIDTH))
            .flex_shrink_0()
            .text_xs()
            .text_color(theme.muted_foreground)
            // Stored as UTC and shown unshifted, like the schedule timestamps; the
            // source page does not show this field at all.
            .child(format!("{} (UTC)", stamp_of(&rule.created_at))),
    );
    if let Some(action) = action {
        line = line.child(action);
    }
    line
}

/// One deny rule: the tool matcher, the argument conditions that must all hold,
/// and the reason the model is told. `specLabel` in `DenyListManager.jsx` draws a
/// regex between slashes, which is also the only way to tell `/…/` from a fixed
/// value that happens to look like one.
fn deny_rule_card(theme: &Theme, rule: &DenyRule, action: Option<AnyElement>) -> Div {
    let title = h_flex()
        .flex_wrap()
        .gap_2()
        .items_center()
        .child(status_badge(theme, &rule.id, theme.muted_foreground).into_any_element())
        .child(spec_chip(theme, &rule.tool))
        .child(div().text_sm().text_color(theme.primary).child(rule.tool.label()));

    let mut head = h_flex()
        .items_start()
        .justify_between()
        .gap_2()
        .child(title);
    if let Some(action) = action {
        head = head.child(action);
    }

    let mut card = v_flex()
        .gap_2()
        .p_4()
        .rounded_lg()
        .border_1()
        .border_color(theme.border)
        .child(head);

    if rule.args.is_empty() {
        card = card.child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child("该工具的所有调用都会被拒绝"),
        );
    } else {
        let mut args = v_flex().gap_1();
        for arg in &rule.args {
            args = args.child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(div().text_sm().child(format!("{} =", arg.field)))
                    .child(spec_chip(theme, &arg.spec))
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.primary)
                            .child(arg.spec.label()),
                    ),
            );
        }
        card = card.child(args);
    }

    if !rule.reason.is_empty() {
        card = card.child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(rule.reason.clone()),
        );
    }
    card
}

fn spec_chip(theme: &Theme, spec: &policy_rs::deny::MatchSpec) -> AnyElement {
    status_badge(
        theme,
        if spec.is_regex() { "正则" } else { "精确" },
        theme.muted_foreground,
    )
    .into_any_element()
}

/// The four kind chips, written straight into the shell's `memory_kind`.
///
/// A `String` and not an enum: the set is the tool's vocabulary and a fifth kind would
/// be a prompt change, not a migration — so the row draws whatever `MEMORY_TYPES` says
/// and the route validates it again.
fn memory_kind_row(theme: &Theme, current: &str, weak: WeakEntity<Shell>) -> AnyElement {
    let mut chips = h_flex().flex_wrap().gap_1();
    for kind in dao_rs::MEMORY_TYPES {
        let target = weak.clone();
        let active = current == kind;
        chips = chips.child(
            div()
                .id(SharedString::from(format!("memory-kind-{kind}")))
                .px_2()
                .py_1()
                .rounded_md()
                .border_1()
                .border_color(if active { theme.primary } else { theme.border })
                .text_color(if active {
                    theme.primary
                } else {
                    theme.muted_foreground
                })
                .text_xs()
                .cursor_pointer()
                .child(memory_type_label(kind))
                .click(theme, move |_, _, app| {
                    let _ = target.update(app, |this, cx| {
                        this.memory_kind = kind.to_string();
                        cx.notify();
                    });
                }),
        );
    }
    v_flex()
        .gap_1()
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child("类型"),
        )
        .child(chips)
        .into_any_element()
}

fn memory_header(
    theme: &Theme,
    writable: bool,
    visible_ids: Vec<String>,
    all_ticked: bool,
    weak: WeakEntity<Shell>,
) -> AnyElement {
    let mut header = h_flex()
        .flex_shrink_0()
        .px_4()
        .py_2()
        .border_b_1()
        .border_color(theme.border);
    // The header's box is the bulk "select everything this filter shows" control. It
    // acts on the visible ids only — the ticks outside the filter are neither added nor
    // removed by it, which is the one reading that cannot destroy a hidden selection.
    if writable {
        let target = weak;
        header = header.child(
            div().w(px(MEMORY_SELECT_WIDTH)).flex_shrink_0().child(
                Checkbox::new("pick-all-memories")
                    .checked(all_ticked)
                    .cursor_pointer()
                    .on_click(move |_, _, app| {
                        let visible_ids = visible_ids.clone();
                        let _ = target.update(app, |this, cx| {
                            this.toggle_memory_selected_all(&visible_ids);
                            cx.notify();
                        });
                    }),
            ),
        );
    }
    let mut header = header
        .child(
            div()
                .w(px(MEMORY_NAME_WIDTH))
                .text_xs()
                .text_color(theme.muted_foreground)
                .child("名称"),
        )
        .child(
            div()
                .w(px(MEMORY_TYPE_WIDTH))
                .text_xs()
                .text_color(theme.muted_foreground)
                .child("类型"),
        )
        .child(
            div()
                .flex_1()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child("描述"),
        )
        .child(
            div()
                .w(px(MEMORY_UPDATED_WIDTH))
                .text_xs()
                .text_color(theme.muted_foreground)
                // The stored value is UTC and is shown unshifted; the web page runs it
                // through `toLocaleString`. Labelling the unit is what stops the two
                // from looking like they disagree by eight hours.
                .child("更新时间 (UTC)"),
        );
    // Only in write mode: a column of buttons that all refuse would be worse than no
    // column, and the rows below draw their actions under the same condition.
    if writable {
        header = header.child(
            div()
                .w(px(MEMORY_ACTIONS_WIDTH))
                .text_xs()
                .text_color(theme.muted_foreground)
                .child("操作"),
        );
    }
    header.into_any_element()
}

/// Column widths for the run history, shared by its header and rows.
const SCHEDULE_TIME_WIDTH: f32 = 190.;
const SCHEDULE_TRIGGER_WIDTH: f32 = 90.;
const SCHEDULE_STATE_WIDTH: f32 = 120.;

/// How deep the history goes. The source's `RUNS_LIMIT`, and the route's default:
/// enough for a week of an hourly schedule, small enough that the page never waits
/// on a year of rows.
const SCHEDULE_RUN_LIMIT: i64 = 50;

fn runs_table(theme: &Theme, body: Div) -> AnyElement {
    let mut head = h_flex()
        .flex_shrink_0()
        .px_4()
        .py_2()
        .border_b_1()
        .border_color(theme.border);
    for (label, width) in [
        ("开始时间", SCHEDULE_TIME_WIDTH),
        ("触发方式", SCHEDULE_TRIGGER_WIDTH),
        ("状态", SCHEDULE_STATE_WIDTH),
    ] {
        head = head.child(
            div()
                .w(px(width))
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(label),
        );
    }
    head = head.child(
        div()
            .flex_1()
            .text_xs()
            .text_color(theme.muted_foreground)
            .child("任务"),
    );
    table_frame(theme).child(head).child(body).into_any_element()
}

/// One schedule: name, expression, its three badges, the prompt, and the four
/// facts an operator checks first.
fn schedule_card(
    theme: &Theme,
    schedule: &Schedule,
    running: bool,
    latest: Option<&ScheduleRun>,
    blocker: Option<&str>,
    selected: bool,
) -> Div {
    let mut head = h_flex()
        .flex_wrap()
        .gap_2()
        .items_center()
        .child(div().text_sm().child(schedule_name(schedule)))
        .child(
            div()
                .px_1()
                .rounded_sm()
                .border_1()
                .border_color(theme.border)
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(schedule.cron.clone()),
        )
        .child(status_badge(
            theme,
            if schedule.enabled { "已启用" } else { "已暂停" },
            if schedule.enabled {
                theme.success
            } else {
                theme.muted_foreground
            },
        ));
    if running {
        head = head.child(status_badge(theme, "运行中", theme.info));
    }
    if !schedule.recurring {
        head = head.child(status_badge(theme, "仅一次", theme.muted_foreground));
    }

    // "Only shown when pinned": following the global mode is the normal case and
    // would be noise on every card.
    let mut meta = h_flex().flex_wrap().gap_4();
    meta = meta
        .child(fact(theme, "下次运行", next_run_label(schedule)))
        .child(fact(
            theme,
            "上次运行",
            match &schedule.last_run_at {
                Some(stamp) => format!("{} (UTC)", stamp_of(stamp)),
                None => "从未".to_string(),
            },
        ));
    if !schedule.permission_mode.is_empty() {
        meta = meta.child(fact(
            theme,
            "确认方式",
            permission_mode_label(&schedule.permission_mode),
        ));
    }
    if let Some(run) = latest {
        let (status, _) = run_state_for(theme, &run.status, run.task_status.as_deref());
        meta = meta.child(fact(theme, "最近一次", status.to_string()));
    }

    v_flex()
        .gap_2()
        .p_4()
        .rounded_lg()
        .border_1()
        .border_color(if selected { theme.primary } else { theme.border })
        .child(head)
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(schedule.prompt.clone()),
        )
        .children(blocker.map(|error| {
            // The sentence `launch_task` would write into a `failed` run row, said
            // before the clock says it: at 09:00 nobody is watching the history.
            div()
                .text_xs()
                .text_color(theme.red)
                .child(format!("启动会失败：{error}"))
        }))
        .child(meta)
}

/// `schedule.name || scheduleUnnamed`.
fn schedule_name(schedule: &Schedule) -> String {
    if schedule.name.is_empty() {
        "未命名任务".to_string()
    } else {
        schedule.name.clone()
    }
}

fn schedule_name_of(run: &ScheduleRun) -> String {
    if run.schedule_name.is_empty() {
        "未命名任务".to_string()
    } else {
        run.schedule_name.clone()
    }
}

/// When the scheduler will fire this next, in local time.
///
/// A paused schedule has no next run, and an expression that never matches
/// (`0 9 31 2 *`) answers "never" — both are real states the page has to tell
/// apart, and `_next_run_at` returns `None` for the first while the second comes
/// back as no match.
fn next_run_label(schedule: &Schedule) -> String {
    if !schedule.enabled {
        return "已暂停".to_string();
    }
    let now = Local::now().naive_local();
    match cron_rs::next_fire_after(&schedule.cron, &now) {
        Ok(Some(fire)) => fire.format("%Y-%m-%d %H:%M:%S").to_string(),
        // Only a hand-edited row can fail to parse; the card must still render.
        Ok(None) => "从未".to_string(),
        Err(_) => "表达式无效".to_string(),
    }
}

/// How much of the hue the pill's fill takes. 0.20 over white is a pale tint
/// (1.14:1 against the page — a soft badge, not a button), but the same 0.20 over
/// `#0a0a0a` is already a filled slab (1.74:1 on the neutral pill, words down to
/// 10.9:1), because a black page moves much less before an alpha stops reading as
/// a tint. Dark therefore takes 0.12: fills 1.14–1.33:1, words ≥14.3:1.
/// Both numbers are pixel-measured; `badge_pill` carries the table.
const BADGE_TINT_LIGHT: f32 = 0.20;
const BADGE_TINT_DARK: f32 = 0.12;

fn badge_tint(theme: &Theme) -> f32 {
    if theme.is_dark() {
        BADGE_TINT_DARK
    } else {
        BADGE_TINT_LIGHT
    }
}

/// A pill: the page's badges are all the same shape with different meanings, and
/// the colour is what carries the meaning.
///
/// The colour is a *fill* token — `warning` is yellow-500, which is 1.92:1 on
/// white: fine behind words, unreadable as `text_xs` words. So the hue lives in
/// the fill and the border and the words stay body colour, which reads the same
/// in both modes without deriving a shade per token.
fn status_badge(theme: &Theme, text: &str, color: gpui_kit::Hsla) -> impl IntoElement {
    div()
        .px_2()
        .py(px(1.))
        .rounded_full()
        .border_1()
        .border_color(color)
        .bg(color.opacity(badge_tint(theme)))
        .text_xs()
        .text_color(theme.foreground)
        .child(text.to_string())
}

/// `TASK_STATUS_TEXT_KEYS` from `i18n.js`, `zh-CN` values.
fn task_status_label(status: &str) -> &'static str {
    match normalize_status(status).as_str() {
        "running" => "进行中",
        "waiting" => "等待你的输入",
        "pending" => "等待中",
        "in_progress" | "processing" => "处理中",
        "started" => "已启动",
        "success" => "成功",
        "failed" => "失败",
        "stopped" => "已停止",
        "reverted" => "已撤销",
        "degraded" => "降级",
        _ => "未知",
    }
}

/// `getTaskStatusClass`: the state a colour is chosen for, not a second label.
fn task_status_color(theme: &Theme, status: &str) -> gpui_kit::Hsla {
    match normalize_status(status).as_str() {
        "running" | "waiting" | "pending" | "in_progress" | "processing" | "started" => theme.info,
        "success" => theme.success,
        "failed" | "degraded" => theme.danger,
        _ => theme.muted_foreground,
    }
}

/// `normalizeTaskStatus`: lower case, trimmed, spaces to underscores.
fn normalize_status(status: &str) -> String {
    status.trim().to_ascii_lowercase().replace(' ', "_")
}

fn trigger_label(trigger: &str) -> &'static str {
    match trigger {
        "manual" => "手动触发",
        // `TRIGGER_LABEL_KEYS[trigger] || "scheduleTriggerCron"` — an unknown value
        // is shown as a timed fire rather than as a blank.
        _ => "定时触发",
    }
}

/// `runState` from `ScheduleRunsPanel.jsx`: the launch outcome, except when a task
/// exists — then the task's own status is the answer.
fn run_state(theme: &Theme, run: &ScheduleRun) -> (&'static str, gpui_kit::Hsla) {
    run_state_for(theme, &run.status, run.task_status.as_deref())
}

fn run_state_for(
    theme: &Theme,
    status: &str,
    task_status: Option<&str>,
) -> (&'static str, gpui_kit::Hsla) {
    if status == "failed" {
        return ("启动失败", theme.danger);
    }
    if status == "skipped" {
        return ("已跳过", theme.muted_foreground);
    }
    match task_status {
        Some(task_status) => (
            task_status_label(task_status),
            task_status_color(theme, task_status),
        ),
        // A `started` run whose task is gone: the task was deleted, and its fate is
        // no longer recorded anywhere. The source prints `statusUnknown`.
        None => ("未知", theme.primary),
    }
}

/// One panel of the config page: title, the source the value came from, the values
/// themselves, the `settings` key behind them, and the sentence the source page puts
/// under the form.
///
/// The key is on the card because the panels differ only in which row they read:
/// without it, "why does this say 10,000" has no answer from the screen alone.
fn config_card(
    theme: &Theme,
    title: &'static str,
    source: &str,
    facts: &[(&'static str, String)],
    key: &'static str,
    hint: &'static str,
    editor: Option<AnyElement>,
) -> AnyElement {
    let mut rows = h_flex().flex_wrap().gap_6();
    for (label, value) in facts {
        rows = rows.child(fact(theme, label, value.clone()));
    }
    let mut card = v_flex()
        .flex_shrink_0()
        .gap_2()
        .p_4()
        .rounded_lg()
        .border_1()
        .border_color(theme.border)
        .child(
            h_flex()
                .items_center()
                .justify_between()
                .child(div().text_base().child(title))
                .child(source_badge(theme, source)),
        )
        .child(rows);
    // Between the facts and the prose: the form is the card's action, and the
    // sentence below it explains what the setting does rather than how to save it.
    if let Some(editor) = editor {
        card = card.child(editor);
    }
    card.child(
        div()
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(hint),
    )
    .child(
        div()
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(key),
    )
    .into_any_element()
}

/// One network backend, shown the way the source's form shows it — except the key.
///
/// The source renders the key in a password input. A desktop window has no password
/// input here, and a screenshot would show the secret in full, so the panel says
/// whether one is set and how long it is instead (ADR-025). The other four facts are
/// exactly the three fields the form edits, plus the list the dropdown offers: that
/// list is also the loader's allow-list, so a reader can see which ids survive.
fn web_backend_panel(
    theme: &Theme,
    id: &'static str,
    title: &'static str,
    backend: &WebBackendConfig,
    providers: &[dao_rs::ProviderSpec],
    key_line: &'static str,
    hint: &'static str,
) -> AnyElement {
    let spec = dao_rs::provider_spec(providers, &backend.provider);
    let provider_label = spec
        .map(|spec| spec.label.to_string())
        .unwrap_or_else(|| backend.provider.clone());
    // The override, or what the backend would use anyway. The local fetcher has no
    // endpoint of its own, so "not overridden" there means "the built-in request".
    let endpoint = if !backend.base_url.is_empty() {
        backend.base_url.clone()
    } else {
        match spec.map(|spec| spec.endpoint) {
            Some("") => "（内置实现，无端点）".to_string(),
            Some(endpoint) => format!("未覆盖（{endpoint}）"),
            None => "未覆盖".to_string(),
        }
    };
    let offered: Vec<&str> = providers.iter().map(|spec| spec.name).collect();
    let needs_key = spec.is_some_and(|spec| spec.needs_key);
    let (note, note_color) = match (needs_key, backend.api_key.is_empty()) {
        (true, true) => (
            "该后端需要 API 密钥：未配置前每次调用都会失败。",
            theme.red,
        ),
        (true, false) => ("该后端需要 API 密钥，已配置。", theme.muted_foreground),
        (false, _) => ("该后端无需密钥。", theme.muted_foreground),
    };

    let mut facts = h_flex().flex_wrap().gap_6();
    for (label, value) in [
        ("后端", provider_label),
        ("后端 ID", backend.provider.clone()),
        ("API 密钥", masked_key(&backend.api_key)),
        ("端点", endpoint),
        (
            "可选后端",
            offered
                .iter()
                .map(|name| {
                    let needs_key = dao_rs::provider_spec(providers, name)
                        .is_some_and(|spec| spec.needs_key);
                    if needs_key {
                        format!("{name}（需密钥）")
                    } else {
                        format!("{name}（无需密钥）")
                    }
                })
                .collect::<Vec<_>>()
                .join("、"),
        ),
    ] {
        facts = facts.child(fact(theme, label, value));
    }

    let card = v_flex()
        .flex_shrink_0()
        .gap_2()
        .p_4()
        .rounded_lg()
        .border_1()
        .border_color(theme.border)
        .child(
            h_flex()
                .items_center()
                .justify_between()
                .child(div().text_base().child(title))
                .child(source_badge(theme, &backend.source)),
        )
        .child(facts)
        .child(div().text_xs().text_color(note_color).child(note))
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(hint),
        )
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(key_line),
        );

    v_flex()
        .id(id)
        .flex_1()
        .gap_0()
        .overflow_y_scroll()
        .child(card)
        .into_any_element()
}

/// What the panel says instead of the key itself.
///
/// The length is not decoration: a key pasted with a stray newline or with the quotes
/// copied from a config file is the common failure, and "已配置（38 字符）" is enough
/// to notice it without putting the secret on screen.
fn masked_key(key: &str) -> String {
    if key.is_empty() {
        "未配置".to_string()
    } else {
        format!("已配置（{} 字符）", key.chars().count())
    }
}

/// `database` / `env` / `default`, said the way the source page says it.
///
/// The three are not decoration: `default` means nobody has chosen, `env` means a
/// variable did, and `database` means an operator did — and only the last one will
/// survive the next deployment.
fn source_badge(theme: &Theme, source: &str) -> impl IntoElement {
    match source {
        "database" => status_badge(theme, "数据库", theme.success),
        "env" => status_badge(theme, "环境变量", theme.primary),
        _ => status_badge(theme, "默认值", theme.muted_foreground),
    }
}

/// `PERMISSION_MODE_LABEL_KEYS` from `permissionOptions.js`; an unknown value (a
/// hand-edited row) is shown as itself rather than as a blank.
fn permission_mode_label(mode: &str) -> String {
    match mode {
        "ask" => "每次都确认".to_string(),
        "auto_approve" => "自动批准".to_string(),
        "deny_all" => "全部拒绝".to_string(),
        _ => mode.to_string(),
    }
}


/// Which fields the memory search box looks at, one entry per option in the source
/// panel's scope dropdown (`MemoryManager.jsx::SEARCH_SCOPE_FIELDS`).
///
/// `All` is the other four together, in the source's order. The order does not
/// change an answer — `some` stops at the first hit — but it is the order the
/// fixture records, so keeping it makes the comparison readable.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum MemoryScope {
    All,
    Name,
    Kind,
    Description,
    Body,
}

impl MemoryScope {
    /// The five options in dropdown order. Labels live beside this because the
    /// fixture pins the ids: renaming a label must not move a case.
    const OPTIONS: [(MemoryScope, &'static str); 5] = [
        (MemoryScope::All, "全部"),
        (MemoryScope::Name, "名称"),
        (MemoryScope::Kind, "类型"),
        (MemoryScope::Description, "描述"),
        (MemoryScope::Body, "正文"),
    ];

    fn id(self) -> &'static str {
        match self {
            MemoryScope::All => "all",
            MemoryScope::Name => "name",
            MemoryScope::Kind => "type",
            MemoryScope::Description => "description",
            MemoryScope::Body => "body",
        }
    }

    /// Used by the fixture test, which keys cases by the source's scope id. The page
    /// never parses an id — it iterates `OPTIONS` — so this is test-only on purpose.
    #[cfg(test)]
    fn from_id(id: &str) -> Self {
        Self::OPTIONS
            .iter()
            .find(|(scope, _)| scope.id() == id)
            .map(|(scope, _)| *scope)
            .unwrap_or(MemoryScope::All)
    }

    /// The columns this scope reads, by the source's names. `fields` is defined in
    /// terms of this list, so the names cannot drift away from what is searched —
    /// and the fixture, which records the same names, is what compares them.
    fn field_names(self) -> &'static [&'static str] {
        match self {
            MemoryScope::All => &["name", "type", "description", "body"],
            MemoryScope::Name => &["name"],
            MemoryScope::Kind => &["type"],
            MemoryScope::Description => &["description"],
            MemoryScope::Body => &["body"],
        }
    }

    /// The fields this scope reads, borrowed so a match does not clone the library.
    fn fields<'a>(self, memory: &'a Memory) -> Vec<&'a str> {
        self.field_names()
            .iter()
            .map(|field| match *field {
                "name" => memory.name.as_str(),
                "type" => memory.kind.as_str(),
                "description" => memory.description.as_str(),
                _ => memory.body.as_str(),
            })
            .collect()
    }
}

/// `matchesKeyword` from `components/admin/shared.jsx`, which is what every source
/// panel filters with: trim, lower-case, substring, any field.
///
/// It is a filter over the list already in hand, not a query — no word boundaries,
/// no regular expressions, and an empty needle after trimming matches everything
/// (a space is not a search). Rust's `to_lowercase` and JavaScript's
/// `toLowerCase` agree on the full Unicode range these libraries hold; the fixtures
/// are what keeps that claim honest, one per page that searches.
fn keyword_matches(keyword: &str, fields: &[&str]) -> bool {
    let needle = keyword.trim().to_lowercase();
    if needle.is_empty() {
        return true;
    }
    fields
        .iter()
        .any(|value| value.to_lowercase().contains(&needle))
}

/// The memory page's five scopes, over the four columns they read.
fn memory_matches(keyword: &str, scope: MemoryScope, memory: &Memory) -> bool {
    keyword_matches(keyword, &scope.fields(memory))
}

/// The skills page's four scopes, from `SkillManager.jsx::SEARCH_SCOPE_FIELDS`.
///
/// `All` lists five fields and `Path` only `path`, which makes the `root` entry in
/// `All` unreachable: a scan always spells a skill's path as its root plus the
/// folder, so anything that matches the root already matched the path. It stays
/// recorded anyway — the fixture compares the field lists, and a scope that silently
/// dropped a field would be a different filter the day the scanner changes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum SkillScope {
    All,
    Name,
    Description,
    Path,
}

impl SkillScope {
    const OPTIONS: [(SkillScope, &'static str); 4] = [
        (SkillScope::All, "全部"),
        (SkillScope::Name, "名称"),
        (SkillScope::Description, "描述"),
        (SkillScope::Path, "路径"),
    ];

    fn id(self) -> &'static str {
        match self {
            SkillScope::All => "all",
            SkillScope::Name => "name",
            SkillScope::Description => "description",
            SkillScope::Path => "path",
        }
    }

    /// Used by the fixture test, which keys cases by the source's scope id. The page
    /// never parses an id — it iterates `OPTIONS` — so this is test-only on purpose.
    #[cfg(test)]
    fn from_id(id: &str) -> Self {
        Self::OPTIONS
            .iter()
            .find(|(scope, _)| scope.id() == id)
            .map(|(scope, _)| *scope)
            .unwrap_or(SkillScope::All)
    }

    /// The columns this scope reads, by the source's names, in the source's order.
    fn field_names(self) -> &'static [&'static str] {
        match self {
            SkillScope::All => &["display_name", "name", "description", "path", "root"],
            SkillScope::Name => &["display_name", "name"],
            SkillScope::Description => &["description"],
            SkillScope::Path => &["path"],
        }
    }

    fn fields<'a>(self, skill: &'a Skill) -> Vec<&'a str> {
        self.field_names()
            .iter()
            .map(|field| match *field {
                "display_name" => skill.display_name.as_str(),
                "name" => skill.name.as_str(),
                "description" => skill.description.as_str(),
                "path" => skill.path.as_str(),
                _ => skill.root.as_str(),
            })
            .collect()
    }
}

fn skill_matches(keyword: &str, scope: SkillScope, skill: &Skill) -> bool {
    keyword_matches(keyword, &scope.fields(skill))
}

/// The three manager tables read one fixed field list each, written out in the .jsx:
///
/// ```text
/// ProviderManager.jsx   matchesKeyword(search, provider.name, provider.protocol, provider.base_url)
/// ModelManager.jsx      matchesKeyword(search, model.name, model.provider_name, model.protocol, model.base_url)
/// McpServerManager.jsx  matchesKeyword(search, server.name, server.description, server.transport, server.target)
/// ```
///
/// The lists are the filter, not a comment about it: each page reads its values through
/// its own list, the way `MemoryScope::field_names` works, so a fixture that compares
/// the list to the .jsx is comparing the thing that actually runs. Dropping a column
/// from a hand-written array would not crash — it would only stop finding rows by that
/// column, which is the kind of silence a test has to break on purpose.
const PROVIDER_SEARCH_FIELDS: [&str; 3] = ["name", "protocol", "base_url"];
const MODEL_SEARCH_FIELDS: [&str; 4] = ["name", "provider_name", "protocol", "base_url"];
const MCP_SEARCH_FIELDS: [&str; 4] = ["name", "description", "transport", "target"];

fn provider_fields<'a>(provider: &'a Provider) -> Vec<&'a str> {
    PROVIDER_SEARCH_FIELDS
        .iter()
        .map(|field| match *field {
            "name" => provider.name.as_str(),
            "protocol" => provider.protocol.as_str(),
            _ => provider.base_url.as_str(),
        })
        .collect()
}

fn model_fields<'a>(model: &'a Model) -> Vec<&'a str> {
    MODEL_SEARCH_FIELDS
        .iter()
        .map(|field| match *field {
            "name" => model.name.as_str(),
            "provider_name" => model.provider_name.as_str(),
            "protocol" => model.protocol.as_str(),
            _ => model.base_url.as_str(),
        })
        .collect()
}

fn mcp_fields<'a>(server: &'a McpServer) -> Vec<&'a str> {
    MCP_SEARCH_FIELDS
        .iter()
        .map(|field| match *field {
            "name" => server.name.as_str(),
            "description" => server.description.as_str(),
            "transport" => server.transport.as_str(),
            _ => server.target.as_str(),
        })
        .collect()
}

fn provider_matches(keyword: &str, provider: &Provider) -> bool {
    keyword_matches(keyword, &provider_fields(provider))
}

fn model_matches(keyword: &str, model: &Model) -> bool {
    keyword_matches(keyword, &model_fields(model))
}

fn mcp_matches(keyword: &str, server: &McpServer) -> bool {
    keyword_matches(keyword, &mcp_fields(server))
}

/// 智能体页与工作区页的字段表，与上面三张同一个形状：参数列表就是过滤器。
///
/// 唯一的例外是智能体页的第一条。源写的不是 `agent.name`，而是
/// `agentDisplayName(agent, translate)`：内置的三行（`build` / `ask` / `plan`）在源里
/// 显示并搜索的是译名（构建 / 问答 / 规划），英文 `name` 反而搜不到——搜 `build`
/// 在源里一行都不中。本端 ADR-017 已定名称列显示 `agent.name`，搜索跟着显示走：
/// 搜得到的必是看得见的。夹具里 `display_name` 这个标签就是这一处，ADR-045 记下
/// 这笔交易，两边的偏差各有用例钉住。
///
/// 后两条也照抄源的写法：`(agent.tool_names || []).join(" ")` 与
/// `(agent.skill_names || []).join(" ")` 是拼成一个字符串再匹配，不是逐个匹配；
/// `NULL`（全部工具）join 出空串，与源的 `?? []` 一致。
const AGENT_SEARCH_FIELDS: [&str; 4] = ["name", "description", "tool_names", "skill_names"];
const WORKSPACE_SEARCH_FIELDS: [&str; 2] = ["name", "root_path"];

fn agent_fields(agent: &Agent) -> Vec<(&'static str, String)> {
    AGENT_SEARCH_FIELDS
        .iter()
        .map(|field| match *field {
            "name" => (*field, agent.name.clone()),
            "description" => (*field, agent.description.clone()),
            "tool_names" => (
                *field,
                agent
                    .tool_names
                    .as_ref()
                    .map(|names| names.join(" "))
                    .unwrap_or_default(),
            ),
            _ => (*field, agent.skill_names.join(" ")),
        })
        .collect()
}

fn workspace_fields(workspace: &Workspace) -> Vec<(&'static str, String)> {
    WORKSPACE_SEARCH_FIELDS
        .iter()
        .map(|field| match *field {
            "name" => (*field, workspace.name.clone()),
            _ => (*field, workspace.root_path.clone()),
        })
        .collect()
}

/// 一张表的字段值，按表的顺序。测试也用它：去掉一列重算，就能证明那一列真的在
/// 起作用，而不是被别的列顺带命中。
fn field_values<'a>(fields: &'a [(&'static str, String)]) -> Vec<&'a str> {
    fields.iter().map(|(_, value)| value.as_str()).collect()
}

fn agent_matches(keyword: &str, agent: &Agent) -> bool {
    keyword_matches(keyword, &field_values(&agent_fields(agent)))
}

fn workspace_matches(keyword: &str, workspace: &Workspace) -> bool {
    keyword_matches(keyword, &field_values(&workspace_fields(workspace)))
}

/// 工具页的字段表。源写的是四条参数，其中第二、三条是同一种东西的两种语言：
///
/// ```text
/// matchesKeyword(search,
///                tool.name,
///                tool.description,                          // 英文源
///                localizedText(tool, locale)?.description,  // zh-CN 译名
///                (tool.agent_ids || []).join(" "))          // 智能体的 **id**
/// ```
///
/// 后两条容易看漏：一是两本描述**都**参与匹配，源在 useMemo 上方写死了「切换只改
/// 显示，不改关键词能搜到什么」；二是最后一条是 id 不是名字，`_agent_ids_by_tool`
/// 取的是 `agent.agent_id`。本端 `ToolSpec::agent_ids` 就是这个 join 的结果。
const TOOL_SEARCH_FIELDS: [&str; 4] = ["name", "description", "description_zh", "agent_ids"];

/// 四个值按表的顺序排好。参数是值而不是 `&ToolSpec`，因为 `ToolSpec` 借用的是
/// `'static` 字符串，夹具没法造一个；测试要能传一棵假的 id 列表进来，才能说清楚
/// 「匹配的是 id，不是名字」。
fn tool_fields(
    name: &str,
    description: &str,
    description_zh: &str,
    agent_ids: &[&str],
) -> Vec<(&'static str, String)> {
    TOOL_SEARCH_FIELDS
        .iter()
        .map(|field| match *field {
            "name" => (*field, name.to_string()),
            "description" => (*field, description.to_string()),
            "description_zh" => (*field, description_zh.to_string()),
            _ => (*field, agent_ids.join(" ")),
        })
        .collect()
}

fn tool_matches(keyword: &str, tool: &ToolSpec) -> bool {
    keyword_matches(
        keyword,
        &field_values(&tool_fields(
            tool.name,
            tool.description,
            tool.description_zh,
            tool.agent_ids,
        )),
    )
}

/// `PermissionRulesManager.jsx` is the only admin panel in the source that pages. The
/// constant is written there and nowhere else, so it is written once here.
const PERMISSION_PAGE_SIZE: usize = 10;

/// The whitelist filter reads two columns: `matchesKeyword(search, rule.tool,
/// rule.target)`. The target is the exact command or path, which is why a needle like
/// `test.py` is a useful thing to type.
fn permission_matches(keyword: &str, rule: &PermissionRule) -> bool {
    keyword_matches(keyword, &[&rule.tool, &rule.target])
}

/// The tool filter's chips, and which one a click lands on.
///
/// Clicking the active tool again goes back to "all", because the alternative — a
/// filter you can only leave by finding the "all" chip among twenty — is the reason
/// the source spends a whole `<select>` on this.
fn toggle_permission_tool(current: Option<&str>, clicked: &str) -> Option<String> {
    if current == Some(clicked) {
        None
    } else {
        Some(clicked.to_string())
    }
}

/// The filter after a reload: dropped when no rule names that tool any more.
///
/// This is the one place the port deliberately answers differently from the source.
/// The `.jsx` keeps `toolFilter` when a refresh removes the last rule of that tool, and
/// a `<select>` whose value has no option *displays the first option* — so the control
/// says "all" while the list still filters by a tool that no longer exists. Keeping the
/// filter would repeat that lie; the filter itself is untouched, only the control
/// stops pointing at nothing.
fn prune_permission_tool(tool: Option<&String>, rules: &[PermissionRule]) -> Option<String> {
    let name = tool?;
    rules
        .iter()
        .any(|rule| rule.tool == *name)
        .then(|| name.clone())
}

/// One render of the whitelist: the counts the tool filter offers, the rows that
/// survived the needle and the tool, and the page inside those rows.
///
/// `page` is 1-based and out of `Math.min(page, totalPages)`: the source keeps the raw
/// number in state and clamps only for display, so a list that shrank (a removal, a
/// refresh) leaves a page number past the end and the *view* is what moves back.
struct PermissionView<'a> {
    /// `(tool, count)` over **every** rule, sorted by name. The dropdown is built from
    /// the list rather than from the filtered rows, which is why a tool keeps its entry
    /// after a needle hides all of its rules.
    options: Vec<(&'a str, usize)>,
    matched: usize,
    total: usize,
    total_pages: usize,
    page: usize,
    rows: Vec<&'a PermissionRule>,
}

fn permission_view<'a>(
    rules: &'a [PermissionRule],
    keyword: &str,
    tool: Option<&str>,
    page: usize,
) -> PermissionView<'a> {
    let mut options: Vec<(&str, usize)> = Vec::new();
    for rule in rules {
        match options.iter_mut().find(|(name, _)| *name == rule.tool) {
            Some((_, count)) => *count += 1,
            None => options.push((rule.tool.as_str(), 1)),
        }
    }
    // `localeCompare`, not `<` — and on this alphabet they agree: a tool name is
    // lower-case ASCII and underscores, where ICU's default collation and byte order
    // give the same answer. `tool_options` in the fixture is what holds that; a tool
    // named `Bash` would sort before `bash` there and after it here.
    options.sort_by(|left, right| left.0.cmp(right.0));

    let filtered: Vec<&PermissionRule> = rules
        .iter()
        .filter(|rule| match tool {
            Some(name) => rule.tool == name,
            None => true,
        })
        .filter(|rule| permission_matches(keyword, rule))
        .collect();

    let total_pages = filtered.len().div_ceil(PERMISSION_PAGE_SIZE).max(1);
    // The source's `Math.min`. The low end cannot happen through the control (上一页
    // is disabled on page one and both filters reset to page one), and the port clamps
    // it back rather than reproducing `slice(-10, 0)` — an empty page 0 that no click
    // can reach.
    let page = page.clamp(1, total_pages);
    let start = (page - 1) * PERMISSION_PAGE_SIZE;
    let rows = filtered
        .iter()
        .skip(start)
        .take(PERMISSION_PAGE_SIZE)
        .copied()
        .collect();

    PermissionView {
        options,
        matched: filtered.len(),
        total: rules.len(),
        total_pages,
        page,
        rows,
    }
}

fn memory_type_label(kind: &str) -> &'static str {
    match kind {
        "feedback" => "工作反馈",
        "project" => "项目事实",
        "reference" => "外部资料",
        _ => "用户偏好",
    }
}

/// `datetime.now(UTC).isoformat()` with the `T` and offset taken off: the column is
/// a timestamp, not a machine field. Anything shorter than a timestamp is returned
/// as it came.
fn stamp_of(timestamp: &str) -> String {
    if timestamp.len() < 19 {
        return dash_if_empty(timestamp);
    }
    // Code points, not bytes: the value is an ISO timestamp today, but a sliced
    // string panics on a boundary, and this is a display helper.
    let head: String = timestamp.chars().take(19).collect();
    head.replace('T', " ")
}

fn join_or_dash(items: &[String]) -> String {
    if items.is_empty() {
        "-".to_string()
    } else {
        items.join(", ")
    }
}

fn count_or_dash(count: usize) -> String {
    if count == 0 {
        "-".to_string()
    } else {
        count.to_string()
    }
}

/// A UUID is 36 characters; the first eight identify it in the console and fit a
/// button. Code points rather than `&id[..8]`, because a hand-edited row can hold
/// anything and a byte slice would panic on a boundary.
fn short_id(id: &str) -> String {
    let head: String = id.chars().take(8).collect();
    if id.chars().count() > 8 {
        format!("{head}…")
    } else {
        head
    }
}

fn dash_if_empty(text: &str) -> String {
    if text.is_empty() {
        "-".to_string()
    } else {
        text.to_string()
    }
}

fn yes_no(flag: bool) -> String {
    if flag { "是" } else { "否" }.to_string()
}

/// `formatTokenCount` from `components/admin/shared.jsx`: whole thousands or
/// whole 1024s become `K`, anything else stays a raw number. A non-positive value
/// prints nothing there, and the surrounding cell supplies the "-".
fn token_count(value: i64) -> String {
    if value <= 0 {
        return "-".to_string();
    }
    if value % 1024 == 0 {
        format!("{}K", value / 1024)
    } else if value % 1000 == 0 {
        format!("{}K", value / 1000)
    } else {
        value.to_string()
    }
}

/// Clearing the turn selection also drops the log it loaded: a stale transcript
/// under a different conversation reads as if it belonged to that one.
fn clear_task_selection(shell: &mut Shell) {
    shell.selected_task = None;
    shell.events.clear();
    shell.events_scroll = ScrollHandle::default();
}

fn session_title(session: &Session) -> String {
    if session.name.is_empty() {
        "（未命名会话）".to_string()
    } else {
        session.name.clone()
    }
}

/// One clickable list row; `selected` is where the eye should land.
fn row(theme: &Theme, selected: bool) -> Div {
    v_flex()
        .gap_1()
        .p_2()
        .rounded_md()
        .border_1()
        .border_color(if selected { theme.primary } else { theme.border })
        .cursor_pointer()
}

fn pane_title(theme: &Theme, title: &'static str, count: usize) -> impl IntoElement {
    h_flex()
        .items_center()
        .justify_between()
        .pb_1()
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(title),
        )
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(count.to_string()),
        )
}

/// One log line: when, what kind, who, and the one sentence the event carries.
fn event_row(theme: &Theme, event: &EventMeta) -> Div {
    v_flex()
        .gap_1()
        // 同 ADR-049：`min-width: auto` 让这一行按 URL 的宽度撑开，外层再怎么
        // `overflow` 也只能硬切。链上每一层都要允许缩到 0，最后一层的省略号才有宽度可用。
        .min_w(px(0.))
        .px_2()
        .py_1()
        .rounded_md()
        .border_1()
        .border_color(theme.border)
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(clock_of(&event.timestamp)),
                )
                .child(
                    div()
                        .px_1()
                        .rounded_sm()
                        .border_1()
                        .border_color(theme.border)
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(event.category.clone()),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(event.source.clone()),
                ),
        )
        .child(
            // 事件标题里有整条 URL，而 URL 没有可断词的位置：不给它截断，它会把日志栏
            // 撑宽，再被栏位硬切在右缘（2026-12-13 深色走查 1:1 裁切看到的是半截字母，
            // 没有省略号，读的人不知道少了东西）。中间截断而不是结尾：这类文本的头
            // （协议与主机）和尾（文件名）都有信息，断在中间两边都留着。
            div()
                .text_sm()
                .min_w(px(0.))
                .whitespace_nowrap()
                .text_ellipsis_middle()
                .pr_2()
                .child(event.title.clone()),
        )
}

/// The clock half of a stored ISO timestamp (`2026-12-10T08:21:54.841204+00:00`).
fn clock_of(timestamp: &str) -> String {
    let time = timestamp.get(11..19).unwrap_or(timestamp);
    time.to_string()
}

fn stat_card(theme: &Theme, label: &'static str, value: usize) -> impl IntoElement {
    v_flex()
        .w(px(150.))
        .gap_1()
        .px_4()
        .py_3()
        .rounded_lg()
        .border_1()
        .border_color(theme.border)
        .child(div().text_2xl().child(value.to_string()))
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(label),
        )
}

/// The "运行环境" row: the three facts the web admin puts under the tiles —
/// health, workspace count, MCP server count.
fn system_panel(theme: &Theme, data: &OverviewData) -> impl IntoElement {
    h_flex()
        .gap_6()
        .px_4()
        .py_3()
        .rounded_lg()
        .border_1()
        .border_color(theme.border)
        .child(health_fact(theme, data.health))
        .child(fact(theme, "工作区", data.workspaces.len().to_string()))
        .child(fact(theme, "MCP 服务", data.mcp_servers.len().to_string()))
}

fn health_fact(theme: &Theme, health: Health) -> impl IntoElement {
    let color = match health {
        Health::Ok => theme.success,
        Health::Unavailable => theme.danger,
    };
    v_flex()
        .gap_1()
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child("服务状态"),
        )
        .child(div().text_sm().text_color(color).child(health.label()))
}

fn fact(theme: &Theme, label: &'static str, value: String) -> impl IntoElement {
    v_flex()
        .gap_1()
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(label),
        )
        .child(div().text_sm().child(value))
}

/// A button-shaped div.
///
/// The window already speaks in `status_badge` / `empty_note`; this is the
/// clickable member of that vocabulary. `danger` is for the one action that cannot
/// be undone.
fn action_button(theme: &Theme, label: &str, danger: bool) -> Div {
    let color = if danger { theme.red } else { theme.foreground };
    div()
        .px_3()
        .py_1()
        .rounded_md()
        .border_1()
        .border_color(if danger { theme.danger } else { theme.border })
        .text_xs()
        .text_color(color)
        .cursor_pointer()
        .child(label.to_string())
}

/// The one line that says whether this window may change anything.
///
/// Read-only is the normal state, so it gets the quiet colour; write mode names its
/// backup, because "I can write" is only reassuring if the copy exists and the user
/// knows where it is.
fn write_bar(
    theme: &Theme,
    writable: bool,
    backup: Option<&str>,
    error: Option<&str>,
) -> impl IntoElement {
    let (text, color) = match (error, writable) {
        (Some(error), _) => (error.to_string(), theme.red),
        (None, true) => (
            match backup {
                Some(path) => format!("可写模式 · 本次已备份到 {path}"),
                None => "可写模式".to_string(),
            },
            theme.success,
        ),
        (None, false) => (
            "只读模式 · 以 --write 启动（或设置 NGY_ALLOW_WRITE=1）才能修改".to_string(),
            theme.muted_foreground,
        ),
    };
    h_flex()
        .items_center()
        .gap_2()
        .px_3()
        .py_2()
        .rounded_md()
        .border_1()
        .border_color(theme.border)
        .bg(theme.muted)
        .child(div().text_xs().text_color(color).child(text))
}

fn section_title(theme: &Theme, title: &str, hint: &str) -> impl IntoElement {
    v_flex()
        .gap_1()
        .pt_2()
        .child(div().text_base().child(title.to_string()))
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(hint.to_string()),
        )
}

/// `SharedString` rather than `&'static str`: the memories search needs to name the
/// needle it found nothing for, and that sentence is built at paint time.
fn empty_note(theme: &Theme, text: impl Into<SharedString>) -> impl IntoElement {
    let text: SharedString = text.into();
    div()
        .p_4()
        .rounded_lg()
        .border_1()
        .border_color(theme.border)
        .text_sm()
        .text_color(theme.muted_foreground)
        .child(text)
}

/// One chip of the whitelist's tool filter. `tool: None` is the "all" chip, which is
/// drawn for the same reason the dropdown's empty option exists: it is the only way
/// back out of a filter.
fn permission_tool_chip(
    theme: &Theme,
    weak: WeakEntity<Shell>,
    tool: Option<String>,
    label: String,
    active: bool,
) -> AnyElement {
    div()
        .id(SharedString::from(match &tool {
            Some(name) => format!("permission-tool-{name}"),
            None => "permission-tool-all".to_string(),
        }))
        .px_2()
        .py_1()
        .rounded_md()
        .border_1()
        .border_color(if active { theme.primary } else { theme.border })
        .text_color(if active {
            theme.primary
        } else {
            theme.muted_foreground
        })
        .text_xs()
        .px_2()
        .cursor_pointer()
        .child(label)
        .click(theme, move |_, _, app| {
            let tool = tool.clone();
            let _ = weak.update(app, |this, cx| {
                let next = match &tool {
                    Some(name) => toggle_permission_tool(this.permission_tool.as_deref(), name),
                    None => None,
                };
                this.permission_tool = next;
                // A different filter is a different list, so it starts where the source
                // starts it: `changeToolFilter` sets page 1.
                this.permission_page = 1;
                cx.notify();
            });
        })
        .into_any_element()
}

/// One button of the pager: disabled at the ends rather than hidden, so the row does
/// not change width between the first page and the second.
fn permission_pager_button(
    theme: &Theme,
    weak: WeakEntity<Shell>,
    id: &'static str,
    label: &'static str,
    enabled: bool,
    delta: isize,
    total_pages: usize,
) -> AnyElement {
    let color = if enabled {
        theme.foreground
    } else {
        theme.muted_foreground
    };
    let mut button = div()
        .id(id)
        .px_3()
        .py_1()
        .rounded_md()
        .border_1()
        .border_color(theme.border)
        .text_xs()
        .text_color(color);
    // Only an enabled page is a target: the disabled one keeps the shape and drops
    // the hand, the way the source's `disabled` attribute does.
    if enabled {
        button = button.cursor_pointer();
    }
    button
        .child(label)
        .click(theme, move |_, _, app| {
            if !enabled {
                return;
            }
            let _ = weak.update(app, |this, cx| {
                this.permission_page = this
                    .permission_page
                    .saturating_add_signed(delta)
                    .clamp(1, total_pages);
                cx.notify();
            });
        })
        .into_any_element()
}

/// `permissionRulesPrev` / `permissionRulesPage` / `permissionRulesNext`, and the row
/// only exists when there is somewhere to go.
///
/// "页码 1 / 2" is the source's own wording — `permissionRulesPage` is the word `页码`,
/// printed before the numbers — and the label is copied rather than improved, the same
/// way `匹配 m/n` is.
fn permission_pager(
    theme: &Theme,
    weak: WeakEntity<Shell>,
    page: usize,
    total_pages: usize,
) -> AnyElement {
    h_flex()
        .items_center()
        .gap_3()
        .child(permission_pager_button(
            theme,
            weak.clone(),
            "permission-prev",
            "上一页",
            page > 1,
            -1,
            total_pages,
        ))
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(format!("页码 {page} / {total_pages}")),
        )
        .child(permission_pager_button(
            theme,
            weak,
            "permission-next",
            "下一页",
            page < total_pages,
            1,
            total_pages,
        ))
        .into_any_element()
}

/// One `ManagerSearch`, the shape the providers / models / MCP pages share: the box,
/// and `匹配 m/n` beside it.
///
/// The clear button is the input's own `cleanable`, because the text belongs to the
/// `InputState` — a second button writing `""` into it would be a second owner. Both
/// numbers for the same reason the source prints `matched/total`: a lone "3" cannot
/// say whether 3 is all of them.
fn manager_search_bar(
    theme: &Theme,
    input: &Entity<InputState>,
    matched: usize,
    total: usize,
) -> AnyElement {
    h_flex()
        .items_center()
        .gap_3()
        .child(div().w(px(320.)).child(Input::new(input).cleanable(true)))
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(format!("匹配 {matched}/{total}")),
        )
        .into_any_element()
}

/// `Div` rather than `impl IntoElement`: the overview attaches a click to it, and
/// an opaque return type cannot be asked for an id.
fn workspace_card(theme: &Theme, workspace: &Workspace) -> Div {
    v_flex()
        .w(px(300.))
        .gap_2()
        .p_4()
        .rounded_lg()
        .border_1()
        .border_color(theme.border)
        .child(
            div()
                .text_base()
                .whitespace_nowrap()
                .text_ellipsis()
                .pr_4()
                .child(workspace.name.clone()),
        )
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .whitespace_nowrap()
                .text_ellipsis()
                .pr_4()
                .child(workspace.root_path.clone()),
        )
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(format!("{} 个会话", workspace.session_count)),
        )
}

fn session_card(theme: &Theme, session: &Session, previews: Option<&Previews>) -> impl IntoElement {
    let preview = previews.map(Previews::query).unwrap_or_default();
    let line = if preview.is_empty() {
        "（暂无内容）".to_string()
    } else {
        shorten(&preview, 90)
    };
    v_flex()
        .w(px(300.))
        .gap_1()
        .p_3()
        .rounded_lg()
        .border_1()
        .border_color(theme.border)
        .child(
            div()
                .text_sm()
                .whitespace_nowrap()
                .text_ellipsis()
                .pr_4()
                .child(session.name.clone()),
        )
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .whitespace_nowrap()
                .text_ellipsis()
                .pr_4()
                .child(line),
        )
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(format!(
                    "{} 轮 · {}",
                    session.task_count,
                    date_of(&session.updated_at)
                )),
        )
}

/// The first `limit` characters, with an ellipsis when there is more. Counts code
/// points so a Chinese preview is not cut mid-character.
fn shorten(text: &str, limit: usize) -> String {
    let mut out: String = text.chars().take(limit).collect();
    if text.chars().count() > limit {
        out.push('…');
    }
    out
}

/// The date half of a stored `datetime.now(UTC).isoformat()` string.
fn date_of(timestamp: &str) -> String {
    timestamp.chars().take(10).collect()
}

impl Render for Shell {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        h_flex()
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(self.sidebar(cx))
            .child(self.body(cx))
    }
}

/// The labels the scheduled-task page derives. They are the half of that page no
/// fixture can hold: `next_run_at` is computed from the clock, and a status is a
/// mapping, not a value in a row.
#[cfg(test)]
mod schedule_labels {
    use super::*;

    fn schedule(cron: &str, enabled: bool) -> Schedule {
        Schedule {
            schedule_id: "s".to_string(),
            name: String::new(),
            cron: cron.to_string(),
            prompt: String::new(),
            agent_id: "build".to_string(),
            model_id: None,
            workspace_id: None,
            permission_mode: String::new(),
            enabled,
            recurring: true,
            last_fired: String::new(),
            last_run_at: None,
            created_at: String::new(),
            updated_at: String::new(),
        }
    }

    /// The three states the source distinguishes, and they must not collapse into
    /// one: paused is a decision, "never" is an expression that cannot fire, and a
    /// timestamp is the live answer.
    #[test]
    fn next_run_tells_paused_from_never() {
        assert_eq!(next_run_label(&schedule("0 9 * * *", false)), "已暂停");
        assert_eq!(next_run_label(&schedule("0 9 31 2 *", true)), "从未");
        assert_eq!(next_run_label(&schedule("不是 cron", true)), "表达式无效");
        let next = next_run_label(&schedule("0 9 * * *", true));
        assert_eq!(next.len(), "2026-12-11 09:00:00".len(), "{next}");
        assert!(next.starts_with("20"), "{next}");
    }

    /// `getTaskStatusText` + `normalizeTaskStatus`: a stored status with odd casing
    /// has to read like the canonical one rather than as "未知".
    #[test]
    fn statuses_read_like_the_source() {
        assert_eq!(task_status_label("waiting"), "等待你的输入");
        assert_eq!(task_status_label(" In_Progress "), "处理中");
        assert_eq!(task_status_label("nonsense"), "未知");
        assert_eq!(trigger_label("manual"), "手动触发");
        assert_eq!(trigger_label("something"), "定时触发");
        assert_eq!(permission_mode_label("auto_approve"), "自动批准");
        // Unknown values are shown as themselves, not blanked.
        assert_eq!(permission_mode_label("custom"), "custom");
    }
}

/// The tools page's two backend panels: the parts no fixture can hold. The values
/// come from `web_backends.json`; what is left is how a secret is described and which
/// backends claim to need no key.
#[cfg(test)]
mod network_panels {
    use super::*;

    #[test]
    fn keys_are_described_not_printed() {
        assert_eq!(masked_key(""), "未配置");
        assert_eq!(masked_key("sk-1"), "已配置（4 字符）");
        // Code points, not bytes: a key is ASCII, but the count is shown to a person
        // and a byte count would say 6 for two characters.
        assert_eq!(masked_key("密钥"), "已配置（2 字符）");
    }

    /// The tables are also the loader's allow-list, and the panel prints labels from
    /// them — a missing label would show a bare id where the dropdown shows a name.
    /// Exactly one backend per table is keyless: that is the one the loader can fall
    /// back to when a stored row names something unknown.
    #[test]
    fn every_offered_backend_has_a_label_and_one_is_keyless() {
        for table in [&dao_rs::SEARCH_PROVIDERS[..], &dao_rs::FETCH_PROVIDERS[..]] {
            for spec in table {
                assert!(!spec.label.is_empty(), "{}", spec.name);
            }
            let keyless: Vec<&str> = table
                .iter()
                .filter(|spec| !spec.needs_key)
                .map(|spec| spec.name)
                .collect();
            assert_eq!(keyless.len(), 1, "{keyless:?}");
        }
        assert_eq!(
            dao_rs::provider_spec(&dao_rs::SEARCH_PROVIDERS, "duckduckgo").map(|spec| spec.needs_key),
            Some(false)
        );
        assert_eq!(
            dao_rs::provider_spec(&dao_rs::FETCH_PROVIDERS, "builtin").map(|spec| spec.needs_key),
            Some(false)
        );
    }
}

/// The memories search box, judged against the JavaScript it replaces.
///
/// The filter runs in the browser in the source app (`matchesKeyword` over the
/// list already loaded), so the oracle cannot be a Python loader: `gen_memory_search.mjs`
/// evaluates the two .jsx declarations and records what they returned for the same
/// 19 real notes. Five scopes times 28 needles, including an empty needle, a
/// whitespace-only one, and needles that would be a pattern in a regex engine.
#[cfg(test)]
mod memory_search {
    use super::*;

    fn fixture() -> serde_json::Value {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("dao-rs")
            .join("fixtures")
            .join("memory_search.json");
        let text = std::fs::read_to_string(path).expect("dao-rs/fixtures/memory_search.json");
        serde_json::from_str(&text).expect("fixture is JSON")
    }

    /// The fixture records what the five fields held; the search reads no other
    /// column, so the timestamps are left empty rather than invented.
    fn memory_from(value: &serde_json::Value) -> Memory {
        let text = |field: &str| value[field].as_str().unwrap_or_default().to_string();
        Memory {
            memory_id: text("memory_id"),
            name: text("name"),
            kind: text("type"),
            description: text("description"),
            body: text("body"),
            source_task_id: String::new(),
            created_at: String::new(),
            updated_at: String::new(),
        }
    }

    #[test]
    fn keyword_results_match_the_javascript() {
        let fixture = fixture();
        let memories: Vec<Memory> = fixture["memories"]
            .as_array()
            .expect("memories")
            .iter()
            .map(memory_from)
            .collect();

        // The scope ids and their field lists come from the fixture, not from the
        // enum, so a scope added on one side and not the other fails here rather
        // than silently reading the wrong column.
        let scopes = fixture["scopes"].as_array().expect("scopes");
        assert_eq!(scopes.len(), MemoryScope::OPTIONS.len());
        for (scope, recorded) in MemoryScope::OPTIONS.iter().zip(scopes) {
            assert_eq!(scope.0.id(), recorded["id"].as_str().unwrap_or(""));
            let fields: Vec<&str> = recorded["fields"]
                .as_array()
                .expect("fields")
                .iter()
                .map(|field| field.as_str().unwrap_or(""))
                .collect();
            assert_eq!(scope.0.field_names(), fields.as_slice(), "scope {}", scope.0.id());
        }

        let mut seen = 0;
        for case in fixture["cases"].as_array().expect("cases") {
            let keyword = case["keyword"].as_str().expect("keyword");
            let scope = MemoryScope::from_id(case["scope"].as_str().expect("scope"));
            let expected: Vec<&str> = case["hits"]
                .as_array()
                .expect("hits")
                .iter()
                .map(|hit| hit.as_str().unwrap_or(""))
                .collect();
            let got: Vec<&str> = memories
                .iter()
                .filter(|memory| memory_matches(keyword, scope, memory))
                .map(|memory| memory.memory_id.as_str())
                .collect();
            assert_eq!(
                got,
                expected,
                "keyword {keyword:?} scope {}",
                case["scope"].as_str().unwrap_or("")
            );
            seen += 1;
        }
        assert_eq!(seen, fixture["keywords"].as_array().expect("keywords").len()
            * MemoryScope::OPTIONS.len());
    }

    /// A scope id the enum does not know falls back to `all`, which is what the
    /// dropdown does when its stored value is gone: it selects the first option.
    #[test]
    fn unknown_scope_ids_fall_back_to_all() {
        for id in ["", "NAME", "kind", " title "] {
            assert_eq!(MemoryScope::from_id(id), MemoryScope::All, "{id:?}");
        }
        for (scope, _) in MemoryScope::OPTIONS {
            assert_eq!(MemoryScope::from_id(scope.id()), scope);
        }
    }

    /// The task button shows eight characters so a UUID does not set the row's
    /// width. A byte slice would panic on the multibyte case below.
    #[test]
    fn short_ids_count_characters_not_bytes() {
        assert_eq!(short_id("7f3329d4-099c-40bf-b940-41f8d9b8d7ba"), "7f3329d4…");
        assert_eq!(short_id("abc"), "abc");
        assert_eq!(short_id(""), "");
        assert_eq!(short_id("记忆任务标识"), "记忆任务标识");
        assert_eq!(short_id("记忆任务标识abc"), "记忆任务标识ab…");
    }
}

/// The skills page's search box, judged against the JavaScript it replaces.
///
/// The same oracle as the memories box: the source filters in the browser, so
/// `gen_skill_search.mjs` pulls `matchesKeyword` and `SkillManager.jsx`'s
/// `SEARCH_SCOPE_FIELDS` out of the .jsx by text, evaluates them in node, and records
/// what they returned for the 28 skills the real scanner found on this machine. Four
/// scopes times 32 needles — the empty one, a whitespace-only one, case-only
/// differences, a needle that lives only in a description, one that lives only in a
/// path, a folder name two roots share, and text that would be a pattern in a regex
/// engine but is plain here.
#[cfg(test)]
mod skill_search {
    use super::*;
    use std::path::PathBuf;

    fn fixture() -> serde_json::Value {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("dao-rs")
            .join("fixtures")
            .join("skill_search.json");
        let text = std::fs::read_to_string(path).expect("dao-rs/fixtures/skill_search.json");
        serde_json::from_str(&text).expect("fixture is JSON")
    }

    fn skill_from(value: &serde_json::Value) -> Skill {
        let text = |field: &str| value[field].as_str().unwrap_or_default().to_string();
        Skill {
            name: text("name"),
            display_name: text("display_name"),
            description: text("description"),
            path: text("path"),
            root: text("root"),
        }
    }

    fn corpus(fixture: &serde_json::Value) -> Vec<Skill> {
        fixture["skills"]
            .as_array()
            .expect("skills")
            .iter()
            .map(skill_from)
            .collect()
    }

    #[test]
    fn keyword_results_match_the_javascript() {
        let fixture = fixture();
        let skills = corpus(&fixture);

        // The scope ids and their field lists come from the fixture, not from the
        // enum, so a scope added on one side and not the other fails here rather than
        // silently reading the wrong field.
        let scopes = fixture["scopes"].as_array().expect("scopes");
        assert_eq!(scopes.len(), SkillScope::OPTIONS.len());
        for (scope, recorded) in SkillScope::OPTIONS.iter().zip(scopes) {
            assert_eq!(scope.0.id(), recorded["id"].as_str().unwrap_or(""));
            let fields: Vec<&str> = recorded["fields"]
                .as_array()
                .expect("fields")
                .iter()
                .map(|field| field.as_str().unwrap_or(""))
                .collect();
            assert_eq!(
                scope.0.field_names(),
                fields.as_slice(),
                "scope {}",
                scope.0.id()
            );
        }

        let mut seen = 0;
        for case in fixture["cases"].as_array().expect("cases") {
            let keyword = case["keyword"].as_str().expect("keyword");
            let scope = SkillScope::from_id(case["scope"].as_str().expect("scope"));
            let expected: Vec<&str> = case["hits"]
                .as_array()
                .expect("hits")
                .iter()
                .map(|hit| hit.as_str().unwrap_or(""))
                .collect();
            let got: Vec<&str> = skills
                .iter()
                .filter(|skill| skill_matches(keyword, scope, skill))
                .map(|skill| skill.path.as_str())
                .collect();
            assert_eq!(
                got,
                expected,
                "keyword {keyword:?} scope {}",
                case["scope"].as_str().unwrap_or("")
            );
            seen += 1;
        }
        assert_eq!(
            seen,
            fixture["keywords"].as_array().expect("keywords").len() * SkillScope::OPTIONS.len()
        );
    }

    /// A scope id the enum does not know falls back to `all`, which is what a chip row
    /// does when its stored value is gone: it falls back to the first option.
    #[test]
    fn unknown_scope_ids_fall_back_to_all() {
        for id in ["", "NAME", "root", " path "] {
            assert_eq!(SkillScope::from_id(id), SkillScope::All, "{id:?}");
        }
        for (scope, _) in SkillScope::OPTIONS {
            assert_eq!(SkillScope::from_id(scope.id()), scope);
        }
    }

    /// `all` lists `root`, and every scanned path is that root plus the folder — so
    /// the field can never change an answer. Pinned rather than dropped: the day the
    /// scanner produces a path outside its root, this fails and the `all` list has to
    /// be read again.
    #[test]
    fn the_root_field_cannot_change_an_answer() {
        let fixture = fixture();
        let skills = corpus(&fixture);
        assert!(!skills.is_empty());
        for skill in &skills {
            assert!(
                skill.path.starts_with(&skill.root),
                "{} is not under {}",
                skill.path,
                skill.root
            );
        }
        for case in fixture["cases"].as_array().expect("cases") {
            let keyword = case["keyword"].as_str().expect("keyword");
            for skill in &skills {
                let with_root = skill_matches(keyword, SkillScope::All, skill);
                let without_root = keyword_matches(
                    keyword,
                    &[
                        skill.display_name.as_str(),
                        skill.name.as_str(),
                        skill.description.as_str(),
                        skill.path.as_str(),
                    ],
                );
                assert_eq!(with_root, without_root, "{keyword:?} {}", skill.path);
            }
        }
    }
}

/// The three manager tables' search boxes, judged against the JavaScript they replace.
///
/// `gen_manager_search.py` is the only generator here that needs both halves: the rows
/// come from the three real list routes on a seeded temporary database, and the filter
/// is the real `matchesKeyword` run in node over the real argument list. That argument
/// list is the interesting part — dropping `protocol` or `base_url` from it changes no
/// code, only which rows a person can find — so the fixture records it per page and
/// this test compares it to the constant the page filters with.
#[cfg(test)]
mod manager_search {
    use super::*;
    use std::path::PathBuf;

    fn fixture() -> serde_json::Value {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("dao-rs")
            .join("fixtures")
            .join("manager_search.json");
        let text = std::fs::read_to_string(path).expect("dao-rs/fixtures/manager_search.json");
        serde_json::from_str(&text).expect("fixture is JSON")
    }

    fn text(value: &serde_json::Value, field: &str) -> String {
        value[field].as_str().unwrap_or_default().to_string()
    }

    /// Only the columns the filter reads are recorded; the rest are given the values a
    /// row with no data would have, because inventing them would suggest the test
    /// checks them.
    fn provider_from(value: &serde_json::Value) -> Provider {
        Provider {
            provider_id: text(value, "provider_id"),
            name: text(value, "name"),
            protocol: text(value, "protocol"),
            base_url: text(value, "base_url"),
            rpm_limit: 0,
            model_count: 0,
            created_at: String::new(),
            updated_at: String::new(),
        }
    }

    fn model_from(value: &serde_json::Value) -> Model {
        Model {
            model_id: text(value, "model_id"),
            name: text(value, "name"),
            provider_id: String::new(),
            provider_name: text(value, "provider_name"),
            protocol: text(value, "protocol"),
            base_url: text(value, "base_url"),
            supports_tool_calls: false,
            supports_image_input: false,
            thinking_mode: false,
            max_input_tokens: 0,
            max_output_tokens: 0,
            created_at: String::new(),
            updated_at: String::new(),
        }
    }

    fn server_from(value: &serde_json::Value) -> McpServer {
        McpServer {
            mcp_id: text(value, "mcp_id"),
            name: text(value, "name"),
            description: text(value, "description"),
            transport: text(value, "transport"),
            target: text(value, "target"),
            created_at: String::new(),
            updated_at: String::new(),
        }
    }

    fn strings(value: &serde_json::Value) -> Vec<String> {
        value
            .as_array()
            .expect("an array")
            .iter()
            .map(|item| item.as_str().unwrap_or("").to_string())
            .collect()
    }

    #[test]
    fn filters_match_the_javascript() {
        let fixture = fixture();
        let keywords = strings(&fixture["keywords"]);
        assert!(!keywords.is_empty());

        let mut providers: Vec<Provider> = Vec::new();
        let mut models: Vec<Model> = Vec::new();
        let mut servers: Vec<McpServer> = Vec::new();
        let mut seen = 0;

        for page in fixture["pages"].as_array().expect("pages") {
            let name = page["page"].as_str().expect("page");
            let rows = page["rows"].as_array().expect("rows");
            let expected_fields: &[&str] = match name {
                "providers" => &PROVIDER_SEARCH_FIELDS,
                "models" => &MODEL_SEARCH_FIELDS,
                "mcp" => &MCP_SEARCH_FIELDS,
                other => panic!("unknown page {other}"),
            };
            let recorded: Vec<String> = strings(&page["fields"]);
            assert_eq!(
                expected_fields,
                recorded.as_slice(),
                "{name}: the argument list the source passes, in its order"
            );

            match name {
                "providers" => providers = rows.iter().map(provider_from).collect(),
                "models" => models = rows.iter().map(model_from).collect(),
                _ => servers = rows.iter().map(server_from).collect(),
            }
            assert!(!rows.is_empty(), "{name}: the fixture carries the rows too");

            for case in page["cases"].as_array().expect("cases") {
                let keyword = case["keyword"].as_str().expect("keyword");
                let expected = strings(&case["hits"]);
                let hits: Vec<String> = match name {
                    "providers" => providers
                        .iter()
                        .filter(|provider| provider_matches(keyword, provider))
                        .map(|provider| provider.provider_id.clone())
                        .collect(),
                    "models" => models
                        .iter()
                        .filter(|model| model_matches(keyword, model))
                        .map(|model| model.model_id.clone())
                        .collect(),
                    _ => servers
                        .iter()
                        .filter(|server| mcp_matches(keyword, server))
                        .map(|server| server.mcp_id.clone())
                        .collect(),
                };
                assert_eq!(hits, expected, "{name} {keyword:?}");
                seen += 1;
            }
        }

        assert_eq!(
            seen,
            keywords.len() * fixture["pages"].as_array().expect("pages").len()
        );
    }

    /// An empty or blank needle matches every row, on all three pages — which is what
    /// makes clearing the box the same thing as not searching.
    #[test]
    fn a_blank_needle_keeps_every_row() {
        let fixture = fixture();
        let mut checked = 0;
        for page in fixture["pages"].as_array().expect("pages") {
            let rows = page["rows"].as_array().expect("rows");
            for case in page["cases"].as_array().expect("cases") {
                let keyword = case["keyword"].as_str().expect("keyword");
                if !keyword.trim().is_empty() {
                    continue;
                }
                assert_eq!(strings(&case["hits"]).len(), rows.len(), "{keyword:?}");
                checked += 1;
            }
        }
        assert!(
            checked >= 6,
            "the fixture carries the empty and the blank needle on every page"
        );
    }
}

/// 黑名单表单的两级联动，比对的是源里三个表达式的返回值。
///
/// 夹具 `deny_form.json` 由 `dao-rs/fixtures/gen_deny_form.mjs` 生成：把
/// `DenyListManager.jsx` 里的状态块（`toolNames` … `parameterNames`）、`chooseTool`
/// 闭包、以及参数行里那段 `fieldChoices` 三元表达式按文本切出来，在 node 里注入
/// 每一例的初值跑一遍。工具行来自 `tools.json`，也就是真注册表的 dump。
///
/// 两件只在对照里才看得见的事：
/// - **参数名不看匹配方式**：`selectedTool` 只按 `toolNames.includes(tool)` 找，
///   所以正则模式下打一个恰好等于注册名的模式（`grep`）仍会给出它的参数名；
/// - **不认识的名字不丢**：两个选择器都把当前值排在列表最前面 —— 切回精确匹配时
///   不会把刚打的模式改写掉，手改过的文件里那条名字也不会被静默抹掉。
#[cfg(test)]
mod deny_form {
    use super::*;
    use std::path::PathBuf;

    fn fixture() -> serde_json::Value {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("dao-rs")
            .join("fixtures")
            .join("deny_form.json");
        let text = std::fs::read_to_string(path).expect("dao-rs/fixtures/deny_form.json");
        serde_json::from_str(&text).expect("fixture is JSON")
    }

    fn strings(value: &serde_json::Value) -> Vec<String> {
        value
            .as_array()
            .expect("an array")
            .iter()
            .map(|item| item.as_str().unwrap_or("").to_string())
            .collect()
    }

    fn tool_names() -> Vec<&'static str> {
        dao_rs::TOOLS.iter().map(|tool| tool.name).collect()
    }

    fn declared(tool: &str) -> Vec<String> {
        deny_parameter_names(tool)
            .iter()
            .map(|param| param.name.to_string())
            .collect()
    }

    /// 每一例：工具与匹配方式 → 选择器里有什么、给不给选择器、参数名是什么。
    #[test]
    fn the_pickers_offer_what_the_source_offered() {
        let fixture = fixture();
        let names = tool_names();
        let mut checked = 0;
        for case in fixture["parameter_cases"].as_array().expect("cases") {
            let tool = case["tool"].as_str().expect("tool");
            let kind = case["tool_match"].as_str().expect("tool_match");
            let choices = deny_tool_choices(tool, &names);
            assert_eq!(choices, strings(&case["tool_choices"]), "{tool:?} {kind}");
            assert_eq!(
                deny_pick_tool(kind, &choices),
                case["pick_tool"].as_bool().expect("pick_tool"),
                "{tool:?} {kind}"
            );
            assert_eq!(
                declared(tool),
                strings(&case["parameter_names"]),
                "{tool:?} {kind}"
            );
            checked += 1;
        }
        assert_eq!(checked, 72, "32 个工具 × 2 种匹配 + 4 个模式 × 2");
    }

    /// 参数行的选择器：声明的名字按声明顺序；未声明的名字排在最前，不消失。
    #[test]
    fn an_undeclared_argument_stays_in_the_list() {
        let fixture = fixture();
        let ghost = fixture["ghost_field"].as_str().expect("ghost_field");
        let mut ghosts = 0;
        for case in fixture["field_cases"].as_array().expect("cases") {
            let tool = case["tool"].as_str().expect("tool");
            let field = case["field"].as_str().expect("field");
            let got = deny_field_choices(field, deny_parameter_names(tool));
            assert_eq!(got, strings(&case["field_choices"]), "{tool} {field:?}");
            if field == ghost {
                if deny_parameter_names(tool).is_empty() {
                    // 没有 schema 的工具连当前值都不提供：那个字段是一个文本框。
                    assert!(got.is_empty(), "{tool}");
                } else {
                    ghosts += 1;
                    assert_eq!(got.first().map(String::as_str), Some(ghost), "{tool}");
                }
            }
        }
        assert!(ghosts >= 30, "每个带参数的工具都记了一例未声明的名字");
    }

    /// 选一个工具会把新工具不认识的参数名清掉——就地清空，不删行。
    #[test]
    fn picking_a_tool_clears_the_names_it_does_not_declare() {
        let fixture = fixture();
        let mut blanked = 0;
        for case in fixture["prune_cases"].as_array().expect("cases") {
            let target = case["to_tool"].as_str().expect("to_tool");
            let fields = strings(&case["fields"]);
            let expected = strings(&case["fields_after"]);
            let got = deny_prune_fields(&fields, deny_parameter_names(target));
            assert_eq!(got, expected, "{target}");
            assert_eq!(got.len(), fields.len(), "行数不变：{target}");
            if got.iter().any(String::is_empty) {
                blanked += 1;
            }
        }
        assert!(blanked >= 30, "夹具里绝大多数目标工具都会清掉至少一行");
    }

    /// 新工具一个参数都不声明时，行**原样**留着。
    ///
    /// 这是源里那个提前 `return`。看起来更顺的写法是「一行都不对，那就全清」，
    /// 但那会把操作者刚填的条件抹掉，而且切回原工具时拿不回来 —— 夹具里
    /// `task_list`（零参数）和未注册的名字都属于这一支。
    #[test]
    fn a_tool_without_a_schema_leaves_the_rows_alone() {
        let fields = vec![
            "todos".to_string(),
            "ghost_argument".to_string(),
            String::new(),
        ];
        assert_eq!(deny_prune_fields(&fields, &[]), fields);
        // A one-argument schema, to say "this name is not declared here": the answer
        // must not depend on the rest of that tool's schema.
        let path_only = [ToolParam {
            name: "path",
            ty: "string",
            required: true,
            description: "",
        }];
        assert_eq!(
            deny_prune_fields(&["todos".to_string()], &path_only),
            vec![String::new()],
            "有 schema 时照常清"
        );

        // 夹具里每一条「目标工具没有 schema」的例子都必须是原样；反过来不成立 ——
        // 切回同一个工具时，字段本来就全都声明过，也原样。
        let fixture = fixture();
        let mut untouched = 0;
        for case in fixture["prune_cases"].as_array().expect("cases") {
            let target = case["to_tool"].as_str().expect("to_tool");
            if !deny_parameter_names(target).is_empty() {
                continue;
            }
            assert_eq!(
                strings(&case["fields_after"]),
                strings(&case["fields"]),
                "{target}"
            );
            untouched += 1;
        }
        assert!(untouched >= 3, "task_list 与未注册的名字都在夹具里");
    }

    /// 两处「顺手优化」会弄错的地方，以及夹具对它们的说法。
    #[test]
    fn the_two_places_a_tidy_reading_is_wrong() {
        let names = tool_names();
        let ghost = "web_";

        // 一：未注册的名字排在最前，注册名一个不多一个不少。
        let choices = deny_tool_choices(ghost, &names);
        assert_eq!(choices.len(), names.len() + 1);
        assert_eq!(choices.first().map(String::as_str), Some(ghost));
        assert_eq!(
            deny_tool_choices("grep", &names),
            names.iter().map(|n| n.to_string()).collect::<Vec<_>>()
        );
        assert_eq!(
            deny_tool_choices("", &names),
            names.iter().map(|n| n.to_string()).collect::<Vec<_>>(),
            "空串不是名字，不往列表里插"
        );

        // 二：正则模式关掉的是**工具选择器**，不是参数名。
        assert!(!deny_pick_tool("regex", &choices));
        assert!(declared("grep").contains(&"pattern".to_string()));
        assert!(declared(ghost).is_empty(), "没注册的名字没有 schema");
    }
}

/// 工具页的搜索，比对的是源里 `const filtered = useMemo(...)` 的返回值。
///
/// 夹具由 `dao-rs/fixtures/gen_tool_search.py` 生成：行来自真路由 `GET /api/tools`
/// （跑在真库的**副本**上，副本保 id，所以与 `tools.json` 是同一批行），过滤器是
/// node 求值的真 `.jsx`（`matchesKeyword` 抽自 `shared.jsx`，`localizedText` 抽自
/// `toolMeta.js`，`locale` 读真的 `zh-CN.json`）。
///
/// 四列里有两条容易读漏的事实，这里各有一句话钉住：
/// - 两种语言的描述**都**参与匹配，语言开关只改显示；
/// - 最后一列是智能体的 **id**，不是名字——所以按名字搜不到（夹具里 `学习` 0 条）。
#[cfg(test)]
mod tool_search {
    use super::*;
    use std::path::PathBuf;

    fn fixture() -> serde_json::Value {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("dao-rs")
            .join("fixtures")
            .join("tool_search.json");
        let text = std::fs::read_to_string(path).expect("dao-rs/fixtures/tool_search.json");
        serde_json::from_str(&text).expect("fixture is JSON")
    }

    fn strings(value: &serde_json::Value) -> Vec<String> {
        value
            .as_array()
            .expect("an array")
            .iter()
            .map(|item| item.as_str().unwrap_or("").to_string())
            .collect()
    }

    fn hits(keyword: &str) -> Vec<String> {
        dao_rs::TOOLS
            .iter()
            .filter(|tool| tool_matches(keyword, tool))
            .map(|tool| tool.name.to_string())
            .collect()
    }

    #[test]
    fn filters_match_the_javascript() {
        let fixture = fixture();

        let fields: Vec<String> = TOOL_SEARCH_FIELDS.iter().map(|f| f.to_string()).collect();
        assert_eq!(strings(&fixture["fields"]), fields, "the four arguments");

        // 夹具的行来自真路由，catalog 来自同一次 dump：两边必须是同一批行，否则
        // 下面逐例比对的就是两份不同的数据。
        let rows = fixture["rows"].as_array().expect("rows");
        assert_eq!(rows.len(), dao_rs::TOOLS.len(), "tool count");
        for (index, row) in rows.iter().enumerate() {
            let tool = &dao_rs::TOOLS[index];
            assert_eq!(tool.name, row["name"].as_str().expect("name"));
            assert_eq!(
                tool.description,
                row["description_en"].as_str().expect("description_en"),
                "{} english",
                tool.name
            );
            assert_eq!(
                tool.description_zh,
                row["description_zh"].as_str().expect("description_zh"),
                "{} translation",
                tool.name
            );
            let ids: Vec<String> = tool.agent_ids.iter().map(|id| id.to_string()).collect();
            assert_eq!(ids, strings(&row["agent_ids"]), "{} agent_ids", tool.name);
        }

        let cases = fixture["cases"].as_array().expect("cases");
        assert!(!cases.is_empty(), "the fixture must carry cases");
        for case in cases {
            let keyword = case["keyword"].as_str().expect("keyword");
            assert_eq!(hits(keyword), strings(&case["hits"]), "{keyword:?}");
        }
    }

    #[test]
    fn a_blank_needle_keeps_every_row() {
        for keyword in ["", "   ", "\t\n "] {
            assert_eq!(
                hits(keyword).len(),
                dao_rs::TOOLS.len(),
                "{keyword:?} should keep all rows"
            );
        }
    }

    /// 去掉一列重算：至少有一个例子的答案会变。这条不做，`TOOL_SEARCH_FIELDS` 里
    /// 多写一个标签、`tool_fields` 里漏接一个值，都不会有人发现。
    #[test]
    fn every_column_changes_an_answer() {
        let fixture = fixture();
        let cases = fixture["cases"].as_array().expect("cases");

        for field in TOOL_SEARCH_FIELDS {
            let changed = cases.iter().any(|case| {
                let keyword = case["keyword"].as_str().expect("keyword");
                let all = hits(keyword);
                let without: Vec<String> = dao_rs::TOOLS
                    .iter()
                    .filter(|tool| {
                        let kept: Vec<(&'static str, String)> = tool_fields(
                            tool.name,
                            tool.description,
                            tool.description_zh,
                            tool.agent_ids,
                        )
                        .into_iter()
                        .filter(|(label, _)| *label != field)
                        .collect();
                        keyword_matches(keyword, &field_values(&kept))
                    })
                    .map(|tool| tool.name.to_string())
                    .collect();
                all != without
            });
            assert!(changed, "dropping {field:?} changed no answer");
        }
    }

    /// 两处容易读漏的事实，用一条行在这里写一遍：语言开关只改显示，两种语言都在
    /// 被搜的语料里；智能体列装的是 id，按名字搜不到。
    #[test]
    fn the_toggle_changes_the_text_not_the_needles() {
        let tool = dao_rs::TOOLS
            .iter()
            .find(|tool| tool.name == "todo_write")
            .expect("todo_write is in the catalog");

        // 开关两态：中文 / 英文，各是各的文本。
        assert_eq!(tool.shown_description(false), tool.description_zh);
        assert_eq!(tool.shown_description(true), tool.description);
        assert_ne!(tool.description, tool.description_zh);

        // 两种语言的词都能搜到，与开关无关。`durable` 只在英文源里，
        // `有序清单` 只在中文里——各挑一个，就不是「碰巧两边都有」。
        assert!(tool_matches("有序清单", tool), "中文描述里的词");
        let memory_save = dao_rs::TOOLS
            .iter()
            .find(|tool| tool.name == "memory_save")
            .expect("memory_save is in the catalog");
        assert!(tool_matches("durable", memory_save), "只在英文源里的词");
        assert!(tool_matches("Create", tool), "英文描述里的词");

        // 没有译名的工具，两态都显示英文（真目录 32/32 都有译名，所以造一条）。
        let bare = ToolSpec {
            name: "bare",
            description: "English only",
            description_zh: "",
            permission: "none",
            scopes: &[],
            category: "other",
            has_preview: false,
            source: "",
            params: &[],
            empty_schema_json: None,
            agent_ids: &[],
        };
        assert_eq!(bare.shown_description(false), "English only");
        assert_eq!(bare.shown_description(true), "English only");

        // 智能体列是 id：传 id 能中，传名字不中。
        let fields = tool_fields("grep", "Search file contents", "搜索文件内容", &["plan"]);
        let values = field_values(&fields);
        assert!(keyword_matches("plan", &values));
        assert!(!keyword_matches("学习", &values), "名字不在任何一列");
        assert!(hits("学习").is_empty(), "源也是 0 条：名字不是可搜的那一列");
    }
}

/// 工具详情（只读的那半页），比对的是源对话框上半截印出来的每一句话。
///
/// 夹具 `tool_detail.json` 由 `dao-rs/fixtures/gen_tool_detail.mjs` 生成：行来自
/// `tools.json`（真路由 `GET /api/tools` 在真库副本上的输出），文本由源自己的表达式
/// 算出来——`normalizeParameters` 与 `ParamSchema`（`AgentDetail.jsx`）、
/// `ToolDescription`（`ToolDetailBody.jsx`）、`permissionLabel` / `scopeSummary` /
/// `localizedText`（`toolMeta.js`），语言表读真的 `zh-CN.json`。
///
/// 对话框下半截是测试输入与执行，需要工具运行时，不在这一轮：这里没有一条断言碰
/// 输入框、`buildArguments` 或 `/api/tools/{name}/test`。
#[cfg(test)]
mod tool_detail {
    use super::*;
    use std::path::PathBuf;

    fn fixture() -> serde_json::Value {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("dao-rs")
            .join("fixtures")
            .join("tool_detail.json");
        let text = std::fs::read_to_string(path).expect("dao-rs/fixtures/tool_detail.json");
        serde_json::from_str(&text).expect("fixture is JSON")
    }

    fn cases(fixture: &serde_json::Value) -> &Vec<serde_json::Value> {
        fixture["cases"].as_array().expect("cases")
    }

    fn case<'a>(fixture: &'a serde_json::Value, name: &str) -> &'a serde_json::Value {
        cases(fixture)
            .iter()
            .find(|case| case["name"] == name)
            .unwrap_or_else(|| panic!("{name} is in tool_detail.json"))
    }

    fn tool(name: &str) -> &'static ToolSpec {
        dao_rs::TOOLS
            .iter()
            .find(|tool| tool.name == name)
            .unwrap_or_else(|| panic!("{name} is in TOOLS"))
    }

    fn strings(value: &serde_json::Value) -> Vec<String> {
        value
            .as_array()
            .expect("an array")
            .iter()
            .map(|item| item.as_str().unwrap_or("").to_string())
            .collect()
    }

    /// 一个能过 `enabled_by` 的智能体：`None` 是全选，`Some([])` 是一个都不选。
    fn agent(name: &str, tool_names: Option<Vec<String>>) -> Agent {
        Agent {
            agent_id: format!("id-{name}"),
            name: name.to_string(),
            icon: String::new(),
            description: String::new(),
            system_prompt: String::new(),
            tool_names,
            skill_names: Vec::new(),
            mcp_servers: Vec::new(),
            is_builtin: false,
            created_at: "2026-01-01 00:00:00".to_string(),
            updated_at: "2026-01-01 00:00:00".to_string(),
        }
    }

    /// 五条元信息与描述的两态，逐字等于源。
    #[test]
    fn the_metadata_and_description_are_the_dialog_texts() {
        let fixture = fixture();
        assert_eq!(
            cases(&fixture).len(),
            dao_rs::TOOLS.len(),
            "每一行工具都有一例"
        );
        for case in cases(&fixture) {
            let name = case["name"].as_str().expect("name");
            let spec = tool(name);
            assert_eq!(
                permission_label(spec.permission),
                case["permission"].as_str().expect("permission"),
                "{name} 权限门禁"
            );
            assert_eq!(
                scope_summary(spec),
                case["scopes"].as_str().expect("scopes"),
                "{name} 答复"
            );
            assert_eq!(
                preview_label(spec.has_preview),
                case["preview"].as_str().expect("preview"),
                "{name} 预演"
            );
            assert_eq!(
                spec.source,
                case["source"].as_str().expect("source"),
                "{name} 实现文件"
            );
            assert_eq!(
                shown_tool_description(spec, true),
                case["description_en"].as_str().expect("description_en"),
                "{name} 英文态"
            );
            assert_eq!(
                shown_tool_description(spec, false),
                case["description_zh"].as_str().expect("description_zh"),
                "{name} 中文态"
            );
        }
    }

    /// 每个参数：名字、类型、必填徽标、以及它自己那句说明。
    #[test]
    fn every_argument_prints_its_type_and_its_own_sentence() {
        let fixture = fixture();
        let mut total = 0;
        let mut required = 0;
        let mut types: Vec<String> = Vec::new();
        for case in cases(&fixture) {
            let name = case["name"].as_str().expect("name");
            let spec = tool(name);
            let expected = case["params"].as_array().expect("params");
            assert_eq!(spec.params.len(), expected.len(), "{name} 参数个数");
            for (param, expected) in spec.params.iter().zip(expected) {
                assert_eq!(param.name, expected["name"].as_str().expect("name"));
                assert_eq!(
                    param.ty,
                    expected["type"].as_str().expect("type"),
                    "{name}.{} 类型",
                    param.name
                );
                assert_eq!(
                    param.required,
                    expected["required"].as_bool().expect("required"),
                    "{name}.{} 必填",
                    param.name
                );
                assert_eq!(
                    param_description(param),
                    expected["shown_zh"].as_str().expect("shown_zh"),
                    "{name}.{} 说明",
                    param.name
                );
                // 源在 `bilingual={false}` 时只贴一种语言，而注册表里没有一个参数译文
                // （下面 `translated_param_total` 是 0），所以两态是同一句。
                assert_eq!(
                    expected["shown_en"], expected["shown_zh"],
                    "{} 没有参数译文",
                    param.name
                );
                types.push(param.ty.to_string());
                total += 1;
                required += usize::from(param.required);
            }
        }
        assert_eq!(
            total,
            fixture["param_total"].as_u64().expect("param_total") as usize
        );
        assert_eq!(total, 115, "注册表一共 115 个参数");
        assert_eq!(
            required,
            cases(&fixture)
                .iter()
                .flat_map(|case| case["params"].as_array().expect("params"))
                .filter(|param| param["required"].as_bool().expect("required"))
                .count(),
            "必填数"
        );
        assert_eq!(fixture["translated_param_total"], 0, "没有参数译文");
        types.sort();
        types.dedup();
        assert_eq!(types, strings(&fixture["types"]), "出现过的类型");
    }

    /// `task_list` 声明了 `{"type": "object", "properties": {}}`：源在那一支贴的是
    /// `JSON.stringify(parameters, null, 2)`，不是一句「没有参数」——一支是「有声明、
    /// 没东西可填」，另一支是「根本没写」。
    #[test]
    fn an_empty_schema_prints_its_own_text() {
        let fixture = fixture();
        let task_list = tool("task_list");
        assert!(task_list.params.is_empty());
        let expected = case(&fixture, "task_list")["empty_schema"]
            .as_str()
            .expect("task_list 有一份 schema 原文");
        assert_eq!(task_list.empty_schema_json, Some(expected));
        assert!(
            expected.contains("\"properties\": {}"),
            "原文里那对空括号要留着，它才是「声明了、没属性」的样子"
        );

        // 「根本没写」那一支在真目录里没有一行：每个工具要么有参数，要么有可以贴
        // 的 schema。留着那句文案是照着源的两个分支写，不是因为有人会走到。
        for spec in &dao_rs::TOOLS {
            assert!(
                !spec.params.is_empty() || spec.empty_schema_json.is_some(),
                "{} 既没有参数也没有 schema",
                spec.name
            );
        }
    }

    /// 语言开关只动描述。参数一句译文都没有，所以详情里只有一颗按钮：源里参数标题
    /// 旁那颗按下去改的也是描述，自己那一栏什么都不变（ADR-048）。
    #[test]
    fn the_toggle_moves_the_description_and_nothing_else() {
        let fixture = fixture();
        let mut translated = 0;
        for case in cases(&fixture) {
            let name = case["name"].as_str().expect("name");
            let spec = tool(name);
            let english = shown_tool_description(spec, true);
            let chinese = shown_tool_description(spec, false);
            if case["has_translation"].as_bool().expect("has_translation") {
                assert_ne!(english, chinese, "{name} 有译名，两态必须不同");
                translated += 1;
            } else {
                assert_eq!(english, chinese, "{name} 没有译名，两态都是英文源");
            }
        }
        assert_eq!(translated, 32, "真目录 32/32 都有译名");

        // 只有英文的工具两态都英文；一句都没有的工具两态都是「暂无描述」——
        // 后者是本轮修的：早先英文态会画一个空白行，源在那里退到 `agentToolNoDescription`。
        let english_only = ToolSpec {
            name: "english_only",
            description: "English only",
            description_zh: "",
            permission: "none",
            scopes: &[],
            category: "other",
            has_preview: false,
            source: "",
            params: &[],
            empty_schema_json: None,
            agent_ids: &[],
        };
        assert_eq!(shown_tool_description(&english_only, true), "English only");
        assert_eq!(shown_tool_description(&english_only, false), "English only");

        let silent = ToolSpec {
            description: "",
            name: "silent",
            ..english_only
        };
        assert_eq!(shown_tool_description(&silent, true), "暂无描述");
        assert_eq!(shown_tool_description(&silent, false), "暂无描述");
    }

    /// 第四列与详情里的标签是同一份名单：`tool_names == None` 是全选，显式列表只算
    /// 列出的，一个都没读到时不编一个名字出来。
    #[test]
    fn the_agent_names_come_from_the_live_rows() {
        let agents = [
            agent("build", None),
            agent("reader", Some(vec!["grep".to_string()])),
            agent("idle", Some(Vec::new())),
        ];
        assert_eq!(agent_names(tool("grep"), &agents), vec!["build", "reader"]);
        assert_eq!(agent_names(tool("todo_write"), &agents), vec!["build"]);
        assert!(
            agent_names(tool("grep"), &[]).is_empty(),
            "没有行就没有名字，不拿 id 充数"
        );
    }
}

/// 智能体页与工作区页的搜索，比对的是源里那两个 `useMemo` 的返回值。
///
/// 夹具由 `dao-rs/fixtures/gen_agent_workspace_search.py` 生成：行来自临时库上的真
/// 路由，过滤器是 node 求值的真 `.jsx`（`agentDisplayName` 从 `shared.jsx` 抽出，
/// `translate` 读真的 `zh-CN.json`）。所以这里断的不是「看起来像」，是同一句话在两
/// 边命中了同一批行。
#[cfg(test)]
mod agent_workspace_search {
    use super::*;
    use std::path::PathBuf;

    fn fixture() -> serde_json::Value {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("dao-rs")
            .join("fixtures")
            .join("agent_workspace_search.json");
        let text =
            std::fs::read_to_string(path).expect("dao-rs/fixtures/agent_workspace_search.json");
        serde_json::from_str(&text).expect("fixture is JSON")
    }

    fn text(value: &serde_json::Value, field: &str) -> String {
        value[field].as_str().unwrap_or_default().to_string()
    }

    fn strings(value: &serde_json::Value) -> Vec<String> {
        value
            .as_array()
            .expect("an array")
            .iter()
            .map(|item| item.as_str().unwrap_or("").to_string())
            .collect()
    }

    /// `NULL` is "every registered tool", and the source joins it to nothing — the
    /// same empty string this row gets, which is why `null` is kept rather than
    /// flattened to `[]`.
    fn agent_from(value: &serde_json::Value) -> Agent {
        Agent {
            agent_id: text(value, "agent_id"),
            name: text(value, "name"),
            icon: String::new(),
            description: text(value, "description"),
            system_prompt: String::new(),
            tool_names: if value["tool_names"].is_null() {
                None
            } else {
                Some(strings(&value["tool_names"]))
            },
            skill_names: strings(&value["skill_names"]),
            mcp_servers: Vec::new(),
            is_builtin: value["is_builtin"].as_bool().unwrap_or(false),
            created_at: String::new(),
            updated_at: String::new(),
        }
    }

    fn workspace_from(value: &serde_json::Value) -> Workspace {
        Workspace {
            workspace_id: text(value, "workspace_id"),
            name: text(value, "name"),
            root_path: text(value, "root_path"),
            created_at: String::new(),
            updated_at: String::new(),
            session_count: 0,
        }
    }

    fn hits_of(
        keyword: &str,
        agents: &[Agent],
        workspaces: &[Workspace],
        page: &str,
    ) -> Vec<String> {
        match page {
            "agents" => agents
                .iter()
                .filter(|agent| agent_matches(keyword, agent))
                .map(|agent| agent.agent_id.clone())
                .collect(),
            _ => workspaces
                .iter()
                .filter(|workspace| workspace_matches(keyword, workspace))
                .map(|workspace| workspace.workspace_id.clone())
                .collect(),
        }
    }

    #[test]
    fn filters_match_the_javascript() {
        let fixture = fixture();
        let mut checked_fields = 0;
        let mut checked_cases = 0;

        for page in fixture["pages"].as_array().expect("pages") {
            let name = page["page"].as_str().expect("page");
            let rows = page["rows"].as_array().expect("rows");
            let (agents, workspaces): (Vec<Agent>, Vec<Workspace>) = if name == "agents" {
                (rows.iter().map(agent_from).collect(), Vec::new())
            } else {
                (Vec::new(), rows.iter().map(workspace_from).collect())
            };

            let expected: &[&str] = match name {
                "agents" => &AGENT_SEARCH_FIELDS,
                "workspaces" => &WORKSPACE_SEARCH_FIELDS,
                other => panic!("unknown page {other}"),
            };
            let recorded = strings(&page["fields"]);
            // 源的第一条参数是 `agentDisplayName(agent, translate)`，夹具按它的角色记
            // 成 `display_name`；本端读的是 `name`（ADR-017 的列口径，ADR-045 记下）。
            if name == "agents" {
                assert_eq!(
                    recorded.first().map(String::as_str),
                    Some("display_name"),
                    "源的第一条不是列，是函数——这一处差异不能被抹平"
                );
            }
            let mapped: Vec<&str> = recorded
                .iter()
                .map(|field| {
                    if name == "agents" && field == "display_name" {
                        "name"
                    } else {
                        field.as_str()
                    }
                })
                .collect();
            assert_eq!(expected, mapped.as_slice(), "{name}: 参数表");
            checked_fields += expected.len();

            let keywords = strings(&page["keywords"]);
            assert_eq!(
                page["cases"].as_array().expect("cases").len(),
                keywords.len(),
                "{name}: 每个关键词一例"
            );
            for case in page["cases"].as_array().expect("cases") {
                let keyword = case["keyword"].as_str().expect("keyword");
                // 智能体页读的是 `hits_with_name`：源的第一条参数换成 `agent.name`
                // 之后的结果，也就是本端声明的那一处口径。源自己的答案在 `hits` 里，
                // 由 `the_translated_name_is_exactly_where_the_two_sides_part` 比对，
                // 免得「已声明的差异」被当成「可以有一堆差异」。
                let expected_hits = match case.get("hits_with_name") {
                    Some(value) => strings(value),
                    None => strings(&case["hits"]),
                };
                let hits = hits_of(keyword, &agents, &workspaces, name);
                assert_eq!(hits, expected_hits, "{name} {keyword:?}");
                checked_cases += 1;
            }
        }

        assert_eq!(
            checked_fields,
            AGENT_SEARCH_FIELDS.len() + WORKSPACE_SEARCH_FIELDS.len()
        );
        assert!(checked_cases >= 35, "两页的关键词都跑过了：{checked_cases}");
    }

    /// 空针（含只有空白的）在两页都保留全部行——清空输入框与没有搜索是同一件事。
    #[test]
    fn a_blank_needle_keeps_every_row() {
        let fixture = fixture();
        let mut checked = 0;
        for page in fixture["pages"].as_array().expect("pages") {
            let rows = page["rows"].as_array().expect("rows");
            for case in page["cases"].as_array().expect("cases") {
                let keyword = case["keyword"].as_str().expect("keyword");
                if !keyword.trim().is_empty() {
                    continue;
                }
                assert_eq!(strings(&case["hits"]).len(), rows.len(), "{keyword:?}");
                checked += 1;
            }
        }
        assert!(checked >= 6, "两页各带三种空针：{checked}");
    }

    /// 每一列都真的在起作用：去掉它，至少有一个关键词的答案会变。
    ///
    /// 这条比「字段表一致」强——字段表可以照抄，而一个从不影响结果的列（比如恒为
    /// 空串）在两边都一样没用。断言的对象是本端的行为，不借夹具的期望。
    #[test]
    fn every_column_changes_an_answer() {
        let fixture = fixture();
        for page in fixture["pages"].as_array().expect("pages") {
            let name = page["page"].as_str().expect("page");
            let rows = page["rows"].as_array().expect("rows");
            let (agents, workspaces): (Vec<Agent>, Vec<Workspace>) = if name == "agents" {
                (rows.iter().map(agent_from).collect(), Vec::new())
            } else {
                (Vec::new(), rows.iter().map(workspace_from).collect())
            };
            let fields: &[&str] = match name {
                "agents" => &AGENT_SEARCH_FIELDS,
                _ => &WORKSPACE_SEARCH_FIELDS,
            };

            for field in fields {
                let changed = page["cases"].as_array().expect("cases").iter().any(|case| {
                    let keyword = case["keyword"].as_str().expect("keyword");
                    let all = hits_of(keyword, &agents, &workspaces, name);
                    let without: Vec<String> = match name {
                        "agents" => agents
                            .iter()
                            .filter(|agent| {
                                let kept: Vec<(&'static str, String)> = agent_fields(agent)
                                    .into_iter()
                                    .filter(|(label, _)| label != field)
                                    .collect();
                                keyword_matches(keyword, &field_values(&kept))
                            })
                            .map(|agent| agent.agent_id.clone())
                            .collect(),
                        _ => workspaces
                            .iter()
                            .filter(|workspace| {
                                let kept: Vec<(&'static str, String)> = workspace_fields(workspace)
                                    .into_iter()
                                    .filter(|(label, _)| label != field)
                                    .collect();
                                keyword_matches(keyword, &field_values(&kept))
                            })
                            .map(|workspace| workspace.workspace_id.clone())
                            .collect(),
                    };
                    all != without
                });
                assert!(changed, "{name}: 去掉 {field} 后没有任何一词的答案改变");
            }
        }
    }

    /// 译名是两边唯一的实质差异，钉在这里，免得哪天被「修好」。
    ///
    /// 源：`build` 命中 0 行，`构建` 命中内置 build 那一行——因为第一条参数是
    /// `agentDisplayName`，英文 `name` 根本不参与匹配。本端：`build` 命中，`构建`
    /// 不命中——因为名称列显示的就是 `agent.name`。两边各自自洽：搜得到的必是看得
    /// 见的。要改的只有一件事，改之前先看 ADR-017。
    #[test]
    fn the_translated_name_is_exactly_where_the_two_sides_part() {
        let fixture = fixture();
        let page = fixture["pages"]
            .as_array()
            .expect("pages")
            .iter()
            .find(|page| page["page"] == "agents")
            .expect("the agents page");
        let agents: Vec<Agent> = page["rows"]
            .as_array()
            .expect("rows")
            .iter()
            .map(agent_from)
            .collect();
        let builtin = agents
            .iter()
            .find(|agent| agent.is_builtin && agent.agent_id == "<a0>")
            .expect("the first built-in row is build");

        let expected = |keyword: &str| {
            page["cases"]
                .as_array()
                .expect("cases")
                .iter()
                .find(|case| case["keyword"] == keyword)
                .map(|case| strings(&case["hits"]))
                .expect("the fixture carries both needles")
        };
        let with_name = |keyword: &str| {
            page["cases"]
                .as_array()
                .expect("cases")
                .iter()
                .find(|case| case["keyword"] == keyword)
                .map(|case| strings(&case["hits_with_name"]))
                .expect("both cases carry the second run")
        };

        assert_eq!(expected("build"), Vec::<String>::new(), "源搜不到英文名");
        assert_eq!(expected("构建"), vec!["<a0>".to_string()], "源搜的是译名");
        assert_eq!(
            with_name("build"),
            vec!["<a0>".to_string()],
            "换回 name 就搜得到"
        );
        assert_eq!(
            with_name("构建"),
            Vec::<String>::new(),
            "换回 name 就不认译名"
        );
        assert!(agent_matches("build", builtin), "本端搜的是 name");
        assert!(!agent_matches("构建", builtin), "本端不认译名");
    }
}

/// The whitelist's search, tool filter and pagination, judged against the panel that
/// performs them.
///
/// `PermissionRulesManager.jsx` is the only admin panel in the source that pages, and
/// the fixture runs the component itself: one render per case, with the state injected.
/// So these assertions are not "does this look like the .jsx" but "same needle, same
/// filter, same page number, same ten rows".
#[cfg(test)]
mod permission_paging {
    use super::*;
    use std::path::PathBuf;

    fn fixture() -> serde_json::Value {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("dao-rs")
            .join("fixtures")
            .join("permission_search.json");
        let text = std::fs::read_to_string(path).expect("dao-rs/fixtures/permission_search.json");
        serde_json::from_str(&text).expect("fixture is JSON")
    }

    fn text(value: &serde_json::Value, field: &str) -> String {
        value[field].as_str().unwrap_or_default().to_string()
    }

    /// The rule as the file spells it: `kind` and `created_at` are not read by the
    /// filter or the page, so they are carried only because the struct has them.
    fn rule_from(value: &serde_json::Value) -> PermissionRule {
        PermissionRule {
            tool: text(value, "tool"),
            target: text(value, "target"),
            kind: text(value, "kind"),
            created_at: text(value, "created_at"),
        }
    }

    fn rules_of(fixture: &serde_json::Value) -> Vec<PermissionRule> {
        let rules: Vec<PermissionRule> = fixture["rules"]
            .as_array()
            .expect("rules")
            .iter()
            .map(rule_from)
            .collect();
        assert!(rules.len() > PERMISSION_PAGE_SIZE, "two pages is the point");
        rules
    }

    fn indices(value: &serde_json::Value) -> Vec<usize> {
        value
            .as_array()
            .expect("an array of indices")
            .iter()
            .map(|index| index.as_u64().expect("an index") as usize)
            .collect()
    }

    #[test]
    fn every_case_pages_the_same_way() {
        let fixture = fixture();
        assert_eq!(
            PERMISSION_PAGE_SIZE,
            fixture["page_size"].as_u64().expect("page_size") as usize,
            "the constant the .jsx prints"
        );
        let rules = rules_of(&fixture);
        let expected_options: Vec<(String, usize)> = fixture["tool_options"]
            .as_array()
            .expect("tool_options")
            .iter()
            .map(|pair| {
                (
                    pair[0].as_str().expect("tool").to_string(),
                    pair[1].as_u64().expect("count") as usize,
                )
            })
            .collect();

        let mut seen = 0;
        for case in fixture["cases"].as_array().expect("cases") {
            let keyword = case["keyword"].as_str().expect("keyword");
            let filter = case["filter"].as_str().expect("filter");
            // The source's "all tools" is the empty string; here it is `None`, which is
            // also what a dropped filter becomes.
            let filter = if filter.is_empty() {
                None
            } else {
                Some(filter)
            };
            let page = case["page"].as_u64().expect("page") as usize;

            let view = permission_view(&rules, keyword, filter, page);
            let where_ = format!("{keyword:?} {filter:?} p{page}");

            let options: Vec<(String, usize)> = view
                .options
                .iter()
                .map(|(tool, count)| ((*tool).to_string(), *count))
                .collect();
            assert_eq!(options, expected_options, "{where_}: the tool counts");
            assert_eq!(view.total, rules.len(), "{where_}: the unfiltered total");
            assert_eq!(
                view.matched,
                indices(&case["filtered"]).len(),
                "{where_}: how many the needle left"
            );
            assert_eq!(
                view.total_pages,
                case["total_pages"].as_u64().expect("total_pages") as usize,
                "{where_}: pages"
            );
            assert_eq!(
                view.page,
                case["current_page"].as_u64().expect("current_page") as usize,
                "{where_}: the clamped page"
            );

            // Compared by position: two rules can share a tool and a target, so the
            // pair is not an identity here — the row's place in the file is.
            let rows: Vec<usize> = view
                .rows
                .iter()
                .map(|row| {
                    rules
                        .iter()
                        .position(|rule| std::ptr::eq(rule, *row))
                        .expect("a row is one of the list")
                })
                .collect();
            assert_eq!(rows, indices(&case["rows"]), "{where_}: the rows on it");
            seen += 1;
        }

        assert_eq!(
            seen,
            fixture["keywords"].as_array().expect("keywords").len()
                * fixture["filters"].as_array().expect("filters").len()
                * fixture["pages"].as_array().expect("pages").len(),
            "every keyword × filter × page"
        );
    }

    /// The one place the port answers differently, and the chip toggle that is the
    /// only way out of a filter.
    ///
    /// The source keeps `toolFilter` after a refresh removes the last rule of a tool;
    /// a `<select>` whose value has no option then *displays* the first option, so the
    /// control says "all" while the list still filters by a tool that no longer exists.
    /// The filter is dropped instead — the filter logic is the same, the control simply
    /// stops lying.
    #[test]
    fn a_filter_that_lost_its_tool_is_dropped() {
        let fixture = fixture();
        let rules = rules_of(&fixture);
        let present = Some("write_file".to_string());
        let gone = Some("ghost_tool".to_string());
        assert_eq!(
            prune_permission_tool(present.as_ref(), &rules),
            present,
            "a tool with rules keeps its filter"
        );
        assert_eq!(prune_permission_tool(gone.as_ref(), &rules), None);
        assert_eq!(prune_permission_tool(None, &rules), None);

        // Clicking the active chip is what clears it; the "全部命令" chip is the other
        // way out, and both land on `None`.
        assert_eq!(
            toggle_permission_tool(Some("write_file"), "write_file"),
            None
        );
        assert_eq!(
            toggle_permission_tool(Some("write_file"), "edit_file"),
            Some("edit_file".to_string())
        );
        assert_eq!(
            toggle_permission_tool(None, "edit_file"),
            Some("edit_file".to_string())
        );

        // A filter that names a tool with no rules left matches nothing but is still a
        // one-page list, not an empty one: the page has rows, they just all failed.
        let ghost = permission_view(&rules, "", gone.as_deref(), 1);
        assert_eq!(ghost.matched, 0);
        assert_eq!(ghost.total_pages, 1);
        assert_eq!(ghost.page, 1);
        assert!(ghost.rows.is_empty());
        assert_eq!(ghost.total, rules.len());
    }
}

/// The layout budget, checked instead of eyeballed.
///
/// A screenshot shows one window at one size; it cannot say whether the table still
/// fits when someone renames a column or adds one. These numbers can: every page's
/// fixed columns plus both row paddings plus a floor for the elastic column must fit
/// the default window, or the elastic column collapses to nothing and the page
/// silently clips at the right edge — which is exactly the failure a screenshot
/// taken on the wrong machine would also miss.
#[cfg(test)]
mod schedule_form {
    use super::*;

    /// The edit form covers every field except the pause switch.
    ///
    /// The `Unset` / `Null` / `Value` split is instruction, not spelling: `Null` on
    /// `enabled` is an error, `Null` on `model_id` unbinds the model, and `Value(None)`
    /// says "leave it unbound" — which is what the "跟随默认" chip means. Sending
    /// `Unset` for the widgets the form does show would make "unbind the model" a thing
    /// the page cannot express, and sending `null` for the pause switch would turn every
    /// save into a rejection.
    #[test]
    fn only_the_pause_switch_stays_out_of_the_form() {
        let bound = schedule_form_patch(
            "巡检".to_string(),
            "0 6 * * *".to_string(),
            "看看磁盘".to_string(),
            "build".to_string(),
            Some("model-a".to_string()),
            Some("ws-1".to_string()),
            "deny_all".to_string(),
            false,
        );
        assert_eq!(bound.name, dao_rs::Patch::Value("巡检".to_string()));
        assert_eq!(bound.cron, dao_rs::Patch::Value("0 6 * * *".to_string()));
        assert_eq!(bound.prompt, dao_rs::Patch::Value("看看磁盘".to_string()));
        assert_eq!(bound.agent_id, dao_rs::Patch::Value("build".to_string()));
        assert_eq!(
            bound.model_id,
            dao_rs::Patch::Value(Some("model-a".to_string()))
        );
        assert_eq!(
            bound.workspace_id,
            dao_rs::Patch::Value(Some("ws-1".to_string()))
        );
        assert_eq!(
            bound.permission_mode,
            dao_rs::Patch::Value("deny_all".to_string())
        );
        assert_eq!(bound.recurring, dao_rs::Patch::Value(false));
        assert_eq!(bound.enabled, dao_rs::Patch::Unset);
    }

    /// The "跟随默认" chip must reach the row as "unbind", not as "unchanged".
    ///
    /// This is the one case where `Value(None)` and `Unset` look alike in the UI and
    /// mean opposite things: the first clears a model the row had, the second leaves it
    /// alone. A form that could only say `Unset` would leave an operator unable to
    /// remove a model pin from the desktop, which is exactly what the chip offers.
    #[test]
    fn the_default_chip_clears_the_binding() {
        let patch = schedule_form_patch(
            String::new(),
            "0 6 * * *".to_string(),
            "看看磁盘".to_string(),
            "build".to_string(),
            None,
            None,
            String::new(),
            true,
        );
        assert_eq!(patch.model_id, dao_rs::Patch::Value(None));
        assert_eq!(patch.workspace_id, dao_rs::Patch::Value(None));
        // An empty permission mode is how the row spells "follow the global setting".
        assert_eq!(patch.permission_mode, dao_rs::Patch::Value(String::new()));
        assert_eq!(patch.recurring, dao_rs::Patch::Value(true));
    }

    /// Two of the three labels would be wrong in the same place: a form opened on a
    /// stored row that still offers "新建定时任务" invites a duplicate, and one that
    /// says "收起新建" hides what it is actually holding.
    #[test]
    fn the_header_button_names_the_mode() {
        assert_eq!(schedule_button_label(false, false), "新建定时任务");
        assert_eq!(schedule_button_label(false, true), "新建定时任务");
        assert_eq!(schedule_button_label(true, false), "收起新建");
        assert_eq!(schedule_button_label(true, true), "收起编辑");
    }
}

#[cfg(test)]
mod layout_budget {
    use super::*;

    /// The default window, minus the sidebar and the page body's padding.
    const CONTENT: f32 = CONTENT_MIN_WIDTH;

    /// `px_4` on both sides of every table row.
    const ROW_PADDING: f32 = 32.;

    /// A table fits when its fixed columns, the row padding and the elastic column's
    /// floor all come out inside the content width.
    fn fits(page: &str, fixed: &[f32], elastic_floor: f32) {
        let used: f32 = fixed.iter().sum::<f32>() + ROW_PADDING + elastic_floor;
        assert!(
            used <= CONTENT,
            "{page}: {used} > {CONTENT} — the elastic column would be squeezed to {}",
            CONTENT - used
        );
    }

    #[test]
    fn every_table_fits_the_default_window() {
        fits(
            "工具",
            &[TOOL_NAME_WIDTH, TOOL_PERMISSION_WIDTH, TOOL_PARAMS_WIDTH],
            120.,
        );
        fits(
            "记忆",
            &[
                MEMORY_SELECT_WIDTH,
                MEMORY_NAME_WIDTH,
                MEMORY_TYPE_WIDTH,
                MEMORY_UPDATED_WIDTH,
                MEMORY_ACTIONS_WIDTH,
            ],
            200.,
        );
        // Two elastic columns (tools and skills) share what is left, so the floor is
        // per table rather than per column.
        fits(
            "智能体",
            &[AGENT_NAME_WIDTH, AGENT_MCP_WIDTH, AGENT_ACTIONS_WIDTH],
            240.,
        );
        // Write mode adds the remove column; read mode does not, so the budget uses
        // the wider of the two.
        fits(
            "技能",
            &[SKILL_NAME_WIDTH, SKILL_DIR_WIDTH, SKILL_ACTION_WIDTH],
            200.,
        );
        // The whitelist row in write mode: tool, target (elastic), kind badge,
        // timestamp, remove button.
        fits(
            "白名单",
            &[
                PERMISSION_TOOL_WIDTH,
                PERMISSION_TIME_WIDTH,
                PERMISSION_ACTION_WIDTH,
            ],
            200.,
        );
        fits(
            "定时运行",
            &[SCHEDULE_TIME_WIDTH, SCHEDULE_TRIGGER_WIDTH, SCHEDULE_STATE_WIDTH],
            120.,
        );
        // The console's two fixed panes and a floor for the log pane.
        fits("任务台", &[SESSION_PANE_WIDTH, TASK_PANE_WIDTH], 240.);
        // 提供商：Base URL 是唯一的弹性列，200 px 够放一个被省略的 URL。
        fits(
            "提供商",
            &[
                PROVIDER_NAME_WIDTH,
                PROVIDER_PROTOCOL_WIDTH,
                PROVIDER_RPM_WIDTH,
                PROVIDER_MODELS_WIDTH,
                PROVIDER_ACTIONS_WIDTH,
            ],
            200.,
        );
        // 模型：提供商是弹性列，后面四个是徽标与 `in/out`。
        fits(
            "模型",
            &[
                MODEL_NAME_WIDTH,
                MODEL_FLAG_WIDTH,
                MODEL_FLAG_WIDTH,
                MODEL_THINKING_WIDTH,
                MODEL_CONTEXT_WIDTH,
                MODEL_ACTIONS_WIDTH,
            ],
            200.,
        );
        // MCP：target 与描述各占一个弹性列，所以下限是两列之和。
        fits(
            "MCP",
            &[MCP_NAME_WIDTH, MCP_TRANSPORT_WIDTH, MCP_ACTIONS_WIDTH],
            300.,
        );
    }

    /// The arithmetic above is only as good as this number. If the window, the
    /// sidebar or the padding changes, this fails first and points at the constant
    /// that moved, instead of leaving a table quietly clipped.
    #[test]
    fn content_width_is_the_one_the_tables_assume() {
        assert_eq!(
            CONTENT_MIN_WIDTH,
            WINDOW_SIZE.0 - SIDEBAR_WIDTH - PAGE_PADDING * 2.,
            "这张数是算出来的，不是量的"
        );
        assert_eq!(CONTENT, 977.);
    }

    /// 窄窗不是「把宽窗压窄」：侧栏整条让出去，页面拿回 255（ADR-055）。
    ///
    /// 这条测试守的是断点与最小窗口宽两条数，它们不在窗口里显形，只在这个算式里：
    /// 断点定高了，1024 还会裁列；最小宽度定小了，窗口能拖到表格装不下的地方。
    #[test]
    fn a_narrow_window_hands_the_sidebar_to_the_page() {
        assert!(!is_narrow(WINDOW_SIZE.0), "设计宽度本身还算宽窗");
        assert!(is_narrow(WINDOW_SIZE.0 - 1.), "少一像素就该换结构");
        assert!(is_narrow(1024.));
        // 最窄的窗口 = 表格要的 977 + 两侧窄留白，一像素不多。
        assert_eq!(NARROW_MIN_WIDTH, 1009.);
        assert_eq!(
            NARROW_MIN_WIDTH - NARROW_PAGE_PADDING * 2.,
            CONTENT_MIN_WIDTH
        );
        // 1024 这个最常见的窄档还留有余量（992 ≥ 977），不是刚好卡在线上。
        assert!(1024. - NARROW_PAGE_PADDING * 2. >= CONTENT_MIN_WIDTH);
    }
}

/// 这套主题里 `accent` 是「悬停 / 选中底色」那个 token，不是前景色：亮色下它是
/// `hsl(0 0% 96%)`，拿去当字色就是白底白字。走查时 55 处选中态（标签、筛选 chip、
/// 门禁徽标）全是隐形的，都换成了 `primary`；需要语义的地方用 `warning` / `info`。
///
/// 这条测试守的是一类错误，不是某一行，所以它扫源码：颜色写错没有类型能挡，而它
/// 在窗口里只表现为「看不见」——单测看不见窗口，只能看见这行代码。
#[cfg(test)]
mod theme_tokens {
    const SOURCE: &str = include_str!("main.rs");

    /// 拿颜色当字色 / 边框色的几个方法名。拼出来是为了让这段代码自己不被扫到。
    fn foregrounds() -> Vec<String> {
        vec![
            format!("{}color(", "text_"),
            format!("{}color(", "border_"),
            format!("{}{}", "status_", "badge("),
        ]
    }

    /// 每个调用的参数区间：从 `(` 到配对的 `)`。语句边界太粗——一格里的
    /// `.border_color(theme.border)` 和 `.bg(theme.accent)` 是同一条语句，
    /// 按行按分号都会把前者算成后者的父亲。
    fn argument_spans(source: &str, needle: &str) -> Vec<(&'static str, usize, usize)> {
        let mut spans = Vec::new();
        let mut from = 0;
        while let Some(found) = source[from..].find(needle) {
            let open = from + found + needle.len() - 1;
            let mut depth = 0usize;
            let mut close = open;
            for (offset, ch) in source[open..].char_indices() {
                match ch {
                    '(' => depth += 1,
                    ')' => {
                        depth -= 1;
                        if depth == 0 {
                            close = open + offset;
                            break;
                        }
                    }
                    _ => {}
                }
            }
            let name: &'static str = match needle {
                n if n.starts_with("text_") => "text_color",
                n if n.starts_with("border_") => "border_color",
                _ => "status_badge",
            };
            spans.push((name, open, close));
            from = open + 1;
        }
        spans
    }

    fn line_of(source: &str, offset: usize) -> usize {
        source[..offset].matches('\n').count() + 1
    }

    #[test]
    fn accent_stays_a_background() {
        let accent = format!("theme.{}", "accent");
        let spans: Vec<(&str, usize, usize)> = foregrounds()
            .iter()
            .flat_map(|needle| argument_spans(SOURCE, needle))
            .collect();
        let mut from = 0;
        while let Some(found) = SOURCE[from..].find(&accent) {
            let at = from + found;
            for (name, open, close) in &spans {
                assert!(
                    !(at > *open && at < *close),
                    "line {}: {name} 的实参是 accent — 它是底色，字色用 primary",
                    line_of(SOURCE, at)
                );
            }
            from = at + accent.len();
        }
    }

    /// 色相（`warning` / `info` / `success` / `danger` / `yellow`）一旦当字色就必然掉到
    /// AA 以下：浅色对白底 1.92 / 2.43 / 2.28 / 3.76 / 1.92。ADR-052 把 25 处这样的字
    /// 换成 `theme.red` 或正文色，色相退回填色与描边。这条守的是「别再写回来」——
    /// 编译器不会说话，这种错只有在窗口里认出一片看不清的字才会发现。
    ///
    /// 只查 `text_color`。描边用色相是对的（1px 线条的门槛是 3:1，`danger` 有 3.76），
    /// 而 `status_badge(theme, …, theme.warning)` 的第三个实参是填色，压根不在这条范围里。
    #[test]
    fn a_hue_never_carries_the_words() {
        let spans: Vec<(&str, usize, usize)> =
            argument_spans(SOURCE, &format!("{}color(", "text_"));
        for hue in ["warning", "info", "success", "danger", "yellow"] {
            let token = format!("theme.{hue}");
            let mut from = 0;
            while let Some(found) = SOURCE[from..].find(&token) {
                let at = from + found;
                from = at + token.len();
                for (name, open, close) in &spans {
                    assert!(
                        !(at > *open && at < *close),
                        "line {}: {name} 的实参是 {hue} — 它是填色，字色用 foreground / red",
                        line_of(SOURCE, at)
                    );
                }
            }
        }
    }
}

/// 可点元素必须有可点提示：手型、悬停底色、按下底色（ADR-050）。三态装在
/// `ClickTo::click` 里，调用点只写 `.click(theme, …)`。
///
/// 这条测试守的是「漏装」：漏了不会编译错、也不会在单测里红，只会在窗口里变成一句
/// 「这里点得动吗」。裸的 `on_click` 只允许留在两种地方——`ClickTo` 自己的实现，和
/// 悬停态由组件自己画的控件（侧栏菜单项、复选框）。
#[cfg(test)]
mod click_affordance {
    const SOURCE: &str = include_str!("main.rs");

    /// 组件自带悬停态、因此不该走 `ClickTo` 的调用点，靠这条标记认出来。
    /// `SidebarToggleButton` 是 `Button` 的包装，悬停与按下由 `Button` 画（ADR-055 的
    /// 窄窗入口就是这个按钮）——它和侧栏菜单项同属一类，不是漏装。
    const COMPONENT_OWNED: [&str; 3] = [
        "SidebarMenuItem::new",
        "Checkbox::new",
        "SidebarToggleButton::new",
    ];

    fn line_of(source: &str, offset: usize) -> usize {
        source[..offset].matches('\n').count() + 1
    }

    #[test]
    fn raw_on_click_only_survives_on_components() {
        let needle = format!(".{}(", "on_click");
        let mut from = 0;
        while let Some(found) = SOURCE[from..].find(&needle) {
            let at = from + found;
            from = at + needle.len();
            let after = &SOURCE[from..];
            if after.starts_with("listener)") {
                continue; // `ClickTo::click` 自己那一句
            }
            let line = line_of(SOURCE, at);
            let start = SOURCE[..at].rfind('\n').map_or(0, |index| index + 1);
            let context_start = SOURCE[..start]
                .rmatch_indices('\n')
                .nth(24)
                .map_or(0, |(index, _)| index);
            let context = &SOURCE[context_start..at];
            assert!(
                COMPONENT_OWNED.iter().any(|marker| context.contains(marker)),
                "line {line}: 裸 on_click —— 组件的悬停态自己画；其余元素改用 .click(theme, …)"
            );
        }
    }

    /// 悬停样式只有一个来源。多写一处就多一个和主题脱节的灰，而且下一次走查要先
    /// 找出它。
    #[test]
    fn hover_style_has_one_source() {
        let needle = format!(".{}(", "hover");
        assert_eq!(
            SOURCE.matches(&needle).count(),
            1,
            "悬停样式只该在 ClickTo::click 里出现一次"
        );
    }
}

fn main() {
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(|cx| {
            gpui_kit::init(cx);
            let bounds = Bounds::centered(None, size(px(WINDOW_SIZE.0), px(WINDOW_SIZE.1)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("ngy agent".into()),
                    ..Default::default()
                }),
                // 再窄就装不下 977 的表格了（ADR-055）。挡在这里，比让用户把窗口拖到
                // 800 再发现最右一列点不到要好——那种状态下没有任何一列是「被裁」的，
                // 看起来只是表格少了一列（ADR-059 重新试过，仍没有可见滚动条可用）。
                window_min_size: Some(size(px(NARROW_MIN_WIDTH), px(600.))),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| Shell::new(window, cx)))
                .detach_and_log_err(cx);
        });
}

#[cfg(test)]
mod ui_state {
    use super::*;

    /// 三档外观 × 六种语言，都要原样回来。少一个就是「这次选了深色和俄语，明早启动是
    /// 浅色和中文」——这种错不编译红、不测试红，只有第二天早上看得见。
    #[test]
    fn every_preference_survives_the_file() {
        for theme in [ThemeChoice::System, ThemeChoice::Light, ThemeChoice::Dark] {
            for lang in i18n::LOCALES {
                let prefs = UiPrefs { theme, lang };
                let text = ui_prefs_state(prefs);
                assert_eq!(
                    ui_prefs_from_state(&text),
                    prefs,
                    "写出去的是 {text:?}，读回来变了"
                );
            }
        }
    }

    /// 别的版本写的、手改的、根本不是 JSON 的：外观落到「跟随系统」，语言落到系统语言。
    /// 猜一个比说不出来更糟——用户会以为程序记住了别的什么。
    #[test]
    fn a_value_this_build_does_not_know_falls_back() {
        for text in [
            r#"{"theme":"sepia"}"#,
            r#"{"theme":null}"#,
            r#"{"theme":7}"#,
            r#"{"vibe":"dark"}"#,
            r#"{}"#,
            "[]",
            "",
            "not json",
        ] {
            assert_eq!(
                ui_prefs_from_state(text).theme,
                ThemeChoice::System,
                "{text:?} 不该被认成某一档"
            );
        }
        // 语言那一半：认不出的值跟着系统走，而不是被认成英文或中文。
        for text in [r#"{"lang":"ja"}"#, r#"{"lang":"ko-KR"}"#, r#"{"lang":null}"#] {
            assert_eq!(
                ui_prefs_from_state(text).lang,
                i18n::from_os(),
                "{text:?} 不该被认成某一档"
            );
        }
        // 旧文件只有 theme：语言取系统，theme 照读。
        assert_eq!(
            ui_prefs_from_state(r#"{"theme":"dark"}"#),
            UiPrefs {
                theme: ThemeChoice::Dark,
                lang: i18n::from_os(),
            }
        );
    }

    /// 真的过一遍磁盘，包括「目录还不存在」这个第一次启动才有的情形。这条测的是
    /// 「下次启动还记得」，而不是两个纯函数互相点头。
    #[test]
    fn a_saved_choice_is_read_back_from_disk() {
        let dir = std::env::temp_dir().join(format!("ngy-ui-state-{}", std::process::id()));
        let path = dir.join("nested").join(UI_STATE_FILE);
        let _ = std::fs::remove_dir_all(&dir);
        let first = read_ui_prefs(&path);
        assert_eq!(first.theme, ThemeChoice::System, "第一次启动没有文件，就该是跟随系统");
        assert_eq!(first.lang, i18n::from_os(), "第一次启动的语言就是系统语言");

        let prefs = UiPrefs {
            theme: ThemeChoice::Dark,
            lang: Lang::Ru,
        };
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, ui_prefs_state(prefs)).unwrap();
        assert_eq!(read_ui_prefs(&path), prefs);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

#[cfg(test)]
mod localized_shell {
    use super::*;

    /// 十四页的标题与副标题，在六种语言里都得有、都得不一样。
    ///
    /// 这条钉的是「加了新页面、只写了一处中文」那种半成品：`label`/`summary` 拿的是
    /// 语言包的键，键缺席时 `tr` 会把键名原样画到标题上——编译过、测试过、屏幕上却是
    /// `guiSummaryFoo`。
    #[test]
    fn every_page_speaks_every_language() {
        const PAGES: [Page; 14] = [
            Page::Overview,
            Page::Tasks,
            Page::Schedules,
            Page::Workspaces,
            Page::Agents,
            Page::Tools,
            Page::Skills,
            Page::Memories,
            Page::Mcp,
            Page::Models,
            Page::Providers,
            Page::Config,
            Page::Permissions,
            Page::Denylist,
        ];
        for page in PAGES {
            for key in [page.label_key(), page.summary_key()] {
                for lang in i18n::LOCALES {
                    assert!(
                        i18n::has_key(lang, key),
                        "{} 的 {key} 没有译文",
                        lang.code()
                    );
                }
            }
            // 副标题是整句话，六档不能有一半是同一句：那说明有语言直接抄了英文。
            // 标题不这么查——`menuMcp` 在五份包里都是「MCP」，那是源项目的写法。
            let summaries: std::collections::HashSet<&str> = i18n::LOCALES
                .iter()
                .map(|lang| page.summary(*lang))
                .collect();
            assert!(
                summaries.len() >= 4,
                "{} 的副标题只有 {} 种写法",
                page.summary_key(),
                summaries.len()
            );
        }
    }

    /// 壳层里每一个写死的键都得在英文包里存在。
    ///
    /// `tr` 查不到时退回键名（那是给人看的缺翻译信号），而壳层的键是字面量——拼错一个，
    /// 那一行就变成 `guiSummaryOverveiw`。这类错编译得过、界面照画，只有人肉扫页面才
    /// 发现得了，所以在这里扫源码。
    #[test]
    fn every_key_the_shell_asks_for_exists() {
        let source = include_str!("main.rs");
        let patterns = [
            "tr(lang, \"",
            "tr(self.lang, \"",
            "tr(Lang::ZhCn, \"",
        ];
        let mut keys = Vec::new();
        for pattern in patterns {
            let mut rest = source;
            while let Some(at) = rest.find(pattern) {
                let after = &rest[at + pattern.len()..];
                let end = after
                    .find('"')
                    .expect("tr 的第二个实参应该是字符串字面量");
                keys.push(&after[..end]);
                rest = &after[end..];
            }
        }
        assert!(keys.len() >= 6, "只扫到 {} 个键，模式写错了", keys.len());
        for key in keys {
            assert!(
                i18n::has_key(Lang::En, key),
                "{key} 不在英文包里——壳层那一行会显示成键名"
            );
        }
        // 侧栏分组标题走的是 `NAV_GROUPS` 里的键（不是字面量，上面那条扫不到）。
        for (group, _) in NAV_GROUPS {
            assert!(i18n::has_key(Lang::En, group), "{group} 不在英文包里");
        }
    }
}

#[cfg(test)]
mod theme_choice {
    use super::*;

    /// 跟随系统就是跟着走，四种外观一个都不漏。`VibrantLight` / `VibrantDark` 是
    /// macOS 的两档，Windows 不给；这条测的不是 Windows 的行为，而是那个 `match`
    /// 有没有把两个平台都算进来（漏一档编译不过，映射反了只有这里会红）。
    #[test]
    fn following_the_system_reads_both_answers() {
        assert_eq!(
            ThemeChoice::System.mode(WindowAppearance::Light),
            ThemeMode::Light
        );
        assert_eq!(
            ThemeChoice::System.mode(WindowAppearance::VibrantLight),
            ThemeMode::Light
        );
        assert_eq!(
            ThemeChoice::System.mode(WindowAppearance::Dark),
            ThemeMode::Dark
        );
        assert_eq!(
            ThemeChoice::System.mode(WindowAppearance::VibrantDark),
            ThemeMode::Dark
        );
    }

    /// 手选过就不再问系统。这条钉的是那个 bug 的形状：把 `mode` 写成「先看系统、再
    /// 看选择」，用户亲手点的深色会在桌面换主题的那一刻消失，而且只在那一刻。
    #[test]
    fn a_manual_choice_ignores_the_system() {
        for system in [WindowAppearance::Light, WindowAppearance::Dark] {
            assert_eq!(ThemeChoice::Light.mode(system), ThemeMode::Light);
            assert_eq!(ThemeChoice::Dark.mode(system), ThemeMode::Dark);
        }
    }

    /// 三步回到原点，且每一步的标签都不一样：标签是唯一说明「现在在哪一档、下一档是
    /// 什么」的东西，两个档共用一句话就等于没有标签。
    #[test]
    fn the_cycle_visits_three_distinct_stops() {
        let mut choice = ThemeChoice::System;
        let mut seen = vec![choice];
        for _ in 0..2 {
            choice = choice.next();
            seen.push(choice);
        }
        assert_eq!(
            seen,
            [ThemeChoice::System, ThemeChoice::Light, ThemeChoice::Dark]
        );
        assert_eq!(choice.next(), ThemeChoice::System, "循环必须回得来");

        let labels: Vec<&str> = seen.iter().map(|choice| choice.label(Lang::ZhCn)).collect();
        assert_eq!(
            labels,
            [
                tr(Lang::ZhCn, "guiFollowSystem"),
                tr(Lang::ZhCn, "themeLight"),
                tr(Lang::ZhCn, "themeDark")
            ]
        );
        assert_eq!(labels, ["跟随系统", "浅色", "深色"]);
    }
}

/// 对比度只用到一个公式，两个测试模块共用：WCAG 的相对亮度 + 比值。
///
/// 混色那条（`blend`）是**编码空间**里的逐通道插值，不是线性空间——这一条不是
/// 推导出来的，是从截图上量回来又反算出来的（见 `badge_pill::the_tint_model_matches_the_pixels`）。
#[cfg(test)]
mod contrast {
/// 屏幕上的混色是**编码空间**里做的：`bg(color.opacity(a))` 就是
/// `page * (1-a) + fill * a`，逐通道、对 0–255 的值。这一条不是推导出来的——
/// 它是从截图上量回来又反算出来的（见 `the_tint_model_matches_the_pixels`），
/// 第一版按线性空间算，预测 `#e8f5eb`，屏幕上却是 `#d3f3df`。
pub fn blend(page: u32, fill: u32, alpha: f32) -> u32 {
    let channel = |shift: u32| {
        let page = ((page >> shift) & 0xff) as f32;
        let fill = ((fill >> shift) & 0xff) as f32;
        (page * (1. - alpha) + fill * alpha).round() as u32
    };
    (channel(16) << 16) | (channel(8) << 8) | channel(0)
}

/// WCAG 的亮度：先把编码值线性化，再按人眼的三档权重加权。
pub fn luminance(hex: u32) -> f32 {
    let linear = |shift: u32| {
        let value = ((hex >> shift) & 0xff) as f32 / 255.;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(16) + 0.7152 * linear(8) + 0.0722 * linear(0)
}

pub fn ratio(a: f32, b: f32) -> f32 {
    let (high, low) = if a > b { (a, b) } else { (b, a) };
    (high + 0.05) / (low + 0.05)
}

}

#[cfg(test)]
mod badge_pill {
    use super::contrast::{blend, luminance, ratio};
    use super::{BADGE_TINT_DARK, BADGE_TINT_LIGHT};

    /// 主题 token 的原文（`gpui-component/src/theme/default-theme.json`）。表抄在
    /// 这里、不从主题里读，是因为要算的正是「这些值够不够读」——读回来再算，等于拿
    /// 同一个可疑的东西证明它自己没问题。
    ///
    /// `浅色` 用 500 档当填色、950 档当字色；`深色` 填色降到 400 档、字色 50 档。
    struct Mode {
        name: &'static str,
        page: u32,
        ink: u32,
        fills: [(&'static str, u32); 6],
    }

    const LIGHT: Mode = Mode {
        name: "浅色",
        page: 0xffffff,
        ink: 0x0a0a0a,
        fills: [
            ("warning", 0xeab308),
            ("info", 0x06b6d4),
            ("danger", 0xef4444),
            ("success", 0x22c55e),
            ("primary", 0x171717),
            ("muted", 0x737373),
        ],
    };

    const DARK: Mode = Mode {
        name: "深色",
        page: 0x0a0a0a,
        ink: 0xfafafa,
        fills: [
            ("warning", 0xfacc15),
            ("info", 0x22d3ee),
            ("danger", 0xf87171),
            ("success", 0x4ade80),
            ("primary", 0xfafafa),
            ("muted", 0xa3a3a3),
        ],
    };

    /// 像素是裁判：`全局配置` 页「数据库」那枚 success 徽章，填色量到 `#d3f3df`。
    /// 这条把模型钉在那个实测值上——模型和屏幕对不上时，前两条再怎么算都是在算
    /// 一个不存在的屏幕。
    #[test]
    fn the_tint_model_matches_the_pixels() {
        let green = 0x22c55e; // success.background（green-500）
        assert_eq!(blend(0xffffff, green, BADGE_TINT_LIGHT), 0xd3f3df);
    }

    /// 改之前：色相既当填色又当字色。`warning` 是 yellow-500，在浅色页面上 1.92:1——
    /// 不到 3:1，连大字都不够，而徽章是 `text_xs`。深色那一列反过来全部达标（400 档
    /// 本来就是给深底配的）。所以这条同时说明两件事：要改的只有浅色，而且不能靠「换个
    /// 色号」，得靠「谁承担色相」。
    #[test]
    fn the_hue_was_unreadable_only_where_it_was_also_the_fill() {
        // 前四条是色相（warning / info / danger / success），后两条是中性色——中性
        // 当字色本来就够读（4.74 / 17.93），凑进来只会让这条测试自相矛盾。
        let page = luminance(LIGHT.page);
        for &(name, fill) in &LIGHT.fills[..4] {
            let as_words = ratio(luminance(fill), page);
            assert!(
                as_words < 4.5,
                "{} 的 {name} 当字色有 {as_words:.2}:1——那这里就没有可修的东西了",
                LIGHT.name
            );
        }

        let page = luminance(DARK.page);
        for &(name, fill) in &DARK.fills[..4] {
            let as_words = ratio(luminance(fill), page);
            assert!(
                as_words >= 4.5,
                "{} 的 {name} 当字色有 {as_words:.2}:1——深色本来够读，改到这里说明改错了",
                DARK.name
            );
        }
    }

    /// 改之后：两种模式、六种填色，字都是正文色，都得过 7:1（AAA 正文）；填色本身还要
    /// 和页面底色分得开，否则色相等于没画。
    #[test]
    fn the_words_stay_body_coloured_on_every_fill() {
        // 实测范围：浅色 13.0–17.4:1，深色 14.3–16.6:1。深色那一列不跟着浓度掉，
        // 是因为 400 档色相压到近黑底上只抬一点点亮度——浓度换的是「体量」，不是
        // 「字还能不能读」。
        for (mode, alpha) in [(LIGHT, BADGE_TINT_LIGHT), (DARK, BADGE_TINT_DARK)] {
            let ink = luminance(mode.ink);
            let page = luminance(mode.page);
            for (name, fill) in mode.fills {
                let fill = luminance(blend(mode.page, fill, alpha));
                let words = ratio(ink, fill);
                assert!(
                    words >= 4.5,
                    "{} {name}: 正文色压在填色上只有 {words:.2}:1",
                    mode.name
                );
                let visible = ratio(fill, page);
                assert!(
                    visible >= 1.05,
                    "{} {name}: 填色和页面底色只差 {visible:.2}:1，等于没上色",
                    mode.name
                );
            }
        }
    }
}

#[cfg(test)]
mod ink_tokens {
    use super::contrast::{luminance, ratio};

    /// `danger` / `warning` 是填色那一档，被当成字色写在错误文案上的那个版本，
    /// 浅色下只有 3.76 / 1.92:1。`theme.red` 走的是 600 档（清爽的 4.83:1），深色
    /// 两档本来就是同一个 400 档，所以这一改只动浅色——这条测的就是「只动浅色」。
    #[test]
    fn the_error_ink_needs_the_600_step_only_in_light() {
        let page = luminance(0xffffff);
        let five_hundred = ratio(luminance(0xef4444), page);
        let six_hundred = ratio(luminance(0xdc2626), page);
        assert!(
            five_hundred < 4.5,
            "red-500 当字色有 {five_hundred:.2}:1，那就没有可换的理由了"
        );
        assert!(
            six_hundred >= 4.5,
            "red-600 当字色只有 {six_hundred:.2}:1"
        );

        let page = luminance(0x0a0a0a);
        let dark = ratio(luminance(0xf87171), page);
        assert!(dark >= 4.5, "red-400 压在近黑底上只有 {dark:.2}:1");
    }

    /// 琥珀色的字到底有没有合规档位。ADR-052 当时的记录是「600 档 `#ca8a04` 只有
    /// 3.2:1，再往深就不是黄了」，于是「给每个 token 配一个暗字色」整条路被否掉。
    /// 实测：600 是 2.94、700 `#a16207` 是 4.92——合规的那一档一直在，只是没人用过
    /// （源码里色相当字色 0 处）。结论不变（六种色相用同一个形状更省事），但那句
    /// 「没有档位」是错的，不能再拿它当理由。
    ///
    /// 深色那一半说的是另一件事：`#a16207` 在浅底上是 4.92、在近黑底上只有 4.02，
    /// 所以两套档位不能互换——这也解释了为什么「字用正文色」比「逐 token 挑暗色」
    /// 稳：后者要为每种模式各挑一次。
    #[test]
    fn amber_ink_has_one_usable_tier_per_mode() {
        let page = luminance(0xffffff);
        let six = ratio(luminance(0xca8a04), page);
        let seven = ratio(luminance(0xa16207), page);
        assert!(six < 4.5, "yellow-600 当字色有 {six:.2}:1——那就没有可换的档位了");
        assert!(seven >= 4.5, "yellow-700 当字色只有 {seven:.2}:1");

        let page = luminance(0x0a0a0a);
        let four = ratio(luminance(0xfacc15), page);
        let seven_dark = ratio(luminance(0xa16207), page);
        assert!(four >= 4.5, "yellow-400 压在近黑底上只有 {four:.2}:1");
        assert!(
            seven_dark < 4.5,
            "yellow-700 在深色下也有 {seven_dark:.2}:1——那两套档位就能互换了"
        );
    }
}

#[cfg(test)]
mod memory_selection {
    use super::*;

    /// The header box is the one control that can act on rows the operator cannot see,
    /// so its two directions are pinned: it adds only visible rows and removes only
    /// visible rows, leaving a hidden tick exactly as it was.
    #[test]
    fn the_header_box_touches_only_the_visible_rows() {
        let mut selection: Vec<String> = Vec::new();
        select_every_visible(&mut selection, &["a".to_string(), "b".to_string()]);
        assert_eq!(selection, ["a", "b"]);

        // Now everything visible is ticked, so the second click unticks those two and
        // leaves the row the filter hides.
        selection.push("hidden".to_string());
        select_every_visible(&mut selection, &["a".to_string(), "b".to_string()]);
        assert_eq!(selection, ["hidden"]);

        // A partial selection fills the gap and keeps the order things were ticked in:
        // the toolbar prints a count, but the list is also what the delete receives.
        let mut selection = vec!["b".to_string(), "hidden".to_string()];
        select_every_visible(
            &mut selection,
            &["a".to_string(), "b".to_string(), "c".to_string()],
        );
        assert_eq!(selection, ["b", "hidden", "a", "c"]);

        // No rows in view is not "everything ticked": nothing is added, nothing goes.
        let mut selection = vec!["a".to_string()];
        select_every_visible(&mut selection, &[]);
        assert_eq!(selection, ["a"]);
    }

    /// One box is one id — but an id stored twice still loses both copies at once,
    /// which is the rule the agent editor's MCP chips already follow.
    #[test]
    fn one_tick_is_one_id() {
        let mut selection = vec!["a".to_string(), "a".to_string()];
        toggle_selection_id(&mut selection, "a".to_string());
        assert!(selection.is_empty(), "every copy goes at once");

        toggle_selection_id(&mut selection, "b".to_string());
        assert_eq!(selection, ["b"]);
    }

    /// The store ignores ids that are already gone, so the two numbers can differ. The
    /// sentence has to say both, or "3" reads as if the batch did less than asked.
    #[test]
    fn the_count_says_what_was_actually_removed() {
        assert_eq!(batch_delete_notice(3, 3), "已删除 3 条。");
        assert_eq!(batch_delete_notice(1, 3), "已删除 1 条；其余 2 条已不存在。");
        assert_eq!(batch_delete_notice(0, 2), "已删除 0 条；其余 2 条已不存在。");
    }
}
