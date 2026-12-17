//! 编程模式（ADR-111）：从任务台工作区进入的整窗代码工作台。
//!
//! 原网页的 `CodeModePage.jsx` 把资源管理器、搜索、版本控制、终端、编辑器与
//! AI 面板拼成一页；窗口用同一层状态 `CodeMode` 顶上，整页盖住侧栏与任务台。
//! 状态与面板各自拆文件：`explorer` / `search` / `source` / `editor` / `terminal` /
//! `modals`，纯逻辑在 `model.rs` 里便于测试。

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use gpui_kit::FocusHandle;
use gpui_kit::assets::IconName;

use crate::*;

pub(crate) mod agent_pane;
pub(crate) mod editor;
pub(crate) mod doc_preview;
pub(crate) mod explorer;
pub(crate) mod media_control;
pub(crate) mod media_player;
pub(crate) mod modals;
pub(crate) mod model;
pub(crate) mod preview;
pub(crate) mod search;
pub(crate) mod source;
pub(crate) mod tab_menu;
pub(crate) mod terminal;

use agent_pane::{CodeAiDrag, clamp_code_ai_width};

pub(crate) use model::*;

pub(crate) const CODE_SIDE_WIDTH: f32 = 280.;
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

/// 打开文件被拒绝的两种原因（源 `useCodeFiles` 的 `413` / `415`）：二进制不能
/// 当文本编辑，过大的文件读不完整；两者都仍然留下一个显示文件信息的页签。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CodeBlockedReason {
    Binary,
    TooLarge,
}

/// 媒体准备到哪一步。源 `useMediaSource` 的 `probing` / `preparing` / `ready` /
/// `failed`：转码可能要几分钟，窗口得把进度画出来而不是卡住。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum MediaPreparePhase {
    #[default]
    Probing,
    Preparing,
    Ready,
    Failed,
}

/// 当前媒体文件的准备状态（一次只准备一个文件）。
#[derive(Clone, Debug, Default)]
pub(crate) struct MediaPrepareState {
    pub(crate) path: String,
    pub(crate) phase: MediaPreparePhase,
    pub(crate) progress: f64,
    pub(crate) error: Option<String>,
}

/// 一个页签的内容：文本可编辑，图片/音视频是媒体预览，被拒绝的文件是文件信息卡。
pub(crate) enum CodeTabContent {
    Text { editor: Entity<EditorState> },
    Media(CodeMediaKind),
    Blocked(CodeBlockedReason),
}

/// 编辑器里的一个文件页签。
pub(crate) struct CodeTab {
    pub(crate) path: String,
    /// 最近一次从磁盘读到 / 写回磁盘的内容，用来判断「未保存」；媒体与
    /// 被拒绝的页签没有文本，记空串。
    pub(crate) saved: String,
    pub(crate) content: CodeTabContent,
    /// 打开时记下的文件字节数，供媒体 / 阻断卡片显示（`stat_file` 失败记 0）。
    pub(crate) size: u64,
    /// 右键菜单「固定」后为真（ADR-136）：页签显示图钉、稳定排到页签条左侧，
    /// 并且不被「关闭其他 / 左侧 / 右侧 / 全部」批量关掉。
    pub(crate) pinned: bool,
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
    /// 当前按「预览」读的页签路径（源 `CodeEditorPane.jsx` 的 `previewPath`）：
    /// 预览是某一份文件的一种读法，不是全局开关——切到别的页签显示源码，切
    /// 回来仍显示预览（ADR-147）。
    pub(crate) preview_path: Option<String>,
    /// HTML 预览的 WebView2 子窗口：第一次把 HTML 页签切到预览时异步创建，
    /// 之后在这个代码上下文里复用；切走只隐藏（ADR-147）。
    pub(crate) html_preview: Option<Rc<doc_preview::CodeHtmlPreview>>,
    pub(crate) html_preview_loading: bool,
    pub(crate) html_preview_error: Option<String>,
    /// 创建 / 释放代号：释放代码上下文后迟到的创建回调按代号丢弃。
    pub(crate) html_preview_generation: u64,
    /// 内嵌音视频播放器（ADR-175）：转码完成后建的 WebView2 子窗口，跟着
    /// 代码上下文一起创建 / 释放；切换页签时只隐藏不销毁。
    pub(crate) media_player: Option<Rc<media_player::CodeMediaPlayer>>,
    pub(crate) media_prepare: Option<MediaPrepareState>,
    /// 迟到回调的代号：切工作区 / 换文件时丢弃旧一轮的探测与转码结果。
    pub(crate) media_generation: u64,
    pub(crate) active_tab: Option<String>,
    /// 编辑器页签条的横向滚动位置；切到视口外的页签时由
    /// `reveal_active_code_tab` 把当前页签滚进可见区域。
    pub(crate) tabs_scroll: ScrollHandle,
    pub(crate) file_error: Option<String>,
    pub(crate) prompt: Option<CodePrompt>,
    pub(crate) prompt_input: Option<Entity<InputState>>,
    pub(crate) prompt_subscription: Option<Subscription>,
    pub(crate) prompt_error: Option<String>,
    pub(crate) delete_pending: Option<String>,
    pub(crate) terminal: Option<CodeTerminalSession>,
    pub(crate) terminal_error: Option<String>,
    pub(crate) terminal_generation: u64,
    pub(crate) terminal_focus: Option<FocusHandle>,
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
        let root = code_rs::workspace_root(&workspace.root_path, &base).map_err(|error| error.detail)?;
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
                code.explorer.children.insert(String::new(), listing.entries);
            }
            Err(error) => code.explorer.error = Some(error.detail),
        }
        let search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(lang, "codeSearchPlaceholder"))
        });
        let search_subscription = cx.subscribe(&search_input, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.run_code_search(cx);
            }
            cx.notify();
        });
        code.search_input = Some(search_input);
        code.search_subscription = Some(search_subscription);
        code.terminal_focus = Some(cx.focus_handle());
        let terminal_focus = code.terminal_focus.clone();
        self.code = code;
        if open
            && let Some(focus) = terminal_focus
        {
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
        self.code.media_prepare = None;
        self.code.media_player = None;
        if let Some(session) = self.code.terminal.as_mut() {
            session.terminal.close();
        }
        if let Some(preview) = &self.code.html_preview {
            preview.hide();
        }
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
            CodeTabContent::Media(_) | CodeTabContent::Blocked(_) => false,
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
    pub(crate) fn code_page(&self, viewport_width: f32, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let key_target = cx.weak_entity();
        let ai_side_width = if self.code.side_open {
            CODE_SIDE_WIDTH
        } else {
            0.
        };
        let ai_drag_target: WeakEntity<Self> = cx.weak_entity();
        let mut root = v_flex()
            .id("code-mode-root")
            .relative()
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .on_key_down(move |event, _, app| {
                let modifiers = event.keystroke.modifiers;
                if !(modifiers.control || modifiers.platform) {
                    return;
                }
                let key = event.keystroke.key.to_ascii_lowercase();
                let target = key_target.clone();
                match key.as_str() {
                    "s" => {
                        let _ = target.update(app, |this, cx| this.save_active_code_tab(cx));
                    }
                    "w" => {
                        let _ = target.update(app, |this, cx| this.close_active_code_tab(cx));
                    }
                    _ => {}
                }
            })
            .child(self.code_top_bar(cx, &theme))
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
                    .child(self.code_activity_bar(cx, &theme))
                    .when(self.code.side_open, |el| {
                        el.child(
                            div()
                                .w(px(CODE_SIDE_WIDTH))
                                .h_full()
                                .flex_shrink_0()
                                .border_r_1()
                                .border_color(theme.border)
                                .child(self.code_side_panel(cx, &theme)),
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
        // 智能体列里的任务列表 / 详情 / 日志复用任务台的面板，它们打开的模态层
        // （删除确认、批量删除、全屏日志 / 结果）同样挂在编程模式根上：整页模式
        // 不再经过 `render.rs` 的窗口级模态层。
        if self.task_delete_pending.is_some() {
            root = root.child(self.task_delete_modal(cx));
        }
        if self.event_fullscreen {
            root = root.child(self.event_fullscreen_modal(cx));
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

    fn code_top_bar(&self, cx: &mut Context<Self>, theme: &Theme) -> AnyElement {
        let lang = self.lang;
        let weak = cx.weak_entity();
        let ai_target = weak.clone();
        let back_target = weak.clone();
        let terminal_target = weak;
        h_flex()
            .items_center()
            .gap_2()
            .px_3()
            .py_1()
            .flex_shrink_0()
            .border_b_1()
            .border_color(theme.border)
            .child(
                Button::new("code-back")
                    .ghost()
                    .compact()
                    .icon(IconName::ChevronLeft)
                    .label(tr(lang, "codeBackShort"))
                    .tooltip(tr(lang, "codeBackToConsole"))
                    .on_click(move |_, _, cx| {
                        let target = back_target.clone();
                        let _ = target.update(cx, |this, cx| {
                            this.request_close_code_mode(cx);
                            cx.notify();
                        });
                    }),
            )
            .child(div().w(px(1.)).h(px(18.)).bg(theme.border))
            .child(
                v_flex()
                    .flex_1()
                    .min_w(px(0.))
                    .gap(px(1.))
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(self.code.workspace_name.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(self.code.root_path.clone()),
                    ),
            )
            // 顶栏右端按源 `CodeModePage.jsx`：「AI 面板」标签 + 关闭 / 展开开关，
            // 分隔线之后是终端开关。
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr(lang, "codeAiPanelLabel")),
            )
            .child(
                Button::new("code-ai-toggle")
                    .ghost()
                    .compact()
                    .label(tr(
                        lang,
                        if self.code.ai_open {
                            "codeAiPanelClose"
                        } else {
                            "codeAiPanelExpand"
                        },
                    ))
                    .on_click(move |_, _, cx| {
                        let target = ai_target.clone();
                        let _ = target.update(cx, |this, cx| {
                            this.code.ai_open = !this.code.ai_open;
                            cx.notify();
                        });
                    }),
            )
            .child(div().w(px(1.)).h(px(16.)).bg(theme.border))
            .child(
                Button::new("code-terminal-toggle")
                    .ghost()
                    .compact()
                    .icon(IconName::SquareTerminal)
                    .label(tr(lang, "codeViewTerminal"))
                    .on_click(move |_, window, cx| {
                        let target = terminal_target.clone();
                        let _ = target.update(cx, |this, cx| {
                            this.toggle_code_terminal(window, cx);
                            cx.notify();
                        });
                    }),
            )
            .into_any_element()
    }

    fn code_rail_button(
        &self,
        cx: &mut Context<Self>,
        id: &'static str,
        icon: IconName,
        view: CodeView,
        label: &'static str,
    ) -> Button {
        let weak = cx.weak_entity();
        let active = self.code.side_open && self.code.view == view;
        let button = Button::new(id).compact().icon(icon).tooltip(label);
        let button = if active {
            button.primary()
        } else {
            button.ghost()
        };
        button.on_click(move |_, _, cx| {
            let target = weak.clone();
            let _ = target.update(cx, |this, cx| {
                this.select_code_view(view, cx);
            });
        })
    }

    fn code_activity_bar(&self, cx: &mut Context<Self>, theme: &Theme) -> AnyElement {
        let lang = self.lang;
        let weak = cx.weak_entity();
        let terminal_target = weak;
        let terminal_active = self.code.terminal_open;
        let mut rail = v_flex()
            .w(px(CODE_ACTIVITY_WIDTH))
            .h_full()
            .flex_shrink_0()
            .items_center()
            .gap_1()
            .py_2()
            .border_r_1()
            .border_color(theme.border)
            .child(self.code_rail_button(
                cx,
                "code-rail-explorer",
                IconName::FolderOpen,
                CodeView::Explorer,
                tr(lang, "codeViewExplorer"),
            ))
            .child(self.code_rail_button(
                cx,
                "code-rail-search",
                IconName::Search,
                CodeView::Search,
                tr(lang, "codeViewSearch"),
            ))
            .child(self.code_rail_button(
                cx,
                "code-rail-source",
                IconName::GitBranch,
                CodeView::Source,
                tr(lang, "codeViewSource"),
            ))
            .child(div().flex_1());
        let terminal_button = Button::new("code-rail-terminal")
            .compact()
            .icon(IconName::SquareTerminal)
            .tooltip(tr(lang, "codeViewTerminal"));
        let terminal_button = if terminal_active {
            terminal_button.primary()
        } else {
            terminal_button.ghost()
        };
        rail = rail.child(terminal_button.on_click(move |_, window, cx| {
            let target = terminal_target.clone();
            let _ = target.update(cx, |this, cx| {
                this.toggle_code_terminal(window, cx);
                cx.notify();
            });
        }));
        rail.into_any_element()
    }

    fn code_side_panel(&self, cx: &mut Context<Self>, theme: &Theme) -> AnyElement {
        match self.code.view {
            CodeView::Explorer => self.code_explorer_panel(cx, theme),
            CodeView::Search => self.code_search_panel(cx, theme),
            CodeView::Source => self.code_source_panel(cx, theme),
        }
    }

    fn code_status_bar(&self, cx: &mut Context<Self>, theme: &Theme) -> AnyElement {
        let lang = self.lang;
        let mut bar = h_flex()
            .items_center()
            .gap_2()
            .px_3()
            .py_1()
            .flex_shrink_0()
            .border_t_1()
            .border_color(theme.border)
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(
                div()
                    .whitespace_nowrap()
                    .child(self.code.workspace_name.clone()),
            );
        if let Some(tab) = self.active_tab_ref() {
            let detail = match &tab.content {
                CodeTabContent::Text { editor } => {
                    let dirty = code_tab_dirty(editor.read(cx).value().as_ref(), &tab.saved);
                    let state = if dirty {
                        tr(lang, "codeFileUnsaved")
                    } else {
                        tr(lang, "codeFileSaved")
                    };
                    format!("{} \u{00b7} {}", code_language_for_path(&tab.path), state)
                }
                CodeTabContent::Media(_) => tr(lang, "codeFileMedia").to_string(),
                CodeTabContent::Blocked(_) => tr(lang, "codeFileBlocked").to_string(),
            };
            bar = bar.child(
                div()
                    .min_w(px(0.))
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(format!("{} \u{00b7} {}", tab.path, detail)),
            );
        }
        if let Some(notice) = &self.code.notice {
            bar = bar.child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_color(theme.red)
                    .child(notice.clone()),
            );
        }
        bar.into_any_element()
    }
}
