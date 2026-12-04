//! Converts the view model into `gpui-base` editor-host block nodes. Every
//! text leaf carries its document node identity as the leaf key, so geometry
//! comes back per leaf (`docs/architecture.md#editing-surfaces`).

use crate::model::{LeafKind, VBlock, ViewModel};
use crate::projection::LeafProjection;
use gpui_kit::Hsla;
use gpui_kit::base::text::editor_host::{
    BlockNode, CodeBlock, ColumnAlign, InlineNode, LinkMark, Paragraph, RenderContext, Table,
    TextMark,
};
use std::ops::Range;
use sumi_syntax::Align;

/// Colored display ranges per leaf key.
pub type LeafColors = Vec<(u64, Vec<(Range<usize>, Hsla)>)>;

/// Colors the conversion needs from the theme snapshot.
#[derive(Debug, Clone, Copy)]
pub struct MarkColors {
    /// Dimmed markup delimiters.
    pub muted: Hsla,
    /// `==highlight==` background.
    pub highlight: Hsla,
}

/// The converted blocks plus per-leaf foreground ranges for dimmed markup.
#[derive(Clone)]
pub struct Rendered {
    /// Root block nodes.
    pub blocks: Vec<BlockNode>,
    /// Dimmed ranges per leaf key.
    pub foregrounds: LeafColors,
}

impl std::fmt::Debug for Rendered {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Rendered")
            .field("blocks", &self.blocks.len())
            .finish()
    }
}

impl Rendered {
    /// Adds the foreground ranges to a render context.
    #[must_use]
    pub fn apply(&self, mut rcx: RenderContext) -> RenderContext {
        for (key, ranges) in &self.foregrounds {
            rcx = rcx.with_foreground_ranges(*key, ranges.clone());
        }
        rcx
    }
}

/// Converts the model.
#[must_use]
pub fn render_model(model: &ViewModel, colors: MarkColors) -> Rendered {
    let mut c = Conv {
        model,
        colors,
        foregrounds: Vec::new(),
    };
    let blocks = model.blocks.iter().map(|b| c.block(b)).collect();
    Rendered {
        blocks,
        foregrounds: c.foregrounds,
    }
}

struct Conv<'a> {
    model: &'a ViewModel,
    colors: MarkColors,
    foregrounds: LeafColors,
}

impl Conv<'_> {
    fn projection(&self, key: u64) -> Option<&LeafProjection> {
        self.model.leaves.get(&key).map(|l| &l.projection)
    }

    fn paragraph(&mut self, key: u64) -> Paragraph {
        let mut para = Paragraph::default();
        let Some(p) = self.projection(key) else {
            return para.with_leaf_key(key);
        };
        let mut marks = Vec::new();
        let mut muted = Vec::new();
        for piece in &p.pieces {
            if piece.display.is_empty() {
                continue;
            }
            let s = piece.style;
            let mark = TextMark {
                bold: s.bold,
                italic: s.italic,
                strikethrough: s.strike,
                underline: s.underline,
                code: s.code,
                highlight: s.highlight.then_some(self.colors.highlight),
                link: piece.link.as_ref().map(|url| LinkMark {
                    url: url.clone().into(),
                    identifier: None,
                    title: None,
                }),
            };
            marks.push((piece.display.clone(), mark));
            if s.muted {
                muted.push((piece.display.clone(), self.colors.muted));
            }
        }
        let text = p.text.clone();
        para.push(InlineNode::new(text).marks(marks));
        if !muted.is_empty() {
            self.foregrounds.push((key, muted));
        }
        para.with_leaf_key(key)
    }

    fn leaf(&mut self, key: u64, kind: &LeafKind) -> BlockNode {
        match kind {
            LeafKind::Paragraph => BlockNode::Paragraph(self.paragraph(key)),
            LeafKind::Heading(level) => BlockNode::Heading {
                level: *level,
                children: self.paragraph(key),
                span: None,
            },
            LeafKind::Code { lang } => {
                let text = self
                    .projection(key)
                    .map(|p| p.text.clone())
                    .unwrap_or_default();
                BlockNode::CodeBlock(CodeBlock::from_code(text, lang.clone()).with_leaf_key(key))
            }
        }
    }

    fn block(&mut self, b: &VBlock) -> BlockNode {
        match b {
            VBlock::Leaf { key, kind } => self.leaf(*key, kind),
            VBlock::Quote(children) | VBlock::Callout(_, children) => BlockNode::Blockquote {
                children: children.iter().map(|c| self.block(c)).collect(),
                span: None,
            },
            VBlock::List {
                ordered,
                start,
                items,
            } => BlockNode::List {
                children: items
                    .iter()
                    .map(|(task, children)| BlockNode::ListItem {
                        children: children.iter().map(|c| self.block(c)).collect(),
                        spread: false,
                        checked: *task,
                        task_marker: None,
                        span: None,
                    })
                    .collect(),
                ordered: *ordered,
                start: ordered.then(|| u32::try_from(*start).unwrap_or(u32::MAX)),
                span: None,
            },
            VBlock::Table { aligns, rows } => {
                let rows = rows
                    .iter()
                    .map(|r| r.iter().map(|&k| self.paragraph(k)).collect())
                    .collect();
                let aligns = aligns
                    .iter()
                    .map(|a| match a {
                        Align::Left => ColumnAlign::Left,
                        Align::Center => ColumnAlign::Center,
                        Align::Right => ColumnAlign::Right,
                        Align::None => ColumnAlign::None,
                    })
                    .collect();
                BlockNode::Table(Table::new(rows, aligns))
            }
            VBlock::Rule => BlockNode::HorizontalRule { span: None },
        }
    }
}
