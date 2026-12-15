//! 工作区的表单：名称与根路径两个字段，新建与编辑共用一张。
//!
//! 形状照源 `WorkspaceManager.jsx` 的对话框：两个 `<input>`、一行错误、两个按钮。
//! 提交前 trim，空值在浏览器那一层就被拦下（`workspaceNameRequired` /
//! `workspaceRootRequired`），这里做同一件事，省一次往返也少一句英文。
//!
//! 这一块只画内容：边框、底色与遮罩由 `Shell::workspace_modal` 的卡片给（ADR-083）。

use crate::*;

impl Shell {
    pub(crate) fn workspace_form(&self, theme: &Theme, weak: WeakEntity<Self>) -> AnyElement {
        let submit_target = weak.clone();
        let cancel_target = weak;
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
                    .child(Input::new(&self.workspace_root_input).cleanable(true)),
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
                        .click(theme, move |_, _, app| {
                            let _ = submit_target.update(app, |this, cx| {
                                this.submit_workspace(cx);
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

    /// 打开空表单：两个字段清空，编辑态清掉，确认层一并收起。
    pub(crate) fn open_workspace_create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.workspace_form_open = true;
        self.workspace_editing = None;
        self.workspace_write_error = None;
        self.workspace_delete_pending = None;
        for input in [&self.workspace_name_input, &self.workspace_root_input] {
            input.update(cx, |state, cx| state.set_value("", window, cx));
        }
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
        self.workspace_name_input.update(cx, |state, cx| {
            state.set_value(workspace.name.clone(), window, cx)
        });
        self.workspace_root_input.update(cx, |state, cx| {
            state.set_value(workspace.root_path.clone(), window, cx)
        });
    }

    /// 存表单：编辑态决定是新建还是改哪一行，两个字段都发（表单都看得见）。
    ///
    /// trim 与源 `submit` 一致；`WorkspacePatch` 里两个字段都是 `Some`，因为这张表
    /// 单总是把两列都显示出来——「没改」与「没看」在这里没有区别。
    pub(crate) fn submit_workspace(&mut self, cx: &mut Context<Self>) {
        self.workspace_write_error = None;
        let name = self.workspace_name_input.read(cx).value().trim().to_string();
        let root_path = self.workspace_root_input.read(cx).value().trim().to_string();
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
                .map(|_| ()),
            Some(workspace_id) => store
                .update_workspace(
                    workspace_id,
                    dao_rs::WorkspacePatch {
                        name: Some(name),
                        root_path: Some(root_path),
                    },
                )
                .map(|_| ()),
        });
        match written {
            None => {}
            Some(Err(error)) => self.workspace_write_error = Some(error.detail()),
            Some(Ok(())) => {
                self.workspace_form_open = false;
                self.workspace_editing = None;
                if let Err(error) = self.reload_workspaces() {
                    self.workspace_write_error = Some(error);
                }
            }
        }
    }

    /// 取消 / 点遮罩：只收层，什么都不写。字段留着，下次打开会重新填。
    pub(crate) fn cancel_workspace_form(&mut self) {
        self.workspace_form_open = false;
        self.workspace_editing = None;
        self.workspace_write_error = None;
    }

    /// 点「移除」：不写库，只把这一行挂到确认层上（ADR-082）。
    pub(crate) fn open_workspace_delete(&mut self, workspace_id: String) {
        self.workspace_write_error = None;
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
