//! The pieces every page draws with: the click affordance, the table frame,
//! the small cells and labels, the pills and the search bar.
//!
//! Nothing here knows about a page. If a helper starts needing `&Shell` it
//! belongs on a page instead — the split exists to keep that boundary
//! visible rather than to file the code by theme.

pub(crate) mod cards;
pub(crate) mod markdown;
pub(crate) mod pager;
pub(crate) mod permissions;
pub(crate) mod select;
pub(crate) mod tables;
pub(crate) mod tool_test;
pub(crate) mod tools;

pub(crate) use cards::*;
pub(crate) use markdown::*;
pub(crate) use pager::*;
pub(crate) use permissions::*;
pub(crate) use select::*;
pub(crate) use tables::*;
pub(crate) use tool_test::*;
pub(crate) use tools::*;

use crate::*;
use chrono::Datelike as _;

/// 可点元素的三种状态，只在一个地方装配（ADR-050）。
///
/// 2026-12-13 的窗口走查里，卡片、表格行、操作按钮、chip 全都没有悬停反馈：鼠标
/// 移上去窗口毫无变化，只有指针形状是线索，而这些元素里有一半连 `cursor_pointer`
/// 都没写。逐个调用点补三行，迟早有一处漏——漏掉的那处不会编译错，也不会测试红，
/// 只会在一周后又变成一条「这里点得动吗」的疑问。
///
/// 所以把三件事收进一个方法：手型（`cursor_pointer`）、悬停底色（`accent`，亮色下
/// `#f5f5f5`——shadcn 里就是「悬停」这个角色）、按下底色（`secondary_active`，
/// `#d4d4d4`，与应用里按下的 secondary 按钮同色）。四种状态都量过：静止 `#ffffff`、
/// 悬停 `#f5f5f5`、展开的详情块 `#e5e5e5`、按下 `#d4d4d4`，互不相等。`click` 是可点
/// 元素唯一该用的装配点，调用点只写一次，不需要再手写 `on_click`。
///
/// 只实现在 `Stateful<Div>`（即 `.id()` 之后的 `div()`）上：悬停与按下态都由元素
/// 自己的交互状态驱动，没有 id 的元素拿不到按下态，与其给一个只有一半效果的方法，
/// 不如让类型系统要求先给一个 id。
///
/// 不改变字色的原因：`text_color` 由各元素自己决定（状态徽标、危险按钮、只读灰
/// 各有各的），悬停时统一改字色会把「这个按钮是危险的」这类信息盖掉。
pub(crate) trait ClickTo {
    /// 手型 + 悬停 + 按下 + 点击，一次装好。
    fn click(
        self,
        theme: &Theme,
        listener: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self;

    /// 悬停底色不是 `accent` 的可点元素：选中页签要保住自己的底色、页签栏
    /// 底色又和 `accent` 同值（ADR-140）。手型、按下与点击仍与 `click` 同一处装配。
    fn click_with(
        self,
        theme: &Theme,
        hover: gpui_kit::Hsla,
        listener: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self;
}

impl ClickTo for Stateful<Div> {
    fn click(
        self,
        theme: &Theme,
        listener: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.click_with(theme, theme.accent, listener)
    }

    fn click_with(
        self,
        theme: &Theme,
        hover: gpui_kit::Hsla,
        listener: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.cursor_pointer()
            .hover(move |style| style.bg(hover))
            .active(|style| style.bg(theme.secondary_active))
            .on_click(listener)
    }
}

/// The rounded border around a table. Split out so a page can put clickable rows
/// between the same header and frame (`Page::Workspaces`).
pub(crate) fn table_frame(theme: &Theme) -> Div {
    v_flex()
        .flex_shrink_0()
        .rounded_lg()
        .border_1()
        .border_color(theme.border)
}

/// Clearing the turn selection also drops the log it loaded: a stale transcript
/// under a different conversation reads as if it belonged to that one.
pub(crate) fn clear_task_selection(shell: &mut Shell) {
    shell.selected_task = None;
    shell.events.clear();
    shell.task_pane.clear();
    shell.events_scroll = ScrollHandle::default();
    shell.task_panel_scroll = ScrollHandle::default();
    shell.open_event = None;
    shell.event_data = None;
    shell.event_json = None;
    shell.event_raw_editor = None;
    shell.event_tab = EventTab::default();
    shell.event_fullscreen = false;
}

pub(crate) fn session_title(session: &Session, lang: Lang) -> String {
    if session.name.is_empty() {
        tr(lang, "sessionUntitled").to_string()
    } else {
        session.name.clone()
    }
}

/// One clickable list row; `selected` is where the eye should land.
///
/// 高度按单行内容收紧（`px_2().py_1()`，ADR-122）：任务台的每个任务项都是这一行，
/// 上下各 4 的留白已经能让相邻卡片分开，再厚就只是占地方。
pub(crate) fn row(theme: &Theme, selected: bool) -> Div {
    v_flex()
        .gap_1()
        .px_2()
        .py_1()
        .rounded_md()
        .border_1()
        .border_color(if selected {
            theme.primary
        } else {
            theme.border
        })
        .cursor_pointer()
}

/// One clickable list row with no frame at all (ADR-089/090): a border on every
/// row turns a dense list into a grid of empty cells, and a border on the
/// selected one only is just as loud. Rows that need to mark the current item
/// change the text instead (weight), which is what `row()`'s frame would say.
///
/// 高度也压到 `py_1`：一行会话在 240 px 的窄栏里是等高的一列文字，不需要
/// `p_2` 那种表格式留白；`rounded_md` 留给悬停 / 按下时那层底色。
pub(crate) fn bare_row() -> Div {
    v_flex().px_2().py_1().rounded_md().cursor_pointer()
}

pub(crate) fn pane_title(theme: &Theme, title: &'static str, count: usize) -> impl IntoElement {
    h_flex()
        .items_center()
        .justify_between()
        .pb_1()
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(title),
        )
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(count.to_string()),
        )
}

/// The clock half of a stored ISO timestamp (`2026-12-10T08:21:54.841204+00:00`).
pub(crate) fn clock_of(timestamp: &str) -> String {
    let time = timestamp.get(11..19).unwrap_or(timestamp);
    time.to_string()
}

pub(crate) fn stat_card(theme: &Theme, label: &'static str, value: usize) -> impl IntoElement {
    v_flex()
        .w(px(150.))
        .gap_1()
        .px_4()
        .py_3()
        .rounded_lg()
        .border_1()
        .border_color(theme.border)
        .child(div().text_2xl().child(value.to_string()))
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(label),
        )
}

/// The "运行环境" row: the three facts the web admin puts under the tiles —
/// health, workspace count, MCP server count.
pub(crate) fn system_panel(theme: &Theme, data: &OverviewData, lang: Lang) -> impl IntoElement {
    h_flex()
        .gap_6()
        .px_4()
        .py_3()
        .rounded_lg()
        .border_1()
        .border_color(theme.border)
        .child(health_fact(theme, data.health, lang))
        .child(fact(
            theme,
            tr(lang, "overviewSystemWorkspaces"),
            data.workspaces.len().to_string(),
        ))
        .child(fact(
            theme,
            tr(lang, "overviewSystemMcp"),
            data.mcp_servers.len().to_string(),
        ))
}

pub(crate) fn health_fact(theme: &Theme, health: Health, lang: Lang) -> impl IntoElement {
    let color = match health {
        Health::Ok => theme.success,
        Health::Unavailable => theme.danger,
    };
    v_flex()
        .gap_1()
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(tr(lang, "overviewSystemHealth")),
        )
        .child(div().text_sm().text_color(color).child(health.label(lang)))
}

pub(crate) fn fact(theme: &Theme, label: &'static str, value: String) -> impl IntoElement {
    v_flex()
        .gap_1()
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(label),
        )
        .child(div().text_sm().child(value))
}

/// A button-shaped div.
///
/// The window already speaks in `status_badge` / `empty_note`; this is the
/// clickable member of that vocabulary. `danger` is for the one action that cannot
/// be undone.
pub(crate) fn action_button(theme: &Theme, label: &str, danger: bool) -> Div {
    let color = if danger { theme.red } else { theme.foreground };
    div()
        // A button sits in rows next to text that grows with the language; the
        // default `flex_shrink` would rather squeeze the label than the sentence.
        .flex_shrink_0()
        .px_3()
        .py_1()
        .rounded_md()
        .border_1()
        .border_color(if danger { theme.danger } else { theme.border })
        .text_xs()
        .text_color(color)
        .cursor_pointer()
        .child(label.to_string())
}

/// The one line that says what the launch-time backup did.
///
/// Success names the copy so it can be found later; failure is red, because a
/// safety net that did not deploy must not look like one that did (ADR-069).
pub(crate) fn write_bar(
    theme: &Theme,
    backup: Option<&str>,
    error: Option<&str>,
    lang: Lang,
) -> impl IntoElement {
    let (text, color) = match (error, backup) {
        (Some(error), _) => (error.to_string(), theme.red),
        (None, Some(path)) => (trf(lang, "guiWriteModeBackup", &[path]), theme.success),
        (None, None) => (
            tr(lang, "guiWriteMode").to_string(),
            theme.muted_foreground,
        ),
    };
    h_flex()
        .items_center()
        .gap_2()
        .px_3()
        .py_2()
        .rounded_md()
        .border_1()
        .border_color(theme.border)
        .bg(theme.muted)
        .child(div().text_xs().text_color(color).child(text))
}

pub(crate) fn section_title(theme: &Theme, title: &str, hint: &str) -> Div {
    v_flex()
        .gap_1()
        .pt_2()
        // The hint is the one string here that grows with the language, and on the
        // schedules page this block shares its row with the "new schedule" button.
        // Without `min_w_0` the block's minimum is the hint's whole unwrapped line,
        // so a long translation pushed that button past the right edge of the window
        // and it simply vanished (2026-12-14, Russian). A wrapping hint costs one
        // extra line; a missing button costs the feature.
        .min_w_0()
        .child(div().text_base().child(title.to_string()))
        .child(
            div()
                .text_xs()
                .min_w_0()
                .text_color(theme.muted_foreground)
                .child(hint.to_string()),
        )
}

/// `SharedString` rather than `&'static str`: the memories search needs to name the
/// needle it found nothing for, and that sentence is built at paint time.
pub(crate) fn empty_note(theme: &Theme, text: impl Into<SharedString>) -> impl IntoElement {
    let text: SharedString = text.into();
    div()
        .p_4()
        .rounded_lg()
        .border_1()
        .border_color(theme.border)
        .text_sm()
        .text_color(theme.muted_foreground)
        .child(text)
}

/// One `ManagerSearch`, the shape the providers / models / MCP pages share: the box,
/// and `匹配 m/n` beside it.
///
/// The clear button is the input's own `cleanable`, because the text belongs to the
/// `InputState` — a second button writing `""` into it would be a second owner. Both
/// numbers for the same reason the source prints `matched/total`: a lone "3" cannot
/// say whether 3 is all of them.
pub(crate) fn manager_search_bar(
    theme: &Theme,
    input: &Entity<InputState>,
    matched: usize,
    total: usize,
    lang: Lang,
) -> AnyElement {
    h_flex()
        .items_center()
        .gap_3()
        .child(div().w(px(320.)).child(Input::new(input).cleanable(true)))
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(format!(
                    "{} {matched}/{total}",
                    tr(lang, "managerSearchResult")
                )),
        )
        .into_any_element()
}

/// The first `limit` characters, with an ellipsis when there is more. Counts code
/// points so a Chinese preview is not cut mid-character.
pub(crate) fn shorten(text: &str, limit: usize) -> String {
    let mut out: String = text.chars().take(limit).collect();
    if text.chars().count() > limit {
        out.push('…');
    }
    out
}

/// The date half of a stored `datetime.now(UTC).isoformat()` string.
pub(crate) fn date_of(timestamp: &str) -> String {
    timestamp.chars().take(10).collect()
}

/// 会话列表里的日期：当年只显示「月-日」，跨年保留完整「年-月-日」。
pub(crate) fn date_of_current_year(timestamp: &str) -> String {
    date_of_in_year(timestamp, Local::now().year())
}

/// [`date_of_current_year`] 的纯函数形式，测试可以直接钉住「当年」。
pub(crate) fn date_of_in_year(timestamp: &str, current_year: i32) -> String {
    let date = date_of(timestamp);
    let mut chars = date.chars();
    let year: String = chars.by_ref().take(4).collect();
    let separator = chars.next();
    if date.chars().count() >= 10
        && separator == Some('-')
        && year.parse::<i32>().ok() == Some(current_year)
    {
        chars.collect()
    } else {
        date
    }
}

/// `datetime.now(UTC).isoformat()` with the `T` and offset taken off: the column is
/// a timestamp, not a machine field. Anything shorter than a timestamp is returned
/// as it came.
pub(crate) fn stamp_of(timestamp: &str) -> String {
    if timestamp.len() < 19 {
        return dash_if_empty(timestamp);
    }
    // Code points, not bytes: the value is an ISO timestamp today, but a sliced
    // string panics on a boundary, and this is a display helper.
    let head: String = timestamp.chars().take(19).collect();
    head.replace('T', " ")
}

pub(crate) fn join_or_dash(items: &[String]) -> String {
    if items.is_empty() {
        "-".to_string()
    } else {
        items.join(", ")
    }
}

pub(crate) fn count_or_dash(count: usize) -> String {
    if count == 0 {
        "-".to_string()
    } else {
        count.to_string()
    }
}

/// A UUID is 36 characters; the first eight identify it in the console and fit a
/// button. Code points rather than `&id[..8]`, because a hand-edited row can hold
/// anything and a byte slice would panic on a boundary.
pub(crate) fn short_id(id: &str) -> String {
    let head: String = id.chars().take(8).collect();
    if id.chars().count() > 8 {
        format!("{head}…")
    } else {
        head
    }
}

pub(crate) fn dash_if_empty(text: &str) -> String {
    if text.is_empty() {
        "-".to_string()
    } else {
        text.to_string()
    }
}

pub(crate) fn yes_no(flag: bool, lang: Lang) -> String {
    tr(lang, if flag { "yes" } else { "no" }).to_string()
}

/// `formatTokenCount` from `components/admin/shared.jsx`: whole thousands or
/// whole 1024s become `K`, anything else stays a raw number. A non-positive value
/// prints nothing there, and the surrounding cell supplies the "-".
pub(crate) fn token_count(value: i64) -> String {
    if value <= 0 {
        return "-".to_string();
    }
    if value % 1024 == 0 {
        format!("{}K", value / 1024)
    } else if value % 1000 == 0 {
        format!("{}K", value / 1000)
    } else {
        value.to_string()
    }
}

/// Read-only monospace box for prompts, result text and fenced Markdown code.
pub(crate) fn code_block(theme: &Theme, text: &str, small: bool) -> Div {
    let mut block = v_flex()
        .w_full()
        .min_w(px(0.))
        .p_2()
        .rounded_md()
        .border_1()
        .border_color(theme.border)
        .bg(theme.muted)
        .font_family(theme.mono_font_family.clone())
        .text_color(theme.foreground);
    for line in text.split('\n') {
        let line = if line.is_empty() { " " } else { line };
        let row = div().min_w(px(0.)).whitespace_normal().child(line.to_string());
        block = block.child(if small { row.text_xs() } else { row.text_sm() });
    }
    block
}
