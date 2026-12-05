//! Converts the view model into `gpui-base` editor-host block nodes. Every
//! text leaf carries its document node identity as the leaf key, so geometry
//! comes back per leaf (`docs/architecture.md#editing-surfaces`). Derived
//! content (math, diagrams, HTML, images, code highlighting) is drawn from
//! the results of `sumi-render` held by the editor's derived store
//! (`docs/architecture.md#rendering-pipeline`).

use crate::derived::DerivedStore;
use crate::model::{Derived, LeafKind, VBlock, ViewModel};
use crate::preview::{
    BLOCK, BlockBounds, BlockPreview, INLINE, InlinePreview, PreviewBody, PreviewTheme,
    encode_image,
};
use crate::projection::{InlineObject, LeafProjection};
use gpui_kit::base::text::MarkdownNode;
use gpui_kit::base::text::editor_host::{
    BlockNode, BlockState, CodeBlock, ColumnAlign, ImageNode, InlineNode, LinkMark, Paragraph,
    RenderContext, Table, TextMark,
};
use gpui_kit::{Hsla, SharedUri, px, rgba};
use std::ops::Range;
use std::sync::Arc;
use sumi_render::RendererKind;
use sumi_syntax::{Align, NodeId};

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

/// What derived content is drawn from.
pub(crate) struct DerivedCx<'a> {
    /// Committed derived results.
    pub store: &'a DerivedStore,
    /// Preview colors and labels.
    pub theme: Arc<PreviewTheme>,
    /// Where rendered blocks report their bounds.
    pub bounds: BlockBounds,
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

/// Converts the model without derived content (objects show as text).
#[must_use]
pub fn render_model(model: &ViewModel, colors: MarkColors) -> Rendered {
    render_model_with(model, colors, None)
}

/// Converts the model, drawing derived content from `derived`.
pub(crate) fn render_model_with(
    model: &ViewModel,
    colors: MarkColors,
    derived: Option<&DerivedCx<'_>>,
) -> Rendered {
    let mut c = Conv {
        model,
        colors,
        derived,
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
    derived: Option<&'a DerivedCx<'a>>,
    foregrounds: LeafColors,
}

impl Conv<'_> {
    fn projection(&self, key: u64) -> Option<&LeafProjection> {
        self.model.leaves.get(&key).map(|l| &l.projection)
    }

    fn object(&self, key: u64, doc_start: usize, object: &InlineObject) -> Option<InlineNode> {
        let d = self.derived?;
        Some(match object {
            InlineObject::Math { tex } => {
                let shown = d.store.inline_math(key, doc_start).unwrap_or_default();
                let spoken = match shown.presentation.as_deref() {
                    Some(crate::derived::Presentation::Math(m)) => m.render.spoken.clone(),
                    _ => tex.clone(),
                };
                InlineNode::custom(
                    MarkdownNode::new(
                        INLINE,
                        InlinePreview {
                            shown,
                            tex: tex.clone(),
                            theme: d.theme.clone(),
                        },
                    )
                    .text(format!("${tex}$"))
                    .markdown(format!("${tex}$"))
                    .accessibility_label(spoken),
                )
            }
            InlineObject::Image {
                src,
                alt,
                title,
                width,
                height,
            } => {
                let mut image = ImageNode::default();
                image.url = SharedUri::from(encode_image(d.store.base(), src));
                image.alt = (!alt.is_empty()).then(|| alt.clone().into());
                image.title = title.clone().map(Into::into);
                #[allow(clippy::cast_precision_loss)]
                {
                    image.width = width.map(|w| px(w as f32).into());
                    image.height = height.map(|h| px(h as f32).into());
                }
                InlineNode::image(image)
            }
        })
    }

    fn paragraph(&mut self, key: u64) -> Paragraph {
        let mut para = Paragraph::default();
        let Some(p) = self.projection(key) else {
            return para.with_leaf_key(key);
        };
        let p = p.clone();
        let mut marks = Vec::new();
        let mut colored = Vec::new();
        let mut run_start = 0;
        for piece in &p.pieces {
            if piece.display.is_empty() {
                continue;
            }
            if let Some(object) = &piece.object
                && let Some(node) = self.object(key, piece.doc.start, object)
            {
                if piece.display.start > run_start {
                    let text = p.text[run_start..piece.display.start].to_owned();
                    para.push(InlineNode::new(text).marks(std::mem::take(&mut marks)));
                }
                para.push(node);
                run_start = piece.display.end;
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
            let local = piece.display.start - run_start..piece.display.end - run_start;
            marks.push((local, mark));
            if s.muted {
                colored.push((piece.display.clone(), self.colors.muted));
            } else if let Some(c) = s.color {
                colored.push((piece.display.clone(), rgba(c).into()));
            }
        }
        if run_start < p.text.len() || run_start == 0 {
            let text = p.text[run_start..].to_owned();
            para.push(InlineNode::new(text).marks(marks));
        }
        if !colored.is_empty() {
            self.foregrounds.push((key, colored));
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

    /// A derived block: its preview, below its source while selected.
    fn rendered(&mut self, key: u64, derived: Derived, source: bool) -> BlockNode {
        let kind = self
            .model
            .leaves
            .get(&key)
            .map_or(LeafKind::Code { lang: None }, |l| l.kind.clone());
        let Some(d) = self.derived else {
            return self.leaf(key, &kind);
        };
        let text = self
            .projection(key)
            .map(|p| p.text.clone())
            .unwrap_or_default();
        let node = NodeId(key);
        let body = match derived {
            Derived::Math => PreviewBody::Math {
                shown: d.store.shown(node, RendererKind::Math),
                source: text.clone(),
            },
            Derived::Diagram(_) => PreviewBody::Diagram {
                shown: d.store.shown(node, RendererKind::Diagram),
                source: text.clone(),
            },
            Derived::Html => PreviewBody::Html {
                fragment: d.store.html(node).unwrap_or_default(),
                base: d.store.base().clone(),
                remote: d.store.remote_images(),
            },
        };
        let preview = BlockNode::Custom {
            node: MarkdownNode::new(
                BLOCK,
                BlockPreview {
                    key,
                    register: (!source).then(|| d.bounds.clone()),
                    body,
                    theme: d.theme.clone(),
                },
            )
            .text(text.clone())
            .markdown(text),
            state: BlockState::default(),
        };
        if source {
            BlockNode::Root {
                children: vec![self.leaf(key, &kind), preview],
                span: None,
            }
        } else {
            preview
        }
    }

    fn block(&mut self, b: &VBlock) -> BlockNode {
        match b {
            VBlock::Leaf { key, kind } => self.leaf(*key, kind),
            VBlock::Rendered {
                key,
                derived,
                source,
            } => self.rendered(*key, *derived, *source),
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
