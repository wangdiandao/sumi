//! Derived rendering for Sumi (`docs/architecture.md#crate-responsibilities-and-boundary-rules`).
//!
//! Turns document content into GPUI-independent presentation results (SVG,
//! vector display lists, token ranges, element trees). This crate has no
//! GPUI dependency and holds no view instances; `sumi-editor` converts the
//! results into GPUI elements.

pub mod diagram;
