//! Sidebar sorting (`docs/design/workspace.md#sorting-recent-records`).
//!
//! The folder menu offers "folders first" plus one of natural order, name,
//! modified date and created date, ascending or descending. Folders stay ahead
//! of files when grouped, whatever the direction. Ties fall back to natural
//! name order and then to the exact name, so the order is always total and
//! deterministic.

use std::cmp::Ordering;
use std::time::SystemTime;

/// The primary sort key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SortKey {
    /// Natural order: digit runs compare by value, letters ignore case.
    #[default]
    Natural,
    /// Name order: character by character, ignoring case.
    Name,
    /// Last modification time.
    Modified,
    /// Creation time (entries without one sort as oldest).
    Created,
}

/// A complete sort order for the file tree and the file list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SortOrder {
    /// Group folders before files ("folders first").
    pub folders_first: bool,
    /// Primary key.
    pub key: SortKey,
    /// Descending instead of ascending.
    pub descending: bool,
}

impl Default for SortOrder {
    fn default() -> Self {
        Self {
            folders_first: true,
            key: SortKey::Natural,
            descending: false,
        }
    }
}

/// The fields an entry is sorted by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SortFields<'a> {
    /// Display name.
    pub name: &'a str,
    /// Whether the entry is a folder (containers are documents, not folders).
    pub is_dir: bool,
    /// Last modification time.
    pub modified: Option<SystemTime>,
    /// Creation time.
    pub created: Option<SystemTime>,
}

impl SortOrder {
    /// Compares two entries under this order.
    #[must_use]
    pub fn compare(&self, a: &SortFields<'_>, b: &SortFields<'_>) -> Ordering {
        if self.folders_first && a.is_dir != b.is_dir {
            return if a.is_dir {
                Ordering::Less
            } else {
                Ordering::Greater
            };
        }
        let primary = match self.key {
            SortKey::Natural => natural_cmp(a.name, b.name),
            SortKey::Name => name_cmp(a.name, b.name),
            SortKey::Modified => a.modified.cmp(&b.modified),
            SortKey::Created => a.created.cmp(&b.created),
        };
        let primary = if self.descending {
            primary.reverse()
        } else {
            primary
        };
        primary
            .then_with(|| natural_cmp(a.name, b.name))
            .then_with(|| a.name.cmp(b.name))
    }
}

/// Case-insensitive character order, then exact order as a tie-breaker.
#[must_use]
pub fn name_cmp(a: &str, b: &str) -> Ordering {
    a.chars()
        .flat_map(char::to_lowercase)
        .cmp(b.chars().flat_map(char::to_lowercase))
        .then_with(|| a.cmp(b))
}

/// Natural order: runs of ASCII digits compare by numeric value (`file2` <
/// `file10`), other characters compare case-insensitively. Equal values with
/// different spellings fall back to fewer leading zeros, then exact order.
#[must_use]
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let mut x = a.char_indices().peekable();
    let mut y = b.char_indices().peekable();
    let mut zeros = Ordering::Equal;
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return zeros.then_with(|| a.cmp(b)),
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some((i, cx)), Some((j, cy))) => {
                if cx.is_ascii_digit() && cy.is_ascii_digit() {
                    let ra = digit_run(a, i);
                    let rb = digit_run(b, j);
                    for _ in 0..ra.chars().count() {
                        x.next();
                    }
                    for _ in 0..rb.chars().count() {
                        y.next();
                    }
                    let ta = ra.trim_start_matches('0');
                    let tb = rb.trim_start_matches('0');
                    let by_value = ta.len().cmp(&tb.len()).then_with(|| ta.cmp(tb));
                    if by_value != Ordering::Equal {
                        return by_value;
                    }
                    if zeros == Ordering::Equal {
                        zeros = ra.len().cmp(&rb.len());
                    }
                } else {
                    let lx = cx.to_lowercase();
                    let ly = cy.to_lowercase();
                    let ord = lx.cmp(ly);
                    if ord != Ordering::Equal {
                        return ord;
                    }
                    x.next();
                    y.next();
                }
            }
        }
    }
}

fn digit_run(s: &str, start: usize) -> &str {
    let rest = &s[start..];
    let end = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    &rest[..end]
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;
    use std::time::Duration;

    fn sorted(names: &[&str], cmp: fn(&str, &str) -> Ordering) -> Vec<String> {
        let mut v: Vec<&str> = names.to_vec();
        v.sort_by(|a, b| cmp(a, b));
        v.into_iter().map(str::to_owned).collect()
    }

    #[test]
    fn natural_order_compares_numbers_by_value() {
        assert_eq!(
            sorted(
                &["file10.md", "File2.md", "file1.md", "file01.md", "a.md"],
                natural_cmp
            ),
            ["a.md", "file1.md", "file01.md", "File2.md", "file10.md"]
        );
        assert_eq!(natural_cmp("x", "x"), Ordering::Equal);
        assert_eq!(natural_cmp("x", "x1"), Ordering::Less);
        assert_eq!(natural_cmp("第2章", "第10章"), Ordering::Less);
    }

    #[test]
    fn name_order_is_textual() {
        assert_eq!(
            sorted(&["file10.md", "File2.md", "file1.md", "b"], name_cmp),
            ["b", "file1.md", "file10.md", "File2.md"]
        );
    }

    fn fields(name: &str, is_dir: bool, secs: u64) -> SortFields<'_> {
        let t = SystemTime::UNIX_EPOCH + Duration::from_secs(secs);
        SortFields {
            name,
            is_dir,
            modified: Some(t),
            created: Some(SystemTime::UNIX_EPOCH + Duration::from_secs(100 - secs)),
        }
    }

    fn order(items: &[SortFields<'_>], order: SortOrder) -> Vec<String> {
        let mut v = items.to_vec();
        v.sort_by(|a, b| order.compare(a, b));
        v.iter().map(|f| f.name.to_owned()).collect()
    }

    #[test]
    fn keys_directions_and_folder_grouping() {
        let items = [
            fields("b.md", false, 3),
            fields("dir", true, 1),
            fields("a.md", false, 2),
        ];
        let default = SortOrder::default();
        assert_eq!(order(&items, default), ["dir", "a.md", "b.md"]);
        let desc = SortOrder {
            descending: true,
            ..default
        };
        // Folders stay first when descending.
        assert_eq!(order(&items, desc), ["dir", "b.md", "a.md"]);
        let mixed = SortOrder {
            folders_first: false,
            ..default
        };
        assert_eq!(order(&items, mixed), ["a.md", "b.md", "dir"]);
        let modified = SortOrder {
            folders_first: false,
            key: SortKey::Modified,
            descending: true,
        };
        assert_eq!(order(&items, modified), ["b.md", "a.md", "dir"]);
        let created = SortOrder {
            folders_first: false,
            key: SortKey::Created,
            descending: false,
        };
        assert_eq!(order(&items, created), ["b.md", "a.md", "dir"]);
    }
}
