//! Code-block languages and highlighting
//! (`docs/design/editing.md#languages-aliases`).

mod highlight;
mod registry;

pub use highlight::{
    HighlightOutcome, HighlightSpan, has_grammar, highlight, highlight_cancellable,
};
pub use registry::{
    DiagramKind, FenceKind, FenceOptions, LANGUAGES, Language, classify_fence, find_language,
    info_language, selectable_names,
};
