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
    ChangeProcessor, EntryFilter, EntryKind, FileTree, FilterView, ScanBudget, TreeRow,
    WorkspaceWatcher,
};

/// The workspace changed (rows, root).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkspaceChanged;

/// One window's workspace.
pub struct Workspace {
    tree: Option<FileTree>,
    rows: Rc<Vec<TreeRow>>,
    scan: Option<Task<()>>,
    watch: Option<Task<()>>,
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
            scan: None,
            watch: None,
            watching: true,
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
                    if let Some(tree) = &mut this.tree {
                        tree.extend(batch.entries);
                    }
                    this.refresh_rows(cx);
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
                    this.refresh_rows(cx);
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
        cx.emit(WorkspaceChanged);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::Workspace;
    use crate::shell::state::AppState;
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
        let root = dir.path().to_path_buf();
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
        let sub = dir.path().join("sub");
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
}
