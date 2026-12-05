//! Typed errors of the online services.

use std::io;
use std::path::{Path, PathBuf};

/// Failure of an update check or download.
///
/// Every variant has a stable [`code`](Self::code) and a localization
/// [`message_key`](Self::message_key). Details carry URLs, file names and
/// sizes only — never document text or credentials.
#[derive(Debug, thiserror::Error)]
pub enum NetError {
    /// The operation was cancelled through its [`CancelToken`](crate::CancelToken).
    #[error("operation cancelled")]
    Cancelled,
    /// Only `https://` URLs are fetched.
    #[error("refusing non-HTTPS URL: {url}")]
    InsecureUrl {
        /// Rejected URL.
        url: String,
    },
    /// The server answered with a non-success status.
    #[error("HTTP status {status} from {url}")]
    Status {
        /// HTTP status code.
        status: u16,
        /// Requested URL.
        url: String,
    },
    /// Connection, TLS, timeout or protocol failure.
    #[error("network error for {url}: {message}")]
    Transport {
        /// Requested URL.
        url: String,
        /// Transport-level description.
        message: String,
    },
    /// The response body could not be understood.
    #[error("invalid response: {reason}")]
    InvalidResponse {
        /// What was wrong.
        reason: String,
    },
    /// The response is larger than allowed or than announced.
    #[error("response exceeds {limit} bytes")]
    TooLarge {
        /// Byte limit.
        limit: u64,
    },
    /// The download ended with a different length than announced.
    #[error("size mismatch: expected {expected} bytes, got {actual}")]
    SizeMismatch {
        /// Announced size.
        expected: u64,
        /// Received size.
        actual: u64,
    },
    /// The release has no installer for this platform.
    #[error("no installer for {platform} in release {version}")]
    NoInstaller {
        /// Release version.
        version: String,
        /// Platform label (`windows-x64`, …).
        platform: String,
    },
    /// The release publishes no checksum for the asset.
    #[error("no SHA-256 checksum published for {asset}")]
    ChecksumMissing {
        /// Asset file name.
        asset: String,
    },
    /// The downloaded bytes do not hash to the published SHA-256.
    #[error("SHA-256 mismatch for {file}: expected {expected}, got {actual}")]
    ChecksumMismatch {
        /// Target file name.
        file: String,
        /// Published digest (hex).
        expected: String,
        /// Digest of the received bytes (hex).
        actual: String,
    },
    /// A target file name contains path components.
    #[error("invalid target file name: {name:?}")]
    InvalidFileName {
        /// Rejected name.
        name: String,
    },
    /// Writing the downloaded file failed.
    #[error("I/O error on {}: {source}", path.display())]
    Io {
        /// Path involved.
        path: PathBuf,
        /// Underlying error.
        #[source]
        source: io::Error,
    },
}

impl NetError {
    /// Stable error code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Cancelled => "net.cancelled",
            Self::InsecureUrl { .. } => "net.insecure_url",
            Self::Status { .. } => "net.status",
            Self::Transport { .. } => "net.transport",
            Self::InvalidResponse { .. } => "net.invalid_response",
            Self::TooLarge { .. } => "net.too_large",
            Self::SizeMismatch { .. } => "net.size_mismatch",
            Self::NoInstaller { .. } => "net.no_installer",
            Self::ChecksumMissing { .. } => "net.checksum_missing",
            Self::ChecksumMismatch { .. } => "net.checksum_mismatch",
            Self::InvalidFileName { .. } => "net.invalid_file_name",
            Self::Io { .. } => "net.io",
        }
    }

    /// Localization key of the user-facing message.
    #[must_use]
    pub fn message_key(&self) -> &'static str {
        match self {
            Self::Cancelled => "net.error.cancelled",
            Self::InsecureUrl { .. } => "net.error.insecure_url",
            Self::Status { .. } => "net.error.status",
            Self::Transport { .. } => "net.error.transport",
            Self::InvalidResponse { .. } => "net.error.invalid_response",
            Self::TooLarge { .. } => "net.error.too_large",
            Self::SizeMismatch { .. } => "net.error.size_mismatch",
            Self::NoInstaller { .. } => "net.error.no_installer",
            Self::ChecksumMissing { .. } => "net.error.checksum_missing",
            Self::ChecksumMismatch { .. } => "net.error.checksum_mismatch",
            Self::InvalidFileName { .. } => "net.error.invalid_file_name",
            Self::Io { .. } => "net.error.io",
        }
    }

    /// Whether retrying the same operation unchanged may succeed.
    #[must_use]
    pub fn retryable(&self) -> bool {
        match self {
            Self::Transport { .. }
            | Self::SizeMismatch { .. }
            | Self::ChecksumMismatch { .. }
            | Self::Io { .. } => true,
            Self::Status { status, .. } => *status == 403 || *status == 429 || *status >= 500,
            Self::Cancelled
            | Self::InsecureUrl { .. }
            | Self::InvalidResponse { .. }
            | Self::TooLarge { .. }
            | Self::NoInstaller { .. }
            | Self::ChecksumMissing { .. }
            | Self::InvalidFileName { .. } => false,
        }
    }

    pub(crate) fn io(path: &Path, source: io::Error) -> Self {
        Self::Io {
            path: path.to_path_buf(),
            source,
        }
    }
}
