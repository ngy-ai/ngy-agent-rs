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
}
