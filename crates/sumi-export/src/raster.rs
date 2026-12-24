//! Image export: rasterizes the paged layout (one long page) with
//! `tiny-skia` / `resvg` ([A7](../../../docs/architecture.md#a7),
//! `docs/design/export.md#image-export`).
//!
//! Glyph outlines come from the same fonts `parley` chose (through
//! `skrifa`), so the image matches the PDF layout. The whole document is one
//! image, so there are no seams between tiles.

use resvg::tiny_skia::{
    self, FillRule, Paint, PathBuilder, Pixmap, PixmapPaint, Rect, Stroke, Transform,
};
use skrifa::MetadataProvider;
use skrifa::instance::{LocationRef, NormalizedCoord, Size};
use skrifa::outline::{DrawSettings, OutlinePen};

use crate::error::ExportError;
use crate::layout::{El, FontEntry, GlyphItem, Img, Page, PagedDocument};
use crate::snapshot::Rgba;

/// Maximum number of pixels of an exported image (256 Mpx, 1 GiB RGBA).
pub const MAX_PIXELS: u64 = 256 * 1024 * 1024;

/// Output encoding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RasterFormat {
    /// PNG.
    Png,
    /// JPEG with the given quality (1–100).
    Jpeg(u8),
}

impl RasterFormat {
    /// From the target extension: `.jpg` / `.jpeg` → JPEG (quality 92),
    /// anything else → PNG.
    #[must_use]
    pub fn from_extension(ext: Option<&str>) -> Self {
        match ext.map(str::to_ascii_lowercase).as_deref() {
            Some("jpg" | "jpeg") => Self::Jpeg(92),
            _ => Self::Png,
        }
    }
}

fn paint(c: Rgba) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color_rgba8(c.r, c.g, c.b, c.a);
    p.anti_alias = true;
    p
}

struct Pen<'a> {
    pb: &'a mut PathBuilder,
    x: f32,
    y: f32,
}

impl OutlinePen for Pen<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        self.pb.move_to(self.x + x, self.y - y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.pb.line_to(self.x + x, self.y - y);
    }
    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        self.pb
            .quad_to(self.x + cx0, self.y - cy0, self.x + x, self.y - y);
    }
    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.pb.cubic_to(
            self.x + cx0,
            self.y - cy0,
            self.x + cx1,
            self.y - cy1,
            self.x + x,
            self.y - y,
        );
    }
    fn close(&mut self) {
        self.pb.close();
    }
}

fn draw_glyphs(pix: &mut Pixmap, g: &GlyphItem, fonts: &[FontEntry], base: Transform) {
    let Some(entry) = fonts.get(g.font) else {
        return;
    };
    let Ok(font) = skrifa::FontRef::from_index(entry.data.as_ref(), entry.index) else {
        return;
    };
    let coords: Vec<NormalizedCoord> = entry
        .coords
        .iter()
        .map(|b| NormalizedCoord::from_bits(*b))
        .collect();
    let outlines = font.outline_glyphs();
    let mut pb = PathBuilder::new();
    let mut pen_x = g.x;
    for p in &g.glyphs {
        if let Some(o) = outlines.get(skrifa::GlyphId::new(p.id)) {
            let mut pen = Pen {
                pb: &mut pb,
                x: pen_x + p.x,
                y: g.y + p.y,
            };
            let settings = DrawSettings::unhinted(Size::new(g.size), LocationRef::new(&coords));
            let _ = o.draw(settings, &mut pen);
        }
        pen_x += p.advance;
    }
    let Some(path) = pb.finish() else {
        return;
    };
    let mut t = base;
    if let Some(s) = g.skew.filter(|s| s.abs() > f32::EPSILON) {
        let k = s.to_radians().tan();
        t = t.pre_concat(Transform::from_row(1.0, 0.0, -k, 1.0, k * g.y, 0.0));
    }
    let p = paint(g.color);
    pix.fill_path(&path, &p, FillRule::Winding, t, None);
    if g.embolden {
        let stroke = Stroke {
            width: g.size * 0.03,
            ..Stroke::default()
        };
        pix.stroke_path(&path, &p, &stroke, t, None);
    }
}

fn premultiplied(rgba: &[u8], w: u32, h: u32) -> Option<Pixmap> {
    let mut data = Vec::with_capacity(rgba.len());
    for px in rgba.as_chunks::<4>().0 {
        let a = u16::from(px[3]);
        let m = |c: u8| u8::try_from((u16::from(c) * a + 127) / 255).unwrap_or(255);
        data.extend_from_slice(&[m(px[0]), m(px[1]), m(px[2]), px[3]]);
    }
    Pixmap::from_vec(data, tiny_skia::IntSize::from_wh(w, h)?)
}

/// Rasterizes page `index` of `doc` at `ratio` device pixels per px on a
/// white background.
///
/// # Errors
///
/// [`ExportError::Image`] when the page does not exist or the image would
/// exceed [`MAX_PIXELS`].
pub fn rasterize(doc: &PagedDocument, index: usize, ratio: f32) -> Result<Pixmap, ExportError> {
    let page: &Page = doc
        .pages
        .get(index)
        .ok_or_else(|| ExportError::Image("no such page".into()))?;
    let fonts: &[FontEntry] = &doc.fonts;
    let w = (page.width * ratio).round().max(1.0) as u32;
    let h = (page.height * ratio).round().max(1.0) as u32;
    if u64::from(w) * u64::from(h) > MAX_PIXELS {
        return Err(ExportError::Image(format!("image too large: {w}x{h}")));
    }
    let mut pix =
        Pixmap::new(w, h).ok_or_else(|| ExportError::Image(format!("cannot allocate {w}x{h}")))?;
    pix.fill(tiny_skia::Color::WHITE);
    let base = Transform::from_scale(ratio, ratio);
    for el in &page.elements {
        match el {
            El::Rect { x, y, w, h, color } => {
                if let Some(r) = Rect::from_xywh(*x, *y, w.max(0.01), h.max(0.01)) {
                    pix.fill_rect(r, &paint(*color), base, None);
                }
            }
            El::Glyphs(g) => draw_glyphs(&mut pix, g, fonts, base),
            El::Image { x, y, w, h, img } => match img.as_ref() {
                Img::Svg(tree) => {
                    let s = tree.size();
                    let t = base
                        .pre_translate(*x, *y)
                        .pre_scale(w / s.width().max(0.01), h / s.height().max(0.01));
                    resvg::render(tree, t, &mut pix.as_mut());
                }
                Img::Raster {
                    rgba,
                    width,
                    height,
                    ..
                } => {
                    if let Some(src) = premultiplied(rgba, *width, *height) {
                        let t = base
                            .pre_translate(*x, *y)
                            .pre_scale(w / (*width).max(1) as f32, h / (*height).max(1) as f32);
                        let pp = PixmapPaint {
                            quality: tiny_skia::FilterQuality::Bicubic,
                            ..PixmapPaint::default()
                        };
                        pix.draw_pixmap(0, 0, src.as_ref(), &pp, t, None);
                    }
                }
            },
            El::Link { .. } => {}
        }
    }
    Ok(pix)
}

/// Rasterizes an SVG picture to PNG at twice its size, on a transparent
/// background (Copy Image Content).
///
/// # Errors
///
/// [`ExportError::Image`] for an invalid or too large picture.
pub fn svg_to_png(svg: &str) -> Result<Vec<u8>, ExportError> {
    const RATIO: f32 = 2.0;
    let fonts = svg.contains("<text").then(|| {
        let mut db = resvg::usvg::fontdb::Database::new();
        db.load_system_fonts();
        std::sync::Arc::new(db)
    });
    let tree = resvg::usvg::Tree::from_str(svg, &crate::layout::svg_options(fonts))
        .map_err(|e| ExportError::Image(e.to_string()))?;
    let w = (tree.size().width() * RATIO).ceil().max(1.0) as u32;
    let h = (tree.size().height() * RATIO).ceil().max(1.0) as u32;
    if u64::from(w) * u64::from(h) > MAX_PIXELS {
        return Err(ExportError::Image(format!("image too large: {w}x{h}")));
    }
    let mut pix =
        Pixmap::new(w, h).ok_or_else(|| ExportError::Image(format!("cannot allocate {w}x{h}")))?;
    resvg::render(
        &tree,
        Transform::from_scale(RATIO, RATIO),
        &mut pix.as_mut(),
    );
    encode(&pix, RasterFormat::Png)
}

/// Encodes a rasterized page.
///
/// # Errors
///
/// [`ExportError::Image`] on encoder failure.
pub fn encode(pix: &Pixmap, format: RasterFormat) -> Result<Vec<u8>, ExportError> {
    match format {
        RasterFormat::Png => pix
            .encode_png()
            .map_err(|e| ExportError::Image(e.to_string())),
        RasterFormat::Jpeg(q) => {
            // Opaque white background: drop alpha.
            let rgb: Vec<u8> = pix
                .data()
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|p| [p[0], p[1], p[2]])
                .collect();
            let mut out = Vec::new();
            let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, q.clamp(1, 100));
            image::ImageEncoder::write_image(
                enc,
                &rgb,
                pix.width(),
                pix.height(),
                image::ExtendedColorType::Rgb8,
            )
            .map_err(|e| ExportError::Image(e.to_string()))?;
            Ok(out)
        }
    }
}
