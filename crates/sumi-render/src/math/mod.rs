//! Math design (`docs/design/rendering.md#math-design`).
//!
//! RaTeX provides KaTeX-compatible layout and SVG; Sumi adds automatic
//! numbering, `\label` / `\ref` / `\eqref` / `\tag` / `\notag`, document-level
//! macros, the alias table and the physics macro set
//! ([A3](../../../../docs/architecture.md#a3)).
//!
//! Flow: collect the document's formulas → [`prepare_document`] →
//! for each node that [`MathPlan::affected_since`] reports, look up
//! [`PreparedFormula::cache_key`] in the presentation cache, else schedule a
//! task whose worker calls [`render_task`].

mod batch;
mod document;
mod error;
mod macros;
mod render;
mod scan;
mod spoken;

pub use batch::{
    BatchStep, FORMULAS_PER_SLICE, INITIAL_SYNC_LIMIT, MATH_PREVIEW_DEBOUNCE, MathBatch,
    YIELD_BEFORE_ABOVE, split_initial,
};
pub use document::{
    EquationTag, LabelTarget, MathPlan, MathSettings, MathSource, NumberingMode, PreparedFormula,
    label_anchor, prepare_document,
};
pub use error::{MAX_FORMULA_CHARS, MathError, MathErrorCode, warning};
pub use macros::{ALIAS_TABLE, PHYSICS_MACROS, PHYSICS_REDEFINED};
pub use ratex_types::{Color, DisplayItem, DisplayList, PathCommand};
pub use render::{
    MATH_FONT_VERSION, MathBox, MathRender, MathRenderOptions, render_formula, render_task,
};
pub use spoken::spoken_text;
