//! 白名单的写表单：一条批准只有两个字段，加上它的三条写路径（新增 / 编辑 / 移除）。
//!
//! 源面板没有表单（`PermissionRulesManager.jsx` 只有 `onDelete` 与刷新），路由却一直
//! 有 `POST` / `DELETE`，所以这张表是按**路由**补的，不是按那个 `.jsx` 补的（ADR-077）。

use gpui_kit::component::Disableable as _;

use crate::*;

/// 表单提交按钮什么时候可用：两个必填字段都非空，编辑时还必须真的改过。
///
/// 源页面没有这张表单（`PermissionRulesManager.jsx` 只调用 `onDelete`），所以这
/// 条规则是桌面表单自己的提交契约，不是从源 `.jsx` 抄来的。工具仍按路由允许自由
/// 文本，只有空白不算值；目标保留首尾空白，只要不是空串就算填了。
pub(crate) fn permission_submit_enabled(
    editing: Option<(&str, &str)>,
    tool: &str,
    target: &str,
) -> bool {
    if tool.trim().is_empty() || target.is_empty() {
        return false;
    }
    match editing {
        Some((old_tool, old_target)) => tool != old_tool || target != old_target,
        None => true,
    }
}

/// 白名单表单的两个输入框：工具框回车提交；目标框是多行原文，回车仍换行。
///
/// 两个框都要在 `InputEvent::Change` 时重画，因为保存按钮的禁用态由当前值决定。
pub(crate) fn permission_form_subscriptions(
    window: &mut Window,
    cx: &mut Context<Shell>,
    tool: &Entity<InputState>,
    target: &Entity<TextareaState>,
) -> [Subscription; 2] {
    let tool_weak = cx.weak_entity();
    let tool_subscription =
        window.subscribe(tool, cx, move |_, event: &InputEvent, _window, app| {
            let Some(shell) = tool_weak.upgrade() else {
                return;
            };
            match event {
                InputEvent::Change => shell.update(app, |this, cx| {
                    this.permission_write_error = None;
                    cx.notify();
                }),
                InputEvent::PressEnter { .. } => shell.update(app, |this, cx| {
                    if this.permission_form_open {
                        this.submit_permission_rule(cx);
                        cx.notify();
                    }
                }),
                _ => {}
            }
        });

    let target_weak = cx.weak_entity();
    let target_subscription =
        window.subscribe(target, cx, move |_, event: &InputEvent, _window, app| {
            if !matches!(event, InputEvent::Change) {
                return;
            }
            let Some(shell) = target_weak.upgrade() else {
                return;
            };
            shell.update(app, |this, cx| {
                this.permission_write_error = None;
                cx.notify();
            });
        });

    [tool_subscription, target_subscription]
}

impl Shell {
    /// 打开空表单：新增一条批准。
    pub(crate) fn open_permission_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.permission_form_open = true;
        self.permission_editing = None;
        self.permission_write_error = None;
        self.permission_delete_pending = None;
        self.permission_tool_input.update(cx, |state, cx| {
            state.set_value("", window, cx);
            state.focus(window, cx);
        });
        self.permission_target_input
            .update(cx, |state, cx| state.set_value("", window, cx));
    }

    /// 打开表单并填回一条已有批准。
    ///
    /// 键是 `(tool, target)` 这一对：表里没有 id，这对就是身份，也是 `DELETE` 的全部
    /// 参数。编辑不先删后加——那会把 `created_at` 换成现在、把这条批准挪到表末尾，
    /// 而 `update` 是原地替换（位置、时间戳、`kind` 都留着）。
    pub(crate) fn open_permission_editor(
        &mut self,
        tool: String,
        target: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let found = self
            .data
            .permission_rules
            .iter()
            .any(|rule| rule.tool == tool && rule.target == target);
        if !found {
            // 行在点击与重读之间消失了（别的进程改了库）：不打开一张空表单假装在
            // 编辑，页面上那条也已经没了。
            return;
        }
        self.permission_form_open = true;
        self.permission_editing = Some((tool.clone(), target.clone()));
        self.permission_write_error = None;
        self.permission_delete_pending = None;
        self.permission_tool_input.update(cx, |state, cx| {
            state.set_value(tool, window, cx);
            state.focus(window, cx);
        });
        self.permission_target_input
            .update(cx, |state, cx| state.set_value(target, window, cx));
    }

    /// `POST /api/admin/permission-rules` 或 `update()`，从表单。
    ///
    /// 两道检查与路由的两层一样：空工具是 422（`min_length=1`），空目标也是 422。目标的
    /// 纯空白**不是**空——首尾空白是那个被批准的命令的一部分，`add()` 也不裁剪它。
    pub(crate) fn submit_permission_rule(&mut self, cx: &mut Context<Self>) {
        self.permission_write_error = None;
        let tool = self.permission_tool_input.read(cx).value().to_string();
        let target = self.permission_target_input.read(cx).value().to_string();
        if tool.trim().is_empty() {
            self.permission_write_error = Some(tr(self.lang, "guiToolNameRequired").to_string());
            return;
        }
        if target.is_empty() {
            self.permission_write_error =
                Some(tr(self.lang, "guiPermissionTargetRequired").to_string());
            return;
        }
        if matches!(
            &self.permission_editing,
            Some((old_tool, old_target)) if old_tool == &tool && old_target == &target
        ) {
            return;
        }

        let Some(store) = self.store.as_ref() else {
            self.permission_write_error = Some(trf(
                self.lang,
                "guiLoadPoliciesFailed",
                &["database is not open"],
            ));
            return;
        };
        let written = match &self.permission_editing {
            Some((old_tool, old_target)) => {
                store.update_permission_rule(old_tool, old_target, &tool, &target)
            }
            None => store.add_permission_rule(&tool, &target),
        };
        match written {
            Ok(_) => {
                self.permission_form_open = false;
                self.permission_editing = None;
                if let Err(error) = self.reload_policies() {
                    self.permission_write_error = Some(error);
                }
            }
            Err(error) => self.permission_write_error = Some(error.detail()),
        }
    }

    /// 行上的「移除」：不写库，只把确认层打开（ADR-077）。
    ///
    /// 存下一整对而不是一个下标：这一对是 `remove()` 的参数。问句里的那半句在
    /// `permission_label` 里拼，且是**点击时**拼的——表可能在对话框开着的时候被
    /// 别的进程改掉，问句至少指着用户点的那一行。
    pub(crate) fn open_permission_delete(&mut self, tool: String, target: String) {
        self.permission_write_error = None;
        self.permission_delete_pending = Some((tool, target));
    }

    /// 取消 / 点遮罩（ADR-077）：什么都不写，收起表单层。
    pub(crate) fn cancel_permission_form(&mut self) {
        self.permission_form_open = false;
        self.permission_editing = None;
        self.permission_write_error = None;
    }

    /// 取消：什么都不写，遮罩收起。
    pub(crate) fn cancel_permission_delete(&mut self) {
        self.permission_delete_pending = None;
    }

    /// 确认：按 `permission_delete_pending` 那一对写库。
    ///
    /// 失败时对话框先收起、红字留页内——遮罩还盖着的话那句话没人看得见
    /// （与 ADR-070 同一处理）。
    pub(crate) fn confirm_permission_delete(&mut self) {
        let Some((tool, target)) = self.permission_delete_pending.take() else {
            return;
        };
        self.permission_write_error = None;
        let Some(store) = self.store.as_ref() else {
            self.permission_write_error = Some(trf(
                self.lang,
                "guiLoadPoliciesFailed",
                &["database is not open"],
            ));
            return;
        };
        match store.remove_permission_rule(&tool, &target) {
            Ok(()) => {
                if let Err(error) = self.reload_policies() {
                    self.permission_write_error = Some(error);
                }
            }
            Err(error) => self.permission_write_error = Some(error.detail()),
        }
    }

    /// 表单本体：工具、目标，一行错误，两枚按钮。
    ///
    /// 标题随模式换字（新建写「新增批准」，编辑写 `编辑：exec_command`），提交按钮从
    /// 「添加批准」换成「保存」——同一个形状的两处提醒，与黑名单那张表一致（ADR-075）。
    ///
    /// 字段标签用源 `permissionTool` / `permissionTarget`；占位语仍是桌面表单自己的
    /// 长说明。提交按钮在必填未填或编辑未改时禁用，回车由 `permission_form_subscriptions`
    /// 接到工具框上（目标是多行原文，回车留给换行）。
    pub(crate) fn permission_form(
        &self,
        theme: &Theme,
        weak: WeakEntity<Self>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let caption = |text: &'static str| {
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(text)
        };

        let title = match &self.permission_editing {
            None => tr(self.lang, "guiPermissionAddTitle").to_string(),
            Some((tool, _)) => trf(self.lang, "guiEditingName", &[tool]),
        };
        let submit_label = if self.permission_editing.is_some() {
            tr(self.lang, "webSearchSave")
        } else {
            tr(self.lang, "guiPermissionSubmit")
        };
        let tool = self.permission_tool_input.read(cx).value().to_string();
        let target = self.permission_target_input.read(cx).value().to_string();
        let editing = self
            .permission_editing
            .as_ref()
            .map(|(old_tool, old_target)| (old_tool.as_str(), old_target.as_str()));
        let submit_enabled = permission_submit_enabled(editing, &tool, &target);

        let submit_target = weak.clone();
        let cancel_target = weak;
        let mut form = v_flex()
            .gap_3()
            .child(div().text_sm().child(title))
            .child(
                v_flex()
                    .gap_1()
                    .child(caption(tr(self.lang, "permissionTool")))
                    .child(Input::new(&self.permission_tool_input).cleanable(true)),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(caption(tr(self.lang, "permissionTarget")))
                    // 目标是原文：多行的代码片段在这里要看得见换行，`Textarea` 不给
                    // 自动换行的错觉，`h(120)` 让它够放几行命令行。
                    .child(Textarea::new(&self.permission_target_input).h(px(120.))),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr(self.lang, "guiPermissionHint")),
            );
        // 提交被拒时遮罩还盖着整页，红字必须画在卡片里。
        if let Some(error) = &self.permission_write_error {
            form = form.child(div().text_xs().text_color(theme.red).child(error.clone()));
        }
        let mut submit = Button::new("submit-permission-rule")
            .primary()
            .compact()
            .text_xs()
            .label(submit_label)
            .disabled(!submit_enabled);
        if submit_enabled {
            submit = submit.on_click(move |_, _, app| {
                let _ = submit_target.update(app, |this, cx| {
                    this.submit_permission_rule(cx);
                    cx.notify();
                });
            });
        }
        form.child(
            h_flex().gap_2().child(submit).child(
                action_button(theme, tr(self.lang, "modelFormCancel"), false)
                    .id("cancel-permission-rule")
                    .click(theme, move |_, _, app| {
                        let _ = cancel_target.update(app, |this, cx| {
                            this.cancel_permission_form();
                            cx.notify();
                        });
                    }),
            ),
        )
        .into_any_element()
    }
}
