//! Update checks and the update window (`docs/design/product.md#updates`,
//! A13).
//!
//! Checks read the project's GitHub Releases through `sumi-net`; the
//! automatic check follows "Automatically check for updates" (on by
//! default) and "Include pre-releases" (off), and is the only network
//! behavior started without a user action
//! (`docs/design/quality.md#network-privacy`). "Help → Check for Updates…"
//! and "General → Check for Updates" dispatch the same `help.check_updates`
//! command, which always queries and reports "up to date" and failures.
//!
//! When a newer version exists the update window shows its release notes
//! with "Download", "Skip This Version" and "Remind Me Later". On Windows
//! the installer is downloaded, its SHA-256 verified, and it is installed
//! silently (NSIS `/S`) after Sumi exits, then Sumi restarts; elsewhere
//! "Download" opens the release page in the browser.

use crate::shell::state::AppState;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::text::TextView;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, h_flex, v_flex};
use gpui_kit::*;
use rust_i18n::t;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use sumi_net::{
    CancelToken, CheckOutcome, CheckTrigger, NetError, Os, Platform, Progress, Release,
    UpdatePrefs, UpdateSchedule, Updater, UreqTransport,
};

/// How often the background loop re-evaluates the schedule (and the
/// automatic-check switch, which Preferences may change at any time).
const POLL: Duration = Duration::from_secs(5);
/// Refresh interval of the download progress.
const PROGRESS_TICK: Duration = Duration::from_millis(200);

/// Result of the last finished check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LastCheck {
    /// Automatic checks are off.
    Disabled,
    /// No newer version.
    UpToDate,
    /// The newest version was skipped by the user.
    Skipped(String),
    /// A newer version was found.
    Available(String),
    /// The check failed with this error code.
    Failed(&'static str),
}

/// Update state shared by all windows.
pub struct Updates {
    updater: Updater,
    schedule: UpdateSchedule,
    /// A manual check arrived while another check was running; its result
    /// is reported as manual.
    manual_waiting: bool,
    window: Option<AnyWindowHandle>,
    /// Outcome of the last finished check.
    pub last: Option<LastCheck>,
}

impl Global for Updates {}

impl Updates {
    /// State over `updater`, with the schedule starting now.
    #[must_use]
    pub fn new(updater: Updater) -> Self {
        Self {
            updater,
            schedule: UpdateSchedule::new(Instant::now()),
            manual_waiting: false,
            window: None,
            last: None,
        }
    }
}

/// Installs the production updater and starts the automatic schedule: the
/// first check runs shortly after launch, then daily while Sumi runs.
pub fn start(cx: &mut App) {
    cx.set_global(Updates::new(Updater::new(Arc::new(UreqTransport::new()))));
    // An installer left by an earlier update is no longer needed.
    if let Some(dir) = download_dir(cx) {
        let _ = std::fs::remove_dir_all(dir);
    }
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(POLL).await;
            let due = cx.update(|cx| {
                let auto = AppState::get(cx).prefs.general.auto_check_updates;
                cx.try_global::<Updates>()
                    .is_some_and(|u| u.schedule.is_due(Instant::now(), auto))
            });
            if due {
                cx.update(|cx| check(CheckTrigger::Automatic, cx));
            }
        }
    })
    .detach();
}

/// `help.check_updates` and the automatic schedule: runs one check on the
/// background executor and presents its result.
pub fn check(trigger: CheckTrigger, cx: &mut App) {
    if !cx.has_global::<Updates>() {
        return;
    }
    let prefs = UpdatePrefs::from(&AppState::get(cx).prefs.general);
    let updater = cx.update_global::<Updates, _>(|u, _| {
        if u.schedule.begin() {
            Some(u.updater.clone())
        } else {
            // Join the running check; its result is shown as manual.
            u.manual_waiting |= trigger == CheckTrigger::Manual;
            None
        }
    });
    let Some(updater) = updater else {
        return;
    };
    let task = cx
        .background_executor()
        .spawn(async move { updater.check(trigger, &prefs, &CancelToken::new()) });
    cx.spawn(async move |cx| {
        let result = task.await;
        cx.update(|cx| finish(trigger, result, cx));
    })
    .detach();
}

fn finish(trigger: CheckTrigger, result: Result<CheckOutcome, NetError>, cx: &mut App) {
    let now = Instant::now();
    let (trigger, prompt) = cx.update_global::<Updates, _>(|u, _| {
        let manual = trigger == CheckTrigger::Manual || std::mem::take(&mut u.manual_waiting);
        u.schedule.finish(now, result.is_ok());
        let trigger = if manual {
            CheckTrigger::Manual
        } else {
            CheckTrigger::Automatic
        };
        (trigger, u.schedule.should_prompt(now, trigger))
    });
    let manual = trigger == CheckTrigger::Manual;
    let current = cx.global::<Updates>().updater.current().to_string();
    let last = match result {
        Ok(CheckOutcome::Available(release)) => {
            let version = release.version.to_string();
            if prompt {
                open_window(*release, cx);
            }
            LastCheck::Available(version)
        }
        Ok(CheckOutcome::UpToDate) => {
            if manual {
                notify(
                    PromptLevel::Info,
                    &t!("update.up_to_date"),
                    &t!("update.up_to_date_detail", version = current),
                    cx,
                );
            }
            LastCheck::UpToDate
        }
        Ok(CheckOutcome::Skipped(v)) => LastCheck::Skipped(v.to_string()),
        Ok(CheckOutcome::Disabled) => LastCheck::Disabled,
        Err(err) => {
            if manual {
                notify(
                    PromptLevel::Warning,
                    &t!("update.check_failed"),
                    &error_detail(&err),
                    cx,
                );
            }
            LastCheck::Failed(err.code())
        }
    };
    cx.update_global::<Updates, _>(|u, _| u.last = Some(last));
}

/// Localized message plus the technical detail of a network error.
fn error_detail(err: &NetError) -> String {
    format!("{}\n\n{err}", t!(err.message_key()))
}

/// Shows a message box on the active window (or any window).
fn notify(level: PromptLevel, msg: &str, detail: &str, cx: &mut App) {
    let Some(target) = cx.active_window().or_else(|| cx.windows().first().copied()) else {
        return;
    };
    let ok = t!("dialog.ok").to_string();
    let _ = target.update(cx, |_, window, cx| {
        drop(window.prompt(level, msg, Some(detail), &[ok.as_str()], cx));
    });
}

/// Where installers are downloaded.
fn download_dir(cx: &App) -> Option<PathBuf> {
    AppState::get(cx)
        .dirs
        .as_ref()
        .map(|d| d.temp().join("updates"))
}

/// What "Download" does on a platform (A13).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadMode {
    /// Download, verify and install silently, then restart (Windows).
    Install(Platform),
    /// Open the release page in the browser.
    ReleasePage,
}

/// The download mode of `platform`.
#[must_use]
pub fn download_mode(platform: Option<Platform>) -> DownloadMode {
    match platform {
        Some(p) if p.os == Os::Windows => DownloadMode::Install(p),
        _ => DownloadMode::ReleasePage,
    }
}

/// Opens the update window for `release` (replacing an open one).
fn open_window(release: Release, cx: &mut App) {
    if let Some(old) = cx.global::<Updates>().window {
        let _ = old.update(cx, |_, window, _| window.remove_window());
    }
    let options = WindowOptions {
        titlebar: Some(TitlebarOptions {
            title: Some(t!("update.window_title").to_string().into()),
            ..Default::default()
        }),
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(560.), px(480.)),
            cx,
        ))),
        window_min_size: Some(size(px(400.), px(300.))),
        is_minimizable: false,
        ..Default::default()
    };
    let opened = gpui_kit::open_window(options, cx, |_, cx| cx.new(|_| UpdateWindow::new(release)));
    if let Ok((handle, _)) = opened {
        cx.update_global::<Updates, _>(|u, _| u.window = Some(handle));
    }
}

/// Progress of "Download".
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DownloadState {
    /// Not started.
    Idle,
    /// Receiving the installer.
    Downloading(Progress),
    /// Verified installer waiting for unsaved documents to be saved.
    Ready(PathBuf),
    /// Download, verification or launching the installer failed.
    Failed(String),
}

/// The update window view.
pub struct UpdateWindow {
    release: Release,
    state: DownloadState,
    cancel: Option<CancelToken>,
}

impl Drop for UpdateWindow {
    fn drop(&mut self) {
        // Closing the window abandons the download.
        if let Some(cancel) = self.cancel.take() {
            cancel.cancel();
        }
    }
}

impl UpdateWindow {
    fn new(release: Release) -> Self {
        Self {
            release,
            state: DownloadState::Idle,
            cancel: None,
        }
    }

    /// "Skip This Version": automatic checks stop offering this version.
    pub fn skip(&mut self, cx: &mut Context<'_, Self>) {
        let version = self.release.version.to_string();
        cx.update_global::<AppState, _>(|s, _| s.prefs.general.skipped_version = Some(version));
        super::save_preferences(cx);
    }

    /// "Remind Me Later": automatic checks stay quiet for a while.
    pub fn remind_later(&mut self, cx: &mut Context<'_, Self>) {
        if cx.has_global::<Updates>() {
            cx.update_global::<Updates, _>(|u, _| u.schedule.remind_later(Instant::now()));
        }
    }

    /// "Download" / "Install and Restart".
    fn download(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if let DownloadState::Ready(path) = &self.state {
            let path = path.clone();
            self.install(path, window, cx);
            return;
        }
        if matches!(self.state, DownloadState::Downloading(_)) {
            return;
        }
        let dir = download_dir(cx);
        let platform = match (download_mode(Platform::current()), dir.is_some()) {
            (DownloadMode::Install(p), true) => p,
            _ => {
                cx.open_url(&self.release.page_url);
                window.remove_window();
                return;
            }
        };
        let Some(dir) = dir else { return };
        let updater = cx.global::<Updates>().updater.clone();
        let release = self.release.clone();
        let cancel = CancelToken::new();
        self.cancel = Some(cancel.clone());
        let progress = Arc::new(Mutex::new(Progress {
            received: 0,
            total: None,
        }));
        self.state = DownloadState::Downloading(Progress {
            received: 0,
            total: None,
        });
        cx.notify();
        let shared = progress.clone();
        let task = cx.background_executor().spawn(async move {
            updater.download_installer(&release, platform, &dir, &cancel, &mut |p| {
                if let Ok(mut slot) = shared.lock() {
                    *slot = p;
                }
            })
        });
        cx.spawn_in(window, async move |this, cx| {
            let mut task = task;
            let result = loop {
                let tick = cx.background_executor().timer(PROGRESS_TICK);
                match futures_select(&mut task, tick).await {
                    Some(result) => break result,
                    None => {
                        let p = progress.lock().map(|p| *p).ok();
                        let alive = this.update(cx, |w, cx| {
                            if let Some(p) = p {
                                w.state = DownloadState::Downloading(p);
                            }
                            cx.notify();
                        });
                        if alive.is_err() {
                            return;
                        }
                    }
                }
            };
            let _ = this.update_in(cx, |w, window, cx| {
                w.cancel = None;
                match result {
                    Ok(path) => w.install(path, window, cx),
                    Err(err) => {
                        w.state = DownloadState::Failed(error_detail(&err));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    /// Starts the silent install and quits, unless documents are unsaved.
    fn install(&mut self, installer: PathBuf, window: &mut Window, cx: &mut Context<'_, Self>) {
        let dirty = AppState::get(cx)
            .windows
            .iter()
            .filter_map(|(_, v)| v.upgrade())
            .any(|v| v.read(cx).is_dirty(cx));
        if dirty {
            self.state = DownloadState::Ready(installer);
            cx.notify();
            return;
        }
        match spawn_install(&installer) {
            Ok(()) => {
                window.remove_window();
                cx.quit();
            }
            Err(err) => {
                self.state =
                    DownloadState::Failed(format!("{}\n\n{err}", t!("update.install_failed")));
                cx.notify();
            }
        }
    }
}

/// Resolves when `task` finishes (`Some`) or `tick` fires first (`None`).
async fn futures_select<T: Unpin + 'static>(task: &mut Task<T>, tick: Task<()>) -> Option<T> {
    use std::future::Future as _;
    use std::pin::Pin;
    use std::task::Poll;
    let mut tick = tick;
    std::future::poll_fn(|cx| {
        if let Poll::Ready(v) = Pin::new(&mut *task).poll(cx) {
            return Poll::Ready(Some(v));
        }
        if Pin::new(&mut tick).poll(cx).is_ready() {
            return Poll::Ready(None);
        }
        Poll::Pending
    })
    .await
}

impl Render for UpdateWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let current = if cx.has_global::<Updates>() {
            cx.global::<Updates>().updater.current().to_string()
        } else {
            sumi_net::current_version().to_string()
        };
        let status: Option<String> = match &self.state {
            DownloadState::Idle => None,
            DownloadState::Downloading(p) => Some(match p.total.filter(|t| *t > 0) {
                Some(total) => {
                    let percent = p.received.saturating_mul(100) / total;
                    t!("update.downloading_percent", percent = percent).to_string()
                }
                None => t!("update.downloading").to_string(),
            }),
            DownloadState::Ready(_) => Some(t!("update.save_first").to_string()),
            DownloadState::Failed(msg) => Some(msg.clone()),
        };
        let busy = matches!(self.state, DownloadState::Downloading(_));
        let primary = if matches!(self.state, DownloadState::Ready(_)) {
            t!("update.install")
        } else {
            t!("update.download")
        };
        let notes = if self.release.notes.trim().is_empty() {
            t!("update.no_notes").to_string()
        } else {
            self.release.notes.clone()
        };
        v_flex()
            .id("update-window")
            .size_full()
            .p_5()
            .gap_3()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(div().text_lg().child(t!("update.available").to_string()))
            .child(
                div().text_sm().text_color(muted).child(
                    t!(
                        "update.versions",
                        new = self.release.version.to_string(),
                        current = current
                    )
                    .to_string(),
                ),
            )
            .child(div().text_sm().child(t!("update.notes").to_string()))
            .child(
                div()
                    .id("update-notes")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p_2()
                    .border_1()
                    .border_color(cx.theme().border)
                    .rounded_md()
                    .child(TextView::markdown("update-notes-text", notes)),
            )
            .children(status.map(|s| div().text_sm().text_color(muted).child(s)))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("update-skip")
                            .label(t!("update.skip").to_string())
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.skip(cx);
                                window.remove_window();
                            })),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::new("update-later")
                            .label(t!("update.later").to_string())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.remind_later(cx);
                                window.remove_window();
                            })),
                    )
                    .child(
                        Button::new("update-download")
                            .primary()
                            .label(primary.to_string())
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.download(window, cx);
                            })),
                    ),
            )
    }
}

/// Quotes `text` as a PowerShell single-quoted string.
#[cfg(any(windows, test))]
fn ps_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

/// The script that waits for Sumi (`pid`) to exit, runs the installer
/// silently and starts Sumi again (also when installing failed, so the
/// user is never left without the application).
#[cfg(any(windows, test))]
#[must_use]
pub fn install_script(pid: u32, installer: &Path, relaunch: &Path) -> String {
    format!(
        "Wait-Process -Id {pid} -Timeout 60 -ErrorAction SilentlyContinue\n\
         Start-Process -FilePath {} -ArgumentList '{}' -Wait -ErrorAction SilentlyContinue\n\
         Start-Process -FilePath {}\n",
        ps_quote(&installer.to_string_lossy()),
        sumi_net::NSIS_SILENT_ARG,
        ps_quote(&relaunch.to_string_lossy()),
    )
}

/// Base64 of the UTF-16LE encoding of `script` (PowerShell
/// `-EncodedCommand`), which avoids any command-line quoting.
#[cfg(any(windows, test))]
#[must_use]
pub fn encode_command(script: &str) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bytes: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = |i: usize| u32::from(chunk.get(i).copied().unwrap_or(0));
        let n = (b(0) << 16) | (b(1) << 8) | b(2);
        for i in 0..4 {
            if i <= chunk.len() {
                let ix = (n >> (18 - 6 * i)) & 63;
                out.push(char::from(ALPHABET[ix as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Starts the detached install-and-restart helper.
#[cfg(windows)]
fn spawn_install(installer: &Path) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt as _;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let exe = std::env::current_exe()?;
    let script = install_script(std::process::id(), installer, &exe);
    std::process::Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-WindowStyle",
            "Hidden",
            "-EncodedCommand",
            &encode_command(&script),
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map(drop)
}

#[cfg(not(windows))]
fn spawn_install(_: &Path) -> std::io::Result<()> {
    Err(std::io::Error::from(std::io::ErrorKind::Unsupported))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::{
        DownloadMode, DownloadState, LastCheck, UpdateWindow, Updates, check, download_mode,
        encode_command, install_script,
    };
    use crate::shell::state::AppState;
    use gpui_kit::{AppContext as _, BorrowAppContext as _, TestAppContext};
    use std::collections::HashMap;
    use std::io::Cursor;
    use std::path::Path;
    use std::sync::{Arc, Mutex};
    use sumi_net::{
        Arch, CheckTrigger, HttpRequest, HttpResponse, NetError, Os, Platform, RELEASES_REPO,
        Transport, Updater, Version, parse_releases, releases_url,
    };

    /// Canned HTTP responses; unknown URLs fail like a dead network.
    #[derive(Default)]
    struct Fake {
        routes: HashMap<String, (u16, String)>,
        log: Mutex<Vec<String>>,
    }

    impl Transport for Fake {
        fn get(&self, request: &HttpRequest) -> Result<HttpResponse, NetError> {
            self.log.lock().unwrap().push(request.url.clone());
            let (status, body) =
                self.routes
                    .get(&request.url)
                    .cloned()
                    .ok_or_else(|| NetError::Transport {
                        url: request.url.clone(),
                        message: "offline".into(),
                    })?;
            Ok(HttpResponse {
                status,
                content_length: Some(body.len() as u64),
                body: Box::new(Cursor::new(body.into_bytes())),
            })
        }
    }

    fn releases() -> String {
        let one = |tag: &str, pre: bool| {
            serde_json::json!({
                "tag_name": tag,
                "name": format!("Sumi {tag}"),
                "body": format!("## Notes for {tag}"),
                "html_url": format!("https://github.com/{RELEASES_REPO}/releases/tag/{tag}"),
                "draft": false,
                "prerelease": pre,
                "assets": [],
            })
        };
        serde_json::json!([one("v0.3.0-beta.1", true), one("v0.2.0", false)]).to_string()
    }

    fn setup(cx: &mut TestAppContext, current: &str, online: bool) -> Arc<Fake> {
        let mut fake = Fake::default();
        if online {
            fake.routes
                .insert(releases_url(RELEASES_REPO), (200, releases()));
        }
        let fake = Arc::new(fake);
        let updater = Updater::with(
            fake.clone(),
            Version::parse(current).unwrap(),
            RELEASES_REPO,
        );
        cx.update(|cx| {
            gpui_kit::init(cx);
            rust_i18n::set_locale("en-US");
            cx.set_global(AppState::new(
                sumi_config::Preferences::default(),
                None,
                sumi_theme::ThemeRegistry::builtin(),
                sumi_workspace::RecentItems::default(),
                sumi_config::Keymap::new(&std::collections::BTreeMap::new()),
                None,
            ));
            cx.set_global(Updates::new(updater));
        });
        fake
    }

    fn last(cx: &mut TestAppContext) -> Option<LastCheck> {
        cx.read(|cx| cx.global::<Updates>().last.clone())
    }

    #[gpui_kit::test]
    fn manual_check_opens_the_update_window(cx: &mut TestAppContext) {
        let fake = setup(cx, "0.1.0", true);
        cx.update(|cx| check(CheckTrigger::Manual, cx));
        cx.run_until_parked();
        assert_eq!(last(cx), Some(LastCheck::Available("0.2.0".into())));
        assert_eq!(cx.read(|cx| cx.windows().len()), 1, "update window");
        assert_eq!(fake.log.lock().unwrap().len(), 1);
    }

    #[gpui_kit::test]
    fn prerelease_switch_widens_the_channel(cx: &mut TestAppContext) {
        setup(cx, "0.2.0", true);
        cx.update(|cx| check(CheckTrigger::Manual, cx));
        cx.run_until_parked();
        assert_eq!(last(cx), Some(LastCheck::UpToDate));
        cx.update(|cx| {
            cx.update_global::<AppState, _>(|s, _| s.prefs.general.include_prerelease = true);
            check(CheckTrigger::Manual, cx);
        });
        cx.run_until_parked();
        assert_eq!(last(cx), Some(LastCheck::Available("0.3.0-beta.1".into())));
    }

    #[gpui_kit::test]
    fn automatic_check_honors_switch_and_skip(cx: &mut TestAppContext) {
        let fake = setup(cx, "0.1.0", true);
        cx.update(|cx| {
            cx.update_global::<AppState, _>(|s, _| s.prefs.general.auto_check_updates = false);
            check(CheckTrigger::Automatic, cx);
        });
        cx.run_until_parked();
        assert_eq!(last(cx), Some(LastCheck::Disabled));
        assert!(fake.log.lock().unwrap().is_empty(), "no request when off");
        cx.update(|cx| {
            cx.update_global::<AppState, _>(|s, _| {
                s.prefs.general.auto_check_updates = true;
                s.prefs.general.skipped_version = Some("0.2.0".into());
            });
            check(CheckTrigger::Automatic, cx);
        });
        cx.run_until_parked();
        assert_eq!(last(cx), Some(LastCheck::Skipped("0.2.0".into())));
        assert_eq!(cx.read(|cx| cx.windows().len()), 0);
    }

    #[gpui_kit::test]
    fn failures_are_reported(cx: &mut TestAppContext) {
        setup(cx, "0.1.0", false);
        cx.update(|cx| check(CheckTrigger::Manual, cx));
        cx.run_until_parked();
        assert_eq!(last(cx), Some(LastCheck::Failed("net.transport")));
    }

    #[gpui_kit::test]
    fn skip_and_remind_later(cx: &mut TestAppContext) {
        setup(cx, "0.1.0", true);
        let release = parse_releases(&releases()).unwrap().remove(1);
        let view = cx.new(|_| UpdateWindow::new(release));
        assert_eq!(
            cx.read(|cx| view.read(cx).state.clone()),
            DownloadState::Idle
        );
        view.update(cx, |w, cx| w.skip(cx));
        assert_eq!(
            cx.read(|cx| AppState::get(cx).prefs.general.skipped_version.clone()),
            Some("0.2.0".into())
        );
        view.update(cx, |w, cx| w.remind_later(cx));
        let quiet = cx.read(|cx| {
            !cx.global::<Updates>()
                .schedule
                .should_prompt(std::time::Instant::now(), CheckTrigger::Automatic)
        });
        assert!(quiet);
    }

    #[test]
    fn only_windows_installs_in_app() {
        let win = Platform {
            os: Os::Windows,
            arch: Arch::X64,
        };
        let mac = Platform {
            os: Os::Macos,
            arch: Arch::Arm64,
        };
        assert_eq!(download_mode(Some(win)), DownloadMode::Install(win));
        assert_eq!(download_mode(Some(mac)), DownloadMode::ReleasePage);
        assert_eq!(download_mode(None), DownloadMode::ReleasePage);
    }

    #[test]
    fn install_script_quotes_paths() {
        let s = install_script(
            42,
            Path::new(r"C:\Users\O'Neil\Sumi-0.2.0-windows-x64-setup.exe"),
            Path::new(r"C:\Program Files\Sumi\sumi.exe"),
        );
        assert!(s.starts_with("Wait-Process -Id 42 "), "{s}");
        assert!(s.contains(
            r"'C:\Users\O''Neil\Sumi-0.2.0-windows-x64-setup.exe' -ArgumentList '/S' -Wait"
        ));
        assert!(s.ends_with("Start-Process -FilePath 'C:\\Program Files\\Sumi\\sumi.exe'\n"));
    }

    #[test]
    fn encoded_command_is_utf16le_base64() {
        assert_eq!(encode_command("A"), "QQA=");
        assert_eq!(encode_command("ab"), "YQBiAA==");
        assert_eq!(encode_command("abc"), "YQBiAGMA");
        assert_eq!(encode_command(""), "");
    }
}
