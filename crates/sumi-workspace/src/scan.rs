//! Budgeted workspace scanning (`docs/design/workspace.md#file-list-scanning`).
//!
//! A [`WorkspaceScanner`] walks the workspace breadth first, one bounded batch
//! at a time. The first batch at startup uses [`ScanBudget::FIRST_BATCH`] (at
//! most 600 files or 4000 entries, whichever is reached first); the caller
//! keeps calling [`WorkspaceScanner::next_batch`] on a background task until
//! [`ScanBatch::complete`]. Children of a folder are visited in byte order of
//! their names so results are deterministic. Symbolic links are reported but a
//! linked folder is never descended, which rules out cycles. Folders the
//! filter hides (dot folders, `node_modules`, excluded rules) and containers
//! are not descended either.

use crate::file_types::{ContainerKind, EntryKind, FILE_LIST_MAX_BYTES};
use crate::filter::{EntryFilter, FilterView};
use std::collections::VecDeque;
use std::fs;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Metadata the sidebar needs about an entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntryMeta {
    /// Size in bytes (0 for folders).
    pub len: u64,
    /// Last modification time, when available.
    pub modified: Option<SystemTime>,
    /// Creation time, when the platform and file system record one.
    pub created: Option<SystemTime>,
}

impl EntryMeta {
    /// Extracts the fields from file-system metadata.
    #[must_use]
    pub fn from_metadata(meta: &fs::Metadata) -> Self {
        Self {
            len: if meta.is_dir() { 0 } else { meta.len() },
            modified: meta.modified().ok(),
            created: meta.created().ok(),
        }
    }
}

/// The current state of a path, re-read from disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathState {
    /// Nothing exists at the path (or it cannot be read).
    Missing,
    /// An entry exists.
    Exists {
        /// Whether it is a folder (following a symbolic link).
        is_dir: bool,
        /// Whether the path itself is a symbolic link.
        is_symlink: bool,
        /// Metadata of the target.
        meta: EntryMeta,
    },
}

/// Re-stats `path`: symbolic links are followed for the kind and metadata, a
/// dangling link counts as missing.
#[must_use]
pub fn stat_path(path: &Path) -> PathState {
    let Ok(link) = fs::symlink_metadata(path) else {
        return PathState::Missing;
    };
    let is_symlink = link.file_type().is_symlink();
    let target = if is_symlink {
        match fs::metadata(path) {
            Ok(meta) => meta,
            Err(_) => return PathState::Missing,
        }
    } else {
        link
    };
    PathState::Exists {
        is_dir: target.is_dir(),
        is_symlink,
        meta: EntryMeta::from_metadata(&target),
    }
}

/// One entry found by scanning. Folders are reported in both views (the file
/// list tracks them to notice new subtrees but does not display them).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScannedEntry {
    /// Absolute path.
    pub path: PathBuf,
    /// Kind under the filter's container setting.
    pub kind: EntryKind,
    /// Levels below the workspace root (direct children are 1).
    pub depth: usize,
    /// Metadata.
    pub meta: EntryMeta,
}

impl ScannedEntry {
    /// The display name (last path component).
    #[must_use]
    pub fn name(&self) -> String {
        self.path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    }
}

/// Limits of one scan batch; a batch stops as soon as either is reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScanBudget {
    /// Maximum number of files (documents, containers and other files) listed.
    pub max_files: usize,
    /// Maximum number of directory entries examined, shown or not.
    pub max_entries: usize,
}

impl ScanBudget {
    /// The first scan at startup: 600 files or 4000 entries.
    pub const FIRST_BATCH: Self = Self {
        max_files: 600,
        max_entries: 4000,
    };
}

/// Result of one batch.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScanBatch {
    /// Entries found in this batch, in visiting order.
    pub entries: Vec<ScannedEntry>,
    /// Folders that could not be read (permissions, removed meanwhile).
    pub unreadable: Vec<PathBuf>,
    /// Directory entries examined in this batch.
    pub examined: usize,
    /// Whether the whole workspace (or subtree) has now been scanned.
    pub complete: bool,
}

#[derive(Debug)]
struct OpenDir {
    depth: usize,
    children: std::vec::IntoIter<PathBuf>,
}

/// A resumable, breadth-first scan of a workspace or one of its subtrees.
#[derive(Debug)]
pub struct WorkspaceScanner {
    filter: EntryFilter,
    queue: VecDeque<(PathBuf, usize)>,
    current: Option<OpenDir>,
}

impl WorkspaceScanner {
    /// Scans the whole workspace at `filter.root()`.
    #[must_use]
    pub fn new(filter: EntryFilter) -> Self {
        let root = filter.root().to_path_buf();
        Self::starting_at(filter, &root)
    }

    /// Scans only the subtree under `dir` (which must be inside the workspace
    /// root), e.g. after a folder appeared. `dir` itself is not reported.
    #[must_use]
    pub fn starting_at(filter: EntryFilter, dir: &Path) -> Self {
        let depth = dir
            .strip_prefix(filter.root())
            .map_or(0, |rel| rel.components().count());
        let mut queue = VecDeque::new();
        queue.push_back((dir.to_path_buf(), depth));
        Self {
            filter,
            queue,
            current: None,
        }
    }

    /// The filter in use.
    #[must_use]
    pub const fn filter(&self) -> &EntryFilter {
        &self.filter
    }

    /// Whether nothing is left to scan.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.current.is_none() && self.queue.is_empty()
    }

    /// Scans until `budget` is reached or the walk is complete.
    pub fn next_batch(&mut self, budget: ScanBudget) -> ScanBatch {
        let mut batch = ScanBatch::default();
        let mut files = 0usize;
        while files < budget.max_files && batch.examined < budget.max_entries {
            let Some(open) = self.current.as_mut() else {
                let Some((dir, depth)) = self.queue.pop_front() else {
                    break;
                };
                match read_children(&dir) {
                    Ok(children) => {
                        self.current = Some(OpenDir {
                            depth: depth + 1,
                            children: children.into_iter(),
                        });
                    }
                    Err(()) => batch.unreadable.push(dir),
                }
                continue;
            };
            let depth = open.depth;
            let Some(path) = open.children.next() else {
                self.current = None;
                continue;
            };
            batch.examined += 1;
            let PathState::Exists {
                is_dir,
                is_symlink,
                meta,
            } = stat_path(&path)
            else {
                continue;
            };
            let Some(kind) = self.filter.admit(&path, is_dir) else {
                continue;
            };
            if kind == EntryKind::Directory && !is_symlink {
                self.queue.push_back((path.clone(), depth));
            }
            if !fits_view(self.filter.view(), kind, meta) {
                continue;
            }
            if !kind.is_directory() {
                files += 1;
            }
            batch.entries.push(ScannedEntry {
                path,
                kind,
                depth,
                meta,
            });
        }
        batch.complete = self.is_complete();
        batch
    }

    /// Scans everything that is left, ignoring budgets (tests, small
    /// subtrees). `cancelled` is polled between batches.
    pub fn scan_rest(&mut self, mut cancelled: impl FnMut() -> bool) -> Vec<ScannedEntry> {
        let mut out = Vec::new();
        while !self.is_complete() && !cancelled() {
            out.extend(self.next_batch(ScanBudget::FIRST_BATCH).entries);
        }
        out
    }
}

/// The file list leaves out files above about 1 MB.
pub(crate) const fn fits_view(view: FilterView, kind: EntryKind, meta: EntryMeta) -> bool {
    match (view, kind) {
        (FilterView::Tree, _)
        | (_, EntryKind::Directory | EntryKind::Container(ContainerKind::TextBundle)) => true,
        (FilterView::List, _) => meta.len <= FILE_LIST_MAX_BYTES,
    }
}

fn read_children(dir: &Path) -> Result<Vec<PathBuf>, ()> {
    let reader = fs::read_dir(dir).map_err(|_| ())?;
    let mut children: Vec<PathBuf> = reader.filter_map(|e| e.ok().map(|e| e.path())).collect();
    children.sort_by(|a, b| a.file_name().cmp(&b.file_name()));
    Ok(children)
}

/// Bytes read for a file-list excerpt.
pub const EXCERPT_BYTES: usize = 4096;

/// Reads the beginning of a document for the file list's content excerpt
/// (decoded with the usual encoding detection; the view clamps it to two
/// lines). A `.textbundle` reads its body member; a `.textpack` has no
/// excerpt without extraction and yields an empty string.
///
/// # Errors
/// Returns the I/O error when the file cannot be read.
pub fn read_excerpt(path: &Path, kind: EntryKind) -> std::io::Result<String> {
    let file = match kind {
        EntryKind::Container(ContainerKind::TextPack) | EntryKind::Directory => {
            return Ok(String::new());
        }
        EntryKind::Container(ContainerKind::TextBundle) => crate::bundle::find_body(path)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::NotFound, e.to_string()))?,
        EntryKind::Document | EntryKind::OtherFile => path.to_path_buf(),
    };
    let mut head = Vec::with_capacity(EXCERPT_BYTES);
    fs::File::open(file)?
        .take(EXCERPT_BYTES as u64)
        .read_to_end(&mut head)?;
    // Drop a UTF-8 character cut at the end so detection still sees UTF-8.
    if let Err(e) = std::str::from_utf8(&head)
        && e.error_len().is_none()
    {
        head.truncate(e.valid_up_to());
    }
    let decoded = sumi_text::decode_bytes(&head, None);
    Ok(decoded.text.trim_end_matches('\u{FFFD}').to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filter::DisplayMode;
    use pretty_assertions::assert_eq;

    fn touch(root: &Path, rel: &str) {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, "x").unwrap();
    }

    fn rels(root: &Path, entries: &[ScannedEntry]) -> Vec<String> {
        entries
            .iter()
            .map(|e| {
                e.path
                    .strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect()
    }

    #[test]
    fn breadth_first_filtered_and_containers_not_descended() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for rel in [
            "b.md",
            "a.md",
            "img.png",
            "sub/c.md",
            "sub/deep/d.md",
            ".hidden/e.md",
            "node_modules/f.md",
            "Doc.textbundle/text.md",
            "Doc.textbundle/assets/i.png",
        ] {
            touch(root, rel);
        }
        let filter =
            EntryFilter::new(root, FilterView::Tree, DisplayMode::Supported, false, &[]).unwrap();
        let mut scanner = WorkspaceScanner::new(filter);
        let all = scanner.scan_rest(|| false);
        assert_eq!(
            rels(root, &all),
            [
                "Doc.textbundle",
                "a.md",
                "b.md",
                "sub",
                "sub/c.md",
                "sub/deep",
                "sub/deep/d.md"
            ]
        );
        assert_eq!(all[0].kind, EntryKind::Container(ContainerKind::TextBundle));
        assert_eq!(all[5].depth, 2);
    }

    #[test]
    fn file_list_is_flat_and_skips_large_files() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        touch(root, "sub/small.md");
        fs::write(root.join("big.md"), vec![b'a'; 1024 * 1024 + 1]).unwrap();
        let filter =
            EntryFilter::new(root, FilterView::List, DisplayMode::Supported, false, &[]).unwrap();
        let all = WorkspaceScanner::new(filter).scan_rest(|| false);
        // Folders are reported so the list can track them; files above 1 MB are not.
        assert_eq!(rels(root, &all), ["sub", "sub/small.md"]);
    }

    #[test]
    fn excerpt_reads_the_head_of_the_body() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join("a.md"), "# 标题\n\nbody").unwrap();
        assert_eq!(
            read_excerpt(&root.join("a.md"), EntryKind::Document).unwrap(),
            "# 标题\n\nbody"
        );
        let long = "字".repeat(EXCERPT_BYTES);
        fs::write(root.join("long.md"), &long).unwrap();
        let head = read_excerpt(&root.join("long.md"), EntryKind::Document).unwrap();
        assert!(head.chars().all(|c| c == '字'));
        touch(root, "D.textbundle/text.md");
        assert_eq!(
            read_excerpt(
                &root.join("D.textbundle"),
                EntryKind::Container(ContainerKind::TextBundle)
            )
            .unwrap(),
            "x"
        );
    }
}
