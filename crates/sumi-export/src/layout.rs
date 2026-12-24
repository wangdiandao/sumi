//! Headless paged layout ([A7](../../../docs/architecture.md#a7),
//! `docs/design/export.md#pdf-pagination-layout`).
//!
//! The export model is laid out with `parley` (shaping, bidi, line breaking,
//! font fallback through `fontique`) into vertical flow items, which are
//! then paginated: text breaks between lines, table rows and images are kept
//! whole when they fit a page, a heading is kept with the following line,
//! and "page break between top-level headings" starts a new page before
//! every highest-level heading. The same result feeds the PDF writer, the
//! printing PDF and (as one long page) the image export.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use parley::fontique::{Blob, Collection, CollectionOptions, SourceCache};
use parley::{
    Alignment, FontContext, FontFamily, FontFamilyName, GenericFamily, LayoutContext, VerticalAlign,
};
use resvg::usvg;

use crate::html::ContentOptions;
use crate::ir::{self, ExportDiagnostic, Inline};
use crate::snapshot::{
    ExportSnapshot, RenderProvider, Rendered, RenderedSvg, ResourceLoader, Rgba,
};

mod flow;
mod paginate;
mod shape;

/// CSS px per millimetre.
pub const PX_PER_MM: f32 = 96.0 / 25.4;

/// Visual tokens for the paged layout, taken from the export theme.
#[derive(Debug, Clone, PartialEq)]
pub struct ExportStyle {
    /// Body font families in preference order.
    pub body_fonts: Vec<String>,
    /// Heading font families (empty = body).
    pub heading_fonts: Vec<String>,
    /// Monospace font families.
    pub mono_fonts: Vec<String>,
    /// Body font size in px.
    pub font_size: f32,
    /// Line height as a multiple of the font size.
    pub line_height: f32,
    /// Code font size in em.
    pub code_font_size: f32,
    /// Heading sizes in em (H1–H6).
    pub heading_sizes: [f32; 6],
    /// Heading weights (H1–H6).
    pub heading_weights: [u16; 6],
    /// Justify body paragraphs.
    pub justify: bool,
    /// Text color.
    pub text: Rgba,
    /// Muted text (header, footer, callout titles).
    pub muted: Rgba,
    /// Links.
    pub link: Rgba,
    /// Rules and table grid.
    pub border: Rgba,
    /// Code background.
    pub code_background: Rgba,
    /// Highlight background.
    pub highlight: Rgba,
    /// Page background; `None` = none (white paper).
    pub background: Option<Rgba>,
    /// Block quote rule width in px.
    pub quote_rule_width: f32,
    /// Table grid line width in px.
    pub table_grid_width: f32,
    /// Horizontal rule thickness in px.
    pub hr_thickness: f32,
    /// Code block padding in px.
    pub code_padding: f32,
}

impl Default for ExportStyle {
    fn default() -> Self {
        Self {
            body_fonts: Vec::new(),
            heading_fonts: Vec::new(),
            mono_fonts: Vec::new(),
            font_size: 16.0,
            line_height: 1.6,
            code_font_size: 0.9,
            heading_sizes: [2.0, 1.5, 1.25, 1.0, 0.875, 0.85],
            heading_weights: [700; 6],
            justify: false,
            text: Rgba::rgb(0x33, 0x33, 0x33),
            muted: Rgba::rgb(0x77, 0x77, 0x77),
            link: Rgba::rgb(0x41, 0x83, 0xc4),
            border: Rgba::rgb(0xdd, 0xdd, 0xdd),
            code_background: Rgba::rgb(0xf5, 0xf5, 0xf5),
            highlight: Rgba::rgb(0xff, 0xf0, 0x8a),
            background: None,
            quote_rule_width: 4.0,
            table_grid_width: 1.0,
            hr_thickness: 1.0,
            code_padding: 12.0,
        }
    }
}

impl ExportStyle {
    /// Maps the theme's typography, color and block tokens (A1).
    #[must_use]
    pub fn from_theme(theme: &sumi_theme::Theme) -> Self {
        let t = &theme.typography;
        let h = &t.headings;
        let hs = [&h.h1, &h.h2, &h.h3, &h.h4, &h.h5, &h.h6];
        let bg = Rgba::from(theme.colors.background);
        Self {
            body_fonts: theme.fonts.body.clone(),
            heading_fonts: theme.fonts.heading.clone().unwrap_or_default(),
            mono_fonts: theme.fonts.monospace.clone(),
            font_size: t.root_font_size,
            line_height: t.line_height,
            code_font_size: t.code_font_size,
            heading_sizes: hs.map(|x| x.size),
            heading_weights: hs.map(|x| x.weight),
            justify: matches!(t.body_align, sumi_theme::BodyAlign::Justify),
            text: theme.colors.foreground.into(),
            muted: theme.colors.muted_foreground.into(),
            link: theme.colors.link.into(),
            border: theme.colors.border.into(),
            code_background: theme.colors.code_background.into(),
            highlight: theme.colors.warning_background.into(),
            background: (bg != Rgba::rgb(255, 255, 255)).then_some(bg),
            quote_rule_width: theme.blocks.blockquote_rule_width,
            table_grid_width: theme.blocks.table_grid_width,
            hr_thickness: theme.blocks.hr_thickness,
            code_padding: theme.blocks.code_block_padding,
        }
    }
}

/// Fonts for the layout: bundled / theme font files as bytes plus the
/// system fonts through `fontique` for fallback.
#[derive(Debug, Clone, Default)]
pub struct FontSet {
    /// Font files (TTF / OTF / TTC).
    pub fonts: Vec<Arc<Vec<u8>>>,
    /// Also use system fonts (named families and per-script fallback).
    pub system_fonts: bool,
}

impl FontSet {
    /// System fonts only.
    #[must_use]
    pub fn system() -> Self {
        Self {
            fonts: Vec::new(),
            system_fonts: true,
        }
    }
}

/// Page geometry and running content.
#[derive(Debug, Clone, PartialEq)]
pub struct PageSetup {
    /// Page width in px.
    pub width: f32,
    /// Page height in px; `None` = one page as tall as the content.
    pub height: Option<f32>,
    /// Margins (top, bottom, left, right) in px.
    pub margins: (f32, f32, f32, f32),
    /// Header template.
    pub header: String,
    /// Footer template.
    pub footer: String,
    /// Page break before every highest-level heading.
    pub page_break_top_level: bool,
}

/// Values for the header / footer variables.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RunningVars {
    /// `${title}`.
    pub title: String,
    /// `${author}`.
    pub author: String,
    /// `${today}` (formatted by the caller from its clock).
    pub today: String,
}

/// Substitutes `${title}`, `${author}`, `${pageNo}`, `${totalPages}` and
/// `${today}` in a header / footer template; other text is kept.
#[must_use]
pub fn expand_running(template: &str, vars: &RunningVars, page_no: usize, total: usize) -> String {
    template
        .replace("${title}", &vars.title)
        .replace("${author}", &vars.author)
        .replace("${pageNo}", &page_no.to_string())
        .replace("${totalPages}", &total.to_string())
        .replace("${today}", &vars.today)
}

/// A decoded image.
#[derive(Debug)]
pub(crate) enum Img {
    Raster {
        rgba: Vec<u8>,
        width: u32,
        height: u32,
        /// Original PNG / JPEG bytes embedded as-is in the PDF.
        original: Option<(ImgFormat, Vec<u8>)>,
    },
    Svg(Arc<usvg::Tree>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ImgFormat {
    Png,
    Jpeg,
}

/// A link target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LinkTarget {
    Url(String),
    Anchor(String),
}

/// A glyph with its cluster's byte range in the run text.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PGlyph {
    pub id: u32,
    /// Offset from the pen position.
    pub x: f32,
    /// Offset from the baseline (down positive).
    pub y: f32,
    pub advance: f32,
    pub text: Range<usize>,
}

/// A run of glyphs in one font, size and color.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct GlyphItem {
    pub font: usize,
    pub size: f32,
    pub color: Rgba,
    /// Pen start (baseline).
    pub x: f32,
    pub y: f32,
    pub glyphs: Vec<PGlyph>,
    pub text: String,
    pub embolden: bool,
    pub skew: Option<f32>,
    /// Line box extent (for pagination).
    pub top: f32,
    pub bottom: f32,
}

/// A positioned drawing element.
#[derive(Debug, Clone)]
pub(crate) enum El {
    Glyphs(GlyphItem),
    Rect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        color: Rgba,
    },
    Image {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        img: Arc<Img>,
    },
    Link {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        target: LinkTarget,
    },
}

impl El {
    fn top(&self) -> f32 {
        match self {
            Self::Glyphs(g) => g.top,
            Self::Rect { y, .. } | Self::Image { y, .. } | Self::Link { y, .. } => *y,
        }
    }

    fn translate(&mut self, dx: f32, dy: f32) {
        match self {
            Self::Glyphs(g) => {
                g.x += dx;
                g.y += dy;
                g.top += dy;
                g.bottom += dy;
            }
            Self::Rect { x, y, .. } | Self::Image { x, y, .. } | Self::Link { x, y, .. } => {
                *x += dx;
                *y += dy;
            }
        }
    }
}

/// A font used by the layout.
#[derive(Debug, Clone)]
pub(crate) struct FontEntry {
    pub data: Blob<u8>,
    pub index: u32,
    /// Normalized variation coordinates (F2Dot14 bits).
    pub coords: Vec<i16>,
}

/// One laid-out page.
#[derive(Debug, Clone)]
pub struct Page {
    /// Width in px.
    pub width: f32,
    /// Height in px.
    pub height: f32,
    pub(crate) elements: Vec<El>,
}

impl Page {
    /// Text drawn on the page, in drawing order (for tests and search).
    #[must_use]
    pub fn text(&self) -> String {
        let mut s = String::new();
        for e in &self.elements {
            if let El::Glyphs(g) = e {
                s.push_str(&g.text);
            }
        }
        s
    }
}

/// A heading bookmark: where the heading actually landed.
#[derive(Debug, Clone, PartialEq)]
pub struct Bookmark {
    /// Heading level 1–6.
    pub level: u8,
    /// Heading text.
    pub title: String,
    /// Page index (0-based).
    pub page: usize,
    /// Top of the heading on that page in px.
    pub y: f32,
}

/// The paged layout result shared by PDF, printing and image export.
#[derive(Debug, Clone)]
pub struct PagedDocument {
    /// Pages.
    pub pages: Vec<Page>,
    /// Heading bookmarks in document order.
    pub bookmarks: Vec<Bookmark>,
    /// Anchor positions (page, y) for internal links.
    pub(crate) anchors: HashMap<String, (usize, f32)>,
    pub(crate) fonts: Vec<FontEntry>,
    /// Render and resource problems (placeholders were laid out instead).
    pub diagnostics: Vec<ExportDiagnostic>,
    /// Document title.
    pub title: String,
}

/// Inputs of a layout run.
#[derive(Clone, Copy)]
pub struct LayoutInput<'a> {
    /// Frozen snapshot.
    pub snapshot: &'a ExportSnapshot,
    /// Render results from the export barrier.
    pub provider: &'a dyn RenderProvider,
    /// Image loader.
    pub loader: &'a dyn ResourceLoader,
    /// Export theme tokens.
    pub style: &'a ExportStyle,
    /// Fonts.
    pub fonts: &'a FontSet,
    /// Content options.
    pub content: ContentOptions,
    /// Extra HTML appended to the body (PDF profile).
    pub append_html: &'a str,
}

impl std::fmt::Debug for LayoutInput<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LayoutInput")
            .field("style", self.style)
            .field("content", &self.content)
            .finish_non_exhaustive()
    }
}

// ---------------------------------------------------------------------------
// Text building
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Brush(u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    Body,
    Heading,
    Mono,
}

#[derive(Debug, Clone, PartialEq)]
struct SpanStyle {
    color: Rgba,
    background: Option<Rgba>,
    underline: bool,
    strike: bool,
    link: Option<LinkTarget>,
}

#[derive(Debug, Clone, PartialEq)]
struct Props {
    role: Role,
    weight: u16,
    italic: bool,
    scale: f32,
    valign: Option<VerticalAlign>,
    span: SpanStyle,
}

enum BoxContent {
    Img(Arc<Img>),
}

struct BoxSpec {
    byte: usize,
    width: f32,
    height: f32,
    baseline: Option<f32>,
    content: BoxContent,
    link: Option<LinkTarget>,
}

struct Para {
    text: String,
    runs: Vec<(Range<usize>, Props)>,
    boxes: Vec<BoxSpec>,
    base: Props,
    size: f32,
    align: Alignment,
    anchors: Vec<(String, usize)>,
}

impl Para {
    fn new(base: Props, size: f32) -> Self {
        Self {
            text: String::new(),
            runs: Vec::new(),
            boxes: Vec::new(),
            base,
            size,
            align: Alignment::Start,
            anchors: Vec::new(),
        }
    }

    fn push(&mut self, s: &str, p: &Props) {
        if s.is_empty() {
            return;
        }
        let start = self.text.len();
        self.text.push_str(s);
        self.runs.push((start..self.text.len(), p.clone()));
    }
}

// ---------------------------------------------------------------------------
// Flow
// ---------------------------------------------------------------------------

#[derive(Debug, Default)]
struct FlowItem {
    gap: f32,
    height: f32,
    els: Vec<El>,
    breaks: Vec<f32>,
    break_before: bool,
    keep_with_next: bool,
    anchors: Vec<(String, f32)>,
    bookmark: Option<(u8, String, f32)>,
}

#[derive(Clone)]
enum Deco {
    Rule {
        x: f32,
        w: f32,
        color: Rgba,
        started: bool,
    },
}

struct Marker {
    text: String,
    /// A task checkbox (drawn, so it never depends on symbol fonts).
    checkbox: Option<bool>,
    right: f32,
    color: Rgba,
}

#[derive(Clone, Copy)]
struct Ctx {
    x: f32,
    width: f32,
    tight: bool,
}

struct Engine<'a> {
    fcx: FontContext,
    lcx: LayoutContext<Brush>,
    style: &'a ExportStyle,
    loader: &'a dyn ResourceLoader,
    fonts: Vec<FontEntry>,
    font_keys: HashMap<(u64, u32, Vec<i16>), usize>,
    svg_fonts: Option<Arc<usvg::fontdb::Database>>,
    font_set: &'a FontSet,
    images: HashMap<String, Option<Arc<Img>>>,
    diagnostics: Vec<ExportDiagnostic>,
    items: Vec<FlowItem>,
    marker: Option<Marker>,
    top_level: Option<u8>,
    seen_content: bool,
    max_box_height: f32,
    cur_width: f32,
    decos: Vec<Deco>,
    list_depth: usize,
    page_break_top_level: bool,
    pending_anchor: Option<String>,
    headings: Vec<ir::HeadingRef>,
}

fn family(names: &[String], generic: GenericFamily) -> FontFamily<'static> {
    let mut v: Vec<FontFamilyName<'static>> = names
        .iter()
        .map(|n| FontFamilyName::Named(n.clone().into()))
        .collect();
    v.push(FontFamilyName::Generic(generic));
    FontFamily::List(v.into())
}

pub(crate) fn svg_options(fontdb: Option<Arc<usvg::fontdb::Database>>) -> usvg::Options<'static> {
    // Only embedded data URLs; SVGs never read files or the network.
    let mut o = usvg::Options {
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_data: usvg::ImageHrefResolver::default_data_resolver(),
            resolve_string: Box::new(|_, _| None),
        },
        ..usvg::Options::default()
    };
    if let Some(db) = fontdb {
        o.fontdb = db;
    }
    o
}

impl Engine<'_> {
    fn svg_tree(&mut self, svg: &str) -> Result<Arc<usvg::Tree>, String> {
        let db = if svg.contains("<text") {
            if self.svg_fonts.is_none() {
                let mut db = usvg::fontdb::Database::new();
                if self.font_set.system_fonts {
                    db.load_system_fonts();
                }
                for f in &self.font_set.fonts {
                    db.load_font_data(f.as_ref().clone());
                }
                self.svg_fonts = Some(Arc::new(db));
            }
            self.svg_fonts.clone()
        } else {
            None
        };
        usvg::Tree::from_str(svg, &svg_options(db))
            .map(Arc::new)
            .map_err(|e| e.to_string())
    }

    fn load_image(&mut self, dest: &str) -> Option<Arc<Img>> {
        if let Some(c) = self.images.get(dest) {
            return c.clone();
        }
        let r = self
            .loader
            .load(dest)
            .and_then(|bytes| decode_image(self, &bytes));
        let img = match r {
            Ok(i) => Some(Arc::new(i)),
            Err(e) => {
                self.diagnostics.push(ExportDiagnostic {
                    code: "image_failed",
                    detail: format!("{dest}: {e}"),
                });
                None
            }
        };
        self.images.insert(dest.to_owned(), img.clone());
        img
    }

    fn font_index(&mut self, data: &parley::FontData, bits: Vec<i16>) -> usize {
        let key = (data.data.id(), data.index, bits.clone());
        if let Some(&i) = self.font_keys.get(&key) {
            return i;
        }
        let i = self.fonts.len();
        self.fonts.push(FontEntry {
            data: data.data.clone(),
            index: data.index,
            coords: bits,
        });
        self.font_keys.insert(key, i);
        i
    }

    fn props(&self, role: Role) -> Props {
        Props {
            role,
            weight: 400,
            italic: false,
            scale: 1.0,
            valign: None,
            span: SpanStyle {
                color: self.style.text,
                background: None,
                underline: false,
                strike: false,
                link: None,
            },
        }
    }

    // ----- inline → Para -----

    fn inlines(&mut self, para: &mut Para, inl: &[Inline], p: &Props) {
        for i in inl {
            self.inline(para, i, p);
        }
    }

    fn inline(&mut self, para: &mut Para, i: &Inline, p: &Props) {
        let mut q = p.clone();
        match i {
            Inline::Text(s) => para.push(s, p),
            Inline::Code(s) => {
                q.role = Role::Mono;
                q.scale *= self.style.code_font_size;
                q.span.background = Some(self.style.code_background);
                para.push(s, &q);
            }
            Inline::SoftBreak => para.push(" ", p),
            Inline::HardBreak => para.push("\n", p),
            Inline::Emph(c) => {
                q.italic = true;
                self.inlines(para, c, &q);
            }
            Inline::Strong(c) => {
                q.weight = 700;
                self.inlines(para, c, &q);
            }
            Inline::Strike(c) => {
                q.span.strike = true;
                self.inlines(para, c, &q);
            }
            Inline::Highlight(c) => {
                q.span.background = Some(self.style.highlight);
                self.inlines(para, c, &q);
            }
            Inline::Sub(c) => {
                q.valign = Some(VerticalAlign::SUB);
                q.scale *= 0.75;
                self.inlines(para, c, &q);
            }
            Inline::Sup(c) => {
                q.valign = Some(VerticalAlign::SUPER);
                q.scale *= 0.75;
                self.inlines(para, c, &q);
            }
            Inline::Underline(c) => {
                q.span.underline = true;
                self.inlines(para, c, &q);
            }
            Inline::Link { dest, content, .. } => {
                q.span.color = self.style.link;
                q.span.underline = true;
                q.span.link = Some(match dest.strip_prefix('#') {
                    Some(a) => LinkTarget::Anchor(crate::snapshot::percent_decode(a)),
                    None => LinkTarget::Url(dest.clone()),
                });
                self.inlines(para, content, &q);
            }
            Inline::Image { dest, alt, .. } => match self.load_image(dest) {
                Some(img) => {
                    let (w, h) = img_size(&img);
                    let (w, h) = fit(w, h, self.cur_width(), self.max_box_height);
                    self.push_box(para, w, h, None, BoxContent::Img(img), p.span.link.clone());
                }
                None => {
                    q.span.color = self.style.muted;
                    para.push(&format!("[{alt}]"), &q);
                }
            },
            Inline::Math { tex, rendered } => self.math_inline(para, tex, rendered, p),
            Inline::FootnoteRef { number } => {
                q.valign = Some(VerticalAlign::SUPER);
                q.scale *= 0.75;
                q.span.color = self.style.link;
                q.span.link = Some(LinkTarget::Anchor(format!("fn-{number}")));
                if para
                    .anchors
                    .iter()
                    .all(|(a, _)| *a != format!("fnref-{number}"))
                {
                    para.anchors
                        .push((format!("fnref-{number}"), para.text.len()));
                }
                para.push(&number.to_string(), &q);
            }
            Inline::Html(raw) => {
                let tag = raw.trim_start_matches('<').trim_start_matches('/');
                let name: String = tag
                    .chars()
                    .take_while(char::is_ascii_alphanumeric)
                    .collect::<String>()
                    .to_ascii_lowercase();
                if name == "br" {
                    para.push("\n", p);
                }
            }
        }
    }

    fn cur_width(&self) -> f32 {
        self.cur_width
    }

    fn push_box(
        &mut self,
        para: &mut Para,
        w: f32,
        h: f32,
        baseline: Option<f32>,
        content: BoxContent,
        link: Option<LinkTarget>,
    ) {
        let byte = para.text.len();
        let base = para.base.clone();
        para.push("\u{FFFC}", &base);
        para.boxes.push(BoxSpec {
            byte,
            width: w,
            height: h,
            baseline,
            content,
            link,
        });
    }

    fn math_inline(&mut self, para: &mut Para, tex: &str, r: &Rendered<RenderedSvg>, p: &Props) {
        if let Rendered::Ready(svg) = r {
            match self.svg_tree(&svg.svg) {
                Ok(tree) => {
                    let scale = self.svg_scale(svg, para.size * p.scale);
                    let (w, h) = (svg.width * scale, svg.height * scale);
                    let depth = svg.depth * scale;
                    self.push_box(
                        para,
                        w,
                        h,
                        Some(h - depth),
                        BoxContent::Img(Arc::new(Img::Svg(tree))),
                        p.span.link.clone(),
                    );
                    return;
                }
                Err(e) => self.diagnostics.push(ExportDiagnostic {
                    code: "svg_invalid",
                    detail: e,
                }),
            }
        }
        let mut q = p.clone();
        q.role = Role::Mono;
        q.span.color = self.style.muted;
        para.push(&format!("${tex}$"), &q);
    }

    /// Math SVGs are rendered for some font size (`em`); scale them to the
    /// export font size so the image font-size setting applies to math too.
    fn svg_scale(&self, svg: &RenderedSvg, font_size: f32) -> f32 {
        if svg.em > 0.0 {
            font_size / svg.em
        } else {
            1.0
        }
    }
}

fn img_size(img: &Img) -> (f32, f32) {
    match img {
        Img::Raster { width, height, .. } => (*width as f32, *height as f32),
        Img::Svg(t) => (t.size().width(), t.size().height()),
    }
}

/// Scales (w, h) down to fit `max_w` × `max_h`, keeping the aspect ratio.
fn fit(w: f32, h: f32, max_w: f32, max_h: f32) -> (f32, f32) {
    let w = w.max(1.0);
    let h = h.max(1.0);
    let s = (max_w / w).min(max_h / h).min(1.0);
    (w * s, h * s)
}

fn decode_image(eng: &mut Engine<'_>, bytes: &[u8]) -> Result<Img, String> {
    let head = &bytes[..bytes.len().min(512)];
    let looks_svg = String::from_utf8_lossy(head).contains("<svg")
        || String::from_utf8_lossy(head)
            .trim_start()
            .starts_with("<?xml");
    if looks_svg {
        let text = String::from_utf8_lossy(bytes).into_owned();
        return eng.svg_tree(&text).map(Img::Svg);
    }
    let format = image::guess_format(bytes).map_err(|e| e.to_string())?;
    let decoded = image::load_from_memory_with_format(bytes, format).map_err(|e| e.to_string())?;
    let rgba = decoded.to_rgba8();
    let (width, height) = rgba.dimensions();
    let original = match format {
        image::ImageFormat::Png => Some((ImgFormat::Png, bytes.to_vec())),
        image::ImageFormat::Jpeg => Some((ImgFormat::Jpeg, bytes.to_vec())),
        _ => None,
    };
    Ok(Img::Raster {
        rgba: rgba.into_raw(),
        width,
        height,
        original,
    })
}

pub use paginate::layout_document;

impl<'a> Engine<'a> {
    fn new(input: &LayoutInput<'a>, max_box_height: f32, content_width: f32) -> Self {
        let mut collection = Collection::new(CollectionOptions {
            shared: false,
            system_fonts: input.fonts.system_fonts,
        });
        for f in &input.fonts.fonts {
            let blob: Blob<u8> = Blob::new(f.clone());
            collection.register_fonts(blob, None);
        }
        Self {
            fcx: FontContext {
                collection,
                source_cache: SourceCache::default(),
            },
            lcx: LayoutContext::new(),
            style: input.style,
            loader: input.loader,
            fonts: Vec::new(),
            font_keys: HashMap::new(),
            svg_fonts: None,
            font_set: input.fonts,
            images: HashMap::new(),
            diagnostics: Vec::new(),
            items: Vec::new(),
            marker: None,
            top_level: None,
            seen_content: false,
            max_box_height,
            cur_width: content_width,
            decos: Vec::new(),
            list_depth: 0,
            page_break_top_level: false,
            pending_anchor: None,
            headings: Vec::new(),
        }
    }
}
