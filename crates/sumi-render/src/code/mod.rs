//! Code-block languages and highlighting
//! (`docs/design/editing.md#languages-aliases`).

mod highlight;
mod indent;
mod registry;

pub use highlight::{
    HighlightOutcome, HighlightSpan, has_grammar, highlight, highlight_cancellable,
};
pub use indent::auto_indent;
pub use registry::{
    DiagramKind, FenceKind, FenceOptions, LANGUAGES, Language, classify_fence, find_language,
    info_language, selectable_names,
};
