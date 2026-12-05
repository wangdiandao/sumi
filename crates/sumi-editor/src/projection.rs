//! Live Preview leaf projection: how one text leaf (paragraph, heading, table
//! cell) is displayed, and the bidirectional mapping between displayed bytes
//! and document scalar offsets
//! (`docs/design/document.md#markup-text-visual-text-mapping`,
//! `docs/design/editing.md#markup-expansion-conditions`).
//!
//! Collapsed tokens hide their delimiters and show styled content; expanded
//! tokens show their markup dimmed. Atomic tokens (entities, Emoji, images,
//! footnote references) collapse to a replacement string whose inside is not
//! addressable. With objects enabled, collapsed images and inline math become
//! one `U+FFFC` object each (drawn by the derived renderers,
//! `docs/design/rendering.md`), and inline HTML tags collapse to the
//! formatting they apply (`docs/design/rendering.md#safe-preview-model`).
//! The projection is pure data, so it is tested headlessly.

use crate::html_inline::{HtmlTag, classify_tag};
use std::ops::Range;
use sumi_syntax::{InlineKind, InlineToken};
use sumi_text::IndexedText;

/// The display text of one inline object (images, inline math): the object
/// replacement character the text host lays out as one atom.
pub const OBJECT: &str = "\u{fffc}";

/// An inline object drawn in place of collapsed markup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InlineObject {
    /// Inline math; the TeX without delimiters.
    Math {
        /// TeX source.
        tex: String,
    },
    /// An image (Markdown `![]()` or HTML `<img>`).
    Image {
        /// Destination as written.
        src: String,
        /// Alternative text.
        alt: String,
        /// Title.
        title: Option<String>,
        /// Width in CSS pixels, when given.
        width: Option<u32>,
        /// Height in CSS pixels, when given.
        height: Option<u32>,
    },
}

/// Visual attributes of a displayed piece.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[allow(clippy::struct_excessive_bools)]
pub struct Style {
    /// Strong.
    pub bold: bool,
    /// Emphasis.
    pub italic: bool,
    /// Strikethrough.
    pub strike: bool,
    /// Underline.
    pub underline: bool,
    /// Inline code (also inline math until math rendering lands).
    pub code: bool,
    /// `==highlight==`.
    pub highlight: bool,
    /// Markup delimiters and raw syntax shown in a dimmed color.
    pub muted: bool,
    /// Superscript.
    pub sup: bool,
    /// Subscript.
    pub sub: bool,
    /// Foreground color from inline HTML styles (`0xRRGGBBAA`).
    pub color: Option<u32>,
}

/// One contiguous run of the displayed text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece {
    /// Byte range in [`LeafProjection::text`].
    pub display: Range<usize>,
    /// Scalar range in the document.
    pub doc: Range<usize>,
    /// Whether the displayed text equals the document text character for
    /// character (so positions map one to one). Atoms and hidden markup are
    /// not linear.
    pub linear: bool,
    /// Visual style.
    pub style: Style,
    /// Link destination when the piece is link text.
    pub link: Option<String>,
    /// The object drawn for this piece (its display text is [`OBJECT`]).
    pub object: Option<InlineObject>,
}

/// The displayed form of one text leaf.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LeafProjection {
    /// Displayed text (soft and hard breaks are `\n`).
    pub text: String,
    /// Pieces in display order, covering the leaf's document range.
    pub pieces: Vec<Piece>,
    /// Document range of the leaf content.
    pub doc_range: Range<usize>,
}

impl LeafProjection {
    /// Display byte offset for a document scalar offset. Offsets inside an
    /// atom or hidden markup snap to its nearest visible edge.
    #[must_use]
    pub fn to_display(&self, doc: usize) -> usize {
        let doc = doc.clamp(self.doc_range.start, self.doc_range.end);
        let mut last = None;
        for p in &self.pieces {
            if p.doc.start <= doc && doc <= p.doc.end {
                if doc < p.doc.end || p.doc.is_empty() {
                    return self.map_into_display(p, doc);
                }
                last = Some(p);
            }
        }
        last.map_or(self.text.len(), |p| self.map_into_display(p, doc))
    }

    fn map_into_display(&self, p: &Piece, doc: usize) -> usize {
        if p.linear {
            let n = doc - p.doc.start;
            let slice = &self.text[p.display.clone()];
            p.display.start + slice.char_indices().nth(n).map_or(slice.len(), |(b, _)| b)
        } else if p.display.is_empty() || doc - p.doc.start <= p.doc.end - doc {
            p.display.start
        } else {
            p.display.end
        }
    }

    /// Document scalar offset for a display byte offset. A position at the
    /// start of visible content inside collapsed markup maps into the content,
    /// so the caret enters the token (`docs/design/editing.md#cursor-movement`).
    #[must_use]
    pub fn to_doc(&self, display: usize) -> usize {
        for p in &self.pieces {
            if !p.display.is_empty() && display < p.display.end {
                if display <= p.display.start {
                    return p.doc.start;
                }
                if p.linear {
                    let mut at = display;
                    while !self.text.is_char_boundary(at) {
                        at -= 1;
                    }
                    return p.doc.start + self.text[p.display.start..at].chars().count();
                }
                let mid = p.display.start + p.display.len() / 2;
                return if display < mid {
                    p.doc.start
                } else {
                    p.doc.end
                };
            }
        }
        self.pieces
            .iter()
            .rev()
            .find(|p| !p.display.is_empty())
            .map_or(self.doc_range.end, |p| p.doc.end)
    }

    /// Like [`Self::to_doc`], but a position at the end of visible content
    /// stays before the collapsed markup that follows it, so a range ending
    /// there excludes the hidden closing delimiter (find matches, replace).
    #[must_use]
    pub fn to_doc_end(&self, display: usize) -> usize {
        for p in &self.pieces {
            if !p.display.is_empty() && p.display.start < display && display <= p.display.end {
                return if display == p.display.end {
                    p.doc.end
                } else {
                    self.to_doc(display)
                };
            }
        }
        self.to_doc(display)
    }

    /// Display byte ranges covering a document selection range.
    #[must_use]
    pub fn display_range(&self, doc: Range<usize>) -> Range<usize> {
        self.to_display(doc.start)..self.to_display(doc.end)
    }
}

/// Builds the projection of a leaf whose content lines are `lines` (scalar
/// ranges, container prefixes excluded) and whose inline tokens are `tokens`.
/// `expanded` decides per token whether its markup is shown; `objects` turns
/// collapsed images and inline math into [`InlineObject`]s.
#[must_use]
pub fn project(
    text: &IndexedText,
    lines: &[Range<usize>],
    tokens: &[InlineToken],
    expanded: &dyn Fn(&InlineToken) -> bool,
    objects: bool,
) -> LeafProjection {
    let start = lines.first().map_or(0, |l| l.start);
    let end = lines.last().map_or(start, |l| l.end);
    let mut b = Builder {
        text,
        lines,
        out: LeafProjection {
            doc_range: start..end,
            ..LeafProjection::default()
        },
        expanded,
        objects,
    };
    b.walk(tokens, start..end, Style::default(), None);
    b.out
}

/// Whether a token is expanded for a selection `[start, end]` (a caret when
/// equal): the minimal tokens containing a selection boundary and their
/// parents, or every token a range selection touches.
#[must_use]
pub fn touches(token: &InlineToken, start: usize, end: usize) -> bool {
    if start == end {
        token.raw.start <= start && start <= token.raw.end
    } else {
        token.raw.start < end && start < token.raw.end
    }
}

struct Builder<'a> {
    text: &'a IndexedText,
    lines: &'a [Range<usize>],
    out: LeafProjection,
    expanded: &'a dyn Fn(&InlineToken) -> bool,
    objects: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Visible,
    Hidden,
}

impl Builder<'_> {
    fn push(
        &mut self,
        doc: Range<usize>,
        shown: &str,
        linear: bool,
        style: Style,
        link: Option<&str>,
    ) {
        let start = self.out.text.len();
        self.out.text.push_str(shown);
        self.out.pieces.push(Piece {
            display: start..self.out.text.len(),
            doc,
            linear,
            style,
            link: link.map(str::to_owned),
            object: None,
        });
    }

    fn object(&mut self, doc: Range<usize>, style: Style, object: InlineObject) {
        let start = self.out.text.len();
        self.out.text.push_str(OBJECT);
        self.out.pieces.push(Piece {
            display: start..self.out.text.len(),
            doc,
            linear: false,
            style,
            link: None,
            object: Some(object),
        });
    }

    /// Emits document text: in-line parts are shown (or hidden), and the gap
    /// between two content lines (newline plus container prefix) is shown as
    /// one `\n`.
    fn source(&mut self, range: Range<usize>, mode: Mode, style: Style, link: Option<&str>) {
        let lines = self.lines;
        let mut pos = range.start;
        while pos < range.end {
            if let Some(line) = lines.iter().find(|l| l.start <= pos && pos < l.end) {
                let end = range.end.min(line.end);
                match mode {
                    Mode::Visible => {
                        let shown = self.text.slice(pos..end).to_owned();
                        self.push(pos..end, &shown, true, style, link);
                    }
                    Mode::Hidden => self.push(pos..end, "", false, style, None),
                }
                pos = end;
            } else {
                let next = lines
                    .iter()
                    .find(|l| l.start > pos)
                    .map_or(range.end, |l| l.start)
                    .min(range.end);
                let at_line_end = lines.iter().any(|l| l.end == pos);
                let has_next_line = lines.iter().any(|l| l.start > pos);
                if at_line_end && has_next_line {
                    self.push(pos..next, "\n", false, Style::default(), None);
                } else {
                    self.push(pos..next, "", false, style, None);
                }
                pos = next;
            }
        }
    }

    fn atom(&mut self, range: Range<usize>, shown: &str, style: Style, link: Option<&str>) {
        self.push(range, shown, false, style, link);
    }

    fn walk(
        &mut self,
        tokens: &[InlineToken],
        range: Range<usize>,
        style: Style,
        link: Option<&str>,
    ) {
        let mut pos = range.start;
        // Formatting opened by inline HTML tags among these siblings.
        let mut stack: Vec<(String, Style, Option<String>)> = Vec::new();
        for t in tokens {
            let (st, lk) = stack
                .last()
                .map_or((style, link), |(_, s, l)| (*s, l.as_deref()));
            if t.raw.start > pos {
                self.source(pos..t.raw.start, Mode::Visible, st, lk);
            }
            if t.kind == InlineKind::InlineHtml {
                let raw = self.text.slice(t.raw.clone()).to_owned();
                let ex = (self.expanded)(t);
                match classify_tag(&raw) {
                    HtmlTag::Open { name, format } => {
                        self.delimiters(t.raw.clone(), ex, st);
                        let (s, l) = format.apply(st, lk);
                        stack.push((name, s, l));
                    }
                    HtmlTag::Close { name } => {
                        self.delimiters(t.raw.clone(), ex, st);
                        if let Some(i) = stack.iter().rposition(|(n, _, _)| *n == name) {
                            stack.truncate(i);
                        }
                    }
                    HtmlTag::Break if !ex => {
                        self.push(t.raw.clone(), "\n", false, st, None);
                    }
                    HtmlTag::Image(img) if !ex && self.objects => {
                        self.object(t.raw.clone(), st, img);
                    }
                    _ => self.token(t, st, lk),
                }
            } else {
                self.token(t, st, lk);
            }
            pos = pos.max(t.raw.end);
        }
        let (st, lk) = stack
            .last()
            .map_or((style, link), |(_, s, l)| (*s, l.as_deref()));
        if pos < range.end {
            self.source(pos..range.end, Mode::Visible, st, lk);
        }
    }

    fn delimiters(&mut self, range: Range<usize>, expanded: bool, style: Style) {
        if expanded {
            let muted = Style {
                muted: true,
                ..style
            };
            self.source(range, Mode::Visible, muted, None);
        } else {
            self.source(range, Mode::Hidden, style, None);
        }
    }

    fn token(&mut self, t: &InlineToken, style: Style, link: Option<&str>) {
        let open = t.raw.start..t.content.start.max(t.raw.start);
        let close = t.content.end.min(t.raw.end)..t.raw.end;
        let ex = (self.expanded)(t);
        let muted = Style {
            muted: true,
            ..style
        };
        match &t.kind {
            InlineKind::Text => self.source(t.raw.clone(), Mode::Visible, style, link),
            InlineKind::SoftBreak => self.source(t.raw.clone(), Mode::Hidden, style, None),
            InlineKind::HardBreak => {
                let mode = if ex { Mode::Visible } else { Mode::Hidden };
                self.source(t.raw.clone(), mode, muted, None);
            }
            InlineKind::Escape => {
                self.delimiters(open, ex, style);
                self.source(t.content.clone(), Mode::Visible, style, link);
            }
            InlineKind::Entity { decoded } => {
                if ex {
                    self.source(t.raw.clone(), Mode::Visible, style, link);
                } else {
                    self.atom(t.raw.clone(), decoded, style, link);
                }
            }
            InlineKind::Emoji { glyph, .. } => {
                if ex {
                    self.source(t.raw.clone(), Mode::Visible, style, link);
                } else {
                    self.atom(t.raw.clone(), glyph, style, link);
                }
            }
            InlineKind::FootnoteRef { label } => {
                if ex {
                    self.source(t.raw.clone(), Mode::Visible, muted, None);
                } else {
                    let sup = Style { sup: true, ..style };
                    self.atom(t.raw.clone(), label, sup, None);
                }
            }
            InlineKind::Image {
                dest, title, attrs, ..
            } if !ex && self.objects => {
                let alt = self.text.slice(t.content.clone()).to_owned();
                let attr = |name: &str| {
                    attrs
                        .as_ref()
                        .and_then(|a| attr_px(self.text.slice(a.clone()), name))
                };
                let (width, height) = (attr("width"), attr("height"));
                self.object(
                    t.raw.clone(),
                    style,
                    InlineObject::Image {
                        src: dest.clone(),
                        alt,
                        title: (!title.is_empty()).then(|| title.clone()),
                        width,
                        height,
                    },
                );
            }
            InlineKind::InlineMath { .. } if !ex && self.objects => {
                let tex = self.text.slice(t.content.clone()).to_owned();
                self.object(t.raw.clone(), style, InlineObject::Math { tex });
            }
            InlineKind::Image { dest, .. } => {
                if ex {
                    self.delimiters(open, true, style);
                    self.walk(&t.children, t.content.clone(), style, None);
                    self.delimiters(close, true, style);
                } else {
                    let alt = self.text.slice(t.content.clone()).to_owned();
                    let shown = if alt.trim().is_empty() {
                        dest.rsplit(['/', '\\']).next().unwrap_or(dest).to_owned()
                    } else {
                        alt
                    };
                    let shown = if shown.is_empty() {
                        "\u{fffc}".to_owned()
                    } else {
                        shown
                    };
                    let s = Style {
                        italic: true,
                        muted: true,
                        ..style
                    };
                    self.atom(t.raw.clone(), &shown, s, None);
                }
            }
            InlineKind::InlineHtml | InlineKind::HtmlComment => {
                self.source(t.raw.clone(), Mode::Visible, muted, None);
            }
            InlineKind::Code | InlineKind::InlineMath { .. } => {
                let s = Style {
                    code: true,
                    ..style
                };
                self.delimiters(open, ex, style);
                self.source(t.content.clone(), Mode::Visible, s, link);
                self.delimiters(close, ex, style);
            }
            InlineKind::Link { dest, .. } | InlineKind::Autolink { dest } => {
                self.delimiters(open, ex, style);
                if t.children.is_empty() {
                    self.source(t.content.clone(), Mode::Visible, style, Some(dest));
                } else {
                    self.walk(&t.children, t.content.clone(), style, Some(dest));
                }
                self.delimiters(close, ex, style);
            }
            kind => {
                let mut s = style;
                match kind {
                    InlineKind::Emphasis => s.italic = true,
                    InlineKind::Strong => s.bold = true,
                    InlineKind::Strikethrough => s.strike = true,
                    InlineKind::Highlight => s.highlight = true,
                    InlineKind::Underline => s.underline = true,
                    InlineKind::Superscript => s.sup = true,
                    InlineKind::Subscript => s.sub = true,
                    _ => {}
                }
                self.delimiters(open, ex, style);
                self.walk(&t.children, t.content.clone(), s, link);
                self.delimiters(close, ex, style);
            }
        }
    }
}

/// A pixel length from an image attribute block such as `{width=120}`
/// (`px` suffix allowed; percentages are not pixel lengths).
fn attr_px(block: &str, name: &str) -> Option<u32> {
    let inner = block.trim().trim_start_matches('{').trim_end_matches('}');
    inner.split_whitespace().find_map(|kv| {
        let (k, v) = kv.split_once('=')?;
        if k.trim() != name {
            return None;
        }
        let v = v.trim().trim_matches(['"', '\'']);
        v.strip_suffix("px").unwrap_or(v).parse().ok()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;
    use sumi_syntax::{IdAllocator, ParseOptions, SyntaxTree, block_inlines};
    use sumi_text::ScalarIndex;

    fn leaf(src: &str, sel: Option<(usize, usize)>) -> LeafProjection {
        let opts = ParseOptions::default();
        let tree = SyntaxTree::parse(src, &opts, &mut IdAllocator::new(), 0);
        let idx = tree
            .blocks()
            .iter()
            .position(|b| !b.lines.is_empty())
            .expect("leaf");
        let index = ScalarIndex::new(src);
        let tokens = block_inlines(&tree, idx, src, &index, &opts);
        let text = IndexedText::new(src);
        let expanded = move |t: &InlineToken| sel.is_some_and(|(a, b)| touches(t, a, b));
        project(&text, &tree.block(idx).lines, &tokens, &expanded, false)
    }

    fn objects(src: &str, sel: Option<(usize, usize)>) -> LeafProjection {
        let opts = ParseOptions {
            inline_math: true,
            ..ParseOptions::default()
        };
        let tree = SyntaxTree::parse(src, &opts, &mut IdAllocator::new(), 0);
        let idx = tree
            .blocks()
            .iter()
            .position(|b| !b.lines.is_empty())
            .expect("leaf");
        let index = ScalarIndex::new(src);
        let tokens = block_inlines(&tree, idx, src, &index, &opts);
        let text = IndexedText::new(src);
        let expanded = move |t: &InlineToken| sel.is_some_and(|(a, b)| touches(t, a, b));
        project(&text, &tree.block(idx).lines, &tokens, &expanded, true)
    }

    #[test]
    fn collapsed_math_and_images_are_objects() {
        let p = objects("a $x^2$ b ![cat](c.png){width=40}", None);
        assert_eq!(p.text, format!("a {OBJECT} b {OBJECT}"));
        let objs: Vec<_> = p.pieces.iter().filter_map(|x| x.object.clone()).collect();
        assert_eq!(objs[0], InlineObject::Math { tex: "x^2".into() });
        assert!(matches!(
            &objs[1],
            InlineObject::Image { src, alt, width: Some(40), .. } if src == "c.png" && alt == "cat"
        ));
        // The object is one atom: positions inside snap to its edges.
        assert_eq!(p.to_display(4), 2);
        assert_eq!(p.to_doc(2), 2);
        assert_eq!(p.to_doc(2 + OBJECT.len()), 7);
        // The caret inside the formula expands its TeX.
        let p = objects("a $x^2$ b", Some((4, 4)));
        assert_eq!(p.text, "a $x^2$ b");
    }

    #[test]
    fn inline_html_tags_collapse_to_formatting() {
        let p = leaf(
            "a <b>bold</b> <span style=\"color:#ff0000\">red</span>",
            None,
        );
        assert_eq!(p.text, "a bold red");
        assert!(p.pieces.iter().any(|x| x.style.bold && x.display == (2..6)));
        assert!(
            p.pieces
                .iter()
                .any(|x| x.style.color == Some(0xff00_00ff) && &p.text[x.display.clone()] == "red")
        );
        // Forbidden tags stay visible.
        let p = leaf("x <script>y</script>", None);
        assert!(p.text.contains("<script>"), "{:?}", p.text);
        // The caret on a tag shows it.
        let p = leaf("a <b>bold</b>", Some((3, 3)));
        assert_eq!(p.text, "a <b>bold", "only the tag holding the caret shows");
    }

    #[test]
    fn collapsed_strong_hides_delimiters() {
        let p = leaf("a **bold** c", None);
        assert_eq!(p.text, "a bold c");
        // Caret before visible "bold" enters the token content.
        assert_eq!(p.to_doc(2), 4);
        assert_eq!(p.to_display(4), 2);
        assert_eq!(p.to_display(6), 4);
        // Inside the hidden closing delimiter snaps to the content end.
        assert_eq!(p.to_display(9), 6);
        assert!(p.pieces.iter().any(|x| x.style.bold && x.display == (2..6)));
    }

    #[test]
    fn caret_inside_expands_markup() {
        let p = leaf("a **bold** c", Some((5, 5)));
        assert_eq!(p.text, "a **bold** c");
        assert!(
            p.pieces
                .iter()
                .any(|x| x.style.muted && &p.text[x.display.clone()] == "**")
        );
        for d in 0..=12 {
            assert_eq!(p.to_doc(p.to_display(d)), d);
        }
    }

    #[test]
    fn heading_and_soft_break_lines() {
        let p = leaf("# Title *x*", None);
        assert_eq!(p.text, "Title x");
        let p = leaf("> one\n> two", None);
        assert_eq!(p.text, "one\ntwo");
        assert_eq!(p.to_doc(4), 8);
        assert_eq!(p.to_display(8), 4);
    }

    #[test]
    fn atoms_snap_to_edges() {
        let p = leaf("x &amp; :smile: y", None);
        assert_eq!(p.text, "x & 😄 y");
        assert_eq!(p.to_display(3), 2);
        assert_eq!(p.to_display(5), 3);
        assert_eq!(p.to_display(7), 3);
        let p = leaf("x &amp; y", Some((4, 4)));
        assert_eq!(p.text, "x &amp; y");
    }

    #[test]
    fn link_collapses_to_text() {
        let p = leaf("see [site](https://e.com) now", None);
        assert_eq!(p.text, "see site now");
        let piece = p.pieces.iter().find(|x| x.link.is_some()).expect("link");
        assert_eq!(&p.text[piece.display.clone()], "site");
        assert_eq!(piece.link.as_deref(), Some("https://e.com"));
    }

    #[test]
    fn code_and_escape() {
        let p = leaf(r"a `c*d` \*e", None);
        assert_eq!(p.text, "a c*d *e");
        assert!(p.pieces.iter().any(|x| x.style.code));
    }
}
