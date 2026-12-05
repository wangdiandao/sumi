//! Block layout: turns the export model into flow items.

use std::sync::Arc;

use parley::Alignment;
use sumi_syntax::{Align, CalloutKind};

use super::{Ctx, Deco, El, Engine, FlowItem, Img, Marker, Para, Role, fit};
use crate::cancel::CancelToken;
use crate::error::ExportError;
use crate::ir::{self, Block, ExportDiagnostic, Inline};
use crate::snapshot::{HighlightSpan, Rendered, RenderedSvg};

fn bullet(depth: usize) -> &'static str {
    match depth {
        0 | 1 => "\u{2022}",
        2 => "\u{25e6}",
        _ => "\u{25aa}",
    }
}

/// Removes tags and decodes the basic entities (fallback when the safe
/// HTML subset is not available).
pub(crate) fn strip_tags(s: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&nbsp;", "\u{a0}")
        .replace("&amp;", "&")
        .trim()
        .to_owned()
}

impl Engine<'_> {
    fn gap(&self, ctx: &Ctx) -> f32 {
        if ctx.tight {
            self.style.font_size * 0.3
        } else {
            self.style.font_size * 0.8
        }
    }

    pub(super) fn blocks(
        &mut self,
        bs: &[Block],
        ctx: &Ctx,
        cancel: &CancelToken,
    ) -> Result<(), ExportError> {
        for b in bs {
            cancel.check()?;
            self.block(b, ctx, cancel)?;
        }
        Ok(())
    }

    fn para_item(&mut self, content: &[Inline], ctx: &Ctx, gap: f32) {
        self.cur_width = ctx.width;
        let props = self.props(Role::Body);
        let mut para = Para::new(props.clone(), self.style.font_size);
        if self.style.justify {
            para.align = Alignment::Justify;
        }
        self.inlines(&mut para, content, &props);
        self.text_item(
            &para,
            ctx,
            FlowItem {
                gap,
                ..FlowItem::default()
            },
        );
    }

    #[allow(clippy::too_many_lines)]
    fn block(&mut self, b: &Block, ctx: &Ctx, cancel: &CancelToken) -> Result<(), ExportError> {
        self.cur_width = ctx.width;
        let fs = self.style.font_size;
        match b {
            Block::Heading {
                level,
                anchor,
                content,
            } => {
                let l = usize::from((*level).clamp(1, 6)) - 1;
                let mut props = self.props(Role::Heading);
                props.weight = self.style.heading_weights[l];
                let size = fs * self.style.heading_sizes[l];
                let mut para = Para::new(props.clone(), size);
                self.inlines(&mut para, content, &props);
                let gap = fs * 1.2;
                let mut item = FlowItem {
                    gap,
                    keep_with_next: true,
                    break_before: self.page_break_top_level
                        && Some(*level) == self.top_level
                        && self.seen_content,
                    ..FlowItem::default()
                };
                if !anchor.is_empty() {
                    item.anchors.push((anchor.clone(), gap));
                    item.bookmark = Some((*level, ir::plain_text(content), gap));
                }
                self.text_item(&para, ctx, item);
            }
            Block::Paragraph(c) => {
                let gap = self.gap(ctx);
                self.para_item(c, ctx, gap);
            }
            Block::Quote(c) => self.quoted(c, ctx, None, cancel)?,
            Block::Callout { kind, content } => self.quoted(content, ctx, Some(*kind), cancel)?,
            Block::List {
                ordered,
                start,
                tight,
                items,
            } => {
                self.list_depth += 1;
                let indent = fs * 2.0;
                let inner = Ctx {
                    x: ctx.x + indent,
                    width: (ctx.width - indent).max(fs),
                    tight: *tight,
                };
                for (i, item) in items.iter().enumerate() {
                    let text = match (item.task, ordered) {
                        (Some(_), _) => String::new(),
                        (None, true) => format!("{}.", start + i as u64),
                        (None, false) => bullet(self.list_depth).to_owned(),
                    };
                    self.marker = Some(Marker {
                        text,
                        checkbox: item.task,
                        right: ctx.x + indent - fs * 0.4,
                        color: self.style.text,
                    });
                    if item.blocks.is_empty() {
                        let gap = self.gap(&inner);
                        self.para_item(&[], &inner, gap);
                    } else {
                        self.blocks(&item.blocks, &inner, cancel)?;
                    }
                    self.marker = None;
                }
                self.list_depth -= 1;
            }
            Block::Code {
                text, highlight, ..
            } => self.code(text, highlight.as_deref(), ctx),
            Block::Math { tex, rendered } => {
                if !self.svg_block(rendered, true, ctx) {
                    self.code(&format!("$$\n{tex}\n$$"), None, ctx);
                }
            }
            Block::Diagram {
                source, rendered, ..
            } => {
                if !self.svg_block(rendered, false, ctx) {
                    self.code(source, None, ctx);
                }
            }
            Block::Table {
                aligns,
                header,
                rows,
            } => self.table(aligns, header, rows, ctx),
            Block::Html { source, nodes } => match nodes {
                Some(n) => {
                    let bs = crate::html_subset::to_blocks(n);
                    self.blocks(&bs, ctx, cancel)?;
                }
                None => {
                    let text = strip_tags(source);
                    if !text.is_empty() {
                        let gap = self.gap(ctx);
                        self.para_item(&[Inline::Text(text)], ctx, gap);
                    }
                }
            },
            Block::Rule => {
                let gap = self.gap(ctx);
                let t = self.style.hr_thickness.max(0.5);
                let h = fs * 0.6;
                let item = FlowItem {
                    gap,
                    height: gap + h,
                    els: vec![El::Rect {
                        x: ctx.x,
                        y: gap + h / 2.0 - t / 2.0,
                        w: ctx.width,
                        h: t,
                        color: self.style.border,
                    }],
                    breaks: vec![gap + h],
                    ..FlowItem::default()
                };
                self.finish(item, None);
            }
            Block::Toc => {
                for h in self.headings.clone() {
                    let indent = f32::from(h.level.saturating_sub(1)) * fs * 1.5;
                    let c = Ctx {
                        x: ctx.x + indent,
                        width: (ctx.width - indent).max(fs),
                        tight: true,
                    };
                    let link = Inline::Link {
                        dest: format!("#{}", h.anchor),
                        title: String::new(),
                        content: vec![Inline::Text(h.text.clone())],
                    };
                    let gap = self.gap(&c);
                    self.para_item(&[link], &c, gap);
                }
            }
        }
        Ok(())
    }

    fn quoted(
        &mut self,
        content: &[Block],
        ctx: &Ctx,
        callout: Option<CalloutKind>,
        cancel: &CancelToken,
    ) -> Result<(), ExportError> {
        let fs = self.style.font_size;
        let rw = self.style.quote_rule_width.max(1.0);
        let pad = fs * 0.9;
        let color = if callout.is_some() {
            self.style.link
        } else {
            self.style.border
        };
        self.decos.push(Deco::Rule {
            x: ctx.x,
            w: rw,
            color,
            started: false,
        });
        let inner = Ctx {
            x: ctx.x + rw + pad,
            width: (ctx.width - rw - pad).max(fs),
            tight: false,
        };
        if let Some(k) = callout {
            let word = k.word();
            let mut title = word.to_ascii_lowercase();
            if let Some(f) = title.get_mut(0..1) {
                f.make_ascii_uppercase();
            }
            let mut props = self.props(Role::Body);
            props.weight = 700;
            props.span.color = self.style.link;
            let mut para = Para::new(props.clone(), fs);
            para.push(&title, &props);
            let gap = self.gap(ctx);
            self.text_item(
                &para,
                &inner,
                FlowItem {
                    gap,
                    keep_with_next: true,
                    ..FlowItem::default()
                },
            );
        }
        let r = self.blocks(content, &inner, cancel);
        self.decos.pop();
        r
    }

    fn code(&mut self, text: &str, highlight: Option<&[HighlightSpan]>, ctx: &Ctx) {
        let fs = self.style.font_size;
        let pad = self.style.code_padding;
        let size = fs * self.style.code_font_size;
        let props = self.props(Role::Mono);
        let mut para = Para::new(props.clone(), size);
        let detab = |s: &str| s.replace('\t', "    ");
        let mut pos = 0;
        if let Some(spans) = highlight {
            let mut sorted: Vec<&HighlightSpan> = spans.iter().collect();
            sorted.sort_by_key(|s| s.range.start);
            for s in sorted {
                let (a, b) = (s.range.start.max(pos), s.range.end.min(text.len()));
                if a >= b || !text.is_char_boundary(a) || !text.is_char_boundary(b) {
                    continue;
                }
                para.push(&detab(&text[pos..a]), &props);
                let mut q = props.clone();
                if let Some(c) = s.color {
                    q.span.color = c;
                }
                if s.bold {
                    q.weight = 700;
                }
                q.italic = s.italic;
                para.push(&detab(&text[a..b]), &q);
                pos = b;
            }
        }
        para.push(&detab(&text[pos.min(text.len())..]), &props);
        let gap = self.gap(ctx);
        let (layout, spans) = self.shape(&para, Some((ctx.width - 2.0 * pad).max(fs)));
        let mut item = FlowItem {
            gap,
            ..FlowItem::default()
        };
        let mut text_item = FlowItem::default();
        let first = self.emit(
            &layout,
            &para,
            &spans,
            ctx.x + pad,
            gap + pad,
            &mut text_item,
        );
        let h = if para.text.is_empty() {
            size * self.style.line_height
        } else {
            layout.height()
        };
        item.height = gap + 2.0 * pad + h;
        item.els.push(El::Rect {
            x: ctx.x,
            y: gap,
            w: ctx.width,
            h: item.height - gap,
            color: self.style.code_background,
        });
        item.els.extend(text_item.els);
        item.breaks = text_item.breaks;
        item.breaks.push(item.height);
        self.finish(item, first);
    }

    /// Lays out a ready SVG centered; `false` when it is not available (the
    /// caller lays out the source placeholder).
    fn svg_block(&mut self, r: &Rendered<RenderedSvg>, math: bool, ctx: &Ctx) -> bool {
        let Rendered::Ready(svg) = r else {
            return false;
        };
        let tree = match self.svg_tree(&svg.svg) {
            Ok(t) => t,
            Err(e) => {
                self.diagnostics.push(ExportDiagnostic {
                    code: "svg_invalid",
                    detail: e,
                });
                return false;
            }
        };
        let s = if math {
            self.svg_scale(svg, self.style.font_size)
        } else {
            1.0
        };
        let (w, h) = fit(
            svg.width * s,
            svg.height * s,
            ctx.width,
            self.max_box_height,
        );
        let gap = self.gap(ctx);
        let item = FlowItem {
            gap,
            height: gap + h,
            els: vec![El::Image {
                x: ctx.x + (ctx.width - w) / 2.0,
                y: gap,
                w,
                h,
                img: Arc::new(Img::Svg(tree)),
            }],
            breaks: vec![gap + h],
            ..FlowItem::default()
        };
        self.finish(item, None);
        true
    }

    #[allow(clippy::too_many_lines)]
    fn table(
        &mut self,
        aligns: &[Align],
        header: &[Vec<Inline>],
        rows: &[Vec<Vec<Inline>>],
        ctx: &Ctx,
    ) {
        let fs = self.style.font_size;
        let cols = aligns
            .len()
            .max(header.len())
            .max(rows.iter().map(Vec::len).max().unwrap_or(0));
        if cols == 0 {
            return;
        }
        let (pad_x, pad_y) = (fs * 0.5, fs * 0.3);
        let grid = self.style.table_grid_width.max(0.5);
        let all: Vec<(bool, &[Vec<Inline>])> = std::iter::once((true, header))
            .chain(rows.iter().map(|r| (false, r.as_slice())))
            .collect();
        // Build every cell paragraph once.
        let mut paras: Vec<Vec<Para>> = Vec::new();
        for (is_header, row) in &all {
            let mut v = Vec::new();
            for c in 0..cols {
                let mut props = self.props(Role::Body);
                if *is_header {
                    props.weight = 700;
                }
                let mut para = Para::new(props.clone(), fs);
                para.align = match aligns.get(c).copied().unwrap_or_default() {
                    Align::None | Align::Left => Alignment::Start,
                    Align::Center => Alignment::Center,
                    Align::Right => Alignment::End,
                };
                if let Some(cell) = row.get(c) {
                    self.inlines(&mut para, cell, &props);
                }
                v.push(para);
            }
            paras.push(v);
        }
        // Column widths from min / max content widths.
        let mut min = vec![0f32; cols];
        let mut max = vec![0f32; cols];
        for row in &paras {
            for (c, p) in row.iter().enumerate() {
                let (layout, _) = self.shape(p, None);
                let cw = layout.calculate_content_widths();
                min[c] = min[c].max(cw.min + 2.0 * pad_x);
                max[c] = max[c].max(cw.max + 2.0 * pad_x);
            }
        }
        let avail = ctx.width;
        let (smin, smax): (f32, f32) = (min.iter().sum(), max.iter().sum());
        let widths: Vec<f32> = if smax <= avail {
            max.clone()
        } else if smin >= avail {
            min.iter().map(|w| w * avail / smin.max(1.0)).collect()
        } else {
            let t = (avail - smin) / (smax - smin).max(1e-3);
            min.iter().zip(&max).map(|(a, b)| a + (b - a) * t).collect()
        };
        let total: f32 = widths.iter().sum();
        let last = paras.len() - 1;
        for (ri, row) in paras.iter().enumerate() {
            let gap = if ri == 0 { self.gap(ctx) } else { 0.0 };
            let mut cells = FlowItem::default();
            let mut x = ctx.x;
            let mut row_h: f32 = fs * self.style.line_height;
            let mut first = None;
            for (c, p) in row.iter().enumerate() {
                let w = widths[c];
                self.cur_width = (w - 2.0 * pad_x).max(1.0);
                let (layout, spans) = self.shape(p, Some((w - 2.0 * pad_x).max(1.0)));
                let b = self.emit(&layout, p, &spans, x + pad_x, gap + pad_y, &mut cells);
                first = first.or(b);
                row_h = row_h.max(layout.height());
                x += w;
            }
            let h = row_h + 2.0 * pad_y;
            let mut item = FlowItem {
                gap,
                height: gap + h,
                keep_with_next: ri == 0 && last > 0,
                ..FlowItem::default()
            };
            if ri == 0 {
                item.els.push(El::Rect {
                    x: ctx.x,
                    y: gap,
                    w: total,
                    h,
                    color: self.style.code_background,
                });
            }
            item.els.extend(cells.els);
            item.anchors.extend(cells.anchors);
            let border = self.style.border;
            item.els.push(El::Rect {
                x: ctx.x,
                y: gap,
                w: total,
                h: grid,
                color: border,
            });
            let mut bx = ctx.x;
            for w in widths.iter().chain(std::iter::once(&0.0)) {
                item.els.push(El::Rect {
                    x: bx - grid / 2.0,
                    y: gap,
                    w: grid,
                    h,
                    color: border,
                });
                bx += w;
            }
            if ri == last {
                item.els.push(El::Rect {
                    x: ctx.x,
                    y: gap + h - grid,
                    w: total,
                    h: grid,
                    color: border,
                });
            }
            self.finish(item, first);
        }
    }

    /// Footnote definitions after the body: a rule and a numbered list.
    pub(super) fn footnotes(
        &mut self,
        notes: &[ir::Footnote],
        ctx: &Ctx,
        cancel: &CancelToken,
    ) -> Result<(), ExportError> {
        if notes.is_empty() {
            return Ok(());
        }
        self.block(&Block::Rule, ctx, cancel)?;
        let fs = self.style.font_size;
        let indent = fs * 2.0;
        let inner = Ctx {
            x: ctx.x + indent,
            width: (ctx.width - indent).max(fs),
            tight: true,
        };
        for f in notes {
            self.marker = Some(Marker {
                text: format!("{}.", f.number),
                checkbox: None,
                right: ctx.x + indent - fs * 0.4,
                color: self.style.text,
            });
            self.pending_anchor = Some(format!("fn-{}", f.number));
            if f.blocks.is_empty() {
                let gap = self.gap(&inner);
                self.para_item(&[], &inner, gap);
            } else {
                self.blocks(&f.blocks, &inner, cancel)?;
            }
            self.marker = None;
            self.pending_anchor = None;
        }
        Ok(())
    }
}
