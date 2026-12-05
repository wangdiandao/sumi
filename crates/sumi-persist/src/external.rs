//! External modification: detection, silent reload, reload confirmation and
//! "File → Reload from Disk" (`docs/design/workspace.md#external-modification`).
//!
//! When the file watcher reports a change to the document's path the
//! application calls [`Persistence::check_external`]. The file is compared
//! with the session's [`DiskBaseline`](crate::DiskBaseline) by size and
//! content hash, so the session's own writes and timestamp-only touches are
//! not external modifications. A modified file is read and decoded once and
//! returned as a [`DiskReload`] together with the [`ReloadPolicy`]:
//!
//! - no unsaved content → [`ReloadPolicy::Silent`]: apply it right away;
//! - unsaved content → [`ReloadPolicy::Ask`]: show the confirmation, then
//!   [`Session::apply_reload`] with `confirmed = true` or
//!   [`Session::keep_current`].
//!
//! A reload is one undoable whole-document transaction with origin
//! `DiskReload`; the selection is mapped to the nearest position. A deleted
//! file is reported as [`ExternalChange::Deleted`] and the document is left
//! as is; saving recreates the file.

use crate::baseline::DiskStatus;
use crate::error::PersistError;
use crate::fs::FileSystem;
use crate::load::{LoadOptions, LoadedFile};
use crate::save::{Persistence, Session};
use std::path::PathBuf;
use sumi_document::{CommitEvent, DocumentId, Origin, TransactionError};

/// What to do with a modified file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReloadPolicy {
    /// No unsaved content: reload without asking.
    Silent,
    /// Unsaved content: ask "Reload from disk?".
    Ask,
}

/// The policy for a document with or without unsaved content.
#[must_use]
pub fn reload_policy(dirty: bool) -> ReloadPolicy {
    if dirty {
        ReloadPolicy::Ask
    } else {
        ReloadPolicy::Silent
    }
}

/// The decoded disk content, bound to the session state it was read for.
#[derive(Debug, Clone)]
pub struct DiskReload {
    /// Document identity.
    pub document: DocumentId,
    /// Session epoch.
    pub epoch: u64,
    /// Revision when the file was read.
    pub revision: u64,
    /// File path.
    pub path: PathBuf,
    /// Policy at read time.
    pub policy: ReloadPolicy,
    /// Decoded file.
    pub loaded: LoadedFile,
}

/// Result of [`Persistence::check_external`].
#[derive(Debug, Clone)]
pub enum ExternalChange {
    /// Untitled document, or the bytes on disk equal the baseline.
    Unchanged,
    /// The file no longer exists; the document is kept unchanged.
    Deleted,
    /// The file content changed.
    Modified(Box<DiskReload>),
}

/// Result of [`Session::apply_reload`].
#[derive(Debug, Clone)]
pub enum ReloadResult {
    /// The document now shows the disk content and is clean. `None` when
    /// the text was already identical (only format and baseline changed).
    Reloaded(Option<CommitEvent>),
    /// A silent reload found unsaved content (the user typed after the
    /// check): ask first, then apply with `confirmed = true`.
    NeedsConfirmation(Box<DiskReload>),
}

impl<F: FileSystem> Persistence<F> {
    /// Watcher callback for the document's path: compares the file with
    /// the baseline and, if it changed, reads it for a reload.
    ///
    /// `options` decodes the file; pass the document's current encoding to
    /// keep an encoding chosen with "Reopen with Encoding".
    pub fn check_external(
        &self,
        session: &Session,
        options: &LoadOptions,
    ) -> Result<ExternalChange, PersistError> {
        match self.check_disk(session)? {
            None | Some(DiskStatus::Unchanged) => Ok(ExternalChange::Unchanged),
            Some(DiskStatus::Missing) => Ok(ExternalChange::Deleted),
            Some(DiskStatus::Modified) => match self.read_for_reload(session, options) {
                Ok(reload) => Ok(ExternalChange::Modified(Box::new(reload))),
                Err(PersistError::NotFound { .. }) => Ok(ExternalChange::Deleted),
                Err(e) => Err(e),
            },
        }
    }

    /// "File → Reload from Disk": reads the file regardless of the
    /// baseline. Untitled documents fail with [`PersistError::NoPath`].
    ///
    /// A container reads its body member (for a `.textpack`, the extracted
    /// working copy) and keeps the container as the document path; a
    /// `.textpack` keeps its archive baseline.
    pub fn read_for_reload(
        &self,
        session: &Session,
        options: &LoadOptions,
    ) -> Result<DiskReload, PersistError> {
        let doc = session.document();
        let path = doc.path().cloned().ok_or(PersistError::NoPath)?;
        let source = session.text_source().unwrap_or(&path).to_path_buf();
        let mut loaded = self.load(&source, options)?;
        loaded.warnings.clear();
        if let Some(container) = session.container() {
            loaded.info.canonical_path = Some(path.clone());
            if container.format() == crate::ContainerFormat::TextPack
                && let Some(baseline) = session.baseline()
            {
                loaded.baseline = baseline.clone();
            }
        }
        Ok(DiskReload {
            document: doc.id(),
            epoch: doc.epoch(),
            revision: doc.revision(),
            path,
            policy: reload_policy(doc.is_dirty()),
            loaded,
        })
    }
}

impl Session {
    /// Replaces the document with the disk content as one undoable
    /// `DiskReload` transaction, adopts the file format and baseline and
    /// clears the unsaved marker. "Edit → Undo" restores the previous text
    /// (which then counts as unsaved).
    ///
    /// `confirmed` is the user's answer to the reload question (or the
    /// explicit "Reload from Disk" command). Without it, a document that has
    /// unsaved content is never overwritten.
    pub fn apply_reload(
        &mut self,
        reload: DiskReload,
        confirmed: bool,
        now_ms: u64,
    ) -> Result<ReloadResult, PersistError> {
        if reload.document != self.document.id() || reload.epoch != self.document.epoch() {
            return Err(PersistError::StaleJob);
        }
        if !confirmed && self.document.is_dirty() {
            let mut reload = reload;
            reload.policy = ReloadPolicy::Ask;
            return Ok(ReloadResult::NeedsConfirmation(Box::new(reload)));
        }
        let LoadedFile {
            text,
            info,
            baseline,
            ..
        } = reload.loaded;
        let event = match self.document.replace_all(&text, Origin::DiskReload, now_ms) {
            Ok(event) => Some(event),
            Err(TransactionError::Empty) => None,
            Err(e) => return Err(e.into()),
        };
        self.document.set_format(info.format);
        self.document.advance_epoch();
        self.document.mark_clean();
        self.baseline = Some(baseline);
        self.read_only_on_disk = info.read_only;
        Ok(ReloadResult::Reloaded(event))
    }

    /// "Keep current content": the document and its unsaved state stay as
    /// they are; the disk content becomes the baseline so the same external
    /// change is not reported again.
    pub fn keep_current(&mut self, reload: &DiskReload) -> Result<(), PersistError> {
        if reload.document != self.document.id() || reload.epoch != self.document.epoch() {
            return Err(PersistError::StaleJob);
        }
        self.baseline = Some(reload.loaded.baseline.clone());
        self.read_only_on_disk = reload.loaded.info.read_only;
        Ok(())
    }
}
