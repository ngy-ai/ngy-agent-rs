//! 编程模式（ADR-111）：从任务台工作区进入的整窗代码工作台。
//!
//! 原网页的 `CodeModePage.jsx` 把资源管理器、搜索、版本控制、终端、编辑器与
//! AI 面板拼成一页；窗口用同一层状态 `CodeMode` 顶上，整页盖住侧栏与任务台。
//! 状态与面板各自拆文件：`explorer` / `search` / `source` / `editor` / `terminal` /
//! `modals`，纯逻辑在 `model.rs` 里便于测试。

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::FocusHandle;
use gpui_kit::RenderImage;
use gpui_kit::component::slider::SliderState;

use crate::*;

pub(crate) mod agent_pane;
pub(crate) mod archive;
pub(crate) mod archive_rows;
pub(crate) mod breadcrumbs;
pub(crate) mod chrome;
pub(crate) mod doc_preview;
pub(crate) mod editor;
pub(crate) mod editor_tabs;
pub(crate) mod explorer;
pub(crate) mod file_kind;
pub(crate) mod language;
pub(crate) mod image_view;
pub(crate) mod live_preview;
pub(crate) mod media_control;
pub(crate) mod media_player;
pub(crate) mod modals;
pub(crate) mod model;
pub(crate) mod open_with;
pub(crate) mod outside;
pub(crate) mod preview;
pub(crate) mod preview_protocol;
pub(crate) mod retarget;
pub(crate) mod search;
pub(crate) mod source;
pub(crate) mod tab_menu;
pub(crate) mod task_diff;
pub(crate) mod terminal;
pub(crate) mod untitled;
pub(crate) mod web;

use agent_pane::{CodeAiDrag, CodeSideDrag, clamp_code_ai_width, clamp_code_side_width};

pub(crate) use model::*;
pub(crate) use outside::*;
pub(crate) use web::*;

pub(crate) const CODE_SIDE_WIDTH: f32 = 300.;
/// 左侧面板最窄 / 最宽（源 `SIDE_COLUMN_MIN_WIDTH` / `SIDE_COLUMN_MAX_WIDTH`）。
pub(crate) const CODE_SIDE_MIN_WIDTH: f32 = 200.;
pub(crate) const CODE_SIDE_MAX_WIDTH: f32 = 480.;
/// 编程模式活动栏宽度（源 `CodeModePage.jsx` 的 `RAIL_WIDTH` 42，桌面沿用 44）。
pub(crate) const CODE_ACTIVITY_WIDTH: f32 = 44.;
/// 最右侧智能体列（源 `AI_COLUMN_DEFAULT_WIDTH`）。
pub(crate) const CODE_AI_WIDTH: f32 = 340.;
/// 智能体列最窄（源 `AI_COLUMN_MIN_WIDTH`）。
pub(crate) const CODE_AI_MIN_WIDTH: f32 = 280.;
/// 智能体列最宽（源 `AI_COLUMN_MAX_WIDTH`）。
pub(crate) const CODE_AI_MAX_WIDTH: f32 = 640.;
/// 编辑器保底宽度（源 `MIN_EDITOR_WIDTH`）：拉宽智能体列不压到它下面。
pub(crate) const CODE_EDITOR_MIN_WIDTH: f32 = 320.;
pub(crate) const CODE_TERMINAL_HEIGHT: f32 = 200.;
pub(crate) const CODE_TERMINAL_ROWS: usize = 20;
pub(crate) const CODE_TERMINAL_COLS: usize = 96;

/// 活动栏里选中的面板。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum CodeView {
    #[default]
    Explorer,
    Search,
    Source,
}

/// 资源管理器弹出的输入层：新建文件 / 新建文件夹 / 重命名。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CodePrompt {
    NewFile { parent: String },
    NewFolder { parent: String },
    Rename { path: String },
}

impl CodePrompt {
    pub(crate) fn title(&self, lang: Lang) -> &'static str {
        match self {
            CodePrompt::NewFile { .. } => tr(lang, "codeNewFilePrompt"),
            CodePrompt::NewFolder { .. } => tr(lang, "codeNewFolderPrompt"),
            CodePrompt::Rename { .. } => tr(lang, "codeRenamePrompt"),
        }
    }

    pub(crate) fn placeholder(&self, lang: Lang) -> SharedString {
        match self {
            CodePrompt::NewFile { .. } => SharedString::from(tr(lang, "codeMenuNewFile")),
            CodePrompt::NewFolder { .. } => SharedString::from(tr(lang, "codeMenuNewFolder")),
            CodePrompt::Rename { .. } => SharedString::from(tr(lang, "codeMenuRename")),
        }
    }

    pub(crate) fn initial(&self) -> String {
        match self {
            CodePrompt::NewFile { .. } | CodePrompt::NewFolder { .. } => String::new(),
            CodePrompt::Rename { path } => path.rsplit('/').next().unwrap_or(path).to_string(),
        }
    }
}

/// 资源管理器的整棵树：只加载用户展开过的文件夹（懒加载）。
#[derive(Default)]
pub(crate) struct CodeExplorer {
    /// 相对路径 -> 该文件夹的直接子项；根文件夹记在 `""` 下。
    pub(crate) children: BTreeMap<String, Vec<code_rs::CodeEntry>>,
    pub(crate) expanded: BTreeSet<String>,
    pub(crate) active: Option<String>,
    pub(crate) error: Option<String>,
}

/// 媒体页签的加载阶段：ffprobe 探测中 / 就绪 / 失败。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum CodeMediaPhase {
    #[default]
    Loading,
    Ready,
    Failed,
}

/// 媒体详细信息层的页签：只列出当前文件真实存在的轨道类型。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum CodeMediaInfoTab {
    #[default]
    General,
    Video,
    Audio,
    Subtitles,
    Other,
}

/// 当前音频 / 视频页签的原生播放状态。
///
/// 一次只保留一个媒体会话：切到别的页签、关闭文件或离开代码上下文就停止
/// 播放并丢弃播放器（ADR-184）。播放器在第一次点播放时才创建，打开页签
/// 只做后台 ffprobe 探测，所以不会有「一打开就出声」的意外。
pub(crate) struct CodeMediaSession {
    pub(crate) path: String,
    pub(crate) absolute_path: PathBuf,
    pub(crate) kind: CodeMediaKind,
    pub(crate) phase: CodeMediaPhase,
    pub(crate) metadata: Option<media_rs::MediaMetadata>,
    pub(crate) error: Option<String>,
    /// 探测成功但既没有音频也没有视频（例如把图片改名成音频后缀）。
    pub(crate) unsupported: bool,
    /// 音视频详情层状态；关闭后焦点回到打开它的按钮。
    pub(crate) info_open: bool,
    pub(crate) info_tab: CodeMediaInfoTab,
    pub(crate) info_focus: Option<FocusHandle>,
    pub(crate) info_return_focus: Option<FocusHandle>,
    pub(crate) player: Option<media_rs::MediaPlayer>,
    pub(crate) state: media_rs::PlaybackState,
    pub(crate) position: f64,
    pub(crate) duration: f64,
    pub(crate) volume: f32,
    pub(crate) muted: bool,
    /// 进度条与音量条存 0..1 的比例；倍率固定，元数据晚到也不用改范围。
    pub(crate) seek_slider: Entity<SliderState>,
    pub(crate) volume_slider: Entity<SliderState>,
    pub(crate) _subscriptions: Vec<Subscription>,
    pub(crate) seek_dragging: bool,
    /// 视频画面（或暂停时的首帧海报），直接用 GPUI 的 `RenderImage` 绘制。
    pub(crate) image: Option<Arc<RenderImage>>,
    pub(crate) frame_serial: u64,
    pub(crate) generation: u64,
}

impl CodeMediaSession {
    pub(crate) fn effective_kind(&self) -> CodeMediaKind {
        match &self.metadata {
            Some(metadata) => {
                code_effective_media_kind(self.kind, metadata.has_audio(), metadata.has_video())
            }
            None => self.kind,
        }
    }

    pub(crate) fn has_audio(&self) -> bool {
        self.metadata
            .as_ref()
            .is_some_and(|metadata| metadata.has_audio())
    }
}

/// 一个页签的内容：文本可编辑，图片/音视频是媒体预览，压缩包是条目列表，
/// 二进制 / 非 UTF-8 文本是文件信息卡（ADR-201）。
pub(crate) enum CodeTabContent {
    Text {
        editor: Entity<EditorState>,
    },
    Media(CodeMediaKind),
    Archive(Box<archive::CodeArchiveTab>),
    Binary,
    /// 文件编辑区里的网页地址（ADR-238）：没有磁盘路径，由独立 WebView2 子窗口显示。
    Web(CodeWebTab),
    /// 任务检查点里单个文件的只读 diff（ADR-222）：数据来自 checkpoint 仓库，
    /// 不回写磁盘，也不参与普通文件页签的按路径判重。
    Diff {
        state: Entity<gpui_kit::component::diff::DiffState>,
        notice: Option<String>,
    },
}

/// 编辑器里的一个文件页签。
pub(crate) struct CodeTab {
    /// 页签在本窗口里的唯一键：普通文件页签就是 `path`；检查点的 diff / 已删除
    /// 文件快照页签用带任务前缀的键，这样同一文件可以同时开内容页签与 diff 页签
    /// （ADR-222）。
    pub(crate) key: String,
    pub(crate) path: String,
    /// 最近一次从磁盘读到 / 写回磁盘的内容，用来判断「未保存」；媒体与
    /// 压缩包页签没有文本，记空串。
    pub(crate) saved: String,
    pub(crate) content: CodeTabContent,
    /// 打开时记下的文件字节数，供媒体与二进制信息卡显示（`stat_file` 失败记 0）。
    pub(crate) size: u64,
    /// 右键菜单「固定」后为真（ADR-136）：页签显示图钉、稳定排到页签条左侧，
    /// 并且不被「关闭其他 / 左侧 / 右侧 / 全部」批量关掉。
    pub(crate) pinned: bool,
    /// 这个文本页签当前按哪种方式读（ADR-199）：切走再回来保持原样；
    /// 媒体与归档页签不用它。
    pub(crate) open_mode: open_with::CodeOpenMode,
    /// 文本编辑器的 `InputEvent::Change` 订阅：MD 混合靠它让右侧预览随输入
    /// 重画，页签关闭时随 `CodeTab` 一起释放。
    pub(crate) editor_subscription: Option<Subscription>,
    /// 只读文本快照（任务删掉的文件）：编辑器可以选中复制，但不能写回磁盘。
    pub(crate) read_only: bool,
    /// 从任务检查点打开的内容 / diff：右键菜单不再把它当作磁盘文件重开或加入
    /// 聊天（ADR-222）。
    pub(crate) checkpoint_view: bool,
}

/// 终端面板的会话：子进程、VT 屏幕、解码器与自动滚动句柄。
pub(crate) struct CodeTerminalSession {
    pub(crate) terminal: terminal_rs::Terminal,
    pub(crate) screen: terminal_rs::TerminalScreen,
    pub(crate) decoder: terminal_rs::Utf8Decoder,
    pub(crate) shell: String,
    pub(crate) alive: bool,
    pub(crate) exit_code: Option<i32>,
    pub(crate) scroll: ScrollHandle,
    pub(crate) lines: usize,
}

/// 整页编程模式的状态。窗口开着时为 `open = true`，关掉即复位。
#[derive(Default)]
pub(crate) struct CodeMode {
    pub(crate) open: bool,
    pub(crate) workspace_id: String,
    pub(crate) workspace_name: String,
    pub(crate) root_path: String,
    pub(crate) root: Option<PathBuf>,
    pub(crate) view: CodeView,
    pub(crate) side_open: bool,
    /// 左侧面板宽度（源 `sideWidth`，默认 300，拖动范围 200–480）。
    pub(crate) side_width: f32,
    /// 最右侧「智能体」列是否展开（源 `aiOpen`，默认展开）。
    pub(crate) ai_open: bool,
    /// 智能体列宽度（源 `aiWidth`，默认 340，不写盘）。
    pub(crate) ai_width: f32,
    pub(crate) terminal_open: bool,
    pub(crate) notice: Option<String>,
    pub(crate) confirm_leave: bool,
    pub(crate) explorer: CodeExplorer,
    pub(crate) search_input: Option<Entity<InputState>>,
    pub(crate) search_subscription: Option<Subscription>,
    pub(crate) search: Option<code_rs::CodeSearchResponse>,
    pub(crate) search_error: Option<String>,
    pub(crate) search_busy: bool,
    pub(crate) search_gen: u64,
    pub(crate) git: Option<code_rs::CodeGitResponse>,
    pub(crate) git_busy: bool,
    pub(crate) git_error: Option<String>,
    pub(crate) git_generation: u64,
    pub(crate) git_tree_view: bool,
    pub(crate) git_collapsed: BTreeSet<String>,
    pub(crate) tabs: Vec<CodeTab>,
    /// 下一个未命名页签的序号（`untitled:1`、`untitled:2`…），关闭后不回收。
    pub(crate) untitled_serial: u64,
    /// 下一个网页页签的序号（`web:1`、`web:2`…），关闭后不回收。
    pub(crate) web_serial: u64,
    /// 未命名页签的原生另存为对话框是否已经弹出（防止连按 Ctrl+S 开多个模态）。
    pub(crate) untitled_save_pending: bool,
    /// HTML 预览的 WebView2 子窗口：第一次把 HTML 页签切到预览时异步创建，
    /// 之后在这个代码上下文里复用；切走只隐藏（ADR-147）。
    pub(crate) html_preview: Option<Rc<doc_preview::CodeHtmlPreview>>,
    pub(crate) html_preview_loading: bool,
    pub(crate) html_preview_error: Option<String>,
    /// 创建 / 释放代号：释放代码上下文后迟到的创建回调按代号丢弃。
    pub(crate) html_preview_generation: u64,
    /// 面包屑右端「打开方式」菜单是否展开。HTML 预览是原生 WebView2 子窗口，
    /// 会盖住 GPUI 弹层，所以菜单开着时先让位（同 ADR-156）。
    pub(crate) open_with_menu_open: bool,
    /// 资源管理器右键「打开方式…」的 Command 命令面板是否开着（ADR-289）。
    /// 与 `open_with_menu_open` 一样，弹层期间让原生 WebView2 子窗口先让位。
    pub(crate) open_with_palette_open: bool,
    /// 实时预览的文件监视器（ADR-219）：当前工作区根目录与 `notify` 句柄；
    /// 最后一个实时预览页签关闭 / 切回其它方式时停止。
    pub(crate) live_preview: Option<live_preview::CodeLivePreview>,
    /// `ngylive` 协议处理器与窗口重载循环共享的状态：根目录、未保存编辑器
    /// 缓冲区覆盖与文件 / 输入变化版本号（ADR-231）。
    pub(crate) live_preview_shared: Arc<code_rs::LivePreviewState>,
    /// 每次启动监视器递增；旧的 400ms 重载循环看到代号变了就退出。
    pub(crate) live_preview_reload_gen: u64,
    /// 当前媒体页签的原生播放会话（ADR-184）。
    pub(crate) media: Option<CodeMediaSession>,
    /// 迟到回调的代号：切工作区 / 换文件时丢弃旧一轮的探测与转码结果。
    pub(crate) media_generation: u64,
    /// 当前图片页签的查看器状态（ADR-278）：适应 / 1:1、旋转、翻转、详细信息。
    pub(crate) image: Option<image_view::CodeImageView>,
    pub(crate) image_generation: u64,
    pub(crate) active_tab: Option<String>,
    /// 编辑器页签条的横向滚动位置；切到视口外的页签时由
    /// `reveal_active_code_tab` 把当前页签滚进可见区域。
    pub(crate) tabs_scroll: ScrollHandle,
    /// 面包屑行的横向滚动位置：深路径在窄编辑区里把文件名一段滚进视野。
    pub(crate) breadcrumbs_scroll: ScrollHandle,
    pub(crate) file_error: Option<String>,
    pub(crate) prompt: Option<CodePrompt>,
    pub(crate) prompt_input: Option<Entity<InputState>>,
    pub(crate) prompt_subscription: Option<Subscription>,
    pub(crate) prompt_error: Option<String>,
    pub(crate) delete_pending: Option<String>,
    /// 拖入的工作区外文件在确认层的待决列表（ADR-181）；`None` 就是没有确认层。
    pub(crate) outside_prompt: Option<CodeOutsidePrompt>,
    pub(crate) terminal: Option<CodeTerminalSession>,
    pub(crate) terminal_error: Option<String>,
    pub(crate) terminal_generation: u64,
    pub(crate) terminal_focus: Option<FocusHandle>,
    /// 文件编辑区容器的焦点句柄：点开预览 / 图片 / diff / 二进制信息卡等
    /// 非文本正文时，焦点落在这里，Ctrl+W 等编辑器快捷键才会继续生效。
    pub(crate) file_editor_focus: Option<FocusHandle>,
}

impl Shell {
    /// 从任务台的工作区入口打开编程模式：解析根目录、读根列表、备好搜索输入
    /// 与终端并进入整页。原网页由工作区下拉菜单的「编程模式」触发。
    pub(crate) fn open_code_mode(
        &mut self,
        workspace_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.workbench.right_panel = None;
        self.workbench.dock_note = None;
        if let Err(error) = self.prepare_code_context(workspace_id, true, true, window, cx) {
            eprintln!("[code] open workspace {workspace_id} failed: {error}");
            self.code.notice = Some(error);
            cx.notify();
            return;
        }
        // 源 `bindCodeWorkspace`：进入编程模式时把智能体列绑到该工作区的最新会话
        // （没有就建一个），清空任务搜索、回任务详情页签，任务列表才显示当前工作区。
        self.bind_code_workspace_session(workspace_id, window, cx);
        cx.notify();
    }

    /// 解析工作区并备好代码面板上下文（文件树、搜索框、终端焦点句柄）。
    /// `open` 为整页编程模式（含终端）；工作台右侧停靠面板传 `open=false`、
    /// `with_terminal=false`，终端由点终端按钮时再启动。
    pub(crate) fn prepare_code_context(
        &mut self,
        workspace_id: &str,
        open: bool,
        with_terminal: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let Some(workspace) = self
            .data
            .workspaces
            .iter()
            .find(|workspace| workspace.workspace_id == workspace_id)
            .cloned()
        else {
            return Err(tr(self.lang, "workspaceListEmpty").to_string());
        };
        let lang = self.lang;
        let base = std::env::current_dir().unwrap_or_else(|_| self.policy_root.clone());
        let root =
            code_rs::workspace_root(&workspace.root_path, &base).map_err(|error| error.detail)?;
        eprintln!(
            "[code] open workspace={} name={} root={}",
            workspace.workspace_id,
            workspace.name,
            root.display()
        );
        self.release_code_context();
        let mut code = CodeMode {
            open,
            workspace_id: workspace.workspace_id.clone(),
            workspace_name: workspace.name.clone(),
            root_path: workspace.root_path.clone(),
            root: Some(root.clone()),
            view: CodeView::Explorer,
            side_open: open,
            side_width: CODE_SIDE_WIDTH,
            ai_open: open,
            ai_width: CODE_AI_WIDTH,
            terminal_open: with_terminal,
            // 新建代码上下文时取窗口偏好里的默认视图（ADR-139）；面板菜单里的
            // 切换只改本次的 `git_tree_view`，不回写 `ui.json`。
            git_tree_view: self.git_view_default.tree(),
            ..CodeMode::default()
        };
        match code_rs::read_tree(&root, "") {
            Ok(listing) => {
                code.explorer
                    .children
                    .insert(String::new(), listing.entries);
            }
            Err(error) => code.explorer.error = Some(error.detail),
        }
        let search_input =
            cx.new(|cx| InputState::new(window, cx).placeholder(tr(lang, "codeSearchPlaceholder")));
        let search_subscription = cx.subscribe(&search_input, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.run_code_search(cx);
            }
            cx.notify();
        });
        code.search_input = Some(search_input);
        code.search_subscription = Some(search_subscription);
        code.terminal_focus = Some(cx.focus_handle());
        code.file_editor_focus = Some(cx.focus_handle());
        let terminal_focus = code.terminal_focus.clone();
        self.code = code;
        if open && let Some(focus) = terminal_focus {
            window.focus(&focus, cx);
        }
        if with_terminal {
            self.start_code_terminal(cx);
        }
        Ok(())
    }

    /// 释放代码面板上下文：关终端、丢弃迟到回调并回到默认值。
    pub(crate) fn release_code_context(&mut self) {
        self.code.terminal_generation += 1;
        self.code.search_gen += 1;
        self.code.git_generation += 1;
        self.code.html_preview_generation += 1;
        self.code.media_generation += 1;
        self.code.media = None;
        if let Some(session) = self.code.terminal.as_mut() {
            session.terminal.close();
        }
        if let Some(preview) = &self.code.html_preview {
            preview.hide();
        }
        self.hide_all_code_web_views();
        self.code = CodeMode::default();
    }

    /// 离开编程模式前先看有没有未保存页签；有则弹确认层。
    pub(crate) fn request_close_code_mode(&mut self, cx: &mut Context<Self>) {
        if self.code_has_dirty_tabs(cx) {
            self.code.confirm_leave = true;
        } else {
            self.close_code_mode(cx);
        }
    }

    pub(crate) fn close_code_mode(&mut self, cx: &mut Context<Self>) {
        eprintln!("[code] close workspace={}", self.code.workspace_id);
        self.release_code_context();
        cx.notify();
    }

    pub(crate) fn code_has_dirty_tabs(&self, cx: &Context<Self>) -> bool {
        self.code.tabs.iter().any(|tab| match &tab.content {
            CodeTabContent::Text { editor } => {
                code_tab_dirty(editor.read(cx).value().as_ref(), &tab.saved)
            }
            _ => false,
        })
    }

    pub(crate) fn select_code_view(&mut self, view: CodeView, cx: &mut Context<Self>) {
        self.code.view = view;
        self.code.side_open = true;
        if view == CodeView::Source {
            self.refresh_code_git(cx);
        }
        cx.notify();
    }

    /// 编程模式的整页：顶栏、活动栏 / 侧栏 / 编辑区（含终端）/ 智能体列、状态栏与模态层。
    pub(crate) fn code_page(
        &self,
        viewport_width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let key_target = cx.weak_entity();
        let side_width = if self.code.side_open {
            self.code.side_width
        } else {
            0.
        };
        let ai_side_width = side_width;
        let ai_drag_target: WeakEntity<Self> = cx.weak_entity();
        let side_drag_target: WeakEntity<Self> = cx.weak_entity();
        let side_ai_open = self.code.ai_open;
        let side_ai_width = self.code.ai_width;
        let mut root = v_flex()
            .id("code-mode-root")
            .relative()
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .on_key_down(move |event, window, app| {
                let modifiers = event.keystroke.modifiers;
                if !(modifiers.control || modifiers.platform) {
                    return;
                }
                let key = event.keystroke.key.to_ascii_lowercase();
                if key == "s" {
                    let target = key_target.clone();
                    let _ = target.update(app, |this, cx| this.save_active_code_tab(window, cx));
                }
            })
            .child(self.code_top_bar(window, cx, &theme))
            .child(
                h_flex()
                    .flex_1()
                    .min_h(px(0.))
                    .w_full()
                    .items_stretch()
                    .on_drag_move::<CodeAiDrag>(move |event, window, cx| {
                        // 智能体列在最右：行容器右边缘减指针就是新宽度；编辑器由
                        // 同一行的弹性列吸收变化（与工作台停靠面板同形）。
                        let width = clamp_code_ai_width(
                            (event.bounds.right() - event.event.position.x).as_f32(),
                            viewport_width,
                            ai_side_width,
                        );
                        let target = ai_drag_target.clone();
                        let _ = target.update(cx, |this, cx| {
                            if this.code.ai_width != width {
                                this.code.ai_width = width;
                                cx.notify();
                            }
                        });
                        window.refresh();
                    })
                    .on_drag_move::<CodeSideDrag>(move |event, window, cx| {
                        // 左侧面板在最左：指针位置减行容器左缘就是新宽度。
                        let width = clamp_code_side_width(
                            (event.event.position.x - event.bounds.left()).as_f32(),
                            viewport_width,
                            side_ai_open,
                            side_ai_width,
                        );
                        let target = side_drag_target.clone();
                        let _ = target.update(cx, |this, cx| {
                            if this.code.side_width != width {
                                this.code.side_width = width;
                                cx.notify();
                            }
                        });
                        window.refresh();
                    })
                    .child(self.code_activity_bar(cx, &theme))
                    .when(self.code.side_open, |el| {
                        el.child(
                            div()
                                .relative()
                                .w(px(self.code.side_width))
                                .h_full()
                                .flex_shrink_0()
                                .border_r_1()
                                .border_color(theme.border)
                                .child(self.code_side_panel(cx, &theme))
                                .child(
                                    resize_handle::<CodeSideDrag, CodeSideDrag>(
                                        "code-side-handle",
                                        Axis::Horizontal,
                                    )
                                    .inside(HandleEdge::Trailing)
                                    .on_drag(CodeSideDrag, |drag, _, _, cx| {
                                        cx.new(|_| drag.clone())
                                    }),
                                ),
                        )
                    })
                    .child(self.code_work_area(cx, &theme))
                    .when(self.code.ai_open, |el| {
                        el.child(self.code_agent_pane(cx, &theme, viewport_width))
                    }),
            )
            .child(self.code_status_bar(cx, &theme));
        if self.code.prompt.is_some() {
            root = root.child(self.code_prompt_modal(cx));
        }
        if self.code.delete_pending.is_some() {
            root = root.child(self.code_delete_modal(cx));
        }
        if self.code.confirm_leave {
            root = root.child(self.code_leave_modal(cx));
        }
        if self.workspace_form_open {
            root = root.child(self.workspace_modal(cx));
        }
        if self.code.outside_prompt.is_some() {
            root = root.child(self.code_outside_modal(cx));
        }
        if self
            .code
            .media
            .as_ref()
            .is_some_and(|session| session.info_open)
        {
            root = root.child(self.code_media_info_modal(cx));
        }
        // 智能体列里的任务列表 / 详情 / 日志复用任务台的面板，它们打开的模态层
        // （删除确认、批量删除、全屏日志 / 结果）同样挂在编程模式根上：整页模式
        // 不再经过 `render.rs` 的窗口级模态层。
        if self.task_delete_pending.is_some() {
            root = root.child(self.task_delete_modal(cx));
        }
        if self.event_fullscreen.is_some() {
            root = root.child(self.event_fullscreen_modal(cx));
        }
        if self.event_clean.is_some() {
            root = root.child(self.event_clean_modal(cx));
        }
        if self.task_pane.result_fullscreen {
            root = root.child(self.task_result_fullscreen_modal(cx));
        }
        if self.task_pane.panel_fullscreen {
            root = root.child(self.task_panel_fullscreen_modal(cx));
        }
        if self.task_batch_delete_pending {
            root = root.child(self.task_batch_delete_modal(cx));
        }
        root.into_any_element()
    }

    fn code_work_area(&self, cx: &mut Context<Self>, theme: &Theme) -> AnyElement {
        v_flex()
            .flex_1()
            .min_w(px(0.))
            .h_full()
            .min_h(px(0.))
            .child(self.code_editor_pane(cx, theme))
            .when(self.code.terminal_open, |el| {
                el.child(self.code_terminal_pane(cx, theme))
            })
            .into_any_element()
    }

    fn code_side_panel(&self, cx: &mut Context<Self>, theme: &Theme) -> AnyElement {
        match self.code.view {
            CodeView::Explorer => self.code_explorer_panel(cx, theme),
            CodeView::Search => self.code_search_panel(cx, theme),
            CodeView::Source => self.code_source_panel(cx, theme),
        }
    }
}
