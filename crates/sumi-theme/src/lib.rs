//! Themes for Sumi ([A1](../../../docs/architecture.md#a1)).
//!
//! A theme is a JSON file `themes/<theme-id>.json` with UI color tokens and
//! body typography / layout tokens ([`Theme`]). The effective theme is built
//! in the order of `docs/design/interface.md#style-precedence`: the theme
//! file → the global user override `themes/base.user.json` → the user
//! override for that theme `themes/<theme-id>.user.json`. Overrides change
//! presentation only; invalid or unknown tokens are ignored and reported as
//! [`Diagnostic`]s, never failing the application.
//!
//! The crate also embeds the fonts of the built-in themes ([`BUNDLED_FONTS`])
//! and compiles a theme into the CSS of themed HTML export ([`export_css`]).
//!
//! This crate has no GPUI dependency; `sumi-app` maps the tokens onto the
//! `gpui-component` theme.

mod color;
mod css;
mod fonts;
mod layer;
mod registry;
mod schema;

pub use color::{Color, InvalidColor};
pub use css::{BASE_CSS, CONTENT_CLASS, export_css, font_family_list, theme_css};
pub use fonts::{
    BUNDLED_FONTS, BundledFont, FONT_LICENSES, FontLicense, FontStyle, bundled_font,
    is_bundled_family,
};
pub use layer::{Diagnostic, DiagnosticKind};
pub use registry::{
    BASE_USER_FILE, BUNDLED_THEMES, ResolvedTheme, ThemeInfo, ThemeRegistry, USER_SUFFIX,
    user_file_name,
};
pub use schema::{
    Blocks, BodyAlign, CUSTOM_FONT_SIZE_RANGE, Colors, DEFAULT_BLUR_TEXT, Diagram,
    FLOWCHART_CURVES, FontSizeBreakpoint, Fonts, Heading, HeadingAlign, HeadingDivider, Headings,
    Layout, Length, MermaidTheme, Mode, SIDEBAR_NARROW_BREAKPOINT, SequenceTheme, Theme,
    Typography, WidthBreakpoint,
};
pub use sumi_config::{BUILTIN_THEMES, DEFAULT_THEME};

#[cfg(test)]
mod tests;
