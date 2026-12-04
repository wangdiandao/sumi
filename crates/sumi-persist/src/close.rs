//! Close and quit decisions (`docs/design/workspace.md#close-quit`).
//!
//! Pure decision logic; the application shows the dialogs and runs the
//! saves:
//!
//! 1. [`close_decision`] when a window showing the document closes.
//! 2. On [`CloseDecision::AskSave`] show "Save / Don't Save / Cancel" and
//!    map the answer with [`close_action`].
//! 3. After a save for closing finished, call [`close_decision`] again:
//!    content typed while saving asks again (F16).
//! 4. When the session really closes, settle its draft with
//!    [`settle_draft`]: discarded when nothing is unsaved, otherwise backed
//!    up one last time and kept (F18).
//!
//! Quitting runs [`QuitFlow`] over the windows; cancelling any of them
//! aborts the whole quit.

use crate::drafts::{DraftMeta, DraftStore};
use crate::error::PersistError;
use crate::fs::FileSystem;
use crate::save::Session;
use std::collections::VecDeque;
use std::path::PathBuf;

/// What closing a window means for one document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseDecision {
    /// Close without asking.
    Close,
    /// Ask "Save / Don't Save / Cancel".
    AskSave,
}

/// Decides whether closing asks to save. `open_elsewhere` is whether the
/// same document stays open in another window (then only the last window
/// asks, F17).
#[must_use]
pub fn close_decision(session: &Session, open_elsewhere: bool) -> CloseDecision {
    let doc = session.document();
    if open_elsewhere || !doc.is_dirty() {
        return CloseDecision::Close;
    }
    // A never-edited blank untitled document closes directly.
    if doc.path().is_none() && doc.is_empty() {
        return CloseDecision::Close;
    }
    CloseDecision::AskSave
}

/// The user's answer to the save question.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveChoice {
    /// Save.
    Save,
    /// Don't Save.
    DontSave,
    /// Cancel.
    Cancel,
}

/// What the application does next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseAction {
    /// Save to the document's path, then call [`close_decision`] again.
    Save,
    /// Untitled: show the save dialog; cancelling it aborts the close.
    /// After saving, call [`close_decision`] again.
    SaveAs,
    /// Close without writing the file; the draft is kept ([`settle_draft`]).
    Discard,
    /// Abort the close (and any quit in progress).
    Abort,
}

/// Maps the answer of the save question to the next step.
#[must_use]
pub fn close_action(session: &Session, choice: SaveChoice) -> CloseAction {
    match choice {
        SaveChoice::Save if session.document().path().is_some() => CloseAction::Save,
        SaveChoice::Save => CloseAction::SaveAs,
        SaveChoice::DontSave => CloseAction::Discard,
        SaveChoice::Cancel => CloseAction::Abort,
    }
}

/// On Windows and Linux closing the last window quits the application.
#[must_use]
pub fn last_window_close_quits() -> bool {
    !cfg!(target_os = "macos")
}

/// Settles the draft when a document session closes for good: with nothing
/// unsaved the draft is removed; otherwise ("Don't Save") the final content
/// is backed up and the draft kept for "Recover Unsaved Drafts". The file
/// on disk is never written. Returns the kept draft, if any.
pub fn settle_draft<F: FileSystem>(
    drafts: &DraftStore<F>,
    session: &Session,
    meta: &DraftMeta,
) -> Result<Option<PathBuf>, PersistError> {
    let doc = session.document();
    if !doc.is_dirty() || (doc.path().is_none() && doc.is_empty()) {
        drafts.discard(doc.id())?;
        return Ok(None);
    }
    drafts.backup(session, meta)?;
    drafts.keep(doc.id())
}

/// Outcome of handling one window during a quit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowClose {
    /// The window closed (after saving or not).
    Closed,
    /// The user cancelled.
    Cancelled,
}

/// Next step of a quit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuitStep<W> {
    /// Handle this window's unsaved state (focus it, run the close flow) and
    /// report with [`QuitFlow::report`].
    Handle(W),
    /// Every window closed: quit.
    Quit,
    /// Cancelled in one window: the whole quit is aborted.
    Aborted,
}

/// Quit handled window by window (`docs/design/workspace.md#close-quit`).
#[derive(Debug, Clone)]
pub struct QuitFlow<W> {
    pending: VecDeque<W>,
    current: Option<W>,
    aborted: bool,
}

impl<W: Clone + PartialEq> QuitFlow<W> {
    /// A quit over `windows` in the given order.
    pub fn new(windows: impl IntoIterator<Item = W>) -> Self {
        Self {
            pending: windows.into_iter().collect(),
            current: None,
            aborted: false,
        }
    }

    /// The next step. Repeats the current window until it is reported.
    pub fn next_step(&mut self) -> QuitStep<W> {
        if self.aborted {
            return QuitStep::Aborted;
        }
        if let Some(current) = &self.current {
            return QuitStep::Handle(current.clone());
        }
        match self.pending.pop_front() {
            Some(window) => {
                self.current = Some(window.clone());
                QuitStep::Handle(window)
            }
            None => QuitStep::Quit,
        }
    }

    /// Reports the outcome for `window`; reports for other windows are
    /// ignored.
    pub fn report(&mut self, window: &W, outcome: WindowClose) {
        if self.current.as_ref() != Some(window) {
            return;
        }
        self.current = None;
        if outcome == WindowClose::Cancelled {
            self.aborted = true;
            self.pending.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quit_visits_windows_in_order() {
        let mut q = QuitFlow::new([1, 2]);
        assert_eq!(q.next_step(), QuitStep::Handle(1));
        assert_eq!(q.next_step(), QuitStep::Handle(1));
        q.report(&2, WindowClose::Cancelled); // not current: ignored
        q.report(&1, WindowClose::Closed);
        assert_eq!(q.next_step(), QuitStep::Handle(2));
        q.report(&2, WindowClose::Closed);
        assert_eq!(q.next_step(), QuitStep::Quit);
    }

    #[test]
    fn cancel_in_any_window_aborts_the_quit() {
        let mut q = QuitFlow::new(["a", "b", "c"]);
        assert_eq!(q.next_step(), QuitStep::Handle("a"));
        q.report(&"a", WindowClose::Closed);
        assert_eq!(q.next_step(), QuitStep::Handle("b"));
        q.report(&"b", WindowClose::Cancelled);
        assert_eq!(q.next_step(), QuitStep::Aborted);
        assert_eq!(q.next_step(), QuitStep::Aborted);
    }

    #[test]
    fn empty_quit_quits() {
        let mut q = QuitFlow::<u8>::new([]);
        assert_eq!(q.next_step(), QuitStep::Quit);
    }
}
