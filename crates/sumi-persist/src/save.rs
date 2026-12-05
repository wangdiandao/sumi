//! Explicit save and Save As (`docs/design/workspace.md#explicit-save-flow`).
//!
//! A save is split so the I/O can run off the UI thread:
//!
//! 1. [`Session::prepare_save`] checks the save barrier and captures the
//!    serialized bytes of the current revision (no I/O; unencodable
//!    characters fail here, before anything touches the disk).
//! 2. [`Persistence::write`] takes the per-path write lock, writes a `.~`
//!    temporary copy in the target directory, flushes it with `sync_all`,
//!    atomically replaces the target, reads it back and compares, and returns
//!    a [`SaveReceipt`] with the new disk baseline.
//! 3. [`Session::complete_save`] validates the document identity and epoch,
//!    records the written snapshot (the document stays dirty if it changed
//!    meanwhile) and adopts the new path and baseline.
//!
//! [`Persistence::save`] and [`Persistence::save_as`] run the three steps
//! synchronously.

use crate::baseline::{DiskBaseline, DiskStatus, check_disk};
use crate::container::{
    ContainerBinding, ContainerFormat, ContainerSupport, referenced_attachments,
};
use crate::error::PersistError;
use crate::fs::{FileSystem, StdFs};
use crate::load::{FileInfo, LoadOptions, LoadWarning, LoadedFile, line_ending, load_file};
use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, PoisonError};
use sumi_config::Preferences;
use sumi_document::{Document, DocumentId, EditSettings, Fingerprint};

/// An open document together with its on-disk state.
#[derive(Debug, Clone)]
pub struct Session {
    pub(crate) document: Document,
    pub(crate) baseline: Option<DiskBaseline>,
    pub(crate) read_only_on_disk: bool,
    pub(crate) container: Option<ContainerBinding>,
}

impl Session {
    /// "File → New": an empty untitled document, UTF-8 without BOM and the
    /// Preferences default line ending (`docs/design/product.md#first-launch-default-settings`).
    #[must_use]
    pub fn untitled(id: DocumentId, prefs: &Preferences, settings: EditSettings) -> Self {
        Self {
            document: Document::untitled(
                id,
                line_ending(prefs.editor.default_line_ending),
                settings,
            ),
            baseline: None,
            read_only_on_disk: false,
            container: None,
        }
    }

    /// A clean session for a loaded file.
    #[must_use]
    pub fn from_loaded(id: DocumentId, loaded: LoadedFile, settings: EditSettings) -> Self {
        let mut document = Document::new(id, &loaded.text, loaded.info.format, settings);
        document.set_path(loaded.info.canonical_path);
        Self {
            document,
            baseline: Some(loaded.baseline),
            read_only_on_disk: loaded.info.read_only,
            container: None,
        }
    }

    /// The document.
    #[must_use]
    pub fn document(&self) -> &Document {
        &self.document
    }

    /// The document, for editing.
    pub fn document_mut(&mut self) -> &mut Document {
        &mut self.document
    }

    /// Disk baseline of the last read or successful write (`None` while untitled).
    #[must_use]
    pub fn baseline(&self) -> Option<&DiskBaseline> {
        self.baseline.as_ref()
    }

    /// Current `FileInfo` record.
    #[must_use]
    pub fn file_info(&self) -> FileInfo {
        FileInfo {
            canonical_path: self.document.path().cloned(),
            format: self.document.format().clone(),
            read_only: self.read_only_on_disk,
        }
    }

    /// Save barrier and snapshot (step 1 of the save). `target` is the Save As
    /// destination; `None` saves to the document's own path.
    ///
    /// The caller commits IME composition and dedicated editing surfaces
    /// first; a document still composing fails with
    /// [`PersistError::BarrierPending`]. Rendering state is never waited for
    /// (`docs/design/document.md#content-ready-barriers`).
    ///
    /// Saving a container to its own path writes the body member and the
    /// container ([`ContainerBinding`]).
    pub fn prepare_save(&self, target: Option<PathBuf>) -> Result<SaveJob, PersistError> {
        let own = self.document.path();
        let target = match target {
            Some(target) => target,
            None => own.cloned().ok_or(PersistError::NoPath)?,
        };
        let container = self
            .container
            .as_ref()
            .filter(|_| own == Some(&target))
            .cloned();
        if self.document.is_composing() {
            return Err(PersistError::BarrierPending);
        }
        let snapshot = self.document.begin_save()?;
        let references = if container.is_some() {
            referenced_attachments(&self.document)
        } else {
            Vec::new()
        };
        Ok(SaveJob {
            document: self.document.id(),
            epoch: self.document.epoch(),
            revision: snapshot.revision,
            target,
            bytes: snapshot.bytes,
            fingerprint: snapshot.fingerprint,
            container,
            references,
        })
    }

    /// Records a successful write (step 3 of the save): clears the unsaved
    /// marker unless the document changed since the snapshot, and adopts the
    /// written path, baseline and container binding (a Save As to an
    /// ordinary file leaves the container).
    pub fn complete_save(&mut self, receipt: SaveReceipt) -> Result<(), PersistError> {
        if receipt.document != self.document.id() || receipt.epoch != self.document.epoch() {
            return Err(PersistError::StaleJob);
        }
        self.document.set_path(Some(receipt.path));
        self.document.finish_save(receipt.fingerprint);
        self.baseline = Some(receipt.baseline);
        self.read_only_on_disk = false;
        self.container = receipt.container;
        Ok(())
    }
}

impl Session {
    /// Another window showing the same file saved it
    /// (`docs/design/workspace.md#same-document-synchronization`): adopt the
    /// new disk baseline without writing again. The unsaved marker clears
    /// only when this session holds exactly the saved text; returns whether
    /// it did.
    pub fn adopt_save(&mut self, baseline: DiskBaseline, saved_text: &str) -> bool {
        self.baseline = Some(baseline);
        self.read_only_on_disk = false;
        if self.document.text() == saved_text {
            self.document.mark_clean();
            true
        } else {
            false
        }
    }
}

/// Bytes to write for one save, bound to a document session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveJob {
    /// Document identity.
    pub document: DocumentId,
    /// Session epoch at capture.
    pub epoch: u64,
    /// Revision captured.
    pub revision: u64,
    /// Target path.
    pub target: PathBuf,
    bytes: Vec<u8>,
    fingerprint: Fingerprint,
    /// Container written by this job (the target is the container path).
    pub(crate) container: Option<ContainerBinding>,
    /// Relative attachment targets of the body (container saves only).
    pub(crate) references: Vec<PathBuf>,
}

impl SaveJob {
    /// The serialized file content.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}

/// Proof of a completed, verified write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveReceipt {
    /// Document identity.
    pub document: DocumentId,
    /// Session epoch of the job.
    pub epoch: u64,
    /// Revision written.
    pub revision: u64,
    /// Path written.
    pub path: PathBuf,
    /// Baseline of the written bytes (the body member of a `.textbundle`,
    /// the archive of a `.textpack`).
    pub baseline: DiskBaseline,
    pub(crate) fingerprint: Fingerprint,
    pub(crate) container: Option<ContainerBinding>,
}

/// Open / save entry point over a [`FileSystem`].
#[derive(Debug, Default)]
pub struct Persistence<F = StdFs> {
    pub(crate) fs: F,
    locks: PathLocks,
    pub(crate) containers: Option<ContainerSupport>,
}

impl Persistence<StdFs> {
    /// Persistence on the real file system.
    #[must_use]
    pub fn new() -> Self {
        Self::with_fs(StdFs)
    }
}

impl<F: FileSystem> Persistence<F> {
    /// Persistence on a custom file system.
    pub fn with_fs(fs: F) -> Self {
        Self {
            fs,
            locks: PathLocks::default(),
            containers: None,
        }
    }

    /// The file system.
    pub fn fs(&self) -> &F {
        &self.fs
    }

    /// Reads and decodes a file without creating a session.
    pub fn load(&self, path: &Path, options: &LoadOptions) -> Result<LoadedFile, PersistError> {
        load_file(&self.fs, path, options)
    }

    /// "File → Open" / "Reopen with Encoding": a clean session plus any
    /// load warnings (large file, malformed bytes).
    ///
    /// With containers enabled, a `.textbundle` directory or `.textpack`
    /// file opens as one document: the path is the container, the text is
    /// its body member.
    pub fn open(
        &self,
        id: DocumentId,
        path: &Path,
        options: &LoadOptions,
        settings: EditSettings,
    ) -> Result<(Session, Vec<LoadWarning>), PersistError> {
        if let Some(format) = self.container_format(path) {
            return self.open_container(id, path, format, options, settings);
        }
        let mut loaded = self.load(path, options)?;
        let warnings = std::mem::take(&mut loaded.warnings);
        Ok((Session::from_loaded(id, loaded, settings), warnings))
    }

    /// "File → Save". An untitled document fails with
    /// [`PersistError::NoPath`]: the caller shows the save dialog and calls
    /// [`save_as`](Self::save_as); cancelling keeps it untitled and unsaved.
    pub fn save(&self, session: &mut Session) -> Result<(), PersistError> {
        let job = session.prepare_save(None)?;
        let receipt = self.write(&job)?;
        session.complete_save(receipt)
    }

    /// "File → Save As" to a path confirmed by the save dialog (which has
    /// already asked about overwriting). The file format is kept; the old
    /// file is left untouched; the session moves to the new path.
    ///
    /// With containers enabled, a `.textbundle` / `.textpack` target becomes
    /// a container: a new one is created (an existing one keeps its other
    /// members) and the relative attachments the body references are copied
    /// from the current [`Session::resource_root`].
    pub fn save_as(&self, session: &mut Session, path: &Path) -> Result<(), PersistError> {
        let target = self.resolve_target(path)?;
        let mut job = session.prepare_save(Some(target.clone()))?;
        if job.container.is_none()
            && let Some(format) = self.target_container_format(&target)
        {
            job.references = referenced_attachments(session.document());
            job.container = Some(self.prepare_container_target(
                session.resource_root(),
                &job.references,
                &target,
                format,
            )?);
        }
        let receipt = self.write(&job)?;
        session.complete_save(receipt)
    }

    /// Absolute target for Save As: an existing file resolves to its
    /// canonical path (following links); a new file is placed in the
    /// canonical parent directory, which must exist.
    pub fn resolve_target(&self, path: &Path) -> Result<PathBuf, PersistError> {
        match self.fs.canonicalize(path) {
            Ok(canonical) => return Ok(canonical),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(PersistError::io(path, e, None)),
        }
        let Some(name) = path.file_name() else {
            return Err(PersistError::IsDirectory {
                path: path.to_path_buf(),
            });
        };
        let parent = match path.parent() {
            Some(p) if !p.as_os_str().is_empty() => p,
            _ => Path::new("."),
        };
        let dir = self
            .fs
            .canonicalize(parent)
            .map_err(|e| PersistError::io(parent, e, None))?;
        Ok(dir.join(name))
    }

    /// Step 2 of the save: write lock, `.~` temporary copy in the target
    /// directory, `sync_all`, atomic replace, read-back verification.
    ///
    /// On failure the target keeps its previous content. A complete
    /// temporary copy whose replace failed is kept and reported through
    /// [`PersistError::kept_temp`]; incomplete copies are removed.
    pub fn write(&self, job: &SaveJob) -> Result<SaveReceipt, PersistError> {
        self.write_inner(job, None)
    }

    /// [`write`](Self::write) that refuses to replace a file whose content
    /// no longer matches `expected` (used by autosave). The check runs after
    /// the temporary copy is complete, right before the replace; on a
    /// mismatch the temporary copy is removed, the file is left untouched and
    /// the result is [`PersistError::DiskChanged`].
    pub fn write_guarded(
        &self,
        job: &SaveJob,
        expected: &DiskBaseline,
    ) -> Result<SaveReceipt, PersistError> {
        self.write_inner(job, Some(expected))
    }

    pub(crate) fn write_inner(
        &self,
        job: &SaveJob,
        expected: Option<&DiskBaseline>,
    ) -> Result<SaveReceipt, PersistError> {
        if let Some(binding) = &job.container {
            return self.write_container(job, binding, expected);
        }
        let target = job.target.as_path();
        let _guard = self.locks.lock(target);
        let (Some(dir), Some(name)) = (target.parent(), target.file_name()) else {
            return Err(PersistError::NotFound {
                path: target.to_path_buf(),
            });
        };
        let existing = match self.fs.stat(target) {
            Ok(stat) if stat.is_dir => {
                return Err(PersistError::IsDirectory {
                    path: target.to_path_buf(),
                });
            }
            Ok(stat) => {
                let denied = |path: &Path| PersistError::ReadOnly {
                    path: path.to_path_buf(),
                };
                if stat.read_only {
                    return Err(denied(target));
                }
                match self.fs.check_writable(target) {
                    Ok(()) => {}
                    Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
                        return Err(denied(target));
                    }
                    Err(e) => return Err(PersistError::io(target, e, None)),
                }
                Some(stat)
            }
            // Deleted externally (or a new file): recreated at the path.
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(PersistError::io(target, e, None)),
        };
        let prefix = format!(".~{}.", name.to_string_lossy());
        let temp = self
            .fs
            .write_temp(
                dir,
                &prefix,
                &job.bytes,
                existing.as_ref().map(|s| &s.permissions),
            )
            .map_err(|e| PersistError::io(target, e, None))?;
        if let Some(expected) = expected {
            let status = check_disk(&self.fs, target, expected);
            if !matches!(status, Ok(DiskStatus::Unchanged)) {
                let _ = self.fs.remove(&temp);
                return Err(match status {
                    Err(e) => e,
                    Ok(_) => PersistError::DiskChanged {
                        path: target.to_path_buf(),
                    },
                });
            }
        }
        if let Err(e) = self.fs.replace(&temp, target) {
            return Err(PersistError::io(target, e, Some(temp)));
        }
        let written = self
            .fs
            .read(target)
            .map_err(|e| PersistError::io(target, e, None))?;
        if written != job.bytes {
            return Err(PersistError::VerifyFailed {
                path: target.to_path_buf(),
            });
        }
        let stat = self.fs.stat(target).ok();
        Ok(SaveReceipt {
            document: job.document,
            epoch: job.epoch,
            revision: job.revision,
            path: target.to_path_buf(),
            baseline: DiskBaseline::new(&job.bytes, stat.as_ref()),
            fingerprint: job.fingerprint,
            container: None,
        })
    }

    /// Compares the session's file on disk with its baseline (content hash,
    /// never the timestamp alone). Untitled sessions report `None`.
    ///
    /// A `.textbundle` compares its body member; a `.textpack` does not take
    /// part in external-modification detection and always reports
    /// [`DiskStatus::Unchanged`].
    pub fn check_disk(&self, session: &Session) -> Result<Option<DiskStatus>, PersistError> {
        let (Some(path), Some(baseline)) = (session.text_source(), session.baseline.as_ref())
        else {
            return Ok(None);
        };
        if session
            .container
            .as_ref()
            .is_some_and(|c| c.format() == ContainerFormat::TextPack)
        {
            return Ok(Some(DiskStatus::Unchanged));
        }
        check_disk(&self.fs, path, baseline).map(Some)
    }
}

/// A file name for the save dialog of an untitled document: `stem` (the
/// localized "Untitled") plus the Preferences "Default file type" extension
/// (`docs/design/workspace.md#file-types`).
#[must_use]
pub fn suggested_file_name(stem: &str, prefs: &Preferences) -> String {
    let ext = prefs.file.default_extension.trim();
    if ext.is_empty() || ext == "." {
        stem.to_owned()
    } else if ext.starts_with('.') {
        format!("{stem}{ext}")
    } else {
        format!("{stem}.{ext}")
    }
}

/// Serializes writes to the same path within the application.
#[derive(Debug, Default)]
struct PathLocks {
    busy: Mutex<HashSet<PathBuf>>,
    released: Condvar,
}

impl PathLocks {
    fn lock(&self, path: &Path) -> PathGuard<'_> {
        let mut busy = self.busy.lock().unwrap_or_else(PoisonError::into_inner);
        while busy.contains(path) {
            busy = self
                .released
                .wait(busy)
                .unwrap_or_else(PoisonError::into_inner);
        }
        busy.insert(path.to_path_buf());
        PathGuard {
            locks: self,
            path: path.to_path_buf(),
        }
    }
}

struct PathGuard<'a> {
    locks: &'a PathLocks,
    path: PathBuf,
}

impl Drop for PathGuard<'_> {
    fn drop(&mut self) {
        let mut busy = self
            .locks
            .busy
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        busy.remove(&self.path);
        self.locks.released.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn path_lock_serializes_same_path() {
        let locks = Arc::new(PathLocks::default());
        let inside = Arc::new(AtomicUsize::new(0));
        let max = Arc::new(AtomicUsize::new(0));
        let handles: Vec<_> = (0..4)
            .map(|_| {
                let (locks, inside, max) = (locks.clone(), inside.clone(), max.clone());
                std::thread::spawn(move || {
                    for _ in 0..50 {
                        let _g = locks.lock(Path::new("a.md"));
                        let now = inside.fetch_add(1, Ordering::SeqCst) + 1;
                        max.fetch_max(now, Ordering::SeqCst);
                        std::thread::yield_now();
                        inside.fetch_sub(1, Ordering::SeqCst);
                    }
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
        assert_eq!(max.load(Ordering::SeqCst), 1);
        // A different path is independent.
        let _a = locks.lock(Path::new("a.md"));
        let _b = locks.lock(Path::new("b.md"));
    }

    #[test]
    fn suggested_name_uses_default_extension() {
        let mut prefs = Preferences::default();
        assert_eq!(suggested_file_name("Untitled", &prefs), "Untitled.md");
        prefs.file.default_extension = "markdown".into();
        assert_eq!(suggested_file_name("Untitled", &prefs), "Untitled.markdown");
    }
}
