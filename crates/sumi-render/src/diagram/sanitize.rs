//! SVG sanitization (`docs/design/rendering.md#security-export`).
//!
//! Diagram output is data: it may not run scripts, carry event handlers or
//! reach files or the network. Every rendered SVG passes through
//! [`sanitize_svg`], which works on the markup itself (independent of the
//! renderer that produced it):
//!
//! - removes comments, processing instructions and `DOCTYPE` (no entity
//!   definitions);
//! - removes active or embedding elements with their content (`script`,
//!   `foreignObject`, `iframe`, `object`, `embed`, `audio`, `video`,
//!   `canvas`, `handler`, `listener` and the SMIL animation elements, which
//!   can rewrite links);
//! - removes `on*` event attributes, `xml:base`, `src`-like attributes and
//!   any link that is not a same-document fragment, except `http(s)` /
//!   `mailto` links on `<a>` and raster `data:image/*` URIs on `<image>`;
//! - neutralises CSS `@import`, external `url(...)` and `expression(...)` in
//!   `<style>` and `style` attributes.

/// Elements removed together with their content.
const FORBIDDEN: &[&str] = &[
    "script",
    "foreignobject",
    "iframe",
    "object",
    "embed",
    "audio",
    "video",
    "canvas",
    "handler",
    "listener",
    "animate",
    "animatemotion",
    "animatetransform",
    "animatecolor",
    "set",
    "discard",
];

/// Attributes removed regardless of value.
const FORBIDDEN_ATTRS: &[&str] = &[
    "xml:base",
    "src",
    "action",
    "formaction",
    "data",
    "srcdoc",
    "background",
];

/// Removes active content and external references from an SVG document.
///
/// The input is expected to be well-formed XML; malformed trailing markup
/// is dropped rather than copied through.
#[must_use]
pub fn sanitize_svg(svg: &str) -> String {
    let mut out = String::with_capacity(svg.len());
    let mut rest = svg;
    // Depth inside a forbidden element (0 = not skipping).
    let mut skip = 0usize;
    let mut in_style = false;
    while !rest.is_empty() {
        let Some(lt) = rest.find('<') else {
            emit_text(&mut out, rest, skip, in_style);
            break;
        };
        emit_text(&mut out, &rest[..lt], skip, in_style);
        rest = &rest[lt..];
        if let Some(body) = rest.strip_prefix("<!--") {
            rest = body.find("-->").map_or("", |i| &body[i + 3..]);
        } else if let Some(body) = rest.strip_prefix("<![CDATA[") {
            let end = body.find("]]>").unwrap_or(body.len());
            if skip == 0 {
                let content = &body[..end];
                let content = if in_style {
                    sanitize_css(content)
                } else {
                    content.to_owned()
                };
                out.push_str("<![CDATA[");
                out.push_str(&content.replace("]]>", "]]&gt;"));
                out.push_str("]]>");
            }
            rest = body.get(end + 3..).unwrap_or("");
        } else if rest.starts_with("<?") {
            rest = rest.find("?>").map_or("", |i| &rest[i + 2..]);
        } else if rest.starts_with("<!") {
            rest = rest.find('>').map_or("", |i| &rest[i + 1..]);
        } else if let Some(body) = rest.strip_prefix("</") {
            let Some(gt) = body.find('>') else { break };
            let name = body[..gt].trim();
            rest = &body[gt + 1..];
            if skip > 0 {
                skip -= 1;
                continue;
            }
            if local_name(name) == "style" {
                in_style = false;
            }
            out.push_str("</");
            out.push_str(name);
            out.push('>');
        } else {
            let Some((tag, len)) = parse_tag(rest) else {
                break;
            };
            rest = &rest[len..];
            let lname = local_name(&tag.name);
            if skip > 0 {
                if !tag.self_closing {
                    skip += 1;
                }
                continue;
            }
            if FORBIDDEN.contains(&lname.as_str()) {
                if !tag.self_closing {
                    skip = 1;
                }
                continue;
            }
            write_tag(&mut out, &tag, &lname);
            if lname == "style" && !tag.self_closing {
                in_style = true;
            }
        }
    }
    out
}

fn emit_text(out: &mut String, text: &str, skip: usize, in_style: bool) {
    if skip > 0 || text.is_empty() {
        return;
    }
    if in_style {
        out.push_str(&sanitize_css(text));
    } else {
        out.push_str(text);
    }
}

fn local_name(name: &str) -> String {
    name.rsplit(':').next().unwrap_or(name).to_ascii_lowercase()
}

#[derive(Debug)]
struct Tag {
    name: String,
    attrs: Vec<(String, String)>,
    self_closing: bool,
}

/// Parses `<name attr="v" ...>` at the start of `s`; returns the tag and its
/// byte length.
fn parse_tag(s: &str) -> Option<(Tag, usize)> {
    let bytes = s.as_bytes();
    let mut i = 1;
    let name_end = s[i..]
        .find(|c: char| c.is_whitespace() || c == '>' || c == '/')
        .map(|n| i + n)?;
    let name = s[i..name_end].to_owned();
    if name.is_empty() {
        return None;
    }
    i = name_end;
    let mut attrs = Vec::new();
    loop {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        match bytes.get(i)? {
            b'>' => {
                return Some((
                    Tag {
                        name,
                        attrs,
                        self_closing: false,
                    },
                    i + 1,
                ));
            }
            b'/' => {
                i += 1;
                while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                    i += 1;
                }
                if bytes.get(i) == Some(&b'>') {
                    return Some((
                        Tag {
                            name,
                            attrs,
                            self_closing: true,
                        },
                        i + 1,
                    ));
                }
            }
            _ => {
                let start = i;
                while i < bytes.len()
                    && !bytes[i].is_ascii_whitespace()
                    && !matches!(bytes[i], b'=' | b'>' | b'/')
                {
                    i += 1;
                }
                let attr = s[start..i].to_owned();
                while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                    i += 1;
                }
                let mut value = String::new();
                if bytes.get(i) == Some(&b'=') {
                    i += 1;
                    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                        i += 1;
                    }
                    match bytes.get(i)? {
                        q @ (b'"' | b'\'') => {
                            let end = s[i + 1..].find(*q as char)? + i + 1;
                            value = s[i + 1..end].to_owned();
                            i = end + 1;
                        }
                        _ => {
                            let start = i;
                            while i < bytes.len()
                                && !bytes[i].is_ascii_whitespace()
                                && bytes[i] != b'>'
                            {
                                i += 1;
                            }
                            value = s[start..i].to_owned();
                        }
                    }
                }
                if attr.is_empty() {
                    i += 1;
                } else {
                    attrs.push((attr, value));
                }
            }
        }
    }
}

fn write_tag(out: &mut String, tag: &Tag, lname: &str) {
    out.push('<');
    out.push_str(&tag.name);
    for (name, value) in &tag.attrs {
        let lower = name.to_ascii_lowercase();
        let local = local_name(name);
        if local.starts_with("on") || FORBIDDEN_ATTRS.contains(&lower.as_str()) {
            continue;
        }
        let value = if local == "href" {
            if !link_allowed(lname, value) {
                continue;
            }
            value.clone()
        } else if lower == "style" || value.to_ascii_lowercase().contains("url(") {
            sanitize_css(value)
        } else {
            value.clone()
        };
        out.push(' ');
        out.push_str(name);
        out.push_str("=\"");
        out.push_str(&value.replace('"', "&quot;").replace('<', "&lt;"));
        out.push('"');
    }
    out.push_str(if tag.self_closing { "/>" } else { ">" });
}

/// Decodes the few character references that could hide a scheme.
fn decoded_lower(value: &str) -> String {
    let mut v = value.to_ascii_lowercase();
    for (from, to) in [
        ("&colon;", ":"),
        ("&#58;", ":"),
        ("&#x3a;", ":"),
        ("&tab;", ""),
        ("&newline;", ""),
        ("&#9;", ""),
        ("&#10;", ""),
        ("&#13;", ""),
    ] {
        v = v.replace(from, to);
    }
    v.chars()
        .filter(|c| !c.is_whitespace() && !c.is_control())
        .collect()
}

fn link_allowed(element: &str, value: &str) -> bool {
    let v = decoded_lower(value);
    if v.starts_with('#') {
        return true;
    }
    match element {
        "a" => v.starts_with("https://") || v.starts_with("http://") || v.starts_with("mailto:"),
        "image" => is_raster_data_uri(&v),
        _ => false,
    }
}

fn is_raster_data_uri(v: &str) -> bool {
    ["png", "jpeg", "jpg", "gif", "webp", "bmp"]
        .iter()
        .any(|t| v.starts_with(&format!("data:image/{t};base64,")))
}

/// Neutralises `@import`, `expression(...)` and non-fragment `url(...)`.
pub(crate) fn sanitize_css(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    while !rest.is_empty() {
        let lower = rest.to_ascii_lowercase();
        let next = ["@import", "url(", "expression(", "javascript:"]
            .iter()
            .filter_map(|p| lower.find(p).map(|i| (i, *p)))
            .min_by_key(|(i, _)| *i);
        let Some((i, pat)) = next else {
            out.push_str(rest);
            break;
        };
        out.push_str(&rest[..i]);
        let after = &rest[i..];
        match pat {
            "@import" => {
                let end = after.find(';').map_or(after.len(), |e| e + 1);
                rest = &after[end..];
            }
            "url(" => {
                let body = &after[4..];
                let (inner, close) = match body.find(')') {
                    Some(e) => (&body[..e], 4 + e + 1),
                    None => (body, after.len()),
                };
                let inner = inner.trim().trim_matches(['"', '\'']);
                let d = decoded_lower(inner);
                if d.starts_with('#') || is_raster_data_uri(&d) {
                    out.push_str(&after[..close]);
                } else {
                    out.push_str("none");
                }
                rest = &after[close..];
            }
            _ => {
                // `expression(` / `javascript:`: drop the keyword itself.
                out.push_str("blocked");
                rest = &after[pat.len()..];
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removes_active_content() {
        let svg = r##"<?xml version="1.0"?><!DOCTYPE svg [<!ENTITY x "y">]><svg xmlns="http://www.w3.org/2000/svg" onload="alert(1)" xml:base="/tmp/">
<!-- c --><script>alert(1)</script><script/>
<foreignObject><div><p>html</p></div></foreignObject>
<a href="javascript&colon;alert(1)" onclick="x()"><text>bad</text></a>
<a href="https://example.com"><text>ok</text></a>
<a href="file:///etc/passwd"><text>file</text></a>
<use href="#shape" xlink:href="#shape"/>
<image href="data:image/png;base64,AAAA"/>
<image href="data:image/svg+xml;base64,AAAA"/>
<image xlink:href="../secret.png"/>
<set attributeName="href" to="javascript:alert(1)"/>
<rect style="fill:url(https://x/y.png);stroke:url(#g)" fill="url(file:///z)"/>
<style>@import url(https://x/a.css);.a{background:url('http://x')}</style>
</svg>"##;
        let out = sanitize_svg(svg);
        let lower = out.to_ascii_lowercase();
        for bad in [
            "<script",
            "onload",
            "onclick",
            "javascript",
            "foreignobject",
            "<p>",
            "file:",
            "svg+xml",
            "secret.png",
            "<set",
            "@import",
            "https://x",
            "xml:base",
            "<!doctype",
            "<!--",
            "<?xml",
        ] {
            assert!(!lower.contains(bad), "{bad} in {out}");
        }
        for good in [
            r#"href="https://example.com""#,
            r##"href="#shape""##,
            r##"xlink:href="#shape""##,
            "data:image/png;base64,AAAA",
            "url(#g)",
            ">ok<",
            ">bad<",
        ] {
            assert!(out.contains(good), "{good} missing in {out}");
        }
    }

    #[test]
    fn keeps_ordinary_markup_byte_for_byte() {
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><g class="a"><rect x="1" y="2"/><text>a &amp; b</text></g></svg>"#;
        assert_eq!(sanitize_svg(svg), svg);
    }

    #[test]
    fn nested_forbidden_content_is_fully_skipped() {
        let svg = "<svg><foreignObject><div><span>x</span><br/></div></foreignObject><g/></svg>";
        assert_eq!(sanitize_svg(svg), "<svg><g/></svg>");
    }
}
