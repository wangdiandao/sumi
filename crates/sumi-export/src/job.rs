//! The export / print entry points the application calls
//! (`docs/design/export.md#export-flow`).
//!
//! The caller runs the text-commit barrier, freezes an [`ExportSnapshot`],
//! waits for render resources, then calls one of these synchronous
//! functions on a background thread with a [`CancelToken`]. The document is
//! never modified; built-in outputs are written atomically.

use std::path::{Path, PathBuf};

use crate::cancel::CancelToken;
use crate::command::{CommandOutput, run_after_export, run_custom_export};
use crate::error::ExportError;
use crate::html::{ContentOptions, HtmlFlavor, PlainMath, build_html};
use crate::ir::ExportDiagnostic;
use crate::layout::{
    ExportStyle, FontSet, LayoutInput, PX_PER_MM, PageSetup, PagedDocument, RunningVars,
    layout_document,
};
use crate::pandoc::{PANDOC_TIMEOUT, Pandoc, PandocExport, ProcessRunner};
use crate::pdf::{PdfDate, PdfMetadata, write_pdf};
use crate::profile::{
    ExportProfile, ExportSettings, HtmlOptions, HtmlPlainOptions, ImageFontSize, ImageOptions,
    PdfOptions, ProfileFormat,
};
use crate::raster::{RasterFormat, encode, rasterize};
use crate::snapshot::{ExportSnapshot, RenderProvider, ResourceLoader};
use crate::write::write_atomic;

/// Everything an export needs besides the snapshot and the profile.
#[derive(Clone, Copy)]
pub struct ExportEnv<'a> {
    /// Render results prepared at the export barrier.
    pub provider: &'a dyn RenderProvider,
    /// Image loader for PDF / image export.
    pub loader: &'a dyn ResourceLoader,
    /// Tokens of the export theme for the paged layout.
    pub style: &'a ExportStyle,
    /// CSS compiled from the export theme for themed HTML.
    pub theme_css: &'a str,
    /// Fonts for the paged layout.
    pub fonts: &'a FontSet,
    /// Content options (Preferences).
    pub content: ContentOptions,
    /// Math in unstyled HTML (Preferences).
    pub plain_math: PlainMath,
    /// Value of `${today}` (caller's clock and locale).
    pub today: &'a str,
    /// PDF creation date; `None` for byte-stable output.
    pub created: Option<PdfDate>,
    /// "Read and override export settings from YAML front matter".
    pub read_yaml_overrides: bool,
}

impl std::fmt::Debug for ExportEnv<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExportEnv")
            .field("content", &self.content)
            .field("plain_math", &self.plain_math)
            .field("read_yaml_overrides", &self.read_yaml_overrides)
            .finish_non_exhaustive()
    }
}

/// External tools for Pandoc and custom-command profiles.
#[derive(Clone, Copy)]
pub struct External<'a> {
    /// Process runner.
    pub runner: &'a dyn ProcessRunner,
    /// Detected Pandoc (`None` when not installed: Pandoc profiles fail
    /// with [`ExportError::PandocMissing`] so the UI prompts to install).
    pub pandoc: Option<&'a Pandoc>,
}

impl std::fmt::Debug for External<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("External")
            .field("pandoc", &self.pandoc)
            .finish_non_exhaustive()
    }
}

/// What the UI does after a successful export.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AfterActions {
    /// Reveal the target in the file manager.
    pub open_location: bool,
    /// Open the target with the default application.
    pub open_file: bool,
    /// Show the output of the after-export / custom command.
    pub show_command_output: bool,
}

/// A successful export.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportOutcome {
    /// The target written (empty for custom commands without a target).
    pub target: PathBuf,
    /// Render problems exported as placeholders.
    pub diagnostics: Vec<ExportDiagnostic>,
    /// Converter / custom command output.
    pub stdout: String,
    /// Converter / custom command error output (warnings).
    pub stderr: String,
    /// Actions for the UI.
    pub after: AfterActions,
}

fn mm(v: f32) -> f32 {
    v * PX_PER_MM
}

/// The PDF profile after the optional YAML override.
#[must_use]
pub fn effective_pdf(opts: &PdfOptions, snapshot: &ExportSnapshot, yaml: bool) -> PdfOptions {
    let mut o = opts.clone();
    if yaml {
        o.apply_yaml(&snapshot.file_settings().export);
    }
    o
}

fn running_vars(snapshot: &ExportSnapshot, opts: &PdfOptions, today: &str) -> RunningVars {
    RunningVars {
        title: snapshot.title(),
        author: snapshot
            .author()
            .map(str::to_owned)
            .unwrap_or_else(|| opts.author.trim().to_owned()),
        today: today.to_owned(),
    }
}

/// Lays out the PDF pages (shared by PDF export and printing).
///
/// # Errors
///
/// [`ExportError::Cancelled`].
pub fn layout_pdf(
    snapshot: &ExportSnapshot,
    opts: &PdfOptions,
    env: &ExportEnv<'_>,
    cancel: &CancelToken,
) -> Result<PagedDocument, ExportError> {
    let opts = effective_pdf(opts, snapshot, env.read_yaml_overrides);
    let (w, h) = opts.paper.size_mm();
    let (t, b, l, r) = opts.margins.mm();
    let setup = PageSetup {
        width: mm(w),
        height: Some(mm(h)),
        margins: (mm(t), mm(b), mm(l), mm(r)),
        header: opts.header.clone(),
        footer: opts.footer.clone(),
        page_break_top_level: opts.page_break_top_level,
    };
    let input = LayoutInput {
        snapshot,
        provider: env.provider,
        loader: env.loader,
        style: env.style,
        fonts: env.fonts,
        content: env.content,
        append_html: &opts.append_html,
    };
    layout_document(
        &input,
        &setup,
        &running_vars(snapshot, &opts, env.today),
        cancel,
    )
}

/// Renders the PDF bytes.
///
/// # Errors
///
/// [`ExportError::Cancelled`], [`ExportError::Pdf`].
pub fn render_pdf(
    snapshot: &ExportSnapshot,
    opts: &PdfOptions,
    env: &ExportEnv<'_>,
    cancel: &CancelToken,
) -> Result<(Vec<u8>, Vec<ExportDiagnostic>), ExportError> {
    let paged = layout_pdf(snapshot, opts, env, cancel)?;
    cancel.check()?;
    let eff = effective_pdf(opts, snapshot, env.read_yaml_overrides);
    let vars = running_vars(snapshot, &eff, env.today);
    let meta = PdfMetadata {
        title: vars.title,
        author: (!vars.author.is_empty()).then_some(vars.author),
        created: env.created,
    };
    let bytes = write_pdf(&paged, &meta)?;
    Ok((bytes, paged.diagnostics))
}

/// Renders themed or unstyled HTML.
#[must_use]
pub fn render_html(
    snapshot: &ExportSnapshot,
    flavor: &ProfileFormat,
    env: &ExportEnv<'_>,
) -> Option<(String, Vec<ExportDiagnostic>)> {
    let fm = &snapshot.file_settings().export;
    let out = match flavor {
        ProfileFormat::Html(o) => {
            let mut o: HtmlOptions = o.clone();
            if env.read_yaml_overrides {
                o.apply_yaml(fm);
            }
            build_html(
                snapshot,
                HtmlFlavor::Themed {
                    options: &o,
                    theme_css: env.theme_css,
                },
                env.provider,
                env.content,
            )
        }
        ProfileFormat::HtmlPlain(o) => {
            let mut o: HtmlPlainOptions = o.clone();
            if env.read_yaml_overrides {
                o.apply_yaml(fm);
            }
            build_html(
                snapshot,
                HtmlFlavor::Plain {
                    options: &o,
                    math: env.plain_math,
                },
                env.provider,
                env.content,
            )
        }
        _ => return None,
    };
    Some((out.html, out.diagnostics))
}

/// An encoded image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageOutput {
    /// Encoded bytes.
    pub bytes: Vec<u8>,
    /// Pixel width.
    pub width: u32,
    /// Pixel height.
    pub height: u32,
    /// Render problems.
    pub diagnostics: Vec<ExportDiagnostic>,
}

/// Renders the image export: the paged layout as one long page at the
/// profile's width, font size and pixel ratio (V46).
///
/// # Errors
///
/// [`ExportError::Cancelled`], [`ExportError::Image`].
pub fn render_image(
    snapshot: &ExportSnapshot,
    opts: &ImageOptions,
    env: &ExportEnv<'_>,
    format: RasterFormat,
    cancel: &CancelToken,
) -> Result<ImageOutput, ExportError> {
    let mut style = env.style.clone();
    if let ImageFontSize::Custom(px) = opts.font_size {
        style.font_size = px;
    }
    let pad = style.font_size;
    let setup = PageSetup {
        width: opts.width as f32,
        height: None,
        margins: (pad, pad, pad, pad),
        header: String::new(),
        footer: String::new(),
        page_break_top_level: false,
    };
    let input = LayoutInput {
        snapshot,
        provider: env.provider,
        loader: env.loader,
        style: &style,
        fonts: env.fonts,
        content: env.content,
        append_html: "",
    };
    let paged = layout_document(&input, &setup, &RunningVars::default(), cancel)?;
    cancel.check()?;
    let pix = rasterize(&paged, 0, opts.quality.pixel_ratio())?;
    cancel.check()?;
    let bytes = encode(&pix, format)?;
    Ok(ImageOutput {
        bytes,
        width: pix.width(),
        height: pix.height(),
        diagnostics: paged.diagnostics,
    })
}

/// Exports `snapshot` with `profile` to `target`.
///
/// `target` is required for every profile except custom commands with no
/// save dialog. After success, call [`ExportSettings::record_export`] for
/// "Export with Previous Settings" and [`after_export_command`] when the
/// profile has a command.
///
/// # Errors
///
/// Every [`ExportError`]; on error the existing target is untouched.
pub fn export(
    snapshot: &ExportSnapshot,
    profile: &ExportProfile,
    settings: &ExportSettings,
    env: &ExportEnv<'_>,
    external: &External<'_>,
    target: Option<&Path>,
    cancel: &CancelToken,
) -> Result<ExportOutcome, ExportError> {
    cancel.check()?;
    let need_target = || target.ok_or_else(|| ExportError::InvalidProfile("target".into()));
    let mut stdout = String::new();
    let mut stderr = String::new();
    let (written, diagnostics) = match &profile.format {
        ProfileFormat::Pdf(o) => {
            let t = need_target()?;
            let (bytes, d) = render_pdf(snapshot, o, env, cancel)?;
            (write_atomic(t, &bytes, cancel)?, d)
        }
        f @ (ProfileFormat::Html(_) | ProfileFormat::HtmlPlain(_)) => {
            let t = need_target()?;
            let (html, d) = render_html(snapshot, f, env)
                .ok_or_else(|| ExportError::InvalidProfile("format".into()))?;
            (write_atomic(t, html.as_bytes(), cancel)?, d)
        }
        ProfileFormat::Image(o) => {
            let t = need_target()?;
            let format = RasterFormat::from_extension(t.extension().and_then(|e| e.to_str()));
            let img = render_image(snapshot, o, env, format, cancel)?;
            (write_atomic(t, &img.bytes, cancel)?, img.diagnostics)
        }
        ProfileFormat::Pandoc(o) => {
            let pandoc = external.pandoc.ok_or(ExportError::PandocMissing)?;
            let t = need_target()?;
            let out = crate::pandoc::export(
                &PandocExport {
                    pandoc,
                    options: o,
                    snapshot,
                    preserve_single_newline: env.content.preserve_single_newline,
                    target: t,
                    timeout: PANDOC_TIMEOUT,
                },
                external.runner,
                cancel,
            )?;
            stdout = out.stdout;
            stderr = out.stderr;
            (out.target, Vec::new())
        }
        ProfileFormat::Custom(o) => {
            let out = run_custom_export(o, snapshot, target, external.runner, cancel)?;
            stdout = out.stdout;
            stderr = out.stderr;
            (out.target, Vec::new())
        }
    };
    Ok(ExportOutcome {
        target: written,
        diagnostics,
        stdout,
        stderr,
        after: AfterActions {
            open_location: profile
                .after
                .open_location(settings.open_location_after_export),
            open_file: profile.after.open_file,
            show_command_output: profile.after.show_command_output,
        },
    })
}

/// Runs the profile's after-export command, if any (X07).
///
/// # Errors
///
/// See [`run_after_export`].
pub fn after_export_command(
    profile: &ExportProfile,
    outcome: &ExportOutcome,
    snapshot: &ExportSnapshot,
    runner: &dyn ProcessRunner,
    cancel: &CancelToken,
) -> Result<Option<CommandOutput>, ExportError> {
    let cmd = profile.after.run_command.trim();
    if cmd.is_empty() {
        return Ok(None);
    }
    run_after_export(cmd, &outcome.target, snapshot.path(), runner, cancel).map(Some)
}

/// Status of a print request (`docs/design/export.md#printing`, X10).
///
/// There is deliberately no "printed" state: once the document is handed
/// to the operating system the application cannot know whether paper came
/// out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrintStatus {
    /// The PDF was handed to the platform print service / dialog.
    HandedToSystem,
    /// The user cancelled the system print dialog.
    Cancelled,
}

/// Submits a print PDF to the platform print service (implemented by the
/// host layer).
pub trait PrintSubmitter {
    /// Hands `pdf` to the system print dialog / service.
    ///
    /// # Errors
    ///
    /// A message for the user when submission failed.
    fn submit(&self, pdf: &Path, title: &str) -> Result<PrintStatus, String>;
}

/// A print job's PDF in a temporary file (removed on drop).
#[derive(Debug)]
pub struct PrintDocument {
    /// The temporary PDF.
    pub path: tempfile::TempPath,
    /// Page count.
    pub pages: usize,
    /// Render problems.
    pub diagnostics: Vec<ExportDiagnostic>,
    /// Document title.
    pub title: String,
}

/// Generates the printing PDF: the same paged layout as PDF export, using
/// the current theme's tokens (`style` in `env`) and the given page options.
///
/// # Errors
///
/// [`ExportError::Cancelled`], [`ExportError::Pdf`], [`ExportError::Write`].
pub fn prepare_print(
    snapshot: &ExportSnapshot,
    opts: &PdfOptions,
    env: &ExportEnv<'_>,
    cancel: &CancelToken,
) -> Result<PrintDocument, ExportError> {
    let paged = layout_pdf(snapshot, opts, env, cancel)?;
    let eff = effective_pdf(opts, snapshot, env.read_yaml_overrides);
    let vars = running_vars(snapshot, &eff, env.today);
    let bytes = write_pdf(
        &paged,
        &PdfMetadata {
            title: vars.title.clone(),
            author: (!vars.author.is_empty()).then_some(vars.author),
            created: env.created,
        },
    )?;
    cancel.check()?;
    let mut f = tempfile::Builder::new()
        .prefix("sumi-print-")
        .suffix(".pdf")
        .tempfile()
        .map_err(|e| ExportError::Write {
            path: std::env::temp_dir(),
            source: e,
        })?;
    std::io::Write::write_all(&mut f, &bytes)
        .and_then(|()| f.as_file().sync_all())
        .map_err(|e| ExportError::Write {
            path: f.path().to_path_buf(),
            source: e,
        })?;
    Ok(PrintDocument {
        path: f.into_temp_path(),
        pages: paged.pages.len(),
        diagnostics: paged.diagnostics,
        title: vars.title,
    })
}

/// Prints: prepares the PDF and hands it to `submitter`.
///
/// # Errors
///
/// Preparation errors, or [`ExportError::CommandFailed`] with the
/// submitter's message.
pub fn print(
    snapshot: &ExportSnapshot,
    opts: &PdfOptions,
    env: &ExportEnv<'_>,
    submitter: &dyn PrintSubmitter,
    cancel: &CancelToken,
) -> Result<PrintStatus, ExportError> {
    let doc = prepare_print(snapshot, opts, env, cancel)?;
    cancel.check()?;
    submitter
        .submit(&doc.path, &doc.title)
        .map_err(|e| ExportError::CommandFailed {
            code: None,
            stderr: e,
            stdout: String::new(),
        })
}
