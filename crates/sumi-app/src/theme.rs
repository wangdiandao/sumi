//! Maps `sumi-theme` tokens onto the gpui-component theme and the editor's
//! style snapshot (`docs/architecture.md#settings-and-themes`, A1).

use gpui_kit::component::theme::{Theme as UiTheme, ThemeConfig, ThemeMode};
use gpui_kit::{App, FontWeight, HighlightStyle, Hsla, StyleRefinement, Window, px, rems, rgba};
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

/// Applies a theme to the UI controls (gpui-component) of all windows.
pub fn apply_ui(theme: &Theme, window: Option<&mut Window>, cx: &mut App) {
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
    UiTheme::change(mode, window, cx);
}

fn fill(color: Hsla) -> StyleRefinement {
    StyleRefinement {
        background: Some(color.into()),
        ..StyleRefinement::default()
    }
}

/// The editor style snapshot for a theme at a given window width.
pub fn editor_style(theme: &Theme, window_width: f32, cx: &App) -> EditorStyle {
    let mut style = EditorStyle::from_app(cx);
    let c = &theme.colors;
    let headings: Vec<(f32, u16)> = (1..=6)
        .map(|l| theme.heading(l).map_or((1.0, 700), |h| (h.size, h.weight)))
        .collect();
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
        .with_dark(theme.is_dark())
        .with_heading(move |level| {
            let (size, weight) = headings
                .get(usize::from(level.max(1)) - 1)
                .copied()
                .unwrap_or((1.0, 700));
            let mut s = StyleRefinement::default();
            s.text.font_size = Some(rems(size).into());
            s.text.font_weight = Some(FontWeight(f32::from(weight)));
            s
        });
    style.caret = hsla(c.foreground);
    style.selection = hsla(c.selection_background);
    style.muted = hsla(c.markup_foreground);
    style.font_size = px(theme.body_font_size(None));
    style.max_width = Some(px(theme.body_max_width(window_width)));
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
