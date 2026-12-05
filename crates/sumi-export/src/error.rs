//! Export errors with stable codes and localization keys
//! (`docs/development.md#coding-conventions`).

use std::io;
use std::path::PathBuf;

/// Why an export, import or print preparation failed.
#[derive(Debug, thiserror::Error)]
pub enum ExportError {
    /// The job was cancelled; nothing was written to the target.
    #[error("export cancelled")]
    Cancelled,
    /// The document still has uncommitted input (composition); run the
    /// text-commit barrier first.
    #[error("document has uncommitted input")]
    NotCommitted,
    /// The profile failed validation.
    #[error("invalid export profile: {0}")]
    InvalidProfile(String),
    /// Writing the target failed; an existing target is left untouched.
    #[error("cannot write {path}: {source}")]
    Write {
        /// Target path.
        path: PathBuf,
        /// Cause.
        source: io::Error,
    },
    /// Reading an input failed.
    #[error("cannot read {path}: {source}")]
    Read {
        /// Input path.
        path: PathBuf,
        /// Cause.
        source: io::Error,
    },
    /// Pandoc is required but not installed (or older than 2.0).
    #[error("pandoc is not available")]
    PandocMissing,
    /// The installed Pandoc is older than 2.0.
    #[error("pandoc {0} is older than 2.0")]
    PandocTooOld(String),
    /// An external process (Pandoc, custom command) exited unsuccessfully.
    #[error("external command failed (exit code {code:?})")]
    CommandFailed {
        /// Exit code.
        code: Option<i32>,
        /// Captured error output to show to the user.
        stderr: String,
        /// Captured standard output.
        stdout: String,
    },
    /// The external process exited successfully but produced no output file.
    #[error("external command produced no output")]
    NoOutput {
        /// Captured error output.
        stderr: String,
    },
    /// An external process could not be run.
    #[error(transparent)]
    Process(#[from] sumi_host::process::ProcessError),
    /// A command variable value contains characters that would escape the
    /// command's quoting; the command was not run.
    #[error("unsafe value for ${{{variable}}}")]
    UnsafeVariable {
        /// Variable name.
        variable: String,
    },
    /// The command template is empty.
    #[error("empty command")]
    EmptyCommand,
    /// PDF serialization failed.
    #[error("pdf generation failed: {0}")]
    Pdf(String),
    /// Raster image encoding failed or the image is too large.
    #[error("image generation failed: {0}")]
    Image(String),
    /// The file format cannot be imported.
    #[error("unsupported import format: {0}")]
    UnsupportedImport(String),
}

impl ExportError {
    /// Stable error code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Cancelled => "export_cancelled",
            Self::NotCommitted => "export_not_committed",
            Self::InvalidProfile(_) => "export_invalid_profile",
            Self::Write { .. } => "export_write_failed",
            Self::Read { .. } => "export_read_failed",
            Self::PandocMissing => "pandoc_missing",
            Self::PandocTooOld(_) => "pandoc_too_old",
            Self::CommandFailed { .. } => "export_command_failed",
            Self::NoOutput { .. } => "export_no_output",
            Self::Process(e) => e.code(),
            Self::UnsafeVariable { .. } => "export_unsafe_variable",
            Self::EmptyCommand => "export_empty_command",
            Self::Pdf(_) => "export_pdf_failed",
            Self::Image(_) => "export_image_failed",
            Self::UnsupportedImport(_) => "import_unsupported_format",
        }
    }

    /// Localization message key (`export.error.<code>`).
    #[must_use]
    pub fn message_key(&self) -> String {
        format!("export.error.{}", self.code())
    }

    /// Whether retrying the same request may succeed.
    #[must_use]
    pub fn retryable(&self) -> bool {
        matches!(
            self,
            Self::Write { .. } | Self::Read { .. } | Self::Process(_) | Self::Cancelled
        )
    }
}
