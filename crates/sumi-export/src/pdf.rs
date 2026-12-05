//! PDF output with `krilla` (A7, `docs/design/export.md#pdf-pagination-layout`,
//! `#header-footer-metadata`).
//!
//! Text is drawn as real glyphs with their source text (searchable and
//! copyable), headings become nested bookmarks pointing at the position
//! where each heading landed, links become link annotations (internal
//! anchors as go-to destinations), and math / diagram SVGs are embedded as
//! vector graphics through `krilla-svg`.

use std::sync::Arc;

use krilla::Document;
use krilla::action::{Action, LinkAction};
use krilla::annotation::{Annotation, LinkAnnotation, Target};
use krilla::color::rgb;
use krilla::destination::{Destination, XyzDestination};
use krilla::geom::{PathBuilder, Point, Rect, Size, Transform};
use krilla::image::Image;
use krilla::metadata::{DateTime, Metadata};
use krilla::num::NormalizedF32;
use krilla::outline::{Outline, OutlineNode};
use krilla::page::PageSettings;
use krilla::paint::{Fill, Stroke};
use krilla::surface::Surface;
use krilla::text::{Font, GlyphId, KrillaGlyph, Tag};
use krilla_svg::{SurfaceExt, SvgSettings};
use skrifa::MetadataProvider;

use crate::error::ExportError;
use crate::layout::{Bookmark, El, FontEntry, Img, ImgFormat, LinkTarget, PagedDocument};
use crate::snapshot::Rgba;

/// PDF points per CSS px.
pub const PT_PER_PX: f32 = 0.75;

/// A calendar timestamp for the PDF creation date (from the caller's clock).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PdfDate {
    /// Year.
    pub year: u16,
    /// Month 1–12.
    pub month: u8,
    /// Day 1–31.
    pub day: u8,
    /// Hour 0–23.
    pub hour: u8,
    /// Minute.
    pub minute: u8,
    /// Second.
    pub second: u8,
}

/// Document information written to the PDF.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PdfMetadata {
    /// Title (file metadata `title`, else the file name).
    pub title: String,
    /// Author (file metadata `author`, else the profile author).
    pub author: Option<String>,
    /// Creation date; `None` omits it (deterministic output).
    pub created: Option<PdfDate>,
}

fn color(c: Rgba) -> (rgb::Color, NormalizedF32) {
    (
        rgb::Color::new(c.r, c.g, c.b),
        NormalizedF32::new(f32::from(c.a) / 255.0).unwrap_or(NormalizedF32::ONE),
    )
}

fn fill(c: Rgba) -> Fill {
    let (paint, opacity) = color(c);
    Fill {
        paint: paint.into(),
        opacity,
        rule: krilla::paint::FillRule::default(),
    }
}

fn krilla_font(e: &FontEntry) -> Option<Font> {
    let data: Arc<dyn AsRef<[u8]> + Send + Sync> = Arc::new(e.data.clone());
    let data = krilla::Data::from(data);
    if e.coords.iter().all(|c| *c == 0) {
        return Font::new(data, e.index);
    }
    // Denormalize the variation coordinates to user-space axis values.
    let font = skrifa::FontRef::from_index(e.data.as_ref(), e.index).ok()?;
    let coords: Vec<(Tag, f32)> = font
        .axes()
        .iter()
        .zip(&e.coords)
        .map(|(axis, &bits)| {
            let n = f32::from(bits) / 16384.0;
            let (min, def, max) = (axis.min_value(), axis.default_value(), axis.max_value());
            let v = if n < 0.0 {
                def + n * (def - min)
            } else {
                def + n * (max - def)
            };
            (Tag::new(&axis.tag().to_be_bytes()), v)
        })
        .collect();
    Font::new_variable(data, e.index, &coords)
}

fn rect_path(x: f32, y: f32, w: f32, h: f32) -> Option<krilla::geom::Path> {
    let mut pb = PathBuilder::new();
    pb.push_rect(Rect::from_xywh(x, y, w.max(0.01), h.max(0.01))?);
    pb.finish()
}

fn image_of(img: &Img) -> Option<Image> {
    match img {
        Img::Raster {
            rgba,
            width,
            height,
            original,
        } => {
            let from_original = original.as_ref().and_then(|(f, bytes)| {
                let data = krilla::Data::from(bytes.clone());
                match f {
                    ImgFormat::Png => Image::from_png(data, true).ok(),
                    ImgFormat::Jpeg => Image::from_jpeg(data, true).ok(),
                }
            });
            Some(from_original.unwrap_or_else(|| Image::from_rgba8(rgba.clone(), *width, *height)))
        }
        Img::Svg(_) => None,
    }
}

fn draw(surface: &mut Surface<'_>, el: &El, fonts: &[Option<Font>]) {
    match el {
        El::Rect { x, y, w, h, color } => {
            if let Some(p) = rect_path(*x, *y, *w, *h) {
                surface.set_stroke(None);
                surface.set_fill(Some(fill(*color)));
                surface.draw_path(&p);
            }
        }
        El::Glyphs(g) => {
            let Some(Some(font)) = fonts.get(g.font) else {
                return;
            };
            let size = g.size.max(0.01);
            let glyphs: Vec<KrillaGlyph> = g
                .glyphs
                .iter()
                .map(|p| {
                    KrillaGlyph::new(
                        GlyphId::new(p.id),
                        p.advance / size,
                        p.x / size,
                        -p.y / size,
                        0.0,
                        p.text.clone(),
                        None,
                    )
                })
                .collect();
            surface.set_fill(Some(fill(g.color)));
            if g.embolden {
                let (paint, opacity) = color(g.color);
                surface.set_stroke(Some(Stroke {
                    paint: paint.into(),
                    width: size * 0.03,
                    opacity,
                    ..Stroke::default()
                }));
            } else {
                surface.set_stroke(None);
            }
            let skewed = g.skew.is_some_and(|s| s.abs() > f32::EPSILON);
            if let Some(s) = g.skew.filter(|_| skewed) {
                let t = s.to_radians().tan();
                surface.push_transform(&Transform::from_row(1.0, 0.0, -t, 1.0, t * g.y, 0.0));
            }
            surface.draw_glyphs(
                Point::from_xy(g.x, g.y),
                &glyphs,
                font.clone(),
                &g.text,
                size,
                false,
            );
            if skewed {
                surface.pop();
            }
            surface.set_stroke(None);
        }
        El::Image { x, y, w, h, img } => {
            let Some(size) = Size::from_wh(w.max(0.01), h.max(0.01)) else {
                return;
            };
            surface.push_transform(&Transform::from_translate(*x, *y));
            match img.as_ref() {
                Img::Svg(tree) => {
                    surface.draw_svg(tree, size, SvgSettings::default());
                }
                raster => {
                    if let Some(image) = image_of(raster) {
                        surface.draw_image(image, size);
                    }
                }
            }
            surface.pop();
        }
        El::Link { .. } => {}
    }
}

/// Nested bookmarks: each heading is a child of the nearest preceding
/// heading with a smaller level.
fn outline(bookmarks: &[Bookmark]) -> Outline {
    fn attach(stack: &mut [(u8, OutlineNode)], root: &mut Vec<OutlineNode>, n: OutlineNode) {
        match stack.last_mut() {
            Some((_, parent)) => parent.push_child(n),
            None => root.push(n),
        }
    }
    let mut root = Vec::new();
    let mut stack: Vec<(u8, OutlineNode)> = Vec::new();
    for bm in bookmarks {
        while stack.last().is_some_and(|(l, _)| *l >= bm.level) {
            if let Some((_, n)) = stack.pop() {
                attach(&mut stack, &mut root, n);
            }
        }
        let node = OutlineNode::new(
            bm.title.clone(),
            XyzDestination::new(bm.page, Point::from_xy(0.0, bm.y * PT_PER_PX)),
        );
        stack.push((bm.level, node));
    }
    while let Some((_, n)) = stack.pop() {
        attach(&mut stack, &mut root, n);
    }
    let mut o = Outline::new();
    for n in root {
        o.push_child(n);
    }
    o
}

/// Writes the paged document as a PDF.
///
/// # Errors
///
/// [`ExportError::Pdf`] when serialization fails.
pub fn write_pdf(doc: &PagedDocument, meta: &PdfMetadata) -> Result<Vec<u8>, ExportError> {
    let mut pdf = Document::new();
    let fonts: Vec<Option<Font>> = doc.fonts.iter().map(krilla_font).collect();
    for page in &doc.pages {
        let settings = PageSettings::from_wh(page.width * PT_PER_PX, page.height * PT_PER_PX)
            .ok_or_else(|| ExportError::Pdf("invalid page size".into()))?;
        let mut p = pdf.start_page_with(settings);
        let mut links = Vec::new();
        {
            let mut surface = p.surface();
            surface.push_transform(&Transform::from_scale(PT_PER_PX, PT_PER_PX));
            for el in &page.elements {
                if let El::Link { x, y, w, h, target } = el {
                    links.push((*x, *y, *w, *h, target.clone()));
                } else {
                    draw(&mut surface, el, &fonts);
                }
            }
            surface.pop();
            surface.finish();
        }
        for (x, y, w, h, target) in links {
            let Some(rect) = Rect::from_xywh(
                x * PT_PER_PX,
                y * PT_PER_PX,
                w.max(0.5) * PT_PER_PX,
                h.max(0.5) * PT_PER_PX,
            ) else {
                continue;
            };
            let target = match target {
                LinkTarget::Url(u) => Target::Action(Action::Link(LinkAction::new(u))),
                LinkTarget::Anchor(a) => match doc.anchors.get(&a) {
                    Some((page, ay)) => Target::Destination(Destination::Xyz(XyzDestination::new(
                        *page,
                        Point::from_xy(0.0, ay * PT_PER_PX),
                    ))),
                    None => continue,
                },
            };
            p.add_annotation(Annotation::new_link(
                LinkAnnotation::new(rect, target),
                None,
            ));
        }
        p.finish();
    }
    pdf.set_outline(outline(&doc.bookmarks));
    let mut m = Metadata::new()
        .title(meta.title.clone())
        .creator("Sumi".to_owned());
    if let Some(a) = meta.author.as_ref().filter(|a| !a.trim().is_empty()) {
        m = m.authors(vec![a.clone()]);
    }
    if let Some(d) = meta.created {
        m = m.creation_date(
            DateTime::new(d.year)
                .month(d.month)
                .day(d.day)
                .hour(d.hour)
                .minute(d.minute)
                .second(d.second),
        );
    }
    pdf.set_metadata(m);
    pdf.finish().map_err(|e| ExportError::Pdf(format!("{e:?}")))
}
