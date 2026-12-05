//! Persistence for Sumi: opening files, "File → New", explicit save and
//! Save As, atomic writes and disk baselines
//! (`docs/design/workspace.md#saving-autosave-recovery-external-conflicts`).
//!
//! - **Open** decodes bytes with BOM / UTF-8 / detection or a forced encoding,
//!   records the [`FileInfo`] and a SHA-256 [`DiskBaseline`].
//! - **Save** serializes with the document's encoding, BOM, line endings and
//!   final-newline setting; unencodable characters fail before any I/O. The
//!   bytes go to a same-directory `.~` temporary file, are flushed with
//!   `sync_all`, atomically replace the target and are read back and
//!   compared. Only then is the unsaved marker cleared.
//! - **Disk checks** compare content hashes; a timestamp alone never proves
//!   equality.
//!
//! - **Autosave and draft backup** ([`BackupScheduler`],
//!   [`Persistence::run_backup_task`], [`DraftStore`]): a pure scheduling
//!   state machine driven by the application's clock (1000 ms outer delay +
//!   idle, at most 10000 ms; every 10 minutes), a guarded autosave that never
//!   overwrites an externally changed file, and atomic draft backups with a
//!   manifest in the user-data drafts directory.
//! - **Close and quit** ([`close_decision`], [`close_action`],
//!   [`settle_draft`], [`QuitFlow`]): pure decisions; the application shows
//!   the dialogs.
//! - **External modification** ([`Persistence::check_external`],
//!   [`Session::apply_reload`]): silent reload without unsaved content,
//!   confirmation with it; reloads are undoable.
//! - **Recovery** ([`DraftStore::recoverable`], [`DraftStore::recover`]):
//!   drafts left by an abnormal exit reopen as unsaved untitled documents.
//! - **Temporary resources** ([`TempRegistry`]): manifest-based cleanup.
//!
//! - **Portable containers** ([`ContainerIo`], [`Persistence::with_containers`]):
//!   `.textbundle` / `.textpack` documents whose path is the container and
//!   whose text is the body member.
//!
//! Timers, idle callbacks and file watching belong to the application,
//! which feeds events into these APIs. Everything here is headless.

mod autosave;
mod baseline;
mod close;
mod container;
mod drafts;
mod error;
mod external;
mod fs;
mod load;
mod recovery;
mod save;
mod schedule;
mod temp;

pub use autosave::{AutosaveOutcome, TaskReport, autosave_enabled, save_on_switch};
pub use baseline::{ContentHash, DiskBaseline, DiskStatus, check_disk};
pub use close::{
    CloseAction, CloseDecision, QuitFlow, QuitStep, SaveChoice, WindowClose, close_action,
    close_decision, last_window_close_quits, settle_draft,
};
pub use container::{
    ContainerBinding, ContainerError, ContainerFormat, ContainerIo, ContainerSupport, UnpackedPack,
    referenced_attachments,
};
pub use drafts::{
    DRAFT_MANIFEST_FILE, DraftClock, DraftEntry, DraftMeta, DraftScroll, DraftStartup, DraftStatus,
    DraftStore, DraftWrite,
};
pub use error::PersistError;
pub use external::{DiskReload, ExternalChange, ReloadPolicy, ReloadResult, reload_policy};
pub use fs::{FileIdentity, FileStat, FileSystem, StdFs};
pub use load::{
    FileInfo, LARGE_FILE_BYTES, LoadOptions, LoadWarning, LoadedFile, line_ending, load_file,
};
pub use recovery::RecoveredDraft;
pub use save::{Persistence, SaveJob, SaveReceipt, Session, suggested_file_name};
pub use schedule::{
    BACKUP_DELAY_MS, BACKUP_MAX_DELAY_MS, BackupScheduler, BackupTask, PERIODIC_BACKUP_MS,
};
pub use temp::{TEMP_MANIFEST_FILE, TempCleanup, TempJob, TempKind, TempRegistry};
