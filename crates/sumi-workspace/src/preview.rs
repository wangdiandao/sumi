//! Non-Markdown files (`docs/design/interface.md#non-markdown-file-preview`):
//! text and code files open in a read-only code view, everything else is
//! handed to the system's default application.

use std::path::Path;

/// How many leading bytes are checked for NUL when sniffing a file.
pub const SNIFF_BYTES: usize = 8 * 1024;

/// Extensions that are never previewed, even when their bytes happen to be
/// valid text: images, audio and video, archives, office documents, fonts
/// and executables open in their own application.
pub const EXTERNAL_EXTENSIONS: &[&str] = &[
    // Images.
    "png", "jpg", "jpeg", "gif", "bmp", "webp", "ico", "icns", "tif", "tiff", "heic", "heif",
    "avif", "psd", // Audio and video.
    "mp3", "wav", "flac", "ogg", "m4a", "aac", "mp4", "m4v", "mov", "avi", "mkv", "webm", "wmv",
    // Archives and disk images.
    "zip", "7z", "rar", "gz", "tgz", "bz2", "xz", "zst", "tar", "iso", "dmg",
    // Documents.
    "pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "odt", "ods", "odp", "epub", "rtf",
    // Fonts.
    "ttf", "otf", "woff", "woff2", // Executables and libraries.
    "exe", "msi", "dll", "so", "dylib", "app", "lnk", "bin", "class", "jar", "wasm", "o", "obj",
    "pdb",
];

/// What opening a non-Markdown file does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreviewContent {
    /// Show the text in the read-only code view.
    Text(String),
    /// Hand the file to the system's default application.
    External,
}

/// Whether `path`'s extension always goes to the system application.
#[must_use]
pub fn is_external_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| {
            EXTERNAL_EXTENSIONS
                .iter()
                .any(|known| known.eq_ignore_ascii_case(ext))
        })
}

/// Decides between the code view and the system application from the
/// extension and the file's bytes: a NUL among the first [`SNIFF_BYTES`] or
/// bytes that are not UTF-8 mean a binary file. A UTF-8 byte-order mark is
/// dropped from the text.
#[must_use]
pub fn sniff_preview(path: &Path, bytes: Vec<u8>) -> PreviewContent {
    if is_external_extension(path) || bytes[..bytes.len().min(SNIFF_BYTES)].contains(&0) {
        return PreviewContent::External;
    }
    match String::from_utf8(bytes) {
        Ok(mut text) => {
            if text.starts_with('\u{feff}') {
                text.drain(..'\u{feff}'.len_utf8());
            }
            PreviewContent::Text(text)
        }
        Err(_) => PreviewContent::External,
    }
}

/// The highlighting language of a previewed file: its lower-case extension
/// (the code view resolves extensions and aliases such as `js`, `rs`, `py`),
/// or `text` (no highlighting) without one. Files without an extension are
/// Markdown, so only an empty extension (`name.`) reaches the fallback.
#[must_use]
pub fn preview_language(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .filter(|e| !e.is_empty())
        .map_or_else(|| "text".to_owned(), str::to_ascii_lowercase)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_files_are_previewed() {
        let p = Path::new("a.json");
        assert_eq!(
            sniff_preview(p, b"{\"a\": 1}\n".to_vec()),
            PreviewContent::Text("{\"a\": 1}\n".into())
        );
        assert_eq!(
            sniff_preview(p, "\u{feff}x".as_bytes().to_vec()),
            PreviewContent::Text("x".into())
        );
        assert_eq!(
            sniff_preview(p, Vec::new()),
            PreviewContent::Text(String::new())
        );
    }

    #[test]
    fn binary_bytes_go_to_the_system() {
        let p = Path::new("a.dat");
        assert_eq!(
            sniff_preview(p, vec![b'a', 0, b'b']),
            PreviewContent::External
        );
        assert_eq!(
            sniff_preview(p, vec![0xff, 0xfe, b'a']),
            PreviewContent::External
        );
        // A NUL after the sniffed prefix is still text when it is UTF-8.
        let mut late = vec![b'a'; SNIFF_BYTES];
        late.push(0);
        assert!(matches!(sniff_preview(p, late), PreviewContent::Text(_)));
    }

    #[test]
    fn known_binary_extensions_go_to_the_system() {
        for name in ["a.png", "a.PDF", "a.docx", "a.zip", "a.exe"] {
            assert!(is_external_extension(Path::new(name)), "{name}");
            assert_eq!(
                sniff_preview(Path::new(name), b"text".to_vec()),
                PreviewContent::External
            );
        }
        for name in ["a.js", "a.json", "a.rs", "a.py", "a.svg"] {
            assert!(!is_external_extension(Path::new(name)), "{name}");
        }
    }

    #[test]
    fn language_follows_the_extension() {
        assert_eq!(preview_language(Path::new("a.JS")), "js");
        assert_eq!(preview_language(Path::new("dir/b.rs")), "rs");
        assert_eq!(preview_language(Path::new("c.json")), "json");
        assert_eq!(preview_language(Path::new("a.")), "text");
    }
}
