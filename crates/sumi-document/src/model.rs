//! Core records (`docs/design/document.md#core-records`).

use std::ops::Range;
use sumi_syntax::NodeId;

/// Identity of an open document session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DocumentId(pub u64);

/// Where a transaction came from (`docs/design/document.md#transaction-contract`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Origin {
    /// Ordinary typing.
    Typing,
    /// IME composition commit.
    Composition,
    /// A command (menu, shortcut, toolbar).
    Command,
    /// Paste.
    Paste,
    /// Drag and drop.
    Drop,
    /// Edit made in the full markup text (source) surface.
    MarkupEdit,
    /// Replay of an edit from another window showing the same document.
    WindowSync,
    /// Draft recovery.
    Recovery,
    /// Reload from disk.
    DiskReload,
}

impl Origin {
    /// Whether this origin starts a clean history boundary.
    #[must_use]
    pub fn is_history_boundary(self) -> bool {
        matches!(self, Self::Recovery | Self::DiskReload)
    }
}

/// Replace `range` (half-open, scalar offsets) with `text`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextEdit {
    /// Range in the pre-transaction text.
    pub range: Range<usize>,
    /// Replacement (LF-normalized).
    pub text: String,
}

impl TextEdit {
    /// Creates an edit.
    #[must_use]
    pub fn new(range: Range<usize>, text: impl Into<String>) -> Self {
        Self {
            range,
            text: text.into(),
        }
    }

    /// Insertion at `at`.
    #[must_use]
    pub fn insert(at: usize, text: impl Into<String>) -> Self {
        Self::new(at..at, text)
    }

    /// Deletion of `range`.
    #[must_use]
    pub fn delete(range: Range<usize>) -> Self {
        Self::new(range, String::new())
    }
}

/// Which side of a hidden delimiter an offset sticks to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Affinity {
    /// Toward the content (default, `docs/design/document.md#markup-text-visual-text-mapping`).
    #[default]
    Content,
    /// Before the position.
    Before,
    /// After the position.
    After,
}

/// Input surface owning a selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Surface {
    /// Live preview.
    #[default]
    LivePreview,
    /// Full markup text (source code mode).
    Markup,
    /// Dedicated code/math/HTML surface of a block.
    Block(NodeId),
}

/// Logical selection (`docs/design/editing.md#logical-selection`).
///
/// `anchor`/`focus` are scalar offsets in the markup text. A whole-block
/// selection is its own type (`block`), never disguised as an empty range.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Selection {
    /// Fixed end.
    pub anchor: usize,
    /// Moving end (caret).
    pub focus: usize,
    /// Owning surface.
    pub surface: Surface,
    /// Affinity at hidden delimiters.
    pub affinity: Affinity,
    /// Whole-block selection of this node.
    pub block: Option<NodeId>,
}

impl Selection {
    /// Caret at `pos`.
    #[must_use]
    pub fn caret(pos: usize) -> Self {
        Self::range(pos, pos)
    }

    /// Range from `anchor` to `focus`.
    #[must_use]
    pub fn range(anchor: usize, focus: usize) -> Self {
        Self {
            anchor,
            focus,
            ..Self::default()
        }
    }

    /// Selection of a whole block.
    #[must_use]
    pub fn whole_block(node: NodeId, range: Range<usize>) -> Self {
        Self {
            anchor: range.start,
            focus: range.end,
            block: Some(node),
            ..Self::default()
        }
    }

    /// Ordered start.
    #[must_use]
    pub fn start(&self) -> usize {
        self.anchor.min(self.focus)
    }

    /// Ordered end.
    #[must_use]
    pub fn end(&self) -> usize {
        self.anchor.max(self.focus)
    }

    /// Ordered range.
    #[must_use]
    pub fn ordered(&self) -> Range<usize> {
        self.start()..self.end()
    }

    /// No extent and no block selection.
    #[must_use]
    pub fn is_caret(&self) -> bool {
        self.anchor == self.focus && self.block.is_none()
    }

    /// Focus precedes anchor.
    #[must_use]
    pub fn is_backward(&self) -> bool {
        self.focus < self.anchor
    }

    /// Returns the selection with offsets clamped to `len`.
    #[must_use]
    pub fn clamped(mut self, len: usize) -> Self {
        self.anchor = self.anchor.min(len);
        self.focus = self.focus.min(len);
        self
    }

    /// Maps the selection through edits (pre-edit coordinates, non-overlapping).
    #[must_use]
    pub fn mapped(mut self, edits: &[TextEdit]) -> Self {
        self.anchor = map_offset(self.anchor, edits, false);
        self.focus = map_offset(self.focus, edits, true);
        self.block = None;
        self
    }
}

/// Maps an offset through non-overlapping edits given in pre-edit coordinates.
/// Offsets inside a replaced range move to its end when `stick_end`.
#[must_use]
pub fn map_offset(pos: usize, edits: &[TextEdit], stick_end: bool) -> usize {
    let mut delta: isize = 0;
    for e in edits {
        let ins = e.text.chars().count() as isize;
        let del = e.range.len() as isize;
        if e.range.end < pos || (e.range.end == pos && !e.range.is_empty()) {
            delta += ins - del;
        } else if e.range.start < pos || (e.range.start == pos && e.range.is_empty() && stick_end) {
            // Inside (or at an insertion point): move past the inserted text.
            return (e.range.start as isize + delta + ins).max(0) as usize;
        } else if e.range.start == pos && !e.range.is_empty() {
            return (pos as isize + delta).max(0) as usize;
        }
    }
    (pos as isize + delta).max(0) as usize
}

/// Keys that allow consecutive typing transactions to merge into one undo group.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MergeKey {
    /// Leaf block being edited.
    pub leaf: NodeId,
    /// Insert vs delete.
    pub kind: MergeKind,
}

/// Kind of a mergeable edit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MergeKind {
    /// Character insertion.
    Insert,
    /// Character deletion.
    Delete,
}

/// A committed transaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transaction {
    /// Unique ID within the session.
    pub id: u64,
    /// Document.
    pub document: DocumentId,
    /// Session epoch.
    pub epoch: u64,
    /// Revision the edits were computed against.
    pub base_revision: u64,
    /// Origin.
    pub origin: Origin,
    /// Ordered, non-overlapping edits in pre-transaction coordinates.
    pub edits: Vec<TextEdit>,
    /// Inverse edits in post-transaction coordinates.
    pub inverse: Vec<TextEdit>,
    /// Selection before.
    pub selection_before: Selection,
    /// Selection after.
    pub selection_after: Selection,
    /// Controlled-clock timestamp (ms).
    pub time_ms: u64,
    /// Merge key for typing groups.
    pub merge: Option<MergeKey>,
}

impl Transaction {
    /// Approximate memory cost in bytes.
    #[must_use]
    pub fn byte_cost(&self) -> usize {
        self.edits
            .iter()
            .chain(&self.inverse)
            .map(|e| e.text.len() + 32)
            .sum()
    }
}

/// A requested change, validated and committed by [`crate::Document::apply`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditRequest {
    /// Revision the request was computed against.
    pub base_revision: u64,
    /// Edits in that revision's coordinates (any order, non-overlapping).
    pub edits: Vec<TextEdit>,
    /// Selection after the change (post-edit coordinates).
    pub selection_after: Selection,
    /// Origin.
    pub origin: Origin,
    /// Typing merge key.
    pub merge: Option<MergeKey>,
    /// Whole-document replacement (weight 8 in the history budget).
    pub replaces_document: bool,
}

/// Diagnostic attached to a range (`Diagnostic` record).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    /// Stable code.
    pub code: &'static str,
    /// Severity.
    pub severity: Severity,
    /// Range.
    pub range: Range<usize>,
    /// Localizable message key.
    pub message_key: &'static str,
    /// Details (never executable).
    pub details: String,
}

/// Diagnostic severity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Severity {
    /// Informational.
    Info,
    /// Warning.
    Warning,
    /// Error.
    Error,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mapping_offsets() {
        let edits = [TextEdit::new(1..3, "X")];
        assert_eq!(map_offset(0, &edits, true), 0);
        assert_eq!(map_offset(1, &edits, false), 1);
        assert_eq!(map_offset(2, &edits, true), 2);
        assert_eq!(map_offset(3, &edits, true), 2);
        assert_eq!(map_offset(4, &edits, true), 3);
        let ins = [TextEdit::insert(1, "ab")];
        assert_eq!(map_offset(1, &ins, true), 3);
        assert_eq!(map_offset(1, &ins, false), 1);
    }
}
