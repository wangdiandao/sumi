//! Dictionary catalog (`docs/design/settings.md#spell-checking-dictionaries`).
//!
//! English (United States and United Kingdom) is bundled; every other language
//! is downloaded on demand from the public Hunspell dictionary repository
//! [`wooorm/dictionaries`](https://github.com/wooorm/dictionaries), pinned to
//! [`SOURCE_REVISION`] so the files behind a tag never change silently.
//! Downloads happen only after the user selects a language
//! (`docs/design/quality.md#network-privacy`); this module only describes
//! where the files live, the transfer itself belongs to `sumi-net`.

use crate::checksums::CHECKSUMS;
use crate::tag::LanguageTag;

/// Commit of `wooorm/dictionaries` that downloads are pinned to.
pub const SOURCE_REVISION: &str = "8cfea406b505e4d7df52d5a19bce525df98c54ab";

/// Repository the dictionaries are downloaded from.
pub const SOURCE_REPOSITORY: &str = "https://github.com/wooorm/dictionaries";

const RAW_BASE: &str = "https://raw.githubusercontent.com/wooorm/dictionaries";

/// One language in the catalog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CatalogEntry {
    tag: &'static str,
    source_dir: &'static str,
    name: &'static str,
    license: &'static str,
    bundled: bool,
}

/// Download locations of one dictionary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadUrls {
    /// Affix file (`.aff`).
    pub aff: String,
    /// Word list (`.dic`).
    pub dic: String,
    /// License text shipped next to the dictionary.
    pub license: String,
}

/// Expected size and SHA-256 of a catalog file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileDigest {
    /// Size in bytes.
    pub size: u64,
    /// Lowercase hex SHA-256.
    pub sha256: &'static str,
}

/// One file to download, with what is needed to verify it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteFile {
    /// Pinned `https://` location.
    pub url: String,
    /// Expected size and digest.
    pub digest: FileDigest,
}

/// The files of one downloadable dictionary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadFiles {
    /// Affix file (`.aff`).
    pub aff: RemoteFile,
    /// Word list (`.dic`).
    pub dic: RemoteFile,
    /// License text shipped next to the dictionary.
    pub license: RemoteFile,
}

impl DownloadFiles {
    /// Total size in bytes.
    #[must_use]
    pub const fn total_size(&self) -> u64 {
        self.aff.digest.size + self.dic.digest.size + self.license.digest.size
    }
}

impl CatalogEntry {
    /// Canonical language tag (for example `en-US`, `de`, `pt-PT`).
    #[must_use]
    pub fn tag(&self) -> LanguageTag {
        LanguageTag::from_static(self.tag)
    }

    /// English display name; the UI localizes it by tag.
    #[must_use]
    pub const fn name(&self) -> &'static str {
        self.name
    }

    /// SPDX license expression of the dictionary data.
    #[must_use]
    pub const fn license(&self) -> &'static str {
        self.license
    }

    /// Whether the dictionary ships with Sumi (no download needed).
    #[must_use]
    pub const fn is_bundled(&self) -> bool {
        self.bundled
    }

    /// Pinned download locations.
    #[must_use]
    pub fn download_urls(&self) -> DownloadUrls {
        let base = format!(
            "{RAW_BASE}/{SOURCE_REVISION}/dictionaries/{}",
            self.source_dir
        );
        DownloadUrls {
            aff: format!("{base}/index.aff"),
            dic: format!("{base}/index.dic"),
            license: format!("{base}/{}", self.license_file()),
        }
    }

    /// Estonian and Basque ship no license file; their readme states the
    /// license and the source.
    fn license_file(&self) -> &'static str {
        match self.tag {
            "et" | "eu" => "readme.md",
            _ => "license",
        }
    }

    /// The files to download with their digests at [`SOURCE_REVISION`];
    /// `None` for bundled dictionaries.
    #[must_use]
    pub fn download_files(&self) -> Option<DownloadFiles> {
        let ix = CHECKSUMS
            .binary_search_by_key(&self.tag, |(tag, _)| tag)
            .ok()?;
        let [aff, dic, license] = CHECKSUMS[ix].1;
        let urls = self.download_urls();
        let file = |url, digest| RemoteFile { url, digest };
        Some(DownloadFiles {
            aff: file(urls.aff, aff),
            dic: file(urls.dic, dic),
            license: file(urls.license, license),
        })
    }
}

const fn entry(
    tag: &'static str,
    source_dir: &'static str,
    name: &'static str,
    license: &'static str,
    bundled: bool,
) -> CatalogEntry {
    CatalogEntry {
        tag,
        source_dir,
        name,
        license,
        bundled,
    }
}

const CATALOG: &[CatalogEntry] = &[
    entry(
        "bg",
        "bg",
        "Bulgarian",
        "(GPL-2.0 OR LGPL-2.1 OR MPL-1.1)",
        false,
    ),
    entry("ca", "ca", "Catalan", "(GPL-2.0 OR LGPL-2.1)", false),
    entry(
        "ca-valencia",
        "ca-valencia",
        "Catalan (Valencia)",
        "(GPL-2.0 OR LGPL-2.1)",
        false,
    ),
    entry("cs", "cs", "Czech", "GPL-2.0", false),
    entry("cy", "cy", "Welsh", "LGPL-3.0", false),
    entry("de", "de", "German", "(GPL-2.0 OR GPL-3.0)", false),
    entry(
        "de-AT",
        "de-AT",
        "German (Austria)",
        "(GPL-2.0 OR GPL-3.0)",
        false,
    ),
    entry(
        "de-CH",
        "de-CH",
        "German (Switzerland)",
        "(GPL-2.0 OR GPL-3.0)",
        false,
    ),
    entry(
        "el",
        "el",
        "Greek",
        "(GPL-2.0 OR LGPL-2.1 OR MPL-1.1)",
        false,
    ),
    entry(
        "el-polyton",
        "el-polyton",
        "Greek (Polyton)",
        "GPL-3.0",
        false,
    ),
    entry(
        "en-US",
        "en",
        "English (United States)",
        "(MIT AND BSD)",
        true,
    ),
    entry(
        "en-AU",
        "en-AU",
        "English (Australia)",
        "(MIT AND BSD)",
        false,
    ),
    entry("en-CA", "en-CA", "English (Canada)", "(MIT AND BSD)", false),
    entry(
        "en-GB",
        "en-GB",
        "English (United Kingdom)",
        "(MIT AND BSD)",
        true,
    ),
    entry(
        "en-ZA",
        "en-ZA",
        "English (South Africa)",
        "LGPL-2.1",
        false,
    ),
    entry("eo", "eo", "Esperanto", "GPL-2.0", false),
    entry(
        "es",
        "es",
        "Spanish",
        "(GPL-3.0 OR LGPL-3.0 OR MPL-1.1)",
        false,
    ),
    entry(
        "es-AR",
        "es-AR",
        "Spanish (Argentina)",
        "(GPL-3.0 OR LGPL-3.0 OR MPL-1.1)",
        false,
    ),
    entry(
        "es-BO",
        "es-BO",
        "Spanish (Bolivia)",
        "(GPL-3.0 OR LGPL-3.0 OR MPL-1.1)",
        false,
    ),
    entry(
        "es-CL",
        "es-CL",
        "Spanish (Chile)",
        "(GPL-3.0 OR LGPL-3.0 OR MPL-1.1)",
        false,
    ),
    entry(
        "es-CO",
        "es-CO",
        "Spanish (Colombia)",
        "(GPL-3.0 OR LGPL-3.0 OR MPL-1.1)",
        false,
    ),
    entry(
        "es-CR",
        "es-CR",
        "Spanish (Costa Rica)",
        "(GPL-3.0 OR LGPL-3.0 OR MPL-1.1)",
        false,
    ),
    entry(
        "es-CU",
        "es-CU",
        "Spanish (Cuba)",
        "(GPL-3.0 OR LGPL-3.0 OR MPL-1.1)",
        false,
    ),
    entry(
        "es-DO",
        "es-DO",
        "Spanish (Dominican Republic)",
        "(GPL-3.0 OR LGPL-3.0 OR MPL-1.1)",
        false,
    ),
    entry(
        "es-EC",
        "es-EC",
        "Spanish (Ecuador)",
        "(GPL-3.0 OR LGPL-3.0 OR MPL-1.1)",
        false,
    ),
    entry(
        "es-GT",
        "es-GT",
        "Spanish (Guatemala)",
        "(GPL-3.0 OR LGPL-3.0 OR MPL-1.1)",
        false,
    ),
    entry(
        "es-HN",
        "es-HN",
        "Spanish (Honduras)",
        "(GPL-3.0 OR LGPL-3.0 OR MPL-1.1)",
        false,
    ),
    entry(
        "es-MX",
        "es-MX",
        "Spanish (Mexico)",
        "(GPL-3.0 OR LGPL-3.0 OR MPL-1.1)",
        false,
    ),
    entry(
        "es-NI",
        "es-NI",
        "Spanish (Nicaragua)",
        "(GPL-3.0 OR LGPL-3.0 OR MPL-1.1)",
        false,
    ),
    entry(
        "es-PA",
        "es-PA",
        "Spanish (Panama)",
        "(GPL-3.0 OR LGPL-3.0 OR MPL-1.1)",
        false,
    ),
    entry(
        "es-PE",
        "es-PE",
        "Spanish (Peru)",
        "(GPL-3.0 OR LGPL-3.0 OR MPL-1.1)",
        false,
    ),
    entry(
        "es-PH",
        "es-PH",
        "Spanish (Philippines)",
        "(GPL-3.0 OR LGPL-3.0 OR MPL-1.1)",
        false,
    ),
    entry(
        "es-PR",
        "es-PR",
        "Spanish (Puerto Rico)",
        "(GPL-3.0 OR LGPL-3.0 OR MPL-1.1)",
        false,
    ),
    entry(
        "es-PY",
        "es-PY",
        "Spanish (Paraguay)",
        "(GPL-3.0 OR LGPL-3.0 OR MPL-1.1)",
        false,
    ),
    entry(
        "es-SV",
        "es-SV",
        "Spanish (El Salvador)",
        "(GPL-3.0 OR LGPL-3.0 OR MPL-1.1)",
        false,
    ),
    entry(
        "es-US",
        "es-US",
        "Spanish (United States of America)",
        "(GPL-3.0 OR LGPL-3.0 OR MPL-1.1)",
        false,
    ),
    entry(
        "es-UY",
        "es-UY",
        "Spanish (Uruguay)",
        "(GPL-3.0 OR LGPL-3.0 OR MPL-1.1)",
        false,
    ),
    entry(
        "es-VE",
        "es-VE",
        "Spanish (Venezuela)",
        "(GPL-3.0 OR LGPL-3.0 OR MPL-1.1)",
        false,
    ),
    entry("et", "et", "Estonian", "LGPL-2.1", false),
    entry("eu", "eu", "Basque", "GPL-2.0", false),
    entry("fa", "fa", "Persian", "Apache-2.0", false),
    entry(
        "fo",
        "fo",
        "Faroese",
        "(GPL-2.0 OR LGPL-2.1 OR MPL-1.1)",
        false,
    ),
    entry("fr", "fr", "French", "MPL-2.0", false),
    entry("fur", "fur", "Friulian", "GPL-2.0", false),
    entry("fy", "fy", "Western Frisian", "GPL-3.0", false),
    entry("ga", "ga", "Irish", "GPL-2.0", false),
    entry("gd", "gd", "Scottish Gaelic", "GPL-3.0", false),
    entry("he", "he", "Hebrew", "AGPL-3.0", false),
    entry("hr", "hr", "Croatian", "(LGPL-2.1 OR SISSL)", false),
    entry(
        "hu",
        "hu",
        "Hungarian",
        "(GPL-2.0 OR LGPL-2.1 OR MPL-1.1)",
        false,
    ),
    entry(
        "hyw",
        "hyw",
        "Western Armenian",
        "(GPL-2.0 OR LGPL-2.1 OR MPL-1.1)",
        false,
    ),
    entry("ie", "ie", "Interlingue", "Apache-2.0", false),
    entry("is", "is", "Icelandic", "CC-BY-SA-3.0", false),
    entry("it", "it", "Italian", "GPL-3.0", false),
    entry("ka", "ka", "Georgian", "MIT", false),
    entry(
        "ko",
        "ko",
        "Korean",
        "(GPL-2.0 OR LGPL-2.1 OR MPL-1.1)",
        false,
    ),
    entry("lb", "lb", "Luxembourgish", "EUPL-1.1", false),
    entry("lt", "lt", "Lithuanian", "BSD-3-Clause", false),
    entry("ltg", "ltg", "Latgalian", "LGPL-2.1", false),
    entry("lv", "lv", "Latvian", "LGPL-2.1", false),
    entry("mk", "mk", "Macedonian", "GPL-3.0", false),
    entry("nb", "nb", "Norwegian Bokmål", "GPL-2.0", false),
    entry("nds", "nds", "Low German", "GPL-3.0", false),
    entry("nl", "nl", "Dutch", "(BSD-3-Clause OR CC-BY-3.0)", false),
    entry("nn", "nn", "Norwegian Nynorsk", "GPL-2.0", false),
    entry("oc", "oc", "Occitan", "GPL-2.0", false),
    entry(
        "pl",
        "pl",
        "Polish",
        "(GPL-3.0 OR LGPL-3.0 OR MPL-2.0)",
        false,
    ),
    entry("pt", "pt", "Portuguese", "(LGPL-3.0 OR MPL-2.0)", false),
    entry(
        "pt-PT",
        "pt-PT",
        "Portuguese (Portugal)",
        "(GPL-2.0 OR LGPL-2.1 OR MPL-1.1)",
        false,
    ),
    entry(
        "ro",
        "ro",
        "Romanian",
        "(GPL-2.0 OR LGPL-2.1 OR MPL-1.1)",
        false,
    ),
    entry("ru", "ru", "Russian", "BSD-3-Clause", false),
    entry("rw", "rw", "Kinyarwanda", "GPL-3.0", false),
    entry(
        "sk",
        "sk",
        "Slovak",
        "(GPL-2.0 OR LGPL-2.1 OR MPL-1.1)",
        false,
    ),
    entry("sl", "sl", "Slovenian", "(GPL-3.0 OR LGPL-2.1)", false),
    entry(
        "sr",
        "sr",
        "Serbian",
        "(GPL-2.0 OR LGPL-2.1 OR MPL-1.1 OR CC-BY-SA-3.0)",
        false,
    ),
    entry(
        "sr-Latn",
        "sr-Latn",
        "Serbian (Latin script)",
        "(GPL-2.0 OR LGPL-2.1 OR MPL-1.1 OR CC-BY-SA-3.0)",
        false,
    ),
    entry("sv", "sv", "Swedish", "LGPL-3.0", false),
    entry("sv-FI", "sv-FI", "Swedish (Finland)", "LGPL-3.0", false),
    entry("tk", "tk", "Turkmen", "Apache-2.0", false),
    entry("tlh", "tlh", "Klingon", "Apache-2.0", false),
    entry(
        "tlh-Latn",
        "tlh-Latn",
        "Klingon (Latin script)",
        "Apache-2.0",
        false,
    ),
    entry("uk", "uk", "Ukrainian", "GPL-3.0", false),
    entry("vi", "vi", "Vietnamese", "GPL-2.0", false),
];

/// Every language Sumi can check, bundled or downloadable, in repository order.
///
/// The repository's Breton, Danish, Galician, Armenian, Interlingua, Latin,
/// Mongolian, Nepali and Turkish dictionaries are left out: `spellbook`
/// rejects their files (A8), so offering them would only end in an error.
#[must_use]
pub fn catalog() -> &'static [CatalogEntry] {
    CATALOG
}

/// Catalog entry for `tag`.
#[must_use]
pub fn catalog_entry(tag: &LanguageTag) -> Option<&'static CatalogEntry> {
    CATALOG.iter().find(|e| e.tag == tag.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_are_valid_unique_and_sorted_by_source() {
        let mut seen = std::collections::BTreeSet::new();
        for e in catalog() {
            assert_eq!(
                LanguageTag::parse(e.tag).map(|t| t.to_string()),
                Some(e.tag.to_owned())
            );
            assert!(seen.insert(e.tag), "duplicate {}", e.tag);
        }
        let dirs: Vec<_> = catalog().iter().map(|e| e.source_dir).collect();
        let mut sorted = dirs.clone();
        sorted.sort_unstable();
        assert_eq!(dirs, sorted);
    }

    #[test]
    fn languages_spellbook_cannot_load_are_not_offered() {
        for tag in ["br", "da", "gl", "hy", "ia", "la", "mn", "ne", "tr"] {
            assert!(catalog_entry(&LanguageTag::from_static(tag)).is_none());
        }
    }

    #[test]
    fn only_english_us_and_uk_are_bundled() {
        let bundled: Vec<_> = catalog()
            .iter()
            .filter(|e| e.is_bundled())
            .map(|e| e.tag)
            .collect();
        assert_eq!(bundled, ["en-US", "en-GB"]);
    }

    #[test]
    fn every_downloadable_dictionary_has_digests() {
        assert!(CHECKSUMS.is_sorted_by_key(|(tag, _)| *tag));
        for e in catalog() {
            let files = e.download_files();
            assert_eq!(files.is_none(), e.is_bundled(), "{}", e.tag);
            for f in files.iter().flat_map(|f| [&f.aff, &f.dic, &f.license]) {
                assert_eq!(f.digest.sha256.len(), 64, "{}", f.url);
                assert!(f.digest.size > 0, "{}", f.url);
            }
        }
        let et = catalog_entry(&LanguageTag::from_static("et")).unwrap();
        assert!(et.download_urls().license.ends_with("/et/readme.md"));
    }

    #[test]
    fn download_urls_are_pinned() {
        let de = catalog_entry(&LanguageTag::from_static("de")).unwrap();
        let urls = de.download_urls();
        assert_eq!(
            urls.aff,
            format!("{RAW_BASE}/{SOURCE_REVISION}/dictionaries/de/index.aff")
        );
        assert!(urls.dic.ends_with("/dictionaries/de/index.dic"));
        assert!(urls.license.ends_with("/dictionaries/de/license"));
        let us = catalog_entry(&LanguageTag::from_static("en-US")).unwrap();
        assert!(
            us.download_urls()
                .dic
                .ends_with("/dictionaries/en/index.dic")
        );
    }
}
