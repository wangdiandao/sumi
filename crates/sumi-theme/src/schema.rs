//! Theme JSON schema ([A1](../../../docs/architecture.md#a1)).
//!
//! A theme file has the sections `colors` (UI color tokens, named after the
//! `gpui-component` theme keys where a role matches), `fonts`, `typography`,
//! `layout`, `blocks` (shared block styles) and `diagram` (`diagram.*`
//! tokens). Token names inside a section follow the specification, e.g.
//! `colors."focus.blurText"` and `layout."sidebar.width"`.

use crate::color::Color;
use serde::de::{self, Deserializer};
use serde::{Deserialize, Serialize, Serializer};
use std::collections::BTreeMap;

/// Focus Mode dimmed color used when a theme leaves `focus.blurText` unset
/// (light gray, `docs/design/interface.md#focus-mode`).
pub const DEFAULT_BLUR_TEXT: Color = Color::rgb(0xc8, 0xc8, 0xc8);

/// Custom body font size range in px (`docs/design/settings.md#settings-each-group-interface-order`).
pub const CUSTOM_FONT_SIZE_RANGE: std::ops::RangeInclusive<u8> = 9..=24;

/// Window width at or below which the sidebar defaults to its narrow width
/// (`docs/design/interface.md#responsive-breakpoints`).
pub const SIDEBAR_NARROW_BREAKPOINT: f32 = 1000.0;

/// Light or dark color scheme of a theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum Mode {
    /// Dark text on a light background.
    #[default]
    Light,
    /// Light text on a dark background.
    Dark,
}

/// A complete, validated theme.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Theme {
    /// Display name (built-in names are localized by the application by ID).
    pub name: String,
    /// Color scheme.
    pub mode: Mode,
    /// UI and body color tokens.
    pub colors: Colors,
    /// Font roles.
    pub fonts: Fonts,
    /// Body typography.
    pub typography: Typography,
    /// Body and shell layout.
    pub layout: Layout,
    /// Shared block styles.
    pub blocks: Blocks,
    /// Diagram tokens (`diagram.*`).
    pub diagram: Diagram,
}

/// Color roles (`docs/design/interface.md#color-roles`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Colors {
    /// Body background.
    pub background: Color,
    /// Primary text.
    pub foreground: Color,
    /// Secondary text.
    #[serde(rename = "muted.foreground")]
    pub muted_foreground: Color,
    /// Dividers.
    pub border: Color,
    /// Link color.
    pub link: Color,
    /// Accent color.
    #[serde(rename = "primary.background")]
    pub primary_background: Color,
    /// Text on the accent color.
    #[serde(rename = "primary.foreground")]
    pub primary_foreground: Color,
    /// Sidebar background (slightly distinct from the body background).
    #[serde(rename = "sidebar.background")]
    pub sidebar_background: Color,
    /// Sidebar text.
    #[serde(rename = "sidebar.foreground")]
    pub sidebar_foreground: Color,
    /// Current-file row background.
    #[serde(rename = "list.active.background")]
    pub list_active_background: Color,
    /// Current-file row marker.
    #[serde(rename = "list.active.border")]
    pub list_active_border: Color,
    /// Hover background.
    #[serde(rename = "list.hover.background")]
    pub list_hover_background: Color,
    /// Expanded Markdown markup (subdued).
    #[serde(rename = "markup.foreground")]
    pub markup_foreground: Color,
    /// Selection background.
    #[serde(rename = "selection.background")]
    pub selection_background: Color,
    /// Source block (code, math source) background.
    #[serde(rename = "code.background")]
    pub code_background: Color,
    /// Error color.
    #[serde(rename = "danger.background")]
    pub danger_background: Color,
    /// Warning color.
    #[serde(rename = "warning.background")]
    pub warning_background: Color,
    /// Success color.
    #[serde(rename = "success.background")]
    pub success_background: Color,
    /// Focus Mode dimmed color; [`DEFAULT_BLUR_TEXT`] when unset.
    #[serde(rename = "focus.blurText")]
    pub focus_blur_text: Option<Color>,
}

/// Font roles (`docs/design/interface.md#font-roles`): family lists in
/// fallback order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fonts {
    /// Body fonts.
    pub body: Vec<String>,
    /// Heading fonts; `null` means the same as the body.
    pub heading: Option<Vec<String>>,
    /// Code fonts.
    pub monospace: Vec<String>,
}

/// Horizontal alignment of body paragraphs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BodyAlign {
    /// Left-aligned (start-aligned).
    Left,
    /// Justified.
    Justify,
}

/// Horizontal alignment of a heading.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HeadingAlign {
    /// Left-aligned.
    Left,
    /// Centered.
    Center,
}

/// Rule drawn under a heading.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HeadingDivider {
    /// No rule.
    None,
    /// Thin rule across the content width.
    Full,
    /// Short centered rule.
    Short,
}

/// Style of one heading level.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Heading {
    /// Font size in em of the root font size.
    pub size: f32,
    /// CSS-style weight 100–900.
    pub weight: u16,
    /// Alignment.
    pub align: HeadingAlign,
    /// Italic.
    pub italic: bool,
    /// Rule below the heading.
    pub divider: HeadingDivider,
}

/// Heading styles H1–H6.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(missing_docs)]
pub struct Headings {
    pub h1: Heading,
    pub h2: Heading,
    pub h3: Heading,
    pub h4: Heading,
    pub h5: Heading,
    pub h6: Heading,
}

/// Body typography.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Typography {
    /// Root (body) font size in px; `em` lengths resolve against it.
    pub root_font_size: f32,
    /// Paragraph line height as a multiple of the font size.
    pub line_height: f32,
    /// Code font size in em.
    pub code_font_size: f32,
    /// Paragraph alignment.
    pub body_align: BodyAlign,
    /// Larger root font sizes by window width, strictly ascending; headings
    /// (sized in em) step up with the body.
    pub root_font_size_breakpoints: Vec<FontSizeBreakpoint>,
    /// Heading styles.
    pub headings: Headings,
}

/// One root font size tier: applies when the window width W ≥ `minWindowWidth`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct FontSizeBreakpoint {
    /// Minimum window width (inclusive) in px.
    pub min_window_width: f32,
    /// Root (body) font size in px at and above that window width.
    pub root_font_size: f32,
}

/// A length in px or em (resolved against the theme's root font size).
///
/// JSON: a number is px; a string `"40em"` or `"640px"`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Length {
    /// Pixels.
    Px(f32),
    /// Multiples of the theme's root font size.
    Em(f32),
}

impl Length {
    /// The length in px.
    #[must_use]
    pub fn to_px(self, root_font_size: f32) -> f32 {
        match self {
            Self::Px(v) => v,
            Self::Em(v) => v * root_font_size,
        }
    }

    fn value(self) -> f32 {
        match self {
            Self::Px(v) | Self::Em(v) => v,
        }
    }
}

impl Serialize for Length {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Px(v) => serializer.serialize_f32(*v),
            Self::Em(v) => serializer.collect_str(&format_args!("{v}em")),
        }
    }
}

impl<'de> Deserialize<'de> for Length {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            Number(f32),
            Text(String),
        }
        let parse = |s: &str| s.trim().parse::<f32>().map_err(de::Error::custom);
        match Raw::deserialize(deserializer)? {
            Raw::Number(v) => Ok(Self::Px(v)),
            Raw::Text(s) => {
                let s = s.trim();
                if let Some(v) = s.strip_suffix("em") {
                    Ok(Self::Em(parse(v)?))
                } else if let Some(v) = s.strip_suffix("px") {
                    Ok(Self::Px(parse(v)?))
                } else {
                    Err(de::Error::custom(
                        "expected a number, \"<n>px\" or \"<n>em\"",
                    ))
                }
            }
        }
    }
}

/// One body max-width tier: applies when the window width W ≥ `minWindowWidth`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct WidthBreakpoint {
    /// Minimum window width (inclusive) in px.
    pub min_window_width: f32,
    /// Body maximum width at and above that window width.
    pub max_width: Length,
}

/// Body and shell layout tokens.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layout {
    /// Body maximum width below the first breakpoint.
    #[serde(rename = "bodyMaxWidth")]
    pub body_max_width: Length,
    /// Wider tiers by window width, strictly ascending.
    #[serde(rename = "bodyMaxWidthBreakpoints")]
    pub body_max_width_breakpoints: Vec<WidthBreakpoint>,
    /// Default sidebar width in px (`sidebar.width`).
    #[serde(rename = "sidebar.width")]
    pub sidebar_width: f32,
    /// Default sidebar width in px when W ≤ 1000.
    #[serde(rename = "sidebar.narrowWidth")]
    pub sidebar_narrow_width: f32,
}

/// Shared block styles (`docs/design/interface.md#five-built-themes`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Blocks {
    /// Blockquote left rule width in px.
    #[serde(rename = "blockquote.ruleWidth")]
    pub blockquote_rule_width: f32,
    /// Blockquote text in italics.
    #[serde(rename = "blockquote.italic")]
    pub blockquote_italic: bool,
    /// Code block padding in px.
    #[serde(rename = "codeBlock.padding")]
    pub code_block_padding: f32,
    /// Table grid line width in px.
    #[serde(rename = "table.gridWidth")]
    pub table_grid_width: f32,
    /// Horizontal rule thickness in px.
    #[serde(rename = "hr.thickness")]
    pub hr_thickness: f32,
}

/// Mermaid theme names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[allow(missing_docs)]
pub enum MermaidTheme {
    Default,
    Neutral,
    Dark,
    Forest,
    Base,
}

/// `sequence` diagram style.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SequenceTheme {
    /// Plain style (default).
    Simple,
    /// Hand-drawn style.
    Hand,
}

/// Flowchart edge curves accepted by `diagram.mermaidFlowchartCurve`.
pub const FLOWCHART_CURVES: &[&str] = &[
    "basis",
    "basisClosed",
    "basisOpen",
    "bumpX",
    "bumpY",
    "bundle",
    "cardinal",
    "cardinalClosed",
    "cardinalOpen",
    "catmullRom",
    "catmullRomClosed",
    "catmullRomOpen",
    "linear",
    "linearClosed",
    "monotoneX",
    "monotoneY",
    "natural",
    "step",
    "stepAfter",
    "stepBefore",
];

/// Diagram tokens (`docs/design/rendering.md#layout-theme`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Diagram {
    /// `diagram.mermaidTheme`.
    pub mermaid_theme: MermaidTheme,
    /// `diagram.mermaidSequenceNumbers`.
    pub mermaid_sequence_numbers: bool,
    /// `diagram.mermaidFlowchartCurve`, one of [`FLOWCHART_CURVES`].
    pub mermaid_flowchart_curve: String,
    /// `diagram.mermaidGantt.*` numeric options (margins, bar sizes…).
    pub mermaid_gantt: BTreeMap<String, f64>,
    /// `diagram.sequenceTheme`.
    pub sequence_theme: SequenceTheme,
}

fn in_range(v: f32, lo: f32, hi: f32) -> bool {
    v.is_finite() && (lo..=hi).contains(&v)
}

fn valid_families(list: &[String]) -> bool {
    !list.is_empty() && list.iter().all(|f| !f.trim().is_empty())
}

impl Heading {
    fn is_valid(&self) -> bool {
        in_range(self.size, 0.5, 4.0)
            && (100..=900).contains(&self.weight)
            && self.weight.is_multiple_of(100)
    }
}

impl Theme {
    /// Whether every value is inside its allowed range.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        let t = &self.typography;
        let l = &self.layout;
        let b = &self.blocks;
        let root = t.root_font_size;
        let width_ok = |len: Length| in_range(len.value(), 0.0, 10_000.0) && len.value() > 0.0;
        let breakpoints_ok = l
            .body_max_width_breakpoints
            .iter()
            .all(|bp| in_range(bp.min_window_width, 1.0, 100_000.0) && width_ok(bp.max_width))
            && l.body_max_width_breakpoints
                .windows(2)
                .all(|w| w[0].min_window_width < w[1].min_window_width);
        let font_breakpoints_ok = t.root_font_size_breakpoints.iter().all(|bp| {
            in_range(bp.min_window_width, 1.0, 100_000.0) && in_range(bp.root_font_size, 8.0, 72.0)
        }) && t
            .root_font_size_breakpoints
            .windows(2)
            .all(|w| w[0].min_window_width < w[1].min_window_width);
        !self.name.trim().is_empty()
            && font_breakpoints_ok
            && valid_families(&self.fonts.body)
            && valid_families(&self.fonts.monospace)
            && self.fonts.heading.as_deref().is_none_or(valid_families)
            && in_range(root, 8.0, 72.0)
            && in_range(t.line_height, 1.0, 3.0)
            && in_range(t.code_font_size, 0.5, 2.0)
            && self.headings().iter().all(|h| h.is_valid())
            && width_ok(l.body_max_width)
            && l.body_max_width.to_px(root) <= 10_000.0
            && breakpoints_ok
            && in_range(l.sidebar_width, 120.0, 800.0)
            && in_range(l.sidebar_narrow_width, 120.0, 800.0)
            && [
                b.blockquote_rule_width,
                b.code_block_padding,
                b.table_grid_width,
                b.hr_thickness,
            ]
            .iter()
            .all(|&v| in_range(v, 0.0, 64.0))
            && FLOWCHART_CURVES.contains(&self.diagram.mermaid_flowchart_curve.as_str())
            && self
                .diagram
                .mermaid_gantt
                .iter()
                .all(|(k, v)| !k.is_empty() && v.is_finite() && *v >= 0.0)
    }

    /// Whether the theme is dark.
    #[must_use]
    pub fn is_dark(&self) -> bool {
        self.mode == Mode::Dark
    }

    /// Focus Mode dimmed color (`focus.blurText`, light gray when unset).
    #[must_use]
    pub fn blur_text(&self) -> Color {
        self.colors.focus_blur_text.unwrap_or(DEFAULT_BLUR_TEXT)
    }

    /// Heading font families (the body fonts when the theme sets none).
    #[must_use]
    pub fn heading_fonts(&self) -> &[String] {
        self.fonts.heading.as_deref().unwrap_or(&self.fonts.body)
    }

    /// Heading styles H1–H6 in order.
    #[must_use]
    pub fn headings(&self) -> [&Heading; 6] {
        let h = &self.typography.headings;
        [&h.h1, &h.h2, &h.h3, &h.h4, &h.h5, &h.h6]
    }

    /// Style of heading `level` (1–6).
    #[must_use]
    pub fn heading(&self, level: u8) -> Option<&Heading> {
        let index = usize::from(level).checked_sub(1)?;
        self.headings().get(index).copied()
    }

    /// Theme root font size in px at window width `window_width` (W): the
    /// last `rootFontSizeBreakpoints` tier whose `minWindowWidth` ≤ W, else
    /// `rootFontSize`.
    #[must_use]
    pub fn root_font_size(&self, window_width: f32) -> f32 {
        let t = &self.typography;
        t.root_font_size_breakpoints
            .iter()
            .rev()
            .find(|bp| window_width >= bp.min_window_width)
            .map_or(t.root_font_size, |bp| bp.root_font_size)
    }

    /// Body font size in px at window width `window_width`: the custom size
    /// (clamped to 9–24) or the theme's root font size for that width when
    /// "auto".
    #[must_use]
    pub fn body_font_size(&self, custom: Option<u8>, window_width: f32) -> f32 {
        custom.map_or_else(
            || self.root_font_size(window_width),
            |px| {
                f32::from(px.clamp(
                    *CUSTOM_FONT_SIZE_RANGE.start(),
                    *CUSTOM_FONT_SIZE_RANGE.end(),
                ))
            },
        )
    }

    /// Factor by which body sizes scale from the theme's root font size at
    /// window width `window_width`; the interface controls never scale with it.
    #[must_use]
    pub fn body_scale(&self, custom: Option<u8>, window_width: f32) -> f32 {
        self.body_font_size(custom, window_width) / self.root_font_size(window_width)
    }

    /// Body maximum width in px for window width `window_width` (W, not the
    /// remaining body width): the last tier whose `minWindowWidth` ≤ W; `em`
    /// lengths resolve against the root font size at W.
    #[must_use]
    pub fn body_max_width(&self, window_width: f32) -> f32 {
        let l = &self.layout;
        let len = l
            .body_max_width_breakpoints
            .iter()
            .rev()
            .find(|bp| window_width >= bp.min_window_width)
            .map_or(l.body_max_width, |bp| bp.max_width);
        len.to_px(self.root_font_size(window_width))
    }

    /// Content box width: the theme maximum, never wider than the available
    /// width of the content viewport.
    #[must_use]
    pub fn content_width(&self, window_width: f32, available_width: f32) -> f32 {
        self.body_max_width(window_width)
            .min(available_width.max(0.0))
    }

    /// Default sidebar width for window width W: `sidebar.narrowWidth` when
    /// W ≤ 1000, otherwise `sidebar.width`.
    #[must_use]
    pub fn default_sidebar_width(&self, window_width: f32) -> f32 {
        if window_width <= SIDEBAR_NARROW_BREAKPOINT {
            self.layout.sidebar_narrow_width
        } else {
            self.layout.sidebar_width
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lengths() {
        let px: Length = serde_json::from_str("860").unwrap();
        let em: Length = serde_json::from_str("\"40em\"").unwrap();
        let px2: Length = serde_json::from_str("\"640px\"").unwrap();
        assert_eq!(
            (px, em, px2),
            (Length::Px(860.0), Length::Em(40.0), Length::Px(640.0))
        );
        assert_eq!(em.to_px(16.0), 640.0);
        assert!(serde_json::from_str::<Length>("\"40pt\"").is_err());
        assert_eq!(serde_json::to_string(&em).unwrap(), "\"40em\"");
        assert_eq!(serde_json::to_string(&px).unwrap(), "860.0");
    }
}
