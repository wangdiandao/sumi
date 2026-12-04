//! Sumi editing surfaces on GPUI: Live Preview and Source Code Mode
//! (`docs/architecture.md#editing-surfaces`).
//!
//! The editor never reads or writes files and never touches settings
//! storage: it receives a document session, effective settings and a theme
//! snapshot, routes input to `sumi-document` commands and presents the result.

mod editor;
pub mod model;
pub mod projection;
pub mod render;
pub mod search;

pub use editor::{
    Backspace, CONTEXT, Copy, Cut, Delete, DocumentHost, Editor, EditorEvent, EditorStyle, Indent,
    Mode, MoveDocEnd, MoveDocStart, MoveDown, MoveLeft, MoveLineEnd, MoveLineStart, MoveRight,
    MoveUp, MoveWordLeft, MoveWordRight, Newline, Outdent, Paste, PrimaryNewline, Redo, SelectAll,
    SelectDocEnd, SelectDocStart, SelectDown, SelectLeft, SelectLineEnd, SelectLineStart,
    SelectRight, SelectUp, SelectWordLeft, SelectWordRight, SoftNewline, Undo, bindings,
};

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
