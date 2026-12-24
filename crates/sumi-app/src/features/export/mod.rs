//! Export, printing and import (`docs/design/export.md`,
//! `docs/design/workspace.md#import`).
//!
//! Menus and shortcuts only dispatch commands; this slice owns the flow:
//! the export barrier (the window ends IME composition first, the editing
//! surface is committed here), [`ExportSnapshot::freeze`], the target from
//! the export settings and the save dialog, the work on the background
//! executor with a [`CancelToken`], and a notification banner at the top of
//! the content viewport for progress (with Cancel), the result, render
//! diagnostics, command output and the Pandoc download notice
//! (`docs/design/interface.md#notifications-banners`,
//! `#dialogs-empty-states`).

pub mod job;
pub mod provider;

use crate::session::DocSession;
use crate::shell::state::AppState;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::*;
use job::{ExportJob, JobEnv, JobOutput};
use provider::{RenderSettings, SYNTAX_KEYS, SyntaxPalette, TokenStyle};
use rust_i18n::t;
use std::path::{Path, PathBuf};
use sumi_config::Preferences;
use sumi_editor::Editor;
use sumi_export::html::{ContentOptions, PlainMath};
use sumi_export::pdf::PdfDate;
use sumi_export::profile::{ExportProfile, ExportSettings, PdfOptions, ProfileFormat, SaveDialog};
use sumi_export::{CancelToken, ExportError, ExportSnapshot};

/// Where the Pandoc notice sends the user.
pub const PANDOC_DOWNLOAD_URL: &str = "https://pandoc.org/installing.html";

/// Lines of render diagnostics listed in the banner.
const MAX_DIAGNOSTIC_LINES: usize = 8;

/// Application commands handled by this slice.
pub fn handles(id: &str) -> bool {
    matches!(
        id,
        "file.import" | "file.print" | "file.export_last" | "file.export_last_overwrite"
    )
}

/// The export settings stored in Preferences (normalized).
pub fn export_settings(prefs: &Preferences) -> ExportSettings {
    ExportSettings::from_value(&prefs.export, &mut Vec::new())
}

/// Display name of a profile: built-ins are localized by id.
pub fn profile_name(p: &ExportProfile) -> String {
    if p.is_builtin() {
        t!(format!("export.profile.{}", p.id)).to_string()
    } else {
        p.name.clone()
    }
}

/// "File → Export" entries: `(profile id, display name)` in profile order.
pub fn menu_profiles(prefs: &Preferences) -> Vec<(String, String)> {
    export_settings(prefs)
        .profiles
        .iter()
        .map(|p| (p.id.clone(), profile_name(p)))
        .collect()
}

/// What to export.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExportRequest {
    /// A profile of the Export menu.
    Profile(String),
    /// "Export with Previous Settings" (`overwrite`: "Export and Overwrite
    /// with Previous Settings", no save dialog).
    Previous {
        /// Write to the previous target without asking.
        overwrite: bool,
    },
}

/// How the target is chosen.
enum Target {
    /// Save dialog with a suggestion.
    Ask(PathBuf),
    /// Folder dialog (custom command with a folder target).
    Folder(PathBuf),
    /// This path, without a dialog.
    Fixed(PathBuf),
    /// No target (custom command without a save dialog).
    None,
}

enum Notice {
    /// A job is running; Cancel requests cancellation.
    Busy(String),
    /// A finished job.
    Done {
        message: String,
        target: Option<PathBuf>,
        detail: Option<String>,
    },
    /// A failure with its reason.
    Failed {
        message: String,
        detail: Option<String>,
    },
    /// Pandoc is missing or too old: download link.
    PandocMissing { detail: Option<String> },
}

/// Hands a printing PDF to the operating system.
pub type PrintHandOff = std::rc::Rc<dyn Fn(&Path, &mut App)>;

/// Export / print / import state of one window, shown as a banner.
pub struct ExportPanel {
    notice: Option<Notice>,
    cancel: Option<CancelToken>,
    print_hand_off: PrintHandOff,
}

impl Default for ExportPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl ExportPanel {
    /// An idle panel.
    pub fn new() -> Self {
        Self {
            notice: None,
            cancel: None,
            // The system PDF viewer, whose print dialog decides printer,
            // range and copies (see `print`).
            print_hand_off: std::rc::Rc::new(|path, cx| cx.open_with_system(path)),
        }
    }

    /// Replaces how printing PDFs are handed to the system (tests).
    #[cfg(test)]
    pub fn set_print_hand_off(&mut self, hand_off: PrintHandOff) {
        self.print_hand_off = hand_off;
    }

    /// Whether a job is running.
    pub fn is_busy(&self) -> bool {
        self.cancel.is_some()
    }

    /// Whether the banner shows something.
    pub fn is_visible(&self) -> bool {
        self.notice.is_some()
    }

    /// Runs one of the [handled](handles) commands. The window has already
    /// ended IME composition.
    pub fn run_command(
        &mut self,
        id: &str,
        editor: &Entity<Editor>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        match id {
            "file.export_last" => self.export(
                ExportRequest::Previous { overwrite: false },
                editor,
                window,
                cx,
            ),
            "file.export_last_overwrite" => self.export(
                ExportRequest::Previous { overwrite: true },
                editor,
                window,
                cx,
            ),
            "file.print" => self.print(editor, cx),
            "file.import" => self.import(window.window_handle(), window, cx),
            _ => {}
        }
    }

    fn show(&mut self, notice: Notice, cx: &mut Context<'_, Self>) {
        self.notice = Some(notice);
        cx.notify();
    }

    fn dismiss(&mut self, cx: &mut Context<'_, Self>) {
        self.notice = None;
        cx.notify();
    }

    fn cancel_job(&mut self, cx: &mut Context<'_, Self>) {
        if let Some(c) = &self.cancel {
            c.cancel();
            self.show(Notice::Busy(t!("export.cancelling").to_string()), cx);
        }
    }

    /// Freezes the committed revision after committing the editing surface.
    fn freeze(
        &mut self,
        editor: &Entity<Editor>,
        cx: &mut Context<'_, Self>,
    ) -> Option<(ExportSnapshot, Option<PathBuf>)> {
        editor.update(cx, |e, cx| e.commit_surface(cx));
        let root = editor.update(cx, |e, _| {
            e.host_mut()
                .as_any_mut()
                .downcast_mut::<DocSession>()
                .and_then(|s| s.0.container().map(|_| s.0.resource_root()))
                .flatten()
                .map(Path::to_path_buf)
        });
        match ExportSnapshot::freeze(editor.read(cx).document()) {
            Ok(s) => Some((s, root)),
            Err(e) => {
                self.show_error(e, cx);
                None
            }
        }
    }

    /// Exports the document of `editor` (`docs/design/export.md#export-flow`).
    pub fn export(
        &mut self,
        request: ExportRequest,
        editor: &Entity<Editor>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.is_busy() {
            return;
        }
        let Some((snapshot, root)) = self.freeze(editor, cx) else {
            return;
        };
        let settings = export_settings(&AppState::get(cx).prefs);
        let title = snapshot.title();
        let (profile, target) = match request {
            ExportRequest::Profile(id) => {
                let Some(p) = settings.profile(&id).cloned() else {
                    return;
                };
                let suggested =
                    settings.suggest_target(&p, snapshot.path(), &title, &fallback_dir());
                let target = target_for(&p, suggested);
                (p, target)
            }
            ExportRequest::Previous { overwrite } => {
                let previous = settings
                    .previous_export(snapshot.path(), &title)
                    .and_then(|last| Some((settings.profile(&last.profile)?.clone(), last)));
                let Some((p, last)) = previous else {
                    self.show(
                        Notice::Failed {
                            message: t!("export.no_previous").to_string(),
                            detail: None,
                        },
                        cx,
                    );
                    return;
                };
                let target = match target_for(&p, last.target.clone()) {
                    Target::Ask(t) if overwrite => Target::Fixed(t),
                    Target::Folder(_) => Target::Fixed(last.target),
                    other => other,
                };
                (p, target)
            }
        };
        if let Some(issue) = settings
            .validate()
            .into_iter()
            .find(|i| i.profile == profile.id)
        {
            self.show_error(ExportError::InvalidProfile(issue.field.into()), cx);
            return;
        }
        let env = job_env(&profile_theme(&profile, AppState::get(cx)), root, cx);
        let pandoc_path = settings.pandoc_path.clone();
        let needs_pandoc = profile.needs_pandoc();
        cx.spawn_in(window, async move |this, cx| {
            // Pandoc is checked before the save dialog so a missing Pandoc
            // prompts to install instead of asking for a file first.
            let pandoc = if needs_pandoc {
                let detected = cx
                    .background_spawn(async move {
                        job::detect_pandoc(pandoc_path.as_deref(), &CancelToken::new())
                    })
                    .await;
                match detected {
                    Ok(p) => Some(p),
                    Err(e) => {
                        this.update(cx, |t, cx| t.show_error(e, cx)).ok();
                        return;
                    }
                }
            } else {
                None
            };
            let target = match target {
                Target::Ask(path) => {
                    let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
                    let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
                    let Ok(rx) = cx.update(|_, cx| cx.prompt_for_new_path(&dir, name.as_deref()))
                    else {
                        return;
                    };
                    match rx.await {
                        Ok(Ok(Some(p))) => Some(p),
                        _ => return,
                    }
                }
                Target::Folder(dir) => {
                    let Ok(rx) = cx.update(|_, cx| {
                        cx.prompt_for_paths(PathPromptOptions {
                            files: false,
                            directories: true,
                            multiple: false,
                            prompt: None,
                        })
                    }) else {
                        return;
                    };
                    let _ = dir;
                    match rx.await {
                        Ok(Ok(Some(mut p))) if !p.is_empty() => Some(p.remove(0)),
                        _ => return,
                    }
                }
                Target::Fixed(p) => Some(p),
                Target::None => None,
            };
            let job = ExportJob {
                snapshot,
                profile,
                settings,
                pandoc,
                target,
                env,
            };
            this.update(cx, |t, cx| t.run_job(job, cx)).ok();
        })
        .detach();
    }

    /// Runs `job` on the background executor with a progress banner.
    pub fn run_job(&mut self, job: ExportJob, cx: &mut Context<'_, Self>) -> CancelToken {
        let cancel = CancelToken::new();
        self.cancel = Some(cancel.clone());
        self.show(
            Notice::Busy(t!("export.busy", name = profile_name(&job.profile)).to_string()),
            cx,
        );
        let token = cancel.clone();
        cx.spawn(async move |this, cx| {
            let (job, result) = cx
                .background_spawn(async move {
                    let r = job::run_export(&job, &token);
                    (job, r)
                })
                .await;
            this.update(cx, |t, cx| t.finish_export(&job, result, cx))
                .ok();
        })
        .detach();
        cancel
    }

    fn finish_export(
        &mut self,
        job: &ExportJob,
        result: Result<JobOutput, ExportError>,
        cx: &mut Context<'_, Self>,
    ) {
        self.cancel = None;
        let out = match result {
            Ok(out) => out,
            Err(e) => {
                self.show_error(e, cx);
                return;
            }
        };
        let target = out.outcome.target.clone();
        let has_target = !target.as_os_str().is_empty();
        if has_target {
            record_export(&job.profile.id, &target, job.snapshot.path(), cx);
            if out.outcome.after.open_file {
                cx.open_with_system(&target);
            }
            if out.outcome.after.open_location {
                cx.reveal_path(&target);
            }
        }
        let mut detail = Vec::new();
        if !out.outcome.diagnostics.is_empty() {
            detail
                .push(t!("export.diagnostics", count = out.outcome.diagnostics.len()).to_string());
            for d in out.outcome.diagnostics.iter().take(MAX_DIAGNOSTIC_LINES) {
                detail.push(format!("  {}: {}", d.code, d.detail));
            }
        }
        let show_output = out.outcome.after.show_command_output;
        if show_output {
            push_output(&mut detail, &out.outcome.stdout, &out.outcome.stderr);
        } else if !out.outcome.stderr.trim().is_empty() {
            // Converter warnings are always shown.
            push_output(&mut detail, "", &out.outcome.stderr);
        }
        match &out.command {
            Some(Ok(c)) if show_output => push_output(&mut detail, &c.stdout, &c.stderr),
            Some(Err(e)) => {
                detail.push(t!("export.command_failed").to_string());
                if let Some(d) = error_detail(e) {
                    detail.push(d);
                }
            }
            _ => {}
        }
        let name = if has_target {
            target.file_name().map_or_else(
                || target.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            )
        } else {
            profile_name(&job.profile)
        };
        self.show(
            Notice::Done {
                message: t!("export.done", name = name).to_string(),
                target: has_target.then_some(target),
                detail: (!detail.is_empty()).then(|| detail.join("\n")),
            },
            cx,
        );
    }

    fn show_error(&mut self, e: ExportError, cx: &mut Context<'_, Self>) {
        self.cancel = None;
        let notice = match e {
            ExportError::Cancelled => {
                self.dismiss(cx);
                return;
            }
            ExportError::PandocMissing => Notice::PandocMissing { detail: None },
            ExportError::PandocTooOld(v) => Notice::PandocMissing {
                detail: Some(t!("export.pandoc_too_old", version = v).to_string()),
            },
            e => Notice::Failed {
                message: error_message(&e),
                detail: error_detail(&e),
            },
        };
        self.show(notice, cx);
    }

    /// "File → Print" (`docs/design/export.md#printing`): the printing PDF
    /// (PDF profile page options, current theme) is opened by the system
    /// PDF viewer, whose print dialog decides printer, range and copies.
    pub fn print(&mut self, editor: &Entity<Editor>, cx: &mut Context<'_, Self>) {
        if self.is_busy() {
            return;
        }
        let Some((snapshot, root)) = self.freeze(editor, cx) else {
            return;
        };
        let state = AppState::get(cx);
        let settings = export_settings(&state.prefs);
        let opts = match settings.profile("pdf").map(|p| &p.format) {
            Some(ProfileFormat::Pdf(o)) => PdfOptions {
                theme: None,
                ..o.clone()
            },
            _ => PdfOptions::default(),
        };
        let theme = state.theme.clone();
        let env = job_env(&theme, root, cx);
        self.start_print(snapshot, opts, env, cx);
    }

    /// Prepares the printing PDF in the background and hands it to the
    /// system.
    pub fn start_print(
        &mut self,
        snapshot: ExportSnapshot,
        opts: PdfOptions,
        env: JobEnv,
        cx: &mut Context<'_, Self>,
    ) -> CancelToken {
        let cancel = CancelToken::new();
        self.cancel = Some(cancel.clone());
        self.show(Notice::Busy(t!("print.busy").to_string()), cx);
        let token = cancel.clone();
        let hand_off = self.print_hand_off.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move { job::run_print(&snapshot, &opts, &env, &token) })
                .await;
            this.update(cx, |t, cx| match result {
                Ok((path, _title)) => {
                    t.cancel = None;
                    // Handed to the system: never claims paper was printed (X10).
                    hand_off(&path, cx);
                    t.show(
                        Notice::Done {
                            message: t!("print.handed").to_string(),
                            target: None,
                            detail: None,
                        },
                        cx,
                    );
                }
                Err(e) => t.show_error(e, cx),
            })
            .ok();
        })
        .detach();
        cancel
    }

    /// "File → Import" (`docs/design/workspace.md#import`): Pandoc converts
    /// the chosen file; the result goes into this window's blank untitled
    /// document, else into a new window. The input file is never modified.
    pub fn import(
        &mut self,
        handle: AnyWindowHandle,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.is_busy() {
            return;
        }
        let pandoc_path = export_settings(&AppState::get(cx).prefs).pandoc_path;
        cx.spawn_in(window, async move |this, cx| {
            let detected = cx
                .background_spawn(async move {
                    job::detect_pandoc(pandoc_path.as_deref(), &CancelToken::new())
                })
                .await;
            let pandoc = match detected {
                Ok(p) => p,
                Err(e) => {
                    this.update(cx, |t, cx| t.show_error(e, cx)).ok();
                    return;
                }
            };
            let Ok(rx) = cx.update(|_, cx| {
                cx.prompt_for_paths(PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: false,
                    prompt: None,
                })
            }) else {
                return;
            };
            let input = match rx.await {
                Ok(Ok(Some(mut p))) if !p.is_empty() => p.remove(0),
                _ => return,
            };
            this.update(cx, |t, cx| t.run_imports(pandoc, vec![input], handle, cx))
                .ok();
        })
        .detach();
    }

    /// Imports files dropped into the window, one after another.
    pub fn import_files(
        &mut self,
        inputs: Vec<PathBuf>,
        handle: AnyWindowHandle,
        cx: &mut Context<'_, Self>,
    ) {
        if self.is_busy() {
            return;
        }
        let pandoc_path = export_settings(&AppState::get(cx).prefs).pandoc_path;
        cx.spawn(async move |this, cx| {
            let detected = cx
                .background_spawn(async move {
                    job::detect_pandoc(pandoc_path.as_deref(), &CancelToken::new())
                })
                .await;
            this.update(cx, |t, cx| match detected {
                Ok(pandoc) => t.run_imports(pandoc, inputs, handle, cx),
                Err(e) => t.show_error(e, cx),
            })
            .ok();
        })
        .detach();
    }

    fn run_imports(
        &mut self,
        pandoc: sumi_export::pandoc::Pandoc,
        inputs: Vec<PathBuf>,
        handle: AnyWindowHandle,
        cx: &mut Context<'_, Self>,
    ) {
        let cancel = CancelToken::new();
        self.cancel = Some(cancel.clone());
        cx.spawn(async move |this, cx| {
            let mut warned = Vec::new();
            let mut warnings = Vec::new();
            for input in inputs {
                let name = input
                    .file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                let busy = t!("import.busy", name = name.as_str()).to_string();
                this.update(cx, |t, cx| t.show(Notice::Busy(busy), cx)).ok();
                let (pandoc, token) = (pandoc.clone(), cancel.clone());
                let result = cx
                    .background_spawn(async move { job::run_import(&pandoc, &input, &token) })
                    .await;
                match result {
                    Ok(out) => {
                        if !out.stderr.trim().is_empty() {
                            warnings.push(out.stderr.trim().to_owned());
                            warned.push(name);
                        }
                        cx.update(|cx| open_imported(&out.markdown, handle, cx));
                    }
                    Err(e) => {
                        this.update(cx, |t, cx| t.show_error(e, cx)).ok();
                        return;
                    }
                }
            }
            this.update(cx, |t, cx| {
                t.cancel = None;
                if warned.is_empty() {
                    t.dismiss(cx);
                } else {
                    let names = warned.join(", ");
                    t.show(
                        Notice::Done {
                            message: t!("import.done", name = names).to_string(),
                            target: None,
                            detail: Some(warnings.join("\n")),
                        },
                        cx,
                    );
                }
            })
            .ok();
        })
        .detach();
    }
}

/// The target rule of a profile, given the suggested path.
fn target_for(profile: &ExportProfile, suggested: PathBuf) -> Target {
    match &profile.format {
        ProfileFormat::Custom(c) => match c.dialog {
            SaveDialog::None => Target::None,
            SaveDialog::Folder => Target::Folder(
                suggested
                    .parent()
                    .map(Path::to_path_buf)
                    .unwrap_or_default(),
            ),
            SaveDialog::File => Target::Ask(suggested),
        },
        _ => Target::Ask(suggested),
    }
}

/// Folder for untitled documents without a previous export.
fn fallback_dir() -> PathBuf {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .map(|h| PathBuf::from(h).join("Documents"))
        .filter(|d| d.is_dir())
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_default()
}

/// The profile's export theme, else the current theme.
fn profile_theme(profile: &ExportProfile, state: &AppState) -> sumi_theme::Theme {
    let id = match &profile.format {
        ProfileFormat::Pdf(o) => o.theme.as_deref(),
        ProfileFormat::Html(o) => o.theme.as_deref(),
        ProfileFormat::Image(o) => o.theme.as_deref(),
        _ => None,
    };
    id.and_then(|id| state.themes.get(id).cloned())
        .unwrap_or_else(|| state.theme.clone())
}

/// Code token styles of the current code highlight theme.
fn syntax_palette(cx: &App) -> SyntaxPalette {
    let theme = &cx.theme().highlight_theme;
    SYNTAX_KEYS
        .iter()
        .filter_map(|&key| {
            let s = theme.style(key)?;
            let color = s.color.map(|c| {
                let c = c.to_rgb();
                let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
                sumi_export::Rgba {
                    r: byte(c.r),
                    g: byte(c.g),
                    b: byte(c.b),
                    a: byte(c.a),
                }
            });
            Some((
                key,
                TokenStyle {
                    color,
                    bold: s.font_weight.is_some_and(|w| w.0 >= 600.0),
                    italic: s.font_style == Some(FontStyle::Italic),
                },
            ))
        })
        .collect()
}

/// Inputs for an export or print with `theme`.
pub(crate) fn job_env(
    theme: &sumi_theme::Theme,
    resource_root: Option<PathBuf>,
    cx: &App,
) -> JobEnv {
    let prefs = &AppState::get(cx).prefs;
    let m = &prefs.markdown;
    let numbering = match m.math_numbering {
        sumi_config::prefs::MathNumbering::None => sumi_render::math::NumberingMode::None,
        sumi_config::prefs::MathNumbering::Ams => sumi_render::math::NumberingMode::Ams,
        sumi_config::prefs::MathNumbering::All => sumi_render::math::NumberingMode::All,
    };
    let settings = export_settings(prefs);
    let now = chrono::Local::now();
    JobEnv {
        render: RenderSettings {
            math: sumi_render::math::MathSettings {
                numbering,
                physics: m.physics,
            },
            math_font_size: theme.typography.root_font_size,
            math_color: theme.colors.foreground.into(),
            diagrams: m
                .diagrams
                .then(|| sumi_render::diagram::DiagramOptions::from_theme(theme)),
            syntax: syntax_palette(cx),
        },
        theme: theme.clone(),
        content: ContentOptions {
            preserve_single_newline: m.export_preserve_single_newline,
        },
        plain_math: PlainMath::from_pref(&m.math_in_html),
        resource_root,
        today: now.format("%Y-%m-%d").to_string(),
        created: Some(pdf_date(&now)),
        read_yaml_overrides: settings.read_yaml_overrides,
    }
}

fn pdf_date(now: &chrono::DateTime<chrono::Local>) -> PdfDate {
    use chrono::{Datelike as _, Timelike as _};
    let b = |v: u32| u8::try_from(v).unwrap_or(0);
    PdfDate {
        year: u16::try_from(now.year()).unwrap_or(1970),
        month: b(now.month()),
        day: b(now.day()),
        hour: b(now.hour()),
        minute: b(now.minute()),
        second: b(now.second()),
    }
}

/// Remembers the export for "Export with Previous Settings" (X08).
fn record_export(profile: &str, target: &Path, source: Option<&Path>, cx: &mut App) {
    if !cx.has_global::<AppState>() {
        return;
    }
    cx.update_global::<AppState, _>(|s, _| {
        let mut settings = export_settings(&s.prefs);
        settings.record_export(profile, target, source);
        s.prefs.export = settings.to_value();
        if let Some(dirs) = &s.dirs {
            let _ = std::fs::write(dirs.preferences(), sumi_config::save_preferences(&s.prefs));
        }
    });
}

/// Opens imported Markdown as an unsaved untitled document: in the window
/// `handle` when it holds a blank untitled document, else in a new window.
fn open_imported(markdown: &str, handle: AnyWindowHandle, cx: &mut App) {
    let session = cx.update_global::<AppState, _>(|s, _| {
        let id = s.next_document_id();
        let now = s.now_ms();
        let mut session =
            sumi_persist::Session::untitled(id, &s.prefs, crate::settings::edit_settings(&s.prefs));
        let doc = session.document_mut();
        let _ = doc.replace_all(markdown, sumi_document::Origin::Command, now);
        doc.set_selection(sumi_document::Selection::caret(0));
        session
    });
    let view = AppState::get(cx)
        .windows
        .iter()
        .find(|(w, _)| *w == handle)
        .and_then(|(_, v)| v.upgrade())
        .filter(|v| v.read(cx).is_pristine(cx));
    match view {
        Some(view) => {
            let _ = handle.update(cx, |_, window, cx| {
                view.update(cx, |v, cx| v.replace_session(session, window, cx));
            });
        }
        None => crate::bootstrap::open_window(session, cx),
    }
}

fn push_output(detail: &mut Vec<String>, stdout: &str, stderr: &str) {
    let text = [stdout.trim(), stderr.trim()]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    if !text.is_empty() {
        detail.push(t!("export.command_output").to_string());
        detail.push(text);
    }
}

/// The localized reason of an export error (`export.error.<code>`).
fn error_message(e: &ExportError) -> String {
    let key = e.message_key();
    let msg = t!(key.as_str()).to_string();
    if msg.ends_with(key.as_str()) {
        t!("export.failed").to_string()
    } else {
        msg
    }
}

/// Technical detail and captured error output of an export error.
fn error_detail(e: &ExportError) -> Option<String> {
    let mut d = format!("{e} ({})", e.code());
    match e {
        ExportError::CommandFailed { stderr, stdout, .. } => {
            for s in [stderr, stdout] {
                if !s.trim().is_empty() {
                    d.push('\n');
                    d.push_str(s.trim());
                }
            }
        }
        ExportError::NoOutput { stderr } if !stderr.trim().is_empty() => {
            d.push('\n');
            d.push_str(stderr.trim());
        }
        _ => {}
    }
    Some(d)
}

impl Render for ExportPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let Some(notice) = &self.notice else {
            return div().id("export-notice-empty");
        };
        let theme = cx.theme();
        let (message, detail) = match notice {
            Notice::Busy(m) => (m.clone(), None),
            Notice::Done {
                message, detail, ..
            }
            | Notice::Failed { message, detail } => (message.clone(), detail.clone()),
            Notice::PandocMissing { detail } => {
                (t!("export.pandoc_missing").to_string(), detail.clone())
            }
        };
        let mut row = h_flex()
            .gap_2()
            .w_full()
            .child(div().flex_1().min_w_0().text_sm().child(message));
        let button =
            |id: &'static str, label: String| Button::new(id).ghost().xsmall().label(label);
        match notice {
            Notice::Busy(_) => {
                row = row.child(
                    button("export-cancel", t!("export.cancel").to_string())
                        .on_click(cx.listener(|this, _, _, cx| this.cancel_job(cx))),
                );
            }
            Notice::Done {
                target: Some(target),
                ..
            } => {
                let open = target.clone();
                let reveal = target.clone();
                row = row
                    .child(
                        button("export-open", t!("export.open_file").to_string())
                            .on_click(move |_, _, cx| cx.open_with_system(&open)),
                    )
                    .child(
                        button("export-reveal", t!("export.reveal").to_string())
                            .on_click(move |_, _, cx| cx.reveal_path(&reveal)),
                    );
            }
            Notice::PandocMissing { .. } => {
                row = row.child(
                    button("export-pandoc", t!("export.pandoc_download").to_string())
                        .primary()
                        .on_click(|_, _, cx| cx.open_url(PANDOC_DOWNLOAD_URL)),
                );
            }
            Notice::Done { .. } | Notice::Failed { .. } => {}
        }
        if !matches!(notice, Notice::Busy(_)) {
            row = row.child(
                button("export-close", t!("export.close").to_string())
                    .on_click(cx.listener(|this, _, _, cx| this.dismiss(cx))),
            );
        }
        let mut banner = v_flex()
            .id("export-notice")
            .w_full()
            .max_w(px(640.))
            .mt_2()
            .px_3()
            .py_2()
            .gap_1()
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .border_1()
            .border_color(theme.border)
            .rounded_md()
            .shadow_md()
            .child(row);
        if let Some(detail) = detail {
            banner = banner.child(
                div()
                    .id("export-notice-detail")
                    .max_h(px(160.))
                    .overflow_y_scroll()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .whitespace_normal()
                    .child(detail),
            );
        }
        banner
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::ExportPanel;
    use super::job::{ExportJob, JobEnv};
    use super::provider::RenderSettings;
    use gpui_kit::{AppContext as _, TestAppContext};
    use std::path::PathBuf;
    use sumi_export::ExportSnapshot;
    use sumi_export::html::{ContentOptions, PlainMath};
    use sumi_export::profile::{ExportSettings, PdfOptions};
    use sumi_syntax::ParseOptions;

    const DOC: &str = "---\ntitle: Report\n---\n# Report\n\nText with $x^2$ and code:\n\n```rust\nfn main() {}\n```\n\n$$\na+b\n$$\n";

    fn env() -> JobEnv {
        let theme = sumi_theme::ThemeRegistry::builtin()
            .resolve(sumi_theme::DEFAULT_THEME, None, None)
            .theme;
        JobEnv {
            render: RenderSettings {
                math: sumi_render::math::MathSettings::default(),
                math_font_size: theme.typography.root_font_size,
                math_color: theme.colors.foreground.into(),
                diagrams: None,
                syntax: super::provider::SyntaxPalette::new(),
            },
            theme,
            content: ContentOptions::default(),
            plain_math: PlainMath::Svg,
            resource_root: None,
            today: "2026-12-05".into(),
            created: None,
            read_yaml_overrides: false,
        }
    }

    fn job(profile: &str, target: PathBuf) -> ExportJob {
        let parse = ParseOptions {
            inline_math: true,
            ..ParseOptions::default()
        };
        let settings = ExportSettings::default();
        ExportJob {
            snapshot: ExportSnapshot::parse(DOC, Some(target.with_extension("md")), parse),
            profile: settings.profile(profile).unwrap().clone(),
            settings,
            pandoc: None,
            target: Some(target),
            env: env(),
        }
    }

    #[gpui_kit::test]
    fn exports_html_and_pdf_through_the_background_job(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        cx.update(gpui_kit::init);
        let panel = cx.new(|_| ExportPanel::new());
        let html = dir.path().join("out.html");
        let pdf = dir.path().join("out.pdf");
        panel.update(cx, |p, cx| {
            p.run_job(job("html", html.clone()), cx);
            assert!(p.is_busy() && p.is_visible());
        });
        cx.run_until_parked();
        panel.update(cx, |p, cx| {
            assert!(!p.is_busy());
            p.run_job(job("pdf", pdf.clone()), cx);
        });
        cx.run_until_parked();
        let text = std::fs::read_to_string(&html).unwrap();
        assert!(text.contains("<title>Report</title>"));
        // Math typeset by sumi-render, code highlighted.
        assert!(text.contains("<svg"));
        assert!(text.contains("tok-keyword"));
        let bytes = std::fs::read(&pdf).unwrap();
        assert!(bytes.starts_with(b"%PDF"));
        panel.update(cx, |p, _| assert!(!p.is_busy() && p.is_visible()));
    }

    #[gpui_kit::test]
    fn cancelled_export_leaves_no_file(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        cx.update(gpui_kit::init);
        let panel = cx.new(|_| ExportPanel::new());
        let pdf = dir.path().join("cancelled.pdf");
        panel.update(cx, |p, cx| {
            let token = p.run_job(job("pdf", pdf.clone()), cx);
            token.cancel();
        });
        cx.run_until_parked();
        assert!(!pdf.exists());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
        panel.update(cx, |p, _| assert!(!p.is_busy() && !p.is_visible()));
    }

    #[gpui_kit::test]
    fn print_pdf_is_prepared_and_kept_for_the_system(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let panel = cx.new(|_| ExportPanel::new());
        let snapshot = ExportSnapshot::parse(DOC, None, ParseOptions::default());
        let handed = std::rc::Rc::new(std::cell::RefCell::new(Vec::<PathBuf>::new()));
        let seen = handed.clone();
        panel.update(cx, |p, cx| {
            p.set_print_hand_off(std::rc::Rc::new(move |path, _| {
                seen.borrow_mut().push(path.to_path_buf());
            }));
            p.start_print(snapshot, PdfOptions::default(), env(), cx);
        });
        cx.run_until_parked();
        panel.update(cx, |p, _| {
            assert!(!p.is_busy());
            assert!(matches!(
                &p.notice,
                Some(super::Notice::Done { target: None, .. })
            ));
        });
        let handed = handed.borrow();
        assert_eq!(handed.len(), 1);
        // Kept on disk for the system viewer.
        assert!(std::fs::read(&handed[0]).unwrap().starts_with(b"%PDF"));
        std::fs::remove_file(&handed[0]).unwrap();
    }
}
