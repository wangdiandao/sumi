//! Online services for Sumi (`docs/architecture.md#online-services`).
//!
//! Network behavior is limited to the Network and privacy table
//! (`docs/design/quality.md#network-privacy`): checking
//! the project's GitHub Releases for updates (optionally including
//! pre-releases), downloading and SHA-256-verifying installers (A13), and
//! on-demand downloads of spelling dictionaries and upload tools whose
//! source the caller supplies. This crate never reads document content,
//! sends only a generic `User-Agent` (`Sumi/<version>`), and has no
//! telemetry. Automatic checks are gated by the "Automatically check for
//! updates" switch.
//!
//! All I/O goes through [`Transport`]; [`UreqTransport`] is the production
//! implementation. Functions here are synchronous and take a
//! [`CancelToken`]; the application runs them on its background executor.

mod checksum;
mod download;
mod error;
mod release;
mod schedule;
mod transport;
mod update;
mod version;

#[cfg(test)]
mod testing;

pub use checksum::{ParseDigestError, Sha256Digest, find_checksum};
pub use download::{CancelToken, DownloadRequest, Progress, download_verified};
pub use error::NetError;
pub use release::{Arch, Asset, CHECKSUMS_FILE, Os, Platform, Release, parse_releases};
pub use schedule::{
    CHECK_INTERVAL, REMIND_LATER_DELAY, RETRY_INTERVAL, STARTUP_DELAY, UpdateSchedule,
};
pub use transport::{HttpRequest, HttpResponse, Transport, USER_AGENT, UreqTransport};
pub use update::{
    CheckOutcome, CheckTrigger, NSIS_SILENT_ARG, RELEASES_REPO, UpdatePrefs, Updater,
    current_version, releases_url, select_update,
};
pub use version::{ParseVersionError, Version};
