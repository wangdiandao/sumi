//! Derived rendering for Sumi (`docs/architecture.md`, `sumi-render` row).
//!
//! Zero GPUI: this crate turns document content into presentation data —
//! the HTML safe-subset element tree, resolved image paths, code-highlighting
//! token ranges — and holds no views. `sumi-editor` turns the results into
//! GPUI elements; export reuses them from a frozen snapshot.

pub mod code;
pub mod command;
pub mod diagram;
pub mod html;
pub mod image;
pub mod url;
