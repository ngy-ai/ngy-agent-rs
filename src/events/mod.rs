//! The friendly task-log view: `friendlyEvent.js` ported.
//!
//! The raw payload is written for debugging; this module turns one event into
//! the `{tone, headline, fields, sections}` a non-programmer can read, with the
//! per-locale vocabulary from `dict/` (the source's `events/dictionary/*.js`,
//! converted to JSON verbatim so a wording change stays a one-file edit).
//!
//! The reasoning trace is the friendly view's `thinking` section read on its
//! own (`buildReasoningView`): `None` is what lets the caller hide the tab
//! instead of opening it onto an empty panel.

mod builders;
mod describe;
mod dict;
mod filter;
mod text_transforms;

pub(crate) use builders::{build_friendly_event, build_reasoning_view};
pub(crate) use filter::*;
pub(crate) use text_transforms::*;

/// Whether an event is the agent's `Recalled memories` debug note.
pub(crate) fn is_recalled_memories_event(category: &str, title: &str) -> bool {
    category.eq_ignore_ascii_case("debug") && title.trim().eq_ignore_ascii_case("Recalled memories")
}

/// The memory names carried by a `Recalled memories` payload. `None` means the
/// payload is not a string list (or is empty), so callers keep the generic view.
pub(crate) fn recalled_memory_names(data: &serde_json::Value) -> Option<Vec<String>> {
    let names = data.get("names")?.as_array()?;
    if names.is_empty() {
        return None;
    }
    names
        .iter()
        .map(|item| item.as_str().map(str::to_string))
        .collect()
}

/// The friendly view's field label for a payload key: dictionary first, then the
/// same humanized fallback `describe` uses.
pub(crate) fn field_label(lang: crate::i18n::Lang, key: &str) -> String {
    let dict = dict::dictionary_for(lang);
    if let Some(label) = dict.fields.get(key) {
        return label.clone();
    }
    describe::humanize(key)
}

/// Whether an event is the agent's `Loaded AGENTS.md` debug note.
pub(crate) fn is_loaded_agents_md_event(category: &str, title: &str) -> bool {
    category.eq_ignore_ascii_case("debug") && title.trim().eq_ignore_ascii_case("Loaded AGENTS.md")
}

/// The workspace-relative `AGENTS.md` path recorded by a `Loaded AGENTS.md`
/// payload. `None` when the payload has no non-empty `root`, or `root` is
/// absolute / escapes the workspace, so callers keep the generic view.
pub(crate) fn loaded_agents_md_root(data: &serde_json::Value) -> Option<String> {
    let root = data.get("root")?.as_str()?.trim();
    if root.is_empty() {
        return None;
    }
    let path = std::path::Path::new(root);
    if path.is_absolute()
        || path.components().any(|component| {
            matches!(
                component,
                std::path::Component::ParentDir
                    | std::path::Component::RootDir
                    | std::path::Component::Prefix(_)
            )
        })
    {
        return None;
    }
    Some(root.to_string())
}

/// The friendly view's label for the `root` field of a `Loaded AGENTS.md` payload.
pub(crate) fn loaded_agents_md_root_label(lang: crate::i18n::Lang) -> String {
    let dict = dict::dictionary_for(lang);
    dict.fields
        .get("root")
        .cloned()
        .unwrap_or_else(|| "Root".to_string())
}

/// How the headline colors itself: the source's `info/success/danger/warning`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tone {
    Info,
    Success,
    Danger,
    Warning,
}

/// One row of the summary table.
#[derive(Debug, Clone)]
pub(crate) struct Field {
    pub(crate) label: String,
    pub(crate) value: String,
    pub(crate) mono: bool,
}

/// One block under the summary table.
#[derive(Debug, Clone)]
pub(crate) struct Section {
    pub(crate) kind: SectionKind,
    pub(crate) title: String,
    pub(crate) text: String,
    /// Raw-ish content (stdout, JSON dumps) keeps the bordered line-split
    /// block; prose (a query, the model's answer) renders as a paragraph.
    pub(crate) mono: bool,
    /// A right-aligned remark on the section's title line (the trace's line
    /// count is the only user so far).
    pub(crate) meta: String,
    pub(crate) rows: Vec<Field>,
    pub(crate) items: Vec<BlockItem>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SectionKind {
    Text,
    Entries,
    Blocks,
    Thinking,
}

/// One titled sub-block (a message, a tool call, a question).
#[derive(Debug, Clone)]
pub(crate) struct BlockItem {
    pub(crate) title: String,
    pub(crate) meta: String,
    pub(crate) text: String,
}

/// The whole view for one event.
#[derive(Debug, Clone)]
pub(crate) struct FriendlyEvent {
    pub(crate) tone: Tone,
    pub(crate) headline: String,
    pub(crate) fields: Vec<Field>,
    pub(crate) sections: Vec<Section>,
    pub(crate) empty_text: String,
}
