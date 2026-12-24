//! What the last session closed, and what a launch without arguments opens
//! (`docs/design/product.md#startup-restoration`).

use crate::prefs::{FilePrefs, Startup};
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};

/// The last closed files and folder, stored in `state.json`. Recent records
/// are separate: clearing them does not touch this state
/// (`docs/design/workspace.md#sorting-recent-records`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ClosedSession {
    /// Files shown when the application ended.
    pub files: Vec<PathBuf>,
    /// The last closed workspace folder.
    pub folder: Option<PathBuf>,
}

impl ClosedSession {
    /// Reads the state file; a missing or invalid file is an empty state.
    #[must_use]
    pub fn load(file: &Path) -> Self {
        std::fs::read_to_string(file)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    /// Writes the state file.
    ///
    /// # Errors
    /// The folder or file could not be written.
    pub fn save(&self, file: &Path) -> io::Result<()> {
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(file, serde_json::to_string_pretty(self)?)
    }
}

/// What a launch without file arguments opens. An empty plan means one blank
/// untitled document.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StartupPlan {
    /// Workspace folder of the first window.
    pub folder: Option<PathBuf>,
    /// Files to open, the first one in the first window.
    pub files: Vec<PathBuf>,
}

/// Applies the "On launch" preference. Targets that no longer exist are
/// left out, so a removed folder falls back to a new file.
#[must_use]
pub fn startup_plan(
    prefs: &FilePrefs,
    closed: &ClosedSession,
    exists: impl Fn(&Path) -> bool,
) -> StartupPlan {
    let present = |p: &Option<PathBuf>| p.clone().filter(|p| exists(p));
    match prefs.startup {
        Startup::NewFile => StartupPlan::default(),
        Startup::RestoreFolder => StartupPlan {
            folder: present(&closed.folder),
            files: Vec::new(),
        },
        Startup::RestoreAll => StartupPlan {
            folder: present(&closed.folder),
            files: closed.files.iter().filter(|p| exists(p)).cloned().collect(),
        },
        Startup::OpenFolder => StartupPlan {
            folder: present(&prefs.startup_folder.as_ref().map(PathBuf::from)),
            files: Vec::new(),
        },
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn on_launch_choices() {
        let closed = ClosedSession {
            files: vec!["a.md".into(), "gone.md".into()],
            folder: Some("notes".into()),
        };
        let mut prefs = FilePrefs {
            startup_folder: Some("fixed".into()),
            ..FilePrefs::default()
        };
        let plan = |p: &FilePrefs| startup_plan(p, &closed, |f| f != Path::new("gone.md"));
        assert_eq!(plan(&prefs), StartupPlan::default());
        prefs.startup = Startup::RestoreFolder;
        assert_eq!(plan(&prefs).folder, Some("notes".into()));
        assert!(plan(&prefs).files.is_empty());
        prefs.startup = Startup::RestoreAll;
        assert_eq!(plan(&prefs).folder, Some("notes".into()));
        assert_eq!(plan(&prefs).files, [PathBuf::from("a.md")]);
        prefs.startup = Startup::OpenFolder;
        assert_eq!(plan(&prefs).folder, Some("fixed".into()));
        assert_eq!(
            startup_plan(&prefs, &closed, |_| false),
            StartupPlan::default(),
            "a missing folder opens a new file"
        );
    }

    #[test]
    fn state_file_round_trips_and_tolerates_damage() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("sub").join("state.json");
        assert_eq!(ClosedSession::load(&file), ClosedSession::default());
        let state = ClosedSession {
            files: vec!["a.md".into()],
            folder: None,
        };
        state.save(&file).unwrap();
        assert_eq!(ClosedSession::load(&file), state);
        std::fs::write(&file, "{ nope").unwrap();
        assert_eq!(ClosedSession::load(&file), ClosedSession::default());
    }
}
