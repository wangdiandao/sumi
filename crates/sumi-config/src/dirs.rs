//! User data directory layout (`docs/design/product.md#installation-directories`).

use std::path::{Path, PathBuf};

/// Application directory name.
pub const APP_DIR_NAME: &str = "Sumi";

/// Paths inside the user data directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppDirs {
    root: PathBuf,
}

impl AppDirs {
    /// `%APPDATA%\Sumi` on Windows, `~/Library/Application Support/Sumi` on
    /// macOS, `$XDG_CONFIG_HOME/Sumi` on Linux.
    #[must_use]
    pub fn system() -> Option<Self> {
        let base = directories::BaseDirs::new()?;
        Some(Self::at(base.config_dir().join(APP_DIR_NAME)))
    }

    /// A layout rooted at `root` (tests, portable use).
    #[must_use]
    pub fn at(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// Root directory.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Global preferences file.
    #[must_use]
    pub fn preferences(&self) -> PathBuf {
        self.root.join("preferences.json")
    }

    /// Window/session state (sidebar, window bounds, last closed files and folder).
    #[must_use]
    pub fn state(&self) -> PathBuf {
        self.root.join("state.json")
    }

    /// Recent files and folders (`docs/design/workspace.md#sorting-recent-records`).
    #[must_use]
    pub fn recent_items(&self) -> PathBuf {
        self.root.join("recent.json")
    }

    /// Advanced configuration.
    #[must_use]
    pub fn conf_user(&self) -> PathBuf {
        self.root.join("conf").join("conf.user.json")
    }

    /// User themes and overrides.
    #[must_use]
    pub fn themes(&self) -> PathBuf {
        self.root.join("themes")
    }

    /// Unsaved drafts and backups.
    #[must_use]
    pub fn drafts(&self) -> PathBuf {
        self.root.join("draftsRecover")
    }

    /// Temporary history storage for oversized undo records.
    #[must_use]
    pub fn history_store(&self) -> PathBuf {
        self.root.join("history")
    }

    /// Pasted image cache.
    #[must_use]
    pub fn image_cache(&self) -> PathBuf {
        self.root.join("images")
    }

    /// User spelling dictionary.
    #[must_use]
    pub fn user_dictionary(&self) -> PathBuf {
        self.root.join("dictionaries").join("user.dic")
    }

    /// Downloaded spelling dictionaries.
    #[must_use]
    pub fn dictionaries(&self) -> PathBuf {
        self.root.join("dictionaries")
    }

    /// Downloaded upload tools.
    #[must_use]
    pub fn upload_tools(&self) -> PathBuf {
        self.root.join("upload-tools")
    }

    /// Local logs.
    #[must_use]
    pub fn logs(&self) -> PathBuf {
        self.root.join("logs")
    }

    /// App-managed temporary files (`.textpack` extraction, export staging).
    #[must_use]
    pub fn temp(&self) -> PathBuf {
        self.root.join("tmp")
    }
}
