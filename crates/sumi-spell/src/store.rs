//! Installed dictionaries and on-demand downloads.
//!
//! Downloaded dictionaries live in the user data directory
//! ([`AppDirs::dictionaries`]) as `<tag>.aff`, `<tag>.dic` and
//! `<tag>.license`, next to the user dictionary `user.dic`. A dictionary
//! counts as installed only when both its `.aff` and `.dic` exist; the `.aff`
//! is written last, so an interrupted install is never listed.
//!
//! Network transfer is not done here: the app passes a [`DictionaryFetcher`]
//! (implemented by `sumi-net`) to [`DictionaryStore::download`], which is
//! called only after the user selects a language
//! (`docs/design/quality.md#network-privacy`).

use crate::catalog::{CatalogEntry, DownloadFiles, RemoteFile, catalog, catalog_entry};
use crate::dictionary::{BUNDLED_TAGS, SpellDictionary, is_bundled};
use crate::error::{FetchError, SpellError};
use crate::tag::LanguageTag;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use sumi_config::AppDirs;

/// Cooperative cancellation flag shared between the requester and a running
/// download. Cancelling is idempotent.
#[derive(Debug, Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    /// A token that is not cancelled.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Requests cancellation.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    /// Whether cancellation was requested.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// Download hook implemented by the networking layer (`sumi-net`).
///
/// Implementations fetch `file.url` over HTTPS and return the body only when
/// its size and SHA-256 match `file.digest`. They should poll `cancel` and return [`FetchError::Cancelled`] once it is set. They
/// receive only catalog URLs, never document content.
pub trait DictionaryFetcher {
    /// Fetches one file.
    ///
    /// # Errors
    /// [`FetchError::Cancelled`] or [`FetchError::Failed`].
    fn fetch(&self, file: &RemoteFile, cancel: &CancelToken) -> Result<Vec<u8>, FetchError>;
}

/// The raw files of one dictionary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DictionaryFiles {
    /// `.aff` contents (UTF-8).
    pub aff: Vec<u8>,
    /// `.dic` contents (UTF-8).
    pub dic: Vec<u8>,
    /// License text, if known.
    pub license: Option<Vec<u8>>,
}

/// An installed dictionary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledDictionary {
    /// Language.
    pub tag: LanguageTag,
    /// Shipped with Sumi rather than downloaded.
    pub bundled: bool,
}

/// One row of the language panel / Preferences language list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LanguageListItem {
    /// Catalog entry (tag, name, license).
    pub entry: &'static CatalogEntry,
    /// Usable without downloading.
    pub installed: bool,
}

/// Writes `bytes` to `path` through a same-directory temporary file,
/// `sync_all` and an atomic replace.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), SpellError> {
    let fail = |e: &std::io::Error| SpellError::io(path, e);
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(dir).map_err(|e| fail(&e))?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(|e| fail(&e))?;
    tmp.write_all(bytes).map_err(|e| fail(&e))?;
    tmp.as_file().sync_all().map_err(|e| fail(&e))?;
    tmp.persist(path).map_err(|e| fail(&e.error))?;
    Ok(())
}

/// The bundled dictionaries plus those downloaded into one directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DictionaryStore {
    dir: PathBuf,
}

impl DictionaryStore {
    /// The store in the user data directory.
    #[must_use]
    pub fn new(dirs: &AppDirs) -> Self {
        Self::at(dirs.dictionaries())
    }

    /// A store rooted at `dir` (tests, portable use).
    #[must_use]
    pub fn at(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    /// Directory holding downloaded dictionaries.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn file(&self, tag: &LanguageTag, ext: &str) -> PathBuf {
        self.dir.join(format!("{tag}.{ext}"))
    }

    fn downloaded(&self, tag: &LanguageTag) -> bool {
        self.file(tag, "aff").is_file() && self.file(tag, "dic").is_file()
    }

    /// Whether `tag` can be loaded without a download.
    #[must_use]
    pub fn is_installed(&self, tag: &LanguageTag) -> bool {
        is_bundled(tag) || self.downloaded(tag)
    }

    /// Bundled dictionaries first, then downloaded ones sorted by tag. Files
    /// whose stem is not a valid tag (including `user.dic`) are ignored.
    #[must_use]
    pub fn installed(&self) -> Vec<InstalledDictionary> {
        let mut out: Vec<_> = BUNDLED_TAGS
            .iter()
            .map(|t| InstalledDictionary {
                tag: LanguageTag::from_static(t),
                bundled: true,
            })
            .collect();
        let mut downloaded: Vec<LanguageTag> = std::fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let name = e.file_name();
                let stem = name.to_str()?.strip_suffix(".aff")?;
                let tag = LanguageTag::parse(stem)?;
                (tag.as_str() == stem && !is_bundled(&tag) && self.downloaded(&tag)).then_some(tag)
            })
            .collect();
        downloaded.sort();
        out.extend(downloaded.into_iter().map(|tag| InstalledDictionary {
            tag,
            bundled: false,
        }));
        out
    }

    /// Catalog languages whose tag or English name contains `filter`
    /// (case-insensitive), with their install state, for the language panel.
    #[must_use]
    pub fn language_list(&self, filter: &str) -> Vec<LanguageListItem> {
        let needle = filter.trim().to_lowercase();
        catalog()
            .iter()
            .filter(|e| {
                needle.is_empty()
                    || e.tag().as_str().to_lowercase().contains(&needle)
                    || e.name().to_lowercase().contains(&needle)
            })
            .map(|entry| LanguageListItem {
                entry,
                installed: self.is_installed(&entry.tag()),
            })
            .collect()
    }

    /// Loads an installed dictionary.
    ///
    /// # Errors
    /// [`SpellError::NotInstalled`], [`SpellError::Io`] or
    /// [`SpellError::InvalidDictionary`].
    pub fn load(&self, tag: &LanguageTag) -> Result<SpellDictionary, SpellError> {
        if let Some(dict) = SpellDictionary::bundled(tag) {
            return dict;
        }
        if !self.downloaded(tag) {
            return Err(SpellError::NotInstalled(tag.to_string()));
        }
        let read = |p: PathBuf| std::fs::read(&p).map_err(|e| SpellError::io(&p, &e));
        let aff = read(self.file(tag, "aff"))?;
        let dic = read(self.file(tag, "dic"))?;
        SpellDictionary::from_hunspell_bytes(tag.clone(), &aff, &dic)
    }

    /// Validates and installs dictionary files for `tag`, returning the
    /// parsed dictionary.
    ///
    /// # Errors
    /// [`SpellError::Bundled`] for bundled tags,
    /// [`SpellError::InvalidDictionary`] if the files do not parse (nothing
    /// is written), [`SpellError::Io`] if writing fails.
    pub fn install(
        &self,
        tag: &LanguageTag,
        files: &DictionaryFiles,
    ) -> Result<SpellDictionary, SpellError> {
        if is_bundled(tag) {
            return Err(SpellError::Bundled(tag.to_string()));
        }
        let dict = SpellDictionary::from_hunspell_bytes(tag.clone(), &files.aff, &files.dic)?;
        self.write_files(tag, files)?;
        Ok(dict)
    }

    fn write_files(&self, tag: &LanguageTag, files: &DictionaryFiles) -> Result<(), SpellError> {
        // The `.aff` is the "installed" marker, so it goes last.
        write_atomic(&self.file(tag, "dic"), &files.dic)?;
        if let Some(license) = &files.license {
            write_atomic(&self.file(tag, "license"), license)?;
        }
        write_atomic(&self.file(tag, "aff"), &files.aff)
    }

    /// Downloads, validates and installs the catalog dictionary `tag`.
    /// Intended to run on a background task.
    ///
    /// # Errors
    /// [`SpellError::NotInCatalog`], [`SpellError::Bundled`],
    /// [`SpellError::Fetch`] (including cancellation, checked again before
    /// anything is written), plus the errors of [`DictionaryStore::install`].
    pub fn download(
        &self,
        tag: &LanguageTag,
        fetcher: &dyn DictionaryFetcher,
        cancel: &CancelToken,
    ) -> Result<SpellDictionary, SpellError> {
        let entry = catalog_entry(tag).ok_or_else(|| SpellError::NotInCatalog(tag.to_string()))?;
        let remote = entry
            .download_files()
            .ok_or_else(|| SpellError::Bundled(tag.to_string()))?;
        self.download_from(tag, &remote, fetcher, cancel)
    }

    /// [`DictionaryStore::download`] with explicit remote files.
    ///
    /// # Errors
    /// The same as [`DictionaryStore::download`], except for the catalog
    /// lookup.
    pub fn download_from(
        &self,
        tag: &LanguageTag,
        remote: &DownloadFiles,
        fetcher: &dyn DictionaryFetcher,
        cancel: &CancelToken,
    ) -> Result<SpellDictionary, SpellError> {
        let fetch = |file: &RemoteFile| {
            if cancel.is_cancelled() {
                return Err(FetchError::Cancelled);
            }
            fetcher.fetch(file, cancel)
        };
        let aff = fetch(&remote.aff)?;
        let dic = fetch(&remote.dic)?;
        let license = fetch(&remote.license)?;
        let files = DictionaryFiles {
            aff,
            dic,
            license: Some(license),
        };
        let dict = SpellDictionary::from_hunspell_bytes(tag.clone(), &files.aff, &files.dic)?;
        if cancel.is_cancelled() {
            return Err(FetchError::Cancelled.into());
        }
        self.write_files(tag, &files)?;
        Ok(dict)
    }

    /// Deletes a downloaded dictionary. Returns `false` if it was not
    /// installed.
    ///
    /// # Errors
    /// [`SpellError::Bundled`] for bundled tags, [`SpellError::Io`] if a file
    /// cannot be removed.
    pub fn remove(&self, tag: &LanguageTag) -> Result<bool, SpellError> {
        if is_bundled(tag) {
            return Err(SpellError::Bundled(tag.to_string()));
        }
        let mut removed = false;
        // Remove the marker first so a partial removal is never listed.
        for ext in ["aff", "dic", "license"] {
            let path = self.file(tag, ext);
            match std::fs::remove_file(&path) {
                Ok(()) => removed |= ext != "license",
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(SpellError::io(&path, &e)),
            }
        }
        Ok(removed)
    }
}
