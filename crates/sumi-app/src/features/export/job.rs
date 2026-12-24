//! The export work that runs on the background executor
//! (`docs/design/export.md#export-flow`): everything is owned data frozen
//! at the export barrier, so the job never touches the editor or GPUI.

use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use sumi_export::command::CommandOutput;
use sumi_export::html::{ContentOptions, HtmlFlavor, PlainMath, build_html};
use sumi_export::pandoc::{PANDOC_TIMEOUT, Pandoc, SystemRunner};
use sumi_export::pdf::PdfDate;
use sumi_export::profile::{ExportProfile, ExportSettings, HtmlPlainOptions, PdfOptions};
use sumi_export::{
    CancelToken, ExportEnv, ExportError, ExportOutcome, ExportSnapshot, ExportStyle, External,
    FontSet,
};

use super::provider::{AppRenderProvider, RenderSettings, resource_loader};

/// Theme, render and content inputs shared by export and printing.
#[derive(Debug, Clone)]
pub struct JobEnv {
    /// Export theme (the profile's theme, else the current theme).
    pub theme: sumi_theme::Theme,
    /// Math, diagram and code settings for the render provider.
    pub render: RenderSettings,
    /// Content options (Preferences).
    pub content: ContentOptions,
    /// Math in HTML without styles (Preferences).
    pub plain_math: PlainMath,
    /// Container root of a TextBundle / TextPack document.
    pub resource_root: Option<PathBuf>,
    /// Value of `${today}`.
    pub today: String,
    /// PDF creation date.
    pub created: Option<PdfDate>,
    /// "Read and override export settings from YAML front matter".
    pub read_yaml_overrides: bool,
}

/// One export request.
#[derive(Debug, Clone)]
pub struct ExportJob {
    /// The frozen revision.
    pub snapshot: ExportSnapshot,
    /// The profile.
    pub profile: ExportProfile,
    /// Global export options.
    pub settings: ExportSettings,
    /// Detected Pandoc, for Pandoc profiles.
    pub pandoc: Option<Pandoc>,
    /// The target (`None` for custom commands without a save dialog).
    pub target: Option<PathBuf>,
    /// Inputs.
    pub env: JobEnv,
}

/// A finished export.
#[derive(Debug)]
pub struct JobOutput {
    /// The export result.
    pub outcome: ExportOutcome,
    /// The after-export command, when the profile has one; its failure does
    /// not undo the export.
    pub command: Option<Result<CommandOutput, ExportError>>,
}

/// Fonts for the paged layout: the fonts bundled with the themes plus the
/// system fonts (loaded once).
fn fonts() -> &'static FontSet {
    static FONTS: OnceLock<FontSet> = OnceLock::new();
    FONTS.get_or_init(|| FontSet {
        fonts: sumi_theme::BUNDLED_FONTS
            .iter()
            .map(|f| Arc::new(f.data.to_vec()))
            .collect(),
        system_fonts: true,
    })
}

/// Builds the `sumi-export` environment for `snapshot` and runs `f` with it.
fn with_env<R>(snapshot: &ExportSnapshot, env: &JobEnv, f: impl FnOnce(&ExportEnv<'_>) -> R) -> R {
    let provider = AppRenderProvider::new(snapshot, env.render.clone());
    let loader = resource_loader(snapshot, env.resource_root.as_deref());
    let style = ExportStyle::from_theme(&env.theme);
    let css = sumi_theme::export_css(&env.theme);
    f(&ExportEnv {
        provider: &provider,
        loader: &loader,
        style: &style,
        theme_css: &css,
        fonts: fonts(),
        content: env.content,
        plain_math: env.plain_math,
        today: &env.today,
        created: env.created,
        read_yaml_overrides: env.read_yaml_overrides,
    })
}

/// HTML without styles of a Markdown fragment (copy commands): the content
/// of `<body>` only.
pub fn fragment_html(snapshot: &ExportSnapshot, env: &JobEnv) -> String {
    let provider = AppRenderProvider::new(snapshot, env.render.clone());
    let html = build_html(
        snapshot,
        HtmlFlavor::Plain {
            options: &HtmlPlainOptions::default(),
            math: env.plain_math,
        },
        &provider,
        env.content,
    )
    .html;
    html.split_once("<body>")
        .and_then(|(_, rest)| rest.rsplit_once("</body>"))
        .map_or(html.as_str(), |(body, _)| body)
        .trim()
        .to_owned()
}

/// Runs an export and its after-export command.
///
/// # Errors
///
/// Every [`ExportError`] of [`sumi_export::export`]; an existing target is
/// left untouched and cancellation leaves no file.
pub fn run_export(job: &ExportJob, cancel: &CancelToken) -> Result<JobOutput, ExportError> {
    let runner = SystemRunner;
    let outcome = with_env(&job.snapshot, &job.env, |env| {
        sumi_export::export(
            &job.snapshot,
            &job.profile,
            &job.settings,
            env,
            &External {
                runner: &runner,
                pandoc: job.pandoc.as_ref(),
            },
            job.target.as_deref(),
            cancel,
        )
    })?;
    let command =
        sumi_export::after_export_command(&job.profile, &outcome, &job.snapshot, &runner, cancel)
            .transpose();
    Ok(JobOutput { outcome, command })
}

/// Detects Pandoc (configured path, `PATH`, default locations).
///
/// # Errors
///
/// [`ExportError::PandocMissing`], [`ExportError::PandocTooOld`].
pub fn detect_pandoc(
    configured: Option<&std::path::Path>,
    cancel: &CancelToken,
) -> Result<Pandoc, ExportError> {
    sumi_export::pandoc::detect(configured, &SystemRunner, cancel)
}

/// Imports `input` through Pandoc into Markdown text.
///
/// # Errors
///
/// See [`sumi_export::pandoc::import`].
pub fn run_import(
    pandoc: &Pandoc,
    input: &std::path::Path,
    cancel: &CancelToken,
) -> Result<sumi_export::pandoc::ImportOutput, ExportError> {
    sumi_export::pandoc::import(pandoc, input, None, &SystemRunner, cancel, PANDOC_TIMEOUT)
}

/// Prefix of the printing PDFs kept for the system viewer.
const PRINT_PREFIX: &str = "sumi-print-";

/// Generates the printing PDF (the PDF profile's page options with the
/// current theme) and keeps it on disk for the system viewer; printing PDFs
/// older than a day are removed first.
///
/// # Errors
///
/// See [`sumi_export::prepare_print`].
pub fn run_print(
    snapshot: &ExportSnapshot,
    opts: &PdfOptions,
    env: &JobEnv,
    cancel: &CancelToken,
) -> Result<(PathBuf, String), ExportError> {
    sweep_print_files(&std::env::temp_dir());
    let doc = with_env(snapshot, env, |e| {
        sumi_export::prepare_print(snapshot, opts, e, cancel)
    })?;
    cancel.check()?;
    let title = doc.title.clone();
    let path = doc.path.keep().map_err(|e| ExportError::Write {
        path: e.path.to_path_buf(),
        source: e.error,
    })?;
    Ok((path, title))
}

fn sweep_print_files(dir: &std::path::Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let day = std::time::Duration::from_secs(24 * 60 * 60);
    for e in entries.flatten() {
        let name = e.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with(PRINT_PREFIX) || !name.ends_with(".pdf") {
            continue;
        }
        let old = e
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age > day);
        if old {
            let _ = std::fs::remove_file(e.path());
        }
    }
}
