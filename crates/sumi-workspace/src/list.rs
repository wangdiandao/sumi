//! The file list / articles view model (`docs/design/workspace.md#file-list-scanning`).
//!
//! A flat list of the supported (or custom-matched) files of the workspace,
//! leaving out files above about 1 MB. Content excerpts are read lazily, at
//! most `maxFetchCountOnFileList` (default 500) files at a time.

use crate::file_types::EntryKind;
use crate::filter::EntryFilter;
use crate::scan::{PathState, ScannedEntry, WorkspaceScanner, fits_view, read_excerpt};
use crate::sort::{SortFields, SortOrder};
use crate::tree::ApplyOutcome;
use crate::watch::WatchChange;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Default of the advanced configuration `maxFetchCountOnFileList`.
pub const DEFAULT_MAX_FETCH_COUNT_ON_FILE_LIST: usize = 500;

/// The file list of one workspace.
#[derive(Debug, Clone)]
pub struct FileList {
    filter: EntryFilter,
    files: HashMap<PathBuf, ScannedEntry>,
    dirs: HashSet<PathBuf>,
    summaries: HashMap<PathBuf, String>,
    sort: SortOrder,
}

impl FileList {
    /// An empty list for the workspace at `filter.root()`.
    #[must_use]
    pub fn new(filter: EntryFilter) -> Self {
        let mut dirs = HashSet::new();
        dirs.insert(filter.root().to_path_buf());
        Self {
            filter,
            files: HashMap::new(),
            dirs,
            summaries: HashMap::new(),
            sort: SortOrder {
                folders_first: false,
                ..SortOrder::default()
            },
        }
    }

    /// The scanner that fills this list.
    #[must_use]
    pub fn scanner(&self) -> WorkspaceScanner {
        WorkspaceScanner::new(self.filter.clone())
    }

    /// Workspace root.
    #[must_use]
    pub fn root(&self) -> &Path {
        self.filter.root()
    }

    /// Number of files.
    #[must_use]
    pub fn len(&self) -> usize {
        self.files.len()
    }

    /// Whether the list is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// Current sort order.
    #[must_use]
    pub const fn sort_order(&self) -> SortOrder {
        self.sort
    }

    /// Changes the sort order.
    pub const fn set_sort_order(&mut self, order: SortOrder) {
        self.sort = order;
    }

    /// Adds or updates a scanned entry.
    pub fn insert(&mut self, entry: ScannedEntry) -> bool {
        if entry.kind.is_directory() {
            self.remove_file(&entry.path);
            return self.dirs.insert(entry.path);
        }
        if !fits_view(self.filter.view(), entry.kind, entry.meta) {
            return self.remove(&entry.path);
        }
        if self.dirs.contains(&entry.path) {
            self.remove(&entry.path);
        }
        match self.files.get(&entry.path) {
            Some(old) if old.kind == entry.kind && old.meta == entry.meta => false,
            _ => {
                self.summaries.remove(&entry.path);
                self.files.insert(entry.path.clone(), entry);
                true
            }
        }
    }

    /// Adds scanned entries.
    pub fn extend(&mut self, entries: impl IntoIterator<Item = ScannedEntry>) -> bool {
        let mut changed = false;
        for entry in entries {
            changed |= self.insert(entry);
        }
        changed
    }

    fn remove_file(&mut self, path: &Path) -> bool {
        self.summaries.remove(path);
        self.files.remove(path).is_some()
    }

    /// Removes `path` and, for a folder, everything below it.
    pub fn remove(&mut self, path: &Path) -> bool {
        let mut changed = self.remove_file(path);
        if self.dirs.contains(path) && path != self.root() {
            self.dirs.retain(|d| !d.starts_with(path));
            let before = self.files.len();
            self.files.retain(|p, _| !p.starts_with(path));
            self.summaries.retain(|p, _| !p.starts_with(path));
            changed |= before != self.files.len();
        }
        changed
    }

    /// Scans the subtree under `dir` completely and adds it.
    pub fn rescan(&mut self, dir: &Path) -> bool {
        let entries = WorkspaceScanner::starting_at(self.filter.clone(), dir).scan_rest(|| false);
        self.extend(entries)
    }

    /// Applies a re-stat'ed watch change (see [`FileTree::apply_change`](crate::FileTree::apply_change)).
    pub fn apply_change(&mut self, change: &WatchChange) -> ApplyOutcome {
        let path = &change.path;
        if path == self.root() {
            if change.state == PathState::Missing {
                self.files.clear();
                self.summaries.clear();
                self.dirs.retain(|d| d == path);
                return ApplyOutcome {
                    changed: true,
                    rescan: None,
                    root_removed: true,
                };
            }
            return ApplyOutcome::default();
        }
        let admitted = match change.state {
            PathState::Missing => None,
            PathState::Exists {
                is_dir,
                is_symlink,
                meta,
            } if self.filter.reaches(path) => self
                .filter
                .admit(path, is_dir)
                .map(|kind| (kind, is_symlink, meta)),
            PathState::Exists { .. } => None,
        };
        let Some((kind, is_symlink, meta)) = admitted else {
            return ApplyOutcome {
                changed: self.remove(path),
                ..ApplyOutcome::default()
            };
        };
        let was_dir = self.dirs.contains(path);
        let changed = self.insert(ScannedEntry {
            path: path.clone(),
            kind,
            depth: path
                .strip_prefix(self.root())
                .map_or(0, |r| r.components().count()),
            meta,
        });
        let rescan =
            (changed && !was_dir && kind.is_directory() && !is_symlink).then(|| path.clone());
        ApplyOutcome {
            changed,
            rescan,
            root_removed: false,
        }
    }

    /// Files under the current sort order.
    #[must_use]
    pub fn sorted(&self) -> Vec<&ScannedEntry> {
        let mut keyed: Vec<(String, &ScannedEntry)> =
            self.files.values().map(|e| (e.name(), e)).collect();
        keyed.sort_by(|(na, a), (nb, b)| {
            let fields = |name, e: &ScannedEntry| SortFields {
                name,
                is_dir: false,
                modified: e.meta.modified,
                created: e.meta.created,
            };
            self.sort
                .compare(&fields(na, a), &fields(nb, b))
                .then_with(|| a.path.cmp(&b.path))
        });
        keyed.into_iter().map(|(_, e)| e).collect()
    }

    /// The next files, in display order, whose excerpt has not been read; at
    /// most `max_fetch` (`maxFetchCountOnFileList`) of them.
    #[must_use]
    pub fn next_summary_batch(&self, max_fetch: usize) -> Vec<PathBuf> {
        self.sorted()
            .into_iter()
            .filter(|e| !self.summaries.contains_key(&e.path))
            .take(max_fetch)
            .map(|e| e.path.clone())
            .collect()
    }

    /// Stores an excerpt read for `path` (ignored if the file left the list).
    pub fn set_summary(&mut self, path: &Path, summary: String) {
        if self.files.contains_key(path) {
            self.summaries.insert(path.to_path_buf(), summary);
        }
    }

    /// The excerpt of `path`, once read.
    #[must_use]
    pub fn summary(&self, path: &Path) -> Option<&str> {
        self.summaries.get(path).map(String::as_str)
    }

    /// Reads the excerpts of the next batch from disk; unreadable files get an
    /// empty excerpt. Returns the paths read.
    pub fn load_summaries(&mut self, max_fetch: usize) -> Vec<PathBuf> {
        let batch = self.next_summary_batch(max_fetch);
        for path in &batch {
            let kind = self.files.get(path).map_or(EntryKind::Document, |e| e.kind);
            let text = read_excerpt(path, kind).unwrap_or_default();
            self.summaries.insert(path.clone(), text);
        }
        batch
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filter::{DisplayMode, FilterView};
    use crate::scan::ScanBudget;
    use crate::watch::ChangeProcessor;
    use pretty_assertions::assert_eq;
    use std::fs;

    fn list_for(root: &Path) -> FileList {
        let filter =
            EntryFilter::new(root, FilterView::List, DisplayMode::Supported, false, &[]).unwrap();
        let mut list = FileList::new(filter);
        let entries = list.scanner().scan_rest(|| false);
        list.extend(entries);
        list
    }

    fn names(list: &FileList) -> Vec<String> {
        list.sorted().iter().map(|e| e.name()).collect()
    }

    #[test]
    fn flat_sorted_and_summaries_batched() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("sub")).unwrap();
        for (i, rel) in ["n10.md", "n2.md", "sub/n1.md"].iter().enumerate() {
            fs::write(root.join(rel), format!("body {i}")).unwrap();
        }
        let mut list = list_for(root);
        assert_eq!(names(&list), ["n1.md", "n2.md", "n10.md"]);
        assert_eq!(list.next_summary_batch(2).len(), 2);
        assert_eq!(list.load_summaries(2).len(), 2);
        assert_eq!(list.summary(&root.join("sub/n1.md")), Some("body 2"));
        assert_eq!(
            list.next_summary_batch(DEFAULT_MAX_FETCH_COUNT_ON_FILE_LIST)
                .len(),
            1
        );
    }

    #[test]
    fn f05_folder_moves_update_the_flat_list() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("a")).unwrap();
        fs::write(root.join("a/x.md"), "x").unwrap();
        let mut list = list_for(root);
        fs::rename(root.join("a"), root.join(".a")).unwrap();
        fs::create_dir_all(root.join("b/c")).unwrap();
        fs::write(root.join("b/c/y.md"), "y").unwrap();
        fs::write(root.join("big.md"), vec![b'z'; 1024 * 1024 + 1]).unwrap();
        let mut p = ChangeProcessor::new();
        for change in p.process_on_disk(["a", ".a", "b", "big.md"].map(|r| root.join(r))) {
            if let Some(d) = list.apply_change(&change).rescan {
                list.rescan(&d);
            }
        }
        assert_eq!(names(&list), ["y.md"]);
        // Changes inside hidden folders are not listed.
        fs::write(root.join(".a/z.md"), "z").unwrap();
        for change in p.process_on_disk([root.join(".a/z.md")]) {
            list.apply_change(&change);
        }
        assert_eq!(names(&list), ["y.md"]);
    }

    // F04: scanning a large workspace reaches the budget.
    #[test]
    fn f04_first_batch_budget_then_background_continues() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for d in 0..7 {
            let sub = root.join(format!("d{d}"));
            fs::create_dir_all(&sub).unwrap();
            for f in 0..100 {
                fs::write(sub.join(format!("f{f}.md")), "").unwrap();
            }
        }
        let filter =
            EntryFilter::new(root, FilterView::List, DisplayMode::Supported, false, &[]).unwrap();
        let mut list = FileList::new(filter);
        let mut scanner = list.scanner();
        let first = scanner.next_batch(ScanBudget::FIRST_BATCH);
        let files = first
            .entries
            .iter()
            .filter(|e| !e.kind.is_directory())
            .count();
        assert_eq!(files, 600);
        assert!(!first.complete);
        list.extend(first.entries);
        assert_eq!(list.len(), 600);
        let mut batches = 0;
        while !scanner.is_complete() {
            list.extend(scanner.next_batch(ScanBudget::FIRST_BATCH).entries);
            batches += 1;
        }
        assert_eq!(batches, 1);
        assert_eq!(list.len(), 700);

        // The entry budget applies when most entries are not listed.
        let mut scanner = WorkspaceScanner::new(
            EntryFilter::new(
                root,
                FilterView::List,
                DisplayMode::Custom,
                false,
                &["*.txt".into()],
            )
            .unwrap(),
        );
        let first = scanner.next_batch(ScanBudget::FIRST_BATCH);
        assert_eq!(first.examined, 707);
        assert!(first.complete);
        let small = ScanBudget {
            max_files: 600,
            max_entries: 100,
        };
        let mut scanner = WorkspaceScanner::new(
            EntryFilter::new(
                root,
                FilterView::List,
                DisplayMode::Custom,
                false,
                &["*.txt".into()],
            )
            .unwrap(),
        );
        let first = scanner.next_batch(small);
        assert_eq!(first.examined, 100);
        assert!(!first.complete);
    }
}
