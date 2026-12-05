//! Shared SVG writing helpers for the native ports: number formatting,
//! escaping, text measurement, palettes and the deterministic hand-drawn
//! stroke generator.

use std::fmt::Write as _;

/// Formats a coordinate with at most two decimals and no trailing zeros, so
/// output bytes are stable across platforms.
pub(crate) fn num(v: f64) -> String {
    let v = if v.is_finite() { v } else { 0.0 };
    let rounded = (v * 100.0).round() / 100.0;
    let mut s = format!("{rounded:.2}");
    while s.ends_with('0') {
        s.pop();
    }
    if s.ends_with('.') {
        s.pop();
    }
    if s == "-0" { "0".into() } else { s }
}

/// Escapes text content.
pub(crate) fn escape_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            // XML 1.0 forbids most control characters.
            c if (c as u32) < 0x20 && c != '\t' => {}
            c => out.push(c),
        }
    }
    out
}

/// Whether a character is typically drawn double width (CJK, Hangul, kana,
/// full-width forms, emoji).
fn is_wide(c: char) -> bool {
    matches!(c as u32,
        0x1100..=0x115F
        | 0x2E80..=0x303E
        | 0x3041..=0x33FF
        | 0x3400..=0x4DBF
        | 0x4E00..=0x9FFF
        | 0xA000..=0xA4CF
        | 0xAC00..=0xD7A3
        | 0xF900..=0xFAFF
        | 0xFE30..=0xFE4F
        | 0xFF00..=0xFF60
        | 0xFFE0..=0xFFE6
        | 0x1F300..=0x1F64F
        | 0x1F900..=0x1F9FF
        | 0x20000..=0x3FFFD)
}

/// Conservative width estimate of one line of text in pixels.
///
/// Real glyph metrics are only known to the drawing layer, so boxes are
/// sized generously (0.62 em per narrow character, 1 em per wide one) to
/// avoid clipping text.
pub(crate) fn text_width(line: &str, font_size: f64) -> f64 {
    line.chars()
        .map(|c| if is_wide(c) { 1.0 } else { 0.62 })
        .sum::<f64>()
        * font_size
}

/// Size of a multi-line text block: `(width, height)`.
pub(crate) fn text_block(lines: &[String], font_size: f64) -> (f64, f64) {
    let width = lines
        .iter()
        .map(|l| text_width(l, font_size))
        .fold(0.0, f64::max);
    (width, lines.len().max(1) as f64 * line_height(font_size))
}

pub(crate) fn line_height(font_size: f64) -> f64 {
    font_size * 1.3
}

/// Writes a `<text>` element with one `<tspan>` per line, centred on `(cx, cy)`.
pub(crate) fn write_text(out: &mut String, lines: &[String], cx: f64, cy: f64, font_size: f64) {
    write_text_anchored(out, lines, cx, cy, font_size, "middle");
}

/// Like [`write_text`] with an explicit `text-anchor`.
pub(crate) fn write_text_anchored(
    out: &mut String,
    lines: &[String],
    x: f64,
    cy: f64,
    font_size: f64,
    anchor: &str,
) {
    let lh = line_height(font_size);
    let top = cy - lh * lines.len() as f64 / 2.0;
    let _ = write!(
        out,
        r#"<text x="{}" text-anchor="{anchor}" class="label">"#,
        num(x)
    );
    for (i, line) in lines.iter().enumerate() {
        // Baseline at ~0.75 of the line box keeps glyphs vertically centred.
        let y = top + lh * i as f64 + lh * 0.72;
        let _ = write!(
            out,
            r#"<tspan x="{}" y="{}">{}</tspan>"#,
            num(x),
            num(y),
            escape_text(line)
        );
    }
    out.push_str("</text>");
}

/// Colors of the native ports.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Palette {
    pub(crate) stroke: &'static str,
    pub(crate) fill: &'static str,
    pub(crate) text: &'static str,
    pub(crate) note_fill: &'static str,
}

impl Palette {
    pub(crate) fn new(dark: bool) -> Self {
        if dark {
            Self {
                stroke: "#c9d1d9",
                fill: "#1f2428",
                text: "#e6edf3",
                note_fill: "#3a3523",
            }
        } else {
            Self {
                stroke: "#000000",
                fill: "#ffffff",
                text: "#000000",
                note_fill: "#ffffff",
            }
        }
    }
}

/// Opens an `<svg>` document of the given size.
pub(crate) fn open_svg(
    out: &mut String,
    id: &str,
    (width, height): (f64, f64),
    (font_family, font_size): (&str, f64),
    palette: Palette,
    role_label: &str,
) {
    let _ = write!(
        out,
        r#"<svg xmlns="http://www.w3.org/2000/svg" id="{id}" width="{w}" height="{h}" viewBox="0 0 {w} {h}" role="img" aria-label="{label}" font-family="{font}" font-size="{size}" fill="{text}">"#,
        id = escape_text(id),
        w = num(width),
        h = num(height),
        label = escape_text(role_label),
        font = escape_text(font_family),
        size = num(font_size),
        text = palette.text,
    );
}

/// Reads the logical size of an SVG document from its root `viewBox`
/// (falling back to numeric `width` / `height`).
pub(crate) fn svg_size(svg: &str) -> Option<(f64, f64)> {
    let start = svg.find("<svg")?;
    let end = start + svg[start..].find('>')?;
    let tag = &svg[start..end];
    let attr = |name: &str| -> Option<&str> {
        let mut rest = tag;
        loop {
            let i = rest.find(name)?;
            let before = rest[..i].chars().last();
            let after = &rest[i + name.len()..];
            if before.is_some_and(char::is_whitespace) && after.trim_start().starts_with('=') {
                let after = after.trim_start()[1..].trim_start();
                let quote = after.chars().next()?;
                if quote != '"' && quote != '\'' {
                    return None;
                }
                let body = &after[1..];
                return Some(&body[..body.find(quote)?]);
            }
            rest = after;
        }
    };
    if let Some(view_box) = attr("viewBox") {
        let parts: Vec<f64> = view_box
            .split(|c: char| c.is_whitespace() || c == ',')
            .filter(|s| !s.is_empty())
            .filter_map(|s| s.parse().ok())
            .collect();
        if let [_, _, w, h] = parts[..]
            && w.is_finite()
            && h.is_finite()
            && w >= 0.0
            && h >= 0.0
        {
            return Some((w, h));
        }
    }
    let parse = |s: &str| s.trim().trim_end_matches("px").parse::<f64>().ok();
    Some((parse(attr("width")?)?, parse(attr("height")?)?))
}

/// Deterministic pseudo-random source for the hand-drawn style
/// (SplitMix64 seeded from the diagram source).
#[derive(Debug, Clone)]
pub(crate) struct Rng(u64);

impl Rng {
    pub(crate) fn seeded(seed: &str) -> Self {
        // FNV-1a.
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in seed.bytes() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
        Self(h)
    }

    /// A value in `[-1, 1)`.
    pub(crate) fn next_signed(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^= z >> 31;
        (z >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0
    }
}

/// Stroke style: plain straight lines or a hand-drawn wobble.
#[derive(Debug, Clone)]
pub(crate) enum Pen {
    Plain,
    Hand(Rng),
}

impl Pen {
    /// Path data for a line from `(x1, y1)` to `(x2, y2)`.
    pub(crate) fn line(&mut self, x1: f64, y1: f64, x2: f64, y2: f64) -> String {
        match self {
            Self::Plain => format!("M{} {}L{} {}", num(x1), num(y1), num(x2), num(y2)),
            Self::Hand(rng) => {
                // Port of js-sequence-diagrams' `wobble`: a cubic curve whose
                // control points stray slightly from the straight line.
                let len = ((x2 - x1).powi(2) + (y2 - y1).powi(2)).sqrt();
                let factor = (len / 40.0).clamp(0.3, 1.5);
                let mut c = || rng.next_signed() * factor;
                let (dx, dy) = (x2 - x1, y2 - y1);
                let c1 = (x1 + dx * 0.25 + c(), y1 + dy * 0.25 + c());
                let c2 = (x1 + dx * 0.75 + c(), y1 + dy * 0.75 + c());
                format!(
                    "M{} {}C{} {} {} {} {} {}",
                    num(x1),
                    num(y1),
                    num(c1.0),
                    num(c1.1),
                    num(c2.0),
                    num(c2.1),
                    num(x2),
                    num(y2)
                )
            }
        }
    }

    /// Path data for a polyline.
    pub(crate) fn polyline(&mut self, points: &[(f64, f64)]) -> String {
        let mut d = String::new();
        for (i, w) in points.windows(2).enumerate() {
            let seg = self.line(w[0].0, w[0].1, w[1].0, w[1].1);
            // Drop the repeated move-to of every segment after the first.
            if i == 0 {
                d.push_str(&seg);
            } else if let Some(pos) = seg.find(['L', 'C']) {
                d.push_str(&seg[pos..]);
            }
        }
        d
    }

    /// Path data for a closed polygon.
    pub(crate) fn polygon(&mut self, points: &[(f64, f64)]) -> String {
        let mut closed = points.to_vec();
        if let Some(&first) = points.first() {
            closed.push(first);
        }
        let mut d = self.polyline(&closed);
        d.push('Z');
        d
    }

    /// Path data for an axis-aligned rectangle.
    pub(crate) fn rect(&mut self, x: f64, y: f64, w: f64, h: f64) -> String {
        self.polygon(&[(x, y), (x + w, y), (x + w, y + h), (x, y + h)])
    }
}

/// Splits label text into lines on real newlines and the literal `\n`
/// escape used by both flowchart.js and js-sequence-diagrams.
pub(crate) fn label_lines(text: &str) -> Vec<String> {
    text.replace("\\n", "\n")
        .split('\n')
        .map(|l| l.trim_end_matches('\r').to_owned())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_stable() {
        assert_eq!(num(1.0), "1");
        assert_eq!(num(1.256), "1.26");
        assert_eq!(num(-0.001), "0");
        assert_eq!(num(f64::NAN), "0");
    }

    #[test]
    fn size_from_view_box_or_attributes() {
        assert_eq!(
            svg_size(r#"<svg xmlns="x" viewBox="0 0 120 40.5">"#),
            Some((120.0, 40.5))
        );
        assert_eq!(
            svg_size(r#"<svg width="30px" height='20'>"#),
            Some((30.0, 20.0))
        );
        assert_eq!(svg_size("<g/>"), None);
    }

    #[test]
    fn wide_text_is_wider() {
        assert!(text_width("中文", 10.0) > text_width("ab", 10.0));
    }

    #[test]
    fn rng_is_deterministic() {
        let a: Vec<f64> = {
            let mut r = Rng::seeded("x");
            (0..4).map(|_| r.next_signed()).collect()
        };
        let mut r = Rng::seeded("x");
        let b: Vec<f64> = (0..4).map(|_| r.next_signed()).collect();
        assert_eq!(a, b);
        assert!(a.iter().all(|v| (-1.0..1.0).contains(v)));
    }
}
