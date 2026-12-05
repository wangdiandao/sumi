//! GPUI presentation of derived results (`docs/architecture.md#rendering-pipeline`):
//! typeset math and diagrams drawn as SVG images, the HTML safe-subset tree
//! drawn natively, embed placeholder cards ([A6](../../../docs/architecture.md#a6)),
//! and the error / pending presentation of
//! `docs/design/rendering.md#error-presentation`. Rendering rules live in
//! `sumi-render`; this module only turns its results into elements.

use crate::derived::{Presentation, RemoteImage, RemoteImages, ResolveBase, Shown};
use gpui_kit::base::text::{
    InlineElement, InlineRenderContext, MarkdownExtensions, MarkdownNode, MarkdownParseContext,
    MarkdownPlugin, markdown_ast,
};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::Button;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use sumi_render::html::{Embed, EmbedKind, HtmlElement, HtmlFragment, HtmlNode, Tag};
use sumi_render::image::{Resolved, resolve_media};

/// Name of the custom block node drawing a derived block.
pub(crate) const BLOCK: &str = "sumi-derived-block";
/// Name of the custom inline node drawing inline math.
pub(crate) const INLINE: &str = "sumi-derived-inline";

/// Localized strings the previews show (filled by the application).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditorLabels {
    /// "Preview not updated" (`docs/design/rendering.md#error-presentation`).
    pub not_updated: SharedString,
    /// Loading state of a preview.
    pub rendering: SharedString,
    /// "Open externally" on embed cards.
    pub open_externally: SharedString,
    /// Card title of an `<iframe>`.
    pub iframe: SharedString,
    /// Card title of a `<video>`.
    pub video: SharedString,
    /// Card title of an `<audio>`.
    pub audio: SharedString,
    /// Prefix of a diagnostic position: "Line {line}, column {column}".
    pub line_column: SharedString,
}

impl Default for EditorLabels {
    fn default() -> Self {
        Self {
            not_updated: "Preview not updated".into(),
            rendering: "Rendering…".into(),
            open_externally: "Open externally".into(),
            iframe: "Embedded page".into(),
            video: "Video".into(),
            audio: "Audio".into(),
            line_column: "Line {line}, column {column}".into(),
        }
    }
}

/// Colors and sizes the previews draw with.
#[derive(Debug, Clone)]
pub(crate) struct PreviewTheme {
    pub foreground: Hsla,
    pub muted: Hsla,
    pub error: Hsla,
    pub border: Hsla,
    pub code_background: Hsla,
    pub link: Hsla,
    pub font_size: Pixels,
    pub labels: EditorLabels,
}

/// Bounds of rendered blocks without text geometry, reported while painting
/// so that pointer and Up/Down hit-testing can enter them.
pub(crate) type BlockBounds = Arc<Mutex<HashMap<u64, Bounds<Pixels>>>>;

/// Data of a [`BLOCK`] custom node.
pub(crate) struct BlockPreview {
    pub key: u64,
    /// Report the block's bounds under `key` (the source is not shown).
    pub register: Option<BlockBounds>,
    pub body: PreviewBody,
    pub theme: Arc<PreviewTheme>,
}

/// What a derived block shows.
pub(crate) enum PreviewBody {
    Math {
        shown: Shown,
        source: String,
    },
    Diagram {
        shown: Shown,
        source: String,
    },
    Html {
        fragment: Arc<HtmlFragment>,
        base: ResolveBase,
        remote: RemoteImages,
    },
}

/// Data of an [`INLINE`] custom node (inline math).
pub(crate) struct InlinePreview {
    pub shown: Shown,
    pub tex: String,
    pub theme: Arc<PreviewTheme>,
}

/// The Markdown extensions drawing derived nodes.
pub(crate) fn extensions() -> MarkdownExtensions {
    MarkdownExtensions::default()
        .block_renderer(BLOCK, |node, window, cx| {
            match node.data::<BlockPreview>() {
                Some(p) => render_block(p, window, cx),
                None => div().into_any_element(),
            }
        })
        .plugin(InlinePlugin)
}

struct InlinePlugin;

impl MarkdownPlugin for InlinePlugin {
    fn name(&self) -> &str {
        INLINE
    }

    fn parse(&self, _: &markdown_ast::Node, _: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
        None
    }

    fn render_inline(
        &self,
        node: &MarkdownNode,
        context: &InlineRenderContext,
        _: &mut Window,
        _: &mut App,
    ) -> Option<InlineElement> {
        let p = node.data::<InlinePreview>()?;
        Some(render_inline_math(p, context))
    }
}

fn render_inline_math(p: &InlinePreview, context: &InlineRenderContext) -> InlineElement {
    if let Some(Presentation::Math(m)) = p.shown.presentation.as_deref() {
        let fs = m.font_size;
        let f = &m.render.formula;
        #[allow(clippy::cast_possible_truncation)]
        let (w, h, ascent) = (
            (f.width() as f32) * fs,
            ((f.height() + f.depth()) as f32) * fs,
            (f.height() as f32) * fs,
        );
        let opacity = if p.shown.pending { 0.5 } else { 1.0 };
        let (w, h) = (w.max(1.0), h.max(1.0));
        // The host rejects a baseline below the measured box, and layout
        // rounds sizes to whole pixels: the box takes the rounded-up size,
        // the formula keeps its exact one at the top.
        return InlineElement::new(
            div()
                .w(px(w.ceil()))
                .h(px(h.ceil()))
                .child(img(m.image.clone()).w(px(w)).h(px(h)).opacity(opacity)),
        )
        .with_baseline(px(ascent.min(h)));
    }
    // Pending or failed: the TeX itself, never a blank.
    let color = if p.shown.diagnostics.is_empty() {
        p.theme.muted
    } else {
        p.theme.error
    };
    InlineElement::new(
        div()
            .text_color(color)
            .text_size(context.font_size())
            .child(format!("${}$", p.tex)),
    )
}

fn render_block(p: &BlockPreview, window: &mut Window, cx: &mut App) -> AnyElement {
    let theme = &p.theme;
    let body = match &p.body {
        PreviewBody::Math { shown, source } => {
            shown_block(p.key, shown, source, theme, cx, |pres, key| match pres {
                Presentation::Math(m) => Some(math_block(key, m)),
                _ => None,
            })
        }
        PreviewBody::Diagram { shown, source } => {
            shown_block(p.key, shown, source, theme, cx, |pres, key| match pres {
                Presentation::Diagram(d) => Some(diagram_block(key, d)),
                _ => None,
            })
        }
        PreviewBody::Html {
            fragment,
            base,
            remote,
        } => {
            let mut r = HtmlRender {
                theme,
                base,
                remote,
                key: p.key,
                next_id: 0,
                mono: cx.theme().mono_font_family.clone(),
            };
            let children = r.blocks(&fragment.nodes, Inline::default(), window, cx);
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap_2()
                .children(children)
                .into_any_element()
        }
    };
    let mut root = div().w_full().relative().child(body);
    if let Some(sink) = p.register.clone() {
        let key = p.key;
        root = root.child(
            canvas(
                move |bounds, _, _| {
                    if let Ok(mut map) = sink.lock() {
                        map.insert(key, bounds);
                    }
                },
                |_, (), _, _| {},
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        );
    }
    root.into_any_element()
}

/// A derived block in its current state: the presentation (faded while a
/// newer revision renders), else the source text; then the diagnostics and
/// the "Preview not updated" notice.
fn shown_block(
    key: u64,
    shown: &Shown,
    source: &str,
    theme: &PreviewTheme,
    cx: &App,
    draw: impl Fn(&Presentation, u64) -> Option<AnyElement>,
) -> AnyElement {
    let drawn = shown.presentation.as_deref().and_then(|p| draw(p, key));
    let mut col = div().w_full().flex().flex_col().gap_1();
    col = match drawn {
        Some(el) => col.child(
            div()
                .w_full()
                .when(shown.pending, |d| d.opacity(0.5))
                .child(el),
        ),
        None => col.child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .text_color(if shown.diagnostics.is_empty() {
                    theme.muted
                } else {
                    theme.foreground
                })
                .font_family(cx.theme().mono_font_family.clone())
                .text_size(theme.font_size * 0.875)
                .child(source.to_owned())
                .when(shown.pending, |d| {
                    d.child(
                        div()
                            .text_color(theme.muted)
                            .text_size(theme.font_size * 0.75)
                            .child(theme.labels.rendering.clone()),
                    )
                }),
        ),
    };
    if shown.not_updated {
        col = col.child(
            div()
                .text_size(theme.font_size * 0.75)
                .text_color(theme.muted)
                .child(theme.labels.not_updated.clone()),
        );
    }
    for d in &shown.diagnostics {
        let text = match d.line_column {
            Some((line, column)) => format!(
                "{}: {}",
                theme
                    .labels
                    .line_column
                    .replace("{line}", &line.to_string())
                    .replace("{column}", &column.to_string()),
                d.message
            ),
            None => d.message.clone(),
        };
        col = col.child(
            div()
                .text_size(theme.font_size * 0.8)
                .text_color(theme.error)
                .child(text),
        );
    }
    col.into_any_element()
}

#[allow(clippy::cast_possible_truncation)]
fn math_block(key: u64, m: &crate::derived::MathImage) -> AnyElement {
    let fs = m.font_size;
    let f = &m.render.formula;
    let w = px(((f.width() as f32) * fs).max(1.0));
    let h = px((((f.height() + f.depth()) as f32) * fs).max(1.0));
    let tag = m
        .tag
        .as_ref()
        .zip(m.render.tag.as_ref())
        .map(|(image, (_, b))| {
            let tw = px(((b.width() as f32) * fs).max(1.0));
            let th = px((((b.height() + b.depth()) as f32) * fs).max(1.0));
            (image.clone(), tw, th)
        });
    let pad = tag.as_ref().map_or(px(0.), |(_, tw, _)| *tw + px(16.));
    let mut inner = div()
        .relative()
        .w_full()
        .min_w(w + pad * 2.)
        .px(pad)
        .flex()
        .justify_center()
        .child(img(m.image.clone()).w(w).h(h).flex_none());
    if let Some((image, tw, th)) = tag {
        inner = inner.child(
            div()
                .absolute()
                .right_0()
                .top((h - th) / 2.)
                .child(img(image).w(tw).h(th)),
        );
    }
    div()
        .id(ElementId::NamedInteger("sumi-math".into(), key))
        .w_full()
        .overflow_x_scroll()
        .py_1()
        .child(inner)
        .into_any_element()
}

#[allow(clippy::cast_possible_truncation)]
fn diagram_block(key: u64, d: &crate::derived::DiagramImage) -> AnyElement {
    let w = px((d.width as f32).max(1.0));
    let h = px((d.height as f32).max(1.0));
    div()
        .id(ElementId::NamedInteger("sumi-diagram".into(), key))
        .w_full()
        .overflow_x_scroll()
        .child(
            div()
                .w_full()
                .min_w(w)
                .flex()
                .justify_center()
                .child(img(d.image.clone()).w(w).h(h).flex_none()),
        )
        .into_any_element()
}

/// Encodes a resolved image reference for the render context's resolver.
#[must_use]
pub(crate) fn encode_image(base: &ResolveBase, src: &str) -> String {
    match base.resolve(src) {
        Resolved::Local(path) => format!("local:{}", path.display()),
        Resolved::Remote(url) => format!("remote:{url}"),
        Resolved::Data(_) | Resolved::Unresolved(_) => "none:".to_owned(),
    }
}

/// The image source of an encoded reference.
pub(crate) fn decode_image(uri: &str, remote: &RemoteImages) -> ImageSource {
    if let Some(path) = uri.strip_prefix("local:") {
        return ImageSource::from(std::path::PathBuf::from(path));
    }
    if let Some(url) = uri.strip_prefix("remote:")
        && let Ok(map) = remote.read()
    {
        match map.get(url) {
            Some(RemoteImage::Ready(image)) => return ImageSource::Image(image.clone()),
            Some(RemoteImage::Loading) => return ImageSource::Custom(Arc::new(|_, _| None)),
            _ => {}
        }
    }
    ImageSource::Custom(Arc::new(|_, _| {
        Some(Err(ImageCacheError::Asset("image unavailable".into())))
    }))
}

/// Inline formatting inherited inside the HTML tree.
#[derive(Debug, Clone, Copy, Default)]
#[allow(clippy::struct_excessive_bools)]
struct Inline {
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
    code: bool,
    mark: bool,
    link: bool,
    pre: bool,
    color: Option<Hsla>,
    scale: Option<f32>,
}

/// Opens an embed target externally (a user action).
type Opener = Box<dyn Fn(&mut App) + 'static>;

enum Run {
    Text(String, Inline),
    Element(AnyElement),
}

struct HtmlRender<'a> {
    theme: &'a PreviewTheme,
    base: &'a ResolveBase,
    remote: &'a RemoteImages,
    key: u64,
    next_id: u64,
    mono: SharedString,
}

fn color_of(e: &HtmlElement, property: &str) -> Option<Hsla> {
    let c = crate::html_inline::parse_color(e.style(property)?)?;
    Some(rgba(c).into())
}

impl HtmlRender<'_> {
    fn id(&mut self, name: &'static str) -> ElementId {
        self.next_id += 1;
        ElementId::NamedInteger(
            SharedString::new_static(name),
            self.key.wrapping_mul(1_000_003).wrapping_add(self.next_id),
        )
    }

    fn inline_style(e: &HtmlElement, mut st: Inline) -> Inline {
        match e.tag {
            Tag::B | Tag::Strong | Tag::Dt | Tag::Th | Tag::Summary => st.bold = true,
            Tag::I | Tag::Em => st.italic = true,
            Tag::U => st.underline = true,
            Tag::S | Tag::Del => st.strike = true,
            Tag::Code | Tag::Kbd | Tag::Samp => st.code = true,
            Tag::Mark => st.mark = true,
            Tag::A => st.link = true,
            Tag::Small | Tag::Sub | Tag::Sup => st.scale = Some(0.8),
            Tag::Pre => st.pre = true,
            Tag::H1 => {
                st.bold = true;
                st.scale = Some(2.0);
            }
            Tag::H2 => {
                st.bold = true;
                st.scale = Some(1.5);
            }
            Tag::H3 => {
                st.bold = true;
                st.scale = Some(1.25);
            }
            Tag::H4 | Tag::H5 | Tag::H6 => st.bold = true,
            _ => {}
        }
        if let Some(c) = color_of(e, "color") {
            st.color = Some(c);
        }
        if let Some(w) = e.style("font-weight") {
            st.bold |= matches!(w, "bold" | "bolder") || w.parse::<u16>().is_ok_and(|n| n >= 600);
        }
        if e.style("font-style").is_some_and(|s| s == "italic") {
            st.italic = true;
        }
        if let Some(d) = e.style("text-decoration") {
            st.underline |= d.contains("underline");
            st.strike |= d.contains("line-through");
        }
        st
    }

    fn highlight(&self, st: Inline) -> HighlightStyle {
        HighlightStyle {
            color: st.color.or_else(|| st.link.then_some(self.theme.link)),
            font_weight: st.bold.then_some(FontWeight::BOLD),
            font_style: st.italic.then_some(FontStyle::Italic),
            background_color: if st.code {
                Some(self.theme.code_background)
            } else if st.mark {
                Some(hsla(0.14, 0.95, 0.55, 0.35))
            } else {
                None
            },
            underline: (st.underline || st.link).then(|| UnderlineStyle {
                thickness: px(1.),
                ..UnderlineStyle::default()
            }),
            strikethrough: st.strike.then(|| StrikethroughStyle {
                thickness: px(1.),
                ..StrikethroughStyle::default()
            }),
            ..HighlightStyle::default()
        }
    }

    /// Block-level children: inline runs are gathered into paragraphs.
    fn blocks(
        &mut self,
        nodes: &[HtmlNode],
        st: Inline,
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<AnyElement> {
        let mut out = Vec::new();
        let mut runs = Vec::new();
        for n in nodes {
            let inline = match n {
                HtmlNode::Text(_) => true,
                HtmlNode::Element(e) => e.tag.is_inline(),
                HtmlNode::Embed(_) | HtmlNode::Blocked(_) => false,
            };
            if inline {
                self.inline(n, st, &mut runs, window, cx);
            } else {
                if let Some(p) = self.paragraph(std::mem::take(&mut runs), st) {
                    out.push(p);
                }
                out.push(self.block(n, st, window, cx));
            }
        }
        if let Some(p) = self.paragraph(runs, st) {
            out.push(p);
        }
        out
    }

    fn inline(
        &mut self,
        n: &HtmlNode,
        st: Inline,
        runs: &mut Vec<Run>,
        window: &mut Window,
        cx: &mut App,
    ) {
        match n {
            HtmlNode::Text(t) => runs.push(Run::Text(t.clone(), st)),
            HtmlNode::Element(e) if e.tag == Tag::Br => {
                runs.push(Run::Text("\n".into(), Inline { pre: true, ..st }))
            }
            HtmlNode::Element(e) if e.tag == Tag::Img => runs.push(Run::Element(self.image(e))),
            HtmlNode::Element(e) => {
                let inner = Self::inline_style(e, st);
                for c in &e.children {
                    self.inline(c, inner, runs, window, cx);
                }
            }
            other => runs.push(Run::Element(self.block(other, st, window, cx))),
        }
    }

    /// One paragraph of inline runs.
    fn paragraph(&mut self, runs: Vec<Run>, st: Inline) -> Option<AnyElement> {
        // Whitespace collapses as in HTML, except in `pre`.
        let mut pieces: Vec<Run> = Vec::new();
        for r in runs {
            match r {
                Run::Text(t, s) if !s.pre => {
                    let mut c = String::with_capacity(t.len());
                    let mut space = false;
                    for ch in t.chars() {
                        if ch.is_whitespace() {
                            space = true;
                        } else {
                            if space {
                                c.push(' ');
                            }
                            space = false;
                            c.push(ch);
                        }
                    }
                    if space {
                        c.push(' ');
                    }
                    pieces.push(Run::Text(c, s));
                }
                other => pieces.push(other),
            }
        }
        let has_content = pieces.iter().any(|r| match r {
            Run::Text(t, _) => !t.trim().is_empty(),
            Run::Element(_) => true,
        });
        if !has_content {
            return None;
        }
        let mut row = div()
            .w_full()
            .flex()
            .flex_wrap()
            .items_end()
            .when_some(st.scale, |d, s| d.text_size(self.theme.font_size * s))
            .when(st.pre, |d| d.font_family(self.mono.clone()));
        let mut text = String::new();
        let mut highlights = Vec::new();
        let flush = |text: &mut String, highlights: &mut Vec<_>, row: Div| -> Div {
            if text.is_empty() {
                return row;
            }
            let t = std::mem::take(text);
            let hl = std::mem::take(highlights);
            row.child(StyledText::new(t).with_highlights(hl))
        };
        let last = pieces.len().saturating_sub(1);
        for (i, r) in pieces.into_iter().enumerate() {
            match r {
                Run::Text(mut t, s) => {
                    if text.is_empty() && i == 0 && !s.pre {
                        t = t.trim_start().to_owned();
                    }
                    if i == last && !s.pre {
                        t = t.trim_end().to_owned();
                    }
                    let start = text.len();
                    text.push_str(&t);
                    highlights.push((start..text.len(), self.highlight(s)));
                }
                Run::Element(el) => {
                    row = flush(&mut text, &mut highlights, row);
                    row = row.child(el);
                }
            }
        }
        row = flush(&mut text, &mut highlights, row);
        Some(row.into_any_element())
    }

    fn block(&mut self, n: &HtmlNode, st: Inline, window: &mut Window, cx: &mut App) -> AnyElement {
        let theme = self.theme;
        match n {
            HtmlNode::Text(t) => div().child(t.clone()).into_any_element(),
            HtmlNode::Blocked(b) => div()
                .font_family(self.mono.clone())
                .text_color(theme.muted)
                .child(b.markup.clone())
                .into_any_element(),
            HtmlNode::Embed(e) => self.embed(e),
            HtmlNode::Element(e) => {
                let inner = Self::inline_style(e, st);
                let children = |r: &mut Self, window: &mut Window, cx: &mut App| {
                    r.blocks(&e.children, inner, window, cx)
                };
                let mut d = div().w_full().flex().flex_col().gap_1();
                if let Some(bg) =
                    color_of(e, "background-color").or_else(|| color_of(e, "background"))
                {
                    d = d.bg(bg).p_1();
                }
                d = match e.style("text-align") {
                    Some("center") => d.items_center(),
                    Some("right") => d.items_end(),
                    _ => d,
                };
                match e.tag {
                    Tag::Hr => div()
                        .w_full()
                        .h(px(1.))
                        .my_2()
                        .bg(theme.border)
                        .into_any_element(),
                    Tag::Blockquote => d
                        .border_l_4()
                        .border_color(theme.border)
                        .pl_3()
                        .text_color(theme.muted)
                        .children(children(self, window, cx))
                        .into_any_element(),
                    Tag::Pre => d
                        .bg(theme.code_background)
                        .p_2()
                        .rounded_md()
                        .font_family(self.mono.clone())
                        .children(children(self, window, cx))
                        .into_any_element(),
                    Tag::Ul | Tag::Ol => {
                        let ordered = e.tag == Tag::Ol;
                        let mut n = 0;
                        let mut items = Vec::new();
                        for c in &e.children {
                            let HtmlNode::Element(li) = c else {
                                continue;
                            };
                            n += 1;
                            let marker = if ordered {
                                format!("{n}.")
                            } else {
                                "•".to_owned()
                            };
                            let body = self.blocks(&li.children, inner, window, cx);
                            items.push(
                                div()
                                    .flex()
                                    .gap_2()
                                    .child(div().flex_none().min_w(px(16.)).child(marker))
                                    .child(div().flex_1().flex().flex_col().children(body)),
                            );
                        }
                        d.children(items).into_any_element()
                    }
                    Tag::Dd => d
                        .pl_6()
                        .children(children(self, window, cx))
                        .into_any_element(),
                    Tag::Table => {
                        let mut rows = Vec::new();
                        self.table_rows(&e.children, inner, &mut rows, window, cx);
                        d.gap_0()
                            .border_1()
                            .border_color(theme.border)
                            .children(rows)
                            .into_any_element()
                    }
                    Tag::Details => d.children(children(self, window, cx)).into_any_element(),
                    Tag::Summary => {
                        let mut runs = vec![Run::Text("▾ ".into(), inner)];
                        for c in &e.children {
                            self.inline(c, inner, &mut runs, window, cx);
                        }
                        self.paragraph(runs, inner)
                            .unwrap_or_else(|| div().into_any_element())
                    }
                    Tag::Img => self.image(e),
                    Tag::H1 | Tag::H2 | Tag::H3 | Tag::H4 | Tag::H5 | Tag::H6 => d
                        .when_some(inner.scale, |d, s| d.text_size(theme.font_size * s))
                        .children(children(self, window, cx))
                        .into_any_element(),
                    _ => d.children(children(self, window, cx)).into_any_element(),
                }
            }
        }
    }

    fn table_rows(
        &mut self,
        nodes: &[HtmlNode],
        st: Inline,
        rows: &mut Vec<AnyElement>,
        window: &mut Window,
        cx: &mut App,
    ) {
        for n in nodes {
            let HtmlNode::Element(e) = n else {
                continue;
            };
            match e.tag {
                Tag::Thead | Tag::Tbody | Tag::Tfoot => {
                    self.table_rows(&e.children, st, rows, window, cx);
                }
                Tag::Tr => {
                    let mut cells = Vec::new();
                    for c in &e.children {
                        let HtmlNode::Element(cell) = c else {
                            continue;
                        };
                        let inner = Self::inline_style(cell, st);
                        let span = cell
                            .attr("colspan")
                            .and_then(|v| v.trim().parse::<u16>().ok())
                            .unwrap_or(1)
                            .max(1);
                        let body = self.blocks(&cell.children, inner, window, cx);
                        cells.push(
                            div()
                                .flex_grow(f32::from(span))
                                .flex_basis(relative(0.))
                                .min_w(px(40. * f32::from(span)))
                                .p_1()
                                .border_1()
                                .border_color(self.theme.border)
                                .children(body),
                        );
                    }
                    rows.push(div().w_full().flex().children(cells).into_any_element());
                }
                Tag::Caption => {
                    let body = self.blocks(&e.children, st, window, cx);
                    rows.push(div().w_full().p_1().children(body).into_any_element());
                }
                _ => {}
            }
        }
    }

    fn image(&mut self, e: &HtmlElement) -> AnyElement {
        let src = e.attr("src").unwrap_or_default();
        let alt = e.attr("alt").unwrap_or_default().to_owned();
        let width = e.attr("width").and_then(crate::html_inline::css_px);
        let height = e.attr("height").and_then(crate::html_inline::css_px);
        let zoom = e.zoom_percent();
        let source = decode_image(&encode_image(self.base, src), self.remote);
        let theme_muted = self.theme.muted;
        let border = self.theme.border;
        #[allow(clippy::cast_precision_loss)]
        let scale = |v: u32| px(v as f32 * zoom.unwrap_or(100.0) / 100.0);
        img(source)
            .id(self.id("sumi-html-img"))
            .max_w(relative(1.))
            .object_fit(ObjectFit::Contain)
            .when_some(width, |i, w| i.w(scale(w)))
            .when_some(height, |i, h| i.h(scale(h)))
            .with_fallback(move || {
                div()
                    .border_1()
                    .border_color(border)
                    .px_1()
                    .text_color(theme_muted)
                    .child(alt.clone())
                    .into_any_element()
            })
            .into_any_element()
    }

    /// Placeholder card for `iframe` / `video` / `audio` (A6): its size comes
    /// only from the element's own known width and height.
    fn embed(&mut self, e: &Embed) -> AnyElement {
        let theme = self.theme;
        let kind = match e.kind {
            EmbedKind::Iframe => theme.labels.iframe.clone(),
            EmbedKind::Video => theme.labels.video.clone(),
            EmbedKind::Audio => theme.labels.audio.clone(),
        };
        let title = e.title.clone().unwrap_or_default();
        let origin = e
            .origin
            .clone()
            .or_else(|| e.src.clone())
            .unwrap_or_default();
        let target = e.src.as_deref().map(|s| {
            resolve_media(
                s,
                &sumi_render::image::ResolveContext {
                    document_path: self.base.document_path.as_deref(),
                    image_root: None,
                    container_root: None,
                },
            )
        });
        let mut card = div()
            .id(self.id("sumi-embed"))
            .max_w(relative(1.))
            .flex()
            .flex_col()
            .justify_center()
            .gap_1()
            .p_3()
            .rounded_md()
            .border_1()
            .border_color(theme.border)
            .bg(theme.code_background)
            .child(
                div()
                    .font_weight(FontWeight::BOLD)
                    .child(if title.is_empty() {
                        kind.to_string()
                    } else {
                        format!("{kind}: {title}")
                    }),
            )
            .child(div().text_color(theme.muted).child(origin));
        if let Some((w, h)) = e.aspect_ratio() {
            #[allow(clippy::cast_precision_loss)]
            let (w, h) = (w as f32, h as f32);
            let width = w.min(640.0);
            card = card.w(px(width)).h(px(width * h / w));
        }
        let open: Option<Opener> = match target {
            Some(Resolved::Remote(url)) => Some(Box::new(move |cx: &mut App| cx.open_url(&url))),
            Some(Resolved::Local(path)) => {
                Some(Box::new(move |cx: &mut App| cx.open_with_system(&path)))
            }
            _ => None,
        };
        if let Some(open) = open {
            card = card.child(
                div()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        Button::new(self.id("sumi-embed-open"))
                            .label(theme.labels.open_externally.clone())
                            .on_click(move |_, _, cx| open(cx)),
                    ),
            );
        }
        card.into_any_element()
    }
}
