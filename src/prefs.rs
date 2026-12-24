//! The window's own preferences and the store it reads: appearance, language,
//! the default version-control view, the database handle, and the one-line JSON
//! file they are kept in.
//!
//! `%APPDATA%\ngy-rust-agent\ui.json` belongs to this window, not to the
//! Python store (ADR-054). The rest is the opening of that store: it is always
//! opened read-write, after a backup (ADR-069).

use std::collections::BTreeMap;

use crate::pages::code::open_with::{code_open_suffix_is_builtin, normalize_code_open_suffix};
use crate::*;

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
pub(crate) enum ThemeChoice {
    System,
    Light,
    Dark,
}

impl ThemeChoice {
    /// 侧栏脚下那行字的后半句。三档各一句话，是下拉里唯一说明「我现在是哪一档」
    /// 的东西——两档共用一句话就等于没有标签。
    pub(crate) fn label(self, lang: Lang) -> &'static str {
        match self {
            Self::System => tr(lang, "guiFollowSystem"),
            Self::Light => tr(lang, "themeLight"),
            Self::Dark => tr(lang, "themeDark"),
        }
    }

    /// 要装哪一套主题。`System` 的答案只有窗口知道，所以由调用方传进来。
    pub(crate) fn mode(self, system: WindowAppearance) -> ThemeMode {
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
    pub(crate) fn saved(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    /// 从盘上读回来。认不出的值落到「跟随系统」——那是这条设置的默认，也是唯一不需要
    /// 再解释的状态。
    pub(crate) fn from_saved(text: &str) -> Self {
        match text {
            "light" => Self::Light,
            "dark" => Self::Dark,
            _ => Self::System,
        }
    }
}

/// 版本控制面板的两种排布（ADR-139）：树形按路径嵌套，列表按扁平路径。
///
/// 存在 `ui.json` 里的是**默认档**：每次准备代码上下文时用它决定新建面板的
/// 初始视图。面板菜单里的切换只改当前这次，不回写这里；全局配置页可改默认。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GitViewChoice {
    Tree,
    List,
}

impl GitViewChoice {
    /// 落盘的英文词，与 `ThemeChoice::saved` 同一个规矩：改变体名不该
    /// 悄悄读不回自己写过的文件。
    pub(crate) fn saved(self) -> &'static str {
        match self {
            Self::Tree => "tree",
            Self::List => "list",
        }
    }

    /// 从盘上读回来；认不出的值落到默认的树形视图。
    pub(crate) fn from_saved(text: &str) -> Self {
        match text {
            "list" => Self::List,
            _ => Self::Tree,
        }
    }

    pub(crate) fn tree(self) -> bool {
        matches!(self, Self::Tree)
    }

    pub(crate) fn label(self, lang: Lang) -> &'static str {
        match self {
            Self::Tree => tr(lang, "codeGitTreeView"),
            Self::List => tr(lang, "codeGitListView"),
        }
    }
}

/// 窗口自己的几档偏好：外观、语言、版本控制默认视图与上次打开的会话
/// （ADR-054 / 061 / 138 / 170）。
///
/// 合成一个结构而不是两个文件：几件事的读取时机完全相同（首帧之前），写的时候也必须
/// 一起写——分成两份文件就会出现「换了语言、外观丢了」这种只在磁盘满的时候发作的错。
/// 会话 id 是字符串，所以这里不再 `Copy`：调用方要显式 clone，才不会把「刚记住的会话」
/// 在某条写路径上悄悄丢掉。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct UiPrefs {
    pub(crate) theme: ThemeChoice,
    pub(crate) lang: Lang,
    /// 版本控制面板打开时的默认视图（ADR-139）；默认树形。
    pub(crate) git_view: GitViewChoice,
    /// 编辑器按文件类别记住的默认打开方式（ADR-218）；缺省是文本编辑器。
    pub(crate) open_with: BTreeMap<CodeOpenFamily, CodeOpenMode>,
    /// 用户通过「文件编辑器配置」页添加的自定义后缀规则（ADR-233）：键为
    /// 小写后缀（如 `tpl`），值为文件类型与默认编辑器；内置三类仍走 `open_with`。
    pub(crate) open_with_suffixes: BTreeMap<String, CodeOpenRule>,
    /// 任务台上次打开的会话 id（ADR-170）；下次启动回到它。没有就是走默认的
    /// 「最近更新的一条」，与旧版本行为一致。
    pub(crate) open_session: Option<String>,
    /// 关闭时任务台里展开着的任务 id（ADR-170）。有它就把所有工作区折起——
    /// 「如果是任务」按字面也管这条：那一份注意力在任务详情上，不在会话树上。
    pub(crate) open_task: Option<String>,
    /// 任务台计划面板是否展开（源 `TodoPanel` 的 localStorage 偏好）；默认展开。
    pub(crate) todo_panel_open: bool,
    /// 用户曾在工作区外文件的确认层勾选「记住我对所有工作区的决定」并点了打开
    /// （ADR-181）：之后拖入的工作区外文件直接打开，不再询问。
    pub(crate) open_outside: bool,
    /// 启动时自动检查更新（ADR-330）；默认开启。关闭后只保留手动「检查更新」。
    pub(crate) update_check: bool,
}

impl UiPrefs {
    /// 第一次启动（没有文件）时的默认：跟随系统外观、系统语言、树形版本控制视图，
    /// 任务台会话走最近更新的一条，工作区外文件每次确认。
    pub(crate) fn fallback() -> Self {
        Self {
            theme: ThemeChoice::System,
            lang: i18n::from_os(),
            git_view: GitViewChoice::Tree,
            open_with: BTreeMap::new(),
            open_with_suffixes: BTreeMap::new(),
            open_session: None,
            open_task: None,
            todo_panel_open: true,
            open_outside: false,
            update_check: true,
        }
    }

    pub(crate) fn load() -> Self {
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

/// 偏好文件长这样：`{"theme":"dark","lang":"zh-TW","gitView":"tree","openSession":"s-42","openTask":"t-9","openOutside":false,"openWith":{"svg":"image-viewer"},"openWithSuffixes":{"*.tpl":{"kind":"html","mode":"html-preview"}},"updateCheck":true}`。
///
/// 一个键也写成对象，因为下一件要记的偏好（窗口尺寸、上次停在那一页）迟早会来，换格式
/// 就要迁移；而多一层花括号是免费的。旧的只有 `theme` 的那份照样读得动：缺 `lang` 就
/// 落到系统语言，缺 `gitView` 就落到默认的树形视图，缺 `openSession` 就回到最近更新
/// 的那条会话。id 交给 `serde_json` 转义，免得手拼字符串被引号打断。
fn json_string_field(value: &Option<String>) -> String {
    match value {
        Some(id) => serde_json::to_string(id).unwrap_or_else(|_| "null".to_string()),
        None => "null".to_string(),
    }
}

/// `openWith` 是一层对象：键为类别（`html` / `markdown` / `svg`），值为
/// `CodeOpenMode::saved` 的英文词。`BTreeMap` 让输出顺序固定。
fn json_open_with_field(defaults: &BTreeMap<CodeOpenFamily, CodeOpenMode>) -> String {
    let entries: Vec<String> = defaults
        .iter()
        .map(|(family, mode)| format!("\"{}\":\"{}\"", family.saved(), mode.saved()))
        .collect();
    format!("{{{}}}", entries.join(","))
}

/// `openWithSuffixes` 保存用户添加的后缀规则：键写回带 `*.` 的形式，值同时
/// 记录文件类型和默认编辑器（两者都必须合法，读回时才不会猜错类别）。
fn json_open_with_suffixes_field(suffixes: &BTreeMap<String, CodeOpenRule>) -> String {
    let entries: Vec<String> = suffixes
        .iter()
        .filter_map(|(suffix, rule)| {
            let key = serde_json::to_string(&format!("*.{suffix}")).ok()?;
            Some(format!(
                "{key}:{{\"kind\":\"{}\",\"mode\":\"{}\"}}",
                rule.kind.saved(),
                rule.mode.saved()
            ))
        })
        .collect();
    format!("{{{}}}", entries.join(","))
}

pub(crate) fn ui_prefs_state(prefs: &UiPrefs) -> String {
    format!(
        "{{\"theme\":\"{}\",\"lang\":\"{}\",\"gitView\":\"{}\",\"openSession\":{},\"openTask\":{},\"todoPanelOpen\":{},\"openOutside\":{},\"openWith\":{},\"openWithSuffixes\":{},\"updateCheck\":{}}}\n",
        prefs.theme.saved(),
        prefs.lang.code(),
        prefs.git_view.saved(),
        json_string_field(&prefs.open_session),
        json_string_field(&prefs.open_task),
        prefs.todo_panel_open,
        prefs.open_outside,
        json_open_with_field(&prefs.open_with),
        json_open_with_suffixes_field(&prefs.open_with_suffixes),
        prefs.update_check
    )
}

fn parse_open_with_suffixes(value: Option<&serde_json::Value>) -> BTreeMap<String, CodeOpenRule> {
    let Some(entries) = value.and_then(serde_json::Value::as_object) else {
        return BTreeMap::new();
    };
    let mut suffixes = BTreeMap::new();
    for (raw_key, raw_rule) in entries {
        let Some(suffix) = normalize_code_open_suffix(raw_key) else {
            continue;
        };
        if code_open_suffix_is_builtin(&suffix) || suffixes.contains_key(&suffix) {
            continue;
        }
        let Some(rule) = raw_rule.as_object() else {
            continue;
        };
        let kind = rule
            .get("kind")
            .and_then(serde_json::Value::as_str)
            .and_then(CodeOpenKind::from_saved);
        let mode = rule
            .get("mode")
            .and_then(serde_json::Value::as_str)
            .and_then(CodeOpenMode::from_saved);
        let (Some(kind), Some(mode)) = (kind, mode) else {
            continue;
        };
        if let Some(rule) = CodeOpenRule::new(kind, mode) {
            suffixes.insert(suffix, rule);
        }
    }
    suffixes
}

/// 读回偏好。字段坏掉只影响它自己：`theme` 认不出就跟随系统，`lang` 认不出就系统语言，
/// `gitView` 认不出就树形视图，`openSession` 不是字符串或空串就当没有——这是启动路径上
/// 最不重要的一件事，不该拦住窗口。`openOutside` 只有明确的布尔 `true` 才算记住，
/// 没有、`null`、字符串或数字都回到「每次确认」。
pub(crate) fn ui_prefs_from_state(text: &str) -> UiPrefs {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else {
        return UiPrefs::fallback();
    };
    let field = |name: &str| value.get(name).and_then(serde_json::Value::as_str);
    UiPrefs {
        theme: field("theme")
            .map(ThemeChoice::from_saved)
            .unwrap_or(ThemeChoice::System),
        lang: field("lang")
            .map(Lang::from_saved)
            .unwrap_or_else(i18n::from_os),
        git_view: field("gitView")
            .map(GitViewChoice::from_saved)
            .unwrap_or(GitViewChoice::Tree),
        open_with: value
            .get("openWith")
            .and_then(serde_json::Value::as_object)
            .map(|entries| {
                entries
                    .iter()
                    .filter_map(|(key, raw)| {
                        let family = CodeOpenFamily::from_saved(key)?;
                        let mode = CodeOpenMode::from_saved(raw.as_str()?)?;
                        family.modes().contains(&mode).then_some((family, mode))
                    })
                    .collect()
            })
            .unwrap_or_default(),
        open_with_suffixes: parse_open_with_suffixes(value.get("openWithSuffixes")),
        open_session: field("openSession")
            .filter(|id| !id.is_empty())
            .map(str::to_string),
        open_task: field("openTask")
            .filter(|id| !id.is_empty())
            .map(str::to_string),
        todo_panel_open: value
            .get("todoPanelOpen")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(true),
        open_outside: value
            .get("openOutside")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false),
        update_check: value
            .get("updateCheck")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(true),
    }
}

/// The database the Python server writes. `NGY_DB` overrides it for a checkout
/// that keeps its data somewhere else.
///
/// 从原仓的 `rust/` junction 构建时，`CARGO_MANIFEST_DIR` 保留 junction 路径
/// （`...\ngy-py-agent\rust`）；直接拼 `..` 得到 `...\rust\..\ngy-py-agent`，
/// Win32 按字面归一化成 `...\ngy-py-agent\ngy-py-agent` 而打不开库。先解析
/// junction 再取父目录，默认路径里也就不再残留 `..`。
///
/// 选择顺序（ADR-285 / ADR-290）：`NGY_DB` → exe 旁的便携库 → 同级原仓库 →
/// 用户数据目录。
pub(crate) fn database_path() -> PathBuf {
    if let Ok(path) = std::env::var("NGY_DB") {
        return PathBuf::from(path);
    }
    let exe_dir = running_exe_dir();
    let sibling = default_database_path(Path::new(env!("CARGO_MANIFEST_DIR")));
    choose_database_path(exe_dir.as_deref(), &sibling, user_data_dir().as_deref())
}

/// 当前进程 exe 所在目录；`dunce::simplified` 去掉 `\\?\` 前缀。
pub(crate) fn running_exe_dir() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .map(|exe| dunce::simplified(&exe).to_path_buf())
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
}

/// 便携模式：exe 同目录已有 `monitor_tasks.db`，或放着 `portable.txt` 标记
/// （ADR-290），就把库放在 exe 旁边。标记文件让空目录第一次启动也能落在 exe
/// 旁；已有的库直接拷到 exe 旁同样生效。同名目录不算库文件。
pub(crate) fn portable_database_path(exe_dir: &Path) -> Option<PathBuf> {
    agent_rs::app_dirs::portable_dir_in(exe_dir)
        .map(|dir| dir.join(agent_rs::app_dirs::DATABASE_FILE))
}

/// 便携模式目录：exe 同目录有 `monitor_tasks.db` 或标记时返回 exe 目录，
/// 界面偏好、草稿、附件与分词器缓存都跟着它走（ADR-292）。
pub(crate) fn portable_dir() -> Option<PathBuf> {
    running_exe_dir().and_then(|dir| agent_rs::app_dirs::portable_dir_in(&dir))
}

/// `manifest` 所在仓库的上一级里，原 Python 仓的数据库文件。
pub(crate) fn default_database_path(manifest: &Path) -> PathBuf {
    let manifest = dunce::canonicalize(manifest).unwrap_or_else(|_| manifest.to_path_buf());
    manifest
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("ngy-py-agent")
        .join("monitor_tasks.db")
}

/// 这一份用户的程序数据目录：`%LOCALAPPDATA%\ngy-rust-agent`（Windows），
/// `$XDG_DATA_HOME/ngy-rust-agent` 或 `~/.local/share/ngy-rust-agent`。
///
/// 发布包换到一台没有原 Python 仓的机器上时，默认库落到这里（ADR-285）。
pub(crate) fn user_data_dir() -> Option<PathBuf> {
    agent_rs::app_dirs::user_data_dir()
}

/// 默认库的选择：exe 旁的便携库（标记或已有库文件）优先，其次是同级原仓库目录
/// （已有数据不搬家），否则落到用户数据目录；没有用户目录可推时保留旧路径，
/// 让报错指出真实位置（ADR-285 / ADR-290）。
pub(crate) fn choose_database_path(
    exe_dir: Option<&Path>,
    sibling: &Path,
    user_dir: Option<&Path>,
) -> PathBuf {
    if let Some(path) = exe_dir.and_then(portable_database_path) {
        return path;
    }
    if sibling.parent().is_some_and(Path::is_dir) {
        return sibling.to_path_buf();
    }
    match user_dir {
        Some(dir) => dir.join("monitor_tasks.db"),
        None => sibling.to_path_buf(),
    }
}

/// 窗口自己的偏好存在这里，而不是数据库里。
///
/// 数据库是 Python 端写的真身，里面只该有它的行；窗口的两档偏好不属于那里。
/// `%APPDATA%` 是「这一份用户」的地方，换个 Windows 账户就该有自己的一套外观。
/// `NGY_UI` 覆盖路径，与 `NGY_DB` 同一个形状；便携模式下改放 exe 旁（ADR-292）。
pub(crate) const UI_STATE_FILE: &str = "ui.json";

pub(crate) fn ui_state_path() -> Option<PathBuf> {
    if let Ok(path) = std::env::var("NGY_UI") {
        return Some(PathBuf::from(path));
    }
    let config_base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from))
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")));
    choose_ui_state_path(portable_dir().as_deref(), config_base.as_deref())
}

/// `ui.json` 的落点（ADR-054 / ADR-292）：便携模式放在 exe 旁（`composer.json`
/// 与 `attachments/` 跟着同目录），否则放在 `%APPDATA%\ngy-rust-agent`
/// （XDG 回退）。`NGY_UI` 在调用方更早覆盖。
pub(crate) fn choose_ui_state_path(
    portable: Option<&Path>,
    config_base: Option<&Path>,
) -> Option<PathBuf> {
    if let Some(dir) = portable {
        return Some(dir.join(UI_STATE_FILE));
    }
    let base = config_base?;
    Some(base.join("ngy-rust-agent").join(UI_STATE_FILE))
}

pub(crate) fn read_ui_prefs(path: &Path) -> UiPrefs {
    match std::fs::read_to_string(path) {
        Ok(text) => ui_prefs_from_state(&text),
        Err(_) => UiPrefs::fallback(),
    }
}

/// 存偏好，尽力而为：写不进去（只读的 `%APPDATA%`、路径被占）时窗口照常工作，只是下次
/// 启动回到默认。不弹错误——失败的是「记住」，不是用户刚要求的那件事。
pub(crate) fn save_ui_prefs(prefs: &UiPrefs) {
    let Some(path) = ui_state_path() else { return };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(&path, ui_prefs_state(prefs));
}

impl Shell {
    /// 当前窗口的偏好合成一份：外观页和全局配置页各自改一项，但写盘必须整份写，
    /// 否则改外观会把版本控制默认视图写回旧值（或反过来）。会话同样来自当前选中态：
    /// 任何一次写盘都带着「现在打开的是哪条」，不会出现改外观把会话写回旧值。
    pub(crate) fn ui_prefs(&self) -> UiPrefs {
        UiPrefs {
            theme: self.theme_choice,
            lang: self.lang,
            git_view: self.git_view_default,
            open_with: self.open_with_defaults.clone(),
            open_with_suffixes: self.open_with_suffixes.clone(),
            open_session: self.selected_session.clone(),
            open_task: self.selected_task.clone(),
            todo_panel_open: self.task_pane.todo_panel_open,
            open_outside: self.open_outside,
            update_check: self.update_check,
        }
    }

    /// 记住任务台当前会话（ADR-170）。选中态一变就写盘，而不是等关闭事件：gpui 的
    /// `on_window_closed` 触发时窗口已不可访问，读不到当时的选中；而走查截图经常强杀
    /// 进程，没有关闭事件可等。写盘失败静默，与外观偏好同一个规矩（ADR-054）。
    pub(crate) fn remember_open_session(&self) {
        save_ui_prefs(&self.ui_prefs());
    }
}

/// The store the window works on, plus what the launch-time backup did.
pub(crate) struct OpenedStore {
    pub(crate) store: dao_rs::Store,
    /// Where the copy went, when it was taken.
    pub(crate) backup: Option<String>,
    /// Why it was not taken. Writing does not depend on this answer (ADR-069).
    pub(crate) backup_error: Option<String>,
}

/// Open the database read-write, taking a copy first, then ensure the whole
/// schema exists and any older database is migrated (ADR-271).
///
/// There is no read-only mode: the window exists to edit this store, and a viewer
/// that silently refused every save read as broken (ADR-069). The backup is still
/// taken on every launch; when it fails the window opens anyway and says so — the
/// alternative, falling back to read-only, was the very mode being removed.
pub(crate) fn open_store(path: &Path, lang: Lang) -> Result<OpenedStore, String> {
    // 第一次在干净机器上启动时，默认库所在目录还不存在；先建目录再开库，
    // 空库由下面的 init_schema 自举（ADR-271 / ADR-285）。
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        std::fs::create_dir_all(parent).map_err(|error| {
            trf(
                lang,
                "guiDirCreateFailed",
                &[&parent.display().to_string(), &error.to_string()],
            )
        })?;
    }
    let store = dao_rs::Store::open(path).map_err(|error| {
        trf(
            lang,
            "guiDbOpenWritableFailed",
            &[&path.display().to_string(), &error.to_string()],
        )
    })?;
    let (backup, backup_error) = match backup_database(&store, path, lang) {
        Ok(target) => (Some(target.display().to_string()), None),
        Err(error) => (
            None,
            Some(trf(lang, "guiDbBackupFailed", &[&error.to_string()])),
        ),
    };
    // Decide the one-time legacy policy import before `init_schema` creates the
    // policy tables (ADR-308): a database that predates ADR-205 / ADR-209 has no
    // tables yet, and that is the only evidence telling it apart from a database
    // created after the JSON readers were removed (ADR-263).
    let legacy_policy_plan = store
        .legacy_policy_import_plan()
        .map_err(|error| trf(lang, "guiSchemaInitFailed", &[&error.to_string()]))?;
    // The backup is taken before this write on purpose: on the first launch of a
    // new or old database it is a copy of the file *before* the schema is
    // created or migrated. A failure here stops the window instead of opening
    // pages whose tables are missing.
    store
        .init_schema()
        .map_err(|error| trf(lang, "guiSchemaInitFailed", &[&error.to_string()]))?;
    if let Some(plan) = legacy_policy_plan {
        let root = path.parent().unwrap_or_else(|| Path::new("."));
        store
            .import_legacy_policies(root, plan)
            .map_err(|error| trf(lang, "guiPolicyInitFailed", &[&error.to_string()]))?;
    }
    Ok(OpenedStore {
        store,
        backup,
        backup_error,
    })
}

/// Put a copy of the database beside itself, named for the moment it was taken.
///
/// The directory is `<db dir>/backups` so the copy travels with the file it
/// protects. Nothing is pruned here: a backup that silently disappears is not a
/// backup, and the user can see the folder.
pub(crate) fn backup_database(
    store: &dao_rs::Store,
    path: &Path,
    lang: Lang,
) -> Result<PathBuf, String> {
    let directory = path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("backups");
    std::fs::create_dir_all(&directory).map_err(|error| {
        trf(
            lang,
            "guiDirCreateFailed",
            &[&directory.display().to_string(), &error.to_string()],
        )
    })?;
    let stem = path
        .file_stem()
        .and_then(|name| name.to_str())
        .unwrap_or("monitor_tasks");
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S-%3f");
    let target = directory.join(format!("{stem}-{stamp}.db"));
    store.backup_to(&target).map_err(|error| {
        trf(
            lang,
            "guiFileWriteFailed",
            &[&target.display().to_string(), &error.to_string()],
        )
    })?;
    Ok(target)
}

/// 接上外观：装当前该装的那一套，并在「跟随系统」时订阅窗口外观变化（ADR-051）。
///
/// 必须在第一帧之前做完：`gpui_component::theme::init` 已经装过一次浅色，晚一步就是
/// 一帧白闪。回调里先看 `theme_choice`：手动选过深色之后，系统再广播也不该把界面掀
/// 回去——用户刚点的那一下比他没做的事更该被尊重。
pub(crate) fn follow_appearance(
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
pub(crate) fn follow_window_width(window: &mut Window, cx: &mut Context<Shell>) -> Subscription {
    let mut last_width = f32::from(window.viewport_size().width);
    cx.observe_window_bounds(window, move |this, window, cx| {
        let width = f32::from(window.viewport_size().width);
        let narrow = is_narrow(width);
        if narrow != this.narrow {
            this.narrow = narrow;
            // 换了结构就把临时拉开的那一下收回去：宽窗里它是常驻的，窄窗里它是例外。
            this.sidebar_open = false;
        }
        // 窗口变宽（包括右上角最大化）时重分智能体区与文件编辑区（ADR-237）：
        // 左右固定面板宽度不变，其余按「超半保留、否则均分」分配；变窄仍由渲染
        // 时的夹取逻辑保各栏下限。
        if width > last_width {
            this.rebalance_workbench_center_panes(last_width, width, window.scale_factor());
        }
        last_width = width;
        // 根 frame 的像素尺寸在 `render` 里按 `window.viewport_size()` 注入，任何一次
        // 尺寸变化（宽或高）都必须重跑 `render` 才能拿到新视口，否则窗口已经变了，
        // 根 frame 还停在旧像素尺寸上。所以这里无条件 notify，而不是只在断点变化时。
        cx.notify();
    })
}

/// 装一套外观，连原生标题栏一起（ADR-051）。
///
/// 拆出来是因为有三个调用点（首帧、系统广播、脚注点击），而漏掉标题栏这件事不会
/// 编译错、不会测试红：黑底上顶着一条白标题栏，只有看得见。
pub(crate) fn apply_appearance(choice: ThemeChoice, window: &mut Window, cx: &mut App) {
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
pub(crate) fn paint_native_titlebar(window: &Window, dark: bool) {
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
pub(crate) fn paint_native_titlebar(_window: &Window, _dark: bool) {}
