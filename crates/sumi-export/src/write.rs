//! Export write safety (`docs/design/export.md#export-write-safety`).
//!
//! Every built-in export writes to a temporary file in the target's
//! directory, flushes it (`sync_all`) and atomically replaces the target only
//! after the whole output exists. A failed or cancelled export never deletes
//! or truncates an existing target with the same name, and never leaves a
//! half-written file posing as a completed export. External converters
//! (Pandoc, custom commands with a file target) write into a [`Staging`] file
//! that is promoted the same way only after their exit status was checked.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use tempfile::NamedTempFile;

use crate::cancel::CancelToken;
use crate::error::ExportError;

fn write_err(path: &Path, source: io::Error) -> ExportError {
    ExportError::Write {
        path: path.to_path_buf(),
        source,
    }
}

fn parent_dir(target: &Path) -> &Path {
    match target.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    }
}

/// A temporary file next to the target, removed on drop unless promoted.
#[derive(Debug)]
pub struct Staging {
    temp: NamedTempFile,
    target: PathBuf,
}

impl Staging {
    /// Creates an empty staging file in the target's directory, keeping the
    /// target's extension (converters infer the format from it).
    ///
    /// # Errors
    ///
    /// [`ExportError::Write`] when the directory is not writable.
    pub fn new(target: &Path) -> Result<Self, ExportError> {
        let dir = parent_dir(target);
        let suffix = target
            .extension()
            .map(|e| format!(".{}", e.to_string_lossy()))
            .unwrap_or_default();
        let temp = tempfile::Builder::new()
            .prefix(".sumi-export-")
            .suffix(&suffix)
            .tempfile_in(dir)
            .map_err(|e| write_err(target, e))?;
        Ok(Self {
            temp,
            target: target.to_path_buf(),
        })
    }

    /// Path of the staging file (pass it to the converter as the output).
    #[must_use]
    pub fn path(&self) -> &Path {
        self.temp.path()
    }

    /// The final target.
    #[must_use]
    pub fn target(&self) -> &Path {
        &self.target
    }

    /// Writes `bytes` into the staging file and flushes it to disk.
    ///
    /// # Errors
    ///
    /// [`ExportError::Write`].
    pub fn write_all(&mut self, bytes: &[u8]) -> Result<(), ExportError> {
        let f = self.temp.as_file_mut();
        f.write_all(bytes)
            .and_then(|()| f.sync_all())
            .map_err(|e| write_err(&self.target, e))
    }

    /// Size of the staging file as written by a converter.
    ///
    /// # Errors
    ///
    /// [`ExportError::Write`] when it cannot be inspected.
    pub fn len(&self) -> Result<u64, ExportError> {
        fs::metadata(self.temp.path())
            .map(|m| m.len())
            .map_err(|e| write_err(&self.target, e))
    }

    /// Whether the staging file is empty.
    ///
    /// # Errors
    ///
    /// [`ExportError::Write`] when it cannot be inspected.
    pub fn is_empty(&self) -> Result<bool, ExportError> {
        self.len().map(|n| n == 0)
    }

    /// Atomically replaces the target with the staging file. Checks the
    /// cancellation token one last time before the replace.
    ///
    /// # Errors
    ///
    /// [`ExportError::Cancelled`] or [`ExportError::Write`]; the existing
    /// target is untouched in both cases and the staging file is removed.
    pub fn promote(self, cancel: &CancelToken) -> Result<PathBuf, ExportError> {
        cancel.check()?;
        // Flush data written by an external process too.
        if let Ok(f) = fs::OpenOptions::new().write(true).open(self.temp.path()) {
            let _ = f.sync_all();
        }
        let target = self.target;
        self.temp
            .persist(&target)
            .map_err(|e| write_err(&target, e.error))?;
        Ok(target)
    }
}

/// Writes `bytes` to `target` atomically (temp file → `sync_all` → rename).
///
/// # Errors
///
/// [`ExportError::Cancelled`] or [`ExportError::Write`]; the existing target
/// is left unchanged.
pub fn write_atomic(
    target: &Path,
    bytes: &[u8],
    cancel: &CancelToken,
) -> Result<PathBuf, ExportError> {
    cancel.check()?;
    let mut s = Staging::new(target)?;
    s.write_all(bytes)?;
    s.promote(cancel)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_atomically() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let t = dir.path().join("out.html");
        fs::write(&t, b"old")?;
        write_atomic(&t, b"new", &CancelToken::new())?;
        assert_eq!(fs::read(&t)?, b"new");
        assert_eq!(fs::read_dir(dir.path())?.count(), 1, "no temp files left");
        Ok(())
    }

    #[test]
    fn x09_cancel_before_replace_keeps_old_target() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let t = dir.path().join("out.pdf");
        fs::write(&t, b"old")?;
        let cancel = CancelToken::new();
        let mut s = Staging::new(&t)?;
        s.write_all(b"partial")?;
        cancel.cancel();
        assert!(matches!(s.promote(&cancel), Err(ExportError::Cancelled)));
        assert_eq!(fs::read(&t)?, b"old");
        assert_eq!(fs::read_dir(dir.path())?.count(), 1, "staging removed");
        Ok(())
    }

    #[test]
    fn x09_failed_replace_keeps_old_target() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        // The target is a non-empty directory: the replace fails.
        let t = dir.path().join("out.png");
        fs::create_dir(&t)?;
        fs::write(t.join("keep"), b"x")?;
        let r = write_atomic(&t, b"img", &CancelToken::new());
        assert!(matches!(r, Err(ExportError::Write { .. })), "{r:?}");
        assert_eq!(fs::read(t.join("keep"))?, b"x");
        assert_eq!(fs::read_dir(dir.path())?.count(), 1);
        // Missing directory: error, nothing created.
        let r = write_atomic(
            &dir.path().join("no/such/x.html"),
            b"x",
            &CancelToken::new(),
        );
        assert!(matches!(r, Err(ExportError::Write { .. })));
        Ok(())
    }

    #[test]
    fn staging_keeps_extension() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let s = Staging::new(&dir.path().join("a.docx"))?;
        assert_eq!(s.path().extension().and_then(|e| e.to_str()), Some("docx"));
        assert!(s.is_empty()?);
        Ok(())
    }
}
