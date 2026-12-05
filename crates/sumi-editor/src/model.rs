//! The Live Preview view model: the syntax tree turned into presentable
//! blocks whose text leaves carry projections (`docs/design/rendering.md`,
//! `docs/architecture.md#editing-surfaces`). Pure data, built per document
//! revision, expansion state and composition, and tested headlessly.

// A leaf without content lines still owns one empty line range.
#![allow(clippy::single_range_in_vec_init)]

use crate::projection::{LeafProjection, Piece, Style, project, touches};
use std::collections::BTreeMap;
use std::ops::Range;
use sumi_document::Document;
use sumi_render::code::{DiagramKind, FenceKind, FenceOptions, classify_fence};
use sumi_render::diagram::DiagramLanguage;
use sumi_syntax::{Align, BlockKind, CalloutKind, InlineToken, block_inlines};
use sumi_text::ScalarIndex;

/// What a derived block is rendered as (`docs/design/rendering.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Derived {
    /// Block math (`$$`, `\[…\]`, or a `math` fence when enabled).
    Math,
    /// A diagram fence (when diagrams are enabled).
    Diagram(DiagramLanguage),
    /// A raw HTML block.
    Html,
}

/// How the model presents derived content.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ModelOptions {
    /// Which fences leave the code renderer.
    pub fence: FenceOptions,
    /// Collapsed images and inline math become objects, and math, diagram
    /// and HTML blocks are drawn by their renderers.
    pub objects: bool,
}

/// Presentation of a text leaf.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LeafKind {
    /// Paragraph (also the synthetic empty paragraph at a blank caret line).
    Paragraph,
    /// ATX or setext heading.
    Heading(u8),
    /// Literal block shown as code: fenced/indented code, math, HTML, front
    /// matter, link reference definitions.
    Code {
        /// Language label of the block, if any.
        lang: Option<String>,
    },
}

/// A presentable block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VBlock {
    /// A text leaf; its projection is in [`ViewModel::leaves`] under `key`.
    Leaf {
        /// Leaf key (document node identity).
        key: u64,
        /// Presentation.
        kind: LeafKind,
    },
    /// Block quote or footnote definition.
    Quote(Vec<VBlock>),
    /// GitHub-style callout.
    Callout(CalloutKind, Vec<VBlock>),
    /// List.
    List {
        /// Ordered list.
        ordered: bool,
        /// First number.
        start: u64,
        /// Items: task state and children.
        items: Vec<(Option<bool>, Vec<VBlock>)>,
    },
    /// Table: rows of cell leaf keys, the header row first.
    Table {
        /// Column alignments.
        aligns: Vec<Align>,
        /// Rows of cell keys.
        rows: Vec<Vec<u64>>,
    },
    /// Thematic break.
    Rule,
    /// A block drawn by a derived renderer. Its source is the leaf `key`
    /// (shown as code while `source` is set: the selection is inside).
    Rendered {
        /// Leaf key of the source (the block's node identity).
        key: u64,
        /// Renderer.
        derived: Derived,
        /// The selection is inside: show the source above the preview.
        source: bool,
    },
}

/// A leaf entry: its projection and presentation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Leaf {
    /// Display text and mapping.
    pub projection: LeafProjection,
    /// Presentation.
    pub kind: LeafKind,
}

/// An in-progress IME composition shown at the caret, not yet in the text
/// (`docs/design/editing.md#ime-composition`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Composition {
    /// Candidate text.
    pub text: String,
    /// Selected range inside `text` (bytes).
    pub selected: Range<usize>,
}

/// Key of the synthetic empty paragraph shown where the caret sits on blank
/// lines between blocks.
pub const BLANK_KEY: u64 = u64::MAX;

/// The view model of one Live Preview render.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ViewModel {
    /// Root blocks in document order.
    pub blocks: Vec<VBlock>,
    /// Leaves by key.
    pub leaves: BTreeMap<u64, Leaf>,
    /// Leaf keys in document order.
    pub order: Vec<u64>,
}

impl ViewModel {
    /// Builds the model. `expansion` is the selection driving markup
    /// expansion (`None` keeps everything collapsed, e.g. read-only mode);
    /// `caret` places the synthetic blank paragraph.
    #[must_use]
    pub fn build(
        doc: &Document,
        expansion: Option<(usize, usize)>,
        caret: usize,
        composition: Option<&Composition>,
    ) -> Self {
        Self::build_with(doc, expansion, caret, composition, ModelOptions::default())
    }

    /// Like [`Self::build`], with derived presentation options.
    #[must_use]
    pub fn build_with(
        doc: &Document,
        expansion: Option<(usize, usize)>,
        caret: usize,
        composition: Option<&Composition>,
        options: ModelOptions,
    ) -> Self {
        let text = doc.text();
        let index = ScalarIndex::new(text);
        let tree = doc.tree();
        let opts = &doc.settings().parse;
        let mut b = Build {
            doc,
            index: &index,
            model: ViewModel::default(),
            expansion,
            options,
        };
        let mut blocks = Vec::new();
        for &root in tree.roots() {
            if let Some(v) = b.block(root, opts) {
                blocks.push(v);
            }
        }
        let mut model = b.model;
        model.blocks = blocks;
        model.insert_blank(doc, caret);
        if let Some(c) = composition {
            model.insert_composition(caret, c);
        }
        model
    }

    /// The leaf containing `pos`, or the nearest leaf.
    #[must_use]
    pub fn leaf_at(&self, pos: usize) -> Option<u64> {
        let mut best: Option<(usize, u64)> = None;
        for &k in &self.order {
            let r = &self.leaves[&k].projection.doc_range;
            if r.start <= pos && pos <= r.end {
                return Some(k);
            }
            let d = if pos < r.start {
                r.start - pos
            } else {
                pos - r.end
            };
            if best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, k));
            }
        }
        best.map(|(_, k)| k)
    }

    /// The leaf before/after `key` in document order.
    #[must_use]
    pub fn neighbor(&self, key: u64, forward: bool) -> Option<u64> {
        let i = self.order.iter().position(|&k| k == key)?;
        if forward {
            self.order.get(i + 1).copied()
        } else {
            i.checked_sub(1).and_then(|j| self.order.get(j).copied())
        }
    }

    /// Display ranges per leaf covering the document range `sel`.
    #[must_use]
    pub fn selection_ranges(&self, sel: Range<usize>) -> Vec<(u64, Range<usize>)> {
        let mut out = Vec::new();
        if sel.is_empty() {
            return out;
        }
        for &k in &self.order {
            let p = &self.leaves[&k].projection;
            let a = sel.start.max(p.doc_range.start);
            let b = sel.end.min(p.doc_range.end);
            if a < b {
                out.push((k, p.display_range(a..b)));
            } else if a == b && p.doc_range.is_empty() && sel.start <= a && a < sel.end {
                out.push((k, 0..0));
            }
        }
        out
    }

    /// Display ranges of many sorted, non-overlapping document ranges (find
    /// highlights), in one sweep over the leaves.
    #[must_use]
    pub fn ranges_in_leaves(&self, ranges: &[Range<usize>]) -> Vec<(u64, Range<usize>)> {
        let mut out = Vec::new();
        let mut first = 0;
        for &k in &self.order {
            let p = &self.leaves[&k].projection;
            while first < ranges.len() && ranges[first].end <= p.doc_range.start {
                first += 1;
            }
            for r in &ranges[first..] {
                if r.start >= p.doc_range.end {
                    break;
                }
                let a = r.start.max(p.doc_range.start);
                let b = r.end.min(p.doc_range.end);
                if a < b {
                    out.push((k, p.display_range(a..b)));
                }
            }
        }
        out
    }

    fn insert_blank(&mut self, doc: &Document, caret: usize) {
        let inside = self.order.iter().any(|k| {
            let r = &self.leaves[k].projection.doc_range;
            r.start <= caret && caret <= r.end
        });
        if inside {
            return;
        }
        let text = doc.indexed();
        let ls = text.line_start(caret);
        let le = text.line_end(caret);
        let blank = text.slice(ls..le).trim().is_empty();
        if !blank && !self.order.is_empty() {
            return;
        }
        let projection = LeafProjection {
            text: String::new(),
            pieces: vec![Piece {
                display: 0..0,
                doc: caret..caret,
                linear: true,
                style: Style::default(),
                link: None,
                object: None,
            }],
            doc_range: caret..caret,
        };
        let pos = self
            .order
            .iter()
            .position(|k| self.leaves[k].projection.doc_range.start > caret)
            .unwrap_or(self.order.len());
        self.order.insert(pos, BLANK_KEY);
        self.leaves.insert(
            BLANK_KEY,
            Leaf {
                projection,
                kind: LeafKind::Paragraph,
            },
        );
        // Place the blank paragraph among the root blocks.
        let root_pos = self
            .blocks
            .iter()
            .position(|b| {
                first_key(b).is_some_and(|k| self.leaves[&k].projection.doc_range.start > caret)
            })
            .unwrap_or(self.blocks.len());
        self.blocks.insert(
            root_pos,
            VBlock::Leaf {
                key: BLANK_KEY,
                kind: LeafKind::Paragraph,
            },
        );
    }

    fn insert_composition(&mut self, caret: usize, c: &Composition) {
        let Some(key) = self.leaf_at(caret) else {
            return;
        };
        let Some(leaf) = self.leaves.get_mut(&key) else {
            return;
        };
        let p = &mut leaf.projection;
        let at = p.to_display(caret);
        let len = c.text.len();
        p.text.insert_str(at, &c.text);
        let mut inserted = false;
        let mut pieces = Vec::with_capacity(p.pieces.len() + 1);
        for mut piece in p.pieces.drain(..) {
            if !inserted && piece.display.start >= at && piece.doc.start >= caret {
                pieces.push(composition_piece(at, len, caret));
                inserted = true;
            }
            if piece.display.start >= at && (inserted || piece.display.start > at) {
                piece.display = piece.display.start + len..piece.display.end + len;
            } else if piece.display.end > at {
                // Split a linear piece around the insertion point.
                let head_doc = piece.doc.start + p.text[piece.display.start..at].chars().count();
                let mut head = piece.clone();
                head.display.end = at;
                head.doc.end = head_doc;
                pieces.push(head);
                pieces.push(composition_piece(at, len, caret));
                inserted = true;
                piece.display = at + len..piece.display.end + len;
                piece.doc.start = head_doc;
            }
            pieces.push(piece);
        }
        if !inserted {
            pieces.push(composition_piece(at, len, caret));
        }
        p.pieces = pieces;
    }
}

fn composition_piece(at: usize, len: usize, caret: usize) -> Piece {
    Piece {
        display: at..at + len,
        doc: caret..caret,
        linear: false,
        style: Style {
            underline: true,
            ..Style::default()
        },
        link: None,
        object: None,
    }
}

pub(crate) fn first_key(b: &VBlock) -> Option<u64> {
    match b {
        VBlock::Leaf { key, .. } | VBlock::Rendered { key, .. } => Some(*key),
        VBlock::Quote(c) | VBlock::Callout(_, c) => c.iter().find_map(first_key),
        VBlock::List { items, .. } => items.iter().flat_map(|(_, c)| c).find_map(first_key),
        VBlock::Table { rows, .. } => rows.first().and_then(|r| r.first()).copied(),
        VBlock::Rule => None,
    }
}

struct Build<'a> {
    doc: &'a Document,
    index: &'a ScalarIndex<'a>,
    model: ViewModel,
    expansion: Option<(usize, usize)>,
    options: ModelOptions,
}

impl Build<'_> {
    /// Whether the selection driving expansion touches `range`.
    fn selected(&self, range: &Range<usize>) -> bool {
        self.expansion
            .is_some_and(|(a, b)| a <= range.end && range.start <= b)
    }

    /// A derived block: its source leaf, shown while selected.
    fn rendered(&mut self, idx: usize, derived: Derived, lang: Option<&str>) -> VBlock {
        let block = self.doc.tree().block(idx).clone();
        let kind = LeafKind::Code {
            lang: lang.map(str::to_owned),
        };
        let lines = if block.lines.is_empty() {
            let at = if block.marker.is_empty() {
                block.range.start
            } else {
                block.marker.end
            };
            vec![at..at]
        } else {
            block.lines.clone()
        };
        let key = self.leaf(idx, kind.clone(), &[], &lines);
        if !self.options.objects {
            return VBlock::Leaf { key, kind };
        }
        VBlock::Rendered {
            key,
            derived,
            source: self.selected(&block.range),
        }
    }

    fn leaf(
        &mut self,
        idx: usize,
        kind: LeafKind,
        tokens: &[InlineToken],
        lines: &[Range<usize>],
    ) -> u64 {
        let key = self.doc.tree().block(idx).id.0;
        let range = lines.first().map_or(0, |l| l.start)..lines.last().map_or(0, |l| l.end);
        let exp = self
            .expansion
            .filter(|&(a, b)| a <= range.end && range.start <= b);
        let expanded = move |t: &InlineToken| exp.is_some_and(|(a, b)| touches(t, a, b));
        let projection = project(
            self.doc.indexed(),
            lines,
            tokens,
            &expanded,
            self.options.objects,
        );
        self.model.order.push(key);
        self.model.leaves.insert(
            key,
            Leaf {
                projection,
                kind: kind.clone(),
            },
        );
        key
    }

    fn children(&mut self, idx: usize, opts: &sumi_syntax::ParseOptions) -> Vec<VBlock> {
        let children = self.doc.tree().block(idx).children.clone();
        children
            .into_iter()
            .filter_map(|c| self.block(c, opts))
            .collect()
    }

    fn block(&mut self, idx: usize, opts: &sumi_syntax::ParseOptions) -> Option<VBlock> {
        let tree = self.doc.tree();
        let block = tree.block(idx).clone();
        let text = self.doc.text();
        let inl = |b: &Self| block_inlines(tree, idx, text, b.index, opts);
        let code = |lang: Option<String>| LeafKind::Code { lang };
        Some(match &block.kind {
            BlockKind::Paragraph | BlockKind::Toc => {
                let tokens = inl(self);
                let key = self.leaf(idx, LeafKind::Paragraph, &tokens, &block.lines);
                VBlock::Leaf {
                    key,
                    kind: LeafKind::Paragraph,
                }
            }
            BlockKind::Heading { level, .. } => {
                let tokens = inl(self);
                let kind = LeafKind::Heading(*level);
                let lines = if block.lines.is_empty() {
                    vec![block.marker.end..block.marker.end]
                } else {
                    block.lines.clone()
                };
                let key = self.leaf(idx, kind.clone(), &tokens, &lines);
                VBlock::Leaf { key, kind }
            }
            BlockKind::CodeFence { .. } | BlockKind::IndentedCode => {
                let info = if block.aux.is_empty() {
                    String::new()
                } else {
                    self.doc
                        .indexed()
                        .slice(block.aux.clone())
                        .trim()
                        .to_owned()
                };
                let lang = info.split_whitespace().next().map(str::to_owned);
                if matches!(block.kind, BlockKind::CodeFence { .. }) {
                    match classify_fence(&info, self.options.fence) {
                        FenceKind::Diagram(kind) => {
                            let language = match kind {
                                DiagramKind::Mermaid => DiagramLanguage::Mermaid,
                                DiagramKind::Sequence => DiagramLanguage::Sequence,
                                DiagramKind::Flow => DiagramLanguage::Flow,
                            };
                            return Some(self.rendered(
                                idx,
                                Derived::Diagram(language),
                                lang.as_deref(),
                            ));
                        }
                        FenceKind::Math => {
                            return Some(self.rendered(idx, Derived::Math, Some("latex")));
                        }
                        FenceKind::Code(_) => {}
                    }
                }
                let kind = code(lang);
                let lines = if block.lines.is_empty() {
                    let at = block.marker.end;
                    vec![at..at]
                } else {
                    block.lines.clone()
                };
                let key = self.leaf(idx, kind.clone(), &[], &lines);
                VBlock::Leaf { key, kind }
            }
            BlockKind::MathBlock { .. } => self.rendered(idx, Derived::Math, Some("latex")),
            BlockKind::HtmlBlock => self.rendered(idx, Derived::Html, Some("html")),
            BlockKind::FrontMatter | BlockKind::LinkRefDef => {
                let lang = match block.kind {
                    BlockKind::FrontMatter => Some("yaml"),
                    _ => None,
                };
                let kind = code(lang.map(str::to_owned));
                let lines = if block.lines.is_empty() {
                    vec![block.range.start..block.range.start]
                } else {
                    block.lines.clone()
                };
                let key = self.leaf(idx, kind.clone(), &[], &lines);
                VBlock::Leaf { key, kind }
            }
            BlockKind::BlockQuote | BlockKind::FootnoteDef => {
                VBlock::Quote(self.children(idx, opts))
            }
            BlockKind::Callout(kind) => VBlock::Callout(*kind, self.children(idx, opts)),
            BlockKind::List { ordered, start, .. } => {
                let mut items = Vec::new();
                for item in block.children.clone() {
                    let task = match tree.block(item).kind {
                        BlockKind::ListItem { task } => task,
                        _ => None,
                    };
                    let children = self.children(item, opts);
                    items.push((task, children));
                }
                VBlock::List {
                    ordered: *ordered,
                    start: *start,
                    items,
                }
            }
            BlockKind::ListItem { .. } => VBlock::Quote(self.children(idx, opts)),
            BlockKind::Table { aligns } => {
                let mut rows = Vec::new();
                for row in block.children.clone() {
                    let mut cells = Vec::new();
                    for cell in tree.block(row).children.clone() {
                        let tokens = block_inlines(tree, cell, text, self.index, opts);
                        let lines = tree.block(cell).lines.clone();
                        cells.push(self.leaf(cell, LeafKind::Paragraph, &tokens, &lines));
                    }
                    rows.push(cells);
                }
                VBlock::Table {
                    aligns: aligns.clone(),
                    rows,
                }
            }
            BlockKind::TableRow { .. } | BlockKind::TableCell { .. } => return None,
            BlockKind::ThematicBreak => VBlock::Rule,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;
    use sumi_document::{DocumentId, EditSettings};
    use sumi_text::FileFormat;

    fn doc(text: &str) -> Document {
        Document::new(
            DocumentId(1),
            text,
            FileFormat::default(),
            EditSettings::default(),
        )
    }

    fn texts(m: &ViewModel) -> Vec<String> {
        m.order
            .iter()
            .map(|k| m.leaves[k].projection.text.clone())
            .collect()
    }

    #[test]
    fn blocks_and_leaves_in_order() {
        let d = doc("# Hi\n\n- a\n- [x] b\n\n> q\n\n```rs\nfn x() {}\n\nlet y;\n```\n\n---\n");
        let m = ViewModel::build(&d, None, 0, None);
        assert_eq!(texts(&m), ["Hi", "a", "b", "q", "fn x() {}\n\nlet y;"]);
        assert!(matches!(m.blocks[1], VBlock::List { ordered: false, .. }));
        assert!(matches!(m.blocks.last(), Some(VBlock::Rule)));
        assert!(matches!(
            &m.leaves[&m.order[4]].kind,
            LeafKind::Code { lang: Some(l) } if l == "rs"
        ));
    }

    #[test]
    fn table_cells_are_leaves() {
        let d = doc("| a | b |\n|---|:-:|\n| *c* | d |\n");
        let m = ViewModel::build(&d, None, 0, None);
        assert_eq!(texts(&m), ["a", "b", "c", "d"]);
        let VBlock::Table { rows, aligns } = &m.blocks[0] else {
            panic!("table")
        };
        assert_eq!(rows.len(), 2);
        assert_eq!(aligns[1], Align::Center);
    }

    #[test]
    fn blank_caret_line_gets_an_empty_paragraph() {
        let d = doc("a\n\n\nb\n");
        let m = ViewModel::build(&d, None, 3, None);
        assert_eq!(texts(&m), ["a", "", "b"]);
        assert_eq!(m.leaf_at(3), Some(BLANK_KEY));
        let m = ViewModel::build(&doc(""), None, 0, None);
        assert_eq!(texts(&m), [""]);
    }

    #[test]
    fn expansion_applies_to_the_caret_leaf_only() {
        let d = doc("**a**\n\n**b**\n");
        let m = ViewModel::build(&d, Some((1, 1)), 1, None);
        assert_eq!(texts(&m), ["**a**", "b"]);
    }

    #[test]
    fn composition_is_shown_at_the_caret() {
        let d = doc("ab");
        let c = Composition {
            text: "中文".into(),
            selected: 6..6,
        };
        let m = ViewModel::build(&d, Some((1, 1)), 1, Some(&c));
        let p = &m.leaves[&m.order[0]].projection;
        assert_eq!(p.text, "a中文b");
        assert_eq!(p.to_display(1), 1);
        assert_eq!(p.to_display(2), 8);
        assert!(
            p.pieces
                .iter()
                .any(|x| x.style.underline && x.display == (1..7))
        );
    }

    #[test]
    fn selection_ranges_cover_leaves() {
        let d = doc("ab\n\ncd\n");
        let m = ViewModel::build(&d, None, 0, None);
        let r = m.selection_ranges(1..5);
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].1, 1..2);
        assert_eq!(r[1].1, 0..1);
    }

    #[test]
    fn derived_blocks_show_their_source_while_selected() {
        let d = doc("p\n\n$$\nx\n$$\n\n```mermaid\ngraph TD\n```\n\n<div>h</div>\n");
        let opts = ModelOptions {
            fence: FenceOptions {
                diagrams: true,
                code_math: false,
            },
            objects: true,
        };
        let m = ViewModel::build_with(&d, Some((0, 0)), 0, None, opts);
        let rendered: Vec<_> = m
            .blocks
            .iter()
            .filter_map(|b| match b {
                VBlock::Rendered {
                    derived, source, ..
                } => Some((*derived, *source)),
                _ => None,
            })
            .collect();
        assert_eq!(
            rendered,
            [
                (Derived::Math, false),
                (Derived::Diagram(DiagramLanguage::Mermaid), false),
                (Derived::Html, false)
            ]
        );
        // The TeX stays a leaf, so the caret can enter it.
        assert_eq!(texts(&m), ["p", "x", "graph TD", "<div>h</div>"]);
        let m = ViewModel::build_with(&d, Some((5, 5)), 5, None, opts);
        assert!(matches!(
            m.blocks[1],
            VBlock::Rendered {
                derived: Derived::Math,
                source: true,
                ..
            }
        ));
        // Without diagrams the fence stays code.
        let m = ViewModel::build_with(
            &d,
            None,
            0,
            None,
            ModelOptions {
                objects: true,
                ..ModelOptions::default()
            },
        );
        assert!(matches!(m.blocks[2], VBlock::Leaf { .. }));
    }
}
