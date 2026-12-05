//! Export document model: the semantic structure of a snapshot with the
//! editing interface removed (`docs/design/export.md#html-construction`).
//!
//! Both HTML construction and the paged layout consume this model, so every
//! output uses the same anchors, footnote numbering and render results.

use std::collections::HashMap;

use sumi_document::outline::anchor_slug;
use sumi_syntax::{
    Align, BlockKind, CalloutKind, InlineKind, InlineToken, SyntaxTree, block_inlines,
    normalize_label, visible_text,
};
use sumi_text::ScalarIndex;

use crate::snapshot::{
    ExportSnapshot, HighlightSpan, HtmlNode, MathRequest, RenderProvider, Rendered, RenderedSvg,
    slice,
};

/// A block of the export model.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Block {
    Heading {
        level: u8,
        anchor: String,
        content: Vec<Inline>,
    },
    Paragraph(Vec<Inline>),
    Quote(Vec<Block>),
    Callout {
        kind: CalloutKind,
        content: Vec<Block>,
    },
    List {
        ordered: bool,
        start: u64,
        tight: bool,
        items: Vec<ListItem>,
    },
    Code {
        lang: String,
        text: String,
        highlight: Option<Vec<HighlightSpan>>,
    },
    Math {
        tex: String,
        rendered: Rendered<RenderedSvg>,
    },
    Diagram {
        lang: String,
        source: String,
        rendered: Rendered<RenderedSvg>,
    },
    Table {
        aligns: Vec<Align>,
        header: Vec<Vec<Inline>>,
        rows: Vec<Vec<Vec<Inline>>>,
    },
    Html {
        source: String,
        nodes: Option<Vec<HtmlNode>>,
    },
    Rule,
    Toc,
}

/// A list item.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ListItem {
    pub task: Option<bool>,
    pub blocks: Vec<Block>,
}

/// Inline content.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Inline {
    Text(String),
    Code(String),
    SoftBreak,
    HardBreak,
    Emph(Vec<Inline>),
    Strong(Vec<Inline>),
    Strike(Vec<Inline>),
    Highlight(Vec<Inline>),
    Sub(Vec<Inline>),
    Sup(Vec<Inline>),
    Underline(Vec<Inline>),
    Link {
        dest: String,
        title: String,
        content: Vec<Inline>,
    },
    Image {
        dest: String,
        title: String,
        alt: String,
    },
    Math {
        tex: String,
        rendered: Rendered<RenderedSvg>,
    },
    FootnoteRef {
        number: usize,
    },
    Html(String),
}

/// A heading entry (outline, bookmarks, TOC).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HeadingRef {
    pub level: u8,
    pub anchor: String,
    pub text: String,
}

/// A footnote definition with its display number.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Footnote {
    pub number: usize,
    pub blocks: Vec<Block>,
}

/// A diagnostic collected while building an export (render failures and
/// missing resources); listed to the user, never silently dropped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportDiagnostic {
    /// Stable code: `math_failed`, `math_missing`, `diagram_failed`,
    /// `diagram_missing`, `html_unrendered`, `image_failed`, `svg_invalid`.
    pub code: &'static str,
    /// Detail (source excerpt or error message).
    pub detail: String,
}

/// The export model of one snapshot.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct IrDocument {
    pub title: String,
    pub blocks: Vec<Block>,
    pub footnotes: Vec<Footnote>,
    pub headings: Vec<HeadingRef>,
    pub diagnostics: Vec<ExportDiagnostic>,
}

/// Options that shape the model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct IrOptions {
    /// Keep single line breaks (soft breaks become line breaks) on
    /// export/print (Preferences, on by default).
    pub preserve_single_newline: bool,
}

struct Builder<'a> {
    text: &'a str,
    tree: &'a SyntaxTree,
    index: ScalarIndex<'a>,
    snapshot: &'a ExportSnapshot,
    provider: &'a dyn RenderProvider,
    opts: IrOptions,
    anchors: HashMap<String, usize>,
    headings: Vec<HeadingRef>,
    footnote_numbers: HashMap<String, usize>,
    footnote_defs: HashMap<String, usize>,
    diagnostics: Vec<ExportDiagnostic>,
}

/// Builds the export model of `snapshot`.
pub(crate) fn build(
    snapshot: &ExportSnapshot,
    provider: &dyn RenderProvider,
    opts: IrOptions,
) -> IrDocument {
    let text = snapshot.text.as_str();
    let tree = &snapshot.tree;
    let mut b = Builder {
        text,
        tree,
        index: ScalarIndex::new(text),
        snapshot,
        provider,
        opts,
        anchors: HashMap::new(),
        headings: Vec::new(),
        footnote_numbers: HashMap::new(),
        footnote_defs: HashMap::new(),
        diagnostics: Vec::new(),
    };
    for (i, blk) in tree.blocks().iter().enumerate() {
        if blk.kind == BlockKind::FootnoteDef {
            let label = normalize_label(slice(text, blk.aux.clone()));
            b.footnote_defs.entry(label).or_insert(i);
        }
    }
    let roots: Vec<usize> = tree
        .roots()
        .iter()
        .copied()
        .filter(|&i| tree.block(i).kind != BlockKind::FootnoteDef)
        .collect();
    let blocks = b.blocks(&roots);
    // Footnotes: numbered by first reference, unreferenced definitions after.
    let mut defs: Vec<(String, usize)> = b
        .footnote_defs
        .iter()
        .map(|(k, v)| (k.clone(), *v))
        .collect();
    defs.sort_by_key(|(_, i)| *i);
    for (label, _) in &defs {
        if !b.footnote_numbers.contains_key(label) {
            let n = b.footnote_numbers.len() + 1;
            b.footnote_numbers.insert(label.clone(), n);
        }
    }
    let mut footnotes = Vec::new();
    for (label, idx) in defs {
        let number = b.footnote_numbers.get(&label).copied().unwrap_or(0);
        let children = tree.block(idx).children.clone();
        let blocks = b.blocks(&children);
        footnotes.push(Footnote { number, blocks });
    }
    footnotes.sort_by_key(|f| f.number);
    IrDocument {
        title: snapshot.title(),
        blocks,
        footnotes,
        headings: b.headings,
        diagnostics: b.diagnostics,
    }
}

impl Builder<'_> {
    fn src(&self, r: std::ops::Range<usize>) -> String {
        slice(self.text, r).to_owned()
    }

    fn lines(&self, idx: usize) -> String {
        let b = self.tree.block(idx);
        b.lines
            .iter()
            .map(|r| self.src(r.clone()))
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn blocks(&mut self, idxs: &[usize]) -> Vec<Block> {
        idxs.iter().filter_map(|&i| self.block(i)).collect()
    }

    fn inlines_of(&mut self, idx: usize) -> Vec<Inline> {
        let tokens = block_inlines(self.tree, idx, self.text, &self.index, &self.snapshot.parse);
        self.inlines(&tokens)
    }

    fn block(&mut self, idx: usize) -> Option<Block> {
        let blk = self.tree.block(idx).clone();
        Some(match &blk.kind {
            BlockKind::Paragraph => Block::Paragraph(self.inlines_of(idx)),
            BlockKind::Heading { level, .. } => {
                let tokens =
                    block_inlines(self.tree, idx, self.text, &self.index, &self.snapshot.parse);
                let visible = visible_text(&tokens, &|r| slice(self.text, r).to_owned());
                let base = anchor_slug(&visible);
                let anchor = match self.anchors.get_mut(&base) {
                    Some(n) => {
                        *n += 1;
                        format!("{base}-{n}")
                    }
                    None => {
                        self.anchors.insert(base.clone(), 0);
                        base
                    }
                };
                self.headings.push(HeadingRef {
                    level: *level,
                    anchor: anchor.clone(),
                    text: visible.trim().to_owned(),
                });
                Block::Heading {
                    level: *level,
                    anchor,
                    content: self.inlines(&tokens),
                }
            }
            BlockKind::BlockQuote => Block::Quote(self.blocks(&blk.children)),
            BlockKind::Callout(kind) => Block::Callout {
                kind: *kind,
                content: self.blocks(&blk.children),
            },
            BlockKind::List {
                ordered,
                start,
                tight,
                ..
            } => {
                let items = blk
                    .children
                    .iter()
                    .map(|&c| {
                        let item = self.tree.block(c).clone();
                        let task = match item.kind {
                            BlockKind::ListItem { task } => task,
                            _ => None,
                        };
                        ListItem {
                            task,
                            blocks: self.blocks(&item.children),
                        }
                    })
                    .collect();
                Block::List {
                    ordered: *ordered,
                    start: *start,
                    tight: *tight,
                    items,
                }
            }
            BlockKind::ListItem { .. } => Block::Quote(self.blocks(&blk.children)),
            BlockKind::CodeFence { .. } | BlockKind::IndentedCode => {
                let info = self.src(blk.aux.clone());
                let lang = info.split_whitespace().next().unwrap_or("").to_owned();
                let code = self.lines(idx);
                if !lang.is_empty()
                    && sumi_render::diagram::DiagramLanguage::from_fence_info(&lang).is_some()
                {
                    let rendered = self.provider.diagram(&lang, &code);
                    self.note(&rendered, "diagram", &code);
                    return Some(Block::Diagram {
                        lang,
                        source: code,
                        rendered,
                    });
                }
                if lang.eq_ignore_ascii_case("math") {
                    let rendered = self.provider.math(&MathRequest {
                        tex: &code,
                        display: true,
                        range: (blk.range.start, blk.range.end),
                    });
                    self.note(&rendered, "math", &code);
                    return Some(Block::Math {
                        tex: code,
                        rendered,
                    });
                }
                let highlight = if lang.is_empty() {
                    None
                } else {
                    self.provider.highlight(&lang, &code)
                };
                Block::Code {
                    lang,
                    text: code,
                    highlight,
                }
            }
            BlockKind::MathBlock { .. } => {
                let tex = self.lines(idx);
                let rendered = self.provider.math(&MathRequest {
                    tex: &tex,
                    display: true,
                    range: (blk.range.start, blk.range.end),
                });
                self.note(&rendered, "math", &tex);
                Block::Math { tex, rendered }
            }
            BlockKind::Table { aligns } => {
                let mut header = Vec::new();
                let mut rows = Vec::new();
                for &r in &blk.children {
                    let row = self.tree.block(r).clone();
                    let cells: Vec<Vec<Inline>> =
                        row.children.iter().map(|&c| self.inlines_of(c)).collect();
                    match row.kind {
                        BlockKind::TableRow { header: true } => header = cells,
                        _ => rows.push(cells),
                    }
                }
                Block::Table {
                    aligns: aligns.clone(),
                    header,
                    rows,
                }
            }
            BlockKind::HtmlBlock => {
                let source = self.lines(idx);
                let nodes = self.provider.html(&source);
                if nodes.is_none() {
                    self.diagnostics.push(ExportDiagnostic {
                        code: "html_unrendered",
                        detail: excerpt(&source),
                    });
                }
                Block::Html { source, nodes }
            }
            BlockKind::ThematicBreak => Block::Rule,
            BlockKind::Toc => Block::Toc,
            BlockKind::FrontMatter
            | BlockKind::LinkRefDef
            | BlockKind::FootnoteDef
            | BlockKind::TableRow { .. }
            | BlockKind::TableCell { .. } => return None,
        })
    }

    fn note(&mut self, r: &Rendered<RenderedSvg>, what: &str, source: &str) {
        let code = match (r, what) {
            (Rendered::Ready(_), _) => return,
            (Rendered::Failed(_), "math") => "math_failed",
            (Rendered::Missing, "math") => "math_missing",
            (Rendered::Failed(_), _) => "diagram_failed",
            (Rendered::Missing, _) => "diagram_missing",
        };
        let detail = match r {
            Rendered::Failed(m) => format!("{}: {m}", excerpt(source)),
            _ => excerpt(source),
        };
        self.diagnostics.push(ExportDiagnostic { code, detail });
    }

    fn inlines(&mut self, tokens: &[InlineToken]) -> Vec<Inline> {
        let mut out = Vec::new();
        for t in tokens {
            let inline = match &t.kind {
                InlineKind::Text => Inline::Text(self.src(t.raw.clone())),
                InlineKind::Escape => Inline::Text(self.src(t.content.clone())),
                InlineKind::Entity { decoded } => Inline::Text(decoded.clone()),
                InlineKind::SoftBreak => {
                    if self.opts.preserve_single_newline {
                        Inline::HardBreak
                    } else {
                        Inline::SoftBreak
                    }
                }
                InlineKind::HardBreak => Inline::HardBreak,
                InlineKind::Emphasis => Inline::Emph(self.inlines(&t.children)),
                InlineKind::Strong => Inline::Strong(self.inlines(&t.children)),
                InlineKind::Strikethrough => Inline::Strike(self.inlines(&t.children)),
                InlineKind::Highlight => Inline::Highlight(self.inlines(&t.children)),
                InlineKind::Subscript => Inline::Sub(self.inlines(&t.children)),
                InlineKind::Superscript => Inline::Sup(self.inlines(&t.children)),
                InlineKind::Underline => Inline::Underline(self.inlines(&t.children)),
                InlineKind::Code => Inline::Code(self.src(t.content.clone())),
                InlineKind::InlineMath { .. } => {
                    let tex = self.src(t.content.clone());
                    let rendered = self.provider.math(&MathRequest {
                        tex: &tex,
                        display: false,
                        range: (t.raw.start, t.raw.end),
                    });
                    self.note(&rendered, "math", &tex);
                    Inline::Math { tex, rendered }
                }
                InlineKind::Link { dest, title, .. } => Inline::Link {
                    dest: dest.clone(),
                    title: title.clone(),
                    content: self.inlines(&t.children),
                },
                InlineKind::Image { dest, title, .. } => Inline::Image {
                    dest: dest.clone(),
                    title: title.clone(),
                    alt: visible_text(&t.children, &|r| slice(self.text, r).to_owned()),
                },
                InlineKind::Autolink { dest } => Inline::Link {
                    dest: dest.clone(),
                    title: String::new(),
                    content: vec![Inline::Text(self.src(t.raw.clone()))],
                },
                InlineKind::Emoji { glyph, .. } => Inline::Text((*glyph).to_owned()),
                InlineKind::FootnoteRef { label } => {
                    let key = normalize_label(label);
                    if self.footnote_defs.contains_key(&key) {
                        let n = self.footnote_numbers.len() + 1;
                        let number = *self.footnote_numbers.entry(key).or_insert(n);
                        Inline::FootnoteRef { number }
                    } else {
                        // Undefined footnotes stay literal text.
                        Inline::Text(self.src(t.raw.clone()))
                    }
                }
                InlineKind::InlineHtml => Inline::Html(self.src(t.raw.clone())),
                InlineKind::HtmlComment => continue,
            };
            // Merge adjacent text for compact output.
            if let (Some(Inline::Text(prev)), Inline::Text(s)) = (out.last_mut(), &inline) {
                prev.push_str(s);
            } else {
                out.push(inline);
            }
        }
        out
    }
}

fn excerpt(s: &str) -> String {
    let mut e: String = s.chars().take(60).collect();
    if s.chars().count() > 60 {
        e.push('…');
    }
    e
}

/// Plain text of inline content (alt text, bookmarks, Pandoc fallbacks).
pub(crate) fn plain_text(inlines: &[Inline]) -> String {
    let mut out = String::new();
    for i in inlines {
        match i {
            Inline::Text(s) | Inline::Code(s) => out.push_str(s),
            Inline::SoftBreak => out.push(' '),
            Inline::HardBreak => out.push('\n'),
            Inline::Emph(c)
            | Inline::Strong(c)
            | Inline::Strike(c)
            | Inline::Highlight(c)
            | Inline::Sub(c)
            | Inline::Sup(c)
            | Inline::Underline(c)
            | Inline::Link { content: c, .. } => out.push_str(&plain_text(c)),
            Inline::Image { alt, .. } => out.push_str(alt),
            Inline::Math { tex, .. } => out.push_str(tex),
            Inline::FootnoteRef { number } => out.push_str(&number.to_string()),
            Inline::Html(_) => {}
        }
    }
    out
}

/// The highest (smallest) heading level present.
pub(crate) fn top_level(headings: &[HeadingRef]) -> Option<u8> {
    headings.iter().map(|h| h.level).min()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::snapshot::NoRender;
    use pretty_assertions::assert_eq;
    use sumi_syntax::ParseOptions;

    pub(crate) fn snap(text: &str) -> ExportSnapshot {
        let parse = ParseOptions {
            inline_math: true,
            highlight: true,
            subscript: true,
            superscript: true,
            callouts: true,
            ..ParseOptions::default()
        };
        ExportSnapshot::parse(text, None, parse)
    }

    pub(crate) fn ir(text: &str) -> IrDocument {
        build(
            &snap(text),
            &NoRender,
            IrOptions {
                preserve_single_newline: true,
            },
        )
    }

    #[test]
    fn v47_semantics() {
        let d = ir("# A\n\n**B**");
        assert_eq!(
            d.blocks,
            vec![
                Block::Heading {
                    level: 1,
                    anchor: "a".into(),
                    content: vec![Inline::Text("A".into())]
                },
                Block::Paragraph(vec![Inline::Strong(vec![Inline::Text("B".into())])]),
            ]
        );
    }

    #[test]
    fn anchors_dedupe_and_footnotes_number_by_reference() {
        let d = ir("# A\n\n# A\n\nx[^b] y[^a] z[^b] w[^none]\n\n[^a]: first\n[^b]: second\n");
        let anchors: Vec<&str> = d.headings.iter().map(|h| h.anchor.as_str()).collect();
        assert_eq!(anchors, ["a", "a-1"]);
        let Block::Paragraph(p) = &d.blocks[2] else {
            panic!("{:?}", d.blocks)
        };
        let refs: Vec<usize> = p
            .iter()
            .filter_map(|i| match i {
                Inline::FootnoteRef { number } => Some(*number),
                _ => None,
            })
            .collect();
        assert_eq!(refs, [1, 2, 1]);
        assert!(plain_text(p).contains("[^none]"));
        assert_eq!(d.footnotes.len(), 2);
        assert_eq!(
            d.footnotes[0].blocks,
            vec![Block::Paragraph(vec![Inline::Text("second".into())])]
        );
    }

    #[test]
    fn missing_renders_are_diagnosed_not_dropped() {
        let d = ir("$x^2$\n\n$$\n\\frac{1}{2}\n$$\n\n```mermaid\ngraph LR\n```\n\n<div>h</div>\n");
        let codes: Vec<&str> = d.diagnostics.iter().map(|x| x.code).collect();
        assert_eq!(
            codes,
            [
                "math_missing",
                "math_missing",
                "diagram_missing",
                "html_unrendered"
            ]
        );
        assert!(matches!(&d.blocks[1], Block::Math { tex, .. } if tex == "\\frac{1}{2}"));
        assert!(matches!(&d.blocks[2], Block::Diagram { lang, .. } if lang == "mermaid"));
    }

    #[test]
    fn soft_breaks_follow_the_preference() {
        let d = ir("a\nb");
        assert_eq!(
            d.blocks,
            vec![Block::Paragraph(vec![
                Inline::Text("a".into()),
                Inline::HardBreak,
                Inline::Text("b".into())
            ])]
        );
        let d = build(
            &snap("a\nb"),
            &NoRender,
            IrOptions {
                preserve_single_newline: false,
            },
        );
        assert!(matches!(&d.blocks[0], Block::Paragraph(p) if p[1] == Inline::SoftBreak));
    }
}
