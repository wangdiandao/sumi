//! Rendering one prepared formula with RaTeX: TeX → layout → vector display
//! list + self-contained SVG ([A3](../../../../docs/architecture.md#a3)).

use std::sync::Arc;

use ratex_layout::LayoutOptions;
use ratex_svg::SvgOptions;
use ratex_types::{Color, DisplayItem, DisplayList, MathStyle};

use super::document::{EquationTag, PreparedFormula};
use super::error::{MathError, MathErrorCode};
use super::spoken::spoken_text;
use crate::cache::{CacheKey, CacheWeight, DisplayMode, digest};
use crate::task::{
    LogicalSize, RenderDiagnostic, RendererKind, TaskFailure, TaskOutput, ThemeRevision,
};

/// Version of the bundled math fonts and metrics (RaTeX 0.1.16 KaTeX fonts);
/// part of every math cache key.
pub const MATH_FONT_VERSION: u32 = 116;

/// Presentation options for math.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MathRenderOptions {
    /// Pixels per em; the default matches the body text size.
    pub font_size: f32,
    /// Text color from the theme, linear RGBA in `0.0..=1.0`.
    pub color: [f32; 4],
}

impl Default for MathRenderOptions {
    fn default() -> Self {
        Self {
            font_size: 16.0,
            color: [0.0, 0.0, 0.0, 1.0],
        }
    }
}

/// A typeset box: vector display list plus an SVG of it.
///
/// Coordinates of [`MathBox::list`] are in em with y downward; the baseline
/// is at `y = height`. Multiply by the font size for pixels.
#[derive(Debug, Clone)]
pub struct MathBox {
    /// Vector display list (glyphs reference KaTeX fonts by name and code point).
    pub list: DisplayList,
    /// Self-contained SVG (glyph outlines embedded) at the options' font size,
    /// without padding; used for GPUI image drawing, export and copy-as-image.
    pub svg: Arc<str>,
}

impl MathBox {
    /// Width in em.
    #[must_use]
    pub fn width(&self) -> f64 {
        self.list.width
    }

    /// Height above the baseline in em.
    #[must_use]
    pub fn height(&self) -> f64 {
        self.list.height
    }

    /// Depth below the baseline in em.
    #[must_use]
    pub fn depth(&self) -> f64 {
        self.list.depth
    }

    /// Logical size in em.
    #[must_use]
    pub fn size(&self) -> LogicalSize {
        LogicalSize {
            width: self.list.width,
            height: self.list.height,
            depth: self.list.depth,
        }
    }

    fn weight(&self) -> usize {
        self.svg.len()
            + self.list.items.len() * std::mem::size_of::<DisplayItem>()
            + self
                .list
                .items
                .iter()
                .map(|i| match i {
                    DisplayItem::GlyphPath { font, .. } => font.len(),
                    DisplayItem::Path { commands, .. } => {
                        commands.len() * std::mem::size_of::<ratex_types::PathCommand>()
                    }
                    _ => 0,
                })
                .sum::<usize>()
    }
}

/// A rendered formula.
#[derive(Debug, Clone)]
pub struct MathRender {
    /// Inline: aligned on the baseline. Display: centered in the block.
    pub display: bool,
    /// The formula.
    pub formula: MathBox,
    /// The separately placed number / tag (display math only).
    pub tag: Option<(EquationTag, MathBox)>,
    /// Spoken text derived from the TeX source, for assistive technology and
    /// export descriptions.
    pub spoken: String,
    /// Non-fatal diagnostics from preparation.
    pub diagnostics: Vec<RenderDiagnostic>,
}

impl CacheWeight for MathRender {
    fn weight(&self) -> usize {
        std::mem::size_of::<Self>()
            + self.formula.weight()
            + self
                .tag
                .as_ref()
                .map_or(0, |(t, b)| t.text.len() + b.weight())
            + self.spoken.len()
    }
}

impl PreparedFormula {
    /// Cache key: TeX, display mode, macro environment, numbering environment,
    /// font size and font version, theme revision.
    #[must_use]
    pub fn cache_key(&self, options: &MathRenderOptions, theme: ThemeRevision) -> CacheKey {
        CacheKey {
            kind: RendererKind::Math,
            input: Arc::clone(&self.source),
            options: digest(&(
                self.macro_digest,
                options.font_size.to_bits(),
                options.color.map(f32::to_bits),
            )),
            font_metrics_version: MATH_FONT_VERSION,
            theme_revision: theme,
            display_mode: if self.display {
                DisplayMode::Block
            } else {
                DisplayMode::Inline
            },
            numbering: Some(self.numbering_digest),
            image: None,
        }
    }
}

fn typeset(
    tex: &str,
    style: MathStyle,
    options: &MathRenderOptions,
) -> Result<MathBox, TypesetError> {
    let nodes = ratex_parser::Parser::new(tex)
        .parse()
        .map_err(TypesetError::Parse)?;
    let [r, g, b, a] = options.color;
    let layout_options = LayoutOptions::default()
        .with_style(style)
        .with_color(Color::new(r, g, b, a));
    let root = ratex_layout::layout(&nodes, &layout_options);
    ratex_layout::validate_layout(&root).map_err(TypesetError::Limit)?;
    let list = ratex_layout::to_display_list(&root);
    let svg = ratex_svg::render_to_svg(
        &list,
        &SvgOptions {
            font_size: f64::from(options.font_size),
            padding: 0.0,
            stroke_width: 1.0,
            embed_glyphs: true,
            font_dir: String::new(),
        },
    );
    Ok(MathBox {
        list,
        svg: Arc::from(svg),
    })
}

enum TypesetError {
    Parse(ratex_parser::ParseError),
    Limit(String),
}

/// Renders a prepared formula. Pure and thread-safe: run it on a background
/// executor and commit through the scheduler.
///
/// # Errors
///
/// Returns a [`MathError`] with the exact source range for syntax errors,
/// over-long input, xypic, multiple tags or layout limits.
pub fn render_formula(
    formula: &PreparedFormula,
    options: &MathRenderOptions,
) -> Result<MathRender, MathError> {
    if let Some(e) = &formula.error {
        return Err(e.clone());
    }
    let src = &*formula.source;
    let style = if formula.display {
        MathStyle::Display
    } else {
        MathStyle::Text
    };
    let body = typeset(&formula.render_tex, style, options).map_err(|e| match e {
        TypesetError::Parse(p) => {
            let (range, message) = match &p.loc {
                Some(loc) => match (
                    formula.map_to_source(loc.start),
                    formula.map_to_source(loc.end),
                ) {
                    (Some(s), Some(e)) => (s..e.max(s), p.message.clone()),
                    _ => (
                        0..0,
                        format!("in a macro defined earlier in the document: {}", p.message),
                    ),
                },
                None => (0..src.len(), p.message.clone()),
            };
            MathError::at(MathErrorCode::Parse, message, src, range)
        }
        TypesetError::Limit(m) => MathError::at(MathErrorCode::LayoutLimit, m, src, 0..src.len()),
    })?;
    let tag = match &formula.tag {
        Some(t) => {
            let text = t.display_text();
            let tex = format!("\\text{{{text}}}");
            let rendered = typeset(&tex, MathStyle::Text, options).map_err(|e| {
                let message = match e {
                    TypesetError::Parse(p) => format!("in \\tag: {}", p.message),
                    TypesetError::Limit(m) => m,
                };
                MathError::at(MathErrorCode::Parse, message, src, 0..src.len())
            })?;
            Some((t.clone(), rendered))
        }
        None => None,
    };
    let mut spoken = spoken_text(src);
    if let Some((t, _)) = &tag {
        spoken.push_str(", equation ");
        spoken.push_str(&t.display_text());
    }
    Ok(MathRender {
        display: formula.display,
        formula: body,
        tag,
        spoken,
        diagnostics: formula.diagnostics.clone(),
    })
}

/// [`render_formula`] shaped as a scheduler task outcome.
///
/// # Errors
///
/// A [`TaskFailure`] carrying the error diagnostic.
pub fn render_task(
    formula: &PreparedFormula,
    options: &MathRenderOptions,
) -> Result<TaskOutput<MathRender>, TaskFailure> {
    match render_formula(formula, options) {
        Ok(r) => {
            let size = r.formula.size();
            let diagnostics = r.diagnostics.clone();
            let mut out = TaskOutput::new(r, size);
            out.diagnostics = diagnostics;
            out.dependencies.clone_from(&formula.dependencies);
            Ok(out)
        }
        Err(e) => Err(TaskFailure {
            diagnostics: std::iter::once(e.to_diagnostic())
                .chain(formula.diagnostics.iter().cloned())
                .collect(),
            resources: Vec::new(),
        }),
    }
}
