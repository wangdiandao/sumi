//! Disk baseline: what the file looked like at the last read or write
//! (`DiskBaseline` in `docs/design/document.md#core-records`).

use crate::error::PersistError;
use crate::fs::{FileIdentity, FileStat, FileSystem};
use sha2::{Digest, Sha256};
use std::fmt;
use std::io;
use std::path::Path;
use std::time::SystemTime;

/// SHA-256 of file bytes.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct ContentHash([u8; 32]);

impl ContentHash {
    /// Hashes `bytes`.
    #[must_use]
    pub fn of(bytes: &[u8]) -> Self {
        Self(Sha256::digest(bytes).into())
    }

    /// Raw digest.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl fmt::Debug for ContentHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ContentHash(")?;
        for b in &self.0[..8] {
            write!(f, "{b:02x}")?;
        }
        write!(f, "…)")
    }
}

/// The file as last read or successfully written by this session.
///
/// [`byte_hash`](Self::byte_hash) decides content equality; the modification
/// time alone never proves the file is unchanged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskBaseline {
    /// SHA-256 of the file bytes.
    pub byte_hash: ContentHash,
    /// Size in bytes.
    pub size: u64,
    /// Modification time reported after the read / write.
    pub modified_time: Option<SystemTime>,
    /// File identity (Unix device + inode).
    pub file_identity: Option<FileIdentity>,
}

impl DiskBaseline {
    /// Baseline for `bytes` read from or written to a file with `stat`.
    #[must_use]
    pub fn new(bytes: &[u8], stat: Option<&FileStat>) -> Self {
        Self {
            byte_hash: ContentHash::of(bytes),
            size: bytes.len() as u64,
            modified_time: stat.and_then(|s| s.modified),
            file_identity: stat.and_then(|s| s.identity),
        }
    }
}

/// Result of comparing the file on disk with a baseline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiskStatus {
    /// Same bytes as the baseline (a changed timestamp alone is ignored).
    Unchanged,
    /// The bytes differ from the baseline.
    Modified,
    /// The file no longer exists.
    Missing,
}

/// Compares the file at `path` with `baseline` by size and content hash.
///
/// This is the check only; watching and the reload / conflict flow are
/// separate (`docs/design/workspace.md#external-modification`).
pub fn check_disk(
    fs: &dyn FileSystem,
    path: &Path,
    baseline: &DiskBaseline,
) -> Result<DiskStatus, PersistError> {
    let stat = match fs.stat(path) {
        Ok(stat) => stat,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(DiskStatus::Missing),
        Err(e) => return Err(PersistError::io(path, e, None)),
    };
    if stat.is_dir {
        return Ok(DiskStatus::Modified);
    }
    if stat.len != baseline.size {
        return Ok(DiskStatus::Modified);
    }
    let bytes = match fs.read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(DiskStatus::Missing),
        Err(e) => return Err(PersistError::io(path, e, None)),
    };
    if bytes.len() as u64 == baseline.size && ContentHash::of(&bytes) == baseline.byte_hash {
        Ok(DiskStatus::Unchanged)
    } else {
        Ok(DiskStatus::Modified)
    }
}
