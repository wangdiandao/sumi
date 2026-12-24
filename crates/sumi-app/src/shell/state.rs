//! Application-wide state shared by all windows.

use gpui_kit::{AnyWindowHandle, App, Global, WeakEntity};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;
use sumi_config::{AppDirs, Keymap, Preferences};
use sumi_persist::{DraftEntry, DraftStore, Persistence};
use sumi_theme::{Theme, ThemeRegistry};
use sumi_workspace::{ClosedFiles, RecentItems, RecentKind};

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
    /// Whether the system is in dark mode.
    pub system_dark: bool,
    /// Files closed in this session ("Reopen Closed File").
    pub closed_files: ClosedFiles,
    /// Recent files and folders.
    pub recent: RecentItems,
    /// Shortcuts.
    pub keymap: Keymap,
    /// File access.
    pub persistence: Arc<Persistence>,
    /// Draft backups (`None` without a user data directory).
    pub drafts: Option<Arc<DraftStore>>,
    /// Drafts left by an abnormal exit, offered once after startup.
    pub pending_recovery: Vec<DraftEntry>,
    started: Instant,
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
        drafts: Option<DraftStore>,
    ) -> Self {
        let pending_recovery = drafts
            .as_ref()
            .map(DraftStore::recoverable)
            .unwrap_or_default();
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
            system_dark: false,
            closed_files: ClosedFiles::default(),
            recent,
            keymap,
            persistence: Arc::new(Persistence::new()),
            drafts: drafts.map(Arc::new),
            pending_recovery,
            started: Instant::now(),
            next_document: 1,
            windows: Vec::new(),
        }
    }

    /// Default Preferences and built-in themes, with user data in `root`.
    #[cfg(test)]
    pub fn for_test(root: Option<PathBuf>) -> Self {
        Self::new(
            Preferences::default(),
            root.map(AppDirs::at),
            ThemeRegistry::builtin(),
            RecentItems::default(),
            Keymap::new(&std::collections::BTreeMap::new()),
            None,
        )
    }

    /// Whether the separate dark theme applies now
    /// (`docs/design/interface.md#dark-mode`).
    pub fn uses_dark_theme(&self) -> bool {
        self.system_dark && self.prefs.appearance.separate_dark_theme
    }

    /// Loads the theme the Preferences select for the current system
    /// appearance, with the user's theme override files.
    pub fn select_theme(&mut self) {
        let id = self
            .themes
            .select(&self.prefs.appearance, self.system_dark)
            .to_owned();
        let resolved = match &self.dirs {
            Some(dirs) => self.themes.load(&dirs.themes(), &id),
            None => self.themes.resolve(&id, None, None),
        };
        self.theme_id = resolved.id;
        self.theme = resolved.theme;
    }

    /// Monotonic milliseconds since launch (the clock of all scheduling).
    pub fn now_ms(&self) -> u64 {
        u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    /// Backup metadata for the current wall-clock time.
    pub fn draft_meta(&self) -> sumi_persist::DraftMeta {
        let now = chrono::Local::now();
        sumi_persist::DraftMeta {
            clock: sumi_persist::DraftClock {
                unix_ms: now.timestamp_millis(),
                utc_offset_minutes: now.offset().local_minus_utc() / 60,
            },
            scroll: sumi_persist::DraftScroll::default(),
            untitled_name: rust_i18n::t!("app.untitled").to_string(),
        }
    }

    /// A fresh document identity.
    pub fn next_document_id(&mut self) -> sumi_document::DocumentId {
        let id = self.next_document;
        self.next_document += 1;
        sumi_document::DocumentId(id)
    }

    /// Records an opened or saved file in the recent list and persists it,
    /// unless Preferences turned recording off.
    pub fn record_recent(&mut self, path: &Path) {
        if !self.prefs.file.record_recent {
            return;
        }
        if self.recent.record(RecentKind::File, path).unwrap_or(false) {
            self.save_recent();
        }
    }

    /// Writes the Preferences to the preferences file.
    pub fn save_preferences(&self) {
        if let Some(dirs) = &self.dirs {
            let _ = std::fs::create_dir_all(dirs.root());
            let _ = std::fs::write(
                dirs.preferences(),
                sumi_config::save_preferences(&self.prefs),
            );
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
