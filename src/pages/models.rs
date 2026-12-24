//! The models page and its form.
//!
//! A model belongs to a provider bucket, so the form's provider list is the
//! endpoint's canonical protocol and normalised URL — not its display name.

use std::rc::Rc;

use crate::*;

impl Shell {
    /// 标题行右端的两枚按钮：刷新与新建。形状照提供商页（ADR-066）：标题与说明
    /// 由壳层画，按钮挂在标题行右端；留在页面内容里的话，它会掉到标题下方、
    /// 并且从左边排起。
    pub(crate) fn models_header_actions(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        // 刷新重读整个列表：别的进程（web 端）也在写这个库，所以它一直在。
        let refresh_target = weak.clone();
        let create_target = weak;
        h_flex()
            .items_center()
            .gap_3()
            .child(
                action_button(theme, tr(self.lang, "modelListRefresh"), false)
                    .id("refresh-models")
                    .click(theme, move |_, _, app| {
                        let _ = refresh_target.update(app, |this, cx| {
                            this.model_write_error = this.reload_llm().err();
                            // 重读之后，待确认的那个 id 可能已经不在了；留着它会让确认层
                            // 指着一行已经消失的模型（ADR-079）。
                            this.model_delete_pending = None;
                            cx.notify();
                        });
                    }),
            )
            .child(
                action_button(theme, tr(self.lang, "modelFormCreate"), false)
                    .id("new-model")
                    .click(theme, move |_, window, app| {
                        let _ = create_target.update(app, |this, cx| {
                            this.open_model_create(window, cx);
                            cx.notify();
                        });
                    }),
            )
            .into_any_element()
    }

    /// 模型：一行是「某个端点上的一个模型名」。提供商只能从已有端点里选——模型离开
    /// 端点就无法构建，源路由也会以 400 拒绝。
    pub(crate) fn models_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let data = &self.data;

        let mut rows = v_flex();
        let query = self.model_search.read(cx).value().to_string();
        let provider_filter = self.model_filter_provider.clone();
        let visible: Vec<&Model> = data
            .models
            .iter()
            .filter(|model| {
                model_matches(&query, model)
                    && model_filter_matches(
                        provider_filter.as_deref(),
                        self.model_filter_tools,
                        self.model_filter_image,
                        self.model_filter_thinking,
                        model,
                    )
            })
            .collect();
        if data.models.is_empty() {
            rows = rows.child(empty_note(theme, tr(self.lang, "modelListEmpty")));
        } else if visible.is_empty() {
            rows = rows.child(empty_note(theme, tr(self.lang, "managerSearchNoMatch")));
        }
        for model in &visible {
            let provider_name = if model.provider_name.is_empty() {
                "-".to_string()
            } else {
                model.provider_name.clone()
            };
            let mut provider_cell = h_flex()
                .flex_1()
                .min_w(px(0.))
                .items_center()
                .gap_2()
                .pr_4()
                .child(
                    div()
                        .min_w(px(0.))
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(provider_name),
                );
            if !model.protocol.is_empty() {
                provider_cell = provider_cell.child(
                    div()
                        .flex_shrink_0()
                        .text_xs()
                        .font_family(theme.mono_font_family.clone())
                        .text_color(theme.muted_foreground)
                        .child(model.protocol.clone()),
                );
            }
            let mut row = h_flex()
                .items_center()
                .px_4()
                .py_2()
                .border_b_1()
                .border_color(theme.border)
                .child(
                    div()
                        .w(px(MODEL_NAME_WIDTH))
                        .min_w(px(0.))
                        .flex_shrink_0()
                        .text_sm()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .pr_4()
                        .child(model.name.clone()),
                )
                .child(provider_cell)
                .child(flag_cell(
                    theme,
                    MODEL_FLAG_WIDTH,
                    model.supports_tool_calls,
                    self.lang,
                ))
                .child(flag_cell(
                    theme,
                    MODEL_FLAG_WIDTH,
                    model.supports_image_input,
                    self.lang,
                ))
                .child(flag_cell(
                    theme,
                    MODEL_THINKING_WIDTH,
                    model.thinking_mode,
                    self.lang,
                ))
                .child(
                    div()
                        .w(px(MODEL_CONTEXT_WIDTH))
                        .flex_shrink_0()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(format!(
                            "{}/{}",
                            token_count(model.max_input_tokens),
                            token_count(model.max_output_tokens)
                        )),
                );

            let view_id = model.model_id.clone();
            let edit_id = model.model_id.clone();
            let delete_id = model.model_id.clone();
            let view_target = weak.clone();
            let edit_target = weak.clone();
            let delete_target = weak.clone();
            // 源行末是「编辑 / 删除」两枚红字删除按钮；桌面端按 ADR-326 多一枚只读
            // 「查看」，顺序与其它管理表一致（查看 / 编辑 / 删除）。删除仍走确认层
            // （ADR-079），但文案回到源 `modelDelete`（「删除」），不用通用的「移除」。
            row = row.child(
                h_flex()
                    .w(px(MODEL_ACTIONS_WIDTH))
                    .flex_shrink_0()
                    .gap_2()
                    .items_center()
                    .justify_end()
                    .child(
                        row_action_chip(
                            theme,
                            "view",
                            "model",
                            &model.model_id,
                            tr(self.lang, "guiView"),
                            false,
                            false,
                        )
                        .click(theme, move |_, _, app| {
                            let view_id = view_id.clone();
                            let _ = view_target.update(app, |this, cx| {
                                this.open_model_view(&view_id);
                                cx.notify();
                            });
                        }),
                    )
                    .child(
                        row_action_chip(
                            theme,
                            "edit",
                            "model",
                            &model.model_id,
                            tr(self.lang, "modelEdit"),
                            false,
                            false,
                        )
                        .click(theme, move |_, window, app| {
                            let edit_id = edit_id.clone();
                            let _ = edit_target.update(app, |this, cx| {
                                this.open_model_editor(edit_id, window, cx);
                                cx.notify();
                            });
                        }),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("delete-model-{delete_id}")))
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .border_1()
                            .border_color(theme.danger)
                            .text_xs()
                            .text_color(theme.red)
                            .cursor_pointer()
                            .child(tr(self.lang, "modelDelete"))
                            .click(theme, move |_, _, app| {
                                let delete_id = delete_id.clone();
                                let _ = delete_target.update(app, |this, cx| {
                                    this.open_model_delete(delete_id);
                                    cx.notify();
                                });
                            }),
                    ),
            );
            rows = rows.child(row);
        }

        let mut page = v_flex()
            .id("models-scroll")
            .flex_1()
            .gap_4()
            .overflow_y_scroll()
            .track_scroll(&self.models_scroll);
        // 写失败的提示留在页内第一行：按钮已经挪到标题行右侧，理由同提供商页
        // （ADR-066）——红字跟着上去会把标题挤走。
        if let Some(error) = &self.model_write_error {
            page = page.child(div().text_xs().text_color(theme.red).child(error.clone()));
        }
        page = page.child(self.model_filter_bar(
            theme,
            visible.len(),
            data.models.len(),
            weak.clone(),
        ));
        page = page.child(
            table_frame(theme)
                .child(model_header(theme, self.lang))
                .child(rows),
        );
        if data.providers.is_empty() {
            let manage_target = weak.clone();
            page = page.child(
                h_flex()
                    .items_center()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(tr(self.lang, "modelProviderRequired")),
                    )
                    .child(
                        action_button(theme, tr(self.lang, "modelManageProviders"), false)
                            .id("manage-model-providers")
                            .click(theme, move |_, _, app| {
                                let _ = manage_target.update(app, |this, cx| {
                                    this.navigate_to(Page::Providers);
                                    cx.notify();
                                });
                            }),
                    ),
            );
        }
        page.into_any_element()
    }

    /// 搜索行：四档属性下拉在输入框**前边**（用户指定）。Provider 一档列出当前
    /// 端点，三个布尔列各是三态（全部 / 是 / 否）。
    ///
    /// 2026-12-14 按要求把 chips 收成下拉（与提供商页 ADR-068 同一形状）：Provider
    /// 一档的 chip 数随端点增长，加上三枚三态 chip，这一行在俄/德下必然折行，而
    /// 四档里通常只用一档。收起时写**当前档**（`工具调用 · 是`），不点开也知道在
    /// 筛什么；展开方向朝下（`Anchor::TopLeft`，这一行在窗口顶部）。
    fn model_filter_bar(
        &self,
        theme: &Theme,
        matched: usize,
        total: usize,
        weak: WeakEntity<Self>,
    ) -> AnyElement {
        let selected = self.model_filter_provider.as_deref();
        // 端点已删时那一档还留着 id：写 id 的头八位，而不是退回「全部」——
        // 说「全部」会让 0/total 看起来像库是空的。
        let provider_value = selected
            .map(|id| {
                self.data
                    .providers
                    .iter()
                    .find(|provider| provider.provider_id == id)
                    .map(|provider| provider.name.clone())
                    .unwrap_or_else(|| short_id(id))
            })
            .unwrap_or_else(|| tr(self.lang, "modelFilterAll").to_string());
        // 与三枚布尔下拉同一写法（`列名 · 当前档`）：四枚并排时，单写「全部」会被
        // 读成「什么都不筛」，而它只说的是端点这一列。
        let provider_label = format!(
            "{} · {provider_value}",
            tr(self.lang, "overviewStatProviders")
        );

        let mut provider_options = Vec::with_capacity(self.data.providers.len() + 1);
        {
            let all_target = weak.clone();
            provider_options.push(SelectOption {
                label: tr(self.lang, "modelFilterAll").to_string(),
                active: selected.is_none(),
                pick: Rc::new(move |_, _, cx| {
                    let _ = all_target.update(cx, |this, cx| {
                        this.model_filter_provider = None;
                        cx.notify();
                    });
                }),
            });
            for provider in &self.data.providers {
                let target = weak.clone();
                let provider_id = provider.provider_id.clone();
                provider_options.push(SelectOption {
                    label: provider.name.clone(),
                    active: selected == Some(provider.provider_id.as_str()),
                    pick: Rc::new(move |_, _, cx| {
                        let provider_id = provider_id.clone();
                        let _ = target.update(cx, |this, cx| {
                            this.model_filter_provider = Some(provider_id);
                            cx.notify();
                        });
                    }),
                });
            }
        }

        let mut flag_dropdowns = h_flex().flex_wrap().gap_1();
        for (label, filter, id, key) in [
            (
                tr(self.lang, "modelListToolCalls"),
                self.model_filter_tools,
                "model-filter-tools",
                0usize,
            ),
            (
                tr(self.lang, "modelListImageInput"),
                self.model_filter_image,
                "model-filter-image",
                1,
            ),
            (
                tr(self.lang, "modelListThinking"),
                self.model_filter_thinking,
                "model-filter-thinking",
                2,
            ),
        ] {
            let options = ModelFlagFilter::OPTIONS
                .into_iter()
                .map(|choice| {
                    let target = weak.clone();
                    SelectOption {
                        label: choice.label(self.lang).to_string(),
                        active: choice == filter,
                        pick: Rc::new(move |_, _, cx| {
                            let _ = target.update(cx, |this, cx| {
                                let slot = match key {
                                    0 => &mut this.model_filter_tools,
                                    1 => &mut this.model_filter_image,
                                    _ => &mut this.model_filter_thinking,
                                };
                                *slot = choice;
                                cx.notify();
                            });
                        }),
                    }
                })
                .collect();
            flag_dropdowns = flag_dropdowns.child(dropdown_button(
                id,
                format!("{label} · {}", filter.label(self.lang)),
                options,
                Anchor::TopLeft,
            ));
        }

        // 长语言下这一行会超过窗口宽度：折行而不是把输入框推出窗口
        // （ADR-064 的 `min-width: auto` 教训）。
        h_flex()
            .items_center()
            .flex_wrap()
            .gap_3()
            .child(dropdown_button(
                "model-filter-provider",
                provider_label,
                provider_options,
                Anchor::TopLeft,
            ))
            .child(flag_dropdowns)
            .child(
                div().w(px(320.)).child(
                    Input::new(&self.model_search).cleanable(true).prefix(
                        Icon::new(gpui_kit::assets::IconName::Search)
                            .size(px(14.))
                            .text_color(theme.muted_foreground),
                    ),
                ),
            )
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
}
