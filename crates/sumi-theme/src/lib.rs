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
//! This crate has no GPUI dependency; `sumi-app` maps the tokens onto the
//! `gpui-component` theme.

mod color;
mod layer;
mod registry;
mod schema;

pub use color::{Color, InvalidColor};
pub use layer::{Diagnostic, DiagnosticKind};
pub use registry::{
    BASE_USER_FILE, BUNDLED_THEMES, ResolvedTheme, ThemeInfo, ThemeRegistry, USER_SUFFIX,
    user_file_name,
};
pub use schema::{
    Blocks, BodyAlign, CUSTOM_FONT_SIZE_RANGE, Colors, DEFAULT_BLUR_TEXT, Diagram,
    FLOWCHART_CURVES, Fonts, Heading, HeadingAlign, HeadingDivider, Headings, Layout, Length,
    MermaidTheme, Mode, SIDEBAR_NARROW_BREAKPOINT, SequenceTheme, Theme, Typography,
    WidthBreakpoint,
};
pub use sumi_config::{BUILTIN_THEMES, DEFAULT_THEME};

#[cfg(test)]
mod tests;
