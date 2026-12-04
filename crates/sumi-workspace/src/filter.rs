//! Workspace filtering (`docs/design/workspace.md#workspace-filtering`).
//!
//! Entries whose name starts with a dot are hidden unless "Show hidden
//! files/folders" is on; excluded directories such as `node_modules` are never
//! shown. The file tree offers "Supported files" (default), "Custom" and "All
//! files"; the file list offers "Supported files" (default) and "Custom".
//! Custom mode is an ordered list of glob rules where a `!` prefix excludes;
//! the rules use gitignore glob syntax relative to the workspace root and the
//! last matching rule wins. When at least one including rule exists, a file
//! must match one to be shown; folders are only removed by excluding rules.

use crate::file_types::{EntryKind, classify_entry};
use crate::path_identity::PathCase;
use ignore::Match;
use ignore::overrides::{Override, OverrideBuilder};
use std::path::{Path, PathBuf};
use sumi_config::prefs::{FileFilterMode, FilePrefs};

/// Directories never shown or scanned.
pub const EXCLUDED_DIRECTORY_NAMES: &[&str] = &["node_modules"];

/// Which sidebar view a filter is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FilterView {
    /// The file tree (folders and files).
    Tree,
    /// The file list / articles view (supported files only, flat).
    List,
}

/// Effective display mode of a view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DisplayMode {
    /// Markdown and plain text (and containers).
    Supported,
    /// Custom glob rules.
    Custom,
    /// Every file (file tree only).
    All,
}

impl DisplayMode {
    /// The effective mode of `view` for a preference value. The file list has
    /// no "All files" mode, so that value falls back to "Supported files".
    #[must_use]
    pub const fn for_view(view: FilterView, mode: FileFilterMode) -> Self {
        match (view, mode) {
            (_, FileFilterMode::Supported) | (FilterView::List, FileFilterMode::All) => {
                Self::Supported
            }
            (_, FileFilterMode::Custom) => Self::Custom,
            (FilterView::Tree, FileFilterMode::All) => Self::All,
        }
    }
}

/// An invalid custom glob rule.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid glob rule {rule:?}: {message}")]
pub struct FilterError {
    /// The rule as written.
    pub rule: String,
    /// Parser message.
    pub message: String,
}

impl FilterError {
    /// Stable error code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        "workspace.filter.invalidGlob"
    }

    /// Localization key of the user-facing message.
    #[must_use]
    pub const fn message_key(&self) -> &'static str {
        "workspace.error.invalid_glob"
    }
}

/// Decides which entries a view shows and which folders scanning descends.
#[derive(Debug, Clone)]
pub struct EntryFilter {
    root: PathBuf,
    view: FilterView,
    mode: DisplayMode,
    show_hidden: bool,
    containers_enabled: bool,
    custom: Override,
}

impl EntryFilter {
    /// The filter `prefs` describe for `view` of the workspace at `root`.
    ///
    /// # Errors
    /// Fails when custom mode is active and a rule is not a valid glob.
    pub fn from_prefs(
        root: &Path,
        view: FilterView,
        prefs: &FilePrefs,
    ) -> Result<Self, FilterError> {
        let mode = match view {
            FilterView::Tree => prefs.file_tree_mode,
            FilterView::List => prefs.file_library_mode,
        };
        Self::new(
            root,
            view,
            DisplayMode::for_view(view, mode),
            prefs.show_hidden_files,
            &prefs.custom_globs,
        )
    }

    /// A filter with explicit settings; `custom_globs` is only used in custom
    /// mode. Glob matching is case-insensitive where the platform's paths are.
    ///
    /// # Errors
    /// Fails when custom mode is active and a rule is not a valid glob.
    pub fn new(
        root: &Path,
        view: FilterView,
        mode: DisplayMode,
        show_hidden: bool,
        custom_globs: &[String],
    ) -> Result<Self, FilterError> {
        let mode = match (view, mode) {
            (FilterView::List, DisplayMode::All) => DisplayMode::Supported,
            (_, other) => other,
        };
        let custom = if mode == DisplayMode::Custom {
            build_override(root, custom_globs)?
        } else {
            Override::empty()
        };
        Ok(Self {
            root: root.to_path_buf(),
            view,
            mode,
            show_hidden,
            containers_enabled: true,
            custom,
        })
    }

    /// Turns `.textbundle` / `.textpack` support on or off (internal option,
    /// on by default).
    #[must_use]
    pub const fn with_containers(mut self, enabled: bool) -> Self {
        self.containers_enabled = enabled;
        self
    }

    /// Workspace root.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The view this filter is for.
    #[must_use]
    pub const fn view(&self) -> FilterView {
        self.view
    }

    /// Effective display mode.
    #[must_use]
    pub const fn mode(&self) -> DisplayMode {
        self.mode
    }

    /// Whether containers are recognized.
    #[must_use]
    pub const fn containers_enabled(&self) -> bool {
        self.containers_enabled
    }

    /// Whether hidden entries are shown.
    #[must_use]
    pub const fn show_hidden(&self) -> bool {
        self.show_hidden
    }

    /// Classifies `path` and decides whether the view shows it. Returns the
    /// entry kind when shown. Folders that are shown are also descended by
    /// scanning (containers are never descended).
    #[must_use]
    pub fn admit(&self, path: &Path, is_dir: bool) -> Option<EntryKind> {
        let name = path.file_name()?.to_string_lossy();
        if !self.show_hidden && is_hidden_name(&name) {
            return None;
        }
        let kind = classify_entry(path, is_dir, self.containers_enabled);
        if kind == EntryKind::Directory {
            if EXCLUDED_DIRECTORY_NAMES.contains(&name.as_ref()) {
                return None;
            }
            let excluded = self.mode == DisplayMode::Custom
                && matches!(self.custom.matched(path, true), Match::Ignore(_));
            return (!excluded).then_some(kind);
        }
        let shown = match self.mode {
            DisplayMode::Supported => kind.is_document(),
            DisplayMode::All => true,
            // Containers are matched like files. With including rules present,
            // an unmatched file is reported as ignored.
            DisplayMode::Custom => !matches!(self.custom.matched(path, false), Match::Ignore(_)),
        };
        shown.then_some(kind)
    }

    /// Whether every folder between the workspace root and `path` is shown
    /// (none hidden, excluded or a container), i.e. whether scanning reaches
    /// `path`. Paths outside the root are never reached.
    #[must_use]
    pub fn reaches(&self, path: &Path) -> bool {
        let Ok(rel) = path.strip_prefix(&self.root) else {
            return false;
        };
        let mut current = self.root.clone();
        let mut components = rel.components().peekable();
        while let Some(component) = components.next() {
            if components.peek().is_none() {
                break;
            }
            current.push(component);
            if self.admit(&current, true) != Some(EntryKind::Directory) {
                return false;
            }
        }
        true
    }
}

/// Whether an entry with this name is hidden by default.
#[must_use]
pub fn is_hidden_name(name: &str) -> bool {
    name.starts_with('.')
}

fn build_override(root: &Path, rules: &[String]) -> Result<Override, FilterError> {
    let fail = |rule: &str, message: String| FilterError {
        rule: rule.to_owned(),
        message,
    };
    let mut builder = OverrideBuilder::new(root);
    builder
        .case_insensitive(PathCase::native() == PathCase::Insensitive)
        .map_err(|e| fail("", e.to_string()))?;
    for rule in rules {
        let trimmed = rule.trim();
        if trimmed.is_empty() {
            continue;
        }
        builder
            .add(trimmed)
            .map_err(|e| fail(trimmed, e.to_string()))?;
    }
    builder.build().map_err(|e| fail("", e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file_types::ContainerKind;

    fn root() -> PathBuf {
        if cfg!(windows) {
            PathBuf::from(r"C:\ws")
        } else {
            PathBuf::from("/ws")
        }
    }

    fn filter(view: FilterView, mode: DisplayMode, hidden: bool, globs: &[&str]) -> EntryFilter {
        let globs: Vec<String> = globs.iter().map(|g| (*g).to_owned()).collect();
        EntryFilter::new(&root(), view, mode, hidden, &globs).unwrap()
    }

    fn admit(f: &EntryFilter, rel: &str, is_dir: bool) -> Option<EntryKind> {
        f.admit(&root().join(rel), is_dir)
    }

    // F06: file tree filter rules and hidden files.
    #[test]
    fn f06_hidden_entries_and_excluded_directories() {
        let f = filter(FilterView::Tree, DisplayMode::Supported, false, &[]);
        assert_eq!(admit(&f, "notes.md", false), Some(EntryKind::Document));
        assert_eq!(admit(&f, ".secret.md", false), None);
        assert_eq!(admit(&f, ".git", true), None);
        assert_eq!(admit(&f, "node_modules", true), None);
        assert_eq!(admit(&f, "docs", true), Some(EntryKind::Directory));
        assert_eq!(admit(&f, "image.png", false), None);

        let shown = filter(FilterView::Tree, DisplayMode::Supported, true, &[]);
        assert_eq!(
            admit(&shown, ".secret.md", false),
            Some(EntryKind::Document)
        );
        assert_eq!(admit(&shown, ".git", true), Some(EntryKind::Directory));
        // Excluded directories stay excluded even with hidden files shown.
        assert_eq!(admit(&shown, "node_modules", true), None);
    }

    #[test]
    fn f06_display_modes() {
        let all = filter(FilterView::Tree, DisplayMode::All, false, &[]);
        assert_eq!(admit(&all, "image.png", false), Some(EntryKind::OtherFile));
        assert_eq!(admit(&all, ".hidden.png", false), None);

        // The file list has no "All files" mode.
        let list = filter(FilterView::List, DisplayMode::All, false, &[]);
        assert_eq!(list.mode(), DisplayMode::Supported);
        assert_eq!(admit(&list, "image.png", false), None);
        assert!(list.reaches(&root().join("a/b/c.md")));
        assert!(!list.reaches(&root().join("a/.git/c.md")));
        assert!(!list.reaches(&root().join("node_modules/c.md")));
        assert!(!list.reaches(&root().join("D.textbundle/text.md")));
        assert!(list.reaches(&root().join("top.md")));

        let supported = filter(FilterView::Tree, DisplayMode::Supported, false, &[]);
        assert_eq!(
            admit(&supported, "Doc.textbundle", true),
            Some(EntryKind::Container(ContainerKind::TextBundle))
        );
        assert_eq!(
            admit(&supported, "Doc.textpack", false),
            Some(EntryKind::Container(ContainerKind::TextPack))
        );
    }

    #[test]
    fn f06_custom_glob_rules() {
        let f = filter(
            FilterView::Tree,
            DisplayMode::Custom,
            false,
            &["*.md", "*.png", "!draft-*", "!archive"],
        );
        assert_eq!(admit(&f, "a.md", false), Some(EntryKind::Document));
        assert_eq!(admit(&f, "sub/b.png", false), Some(EntryKind::OtherFile));
        assert_eq!(admit(&f, "a.txt", false), None);
        assert_eq!(admit(&f, "draft-1.md", false), None);
        assert_eq!(admit(&f, "archive", true), None);
        assert_eq!(admit(&f, "docs", true), Some(EntryKind::Directory));
        // Hidden entries stay hidden in custom mode.
        assert_eq!(admit(&f, ".x.md", false), None);

        // Only excluding rules: everything else is shown.
        let only_excl = filter(FilterView::Tree, DisplayMode::Custom, false, &["!*.log"]);
        assert_eq!(
            admit(&only_excl, "a.png", false),
            Some(EntryKind::OtherFile)
        );
        assert_eq!(admit(&only_excl, "a.log", false), None);
    }

    #[test]
    fn invalid_glob_is_reported() {
        let err = EntryFilter::new(
            &root(),
            FilterView::Tree,
            DisplayMode::Custom,
            false,
            &["a[".to_owned()],
        )
        .unwrap_err();
        assert_eq!(err.rule, "a[");
        assert_eq!(err.code(), "workspace.filter.invalidGlob");
        // Rules are ignored outside custom mode.
        assert!(
            EntryFilter::new(
                &root(),
                FilterView::Tree,
                DisplayMode::Supported,
                false,
                &["a[".to_owned()]
            )
            .is_ok()
        );
    }

    #[test]
    fn prefs_defaults() {
        let f = EntryFilter::from_prefs(&root(), FilterView::Tree, &FilePrefs::default()).unwrap();
        assert_eq!(f.mode(), DisplayMode::Supported);
        assert!(!f.show_hidden());
        assert!(f.containers_enabled());
    }
}
