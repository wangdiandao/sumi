//! Typed persistence errors with stable codes
//! (`docs/design/workspace.md#errors-subscriptions`).

use std::io;
use std::path::{Path, PathBuf};
use sumi_document::TransactionError;
use sumi_text::{EncodeError, SerializeError};

/// A failed open, save, disk check or draft operation.
///
/// Every error carries a stable [`code`](Self::code), a localizable
/// [`message_key`](Self::message_key) and whether a plain retry can succeed
/// ([`retryable`](Self::retryable)). Details hold paths and the offending
/// character only, never document text or underlying exception objects.
#[derive(Debug, thiserror::Error)]
pub enum PersistError {
    /// The path (or its parent directory) does not exist.
    #[error("file not found: {}", path.display())]
    NotFound {
        /// Path that was not found.
        path: PathBuf,
    },
    /// The path is a directory, not a file.
    #[error("path is a directory: {}", path.display())]
    IsDirectory {
        /// Offending path.
        path: PathBuf,
    },
    /// The operating system denied access.
    #[error("permission denied: {}", path.display())]
    PermissionDenied {
        /// Offending path.
        path: PathBuf,
        /// Complete temporary copy left next to the target, if any.
        kept_temp: Option<PathBuf>,
    },
    /// The target file is read-only on disk; saving fails and Save As is
    /// suggested (`docs/design/interface.md#read-only-mode`).
    #[error("file is read-only: {}", path.display())]
    ReadOnly {
        /// Offending path.
        path: PathBuf,
    },
    /// The volume is full.
    #[error("disk full while writing {}", path.display())]
    DiskFull {
        /// Target path.
        path: PathBuf,
        /// Complete temporary copy left next to the target, if any.
        kept_temp: Option<PathBuf>,
    },
    /// A character cannot be represented in the file encoding; nothing was
    /// written (`docs/design/document.md#save-rules`).
    #[error(transparent)]
    Unencodable(#[from] EncodeError),
    /// Composition input or a dedicated editing surface is not committed yet
    /// (`docs/design/document.md#content-ready-barriers`).
    #[error("editing surface text is not committed")]
    BarrierPending,
    /// The document is untitled; the caller must ask for a target (Save As).
    #[error("document has no path")]
    NoPath,
    /// The bytes read back after the replace differ from the bytes written.
    #[error("read-back verification failed for {}", path.display())]
    VerifyFailed {
        /// Target path.
        path: PathBuf,
    },
    /// The file on disk no longer matches the session's baseline (changed or
    /// deleted by another program); a guarded write (autosave) left it
    /// untouched (`docs/design/workspace.md#external-modification`).
    #[error("file changed on disk: {}", path.display())]
    DiskChanged {
        /// Target path.
        path: PathBuf,
    },
    /// The document rejected a whole-text replacement (reload, recovery).
    #[error(transparent)]
    Transaction(#[from] TransactionError),
    /// A `.textbundle` / `.textpack` operation failed (missing body, unsafe
    /// or invalid archive, container I/O).
    #[error("container {}: {}", .0.path.display(), .0.message)]
    Container(crate::ContainerError),
    /// A save result does not belong to the document's current session.
    #[error("save result belongs to another document session")]
    StaleJob,
    /// Any other I/O failure.
    #[error("I/O error on {}: {source}", path.display())]
    Io {
        /// Path involved.
        path: PathBuf,
        /// Complete temporary copy left next to the target, if any.
        kept_temp: Option<PathBuf>,
        /// Underlying error.
        #[source]
        source: io::Error,
    },
}

impl PersistError {
    /// Stable error code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotFound { .. } => "persist.not_found",
            Self::IsDirectory { .. } => "persist.is_directory",
            Self::PermissionDenied { .. } => "persist.permission_denied",
            Self::ReadOnly { .. } => "persist.read_only",
            Self::DiskFull { .. } => "persist.disk_full",
            Self::Unencodable(_) => EncodeError::CODE,
            Self::BarrierPending => "persist.barrier_pending",
            Self::NoPath => "persist.no_path",
            Self::VerifyFailed { .. } => "persist.verify_failed",
            Self::DiskChanged { .. } => "persist.disk_changed",
            Self::Transaction(e) => e.code(),
            Self::Container(e) => e.code,
            Self::StaleJob => "persist.stale_job",
            Self::Io { .. } => "persist.io",
        }
    }

    /// Localization key of the user-facing message.
    #[must_use]
    pub fn message_key(&self) -> &'static str {
        match self {
            Self::NotFound { .. } => "persist.error.not_found",
            Self::IsDirectory { .. } => "persist.error.is_directory",
            Self::PermissionDenied { .. } => "persist.error.permission_denied",
            Self::ReadOnly { .. } => "persist.error.read_only",
            Self::DiskFull { .. } => "persist.error.disk_full",
            Self::Unencodable(_) => "persist.error.unencodable",
            Self::BarrierPending => "persist.error.barrier_pending",
            Self::NoPath => "persist.error.no_path",
            Self::VerifyFailed { .. } => "persist.error.verify_failed",
            Self::DiskChanged { .. } => "persist.error.disk_changed",
            Self::Transaction(_) => "persist.error.transaction",
            Self::Container(_) => "persist.error.container",
            Self::StaleJob => "persist.error.stale_job",
            Self::Io { .. } => "persist.error.io",
        }
    }

    /// Whether retrying the same operation unchanged may succeed (the save
    /// failure banner offers Retry / Save As either way).
    #[must_use]
    pub fn retryable(&self) -> bool {
        match self {
            Self::DiskFull { .. }
            | Self::PermissionDenied { .. }
            | Self::BarrierPending
            | Self::VerifyFailed { .. }
            | Self::Io { .. } => true,
            Self::NotFound { .. }
            | Self::IsDirectory { .. }
            | Self::ReadOnly { .. }
            | Self::Unencodable(_)
            | Self::NoPath
            | Self::DiskChanged { .. }
            | Self::Transaction(_)
            | Self::Container(_)
            | Self::StaleJob => false,
        }
    }

    /// The complete `.~` temporary copy kept next to the target after a
    /// failed replace (`docs/design/workspace.md#explicit-save-flow`).
    #[must_use]
    pub fn kept_temp(&self) -> Option<&Path> {
        match self {
            Self::DiskFull { kept_temp, .. }
            | Self::PermissionDenied { kept_temp, .. }
            | Self::Io { kept_temp, .. } => kept_temp.as_deref(),
            _ => None,
        }
    }

    /// Maps an I/O error on `path` to a typed error.
    pub(crate) fn io(path: &Path, source: io::Error, kept_temp: Option<PathBuf>) -> Self {
        let path = path.to_path_buf();
        match source.kind() {
            io::ErrorKind::NotFound => Self::NotFound { path },
            io::ErrorKind::PermissionDenied => Self::PermissionDenied { path, kept_temp },
            io::ErrorKind::IsADirectory => Self::IsDirectory { path },
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => {
                Self::DiskFull { path, kept_temp }
            }
            _ => Self::Io {
                path,
                kept_temp,
                source,
            },
        }
    }
}

impl From<SerializeError> for PersistError {
    fn from(err: SerializeError) -> Self {
        match err {
            SerializeError::Unencodable(e) => Self::Unencodable(e),
        }
    }
}
