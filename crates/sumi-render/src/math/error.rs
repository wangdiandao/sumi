//! Math errors (`docs/design/rendering.md#errors-export`).

use std::fmt;
use std::ops::Range;

use crate::task::{DiagnosticSeverity, RenderDiagnostic};

/// Single-formula input limit in characters
/// (`docs/design/rendering.md#supported-capabilities`).
pub const MAX_FORMULA_CHARS: usize = 10 * 1024;

/// Stable math error codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MathErrorCode {
    /// TeX syntax error or undefined command.
    Parse,
    /// More than [`MAX_FORMULA_CHARS`] characters.
    InputTooLong,
    /// xypic commutative diagrams are not supported ([A3](../../../../docs/architecture.md#a3)).
    XypicUnsupported,
    /// More than one `\tag` on one equation line.
    MultipleTags,
    /// The layout exceeds the renderer's output limits.
    LayoutLimit,
}

impl MathErrorCode {
    /// Stable code, also the localization key suffix.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Parse => "math.parse",
            Self::InputTooLong => "math.input_too_long",
            Self::XypicUnsupported => "math.xypic_unsupported",
            Self::MultipleTags => "math.multiple_tags",
            Self::LayoutLimit => "math.layout_limit",
        }
    }
}

impl fmt::Display for MathErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Stable math warning codes.
pub mod warning {
    /// The same `\label` is defined again; the first definition wins.
    pub const DUPLICATE_LABEL: &str = "math.duplicate_label";
    /// `\ref` / `\eqref` to an unknown label, or to an unnumbered equation.
    pub const UNDEFINED_REFERENCE: &str = "math.undefined_reference";
}

/// A formula that could not be rendered. The TeX source is never modified.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{code} at {line}:{column}: {message}")]
pub struct MathError {
    /// Code.
    pub code: MathErrorCode,
    /// Detail from the renderer.
    pub message: String,
    /// Range in the formula source, in Unicode scalar offsets.
    pub range: Range<usize>,
    /// 1-based line of `range.start`.
    pub line: usize,
    /// 1-based column (scalars) of `range.start`.
    pub column: usize,
}

impl MathError {
    pub(crate) fn at(code: MathErrorCode, message: String, src: &str, bytes: Range<usize>) -> Self {
        let range = scalar_range(src, bytes);
        let (line, column) = line_column(src, range.start);
        Self {
            code,
            message,
            range,
            line,
            column,
        }
    }

    /// As a block diagnostic.
    #[must_use]
    pub fn to_diagnostic(&self) -> RenderDiagnostic {
        RenderDiagnostic {
            severity: DiagnosticSeverity::Error,
            code: self.code.as_str(),
            message: self.message.clone(),
            range: Some(self.range.clone()),
            line_column: Some((self.line, self.column)),
        }
    }
}

/// Converts a byte range to a scalar range (clamped to char boundaries).
pub(crate) fn scalar_range(src: &str, bytes: Range<usize>) -> Range<usize> {
    let conv = |b: usize| {
        let b = b.min(src.len());
        src.char_indices().take_while(|(i, _)| *i < b).count()
    };
    let start = conv(bytes.start);
    start..conv(bytes.end).max(start)
}

/// 1-based line and column of a scalar offset.
pub(crate) fn line_column(src: &str, scalar: usize) -> (usize, usize) {
    let mut line = 1;
    let mut column = 1;
    for c in src.chars().take(scalar) {
        if c == '\n' {
            line += 1;
            column = 1;
        } else {
            column += 1;
        }
    }
    (line, column)
}

pub(crate) fn warning_at(
    code: &'static str,
    message: String,
    src: &str,
    bytes: Range<usize>,
) -> RenderDiagnostic {
    let range = scalar_range(src, bytes);
    let lc = line_column(src, range.start);
    RenderDiagnostic {
        severity: DiagnosticSeverity::Warning,
        code,
        message,
        range: Some(range),
        line_column: Some(lc),
    }
}
