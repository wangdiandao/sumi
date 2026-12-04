//! Document session: authoritative text, derived tree, transactions, history
//! and dirty state (`docs/design/document.md#logical-document-model-data-contracts`).

use crate::history::History;
use crate::model::{DocumentId, EditRequest, Origin, Selection, TextEdit, Transaction, map_offset};
use crate::settings::EditSettings;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use sumi_syntax::{IdAllocator, SyntaxTree, TextChange, TreeDiff};
use sumi_text::{FileFormat, IndexedText, LineEnding, SerializeError, serialize_text};

/// Why a transaction was rejected. Nothing is committed on error.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TransactionError {
    /// Computed against an older revision.
    #[error("stale transaction: base revision {base}, current {current}")]
    StaleRevision {
        /// Request base.
        base: u64,
        /// Current revision.
        current: u64,
    },
    /// Edits overlap or exceed the text.
    #[error("invalid edit ranges")]
    InvalidEdits,
    /// The document is read-only.
    #[error("document is read-only")]
    ReadOnly,
    /// Nothing to change.
    #[error("empty transaction")]
    Empty,
}

impl TransactionError {
    /// Stable error code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::StaleRevision { .. } => "document.stale_revision",
            Self::InvalidEdits => "document.invalid_edits",
            Self::ReadOnly => "document.read_only",
            Self::Empty => "document.empty_transaction",
        }
    }
}

/// Published after every committed change (transaction, undo, redo).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitEvent {
    /// Transaction ID (0 for undo/redo replays).
    pub transaction: u64,
    /// New revision.
    pub revision: u64,
    /// Origin.
    pub origin: Origin,
    /// Covering text change.
    pub change: TextChange,
    /// Edits applied (pre-change coordinates), for window sync broadcast.
    pub edits: Vec<TextEdit>,
    /// Node-level invalidation.
    pub diff: TreeDiff,
}

/// Content fingerprint of the bytes a save would write.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Fingerprint(u64, usize);

/// Snapshot handed to the persistence layer at save start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveSnapshot {
    /// Revision captured.
    pub revision: u64,
    /// Bytes to write.
    pub bytes: Vec<u8>,
    /// Fingerprint to report back on success.
    pub fingerprint: Fingerprint,
}

/// Pending zero-length formatting intent (`docs/design/editing.md#inline-formatting-commands`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FormatIntent {
    pub at: usize,
    pub revision: u64,
    pub format: crate::commands::InlineFormat,
}

/// An open document.
#[derive(Debug, Clone)]
pub struct Document {
    id: DocumentId,
    epoch: u64,
    revision: u64,
    text: IndexedText,
    tree: SyntaxTree,
    ids: IdAllocator,
    format: FileFormat,
    path: Option<PathBuf>,
    read_only: bool,
    insert_final_newline: bool,
    saved: Option<Fingerprint>,
    history: History,
    selection: Selection,
    settings: EditSettings,
    next_tx: u64,
    pub(crate) intent: Option<FormatIntent>,
    /// Positions of closing characters inserted by auto-pairing.
    pub(crate) autopairs: Vec<usize>,
    composing: bool,
    markup: Option<MarkupState>,
}

/// Source-mode session state.
#[derive(Debug, Clone)]
struct MarkupState {
    entry_text: String,
    entry_selection: Selection,
    history: History,
}

impl Document {
    /// Creates a session for `text` (LF-normalized) that counts as saved.
    #[must_use]
    pub fn new(id: DocumentId, text: &str, format: FileFormat, settings: EditSettings) -> Self {
        let mut ids = IdAllocator::new();
        let tree = SyntaxTree::parse(text, &settings.parse, &mut ids, 1);
        let mut doc = Self {
            id,
            epoch: 1,
            revision: 1,
            text: IndexedText::new(text),
            tree,
            ids,
            format,
            path: None,
            read_only: false,
            insert_final_newline: false,
            saved: None,
            history: History::new(),
            selection: Selection::caret(0),
            settings,
            next_tx: 1,
            intent: None,
            autopairs: Vec::new(),
            composing: false,
            markup: None,
        };
        doc.saved = Some(doc.fingerprint());
        doc
    }

    /// A new untitled document with the given line ending.
    #[must_use]
    pub fn untitled(id: DocumentId, line_ending: LineEnding, settings: EditSettings) -> Self {
        Self::new(id, "", FileFormat::new_document(line_ending), settings)
    }

    // ----- accessors -------------------------------------------------------

    /// Document ID.
    #[must_use]
    pub fn id(&self) -> DocumentId {
        self.id
    }

    /// Session epoch (changes when the document is reloaded wholesale).
    #[must_use]
    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    /// Monotonic revision.
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Text (LF-normalized markup).
    #[must_use]
    pub fn text(&self) -> &str {
        self.text.as_str()
    }

    /// Indexed text.
    #[must_use]
    pub fn indexed(&self) -> &IndexedText {
        &self.text
    }

    /// Length in scalars.
    #[must_use]
    pub fn len(&self) -> usize {
        self.text.len()
    }

    /// Whether empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Syntax tree of the current revision.
    #[must_use]
    pub fn tree(&self) -> &SyntaxTree {
        &self.tree
    }

    /// Current selection.
    #[must_use]
    pub fn selection(&self) -> Selection {
        self.selection
    }

    /// Effective editing settings.
    #[must_use]
    pub fn settings(&self) -> &EditSettings {
        &self.settings
    }

    /// File format (encoding, BOM, line endings).
    #[must_use]
    pub fn format(&self) -> &FileFormat {
        &self.format
    }

    /// Canonical path, `None` for untitled documents.
    #[must_use]
    pub fn path(&self) -> Option<&PathBuf> {
        self.path.as_ref()
    }

    /// Sets the path (after open / save as).
    pub fn set_path(&mut self, path: Option<PathBuf>) {
        self.path = path;
    }

    /// Read-only state.
    #[must_use]
    pub fn is_read_only(&self) -> bool {
        self.read_only
    }

    /// Toggles read-only mode (session state).
    pub fn set_read_only(&mut self, on: bool) {
        self.read_only = on;
    }

    /// Active history (the source-mode history while in source mode).
    #[must_use]
    pub fn history(&self) -> &History {
        match &self.markup {
            Some(m) => &m.history,
            None => &self.history,
        }
    }

    fn hist(&mut self) -> &mut History {
        match &mut self.markup {
            Some(m) => &mut m.history,
            None => &mut self.history,
        }
    }

    /// Whether the full markup text (source code) mode is active.
    #[must_use]
    pub fn in_markup_mode(&self) -> bool {
        self.markup.is_some()
    }

    /// Enters source mode: ends the live-preview typing group, snapshots the
    /// text and selection and starts an empty source-mode history
    /// (`docs/design/editing.md#markup-text-mode-history`).
    pub fn enter_markup_mode(&mut self) {
        if self.markup.is_some() {
            return;
        }
        self.history.end_group();
        self.intent = None;
        self.markup = Some(MarkupState {
            entry_text: self.text.as_str().to_owned(),
            entry_selection: self.selection,
            history: History::new(),
        });
    }

    /// Leaves source mode. If the text changed, registers one "full text
    /// change" transaction in the live-preview history so that a single undo
    /// restores the entry text. Returns whether the text changed.
    pub fn exit_markup_mode(&mut self, now_ms: u64) -> bool {
        let Some(state) = self.markup.take() else {
            return false;
        };
        if state.entry_text == self.text.as_str() {
            return false;
        }
        let (start, old_end, replacement) = minimal_diff(&state.entry_text, self.text.as_str());
        let (istart, iold_end, ireplacement) = minimal_diff(self.text.as_str(), &state.entry_text);
        let id = self.next_tx;
        self.next_tx += 1;
        let tx = Transaction {
            id,
            document: self.id,
            epoch: self.epoch,
            base_revision: self.revision,
            origin: Origin::MarkupEdit,
            edits: vec![TextEdit::new(start..old_end, replacement)],
            inverse: vec![TextEdit::new(istart..iold_end, ireplacement)],
            selection_before: state.entry_selection,
            selection_after: self.selection,
            time_ms: now_ms,
            merge: None,
        };
        self.history.end_group();
        self.history.record(tx, 8);
        self.history.end_group();
        true
    }

    /// Whether an IME composition is active.
    #[must_use]
    pub fn is_composing(&self) -> bool {
        self.composing
    }

    /// Marks composition start/end (no history effect). Composition text stays
    /// in the view until committed as one transaction.
    pub fn set_composing(&mut self, on: bool) {
        self.composing = on;
        if on {
            self.hist().end_group();
        }
    }

    /// "Insert final newline on save".
    #[must_use]
    pub fn insert_final_newline(&self) -> bool {
        self.insert_final_newline
    }

    /// Sets "insert final newline on save" (affects dirty state).
    pub fn set_insert_final_newline(&mut self, on: bool) {
        self.insert_final_newline = on;
    }

    /// Replaces the file format (encoding, BOM, line-ending map, final-newline
    /// attribute) wholesale, e.g. after reloading the file from disk. Affects
    /// the dirty state.
    pub fn set_format(&mut self, format: FileFormat) {
        self.format = format;
    }

    /// Starts a new session epoch after the document was reloaded wholesale
    /// (`docs/design/document.md#core-records`): derived work of the
    /// old epoch becomes stale. Undo history stays usable.
    pub fn advance_epoch(&mut self) {
        self.epoch += 1;
    }

    /// Switches the line-ending style of the whole document.
    pub fn set_line_ending(&mut self, ending: LineEnding) {
        self.format.line_endings.set_uniform(ending);
    }

    /// Replaces settings (reparses when dialect options changed).
    pub fn set_settings(&mut self, settings: EditSettings) {
        let reparse = settings.parse != self.settings.parse;
        self.settings = settings;
        if reparse {
            self.tree = SyntaxTree::parse(
                self.text.as_str(),
                &self.settings.parse,
                &mut self.ids,
                self.revision,
            );
        }
    }

    // ----- dirty state -----------------------------------------------------

    fn fingerprint(&self) -> Fingerprint {
        let mut h = DefaultHasher::new();
        self.text.as_str().hash(&mut h);
        self.format.encoding.name().hash(&mut h);
        self.format.bom.hash(&mut h);
        self.format.line_endings.dominant().hash(&mut h);
        self.format.line_endings.is_mixed().hash(&mut h);
        let effective_final_newline = self.insert_final_newline
            && !self.text.is_empty()
            && !self.text.as_str().ends_with('\n');
        effective_final_newline.hash(&mut h);
        Fingerprint(h.finish(), self.text.len())
    }

    /// Unsaved: current content and output properties differ from the last
    /// successful write (`docs/design/document.md#document-invariants`).
    #[must_use]
    pub fn is_dirty(&self) -> bool {
        self.saved != Some(self.fingerprint())
    }

    /// Captures the bytes to write. Callers must commit pending surface text first.
    pub fn begin_save(&self) -> Result<SaveSnapshot, SerializeError> {
        let bytes = serialize_text(self.text.as_str(), &self.format, self.insert_final_newline)?;
        Ok(SaveSnapshot {
            revision: self.revision,
            bytes,
            fingerprint: self.fingerprint(),
        })
    }

    /// Records a successful write of `snapshot`. If the document changed in the
    /// meantime it stays dirty unless its content equals what was written.
    pub fn finish_save(&mut self, fingerprint: Fingerprint) {
        self.saved = Some(fingerprint);
        self.hist().end_group();
    }

    /// Marks the current content as saved (used after open).
    pub fn mark_clean(&mut self) {
        self.saved = Some(self.fingerprint());
    }

    // ----- selection -------------------------------------------------------

    /// Changes the selection only. Ends the typing group, clears pending
    /// format intents; never touches history or dirty state.
    pub fn set_selection(&mut self, selection: Selection) {
        let selection = selection.clamped(self.len());
        if selection != self.selection {
            self.hist().end_group();
            self.intent = None;
        }
        self.selection = selection;
    }

    /// Ends the current typing merge group (save, mode switch, blur, …).
    pub fn end_history_group(&mut self) {
        self.hist().end_group();
    }

    // ----- transactions ----------------------------------------------------

    /// Validates and commits a request following the fixed order: validate
    /// base → normalize edits → apply text → reparse → map selection → record
    /// history → publish (`docs/design/document.md#transaction-contract`).
    pub fn apply(
        &mut self,
        req: EditRequest,
        now_ms: u64,
    ) -> Result<CommitEvent, TransactionError> {
        if req.base_revision != self.revision {
            return Err(TransactionError::StaleRevision {
                base: req.base_revision,
                current: self.revision,
            });
        }
        if self.read_only
            && !matches!(
                req.origin,
                Origin::WindowSync | Origin::DiskReload | Origin::Recovery
            )
        {
            return Err(TransactionError::ReadOnly);
        }
        let mut edits: Vec<TextEdit> = req
            .edits
            .into_iter()
            .filter(|e| !(e.range.is_empty() && e.text.is_empty()))
            .map(|mut e| {
                if e.text.contains('\r') {
                    e.text = e.text.replace("\r\n", "\n").replace('\r', "\n");
                }
                e
            })
            .collect();
        edits.sort_by_key(|e| (e.range.start, e.range.end));
        for w in edits.windows(2) {
            if w[0].range.end > w[1].range.start {
                return Err(TransactionError::InvalidEdits);
            }
        }
        if edits
            .iter()
            .any(|e| e.range.start > e.range.end || e.range.end > self.len())
        {
            return Err(TransactionError::InvalidEdits);
        }
        // Drop no-op edits (replacement equal to the original text).
        edits.retain(|e| self.text.slice(e.range.clone()) != e.text);
        if edits.is_empty() {
            // Selection-only outcome (e.g. skipping over an auto-paired closer).
            self.selection = req.selection_after.clamped(self.len());
            return Err(TransactionError::Empty);
        }
        let selection_before = self.selection;
        let (change, inverse) = self.apply_raw(&edits);
        let id = self.next_tx;
        self.next_tx += 1;
        let tx = Transaction {
            id,
            document: self.id,
            epoch: self.epoch,
            base_revision: req.base_revision,
            origin: req.origin,
            edits: edits.clone(),
            inverse,
            selection_before,
            selection_after: req.selection_after.clamped(self.len()),
            time_ms: now_ms,
            merge: req.merge,
        };
        let diff = self.reparse(change);
        let mut tx = tx;
        if let Some(key) = &mut tx.merge
            && key.leaf.0 == 0
        {
            match self.tree.block_at(tx.selection_after.focus) {
                Some(i) => key.leaf = self.tree.block(i).id,
                None => tx.merge = None,
            }
        }
        let merge = tx.merge;
        self.selection = tx.selection_after;
        self.autopairs = self
            .autopairs
            .iter()
            .map(|&p| map_offset(p, &edits, false))
            .filter(|&p| p < self.len())
            .collect();
        if req.origin.is_history_boundary() {
            self.hist().end_group();
        }
        let weight = if req.replaces_document { 8 } else { 1 };
        let origin = tx.origin;
        self.hist().record(tx, weight);
        if origin.is_history_boundary() || merge.is_none() {
            self.hist().end_group();
        }
        Ok(CommitEvent {
            transaction: id,
            revision: self.revision,
            origin,
            change,
            edits,
            diff,
        })
    }

    /// Applies sorted, non-overlapping edits; returns the covering change and inverse edits.
    fn apply_raw(&mut self, edits: &[TextEdit]) -> (TextChange, Vec<TextEdit>) {
        let mut inverse = Vec::with_capacity(edits.len());
        let mut delta: isize = 0;
        for e in edits {
            let ins = e.text.chars().count();
            let new_start = (e.range.start as isize + delta) as usize;
            inverse.push(TextEdit::new(
                new_start..new_start + ins,
                self.text.slice(e.range.clone()).to_owned(),
            ));
            delta += ins as isize - e.range.len() as isize;
        }
        for e in edits.iter().rev() {
            let ins = e.text.chars().count();
            self.format
                .line_endings
                .apply_edit(e.range.start, e.range.len(), ins);
            self.text.replace(e.range.clone(), &e.text);
        }
        let start = edits.first().map_or(0, |e| e.range.start);
        let old_end = edits.last().map_or(0, |e| e.range.end);
        let change = TextChange {
            start,
            old_end,
            new_end: (old_end as isize + delta) as usize,
        };
        self.revision += 1;
        (change, inverse)
    }

    fn reparse(&mut self, change: TextChange) -> TreeDiff {
        let (tree, diff) = self.tree.reparse(
            self.text.as_str(),
            change,
            &self.settings.parse,
            &mut self.ids,
            self.revision,
        );
        self.tree = tree;
        diff
    }

    fn replay(&mut self, edits: &[TextEdit]) -> Option<CommitEvent> {
        let mut sorted = edits.to_vec();
        sorted.sort_by_key(|e| e.range.start);
        if sorted.is_empty() {
            return None;
        }
        let (change, _) = self.apply_raw(&sorted);
        let diff = self.reparse(change);
        self.autopairs.clear();
        self.intent = None;
        Some(CommitEvent {
            transaction: 0,
            revision: self.revision,
            origin: Origin::Command,
            change,
            edits: sorted,
            diff,
        })
    }

    /// Undoes the newest group, restoring its selection.
    pub fn undo(&mut self) -> Vec<CommitEvent> {
        if self.read_only {
            return Vec::new();
        }
        let Some(group) = self.hist().pop_undo() else {
            return Vec::new();
        };
        let mut events = Vec::new();
        for tx in group.transactions.iter().rev() {
            if let Some(ev) = self.replay(&tx.inverse) {
                events.push(ev);
            }
        }
        if let Some(first) = group.transactions.first() {
            self.selection = first.selection_before.clamped(self.len());
        }
        self.hist().push_redo(group);
        events
    }

    /// Redoes the newest undone group.
    pub fn redo(&mut self) -> Vec<CommitEvent> {
        if self.read_only {
            return Vec::new();
        }
        let Some(group) = self.hist().pop_redo() else {
            return Vec::new();
        };
        let mut events = Vec::new();
        for tx in &group.transactions {
            if let Some(ev) = self.replay(&tx.edits) {
                events.push(ev);
            }
        }
        if let Some(last) = group.transactions.last() {
            self.selection = last.selection_after.clamped(self.len());
        }
        self.hist().push_undo(group);
        events
    }

    /// Whole-document replacement (disk reload, recovery, source-mode exit) as
    /// one undoable transaction with a clean history boundary.
    pub fn replace_all(
        &mut self,
        text: &str,
        origin: Origin,
        now_ms: u64,
    ) -> Result<CommitEvent, TransactionError> {
        let (prefix, old_end, new_mid) = minimal_diff(self.text.as_str(), text);
        let selection_after = self
            .selection
            .mapped(&[TextEdit::new(prefix..old_end, new_mid.clone())]);
        self.apply(
            EditRequest {
                base_revision: self.revision,
                edits: vec![TextEdit::new(prefix..old_end, new_mid)],
                selection_after,
                origin,
                merge: None,
                replaces_document: true,
            },
            now_ms,
        )
    }

    /// Drops history (e.g. after loading a file).
    pub fn clear_history(&mut self) {
        self.hist().clear();
    }
}

/// Minimal single-edit difference between `old` and `new`:
/// `(start, old_end, replacement)` in scalar offsets of `old`.
#[must_use]
pub fn minimal_diff(old: &str, new: &str) -> (usize, usize, String) {
    let old_chars: Vec<char> = old.chars().collect();
    let new_chars: Vec<char> = new.chars().collect();
    let mut prefix = 0;
    while prefix < old_chars.len()
        && prefix < new_chars.len()
        && old_chars[prefix] == new_chars[prefix]
    {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < old_chars.len() - prefix
        && suffix < new_chars.len() - prefix
        && old_chars[old_chars.len() - 1 - suffix] == new_chars[new_chars.len() - 1 - suffix]
    {
        suffix += 1;
    }
    let replacement: String = new_chars[prefix..new_chars.len() - suffix].iter().collect();
    (prefix, old_chars.len() - suffix, replacement)
}
