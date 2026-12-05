//! Diagrams (`docs/design/rendering.md#diagram-design`).
//!
//! Three fence languages are rendered to sanitized SVG:
//!
//! - `mermaid`: parsed, laid out and drawn by `merman` (Mermaid 11.x syntax,
//!   [A4](../../../../docs/architecture.md#a4)); only the diagram families listed in
//!   the specification are compiled in, so any other type is reported as
//!   [`DiagramError::UnknownType`] instead of being drawn as something else.
//! - `flow`: a native port of the flowchart.js syntax ([`flow`]).
//! - `sequence`: a native port of the js-sequence-diagrams syntax with the
//!   `simple` and `hand` themes ([`sequence`]).
//!
//! [`render_diagram`] is a pure synchronous function: the same input, options
//! and budget always produce the same SVG bytes. Scheduling, debouncing,
//! caching and commit checks belong to the caller; the caller keeps a clone of
//! the [`DiagramCancel`] handle and calls [`DiagramCancel::cancel`] to stop a
//! running render at its next checkpoint.

mod error;
pub mod flow;
mod geometry;
mod mermaid;
mod sanitize;
pub mod sequence;

use std::fmt;
use std::time::{Duration, Instant};

pub use error::{DiagramError, SourceLocation};
pub use sanitize::sanitize_svg;

/// The diagram fence languages (`docs/design/rendering.md#syntax-entry-points-supported-set`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DiagramLanguage {
    /// `mermaid`: Mermaid text diagrams.
    Mermaid,
    /// `flow`: flowchart.js flow descriptions.
    Flow,
    /// `sequence`: js-sequence-diagrams sequence descriptions.
    Sequence,
}

impl DiagramLanguage {
    /// All diagram languages.
    pub const ALL: [Self; 3] = [Self::Mermaid, Self::Flow, Self::Sequence];

    /// Maps a code-fence info string to a diagram language.
    ///
    /// Only the first word counts and the comparison is ASCII
    /// case-insensitive, so `Mermaid`, `FLOW` and `sequence title=x` all
    /// match. Whether the diagram feature is enabled is the caller's
    /// decision: when it is off these fences stay ordinary code blocks.
    #[must_use]
    pub fn from_fence_info(info: &str) -> Option<Self> {
        let word = info.split_whitespace().next()?;
        Self::ALL
            .into_iter()
            .find(|language| word.eq_ignore_ascii_case(language.as_str()))
    }

    /// The canonical lower-case fence identifier.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Mermaid => "mermaid",
            Self::Flow => "flow",
            Self::Sequence => "sequence",
        }
    }
}

impl fmt::Display for DiagramLanguage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Presentation options for one render, derived from the current (or the
/// export) theme (`docs/design/rendering.md#layout-theme`).
///
/// Options change presentation only; they never change the source text.
#[derive(Debug, Clone, PartialEq)]
pub struct DiagramOptions {
    /// The theme's `diagram.*` tokens.
    pub tokens: sumi_theme::Diagram,
    /// Whether the surrounding theme is dark; selects the native ports'
    /// light-on-dark palette.
    pub dark: bool,
    /// CSS font-family list used by the `flow` and `sequence` ports.
    pub font_family: String,
    /// Font size in pixels used by the `flow` and `sequence` ports.
    pub font_size: f64,
    /// Identifier that keeps marker and style ids unique when several
    /// diagrams share one document (HTML export). `None` uses a fixed id.
    pub diagram_id: Option<String>,
}

impl DiagramOptions {
    /// Default font size of the native ports, in pixels.
    pub const DEFAULT_FONT_SIZE: f64 = 14.0;

    /// Options taken from a resolved theme.
    #[must_use]
    pub fn from_theme(theme: &sumi_theme::Theme) -> Self {
        Self {
            tokens: theme.diagram.clone(),
            dark: theme.is_dark(),
            font_family: css_font_family(&theme.fonts.body),
            font_size: Self::DEFAULT_FONT_SIZE,
            diagram_id: None,
        }
    }
}

impl Default for DiagramOptions {
    fn default() -> Self {
        Self {
            tokens: sumi_theme::Diagram {
                mermaid_theme: sumi_theme::MermaidTheme::Default,
                mermaid_sequence_numbers: false,
                mermaid_flowchart_curve: "basis".into(),
                mermaid_gantt: std::collections::BTreeMap::new(),
                sequence_theme: sumi_theme::SequenceTheme::Simple,
            },
            dark: false,
            font_family: "sans-serif".into(),
            font_size: Self::DEFAULT_FONT_SIZE,
            diagram_id: None,
        }
    }
}

fn css_font_family(families: &[String]) -> String {
    let mut out = families
        .iter()
        .map(|f| f.trim())
        .filter(|f| !f.is_empty())
        .map(|f| {
            if f.contains(' ') {
                format!("'{}'", f.replace(['\'', '"', ';', '<', '>', '&'], ""))
            } else {
                f.replace(['\'', '"', ';', '<', '>', '&'], "")
            }
        })
        .collect::<Vec<_>>();
    out.push("sans-serif".into());
    out.join(", ")
}

/// Resource budget for one render (`docs/design/rendering.md#resource-budget-errors`).
///
/// Exceeding a limit is an explicit error; the source text is never touched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiagramBudget {
    /// Maximum source length in Unicode scalar values.
    pub max_source_chars: usize,
    /// Maximum number of nodes / participants plus edges / messages / notes
    /// in a `flow` or `sequence` diagram.
    pub max_elements: usize,
    /// Wall-clock budget for one render
    /// (`docs/design/rendering.md#error-presentation`: 5 seconds by default).
    pub timeout: Duration,
}

impl DiagramBudget {
    /// Default source limit: Mermaid's own `maxTextSize`.
    pub const DEFAULT_MAX_SOURCE_CHARS: usize = 50_000;
    /// Default element limit of the native ports.
    pub const DEFAULT_MAX_ELEMENTS: usize = 2_000;
    /// Default single-node render timeout.
    pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(5);
}

impl Default for DiagramBudget {
    fn default() -> Self {
        Self {
            max_source_chars: Self::DEFAULT_MAX_SOURCE_CHARS,
            max_elements: Self::DEFAULT_MAX_ELEMENTS,
            timeout: Self::DEFAULT_TIMEOUT,
        }
    }
}

/// Cloneable cooperative cancellation handle for one render.
///
/// The task owner keeps a clone and calls [`cancel`](Self::cancel); the
/// renderer observes it at its next checkpoint and returns
/// [`DiagramError::Cancelled`]. Cancelling is idempotent.
#[derive(Debug, Clone, Default)]
pub struct DiagramCancel {
    control: merman::OperationControl,
}

impl DiagramCancel {
    /// A fresh, not yet cancelled handle.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Requests cancellation for this handle and all its clones.
    pub fn cancel(&self) {
        self.control.cancel();
    }

    /// Whether cancellation was requested.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.control.is_cancelled()
    }

    fn control(&self) -> &merman::OperationControl {
        &self.control
    }
}

/// A rendered diagram.
#[derive(Debug, Clone, PartialEq)]
pub struct RenderedDiagram {
    /// The language that produced it.
    pub language: DiagramLanguage,
    /// Sanitized, self-contained SVG document (no scripts, event handlers,
    /// external or file references).
    pub svg: String,
    /// Logical width in pixels (the SVG `viewBox` width).
    pub width: f64,
    /// Logical height in pixels (the SVG `viewBox` height).
    pub height: f64,
}

/// Checkpoint helper shared by the native ports: observes cancellation and
/// the deadline.
#[derive(Debug)]
pub(crate) struct Checkpoint<'a> {
    cancel: &'a DiagramCancel,
    deadline: Option<Instant>,
}

impl Checkpoint<'_> {
    pub(crate) fn check(&self) -> Result<(), DiagramError> {
        if self.cancel.is_cancelled() {
            return Err(DiagramError::Cancelled);
        }
        if self.deadline.is_some_and(|d| Instant::now() >= d) {
            return Err(DiagramError::Timeout);
        }
        Ok(())
    }
}

/// Renders one diagram synchronously.
///
/// The result is deterministic for the same `(language, source, options,
/// budget)`; errors keep no partial output, so the caller can keep the last
/// successful result and mark it stale.
///
/// # Errors
///
/// Returns a [`DiagramError`] for syntax errors (with the source location
/// when known), unknown Mermaid types, exceeded budgets, timeouts and
/// cancellation.
pub fn render_diagram(
    language: DiagramLanguage,
    source: &str,
    options: &DiagramOptions,
    budget: &DiagramBudget,
    cancel: &DiagramCancel,
) -> Result<RenderedDiagram, DiagramError> {
    let started = Instant::now();
    let checkpoint = Checkpoint {
        cancel,
        deadline: started.checked_add(budget.timeout),
    };
    checkpoint.check()?;
    let chars = source.chars().count();
    if chars > budget.max_source_chars {
        return Err(DiagramError::TooLarge {
            limit: "max_source_chars",
            actual: chars as u64,
            maximum: budget.max_source_chars as u64,
        });
    }
    let svg = match language {
        DiagramLanguage::Mermaid => mermaid::render(source, options, budget, cancel)?,
        DiagramLanguage::Flow => flow::render(source, options, budget, &checkpoint)?,
        DiagramLanguage::Sequence => sequence::render(source, options, budget, &checkpoint)?,
    };
    checkpoint.check()?;
    let svg = sanitize_svg(&svg);
    let (width, height) = geometry::svg_size(&svg)
        .ok_or_else(|| DiagramError::Internal("rendered SVG has no size".into()))?;
    Ok(RenderedDiagram {
        language,
        svg,
        width,
        height,
    })
}
