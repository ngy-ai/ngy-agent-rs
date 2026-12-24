//! 表格底下的分页行：上一页 / 页码 / 下一页。
//!
//! 两张表用它：白名单（源里唯一会翻页的面板，ADR-044）与提供商页（ADR-068）。
//! 翻页的控件和「页码 1 / 2」的措辞只有一处，否则两页的按钮迟早长得不一样——
//! 这类差别不会有编译错误，只会让人觉得是两张不同的表。

use crate::*;

/// 分页行。`apply` 把目标页写回调用方的状态：用 `fn` 而不是闭包，是因为调用点
/// 只写「哪一页」，不捕获别的东西；两个调用点的字段名不同，函数指针各自指过去。
///
/// `prefix` 是行内两枚按钮的 id 前缀（`permission-prev` / `provider-prev`）。
pub(crate) fn pager(
    theme: &Theme,
    weak: WeakEntity<Shell>,
    prefix: &'static str,
    page: usize,
    total_pages: usize,
    lang: Lang,
    apply: fn(&mut Shell, usize),
) -> AnyElement {
    pager_with(
        theme,
        weak,
        prefix,
        page,
        total_pages,
        tr(lang, "permissionRulesPrev"),
        trf(
            lang,
            "guiPageOf",
            &[&page.to_string(), &total_pages.to_string()],
        ),
        tr(lang, "permissionRulesNext"),
        apply,
    )
}

/// 任务列表的分页行：源 `TaskList` 用 `taskListPrev` / `taskListPage` /
/// `taskListNext`，与白名单 / 提供商的 `permissionRules*` 措辞不同。
pub(crate) fn task_pager(
    theme: &Theme,
    weak: WeakEntity<Shell>,
    prefix: &'static str,
    page: usize,
    total_pages: usize,
    lang: Lang,
    apply: fn(&mut Shell, usize),
) -> AnyElement {
    let page_text = format!("{} {page} / {total_pages}", tr(lang, "taskListPage"));
    pager_with(
        theme,
        weak,
        prefix,
        page,
        total_pages,
        tr(lang, "taskListPrev"),
        page_text,
        tr(lang, "taskListNext"),
        apply,
    )
}

#[allow(clippy::too_many_arguments)]
fn pager_with(
    theme: &Theme,
    weak: WeakEntity<Shell>,
    prefix: &'static str,
    page: usize,
    total_pages: usize,
    prev_label: &'static str,
    page_text: String,
    next_label: &'static str,
    apply: fn(&mut Shell, usize),
) -> AnyElement {
    // 目标页在这里算好、夹在两端之内；按钮本身只负责「能不能点」。
    let previous = page.saturating_sub(1).max(1);
    let next = page.saturating_add(1).min(total_pages);
    h_flex()
        .items_center()
        .gap_3()
        .child(pager_button(
            theme,
            weak.clone(),
            prefix,
            "-prev",
            prev_label,
            page > 1,
            previous,
            apply,
        ))
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(page_text),
        )
        .child(pager_button(
            theme,
            weak,
            prefix,
            "-next",
            next_label,
            page < total_pages,
            next,
            apply,
        ))
        .into_any_element()
}

/// 一枚翻页按钮：到头的那个禁用而不是隐藏，否则页码会随按钮消失左右跳。
#[allow(clippy::too_many_arguments)]
fn pager_button(
    theme: &Theme,
    weak: WeakEntity<Shell>,
    prefix: &'static str,
    suffix: &'static str,
    label: &'static str,
    enabled: bool,
    target: usize,
    apply: fn(&mut Shell, usize),
) -> AnyElement {
    let color = if enabled {
        theme.foreground
    } else {
        theme.muted_foreground
    };
    let mut button = div()
        .id(SharedString::from(format!("{prefix}{suffix}")))
        .px_3()
        .py_1()
        .rounded_md()
        .border_1()
        .border_color(theme.border)
        .text_xs()
        .text_color(color);
    if enabled {
        button = button.cursor_pointer();
    }
    button
        .child(label)
        .click(theme, move |_, _, app| {
            // 只有能点的页是目标：禁用的那枚保留形状，点了什么也不做。
            if !enabled {
                return;
            }
            let _ = weak.update(app, |this, cx| {
                apply(this, target);
                cx.notify();
            });
        })
        .into_any_element()
}
