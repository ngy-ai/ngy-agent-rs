//! The whitelist's search, tool filter and paging: the read model behind the
//! one panel that pages.
//!
//! `permission_view` is a pure function of (rules, keyword, tool, page), which
//! is what lets the fixture compare it to the component's own `slice` instead
//! of to a re-description of it (ADR-044).

use crate::*;

/// `PermissionRulesManager.jsx` is the only admin panel in the source that pages. The
/// constant is written there and nowhere else, so it is written once here.
pub(crate) const PERMISSION_PAGE_SIZE: usize = 10;

/// The whitelist filter reads two columns: `matchesKeyword(search, rule.tool,
/// rule.target)`. The target is the exact command or path, which is why a needle like
/// `test.py` is a useful thing to type.
pub(crate) fn permission_matches(keyword: &str, rule: &PermissionRule) -> bool {
    keyword_matches(keyword, &[&rule.tool, &rule.target])
}

/// The collapsed label of the source `<select>`: `全部命令 (n)` for the empty
/// option, or `tool (n)` for the selected tool. The counts always come from the
/// whole list, never from the rows the keyword left behind.
///
/// A filter naming a tool that no longer exists is normally pruned by
/// [`prune_permission_tool`]; the fallback keeps a hand-set value readable instead
/// of turning it into an empty dropdown label.
pub(crate) fn permission_filter_label(
    lang: Lang,
    selected: Option<&str>,
    options: &[(&str, usize)],
    total: usize,
) -> String {
    match selected {
        None => format!("{} ({total})", tr(lang, "permissionRulesFilterAll")),
        Some(tool) => options
            .iter()
            .find(|(name, _)| *name == tool)
            .map(|(name, count)| format!("{name} ({count})"))
            .unwrap_or_else(|| tool.to_string()),
    }
}

/// The filter after a reload: dropped when no rule names that tool any more.
///
/// This is the one place the port deliberately answers differently from the source.
/// The `.jsx` keeps `toolFilter` when a refresh removes the last rule of that tool, and
/// a `<select>` whose value has no option *displays the first option* — so the control
/// says "all" while the list still filters by a tool that no longer exists. Keeping the
/// filter would repeat that lie; the filter itself is untouched, only the control
/// stops pointing at nothing.
pub(crate) fn prune_permission_tool(
    tool: Option<&String>,
    rules: &[PermissionRule],
) -> Option<String> {
    let name = tool?;
    rules
        .iter()
        .any(|rule| rule.tool == *name)
        .then(|| name.clone())
}

/// 确认层里点名用户点的那一行：`工具 · 目标的第一行`（ADR-077）。
///
/// 目标可以是一段代码，整段塞进问句会把 480 宽的卡片撑成一面墙；而截断会让人认不出
/// 是哪一条，所以两个方向都收着写：只取第一行，超过 60 个字符加省略号，多行的目标
/// 也加一个省略号——「这里还有下文」比「这一行就是全部」重要。
pub(crate) fn permission_rule_label(tool: &str, target: &str) -> String {
    const HEAD: usize = 60;
    let first = target.lines().next().unwrap_or("");
    if first.is_empty() {
        return tool.to_string();
    }
    let mut chars = first.chars();
    let head: String = chars.by_ref().take(HEAD).collect();
    let cut = chars.next().is_some() || target.lines().count() > 1;
    if cut {
        format!("{tool} · {head}…")
    } else {
        format!("{tool} · {head}")
    }
}

/// One render of the whitelist: the counts the tool filter offers, the rows that
/// survived the needle and the tool, and the page inside those rows.
///
/// `page` is 1-based and out of `Math.min(page, totalPages)`: the source keeps the raw
/// number in state and clamps only for display, so a list that shrank (a removal, a
/// refresh) leaves a page number past the end and the *view* is what moves back.
pub(crate) struct PermissionView<'a> {
    /// `(tool, count)` over **every** rule, sorted by name. The dropdown is built from
    /// the list rather than from the filtered rows, which is why a tool keeps its entry
    /// after a needle hides all of its rules.
    pub(crate) options: Vec<(&'a str, usize)>,
    pub(crate) matched: usize,
    pub(crate) total: usize,
    pub(crate) total_pages: usize,
    pub(crate) page: usize,
    pub(crate) rows: Vec<&'a PermissionRule>,
}

pub(crate) fn permission_view<'a>(
    rules: &'a [PermissionRule],
    keyword: &str,
    tool: Option<&str>,
    page: usize,
) -> PermissionView<'a> {
    let mut options: Vec<(&str, usize)> = Vec::new();
    for rule in rules {
        match options.iter_mut().find(|(name, _)| *name == rule.tool) {
            Some((_, count)) => *count += 1,
            None => options.push((rule.tool.as_str(), 1)),
        }
    }
    // `localeCompare`, not `<` — and on this alphabet they agree: a tool name is
    // lower-case ASCII and underscores, where ICU's default collation and byte order
    // give the same answer. `tool_options` in the fixture is what holds that; a tool
    // named `Bash` would sort before `bash` there and after it here.
    options.sort_by(|left, right| left.0.cmp(right.0));

    let filtered: Vec<&PermissionRule> = rules
        .iter()
        .filter(|rule| match tool {
            Some(name) => rule.tool == name,
            None => true,
        })
        .filter(|rule| permission_matches(keyword, rule))
        .collect();

    let total_pages = filtered.len().div_ceil(PERMISSION_PAGE_SIZE).max(1);
    // The source's `Math.min`. The low end cannot happen through the control (上一页
    // is disabled on page one and both filters reset to page one), and the port clamps
    // it back rather than reproducing `slice(-10, 0)` — an empty page 0 that no click
    // can reach.
    let page = page.clamp(1, total_pages);
    let start = (page - 1) * PERMISSION_PAGE_SIZE;
    let rows = filtered
        .iter()
        .skip(start)
        .take(PERMISSION_PAGE_SIZE)
        .copied()
        .collect();

    PermissionView {
        options,
        matched: filtered.len(),
        total: rules.len(),
        total_pages,
        page,
        rows,
    }
}
