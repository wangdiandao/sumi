//! HTML construction (`docs/design/export.md#html-construction`,
//! `#resource-handling`).
//!
//! The output is generated from the export model, never from the editing
//! interface: no caret, selection, toolbar, expanded markup or internal
//! state. It is deterministic for the same snapshot, options and render
//! results (no timestamps, stable attribute order).
//!
//! - Themed HTML embeds the CSS compiled from the export theme (passed in
//!   by the caller, A1) and can include an outline sidebar.
//! - HTML without styles keeps only semantic elements and no theme rules;
//!   math is rendered SVG or LaTeX source per the "unstyled HTML" setting.
//! - Image references are kept exactly as written; attachments are not
//!   copied.

use std::fmt::Write as _;

use crate::ir::{self, Block, ExportDiagnostic, HeadingRef, Inline, IrDocument};
use crate::profile::{HtmlOptions, HtmlPlainOptions};
use crate::snapshot::{ExportSnapshot, HighlightSpan, RenderProvider, Rendered, RenderedSvg};

/// How unstyled HTML writes math (Preferences: "When copying/exporting as
/// unstyled HTML", `docs/design/rendering.md#inline-math`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlainMath {
    /// Rendered SVG (default).
    #[default]
    Svg,
    /// LaTeX source.
    Latex,
}

impl PlainMath {
    /// From the `markdown.mathInHtml` preference (`svg` / `latex`).
    #[must_use]
    pub fn from_pref(value: &str) -> Self {
        if value.eq_ignore_ascii_case("latex") {
            Self::Latex
        } else {
            Self::Svg
        }
    }
}

/// Which HTML flavor to build.
#[derive(Debug, Clone, Copy)]
pub enum HtmlFlavor<'a> {
    /// Themed HTML.
    Themed {
        /// Profile fields (after YAML overrides).
        options: &'a HtmlOptions,
        /// CSS compiled from the export theme's tokens.
        theme_css: &'a str,
    },
    /// HTML without styles.
    Plain {
        /// Profile fields (after YAML overrides).
        options: &'a HtmlPlainOptions,
        /// Math output.
        math: PlainMath,
    },
}

/// Document-level options shared by every export.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContentOptions {
    /// Keep single line breaks on export/print (Preferences, on by default).
    pub preserve_single_newline: bool,
}

impl Default for ContentOptions {
    fn default() -> Self {
        Self {
            preserve_single_newline: true,
        }
    }
}

/// A built HTML document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HtmlOutput {
    /// UTF-8 HTML text.
    pub html: String,
    /// Render problems (placeholders were exported instead).
    pub diagnostics: Vec<ExportDiagnostic>,
}

/// Builds the HTML document for `snapshot`.
#[must_use]
pub fn build_html(
    snapshot: &ExportSnapshot,
    flavor: HtmlFlavor<'_>,
    provider: &dyn RenderProvider,
    content: ContentOptions,
) -> HtmlOutput {
    let doc = ir::build(
        snapshot,
        provider,
        ir::IrOptions {
            preserve_single_newline: content.preserve_single_newline,
        },
    );
    let html = write_document(&doc, flavor);
    HtmlOutput {
        html,
        diagnostics: doc.diagnostics,
    }
}

/// Escapes text content.
pub(crate) fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            _ => o.push(c),
        }
    }
    o
}

const SIDEBAR_CSS: &str = "\n.sumi-outline{position:fixed;top:0;left:0;bottom:0;width:260px;overflow:auto;padding:1em;box-sizing:border-box;border-right:1px solid rgba(127,127,127,.3)}\n.sumi-outline ul{list-style:none;margin:0;padding-left:1em}\n.sumi-outline>ul{padding-left:0}\nbody.sumi-with-outline>main{margin-left:280px}\n@media print{.sumi-outline{display:none}body.sumi-with-outline>main{margin-left:0}}\n";

struct Writer<'a> {
    out: String,
    themed: bool,
    math: PlainMath,
    doc: &'a IrDocument,
    ref_counts: Vec<usize>,
}

fn write_document(doc: &IrDocument, flavor: HtmlFlavor<'_>) -> String {
    let (themed, math, head, body, sidebar, css) = match flavor {
        HtmlFlavor::Themed { options, theme_css } => (
            true,
            PlainMath::Svg,
            options.append_head.as_str(),
            options.append_body.as_str(),
            options.outline_sidebar,
            theme_css,
        ),
        HtmlFlavor::Plain { options, math } => (
            false,
            math,
            options.append_head.as_str(),
            options.append_body.as_str(),
            false,
            "",
        ),
    };
    let mut w = Writer {
        out: String::new(),
        themed,
        math,
        doc,
        ref_counts: vec![0; doc.footnotes.len() + 2],
    };
    w.out
        .push_str("<!DOCTYPE html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n");
    w.out
        .push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n");
    let _ = writeln!(w.out, "<title>{}</title>", esc(&doc.title));
    if themed {
        w.out.push_str("<style>\n");
        w.out.push_str(css);
        if sidebar {
            w.out.push_str(SIDEBAR_CSS);
        }
        w.out.push_str("</style>\n");
    }
    if !head.is_empty() {
        w.out.push_str(head);
        w.out.push('\n');
    }
    w.out.push_str("</head>\n");
    if themed && sidebar {
        w.out.push_str("<body class=\"sumi-with-outline\">\n");
        w.out
            .push_str("<nav class=\"sumi-outline\" aria-label=\"Outline\">\n");
        outline_list(&mut w.out, &doc.headings);
        w.out.push_str("</nav>\n");
    } else {
        w.out.push_str("<body>\n");
    }
    if themed {
        w.out.push_str("<main class=\"sumi-body\">\n");
    }
    for b in &doc.blocks {
        w.block(b);
    }
    if !doc.footnotes.is_empty() {
        w.out
            .push_str("<section class=\"footnotes\">\n<hr>\n<ol>\n");
        for f in &doc.footnotes {
            let _ = writeln!(w.out, "<li id=\"fn-{0}\" value=\"{0}\">", f.number);
            for b in &f.blocks {
                w.block(b);
            }
            let _ = writeln!(
                w.out,
                "<a href=\"#fnref-{}\" class=\"footnote-backref\">\u{21a9}</a>\n</li>",
                f.number
            );
        }
        w.out.push_str("</ol>\n</section>\n");
    }
    if themed {
        w.out.push_str("</main>\n");
    }
    if !body.is_empty() {
        w.out.push_str(body);
        w.out.push('\n');
    }
    w.out.push_str("</body>\n</html>\n");
    w.out
}

/// Nested `<ul>` of heading links (outline sidebar and `[TOC]`): each
/// heading is mounted under the nearest preceding heading of a smaller level.
fn outline_list(out: &mut String, headings: &[HeadingRef]) {
    out.push_str(
        "<ul>
",
    );
    // Open items: (level, has an open child list).
    let mut stack: Vec<(u8, bool)> = Vec::new();
    let close = |out: &mut String, (_, child): (u8, bool)| {
        if child {
            out.push_str(
                "</ul>
",
            );
        }
        out.push_str(
            "</li>
",
        );
    };
    for h in headings {
        while let Some(&top) = stack.last() {
            if top.0 < h.level {
                break;
            }
            stack.pop();
            close(out, top);
        }
        if let Some(top) = stack.last_mut()
            && !top.1
        {
            top.1 = true;
            out.push_str(
                "
<ul>
",
            );
        }
        let _ = write!(
            out,
            "<li><a href=\"#{}\">{}</a>",
            esc(&h.anchor),
            esc(&h.text)
        );
        stack.push((h.level, false));
    }
    while let Some(top) = stack.pop() {
        close(out, top);
    }
    out.push_str(
        "</ul>
",
    );
}

fn align_attr(a: sumi_syntax::Align) -> &'static str {
    match a {
        sumi_syntax::Align::None => "",
        sumi_syntax::Align::Left => " style=\"text-align:left\"",
        sumi_syntax::Align::Center => " style=\"text-align:center\"",
        sumi_syntax::Align::Right => " style=\"text-align:right\"",
    }
}

impl Writer<'_> {
    fn block(&mut self, b: &Block) {
        self.block_in(b, false);
    }

    fn block_in(&mut self, b: &Block, tight: bool) {
        match b {
            Block::Heading {
                level,
                anchor,
                content,
            } => {
                let _ = write!(self.out, "<h{level} id=\"{}\">", esc(anchor));
                self.inlines(content);
                let _ = writeln!(self.out, "</h{level}>");
            }
            Block::Paragraph(c) => {
                if tight {
                    self.inlines(c);
                    self.out.push('\n');
                } else {
                    self.out.push_str("<p>");
                    self.inlines(c);
                    self.out.push_str("</p>\n");
                }
            }
            Block::Quote(c) => {
                self.out.push_str("<blockquote>\n");
                for b in c {
                    self.block(b);
                }
                self.out.push_str("</blockquote>\n");
            }
            Block::Callout { kind, content } => {
                let word = kind.word();
                let lower = word.to_ascii_lowercase();
                let title = {
                    let mut t = lower.clone();
                    if let Some(f) = t.get_mut(0..1) {
                        f.make_ascii_uppercase();
                    }
                    t
                };
                let _ = writeln!(
                    self.out,
                    "<blockquote class=\"callout callout-{lower}\">\n<p class=\"callout-title\">{title}</p>"
                );
                for b in content {
                    self.block(b);
                }
                self.out.push_str("</blockquote>\n");
            }
            Block::List {
                ordered,
                start,
                tight,
                items,
            } => {
                if *ordered {
                    if *start == 1 {
                        self.out.push_str("<ol>\n");
                    } else {
                        let _ = writeln!(self.out, "<ol start=\"{start}\">");
                    }
                } else {
                    self.out.push_str("<ul>\n");
                }
                for item in items {
                    match item.task {
                        Some(checked) => {
                            let _ = write!(
                                self.out,
                                "<li class=\"task-list-item\"><input type=\"checkbox\" disabled{}> ",
                                if checked { " checked" } else { "" }
                            );
                        }
                        None => self.out.push_str("<li>"),
                    }
                    for b in &item.blocks {
                        self.block_in(b, *tight);
                    }
                    self.out.push_str("</li>\n");
                }
                self.out
                    .push_str(if *ordered { "</ol>\n" } else { "</ul>\n" });
            }
            Block::Code {
                lang,
                text,
                highlight,
            } => {
                if lang.is_empty() {
                    self.out.push_str("<pre><code>");
                } else {
                    let _ = write!(self.out, "<pre><code class=\"language-{}\">", esc(lang));
                }
                match highlight {
                    Some(spans) if self.themed => self.highlighted(text, spans),
                    _ => self.out.push_str(&esc(text)),
                }
                self.out.push_str("</code></pre>\n");
            }
            Block::Math { tex, rendered } => {
                self.out.push_str("<div class=\"math-block\">");
                self.math(tex, rendered, true);
                self.out.push_str("</div>\n");
            }
            Block::Diagram {
                lang,
                source,
                rendered,
            } => match rendered {
                Rendered::Ready(svg) => {
                    let _ = write!(self.out, "<figure class=\"diagram diagram-{}\">", esc(lang));
                    self.out.push_str(svg_body(&svg.svg));
                    self.out.push_str("</figure>\n");
                }
                _ => {
                    let _ = writeln!(
                        self.out,
                        "<pre class=\"diagram-error\"><code class=\"language-{}\">{}</code></pre>",
                        esc(lang),
                        esc(source)
                    );
                }
            },
            Block::Table {
                aligns,
                header,
                rows,
            } => {
                self.out.push_str("<table>\n<thead>\n<tr>");
                for (i, c) in header.iter().enumerate() {
                    let a = aligns.get(i).copied().unwrap_or_default();
                    let _ = write!(self.out, "<th{}>", align_attr(a));
                    self.inlines(c);
                    self.out.push_str("</th>");
                }
                self.out.push_str("</tr>\n</thead>\n");
                if !rows.is_empty() {
                    self.out.push_str("<tbody>\n");
                    for r in rows {
                        self.out.push_str("<tr>");
                        for (i, c) in r.iter().enumerate() {
                            let a = aligns.get(i).copied().unwrap_or_default();
                            let _ = write!(self.out, "<td{}>", align_attr(a));
                            self.inlines(c);
                            self.out.push_str("</td>");
                        }
                        self.out.push_str("</tr>\n");
                    }
                    self.out.push_str("</tbody>\n");
                }
                self.out.push_str("</table>\n");
            }
            Block::Html { source, .. } => {
                // Raw HTML is document content and is kept verbatim.
                self.out.push_str(source);
                self.out.push('\n');
            }
            Block::Rule => self.out.push_str("<hr>\n"),
            Block::Toc => {
                self.out.push_str("<nav class=\"toc\">\n");
                outline_list(&mut self.out, &self.doc.headings);
                self.out.push_str("</nav>\n");
            }
        }
    }

    fn highlighted(&mut self, text: &str, spans: &[HighlightSpan]) {
        let mut pos = 0;
        let mut sorted: Vec<&HighlightSpan> = spans.iter().collect();
        sorted.sort_by_key(|s| s.range.start);
        for s in sorted {
            let (start, end) = (s.range.start.max(pos), s.range.end.min(text.len()));
            if start >= end || !text.is_char_boundary(start) || !text.is_char_boundary(end) {
                continue;
            }
            self.out.push_str(&esc(&text[pos..start]));
            let mut style = String::new();
            if let Some(c) = s.color {
                let _ = write!(style, "color:{};", c.hex());
            }
            if s.bold {
                style.push_str("font-weight:bold;");
            }
            if s.italic {
                style.push_str("font-style:italic;");
            }
            self.out.push_str("<span");
            if let Some(class) = &s.class {
                let _ = write!(self.out, " class=\"tok-{}\"", esc(class));
            }
            if !style.is_empty() {
                let _ = write!(self.out, " style=\"{style}\"");
            }
            self.out.push('>');
            self.out.push_str(&esc(&text[start..end]));
            self.out.push_str("</span>");
            pos = end;
        }
        self.out.push_str(&esc(&text[pos.min(text.len())..]));
    }

    fn math(&mut self, tex: &str, rendered: &Rendered<RenderedSvg>, display: bool) {
        match rendered {
            Rendered::Ready(svg) if self.themed || self.math == PlainMath::Svg => {
                self.out.push_str(svg_body(&svg.svg));
            }
            _ => {
                if display {
                    let _ = write!(self.out, "$$\n{}\n$$", esc(tex));
                } else {
                    let _ = write!(self.out, "${}$", esc(tex));
                }
            }
        }
    }

    fn inlines(&mut self, c: &[Inline]) {
        for i in c {
            self.inline(i);
        }
    }

    fn wrap(&mut self, tag: &str, c: &[Inline]) {
        let _ = write!(self.out, "<{tag}>");
        self.inlines(c);
        let _ = write!(self.out, "</{tag}>");
    }

    fn inline(&mut self, i: &Inline) {
        match i {
            Inline::Text(s) => self.out.push_str(&esc(s)),
            Inline::Code(s) => {
                let _ = write!(self.out, "<code>{}</code>", esc(s));
            }
            Inline::SoftBreak => self.out.push('\n'),
            Inline::HardBreak => self.out.push_str("<br>\n"),
            Inline::Emph(c) => self.wrap("em", c),
            Inline::Strong(c) => self.wrap("strong", c),
            Inline::Strike(c) => self.wrap("del", c),
            Inline::Highlight(c) => self.wrap("mark", c),
            Inline::Sub(c) => self.wrap("sub", c),
            Inline::Sup(c) => self.wrap("sup", c),
            Inline::Underline(c) => self.wrap("u", c),
            Inline::Link {
                dest,
                title,
                content,
            } => {
                let _ = write!(self.out, "<a href=\"{}\"", esc(dest));
                if !title.is_empty() {
                    let _ = write!(self.out, " title=\"{}\"", esc(title));
                }
                self.out.push('>');
                self.inlines(content);
                self.out.push_str("</a>");
            }
            Inline::Image { dest, title, alt } => {
                let _ = write!(self.out, "<img src=\"{}\" alt=\"{}\"", esc(dest), esc(alt));
                if !title.is_empty() {
                    let _ = write!(self.out, " title=\"{}\"", esc(title));
                }
                self.out.push('>');
            }
            Inline::Math { tex, rendered } => {
                self.out.push_str("<span class=\"math-inline\">");
                self.math(tex, rendered, false);
                self.out.push_str("</span>");
            }
            Inline::FootnoteRef { number } => {
                let n = *number;
                let count = self.ref_counts.get(n).copied().unwrap_or(0);
                if let Some(c) = self.ref_counts.get_mut(n) {
                    *c += 1;
                }
                let id = if count == 0 {
                    format!("fnref-{n}")
                } else {
                    format!("fnref-{n}-{}", count + 1)
                };
                let _ = write!(
                    self.out,
                    "<sup class=\"footnote-ref\"><a href=\"#fn-{n}\" id=\"{id}\">{n}</a></sup>"
                );
            }
            Inline::Html(raw) => self.out.push_str(raw),
        }
    }
}

/// Drops an XML declaration / doctype so the SVG can be inlined.
fn svg_body(svg: &str) -> &str {
    match svg.find("<svg") {
        Some(i) => svg[i..].trim_end(),
        None => svg.trim(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::tests::snap;
    use crate::snapshot::{NoRender, Rgba};
    use pretty_assertions::assert_eq;

    fn body(html: &str) -> &str {
        let s = html.find("<body>\n").map_or(0, |i| i + 7);
        let e = html.find("</body>").unwrap_or(html.len());
        &html[s..e]
    }

    fn plain(text: &str, opts: &HtmlPlainOptions) -> HtmlOutput {
        build_html(
            &snap(text),
            HtmlFlavor::Plain {
                options: opts,
                math: PlainMath::Svg,
            },
            &NoRender,
            ContentOptions::default(),
        )
    }

    #[test]
    fn v47_unstyled_body_is_exactly_semantic() {
        let out = plain("# A\n\n**B**", &HtmlPlainOptions::default());
        assert_eq!(
            body(&out.html),
            "<h1 id=\"a\">A</h1>\n<p><strong>B</strong></p>\n"
        );
        assert!(!out.html.contains("<style"));
        assert!(!out.html.contains("font"));
        assert!(out.html.contains("<meta charset=\"utf-8\">"));
        assert!(out.html.contains("<title>Untitled</title>"));
    }

    #[test]
    fn x01_appended_content_and_no_ui_leaks() {
        let opts = HtmlPlainOptions {
            append_head: "<meta name=\"x\" content=\"1\">".into(),
            append_body: "<script src=\"a.js\"></script>".into(),
        };
        let out = plain(
            "---\ntitle: T & U\n---\n# H\n\n- [x] done\n- [ ] todo\n\n| a | b |\n|:-|-:|\n| 1 | 2 |\n\n![alt](<img/a b.png> \"t\")\n\n> [!NOTE]\n> hi\n",
            &opts,
        );
        let h = &out.html;
        assert!(h.contains("<title>T &amp; U</title>"));
        assert!(h.contains("<meta name=\"x\" content=\"1\">\n</head>"));
        assert!(h.contains("<script src=\"a.js\"></script>\n</body>"));
        assert!(h.contains("<input type=\"checkbox\" disabled checked> done"));
        assert!(
            h.contains("<th style=\"text-align:left\">a</th><th style=\"text-align:right\">b</th>")
        );
        // Original image reference kept.
        assert!(
            h.contains("<img src=\"img/a b.png\" alt=\"alt\" title=\"t\">"),
            "{h}"
        );
        assert!(h.contains("<blockquote class=\"callout callout-note\">"));
        for leak in [
            "caret",
            "selection",
            "toolbar",
            "contenteditable",
            "---",
            "**",
        ] {
            assert!(!h.contains(leak), "{leak} in {h}");
        }
    }

    #[test]
    fn x02_outline_sidebar_links_match_heading_ids() {
        let opts = HtmlOptions {
            outline_sidebar: true,
            ..HtmlOptions::default()
        };
        let out = build_html(
            &snap("# Intro\n\n## Part *one*\n\n# Intro\n\n[TOC]\n"),
            HtmlFlavor::Themed {
                options: &opts,
                theme_css: "body{color:#333}",
            },
            &NoRender,
            ContentOptions::default(),
        );
        let h = &out.html;
        assert!(h.contains("<style>\nbody{color:#333}"));
        let nav_start = h.find("<nav class=\"sumi-outline\"").unwrap_or(0);
        let nav_end = h[nav_start..].find("</nav>").unwrap_or(0) + nav_start;
        let nav = &h[nav_start..nav_end];
        assert_eq!(nav.matches("<a href=").count(), 3, "{nav}");
        for id in ["intro", "part-one", "intro-1"] {
            assert!(nav.contains(&format!("href=\"#{id}\"")), "{nav}");
            assert!(h.contains(&format!(" id=\"{id}\">")), "{id}");
        }
        // Nesting: Part one is inside Intro's item.
        assert!(nav.contains("<li><a href=\"#intro\">Intro</a>\n<ul>\n<li><a href=\"#part-one\">Part one</a></li>\n</ul>\n</li>"), "{nav}");
        // Balanced lists.
        assert_eq!(nav.matches("<ul>").count(), nav.matches("</ul>").count());
        assert_eq!(nav.matches("<li>").count(), nav.matches("</li>").count());
    }

    #[test]
    fn footnotes_link_both_ways() {
        let out = plain("a[^x] b[^x]\n\n[^x]: note\n", &HtmlPlainOptions::default());
        let h = &out.html;
        assert!(h.contains("<a href=\"#fn-1\" id=\"fnref-1\">1</a>"));
        assert!(h.contains("<a href=\"#fn-1\" id=\"fnref-1-2\">1</a>"));
        assert!(h.contains("<li id=\"fn-1\" value=\"1\">"));
        assert!(h.contains("href=\"#fnref-1\" class=\"footnote-backref\""));
    }

    struct Fake;
    impl RenderProvider for Fake {
        fn math(&self, r: &crate::snapshot::MathRequest<'_>) -> Rendered<RenderedSvg> {
            Rendered::Ready(RenderedSvg {
                svg: format!("<?xml version=\"1.0\"?><svg data-tex=\"{}\"></svg>", r.tex),
                width: 10.0,
                height: 10.0,
                depth: 2.0,
                em: 16.0,
            })
        }
        fn highlight(&self, _: &str, _: &str) -> Option<Vec<HighlightSpan>> {
            Some(vec![HighlightSpan {
                range: 0..2,
                class: Some("keyword".into()),
                color: Some(Rgba::rgb(255, 0, 0)),
                bold: true,
                italic: false,
            }])
        }
    }

    #[test]
    fn math_follows_setting_and_code_highlights_when_themed() {
        let s = snap("$x$\n\n```rs\nfn <a>\n```\n");
        let o = HtmlPlainOptions::default();
        let svg = build_html(
            &s,
            HtmlFlavor::Plain {
                options: &o,
                math: PlainMath::Svg,
            },
            &Fake,
            ContentOptions::default(),
        );
        assert!(
            svg.html
                .contains("<span class=\"math-inline\"><svg data-tex=\"x\"></svg></span>")
        );
        assert!(
            svg.html
                .contains("<code class=\"language-rs\">fn &lt;a&gt;</code>")
        );
        let tex = build_html(
            &s,
            HtmlFlavor::Plain {
                options: &o,
                math: PlainMath::Latex,
            },
            &Fake,
            ContentOptions::default(),
        );
        assert!(tex.html.contains("<span class=\"math-inline\">$x$</span>"));
        let themed = build_html(
            &s,
            HtmlFlavor::Themed {
                options: &HtmlOptions::default(),
                theme_css: "",
            },
            &Fake,
            ContentOptions::default(),
        );
        assert!(themed.html.contains(
            "<span class=\"tok-keyword\" style=\"color:#ff0000;font-weight:bold;\">fn</span> &lt;a&gt;"
        ));
    }

    #[test]
    fn deterministic() {
        let a = plain("# x\n\ny[^1]\n\n[^1]: z", &HtmlPlainOptions::default());
        let b = plain("# x\n\ny[^1]\n\n[^1]: z", &HtmlPlainOptions::default());
        assert_eq!(a, b);
    }
}
