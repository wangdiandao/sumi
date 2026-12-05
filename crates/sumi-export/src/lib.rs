//! Export, printing and format conversion for Sumi
//! (`docs/design/export.md`, `docs/architecture.md#export-pipeline`).
//!
//! Zero GPUI; everything reads a frozen [`ExportSnapshot`] and is
//! synchronous with a [`CancelToken`] — the application runs the calls on a
//! background executor after the export barrier.
//!
//! - [`profile`]: export profiles, global export options, templates,
//!   validation and normalization (`docs/design/export.md#profile-fields`).
//! - [`html`]: themed HTML and HTML without styles.
//! - [`layout`]: headless paged layout with `parley` (A7).
//! - [`pdf`]: PDF with `krilla` (searchable text, bookmarks, metadata,
//!   header/footer, embedded SVG).
//! - [`raster`]: image export with `tiny-skia` / `resvg`.
//! - [`job`]: the entry points — [`job::export`], [`job::prepare_print`] /
//!   [`job::print`], [`job::after_export_command`].
//! - [`pandoc`]: Pandoc detection, native generation, export and
//!   [`pandoc::import`].
//! - [`command`]: custom export commands and after-export commands.
//! - [`write`](mod@write): atomic, never-partial target writes.

pub mod cancel;
pub mod command;
pub mod error;
pub mod html;
mod html_subset;
mod ir;
pub mod job;
pub mod layout;
mod native;
pub mod pandoc;
pub mod pdf;
pub mod profile;
pub mod raster;
pub mod snapshot;
pub mod write;

pub use cancel::CancelToken;
pub use error::ExportError;
pub use ir::ExportDiagnostic;
pub use job::{
    AfterActions, ExportEnv, ExportOutcome, External, PrintDocument, PrintStatus, PrintSubmitter,
    after_export_command, export, prepare_print, print, render_html, render_image, render_pdf,
};
pub use layout::{ExportStyle, FontSet};
pub use snapshot::{
    ExportSnapshot, FsResourceLoader, HighlightSpan, HtmlNode, MathRequest, NoRender,
    RenderProvider, Rendered, RenderedSvg, ResourceLoader, Rgba,
};

#[cfg(test)]
mod tests;
