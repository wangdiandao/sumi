//! Update checks against the project's GitHub Releases and installer
//! downloads (`docs/design/product.md#updates`, A13).
//!
//! The check reads the public release list only; it sends no identifier
//! beyond the generic `User-Agent`. Automatic checks are gated by
//! "Automatically check for updates"; "Include pre-releases" widens the
//! candidate set; a version the user skipped is not offered by automatic
//! checks. Installing (NSIS `/S` on Windows) and restarting belong to the
//! application and host layers; this module only produces a verified
//! installer file.

use crate::download::{CancelToken, Progress, download_verified, fetch_text};
use crate::release::{CHECKSUMS_FILE, Platform, Release, parse_releases};
use crate::{
    DownloadRequest, HttpRequest, NetError, Sha256Digest, Transport, Version, find_checksum,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use sumi_config::prefs::GeneralPrefs;

/// The project's GitHub repository (`owner/name`).
pub const RELEASES_REPO: &str = "wangdiandao/sumi";

/// Command-line switch for a silent NSIS install used by in-app updates
/// (`docs/release.md#installer-packaging`).
pub const NSIS_SILENT_ARG: &str = "/S";

/// Upper bound on the release-list response.
const RELEASE_LIST_LIMIT: u64 = 8 << 20;
/// Upper bound on a checksum file.
const CHECKSUM_FILE_LIMIT: u64 = 256 << 10;
/// Upper bound on an installer.
const INSTALLER_LIMIT: u64 = 1 << 30;

/// GitHub REST media type.
const GITHUB_JSON: &str = "application/vnd.github+json";

/// The version of this build.
#[must_use]
pub fn current_version() -> Version {
    Version::parse(env!("CARGO_PKG_VERSION")).unwrap_or(Version::new(0, 0, 0))
}

/// Who started a check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckTrigger {
    /// The background schedule ("Automatically check for updates").
    Automatic,
    /// "Help → Check for Updates…" or "General → Check for Updates".
    Manual,
}

/// Update-related preferences (from `GeneralPrefs`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct UpdatePrefs {
    /// "Automatically check for updates".
    pub auto_check: bool,
    /// "Include pre-releases".
    pub include_prerelease: bool,
    /// Version chosen with "Skip This Version".
    pub skipped_version: Option<Version>,
}

impl From<&GeneralPrefs> for UpdatePrefs {
    fn from(p: &GeneralPrefs) -> Self {
        Self {
            auto_check: p.auto_check_updates,
            include_prerelease: p.include_prerelease,
            skipped_version: p
                .skipped_version
                .as_deref()
                .and_then(|v| Version::parse(v).ok()),
        }
    }
}

/// Result of an update check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckOutcome {
    /// Automatic checks are switched off; nothing was requested.
    Disabled,
    /// No newer version in the selected channel.
    UpToDate,
    /// The newest version is the one the user skipped (automatic checks only).
    Skipped(Version),
    /// A newer version is available; show the update window.
    Available(Box<Release>),
}

/// The newest release newer than `current`, honoring the pre-release switch.
#[must_use]
pub fn select_update<'a>(
    current: &Version,
    releases: &'a [Release],
    include_prerelease: bool,
) -> Option<&'a Release> {
    releases
        .iter()
        .filter(|r| include_prerelease || !r.is_prerelease())
        .filter(|r| r.version > *current)
        .max_by(|a, b| a.version.cmp(&b.version))
}

/// URL of the GitHub "list releases" endpoint for `repo`.
#[must_use]
pub fn releases_url(repo: &str) -> String {
    format!("https://api.github.com/repos/{repo}/releases?per_page=30")
}

/// Checks for updates and downloads installers.
#[derive(Clone)]
pub struct Updater {
    transport: Arc<dyn Transport>,
    current: Version,
    repo: String,
}

impl std::fmt::Debug for Updater {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Updater")
            .field("current", &self.current)
            .field("repo", &self.repo)
            .finish_non_exhaustive()
    }
}

impl Updater {
    /// An updater for this build against [`RELEASES_REPO`].
    #[must_use]
    pub fn new(transport: Arc<dyn Transport>) -> Self {
        Self::with(transport, current_version(), RELEASES_REPO)
    }

    /// An updater with an explicit current version and repository.
    #[must_use]
    pub fn with(transport: Arc<dyn Transport>, current: Version, repo: impl Into<String>) -> Self {
        Self {
            transport,
            current,
            repo: repo.into(),
        }
    }

    /// The running version.
    #[must_use]
    pub fn current(&self) -> &Version {
        &self.current
    }

    /// Runs a check. Automatic checks return [`CheckOutcome::Disabled`]
    /// without any request when the switch is off, and report a skipped
    /// version as [`CheckOutcome::Skipped`]; manual checks always query and
    /// always offer the newest version.
    pub fn check(
        &self,
        trigger: CheckTrigger,
        prefs: &UpdatePrefs,
        cancel: &CancelToken,
    ) -> Result<CheckOutcome, NetError> {
        if trigger == CheckTrigger::Automatic && !prefs.auto_check {
            return Ok(CheckOutcome::Disabled);
        }
        let request = HttpRequest::get(releases_url(&self.repo)).accept(GITHUB_JSON);
        let json = fetch_text(&*self.transport, &request, RELEASE_LIST_LIMIT, cancel)?;
        cancel.check()?;
        let releases = parse_releases(&json)?;
        let Some(release) = select_update(&self.current, &releases, prefs.include_prerelease)
        else {
            return Ok(CheckOutcome::UpToDate);
        };
        if trigger == CheckTrigger::Automatic
            && prefs.skipped_version.as_ref() == Some(&release.version)
        {
            return Ok(CheckOutcome::Skipped(release.version.clone()));
        }
        Ok(CheckOutcome::Available(Box::new(release.clone())))
    }

    /// Resolves the installer for `platform` and its published SHA-256: the
    /// asset's `<name>.sha256` file first, `SHA256SUMS.txt` otherwise.
    pub fn installer_request(
        &self,
        release: &Release,
        platform: Platform,
        cancel: &CancelToken,
    ) -> Result<DownloadRequest, NetError> {
        let asset = platform
            .select_installer(release)
            .ok_or_else(|| NetError::NoInstaller {
                version: release.version.to_string(),
                platform: platform.to_string(),
            })?;
        let sources = [format!("{}.sha256", asset.name), CHECKSUMS_FILE.to_owned()];
        let mut digest: Option<Sha256Digest> = None;
        for source in sources.iter().filter_map(|n| release.asset(n)) {
            let text = fetch_text(
                &*self.transport,
                &HttpRequest::get(&source.url),
                CHECKSUM_FILE_LIMIT,
                cancel,
            )?;
            digest = find_checksum(&text, &asset.name);
            if digest.is_some() {
                break;
            }
        }
        let sha256 = digest.ok_or_else(|| NetError::ChecksumMissing {
            asset: asset.name.clone(),
        })?;
        let mut request = DownloadRequest::new(&asset.url, sha256, &asset.name);
        request.max_size = INSTALLER_LIMIT;
        if asset.size > 0 {
            request.size = Some(asset.size);
        }
        Ok(request)
    }

    /// Downloads and verifies the installer for `platform` into `cache_dir`
    /// and returns its path. Nothing is left in `cache_dir` on failure or
    /// cancellation.
    pub fn download_installer(
        &self,
        release: &Release,
        platform: Platform,
        cache_dir: &Path,
        cancel: &CancelToken,
        progress: &mut dyn FnMut(Progress),
    ) -> Result<PathBuf, NetError> {
        let request = self.installer_request(release, platform, cancel)?;
        download_verified(&*self.transport, &request, cache_dir, cancel, progress)
    }

    /// Downloads a caller-described file (spelling dictionary, upload tool)
    /// with the same verification and cancellation as installers.
    pub fn download(
        &self,
        request: &DownloadRequest,
        dest_dir: &Path,
        cancel: &CancelToken,
        progress: &mut dyn FnMut(Progress),
    ) -> Result<PathBuf, NetError> {
        download_verified(&*self.transport, request, dest_dir, cancel, progress)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::release::{Arch, Os};
    use crate::testing::{FakeTransport, asset_url, release_json};
    use crate::transport::USER_AGENT;
    use pretty_assertions::assert_eq;
    use sha2::{Digest, Sha256};

    const WIN: Platform = Platform {
        os: Os::Windows,
        arch: Arch::X64,
    };

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap()
    }

    fn list() -> String {
        format!(
            "[{},{},{}]",
            release_json("v0.2.0-beta.1", true, &[]),
            release_json("v0.1.1", false, &[]),
            release_json("v0.1.0", false, &[]),
        )
    }

    fn updater(t: FakeTransport, current: &str) -> (Updater, Arc<FakeTransport>) {
        let t = Arc::new(t);
        (Updater::with(t.clone(), v(current), RELEASES_REPO), t)
    }

    fn prefs(auto: bool, pre: bool, skipped: Option<&str>) -> UpdatePrefs {
        UpdatePrefs {
            auto_check: auto,
            include_prerelease: pre,
            skipped_version: skipped.map(v),
        }
    }

    fn api() -> String {
        releases_url(RELEASES_REPO)
    }

    fn available(o: CheckOutcome) -> String {
        match o {
            CheckOutcome::Available(r) => r.version.to_string(),
            other => panic!("expected Available, got {other:?}"),
        }
    }

    #[test]
    fn generic_identity_only() {
        assert_eq!(USER_AGENT, format!("Sumi/{}", env!("CARGO_PKG_VERSION")));
        assert_eq!(
            api(),
            "https://api.github.com/repos/wangdiandao/sumi/releases?per_page=30"
        );
    }

    #[test]
    fn prefs_from_general() {
        let g = GeneralPrefs::default();
        assert_eq!(UpdatePrefs::from(&g), prefs(true, false, None));
        let g = GeneralPrefs {
            skipped_version: Some("v0.1.1".into()),
            include_prerelease: true,
            ..GeneralPrefs::default()
        };
        assert_eq!(UpdatePrefs::from(&g), prefs(true, true, Some("0.1.1")));
    }

    #[test]
    fn automatic_check_disabled_sends_nothing() {
        let (u, t) = updater(FakeTransport::new(), "0.1.0");
        let out = u
            .check(
                CheckTrigger::Automatic,
                &prefs(false, false, None),
                &CancelToken::new(),
            )
            .unwrap();
        assert_eq!(out, CheckOutcome::Disabled);
        assert!(t.requested().is_empty());
    }

    #[test]
    fn manual_check_ignores_auto_switch() {
        let (u, t) = updater(
            FakeTransport::new().with(&api(), 200, list().into_bytes()),
            "0.1.0",
        );
        let out = u
            .check(
                CheckTrigger::Manual,
                &prefs(false, false, None),
                &CancelToken::new(),
            )
            .unwrap();
        assert_eq!(available(out), "0.1.1");
        let reqs = t.requests();
        assert_eq!(reqs.len(), 1);
        assert_eq!(reqs[0].accept, Some(GITHUB_JSON));
    }

    #[test]
    fn prerelease_channel() {
        let t = FakeTransport::new().with(&api(), 200, list().into_bytes());
        let (u, _) = updater(t, "0.1.0");
        let c = CancelToken::new();
        let stable = u
            .check(CheckTrigger::Automatic, &prefs(true, false, None), &c)
            .unwrap();
        assert_eq!(available(stable), "0.1.1");
        let pre = u
            .check(CheckTrigger::Automatic, &prefs(true, true, None), &c)
            .unwrap();
        assert_eq!(available(pre), "0.2.0-beta.1");
    }

    #[test]
    fn up_to_date_and_newer_local_build() {
        for current in ["0.1.1", "0.3.0"] {
            let t = FakeTransport::new().with(&api(), 200, list().into_bytes());
            let (u, _) = updater(t, current);
            let out = u
                .check(
                    CheckTrigger::Automatic,
                    &prefs(true, false, None),
                    &CancelToken::new(),
                )
                .unwrap();
            assert_eq!(out, CheckOutcome::UpToDate, "{current}");
        }
        // A pre-release build is offered the final release.
        let releases = parse_releases(&list()).unwrap();
        assert_eq!(
            select_update(&v("0.1.1-rc.1"), &releases, false).map(|r| r.tag.as_str()),
            Some("v0.1.1")
        );
    }

    #[test]
    fn skip_this_version() {
        let t = FakeTransport::new().with(&api(), 200, list().into_bytes());
        let (u, _) = updater(t, "0.1.0");
        let c = CancelToken::new();
        let skip = prefs(true, false, Some("0.1.1"));
        assert_eq!(
            u.check(CheckTrigger::Automatic, &skip, &c).unwrap(),
            CheckOutcome::Skipped(v("0.1.1"))
        );
        // Manual checks still offer it; a newer version supersedes the skip.
        assert_eq!(
            available(u.check(CheckTrigger::Manual, &skip, &c).unwrap()),
            "0.1.1"
        );
        let skip_pre = prefs(true, true, Some("0.1.1"));
        assert_eq!(
            available(u.check(CheckTrigger::Automatic, &skip_pre, &c).unwrap()),
            "0.2.0-beta.1"
        );
    }

    #[test]
    fn check_errors() {
        let (u, _) = updater(FakeTransport::new(), "0.1.0");
        let c = CancelToken::new();
        let err = u
            .check(CheckTrigger::Manual, &prefs(true, false, None), &c)
            .unwrap_err();
        assert_eq!(err.code(), "net.transport");
        let t = FakeTransport::new().with(&api(), 403, b"rate limited".to_vec());
        let (u, _) = updater(t, "0.1.0");
        let err = u
            .check(CheckTrigger::Manual, &prefs(true, false, None), &c)
            .unwrap_err();
        assert!(matches!(err, NetError::Status { status: 403, .. }));
        let t = FakeTransport::new().with(&api(), 200, b"<html>".to_vec());
        let (u, _) = updater(t, "0.1.0");
        let err = u
            .check(CheckTrigger::Manual, &prefs(true, false, None), &c)
            .unwrap_err();
        assert_eq!(err.code(), "net.invalid_response");
    }

    fn installer_release(
        installer: &[u8],
        with_sidecar: bool,
        with_sums: bool,
    ) -> (FakeTransport, Release) {
        let name = "Sumi-0.1.1-windows-x64-setup.exe";
        let hex = Sha256Digest(Sha256::digest(installer).into()).to_hex();
        let mut assets = vec![name, "Sumi-0.1.1-macos-arm64.dmg"];
        let sidecar = format!("{name}.sha256");
        if with_sidecar {
            assets.push(&sidecar);
        }
        if with_sums {
            assets.push(CHECKSUMS_FILE);
        }
        let json = format!("[{}]", release_json("v0.1.1", false, &assets));
        let release = parse_releases(&json).unwrap().remove(0);
        let t = FakeTransport::new()
            .with(&asset_url("v0.1.1", name), 200, installer.to_vec())
            .with(
                &asset_url("v0.1.1", &sidecar),
                200,
                format!("{hex}  {name}\n").into_bytes(),
            )
            .with(
                &asset_url("v0.1.1", CHECKSUMS_FILE),
                200,
                format!(
                    "{}  Sumi-0.1.1-macos-arm64.dmg\n{hex}  {name}\n",
                    "1".repeat(64)
                )
                .into_bytes(),
            );
        (t, release)
    }

    #[test]
    fn downloads_installer_with_sidecar_checksum() {
        let bytes = b"MZ installer".to_vec();
        let (t, release) = installer_release(&bytes, true, true);
        let (u, t) = updater(t, "0.1.0");
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("updates");
        let path = u
            .download_installer(&release, WIN, &cache, &CancelToken::new(), &mut |_| {})
            .unwrap();
        assert_eq!(path, cache.join("Sumi-0.1.1-windows-x64-setup.exe"));
        assert_eq!(std::fs::read(path).unwrap(), bytes);
        let urls = t.requested();
        assert!(urls[0].ends_with(".exe.sha256"), "{urls:?}");
        assert_eq!(urls.len(), 2);
    }

    #[test]
    fn falls_back_to_sha256sums() {
        let bytes = b"MZ installer".to_vec();
        let (t, release) = installer_release(&bytes, false, true);
        let (u, t) = updater(t, "0.1.0");
        let req = u
            .installer_request(&release, WIN, &CancelToken::new())
            .unwrap();
        assert_eq!(req.sha256, Sha256Digest(Sha256::digest(&bytes).into()));
        assert_eq!(req.file_name, "Sumi-0.1.1-windows-x64-setup.exe");
        assert!(t.requested()[0].ends_with(CHECKSUMS_FILE));
    }

    #[test]
    fn missing_checksum_or_installer_is_an_error() {
        let (t, release) = installer_release(b"x", false, false);
        let (u, t) = updater(t, "0.1.0");
        let dir = tempfile::tempdir().unwrap();
        let err = u
            .download_installer(&release, WIN, dir.path(), &CancelToken::new(), &mut |_| {})
            .unwrap_err();
        assert_eq!(err.code(), "net.checksum_missing");
        assert!(t.requested().is_empty(), "installer never fetched");
        let linux = Platform {
            os: Os::Linux,
            arch: Arch::X64,
        };
        let err = u
            .installer_request(&release, linux, &CancelToken::new())
            .unwrap_err();
        assert_eq!(err.code(), "net.no_installer");
    }

    #[test]
    fn tampered_installer_is_rejected() {
        let (t, release) = installer_release(b"genuine", true, false);
        let name = "Sumi-0.1.1-windows-x64-setup.exe";
        let t = t.with(&asset_url("v0.1.1", name), 200, b"evil!!!".to_vec());
        let (u, _) = updater(t, "0.1.0");
        let dir = tempfile::tempdir().unwrap();
        let err = u
            .download_installer(&release, WIN, dir.path(), &CancelToken::new(), &mut |_| {})
            .unwrap_err();
        assert_eq!(err.code(), "net.checksum_mismatch");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}
