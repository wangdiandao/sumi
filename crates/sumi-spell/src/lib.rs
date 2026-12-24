//! Spell checking for Sumi
//! (`docs/design/settings.md#spell-checking-dictionaries`, stack adaptation
//! A8 in `docs/architecture.md#design-adaptations`).
//!
//! - [`SpellDictionary`]: Hunspell `.aff`/`.dic` dictionaries parsed with
//!   `spellbook`; English (United States and United Kingdom) is bundled.
//! - [`catalog`] / [`DictionaryStore`]: the downloadable languages, the
//!   installed list, and installing through a [`DictionaryFetcher`] supplied
//!   by the networking layer.
//! - [`UserDictionary`]: "Learn Spelling" / "Unlearn Spelling", persisted in
//!   the user data directory.
//! - [`detect_language`] / [`resolve_auto`]: automatic language detection
//!   with `whatlang`.
//! - [`SpellChecker`]: misspelled ranges and suggestions for a text with
//!   caller-supplied ranges to skip.
//!
//! The crate is headless and never touches GPUI.

mod catalog;
mod check;
mod checksums;
mod detect;
mod dictionary;
mod error;
mod store;
mod tag;
mod user_dict;

pub use catalog::{
    CatalogEntry, DownloadFiles, DownloadUrls, FileDigest, RemoteFile, SOURCE_REPOSITORY,
    SOURCE_REVISION, catalog, catalog_entry,
};
pub use check::{Misspelling, SpellChecker, SpellingActions, word_at};
pub use detect::{AutoLanguage, SAMPLE_CHARS, detect_language, language_sample, resolve_auto};
pub use dictionary::{BUNDLED_TAGS, DEFAULT_TAG, SpellDictionary, is_bundled};
pub use error::{FetchError, SpellError};
pub use store::{
    CancelToken, DictionaryFetcher, DictionaryFiles, DictionaryStore, InstalledDictionary,
    LanguageListItem,
};
pub use tag::{LanguageTag, SpellSetting};
pub use user_dict::{UserDictionary, WordSet};
