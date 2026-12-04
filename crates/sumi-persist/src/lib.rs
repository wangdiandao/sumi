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
//! Autosave, draft backup and the external-modification flow build on these
//! pieces and are not part of this crate yet. Everything here is headless.

mod baseline;
mod error;
mod fs;
mod load;
mod save;

pub use baseline::{ContentHash, DiskBaseline, DiskStatus, check_disk};
pub use error::PersistError;
pub use fs::{FileIdentity, FileStat, FileSystem, StdFs};
pub use load::{
    FileInfo, LARGE_FILE_BYTES, LoadOptions, LoadWarning, LoadedFile, line_ending, load_file,
};
pub use save::{Persistence, SaveJob, SaveReceipt, Session, suggested_file_name};
