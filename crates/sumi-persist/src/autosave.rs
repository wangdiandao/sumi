//! Autosave and the scheduled save-then-backup task
//! (`docs/design/workspace.md#autosave`,
//! `docs/design/workspace.md#draft-backup-scheduling`).
//!
//! Autosave only writes documents that already have a path, never shows a
//! path picker and never performs the first save of an untitled document.
//! It is a guarded write: if the file on disk no longer matches the
//! session's baseline (changed or deleted externally), nothing is written
//! and the external-modification flow decides
//! (`docs/design/workspace.md#external-modification`). The draft backup
//! runs after the save attempt whatever its outcome.

use crate::baseline::DiskStatus;
use crate::drafts::{DraftMeta, DraftStore, DraftWrite};
use crate::error::PersistError;
use crate::fs::FileSystem;
use crate::save::{Persistence, Session};
use crate::schedule::BackupTask;
use sumi_config::Preferences;

/// Whether autosave is on ("File → Auto Save", default off).
#[must_use]
pub fn autosave_enabled(prefs: &Preferences) -> bool {
    prefs.file.auto_save
}

/// Whether switching files in the sidebar saves without asking; forced on
/// while autosave is on.
#[must_use]
pub fn save_on_switch(prefs: &Preferences) -> bool {
    prefs.file.effective_save_on_switch()
}

/// Outcome of one autosave attempt.
#[derive(Debug)]
pub enum AutosaveOutcome {
    /// Autosave is off.
    Off,
    /// Untitled document: autosave never performs the first save.
    Untitled,
    /// Nothing unsaved.
    Clean,
    /// Written and verified; the unsaved marker follows the content.
    Saved,
    /// Composition input is not committed yet; the next change reschedules.
    Deferred,
    /// The file on disk differs from the baseline (or is gone): nothing was
    /// written; run the external-modification check.
    DiskChanged(DiskStatus),
    /// The save failed (show the save-failure banner); the document stays
    /// unsaved and the backup still runs.
    Failed(PersistError),
}

/// Result of [`Persistence::run_backup_task`].
#[derive(Debug)]
pub struct TaskReport {
    /// The save step (only attempted when autosave is on).
    pub autosave: AutosaveOutcome,
    /// The backup step.
    pub draft: Result<DraftWrite, PersistError>,
}

impl<F: FileSystem> Persistence<F> {
    /// Autosaves the session if autosave applies: path present, unsaved
    /// content, composition committed and the disk still matching the
    /// baseline.
    pub fn autosave(&self, session: &mut Session, enabled: bool) -> AutosaveOutcome {
        if !enabled {
            return AutosaveOutcome::Off;
        }
        if session.document().path().is_none() {
            return AutosaveOutcome::Untitled;
        }
        if !session.document().is_dirty() {
            return AutosaveOutcome::Clean;
        }
        if session.document().is_composing() {
            return AutosaveOutcome::Deferred;
        }
        let Some(baseline) = session.baseline().cloned() else {
            return AutosaveOutcome::Untitled;
        };
        match self.check_disk(session) {
            Ok(Some(DiskStatus::Unchanged)) => {}
            Ok(Some(status)) => return AutosaveOutcome::DiskChanged(status),
            Ok(None) => return AutosaveOutcome::Untitled,
            Err(e) => return AutosaveOutcome::Failed(e),
        }
        let job = match session.prepare_save(None) {
            Ok(job) => job,
            Err(PersistError::BarrierPending) => return AutosaveOutcome::Deferred,
            Err(e) => return AutosaveOutcome::Failed(e),
        };
        let receipt = match self.write_guarded(&job, &baseline) {
            Ok(receipt) => receipt,
            Err(PersistError::DiskChanged { .. }) => {
                return AutosaveOutcome::DiskChanged(DiskStatus::Modified);
            }
            Err(e) => return AutosaveOutcome::Failed(e),
        };
        match session.complete_save(receipt) {
            Ok(()) => AutosaveOutcome::Saved,
            Err(e) => AutosaveOutcome::Failed(e),
        }
    }

    /// Executes a task returned by the
    /// [`BackupScheduler`](crate::BackupScheduler): with autosave on, saves
    /// first, then backs up the draft.
    ///
    /// Fails with [`PersistError::StaleJob`] (and touches nothing) when the
    /// task was scheduled for another document or epoch (T04).
    pub fn run_backup_task<G: FileSystem>(
        &self,
        task: &BackupTask,
        session: &mut Session,
        drafts: &DraftStore<G>,
        autosave: bool,
        meta: &DraftMeta,
    ) -> Result<TaskReport, PersistError> {
        let doc = session.document();
        if task.document != doc.id() || task.epoch != doc.epoch() {
            return Err(PersistError::StaleJob);
        }
        let autosave = self.autosave(session, autosave);
        let draft = drafts.backup(session, meta);
        Ok(TaskReport { autosave, draft })
    }
}
