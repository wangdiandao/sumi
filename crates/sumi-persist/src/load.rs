//! Opening files: bytes → text, format, file info and disk baseline
//! (`docs/design/document.md#save-rules`, `docs/design/workspace.md#file-types`).

use crate::baseline::DiskBaseline;
use crate::error::PersistError;
use crate::fs::FileSystem;
use std::path::{Path, PathBuf};
use sumi_config::Preferences;
use sumi_config::prefs::LineEndingPref;
use sumi_text::{FileFormat, LineEnding, TextEncoding, load_text};

/// Files above this size open in "file too large" mode
/// (`docs/design/quality.md#resource-budgets`: "about 2 MB").
pub const LARGE_FILE_BYTES: u64 = 2 * 1024 * 1024;

/// How to decode a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoadOptions {
    /// Forced encoding ("File → Reopen with Encoding"); `None` = Auto.
    pub encoding: Option<TextEncoding>,
    /// Line ending used for new lines in a file that has no line break yet.
    pub fallback_line_ending: LineEnding,
}

impl LoadOptions {
    /// Auto encoding detection and the Preferences default line ending.
    #[must_use]
    pub fn from_prefs(prefs: &Preferences) -> Self {
        Self {
            encoding: None,
            fallback_line_ending: line_ending(prefs.editor.default_line_ending),
        }
    }

    /// The same options with a forced encoding.
    #[must_use]
    pub fn with_encoding(mut self, encoding: Option<TextEncoding>) -> Self {
        self.encoding = encoding;
        self
    }
}

/// Maps the line-ending preference onto the text layer.
#[must_use]
pub fn line_ending(pref: LineEndingPref) -> LineEnding {
    match pref {
        LineEndingPref::Crlf => LineEnding::Crlf,
        LineEndingPref::Lf => LineEnding::Lf,
    }
}

/// `FileInfo` record (`docs/design/document.md#core-records`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileInfo {
    /// Canonical path; `None` means an untitled document.
    pub canonical_path: Option<PathBuf>,
    /// Encoding, BOM, line endings and final-newline attribute.
    pub format: FileFormat,
    /// Whether the file is read-only on disk (saving fails and suggests
    /// Save As; editing is still allowed).
    pub read_only: bool,
}

/// A non-fatal condition found while opening.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadWarning {
    /// The file exceeds [`LARGE_FILE_BYTES`]: enter "file too large" mode and
    /// suggest Source Code Mode. The content is never truncated.
    LargeFile {
        /// Size in bytes.
        size: u64,
    },
    /// Malformed byte sequences were replaced with U+FFFD while decoding;
    /// the user should reopen with another encoding before saving.
    MalformedBytes {
        /// Encoding used for decoding.
        encoding: &'static str,
    },
}

impl LoadWarning {
    /// Stable code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::LargeFile { .. } => "persist.large_file",
            Self::MalformedBytes { .. } => "persist.malformed_bytes",
        }
    }

    /// Localization key.
    #[must_use]
    pub fn message_key(&self) -> &'static str {
        match self {
            Self::LargeFile { .. } => "persist.warning.large_file",
            Self::MalformedBytes { .. } => "persist.warning.malformed_bytes",
        }
    }
}

/// Result of opening a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedFile {
    /// LF-normalized text.
    pub text: String,
    /// File info.
    pub info: FileInfo,
    /// Disk baseline of the bytes read.
    pub baseline: DiskBaseline,
    /// Non-fatal conditions.
    pub warnings: Vec<LoadWarning>,
}

/// Reads and decodes the file at `path`.
pub fn load_file(
    fs: &dyn FileSystem,
    path: &Path,
    options: &LoadOptions,
) -> Result<LoadedFile, PersistError> {
    let canonical = fs
        .canonicalize(path)
        .map_err(|e| PersistError::io(path, e, None))?;
    let stat = fs
        .stat(&canonical)
        .map_err(|e| PersistError::io(&canonical, e, None))?;
    if stat.is_dir {
        return Err(PersistError::IsDirectory { path: canonical });
    }
    let bytes = fs
        .read(&canonical)
        .map_err(|e| PersistError::io(&canonical, e, None))?;
    let loaded = load_text(&bytes, options.encoding, options.fallback_line_ending);
    let mut warnings = Vec::new();
    if bytes.len() as u64 > LARGE_FILE_BYTES {
        warnings.push(LoadWarning::LargeFile {
            size: bytes.len() as u64,
        });
    }
    if loaded.had_decode_errors {
        warnings.push(LoadWarning::MalformedBytes {
            encoding: loaded.format.encoding.name(),
        });
    }
    Ok(LoadedFile {
        text: loaded.text,
        baseline: DiskBaseline::new(&bytes, Some(&stat)),
        info: FileInfo {
            canonical_path: Some(canonical),
            format: loaded.format,
            read_only: stat.read_only,
        },
        warnings,
    })
}
