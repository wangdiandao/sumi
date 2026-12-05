//! Shaping paragraphs with `parley` and converting lines into elements.

use std::collections::HashMap;

use parley::{
    AlignmentOptions, FontFamily, FontStyle, FontWeight, GenericFamily, InlineBox, Layout,
    LineHeight, OverflowWrap, PositionedLayoutItem, StyleProperty, VerticalAlign,
};

use super::{
    BoxContent, Brush, Ctx, Deco, El, Engine, FlowItem, GlyphItem, PGlyph, Para, Role, SpanStyle,
    family,
};

impl Engine<'_> {
    fn family_for(&self, role: Role) -> FontFamily<'static> {
        match role {
            Role::Body => family(&self.style.body_fonts, GenericFamily::SansSerif),
            Role::Heading if !self.style.heading_fonts.is_empty() => {
                family(&self.style.heading_fonts, GenericFamily::SansSerif)
            }
            Role::Heading => family(&self.style.body_fonts, GenericFamily::SansSerif),
            Role::Mono => family(&self.style.mono_fonts, GenericFamily::Monospace),
        }
    }

    pub(super) fn shape(
        &mut self,
        para: &Para,
        width: Option<f32>,
    ) -> (Layout<Brush>, Vec<SpanStyle>) {
        let mut spans: Vec<SpanStyle> = vec![para.base.span.clone()];
        let mut brush = |s: &SpanStyle| -> u32 {
            match spans.iter().position(|x| x == s) {
                Some(i) => u32::try_from(i).unwrap_or(0),
                None => {
                    spans.push(s.clone());
                    u32::try_from(spans.len() - 1).unwrap_or(0)
                }
            }
        };
        let base = &para.base;
        let families = [Role::Body, Role::Heading, Role::Mono].map(|r| self.family_for(r));
        let fam = |r: Role| match r {
            Role::Body => families[0].clone(),
            Role::Heading => families[1].clone(),
            Role::Mono => families[2].clone(),
        };
        let line_height = self.style.line_height;
        let text = para.text.as_str();
        let mut b = self.lcx.ranged_builder(&mut self.fcx, text, 1.0, false);
        b.push_default(StyleProperty::FontFamily(fam(base.role)));
        b.push_default(StyleProperty::FontSize(para.size * base.scale));
        b.push_default(StyleProperty::LineHeight(LineHeight::FontSizeRelative(
            line_height,
        )));
        b.push_default(StyleProperty::Brush(Brush(0)));
        b.push_default(StyleProperty::OverflowWrap(OverflowWrap::BreakWord));
        b.push_default(StyleProperty::FontWeight(FontWeight::new(f32::from(
            base.weight,
        ))));
        if base.italic {
            b.push_default(StyleProperty::FontStyle(FontStyle::Italic));
        }
        for (r, p) in &para.runs {
            if p == base {
                continue;
            }
            if p.role != base.role {
                b.push(StyleProperty::FontFamily(fam(p.role)), r.clone());
            }
            if p.weight != base.weight {
                b.push(
                    StyleProperty::FontWeight(FontWeight::new(f32::from(p.weight))),
                    r.clone(),
                );
            }
            if p.italic != base.italic {
                let st = if p.italic {
                    FontStyle::Italic
                } else {
                    FontStyle::Normal
                };
                b.push(StyleProperty::FontStyle(st), r.clone());
            }
            if (p.scale - base.scale).abs() > f32::EPSILON {
                b.push(StyleProperty::FontSize(para.size * p.scale), r.clone());
            }
            if let Some(v) = p.valign {
                b.push(StyleProperty::VerticalAlign(v), r.clone());
            }
            if p.span != base.span {
                b.push(StyleProperty::Brush(Brush(brush(&p.span))), r.clone());
            }
        }
        for (i, bx) in para.boxes.iter().enumerate() {
            b.push_inline_box(InlineBox {
                id: i as u64,
                index: bx.byte,
                width: bx.width,
                height: bx.height,
                baseline: bx.baseline,
                vertical_align: VerticalAlign::BASELINE,
            });
        }
        let mut layout = b.build(text);
        layout.set_alignment(para.align, AlignmentOptions::default());
        layout.break_all_lines(width);
        (layout, spans)
    }

    /// Converts a shaped layout into elements at (x0, y0); returns the first
    /// baseline. Every glyph carries the byte range of its cluster so the
    /// PDF text stays searchable; ligature continuations extend the range of
    /// the ligature glyph.
    #[allow(clippy::too_many_lines)]
    pub(super) fn emit(
        &mut self,
        layout: &Layout<Brush>,
        para: &Para,
        spans: &[SpanStyle],
        x0: f32,
        y0: f32,
        item: &mut FlowItem,
    ) -> Option<f32> {
        let mut first_baseline = None;
        for line in layout.lines() {
            let m = *line.metrics();
            let (ltop, lbot) = (y0 + m.block_min_coord, y0 + m.block_max_coord);
            item.breaks.push(lbot);
            first_baseline.get_or_insert(y0 + m.baseline);
            let lr = line.text_range();
            for (name, byte) in &para.anchors {
                if lr.contains(byte) {
                    item.anchors.push((name.clone(), ltop));
                }
            }
            let mut under: Vec<El> = Vec::new();
            let mut over: Vec<El> = Vec::new();
            let mut cursors: HashMap<usize, (Vec<parley::Cluster<'_, Brush>>, usize)> =
                HashMap::new();
            for it in line.items() {
                match it {
                    PositionedLayoutItem::GlyphRun(gr) => {
                        let run = *gr.run();
                        let span = spans
                            .get(gr.style().brush.0 as usize)
                            .cloned()
                            .unwrap_or_else(|| para.base.span.clone());
                        let size = run.font_size();
                        let bits: Vec<i16> = run
                            .normalized_coords()
                            .iter()
                            .map(|c| c.to_bits())
                            .collect();
                        let font = self.font_index(run.font(), bits);
                        let synth = run.synthesis();
                        let glyphs: Vec<parley::Glyph> = gr.glyphs().collect();
                        let entry = cursors
                            .entry(run.index())
                            .or_insert_with(|| (run.visual_clusters().collect(), 0));
                        let mut pg: Vec<PGlyph> = Vec::with_capacity(glyphs.len());
                        let mut gi = 0;
                        while gi < glyphs.len() && entry.1 < entry.0.len() {
                            let c = &entry.0[entry.1];
                            entry.1 += 1;
                            let n = c.glyphs().count();
                            let r = c.text_range();
                            if n == 0 {
                                if let Some(last) = pg.last_mut() {
                                    last.text =
                                        last.text.start.min(r.start)..last.text.end.max(r.end);
                                }
                                continue;
                            }
                            for _ in 0..n {
                                if let Some(g) = glyphs.get(gi) {
                                    pg.push(PGlyph {
                                        id: g.id,
                                        x: g.x,
                                        y: g.y,
                                        advance: g.advance,
                                        text: r.clone(),
                                    });
                                    gi += 1;
                                }
                            }
                        }
                        while entry.1 < entry.0.len() && entry.0[entry.1].is_ligature_continuation()
                        {
                            let r = entry.0[entry.1].text_range();
                            if let Some(last) = pg.last_mut() {
                                last.text = last.text.start.min(r.start)..last.text.end.max(r.end);
                            }
                            entry.1 += 1;
                        }
                        for g in &glyphs[gi..] {
                            pg.push(PGlyph {
                                id: g.id,
                                x: g.x,
                                y: g.y,
                                advance: g.advance,
                                text: run.text_range(),
                            });
                        }
                        if pg.is_empty() {
                            continue;
                        }
                        let lo = pg.iter().map(|g| g.text.start).min().unwrap_or(0);
                        let hi = pg.iter().map(|g| g.text.end).max().unwrap_or(lo);
                        let text = para.text.get(lo..hi).unwrap_or_default().to_owned();
                        for g in &mut pg {
                            g.text = g.text.start - lo..g.text.end - lo;
                        }
                        let (x, y, adv) = (x0 + gr.offset(), y0 + gr.baseline(), gr.advance());
                        let (ctop, cbot) = (
                            y0 + m.content_block_min_coord,
                            y0 + m.content_block_max_coord,
                        );
                        if let Some(bg) = span.background {
                            under.push(El::Rect {
                                x,
                                y: ctop,
                                w: adv,
                                h: cbot - ctop,
                                color: bg,
                            });
                        }
                        let thick = (size / 16.0).max(0.75);
                        if span.underline {
                            over.push(El::Rect {
                                x,
                                y: y + size * 0.1,
                                w: adv,
                                h: thick,
                                color: span.color,
                            });
                        }
                        if span.strike {
                            over.push(El::Rect {
                                x,
                                y: y - size * 0.3,
                                w: adv,
                                h: thick,
                                color: span.color,
                            });
                        }
                        if let Some(t) = &span.link {
                            over.push(El::Link {
                                x,
                                y: ltop,
                                w: adv,
                                h: lbot - ltop,
                                target: t.clone(),
                            });
                        }
                        over.push(El::Glyphs(GlyphItem {
                            font,
                            size,
                            color: span.color,
                            x,
                            y,
                            glyphs: pg,
                            text,
                            embolden: synth.embolden(),
                            skew: synth.skew(),
                            top: ltop,
                            bottom: lbot,
                        }));
                    }
                    PositionedLayoutItem::InlineBox(b) => {
                        let Some(spec) = usize::try_from(b.id).ok().and_then(|i| para.boxes.get(i))
                        else {
                            continue;
                        };
                        let (x, y) = (x0 + b.x, y0 + b.y);
                        match &spec.content {
                            BoxContent::Img(img) => over.push(El::Image {
                                x,
                                y,
                                w: b.width,
                                h: b.height,
                                img: img.clone(),
                            }),
                        }
                        if let Some(t) = &spec.link {
                            over.push(El::Link {
                                x,
                                y,
                                w: b.width,
                                h: b.height,
                                target: t.clone(),
                            });
                        }
                    }
                }
            }
            item.els.extend(under);
            item.els.extend(over);
        }
        first_baseline
    }

    /// Shapes `para` at (ctx.x, gap) and queues it as one flow item.
    pub(super) fn text_item(&mut self, para: &Para, ctx: &Ctx, mut item: FlowItem) {
        let (layout, spans) = self.shape(para, Some(ctx.width.max(1.0)));
        let gap = item.gap;
        let first = self.emit(&layout, para, &spans, ctx.x, gap, &mut item);
        let h = if para.text.is_empty() {
            para.size * self.style.line_height
        } else {
            layout.height()
        };
        item.height = gap + h;
        if item.breaks.is_empty() {
            item.breaks.push(item.height);
        }
        self.finish(item, first);
    }

    /// Adds the pending list marker and container decorations, then queues
    /// the item.
    pub(super) fn finish(&mut self, mut item: FlowItem, first_baseline: Option<f32>) {
        if let Some(a) = self.pending_anchor.take() {
            item.anchors.push((a, item.gap));
        }
        if let Some(m) = self.marker.take() {
            let baseline = first_baseline.unwrap_or(item.gap + self.style.font_size);
            if let Some(checked) = m.checkbox {
                let fs = self.style.font_size;
                let side = fs * 0.75;
                let t = (fs / 16.0).max(1.0);
                let (x, y) = (m.right - side, baseline - side * 0.9);
                for (rx, ry, rw, rh) in [
                    (x, y, side, t),
                    (x, y + side - t, side, t),
                    (x, y, t, side),
                    (x + side - t, y, t, side),
                ] {
                    item.els.push(El::Rect {
                        x: rx,
                        y: ry,
                        w: rw,
                        h: rh,
                        color: m.color,
                    });
                }
                if checked {
                    let inset = side * 0.25;
                    item.els.push(El::Rect {
                        x: x + inset,
                        y: y + inset,
                        w: side - 2.0 * inset,
                        h: side - 2.0 * inset,
                        color: m.color,
                    });
                }
            }
            let mut p = Para::new(self.props(Role::Body), self.style.font_size);
            p.base.span.color = m.color;
            p.text.clone_from(&m.text);
            let (layout, spans) = self.shape(&p, None);
            let w = layout.width();
            let b0 = layout.lines().next().map_or(0.0, |l| l.metrics().baseline);
            let mut tmp = FlowItem::default();
            self.emit(&layout, &p, &spans, m.right - w, baseline - b0, &mut tmp);
            item.els.extend(tmp.els);
        }
        for d in &mut self.decos {
            match d {
                Deco::Rule {
                    x,
                    w,
                    color,
                    started,
                } => {
                    let y = if *started { 0.0 } else { item.gap };
                    *started = true;
                    item.els.insert(
                        0,
                        El::Rect {
                            x: *x,
                            y,
                            w: *w,
                            h: item.height - y,
                            color: *color,
                        },
                    );
                }
            }
        }
        self.seen_content = true;
        self.items.push(item);
    }
}
