//! Pagination, running header / footer and the layout entry point.

use std::collections::HashMap;

use parley::Alignment;

use super::{
    Bookmark, Ctx, El, Engine, FlowItem, LayoutInput, Page, PageSetup, PagedDocument, Para, Role,
    RunningVars, expand_running,
};
use crate::cancel::CancelToken;
use crate::error::ExportError;
use crate::ir::{self, ExportDiagnostic, Inline};

/// Pages built from flow items.
pub(super) struct Paged {
    pub pages: Vec<Vec<El>>,
    pub heights: Vec<f32>,
    pub anchors: HashMap<String, (usize, f32)>,
    pub bookmarks: Vec<Bookmark>,
}

const EPS: f32 = 0.01;

/// Paginates `items` into pages of `avail` content height (`INFINITY` for
/// a single long page). Coordinates are translated to page space.
#[allow(clippy::too_many_lines)]
pub(super) fn paginate(items: Vec<FlowItem>, setup: &PageSetup) -> Paged {
    let (mt, mb, ml, _) = setup.margins;
    let avail = setup
        .height
        .map_or(f32::INFINITY, |h| (h - mt - mb).max(10.0));
    // Minimum height of the next item's first piece (keep-with-next).
    let next_min: Vec<f32> = items
        .iter()
        .skip(1)
        .map(|n| n.breaks.first().copied().unwrap_or(n.height) - n.gap)
        .chain(std::iter::once(0.0))
        .collect();
    let mut out = Paged {
        pages: vec![Vec::new()],
        heights: Vec::new(),
        anchors: HashMap::new(),
        bookmarks: Vec::new(),
    };
    let mut y = 0.0f32;
    let mut has_content = false;
    let new_page = |out: &mut Paged, y: &mut f32, has: &mut bool| {
        out.heights.push(*y);
        out.pages.push(Vec::new());
        *y = 0.0;
        *has = false;
    };
    for (idx, item) in items.into_iter().enumerate() {
        if item.break_before && has_content {
            new_page(&mut out, &mut y, &mut has_content);
        }
        if item.keep_with_next
            && has_content
            && y + item.height + next_min[idx] > avail + EPS
            && item.height - item.gap + next_min[idx] <= avail
        {
            new_page(&mut out, &mut y, &mut has_content);
        }
        let mut offset = if has_content { 0.0 } else { item.gap };
        let mut placed = vec![false; item.els.len()];
        let mut anchors_done = vec![false; item.anchors.len()];
        let mut bookmark_done = false;
        let mut first_slice = true;
        loop {
            let remaining = avail - y;
            let rest = item.height - offset;
            let (to, more) = if rest <= remaining + EPS {
                (item.height, false)
            } else {
                let cut = item
                    .breaks
                    .iter()
                    .copied()
                    .filter(|&b| b > offset + EPS && b - offset <= remaining + EPS)
                    .fold(None, |m: Option<f32>, b| Some(m.map_or(b, |m| m.max(b))));
                match cut {
                    Some(b) => (b, true),
                    None if has_content => {
                        new_page(&mut out, &mut y, &mut has_content);
                        if offset < item.gap {
                            offset = item.gap;
                        }
                        continue;
                    }
                    None => (offset + remaining, true),
                }
            };
            let page = out.pages.len() - 1;
            let dy = mt + y - offset;
            for (i, el) in item.els.iter().enumerate() {
                match el {
                    El::Rect {
                        x,
                        y: ry,
                        w,
                        h,
                        color,
                    } => {
                        let top = ry.max(offset);
                        let bot = (ry + h).min(to);
                        if bot > top + EPS / 10.0 {
                            out.pages[page].push(El::Rect {
                                x: x + ml,
                                y: top + dy,
                                w: *w,
                                h: bot - top,
                                color: *color,
                            });
                        }
                    }
                    _ => {
                        if !placed[i] && (el.top() < to - EPS || !more) {
                            placed[i] = true;
                            let mut e = el.clone();
                            e.translate(ml, dy);
                            out.pages[page].push(e);
                        }
                    }
                }
            }
            for (i, (name, ay)) in item.anchors.iter().enumerate() {
                if !anchors_done[i] && (*ay < to || !more) {
                    anchors_done[i] = true;
                    out.anchors
                        .entry(name.clone())
                        .or_insert((page, mt + y + (ay - offset).max(0.0)));
                }
            }
            if let Some((level, title, by)) = &item.bookmark
                && !bookmark_done
                && (*by < to || !more || first_slice)
            {
                bookmark_done = true;
                out.bookmarks.push(Bookmark {
                    level: *level,
                    title: title.clone(),
                    page,
                    y: mt + y + (by - offset).max(0.0),
                });
            }
            first_slice = false;
            has_content = true;
            y += to - offset;
            offset = to;
            if !more {
                break;
            }
            new_page(&mut out, &mut y, &mut has_content);
        }
    }
    out.heights.push(y);
    // Drop a trailing empty page (e.g. created by a cut exactly at the end).
    if out.pages.len() > 1 && out.pages.last().is_some_and(Vec::is_empty) {
        out.pages.pop();
        out.heights.pop();
    }
    out
}

impl Engine<'_> {
    /// Header / footer text laid out inside the margin band
    /// [`band_top`, `band_top + band_h`); lines that do not fit the band are
    /// dropped so the running text never covers the body.
    fn running(&mut self, text: &str, width: f32, x: f32, band_top: f32, band_h: f32) -> Vec<El> {
        if text.trim().is_empty() || band_h <= 0.0 {
            return Vec::new();
        }
        let size = self.style.font_size * 0.75;
        let mut props = self.props(Role::Body);
        props.span.color = self.style.muted;
        let mut para = Para::new(props.clone(), size);
        para.align = Alignment::Center;
        para.push(text, &props);
        let (layout, spans) = self.shape(&para, Some(width.max(1.0)));
        let h = layout.height().min(band_h);
        let top = band_top + (band_h - h) / 2.0;
        let mut item = FlowItem::default();
        self.emit(&layout, &para, &spans, x, top, &mut item);
        item.els
            .into_iter()
            .filter(|e| match e {
                El::Glyphs(g) => g.bottom <= band_top + band_h + EPS && g.top >= band_top - EPS,
                _ => true,
            })
            .collect()
    }
}

fn plain_html_fallback(source: &str) -> Vec<ir::Block> {
    let t = super::flow::strip_tags(source);
    if t.is_empty() {
        Vec::new()
    } else {
        vec![ir::Block::Paragraph(vec![Inline::Text(t)])]
    }
}

/// Lays out `input` into pages.
///
/// # Errors
///
/// [`ExportError::Cancelled`].
#[allow(clippy::too_many_lines)]
pub fn layout_document(
    input: &LayoutInput<'_>,
    setup: &PageSetup,
    running: &RunningVars,
    cancel: &CancelToken,
) -> Result<PagedDocument, ExportError> {
    cancel.check()?;
    let doc = ir::build(
        input.snapshot,
        input.provider,
        ir::IrOptions {
            preserve_single_newline: input.content.preserve_single_newline,
        },
    );
    let (mt, mb, ml, mr) = setup.margins;
    let content_w = (setup.width - ml - mr).max(20.0);
    let max_box_height = setup
        .height
        .map_or(f32::INFINITY, |h| (h - mt - mb).max(10.0) * 0.95);
    let mut eng = Engine::new(input, max_box_height, content_w);
    eng.top_level = ir::top_level(&doc.headings);
    eng.page_break_top_level = setup.page_break_top_level;
    eng.headings.clone_from(&doc.headings);
    eng.diagnostics.extend(doc.diagnostics.iter().cloned());
    let ctx = Ctx {
        x: 0.0,
        width: content_w,
        tight: false,
    };
    eng.blocks(&doc.blocks, &ctx, cancel)?;
    eng.footnotes(&doc.footnotes, &ctx, cancel)?;
    if !input.append_html.trim().is_empty() {
        let blocks = match input.provider.html(input.append_html) {
            Some(nodes) => crate::html_subset::to_blocks(&nodes),
            None => {
                eng.diagnostics.push(ExportDiagnostic {
                    code: "html_unrendered",
                    detail: "append HTML".into(),
                });
                plain_html_fallback(input.append_html)
            }
        };
        eng.blocks(&blocks, &ctx, cancel)?;
    }
    cancel.check()?;
    let items = std::mem::take(&mut eng.items);
    let paged = paginate(items, setup);
    let total = paged.pages.len();
    let mut pages = Vec::with_capacity(total);
    for (i, mut els) in paged.pages.into_iter().enumerate() {
        cancel.check()?;
        let height = setup
            .height
            .unwrap_or_else(|| mt + paged.heights.get(i).copied().unwrap_or(0.0) + mb);
        let mut page_els = Vec::new();
        if let Some(bg) = input.style.background {
            page_els.push(El::Rect {
                x: 0.0,
                y: 0.0,
                w: setup.width,
                h: height,
                color: bg,
            });
        }
        let header = expand_running(&setup.header, running, i + 1, total);
        let footer = expand_running(&setup.footer, running, i + 1, total);
        page_els.extend(eng.running(&header, content_w, ml, 0.0, mt));
        page_els.extend(eng.running(&footer, content_w, ml, height - mb, mb));
        page_els.append(&mut els);
        pages.push(Page {
            width: setup.width,
            height,
            elements: page_els,
        });
    }
    Ok(PagedDocument {
        pages,
        bookmarks: paged.bookmarks,
        anchors: paged.anchors,
        fonts: std::mem::take(&mut eng.fonts),
        diagnostics: std::mem::take(&mut eng.diagnostics),
        title: doc.title,
    })
}
