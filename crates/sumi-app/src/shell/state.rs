//! Application-wide state shared by all windows.

use gpui_kit::{AnyWindowHandle, App, Global, WeakEntity};
use std::path::{Path, PathBuf};
use sumi_config::{AppDirs, Keymap, Preferences};
use sumi_persist::Persistence;
use sumi_theme::{Theme, ThemeRegistry};
use sumi_workspace::{RecentItems, RecentKind};

use crate::shell::window::SumiWindow;

/// Global application state.
pub struct AppState {
    /// Effective Preferences.
    pub prefs: Preferences,
    /// User data directories (`None` when the platform has none).
    pub dirs: Option<AppDirs>,
    /// Installed themes.
    pub themes: ThemeRegistry,
    /// Current theme ID.
    pub theme_id: String,
    /// Current theme.
    pub theme: Theme,
    /// Recent files and folders.
    pub recent: RecentItems,
    /// Shortcuts.
    pub keymap: Keymap,
    /// File access.
    pub persistence: std::sync::Arc<Persistence>,
    next_document: u64,
    /// Open windows.
    pub windows: Vec<(AnyWindowHandle, WeakEntity<SumiWindow>)>,
}

impl Global for AppState {}

impl AppState {
    /// Creates the state.
    pub fn new(
        prefs: Preferences,
        dirs: Option<AppDirs>,
        themes: ThemeRegistry,
        recent: RecentItems,
        keymap: Keymap,
    ) -> Self {
        let theme_id = themes.select(&prefs.appearance, false).to_owned();
        let theme = themes
            .get(&theme_id)
            .cloned()
            .or_else(|| themes.get(sumi_theme::DEFAULT_THEME).cloned())
            .unwrap_or_else(|| {
                ThemeRegistry::builtin()
                    .resolve(sumi_theme::DEFAULT_THEME, None, None)
                    .theme
            });
        Self {
            prefs,
            dirs,
            themes,
            theme_id,
            theme,
            recent,
            keymap,
            persistence: std::sync::Arc::new(Persistence::new()),
            next_document: 1,
            windows: Vec::new(),
        }
    }

    /// A fresh document identity.
    pub fn next_document_id(&mut self) -> sumi_document::DocumentId {
        let id = self.next_document;
        self.next_document += 1;
        sumi_document::DocumentId(id)
    }

    /// Records an opened or saved file in the recent list and persists it.
    pub fn record_recent(&mut self, path: &Path) {
        if self.recent.record(RecentKind::File, path).unwrap_or(false) {
            self.save_recent();
        }
    }

    /// Persists the recent list.
    pub fn save_recent(&self) {
        if let Some(dirs) = &self.dirs {
            let _ = self.recent.save(&dirs.recent_items());
        }
    }

    /// Recent files that still exist, most recent first.
    pub fn recent_files(&mut self) -> Vec<PathBuf> {
        if self.recent.prune_missing(|_, p| p.exists()) {
            self.save_recent();
        }
        self.recent.files().map(Path::to_path_buf).collect()
    }

    /// The global state.
    pub fn get(cx: &App) -> &Self {
        cx.global::<Self>()
    }
}
