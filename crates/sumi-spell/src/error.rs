//! Domain errors.

use std::path::PathBuf;

/// Errors from loading, installing or persisting dictionaries.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SpellError {
    /// The dictionary files are not valid Hunspell files.
    #[error("invalid dictionary {tag}: {message}")]
    InvalidDictionary {
        /// Dictionary language.
        tag: String,
        /// Parser message.
        message: String,
    },
    /// No dictionary is installed for the language.
    #[error("dictionary {0} is not installed")]
    NotInstalled(String),
    /// The language is not in the download catalog.
    #[error("dictionary {0} is not available for download")]
    NotInCatalog(String),
    /// The dictionary is bundled and cannot be downloaded or removed.
    #[error("dictionary {0} is bundled")]
    Bundled(String),
    /// The word cannot be stored in the user dictionary (empty or contains
    /// whitespace).
    #[error("not a single word: {0:?}")]
    InvalidWord(String),
    /// Reading or writing a file failed.
    #[error("failed to access {path}: {message}")]
    Io {
        /// File involved.
        path: PathBuf,
        /// Operating-system error text.
        message: String,
    },
    /// The download hook failed.
    #[error("dictionary download failed: {0}")]
    Fetch(#[from] FetchError),
}

impl SpellError {
    /// Stable error code (also the localization message key).
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::InvalidDictionary { .. } => "spell.dictionary.invalid",
            Self::NotInstalled(_) => "spell.dictionary.notInstalled",
            Self::NotInCatalog(_) => "spell.dictionary.notInCatalog",
            Self::Bundled(_) => "spell.dictionary.bundled",
            Self::InvalidWord(_) => "spell.userDictionary.invalidWord",
            Self::Io { .. } => "spell.io",
            Self::Fetch(FetchError::Cancelled) => "spell.download.cancelled",
            Self::Fetch(FetchError::Failed(_)) => "spell.download.failed",
        }
    }

    pub(crate) fn io(path: impl Into<PathBuf>, e: &std::io::Error) -> Self {
        Self::Io {
            path: path.into(),
            message: e.to_string(),
        }
    }
}

/// Errors reported by a [`DictionaryFetcher`](crate::DictionaryFetcher).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FetchError {
    /// The transfer was cancelled through its [`CancelToken`](crate::CancelToken).
    #[error("cancelled")]
    Cancelled,
    /// Network or HTTP failure (message is shown to the user, never contains
    /// document content).
    #[error("{0}")]
    Failed(String),
}
