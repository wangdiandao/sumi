//! File types (`docs/design/workspace.md#file-types`) and portable container
//! recognition (`docs/design/workspace.md#portable-document-containers`).

use std::path::Path;

/// Extensions edited as Markdown. Files without an extension are Markdown too.
pub const MARKDOWN_EXTENSIONS: &[&str] = &[
    "md",
    "markdown",
    "mmd",
    "mkd",
    "mdwn",
    "mdown",
    "mdx",
    "mdtxt",
    "mdtext",
    "rmd",
    "rmarkdown",
    "qmd",
    "apib",
    "txt",
    "text",
];

/// Above this size (about 2 MB) a document opens in "File too large" mode.
pub const FILE_TOO_LARGE_BYTES: u64 = 2 * 1024 * 1024;

/// Above this size (about 1 MB) a file is not included in the file list
/// (`docs/design/workspace.md#file-list-scanning`).
pub const FILE_LIST_MAX_BYTES: u64 = 1024 * 1024;

/// Extension of directory containers.
pub const TEXTBUNDLE_EXTENSION: &str = "textbundle";

/// Extension of ZIP containers.
pub const TEXTPACK_EXTENSION: &str = "textpack";

/// A portable document container (`docs/design/document.md#directory-archive-containers`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ContainerKind {
    /// `.textbundle` directory.
    TextBundle,
    /// `.textpack` ZIP archive.
    TextPack,
}

/// What a file-system entry is to the file tree and the file list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EntryKind {
    /// An ordinary folder.
    Directory,
    /// A file edited as Markdown.
    Document,
    /// A `.textbundle` / `.textpack` shown as a single document.
    Container(ContainerKind),
    /// Any other file (shown only in "All files" or matching custom rules).
    OtherFile,
}

impl EntryKind {
    /// Whether the entry is a folder the tree can expand.
    #[must_use]
    pub const fn is_directory(self) -> bool {
        matches!(self, Self::Directory)
    }

    /// Whether the entry opens as a document (Markdown file or container).
    #[must_use]
    pub const fn is_document(self) -> bool {
        matches!(self, Self::Document | Self::Container(_))
    }
}

/// Whether `ext` (without the dot) is a Markdown extension, ignoring case.
#[must_use]
pub fn is_markdown_extension(ext: &str) -> bool {
    ext.is_empty()
        || MARKDOWN_EXTENSIONS
            .iter()
            .any(|known| known.eq_ignore_ascii_case(ext))
}

/// Whether the file at `path` is edited as Markdown (by extension; a file
/// without an extension counts).
#[must_use]
pub fn is_markdown_path(path: &Path) -> bool {
    match path.extension() {
        None => true,
        Some(ext) => ext.to_str().is_some_and(is_markdown_extension),
    }
}

/// The container kind named by `path`'s extension, ignoring case.
///
/// Only the extension is checked; whether a `.textbundle` is really a
/// directory is up to the caller.
#[must_use]
pub fn container_kind(path: &Path) -> Option<ContainerKind> {
    let ext = path.extension()?.to_str()?;
    if ext.eq_ignore_ascii_case(TEXTBUNDLE_EXTENSION) {
        Some(ContainerKind::TextBundle)
    } else if ext.eq_ignore_ascii_case(TEXTPACK_EXTENSION) {
        Some(ContainerKind::TextPack)
    } else {
        None
    }
}

/// Classifies an existing entry.
///
/// With `containers_enabled` off, `.textbundle` folders are ordinary folders
/// and `.textpack` files are ordinary files.
#[must_use]
pub fn classify_entry(path: &Path, is_dir: bool, containers_enabled: bool) -> EntryKind {
    let container = containers_enabled.then(|| container_kind(path)).flatten();
    match (is_dir, container) {
        (true, Some(ContainerKind::TextBundle)) => EntryKind::Container(ContainerKind::TextBundle),
        (true, _) => EntryKind::Directory,
        (false, Some(ContainerKind::TextPack)) => EntryKind::Container(ContainerKind::TextPack),
        (false, _) if is_markdown_path(path) => EntryKind::Document,
        (false, _) => EntryKind::OtherFile,
    }
}

/// Whether a file of `len` bytes opens in "File too large" mode.
#[must_use]
pub const fn is_too_large(len: u64) -> bool {
    len > FILE_TOO_LARGE_BYTES
}

/// Normalizes the "Default file type" preference (`.md`, `markdown`, a custom
/// value…) to an extension without the leading dot. An empty result means
/// "no extension".
#[must_use]
pub fn normalize_extension(preference: &str) -> String {
    preference.trim().trim_start_matches('.').trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn markdown_extensions_and_no_extension() {
        for name in [
            "a.md",
            "a.MD",
            "a.markdown",
            "a.mmd",
            "a.mkd",
            "a.mdwn",
            "a.mdown",
            "a.mdx",
            "a.mdtxt",
            "a.mdtext",
            "a.Rmd",
            "a.rmarkdown",
            "a.qmd",
            "a.apib",
            "a.txt",
            "a.text",
            "README",
            "a.",
        ] {
            assert!(is_markdown_path(Path::new(name)), "{name}");
        }
        for name in ["a.png", "a.docx", "a.textbundle", "a.html"] {
            assert!(!is_markdown_path(Path::new(name)), "{name}");
        }
    }

    #[test]
    fn containers_are_single_documents() {
        let bundle = PathBuf::from("Doc.TextBundle");
        let pack = PathBuf::from("Doc.textpack");
        assert_eq!(
            classify_entry(&bundle, true, true),
            EntryKind::Container(ContainerKind::TextBundle)
        );
        assert_eq!(
            classify_entry(&pack, false, true),
            EntryKind::Container(ContainerKind::TextPack)
        );
        // A file named *.textbundle is not a container.
        assert_eq!(classify_entry(&bundle, false, true), EntryKind::OtherFile);
        // Disabled containers are ordinary entries.
        assert_eq!(classify_entry(&bundle, true, false), EntryKind::Directory);
        assert_eq!(classify_entry(&pack, false, false), EntryKind::OtherFile);
    }

    #[test]
    fn size_thresholds() {
        assert!(!is_too_large(FILE_TOO_LARGE_BYTES));
        assert!(is_too_large(FILE_TOO_LARGE_BYTES + 1));
    }

    #[test]
    fn default_file_type_normalization() {
        assert_eq!(normalize_extension(".md"), "md");
        assert_eq!(normalize_extension("markdown"), "markdown");
        assert_eq!(normalize_extension(" .text "), "text");
        assert_eq!(normalize_extension(""), "");
    }
}
