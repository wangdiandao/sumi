//! The file-system boundary used by persistence.
//!
//! Persistence touches files only through [`FileSystem`], which keeps the
//! save flow testable with injected faults. [`StdFs`] is the real
//! implementation on top of `std::fs` and `tempfile`.

use std::fs::{self, OpenOptions, Permissions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Platform identity of a file (device + inode on Unix).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FileIdentity {
    /// Device (volume) number.
    pub device: u64,
    /// Inode (file index) number.
    pub inode: u64,
}

/// Metadata of an existing path.
#[derive(Debug, Clone)]
pub struct FileStat {
    /// Whether the path is a directory.
    pub is_dir: bool,
    /// Size in bytes.
    pub len: u64,
    /// Last modification time, when the platform reports one.
    pub modified: Option<SystemTime>,
    /// Read-only permission bits / attribute.
    pub read_only: bool,
    /// File identity, when the platform exposes one without extra APIs
    /// (`None` on Windows).
    pub identity: Option<FileIdentity>,
    /// Permissions, copied onto the replacement file when saving.
    pub permissions: Permissions,
}

/// File operations needed by open, save and disk checks.
pub trait FileSystem: Send + Sync {
    /// Reads the whole file.
    fn read(&self, path: &Path) -> io::Result<Vec<u8>>;
    /// Returns metadata, following symbolic links.
    fn stat(&self, path: &Path) -> io::Result<FileStat>;
    /// Resolves an existing path to its canonical absolute form.
    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf>;
    /// Fails with `PermissionDenied` when the existing file at `path` cannot
    /// be opened for writing. Must not modify the file.
    fn check_writable(&self, path: &Path) -> io::Result<()>;
    /// Creates a new file in `dir` whose name starts with `prefix`, writes
    /// `bytes`, applies `permissions`, flushes it to disk (`sync_all`) and
    /// returns its path. On failure nothing is left behind.
    fn write_temp(
        &self,
        dir: &Path,
        prefix: &str,
        bytes: &[u8],
        permissions: Option<&Permissions>,
    ) -> io::Result<PathBuf>;
    /// Atomically replaces `target` with `temp` (same directory).
    fn replace(&self, temp: &Path, target: &Path) -> io::Result<()>;
    /// Removes a file.
    fn remove(&self, path: &Path) -> io::Result<()>;
    /// Creates `path` and any missing parent directories.
    fn create_dir_all(&self, path: &Path) -> io::Result<()>;
    /// Creates or truncates the file at `path`, writes `bytes` and flushes it
    /// to disk (`sync_all`). A failure may leave a partial file behind; the
    /// caller owns its cleanup.
    fn write_file(&self, path: &Path, bytes: &[u8]) -> io::Result<()>;
    /// Removes an empty directory (never recursive).
    fn remove_dir(&self, path: &Path) -> io::Result<()>;
}

impl<T: FileSystem + ?Sized> FileSystem for std::sync::Arc<T> {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        (**self).read(path)
    }
    fn stat(&self, path: &Path) -> io::Result<FileStat> {
        (**self).stat(path)
    }
    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        (**self).canonicalize(path)
    }
    fn check_writable(&self, path: &Path) -> io::Result<()> {
        (**self).check_writable(path)
    }
    fn write_temp(
        &self,
        dir: &Path,
        prefix: &str,
        bytes: &[u8],
        permissions: Option<&Permissions>,
    ) -> io::Result<PathBuf> {
        (**self).write_temp(dir, prefix, bytes, permissions)
    }
    fn replace(&self, temp: &Path, target: &Path) -> io::Result<()> {
        (**self).replace(temp, target)
    }
    fn remove(&self, path: &Path) -> io::Result<()> {
        (**self).remove(path)
    }
    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        (**self).create_dir_all(path)
    }
    fn write_file(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        (**self).write_file(path, bytes)
    }
    fn remove_dir(&self, path: &Path) -> io::Result<()> {
        (**self).remove_dir(path)
    }
}

/// The real file system.
#[derive(Debug, Clone, Copy, Default)]
pub struct StdFs;

impl FileSystem for StdFs {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        fs::read(path)
    }

    fn stat(&self, path: &Path) -> io::Result<FileStat> {
        let meta = fs::metadata(path)?;
        Ok(FileStat {
            is_dir: meta.is_dir(),
            len: meta.len(),
            modified: meta.modified().ok(),
            read_only: meta.permissions().readonly(),
            identity: identity(&meta),
            permissions: meta.permissions(),
        })
    }

    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        fs::canonicalize(path).map(simplify)
    }

    fn check_writable(&self, path: &Path) -> io::Result<()> {
        OpenOptions::new().write(true).open(path).map(drop)
    }

    fn write_temp(
        &self,
        dir: &Path,
        prefix: &str,
        bytes: &[u8],
        permissions: Option<&Permissions>,
    ) -> io::Result<PathBuf> {
        let mut builder = tempfile::Builder::new();
        builder.prefix(prefix);
        #[cfg(unix)]
        if permissions.is_none() {
            use std::os::unix::fs::PermissionsExt;
            // A brand-new file gets the usual umask-filtered mode instead of
            // tempfile's private 0600.
            builder.permissions(Permissions::from_mode(0o666));
        }
        let mut file = builder.tempfile_in(dir)?;
        file.write_all(bytes)?;
        if let Some(permissions) = permissions {
            file.as_file().set_permissions(permissions.clone())?;
        }
        file.as_file().sync_all()?;
        let (_, path) = file.keep().map_err(|e| e.error)?;
        Ok(path)
    }

    fn replace(&self, temp: &Path, target: &Path) -> io::Result<()> {
        fs::rename(temp, target)?;
        #[cfg(unix)]
        if let Some(dir) = target.parent() {
            // Persist the directory entry; some file systems reject fsync on
            // directories, which does not invalidate the completed rename.
            if let Ok(dir) = fs::File::open(dir) {
                let _ = dir.sync_all();
            }
        }
        Ok(())
    }

    fn remove(&self, path: &Path) -> io::Result<()> {
        fs::remove_file(path)
    }

    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        fs::create_dir_all(path)
    }

    fn write_file(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        let mut file = fs::File::create(path)?;
        file.write_all(bytes)?;
        file.sync_all()
    }

    fn remove_dir(&self, path: &Path) -> io::Result<()> {
        fs::remove_dir(path)
    }
}

#[cfg(unix)]
fn identity(meta: &fs::Metadata) -> Option<FileIdentity> {
    use std::os::unix::fs::MetadataExt;
    Some(FileIdentity {
        device: meta.dev(),
        inode: meta.ino(),
    })
}

#[cfg(not(unix))]
fn identity(_meta: &fs::Metadata) -> Option<FileIdentity> {
    None
}

/// Drops the Windows verbatim prefix (`\\?\C:\…`) for ordinary drive paths
/// so canonical paths stay readable and comparable with user input.
fn simplify(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    if let Some(rest) = path.to_str().and_then(|s| s.strip_prefix(r"\\?\")) {
        let bytes = rest.as_bytes();
        let drive = bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && bytes[2] == b'\\';
        if drive && rest.len() < 260 {
            return PathBuf::from(rest);
        }
    }
    path
}
