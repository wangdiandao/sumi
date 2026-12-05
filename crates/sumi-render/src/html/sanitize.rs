//! Converts the parsed DOM into the sanitized [`HtmlFragment`].

use super::sink::{self, Data, Dom, Id};
use super::{
    Blocked, Embed, EmbedKind, HtmlDiagnostic, HtmlDiagnosticKind as Kind, HtmlElement,
    HtmlFragment, HtmlNode, MediaSource, StyleDeclaration, Tag,
};
use crate::url::{self, ReferenceKind};
use html5ever::ns;

/// Deeper nesting is flattened to its text so that hostile input cannot
/// exhaust the stack.
const MAX_DEPTH: usize = 256;

const GLOBAL_ATTRS: &[&str] = &["class", "id", "title", "lang", "dir", "role", "style"];
const MEDIA_ATTRS: &[&str] = &["src", "alt", "width", "height", "controls", "poster"];
const MEDIA_TAGS: &[&str] = &["img", "audio", "video", "source", "track", "iframe"];

/// Parses an HTML block or inline HTML run into the sanitized tree.
///
/// Parsing follows the HTML5 fragment algorithm (as for `innerHTML` of a
/// `<div>`), so unclosed and misnested markup is repaired the way a browser
/// would; the source text itself is never modified.
#[must_use]
pub fn parse_fragment(html: &str) -> HtmlFragment {
    let dom = sink::parse(html);
    let mut cx = Sanitizer {
        dom: &dom,
        diagnostics: Vec::new(),
    };
    let nodes = cx.children(&dom.roots, 0);
    HtmlFragment {
        nodes,
        diagnostics: cx.diagnostics,
    }
}

struct Sanitizer<'a> {
    dom: &'a Dom,
    diagnostics: Vec<HtmlDiagnostic>,
}

impl Sanitizer<'_> {
    fn report(&mut self, kind: Kind, tag: &str, attribute: Option<&str>) {
        self.diagnostics.push(HtmlDiagnostic {
            kind,
            tag: tag.to_owned(),
            attribute: attribute.map(str::to_owned),
        });
    }

    fn children(&mut self, ids: &[Id], depth: usize) -> Vec<HtmlNode> {
        let mut out = Vec::new();
        for id in ids {
            if let Some(node) = self.node(*id, depth) {
                // Keep adjacent text merged after blocked/ignored siblings.
                if let (HtmlNode::Text(t), Some(HtmlNode::Text(prev))) = (&node, out.last_mut()) {
                    prev.push_str(t);
                } else {
                    out.push(node);
                }
            }
        }
        out
    }

    fn node(&mut self, id: Id, depth: usize) -> Option<HtmlNode> {
        let node = self.dom.node(id);
        match &node.data {
            Data::Text(t) => Some(HtmlNode::Text(t.clone())),
            Data::Document | Data::Ignored => None,
            Data::Element { .. } if depth >= MAX_DEPTH => {
                Some(HtmlNode::Text(text_content(self.dom, id)))
            }
            Data::Element { .. } => {
                let name = node.name.local.to_ascii_lowercase().to_string();
                if node.name.ns != ns!(html) {
                    return Some(self.blocked(id, &name));
                }
                match name.as_str() {
                    "iframe" => Some(HtmlNode::Embed(self.embed(id, EmbedKind::Iframe))),
                    "video" => Some(HtmlNode::Embed(self.embed(id, EmbedKind::Video))),
                    "audio" => Some(HtmlNode::Embed(self.embed(id, EmbedKind::Audio))),
                    _ => match Tag::from_name(&name) {
                        Some(tag) => Some(HtmlNode::Element(self.element(id, tag, depth))),
                        None => Some(self.blocked(id, &name)),
                    },
                }
            }
        }
    }

    fn blocked(&mut self, id: Id, name: &str) -> HtmlNode {
        self.report(Kind::ForbiddenTag, name, None);
        let mut markup = String::new();
        serialize(self.dom, id, &mut markup);
        HtmlNode::Blocked(Blocked {
            tag: name.to_owned(),
            markup,
        })
    }

    /// Filters the attributes of element `id`; returns allowed attributes
    /// and style declarations.
    fn attributes(&mut self, id: Id, tag: &str) -> (Vec<(String, String)>, Vec<StyleDeclaration>) {
        let Data::Element { attrs, .. } = &self.dom.node(id).data else {
            return (Vec::new(), Vec::new());
        };
        let mut kept = Vec::new();
        let mut style = Vec::new();
        for attr in attrs {
            let name = attr.name.local.to_ascii_lowercase().to_string();
            let value = attr.value.to_string();
            if name.starts_with("on") {
                self.report(Kind::EventHandler, tag, Some(&name));
                continue;
            }
            if !attribute_allowed(tag, &name) {
                self.report(Kind::UnsupportedAttribute, tag, Some(&name));
                continue;
            }
            match name.as_str() {
                "style" => style = self.style(tag, &value),
                "href" | "src" | "poster" => match sanitize_url(tag, &name, &value) {
                    Some(v) => kept.push((name, v)),
                    None => self.report(Kind::UnsafeUrl, tag, Some(&name)),
                },
                "colspan" | "rowspan" => {
                    if value
                        .trim()
                        .parse::<u16>()
                        .is_ok_and(|n| (1..=1000).contains(&n))
                    {
                        kept.push((name, value.trim().to_owned()));
                    } else {
                        self.report(Kind::UnsupportedAttribute, tag, Some(&name));
                    }
                }
                _ => kept.push((name, value)),
            }
        }
        (kept, style)
    }

    fn style(&mut self, tag: &str, css: &str) -> Vec<StyleDeclaration> {
        let mut out = Vec::new();
        for decl in css.split(';') {
            let Some((property, value)) = decl.split_once(':') else {
                continue;
            };
            let property = property.trim().to_ascii_lowercase();
            let value = value.trim();
            if property.is_empty() || value.is_empty() {
                continue;
            }
            if style_unsafe(&property, value) {
                self.report(Kind::UnsafeStyle, tag, Some(&property));
                continue;
            }
            out.push(StyleDeclaration {
                property,
                value: value.to_owned(),
            });
        }
        out
    }

    fn element(&mut self, id: Id, tag: Tag, depth: usize) -> HtmlElement {
        let (attrs, style) = self.attributes(id, tag.name());
        let children = self.children(&self.dom.node(id).children.clone(), depth + 1);
        HtmlElement {
            tag,
            attrs,
            style,
            children,
        }
    }

    fn embed(&mut self, id: Id, kind: EmbedKind) -> Embed {
        let tag = match kind {
            EmbedKind::Iframe => "iframe",
            EmbedKind::Video => "video",
            EmbedKind::Audio => "audio",
        };
        let (attrs, _style) = self.attributes(id, tag);
        let get = |n: &str| attrs.iter().find(|(k, _)| k == n).map(|(_, v)| v.clone());
        let mut sources = Vec::new();
        let mut tracks = Vec::new();
        if kind != EmbedKind::Iframe {
            for child in self.dom.node(id).children.clone() {
                let node = self.dom.node(child);
                if !matches!(node.data, Data::Element { .. }) || node.name.ns != ns!(html) {
                    continue;
                }
                let child_tag = node.name.local.to_ascii_lowercase().to_string();
                if child_tag != "source" && child_tag != "track" {
                    // Fallback content is never shown by a placeholder.
                    continue;
                }
                let (child_attrs, _) = self.attributes(child, &child_tag);
                if let Some((_, src)) = child_attrs.into_iter().find(|(k, _)| k == "src") {
                    if child_tag == "source" {
                        sources.push(MediaSource { src });
                    } else {
                        tracks.push(src);
                    }
                }
            }
        }
        let src = get("src").or_else(|| sources.first().map(|s| s.src.clone()));
        Embed {
            kind,
            origin: src.as_deref().map(url::display_origin),
            src,
            title: get("title"),
            poster: if kind == EmbedKind::Video {
                get("poster")
            } else {
                None
            },
            width: get("width").and_then(|v| parse_pixels(&v)),
            height: get("height").and_then(|v| parse_pixels(&v)),
            sources,
            tracks,
        }
    }
}

fn attribute_allowed(tag: &str, name: &str) -> bool {
    GLOBAL_ATTRS.contains(&name)
        || name.starts_with("aria-")
        || (MEDIA_TAGS.contains(&tag) && MEDIA_ATTRS.contains(&name))
        || (tag == "a" && name == "href")
        || (matches!(tag, "td" | "th") && matches!(name, "colspan" | "rowspan"))
}

/// Returns the cleaned URL if its scheme is allowed for `attr` on `tag`.
fn sanitize_url(tag: &str, attr: &str, raw: &str) -> Option<String> {
    let cleaned = url::strip_url_noise(raw);
    let protocol_relative = cleaned.starts_with("//");
    let kind = if protocol_relative {
        ReferenceKind::Web
    } else {
        url::classify(&cleaned)
    };
    let ok = match (tag, attr) {
        // Links: `docs/design/rendering.md#creating-following-links`.
        (_, "href") => matches!(
            kind,
            ReferenceKind::Anchor
                | ReferenceKind::Web
                | ReferenceKind::Mail
                | ReferenceKind::FileUrl
                | ReferenceKind::AbsolutePath
                | ReferenceKind::RelativePath
        ),
        // Embedded pages are only ever web pages.
        ("iframe", _) => kind == ReferenceKind::Web,
        ("img", "src") | (_, "poster") => {
            kind.is_local()
                || kind == ReferenceKind::Web
                || (kind == ReferenceKind::Data
                    && cleaned
                        .get(..11)
                        .is_some_and(|p| p.eq_ignore_ascii_case("data:image/")))
        }
        _ => kind.is_local() || kind == ReferenceKind::Web,
    };
    ok.then_some(cleaned)
}

/// Declarations that could fetch resources, run code or bind behaviour.
fn style_unsafe(property: &str, value: &str) -> bool {
    let v: String = value
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .to_ascii_lowercase();
    // CSS escapes and comments can hide any of the patterns below.
    v.contains('\\')
        || v.contains("/*")
        || v.contains("url(")
        || v.contains("image-set(")
        || v.contains("expression(")
        || v.contains("javascript:")
        || v.contains("@import")
        || !property
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-')
        || matches!(property, "behavior" | "-moz-binding")
}

/// Parses `640`, `640px` or `640.5` as whole CSS pixels.
fn parse_pixels(v: &str) -> Option<u32> {
    let v = v.trim();
    let v = v.strip_suffix("px").unwrap_or(v).trim();
    let n: f64 = v.parse().ok()?;
    (n.is_finite() && n >= 0.0 && n <= f64::from(u32::MAX)).then(|| {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let px = n.round() as u32;
        px
    })
}

fn text_content(dom: &Dom, id: Id) -> String {
    let mut out = String::new();
    let mut stack = vec![id];
    while let Some(n) = stack.pop() {
        let node = dom.node(n);
        if let Data::Text(t) = &node.data {
            out.push_str(t);
        }
        stack.extend(node.children.iter().rev());
    }
    out
}

const VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];
const RAW_TEXT: &[&str] = &[
    "script",
    "style",
    "xmp",
    "iframe",
    "noembed",
    "noframes",
    "plaintext",
    "noscript",
];

/// Re-serializes element `id` as HTML text (iteratively, so depth is not a
/// concern).
fn serialize(dom: &Dom, id: Id, out: &mut String) {
    enum Step {
        Open(Id, bool),
        Close(String),
    }
    let mut stack = vec![Step::Open(id, false)];
    while let Some(step) = stack.pop() {
        match step {
            Step::Close(name) => {
                out.push_str("</");
                out.push_str(&name);
                out.push('>');
            }
            Step::Open(n, raw_parent) => {
                let node = dom.node(n);
                match &node.data {
                    Data::Text(t) if raw_parent => out.push_str(t),
                    Data::Text(t) => escape(t, false, out),
                    Data::Document | Data::Ignored => {}
                    Data::Element { attrs, .. } => {
                        let name = node.name.local.to_string();
                        out.push('<');
                        out.push_str(&name);
                        for a in attrs {
                            out.push(' ');
                            out.push_str(&a.name.local);
                            out.push_str("=\"");
                            escape(&a.value, true, out);
                            out.push('"');
                        }
                        out.push('>');
                        if VOID.contains(&name.as_str()) {
                            continue;
                        }
                        let raw = RAW_TEXT.contains(&name.as_str());
                        stack.push(Step::Close(name));
                        for c in node.children.iter().rev() {
                            stack.push(Step::Open(*c, raw));
                        }
                    }
                }
            }
        }
    }
}

fn escape(s: &str, attr: bool, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '"' if attr => out.push_str("&quot;"),
            '<' if !attr => out.push_str("&lt;"),
            '>' if !attr => out.push_str("&gt;"),
            '\u{a0}' => out.push_str("&nbsp;"),
            c => out.push(c),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    fn el(node: &HtmlNode) -> &HtmlElement {
        match node {
            HtmlNode::Element(e) => e,
            other => panic!("not an element: {other:?}"),
        }
    }

    #[test]
    fn simple_inline_html_is_kept() {
        let f = parse_fragment(
            r#"<u>a</u><kbd>Ctrl</kbd><span style="color:red">r</span><br><img src="a.png" alt="x"><a href="https://x.org" title="t">l</a><b>b</b><i>i</i>"#,
        );
        assert!(f.diagnostics.is_empty(), "{:?}", f.diagnostics);
        assert!(f.is_inline());
        let tags: Vec<_> = f.nodes.iter().map(|n| el(n).tag).collect();
        assert_eq!(
            tags,
            [
                Tag::U,
                Tag::Kbd,
                Tag::Span,
                Tag::Br,
                Tag::Img,
                Tag::A,
                Tag::B,
                Tag::I
            ]
        );
        assert_eq!(el(&f.nodes[2]).style("color"), Some("red"));
        assert_eq!(el(&f.nodes[4]).attr("src"), Some("a.png"));
        assert_eq!(el(&f.nodes[5]).attr("href"), Some("https://x.org"));
    }

    #[test]
    fn u10_scripts_and_handlers_never_reach_the_tree() {
        let f = parse_fragment(
            r#"<p onclick="evil()">hi<script>alert(1)</script></p><a href=" java&#9;script:alert(1)">x</a><img src="x" onerror="e()"><style>body{}</style>"#,
        );
        let p = el(&f.nodes[0]);
        assert_eq!(p.attrs, []);
        assert_eq!(
            p.children[1],
            HtmlNode::Blocked(Blocked {
                tag: "script".into(),
                markup: "<script>alert(1)</script>".into(),
            })
        );
        assert_eq!(el(&f.nodes[1]).attr("href"), None);
        assert_eq!(el(&f.nodes[2]).attrs, [("src".into(), "x".into())]);
        assert!(matches!(&f.nodes[3], HtmlNode::Blocked(b) if b.tag == "style"));
        let kinds: Vec<_> = f.diagnostics.iter().map(|d| d.kind).collect();
        assert_eq!(
            kinds,
            [
                Kind::EventHandler,
                Kind::ForbiddenTag,
                Kind::UnsafeUrl,
                Kind::EventHandler,
                Kind::ForbiddenTag
            ]
        );
        assert!(kinds.iter().all(|k| k.is_security()));
    }

    #[test]
    fn forbidden_tags_stay_visible_as_markup() {
        let f = parse_fragment(r#"<form action="/x"><input name="a" value="1&quot;"></form>"#);
        assert_eq!(
            f.nodes,
            [HtmlNode::Blocked(Blocked {
                tag: "form".into(),
                markup: r#"<form action="/x"><input name="a" value="1&quot;"></form>"#.into(),
            })]
        );
        let svg = parse_fragment("<svg><a href='javascript:x'>t</a></svg>");
        assert!(matches!(&svg.nodes[0], HtmlNode::Blocked(b) if b.tag == "svg"));
    }

    #[test]
    fn urls_are_filtered_by_scheme() {
        let f = parse_fragment(
            r##"<a href="#h">1</a><a href="mailto:a@b.c">2</a><a href="vbscript:x">3</a><a href="data:text/html,x">4</a><img src="data:image/png;base64,AA"><img src="data:text/html,x"><img src="C:\i\a.png">"##,
        );
        let hrefs: Vec<_> = f.nodes[..4].iter().map(|n| el(n).attr("href")).collect();
        assert_eq!(hrefs, [Some("#h"), Some("mailto:a@b.c"), None, None]);
        assert_eq!(
            el(&f.nodes[4]).attr("src"),
            Some("data:image/png;base64,AA")
        );
        assert_eq!(el(&f.nodes[5]).attr("src"), None);
        assert_eq!(el(&f.nodes[6]).attr("src"), Some("C:\\i\\a.png"));
    }

    #[test]
    fn attributes_follow_the_allowlist() {
        let f = parse_fragment(
            r#"<table><tr><td colspan="2" rowspan="x" aria-label="c" data-x="1" align="center">c</td></tr></table><a href="a.md" target="_blank">l</a>"#,
        );
        let table = el(&f.nodes[0]);
        let tbody = el(&table.children[0]);
        let tr = el(&tbody.children[0]);
        let td = el(&tr.children[0]);
        assert_eq!(
            td.attrs,
            [
                ("colspan".into(), "2".into()),
                ("aria-label".into(), "c".into())
            ]
        );
        assert_eq!(el(&f.nodes[1]).attrs, [("href".into(), "a.md".into())]);
        assert!(
            f.diagnostics
                .iter()
                .all(|d| d.kind == Kind::UnsupportedAttribute)
        );
        assert_eq!(f.diagnostics.len(), 4);
    }

    #[test]
    fn styles_cannot_load_or_run_anything() {
        let f = parse_fragment(
            r#"<div style="color: blue; background: URL(http://x/a.png); width:expression(alert(1)); b\61ckground:red; zoom: 50%">d</div>"#,
        );
        let div = el(&f.nodes[0]);
        assert_eq!(div.style("color"), Some("blue"));
        assert_eq!(div.style("background"), None);
        assert_eq!(div.style("zoom"), Some("50%"));
        assert_eq!(div.style.len(), 2);
        assert_eq!(
            f.diagnostics
                .iter()
                .filter(|d| d.kind == Kind::UnsafeStyle)
                .count(),
            3
        );
    }

    #[test]
    fn iframe_becomes_a_placeholder() {
        let f = parse_fragment(
            r#"<iframe src="//player.example.com/v/1?x" width="560" height="315" title="Clip" allowfullscreen><p>fallback</p></iframe>"#,
        );
        assert_eq!(
            f.nodes,
            [HtmlNode::Embed(Embed {
                kind: EmbedKind::Iframe,
                src: Some("//player.example.com/v/1?x".into()),
                origin: Some("https://player.example.com".into()),
                title: Some("Clip".into()),
                poster: None,
                width: Some(560),
                height: Some(315),
                sources: vec![],
                tracks: vec![],
            })]
        );
        let HtmlNode::Embed(e) = &f.nodes[0] else {
            unreachable!()
        };
        assert_eq!(e.aspect_ratio(), Some((560, 315)));
        let bad = parse_fragment(r#"<iframe src="javascript:alert(1)"></iframe>"#);
        assert!(matches!(&bad.nodes[0], HtmlNode::Embed(e) if e.src.is_none()));
    }

    #[test]
    fn media_collects_sources_and_tracks() {
        let f = parse_fragment(
            r#"<video controls autoplay poster="p.jpg" width="640px" height="360"><source src="media/a.mp4"><source src="javascript:x"><track src="subs.vtt">Your browser…</video><audio src="a.mp3"></audio>"#,
        );
        let HtmlNode::Embed(v) = &f.nodes[0] else {
            panic!("{f:?}")
        };
        assert_eq!(v.kind, EmbedKind::Video);
        assert_eq!(v.src.as_deref(), Some("media/a.mp4"));
        assert_eq!(v.poster.as_deref(), Some("p.jpg"));
        assert_eq!(v.sources.len(), 1);
        assert_eq!(v.tracks, ["subs.vtt"]);
        assert_eq!(v.aspect_ratio(), Some((640, 360)));
        // `autoplay` is not allowed: media never autoplays.
        assert!(
            f.diagnostics
                .iter()
                .any(|d| d.attribute.as_deref() == Some("autoplay"))
        );
        assert!(
            matches!(&f.nodes[1], HtmlNode::Embed(a) if a.kind == EmbedKind::Audio && a.src.as_deref() == Some("a.mp3"))
        );
    }

    #[test]
    fn malformed_markup_is_repaired_not_lost() {
        let f = parse_fragment("<p>a<em>b</p>c<details><summary>s</summary>t");
        assert!(matches!(&f.nodes[0], HtmlNode::Element(p) if p.tag == Tag::P));
        assert!(!f.is_inline());
        let text: String = format!("{f:?}");
        assert!(text.contains("\"c\""), "{text}");
        let deep = "<span>".repeat(MAX_DEPTH + 50) + "x";
        let f = parse_fragment(&deep);
        assert!(format!("{f:?}").contains("\"x\""));
    }

    #[test]
    fn img_zoom_is_read_from_style() {
        let f = parse_fragment(r#"<img src="a.png" style="zoom:67%">"#);
        assert_eq!(el(&f.nodes[0]).zoom_percent(), Some(67.0));
    }
}
