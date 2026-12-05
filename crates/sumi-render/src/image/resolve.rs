//! Resource path resolution (`docs/design/rendering.md#path-resolution-priority`).
//!
//! Order: absolute path / URL → the file's image root path key → the
//! document's directory. The workspace root never takes part, so opening a
//! file from a different folder never changes what its relative links mean.

use std::path::{Component, Path, PathBuf};

use crate::url::{self, ReferenceKind};

/// What a document is resolved against.
#[derive(Debug, Clone, Copy, Default)]
pub struct ResolveContext<'a> {
    /// The document file; `None` for an untitled document.
    pub document_path: Option<&'a Path>,
    /// The file's image root path key (P-`root-url`), as written.
    pub image_root: Option<&'a str>,
    /// For documents inside a `.textbundle` / extracted `.textpack`, the
    /// container root, against which a relative root key is resolved
    /// (`docs/design/document.md#file-level-extension-metadata-keys`).
    pub container_root: Option<&'a Path>,
}

impl ResolveContext<'_> {
    /// The directory of the document, if it has been saved.
    #[must_use]
    pub fn document_dir(&self) -> Option<&Path> {
        self.document_path.and_then(Path::parent)
    }

    /// The resolved image root directory, if the key is set.
    #[must_use]
    pub fn image_root_dir(&self) -> Option<PathBuf> {
        let root = self.image_root?.trim();
        if root.is_empty() {
            return None;
        }
        let root = local_path(root)?;
        if root.is_absolute() || url::is_windows_absolute(&root.to_string_lossy()) {
            return Some(root);
        }
        let base = self.container_root.or_else(|| self.document_dir())?;
        Some(base.join(root))
    }
}

/// Why a reference could not be resolved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unresolved {
    /// A relative path in an untitled document without an absolute root.
    NoBaseDirectory,
    /// A scheme that never loads (`javascript:`, custom protocols, …).
    UnsupportedScheme,
    /// An empty reference.
    Empty,
}

/// A resolved resource.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolved {
    /// A local file.
    Local(PathBuf),
    /// A remote URL (`http`, `https`, `ftp`), as written.
    Remote(String),
    /// A `data:` URL, as written.
    Data(String),
    /// Not resolvable.
    Unresolved(Unresolved),
}

/// Resolves an image reference (Markdown `![](…)` or HTML `<img src>`).
#[must_use]
pub fn resolve_image(reference: &str, cx: &ResolveContext<'_>) -> Resolved {
    resolve(reference, cx, true)
}

/// Resolves a media / `<track>` / poster source: relative paths are resolved
/// against the document directory (`docs/design/rendering.md#allowed-tags-attributes`).
#[must_use]
pub fn resolve_media(reference: &str, cx: &ResolveContext<'_>) -> Resolved {
    resolve(reference, cx, false)
}

fn resolve(reference: &str, cx: &ResolveContext<'_>, use_root: bool) -> Resolved {
    let cleaned = url::strip_url_noise(reference);
    if cleaned.is_empty() {
        return Resolved::Unresolved(Unresolved::Empty);
    }
    match url::classify(&cleaned) {
        ReferenceKind::Web | ReferenceKind::Ftp => Resolved::Remote(cleaned),
        ReferenceKind::Data => Resolved::Data(cleaned),
        ReferenceKind::FileUrl | ReferenceKind::AbsolutePath => match local_path(&cleaned) {
            Some(p) => Resolved::Local(p),
            None => Resolved::Unresolved(Unresolved::UnsupportedScheme),
        },
        ReferenceKind::RelativePath => {
            let Some(rel) = local_path(&cleaned) else {
                return Resolved::Unresolved(Unresolved::Empty);
            };
            let base = if use_root {
                cx.image_root_dir()
                    .or_else(|| cx.document_dir().map(Path::to_path_buf))
            } else {
                cx.document_dir().map(Path::to_path_buf)
            };
            match base {
                Some(base) => Resolved::Local(join(&base, &rel)),
                None => Resolved::Unresolved(Unresolved::NoBaseDirectory),
            }
        }
        ReferenceKind::Anchor | ReferenceKind::Mail | ReferenceKind::OtherScheme => {
            Resolved::Unresolved(Unresolved::UnsupportedScheme)
        }
    }
}

/// Joins a relative reference; a root-relative `/x` on a platform where it is
/// not absolute is taken relative to `base` (the image root or document
/// directory) instead of the current drive.
fn join(base: &Path, rel: &Path) -> PathBuf {
    let stripped: PathBuf = rel
        .components()
        .filter(|c| !matches!(c, Component::RootDir | Component::Prefix(_)))
        .collect();
    base.join(stripped)
}

/// Converts a local reference (path or `file:` URL) to a path, decoding
/// percent escapes exactly once. A `?query` or `#fragment` is part of the
/// file name for plain paths (file names may contain `#`).
fn local_path(reference: &str) -> Option<PathBuf> {
    let decoded = if let Some(rest) = strip_file_scheme(reference) {
        // `file:///C:/x` → `C:/x`; `file:///tmp/x` → `/tmp/x`;
        // `file://server/share` → `//server/share`.
        let rest = rest.split(['?', '#']).next().unwrap_or(rest);
        let path = if let Some(p) = rest.strip_prefix("///") {
            if url::is_windows_absolute(p) {
                p.to_owned()
            } else {
                format!("/{p}")
            }
        } else if let Some(p) = rest.strip_prefix("//") {
            if p.to_ascii_lowercase().starts_with("localhost/") {
                p["localhost".len()..].to_owned()
            } else {
                format!("//{p}")
            }
        } else {
            rest.to_owned()
        };
        url::percent_decode_once(&path)
    } else {
        url::percent_decode_once(reference)
    };
    (!decoded.is_empty()).then(|| PathBuf::from(decoded))
}

fn strip_file_scheme(s: &str) -> Option<&str> {
    s.get(..5)
        .filter(|p| p.eq_ignore_ascii_case("file:"))
        .map(|_| &s[5..])
}

/// Where following a link leads (`docs/design/rendering.md#creating-following-links`).
/// Following only ever happens on a user event; this is the target only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkTarget {
    /// `#anchor` in the current document (without `#`, decoded once).
    Anchor(String),
    /// A local file, resolved against the document directory, plus an
    /// optional `#fragment` for Markdown targets.
    LocalFile {
        /// Path.
        path: PathBuf,
        /// Fragment after `#`, if any.
        fragment: Option<String>,
    },
    /// `http` / `https` URL for the default browser.
    Web(String),
    /// `mailto:` for the default mail application.
    Mail(String),
    /// Not followable.
    Unsupported,
}

/// Resolves a link destination. Relative paths use the document directory
/// only (the image root key applies to images).
#[must_use]
pub fn resolve_link(reference: &str, cx: &ResolveContext<'_>) -> LinkTarget {
    let cleaned = url::strip_url_noise(reference);
    match url::classify(&cleaned) {
        ReferenceKind::Anchor => LinkTarget::Anchor(url::percent_decode_once(&cleaned[1..])),
        ReferenceKind::Web => LinkTarget::Web(cleaned),
        ReferenceKind::Mail => LinkTarget::Mail(cleaned),
        ReferenceKind::FileUrl | ReferenceKind::AbsolutePath | ReferenceKind::RelativePath => {
            // For links a `#` separates the heading fragment.
            let (path_part, fragment) = match cleaned.split_once('#') {
                Some((p, f)) if !p.is_empty() => (p, Some(url::percent_decode_once(f))),
                _ => (cleaned.as_str(), None),
            };
            match resolve_media(path_part, cx) {
                Resolved::Local(path) => LinkTarget::LocalFile { path, fragment },
                _ => LinkTarget::Unsupported,
            }
        }
        ReferenceKind::Ftp | ReferenceKind::Data | ReferenceKind::OtherScheme => {
            LinkTarget::Unsupported
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    fn cx<'a>(doc: &'a str, root: Option<&'a str>) -> ResolveContext<'a> {
        ResolveContext {
            document_path: Some(Path::new(doc)),
            image_root: root,
            container_root: None,
        }
    }

    #[test]
    fn v32_image_root_path() {
        let r = resolve_image("p.png", &cx("/work/note.md", Some("./media")));
        assert_eq!(r, Resolved::Local(PathBuf::from("/work/media/p.png")));
        assert_ne!(r, Resolved::Local(PathBuf::from("/work/p.png")));
    }

    #[test]
    fn document_directory_without_root_and_no_workspace_fallback() {
        assert_eq!(
            resolve_image("img/p.png", &cx("/work/sub/note.md", None)),
            Resolved::Local(PathBuf::from("/work/sub/img/p.png"))
        );
        let untitled = ResolveContext::default();
        assert_eq!(
            resolve_image("p.png", &untitled),
            Resolved::Unresolved(Unresolved::NoBaseDirectory)
        );
    }

    #[test]
    fn absolute_and_urls_come_first() {
        let c = cx("/work/note.md", Some("./media"));
        assert_eq!(
            resolve_image("https://x.org/a.png", &c),
            Resolved::Remote("https://x.org/a.png".into())
        );
        assert_eq!(
            resolve_image("C:\\pics\\a.png", &c),
            Resolved::Local(PathBuf::from("C:\\pics\\a.png"))
        );
        assert_eq!(
            resolve_image("file:///C:/pics/a%20b.png", &c),
            Resolved::Local(PathBuf::from("C:/pics/a b.png"))
        );
        assert_eq!(
            resolve_image("javascript:x", &c),
            Resolved::Unresolved(Unresolved::UnsupportedScheme)
        );
    }

    #[test]
    fn special_characters_keep_their_meaning() {
        let c = cx("/work/note.md", None);
        for (reference, expected) in [
            ("my%20pic.png", "/work/my pic.png"),
            ("my pic.png", "/work/my pic.png"),
            ("a#1.png", "/work/a#1.png"),
            ("a%231.png", "/work/a#1.png"),
            ("100%.png", "/work/100%.png"),
            ("50%2525.png", "/work/50%25.png"),
            ("%E5%9B%BE%E7%89%87.png", "/work/图片.png"),
            ("图片.png", "/work/图片.png"),
        ] {
            assert_eq!(
                resolve_image(reference, &c),
                Resolved::Local(PathBuf::from(expected)),
                "{reference}"
            );
        }
    }

    #[test]
    fn container_root_and_media() {
        let c = ResolveContext {
            document_path: Some(Path::new("/x/Doc.textbundle/text.md")),
            image_root: Some("assets"),
            container_root: Some(Path::new("/x/Doc.textbundle")),
        };
        assert_eq!(
            resolve_image("p.png", &c),
            Resolved::Local(PathBuf::from("/x/Doc.textbundle/assets/p.png"))
        );
        // Media ignore the image root key.
        assert_eq!(
            resolve_media("v.mp4", &c),
            Resolved::Local(PathBuf::from("/x/Doc.textbundle/v.mp4"))
        );
    }

    #[test]
    fn links() {
        let c = cx("/work/note.md", Some("./media"));
        assert_eq!(
            resolve_link("#My%20Heading", &c),
            LinkTarget::Anchor("My Heading".into())
        );
        assert_eq!(
            resolve_link("other.md#intro", &c),
            LinkTarget::LocalFile {
                path: PathBuf::from("/work/other.md"),
                fragment: Some("intro".into())
            }
        );
        assert_eq!(
            resolve_link("mailto:a@b.c", &c),
            LinkTarget::Mail("mailto:a@b.c".into())
        );
        assert_eq!(
            resolve_link("javascript:alert(1)", &c),
            LinkTarget::Unsupported
        );
    }
}
