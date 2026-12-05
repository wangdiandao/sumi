//! Render results for export, produced by `sumi-render` at the export
//! barrier (`docs/design/export.md#html-construction`,
//! `docs/architecture.md#export-pipeline`).
//!
//! The provider is plain data plus `sumi-render` calls, so it runs on the
//! background executor together with the export itself:
//!
//! - math: every formula of the snapshot is collected in document order and
//!   prepared with [`prepare_document`] (automatic numbering, `\label` /
//!   `\ref`, document macros), then typeset to SVG on request;
//! - diagrams: rendered when the Markdown "Diagrams" preference is on;
//! - code: highlight spans with the colors of the current code highlight
//!   theme ([`SyntaxPalette`], captured on the UI thread);
//! - raw HTML: the sanitized safe subset ([A6](../../../../../docs/architecture.md#a6)).

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::path::Path;

use sumi_export::html::{ContentOptions, HtmlFlavor, PlainMath, build_html};
use sumi_export::profile::HtmlPlainOptions;
use sumi_export::{
    ExportSnapshot, FsResourceLoader, HighlightSpan, HtmlNode, MathRequest, RenderProvider,
    Rendered, RenderedSvg, Rgba,
};
use sumi_render::diagram::{
    DiagramBudget, DiagramCancel, DiagramLanguage, DiagramOptions, render_diagram,
};
use sumi_render::math::{
    MathBox, MathPlan, MathRenderOptions, MathSettings, MathSource, prepare_document,
    render_formula,
};
use sumi_syntax::NodeId;

/// Every highlight name `sumi-render` emits for code tokens.
pub const SYNTAX_KEYS: &[&str] = &[
    "attribute",
    "boolean",
    "comment",
    "comment.doc",
    "constant",
    "emphasis",
    "emphasis.strong",
    "function",
    "keyword",
    "label",
    "link_uri",
    "number",
    "operator",
    "preproc",
    "property",
    "punctuation",
    "punctuation.bracket",
    "punctuation.delimiter",
    "punctuation.list_marker",
    "string",
    "string.escape",
    "string.regex",
    "tag",
    "text.literal",
    "title",
    "type",
    "variable",
    "variable.special",
];

/// Presentation of one highlight name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TokenStyle {
    /// Foreground color.
    pub color: Option<Rgba>,
    /// Bold.
    pub bold: bool,
    /// Italic.
    pub italic: bool,
}

/// Token styles by highlight name.
pub type SyntaxPalette = HashMap<&'static str, TokenStyle>;

/// What the provider renders and how.
#[derive(Debug, Clone)]
pub struct RenderSettings {
    /// Math numbering and macro packages (Preferences → Markdown → Math).
    pub math: MathSettings,
    /// Math font size in px (the export theme's body size).
    pub math_font_size: f32,
    /// Math color (the export theme's text color).
    pub math_color: Rgba,
    /// Diagram options; `None` when diagrams are off in Preferences.
    pub diagrams: Option<DiagramOptions>,
    /// Code token styles.
    pub syntax: SyntaxPalette,
}

/// [`RenderProvider`] backed by `sumi-render`.
pub struct AppRenderProvider {
    plan: MathPlan,
    /// Formula node by the scalar range of its source in the snapshot.
    nodes: HashMap<(usize, usize), NodeId>,
    settings: RenderSettings,
    next_diagram: Cell<u32>,
}

/// A math request: source range, TeX and display flag.
type RecordedMath = ((usize, usize), String, bool);

/// Records the math requests of one export pass, in document order.
#[derive(Default)]
struct MathRecorder(RefCell<Vec<RecordedMath>>);

impl RenderProvider for MathRecorder {
    fn math(&self, request: &MathRequest<'_>) -> Rendered<RenderedSvg> {
        self.0
            .borrow_mut()
            .push((request.range, request.tex.to_owned(), request.display));
        Rendered::Missing
    }
}

impl AppRenderProvider {
    /// Prepares the math of `snapshot` (numbering is document-wide, so all
    /// formulas are collected before any is typeset).
    #[must_use]
    pub fn new(snapshot: &ExportSnapshot, settings: RenderSettings) -> Self {
        // One structural pass visits every formula in document order.
        let recorder = MathRecorder::default();
        let _ = build_html(
            snapshot,
            HtmlFlavor::Plain {
                options: &HtmlPlainOptions::default(),
                math: PlainMath::Latex,
            },
            &recorder,
            ContentOptions::default(),
        );
        let mut nodes = HashMap::new();
        let mut sources = Vec::new();
        let mut seen = HashSet::new();
        for (range, tex, display) in recorder.0.into_inner() {
            if !seen.insert(range) {
                continue;
            }
            let node = NodeId(sources.len() as u64 + 1);
            nodes.insert(range, node);
            sources.push(MathSource { node, tex, display });
        }
        let plan = prepare_document(&sources, &settings.math);
        Self {
            plan,
            nodes,
            settings,
            next_diagram: Cell::new(0),
        }
    }

    fn math_options(&self) -> MathRenderOptions {
        let c = self.settings.math_color;
        MathRenderOptions {
            font_size: self.settings.math_font_size,
            color: [c.r, c.g, c.b, c.a].map(|v| f32::from(v) / 255.0),
        }
    }
}

/// The drawing inside a RaTeX SVG document (without the `<svg>` wrapper).
fn svg_inner(svg: &str) -> &str {
    let start = svg
        .find("<svg")
        .and_then(|i| svg[i..].find('>').map(|j| i + j + 1))
        .unwrap_or(0);
    let end = svg.rfind("</svg>").unwrap_or(svg.len());
    if start <= end { &svg[start..end] } else { "" }
}

/// One SVG in px for a formula and its optional equation tag: the tag sits
/// one em to the right of the formula, both on the same baseline. Inline
/// formulas carry their depth as `vertical-align` for HTML.
fn compose_math(formula: &MathBox, tag: Option<&MathBox>, em: f32, display: bool) -> RenderedSvg {
    let px = |v: f64| v as f32 * em;
    let (fw, fh, fd) = (
        px(formula.width()),
        px(formula.height()),
        px(formula.depth()),
    );
    let (tw, th, td) = tag.map_or((0.0, 0.0, 0.0), |t| {
        (px(t.width()), px(t.height()), px(t.depth()))
    });
    let gap = if tag.is_some() { em } else { 0.0 };
    let above = fh.max(th);
    let depth = fd.max(td);
    let width = fw + gap + tw;
    let height = above + depth;
    let mut svg = String::new();
    let _ = write!(
        svg,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {width} {height}\" \
         width=\"{width}\" height=\"{height}\""
    );
    if !display {
        let _ = write!(svg, " style=\"vertical-align:-{depth}px\"");
    }
    svg.push('>');
    let _ = write!(
        svg,
        "<g transform=\"translate(0 {})\">{}</g>",
        above - fh,
        svg_inner(&formula.svg)
    );
    if let Some(t) = tag {
        let _ = write!(
            svg,
            "<g transform=\"translate({} {})\">{}</g>",
            fw + gap,
            above - th,
            svg_inner(&t.svg)
        );
    }
    svg.push_str("</svg>");
    RenderedSvg {
        svg,
        width,
        height,
        depth,
        em,
    }
}

impl RenderProvider for AppRenderProvider {
    fn math(&self, request: &MathRequest<'_>) -> Rendered<RenderedSvg> {
        let Some(formula) = self
            .nodes
            .get(&request.range)
            .and_then(|n| self.plan.get(*n))
        else {
            return Rendered::Missing;
        };
        match render_formula(formula, &self.math_options()) {
            Ok(r) => Rendered::Ready(compose_math(
                &r.formula,
                r.tag.as_ref().map(|(_, b)| b),
                self.settings.math_font_size,
                r.display,
            )),
            Err(e) => Rendered::Failed(e.to_string()),
        }
    }

    fn diagram(&self, language: &str, source: &str) -> Rendered<RenderedSvg> {
        let (Some(options), Some(lang)) = (
            &self.settings.diagrams,
            DiagramLanguage::from_fence_info(language),
        ) else {
            return Rendered::Missing;
        };
        // Marker and style ids stay unique when one HTML file holds
        // several diagrams.
        let n = self.next_diagram.get() + 1;
        self.next_diagram.set(n);
        let options = DiagramOptions {
            diagram_id: Some(format!("sumi-diagram-{n}")),
            ..options.clone()
        };
        match render_diagram(
            lang,
            source,
            &options,
            &DiagramBudget::default(),
            &DiagramCancel::new(),
        ) {
            Ok(d) => Rendered::Ready(RenderedSvg {
                svg: d.svg,
                width: d.width as f32,
                height: d.height as f32,
                depth: 0.0,
                em: 0.0,
            }),
            Err(e) => Rendered::Failed(e.to_string()),
        }
    }

    fn highlight(&self, language: &str, code: &str) -> Option<Vec<HighlightSpan>> {
        let lang = sumi_render::code::find_language(language)?;
        let spans = sumi_render::code::highlight(lang, code);
        Some(
            spans
                .into_iter()
                .map(|s| {
                    let style = self.settings.syntax.get(s.key).copied().unwrap_or_default();
                    HighlightSpan {
                        range: s.byte_range,
                        class: Some(s.key.replace('.', "-")),
                        color: style.color,
                        bold: style.bold,
                        italic: style.italic,
                    }
                })
                .collect(),
        )
    }

    fn html(&self, source: &str) -> Option<Vec<HtmlNode>> {
        let fragment = sumi_render::html::parse_fragment(source);
        Some(fragment.nodes.iter().map(html_node).collect())
    }
}

/// Maps a sanitized `sumi-render` node onto the export's HTML node.
fn html_node(node: &sumi_render::html::HtmlNode) -> HtmlNode {
    use sumi_render::html::HtmlNode as N;
    match node {
        N::Text(t) => HtmlNode::Text(t.clone()),
        N::Element(e) => {
            let mut attrs = e.attrs.clone();
            if !e.style.is_empty() {
                let style: Vec<String> = e
                    .style
                    .iter()
                    .map(|d| format!("{}: {}", d.property, d.value))
                    .collect();
                attrs.push(("style".into(), style.join("; ")));
            }
            HtmlNode::Element {
                tag: e.tag.name().to_owned(),
                attrs,
                children: e.children.iter().map(html_node).collect(),
            }
        }
        // Embedded players are not loaded (A6): export a link to the source.
        N::Embed(embed) => {
            let label = embed
                .title
                .clone()
                .or_else(|| embed.src.clone())
                .unwrap_or_default();
            match &embed.src {
                Some(src) => HtmlNode::Element {
                    tag: "a".into(),
                    attrs: vec![("href".into(), src.clone())],
                    children: vec![HtmlNode::Text(label)],
                },
                None => HtmlNode::Text(label),
            }
        }
        // Forbidden markup stays visible as text.
        N::Blocked(b) => HtmlNode::Text(b.markup.clone()),
    }
}

/// Image loader for `snapshot`: relative paths resolve against the
/// container root when the document is a TextBundle / TextPack, else the
/// document folder; the front-matter image root still applies.
#[must_use]
pub fn resource_loader(
    snapshot: &ExportSnapshot,
    resource_root: Option<&Path>,
) -> FsResourceLoader {
    let mut loader = FsResourceLoader::for_snapshot(snapshot);
    if let Some(root) = resource_root {
        if let (Some(image_root), Some(base)) = (&loader.root, &loader.base)
            && let Ok(rest) = image_root.strip_prefix(base)
        {
            loader.root = Some(root.join(rest));
        }
        loader.base = Some(root.to_path_buf());
    }
    loader
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::{AppRenderProvider, RenderSettings, SyntaxPalette, TokenStyle, resource_loader};
    use std::path::{Path, PathBuf};
    use sumi_export::{
        ExportSnapshot, HtmlNode, MathRequest, RenderProvider, Rendered, ResourceLoader as _, Rgba,
    };
    use sumi_render::math::{MathSettings, NumberingMode};
    use sumi_syntax::ParseOptions;

    fn settings(diagrams: bool) -> RenderSettings {
        let mut syntax = SyntaxPalette::new();
        syntax.insert(
            "keyword",
            TokenStyle {
                color: Some(Rgba::rgb(200, 0, 0)),
                bold: true,
                italic: false,
            },
        );
        RenderSettings {
            math: MathSettings {
                numbering: NumberingMode::All,
                physics: false,
            },
            math_font_size: 16.0,
            math_color: Rgba::rgb(0, 0, 0),
            diagrams: diagrams.then(sumi_render::diagram::DiagramOptions::default),
            syntax,
        }
    }

    fn snap(text: &str) -> ExportSnapshot {
        let parse = ParseOptions {
            inline_math: true,
            ..ParseOptions::default()
        };
        ExportSnapshot::parse(text, Some(PathBuf::from("/doc/a.md")), parse)
    }

    /// The recorded request for each formula, as the export passes make them.
    fn requests(s: &ExportSnapshot) -> Vec<super::RecordedMath> {
        let rec = super::MathRecorder::default();
        let _ = sumi_export::html::build_html(
            s,
            sumi_export::html::HtmlFlavor::Plain {
                options: &sumi_export::profile::HtmlPlainOptions::default(),
                math: sumi_export::html::PlainMath::Latex,
            },
            &rec,
            sumi_export::html::ContentOptions::default(),
        );
        rec.0.into_inner()
    }

    #[test]
    fn math_is_numbered_document_wide_and_typeset_to_svg() {
        let s = snap("Inline $x^2$ here.\n\n$$\na+b\n$$\n\n$$\nc\n$$\n");
        let p = AppRenderProvider::new(&s, settings(false));
        let reqs = requests(&s);
        assert_eq!(reqs.len(), 3);
        let svgs: Vec<_> = reqs
            .iter()
            .map(|(range, tex, display)| {
                match p.math(&MathRequest {
                    tex,
                    display: *display,
                    range: *range,
                }) {
                    Rendered::Ready(svg) => svg,
                    other => panic!("{other:?}"),
                }
            })
            .collect();
        // Inline math: aligned on its depth, never numbered.
        assert!(svgs[0].svg.contains("vertical-align"));
        assert!(svgs[0].width > 0.0 && svgs[0].height > 0.0);
        assert_eq!(svgs[0].em, 16.0);
        // Display math with "number all": a tag group follows the formula.
        assert_eq!(svgs[1].svg.matches("<g transform").count(), 2);
        assert_eq!(svgs[2].svg.matches("<g transform").count(), 2);
        assert!(!svgs[1].svg.contains("vertical-align"));
        // An unknown range has no prepared formula.
        assert_eq!(
            p.math(&MathRequest {
                tex: "y",
                display: false,
                range: (999, 1000)
            }),
            Rendered::Missing
        );
    }

    #[test]
    fn math_errors_are_reported_not_exported_as_svg() {
        let s = snap("$$\n\\frac{\n$$\n");
        let p = AppRenderProvider::new(&s, settings(false));
        let (range, tex, display) = requests(&s).remove(0);
        assert!(matches!(
            p.math(&MathRequest {
                tex: &tex,
                display,
                range
            }),
            Rendered::Failed(_)
        ));
    }

    #[test]
    fn diagrams_follow_the_preference() {
        let s = snap("x\n");
        let src = "graph TD\nA-->B\n";
        let off = AppRenderProvider::new(&s, settings(false));
        assert_eq!(off.diagram("mermaid", src), Rendered::Missing);
        let on = AppRenderProvider::new(&s, settings(true));
        match on.diagram("mermaid", src) {
            Rendered::Ready(svg) => {
                assert!(svg.svg.contains("<svg"));
                assert!(svg.width > 0.0 && svg.height > 0.0);
                assert_eq!(svg.em, 0.0);
            }
            other => panic!("{other:?}"),
        }
        assert!(matches!(on.diagram("python", src), Rendered::Missing));
    }

    #[test]
    fn code_spans_carry_palette_styles_and_classes() {
        let p = AppRenderProvider::new(&snap("x\n"), settings(false));
        let spans = p.highlight("rust", "fn main() {}\n").unwrap();
        let kw = spans
            .iter()
            .find(|s| s.class.as_deref() == Some("keyword"))
            .unwrap();
        assert_eq!(kw.range, 0..2);
        assert_eq!(kw.color, Some(Rgba::rgb(200, 0, 0)));
        assert!(kw.bold);
        assert!(
            spans
                .iter()
                .all(|s| !s.class.as_ref().unwrap().contains('.'))
        );
        assert_eq!(p.highlight("no-such-language", "x"), None);
    }

    #[test]
    fn html_subset_maps_elements_style_and_blocked_markup() {
        let p = AppRenderProvider::new(&snap("x\n"), settings(false));
        let nodes = p
            .html("<span style=\"color: red\">a</span><script>x</script>")
            .unwrap();
        match &nodes[0] {
            HtmlNode::Element {
                tag,
                attrs,
                children,
            } => {
                assert_eq!(tag, "span");
                assert!(
                    attrs
                        .iter()
                        .any(|(k, v)| k == "style" && v.contains("color"))
                );
                assert_eq!(children, &[HtmlNode::Text("a".into())]);
            }
            other => panic!("{other:?}"),
        }
        assert!(
            nodes
                .iter()
                .any(|n| matches!(n, HtmlNode::Text(t) if t.contains("script")))
        );
    }

    #[test]
    fn container_root_replaces_the_document_folder() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("assets")).unwrap();
        std::fs::write(dir.path().join("assets").join("a.png"), b"png").unwrap();
        let s = ExportSnapshot::parse(
            "![](assets/a.png)\n",
            Some(PathBuf::from("/elsewhere/doc.textpack")),
            ParseOptions::default(),
        );
        let plain = resource_loader(&s, None);
        assert_eq!(plain.base.as_deref(), Some(Path::new("/elsewhere")));
        let l = resource_loader(&s, Some(dir.path()));
        assert_eq!(l.load("assets/a.png").unwrap(), b"png");
    }
}
