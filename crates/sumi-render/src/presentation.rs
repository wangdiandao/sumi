//! Error presentation and dependency initialization
//! (`docs/design/rendering.md#error-presentation`).

use std::sync::Arc;
use std::time::Duration;

use crate::task::{NodeRevision, RenderDiagnostic};

/// Show a loading notice when dependency initialization has not completed.
pub const DEPENDENCY_LOADING_NOTICE: Duration = Duration::from_secs(5);
/// Treat dependency initialization as failed.
pub const DEPENDENCY_FAILURE: Duration = Duration::from_secs(10);

/// What the view shows for one node.
#[derive(Debug, Clone, PartialEq)]
pub struct PreviewView<P> {
    /// Presentation to draw; `None` means show the source text (never a blank).
    pub presentation: Option<Arc<P>>,
    /// The presentation belongs to an older revision: show "Preview not updated".
    pub not_updated: bool,
    /// Diagnostics for the current revision, with exact source ranges.
    pub diagnostics: Vec<RenderDiagnostic>,
}

/// Per-node preview state: keeps the last successful result when a newer
/// revision fails, flagged so an old result never passes for the current text.
#[derive(Debug, Clone)]
pub struct PreviewSlot<P> {
    good: Option<(NodeRevision, Arc<P>)>,
    error: Option<(NodeRevision, Vec<RenderDiagnostic>)>,
    keep_last_good: bool,
}

impl<P> Default for PreviewSlot<P> {
    fn default() -> Self {
        Self {
            good: None,
            error: None,
            keep_last_good: true,
        }
    }
}

impl<P> PreviewSlot<P> {
    /// An empty slot that keeps the last good result on error.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether to keep the last successful preview after an error (default
    /// `true`); when `false` the source text is shown instead.
    pub fn set_keep_last_good(&mut self, keep: bool) {
        self.keep_last_good = keep;
    }

    /// Commits a ready result.
    pub fn commit_ready(&mut self, revision: NodeRevision, presentation: Arc<P>) {
        self.good = Some((revision, presentation));
        self.error = None;
    }

    /// Commits an error for `revision`.
    pub fn commit_error(&mut self, revision: NodeRevision, diagnostics: Vec<RenderDiagnostic>) {
        self.error = Some((revision, diagnostics));
    }

    /// What to show while the node is at `current` revision.
    #[must_use]
    pub fn view(&self, current: NodeRevision) -> PreviewView<P> {
        let diagnostics = self
            .error
            .as_ref()
            .filter(|(rev, _)| *rev == current)
            .map(|(_, d)| d.clone())
            .unwrap_or_default();
        match &self.good {
            Some((rev, p)) if *rev == current => PreviewView {
                presentation: Some(Arc::clone(p)),
                not_updated: false,
                diagnostics,
            },
            Some((_, p)) if self.keep_last_good => PreviewView {
                presentation: Some(Arc::clone(p)),
                not_updated: true,
                diagnostics,
            },
            _ => PreviewView {
                presentation: None,
                not_updated: false,
                diagnostics,
            },
        }
    }
}

/// Dependency (renderer, fonts) initialization status.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DependencyStatus {
    /// Initializing; show the source text and a loading state.
    Initializing,
    /// Initializing for 5 s or more: show the loading notice.
    LoadingNotice,
    /// Failed; retrying automatically (at most once).
    Retrying,
    /// Failed; only a user action retries.
    Retryable,
    /// Ready.
    Ready,
}

/// Dependency initialization state machine: notice at 5 s, failure at 10 s, at
/// most one automatic retry, then user-initiated retries only.
#[derive(Debug, Clone, Copy)]
pub struct DependencyInit {
    started: Duration,
    auto_retried: bool,
    failed: bool,
    ready: bool,
}

impl DependencyInit {
    /// Starts initializing at `now`.
    #[must_use]
    pub fn start(now: Duration) -> Self {
        Self {
            started: now,
            auto_retried: false,
            failed: false,
            ready: false,
        }
    }

    /// Initialization finished.
    pub fn succeed(&mut self) {
        self.ready = true;
        self.failed = false;
    }

    /// Initialization reported failure at `now`. Returns `true` when the owner
    /// must start the automatic retry.
    pub fn fail(&mut self, now: Duration) -> bool {
        if self.ready {
            return false;
        }
        if self.auto_retried {
            self.failed = true;
            false
        } else {
            self.auto_retried = true;
            self.started = now;
            true
        }
    }

    /// The user asked to retry at `now`.
    pub fn user_retry(&mut self, now: Duration) {
        if self.failed {
            self.failed = false;
            self.started = now;
        }
    }

    /// Evaluates at `now`; a 10 s timeout counts as a failure (and may trigger
    /// the automatic retry: check [`DependencyStatus::Retrying`]).
    pub fn poll(&mut self, now: Duration) -> DependencyStatus {
        if self.ready {
            return DependencyStatus::Ready;
        }
        if self.failed {
            return DependencyStatus::Retryable;
        }
        let elapsed = now.saturating_sub(self.started);
        if elapsed >= DEPENDENCY_FAILURE {
            return if self.fail(now) {
                DependencyStatus::Retrying
            } else {
                DependencyStatus::Retryable
            };
        }
        if elapsed >= DEPENDENCY_LOADING_NOTICE {
            DependencyStatus::LoadingNotice
        } else {
            DependencyStatus::Initializing
        }
    }
}
