//! Startup: single instance and argument forwarding (A12), settings and
//! theme loading, GPUI initialization, and opening the first windows
//! (`docs/design/product.md#startup-restoration`).

use crate::commands;
use crate::shell::state::AppState;
use crate::shell::window::SumiWindow;
use gpui_kit::component::GlobalState;
use gpui_kit::*;
use rust_i18n::t;
use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;
use sumi_config::{AdvancedConfig, AppDirs, Keymap, Preferences};
use sumi_host::{InstanceName, LaunchRequest, Startup};
use sumi_persist::{LoadOptions, Session};
use sumi_theme::ThemeRegistry;
use sumi_workspace::{PathCase, RecentItems};

/// Loads Preferences; `true` marks the first launch, when no Preferences
/// file existed yet (it is written now).
fn load_preferences(dirs: Option<&AppDirs>) -> (Preferences, bool) {
    let Some(dirs) = dirs else {
        return (sumi_config::first_install(), false);
    };
    match std::fs::read_to_string(dirs.preferences()) {
        Ok(text) => (sumi_config::load_preferences(&text).0, false),
        Err(_) => {
            let prefs = sumi_config::first_install();
            if std::fs::create_dir_all(dirs.root()).is_ok() {
                let _ = std::fs::write(dirs.preferences(), sumi_config::save_preferences(&prefs));
            }
            (prefs, true)
        }
    }
}

/// Entry point.
pub fn run() -> ExitCode {
    let cwd = std::env::current_dir().unwrap_or_default();
    let parsed = sumi_host::parse_launch_args(std::env::args_os().skip(1), &cwd);
    let primary = match InstanceName::new("sumi")
        .and_then(|name| sumi_host::acquire(&name, &parsed.request, sumi_host::FORWARD_TIMEOUT))
    {
        Ok(Startup::Forwarded) => return ExitCode::SUCCESS,
        Ok(Startup::Primary(primary)) => Some(primary),
        // Single-instance failures never block editing: run standalone.
        Err(_) => None,
    };

    let dirs = AppDirs::system();
    let (prefs, first_launch) = load_preferences(dirs.as_ref());
    rust_i18n::set_locale(crate::settings::ui_locale(&prefs));
    let advanced = dirs
        .as_ref()
        .and_then(|d| std::fs::read_to_string(d.conf_user()).ok())
        .map_or_else(AdvancedConfig::default, |text| {
            AdvancedConfig::parse(&text).0
        });
    let keymap = Keymap::new(&advanced.key_binding);
    let themes = dirs.as_ref().map_or_else(ThemeRegistry::builtin, |d| {
        ThemeRegistry::load_dir(&d.themes()).0
    });
    let recent = dirs.as_ref().map_or_else(RecentItems::default, |d| {
        RecentItems::load(&d.recent_items(), PathCase::native()).0
    });
    let mut request = parsed.request;
    // Drafts of an abnormal exit are found here; temporary resources left
    // by a crash are removed (`docs/design/rendering.md#cancellation-cleanup`).
    let drafts = dirs
        .as_ref()
        .and_then(|d| sumi_persist::DraftStore::system(d).ok())
        .map(|(store, _)| store);
    // The registry also owns `.textpack` extraction directories.
    let temp = dirs
        .as_ref()
        .and_then(|d| sumi_persist::TempRegistry::system(d).ok())
        .map(|(registry, _)| std::sync::Arc::new(registry));

    // The bundled SVG icon set (A20).
    let app = gpui_kit::application().with_assets(gpui_kit::assets::Assets);
    // macOS hands over files opened in Finder or with `open -a` as URLs;
    // those of the launch itself arrive before `run` calls back.
    let (opened, open_requests) = std::sync::mpsc::channel();
    app.on_open_urls(move |urls| {
        let request = LaunchRequest::from_file_urls(&urls);
        // An event without local files opens nothing.
        if !request.paths.is_empty() {
            let _ = opened.send(request);
        }
    });
    app.run(move |cx| {
        gpui_kit::init(cx);
        // The fonts bundled with the themes (OFL, `sumi-theme/fonts`).
        let fonts = sumi_theme::BUNDLED_FONTS
            .iter()
            .map(|f| std::borrow::Cow::Borrowed(f.data))
            .collect();
        let _ = cx.text_system().add_fonts(fonts);
        let mut state = AppState::new(prefs, dirs, themes, recent, keymap, drafts);
        if let (Some(d), Some(temp)) = (&state.dirs, temp) {
            let support = crate::containers::support(d, temp);
            state.persistence =
                std::sync::Arc::new(sumi_persist::Persistence::new().with_containers(support));
        }
        state.system_dark = is_dark(cx.window_appearance());
        state.select_theme();
        crate::theme::apply_ui(&state.theme, state.prefs.appearance.zoom, None, cx);
        cx.bind_keys(sumi_editor::bindings());
        let bindings = commands::bindings(&state.keymap, cx);
        cx.bind_keys(bindings);
        cx.set_global(state);
        crate::features::spelling::start(cx);
        refresh_menus(cx);
        request
            .paths
            .extend(open_requests.try_iter().flat_map(|r| r.paths));
        if request.paths.is_empty() {
            crate::features::startup::open(cx);
        } else {
            handle_launch(&request, cx);
        }
        cx.on_app_quit(|cx| {
            crate::features::startup::quitting(cx);
            async {}
        })
        .detach();
        cx.defer(offer_recovery);
        // The welcome page after the first installation
        // (`docs/design/product.md#welcome-page`).
        if first_launch {
            cx.defer(crate::features::welcome::page::open);
        }
        crate::features::welcome::updates::start(cx);
        if let Some(primary) = primary {
            listen_for_launches(*primary, cx);
        }
        if cfg!(target_os = "macos") {
            handle_requests(open_requests, cx);
        }
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
    });
    ExitCode::SUCCESS
}

/// After an abnormal exit, offers the drafts it left
/// (`docs/design/workspace.md#draft-recovery`); recovered drafts open as
/// unsaved untitled documents and never overwrite the original files.
fn offer_recovery(cx: &mut App) {
    let count = AppState::get(cx).pending_recovery.len();
    let Some(target) = cx.windows().first().copied() else {
        return;
    };
    if count == 0 {
        return;
    }
    let _ = target.update(cx, |_, window, cx| {
        let msg = t!("dialog.recover_title", count = count).to_string();
        let detail = t!("dialog.recover_detail").to_string();
        let yes = t!("dialog.recover").to_string();
        let later = t!("dialog.later").to_string();
        let answer = window.prompt(
            PromptLevel::Info,
            &msg,
            Some(&detail),
            &[yes.as_str(), later.as_str()],
            cx,
        );
        cx.spawn(async move |cx| {
            if matches!(answer.await, Ok(0)) {
                cx.update(recover_drafts);
            }
        })
        .detach();
    });
}

fn recover_drafts(cx: &mut App) {
    let sessions = cx.update_global::<AppState, _>(|s, _| {
        let entries = std::mem::take(&mut s.pending_recovery);
        let Some(drafts) = s.drafts.clone() else {
            return Vec::new();
        };
        let now = s.now_ms();
        entries
            .iter()
            .filter_map(|entry| {
                let id = s.next_document_id();
                let settings = crate::settings::edit_settings(&s.prefs);
                drafts.recover(entry, id, settings, now).ok()
            })
            .map(|r| {
                let mut session = r.session;
                session
                    .document_mut()
                    .set_selection(sumi_document::Selection::caret(0));
                session
            })
            .collect::<Vec<_>>()
    });
    // The first draft takes the blank startup window when it is untouched.
    let pristine = AppState::get(cx)
        .windows
        .iter()
        .find_map(|(h, v)| v.upgrade().map(|v| (*h, v)))
        .filter(|(_, v)| v.read(cx).is_pristine(cx));
    let mut sessions = sessions.into_iter();
    if let (Some((handle, view)), Some(first)) = (pristine, sessions.next()) {
        let _ = handle.update(cx, |_, window, cx| {
            view.update(cx, |v, cx| v.replace_session(first, window, cx));
        });
    }
    for session in sessions {
        open_window(session, cx);
    }
}

fn listen_for_launches(primary: sumi_host::PrimaryInstance, cx: &mut App) {
    let Ok((server, rx)) = primary.serve_channel() else {
        return;
    };
    // The server stops when it is dropped; it lives as long as the app.
    cx.spawn(async move |_| {
        let _server = server;
        std::future::pending::<()>().await;
    })
    .detach();
    handle_requests(rx, cx);
}

/// Opens the requests that arrive while the application runs.
fn handle_requests(rx: std::sync::mpsc::Receiver<LaunchRequest>, cx: &mut App) {
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor()
                .timer(Duration::from_millis(100))
                .await;
            while let Ok(req) = rx.try_recv() {
                cx.update(|cx| handle_launch(&req, cx));
            }
        }
    })
    .detach();
}

/// Opens what a launch asked for: its paths, or one blank untitled
/// document (`docs/design/product.md#launch-arguments-file-associations`).
pub fn handle_launch(req: &LaunchRequest, cx: &mut App) {
    let (folders, files): (Vec<_>, Vec<_>) = req.paths.iter().partition(|p| p.is_dir());
    if files.is_empty() && folders.is_empty() {
        open_untitled(cx);
        return;
    }
    for p in files {
        open_path(p, None, cx);
    }
    if folders.is_empty() && cx.windows().is_empty() {
        // Every file went to its system application: nothing is left to
        // show, so a launch that opened no window ends once the hand-off
        // has had time to start.
        cx.spawn(async move |cx| {
            cx.background_executor().timer(Duration::from_secs(3)).await;
            cx.update(|cx| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            });
        })
        .detach();
    }
    for dir in folders {
        open_folder_window(dir.clone(), cx);
    }
}

/// Opens a folder as the workspace of a new window.
pub fn open_folder_window(dir: std::path::PathBuf, cx: &mut App) {
    open_untitled(cx);
    if let Some((_, view)) = AppState::get(cx).windows.last().cloned()
        && let Some(view) = view.upgrade()
    {
        view.update(cx, |v, cx| v.open_folder(dir, cx));
    }
}

fn window_options(cx: &App) -> WindowOptions {
    WindowOptions {
        titlebar: Some(TitlebarOptions {
            title: Some(t!("app.name").to_string().into()),
            ..Default::default()
        }),
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1000.), px(720.)),
            cx,
        ))),
        window_min_size: Some(size(px(400.), px(300.))),
        ..Default::default()
    }
}

/// Opens a window for a session.
pub fn open_window(session: Session, cx: &mut App) {
    let opened = gpui_kit::open_window(window_options(cx), cx, |window, cx| {
        let view = cx.new(|cx| SumiWindow::new(session, window, cx));
        let weak = view.downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            // Every close goes through the close flow, which also settles
            // the draft; it removes the window itself.
            weak.update(cx, |v, cx| {
                v.after_composition(window, cx, SumiWindow::request_close);
                false
            })
            .unwrap_or(true)
        });
        view.update(cx, |v, cx| v.focus_editor(window, cx));
        view
    });
    if let Ok((handle, view)) = opened {
        cx.update_global::<AppState, _>(|s, _| s.windows.push((handle, view.downgrade())));
    }
}

/// "File → New": a new window with a blank untitled document.
pub fn open_untitled(cx: &mut App) {
    let session = untitled_session(cx);
    open_window(session, cx);
}

/// A blank untitled document.
pub fn untitled_session(cx: &mut App) -> Session {
    cx.update_global::<AppState, _>(|s, _| {
        let id = s.next_document_id();
        Session::untitled(id, &s.prefs, crate::settings::edit_settings(&s.prefs))
    })
}

/// The window showing `path`, if any.
pub(crate) fn window_with_path(path: &Path, cx: &mut App) -> Option<AnyWindowHandle> {
    let canonical = std::fs::canonicalize(path).ok();
    let windows = AppState::get(cx).windows.clone();
    windows.into_iter().find_map(|(handle, view)| {
        let p = view.upgrade()?.read(cx).path(cx)?;
        let same = canonical.as_ref().is_some_and(|c| *c == p) || p == path;
        same.then_some(handle)
    })
}

/// Opens a file: switches to the window that already has it; otherwise
/// loads it into `prefer` when that window holds a pristine untitled
/// document, else into a new window (`docs/design/workspace.md#window-model`).
pub fn open_path(path: &Path, prefer: Option<AnyWindowHandle>, cx: &mut App) {
    open_path_with(path, prefer, false, cx);
}

/// Opens a file in `window`, replacing its document (sidebar, Quick Open);
/// the caller has already settled the current document.
pub fn open_in_window(path: &Path, window: AnyWindowHandle, cx: &mut App) {
    open_path_with(path, Some(window), true, cx);
}

/// "Open in New Window": a second window on a file that may already be
/// open; the windows then synchronize (`docs/design/workspace.md#window-model`).
pub fn open_in_new_window(path: &Path, cx: &mut App) {
    if crate::features::file_preview::is_preview_path(path, cx) {
        open_path(path, None, cx);
        return;
    }
    let result = cx.update_global::<AppState, _>(|s, _| {
        let id = s.next_document_id();
        let opts = LoadOptions::from_prefs(&s.prefs);
        let settings = crate::settings::edit_settings(&s.prefs);
        s.persistence.open(id, path, &opts, settings)
    });
    match result {
        Ok((session, _)) => open_window(session, cx),
        Err(_) => open_path(path, None, cx),
    }
}

fn open_path_with(path: &Path, prefer: Option<AnyWindowHandle>, replace: bool, cx: &mut App) {
    // Non-Markdown files never replace a document
    // (`docs/design/interface.md#non-markdown-file-preview`).
    if crate::features::file_preview::is_preview_path(path, cx) {
        if let Err(err) = crate::features::file_preview::open(path, cx) {
            report_open_failure(path, &err.to_string(), prefer, cx);
        }
        return;
    }
    if let Some(handle) = window_with_path(path, cx) {
        let _ = handle.update(cx, |_, window, _| window.activate_window());
        return;
    }
    let result = cx.update_global::<AppState, _>(|s, _| {
        let id = s.next_document_id();
        let opts = LoadOptions::from_prefs(&s.prefs);
        let settings = crate::settings::edit_settings(&s.prefs);
        s.persistence.open(id, path, &opts, settings)
    });
    let session = match result {
        Ok((session, _warnings)) => session,
        Err(err) => {
            report_open_failure(path, &format!("{err} ({})", err.code()), prefer, cx);
            return;
        }
    };
    if let Some(p) = session.document().path().cloned() {
        cx.update_global::<AppState, _>(|s, _| s.record_recent(&p));
    }
    let target = prefer.and_then(|h| {
        let view = AppState::get(cx)
            .windows
            .iter()
            .find(|(w, _)| *w == h)
            .and_then(|(_, v)| v.upgrade())?;
        (replace || view.read(cx).is_pristine(cx)).then_some((h, view))
    });
    match target {
        Some((handle, view)) => {
            let _ = handle.update(cx, |_, window, cx| {
                view.update(cx, |v, cx| v.replace_session(session, window, cx));
            });
        }
        None => open_window(session, cx),
    }
    refresh_menus(cx);
}

/// Tells the user a file could not be opened and drops it from the recent
/// files.
fn report_open_failure(path: &Path, detail: &str, prefer: Option<AnyWindowHandle>, cx: &mut App) {
    let name = path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    let msg = t!("error.open_failed", name = name).to_string();
    let ok_label = t!("dialog.ok").to_string();
    let target = prefer.or_else(|| cx.windows().first().copied());
    if let Some(w) = target {
        let _ = w.update(cx, |_, window, cx| {
            drop(window.prompt(
                PromptLevel::Critical,
                &msg,
                Some(detail),
                &[ok_label.as_str()],
                cx,
            ));
        });
    }
    cx.update_global::<AppState, _>(|s, _| {
        s.recent.remove(sumi_workspace::RecentKind::File, path);
        s.save_recent();
    });
    refresh_menus(cx);
}

/// Rebuilds the menus of all windows (recent files, themes).
pub fn refresh_menus(cx: &mut App) {
    let (recent, themes, current, export) = cx.update_global::<AppState, _>(|s, _| {
        let themes: Vec<(String, String)> = s
            .themes
            .list()
            .map(|info| {
                let name = if info.builtin {
                    t!(format!("theme.{}", info.id)).to_string()
                } else {
                    info.name.clone()
                };
                (info.id.clone(), name)
            })
            .collect();
        let export = crate::features::export::menu_profiles(&s.prefs);
        (s.recent_files(), themes, s.theme_id.clone(), export)
    });
    // Check marks and read-only states follow the active window.
    let active = cx.active_window();
    let state = AppState::get(cx)
        .windows
        .iter()
        .find(|(h, _)| Some(*h) == active)
        .and_then(|(_, v)| v.upgrade())
        .map(|v| v.read(cx).menu_state(cx))
        .unwrap_or_default();
    let menus = commands::menus(&recent, &themes, &current, &export, state);
    GlobalState::global_mut(cx).set_app_menus(menus.into_iter().map(Menu::owned).collect());
    cx.set_menus(commands::menus(&recent, &themes, &current, &export, state));
    let windows = AppState::get(cx).windows.clone();
    for (_, view) in windows {
        if let Some(view) = view.upgrade() {
            view.update(cx, |v, cx| v.reload_menus(cx));
        }
    }
}

/// The Themes menu: stores the choice in Preferences and switches. While the
/// separate dark theme is showing, the choice is the dark theme.
pub fn set_theme(id: &str, cx: &mut App) {
    let dark_showing = AppState::get(cx).uses_dark_theme();
    crate::features::preferences::update(cx, |p| {
        let appearance = &mut p.appearance;
        if dark_showing {
            appearance.dark_theme = id.to_owned();
        } else {
            appearance.theme = id.to_owned();
        }
    });
}

/// Shows the theme the Preferences select, in the UI controls and every
/// window.
pub fn apply_current_theme(cx: &mut App) {
    let (theme, zoom) = cx.update_global::<AppState, _>(|s, _| {
        s.select_theme();
        (s.theme.clone(), s.prefs.appearance.zoom)
    });
    crate::theme::apply_ui(&theme, zoom, None, cx);
    restyle_windows(cx);
}

/// The system switched between light and dark
/// (`docs/design/interface.md#dark-mode`).
pub fn system_appearance_changed(dark: bool, cx: &mut App) {
    let before = AppState::get(cx).uses_dark_theme();
    cx.global_mut::<AppState>().system_dark = dark;
    if AppState::get(cx).uses_dark_theme() != before {
        apply_current_theme(cx);
    }
}

/// Whether a window appearance is dark.
pub fn is_dark(appearance: WindowAppearance) -> bool {
    matches!(
        appearance,
        WindowAppearance::Dark | WindowAppearance::VibrantDark
    )
}

fn restyle_windows(cx: &mut App) {
    let windows = AppState::get(cx).windows.clone();
    for (handle, view) in windows {
        if let Some(view) = view.upgrade() {
            let _ = handle.update(cx, |_, window, cx| {
                view.update(cx, |v, cx| v.refresh_style(window, cx));
            });
        }
    }
    refresh_menus(cx);
}
