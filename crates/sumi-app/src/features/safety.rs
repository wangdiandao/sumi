//! Data safety for one window's document
//! (`docs/design/workspace.md#saving-autosave-recovery-external-conflicts`):
//! the draft backup / autosave timer, the external-modification watch and
//! "Reload from Disk". The rules live in `sumi-persist`; this slice only
//! drives its clocks and shows its questions.

use crate::session::DocSession;
use crate::shell::state::AppState;
use gpui_kit::*;
use rust_i18n::t;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};
use sumi_editor::{Editor, EditorEvent};
use sumi_persist::{
    AutosaveOutcome, BackupScheduler, BackupTask, DiskReload, ExternalChange, LoadOptions,
    PersistError, ReloadResult, Session, autosave_enabled,
};

/// How often the document's file is checked for outside changes. A cheap
/// metadata read; the content comparison only runs when it changed.
const WATCH_INTERVAL: Duration = Duration::from_millis(1000);

/// What the window needs to know.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SafetyEvent {
    /// The document was saved or reloaded behind the editor's back: refresh
    /// the title and the recent list.
    Saved,
    /// Autosave failed; the document stays unsaved and the draft is kept.
    SaveFailed(String),
}

/// Per-window data-safety driver.
pub struct DocSafety {
    editor: Entity<Editor>,
    scheduler: BackupScheduler,
    timer: Option<Task<()>>,
    _watch: Task<()>,
    /// Last seen file metadata (modified time, length).
    stat: Option<(SystemTime, u64)>,
    /// A reload question is on screen.
    asking: bool,
    /// Autosave failure already reported for the current content.
    failure_shown: bool,
    /// Edits replayed from another window: they neither autosave nor back
    /// up here (the source window does), so the file is not written twice.
    ignored_changes: usize,
    _subscription: Subscription,
}

impl EventEmitter<SafetyEvent> for DocSafety {}

fn with_session<R>(
    editor: &Entity<Editor>,
    cx: &mut App,
    f: impl FnOnce(&mut Session) -> R,
) -> Option<R> {
    editor.update(cx, |e, _| {
        e.host_mut()
            .as_any_mut()
            .downcast_mut::<DocSession>()
            .map(|s| f(&mut s.0))
    })
}

fn file_stat(path: Option<&PathBuf>) -> Option<(SystemTime, u64)> {
    let meta = std::fs::metadata(path?).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

impl DocSafety {
    /// Starts the timers for `editor`'s document.
    pub fn new(editor: Entity<Editor>, window: &mut Window, cx: &mut Context<'_, Self>) -> Self {
        let now = AppState::get(cx).now_ms();
        let doc = editor.read(cx).document();
        let scheduler = BackupScheduler::new(doc.id(), doc.epoch(), now);
        let stat = file_stat(doc.path());
        let subscription =
            cx.subscribe_in(&editor, window, |this, _, ev: &EditorEvent, window, cx| {
                if matches!(ev, EditorEvent::Edited) {
                    if this.ignored_changes > 0 {
                        this.ignored_changes -= 1;
                        return;
                    }
                    let now = AppState::get(cx).now_ms();
                    this.failure_shown = false;
                    this.scheduler.on_change(now);
                    this.arm(window, cx);
                }
            });
        let watch = cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(WATCH_INTERVAL).await;
                if this
                    .update_in(cx, |this, window, cx| this.poll_disk(window, cx))
                    .is_err()
                {
                    break;
                }
            }
        });
        let mut this = Self {
            editor,
            scheduler,
            timer: None,
            _watch: watch,
            stat,
            asking: false,
            failure_shown: false,
            ignored_changes: 0,
            _subscription: subscription,
        };
        this.arm(window, cx);
        this
    }

    /// Arms the backup timer for the scheduler's next wake-up. GPUI has no
    /// idle callback; the wake-up after the outer delay runs as the idle
    /// callback (the task captures the newest content either way).
    fn arm(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let now = AppState::get(cx).now_ms();
        let wake = self.scheduler.next_wake();
        if wake == u64::MAX {
            self.timer = None;
            return;
        }
        let delay = Duration::from_millis(wake.saturating_sub(now));
        self.timer = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(delay).await;
            this.update_in(cx, |this, window, cx| {
                let now = AppState::get(cx).now_ms();
                if let Some(task) = this.scheduler.on_idle(now) {
                    this.run(&task, window, cx);
                }
                this.arm(window, cx);
            })
            .ok();
        }));
    }

    /// Runs one backup task: autosave first when it is on, then the draft.
    fn run(&mut self, task: &BackupTask, window: &mut Window, cx: &mut Context<'_, Self>) {
        let state = AppState::get(cx);
        let persistence = state.persistence.clone();
        let drafts = state.drafts.clone();
        let autosave = autosave_enabled(&state.prefs);
        let meta = state.draft_meta();
        let outcome = with_session(&self.editor, cx, |session| match &drafts {
            Some(drafts) => persistence
                .run_backup_task(task, session, drafts, autosave, &meta)
                .map(|report| report.autosave),
            None => Ok(persistence.autosave(session, autosave)),
        });
        match outcome {
            Some(Ok(AutosaveOutcome::Saved)) => {
                self.stat = file_stat(self.editor.read(cx).document().path());
                cx.emit(SafetyEvent::Saved);
            }
            Some(Ok(AutosaveOutcome::DiskChanged(_))) => self.check_external(window, cx),
            Some(Ok(AutosaveOutcome::Failed(err))) if !self.failure_shown => {
                self.failure_shown = true;
                cx.emit(SafetyEvent::SaveFailed(format!("{err} ({})", err.code())));
            }
            // A task for an older epoch (reload) writes nothing.
            Some(Err(PersistError::StaleJob)) => {
                let doc = self.editor.read(cx).document();
                let (id, epoch) = (doc.id(), doc.epoch());
                let now = AppState::get(cx).now_ms();
                self.scheduler.rebind(id, epoch, now);
            }
            _ => {}
        }
    }

    /// The next edit comes from another window (see `ignored_changes`).
    pub fn ignore_next_change(&mut self) {
        self.ignored_changes += 1;
    }

    /// The announced synchronized edit did not apply.
    pub fn clear_ignored_change(&mut self) {
        self.ignored_changes = self.ignored_changes.saturating_sub(1);
    }

    /// The document's file was saved by this window: remember its metadata
    /// so the watch does not mistake our own write for an outside change.
    pub fn saved(&mut self, cx: &mut Context<'_, Self>) {
        self.stat = file_stat(self.editor.read(cx).document().path());
    }

    fn poll_disk(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.asking {
            return;
        }
        let stat = file_stat(self.editor.read(cx).document().path());
        if stat == self.stat {
            return;
        }
        self.stat = stat;
        self.check_external(window, cx);
    }

    fn load_options(cx: &App) -> LoadOptions {
        LoadOptions::from_prefs(&AppState::get(cx).prefs)
    }

    /// Compares the file with the baseline and reloads or asks
    /// (`docs/design/workspace.md#external-modification`).
    pub fn check_external(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let persistence = AppState::get(cx).persistence.clone();
        let opts = Self::load_options(cx);
        let change = with_session(&self.editor, cx, |s| persistence.check_external(s, &opts));
        if let Some(Ok(ExternalChange::Modified(reload))) = change {
            self.apply(*reload, false, window, cx);
        }
    }

    /// "File → Reload from Disk".
    pub fn reload_from_disk(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let persistence = AppState::get(cx).persistence.clone();
        let opts = Self::load_options(cx);
        match with_session(&self.editor, cx, |s| persistence.read_for_reload(s, &opts)) {
            Some(Ok(reload)) => {
                let dirty = self.editor.read(cx).document().is_dirty();
                self.apply(reload, !dirty, window, cx);
            }
            Some(Err(err)) => {
                let msg = t!("error.reload_failed").to_string();
                let detail = format!("{err} ({})", err.code());
                let ok = t!("dialog.ok").to_string();
                drop(window.prompt(
                    PromptLevel::Critical,
                    &msg,
                    Some(&detail),
                    &[ok.as_str()],
                    cx,
                ));
            }
            None => {}
        }
    }

    fn apply(
        &mut self,
        reload: DiskReload,
        confirmed: bool,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let now = AppState::get(cx).now_ms();
        let result = with_session(&self.editor, cx, |s| s.apply_reload(reload, confirmed, now));
        match result {
            Some(Ok(ReloadResult::Reloaded(_))) => {
                self.editor
                    .update(cx, |e, cx| e.document_changed(window, cx));
                let doc = self.editor.read(cx).document();
                let (id, epoch) = (doc.id(), doc.epoch());
                self.scheduler.rebind(id, epoch, now);
                self.stat = file_stat(self.editor.read(cx).document().path());
                cx.emit(SafetyEvent::Saved);
            }
            Some(Ok(ReloadResult::NeedsConfirmation(reload))) => self.ask(*reload, window, cx),
            _ => {}
        }
    }

    /// "The file content has been modified by an external program…"
    fn ask(&mut self, reload: DiskReload, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.asking = true;
        let msg = t!("dialog.external_changed").to_string();
        let detail = t!("dialog.external_detail").to_string();
        let yes = t!("dialog.reload").to_string();
        let keep = t!("dialog.keep_current").to_string();
        let answer = window.prompt(
            PromptLevel::Warning,
            &msg,
            Some(&detail),
            &[yes.as_str(), keep.as_str()],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let choice = answer.await;
            this.update_in(cx, |this, window, cx| {
                this.asking = false;
                if matches!(choice, Ok(0)) {
                    this.apply(reload, true, window, cx);
                } else {
                    with_session(&this.editor, cx, |s| s.keep_current(&reload));
                }
            })
            .ok();
        })
        .detach();
    }
}
