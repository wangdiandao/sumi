//! Images: path resolution, insertion planning and the pure parts of image
//! operations (`docs/design/rendering.md#images-attachments-uploads`).

mod insert;
mod resolve;

pub use insert::{
    ImageSource, InsertContext, InsertPlan, InsertRule, InsertStep, InsertTarget, Timestamp,
    pasted_image_name, plan_insert, relative_path,
};
pub use resolve::{
    LinkTarget, ResolveContext, Resolved, Unresolved, resolve_image, resolve_link, resolve_media,
};

/// The fixed "Zoom Image" menu levels, in percent
/// (`docs/design/rendering.md#image-operations`).
pub const ZOOM_LEVELS: [u16; 8] = [25, 33, 50, 67, 80, 100, 150, 200];

/// The "Smart" zoom: shows the image at one image pixel per physical screen
/// pixel, i.e. `100 / device_pixel_ratio` percent, rounded; 100 for an
/// invalid ratio.
#[must_use]
pub fn smart_zoom(device_pixel_ratio: f32) -> u16 {
    if !device_pixel_ratio.is_finite() || device_pixel_ratio <= 0.0 {
        return 100;
    }
    let pct = (100.0 / device_pixel_ratio).round().clamp(1.0, 1000.0);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let pct = pct as u16;
    pct
}

/// Parses a CSS `zoom` value (`67%` or `0.67`) into percent.
#[must_use]
pub fn parse_zoom(value: &str) -> Option<f32> {
    let v = value.trim();
    let pct = match v.strip_suffix('%') {
        Some(p) => p.trim().parse::<f32>().ok()?,
        None => v.parse::<f32>().ok()? * 100.0,
    };
    (pct.is_finite() && pct > 0.0).then_some(pct)
}

/// An image reference independent of its syntax, for "Switch Image Syntax"
/// and "Zoom Image".
#[derive(Debug, Clone, PartialEq)]
pub struct ImageSpec {
    /// Alternative text.
    pub alt: String,
    /// Destination as written (already escaped if it was).
    pub src: String,
    /// Optional title.
    pub title: Option<String>,
    /// Zoom in percent; `None` or 100 means no zoom style.
    pub zoom: Option<f32>,
}

impl ImageSpec {
    /// Markdown form `![alt](src "title")`. A zoom cannot be expressed in
    /// Markdown and is dropped.
    #[must_use]
    pub fn to_markdown(&self) -> String {
        let mut alt = String::new();
        for c in self.alt.chars() {
            if matches!(c, '[' | ']' | '\\') {
                alt.push('\\');
            }
            alt.push(c);
        }
        let src = if self.src.is_empty()
            || self
                .src
                .chars()
                .any(|c| c.is_whitespace() || matches!(c, '(' | ')' | '<' | '>'))
        {
            format!("<{}>", self.src.replace('<', "%3C").replace('>', "%3E"))
        } else {
            self.src.clone()
        };
        match &self.title {
            Some(t) => format!(
                "![{alt}]({src} \"{}\")",
                t.replace('\\', "\\\\").replace('"', "\\\"")
            ),
            None => format!("![{alt}]({src})"),
        }
    }

    /// HTML form `<img src alt title style="zoom:X%">`; zoom 100 writes no style.
    #[must_use]
    pub fn to_html(&self) -> String {
        let mut out = format!(
            "<img src=\"{}\" alt=\"{}\"",
            escape_attr(&self.src),
            escape_attr(&self.alt)
        );
        if let Some(t) = &self.title {
            out.push_str(&format!(" title=\"{}\"", escape_attr(t)));
        }
        if let Some(z) = self.zoom.filter(|z| (*z - 100.0).abs() > f32::EPSILON) {
            out.push_str(&format!(" style=\"zoom:{}%\"", format_pct(z)));
        }
        out.push_str(" />");
        out
    }

    /// Applies a zoom level from the menu: always produces the HTML form;
    /// 100% removes the zoom style.
    #[must_use]
    pub fn zoomed(&self, percent: f32) -> String {
        Self {
            zoom: Some(percent),
            ..self.clone()
        }
        .to_html()
    }
}

fn format_pct(z: f32) -> String {
    if (z - z.round()).abs() < 0.005 {
        format!("{}", z.round())
    } else {
        format!("{z:.2}")
    }
}

fn escape_attr(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::html::{HtmlNode, parse_fragment};

    fn spec() -> ImageSpec {
        ImageSpec {
            alt: "a [x]".into(),
            src: "img/a b.png".into(),
            title: Some("T \"q\"".into()),
            zoom: None,
        }
    }

    #[test]
    fn zoom_menu() {
        assert_eq!(ZOOM_LEVELS, [25, 33, 50, 67, 80, 100, 150, 200]);
        assert_eq!(smart_zoom(2.0), 50);
        assert_eq!(smart_zoom(1.5), 67);
        assert_eq!(smart_zoom(0.0), 100);
        assert_eq!(parse_zoom("67%"), Some(67.0));
        assert_eq!(parse_zoom("0.5"), Some(50.0));
        assert_eq!(parse_zoom("abc"), None);
    }

    #[test]
    fn switch_syntax_and_zoom() {
        assert_eq!(
            spec().to_markdown(),
            r#"![a \[x\]](<img/a b.png> "T \"q\"")"#
        );
        let html = spec().zoomed(50.0);
        assert_eq!(
            html,
            r#"<img src="img/a b.png" alt="a [x]" title="T &quot;q&quot;" style="zoom:50%" />"#
        );
        // The produced HTML passes the safe subset and round-trips the zoom.
        let f = parse_fragment(&html);
        let HtmlNode::Element(img) = &f.nodes[0] else {
            panic!("{f:?}")
        };
        assert_eq!(img.zoom_percent(), Some(50.0));
        assert!(f.diagnostics.is_empty());
        assert!(!spec().zoomed(100.0).contains("style"));
    }
}
