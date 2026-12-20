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
