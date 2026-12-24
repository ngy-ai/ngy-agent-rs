//! 工作区的表单：名称与根路径两个字段，新建与编辑共用一张。
//!
//! 形状照源 `WorkspaceManager.jsx` 的对话框：两个 `<input>`、一行错误、两个按钮。
//! 提交前 trim，空值在浏览器那一层就被拦下（`workspaceNameRequired` /
//! `workspaceRootRequired`），这里做同一件事，省一次往返也少一句英文。
//!
//! 这一块只画内容：边框、底色与遮罩由 `Shell::workspace_modal` 的卡片给（ADR-083）。

use crate::pages::tasks::workspace_header_child_index;
use crate::*;

/// 保存工作区表单后是否要绑一条空会话：只有工作台会话列的「+」新建时成立。
/// 工作区管理页的同名表单与任何编辑都不碰会话与选中态（ADR-168）。
pub(crate) fn bind_session_after_workspace_create(
    editing: Option<&str>,
    from_workbench: bool,
) -> bool {
    editing.is_none() && from_workbench
}

/// 从根路径取末段目录名：`E:\a\b\` 与 `E:/a/b` 都得到 `b`，盘符根 / UNC 共享根
/// 没有可当名字的末段。两种斜杠都收，首尾空白丢掉。
pub(crate) fn workspace_name_from_root(root: &str) -> Option<String> {
    let part = root
        .trim()
        .split(['\\', '/'])
        .rfind(|part| !part.trim().is_empty())?
        .trim();
    if part.is_empty() || part.ends_with(':') {
        return None;
    }
    Some(part.to_string())
}

/// 路径变了要不要改名字：名字还是空的，或者仍是上一次从路径自动填出来的那个，
/// 才跟着路径走；用户自己写过的名字不覆盖（ADR-169）。
pub(crate) fn workspace_auto_name(
    root: &str,
    current_name: &str,
    last_auto_name: Option<&str>,
) -> Option<String> {
    let folder = workspace_name_from_root(root)?;
    let current = current_name.trim();
    if current.is_empty() || last_auto_name == Some(current) {
        Some(folder)
    } else {
        None
    }
}

impl Shell {
    pub(crate) fn workspace_form(&self, theme: &Theme, weak: WeakEntity<Self>) -> AnyElement {
        let submit_target = weak.clone();
        let cancel_target = weak.clone();
        let pick_target = weak;
        // 源的标题栏只有两个词，不带名字：这一张表很短，点错行的机会不大；编辑哪一行
        // 由字段里的值说清。
        let title = match &self.workspace_editing {
            None => tr(self.lang, "workspaceFormCreate").to_string(),
            Some(_) => tr(self.lang, "workspaceFormEdit").to_string(),
        };
        let submit_label = if self.workspace_editing.is_some() {
            tr(self.lang, "workspaceFormUpdate")
        } else {
            tr(self.lang, "workspaceFormSave")
        };
        let caption = |text: &'static str| {
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(text)
        };
        // 原生文件夹对话框与技能安装页共用同一个（ADR-105 / ADR-167）；取消时不动输入框，
        // 选到路径才写回，并且顺手清掉上一次的「根路径必填」红字。
        //
        // 对话框要等这次点击的事件分发出去再开：`IFileOpenDialog::Show` 自己会泵
        // Windows 消息，侧栏秒级时钟在泵里再次 `shell.update`，直接在 on_click（或
        // 同一轮还在借用里的 `defer`）里阻塞会拿到 `RefCell already borrowed` 并让
        // 整个进程 panic（ADR-167）。前台 executor 的任务在借用还回去后才跑。
        // owner 句柄要在这时候从活着的窗口取好；`Show` 拿到它才把对话框做成主窗口
        // 的模态，而不是一扇可以丢到后面、还能点回主窗口的无主窗口（ADR-173）。
        let pick_root = action_button(theme, tr(self.lang, "workspaceFormPickRoot"), false)
            .id("pick-workspace-root")
            // 这一行用 items_stretch，按钮会被拉到和 Input 一样的高度；Div 里的文字
            // 默认贴顶，补一个 flex + items_center 让字在拉高后的按钮里垂直居中。
            .flex()
            .items_center()
            .click(theme, move |_, window, app| {
                let target = pick_target.clone();
                let handle = window.window_handle();
                let owner = crate::dialogs::owner_hwnd(window);
                app.spawn(async move |cx| {
                    let Some(root) = crate::dialogs::pick_folder(owner) else {
                        return;
                    };
                    let _ = handle.update(cx, |_, window, app| {
                        let _ = target.update(app, |this, cx| {
                            this.workspace_root_input
                                .update(cx, |state, cx| state.set_value(root, window, cx));
                            this.workspace_write_error = None;
                            this.fill_workspace_name_from_root(window, cx);
                            cx.notify();
                        });
                    });
                })
                .detach();
            });

        let mut form = v_flex()
            .gap_3()
            .child(div().text_sm().child(title))
            .child(
                v_flex()
                    .gap_1()
                    .child(caption(tr(self.lang, "workspaceFormName")))
                    .child(Input::new(&self.workspace_name_input).cleanable(true)),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(caption(tr(self.lang, "workspaceFormRoot")))
                    .child(
                        // items_stretch 让按钮自动拉到和 Input 同高（Input 默认 Size::Medium，
                        // 高 h_8），不在这一处写死像素，输入框换尺寸时按钮会自己跟上。
                        h_flex()
                            .gap_2()
                            .items_stretch()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .child(Input::new(&self.workspace_root_input).cleanable(true)),
                            )
                            .child(pick_root),
                    ),
            );
        // 错误在两个字段之后、按钮之前：源表单里就是这一格，读的人先看到自己填的
        // 值，再看为什么没存下。
        if let Some(error) = &self.workspace_write_error {
            form = form.child(div().text_xs().text_color(theme.red).child(error.clone()));
        }
        form.child(
            h_flex()
                .gap_2()
                .child(
                    action_button(theme, submit_label, false)
                        .id("submit-workspace")
                        .click(theme, move |_, window, app| {
                            let _ = submit_target.update(app, |this, cx| {
                                this.submit_workspace(window, cx);
                                cx.notify();
                            });
                        }),
                )
                .child(
                    action_button(theme, tr(self.lang, "modelFormCancel"), false)
                        .id("cancel-workspace")
                        .click(theme, move |_, _, app| {
                            let _ = cancel_target.update(app, |this, cx| {
                                this.cancel_workspace_form();
                                cx.notify();
                            });
                        }),
                ),
        )
        .into_any_element()
    }

    /// 根路径变了：新建态下把末段目录名带进「名称」。手写的名字不覆盖；一路
    /// 输入时持续跟着最后一段走，选文件夹走同一条。`set_value` 不发音事件，
    /// 所以按钮那条路径也要显式调它。
    pub(crate) fn fill_workspace_name_from_root(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.workspace_editing.is_some() {
            return;
        }
        let root = self.workspace_root_input.read(cx).value().to_string();
        let current = self.workspace_name_input.read(cx).value().to_string();
        let Some(next) = workspace_auto_name(&root, &current, self.workspace_auto_name.as_deref())
        else {
            return;
        };
        self.workspace_name_input
            .update(cx, |state, cx| state.set_value(next.clone(), window, cx));
        self.workspace_auto_name = Some(next);
        cx.notify();
    }

    /// 打开空表单：两个字段清空，编辑态清掉，确认层一并收起。工作区管理页走这一条，
    /// 保存后只刷新列表，不建会话、不改选中态。
    pub(crate) fn open_workspace_create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.workspace_form_open = true;
        self.workspace_editing = None;
        self.workspace_write_error = None;
        self.workspace_delete_pending = None;
        self.workspace_view = None;
        self.workspace_create_binds_session = false;
        self.workspace_auto_name = None;
        for input in [&self.workspace_name_input, &self.workspace_root_input] {
            input.update(cx, |state, cx| state.set_value("", window, cx));
        }
        // 源 `openCreate` 给名称框 `autoFocus`（ADR-344）。
        self.workspace_name_input
            .update(cx, |state, cx| state.focus(window, cx));
    }

    /// 工作台会话列「工作空间」右端的「+」：同一张表单，但保存后要落一条空会话并
    /// 切过去，用户建完就能在任务窗口里直接提问（用户要求 2026-12-16，ADR-168）。
    pub(crate) fn open_workspace_create_from_workbench(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_workspace_create(window, cx);
        self.workspace_create_binds_session = true;
    }

    /// 打开同一张表单，填上某一行的值。列表是源：一次重读可能与点击的那一行不一致。
    pub(crate) fn open_workspace_editor(
        &mut self,
        workspace_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let workspace = self
            .data
            .workspaces
            .iter()
            .find(|workspace| workspace.workspace_id == workspace_id)
            .cloned();
        let Some(workspace) = workspace else {
            // 源的 404 句子，与模型页同一处口径：这一句有源文案要对齐。
            self.workspace_write_error = Some("Workspace not found.".to_string());
            return;
        };
        self.workspace_form_open = true;
        self.workspace_editing = Some(workspace.workspace_id.clone());
        self.workspace_write_error = None;
        self.workspace_delete_pending = None;
        self.workspace_view = None;
        self.workspace_create_binds_session = false;
        self.workspace_auto_name = None;
        self.workspace_name_input.update(cx, |state, cx| {
            state.set_value(workspace.name.clone(), window, cx)
        });
        self.workspace_root_input.update(cx, |state, cx| {
            state.set_value(workspace.root_path.clone(), window, cx)
        });
        // 源名称框带 `autoFocus`，编辑同样先落在名称上（ADR-344）。
        self.workspace_name_input
            .update(cx, |state, cx| state.focus(window, cx));
    }

    /// 存表单：编辑态决定是新建还是改哪一行，两个字段都发（表单都看得见）。
    ///
    /// trim 与源 `submit` 一致；`WorkspacePatch` 里两个字段都是 `Some`，因为这张表
    /// 单总是把两列都显示出来——「没改」与「没看」在这里没有区别。
    pub(crate) fn submit_workspace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.workspace_write_error = None;
        let name = self
            .workspace_name_input
            .read(cx)
            .value()
            .trim()
            .to_string();
        let root_path = self
            .workspace_root_input
            .read(cx)
            .value()
            .trim()
            .to_string();
        if name.is_empty() {
            self.workspace_write_error = Some(tr(self.lang, "workspaceNameRequired").to_string());
            return;
        }
        if root_path.is_empty() {
            self.workspace_write_error = Some(tr(self.lang, "workspaceRootRequired").to_string());
            return;
        }
        let editing = self.workspace_editing.clone();
        let written = self.store.as_ref().map(|store| match &editing {
            None => store
                .create_workspace(dao_rs::WorkspaceInput { name, root_path })
                .map(|workspace| workspace.workspace_id),
            Some(workspace_id) => store
                .update_workspace(
                    workspace_id,
                    dao_rs::WorkspacePatch {
                        name: Some(name),
                        root_path: Some(root_path),
                    },
                )
                .map(|_| workspace_id.clone()),
        });
        match written {
            None => {}
            Some(Err(error)) => self.workspace_write_error = Some(error.detail()),
            Some(Ok(workspace_id)) => {
                // 源 `CodeModePage.createWorkspace`：编程模式顶栏的「+」建完工作区
                // 后直接切过去（有未保存页签先问 `codeLeaveWithChanges`）；工作区
                // 管理页的同名表单不切。
                let switch_code_mode = editing.is_none() && self.code.open;
                self.workspace_form_open = false;
                self.workspace_editing = None;
                if let Err(error) = self.reload_workspaces() {
                    self.workspace_write_error = Some(error);
                    return;
                }
                // 只有工作台会话列的「+」才绑会话：新目录还没有会话，先写一条
                // 空会话再选中，任务窗口才有发送目标（用户要求 2026-12-16，ADR-168）。
                // 工作区管理页的同名表单、编辑已有工作区都不动会话与选中态。
                let bind_session = bind_session_after_workspace_create(
                    editing.as_deref(),
                    self.workspace_create_binds_session,
                );
                self.workspace_create_binds_session = false;
                self.workspace_auto_name = None;
                if bind_session {
                    self.ensure_workspace_session(&workspace_id, window, cx);
                    // 只展开新建的这一组，其余工作区折起，并把它的组头滚进视口
                    // （用户要求 2026-12-17，ADR-171）。列标题、回执、列头与搜索框
                    // 已固定在滚动容器之外（ADR-248），前序工作区各占一行。
                    self.fold_workspaces_except(&workspace_id);
                    if let Some(index) =
                        workspace_header_child_index(&self.data.workspaces, &workspace_id)
                    {
                        self.session_scroll.scroll_to_item(index);
                    }
                }
                if switch_code_mode {
                    self.request_switch_code_workspace(&workspace_id, window, cx);
                }
            }
        }
    }

    /// 取消 / 点遮罩：只收层，什么都不写。字段留着，下次打开会重新填。
    pub(crate) fn cancel_workspace_form(&mut self) {
        self.workspace_form_open = false;
        self.workspace_editing = None;
        self.workspace_write_error = None;
        self.workspace_create_binds_session = false;
        self.workspace_auto_name = None;
    }

    /// 点「移除」：不写库，只把这一行挂到确认层上（ADR-082）。
    pub(crate) fn open_workspace_delete(&mut self, workspace_id: String) {
        self.workspace_write_error = None;
        self.workspace_view = None;
        let name = self
            .data
            .workspaces
            .iter()
            .find(|workspace| workspace.workspace_id == workspace_id)
            .map(|workspace| workspace.name.clone())
            .unwrap_or_default();
        self.workspace_delete_pending = Some((workspace_id, Some(name)));
    }

    /// 取消 / 点遮罩：确认层收起，什么都不做。
    pub(crate) fn cancel_workspace_delete(&mut self) {
        self.workspace_delete_pending = None;
    }

    /// 确认：按 `workspace_delete_pending` 里那个 id 落库。
    ///
    /// 失败时先收层、红字留在页内——遮罩还盖着的话那句话没人看得见（ADR-070）。
    pub(crate) fn confirm_workspace_delete(&mut self) {
        let Some((workspace_id, _)) = self.workspace_delete_pending.take() else {
            return;
        };
        self.workspace_write_error = None;
        let result = self
            .store
            .as_ref()
            .map(|store| store.delete_workspace(&workspace_id));
        match result {
            None => {}
            Some(Err(error)) => self.workspace_write_error = Some(error.detail()),
            Some(Ok(())) => {
                if self.workspace_editing.as_deref() == Some(workspace_id.as_str()) {
                    self.workspace_form_open = false;
                    self.workspace_editing = None;
                }
                // The scope cannot survive the workspace it names (`deleteWorkspaceHandler`
                // clears `workspaceScopeId` the same way, ADR-112).
                if self.workspace_scope.as_deref() == Some(workspace_id.as_str()) {
                    self.workspace_scope = None;
                }
                if let Err(error) = self.reload_workspaces() {
                    self.workspace_write_error = Some(error);
                }
            }
        }
    }

    /// 写后重读工作区与会话。
    ///
    /// 会话也要重读：`delete_workspace` 会把绑定在它上面的会话解绑，只刷新工作区列表
    /// 会让任务台的 scope 指着一个不存在的目录（`workspace_scope` 还在，筛选却没了）。
    /// 一次失败就停，与 `reload_llm` 同一形状：半套新数据比一套旧的更难解释。
    pub(crate) fn reload_workspaces(&mut self) -> Result<(), String> {
        let Some(store) = &self.store else {
            return Ok(());
        };
        let lang = self.lang;
        self.data.workspaces = store
            .list_workspaces()
            .map_err(|error| trf(lang, "guiLoadWorkspacesFailed", &[&error.to_string()]))?;
        self.data.sessions = store
            .list_sessions()
            .map_err(|error| trf(lang, "guiLoadSessionsFailed", &[&error.to_string()]))?;
        Ok(())
    }
}
