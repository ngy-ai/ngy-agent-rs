//! 概览页的工作区卡片与全局会话卡片（源 `OverviewPage.jsx`；ADR-341）。

use crate::*;

/// 概览页的工作区卡片（源 `OverviewPage.jsx::WorkspaceCard`）：主区打开编程模式
/// （由调用方在卡片上挂点击），页脚左侧是会话数，右侧是「任务台」与「编程模式」
/// 两个入口（ADR-341）。
///
/// `Div` rather than `impl IntoElement`: the overview attaches a click to it, and
/// an opaque return type cannot be asked for an id.
pub(crate) fn workspace_card(
    theme: &Theme,
    workspace: &Workspace,
    lang: Lang,
    weak: WeakEntity<Shell>,
) -> Div {
    let console_target = weak.clone();
    let code_target = weak;
    let console_id = workspace.workspace_id.clone();
    let code_id = workspace.workspace_id.clone();
    v_flex()
        .w(px(300.))
        .gap_2()
        .p_4()
        .rounded_lg()
        .border_1()
        .border_color(theme.border)
        .child(
            div()
                .text_base()
                .whitespace_nowrap()
                .text_ellipsis()
                .pr_4()
                .child(workspace.name.clone()),
        )
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .whitespace_nowrap()
                .text_ellipsis()
                .pr_4()
                .child(workspace.root_path.clone()),
        )
        .child(
            h_flex()
                .items_center()
                .justify_between()
                .gap_2()
                .flex_wrap()
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(format!(
                            "{} {}",
                            workspace.session_count,
                            tr(lang, "overviewWorkspaceSessions")
                        )),
                )
                .child(
                    h_flex()
                        .items_center()
                        .gap_2()
                        .child(
                            action_button(theme, tr(lang, "menuTasks"), false)
                                .id(SharedString::from(format!(
                                    "card-tasks-{}",
                                    workspace.workspace_id
                                )))
                                .click(theme, move |_, window, app| {
                                    app.stop_propagation();
                                    let workspace_id = console_id.clone();
                                    let _ = console_target.update(app, |this, cx| {
                                        this.open_workspace(workspace_id.clone(), window, cx);
                                        cx.notify();
                                    });
                                }),
                        )
                        .child(
                            action_button(theme, tr(lang, "workspaceOpenCodeMode"), false)
                                .id(SharedString::from(format!(
                                    "card-code-{}",
                                    workspace.workspace_id
                                )))
                                .click(theme, move |_, window, app| {
                                    app.stop_propagation();
                                    let workspace_id = code_id.clone();
                                    let _ = code_target.update(app, |this, cx| {
                                        this.open_code_mode(&workspace_id, window, cx);
                                        cx.notify();
                                    });
                                }),
                        ),
                ),
        )
}

/// 源 `OverviewPage.jsx` 的会话卡片标题：`name || query_preview || 未分组`。
pub(crate) fn session_card_title(
    session: &Session,
    previews: Option<&Previews>,
    lang: Lang,
) -> String {
    if !session.name.is_empty() {
        return session.name.clone();
    }
    let query = previews.map(Previews::query).unwrap_or_default();
    if !query.is_empty() {
        return query;
    }
    tr(lang, "overviewGlobalTasksUngrouped").to_string()
}

/// 源 `OverviewPage.jsx` 的会话卡片摘要行：`query_preview || result_preview ||
/// 暂无任务摘要`。
pub(crate) fn session_card_preview(previews: Option<&Previews>, lang: Lang) -> String {
    let query = previews.map(Previews::query).unwrap_or_default();
    if !query.is_empty() {
        return shorten(&query, 90);
    }
    let result = previews.map(|p| p.results.join(" ")).unwrap_or_default();
    if !result.is_empty() {
        return shorten(&result, 90);
    }
    tr(lang, "overviewGlobalTasksNoPreview").to_string()
}

/// 概览页的全局会话卡片：整张卡可点（调用方挂点击进任务台并选中会话，源
/// `openGlobalSession`），页脚是任务数与「打开该会话」（ADR-341）。
pub(crate) fn session_card(
    theme: &Theme,
    session: &Session,
    previews: Option<&Previews>,
    lang: Lang,
) -> Div {
    let title = session_card_title(session, previews, lang);
    let line = session_card_preview(previews, lang);
    v_flex()
        .w(px(300.))
        .gap_1()
        .p_3()
        .rounded_lg()
        .border_1()
        .border_color(theme.border)
        .child(
            div()
                .text_sm()
                .whitespace_nowrap()
                .text_ellipsis()
                .pr_4()
                .child(title),
        )
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .whitespace_nowrap()
                .text_ellipsis()
                .pr_4()
                .child(line),
        )
        .child(
            h_flex()
                .items_center()
                .justify_between()
                .gap_2()
                .flex_wrap()
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(format!(
                            "{} {}",
                            session.task_count,
                            tr(lang, "overviewGlobalTasksCount")
                        )),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(tr(lang, "overviewGlobalTasksOpenSession")),
                ),
        )
}
