//! Editing commands: single business entry points for every editing action
//! (`docs/design/editing.md#input-routing-block-level-editing-rules`).
//!
//! Each command is a pure function of the document (text, tree, selection,
//! settings) producing a `Plan`; [`execute`] turns plans into one
//! transaction. Views only route keys/pointer events to these commands.

mod blocks;
mod code;
mod format;
mod input;
mod link;
mod table;

pub use blocks::BlockCommand;
pub use code::{CodeSource, code_source_at};
pub use format::InlineFormat;
pub use table::TableCommand;

pub(crate) use link::target_at;

use crate::document::{CommitEvent, Document, minimal_diff};
use crate::model::{EditRequest, MergeKey, MergeKind, Origin, Selection, TextEdit};
use sumi_syntax::{Block, BlockKind, InlineToken, NodeId};
use sumi_text::IndexedText;

/// A command routed from keyboard, menu, toolbar or pointer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Ordinary text input (TYPE).
    InsertText(String),
    /// IME commit: one transaction, one undo unit, no auto-pairing.
    CommitComposition(String),
    /// Paste plain text (literal in code/math/HTML surfaces).
    PasteText(String),
    /// Enter.
    Enter,
    /// Shift+Enter.
    ShiftEnter,
    /// Primary+Enter (table: insert row below; elsewhere: paragraph below).
    PrimaryEnter,
    /// Backspace.
    Backspace,
    /// Delete (forward).
    Delete,
    /// Tab.
    Tab,
    /// Shift+Tab.
    ShiftTab,
    /// Toggle an inline format.
    ToggleFormat(InlineFormat),
    /// Remove inline formats (keeps links and atomic objects).
    ClearFormat,
    /// Insert a link around the selection, or select the target of the link
    /// at the caret.
    Link,
    /// Insert an image with the selection as alternative text, or select the
    /// source of the image at the caret.
    Image,
    /// Replace the leading whitespace of content lines of the code block at
    /// the caret: `(content line, new indentation)`.
    IndentCode(Vec<(usize, String)>),
    /// Block-level command.
    Block(BlockCommand),
    /// Table command.
    Table(TableCommand),
    /// Toggle the task checkbox of the list item containing `offset`.
    ToggleTask(usize),
    /// Select all text.
    SelectAll,
    /// Select the word at the caret.
    SelectWord,
    /// Select the line/sentence (source line) at the caret.
    SelectLine,
    /// Select the block containing the caret.
    SelectBlock,
    /// Select the current style range.
    SelectStyleRange,
    /// Delete the word at the caret.
    DeleteWord,
    /// Delete the line at the caret.
    DeleteLine,
    /// Delete the block at the caret.
    DeleteBlock,
    /// Delete the style range at the caret.
    DeleteStyleRange,
}

impl Command {
    /// Whether the command modifies text (disabled in read-only mode).
    #[must_use]
    pub fn mutates(&self) -> bool {
        !matches!(
            self,
            Self::SelectAll
                | Self::SelectWord
                | Self::SelectLine
                | Self::SelectBlock
                | Self::SelectStyleRange
        )
    }
}

/// Result of executing a command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Text changed.
    Committed(CommitEvent),
    /// Only the selection (or a pending format intent) changed.
    SelectionChanged,
    /// Nothing to do in this context.
    Noop,
    /// Not possible here; show a short localized hint.
    Hint(&'static str),
    /// Rejected because the document is read-only.
    ReadOnly,
}

/// What a command wants to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Plan {
    Edit {
        edits: Vec<TextEdit>,
        selection: Selection,
        merge: Option<MergeKind>,
        origin: Origin,
    },
    Select(Selection),
    Noop,
    Hint(&'static str),
}

impl Plan {
    pub(crate) fn edit(edits: Vec<TextEdit>, selection: Selection) -> Self {
        Self::Edit {
            edits,
            selection,
            merge: None,
            origin: Origin::Command,
        }
    }

    pub(crate) fn caret_edit(edits: Vec<TextEdit>, caret: usize) -> Self {
        Self::edit(edits, Selection::caret(caret))
    }

    fn with_origin(self, o: Origin) -> Self {
        match self {
            Self::Edit {
                edits,
                selection,
                merge,
                ..
            } => Self::Edit {
                edits,
                selection,
                merge,
                origin: o,
            },
            other => other,
        }
    }
}

/// Executes `cmd` against `doc` at controlled time `now_ms`.
pub fn execute(doc: &mut Document, cmd: &Command, now_ms: u64) -> Outcome {
    if doc.is_read_only() && cmd.mutates() {
        return Outcome::ReadOnly;
    }
    let plan = match cmd {
        Command::InsertText(s) => input::insert_text(doc, s, true).with_origin(Origin::Typing),
        Command::CommitComposition(s) => {
            input::insert_text(doc, s, false).with_origin(Origin::Composition)
        }
        Command::PasteText(s) => input::paste_text(doc, s),
        Command::Enter => with_deleted_selection(doc, |d| input::enter(d, false)),
        Command::ShiftEnter => with_deleted_selection(doc, |d| input::enter(d, true)),
        Command::PrimaryEnter => table::primary_enter(doc),
        Command::Backspace => input::backspace(doc),
        Command::Delete => input::delete_forward(doc),
        Command::Tab => input::tab(doc, false),
        Command::ShiftTab => input::tab(doc, true),
        Command::ToggleFormat(f) => {
            if *f == InlineFormat::Comment
                && let Some(plan) = format::uncomment_block(doc)
            {
                return commit(doc, plan, now_ms);
            }
            if doc.selection().is_caret() {
                format::toggle_intent(doc, *f);
                return Outcome::SelectionChanged;
            }
            format::toggle(doc, *f)
        }
        Command::ClearFormat => format::clear(doc),
        Command::Link => link::run(doc, false),
        Command::Image => link::run(doc, true),
        Command::IndentCode(lines) => code::indent(doc, lines),
        Command::Block(b) => blocks::run(doc, b),
        Command::Table(t) => table::run(doc, t),
        Command::ToggleTask(offset) => blocks::toggle_task(doc, *offset),
        Command::SelectAll => Plan::Select(Selection::range(0, doc.len())),
        Command::SelectWord => blocks::select_word(doc),
        Command::SelectLine => blocks::select_line(doc),
        Command::SelectBlock => blocks::select_block(doc),
        Command::SelectStyleRange => blocks::select_style_range(doc),
        Command::DeleteWord => delete_selected(doc, blocks::select_word(doc)),
        Command::DeleteLine => delete_selected(doc, blocks::select_line(doc)),
        Command::DeleteBlock => blocks::delete_block(doc),
        Command::DeleteStyleRange => delete_selected(doc, blocks::select_style_range(doc)),
    };
    let autopair_at = match (&plan, cmd) {
        (
            Plan::Edit {
                edits, selection, ..
            },
            Command::InsertText(_),
        ) if edits.len() == 1
            && edits[0].range.is_empty()
            && edits[0].text.chars().count() == 2
            && selection.is_caret()
            && selection.focus == edits[0].range.start + 1 =>
        {
            Some(edits[0].range.start + 1)
        }
        _ => None,
    };
    let outcome = commit(doc, plan, now_ms);
    if let (Outcome::Committed(_), Some(at)) = (&outcome, autopair_at) {
        doc.autopairs.push(at);
    }
    outcome
}

fn delete_selected(doc: &Document, plan: Plan) -> Plan {
    match plan {
        Plan::Select(sel) if !sel.ordered().is_empty() => {
            Plan::caret_edit(vec![TextEdit::delete(sel.ordered())], sel.start())
        }
        _ => {
            let _ = doc;
            Plan::Noop
        }
    }
}

pub(crate) fn commit(doc: &mut Document, plan: Plan, now_ms: u64) -> Outcome {
    match plan {
        Plan::Edit {
            edits,
            selection,
            merge,
            origin,
        } => {
            // The leaf is resolved against the post-edit tree by `Document::apply`.
            let merge = merge.map(|kind| MergeKey {
                leaf: NodeId(0),
                kind,
            });
            let req = EditRequest {
                base_revision: doc.revision(),
                edits,
                selection_after: selection,
                origin,
                merge,
                replaces_document: false,
            };
            match doc.apply(req, now_ms) {
                Ok(ev) => Outcome::Committed(ev),
                Err(crate::TransactionError::Empty) => Outcome::SelectionChanged,
                Err(crate::TransactionError::ReadOnly) => Outcome::ReadOnly,
                Err(_) => Outcome::Noop,
            }
        }
        Plan::Select(sel) => {
            doc.set_selection(sel);
            Outcome::SelectionChanged
        }
        Plan::Noop => Outcome::Noop,
        Plan::Hint(h) => Outcome::Hint(h),
    }
}

/// Runs `f` after deleting a non-empty selection, folding both into one edit.
fn with_deleted_selection(doc: &Document, f: impl Fn(&Document) -> Plan) -> Plan {
    let sel = doc.selection();
    if sel.is_caret() {
        return f(doc);
    }
    let range = block_selection_range(doc).unwrap_or_else(|| sel.ordered());
    let mut scratch = doc.clone();
    let req = EditRequest {
        base_revision: scratch.revision(),
        edits: vec![TextEdit::delete(range.clone())],
        selection_after: Selection::caret(range.start),
        origin: Origin::Command,
        merge: None,
        replaces_document: false,
    };
    if scratch.apply(req, 0).is_err() {
        return Plan::Noop;
    }
    match f(&scratch) {
        Plan::Edit {
            edits, selection, ..
        } => {
            let req = EditRequest {
                base_revision: scratch.revision(),
                edits,
                selection_after: selection,
                origin: Origin::Command,
                merge: None,
                replaces_document: false,
            };
            let _ = scratch.apply(req, 0);
            let (start, end, text) = minimal_diff(doc.text(), scratch.text());
            Plan::edit(vec![TextEdit::new(start..end, text)], scratch.selection())
        }
        Plan::Select(s) => Plan::edit(vec![TextEdit::delete(range)], s),
        _ => Plan::caret_edit(vec![TextEdit::delete(range.clone())], range.start),
    }
}

/// Range to delete for a whole-block selection (block plus one separator).
pub(crate) fn block_selection_range(doc: &Document) -> Option<std::ops::Range<usize>> {
    let id = doc.selection().block?;
    let tree = doc.tree();
    let idx = tree.index_of(id)?;
    let r = tree.block(idx).range.clone();
    let text = doc.indexed();
    let start = text.line_start(r.start);
    let mut end = text.line_end(r.end);
    // Swallow following blank lines so neighbours stay separated by exactly one.
    if end < text.len() {
        end += 1;
        while end < text.len() && text.char_at(end) == Some('\n') {
            end += 1;
        }
    } else if start > 0 {
        // Last block: remove the preceding separator instead.
        let mut s = start;
        while s > 0 && text.char_at(s - 1) == Some('\n') {
            s -= 1;
        }
        return Some(s..end);
    }
    Some(start..end)
}

// ----- context helpers -------------------------------------------------------

pub(crate) struct Ctx<'a> {
    pub doc: &'a Document,
}

impl<'a> Ctx<'a> {
    pub fn new(doc: &'a Document) -> Self {
        Self { doc }
    }

    pub fn text(&self) -> &'a IndexedText {
        self.doc.indexed()
    }

    pub fn block(&self, i: usize) -> &'a Block {
        self.doc.tree().block(i)
    }

    pub fn slice(&self, r: std::ops::Range<usize>) -> &'a str {
        self.doc.indexed().slice(r)
    }

    /// Deepest block containing `p`.
    pub fn leaf_at(&self, p: usize) -> Option<usize> {
        self.doc.tree().block_at(p)
    }

    pub fn path(&self, p: usize) -> Vec<usize> {
        self.doc.tree().path_at(p)
    }

    /// Ancestors of `idx` from the root down to `idx` inclusive.
    pub fn chain(&self, idx: usize) -> Vec<usize> {
        let mut chain = vec![idx];
        let mut cur = self.block(idx).parent;
        while let Some(c) = cur {
            chain.push(c);
            cur = self.block(c).parent;
        }
        chain.reverse();
        chain
    }

    /// Prefix that keeps a new line inside every container of `idx` (inclusive).
    pub fn cont_prefix(&self, idx: Option<usize>) -> String {
        let Some(idx) = idx else {
            return String::new();
        };
        let mut s = String::new();
        for c in self.chain(idx) {
            match &self.block(c).kind {
                BlockKind::BlockQuote | BlockKind::Callout(_) => s.push_str("> "),
                BlockKind::ListItem { .. } => {
                    s.push_str(&" ".repeat(self.block(c).marker.len()));
                }
                BlockKind::FootnoteDef => s.push_str("    "),
                _ => {}
            }
        }
        s
    }

    /// The container chain prefix of a leaf (its nearest container ancestor).
    pub fn leaf_prefix(&self, leaf: usize) -> String {
        self.cont_prefix(self.block(leaf).parent)
    }

    /// Separator that ends a paragraph and starts a new one inside the same containers.
    pub fn paragraph_sep(prefix: &str) -> String {
        let blank = if prefix.contains('>') {
            prefix.to_owned()
        } else {
            prefix.trim_end().to_owned()
        };
        format!("\n{blank}\n{prefix}")
    }

    /// Inline tokens of a leaf.
    pub fn inlines(&self, leaf: usize) -> Vec<InlineToken> {
        let text = self.doc.text();
        let index = sumi_text::ScalarIndex::new(text);
        sumi_syntax::block_inlines(
            self.doc.tree(),
            leaf,
            text,
            &index,
            &self.doc.settings().parse,
        )
    }

    /// Previous leaf block (in document order) ending before `pos`.
    pub fn prev_leaf(&self, pos: usize) -> Option<usize> {
        let tree = self.doc.tree();
        tree.blocks()
            .iter()
            .enumerate()
            .filter(|(_, b)| is_leafish(b) && b.range.end < pos)
            .max_by_key(|(_, b)| (b.range.end, b.range.start))
            .map(|(i, _)| i)
    }

    /// Next leaf block starting after `pos`.
    pub fn next_leaf(&self, pos: usize) -> Option<usize> {
        let tree = self.doc.tree();
        tree.blocks()
            .iter()
            .enumerate()
            .filter(|(_, b)| is_leafish(b) && b.range.start > pos)
            .min_by_key(|(_, b)| (b.range.start, std::cmp::Reverse(b.range.end)))
            .map(|(i, _)| i)
    }

    /// Nearest ancestor (inclusive) matching `pred`.
    pub fn ancestor(&self, idx: usize, pred: impl Fn(&BlockKind) -> bool) -> Option<usize> {
        let mut cur = Some(idx);
        while let Some(c) = cur {
            if pred(&self.block(c).kind) {
                return Some(c);
            }
            cur = self.block(c).parent;
        }
        None
    }
}

/// Leaf blocks plus content-less list items (a valid caret home).
fn is_leafish(b: &Block) -> bool {
    match &b.kind {
        BlockKind::ListItem { .. } => b.children.is_empty(),
        BlockKind::TableRow { .. } | BlockKind::Table { .. } => false,
        k => !k.is_container(),
    }
}

/// Whether a block can merge text with a neighbour via Backspace/Delete.
pub(crate) fn is_text_leaf(kind: &BlockKind) -> bool {
    matches!(kind, BlockKind::Paragraph | BlockKind::Heading { .. })
}
