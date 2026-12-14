//! 记忆页的「记忆设置」卡片：三个开关、一句说明，以及它们那一次写库。
//!
//! 2026-12-14 按用户要求把这张卡从页面上**单独提出来**（ADR-084）：它是一组全局设置，
//! 原本和列表挤在同一列里，页面一滚开关就跟着跑；现在它挂在标题行右端那枚按钮后面，
//! 点开才出现。搬出来之后 `pages/memories.rs` 就只剩列表与搜索两件事。
//!
//! 这一块只画内容：边框、底色与遮罩由 `Shell::memories_config_modal` 的卡片给
//! （与 `forms/workspace.rs` 同一形状）。

use crate::*;

impl Shell {
    /// 事实行（库里现在存的是什么）+ 三枚控件（这次要存成什么）+ 保存 + 一句提示。
    ///
    /// 两行都在：上面那行是 `reload_memories` 读回来的答案（`source` 说它是从哪来的），
    /// 下面那行是草稿。少了第一行，保存成功与否只能靠猜——`source` 会从 `database`
    /// 变成 `database`，而值那一格看得出变没变。
    pub(crate) fn memory_config_form(
        &self,
        theme: &Theme,
        weak: WeakEntity<Self>,
    ) -> AnyElement {
        let config = &self.data.memory_config;
        let mut card = v_flex()
            .gap_2()
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_6()
                    .child(fact(
                        theme,
                        tr(self.lang, "memoryEnabled"),
                        yes_no(config.enabled, self.lang),
                    ))
                    .child(fact(
                        theme,
                        tr(self.lang, "guiMemoryAutoExtract"),
                        yes_no(config.auto_extract, self.lang),
                    ))
                    .child(fact(
                        theme,
                        tr(self.lang, "guiMemoryIndexLimit"),
                        trf(
                            self.lang,
                            "guiCharCount",
                            &[&config.max_prompt_chars.to_string()],
                        ),
                    ))
                    .child(fact(
                        theme,
                        tr(self.lang, "memoryConfigSource"),
                        config.source.clone(),
                    )),
            );

        let on_off: Vec<(Option<String>, String)> = vec![
            (Some("on".to_string()), tr(self.lang, "agentsMdEnabledOn").to_string()),
            (Some("off".to_string()), tr(self.lang, "agentsMdEnabledOff").to_string()),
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
        let target = weak.clone();
        let mut editor = h_flex()
            .flex_wrap()
            .items_end()
            .gap_4()
            .child(config_choice_row(
                theme,
                tr(self.lang, "guiMemoryUse"),
                ConfigChoice::MemoryEnabled,
                enabled_current,
                &on_off,
                weak.clone(),
            ))
            .child(config_choice_row(
                theme,
                tr(self.lang, "guiMemoryAutoExtract"),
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
                            .child(tr(self.lang, "guiMemoryIndexLimitPlaceholder")),
                    )
                    .child(
                        div()
                            .w(px(160.))
                            .child(Input::new(&self.memory_chars_input).cleanable(true)),
                    ),
            )
            .child(
                action_button(theme, tr(self.lang, "webSearchSave"), false)
                    .id("save-memory-config")
                    .click(theme, move |_, _, app| {
                        let _ = target.update(app, |this, cx| {
                            this.save_memory_config(cx);
                            cx.notify();
                        });
                    }),
            );
        if let Some(error) = &self.memory_config_error {
            editor = editor.child(div().text_xs().text_color(theme.red).child(error.clone()));
        }
        card = card.child(editor);

        card.child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(tr(self.lang, "guiMemoryConfigHint")),
        )
        .into_any_element()
    }

    /// 打开「记忆设置」层（ADR-084）。另外两层一起收起——同一时刻只有一张遮罩，
    /// 否则用户点的那一次遮罩不知道该收哪一层。
    pub(crate) fn open_memory_config(&mut self) {
        self.memory_config_error = None;
        self.memory_form_open = false;
        self.memory_editing = None;
        self.memory_delete_pending = None;
        self.confirm_memory_batch = false;
        self.memory_config_open = true;
    }

    /// 取消 / 点遮罩：收起层。三个开关的草稿留着，下次打开还是刚才那些值
    /// （它们是「这一页的控件」，不是表单的提交内容）。
    pub(crate) fn cancel_memory_config(&mut self) {
        self.memory_config_open = false;
        self.memory_config_error = None;
    }

    /// `PUT /api/admin/memory-config`，从卡片里的三个控件读。
    ///
    /// 收层与不收层：写成功之后卡片**留着**——事实行当场变成新值，那就是回执；写失败
    /// 时红字也在卡片里，否则遮罩一收那句话跟着消失，用户只知道自己点了保存
    /// （ADR-070 的同一句教训）。
    pub(crate) fn save_memory_config(&mut self, cx: &mut Context<Self>) {
        self.memory_config_error = None;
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
}
