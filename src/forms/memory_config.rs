//! 记忆页的「记忆设置」卡片：三个开关、保存回执，以及它们那一次写库。
//!
//! 2026-12-14 按用户要求把这张卡从页面上**单独提出来**（ADR-084）：它是一组全局设置，
//! 原本和列表挤在同一列里，页面一滚开关就跟着跑；现在它挂在标题行右端那枚按钮后面，
//! 点开才出现。搬出来之后 `pages/memories.rs` 就只剩列表与搜索两件事。
//!
//! 这一块只画内容：边框、底色与遮罩由 `Shell::memories_config_modal` 的卡片给
//! （与 `forms/workspace.rs` 同一形状）。

use crate::*;

impl Shell {
    /// 源 `MemoryManager.jsx` 的设置表单：两个开关、索引上限、保存与来源 / 已保存回执。
    ///
    /// 桌面端把整组设置放进模态层（ADR-084），控件仍按源端语义：两枚开启 / 关闭
    /// chip 与一个数字框；保存成功后 `reload_memories` 回读并把输入框同步成真正生效
    /// 的值（例如存 0 会被读回 4000），再把「已保存」写在按钮旁。
    pub(crate) fn memory_config_form(&self, theme: &Theme, weak: WeakEntity<Self>) -> AnyElement {
        let config = &self.data.memory_config;
        let on_off: Vec<(Option<String>, String)> = vec![
            (
                Some("on".to_string()),
                tr(self.lang, "agentsMdEnabledOn").to_string(),
            ),
            (
                Some("off".to_string()),
                tr(self.lang, "agentsMdEnabledOff").to_string(),
            ),
        ];
        let enabled_current = if self.memory_enabled {
            Some("on")
        } else {
            Some("off")
        };
        let extract_current = if self.memory_auto_extract {
            Some("on")
        } else {
            Some("off")
        };
        let save_target = weak.clone();
        let status = if self.memory_config_saved {
            tr(self.lang, "memoryConfigSaved").to_string()
        } else {
            format!(
                "{}: {}",
                tr(self.lang, "memoryConfigSource"),
                dash_if_empty(&config.source)
            )
        };
        let mut card = v_flex()
            .gap_3()
            .child(config_choice_row(
                theme,
                tr(self.lang, "memoryEnabled"),
                ConfigChoice::MemoryEnabled,
                enabled_current,
                &on_off,
                weak.clone(),
            ))
            .child(config_choice_row(
                theme,
                tr(self.lang, "memoryAutoExtract"),
                ConfigChoice::MemoryAutoExtract,
                extract_current,
                &on_off,
                weak,
            ))
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(tr(self.lang, "memoryMaxPromptChars")),
                    )
                    .child(
                        div()
                            .w(px(180.))
                            .child(Input::new(&self.memory_chars_input).cleanable(true)),
                    ),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap_3()
                    .child(
                        action_button(theme, tr(self.lang, "memoryConfigSave"), false)
                            .id("save-memory-config")
                            .click(theme, move |_, window, app| {
                                let _ = save_target.update(app, |this, cx| {
                                    this.save_memory_config(window, cx);
                                    cx.notify();
                                });
                            }),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(status),
                    ),
            );
        if let Some(error) = &self.memory_config_error {
            card = card.child(div().text_xs().text_color(theme.red).child(error.clone()));
        }
        card.into_any_element()
    }

    /// 把已保存 / 刚重读的配置写回三个草稿控件（源 `useEffect([config])`）。
    ///
    /// 数字框是 `InputState`，没有窗口就 `set_value` 不了；因此刷新与保存这两条
    /// 有窗口的路径调用这里，写完再重画。
    pub(crate) fn sync_memory_config_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let enabled = self.data.memory_config.enabled;
        let auto_extract = self.data.memory_config.auto_extract;
        let max_chars = self.data.memory_config.max_prompt_chars.to_string();
        self.memory_enabled = enabled;
        self.memory_auto_extract = auto_extract;
        self.memory_chars_input
            .update(cx, |state, cx| state.set_value(max_chars, window, cx));
    }

    /// 打开「记忆设置」层（ADR-084）。另外两层一起收起——同一时刻只有一张遮罩，
    /// 否则用户点的那一次遮罩不知道该收哪一层。
    pub(crate) fn open_memory_config(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.memory_config_error = None;
        self.memory_config_saved = false;
        self.memory_form_open = false;
        self.memory_editing = None;
        self.memory_delete_pending = None;
        self.confirm_memory_batch = false;
        self.open_memory = None;
        self.memory_config_open = true;
        // 外部进程可能已经改过库；每次打开都从最近一次重读的配置起稿。
        self.sync_memory_config_editor(window, cx);
    }

    /// 取消 / 点遮罩：收起层。草稿由下一次打开时的 `sync_memory_config_editor` 重置。
    pub(crate) fn cancel_memory_config(&mut self) {
        self.memory_config_open = false;
        self.memory_config_error = None;
        self.memory_config_saved = false;
    }

    /// `PUT /api/admin/memory-config`，从卡片里的三个控件读。
    ///
    /// 写成功之后卡片**留着**：重读结果同步回控件，并把「已保存」写在按钮旁；
    /// 写失败时红字也在卡片里，否则遮罩一收那句话跟着消失。
    pub(crate) fn save_memory_config(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.memory_config_error = None;
        self.memory_config_saved = false;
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
            Some(Ok(_)) => match self.reload_memories() {
                Ok(()) => {
                    self.sync_memory_config_editor(window, cx);
                    self.memory_config_saved = true;
                }
                Err(error) => self.memory_config_error = Some(error),
            },
        }
    }
}
