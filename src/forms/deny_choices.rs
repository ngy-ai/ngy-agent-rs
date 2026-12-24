//! The blacklist form's pure choices: which tools and arguments its two pickers
//! offer, and how switching tools prunes the draft.
//!
//! These functions mirror three expressions in `DenyListManager.jsx` and are
//! compared against `dao-rs/fixtures/deny_form.json`. They were split out of
//! `forms/deny.rs` to keep that file under the 700-line limit.

use crate::*;

/// The tool names the blacklist form's exact-match picker offers.
///
/// `DenyListManager.jsx`:
///
/// ```js
/// const toolNames = (tools || []).map((item) => item.name).filter(Boolean)
/// const exactChoices = tool && !toolNames.includes(tool) ? [tool, ...toolNames] : toolNames
/// ```
///
/// A value the registry does not know — typed as a pattern and then switched to exact,
/// or left behind by a hand-edited rule — is kept at the head of the list instead of
/// being dropped, so switching the matcher never silently rewrites what the operator
/// wrote. The list itself is the same in both match kinds; only the control differs
/// (`deny_pick_tool`).
pub(crate) fn deny_tool_choices(tool: &str, names: &[&'static str]) -> Vec<String> {
    let mut choices: Vec<String> = names.iter().map(|name| name.to_string()).collect();
    if !tool.is_empty() && !names.contains(&tool) {
        choices.insert(0, tool.to_string());
    }
    choices
}

/// `pickTool`: the picker replaces the text box only when there is something to pick.
///
/// A regex stays free text — a pattern is not a name, and offering 32 `<option>`s for
/// `^computer_` would be offering the wrong control.
pub(crate) fn deny_pick_tool(tool_match: &str, choices: &[String]) -> bool {
    tool_match == policy_rs::deny::MATCH_FIXED && !choices.is_empty()
}

/// The argument names the form offers for a tool: the schema's `properties` keys.
///
/// `selectedTool` is looked up by name alone (`toolNames.includes(tool)`) with no
/// regard for the match kind, so a regex that happens to spell a registered name —
/// `grep`, which as a pattern matches exactly that one tool — does offer its
/// arguments. An unknown name has no schema, and that empty answer is what turns the
/// field back into a text box.
pub(crate) fn deny_parameter_names(tool: &str) -> &'static [ToolParam] {
    dao_rs::TOOLS
        .iter()
        .find(|spec| spec.name == tool)
        .map_or(&[], |spec| spec.params)
}

/// One argument row's picker: the declared names, with an undeclared value kept at
/// the head so a stale name stays visible instead of blanking mid-edit.
///
/// ```js
/// fieldChoices = parameterNames.length > 0
///   ? (item.field && !parameterNames.includes(item.field) ? [item.field, ...parameterNames] : parameterNames)
///   : []
/// ```
///
/// The empty answer is the third branch above, and it means "no schema, no picker".
pub(crate) fn deny_field_choices(field: &str, declared: &[ToolParam]) -> Vec<String> {
    // The outer branch of that ternary is `parameterNames.length > 0`: a tool without
    // a schema has no picker, and the current value is not offered as one either.
    if declared.is_empty() {
        return Vec::new();
    }
    let mut choices: Vec<String> = declared
        .iter()
        .map(|param| param.name.to_string())
        .collect();
    if !field.is_empty() && !declared.iter().any(|param| param.name == field) {
        choices.insert(0, field.to_string());
    }
    choices
}

/// What `chooseTool` does to the draft's argument rows when a different tool is
/// picked: a name the new tool does not declare is cleared, not removed, so the row
/// stays where the operator put it and the value box keeps its contents.
///
/// A tool that declares nothing leaves every row alone. Clearing them all — the
/// obvious reading of "the new tool has no parameters" — would erase work that
/// switching back does not bring back, which is why the source returns early.
pub(crate) fn deny_prune_fields(fields: &[String], declared: &[ToolParam]) -> Vec<String> {
    if declared.is_empty() {
        return fields.to_vec();
    }
    fields
        .iter()
        .map(|field| {
            if declared.iter().any(|param| param.name == field.as_str()) {
                field.clone()
            } else {
                String::new()
            }
        })
        .collect()
}

/// The source form posts `tool.trim()`; argument values stay as typed (only a blank
/// value is refused). `build_rule` trims the field and the reason itself, so the tool
/// is the one value the form has to normalise before the draft reaches it.
pub(crate) fn deny_tool_text(raw: &str) -> String {
    raw.trim().to_string()
}

/// The source's `disabled={args.length === 1}`: the last argument row cannot be
/// removed, because the form keeps one row as the place to start typing.
pub(crate) fn deny_arg_removable(count: usize) -> bool {
    count > 1
}
