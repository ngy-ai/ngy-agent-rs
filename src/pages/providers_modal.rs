//! 提供商页的模态层：新建 / 编辑表单与移除确认（从 `providers.rs` 拆出）。
//!
//! 两层都挂在窗口根上，遮罩是卡片的兄弟节点、画在下面：点遮罩即收起，卡片
//! 自己 `occlude`，点击不会冒泡到遮罩（ADR-068 / ADR-091）。

use crate::*;

impl Shell {
    /// 新建 / 编辑提供商的模态层（ADR-068）。
    ///
    /// 挂在窗口根上而不是页内：页面自己的滚动容器会把 `absolute` 的子元素裁在
    /// 自己那一块里，模得住的只是表格那一格。半透明遮罩用的是主题的 `overlay`
    /// （对话框组件用的同一个 token），`occlude` 让点击落不到下面那一页。
    ///
    /// 遮罩可以点（ADR-091，用户指定）：点卡片以外的地方即收起。所以遮罩是卡片的
    /// 一个**兄弟节点**、画在下面，卡片自己 `occlude` 挡住命中测试——点遮罩只有它
    /// 被命中；把卡片塞进遮罩里当子节点不行，卡片的点击会冒泡到遮罩的监听器，
    /// 刚打开的表单会被自己关掉。
    pub(crate) fn provider_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let dismiss_target = weak.clone();
        div()
            .id("provider-modal")
            .absolute()
            .inset_0()
            .occlude()
            .child(
                div()
                    .id("provider-modal-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(theme.overlay)
                    .on_any_mouse_down(move |_, _, app| {
                        let _ = dismiss_target.update(app, |this, cx| {
                            this.cancel_provider_form();
                            cx.notify();
                        });
                    }),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .id("provider-modal-card")
                            .occlude()
                            .w(px(PROVIDER_MODAL_WIDTH))
                            .max_h_full()
                            .overflow_y_scroll()
                            .p_4()
                            .rounded_lg()
                            .border_1()
                            .border_color(theme.border)
                            .bg(theme.background)
                            .child(self.provider_form(theme, weak)),
                    ),
            )
            .into_any_element()
    }

    /// 删除确认的模态层（ADR-070）。
    ///
    /// 源面板 `handleDelete` 用 `window.confirm(`${providerDeleteConfirm} (${name})`)`
    /// 问一句带名字的话；窗口此前把这句话做成了行内「移除 → 确认」两击，可那一行
    /// 里「编辑」与「确认」并排、只差一个红边框，截图里就有人把确认当成了编辑。
    /// 现在确认独立成层：遮罩挡住整页，问题里带提供商名字，两个按钮各自说清自己
    /// 会做什么——取消什么都不做，确认才落库。
    ///
    /// 文案与按钮复用源里那两句（`providerDeleteConfirm` / `modelFormCancel`），
    /// 不新造键：六个语言包里它们已经各有译文。
    pub(crate) fn provider_delete_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let Some((_, name)) = &self.provider_delete_pending else {
            // `render` 只在 `Some` 时挂这一层；这里留一个空元素而不是 panic，
            // 免得将来有人在别处调用它时把整扇窗带下去。
            return div().into_any_element();
        };
        let dismiss_target = weak.clone();
        let cancel_target = weak.clone();
        let confirm_target = weak;
        // 遮罩与卡片是兄弟节点（ADR-091）：遮罩可点、点掉即取消，卡片自己 `occlude`
        // 让命中停在卡片这一层，取消 / 确认按钮才不会被当成点遮罩。
        div()
            .id("provider-delete-modal")
            .absolute()
            .inset_0()
            .occlude()
            .child(
                div()
                    .id("provider-delete-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(theme.overlay)
                    .on_any_mouse_down(move |_, _, app| {
                        let _ = dismiss_target.update(app, |this, cx| {
                            this.cancel_provider_delete();
                            cx.notify();
                        });
                    }),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        v_flex()
                            .id("provider-delete-card")
                            .occlude()
                            .w(px(PROVIDER_CONFIRM_WIDTH))
                            .gap_3()
                            .p_4()
                            .rounded_lg()
                            .border_1()
                            .border_color(theme.border)
                            .bg(theme.background)
                            .child(div().text_sm().child(format!(
                                "{} ({name})",
                                tr(self.lang, "providerDeleteConfirm")
                            )))
                            .child(
                                h_flex()
                                    .gap_2()
                                    .justify_end()
                                    .child(
                                        action_button(
                                            theme,
                                            tr(self.lang, "modelFormCancel"),
                                            false,
                                        )
                                        .id("cancel-provider-delete")
                                        .click(
                                            theme,
                                            move |_, _, app| {
                                                let _ = cancel_target.update(app, |this, cx| {
                                                    this.cancel_provider_delete();
                                                    cx.notify();
                                                });
                                            },
                                        ),
                                    )
                                    .child(
                                        action_button(
                                            theme,
                                            tr(self.lang, "guiConfirmDelete"),
                                            true,
                                        )
                                        .id("confirm-provider-delete")
                                        .click(
                                            theme,
                                            move |_, _, app| {
                                                let _ = confirm_target.update(app, |this, cx| {
                                                    this.confirm_provider_delete();
                                                    cx.notify();
                                                });
                                            },
                                        ),
                                    ),
                            ),
                    ),
            )
            .into_any_element()
    }

    /// 查看提供商的只读模态层。
    ///
    /// 形状照同页的表单 / 移除确认层：挂在窗口根上，遮罩可点即收，卡片自己
    /// `occlude`。内容抄的是点「查看」那一刻的快照；API Key 只显示配置状态与长度，
    /// 密钥本身从不进入窗口。
    pub(crate) fn provider_view_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let Some(provider) = &self.provider_view else {
            return div().into_any_element();
        };
        let weak: WeakEntity<Self> = cx.weak_entity();
        let dismiss_target = weak.clone();
        let close_target = weak;
        let rpm = if provider.rpm_limit > 0 {
            provider.rpm_limit.to_string()
        } else {
            tr(self.lang, "providerRpmUnlimited").to_string()
        };
        let basic = v_flex()
            .w_full()
            .gap_2()
            .child(view_section(theme, tr(self.lang, "taskDetailBasic")))
            .child(detail_row(
                theme,
                tr(self.lang, "modelListName"),
                view_value(&provider.name),
            ))
            .child(detail_row(
                theme,
                tr(self.lang, "guiProviderId"),
                view_mono_value(theme, &provider.provider_id),
            ))
            .child(detail_row(
                theme,
                tr(self.lang, "providerListProtocol"),
                view_value(&provider.protocol),
            ))
            .child(detail_row(
                theme,
                tr(self.lang, "providerListBaseUrl"),
                view_mono_value(theme, &provider.base_url),
            ))
            .child(detail_row(
                theme,
                tr(self.lang, "providerListRpm"),
                view_value(&rpm),
            ))
            .child(detail_row(
                theme,
                tr(self.lang, "providerListModels"),
                view_value(&provider.model_count.to_string()),
            ))
            .child(detail_row(
                theme,
                tr(self.lang, "providerFormApiKey"),
                view_value(&provider_key_state(
                    self.provider_view_key_length,
                    self.lang,
                )),
            ));
        let timestamps = v_flex()
            .w_full()
            .gap_2()
            .child(view_section(theme, tr(self.lang, "guiTimestamps")))
            .child(detail_row(
                theme,
                tr(self.lang, "taskListColumnCreated"),
                view_value(&view_time(&provider.created_at)),
            ))
            .child(detail_row(
                theme,
                tr(self.lang, "memoryListUpdated"),
                view_value(&view_time(&provider.updated_at)),
            ));
        let title = if provider.name.trim().is_empty() {
            "-"
        } else {
            provider.name.trim()
        };
        let card = v_flex()
            .id("provider-view-card")
            .occlude()
            .w(px(PROVIDER_VIEW_WIDTH))
            .max_h_full()
            .overflow_y_scroll()
            .p_4()
            .rounded_lg()
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .pb_3()
                    .border_b_1()
                    .border_color(theme.border)
                    .child(
                        v_flex()
                            .gap_1()
                            .min_w(px(0.))
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .whitespace_normal()
                                    .child(title.to_string()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(tr(self.lang, "guiProviderViewHint")),
                            ),
                    )
                    .child(
                        action_button(theme, tr(self.lang, "dialogClose"), false)
                            .id("close-provider-view")
                            .click(theme, move |_, _, app| {
                                let _ = close_target.update(app, |this, cx| {
                                    this.cancel_provider_view();
                                    cx.notify();
                                });
                            }),
                    ),
            )
            .child(
                v_flex()
                    .w_full()
                    .gap_4()
                    .pt_4()
                    .child(basic)
                    .child(timestamps),
            );
        div()
            .id("provider-view-modal")
            .absolute()
            .inset_0()
            .occlude()
            .child(
                div()
                    .id("provider-view-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(theme.overlay)
                    .on_any_mouse_down(move |_, _, app| {
                        let _ = dismiss_target.update(app, |this, cx| {
                            this.cancel_provider_view();
                            cx.notify();
                        });
                    }),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .p_4()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(card),
            )
            .into_any_element()
    }
}

/// 打开查看层前先抄下这一行：之后列表被别的进程重读，层里仍是用户刚才看的那条。
pub(crate) fn provider_view_snapshot(
    providers: &[Provider],
    provider_id: &str,
) -> Option<Provider> {
    providers
        .iter()
        .find(|provider| provider.provider_id == provider_id)
        .cloned()
}

/// API Key 只报配置状态与长度；密钥本身从不进入窗口（ADR-037）。
pub(crate) fn provider_key_state(length: Option<i64>, lang: Lang) -> String {
    match length {
        Some(length) if length > 0 => trf(lang, "guiKeyConfigured", &[&length.to_string()]),
        _ => tr(lang, "guiKeyMissing").to_string(),
    }
}
