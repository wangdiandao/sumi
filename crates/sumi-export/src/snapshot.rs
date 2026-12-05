//! Frozen document snapshots and caller-provided render results.
//!
//! Export reads only a frozen snapshot of the latest committed revision
//! (`docs/architecture.md#export-pipeline`): the text, its syntax tree and the
//! dialect options. Visual resources that other crates produce (math SVG,
//! diagram SVG, code highlight tokens, the sanitized HTML subset) are passed in
//! through [`RenderProvider`], so this crate never depends on the renderer's
//! internals and every export consumes exactly the results the caller waited
//! for at the export barrier (`docs/design/rendering.md#save-export-barriers`).

use std::ops::Range;
use std::path::{Path, PathBuf};

use sumi_config::FileSettings;
use sumi_document::{Document, DocumentId};
use sumi_syntax::{BlockKind, IdAllocator, ParseOptions, SyntaxTree};

use crate::error::ExportError;

/// An immutable snapshot of one document revision.
#[derive(Debug, Clone)]
pub struct ExportSnapshot {
    /// Document identity.
    pub document: DocumentId,
    /// Document epoch at freeze time.
    pub epoch: u64,
    /// Revision frozen.
    pub revision: u64,
    pub(crate) text: String,
    pub(crate) tree: SyntaxTree,
    pub(crate) parse: ParseOptions,
    pub(crate) path: Option<PathBuf>,
    pub(crate) file_settings: FileSettings,
}

impl ExportSnapshot {
    /// Freezes the current committed revision of `doc`.
    ///
    /// The caller runs the text-commit barrier first; a document that is
    /// still composing input is rejected so stale content is never exported
    /// (`docs/design/export.md#export-flow`, X11 / V49).
    ///
    /// # Errors
    ///
    /// [`ExportError::NotCommitted`] while an input-method composition is open.
    pub fn freeze(doc: &Document) -> Result<Self, ExportError> {
        if doc.is_composing() {
            return Err(ExportError::NotCommitted);
        }
        let text = doc.text().to_owned();
        let parse = doc.settings().parse.clone();
        Ok(Self {
            document: doc.id(),
            epoch: doc.epoch(),
            revision: doc.revision(),
            file_settings: front_matter_settings(doc.tree(), &text),
            tree: doc.tree().clone(),
            text,
            parse,
            path: doc.path().cloned(),
        })
    }

    /// Parses `text` (LF-normalized Markdown) into a snapshot; used for
    /// documents that are not open in an editor and in tests.
    #[must_use]
    pub fn parse(text: &str, path: Option<PathBuf>, parse: ParseOptions) -> Self {
        let mut ids = IdAllocator::new();
        let tree = SyntaxTree::parse(text, &parse, &mut ids, 0);
        Self {
            document: DocumentId(0),
            epoch: 0,
            revision: 0,
            file_settings: front_matter_settings(&tree, text),
            tree,
            text: text.to_owned(),
            parse,
            path,
        }
    }

    /// The frozen Markdown text.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Document path, if saved.
    #[must_use]
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// File-level settings read from the front matter.
    #[must_use]
    pub fn file_settings(&self) -> &FileSettings {
        &self.file_settings
    }

    /// Document title: metadata `title`, else the file name without its
    /// extension, else `Untitled` (`docs/design/export.md#html-construction`).
    #[must_use]
    pub fn title(&self) -> String {
        if let Some(t) = self.file_settings.title.as_deref().map(str::trim)
            && !t.is_empty()
        {
            return t.to_owned();
        }
        self.path
            .as_deref()
            .and_then(Path::file_stem)
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Untitled".to_owned())
    }

    /// Metadata author, if any.
    #[must_use]
    pub fn author(&self) -> Option<&str> {
        self.file_settings
            .author
            .as_deref()
            .map(str::trim)
            .filter(|a| !a.is_empty())
    }

    /// Directory of the document (resolution base for relative resources).
    #[must_use]
    pub fn base_dir(&self) -> Option<&Path> {
        self.path.as_deref().and_then(Path::parent)
    }
}

fn front_matter_settings(tree: &SyntaxTree, text: &str) -> FileSettings {
    let Some(fm) = tree
        .blocks()
        .iter()
        .find(|b| b.kind == BlockKind::FrontMatter)
    else {
        return FileSettings::default();
    };
    let body: Vec<String> = fm
        .lines
        .iter()
        .map(|r| slice(text, r.clone()).to_owned())
        .collect();
    FileSettings::from_front_matter(&body.join("\n"))
}

/// Slices `text` by a scalar range.
pub(crate) fn slice(text: &str, r: Range<usize>) -> &str {
    let mut it = text.char_indices().map(|(b, _)| b).chain([text.len()]);
    let start = it.nth(r.start).unwrap_or(text.len());
    let end = if r.end > r.start {
        it.nth(r.end - r.start - 1).unwrap_or(text.len())
    } else {
        start
    };
    &text[start..end]
}

/// An RGBA color (8 bits per channel).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Rgba {
    /// Red.
    pub r: u8,
    /// Green.
    pub g: u8,
    /// Blue.
    pub b: u8,
    /// Alpha.
    pub a: u8,
}

impl Rgba {
    /// Opaque color.
    #[must_use]
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    /// `#rrggbb` (alpha dropped).
    #[must_use]
    pub fn hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
    }
}

impl From<sumi_theme::Color> for Rgba {
    fn from(c: sumi_theme::Color) -> Self {
        let v = c.to_rgba_u32();
        let [r, g, b, a] = v.to_be_bytes();
        Self { r, g, b, a }
    }
}

/// A rendered SVG (math or diagram).
#[derive(Debug, Clone, PartialEq)]
pub struct RenderedSvg {
    /// Self-contained SVG document.
    pub svg: String,
    /// Logical width in px.
    pub width: f32,
    /// Logical height in px.
    pub height: f32,
    /// Distance from the bottom edge up to the text baseline in px (inline
    /// math depth); `0` aligns the bottom edge with the baseline.
    pub depth: f32,
    /// Font size in px the math was typeset at; the paged layout scales it
    /// to the export font size. `0` = never scale (diagrams).
    pub em: f32,
}

/// Outcome of a render request at the export barrier.
#[derive(Debug, Clone, PartialEq)]
pub enum Rendered<T> {
    /// The result is ready.
    Ready(T),
    /// Rendering failed or timed out; the message is listed in the export
    /// diagnostics and an error placeholder (the source) is exported.
    Failed(String),
    /// The provider has no result (capability not enabled or not ready).
    Missing,
}

/// A math render request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MathRequest<'a> {
    /// TeX source.
    pub tex: &'a str,
    /// Display (block) math.
    pub display: bool,
    /// Scalar range of the source in the snapshot text.
    pub range: (usize, usize),
}

/// One highlighted token of a code block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HighlightSpan {
    /// Byte range into the code text.
    pub range: Range<usize>,
    /// Token class name for HTML (`tok-<class>`), if any.
    pub class: Option<String>,
    /// Foreground color.
    pub color: Option<Rgba>,
    /// Bold.
    pub bold: bool,
    /// Italic.
    pub italic: bool,
}

/// A node of the sanitized raw-HTML subset, produced by the renderer's
/// safe-subset parser ([A6](../../../docs/architecture.md#a6)).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HtmlNode {
    /// An allowed element with its allowed attributes.
    Element {
        /// Lower-case tag name.
        tag: String,
        /// Attributes in source order.
        attrs: Vec<(String, String)>,
        /// Children.
        children: Vec<HtmlNode>,
    },
    /// Text content (entities decoded).
    Text(String),
}

impl HtmlNode {
    /// Attribute value.
    #[must_use]
    pub fn attr(&self, name: &str) -> Option<&str> {
        match self {
            Self::Element { attrs, .. } => attrs
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(name))
                .map(|(_, v)| v.as_str()),
            Self::Text(_) => None,
        }
    }
}

/// Supplies the visual resources the caller prepared at the export barrier.
///
/// Every method has a default returning [`Rendered::Missing`] / `None`, so a
/// provider only implements what is enabled.
pub trait RenderProvider {
    /// Math typeset as SVG.
    fn math(&self, request: &MathRequest<'_>) -> Rendered<RenderedSvg> {
        let _ = request;
        Rendered::Missing
    }

    /// A diagram fence (`mermaid`, `flow`, `sequence`) rendered as SVG.
    fn diagram(&self, language: &str, source: &str) -> Rendered<RenderedSvg> {
        let _ = (language, source);
        Rendered::Missing
    }

    /// Highlight tokens for a code block; `None` exports plain code.
    fn highlight(&self, language: &str, code: &str) -> Option<Vec<HighlightSpan>> {
        let _ = (language, code);
        None
    }

    /// The sanitized safe subset of a raw HTML fragment, used by the paged
    /// layout (PDF, image, printing). `None` falls back to the fragment's
    /// text content with a diagnostic.
    fn html(&self, source: &str) -> Option<Vec<HtmlNode>> {
        let _ = source;
        None
    }
}

/// A provider with no render results (math, diagrams and HTML export their
/// source as placeholders, code is not highlighted).
#[derive(Debug, Clone, Copy, Default)]
pub struct NoRender;

impl RenderProvider for NoRender {}

/// Loads images referenced by the document for PDF / image export.
pub trait ResourceLoader {
    /// Returns the bytes of the resource `dest` (as written in the document).
    ///
    /// # Errors
    ///
    /// A message for the export diagnostics.
    fn load(&self, dest: &str) -> Result<Vec<u8>, String>;
}

/// Loads local files relative to the document directory (or the file-level
/// image root); remote URLs are not fetched.
#[derive(Debug, Clone, Default)]
pub struct FsResourceLoader {
    /// Document directory.
    pub base: Option<PathBuf>,
    /// Image root (`P-root-url`), already resolved against the document
    /// directory.
    pub root: Option<PathBuf>,
}

impl FsResourceLoader {
    /// A loader for `snapshot`: base = document directory, root = the
    /// file-level image root resolved against it.
    #[must_use]
    pub fn for_snapshot(snapshot: &ExportSnapshot) -> Self {
        let base = snapshot.base_dir().map(Path::to_path_buf);
        let root = snapshot.file_settings.image_root.as_deref().map(|r| {
            let p = PathBuf::from(r);
            match (&base, p.is_absolute()) {
                (Some(b), false) => b.join(p),
                _ => p,
            }
        });
        Self { base, root }
    }

    /// Resolves `dest` to a local path, or `None` for remote / unsupported URLs.
    #[must_use]
    pub fn resolve(&self, dest: &str) -> Option<PathBuf> {
        let dest = dest.trim();
        let lower = dest.to_ascii_lowercase();
        if lower.starts_with("http://")
            || lower.starts_with("https://")
            || lower.starts_with("data:")
            || lower.starts_with("ftp://")
        {
            return None;
        }
        let decoded = percent_decode(dest.split(['?', '#']).next().unwrap_or(dest));
        if let Some(rest) = decoded.strip_prefix("file://") {
            let rest = rest.strip_prefix("localhost").unwrap_or(rest);
            // `file:///C:/x` → `C:/x` on Windows.
            let rest = if cfg!(windows) {
                rest.strip_prefix('/').unwrap_or(rest)
            } else {
                rest
            };
            return Some(PathBuf::from(rest));
        }
        // With a root URL, `/x` is relative to that root on every platform
        // (on Unix it would otherwise be an absolute path).
        if let Some(root) = &self.root
            && (decoded.starts_with('/') || decoded.starts_with('\\'))
            && !decoded.starts_with("//")
        {
            return Some(root.join(decoded.trim_start_matches(['/', '\\'])));
        }
        let p = PathBuf::from(&decoded);
        if p.is_absolute() {
            return Some(p);
        }
        match (&self.root, &self.base) {
            (Some(root), _) => Some(root.join(decoded.trim_start_matches('/'))),
            (None, Some(base)) => Some(base.join(p)),
            (None, None) => None,
        }
    }
}

impl ResourceLoader for FsResourceLoader {
    fn load(&self, dest: &str) -> Result<Vec<u8>, String> {
        let path = self
            .resolve(dest)
            .ok_or_else(|| format!("resource not loaded: {dest}"))?;
        std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))
    }
}

/// Decodes `%XX` escapes (invalid sequences are kept).
pub(crate) fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16)
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_prefers_metadata_then_file_name() {
        let s = ExportSnapshot::parse(
            "---\ntitle: Hello\nauthor: Ann\n---\n# x\n",
            Some(PathBuf::from("/d/note.md")),
            ParseOptions::default(),
        );
        assert_eq!(s.title(), "Hello");
        assert_eq!(s.author(), Some("Ann"));
        let s = ExportSnapshot::parse(
            "# x\n",
            Some(PathBuf::from("/d/note.v2.md")),
            ParseOptions::default(),
        );
        assert_eq!(s.title(), "note.v2");
        assert_eq!(s.author(), None);
        let s = ExportSnapshot::parse("x", None, ParseOptions::default());
        assert_eq!(s.title(), "Untitled");
    }

    #[test]
    fn slices_by_scalar() {
        assert_eq!(slice("a墨b", 1..2), "墨");
        assert_eq!(slice("a墨b", 2..3), "b");
        assert_eq!(slice("a墨b", 3..3), "");
    }

    #[test]
    fn resolves_local_resources_only() {
        let l = FsResourceLoader {
            base: Some(PathBuf::from("/doc")),
            root: None,
        };
        assert_eq!(
            l.resolve("img/a%20b.png"),
            Some(PathBuf::from("/doc").join("img/a b.png"))
        );
        assert_eq!(l.resolve("https://x/y.png"), None);
        let r = FsResourceLoader {
            base: Some(PathBuf::from("/doc")),
            root: Some(PathBuf::from("/root")),
        };
        assert_eq!(
            r.resolve("/assets/a.png"),
            Some(PathBuf::from("/root").join("assets/a.png"))
        );
    }

    #[test]
    fn freeze_rejects_open_composition() {
        let mut doc = Document::new(
            DocumentId(7),
            "# A\n",
            sumi_text::FileFormat::new_document(sumi_text::LineEnding::Lf),
            sumi_document::EditSettings::default(),
        );
        doc.set_composing(true);
        assert!(matches!(
            ExportSnapshot::freeze(&doc),
            Err(ExportError::NotCommitted)
        ));
        doc.set_composing(false);
        let s = ExportSnapshot::freeze(&doc).map_err(|e| e.to_string());
        assert_eq!(
            s.map(|s| (s.document, s.text)),
            Ok((DocumentId(7), "# A\n".to_owned()))
        );
    }
}
