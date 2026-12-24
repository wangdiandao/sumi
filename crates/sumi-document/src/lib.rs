//! Document sessions for Sumi.
//!
//! A [`Document`] owns the authoritative LF-normalized Markdown text and its
//! revision, the derived [`sumi_syntax::SyntaxTree`], selection, undo history
//! and dirty state. Every text change is a transaction committed through
//! [`Document::apply`]; editing commands in [`commands`] are the single
//! business entry for Enter, Backspace, Tab, formatting, block and table
//! operations. Everything here is headless and deterministic: time is passed
//! in by the caller (a controlled clock in tests).

pub mod commands;
mod context;
mod document;
pub mod find;
mod history;
mod model;
pub mod outline;
pub mod prose;
mod settings;

pub use commands::{
    BlockCommand, CodeSource, Command, InlineFormat, Outcome, TableCommand, code_source_at, execute,
};
pub use context::{CaretContext, caret_context, plain_text};
pub use document::{
    CommitEvent, Document, Fingerprint, SaveSnapshot, TransactionError, minimal_diff,
};
pub use history::{
    HISTORY_BYTES, HISTORY_MAX_WEIGHT, History, MERGE_GROUP_MAX_MS, MERGE_INTERVAL_MS,
};
pub use model::{
    Affinity, Diagnostic, DocumentId, EditRequest, MergeKey, MergeKind, Origin, Selection,
    Severity, Surface, TextEdit, Transaction, map_offset,
};
pub use settings::{EditSettings, HeadingStyle, OrderedNumbering};
