//! 编程模式（ADR-111）：从任务台工作区进入的整窗代码工作台。
//!
//! 原网页的 `CodeModePage.jsx` 把资源管理器、搜索、版本控制、终端、编辑器与
//! AI 面板拼成一页；窗口用同一层状态 `CodeMode` 顶上，整页盖住侧栏与任务台。
//! 状态与面板各自拆文件：`explorer` / `search` / `source` / `editor` / `terminal` /
//! `modals`，纯逻辑在 `model.rs` 里便于测试。

use std::collections::{BTreeMap, BTreeSet};

use gpui_kit::FocusHandle;
use gpui_kit::assets::IconName;

use crate::*;

pub(crate) mod editor;
pub(crate) mod explorer;
pub(crate) mod modals;
pub(crate) mod model;
pub(crate) mod search;
pub(crate) mod source;
pub(crate) mod terminal;

pub(crate) use model::*;

pub(crate) const CODE_SIDE_WIDTH: f32 = 280.;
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

/// 编辑器里的一个文件页签。
pub(crate) struct CodeTab {
    pub(crate) path: String,
    /// 最近一次从磁盘读到 / 写回磁盘的内容，用来判断「未保存」。
    pub(crate) saved: String,
    pub(crate) editor: Entity<EditorState>,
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
    pub(crate) active_tab: Option<String>,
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
            terminal_open: with_terminal,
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
        if let Some(session) = self.code.terminal.as_mut() {
            session.terminal.close();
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
        self.code
            .tabs
            .iter()
            .any(|tab| code_tab_dirty(tab.editor.read(cx).value().as_ref(), &tab.saved))
    }

    pub(crate) fn select_code_view(&mut self, view: CodeView, cx: &mut Context<Self>) {
        self.code.view = view;
        self.code.side_open = true;
        if view == CodeView::Source {
            self.refresh_code_git(cx);
        }
        cx.notify();
    }

    /// 编程模式的整页：顶栏、活动栏 / 侧栏 / 编辑区（含终端）、状态栏与模态层。
    pub(crate) fn code_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let key_target = cx.weak_entity();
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
                    .child(self.code_work_area(cx, &theme)),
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
            .w(px(44.))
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
            let dirty = code_tab_dirty(tab.editor.read(cx).value().as_ref(), &tab.saved);
            let state = if dirty {
                tr(lang, "codeFileUnsaved")
            } else {
                tr(lang, "codeFileSaved")
            };
            bar = bar.child(
                div()
                    .min_w(px(0.))
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(format!(
                        "{} \u{00b7} {} \u{00b7} {}",
                        tab.path,
                        code_language_for_path(&tab.path),
                        state
                    )),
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
