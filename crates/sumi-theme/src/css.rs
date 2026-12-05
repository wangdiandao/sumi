//! CSS for themed HTML export, compiled from the theme tokens
//! ([A1](../../../docs/architecture.md#a1), [A7](../../../docs/architecture.md#a7),
//! `docs/design/export.md#html-construction`).
//!
//! Themed HTML embeds the base content styles ([`BASE_CSS`]) followed by the
//! export theme ([`theme_css`]); [`export_css`] returns both. HTML without
//! styles embeds neither. The document content is expected inside an element
//! with the class [`CONTENT_CLASS`], a direct child of `<body>`. The output is
//! deterministic: the same theme always yields the same bytes.

use crate::color::Color;
use crate::schema::{BodyAlign, HeadingAlign, HeadingDivider, Length, Theme};
use std::fmt::Write as _;

/// Class of the element that wraps the exported document content.
pub const CONTENT_CLASS: &str = "sumi-content";

/// Base content styles shared by every theme (theme-independent).
pub const BASE_CSS: &str = "\
html { -webkit-text-size-adjust: 100%; text-size-adjust: 100%; }
body { margin: 0; }
.sumi-content { box-sizing: content-box; margin: 0 auto; padding: 2rem 2rem 4rem; overflow-wrap: break-word; }
.sumi-content > :first-child { margin-top: 0; }
img, svg, video { max-width: 100%; }
img { height: auto; }
pre { overflow-x: auto; white-space: pre; }
table { border-collapse: collapse; border-spacing: 0; }
th, td { padding: 6px 13px; }
th { font-weight: 700; }
hr { height: 0; }
@media print {
  .sumi-content { max-width: none; margin: 0; padding: 0; }
  h1, h2, h3, h4, h5, h6 { break-after: avoid; }
  tr, img, svg { break-inside: avoid; }
}
";

/// Generic CSS font families, written unquoted.
const GENERIC_FAMILIES: &[&str] = &[
    "serif",
    "sans-serif",
    "monospace",
    "cursive",
    "fantasy",
    "system-ui",
    "ui-serif",
    "ui-sans-serif",
    "ui-monospace",
    "ui-rounded",
    "emoji",
    "math",
];

/// Base content styles followed by the theme styles: the complete CSS of a
/// themed HTML export.
#[must_use]
pub fn export_css(theme: &Theme) -> String {
    let mut css = String::from(BASE_CSS);
    css.push_str(&theme_css(theme));
    css
}

/// A CSS `font-family` value: names quoted and escaped (a quoted name can
/// never close the string or the surrounding `<style>` element), generic
/// families unquoted.
#[must_use]
pub fn font_family_list(families: &[String]) -> String {
    let mut out = String::new();
    for family in families {
        let family = family.trim();
        if family.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push_str(", ");
        }
        if GENERIC_FAMILIES.contains(&family.to_ascii_lowercase().as_str()) {
            out.push_str(&family.to_ascii_lowercase());
            continue;
        }
        out.push('"');
        for c in family.chars() {
            match c {
                '"' | '\\' => {
                    out.push('\\');
                    out.push(c);
                }
                '<' | '>' | '&' => {
                    let _ = write!(out, "\\{:x} ", u32::from(c));
                }
                c if c.is_control() => {
                    let _ = write!(out, "\\{:x} ", u32::from(c));
                }
                c => out.push(c),
            }
        }
        out.push('"');
    }
    out
}

fn length(len: Length) -> String {
    match len {
        Length::Px(v) => format!("{v}px"),
        // `em` lengths resolve against the theme's root font size.
        Length::Em(v) => format!("{v}rem"),
    }
}

/// The export theme's CSS (without [`BASE_CSS`]): color variables, body
/// typography, max-width and root font size breakpoints by window width,
/// headings, and code / blockquote / table / rule block styles.
#[must_use]
pub fn theme_css(theme: &Theme) -> String {
    let c = &theme.colors;
    let t = &theme.typography;
    let l = &theme.layout;
    let b = &theme.blocks;
    let mut css = String::new();
    let mut line = |s: String| {
        css.push_str(&s);
        css.push('\n');
    };

    let vars: [(&str, Color); 18] = [
        ("background", c.background),
        ("foreground", c.foreground),
        ("muted-foreground", c.muted_foreground),
        ("border", c.border),
        ("link", c.link),
        ("primary-background", c.primary_background),
        ("primary-foreground", c.primary_foreground),
        ("sidebar-background", c.sidebar_background),
        ("sidebar-foreground", c.sidebar_foreground),
        ("list-active-background", c.list_active_background),
        ("list-active-border", c.list_active_border),
        ("list-hover-background", c.list_hover_background),
        ("selection-background", c.selection_background),
        ("code-background", c.code_background),
        ("danger-background", c.danger_background),
        ("warning-background", c.warning_background),
        ("success-background", c.success_background),
        ("blur-text", theme.blur_text()),
    ];
    let scheme = if theme.is_dark() { "dark" } else { "light" };
    let mut root = format!(":root {{ color-scheme: {scheme};");
    for (name, color) in vars {
        let _ = write!(root, " --sumi-{name}: {color};");
    }
    root.push_str(" }");
    line(root);

    line(format!("html {{ font-size: {}px; }}", t.root_font_size));
    let align = match t.body_align {
        BodyAlign::Left => "left",
        BodyAlign::Justify => "justify",
    };
    line(format!(
        "body {{ background: var(--sumi-background); color: var(--sumi-foreground); \
         font-family: {}; font-size: 1rem; line-height: {}; }}",
        font_family_list(&theme.fonts.body),
        t.line_height
    ));
    line(format!(
        ".{CONTENT_CLASS} {{ max-width: {}; text-align: {align}; }}",
        length(l.body_max_width)
    ));
    line("a { color: var(--sumi-link); }".to_owned());
    line("::selection { background: var(--sumi-selection-background); }".to_owned());

    line(format!(
        "h1, h2, h3, h4, h5, h6 {{ font-family: {}; }}",
        font_family_list(theme.heading_fonts())
    ));
    for (level, h) in theme.headings().iter().enumerate() {
        let n = level + 1;
        let align = match h.align {
            HeadingAlign::Left => "left",
            HeadingAlign::Center => "center",
        };
        let style = if h.italic { "italic" } else { "normal" };
        let mut rule = format!(
            "h{n} {{ font-size: {}rem; font-weight: {}; font-style: {style}; text-align: {align};",
            h.size, h.weight
        );
        if h.divider == HeadingDivider::Full {
            let _ = write!(
                rule,
                " padding-bottom: 0.3em; border-bottom: {}px solid var(--sumi-border);",
                b.hr_thickness
            );
        }
        rule.push_str(" }");
        line(rule);
        if h.divider == HeadingDivider::Short {
            let margin = match h.align {
                HeadingAlign::Left => "0.4em 0 0",
                HeadingAlign::Center => "0.4em auto 0",
            };
            line(format!(
                "h{n}::after {{ content: \"\"; display: block; width: 4em; margin: {margin}; \
                 border-bottom: {}px solid var(--sumi-border); }}",
                b.hr_thickness
            ));
        }
    }

    line(format!(
        "code, kbd, pre, samp {{ font-family: {}; font-size: {}em; }}",
        font_family_list(&theme.fonts.monospace),
        t.code_font_size
    ));
    line("pre code, pre kbd, pre samp { font-size: 1em; }".to_owned());
    line(format!(
        "pre {{ background: var(--sumi-code-background); padding: {}px; text-align: left; }}",
        b.code_block_padding
    ));
    line(
        ":not(pre) > code { background: var(--sumi-code-background); padding: 0 0.2em; \
         border-radius: 3px; }"
            .to_owned(),
    );
    let quote_style = if b.blockquote_italic {
        "italic"
    } else {
        "normal"
    };
    line(format!(
        "blockquote {{ margin-left: 0; margin-right: 0; padding: 0 1em; \
         border-left: {}px solid var(--sumi-border); color: var(--sumi-muted-foreground); \
         font-style: {quote_style}; }}",
        b.blockquote_rule_width
    ));
    line(format!(
        "th, td {{ border: {}px solid var(--sumi-border); }}",
        b.table_grid_width
    ));
    line("th { background: var(--sumi-code-background); }".to_owned());
    line(format!(
        "hr {{ border: 0; border-top: {}px solid var(--sumi-border); }}",
        b.hr_thickness
    ));

    // Window-width tiers, ascending, so a later (wider) tier wins.
    let mut tiers: Vec<(f32, String)> = t
        .root_font_size_breakpoints
        .iter()
        .map(|bp| {
            (
                bp.min_window_width,
                format!("html {{ font-size: {}px; }}", bp.root_font_size),
            )
        })
        .chain(l.body_max_width_breakpoints.iter().map(|bp| {
            (
                bp.min_window_width,
                format!(
                    ".{CONTENT_CLASS} {{ max-width: {}; }}",
                    length(bp.max_width)
                ),
            )
        }))
        .collect();
    tiers.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (min, rule) in tiers {
        line(format!("@media (min-width: {min}px) {{ {rule} }}"));
    }
    css
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DEFAULT_THEME, ThemeRegistry};
    use pretty_assertions::assert_eq;

    fn theme(id: &str) -> Theme {
        ThemeRegistry::builtin()
            .get(id)
            .cloned()
            .unwrap_or_else(|| panic!("{id}"))
    }

    #[test]
    fn clean_css() {
        let css = theme_css(&theme(DEFAULT_THEME));
        let expected = "\
:root { color-scheme: light; --sumi-background: #ffffff; --sumi-foreground: #333333; --sumi-muted-foreground: #777777; --sumi-border: #eeeeee; --sumi-link: #4183c4; --sumi-primary-background: #4183c4; --sumi-primary-foreground: #ffffff; --sumi-sidebar-background: #fafafa; --sumi-sidebar-foreground: #333333; --sumi-list-active-background: #e6eef8; --sumi-list-active-border: #4183c4; --sumi-list-hover-background: #f0f0f0; --sumi-selection-background: #b5d6fc; --sumi-code-background: #f8f8f8; --sumi-danger-background: #d9534f; --sumi-warning-background: #e0a030; --sumi-success-background: #4caf50; --sumi-blur-text: #c8c8c8; }
html { font-size: 16px; }
body { background: var(--sumi-background); color: var(--sumi-foreground); font-family: \"Open Sans\", \"Clear Sans\", \"Helvetica Neue\", \"Arial\"; font-size: 1rem; line-height: 1.6; }
.sumi-content { max-width: 860px; text-align: left; }
a { color: var(--sumi-link); }
::selection { background: var(--sumi-selection-background); }
h1, h2, h3, h4, h5, h6 { font-family: \"Open Sans\", \"Clear Sans\", \"Helvetica Neue\", \"Arial\"; }
h1 { font-size: 2.25rem; font-weight: 700; font-style: normal; text-align: left; padding-bottom: 0.3em; border-bottom: 1px solid var(--sumi-border); }
h2 { font-size: 1.75rem; font-weight: 700; font-style: normal; text-align: left; padding-bottom: 0.3em; border-bottom: 1px solid var(--sumi-border); }
h3 { font-size: 1.5rem; font-weight: 700; font-style: normal; text-align: left; }
h4 { font-size: 1.25rem; font-weight: 700; font-style: normal; text-align: left; }
h5 { font-size: 1rem; font-weight: 700; font-style: normal; text-align: left; }
h6 { font-size: 1rem; font-weight: 700; font-style: normal; text-align: left; }
code, kbd, pre, samp { font-family: \"Consolas\", \"Menlo\", \"DejaVu Sans Mono\", \"Courier New\"; font-size: 0.9em; }
pre code, pre kbd, pre samp { font-size: 1em; }
pre { background: var(--sumi-code-background); padding: 8px; text-align: left; }
:not(pre) > code { background: var(--sumi-code-background); padding: 0 0.2em; border-radius: 3px; }
blockquote { margin-left: 0; margin-right: 0; padding: 0 1em; border-left: 4px solid var(--sumi-border); color: var(--sumi-muted-foreground); font-style: normal; }
th, td { border: 1px solid var(--sumi-border); }
th { background: var(--sumi-code-background); }
hr { border: 0; border-top: 1px solid var(--sumi-border); }
@media (min-width: 1400px) { .sumi-content { max-width: 1024px; } }
@media (min-width: 1800px) { .sumi-content { max-width: 1200px; } }
";
        assert_eq!(css, expected);
        let full = export_css(&theme(DEFAULT_THEME));
        assert!(full.starts_with(BASE_CSS) && full.ends_with(expected));
    }

    #[test]
    fn theme_specific_rules() {
        let paper = theme_css(&theme("zhiye"));
        assert!(paper.contains("font-family: \"PT Serif\", serif;"));
        assert!(paper.contains(".sumi-content { max-width: 40rem; text-align: left; }"));
        assert!(
            paper.contains("@media (min-width: 1400px) { .sumi-content { max-width: 914px; } }")
        );
        assert!(paper.contains("h1 { font-size: 1.875rem; font-weight: 400; font-style: normal; text-align: left; padding-bottom: 0.3em; border-bottom: 1px solid"));
        assert!(
            paper.contains("font-style: italic; }"),
            "italic blockquotes"
        );

        let folio = theme_css(&theme("shujuan"));
        assert!(folio.contains("html { font-size: 18px; }"));
        assert!(folio.contains("text-align: justify;"));
        assert!(folio.contains(
            "h2::after { content: \"\"; display: block; width: 4em; margin: 0.4em auto 0;"
        ));
        assert!(folio.contains(
            "h3 { font-size: 1.3rem; font-weight: 400; font-style: italic; text-align: center; }"
        ));

        let journal = theme_css(&theme("qingkan"));
        assert!(journal.contains("h1, h2, h3, h4, h5, h6 { font-family: \"Lato\", sans-serif; }"));
        let tiers: Vec<&str> = journal
            .lines()
            .filter(|l| l.starts_with("@media"))
            .collect();
        assert_eq!(
            tiers,
            [
                "@media (min-width: 768px) { html { font-size: 14px; } }",
                "@media (min-width: 1024px) { html { font-size: 15px; } }",
                "@media (min-width: 1400px) { .sumi-content { max-width: 1100px; } }",
                "@media (min-width: 1700px) { .sumi-content { max-width: 1200px; } }",
            ]
        );

        let midnight = theme_css(&theme("moye"));
        assert!(midnight.starts_with(":root { color-scheme: dark;"));
    }

    #[test]
    fn deterministic_and_overrides_apply() {
        let registry = ThemeRegistry::builtin();
        for (id, _) in crate::BUNDLED_THEMES {
            let t = registry.get(id).unwrap_or_else(|| panic!("{id}"));
            assert_eq!(export_css(t), export_css(&t.clone()), "{id}");
        }
        let r = registry.resolve(
            DEFAULT_THEME,
            Some(r##"{ "colors": { "link": "#123456" }, "fonts": { "body": ["My \"Font\"</style>", "SERIF"] } }"##),
            None,
        );
        let css = theme_css(&r.theme);
        assert!(css.contains("--sumi-link: #123456;"));
        assert!(css.contains(r#"font-family: "My \"Font\"\3c /style\3e ", serif;"#));
        assert!(!css.contains("</style"));
    }
}
