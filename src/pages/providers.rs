//! The providers page and its form: endpoints, protocols and the key that is
//! never shown once stored.
//!
//! The same `null` in a patch means five different things here (name, key,
//! protocol, base URL, rpm), so the form sends `Unset` for anything untouched
//! and an empty string for "clear the key" (ADR-037).
//!
//! 2026-12-14 按用户要求改了三处（ADR-068）：搜索范围从五枚 chip 收成一枚下拉，
//! 表格分页（十行一页），表单从页内一块改成窗口级模态层——表单与表格抢的是同一
//! 条水平空间，而填表时看表格没有用。

use std::rc::Rc;

use crate::*;

impl Shell {
    /// 标题行右端的两枚按钮：刷新与新建。
    ///
    /// 源面板把它们放在 `panel-titlebar` 的右端，与「供应商管理 + 说明」同一行；
    /// 这一页的标题与说明由壳层画，所以按钮也交给壳层的标题行
    /// （`chrome.rs::header_actions`）。留在页面内容里的话，它会掉到标题下方、
    /// 并且从左边排起——截图里就是那个「工具栏在左侧」的样子（ADR-066）。
    pub(crate) fn providers_header_actions(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        // 刷新不是写操作：只读窗口里数据也会被别的进程改（web 端在写这个库），
        // 所以它一直在，且不受 `writable` 影响。
        let refresh_target = weak.clone();
        // 「新建」在只读窗口里也画出来：藏起来的话，看到的是「这个页面没有添加
        // 功能」，而不是「这个窗口只读」。点了给一句原因，而不是没反应。
        let create_target = weak;
        let writable = self.writable;
        h_flex()
            .items_center()
            .gap_3()
            .child(
                action_button(theme, tr(self.lang, "providerListRefresh"), false)
                    .id("refresh-providers")
                    .click(theme, move |_, _, app| {
                        let _ = refresh_target.update(app, |this, cx| {
                            this.provider_write_error = this.reload_llm().err();
                            // 重读之后，待确认的那个 id 可能已经不在了；留着它会让下一次
                            // 点击删掉一个用户没在看的目标。
                            this.confirm_provider_delete = None;
                            cx.notify();
                        });
                    }),
            )
            .child(
                action_button(theme, tr(self.lang, "providerFormCreate"), false)
                    .id("new-provider")
                    .click(theme, move |_, window, app| {
                        let _ = create_target.update(app, |this, cx| {
                            if writable {
                                this.open_provider_create(window, cx);
                            } else {
                                this.provider_write_error =
                                    Some(tr(this.lang, "guiReadOnlyNoWrite").to_string());
                            }
                            cx.notify();
                        });
                    }),
            )
            .into_any_element()
    }

    /// 提供商：一个端点一行。列表沿用源面板的列（协议 / Base URL / RPM / 模型数），
    /// 写模式下多一列操作与一张新建／编辑表单。
    pub(crate) fn providers_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let data = &self.data;

        let mut rows = v_flex();
        // The box filters the list already in hand, so the count and the rows come from
        // the same pass — no second query, and no chance of the two disagreeing.
        // The page is taken out of that same pass too (ADR-068): 命中数、页数与这一页的
        // 行必须由一次过滤算出来，否则删掉最后一行时页码与行会各说各的。
        let query = self.provider_search.read(cx).value().to_string();
        let view = provider_view(
            &data.providers,
            &query,
            self.provider_scope,
            self.lang,
            self.provider_page,
        );
        if data.providers.is_empty() {
            rows = rows.child(empty_note(theme, tr(self.lang, "providerListEmpty")));
        } else if view.matched == 0 {
            rows = rows.child(empty_note(theme, tr(self.lang, "managerSearchNoMatch")));
        }
        for provider in &view.rows {
            let mut row = h_flex()
                .items_center()
                .px_4()
                .py_2()
                .border_b_1()
                .border_color(theme.border)
                .child(
                    div()
                        .w(px(PROVIDER_NAME_WIDTH))
                        .min_w(px(0.))
                        .flex_shrink_0()
                        .text_sm()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .pr_4()
                        .child(provider.name.clone()),
                )
                .child(
                    div()
                        .w(px(PROVIDER_PROTOCOL_WIDTH))
                        .flex_shrink_0()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(provider.protocol.clone()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .pr_4()
                        .child(dash_if_empty(&provider.base_url)),
                )
                .child(
                    div()
                        .w(px(PROVIDER_RPM_WIDTH))
                        .flex_shrink_0()
                        .text_xs()
                        .child(if provider.rpm_limit > 0 {
                            provider.rpm_limit.to_string()
                        } else {
                            tr(self.lang, "providerRpmUnlimited").to_string()
                        }),
                )
                .child(
                    div()
                        .w(px(PROVIDER_MODELS_WIDTH))
                        .flex_shrink_0()
                        .text_xs()
                        .child(provider.model_count.to_string()),
                );

            // 操作列在只读窗口里也在——两枚按钮是灰的，点了说原因。理由同上面的
            // 「新建」：整列消失时，看不出是「没有这个功能」还是「这个窗口只读」。
            let provider_id = provider.provider_id.clone();
            let edit_id = provider.provider_id.clone();
            let delete_id = provider.provider_id.clone();
            let edit_target = weak.clone();
            let delete_target = weak.clone();
            let armed = self.writable
                && self.confirm_provider_delete.as_deref() == Some(provider_id.as_str());
            let writable = self.writable;
            row = row.child(row_actions(
                theme,
                self.lang,
                "provider",
                &provider_id,
                armed,
                writable,
                PROVIDER_ACTIONS_WIDTH,
                move |window, app| {
                    let _ = edit_target.update(app, |this, cx| {
                        if writable {
                            this.open_provider_editor(edit_id.clone(), window, cx);
                        } else {
                            this.provider_write_error =
                                Some(tr(this.lang, "guiReadOnlyNoWrite").to_string());
                        }
                        cx.notify();
                    });
                },
                move |_, app| {
                    let provider_id = delete_id.clone();
                    let _ = delete_target.update(app, |this, cx| {
                        if writable {
                            this.click_delete_provider(provider_id);
                        } else {
                            this.provider_write_error =
                                Some(tr(this.lang, "guiReadOnlyNoWrite").to_string());
                        }
                        cx.notify();
                    });
                },
            ));
            rows = rows.child(row);
        }

        let mut page = v_flex()
            .id("providers-scroll")
            .flex_1()
            .gap_4()
            .overflow_y_scroll()
            .track_scroll(&self.providers_scroll);
        // 写失败/只读的提示留在页内第一行：按钮已经挪到标题行右侧，红字跟着上去
        // 会把标题挤走，而且那句话说的是「这一页能不能写」，挨着表格读才顺。
        if let Some(error) = &self.provider_write_error {
            page = page.child(div().text_xs().text_color(theme.red).child(error.clone()));
        }
        page = page.child(self.provider_search_bar(theme, view.matched, view.total, weak.clone()));
        page = page.child(
            table_frame(theme)
                .child(provider_header(theme, self.lang))
                .child(rows),
        );
        // 只有真有第二页时才画分页行：一行表格下面挂一条「页码 1 / 1」是噪音。
        if view.total_pages > 1 {
            page = page.child(pager(
                theme,
                weak,
                "provider",
                view.page,
                view.total_pages,
                self.lang,
                |shell, page| shell.provider_page = page,
            ));
        }
        page.into_any_element()
    }

    /// 新建 / 编辑提供商的模态层（ADR-068）。
    ///
    /// 挂在窗口根上而不是页内：页面自己的滚动容器会把 `absolute` 的子元素裁在
    /// 自己那一块里，模得住的只是表格那一格。半透明遮罩用的是主题的 `overlay`
    /// （对话框组件用的同一个 token），`occlude` 让点击落不到下面那一页。
    pub(crate) fn provider_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        div()
            .id("provider-modal")
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(theme.overlay)
            .child(
                div()
                    .id("provider-modal-card")
                    .w(px(PROVIDER_MODAL_WIDTH))
                    .max_h_full()
                    .overflow_y_scroll()
                    .p_4()
                    .rounded_lg()
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.background)
                    .child(self.provider_form(theme, weak)),
            )
            .into_any_element()
    }

    /// 搜索行：范围下拉在输入框**前边**。源的 `ManagerSearch` 只有一个框，这一层是
    /// 按要求补的（`ProviderScope`）。
    ///
    /// 2026-12-14 按要求把五枚 chip 收成一枚下拉：五个小方块与输入框、计数挤在同一
    /// 行，长语言（俄/德）下这行必然折行，收起来之后三样东西一行放得下。收起时写的
    /// 是**当前范围**，所以「我现在在搜哪一列」不用点开就知道。
    fn provider_search_bar(
        &self,
        theme: &Theme,
        matched: usize,
        total: usize,
        weak: WeakEntity<Self>,
    ) -> AnyElement {
        let current = self.provider_scope;
        let options: Vec<SelectOption> = ProviderScope::OPTIONS
            .into_iter()
            .map(|scope| {
                let target = weak.clone();
                SelectOption {
                    label: scope.label(self.lang).to_string(),
                    active: scope == current,
                    pick: Rc::new(move |_, _, cx| {
                        let _ = target.update(cx, |this, cx| {
                            this.provider_scope = scope;
                            // 换一个范围就是换一张列表，所以回第一页（ADR-068）。
                            this.provider_page = 1;
                            cx.notify();
                        });
                    }),
                }
            })
            .collect();
        // 长语言下这一行仍可能超过窗口宽度：折行而不是把输入框推出窗口
        // （ADR-064 的 `min-width: auto` 教训）。
        h_flex()
            .items_center()
            .flex_wrap()
            .gap_3()
            .child(dropdown_button(
                "provider-scope",
                current.label(self.lang).to_string(),
                options,
                // 向下展开：这一行在窗口顶部，向上会把菜单弹到窗口外。
                Anchor::TopLeft,
            ))
            .child(div().w(px(320.)).child(Input::new(&self.provider_search).cleanable(true)))
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(format!(
                        "{} {matched}/{total}",
                        tr(self.lang, "managerSearchResult")
                    )),
            )
            .into_any_element()
    }

    /// Re-read both LLM tables together: a provider edit changes `provider_name` and
    /// `protocol` on every model row, and those two are joined at read time.
    pub(crate) fn reload_llm(&mut self) -> Result<(), String> {
        // 先取语言：闭包与 `&self.store` 同时活着，闭包里读 `self.lang` 会撞借用。
        let lang = self.lang;
        let Some(store) = &self.store else {
            return Ok(());
        };
        self.data.providers = store
            .list_providers()
            .map_err(|error| trf(lang, "guiLoadProvidersFailed", &[&error.to_string()]))?;
        self.data.models = store
            .list_models()
            .map_err(|error| trf(lang, "guiLoadModelsFailed", &[&error.to_string()]))?;
        Ok(())
    }

    pub(crate) fn open_provider_create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.provider_form_open = true;
        self.provider_editing = None;
        self.provider_write_error = None;
        self.confirm_provider_delete = None;
        self.provider_protocol = "openai".to_string();
        self.provider_clear_key = false;
        self.provider_key_length = None;
        for input in [
            &self.llm_form_inputs.provider_name,
            &self.llm_form_inputs.provider_base_url,
            &self.llm_form_inputs.provider_key,
            &self.llm_form_inputs.provider_rpm,
        ] {
            input.update(cx, |state, cx| state.set_value("", window, cx));
        }
    }

    /// Open the form on a stored endpoint. The key field starts **empty** and the
    /// page reports only its length: reading it back would put a credential on the
    /// screen, where a screenshot would capture it (ADR-037).
    pub(crate) fn open_provider_editor(
        &mut self,
        provider_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let provider = self
            .data
            .providers
            .iter()
            .find(|provider| provider.provider_id == provider_id)
            .cloned();
        let Some(provider) = provider else {
            self.provider_write_error = Some("Provider not found.".to_string());
            return;
        };
        self.provider_form_open = true;
        self.provider_editing = Some(provider.provider_id.clone());
        self.provider_write_error = None;
        self.confirm_provider_delete = None;
        self.provider_protocol = provider.protocol.clone();
        self.provider_clear_key = false;
        self.provider_key_length = self.store.as_ref().and_then(|store| {
            store
                .provider_api_key_length(&provider.provider_id)
                .ok()
                .flatten()
        });
        self.llm_form_inputs.provider_name.update(cx, |state, cx| {
            state.set_value(provider.name.clone(), window, cx)
        });
        self.llm_form_inputs
            .provider_base_url
            .update(cx, |state, cx| {
                state.set_value(provider.base_url.clone(), window, cx)
            });
        self.llm_form_inputs
            .provider_key
            .update(cx, |state, cx| state.set_value("", window, cx));
        // `providerToForm` prints `""` for a zero budget, so the field shows empty
        // rather than a misleading "0".
        self.llm_form_inputs.provider_rpm.update(cx, |state, cx| {
            state.set_value(
                if provider.rpm_limit > 0 {
                    provider.rpm_limit.to_string()
                } else {
                    String::new()
                },
                window,
                cx,
            )
        });
    }

    pub(crate) fn submit_provider(&mut self, cx: &mut Context<Self>) {
        self.provider_write_error = None;
        if !self.writable {
            self.provider_write_error = Some(tr(self.lang, "guiReadOnlyNoWrite").to_string());
            return;
        }
        let name = self
            .llm_form_inputs
            .provider_name
            .read(cx)
            .value()
            .trim()
            .to_string();
        let base_url = self
            .llm_form_inputs
            .provider_base_url
            .read(cx)
            .value()
            .trim()
            .to_string();
        let key = self
            .llm_form_inputs
            .provider_key
            .read(cx)
            .value()
            .to_string();
        let rpm_text = self
            .llm_form_inputs
            .provider_rpm
            .read(cx)
            .value()
            .to_string();
        let protocol = self.provider_protocol.clone();
        if name.is_empty() {
            self.provider_write_error = Some(tr(self.lang, "memoryNameRequired").to_string());
            return;
        }
        // `providerBaseUrlRequired`: the source dialog refuses this before posting,
        // and the route would answer 400 with the same sentence.
        if protocol == "anthropic_compatible" && base_url.is_empty() {
            self.provider_write_error = Some(tr(self.lang, "guiBaseUrlRequired").to_string());
            return;
        }
        // `Number(form.rpm_limit) || 0`: anything unparsable is 0, i.e. unlimited.
        // A negative or over-large number is left for the route to refuse.
        let rpm_limit = rpm_text.trim().parse::<i64>().unwrap_or(0);
        let editing = self.provider_editing.clone();
        let clear_key = self.provider_clear_key;

        let written = self.store.as_ref().map(|store| match &editing {
            None => store
                .create_provider(dao_rs::ProviderInput {
                    name,
                    protocol,
                    base_url,
                    api_key: key,
                    rpm_limit,
                })
                .map(|_| ()),
            Some(provider_id) => store
                .update_provider(
                    provider_id,
                    dao_rs::ProviderPatch {
                        name: Some(name),
                        protocol: dao_rs::Patch::Value(protocol),
                        base_url: dao_rs::Patch::Value(base_url),
                        // The form never shows the key, so an empty field means "keep
                        // it"; only the clear chip sends an empty string.
                        api_key: if clear_key {
                            Some(String::new())
                        } else if key.is_empty() {
                            None
                        } else {
                            Some(key)
                        },
                        rpm_limit: dao_rs::Patch::Value(rpm_limit),
                    },
                )
                .map(|_| ()),
        });
        match written {
            None => {}
            Some(Err(error)) => self.provider_write_error = Some(error.detail()),
            Some(Ok(())) => {
                self.provider_form_open = false;
                self.provider_editing = None;
                self.provider_clear_key = false;
                if let Err(error) = self.reload_llm() {
                    self.provider_write_error = Some(error);
                }
            }
        }
    }

    /// Two clicks, and arming another row re-arms that row — the rule every other
    /// page uses. A provider with models is refused by the store with a 409.
    pub(crate) fn click_delete_provider(&mut self, provider_id: String) {
        self.provider_write_error = None;
        if self.confirm_provider_delete.as_deref() != Some(provider_id.as_str()) {
            self.confirm_provider_delete = Some(provider_id);
            return;
        }
        let result = self
            .store
            .as_ref()
            .map(|store| store.delete_provider(&provider_id));
        self.confirm_provider_delete = None;
        match result {
            None => {}
            Some(Err(error)) => self.provider_write_error = Some(error.detail()),
            Some(Ok(())) => {
                if self.provider_editing.as_deref() == Some(provider_id.as_str()) {
                    self.provider_form_open = false;
                    self.provider_editing = None;
                }
                if let Err(error) = self.reload_llm() {
                    self.provider_write_error = Some(error);
                }
            }
        }
    }
}
