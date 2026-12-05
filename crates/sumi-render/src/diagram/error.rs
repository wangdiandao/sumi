//! Structured diagram errors (`docs/design/rendering.md#error-presentation`).

/// Location of a syntax error in the diagram source.
///
/// Offsets are zero-based Unicode scalar values into the fence content
/// (half-open `start..end`); `line` and `column` are one-based, `column`
/// counted in Unicode scalar values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceLocation {
    /// Start offset (inclusive).
    pub start: usize,
    /// End offset (exclusive); equal to `start` for a point.
    pub end: usize,
    /// One-based line of `start`.
    pub line: usize,
    /// One-based column of `start`.
    pub column: usize,
}

impl SourceLocation {
    /// Builds a location from a byte range of `source`; out-of-range or
    /// non-boundary offsets are clamped to the nearest preceding boundary.
    #[must_use]
    pub fn from_byte_range(source: &str, start: usize, end: usize) -> Self {
        let clamp = |mut i: usize| {
            i = i.min(source.len());
            while !source.is_char_boundary(i) {
                i -= 1;
            }
            i
        };
        let (start, end) = (clamp(start), clamp(end.max(start)));
        let before = &source[..start];
        let line = before.matches('\n').count() + 1;
        let line_start = before.rfind('\n').map_or(0, |i| i + 1);
        let column = source[line_start..start].chars().count() + 1;
        let start_chars = before.chars().count();
        Self {
            start: start_chars,
            end: start_chars + source[start..end].chars().count(),
            line,
            column,
        }
    }

    /// The location of a whole line (one-based `line`) of `source`.
    #[must_use]
    pub fn line(source: &str, line: usize) -> Self {
        let mut offset = 0;
        for (index, text) in source.split('\n').enumerate() {
            if index + 1 == line {
                let text = text.strip_suffix('\r').unwrap_or(text);
                return Self::from_byte_range(source, offset, offset + text.len());
            }
            offset += text.len() + 1;
        }
        Self::from_byte_range(source, source.len(), source.len())
    }
}

/// Why a diagram could not be rendered.
///
/// Every error keeps the source text untouched; the caller shows it inside
/// the diagram block and may keep the last successful result marked stale.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DiagramError {
    /// The source does not parse.
    #[error("{message}")]
    Syntax {
        /// Short, single-line diagnostic.
        message: String,
        /// Where the error is, when known.
        location: Option<SourceLocation>,
    },
    /// The Mermaid diagram type is not recognized or not supported; it is
    /// never drawn as another type.
    #[error("{message}")]
    UnknownType {
        /// Short diagnostic naming the type when known.
        message: String,
    },
    /// The source or the diagram exceeds a resource budget.
    #[error("diagram exceeds the {limit} limit ({actual} > {maximum})")]
    TooLarge {
        /// Stable limit identifier.
        limit: &'static str,
        /// Observed amount.
        actual: u64,
        /// Allowed maximum.
        maximum: u64,
    },
    /// The render did not finish within the time budget.
    #[error("diagram rendering timed out")]
    Timeout,
    /// The render was cancelled by its owner.
    #[error("diagram rendering was cancelled")]
    Cancelled,
    /// Unexpected renderer failure.
    #[error("diagram rendering failed: {0}")]
    Internal(String),
}
