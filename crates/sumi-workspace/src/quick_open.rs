//! Quick Open index and matching (`docs/design/workspace.md#quick-open`).
//!
//! - With an empty query the recent files are listed, most recent first.
//! - The query matches file names only, case-insensitively. It is split on
//!   whitespace and `*`; the words must appear in the file name in the query
//!   order, with any text between them.
//! - At most [`MAX_QUICK_OPEN_RESULTS`] items are returned.
//!
//! The specification does not define a ranking among matches; this module
//! orders them deterministically: recent files first (most recent first), then
//! the other files by the position of the first word in the name, the name
//! length and finally the relative path.

use crate::path_identity::{PathCase, normalize_path, path_key};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Maximum number of Quick Open results.
pub const MAX_QUICK_OPEN_RESULTS: usize = 100;

/// One Quick Open row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuickOpenItem {
    /// Absolute, normalized path to open.
    pub path: PathBuf,
    /// File name shown on the row.
    pub name: String,
    /// Path relative to the workspace root, or the absolute path when the file
    /// lies outside the workspace.
    pub relative: PathBuf,
    /// The file comes from the recent-files list.
    pub recent: bool,
}

#[derive(Debug, Clone)]
struct Entry {
    path: PathBuf,
    name: String,
    name_lower: String,
    key: String,
}

/// File-name index of one workspace root.
///
/// The file list itself comes from the workspace scanner; this type only
/// stores names and answers queries.
#[derive(Debug, Clone)]
pub struct QuickOpenIndex {
    root: Option<PathBuf>,
    case: PathCase,
    entries: Vec<Entry>,
}

impl QuickOpenIndex {
    /// An index over `files` under `root` (no workspace: `None`), using the
    /// platform's path case rule.
    ///
    /// Relative paths are resolved against `root`; paths that cannot be made
    /// absolute and duplicates are ignored.
    pub fn new<I, P>(root: Option<&Path>, files: I) -> Self
    where
        I: IntoIterator<Item = P>,
        P: AsRef<Path>,
    {
        Self::with_case(root, files, PathCase::native())
    }

    /// Like [`QuickOpenIndex::new`] with an explicit path case rule.
    pub fn with_case<I, P>(root: Option<&Path>, files: I, case: PathCase) -> Self
    where
        I: IntoIterator<Item = P>,
        P: AsRef<Path>,
    {
        let root = root.and_then(normalize_path);
        let mut index = Self {
            root,
            case,
            entries: Vec::new(),
        };
        let mut seen = HashSet::new();
        for file in files {
            if let Some(entry) = index.entry(file.as_ref())
                && seen.insert(entry.key.clone())
            {
                index.entries.push(entry);
            }
        }
        index
    }

    /// Number of indexed files.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether no file is indexed.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn entry(&self, path: &Path) -> Option<Entry> {
        let absolute = if path.is_absolute() {
            normalize_path(path)?
        } else {
            normalize_path(&self.root.as_ref()?.join(path))?
        };
        let name = absolute.file_name()?.to_string_lossy().into_owned();
        Some(Entry {
            key: path_key(&absolute, self.case),
            name_lower: name.to_lowercase(),
            name,
            path: absolute,
        })
    }

    fn relative(&self, path: &Path) -> PathBuf {
        let Some(root) = &self.root else {
            return path.to_path_buf();
        };
        let root_key = path_key(root, self.case);
        let key = path_key(path, self.case);
        let inside = key.len() > root_key.len()
            && key.starts_with(&root_key)
            && (root_key.ends_with(std::path::is_separator)
                || key[root_key.len()..].starts_with(std::path::is_separator));
        if inside {
            path.components().skip(root.components().count()).collect()
        } else {
            path.to_path_buf()
        }
    }

    fn item(&self, entry: &Entry, recent: bool) -> QuickOpenItem {
        QuickOpenItem {
            relative: self.relative(&entry.path),
            path: entry.path.clone(),
            name: entry.name.clone(),
            recent,
        }
    }

    /// Answers `query`. `recent` is the recent-files list, most recent first
    /// (see [`crate::RecentItems::files`]); it is listed for an empty query and
    /// ranked first among matches.
    pub fn query<'a>(
        &self,
        query: &str,
        recent: impl IntoIterator<Item = &'a Path>,
    ) -> Vec<QuickOpenItem> {
        let words = query_words(query);
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for path in recent {
            if out.len() >= MAX_QUICK_OPEN_RESULTS {
                return out;
            }
            let Some(entry) = self.entry(path) else {
                continue;
            };
            if (words.is_empty() || match_words(&entry.name_lower, &words).is_some())
                && seen.insert(entry.key.clone())
            {
                out.push(self.item(&entry, true));
            }
        }
        if words.is_empty() {
            return out;
        }
        let mut hits: Vec<(usize, usize, PathBuf, &Entry)> = self
            .entries
            .iter()
            .filter(|e| !seen.contains(&e.key))
            .filter_map(|e| {
                let first = match_words(&e.name_lower, &words)?;
                Some((first, e.name.chars().count(), self.relative(&e.path), e))
            })
            .collect();
        hits.sort_by(|a, b| (a.0, a.1, &a.2).cmp(&(b.0, b.1, &b.2)));
        let room = MAX_QUICK_OPEN_RESULTS - out.len();
        out.extend(
            hits.into_iter()
                .take(room)
                .map(|(_, _, relative, e)| QuickOpenItem {
                    path: e.path.clone(),
                    name: e.name.clone(),
                    relative,
                    recent: false,
                }),
        );
        out
    }
}

/// Splits a query into lowercase words on whitespace and `*`.
fn query_words(query: &str) -> Vec<String> {
    query
        .split(|c: char| c.is_whitespace() || c == '*')
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// Matches `words` in order inside `name_lower`; returns the byte position of
/// the first word.
fn match_words(name_lower: &str, words: &[String]) -> Option<usize> {
    let mut pos = 0;
    let mut first = None;
    for word in words {
        let at = pos + name_lower[pos..].find(word.as_str())?;
        first.get_or_insert(at);
        pos = at + word.len();
    }
    first
}

/// Whether a file name matches a Quick Open query (an empty query matches
/// everything).
#[must_use]
pub fn quick_open_matches(name: &str, query: &str) -> bool {
    let words = query_words(query);
    words.is_empty() || match_words(&name.to_lowercase(), &words).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    fn root() -> PathBuf {
        if cfg!(windows) {
            PathBuf::from(r"C:\ws")
        } else {
            PathBuf::from("/ws")
        }
    }

    fn index(files: &[&str]) -> QuickOpenIndex {
        QuickOpenIndex::with_case(Some(&root()), files.iter().copied(), PathCase::Insensitive)
    }

    fn names(items: &[QuickOpenItem]) -> Vec<&str> {
        items.iter().map(|i| i.name.as_str()).collect()
    }

    #[test]
    fn words_match_in_order_case_insensitively() {
        assert!(quick_open_matches("Project-Notes.md", "proj notes"));
        assert!(quick_open_matches("Project-Notes.md", "PROJ*NOTES"));
        assert!(quick_open_matches("Project-Notes.md", "  pro   md "));
        assert!(!quick_open_matches("Project-Notes.md", "notes proj"));
        assert!(!quick_open_matches("Project-Notes.md", "projx"));
        assert!(quick_open_matches("Ünïcode.md", "üNÏ"));
        assert!(quick_open_matches("笔记-周报.md", "笔记 周报"));
        assert!(!quick_open_matches("aa.md", "aa aa"));
        assert!(quick_open_matches("aaaa.md", "aa aa"));
    }

    #[test]
    fn query_matches_only_file_names() {
        let idx = index(&["notes/a.md", "b.md"]);
        assert_eq!(names(&idx.query("notes", [])), Vec::<&str>::new());
        let hits = idx.query("a", []);
        assert_eq!(names(&hits), vec!["a.md"]);
        assert_eq!(hits[0].relative, PathBuf::from("notes").join("a.md"));
        assert_eq!(hits[0].path, root().join("notes").join("a.md"));
    }

    #[test]
    fn empty_query_lists_recent_files_only() {
        let idx = index(&["a.md", "b.md", "c.md"]);
        let recent = [root().join("c.md"), root().join("a.md")];
        let hits = idx.query("  * ", recent.iter().map(PathBuf::as_path));
        assert_eq!(names(&hits), vec!["c.md", "a.md"]);
        assert!(hits.iter().all(|h| h.recent));
        assert!(idx.query("", []).is_empty());
    }

    #[test]
    fn recent_matches_rank_first_without_duplicates() {
        let idx = index(&["readme.md", "draft-readme.md", "zz-readme.md"]);
        let outside = if cfg!(windows) {
            PathBuf::from(r"D:\other\old-readme.md")
        } else {
            PathBuf::from("/other/old-readme.md")
        };
        let recent = [
            root().join("ZZ-README.md"),
            outside.clone(),
            root().join("x.md"),
        ];
        let hits = idx.query("readme", recent.iter().map(PathBuf::as_path));
        assert_eq!(
            names(&hits),
            vec![
                "ZZ-README.md",
                "old-readme.md",
                "readme.md",
                "draft-readme.md"
            ]
        );
        assert_eq!(hits[1].relative, outside);
        assert!(hits[1].recent && !hits[2].recent);
    }

    #[test]
    fn results_are_capped_at_one_hundred() {
        let files: Vec<String> = (0..250).map(|i| format!("note-{i:03}.md")).collect();
        let idx = QuickOpenIndex::with_case(Some(&root()), &files, PathCase::Insensitive);
        assert_eq!(idx.len(), 250);
        let hits = idx.query("note", []);
        assert_eq!(hits.len(), MAX_QUICK_OPEN_RESULTS);
        assert_eq!(hits[0].name, "note-000.md");
    }

    #[test]
    fn duplicate_and_unresolvable_paths_are_ignored() {
        let idx = QuickOpenIndex::with_case(
            None,
            [
                root().join("a.md"),
                root().join("A.MD"),
                PathBuf::from("rel.md"),
            ],
            PathCase::Insensitive,
        );
        assert_eq!(idx.len(), 1);
    }
}
