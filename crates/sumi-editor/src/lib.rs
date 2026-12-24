//! Sumi editing surfaces on GPUI: Live Preview and Source Code Mode
//! (`docs/architecture.md#editing-surfaces`).
//!
//! The editor never reads or writes files and never touches settings
//! storage: it receives a document session, effective settings and a theme
//! snapshot, routes input to `sumi-document` commands and presents the result.
//! Derived content (math, diagrams, code highlighting, the HTML safe subset,
//! images) is produced by `sumi-render` off the editing thread and drawn here
//! (`docs/architecture.md#rendering-pipeline`).

mod completion;
mod derived;
pub mod display;
mod editor;
mod html_inline;
pub mod model;
mod preview;
pub mod projection;
pub mod render;
pub mod search;
pub mod spell;
mod tools;

pub use derived::{DerivedStats, RenderSettings, sniff_image};
pub use editor::{
    Backspace, CONTEXT, CloseCompletion, Copy, Cut, Delete, DerivedInfo, DerivedKind, DocumentHost,
    Editor, EditorEvent, EditorStyle, Indent, Mode, MoveDocEnd, MoveDocStart, MoveDown, MoveLeft,
    MoveLineEnd, MoveLineStart, MoveRight, MoveUp, MoveWordLeft, MoveWordRight, Newline, Outdent,
    Paste, PrimaryNewline, Redo, SPELL_DELAY, SelectAll, SelectDocEnd, SelectDocStart, SelectDown,
    SelectLeft, SelectLineEnd, SelectLineStart, SelectRight, SelectUp, SelectWordLeft,
    SelectWordRight, SoftNewline, SourceMenu, SpellTarget, Undo, bindings,
};
pub use preview::EditorLabels;
pub use spell::{SpellConfig, SpellMark};
pub use tools::{ImageContent, SOURCE_CONTEXT};

/// Stable element identity of the root block at `ix`: its first leaf's node
/// identity, so unchanged blocks keep their view state across edits.
pub(crate) fn model_block_id(model: &model::ViewModel, ix: usize) -> gpui_kit::ElementId {
    let key = model
        .blocks
        .get(ix)
        .and_then(model::first_key)
        .unwrap_or(ix as u64);
    gpui_kit::ElementId::NamedInteger("sumi-block".into(), key)
}
