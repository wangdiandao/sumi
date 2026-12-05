//! Maps `sumi-theme` tokens onto the gpui-component theme and the editor's
//! style snapshot (`docs/architecture.md#settings-and-themes`, A1).

use gpui_kit::component::theme::{Theme as UiTheme, ThemeConfig, ThemeMode};
use gpui_kit::{
    App, FontStyle, FontWeight, HighlightStyle, Hsla, Rems, SharedString, StyleRefinement,
    TextAlign, Window, px, rems, rgba,
};
use rust_i18n::t;
use std::rc::Rc;
use sumi_editor::{EditorLabels, EditorStyle};
use sumi_render::diagram::DiagramOptions;
use sumi_theme::{Color, Theme};

/// Converts a theme color.
pub fn hsla(c: Color) -> Hsla {
    rgba(c.to_rgba_u32()).into()
}

/// Theme color keys that are Sumi body tokens, not gpui-component tokens.
const SUMI_ONLY: &[&str] = &[
    "markup.foreground",
    "code.background",
    "focus.blurText",
    "link",
];

/// UI font size at 100 % zoom; one rem.
const UI_FONT_SIZE: f32 = 16.;
/// Monospace UI font size at 100 % zoom.
const UI_MONO_FONT_SIZE: f32 = 13.;

/// A fixed interface metric given in pixels at 100 % zoom, in rems so that
/// it follows the interface zoom (A24).
pub fn ui_px(pixels: f32) -> Rems {
    rems(pixels / UI_FONT_SIZE)
}

/// Applies a theme to the UI controls (gpui-component) of all windows.
/// `zoom` scales the UI font size, which is the window rem size, so every
/// rem-based metric follows the interface zoom
/// (`docs/design/interface.md#zoom`, A24).
pub fn apply_ui(theme: &Theme, zoom: f32, window: Option<&mut Window>, cx: &mut App) {
    let mut colors = serde_json::to_value(&theme.colors).unwrap_or_default();
    if let Some(map) = colors.as_object_mut() {
        map.retain(|k, _| !SUMI_ONLY.contains(&k.as_str()));
    }
    let config = serde_json::json!({
        "name": theme.name,
        "mode": if theme.is_dark() { "dark" } else { "light" },
        "colors": colors,
    });
    let mode = if theme.is_dark() {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };
    if let Ok(config) = serde_json::from_value::<ThemeConfig>(config) {
        UiTheme::global_mut(cx).apply_config(&Rc::new(config));
    }
    let ui = UiTheme::global_mut(cx);
    ui.font_size = px(UI_FONT_SIZE * zoom);
    ui.mono_font_size = px(UI_MONO_FONT_SIZE * zoom);
    // `change` pushes the theme down to the Base layer and refreshes windows.
    UiTheme::change(mode, window, cx);
}

fn fill(color: Hsla) -> StyleRefinement {
    StyleRefinement {
        background: Some(color.into()),
        ..StyleRefinement::default()
    }
}

/// The editor style snapshot for the current theme and zoom at a given
/// window width.
pub fn window_style(window_width: f32, cx: &App) -> EditorStyle {
    let state = crate::shell::state::AppState::get(cx);
    editor_style(&state.theme, state.prefs.appearance.zoom, window_width, cx)
}

/// The editor style snapshot for a theme at a given window width and
/// interface zoom: the body lays out as if the window were `1 / zoom` as
/// wide, then every body metric is scaled by `zoom` (A24).
pub fn editor_style(theme: &Theme, zoom: f32, window_width: f32, cx: &App) -> EditorStyle {
    let window_width = window_width / zoom;
    let mut style = EditorStyle::from_app(cx);
    let c = &theme.colors;
    // Heading size, weight, alignment and italics per level; the heading
    // font list falls back to the body font.
    let headings: Vec<(f32, u16, bool, bool, bool)> = (1..=6)
        .map(|l| {
            theme
                .heading(l)
                .map_or((1.0, 700, false, false, false), |h| {
                    (
                        h.size,
                        h.weight,
                        h.align == sumi_theme::HeadingAlign::Center,
                        h.italic,
                        h.divider == sumi_theme::HeadingDivider::Full,
                    )
                })
        })
        .collect();
    let rule = hsla(c.border);
    let body_family = first_family(&theme.fonts.body);
    let heading_family = theme
        .fonts
        .heading
        .as_deref()
        .and_then(first_family)
        .or_else(|| body_family.clone());
    style.text = style
        .text
        .with_foreground(hsla(c.foreground))
        .with_muted_foreground(hsla(c.markup_foreground))
        .with_link(hsla(c.link))
        .with_selection(hsla(c.selection_background))
        .with_code_background(hsla(c.code_background))
        .with_border(hsla(c.border))
        .with_code_block(fill(hsla(c.code_background)))
        .with_inline_code(HighlightStyle {
            background_color: Some(hsla(c.code_background)),
            ..HighlightStyle::default()
        })
        .with_table(fill(hsla(c.background)))
        .with_table_head(fill(hsla(c.code_background)))
        .with_blockquote_style({
            let mut q = StyleRefinement::default();
            if theme.blocks.blockquote_italic {
                q.text.font_style = Some(FontStyle::Italic);
            }
            q
        })
        .with_dark(theme.is_dark())
        .with_heading(move |level| {
            let (size, weight, center, italic, divider) = headings
                .get(usize::from(level.max(1)) - 1)
                .copied()
                .unwrap_or((1.0, 700, false, false, false));
            let mut s = StyleRefinement::default();
            s.text.font_size = Some(rems(size).into());
            s.text.font_weight = Some(FontWeight(f32::from(weight)));
            s.text.font_family.clone_from(&heading_family);
            if center {
                s.text.text_align = Some(TextAlign::Center);
            }
            if italic {
                s.text.font_style = Some(FontStyle::Italic);
            }
            if divider {
                s.border_widths.bottom = Some(px(1.).into());
                s.border_color = Some(rule);
                s.padding.bottom = Some(rems(0.3).into());
            }
            s
        });
    style.caret = hsla(c.foreground);
    style.selection = hsla(c.selection_background);
    style.muted = hsla(c.markup_foreground);
    style.blur_text = hsla(theme.blur_text());
    style.font_size = px(theme.body_font_size(None, window_width) * zoom);
    style.padding_x *= zoom;
    style.padding_y *= zoom;
    style.font_family = body_family;
    for (ix, rule) in style.short_rules.iter_mut().enumerate() {
        *rule = u8::try_from(ix + 1)
            .ok()
            .and_then(|level| theme.heading(level))
            .is_some_and(|h| h.divider == sumi_theme::HeadingDivider::Short);
    }
    style.rule = hsla(c.border);
    style.max_width = Some(px(theme.body_max_width(window_width) * zoom));
    style.diagram = DiagramOptions::from_theme(theme);
    style.labels = EditorLabels {
        not_updated: t!("preview.not_updated").to_string().into(),
        rendering: t!("preview.rendering").to_string().into(),
        open_externally: t!("preview.open_externally").to_string().into(),
        iframe: t!("preview.embed.iframe").to_string().into(),
        video: t!("preview.embed.video").to_string().into(),
        audio: t!("preview.embed.audio").to_string().into(),
        line_column: t!("preview.line_column").to_string().into(),
    };
    style
}

/// The first concrete family of a CSS-style font list: GPUI takes one
/// family per run, so generic names (`serif`, `sans-serif`) are skipped
/// and the UI font is used instead.
fn first_family(list: &[String]) -> Option<SharedString> {
    list.iter()
        .map(|f| f.trim().trim_matches(['"', '\'']))
        .find(|f| {
            !f.is_empty()
                && !matches!(
                    f.to_ascii_lowercase().as_str(),
                    "serif"
                        | "sans-serif"
                        | "monospace"
                        | "system-ui"
                        | "-apple-system"
                        | "cursive"
                )
        })
        .map(|f| SharedString::from(f.to_owned()))
}
