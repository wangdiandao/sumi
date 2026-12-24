//! Files closed in this session, for "Reopen Closed File"
//! (`docs/design/workspace.md#sorting-recent-records`).

use std::path::{Path, PathBuf};

/// Closed files, most recently closed last.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClosedFiles(Vec<PathBuf>);

impl ClosedFiles {
    /// Remembers a closed file as the next one to reopen.
    pub fn push(&mut self, path: &Path) {
        self.0.retain(|p| p != path);
        self.0.push(path.to_path_buf());
    }

    /// Takes the most recently closed file that can be reopened. With none
    /// left (such as right after a launch), the most recent of `recent`
    /// applies. `skip` rejects files that are open again or gone.
    pub fn reopen<'a>(
        &mut self,
        recent: impl IntoIterator<Item = &'a Path>,
        skip: impl Fn(&Path) -> bool,
    ) -> Option<PathBuf> {
        while let Some(path) = self.0.pop() {
            if !skip(&path) {
                return Some(path);
            }
        }
        recent
            .into_iter()
            .find(|p| !skip(p))
            .map(Path::to_path_buf)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reopens_in_reverse_order_then_recent() {
        let mut closed = ClosedFiles::default();
        for p in ["a.md", "b.md", "gone.md", "a.md"] {
            closed.push(Path::new(p));
        }
        let recent = [Path::new("a.md"), Path::new("old.md")];
        let mut next = |open: &[&str]| {
            closed.reopen(recent, |p| {
                p == Path::new("gone.md") || open.iter().any(|o| p == Path::new(o))
            })
        };
        assert_eq!(next(&[]), Some("a.md".into()));
        assert_eq!(next(&["a.md"]), Some("b.md".into()));
        assert_eq!(next(&["a.md", "b.md"]), Some("old.md".into()));
        assert_eq!(next(&["a.md", "old.md"]), None);
    }
}
