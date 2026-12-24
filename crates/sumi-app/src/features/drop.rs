//! What dropping files and folders into a window does ("When dragging in
//! files/folders", `docs/design/settings.md#settings-each-group-interface-order`).
//! Images and files of other types are not covered by these preferences and
//! are left alone.

use std::path::{Path, PathBuf};
use sumi_config::prefs::{DropAction, FilePrefs};
use sumi_export::pandoc::ImportFormat;

/// One dropped entry's action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DropStep {
    /// Open the folder as a workspace.
    OpenFolder(PathBuf),
    /// Open the document.
    OpenFile(PathBuf),
    /// Import through Pandoc.
    Import(PathBuf),
    /// Insert a link at the insertion point.
    InsertLink(PathBuf),
}

/// Applies the drop preferences to `paths`, in order.
pub fn plan(paths: &[PathBuf], prefs: &FilePrefs, is_dir: impl Fn(&Path) -> bool) -> Vec<DropStep> {
    paths
        .iter()
        .filter_map(|p| {
            let path = p.clone();
            // A `.textbundle` folder is a document.
            let container = sumi_workspace::container_kind(p).is_some();
            if is_dir(p) && !container {
                return Some(match prefs.drop_folder {
                    DropAction::InsertLink => DropStep::InsertLink(path),
                    _ => DropStep::OpenFolder(path),
                });
            }
            if container || sumi_workspace::is_markdown_path(p) {
                return Some(match prefs.drop_markdown {
                    DropAction::InsertLink => DropStep::InsertLink(path),
                    _ => DropStep::OpenFile(path),
                });
            }
            ImportFormat::from_path(p)?;
            Some(match prefs.drop_importable {
                DropAction::InsertLink => DropStep::InsertLink(path),
                _ => DropStep::Import(path),
            })
        })
        .collect()
}

/// A Markdown link to `path`, relative to the document's folder when both
/// are on the same drive. The destination is written in `<...>` so spaces
/// and parentheses keep their meaning.
pub fn markdown_link(path: &Path, document_dir: Option<&Path>) -> String {
    let name = path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    let mut text = String::new();
    for c in name.chars() {
        if matches!(c, '\\' | '[' | ']' | '*' | '_' | '`' | '<' | '>') {
            text.push('\\');
        }
        text.push(c);
    }
    let target = document_dir
        .and_then(|d| sumi_render::image::relative_path(d, path))
        .unwrap_or_else(|| {
            let p = path.to_string_lossy();
            if cfg!(windows) {
                p.replace('\\', "/")
            } else {
                p.into_owned()
            }
        });
    // `%` would otherwise be read as an escape, `#` as a fragment.
    let target = target.replace('%', "%25").replace('#', "%23");
    if target.contains([' ', '(', ')', '<', '>']) {
        let target = target.replace('<', "%3C").replace('>', "%3E");
        format!("[{text}](<{target}>)")
    } else {
        format!("[{text}]({target})")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preferences_decide_per_kind() {
        let paths: Vec<PathBuf> = ["dir", "a.md", "b.docx", "c.png", "d.textbundle"]
            .iter()
            .map(PathBuf::from)
            .collect();
        let is_dir = |p: &Path| p == Path::new("dir") || p == Path::new("d.textbundle");
        let mut prefs = FilePrefs::default();
        assert_eq!(
            plan(&paths, &prefs, is_dir),
            [
                DropStep::OpenFolder("dir".into()),
                DropStep::OpenFile("a.md".into()),
                DropStep::Import("b.docx".into()),
                DropStep::OpenFile("d.textbundle".into()),
            ]
        );
        prefs.drop_folder = DropAction::InsertLink;
        prefs.drop_markdown = DropAction::InsertLink;
        prefs.drop_importable = DropAction::InsertLink;
        assert!(
            plan(&paths, &prefs, is_dir)
                .iter()
                .all(|s| matches!(s, DropStep::InsertLink(_)))
        );
    }

    #[test]
    fn links_are_relative_and_escaped() {
        let (dir, near, far) = if cfg!(windows) {
            ("C:\\docs", "C:\\docs\\sub\\a.md", "D:\\my notes\\b [1].md")
        } else {
            ("/docs", "/docs/sub/a.md", "/my notes/b [1].md")
        };
        assert_eq!(
            markdown_link(Path::new(near), Some(Path::new(dir))),
            "[a.md](sub/a.md)"
        );
        let absolute = if cfg!(windows) {
            "D:/my notes/b [1].md"
        } else {
            "/my notes/b [1].md"
        };
        assert_eq!(
            markdown_link(Path::new(far), None),
            format!("[b \\[1\\].md](<{absolute}>)")
        );
        assert_eq!(
            markdown_link(Path::new("50%#1.md"), None),
            "[50%#1.md](50%25%231.md)"
        );
    }
}
