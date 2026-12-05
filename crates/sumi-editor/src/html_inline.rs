//! Inline HTML in Live Preview text leaves
//! (`docs/design/rendering.md#safe-preview-model`): simple tags such as
//! `<b>`, `<kbd>`, `<span style="color:red">`, `<br>`, `<img>` and `<a>` are
//! drawn directly in the body line. Every tag goes through the safe-subset
//! sanitizer of `sumi-render`; forbidden tags stay visible as their markup.
//! Pure functions, tested headlessly.

use crate::projection::{InlineObject, Style};
use sumi_render::html::{HtmlElement, HtmlNode, Tag, parse_fragment};

/// What one inline HTML tag token does to the text after it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HtmlTag {
    /// An allowed phrasing element opens: its formatting applies until the
    /// matching close tag.
    Open {
        /// Lowercase tag name.
        name: String,
        /// Formatting it applies.
        format: Format,
    },
    /// A close tag.
    Close {
        /// Lowercase tag name.
        name: String,
    },
    /// `<br>`.
    Break,
    /// `<img>`.
    Image(InlineObject),
    /// Anything else (forbidden or block-level tags, embeds, comments): the
    /// markup stays visible.
    Other,
}

/// Formatting applied by an inline element.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)]
pub struct Format {
    bold: bool,
    italic: bool,
    strike: bool,
    underline: bool,
    code: bool,
    highlight: bool,
    sup: bool,
    sub: bool,
    color: Option<u32>,
    link: Option<String>,
}

impl Format {
    /// The style and link inside the element, given those outside it.
    #[must_use]
    pub fn apply(&self, outer: Style, link: Option<&str>) -> (Style, Option<String>) {
        let s = Style {
            bold: outer.bold || self.bold,
            italic: outer.italic || self.italic,
            strike: outer.strike || self.strike,
            underline: outer.underline || self.underline,
            code: outer.code || self.code,
            highlight: outer.highlight || self.highlight,
            sup: outer.sup || self.sup,
            sub: outer.sub || self.sub,
            color: self.color.or(outer.color),
            ..outer
        };
        (s, self.link.clone().or_else(|| link.map(str::to_owned)))
    }
}

/// Classifies the raw text of one inline HTML token.
#[must_use]
pub fn classify_tag(raw: &str) -> HtmlTag {
    let t = raw.trim();
    if let Some(rest) = t.strip_prefix("</") {
        let name = rest.trim_end_matches('>').trim().to_ascii_lowercase();
        return match Tag::from_name(&name) {
            Some(tag) if tag.is_inline() => HtmlTag::Close { name },
            _ => HtmlTag::Other,
        };
    }
    if !t.starts_with('<') || t.starts_with("<!") || t.starts_with("<?") {
        return HtmlTag::Other;
    }
    let fragment = parse_fragment(t);
    let Some(HtmlNode::Element(e)) = fragment.nodes.first() else {
        return HtmlTag::Other;
    };
    if !e.tag.is_inline() {
        return HtmlTag::Other;
    }
    match e.tag {
        Tag::Br => HtmlTag::Break,
        Tag::Img => HtmlTag::Image(image_object(e)),
        tag => HtmlTag::Open {
            name: tag.name().to_owned(),
            format: format_of(e),
        },
    }
}

/// The inline object of an `<img>` element.
#[must_use]
pub fn image_object(e: &HtmlElement) -> InlineObject {
    InlineObject::Image {
        src: e.attr("src").unwrap_or_default().to_owned(),
        alt: e.attr("alt").unwrap_or_default().to_owned(),
        title: e.attr("title").map(str::to_owned),
        width: e.attr("width").and_then(css_px),
        height: e.attr("height").and_then(css_px),
    }
}

/// A non-negative pixel length (`120`, `120px`).
#[must_use]
pub fn css_px(v: &str) -> Option<u32> {
    let v = v.trim();
    let n = v.strip_suffix("px").unwrap_or(v).trim();
    let f: f32 = n.parse().ok()?;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    (f.is_finite() && f >= 0.0).then(|| f.round() as u32)
}

fn format_of(e: &HtmlElement) -> Format {
    let mut f = Format::default();
    match e.tag {
        Tag::B | Tag::Strong => f.bold = true,
        Tag::I | Tag::Em => f.italic = true,
        Tag::S | Tag::Del => f.strike = true,
        Tag::U => f.underline = true,
        Tag::Code | Tag::Kbd | Tag::Samp => f.code = true,
        Tag::Mark => f.highlight = true,
        Tag::Sup => f.sup = true,
        Tag::Sub => f.sub = true,
        Tag::A => f.link = e.attr("href").map(str::to_owned),
        _ => {}
    }
    f.color = e.style("color").and_then(parse_color);
    if let Some(w) = e.style("font-weight") {
        f.bold |= matches!(w, "bold" | "bolder") || w.parse::<u16>().is_ok_and(|n| n >= 600);
    }
    if let Some(s) = e.style("font-style") {
        f.italic |= matches!(s, "italic" | "oblique");
    }
    if let Some(d) = e.style("text-decoration") {
        f.underline |= d.contains("underline");
        f.strike |= d.contains("line-through");
    }
    f
}

/// Parses a CSS color (`#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`, `rgb()`,
/// `rgba()` or a common named color) into `0xRRGGBBAA`.
#[must_use]
pub fn parse_color(value: &str) -> Option<u32> {
    let v = value.trim().to_ascii_lowercase();
    if let Some(hex) = v.strip_prefix('#') {
        let digits: Vec<u32> = hex.chars().map(|c| c.to_digit(16)).collect::<Option<_>>()?;
        let wide = |d: &[u32]| d.iter().fold(0, |acc, x| acc * 16 + x);
        return match digits.len() {
            3 | 4 => {
                let mut out = 0;
                for (i, d) in digits.iter().enumerate() {
                    out |= (d * 17) << (24 - 8 * i);
                }
                Some(if digits.len() == 3 { out | 0xff } else { out })
            }
            6 => Some((wide(&digits) << 8) | 0xff),
            8 => Some(wide(&digits)),
            _ => None,
        };
    }
    if let Some(args) = v
        .strip_prefix("rgba(")
        .or_else(|| v.strip_prefix("rgb("))
        .and_then(|r| r.strip_suffix(')'))
    {
        let parts: Vec<&str> = args
            .split([',', ' ', '/'])
            .filter(|p| !p.is_empty())
            .collect();
        if !(3..=4).contains(&parts.len()) {
            return None;
        }
        let mut out = 0u32;
        for (i, p) in parts.iter().take(3).enumerate() {
            let c = match p.strip_suffix('%') {
                Some(pct) => pct.parse::<f32>().ok()? * 2.55,
                None => p.parse::<f32>().ok()?,
            };
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let c = c.round().clamp(0.0, 255.0) as u32;
            out |= c << (24 - 8 * i);
        }
        let a = match parts.get(3) {
            Some(p) => match p.strip_suffix('%') {
                Some(pct) => pct.parse::<f32>().ok()? / 100.0,
                None => p.parse::<f32>().ok()?,
            },
            None => 1.0,
        };
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let a = (a.clamp(0.0, 1.0) * 255.0).round() as u32;
        return Some(out | a);
    }
    let rgb = match v.as_str() {
        "black" => 0x00_0000,
        "white" => 0xff_ffff,
        "red" => 0xff_0000,
        "green" => 0x00_8000,
        "lime" => 0x00_ff00,
        "blue" => 0x00_00ff,
        "yellow" => 0xff_ff00,
        "orange" => 0xff_a500,
        "purple" => 0x80_0080,
        "fuchsia" | "magenta" => 0xff_00ff,
        "aqua" | "cyan" => 0x00_ffff,
        "teal" => 0x00_8080,
        "navy" => 0x00_0080,
        "maroon" => 0x80_0000,
        "olive" => 0x80_8000,
        "gray" | "grey" => 0x80_8080,
        "silver" => 0xc0_c0c0,
        "brown" => 0xa5_2a2a,
        "pink" => 0xff_c0cb,
        "gold" => 0xff_d700,
        "darkred" => 0x8b_0000,
        "darkgreen" => 0x00_6400,
        "darkblue" => 0x00_008b,
        "orangered" => 0xff_4500,
        "crimson" => 0xdc_143c,
        _ => return None,
    };
    Some((rgb << 8) | 0xff)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    #[test]
    fn colors() {
        assert_eq!(parse_color("#f00"), Some(0xff00_00ff));
        assert_eq!(parse_color("#00ff0080"), Some(0x00ff_0080));
        assert_eq!(parse_color("rgb(0, 0, 255)"), Some(0x0000_ffff));
        assert_eq!(parse_color("rgba(255,0,0,0.5)"), Some(0xff00_0080));
        assert_eq!(parse_color("Red"), Some(0xff00_00ff));
        assert_eq!(parse_color("url(x)"), None);
        assert_eq!(parse_color("#12"), None);
    }

    #[test]
    fn tags() {
        assert!(matches!(classify_tag("<kbd>"), HtmlTag::Open { name, .. } if name == "kbd"));
        assert_eq!(
            classify_tag("</kbd>"),
            HtmlTag::Close { name: "kbd".into() }
        );
        assert_eq!(classify_tag("<br/>"), HtmlTag::Break);
        assert_eq!(classify_tag("<script>"), HtmlTag::Other);
        assert_eq!(classify_tag("<div>"), HtmlTag::Other);
        assert!(matches!(
            classify_tag(r#"<img src="a.png" alt="A" width="20" onerror="x()">"#),
            HtmlTag::Image(InlineObject::Image { src, width: Some(20), .. }) if src == "a.png"
        ));
        let HtmlTag::Open { format, .. } = classify_tag(r#"<a href="https://e.com">"#) else {
            panic!("open")
        };
        let (_, link) = format.apply(Style::default(), None);
        assert_eq!(link.as_deref(), Some("https://e.com"));
    }

    #[test]
    fn px_lengths() {
        assert_eq!(css_px("120"), Some(120));
        assert_eq!(css_px("80px"), Some(80));
        assert_eq!(css_px("50%"), None);
    }
}
