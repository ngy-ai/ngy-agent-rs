//! The task log's toolbar: category filter menu, search box, bulk expand /
//! collapse, and the load-more footer (`EventFilterBar` / `EventTimeline`).

use crate::*;
use gpui_kit::component::Disableable as _;

impl Shell {
    /// 任务日志工具栏（ADR-273）：类别多选下拉、内容搜索框、匹配计数与
    /// 展开 / 折叠全部（源 `EventFilterBar` + `EventTimeline` 的 bulk 按钮）。
    pub(crate) fn event_log_toolbar(&self, theme: &Theme, weak: WeakEntity<Self>) -> AnyElement {
        let lang = self.lang;
        let categories = self.event_categories();
        let selected = &self.event_filter_categories;
        let category_label = if selected.is_empty() {
            tr(lang, "eventFilterAllCategories").to_string()
        } else if selected.len() == 1 {
            event_category_label(lang, &selected[0])
        } else {
            format!(
                "{} +{}",
                event_category_label(lang, &selected[0]),
                selected.len() - 1
            )
        };
        let toggle_target = weak.clone();
        let toggle = Button::new("event-filter-category")
            .outline()
            .compact()
            .text_xs()
            .label(category_label)
            .dropdown_caret(true)
            .tooltip(tr(lang, "eventFilterCategoryAria"))
            .accessibility_label(tr(lang, "eventFilterCategoryAria"))
            .aria_expanded(self.event_filter_menu_open)
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                let target = toggle_target.clone();
                let _ = target.update(cx, |this, cx| {
                    this.event_filter_menu_open = !this.event_filter_menu_open;
                    cx.notify();
                });
            });
        let mut bar = h_flex()
            .w_full()
            .min_w(px(0.))
            .items_center()
            .gap_2()
            .flex_wrap()
            .child(toggle)
            .child(
                div().w(px(200.)).child(
                    Input::new(&self.event_filter_search)
                        .cleanable(true)
                        .prefix(
                            Icon::new(gpui_kit::assets::IconName::Search)
                                .size(px(14.))
                                .text_color(theme.muted_foreground),
                        ),
                ),
            );
        let visible_count = self.visible_events().len();
        if visible_count != self.events.len() {
            bar = bar.child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(format!("{visible_count} / {}", self.events.len())),
            );
        }
        bar = bar.child(div().flex_1().min_w(px(0.)));
        let collapse_target = weak.clone();
        let expand_target = weak.clone();
        bar = bar
            .child(
                Button::new("events-collapse-all")
                    .ghost()
                    .compact()
                    .icon(gpui_kit::assets::IconName::ChevronsDownUp)
                    .tooltip(tr(lang, "eventsCollapseAll"))
                    .on_click(move |_, _, cx| {
                        let target = collapse_target.clone();
                        let _ = target.update(cx, |this, cx| {
                            this.set_all_events_collapsed(true);
                            cx.notify();
                        });
                    }),
            )
            .child(
                Button::new("events-expand-all")
                    .ghost()
                    .compact()
                    .icon(gpui_kit::assets::IconName::ChevronsUpDown)
                    .tooltip(tr(lang, "eventsExpandAll"))
                    .on_click(move |_, _, cx| {
                        let target = expand_target.clone();
                        let _ = target.update(cx, |this, cx| {
                            this.set_all_events_collapsed(false);
                            cx.notify();
                        });
                    }),
            );
        let mut column = v_flex().w_full().min_w(px(0.)).gap_1().child(bar);
        if self.event_filter_menu_open {
            column = column.child(self.event_category_menu(theme, weak, &categories));
        }
        column.into_any_element()
    }

    /// 类别多选面板（源 `CategoryMenu` 的 checkbox 列表 + 全选 / 清空）。
    fn event_category_menu(
        &self,
        theme: &Theme,
        weak: WeakEntity<Self>,
        categories: &[crate::events::EventCategoryCount],
    ) -> AnyElement {
        let lang = self.lang;
        let selected = &self.event_filter_categories;
        let all_target = weak.clone();
        let clear_target = weak.clone();
        let mut menu = v_flex()
            .id("event-filter-menu")
            .w_full()
            .min_w(px(0.))
            .gap_1()
            .p_2()
            .max_h(px(220.))
            .overflow_y_scroll()
            .rounded_md()
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(
                        Button::new("event-filter-select-all")
                            .ghost()
                            .compact()
                            .text_xs()
                            .label(tr(lang, "eventFilterSelectAll").to_string())
                            .on_click(move |_, _, cx| {
                                let target = all_target.clone();
                                let _ = target.update(cx, |this, cx| {
                                    this.select_all_event_categories();
                                    cx.notify();
                                });
                            }),
                    )
                    .child(
                        Button::new("event-filter-clear")
                            .ghost()
                            .compact()
                            .text_xs()
                            .label(tr(lang, "eventFilterClear").to_string())
                            .disabled(selected.is_empty())
                            .on_click(move |_, _, cx| {
                                let target = clear_target.clone();
                                let _ = target.update(cx, |this, cx| {
                                    this.clear_event_categories();
                                    cx.notify();
                                });
                            }),
                    ),
            );
        for option in categories {
            let checked = selected.contains(&option.category);
            let target = weak.clone();
            let category = option.category.clone();
            menu = menu.child(
                h_flex()
                    .w_full()
                    .min_w(px(0.))
                    .items_center()
                    .gap_2()
                    .child(
                        Checkbox::new(SharedString::from(format!(
                            "event-filter-{}",
                            option.category
                        )))
                        .checked(checked)
                        .cursor_pointer()
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            let target = target.clone();
                            let category = category.clone();
                            let _ = target.update(cx, |this, cx| {
                                this.toggle_event_category(&category);
                                cx.notify();
                            });
                        }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .text_xs()
                            .child(event_category_label(lang, &option.category)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(option.count.to_string()),
                    ),
            );
        }
        menu.into_any_element()
    }

    /// 日志页脚：源在末尾总是画「加载更多」按钮（没有下一页时禁用），
    /// 再在按钮右侧补「没有更多」提示。
    pub(crate) fn event_log_footer(&self, theme: &Theme, weak: WeakEntity<Self>) -> AnyElement {
        let lang = self.lang;
        let has_more = self.events_has_more;
        let target = weak;
        let mut footer = h_flex()
            .w_full()
            .items_center()
            .justify_center()
            .gap_2()
            .pt_1()
            .child(
                Button::new("events-load-more")
                    .outline()
                    .compact()
                    .label(tr(lang, "eventsLoadMore").to_string())
                    .disabled(!has_more)
                    .on_click(move |_, _, cx| {
                        if !has_more {
                            return;
                        }
                        let target = target.clone();
                        let _ = target.update(cx, |this, cx| {
                            this.load_more_events();
                            cx.notify();
                        });
                    }),
            );
        if !has_more {
            footer = footer.child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr(lang, "eventsNoMore")),
            );
        }
        footer.into_any_element()
    }
}
