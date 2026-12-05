//! Export vectors and acceptance checks for the paged layout, PDF, image
//! export, printing and the export entry point (X01–X11, V46, V47, V49,
//! V50). Font-dependent assertions use the system fonts; they are skipped
//! (and say so) on a machine without any font.

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use pretty_assertions::assert_eq;
use sumi_syntax::ParseOptions;

use crate::cancel::CancelToken;
use crate::error::ExportError;
use crate::html::{ContentOptions, PlainMath};
use crate::job::{
    ExportEnv, External, PrintStatus, PrintSubmitter, export, layout_pdf, prepare_print, print,
    render_image, render_pdf,
};
use crate::layout::{El, ExportStyle, FontSet, PX_PER_MM, PagedDocument};
use crate::pandoc::SystemRunner;
use crate::profile::{
    ExportSettings, ImageFontSize, ImageOptions, ImageQuality, Margins, Paper, PdfOptions,
    ProfileFormat,
};
use crate::raster::RasterFormat;
use crate::snapshot::{
    ExportSnapshot, FsResourceLoader, MathRequest, NoRender, RenderProvider, Rendered, RenderedSvg,
};

fn snap(text: &str) -> ExportSnapshot {
    let parse = ParseOptions {
        inline_math: true,
        ..ParseOptions::default()
    };
    ExportSnapshot::parse(text, None, parse)
}

struct Env {
    style: ExportStyle,
    fonts: FontSet,
    loader: FsResourceLoader,
}

impl Env {
    fn new() -> Self {
        Self {
            style: ExportStyle::default(),
            fonts: FontSet::system(),
            loader: FsResourceLoader::default(),
        }
    }

    fn env<'a>(&'a self, provider: &'a dyn RenderProvider) -> ExportEnv<'a> {
        ExportEnv {
            provider,
            loader: &self.loader,
            style: &self.style,
            theme_css: "body{color:#333}",
            fonts: &self.fonts,
            content: ContentOptions::default(),
            plain_math: PlainMath::Svg,
            today: "2026-12-05",
            created: None,
            read_yaml_overrides: false,
        }
    }
}

fn glyphs(doc: &PagedDocument) -> usize {
    doc.pages
        .iter()
        .flat_map(|p| &p.elements)
        .filter(|e| matches!(e, El::Glyphs(g) if !g.glyphs.is_empty()))
        .count()
}

fn have_fonts(doc: &PagedDocument, test: &str) -> bool {
    if glyphs(doc) == 0 {
        eprintln!("SKIPPED font-dependent part of {test}: no system fonts");
        return false;
    }
    true
}

fn a5() -> PdfOptions {
    PdfOptions {
        paper: Paper::A5,
        ..PdfOptions::default()
    }
}

fn long_text(words: usize) -> String {
    (0..words)
        .map(|i| format!("word{i}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Every glyph's text range is inside its run text (searchable PDF text).
fn assert_text_mapping(doc: &PagedDocument) {
    for p in &doc.pages {
        for e in &p.elements {
            if let El::Glyphs(g) = e {
                for gl in &g.glyphs {
                    assert!(gl.text.end <= g.text.len(), "{:?} in {:?}", gl.text, g.text);
                    assert!(g.text.is_char_boundary(gl.text.start));
                }
            }
        }
    }
}

#[test]
fn x03_v50_bookmarks_point_to_heading_positions() -> Result<(), ExportError> {
    let e = Env::new();
    let env = e.env(&NoRender);
    let text = format!(
        "# First\n\n{}\n\n## Second\n\n{}\n\n# Third\n\nend\n",
        long_text(400),
        long_text(400)
    );
    let doc = layout_pdf(&snap(&text), &a5(), &env, &CancelToken::new())?;
    let levels: Vec<(u8, &str)> = doc
        .bookmarks
        .iter()
        .map(|b| (b.level, b.title.as_str()))
        .collect();
    assert_eq!(levels, [(1, "First"), (2, "Second"), (1, "Third")]);
    if !have_fonts(&doc, "x03_v50") {
        return Ok(());
    }
    assert!(doc.pages.len() >= 2, "content spans pages");
    let pages: Vec<usize> = doc.bookmarks.iter().map(|b| b.page).collect();
    assert!(pages.windows(2).all(|w| w[0] <= w[1]));
    assert!(pages[2] > pages[0], "{pages:?}");
    for b in &doc.bookmarks {
        let page = &doc.pages[b.page];
        let found = page.elements.iter().any(|e| {
            matches!(e, El::Glyphs(g) if b.title.starts_with(g.text.trim()) && !g.text.trim().is_empty() && (g.top - b.y).abs() < 1.0)
        });
        assert!(
            found,
            "heading {:?} not at page {} y {}",
            b.title, b.page, b.y
        );
    }
    // Searchable: every word of the source is on some page.
    let all: String = doc.pages.iter().map(crate::layout::Page::text).collect();
    for w in ["word0", "word399", "Second", "end"] {
        assert!(all.contains(w), "{w}");
    }
    assert_text_mapping(&doc);
    Ok(())
}

#[test]
fn x03_page_break_before_top_level_headings() -> Result<(), ExportError> {
    let e = Env::new();
    let env = e.env(&NoRender);
    let text = "# A\n\none\n\n## A.1\n\ntwo\n\n# B\n\nthree\n\n# C\n";
    let mut opts = a5();
    let off = layout_pdf(&snap(text), &opts, &env, &CancelToken::new())?;
    assert_eq!(off.pages.len(), 1);
    opts.page_break_top_level = true;
    let on = layout_pdf(&snap(text), &opts, &env, &CancelToken::new())?;
    assert_eq!(on.pages.len(), 3);
    let tops: Vec<(usize, u8)> = on.bookmarks.iter().map(|b| (b.page, b.level)).collect();
    assert_eq!(tops, [(0, 1), (0, 2), (1, 1), (2, 1)]);
    let mt = 16.0 * PX_PER_MM;
    for b in on.bookmarks.iter().filter(|b| b.level == 1) {
        assert!(
            (b.y - mt).abs() < 0.5,
            "top-level heading starts the page: {}",
            b.y
        );
    }
    // The highest level present is the top level: H2-only documents break at H2.
    let h2 = layout_pdf(&snap("## x\n\n## y\n"), &opts, &env, &CancelToken::new())?;
    assert_eq!(h2.pages.len(), 2);
    Ok(())
}

#[test]
fn x03_long_tables_paginate_by_row() -> Result<(), ExportError> {
    let e = Env::new();
    let env = e.env(&NoRender);
    let mut text = String::from("| n | value |\n|---|---|\n");
    for i in 0..120 {
        text.push_str(&format!("| row{i} | v{i} |\n"));
    }
    let doc = layout_pdf(&snap(&text), &a5(), &env, &CancelToken::new())?;
    if !have_fonts(&doc, "x03_long_tables") {
        return Ok(());
    }
    assert!(doc.pages.len() >= 3, "{}", doc.pages.len());
    let (mt, mb) = (16.0 * PX_PER_MM, 16.0 * PX_PER_MM);
    for i in 0..120 {
        let label = format!("row{i}");
        let label = label.as_str();
        let hits: Vec<(usize, f32, f32)> = doc
            .pages
            .iter()
            .enumerate()
            .flat_map(|(pi, p)| {
                p.elements.iter().filter_map(move |e| match e {
                    El::Glyphs(g) if g.text == label => Some((pi, g.top, g.bottom)),
                    _ => None,
                })
            })
            .collect();
        assert_eq!(hits.len(), 1, "{label} exactly once");
        let (pi, top, bottom) = hits[0];
        let h = doc.pages[pi].height;
        assert!(
            top >= mt - 0.5 && bottom <= h - mb + 0.5,
            "{label} inside the body area"
        );
    }
    Ok(())
}

#[test]
fn x04_header_footer_and_custom_paper() -> Result<(), ExportError> {
    let e = Env::new();
    let env = e.env(&NoRender);
    let opts = PdfOptions {
        paper: Paper::Custom {
            width: 100.0,
            height: 150.0,
        },
        margins: Margins::Custom {
            top: 15.0,
            bottom: 15.0,
            left: 10.0,
            right: 10.0,
        },
        header: "${title} by ${author} ${today}".into(),
        footer: "Page ${pageNo} / ${totalPages}".into(),
        author: "Ann".into(),
        ..PdfOptions::default()
    };
    let s = ExportSnapshot::parse(
        &format!("---\ntitle: Report\n---\n{}\n", long_text(300)),
        None,
        ParseOptions::default(),
    );
    let doc = layout_pdf(&s, &opts, &env, &CancelToken::new())?;
    let page = &doc.pages[0];
    assert!((page.width - 100.0 * PX_PER_MM).abs() < 0.01);
    assert!((page.height - 150.0 * PX_PER_MM).abs() < 0.01);
    if !have_fonts(&doc, "x04") {
        return Ok(());
    }
    let n = doc.pages.len();
    assert!(n >= 2);
    let (mt, mb) = (15.0 * PX_PER_MM, 15.0 * PX_PER_MM);
    for (i, p) in doc.pages.iter().enumerate() {
        let text = p.text();
        assert!(text.contains(&format!("Page {} / {n}", i + 1)), "{text}");
        assert!(text.contains("Report by Ann 2026-12-05"), "{text}");
        for el in &p.elements {
            if let El::Glyphs(g) = el {
                let is_running = g.text.contains("Page") || g.text.contains("Report");
                if is_running {
                    assert!(
                        g.bottom <= mt + 0.5 || g.top >= p.height - mb - 0.5,
                        "{g:?}"
                    );
                } else {
                    assert!(
                        g.top >= mt - 0.5 && g.bottom <= p.height - mb + 0.5,
                        "body covered: {g:?}"
                    );
                }
            }
        }
    }
    Ok(())
}

struct Svgs;

const SQUARE: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"20\" height=\"10\" viewBox=\"0 0 20 10\"><rect width=\"20\" height=\"10\" fill=\"#123456\"/></svg>";

impl RenderProvider for Svgs {
    fn math(&self, r: &MathRequest<'_>) -> Rendered<RenderedSvg> {
        if r.tex.contains("bad") {
            return Rendered::Failed("parse error".into());
        }
        Rendered::Ready(RenderedSvg {
            svg: SQUARE.into(),
            width: 20.0,
            height: 10.0,
            depth: 2.0,
            em: 16.0,
        })
    }
    fn diagram(&self, _: &str, _: &str) -> Rendered<RenderedSvg> {
        Rendered::Ready(RenderedSvg {
            svg: SQUARE.into(),
            width: 2000.0,
            height: 1000.0,
            depth: 0.0,
            em: 0.0,
        })
    }
}

#[test]
fn x03_formulas_and_diagrams_are_embedded_svg() -> Result<(), Box<dyn std::error::Error>> {
    let e = Env::new();
    let env = e.env(&Svgs);
    let text = "a $x$ b\n\n$$\nx\n$$\n\n$$\nbad\n$$\n\n```mermaid\ngraph LR\n```\n";
    let doc = layout_pdf(&snap(text), &a5(), &env, &CancelToken::new())?;
    let svgs: Vec<(f32, f32)> = doc.pages[0]
        .elements
        .iter()
        .filter_map(|e| match e {
            El::Image { w, h, img, .. } if matches!(**img, crate::layout::Img::Svg(_)) => {
                Some((*w, *h))
            }
            _ => None,
        })
        .collect();
    assert_eq!(svgs.len(), 3, "inline math, block math, diagram");
    assert_eq!(svgs[0], (20.0, 10.0));
    let content_w = (148.0 - 32.0) * PX_PER_MM;
    assert!(
        (svgs[2].0 - content_w).abs() < 0.5,
        "diagram scaled to the body width"
    );
    let codes: Vec<&str> = doc.diagnostics.iter().map(|d| d.code).collect();
    assert_eq!(codes, ["math_failed"]);
    let (pdf, _) = render_pdf(&snap(text), &a5(), &env, &CancelToken::new())?;
    assert!(pdf.starts_with(b"%PDF-"));
    Ok(())
}

#[test]
fn pdf_is_deterministic_with_outline_and_metadata() -> Result<(), Box<dyn std::error::Error>> {
    let e = Env::new();
    let env = e.env(&NoRender);
    let s = ExportSnapshot::parse(
        "---\ntitle: Doc\nauthor: Ann\n---\n# H\n\n[link](https://example.com) [in](#h)\n",
        None,
        ParseOptions::default(),
    );
    let (a, _) = render_pdf(&s, &a5(), &env, &CancelToken::new())?;
    let (b, _) = render_pdf(&s, &a5(), &env, &CancelToken::new())?;
    assert_eq!(a, b);
    let text = String::from_utf8_lossy(&a);
    assert!(text.contains("/Outlines"), "bookmarks written");
    assert!(
        text.contains("/Count 1") || text.contains("/First"),
        "outline entries"
    );
    Ok(())
}

#[test]
fn v46_image_defaults_and_font_size() -> Result<(), Box<dyn std::error::Error>> {
    let mut e = Env::new();
    let s = snap("# A\n\nB");
    let opts = ImageOptions::default();
    let out = render_image(
        &s,
        &opts,
        &e.env(&NoRender),
        RasterFormat::Png,
        &CancelToken::new(),
    )?;
    assert_eq!(out.width, 640);
    assert!(out.bytes.starts_with(b"\x89PNG"));
    // Laid out at 24 px regardless of the editor/theme font size.
    e.style.font_size = 11.0;
    let small = render_image(
        &s,
        &opts,
        &e.env(&NoRender),
        RasterFormat::Png,
        &CancelToken::new(),
    )?;
    assert_eq!(
        small.bytes, out.bytes,
        "editor font size does not change the output"
    );
    let theme = ImageOptions {
        font_size: ImageFontSize::Theme,
        ..ImageOptions::default()
    };
    let t = render_image(
        &s,
        &theme,
        &e.env(&NoRender),
        RasterFormat::Png,
        &CancelToken::new(),
    )?;
    assert_eq!(t.width, 640);
    // Body glyph size in the layout is exactly the configured 24 px.
    let style24 = ExportStyle {
        font_size: 24.0,
        ..ExportStyle::default()
    };
    let input = crate::layout::LayoutInput {
        snapshot: &s,
        provider: &NoRender,
        loader: &e.loader,
        style: &style24,
        fonts: &e.fonts,
        content: ContentOptions::default(),
        append_html: "",
    };
    let setup = crate::layout::PageSetup {
        width: 640.0,
        height: None,
        margins: (24.0, 24.0, 24.0, 24.0),
        header: String::new(),
        footer: String::new(),
        page_break_top_level: false,
    };
    let doc = crate::layout::layout_document(
        &input,
        &setup,
        &crate::layout::RunningVars::default(),
        &CancelToken::new(),
    )?;
    assert_eq!(doc.pages.len(), 1, "one long image");
    if have_fonts(&doc, "v46") {
        let sizes: Vec<(String, f32)> = doc.pages[0]
            .elements
            .iter()
            .filter_map(|e| match e {
                El::Glyphs(g) => Some((g.text.clone(), g.size)),
                _ => None,
            })
            .collect();
        assert_eq!(sizes, [("A".to_owned(), 48.0), ("B".to_owned(), 24.0)]);
        assert!(
            small.height > 0 && t.bytes != out.bytes,
            "theme font size applies"
        );
    }
    Ok(())
}

#[test]
fn x05_quality_scales_pixels_and_has_no_seams() -> Result<(), Box<dyn std::error::Error>> {
    let e = Env::new();
    let s = snap(&format!("# T\n\n{}\n", long_text(600)));
    let base = render_image(
        &s,
        &ImageOptions::default(),
        &e.env(&NoRender),
        RasterFormat::Png,
        &CancelToken::new(),
    )?;
    let best = render_image(
        &s,
        &ImageOptions {
            quality: ImageQuality::Best,
            width: 800,
            ..ImageOptions::default()
        },
        &e.env(&NoRender),
        RasterFormat::Png,
        &CancelToken::new(),
    )?;
    assert_eq!(base.width, 640);
    assert_eq!(best.width, 2400);
    let jpeg = render_image(
        &s,
        &ImageOptions::default(),
        &e.env(&NoRender),
        RasterFormat::Jpeg(90),
        &CancelToken::new(),
    )?;
    assert!(jpeg.bytes.starts_with(&[0xFF, 0xD8]));
    // Single image: decoded height equals the layout height.
    let decoded = image::load_from_memory(&base.bytes)?;
    assert_eq!(
        (decoded.width(), decoded.height()),
        (base.width, base.height)
    );
    // Cancelled before capture: no output.
    let c = CancelToken::new();
    c.cancel();
    assert!(matches!(
        render_image(
            &s,
            &ImageOptions::default(),
            &e.env(&NoRender),
            RasterFormat::Png,
            &c
        ),
        Err(ExportError::Cancelled)
    ));
    Ok(())
}

#[test]
fn images_load_relative_to_the_document() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let img = image::RgbaImage::from_pixel(40, 20, image::Rgba([255, 0, 0, 255]));
    img.save(dir.path().join("pic.png"))?;
    let s = ExportSnapshot::parse(
        "![pic](pic.png) ![gone](missing.png)\n",
        Some(dir.path().join("doc.md")),
        ParseOptions::default(),
    );
    let mut e = Env::new();
    e.loader = FsResourceLoader::for_snapshot(&s);
    let doc = layout_pdf(&s, &a5(), &e.env(&NoRender), &CancelToken::new())?;
    let images = doc.pages[0]
        .elements
        .iter()
        .filter(|e| matches!(e, El::Image { w, h, .. } if (*w - 40.0).abs() < 0.01 && (*h - 20.0).abs() < 0.01))
        .count();
    assert_eq!(images, 1);
    assert_eq!(doc.diagnostics.len(), 1);
    assert_eq!(doc.diagnostics[0].code, "image_failed");
    if have_fonts(&doc, "images") {
        assert!(doc.pages[0].text().contains("[gone]"), "alt placeholder");
    }
    Ok(())
}

#[test]
fn x01_x09_export_writes_atomically_and_keeps_old_target_on_failure()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let e = Env::new();
    let env = e.env(&NoRender);
    let settings = ExportSettings::default();
    let ext = External {
        runner: &SystemRunner,
        pandoc: None,
    };
    let s = snap("# A\n\n**B**");
    for (id, name) in [
        ("html-plain", "a.html"),
        ("html", "b.html"),
        ("pdf", "c.pdf"),
        ("image", "d.png"),
    ] {
        let profile = settings.profile(id).ok_or("profile")?;
        let target = dir.path().join(name);
        let out = export(
            &s,
            profile,
            &settings,
            &env,
            &ext,
            Some(&target),
            &CancelToken::new(),
        )?;
        assert_eq!(out.target, target);
        assert!(std::fs::metadata(&target)?.len() > 0, "{id}");
    }
    let html = std::fs::read_to_string(dir.path().join("a.html"))?;
    assert!(html.contains("<h1 id=\"a\">A</h1>\n<p><strong>B</strong></p>"));
    // A cancelled export leaves the old target untouched.
    let pdf = dir.path().join("c.pdf");
    std::fs::write(&pdf, b"OLD")?;
    let c = CancelToken::new();
    c.cancel();
    let profile = settings.profile("pdf").ok_or("pdf")?;
    assert!(matches!(
        export(&s, profile, &settings, &env, &ext, Some(&pdf), &c),
        Err(ExportError::Cancelled)
    ));
    assert_eq!(std::fs::read(&pdf)?, b"OLD");
    // Pandoc profiles without Pandoc prompt installation.
    let docx = settings.profile("docx").ok_or("docx")?;
    assert!(matches!(
        export(
            &s,
            docx,
            &settings,
            &env,
            &ext,
            Some(&dir.path().join("x.docx")),
            &CancelToken::new()
        ),
        Err(ExportError::PandocMissing)
    ));
    // No temp files left behind.
    let names: Vec<PathBuf> = std::fs::read_dir(dir.path())?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .collect();
    assert_eq!(names.len(), 4, "{names:?}");
    Ok(())
}

#[test]
fn yaml_overrides_apply_only_when_enabled() -> Result<(), ExportError> {
    let e = Env::new();
    let p = sumi_config::app_key_prefix();
    let s = ExportSnapshot::parse(
        &format!("---\n{p}-export-paper: A3\n---\nx\n"),
        None,
        ParseOptions::default(),
    );
    let mut env = e.env(&NoRender);
    let off = layout_pdf(&s, &PdfOptions::default(), &env, &CancelToken::new())?;
    assert!((off.pages[0].width - 210.0 * PX_PER_MM).abs() < 0.01);
    env.read_yaml_overrides = true;
    let on = layout_pdf(&s, &PdfOptions::default(), &env, &CancelToken::new())?;
    assert!((on.pages[0].width - 297.0 * PX_PER_MM).abs() < 0.01);
    Ok(())
}

struct FakePrinter {
    seen: RefCell<Vec<(PathBuf, Vec<u8>, String)>>,
    answer: Result<PrintStatus, String>,
}

impl PrintSubmitter for FakePrinter {
    fn submit(&self, pdf: &Path, title: &str) -> Result<PrintStatus, String> {
        let bytes = std::fs::read(pdf).unwrap_or_default();
        self.seen
            .borrow_mut()
            .push((pdf.to_path_buf(), bytes, title.to_owned()));
        self.answer.clone()
    }
}

#[test]
fn x10_print_hands_the_same_pdf_to_the_system() -> Result<(), Box<dyn std::error::Error>> {
    let e = Env::new();
    let env = e.env(&NoRender);
    let s = snap("# Print me\n");
    let printer = FakePrinter {
        seen: RefCell::new(vec![]),
        answer: Ok(PrintStatus::HandedToSystem),
    };
    let status = print(
        &s,
        &PdfOptions::default(),
        &env,
        &printer,
        &CancelToken::new(),
    )?;
    assert_eq!(status, PrintStatus::HandedToSystem);
    let seen = printer.seen.borrow();
    let (path, bytes, title) = &seen[0];
    assert!(bytes.starts_with(b"%PDF-"));
    assert_eq!(title, "Untitled");
    let (pdf, _) = render_pdf(&s, &PdfOptions::default(), &env, &CancelToken::new())?;
    assert_eq!(bytes, &pdf, "printing uses the same PDF as export");
    assert!(!path.exists(), "temporary print file released");
    let failing = FakePrinter {
        seen: RefCell::new(vec![]),
        answer: Err("no printer".into()),
    };
    assert!(matches!(
        print(&s, &PdfOptions::default(), &env, &failing, &CancelToken::new()),
        Err(ExportError::CommandFailed { stderr, .. }) if stderr == "no printer"
    ));
    let doc = prepare_print(&s, &PdfOptions::default(), &env, &CancelToken::new())?;
    assert_eq!(doc.pages, 1);
    Ok(())
}

#[test]
fn x11_v49_snapshot_exports_the_committed_text() -> Result<(), Box<dyn std::error::Error>> {
    use sumi_document::{Document, DocumentId, EditSettings, Origin};
    let mut doc = Document::new(
        DocumentId(1),
        "A\n",
        sumi_text::FileFormat::new_document(sumi_text::LineEnding::Lf),
        EditSettings::default(),
    );
    // The code surface commits B before export.
    doc.replace_all("B\n", Origin::Command, 0)?;
    let s = ExportSnapshot::freeze(&doc)?;
    let e = Env::new();
    let (html, _) = crate::job::render_html(
        &s,
        &ProfileFormat::HtmlPlain(crate::profile::HtmlPlainOptions::default()),
        &e.env(&NoRender),
    )
    .ok_or("html")?;
    assert!(html.contains("<p>B</p>") && !html.contains("<p>A</p>"));
    // Later edits do not leak into a frozen snapshot.
    doc.replace_all("C\n", Origin::Command, 1)?;
    assert_eq!(s.text(), "B\n");
    Ok(())
}
