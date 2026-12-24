//! The window's workspace folder: scanning, watching and the file tree
//! model behind the sidebar and Quick Open
//! (`docs/design/workspace.md#file-library-workspace-file-system-operations`).
//!
//! All rules live in `sumi-workspace`; this slice runs the scanner and the
//! watcher on the background executor and keeps the tree current.

use crate::shell::state::AppState;
use gpui_kit::*;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;
use sumi_workspace::{
    ChangeProcessor, DEFAULT_MAX_FETCH_COUNT_ON_FILE_LIST, EntryFilter, EntryKind, FileList,
    FileOpError, FileOperation, FileOps, FileTree, FilterView, ScanBudget, TreeRow,
    WorkspaceWatcher,
};

/// The workspace changed (rows, root).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkspaceChanged;

/// One row of the file list (articles view).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListItem {
    /// File.
    pub path: PathBuf,
    /// File name.
    pub name: String,
    /// Content excerpt, once read.
    pub excerpt: Option<String>,
    /// Modification time.
    pub modified: Option<std::time::SystemTime>,
}

/// One window's workspace.
pub struct Workspace {
    tree: Option<FileTree>,
    rows: Rc<Vec<TreeRow>>,
    /// The flat file list of the articles view.
    list: Option<FileList>,
    items: Rc<Vec<ListItem>>,
    excerpts: Option<Task<()>>,
    scan: Option<Task<()>>,
    watch: Option<Task<()>>,
    /// File operations with one-step undo, kept apart from text history
    /// (F15).
    ops: FileOps,
    /// Whether changes on disk are watched (off in headless tests, where a
    /// never-ending watcher would keep the executor busy).
    watching: bool,
}

impl EventEmitter<WorkspaceChanged> for Workspace {}

impl Workspace {
    /// No folder open.
    pub fn new() -> Self {
        Self {
            tree: None,
            rows: Rc::default(),
            list: None,
            items: Rc::default(),
            excerpts: None,
            scan: None,
            watch: None,
            ops: FileOps::new(),
            watching: !cfg!(test),
        }
    }

    /// The workspace folder.
    pub fn root(&self) -> Option<&Path> {
        self.tree.as_ref().map(FileTree::root)
    }

    /// Visible rows of the file tree.
    pub fn rows(&self) -> Rc<Vec<TreeRow>> {
        self.rows.clone()
    }

    /// Rows of the file list (articles view), in display order.
    pub fn items(&self) -> Rc<Vec<ListItem>> {
        self.items.clone()
    }

    /// Every document and container in the workspace (Quick Open).
    pub fn documents(&self) -> Vec<PathBuf> {
        let Some(tree) = &self.tree else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut stack = vec![tree.root().to_path_buf()];
        while let Some(dir) = stack.pop() {
            for node in tree.children(&dir) {
                match node.kind {
                    EntryKind::Directory => stack.push(node.path.clone()),
                    EntryKind::Document | EntryKind::Container(_) => out.push(node.path.clone()),
                    EntryKind::OtherFile => {}
                }
            }
        }
        out
    }

    /// Opens `root` as the workspace: a first budgeted scan, then the rest
    /// in the background, then watching.
    pub fn open(&mut self, root: PathBuf, cx: &mut Context<'_, Self>) {
        // Open documents are matched with the entries by path.
        let root = crate::shell::sync::canonical(&root);
        let prefs = &AppState::get(cx).prefs.file;
        let show_hidden = prefs.show_hidden_files;
        let filter = match EntryFilter::from_prefs(&root, FilterView::Tree, prefs) {
            Ok(f) => f,
            Err(_) => match EntryFilter::from_prefs(
                &root,
                FilterView::Tree,
                &sumi_config::prefs::FilePrefs::default(),
            ) {
                Ok(f) => f,
                Err(_) => return,
            },
        };
        let tree = FileTree::new(filter);
        let mut scanner = tree.scanner();
        self.tree = Some(tree);
        self.list = EntryFilter::from_prefs(&root, FilterView::List, prefs)
            .ok()
            .map(FileList::new);
        self.refresh_rows(cx);
        self.scan = Some(cx.spawn(async move |this, cx| {
            let mut budget = ScanBudget::FIRST_BATCH;
            loop {
                let (s, batch) = cx
                    .background_spawn(async move {
                        let batch = scanner.next_batch(budget);
                        (scanner, batch)
                    })
                    .await;
                scanner = s;
                let complete = batch.complete;
                let alive = this.update(cx, |this, cx| {
                    if let Some(list) = &mut this.list {
                        list.extend(batch.entries.iter().cloned());
                    }
                    if let Some(tree) = &mut this.tree {
                        tree.extend(batch.entries);
                    }
                    this.refresh_rows(cx);
                    if complete {
                        this.load_excerpts(cx);
                    }
                });
                if alive.is_err() || complete {
                    break;
                }
                // Later batches continue in the background with larger steps.
                budget = ScanBudget {
                    max_files: 2000,
                    max_entries: 10_000,
                };
            }
        }));
        if !self.watching {
            cx.emit(WorkspaceChanged);
            return;
        }
        self.watch = Some(cx.spawn(async move |this, cx| {
            let Ok(mut watcher) = cx
                .background_spawn(async move { WorkspaceWatcher::start(&root, show_hidden) })
                .await
            else {
                return;
            };
            let mut processor = ChangeProcessor::new();
            loop {
                let (w, p, changes, rescan) = cx
                    .background_spawn(async move {
                        let batch = watcher.recv(Duration::from_millis(500));
                        let changes = processor.process_on_disk(batch.paths);
                        (watcher, processor, changes, batch.rescan)
                    })
                    .await;
                watcher = w;
                processor = p;
                if changes.is_empty() && !rescan {
                    if this.update(cx, |_, _| ()).is_err() {
                        break;
                    }
                    continue;
                }
                let alive = this.update(cx, |this, cx| {
                    if let Some(tree) = &mut this.tree {
                        if rescan {
                            let root = tree.root().to_path_buf();
                            tree.rescan(&root);
                        }
                        for change in &changes {
                            let outcome = tree.apply_change(change);
                            if let Some(dir) = outcome.rescan {
                                tree.rescan(&dir);
                            }
                        }
                    }
                    if let Some(list) = &mut this.list {
                        if rescan {
                            let root = list.root().to_path_buf();
                            list.rescan(&root);
                        }
                        for change in &changes {
                            let outcome = list.apply_change(change);
                            if let Some(dir) = outcome.rescan {
                                list.rescan(&dir);
                            }
                        }
                    }
                    this.refresh_rows(cx);
                    this.load_excerpts(cx);
                });
                if alive.is_err() {
                    break;
                }
            }
        }));
        cx.emit(WorkspaceChanged);
    }

    /// Rescans the whole folder ("Refresh").
    pub fn refresh(&mut self, cx: &mut Context<'_, Self>) {
        if let Some(root) = self.root().map(Path::to_path_buf) {
            let expanded: Vec<PathBuf> = self
                .rows
                .iter()
                .filter(|r| r.expanded)
                .map(|r| r.path.clone())
                .collect();
            self.open(root, cx);
            if let Some(tree) = &mut self.tree {
                for dir in expanded {
                    tree.set_expanded(&dir, true);
                }
            }
        }
    }

    // ----- file operations (docs/design/workspace.md#create-rename-copy-move-delete)

    /// Rescans the folder holding `path` after an operation, so the tree
    /// shows it without waiting for the watcher.
    fn after_op(&mut self, path: &Path, cx: &mut Context<'_, Self>) {
        let dir = path.parent().unwrap_or(path).to_path_buf();
        if let Some(tree) = &mut self.tree
            && dir.starts_with(tree.root())
        {
            tree.rescan(&dir);
        }
        if let Some(list) = &mut self.list
            && dir.starts_with(list.root())
        {
            list.rescan(&dir);
        }
        self.refresh_rows(cx);
        self.load_excerpts(cx);
    }

    /// Reads the next excerpts in the background, at most
    /// `maxFetchCountOnFileList` per batch.
    fn load_excerpts(&mut self, cx: &mut Context<'_, Self>) {
        if self.excerpts.is_some() {
            return;
        }
        let Some(list) = &self.list else {
            return;
        };
        let batch: Vec<(PathBuf, EntryKind)> = list
            .next_summary_batch(DEFAULT_MAX_FETCH_COUNT_ON_FILE_LIST)
            .into_iter()
            .filter_map(|p| {
                let kind = list.sorted().into_iter().find(|e| e.path == p)?.kind;
                Some((p, kind))
            })
            .collect();
        if batch.is_empty() {
            return;
        }
        self.excerpts = Some(cx.spawn(async move |this, cx| {
            let read = cx
                .background_spawn(async move {
                    batch
                        .into_iter()
                        .map(|(p, kind)| {
                            let text = sumi_workspace::read_excerpt(&p, kind).unwrap_or_default();
                            (p, text)
                        })
                        .collect::<Vec<_>>()
                })
                .await;
            this.update(cx, |this, cx| {
                if let Some(list) = &mut this.list {
                    for (p, text) in read {
                        list.set_summary(&p, text);
                    }
                }
                this.excerpts = None;
                this.refresh_rows(cx);
            })
            .ok();
        }));
    }

    /// New File ("Untitled.md", numbered on clashes) in `dir`.
    pub fn new_file(
        &mut self,
        dir: &Path,
        cx: &mut Context<'_, Self>,
    ) -> Result<PathBuf, FileOpError> {
        let ext =
            sumi_workspace::normalize_extension(&AppState::get(cx).prefs.file.default_extension);
        let untitled = rust_i18n::t!("app.untitled").to_string();
        let path = self.ops.create_untitled_file(dir, &untitled, &ext)?;
        if let Some(tree) = &mut self.tree {
            tree.set_expanded(dir, true);
        }
        self.after_op(&path, cx);
        Ok(path)
    }

    /// New Folder in `dir`.
    pub fn new_folder(
        &mut self,
        dir: &Path,
        cx: &mut Context<'_, Self>,
    ) -> Result<PathBuf, FileOpError> {
        let name = sumi_workspace::unique_name(dir, &rust_i18n::t!("file.untitled_folder"), "");
        let path = self.ops.create_folder(dir, &name)?;
        if let Some(tree) = &mut self.tree {
            tree.set_expanded(dir, true);
        }
        self.after_op(&path, cx);
        Ok(path)
    }

    /// Rename.
    pub fn rename(
        &mut self,
        path: &Path,
        name: &str,
        cx: &mut Context<'_, Self>,
    ) -> Result<PathBuf, FileOpError> {
        let to = self.ops.rename(path, name)?;
        if let Some(tree) = &mut self.tree {
            tree.remove(path);
        }
        if let Some(list) = &mut self.list {
            list.remove(path);
        }
        self.after_op(&to, cx);
        Ok(to)
    }

    /// Duplicate ("name copy.md").
    pub fn duplicate(
        &mut self,
        path: &Path,
        cx: &mut Context<'_, Self>,
    ) -> Result<PathBuf, FileOpError> {
        let to = self
            .ops
            .duplicate(path, &rust_i18n::t!("file.copy_label"))?;
        self.after_op(&to, cx);
        Ok(to)
    }

    /// Delete: moves to the system recycle bin.
    pub fn trash(&mut self, path: &Path, cx: &mut Context<'_, Self>) -> Result<(), FileOpError> {
        self.ops.move_to_trash(path)?;
        self.dropped(path, cx);
        Ok(())
    }

    /// Delete Permanently, after its own confirmation; cannot be undone.
    pub fn delete_permanently(
        &mut self,
        path: &Path,
        cx: &mut Context<'_, Self>,
    ) -> Result<(), FileOpError> {
        self.ops.delete_permanently(path)?;
        self.dropped(path, cx);
        Ok(())
    }

    /// Move To…: moves entries into `dir`; returns the `(from, to)` pairs.
    pub fn move_to(
        &mut self,
        sources: &[PathBuf],
        dir: &Path,
        cx: &mut Context<'_, Self>,
    ) -> Result<Vec<(PathBuf, PathBuf)>, FileOpError> {
        let moves = self.ops.move_to(sources, dir)?;
        for (from, to) in &moves {
            self.dropped(from, cx);
            self.after_op(to, cx);
        }
        Ok(moves)
    }

    /// `path` is gone from the disk.
    fn dropped(&mut self, path: &Path, cx: &mut Context<'_, Self>) {
        if let Some(tree) = &mut self.tree {
            tree.remove(path);
        }
        if let Some(list) = &mut self.list {
            list.remove(path);
        }
        self.refresh_rows(cx);
    }

    /// Whether "Undo Last File Operation" has something to undo.
    pub fn can_undo(&self) -> bool {
        self.ops.can_undo()
    }

    /// Undo Last File Operation; returns the operation that was undone.
    pub fn undo(&mut self, cx: &mut Context<'_, Self>) -> Result<FileOperation, FileOpError> {
        let undone = self.ops.undo()?;
        if let Some(root) = self.root().map(Path::to_path_buf)
            && let Some(tree) = &mut self.tree
        {
            // Undo can remove entries (a copy, a created file) or bring
            // them back (a rename): drop what is gone, then rescan.
            for row in self.rows.iter() {
                if !row.path.exists() {
                    tree.remove(&row.path);
                }
            }
            tree.rescan(&root);
            if let Some(list) = &mut self.list {
                for item in self.items.iter() {
                    if !item.path.exists() {
                        list.remove(&item.path);
                    }
                }
                list.rescan(&root);
            }
        }
        self.refresh_rows(cx);
        Ok(undone)
    }

    /// Expand All / Collapse All.
    pub fn set_all_expanded(&mut self, expanded: bool, cx: &mut Context<'_, Self>) {
        if let Some(tree) = &mut self.tree {
            if expanded {
                tree.expand_all();
            } else {
                tree.collapse_all();
            }
        }
        self.refresh_rows(cx);
    }

    /// Expands or collapses a folder row.
    pub fn toggle(&mut self, dir: &Path, cx: &mut Context<'_, Self>) {
        if let Some(tree) = &mut self.tree {
            tree.toggle(dir);
        }
        self.refresh_rows(cx);
    }

    /// Expands the folders above `path` so its row is visible.
    pub fn reveal(&mut self, path: &Path, cx: &mut Context<'_, Self>) {
        if let Some(tree) = &mut self.tree {
            tree.reveal(path);
        }
        self.refresh_rows(cx);
    }

    fn refresh_rows(&mut self, cx: &mut Context<'_, Self>) {
        self.rows = Rc::new(
            self.tree
                .as_ref()
                .map(FileTree::visible_rows)
                .unwrap_or_default(),
        );
        self.items = Rc::new(
            self.list
                .as_ref()
                .map(|list| {
                    list.sorted()
                        .into_iter()
                        .map(|e| ListItem {
                            path: e.path.clone(),
                            name: e.name(),
                            excerpt: list.summary(&e.path).map(str::to_owned),
                            modified: e.meta.modified,
                        })
                        .collect()
                })
                .unwrap_or_default(),
        );
        cx.emit(WorkspaceChanged);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::Workspace;
    use crate::shell::state::AppState;
    use crate::shell::sync::canonical;
    use gpui_kit::{AppContext as _, Entity, TestAppContext};

    fn state() -> AppState {
        AppState::new(
            sumi_config::Preferences::default(),
            None,
            sumi_theme::ThemeRegistry::builtin(),
            sumi_workspace::RecentItems::default(),
            sumi_config::Keymap::new(&std::collections::BTreeMap::new()),
            None,
        )
    }

    fn names(ws: &Entity<Workspace>, cx: &mut TestAppContext) -> Vec<(usize, String)> {
        cx.read(|cx| {
            ws.read(cx)
                .rows()
                .iter()
                .map(|r| (r.level, r.name.clone()))
                .collect()
        })
    }

    #[gpui_kit::test]
    fn folder_scan_fills_the_tree_and_folders_expand(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("sub")).unwrap();
        std::fs::create_dir_all(dir.path().join(".hidden")).unwrap();
        std::fs::write(dir.path().join("b.md"), "# B").unwrap();
        std::fs::write(dir.path().join("a.md"), "# A").unwrap();
        std::fs::write(dir.path().join("sub").join("c.md"), "# C").unwrap();
        std::fs::write(dir.path().join(".hidden").join("h.md"), "x").unwrap();
        cx.update(|cx| cx.set_global(state()));
        let ws = cx.new(|_| Workspace {
            watching: false,
            ..Workspace::new()
        });
        let root = canonical(dir.path());
        ws.update(cx, |w, cx| w.open(root, cx));
        cx.run_until_parked();
        // Folders first, natural order; dot entries are hidden.
        assert_eq!(
            names(&ws, cx),
            [
                (0, "sub".to_owned()),
                (0, "a.md".to_owned()),
                (0, "b.md".to_owned())
            ]
        );
        let sub = canonical(dir.path()).join("sub");
        ws.update(cx, |w, cx| w.toggle(&sub, cx));
        assert_eq!(names(&ws, cx)[1], (1, "c.md".to_owned()));
        let mut docs = cx.read(|cx| ws.read(cx).documents());
        docs.sort();
        assert_eq!(docs.len(), 3);
        assert!(
            docs.iter()
                .all(|p| !p.to_string_lossy().contains(".hidden"))
        );
    }

    #[gpui_kit::test]
    fn file_operations_update_the_tree_and_undo(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.md"), "# A").unwrap();
        cx.update(|cx| cx.set_global(state()));
        rust_i18n::set_locale("en-US");
        let ws = cx.new(|_| Workspace {
            watching: false,
            ..Workspace::new()
        });
        let root = canonical(dir.path());
        ws.update(cx, |w, cx| w.open(root.clone(), cx));
        cx.run_until_parked();

        let created = ws.update(cx, |w, cx| w.new_file(&root, cx)).unwrap();
        assert_eq!(created.file_name().unwrap(), "Untitled.md");
        let renamed = ws
            .update(cx, |w, cx| w.rename(&created, "notes.md", cx))
            .unwrap();
        assert!(renamed.exists() && !created.exists());
        let copy = ws.update(cx, |w, cx| w.duplicate(&renamed, cx)).unwrap();
        assert_eq!(copy.file_name().unwrap(), "notes copy.md");
        assert_eq!(
            names(&ws, cx),
            [
                (0, "a.md".to_owned()),
                (0, "notes copy.md".to_owned()),
                (0, "notes.md".to_owned())
            ]
        );
        // Undo Last File Operation removes the copy again.
        ws.update(cx, |w, cx| w.undo(cx)).unwrap();
        assert!(!copy.exists());
        assert_eq!(names(&ws, cx).len(), 2);
        // Invalid names are rejected without touching the disk.
        assert!(
            ws.update(cx, |w, cx| w.rename(&renamed, "a/b.md", cx))
                .is_err()
        );
    }

    #[gpui_kit::test]
    fn articles_list_is_flat_with_excerpts(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("sub")).unwrap();
        std::fs::write(
            dir.path().join("a.md"),
            "# A

First words.
",
        )
        .unwrap();
        std::fs::write(
            dir.path().join("sub").join("b.md"),
            "Second file.
",
        )
        .unwrap();
        cx.update(|cx| cx.set_global(state()));
        let ws = cx.new(|_| Workspace {
            watching: false,
            ..Workspace::new()
        });
        let root = canonical(dir.path());
        ws.update(cx, |w, cx| w.open(root, cx));
        cx.run_until_parked();
        let items = cx.read(|cx| ws.read(cx).items());
        let mut names: Vec<&str> = items.iter().map(|i| i.name.as_str()).collect();
        names.sort_unstable();
        assert_eq!(names, ["a.md", "b.md"], "folders are not listed");
        assert!(items.iter().all(|i| i.excerpt.is_some()), "excerpts loaded");
        let b = items.iter().find(|i| i.name == "b.md").unwrap();
        assert!(b.excerpt.as_deref().unwrap().contains("Second file"));
    }
}
