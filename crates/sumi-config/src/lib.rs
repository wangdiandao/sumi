//! Settings for Sumi.
//!
//! Precedence is fixed: product defaults → global preferences (including the
//! advanced config file) → current file settings → session state. There is no
//! workspace layer (`docs/design/product.md#setting-precedence`). Every read
//! normalizes into an effective settings object; unknown or invalid values
//! never fail the application.

mod dirs;
pub mod front_matter;
mod keymap;
mod migrate;
pub mod prefs;
mod startup;
mod store;
pub mod zoom;

pub use dirs::{APP_DIR_NAME, AppDirs};
pub use front_matter::{FileSettings, app_key_prefix};
pub use keymap::{DEFAULT_BINDINGS, DefaultBinding, Keymap, normalize_label, platform_accelerator};
pub use migrate::{first_install, migrate};
pub use prefs::Preferences;
pub use startup::{ClosedSession, StartupPlan, startup_plan};
pub use store::{
    AdvancedConfig, CONF_DEFAULT_JSON, FontFamily, SCHEMA_VERSION, SearchService, load_preferences,
    parse_jsonc, save_preferences,
};

/// ID of the default theme (清简).
pub const DEFAULT_THEME: &str = "qingjian";

/// Built-in theme IDs in menu order: 清简, 墨夜, 纸页, 书卷, 轻刊.
pub const BUILTIN_THEMES: [&str; 5] = ["qingjian", "moye", "zhiye", "shujuan", "qingkan"];

/// Session-only state (never persisted as preferences).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[allow(clippy::struct_excessive_bools)]
pub struct SessionState {
    /// Read-only mode.
    pub read_only: bool,
    /// Focus mode.
    pub focus_mode: bool,
    /// Typewriter mode.
    pub typewriter_mode: bool,
    /// Source code mode.
    pub source_mode: bool,
    /// The document has a file on disk.
    pub has_file: bool,
    /// The status bar is shown in this window.
    pub status_bar: bool,
    /// The word-count popover is open.
    pub word_count: bool,
    /// The editor toolbar is shown (Preferences).
    pub toolbar: bool,
    /// The interface inspector is available: debugging is enabled in a
    /// build that has it.
    pub inspector: bool,
}

/// Effective settings for one document window.
#[derive(Debug, Clone, PartialEq)]
pub struct Effective {
    /// Global preferences (defaults already merged).
    pub prefs: Preferences,
    /// Advanced configuration.
    pub advanced: AdvancedConfig,
    /// Current file's settings.
    pub file: FileSettings,
    /// Session state.
    pub session: SessionState,
}

impl Effective {
    /// Combines the layers.
    #[must_use]
    pub fn new(
        prefs: Preferences,
        advanced: AdvancedConfig,
        file: FileSettings,
        session: SessionState,
    ) -> Self {
        Self {
            prefs,
            advanced,
            file,
            session,
        }
    }

    /// Default code language: file setting overrides the preference.
    #[must_use]
    pub fn default_code_language(&self) -> &str {
        self.file
            .default_code_language
            .as_deref()
            .unwrap_or(&self.prefs.markdown.default_code_language)
    }

    /// Line ending for new text (file setting overrides the preference).
    #[must_use]
    pub fn line_ending(&self) -> prefs::LineEndingPref {
        match self.file.line_ending.as_deref() {
            Some("crlf") => prefs::LineEndingPref::Crlf,
            Some("lf") => prefs::LineEndingPref::Lf,
            _ => self.prefs.editor.default_line_ending,
        }
    }

    /// Image copy destination: the file key overrides the global "insert image" setting.
    #[must_use]
    pub fn image_copy_target(&self) -> Option<String> {
        if let Some(t) = &self.file.copy_images_to {
            return Some(t.clone());
        }
        use prefs::ImageInsertAction as A;
        match self.prefs.image.insert_action {
            A::None => None,
            A::CopyToCurrentFolder => Some("./".into()),
            A::CopyToAssets => Some("./assets".into()),
            A::CopyToFilenameAssets => Some("./${filename}.assets".into()),
            A::CopyToCustomFolder => Some(self.prefs.image.custom_folder.clone()),
            A::Upload => Some("upload".into()),
        }
    }

    /// Whether text-modifying commands are allowed.
    #[must_use]
    pub fn editable(&self) -> bool {
        !self.session.read_only
    }

    /// The theme for the current system appearance.
    #[must_use]
    pub fn theme_for(&self, system_dark: bool) -> &str {
        self.prefs.appearance.theme_for(system_dark)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_layer_overrides_global() {
        let mut prefs = Preferences::default();
        prefs.markdown.default_code_language = "rust".into();
        let mut e = Effective::new(
            prefs,
            AdvancedConfig::default(),
            FileSettings::default(),
            SessionState::default(),
        );
        assert_eq!(e.default_code_language(), "rust");
        assert_eq!(e.image_copy_target(), None);
        e.file = FileSettings::from_front_matter(
            "typora-default-code-language: python\ntypora-copy-images-to: ./img\n",
        );
        assert_eq!(e.default_code_language(), "python");
        assert_eq!(e.image_copy_target().as_deref(), Some("./img"));
        e.session.read_only = true;
        assert!(!e.editable());
        assert_eq!(e.theme_for(true), DEFAULT_THEME);
        e.prefs.appearance.separate_dark_theme = true;
        assert_eq!(e.theme_for(true), "moye");
    }
}
