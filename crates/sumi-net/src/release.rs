//! GitHub Releases metadata and installer asset naming
//! (`docs/release.md#installer-packaging`).

use crate::{NetError, Version};
use serde::Deserialize;
use std::fmt;

/// A downloadable file attached to a release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asset {
    /// File name as published.
    pub name: String,
    /// Size in bytes.
    pub size: u64,
    /// Download URL.
    pub url: String,
}

/// A published (non-draft) release with a SemVer tag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    /// Parsed version.
    pub version: Version,
    /// Tag name (`v0.1.0`).
    pub tag: String,
    /// Release title.
    pub name: String,
    /// Release notes (Markdown), shown in the update window.
    pub notes: String,
    /// Release page.
    pub page_url: String,
    /// Marked as a pre-release on GitHub.
    pub prerelease: bool,
    /// Attached files.
    pub assets: Vec<Asset>,
}

impl Release {
    /// Whether this release belongs to the pre-release channel: flagged on
    /// GitHub or carrying a SemVer pre-release version.
    #[must_use]
    pub fn is_prerelease(&self) -> bool {
        self.prerelease || self.version.is_prerelease()
    }

    /// Attached file by exact name.
    #[must_use]
    pub fn asset(&self, name: &str) -> Option<&Asset> {
        self.assets.iter().find(|a| a.name == name)
    }
}

#[derive(Deserialize)]
struct RawAsset {
    name: String,
    #[serde(default)]
    size: u64,
    browser_download_url: String,
}

#[derive(Deserialize)]
struct RawRelease {
    tag_name: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<RawAsset>,
}

/// Parses the GitHub "list releases" JSON. Drafts and releases whose tag is
/// not a SemVer version are skipped.
pub fn parse_releases(json: &str) -> Result<Vec<Release>, NetError> {
    let raw: Vec<RawRelease> =
        serde_json::from_str(json).map_err(|e| NetError::InvalidResponse {
            reason: format!("release list: {e}"),
        })?;
    Ok(raw
        .into_iter()
        .filter(|r| !r.draft)
        .filter_map(|r| {
            let version = Version::parse(&r.tag_name).ok()?;
            Some(Release {
                version,
                name: r
                    .name
                    .filter(|n| !n.is_empty())
                    .unwrap_or_else(|| r.tag_name.clone()),
                tag: r.tag_name,
                notes: r.body.unwrap_or_default(),
                page_url: r.html_url,
                prerelease: r.prerelease,
                assets: r
                    .assets
                    .into_iter()
                    .map(|a| Asset {
                        name: a.name,
                        size: a.size,
                        url: a.browser_download_url,
                    })
                    .collect(),
            })
        })
        .collect())
}

/// Operating system of an installer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Os {
    /// Windows (NSIS installer).
    Windows,
    /// macOS (DMG).
    Macos,
    /// Linux (AppImage, `.deb`).
    Linux,
}

/// CPU architecture of an installer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Arch {
    /// x86-64.
    X64,
    /// 64-bit ARM.
    Arm64,
}

impl Arch {
    /// Spellings accepted for `<arch>` in asset names, preferred first.
    #[must_use]
    pub fn aliases(self) -> &'static [&'static str] {
        match self {
            Self::X64 => &["x64", "x86_64", "amd64"],
            Self::Arm64 => &["arm64", "aarch64"],
        }
    }
}

/// Target platform of an installer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Platform {
    /// Operating system.
    pub os: Os,
    /// Architecture.
    pub arch: Arch,
}

impl Platform {
    /// The platform this binary was built for, if releases cover it.
    #[must_use]
    pub fn current() -> Option<Self> {
        let os = match std::env::consts::OS {
            "windows" => Os::Windows,
            "macos" => Os::Macos,
            "linux" => Os::Linux,
            _ => return None,
        };
        let arch = match std::env::consts::ARCH {
            "x86_64" => Arch::X64,
            "aarch64" => Arch::Arm64,
            _ => return None,
        };
        Some(Self { os, arch })
    }

    /// Installer file names for `version`, preferred first
    /// (`docs/release.md#installer-packaging`). Linux prefers the AppImage
    /// over the `.deb`.
    #[must_use]
    pub fn installer_names(self, version: &str) -> Vec<String> {
        let aliases = self.arch.aliases();
        match self.os {
            Os::Windows => aliases
                .iter()
                .map(|a| format!("Sumi-{version}-windows-{a}-setup.exe"))
                .collect(),
            Os::Macos => aliases
                .iter()
                .map(|a| format!("Sumi-{version}-macos-{a}.dmg"))
                .collect(),
            Os::Linux => aliases
                .iter()
                .map(|a| format!("Sumi-{version}-linux-{a}.AppImage"))
                .chain(aliases.iter().map(|a| format!("sumi_{version}_{a}.deb")))
                .collect(),
        }
    }

    /// Picks this platform's installer from `release`.
    #[must_use]
    pub fn select_installer(self, release: &Release) -> Option<&Asset> {
        let from_tag = release
            .tag
            .strip_prefix(['v', 'V'])
            .unwrap_or(&release.tag)
            .to_owned();
        let mut versions = vec![release.version.to_string()];
        if from_tag != versions[0] {
            versions.push(from_tag);
        }
        versions
            .iter()
            .flat_map(|v| self.installer_names(v))
            .find_map(|name| release.asset(&name))
    }
}

impl fmt::Display for Platform {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let os = match self.os {
            Os::Windows => "windows",
            Os::Macos => "macos",
            Os::Linux => "linux",
        };
        write!(f, "{os}-{}", self.arch.aliases()[0])
    }
}

/// Name of the aggregate checksum file attached to every release.
pub const CHECKSUMS_FILE: &str = "SHA256SUMS.txt";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::release_json;
    use pretty_assertions::assert_eq;

    #[test]
    fn parses_release_list() {
        let json = format!(
            "[{},{},{},{}]",
            release_json(
                "v0.2.0-beta.1",
                true,
                &["Sumi-0.2.0-beta.1-windows-x64-setup.exe"]
            ),
            release_json("v0.1.0", false, &["Sumi-0.1.0-windows-x64-setup.exe"]),
            r#"{"tag_name":"v9.9.9","draft":true}"#,
            r#"{"tag_name":"nightly"}"#,
        );
        let releases = parse_releases(&json).unwrap();
        assert_eq!(releases.len(), 2);
        assert_eq!(releases[0].version.to_string(), "0.2.0-beta.1");
        assert!(releases[0].is_prerelease());
        assert_eq!(releases[1].tag, "v0.1.0");
        assert_eq!(releases[1].notes, "Notes for v0.1.0");
        assert_eq!(
            releases[1].assets[0].url,
            "https://github.com/wangdiandao/sumi/releases/download/v0.1.0/Sumi-0.1.0-windows-x64-setup.exe"
        );
        assert!(parse_releases("{").is_err());
    }

    #[test]
    fn selects_installer_per_platform() {
        let json = format!(
            "[{}]",
            release_json(
                "v0.1.0",
                false,
                &[
                    "Sumi-0.1.0-windows-x64-setup.exe",
                    "Sumi-0.1.0-windows-arm64-setup.exe",
                    "Sumi-0.1.0-macos-arm64.dmg",
                    "Sumi-0.1.0-macos-x64.dmg",
                    "sumi_0.1.0_amd64.deb",
                    "Sumi-0.1.0-linux-x86_64.AppImage",
                    "sumi_0.1.0_arm64.deb",
                    "SHA256SUMS.txt",
                ],
            )
        );
        let r = &parse_releases(&json).unwrap()[0];
        let pick = |os, arch| {
            Platform { os, arch }
                .select_installer(r)
                .map(|a| a.name.as_str())
        };
        assert_eq!(
            pick(Os::Windows, Arch::X64),
            Some("Sumi-0.1.0-windows-x64-setup.exe")
        );
        assert_eq!(
            pick(Os::Windows, Arch::Arm64),
            Some("Sumi-0.1.0-windows-arm64-setup.exe")
        );
        assert_eq!(
            pick(Os::Macos, Arch::Arm64),
            Some("Sumi-0.1.0-macos-arm64.dmg")
        );
        assert_eq!(
            pick(Os::Linux, Arch::X64),
            Some("Sumi-0.1.0-linux-x86_64.AppImage")
        );
        assert_eq!(pick(Os::Linux, Arch::Arm64), Some("sumi_0.1.0_arm64.deb"));
        assert_eq!(
            Platform {
                os: Os::Windows,
                arch: Arch::X64
            }
            .to_string(),
            "windows-x64"
        );
    }
}
