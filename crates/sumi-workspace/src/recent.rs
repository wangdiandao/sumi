//! Recent files and folders (`docs/design/workspace.md#sorting-recent-records`).
//!
//! Two independent most-recently-used lists. The model is the single business
//! entry for recording, removing, clearing and pruning; menus, the File Menu
//! Panel, Quick Open and the host's jump list only read [`RecentItems::files`]
//! and [`RecentItems::folders`]. Recent records are independent of startup
//! restoration (`docs/design/product.md#startup-restoration`), which lives in
//! session state.

use crate::path_identity::{PathCase, normalize_path, path_key};
use serde_json::{Map, Value};
use std::io::Write as _;
use std::path::{Path, PathBuf};

/// Maximum number of recent files.
pub const MAX_RECENT_FILES: usize = 50;

/// Maximum number of recent folders.
pub const MAX_RECENT_FOLDERS: usize = 20;

/// Version written to `recent.json`.
pub const RECENT_SCHEMA_VERSION: u32 = 1;

/// Which list an entry belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RecentKind {
    /// A document (including `.textbundle` / `.textpack` containers).
    File,
    /// A workspace root folder.
    Folder,
}

impl RecentKind {
    /// Capacity of this list.
    #[must_use]
    pub const fn limit(self) -> usize {
        match self {
            Self::File => MAX_RECENT_FILES,
            Self::Folder => MAX_RECENT_FOLDERS,
        }
    }

    const fn json_key(self) -> &'static str {
        match self {
            Self::File => "files",
            Self::Folder => "folders",
        }
    }
}

/// Errors from recording or persisting recent items.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RecentError {
    /// The path is not absolute and therefore has no identity.
    #[error("recent item path is not absolute: {0}")]
    RelativePath(PathBuf),
    /// Writing `recent.json` failed.
    #[error("failed to write recent items to {path}: {message}")]
    Write {
        /// Target file.
        path: PathBuf,
        /// Operating-system error text.
        message: String,
    },
}

impl RecentError {
    /// Stable error code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::RelativePath(_) => "workspace.recent.relativePath",
            Self::Write { .. } => "workspace.recent.write",
        }
    }
}

/// The default existence check: the target is present on disk.
#[must_use]
pub fn exists_on_disk(_kind: RecentKind, path: &Path) -> bool {
    path.exists()
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    path: PathBuf,
    key: String,
}

/// Recent files and recent folders, most recently used first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecentItems {
    files: Vec<Entry>,
    folders: Vec<Entry>,
    case: PathCase,
    recording: bool,
}

impl Default for RecentItems {
    fn default() -> Self {
        Self::new(PathCase::native())
    }
}

impl RecentItems {
    /// Empty lists with recording on, comparing paths under `case`.
    #[must_use]
    pub const fn new(case: PathCase) -> Self {
        Self {
            files: Vec::new(),
            folders: Vec::new(),
            case,
            recording: true,
        }
    }

    /// Applies the preference "Record recent files and folders". Turning it off
    /// stops new entries but keeps existing ones.
    pub fn set_recording(&mut self, enabled: bool) {
        self.recording = enabled;
    }

    /// Whether new entries are recorded.
    #[must_use]
    pub const fn is_recording(&self) -> bool {
        self.recording
    }

    /// Path comparison rule in use.
    #[must_use]
    pub const fn path_case(&self) -> PathCase {
        self.case
    }

    fn list(&self, kind: RecentKind) -> &Vec<Entry> {
        match kind {
            RecentKind::File => &self.files,
            RecentKind::Folder => &self.folders,
        }
    }

    fn list_mut(&mut self, kind: RecentKind) -> &mut Vec<Entry> {
        match kind {
            RecentKind::File => &mut self.files,
            RecentKind::Folder => &mut self.folders,
        }
    }

    /// Entries of `kind`, most recently used first, in their last recorded spelling.
    pub fn items(&self, kind: RecentKind) -> impl ExactSizeIterator<Item = &Path> {
        self.list(kind).iter().map(|e| e.path.as_path())
    }

    /// Recent files, most recently used first.
    pub fn files(&self) -> impl ExactSizeIterator<Item = &Path> {
        self.items(RecentKind::File)
    }

    /// Recent folders, most recently used first.
    pub fn folders(&self) -> impl ExactSizeIterator<Item = &Path> {
        self.items(RecentKind::Folder)
    }

    /// Both lists are empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.files.is_empty() && self.folders.is_empty()
    }

    /// Whether `path` is in the `kind` list.
    #[must_use]
    pub fn contains(&self, kind: RecentKind, path: &Path) -> bool {
        normalize_path(path).is_some_and(|p| {
            let key = path_key(&p, self.case);
            self.list(kind).iter().any(|e| e.key == key)
        })
    }

    /// Records a successful open (or Save As / first save to a new path) of a
    /// file, or a folder becoming the workspace root. An existing entry moves
    /// to the top and takes the new spelling; a full list drops its oldest
    /// entry. Returns whether the lists changed; nothing is recorded while
    /// recording is off.
    ///
    /// # Errors
    ///
    /// [`RecentError::RelativePath`] when `path` is not absolute.
    pub fn record(&mut self, kind: RecentKind, path: &Path) -> Result<bool, RecentError> {
        let normalized =
            normalize_path(path).ok_or_else(|| RecentError::RelativePath(path.to_path_buf()))?;
        if !self.recording {
            return Ok(false);
        }
        let key = path_key(&normalized, self.case);
        let list = self.list_mut(kind);
        let entry = Entry {
            path: normalized,
            key,
        };
        if list.first() == Some(&entry) {
            return Ok(false);
        }
        list.retain(|e| e.key != entry.key);
        list.insert(0, entry);
        list.truncate(kind.limit());
        Ok(true)
    }

    /// Removes `path` from the `kind` list (for example after opening it failed
    /// because the target has gone). Returns whether an entry was removed.
    pub fn remove(&mut self, kind: RecentKind, path: &Path) -> bool {
        let Some(normalized) = normalize_path(path) else {
            return false;
        };
        let key = path_key(&normalized, self.case);
        let list = self.list_mut(kind);
        let before = list.len();
        list.retain(|e| e.key != key);
        list.len() != before
    }

    /// "Clear Items" / Preferences "Clear": empties both lists. Returns whether
    /// anything was removed.
    pub fn clear(&mut self) -> bool {
        let changed = !self.is_empty();
        self.files.clear();
        self.folders.clear();
        changed
    }

    /// Removes entries whose target no longer exists; call before presenting a
    /// list. `exists` is injectable (use [`exists_on_disk`] in the app). Returns
    /// whether anything was removed.
    pub fn prune_missing(&mut self, mut exists: impl FnMut(RecentKind, &Path) -> bool) -> bool {
        let mut changed = false;
        for kind in [RecentKind::File, RecentKind::Folder] {
            let list = self.list_mut(kind);
            let before = list.len();
            list.retain(|e| exists(kind, &e.path));
            changed |= list.len() != before;
        }
        changed
    }

    /// Parses `recent.json` tolerantly: invalid content yields empty lists and
    /// invalid entries are skipped one by one. Duplicates keep their first
    /// (most recent) occurrence and each list is cut to its limit. Returns the
    /// diagnostics of skipped content.
    #[must_use]
    pub fn from_json(text: &str, case: PathCase) -> (Self, Vec<String>) {
        let mut items = Self::new(case);
        let mut diagnostics = Vec::new();
        let Ok(Value::Object(map)) = serde_json::from_str::<Value>(text) else {
            diagnostics.push("recent.unparseable".into());
            return (items, diagnostics);
        };
        for kind in [RecentKind::File, RecentKind::Folder] {
            let name = kind.json_key();
            let values = match map.get(name) {
                None => continue,
                Some(Value::Array(values)) => values,
                Some(_) => {
                    diagnostics.push(name.into());
                    continue;
                }
            };
            let list = items.list_mut(kind);
            for (i, value) in values.iter().enumerate() {
                let Some(normalized) = value.as_str().and_then(|s| normalize_path(Path::new(s)))
                else {
                    diagnostics.push(format!("{name}[{i}]"));
                    continue;
                };
                let key = path_key(&normalized, case);
                if list.iter().any(|e| e.key == key) {
                    continue;
                }
                if list.len() == kind.limit() {
                    diagnostics.push(format!("{name}.truncated"));
                    break;
                }
                list.push(Entry {
                    path: normalized,
                    key,
                });
            }
        }
        (items, diagnostics)
    }

    /// Serializes both lists as pretty JSON. Paths that are not valid UTF-8
    /// cannot be represented in JSON and are omitted.
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut map = Map::new();
        map.insert("version".into(), Value::from(RECENT_SCHEMA_VERSION));
        for kind in [RecentKind::File, RecentKind::Folder] {
            let paths = self
                .list(kind)
                .iter()
                .filter_map(|e| e.path.to_str())
                .map(Value::from)
                .collect();
            map.insert(kind.json_key().into(), Value::Array(paths));
        }
        serde_json::to_string_pretty(&Value::Object(map)).unwrap_or_else(|_| "{}".into())
    }

    /// Loads `recent.json` (see `sumi_config::AppDirs::recent_items`). A
    /// missing file yields empty lists without diagnostics; an unreadable or
    /// invalid one yields empty lists and never fails startup.
    #[must_use]
    pub fn load(file: &Path, case: PathCase) -> (Self, Vec<String>) {
        match std::fs::read_to_string(file) {
            Ok(text) => Self::from_json(&text, case),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Self::new(case), Vec::new()),
            Err(_) => (Self::new(case), vec!["recent.unreadable".into()]),
        }
    }

    /// Writes `recent.json` through a same-directory temporary file and an
    /// atomic replace, creating the parent directory if needed.
    ///
    /// # Errors
    ///
    /// [`RecentError::Write`] when the directory, temporary file or replace fails.
    pub fn save(&self, file: &Path) -> Result<(), RecentError> {
        let fail = |e: &dyn std::fmt::Display| RecentError::Write {
            path: file.to_path_buf(),
            message: e.to_string(),
        };
        let dir = match file.parent() {
            Some(d) if !d.as_os_str().is_empty() => d,
            _ => Path::new("."),
        };
        std::fs::create_dir_all(dir).map_err(|e| fail(&e))?;
        let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(|e| fail(&e))?;
        tmp.write_all(self.to_json().as_bytes())
            .map_err(|e| fail(&e))?;
        tmp.as_file().sync_all().map_err(|e| fail(&e))?;
        tmp.persist(file).map_err(|e| fail(&e.error))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    fn abs(p: &str) -> PathBuf {
        if cfg!(windows) {
            PathBuf::from(format!("C:{p}"))
        } else {
            PathBuf::from(p)
        }
    }

    fn files(items: &RecentItems) -> Vec<PathBuf> {
        items.files().map(Path::to_path_buf).collect()
    }

    fn folders(items: &RecentItems) -> Vec<PathBuf> {
        items.folders().map(Path::to_path_buf).collect()
    }

    #[test]
    fn most_recently_used_first_and_lists_are_independent() {
        let mut r = RecentItems::new(PathCase::Sensitive);
        assert_eq!(r.record(RecentKind::File, &abs("/a.md")), Ok(true));
        assert_eq!(r.record(RecentKind::File, &abs("/b.md")), Ok(true));
        assert_eq!(r.record(RecentKind::Folder, &abs("/notes")), Ok(true));
        assert_eq!(files(&r), vec![abs("/b.md"), abs("/a.md")]);
        assert_eq!(folders(&r), vec![abs("/notes")]);
        assert!(r.contains(RecentKind::Folder, &abs("/notes")));
        assert!(!r.contains(RecentKind::File, &abs("/notes")));
    }

    #[test]
    fn re_recording_moves_to_top_without_duplicates() {
        let mut r = RecentItems::new(PathCase::Sensitive);
        for p in ["/a.md", "/b.md", "/c.md"] {
            r.record(RecentKind::File, &abs(p)).ok();
        }
        assert_eq!(r.record(RecentKind::File, &abs("/a.md")), Ok(true));
        assert_eq!(files(&r), vec![abs("/a.md"), abs("/c.md"), abs("/b.md")]);
        assert_eq!(r.record(RecentKind::File, &abs("/a.md")), Ok(false));
        assert_eq!(r.files().len(), 3);
    }

    #[test]
    fn limits_drop_the_oldest_entry() {
        let mut r = RecentItems::new(PathCase::Sensitive);
        for i in 0..=MAX_RECENT_FILES {
            r.record(RecentKind::File, &abs(&format!("/f{i}.md"))).ok();
        }
        for i in 0..=MAX_RECENT_FOLDERS {
            r.record(RecentKind::Folder, &abs(&format!("/d{i}"))).ok();
        }
        assert_eq!(r.files().len(), 50);
        assert_eq!(r.folders().len(), 20);
        assert!(!r.contains(RecentKind::File, &abs("/f0.md")));
        assert!(!r.contains(RecentKind::Folder, &abs("/d0")));
        assert_eq!(r.files().next(), Some(abs("/f50.md").as_path()));
    }

    #[test]
    fn identity_is_normalized_and_case_rule_applies() {
        let mut r = RecentItems::new(PathCase::Insensitive);
        r.record(RecentKind::File, &abs("/Docs/A.md")).ok();
        r.record(RecentKind::File, &abs("/docs/./x/../a.MD")).ok();
        assert_eq!(
            files(&r),
            vec![abs("/docs/a.MD")],
            "latest spelling is shown"
        );

        let mut r = RecentItems::new(PathCase::Sensitive);
        r.record(RecentKind::File, &abs("/Docs/A.md")).ok();
        r.record(RecentKind::File, &abs("/docs/a.md")).ok();
        assert_eq!(r.files().len(), 2);
        r.record(RecentKind::Folder, &abs("/docs/")).ok();
        r.record(RecentKind::Folder, &abs("/docs")).ok();
        assert_eq!(folders(&r), vec![abs("/docs")]);
    }

    #[test]
    fn relative_paths_are_rejected() {
        let mut r = RecentItems::default();
        let err = r.record(RecentKind::File, Path::new("a.md"));
        assert_eq!(err, Err(RecentError::RelativePath(PathBuf::from("a.md"))));
        assert_eq!(
            err.err().map(|e| e.code()),
            Some("workspace.recent.relativePath")
        );
        assert!(r.is_empty());
        assert!(!r.remove(RecentKind::File, Path::new("a.md")));
    }

    #[test]
    fn recording_off_keeps_existing_entries() {
        let mut r = RecentItems::new(PathCase::Sensitive);
        r.record(RecentKind::File, &abs("/a.md")).ok();
        r.set_recording(false);
        assert!(!r.is_recording());
        assert_eq!(r.record(RecentKind::File, &abs("/b.md")), Ok(false));
        assert_eq!(files(&r), vec![abs("/a.md")]);
        r.set_recording(true);
        assert_eq!(r.record(RecentKind::File, &abs("/b.md")), Ok(true));
    }

    #[test]
    fn remove_and_clear() {
        let mut r = RecentItems::new(PathCase::Insensitive);
        r.record(RecentKind::File, &abs("/a.md")).ok();
        r.record(RecentKind::File, &abs("/b.md")).ok();
        r.record(RecentKind::Folder, &abs("/d")).ok();
        assert!(r.remove(RecentKind::File, &abs("/A.md")));
        assert!(!r.remove(RecentKind::File, &abs("/a.md")));
        assert!(!r.remove(RecentKind::Folder, &abs("/b.md")));
        assert_eq!(files(&r), vec![abs("/b.md")]);
        assert!(r.clear());
        assert!(r.is_empty());
        assert!(!r.clear());
    }

    #[test]
    fn prune_uses_the_injected_existence_check() {
        let mut r = RecentItems::new(PathCase::Sensitive);
        r.record(RecentKind::File, &abs("/gone.md")).ok();
        r.record(RecentKind::File, &abs("/kept.md")).ok();
        r.record(RecentKind::Folder, &abs("/gone")).ok();
        let mut seen = Vec::new();
        let changed = r.prune_missing(|kind, p| {
            seen.push(kind);
            !p.to_string_lossy().contains("gone")
        });
        assert!(changed);
        assert_eq!(seen.len(), 3);
        assert_eq!(files(&r), vec![abs("/kept.md")]);
        assert_eq!(r.folders().len(), 0);
        assert!(!r.prune_missing(|_, _| true));
    }

    #[test]
    fn prune_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.md");
        std::fs::write(&file, "x").unwrap();
        let mut r = RecentItems::default();
        r.record(RecentKind::File, &file).unwrap();
        r.record(RecentKind::File, &dir.path().join("missing.md"))
            .unwrap();
        r.record(RecentKind::Folder, dir.path()).unwrap();
        assert!(r.prune_missing(exists_on_disk));
        assert_eq!(r.files().len(), 1);
        assert_eq!(r.folders().len(), 1);
    }

    #[test]
    fn json_round_trip() {
        let mut r = RecentItems::new(PathCase::Sensitive);
        r.record(RecentKind::File, &abs("/a.md")).ok();
        r.record(RecentKind::File, &abs("/b.md")).ok();
        r.record(RecentKind::Folder, &abs("/notes")).ok();
        let (back, diags) = RecentItems::from_json(&r.to_json(), PathCase::Sensitive);
        assert!(diags.is_empty(), "{diags:?}");
        assert_eq!(back, r);
    }

    #[test]
    fn tolerant_loading() {
        for bad in ["", "{ nope", "[]", "42"] {
            let (r, d) = RecentItems::from_json(bad, PathCase::Sensitive);
            assert!(r.is_empty());
            assert_eq!(d, vec!["recent.unparseable".to_owned()]);
        }
        let a = abs("/a.md");
        let a = serde_json::to_string(&a.to_string_lossy()).unwrap_or_default();
        let upper = abs("/A.md");
        let upper = serde_json::to_string(&upper.to_string_lossy()).unwrap_or_default();
        let text = format!(
            r#"{{"version": 99, "files": [{a}, 3, "rel.md", {upper}, {a}], "folders": "x", "extra": 1}}"#
        );
        let (r, d) = RecentItems::from_json(&text, PathCase::Insensitive);
        assert_eq!(files(&r), vec![abs("/a.md")]);
        assert_eq!(r.folders().len(), 0);
        assert_eq!(
            d,
            vec![
                "files[1]".to_owned(),
                "files[2]".to_owned(),
                "folders".to_owned()
            ]
        );
    }

    #[test]
    fn loading_truncates_to_the_limit() {
        let paths: Vec<String> = (0..MAX_RECENT_FOLDERS + 5)
            .map(|i| abs(&format!("/d{i}")).to_string_lossy().into_owned())
            .collect();
        let text = serde_json::json!({ "folders": paths }).to_string();
        let (r, d) = RecentItems::from_json(&text, PathCase::Sensitive);
        assert_eq!(r.folders().len(), MAX_RECENT_FOLDERS);
        assert_eq!(r.folders().next(), Some(abs("/d0").as_path()));
        assert_eq!(d, vec!["folders.truncated".to_owned()]);
    }

    #[test]
    fn save_and_load_from_disk() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("nested").join("recent.json");
        let (missing, d) = RecentItems::load(&file, PathCase::Sensitive);
        assert!(missing.is_empty() && d.is_empty());

        let mut r = RecentItems::new(PathCase::Sensitive);
        r.record(RecentKind::File, &abs("/a.md")).unwrap();
        r.record(RecentKind::Folder, &abs("/notes")).unwrap();
        r.save(&file).unwrap();
        r.record(RecentKind::File, &abs("/b.md")).unwrap();
        r.save(&file).unwrap();
        let (back, d) = RecentItems::load(&file, PathCase::Sensitive);
        assert!(d.is_empty(), "{d:?}");
        assert_eq!(back, r);

        std::fs::write(&file, "garbage").unwrap();
        let (back, d) = RecentItems::load(&file, PathCase::Sensitive);
        assert!(back.is_empty());
        assert_eq!(d, vec!["recent.unparseable".to_owned()]);
    }

    #[test]
    fn save_failure_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let blocker = dir.path().join("file");
        std::fs::write(&blocker, "x").unwrap();
        let err = RecentItems::default()
            .save(&blocker.join("recent.json"))
            .unwrap_err();
        assert_eq!(err.code(), "workspace.recent.write");
    }
}
