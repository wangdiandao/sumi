//! Draft recovery after an abnormal exit (`docs/design/workspace.md#draft-recovery`).
//!
//! At startup the application opens the [`DraftStore`], lists
//! [`DraftStore::recoverable`] drafts and, for each one the user wants back,
//! calls [`DraftStore::recover`]. The recovered result opens as an
//! **untitled, unsaved** document: it never overwrites the original path
//! automatically (autosave skips untitled documents); the original path is
//! returned as a hint for the save dialog. "Recover Unsaved Drafts" opens
//! [`DraftStore::dir`] in the system file manager.

use crate::drafts::{DraftEntry, DraftScroll, DraftStore};
use crate::error::PersistError;
use crate::fs::FileSystem;
use crate::save::Session;
use std::path::PathBuf;
use sumi_document::{Document, DocumentId, EditSettings, Origin, TransactionError};
use sumi_text::{FileFormat, LineEnding, LineEndingMap, TextEncoding};

/// A draft reopened as an unsaved document.
#[derive(Debug, Clone)]
pub struct RecoveredDraft {
    /// Untitled session holding the draft text; unsaved unless the text is
    /// empty.
    pub session: Session,
    /// Path the draft was backed up from (save-dialog suggestion only).
    pub original_path: Option<PathBuf>,
    /// Scroll position recorded with the backup.
    pub scroll: DraftScroll,
}

impl Session {
    /// An untitled session holding recovered `text` with the recorded file
    /// format. The text is inserted as one `Recovery` transaction and the
    /// history starts after it.
    pub fn recovered(
        id: DocumentId,
        entry: &DraftEntry,
        text: &str,
        settings: EditSettings,
        now_ms: u64,
    ) -> Result<Self, PersistError> {
        let encoding = TextEncoding::for_label(&entry.encoding).unwrap_or_default();
        let ending = LineEnding::from_id(&entry.line_ending).unwrap_or(LineEnding::Lf);
        let format = FileFormat {
            encoding,
            bom: entry.bom,
            line_endings: LineEndingMap::uniform(ending),
            final_newline: text.ends_with('\n'),
        };
        let mut document = Document::new(id, "", format, settings);
        document.set_insert_final_newline(entry.final_newline);
        match document.replace_all(text, Origin::Recovery, now_ms) {
            Ok(_) | Err(TransactionError::Empty) => {}
            Err(e) => return Err(e.into()),
        }
        document.clear_history();
        Ok(Self {
            document,
            baseline: None,
            read_only_on_disk: false,
            container: None,
        })
    }
}

impl<F: FileSystem> DraftStore<F> {
    /// Reopens a draft as an unsaved untitled document and marks it handled
    /// (it stays in the drafts folder but is no longer offered).
    pub fn recover(
        &self,
        entry: &DraftEntry,
        id: DocumentId,
        settings: EditSettings,
        now_ms: u64,
    ) -> Result<RecoveredDraft, PersistError> {
        let text = self.read(entry)?;
        let session = Session::recovered(id, entry, &text, settings, now_ms)?;
        self.set_kept(entry)?;
        Ok(RecoveredDraft {
            session,
            original_path: entry.source_path.clone(),
            scroll: entry.scroll,
        })
    }
}
