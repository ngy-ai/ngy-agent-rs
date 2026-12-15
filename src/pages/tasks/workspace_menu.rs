//! 任务台会话列的工作区右键菜单（ADR-112）：菜单五项的纯规则、菜单填充、
//! 重命名 / 查看根路径两层窗口级模态层，以及复制根路径的回执。
//!
//! 源 `SessionTabs.jsx` 的工作区节点 `onContextMenu` 打开 `wsMenu`。桌面端弹层
//! 由 gpui-component 的 `ContextMenu` 挂在 `session_group_header` 上，点哪项就在
//! 对应闭包里调这里的方法；弹层点完即收，所以复制结果不在菜单项上写「已复制」，
//! 改在会话列标题下亮 1600ms（与源同一时长）。

use std::rc::Rc;
use std::time::Duration;

use crate::*;

/// 源 `COPY_FEEDBACK_MS`：复制根路径的回执亮 1600ms 后回到没有回执。
pub(crate) const WORKSPACE_COPY_FEEDBACK_MS: u64 = 1600;

/// 工作区右键菜单的五项，按源 `SessionTabs.jsx` 的渲染顺序。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WorkspaceMenuEntry {
    CodeMode,
    Rename,
    ViewRoot,
    CopyRoot,
    Delete,
}

impl WorkspaceMenuEntry {
    pub(crate) const ALL: [Self; 5] = [
        Self::CodeMode,
        Self::Rename,
        Self::ViewRoot,
        Self::CopyRoot,
        Self::Delete,
    ];

    /// 菜单项在源里的 `translate(...)` 键。`CopyRoot` 是打开时的 `wsCopyLabel`：
    /// `idle` 档即 `workspaceCopyRoot`（桌面端点击即收，不换 done/failed 文案）。
    pub(crate) fn locale_key(self) -> &'static str {
        match self {
            Self::CodeMode => "workspaceOpenCodeMode",
            Self::Rename => "sessionRename",
            Self::ViewRoot => "workspaceViewRoot",
            Self::CopyRoot => "workspaceCopyRoot",
            Self::Delete => "workspaceDelete",
        }
    }

    pub(crate) fn is_danger(self) -> bool {
        matches!(self, Self::Delete)
    }
}

/// 源的 `next.trim()`：JS 的 trim 把 BOM（U+FEFF）也算空白，Rust `str::trim`
/// 不算，这里补上；其余标点与 Unicode White_Space 两边一致。
pub(crate) fn workspace_rename_value(draft: &str) -> Option<String> {
    let trimmed = draft.trim_matches(|ch: char| ch.is_whitespace() || ch == '\u{feff}');
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

/// 删除确认的问句：源两处 `window.confirm`——`WorkspaceManager.jsx` 在确认句后
/// 追加 ` (name)`，任务台菜单经 `App.jsx::deleteWorkspaceHandler` 只问原句。
pub(crate) fn workspace_delete_question(lang: Lang, name: Option<&str>) -> String {
    let confirm = tr(lang, "workspaceDeleteConfirm");
    match name {
        Some(name) => format!("{confirm} ({name})"),
        None => confirm.to_string(),
    }
}

/// 重命名输入的默认值：源 `current?.name || ""`；找不到工作区就是空串
/// （`window.prompt` 仍会打开）。
pub(crate) fn workspace_rename_initial(workspaces: &[Workspace], workspace_id: &str) -> String {
    workspaces
        .iter()
        .find(|workspace| workspace.workspace_id == workspace_id)
        .map(|workspace| workspace.name.clone())
        .unwrap_or_default()
}

/// 「查看根路径」层的快照：源 `findWorkspace` 找不到就不开层；找到就抄下
/// `(name || "", root_path || "")` 两个字段。
pub(crate) fn workspace_root_snapshot(
    workspaces: &[Workspace],
    workspace_id: &str,
) -> Option<(String, String)> {
    workspaces
        .iter()
        .find(|workspace| workspace.workspace_id == workspace_id)
        .map(|workspace| (workspace.name.clone(), workspace.root_path.clone()))
}

/// 复制根路径写进剪贴板的文本：源 `workspace?.root_path || ""`（工作区没了
/// 也复制空串，不取消动作）。
pub(crate) fn workspace_root_path(workspaces: &[Workspace], workspace_id: &str) -> String {
    workspaces
        .iter()
        .find(|workspace| workspace.workspace_id == workspace_id)
        .map(|workspace| workspace.root_path.clone())
        .unwrap_or_default()
}

/// 复制根路径的回执句（源 `wsCopyLabel` 的 `done` 档）。
pub(crate) fn workspace_copy_notice(lang: Lang) -> String {
    tr(lang, "workspaceCopyRootDone").to_string()
}

/// 把五项填进 `ContextMenu` 的 `PopupMenu`。builder 是 `Fn`：每次展开重跑，
/// 所以面板和 id 在每次调用里现取再 clone 进各点击闭包（`task_row_menu` 同形）。
pub(crate) fn fill_workspace_menu(
    menu: PopupMenu,
    weak: WeakEntity<Shell>,
    lang: Lang,
    workspace_id: Rc<String>,
) -> PopupMenu {
    let mut menu = menu.min_w(px(WORKSPACE_MENU_WIDTH));
    for entry in WorkspaceMenuEntry::ALL {
        let mut item = PopupMenuItem::new(tr(lang, entry.locale_key()).to_string());
        if entry.is_danger() {
            item = item.danger();
        }
        let target = weak.clone();
        let id = workspace_id.clone();
        let item = item.on_click(move |_, window, cx| {
            let workspace_id = id.as_str().to_string();
            let _ = target.update(cx, |this, cx| {
                match entry {
                    WorkspaceMenuEntry::CodeMode => {
                        this.open_code_mode(&workspace_id, window, cx);
                    }
                    WorkspaceMenuEntry::Rename => {
                        this.open_workspace_rename(workspace_id, window, cx);
                    }
                    WorkspaceMenuEntry::ViewRoot => {
                        this.open_workspace_root_view(&workspace_id, window, cx);
                    }
                    WorkspaceMenuEntry::CopyRoot => {
                        this.copy_workspace_root(&workspace_id, cx);
                    }
                    WorkspaceMenuEntry::Delete => {
                        this.open_workspace_delete_from_console(workspace_id);
                    }
                }
                cx.notify();
            });
        });
        menu = menu.item(item);
    }
    menu
}

impl Shell {
    /// 打开重命名输入层（源 `beginWorkspaceRename` 的 `window.prompt`）：默认值取
    /// 当前名字，找不到工作区时为空（源 `current?.name || ""`）。
    pub(crate) fn open_workspace_rename(
        &mut self,
        workspace_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let initial = workspace_rename_initial(&self.data.workspaces, &workspace_id);
        let placeholder = tr(self.lang, "workspaceRenamePrompt");
        let input = match &self.workspace_menu.rename_input {
            Some(input) => input.clone(),
            None => cx.new(|cx| InputState::new(window, cx)),
        };
        input.update(cx, |state, cx| {
            state.set_placeholder(placeholder, window, cx);
            state.set_value(initial, window, cx);
            state.focus(window, cx);
        });
        if self.workspace_menu.rename_subscription.is_none() {
            let subscription = cx.subscribe(&input, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.submit_workspace_rename(cx);
                }
                cx.notify();
            });
            self.workspace_menu.rename_subscription = Some(subscription);
        }
        self.workspace_menu.rename_input = Some(input);
        self.workspace_menu.rename_workspace = Some(workspace_id);
        self.workspace_menu.rename_error = None;
    }

    pub(crate) fn cancel_workspace_rename(&mut self) {
        self.workspace_menu.rename_workspace = None;
        self.workspace_menu.rename_error = None;
    }

    /// 提交重命名：trim 后为空就收层、不写（源 `if (!value) return`）；成功只
    /// 改 `name`，根路径不动（源发 `{ name }`）。写失败留层、层内红字，照其它表单；
    /// 重读失败在收层后走页面红条（源全局 `setError` 同义）。
    pub(crate) fn submit_workspace_rename(&mut self, cx: &mut Context<Self>) {
        let Some(workspace_id) = self.workspace_menu.rename_workspace.clone() else {
            return;
        };
        let Some(input) = self.workspace_menu.rename_input.clone() else {
            return;
        };
        let draft = input.read(cx).value().to_string();
        let Some(name) = workspace_rename_value(&draft) else {
            self.cancel_workspace_rename();
            return;
        };
        self.workspace_menu.rename_error = None;
        let result = self.store.as_ref().map(|store| {
            store.update_workspace(
                &workspace_id,
                dao_rs::WorkspacePatch {
                    name: Some(name),
                    root_path: None,
                },
            )
        });
        match result {
            None => {}
            Some(Err(error)) => self.workspace_menu.rename_error = Some(error.detail()),
            Some(Ok(_)) => {
                self.cancel_workspace_rename();
                if let Err(error) = self.reload_workspaces() {
                    self.error = Some(error);
                }
            }
        }
    }

    /// 打开「查看根路径」层（源 `viewWorkspaceRoot`）：找不到工作区就什么都不开；
    /// 两个字段在点开时抄下来，之后列表刷新不会换掉层里的内容。
    pub(crate) fn open_workspace_root_view(
        &mut self,
        workspace_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((name, root_path)) = workspace_root_snapshot(&self.data.workspaces, workspace_id)
        else {
            return;
        };
        let input = match &self.workspace_menu.root_input {
            Some(input) => input.clone(),
            None => cx.new(|cx| InputState::new(window, cx)),
        };
        let root_path_for_input = root_path.clone();
        input.update(cx, |state, cx| {
            state.set_value(root_path_for_input, window, cx);
            state.focus(window, cx);
            // 源只读输入在 focus 时 `select()` 全选。
            state.select_all(window, cx);
        });
        self.workspace_menu.root_input = Some(input);
        self.workspace_menu.root_view = Some((name, root_path));
    }

    pub(crate) fn cancel_workspace_root_view(&mut self) {
        self.workspace_menu.root_view = None;
    }

    /// 复制根路径：剪贴板写的是 `root_path`（源 `workspace?.root_path || ""`）；
    /// gpui 的 `write_to_clipboard` 没有失败返回，所以源里 `failed` 那一档在桌面端
    /// 不可达，回执只说「已复制」。1600ms 后清掉回执，超时前再复制一次会续期
    /// （代号比对，源码的 `clearTimeout` + 重新 `setTimeout` 同义）。
    pub(crate) fn copy_workspace_root(&mut self, workspace_id: &str, cx: &mut Context<Self>) {
        let root_path = workspace_root_path(&self.data.workspaces, workspace_id);
        cx.write_to_clipboard(ClipboardItem::new_string(root_path));
        self.workspace_menu.notice_generation =
            self.workspace_menu.notice_generation.wrapping_add(1);
        let generation = self.workspace_menu.notice_generation;
        self.workspace_menu.notice = Some(workspace_copy_notice(self.lang));
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(WORKSPACE_COPY_FEEDBACK_MS))
                .await;
            if let Some(shell) = this.upgrade() {
                shell.update(cx, |this, cx| {
                    if this.workspace_menu.notice_generation == generation {
                        this.workspace_menu.notice = None;
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    /// 菜单里的「删除工作空间」：源走 `App.jsx::deleteWorkspaceHandler`，
    /// `window.confirm` 只问 `workspaceDeleteConfirm` 不带名字，所以名字存 `None`。
    pub(crate) fn open_workspace_delete_from_console(&mut self, workspace_id: String) {
        self.workspace_write_error = None;
        self.workspace_delete_pending = Some((workspace_id, None));
    }

    /// 重命名输入层的模态卡片：标题是源 `window.prompt` 第一句（`workspaceRenamePrompt`），
    /// 输入框回车提交、取消 / 点遮罩只收层。
    pub(crate) fn workspace_rename_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let lang = self.lang;
        if self.workspace_menu.rename_workspace.is_none() {
            return div().into_any_element();
        }
        let weak = cx.weak_entity();
        let dismiss_target = weak.clone();
        let cancel_target = weak.clone();
        let submit_target = weak;
        let mut card = v_flex()
            .id("workspace-rename-card")
            .occlude()
            .w(px(WORKSPACE_RENAME_WIDTH))
            .gap_3()
            .p_4()
            .rounded_lg()
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .child(
                div()
                    .text_sm()
                    .child(tr(lang, "workspaceRenamePrompt").to_string()),
            );
        if let Some(input) = &self.workspace_menu.rename_input {
            card = card.child(Input::new(input).w_full());
        }
        if let Some(error) = &self.workspace_menu.rename_error {
            card = card.child(div().text_xs().text_color(theme.red).child(error.clone()));
        }
        let card = card.child(
            h_flex()
                .gap_2()
                .justify_end()
                .child(
                    action_button(theme, tr(lang, "modelFormCancel"), false)
                        .id("cancel-workspace-rename")
                        .click(theme, move |_, _, app| {
                            let target = cancel_target.clone();
                            let _ = target.update(app, |this, cx| {
                                this.cancel_workspace_rename();
                                cx.notify();
                            });
                        }),
                )
                .child(
                    action_button(theme, tr(lang, "agentFormSave"), false)
                        .id("submit-workspace-rename")
                        .click(theme, move |_, _, app| {
                            let target = submit_target.clone();
                            let _ = target.update(app, |this, cx| {
                                this.submit_workspace_rename(cx);
                                cx.notify();
                            });
                        }),
                ),
        );
        let on_dismiss = move |app: &mut App| {
            let target = dismiss_target.clone();
            let _ = target.update(app, |this, cx| {
                this.cancel_workspace_rename();
                cx.notify();
            });
        };
        task_modal(
            theme,
            "workspace-rename-modal",
            "workspace-rename-backdrop",
            card,
            on_dismiss,
        )
    }

    /// 查看根路径的展示层（源 `Modal` + 只读输入）：标题 `workspaceListRoot`，副句
    /// 是工作区名，路径写进只读输入（可按源 `onFocus` 选中复制），关闭按钮收起。
    pub(crate) fn workspace_root_view_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let lang = self.lang;
        let Some((name, _)) = &self.workspace_menu.root_view else {
            return div().into_any_element();
        };
        let weak = cx.weak_entity();
        let dismiss_target = weak.clone();
        let close_target = weak;
        let mut card = v_flex()
            .id("workspace-root-view-card")
            .occlude()
            .w(px(WORKSPACE_ROOT_VIEW_WIDTH))
            .gap_3()
            .p_4()
            .rounded_lg()
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .child(
                div()
                    .text_base()
                    .child(tr(lang, "workspaceListRoot").to_string()),
            )
            .child(
                div()
                    .text_xs()
                    .min_w(px(0.))
                    .text_color(theme.muted_foreground)
                    .child(name.clone()),
            );
        if let Some(input) = &self.workspace_menu.root_input {
            card = card.child(
                Input::new(input)
                    .w_full()
                    .readonly(true)
                    .font_family(theme.mono_font_family.clone()),
            );
        }
        let card = card.child(
            h_flex().gap_2().justify_end().child(
                action_button(theme, tr(lang, "dialogClose"), false)
                    .id("close-workspace-root")
                    .click(theme, move |_, _, app| {
                        let target = close_target.clone();
                        let _ = target.update(app, |this, cx| {
                            this.cancel_workspace_root_view();
                            cx.notify();
                        });
                    }),
            ),
        );
        let on_dismiss = move |app: &mut App| {
            let target = dismiss_target.clone();
            let _ = target.update(app, |this, cx| {
                this.cancel_workspace_root_view();
                cx.notify();
            });
        };
        task_modal(
            theme,
            "workspace-root-view-modal",
            "workspace-root-view-backdrop",
            card,
            on_dismiss,
        )
    }
}

/// 任务台两层模态层的公共外框：遮罩是兄弟节点、点遮罩收起，居中卡片自己
/// `occlude`（同其它页模态层，ADR-091）。
fn task_modal(
    theme: &Theme,
    id: &'static str,
    backdrop_id: &'static str,
    card: impl IntoElement + 'static,
    on_dismiss: impl Fn(&mut App) + 'static,
) -> AnyElement {
    div()
        .id(id)
        .absolute()
        .inset_0()
        .occlude()
        .child(
            div()
                .id(backdrop_id)
                .absolute()
                .inset_0()
                .bg(theme.overlay)
                .on_any_mouse_down(move |_, _, app| on_dismiss(app)),
        )
        .child(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .child(card),
        )
        .into_any_element()
}
