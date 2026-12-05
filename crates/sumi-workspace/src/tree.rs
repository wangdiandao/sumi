//! The sidebar file tree model (`docs/design/workspace.md#workspace-filtering`,
//! `docs/design/interface.md#file-tree-file-list`).
//!
//! [`FileTree`] holds the entries found by [`WorkspaceScanner`] for the tree
//! view, keeps the expansion state, sorts children with the current
//! [`SortOrder`] and flattens the visible part into [`TreeRow`]s. Watch
//! changes are applied by re-stat result, never by guessing from event kinds.

use crate::file_types::EntryKind;
use crate::filter::EntryFilter;
use crate::scan::{EntryMeta, PathState, ScannedEntry, WorkspaceScanner};
use crate::sort::{SortFields, SortOrder};
use crate::watch::WatchChange;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// One node of the tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeNode {
    /// Absolute path.
    pub path: PathBuf,
    /// Display name.
    pub name: String,
    /// Kind (folders expand; containers are single documents).
    pub kind: EntryKind,
    /// Metadata.
    pub meta: EntryMeta,
    children: Vec<PathBuf>,
}

impl TreeNode {
    fn new(path: PathBuf, kind: EntryKind, meta: EntryMeta) -> Self {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        Self {
            path,
            name,
            kind,
            meta,
            children: Vec::new(),
        }
    }

    /// Sort fields of this node.
    #[must_use]
    pub fn sort_fields(&self) -> SortFields<'_> {
        SortFields {
            name: &self.name,
            is_dir: self.kind.is_directory(),
            modified: self.meta.modified,
            created: self.meta.created,
        }
    }

    /// Whether the folder has known children.
    #[must_use]
    pub fn has_children(&self) -> bool {
        !self.children.is_empty()
    }
}

/// A visible row of the flattened tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeRow {
    /// Absolute path.
    pub path: PathBuf,
    /// Display name.
    pub name: String,
    /// Kind.
    pub kind: EntryKind,
    /// Indentation level (children of the root are 0).
    pub level: usize,
    /// Whether a folder row is expanded.
    pub expanded: bool,
    /// Whether a folder row has children to disclose.
    pub has_children: bool,
}

/// What applying a change did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ApplyOutcome {
    /// Whether the model changed.
    pub changed: bool,
    /// A folder that appeared and must be scanned (see `rescan`).
    pub rescan: Option<PathBuf>,
    /// The workspace root itself is gone.
    pub root_removed: bool,
}

/// The file tree of one workspace.
#[derive(Debug, Clone)]
pub struct FileTree {
    filter: EntryFilter,
    nodes: HashMap<PathBuf, TreeNode>,
    expanded: HashSet<PathBuf>,
    sort: SortOrder,
}

impl FileTree {
    /// An empty tree for the workspace at `filter.root()`.
    #[must_use]
    pub fn new(filter: EntryFilter) -> Self {
        let mut nodes = HashMap::new();
        let root = filter.root().to_path_buf();
        nodes.insert(
            root.clone(),
            TreeNode::new(
                root,
                EntryKind::Directory,
                EntryMeta {
                    len: 0,
                    modified: None,
                    created: None,
                },
            ),
        );
        Self {
            filter,
            nodes,
            expanded: HashSet::new(),
            sort: SortOrder::default(),
        }
    }

    /// The scanner that fills this tree.
    #[must_use]
    pub fn scanner(&self) -> WorkspaceScanner {
        WorkspaceScanner::new(self.filter.clone())
    }

    /// Workspace root.
    #[must_use]
    pub fn root(&self) -> &Path {
        self.filter.root()
    }

    /// Filter in use.
    #[must_use]
    pub const fn filter(&self) -> &EntryFilter {
        &self.filter
    }

    /// Number of entries (excluding the root).
    #[must_use]
    pub fn len(&self) -> usize {
        self.nodes.len() - 1
    }

    /// Whether no entry is known.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The node at `path`.
    #[must_use]
    pub fn node(&self, path: &Path) -> Option<&TreeNode> {
        self.nodes.get(path)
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

    /// Adds or updates a scanned entry. Entries whose parent folder is not in
    /// the tree are ignored (they are not reachable in the tree view).
    pub fn insert(&mut self, entry: ScannedEntry) -> bool {
        let Some(parent) = entry.path.parent().map(Path::to_path_buf) else {
            return false;
        };
        if !self
            .nodes
            .get(&parent)
            .is_some_and(|p| p.kind.is_directory())
        {
            return false;
        }
        if let Some(existing) = self.nodes.get(&entry.path) {
            if existing.kind == entry.kind && existing.meta == entry.meta {
                return false;
            }
            if existing.kind.is_directory() && !entry.kind.is_directory() {
                self.remove_descendants(&entry.path);
            }
            if let Some(node) = self.nodes.get_mut(&entry.path) {
                node.kind = entry.kind;
                node.meta = entry.meta;
            }
            return true;
        }
        if let Some(p) = self.nodes.get_mut(&parent) {
            p.children.push(entry.path.clone());
        }
        let node = TreeNode::new(entry.path.clone(), entry.kind, entry.meta);
        self.nodes.insert(entry.path, node);
        true
    }

    /// Adds scanned entries in order (parents before children, as scanned).
    pub fn extend(&mut self, entries: impl IntoIterator<Item = ScannedEntry>) -> bool {
        let mut changed = false;
        for entry in entries {
            changed |= self.insert(entry);
        }
        changed
    }

    /// Removes `path` and everything below it.
    pub fn remove(&mut self, path: &Path) -> bool {
        if path == self.root() || !self.nodes.contains_key(path) {
            return false;
        }
        self.remove_descendants(path);
        self.nodes.remove(path);
        self.expanded.remove(path);
        if let Some(parent) = path.parent().and_then(|p| self.nodes.get_mut(p)) {
            parent.children.retain(|c| c != path);
        }
        true
    }

    fn remove_descendants(&mut self, path: &Path) {
        let mut stack: Vec<PathBuf> = self
            .nodes
            .get_mut(path)
            .map(|n| std::mem::take(&mut n.children))
            .unwrap_or_default();
        while let Some(child) = stack.pop() {
            if let Some(node) = self.nodes.remove(&child) {
                stack.extend(node.children);
            }
            self.expanded.remove(&child);
        }
    }

    /// Scans the subtree under `dir` completely and adds it.
    pub fn rescan(&mut self, dir: &Path) -> bool {
        let entries = WorkspaceScanner::starting_at(self.filter.clone(), dir).scan_rest(|| false);
        self.extend(entries)
    }

    /// Applies a re-stat'ed watch change. A folder that newly appears is
    /// reported in [`ApplyOutcome::rescan`] so the caller can scan it within
    /// its budget (or call [`rescan`](Self::rescan)).
    pub fn apply_change(&mut self, change: &WatchChange) -> ApplyOutcome {
        let path = &change.path;
        if path == self.root() {
            if change.state == PathState::Missing {
                let children: Vec<PathBuf> = self
                    .nodes
                    .get(path)
                    .map(|n| n.children.clone())
                    .unwrap_or_default();
                for child in children {
                    self.remove(&child);
                }
                return ApplyOutcome {
                    changed: true,
                    rescan: None,
                    root_removed: true,
                };
            }
            return ApplyOutcome::default();
        }
        if !path.starts_with(self.root()) {
            return ApplyOutcome::default();
        }
        let admitted = match change.state {
            PathState::Missing => None,
            PathState::Exists {
                is_dir,
                is_symlink,
                meta,
            } => self
                .filter
                .admit(path, is_dir)
                .map(|kind| (kind, is_symlink, meta)),
        };
        let Some((kind, is_symlink, meta)) = admitted else {
            return ApplyOutcome {
                changed: self.remove(path),
                ..ApplyOutcome::default()
            };
        };
        let was_dir = self.nodes.get(path).is_some_and(|n| n.kind.is_directory());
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

    /// Children of `dir` under the current sort order.
    #[must_use]
    pub fn children(&self, dir: &Path) -> Vec<&TreeNode> {
        let mut out: Vec<&TreeNode> = self
            .nodes
            .get(dir)
            .map(|n| {
                n.children
                    .iter()
                    .filter_map(|c| self.nodes.get(c))
                    .collect()
            })
            .unwrap_or_default();
        out.sort_by(|a, b| self.sort.compare(&a.sort_fields(), &b.sort_fields()));
        out
    }

    /// Whether `dir` is expanded.
    #[must_use]
    pub fn is_expanded(&self, dir: &Path) -> bool {
        self.expanded.contains(dir)
    }

    /// Expands or collapses a folder; other entries are ignored.
    pub fn set_expanded(&mut self, dir: &Path, expanded: bool) -> bool {
        if !self.nodes.get(dir).is_some_and(|n| n.kind.is_directory()) || dir == self.root() {
            return false;
        }
        if expanded {
            self.expanded.insert(dir.to_path_buf())
        } else {
            self.expanded.remove(dir)
        }
    }

    /// Toggles a folder.
    pub fn toggle(&mut self, dir: &Path) -> bool {
        let next = !self.is_expanded(dir);
        self.set_expanded(dir, next)
    }

    /// Expands every folder and the ancestors of `path` (Reveal in Sidebar).
    pub fn reveal(&mut self, path: &Path) {
        let mut current = path.parent();
        while let Some(dir) = current {
            if dir == self.root() || !dir.starts_with(self.root()) {
                break;
            }
            self.set_expanded(dir, true);
            current = dir.parent();
        }
    }

    /// Expand All.
    pub fn expand_all(&mut self) {
        let root = self.root().to_path_buf();
        self.expanded = self
            .nodes
            .values()
            .filter(|n| n.kind.is_directory() && n.path != root)
            .map(|n| n.path.clone())
            .collect();
    }

    /// Collapse All.
    pub fn collapse_all(&mut self) {
        self.expanded.clear();
    }

    /// The visible rows: root children, recursing into expanded folders.
    #[must_use]
    pub fn visible_rows(&self) -> Vec<TreeRow> {
        let mut rows = Vec::new();
        self.push_rows(self.root(), 0, &mut rows);
        rows
    }

    fn push_rows(&self, dir: &Path, level: usize, rows: &mut Vec<TreeRow>) {
        for node in self.children(dir) {
            let expanded = self.expanded.contains(&node.path);
            rows.push(TreeRow {
                path: node.path.clone(),
                name: node.name.clone(),
                kind: node.kind,
                level,
                expanded,
                has_children: node.has_children(),
            });
            if expanded {
                self.push_rows(&node.path, level + 1, rows);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filter::{DisplayMode, FilterView};
    use crate::scan::stat_path;
    use crate::watch::ChangeProcessor;
    use pretty_assertions::assert_eq;
    use std::fs;

    fn touch(root: &Path, rel: &str) {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, "x").unwrap();
    }

    fn names(tree: &FileTree) -> Vec<String> {
        tree.visible_rows()
            .iter()
            .map(|r| format!("{}{}", "  ".repeat(r.level), r.name))
            .collect()
    }

    fn tree_for(root: &Path) -> FileTree {
        let filter =
            EntryFilter::new(root, FilterView::Tree, DisplayMode::Supported, false, &[]).unwrap();
        let mut tree = FileTree::new(filter);
        let entries = tree.scanner().scan_rest(|| false);
        tree.extend(entries);
        tree
    }

    #[test]
    fn rows_follow_expansion_and_sort() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for rel in ["b10.md", "b2.md", "z/inner.md", "a/x.md"] {
            touch(root, rel);
        }
        let mut tree = tree_for(root);
        assert_eq!(names(&tree), ["a", "z", "b2.md", "b10.md"]);
        tree.toggle(&root.join("z"));
        assert_eq!(names(&tree), ["a", "z", "  inner.md", "b2.md", "b10.md"]);
        tree.expand_all();
        assert_eq!(names(&tree).len(), 6);
        tree.collapse_all();
        tree.reveal(&root.join("a/x.md"));
        assert_eq!(names(&tree), ["a", "  x.md", "z", "b2.md", "b10.md"]);
        tree.set_sort_order(SortOrder {
            folders_first: false,
            ..SortOrder::default()
        });
        assert_eq!(names(&tree), ["a", "  x.md", "b2.md", "b10.md", "z"]);
    }

    // F05: watcher rename/create/delete — re-stat, never guess.
    #[test]
    fn f05_rename_create_delete_are_applied_by_restat() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        touch(root, "a.md");
        touch(root, "folder/inner.md");
        let mut tree = tree_for(root);
        let mut processor = ChangeProcessor::new();

        // Rename a.md -> b.md, then a new a.md appears before the events are
        // processed: both paths exist, nothing is lost.
        fs::rename(root.join("a.md"), root.join("b.md")).unwrap();
        touch(root, "a.md");
        // Create and immediately delete: the event says "create", the disk
        // says missing.
        touch(root, "ghost.md");
        fs::remove_file(root.join("ghost.md")).unwrap();
        // A folder moved in with content: reported as a single path.
        fs::create_dir_all(root.join("incoming/deep")).unwrap();
        touch(root, "incoming/deep/n.md");
        // A folder renamed: old path gone, new one appears with its content.
        fs::rename(root.join("folder"), root.join("renamed")).unwrap();
        // Renamed to a hidden name: removed from view.
        touch(root, "c.md");
        let mut tree2 = tree_for(root);
        fs::rename(root.join("c.md"), root.join(".c.md")).unwrap();

        let raw = [
            "a.md", "b.md", "ghost.md", "incoming", "folder", "renamed", "c.md", ".c.md",
        ]
        .map(|r| root.join(r));
        let changes = processor.process(raw.clone(), stat_path);
        assert!(changes.windows(2).all(|w| w[0].seq < w[1].seq));
        for change in &changes {
            let outcome = tree.apply_change(change);
            if let Some(dir) = outcome.rescan {
                tree.rescan(&dir);
            }
            let outcome = tree2.apply_change(change);
            if let Some(dir) = outcome.rescan {
                tree2.rescan(&dir);
            }
        }
        tree.expand_all();
        assert_eq!(
            names(&tree),
            [
                "incoming",
                "  deep",
                "    n.md",
                "renamed",
                "  inner.md",
                "a.md",
                "b.md"
            ]
        );
        // The final state equals a fresh scan.
        tree2.expand_all();
        let mut fresh = tree_for(root);
        fresh.expand_all();
        assert_eq!(names(&tree2), names(&fresh));
    }

    #[test]
    fn file_turned_into_folder_and_root_removed() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("ws");
        touch(&root, "x");
        let mut tree = tree_for(&root);
        fs::remove_file(root.join("x")).unwrap();
        touch(&root, "x/y.md");
        let mut p = ChangeProcessor::new();
        for change in p.process_on_disk([root.join("x")]) {
            if let Some(d) = tree.apply_change(&change).rescan {
                tree.rescan(&d);
            }
        }
        tree.expand_all();
        assert_eq!(names(&tree), ["x", "  y.md"]);
        fs::remove_dir_all(&root).unwrap();
        let out = p
            .process_on_disk([root.clone()])
            .iter()
            .map(|c| tree.apply_change(c))
            .collect::<Vec<_>>();
        assert!(out[0].root_removed);
        assert!(tree.is_empty());
    }
}
