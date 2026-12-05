//! Readiness stages and save / export barriers
//! (`docs/design/rendering.md#rendering-stages`,
//! `docs/design/rendering.md#save-export-barriers`).

use std::collections::BTreeMap;
use std::time::Duration;

use sumi_syntax::NodeId;

use crate::task::{RenderDiagnostic, RendererKind};

/// Longest wait for IME composition input to commit.
pub const COMPOSITION_COMMIT_TIMEOUT: Duration = Duration::from_secs(2);
/// Longest wait for other local surface commits and model consistency.
pub const LOCAL_COMMIT_TIMEOUT: Duration = Duration::from_secs(5);
/// Export resource-preparation deadline, counted from the freeze.
pub const EXPORT_RESOURCE_TIMEOUT: Duration = Duration::from_secs(30);

/// The five readiness stages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Stage {
    /// Text available.
    TextAvailable,
    /// Model valid.
    ModelValid,
    /// Base view committed.
    BaseViewCommitted,
    /// Resources in the current visible area stable.
    VisibleResourcesStable,
    /// All resources required for export stable.
    ExportResourcesStable,
}

impl Stage {
    /// All stages in order.
    pub const ALL: [Stage; 5] = [
        Stage::TextAvailable,
        Stage::ModelValid,
        Stage::BaseViewCommitted,
        Stage::VisibleResourcesStable,
        Stage::ExportResourcesStable,
    ];
}

/// Status of one stage.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum StageStatus {
    /// Not reached yet.
    #[default]
    Pending,
    /// Reached.
    Ready,
    /// Failed with diagnostics.
    Failed(Vec<RenderDiagnostic>),
    /// Cancelled (document closed or switched).
    Cancelled,
}

/// Independently awaitable readiness stages of one document epoch.
///
/// The app wraps each stage in its own awaitable; this type holds the truth.
#[derive(Debug, Clone, Default)]
pub struct ReadinessStages {
    statuses: BTreeMap<Stage, StageStatus>,
}

impl ReadinessStages {
    /// All stages pending.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Status of a stage.
    #[must_use]
    pub fn status(&self, stage: Stage) -> &StageStatus {
        static PENDING: StageStatus = StageStatus::Pending;
        self.statuses.get(&stage).unwrap_or(&PENDING)
    }

    /// Sets a stage status.
    pub fn set(&mut self, stage: Stage, status: StageStatus) {
        self.statuses.insert(stage, status);
    }

    /// Marks a stage ready.
    pub fn ready(&mut self, stage: Stage) {
        self.set(stage, StageStatus::Ready);
    }

    /// A visible-area or export stage regresses to pending when new resources
    /// become required (for example after scrolling or an edit).
    pub fn invalidate(&mut self, stage: Stage) {
        self.statuses.remove(&stage);
    }

    /// Cancels every stage not yet settled.
    pub fn cancel_pending(&mut self) {
        for stage in Stage::ALL {
            if *self.status(stage) == StageStatus::Pending {
                self.set(stage, StageStatus::Cancelled);
            }
        }
    }
}

/// An editing surface with uncommitted local input.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PendingSurface {
    /// Owner-defined surface handle.
    pub surface: u64,
    /// Whether the pending input is IME composition (2 s) rather than another
    /// local commit (5 s).
    pub composition: bool,
}

/// Status of the text-commit barrier.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommitStatus {
    /// All surfaces committed and the model agrees with the text.
    Ready,
    /// Still waiting; poll again at `until` at the latest.
    Waiting {
        /// Next deadline.
        until: Duration,
    },
    /// Timed out; stay in the document and point at these surfaces. Nothing is
    /// saved or exported.
    TimedOut {
        /// Unfinished surfaces.
        unfinished: Vec<PendingSurface>,
        /// Whether the model was still inconsistent.
        model_inconsistent: bool,
    },
}

/// The save barrier, also the first step of export
/// (`docs/design/rendering.md#save-export-barriers`): waits for surface commits
/// and model consistency only.
#[derive(Debug, Clone)]
pub struct CommitBarrier {
    started: Duration,
    pending: Vec<PendingSurface>,
}

impl CommitBarrier {
    /// Starts waiting at `now` for the given surfaces.
    #[must_use]
    pub fn new(now: Duration, pending: Vec<PendingSurface>) -> Self {
        Self {
            started: now,
            pending,
        }
    }

    /// A surface committed.
    pub fn committed(&mut self, surface: u64) {
        self.pending.retain(|p| p.surface != surface);
    }

    /// Evaluates the barrier.
    #[must_use]
    pub fn poll(&self, now: Duration, model_consistent: bool) -> CommitStatus {
        if self.pending.is_empty() && model_consistent {
            return CommitStatus::Ready;
        }
        let elapsed = now.saturating_sub(self.started);
        let limit = |p: &PendingSurface| {
            if p.composition {
                COMPOSITION_COMMIT_TIMEOUT
            } else {
                LOCAL_COMMIT_TIMEOUT
            }
        };
        let overdue = self.pending.iter().any(|p| elapsed >= limit(p))
            || (!model_consistent && elapsed >= LOCAL_COMMIT_TIMEOUT);
        if overdue {
            return CommitStatus::TimedOut {
                unfinished: self.pending.clone(),
                model_inconsistent: !model_consistent,
            };
        }
        let next = self
            .pending
            .iter()
            .map(limit)
            .chain((!model_consistent).then_some(LOCAL_COMMIT_TIMEOUT))
            .min()
            .unwrap_or(LOCAL_COMMIT_TIMEOUT);
        CommitStatus::Waiting {
            until: self.started + next,
        }
    }
}

/// A resource an export waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ExportResource {
    /// Node.
    pub node: NodeId,
    /// Renderer (code styling, math, diagrams, image decoding, …).
    pub kind: RendererKind,
}

/// Why a resource is listed in the export diagnostics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExportIssue {
    /// Rendering failed.
    Failed(Vec<RenderDiagnostic>),
    /// Not ready at the 30 s deadline.
    TimedOut,
}

/// Status of an [`ExportBarrier`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExportStatus {
    /// Waiting for surface commits.
    Committing(CommitStatus),
    /// Frozen; waiting for resources until `deadline`.
    Preparing {
        /// Frozen revision.
        revision: u64,
        /// Resources still pending.
        pending: usize,
        /// Resource deadline.
        deadline: Duration,
    },
    /// Every resource is ready; export the frozen revision.
    Ready {
        /// Frozen revision.
        revision: u64,
        /// Issues the user accepted (error placeholders); empty in strict success.
        issues: Vec<(ExportResource, ExportIssue)>,
    },
    /// Errors or the deadline block strict completion; the user may cancel or
    /// continue with error placeholders.
    NeedsDecision {
        /// Frozen revision.
        revision: u64,
        /// Failed or timed-out resources.
        issues: Vec<(ExportResource, ExportIssue)>,
    },
    /// The commit barrier timed out; the export was aborted and editing state kept.
    Aborted {
        /// Unfinished surfaces.
        unfinished: Vec<PendingSurface>,
    },
    /// Cancelled by the user.
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ResourceState {
    Pending,
    Ready,
    Failed(Vec<RenderDiagnostic>),
}

#[derive(Debug, Clone)]
enum Phase {
    Committing(CommitBarrier),
    Preparing { revision: u64, frozen_at: Duration },
    Continued { revision: u64, frozen_at: Duration },
    Aborted(Vec<PendingSurface>),
    Cancelled,
}

/// The export / print barrier: commit barrier → freeze the latest revision →
/// wait up to 30 s for resources, never omitting content without notice.
#[derive(Debug, Clone)]
pub struct ExportBarrier {
    phase: Phase,
    resources: BTreeMap<ExportResource, ResourceState>,
}

impl ExportBarrier {
    /// Starts the commit step at `now`.
    #[must_use]
    pub fn new(now: Duration, pending: Vec<PendingSurface>) -> Self {
        Self {
            phase: Phase::Committing(CommitBarrier::new(now, pending)),
            resources: BTreeMap::new(),
        }
    }

    /// A surface committed.
    pub fn committed(&mut self, surface: u64) {
        if let Phase::Committing(b) = &mut self.phase {
            b.committed(surface);
        }
    }

    /// Freezes `revision` at `now` with the resources it needs. Only valid once
    /// the commit step reported [`CommitStatus::Ready`]; returns `false` otherwise.
    pub fn freeze(
        &mut self,
        revision: u64,
        now: Duration,
        required: impl IntoIterator<Item = ExportResource>,
    ) -> bool {
        if !matches!(self.phase, Phase::Committing(_)) {
            return false;
        }
        self.resources = required
            .into_iter()
            .map(|r| (r, ResourceState::Pending))
            .collect();
        self.phase = Phase::Preparing {
            revision,
            frozen_at: now,
        };
        true
    }

    /// A required resource is ready.
    pub fn resource_ready(&mut self, resource: ExportResource) {
        if let Some(s) = self.resources.get_mut(&resource) {
            *s = ResourceState::Ready;
        }
    }

    /// A required resource failed.
    pub fn resource_failed(
        &mut self,
        resource: ExportResource,
        diagnostics: Vec<RenderDiagnostic>,
    ) {
        if let Some(s) = self.resources.get_mut(&resource) {
            *s = ResourceState::Failed(diagnostics);
        }
    }

    /// The user cancels.
    pub fn cancel(&mut self) {
        self.phase = Phase::Cancelled;
    }

    /// The user chooses "Continue and keep error placeholders".
    pub fn continue_with_placeholders(&mut self) {
        if let Phase::Preparing {
            revision,
            frozen_at,
        } = self.phase
        {
            self.phase = Phase::Continued {
                revision,
                frozen_at,
            };
        }
    }

    fn issues(&self, now: Duration, frozen_at: Duration) -> Vec<(ExportResource, ExportIssue)> {
        let timed_out = now.saturating_sub(frozen_at) >= EXPORT_RESOURCE_TIMEOUT;
        self.resources
            .iter()
            .filter_map(|(r, s)| match s {
                ResourceState::Failed(d) => Some((*r, ExportIssue::Failed(d.clone()))),
                ResourceState::Pending if timed_out => Some((*r, ExportIssue::TimedOut)),
                _ => None,
            })
            .collect()
    }

    /// Evaluates the barrier. `model_consistent` matters only while committing.
    pub fn poll(&mut self, now: Duration, model_consistent: bool) -> ExportStatus {
        match &self.phase {
            Phase::Committing(b) => match b.poll(now, model_consistent) {
                CommitStatus::TimedOut { unfinished, .. } => {
                    self.phase = Phase::Aborted(unfinished.clone());
                    ExportStatus::Aborted { unfinished }
                }
                status => ExportStatus::Committing(status),
            },
            Phase::Preparing {
                revision,
                frozen_at,
            } => {
                let (revision, frozen_at) = (*revision, *frozen_at);
                let pending = self
                    .resources
                    .values()
                    .filter(|s| **s == ResourceState::Pending)
                    .count();
                let issues = self.issues(now, frozen_at);
                let deadline = frozen_at + EXPORT_RESOURCE_TIMEOUT;
                if !issues.is_empty() && (pending == 0 || now >= deadline) {
                    ExportStatus::NeedsDecision { revision, issues }
                } else if pending == 0 {
                    ExportStatus::Ready {
                        revision,
                        issues: Vec::new(),
                    }
                } else {
                    ExportStatus::Preparing {
                        revision,
                        pending,
                        deadline,
                    }
                }
            }
            Phase::Continued {
                revision,
                frozen_at,
            } => {
                // Anything still pending is listed as timed out from here on.
                let (revision, frozen_at) = (*revision, *frozen_at);
                let mut issues = self.issues(now, frozen_at);
                for (r, s) in &self.resources {
                    if *s == ResourceState::Pending && !issues.iter().any(|(i, _)| i == r) {
                        issues.push((*r, ExportIssue::TimedOut));
                    }
                }
                issues.sort_by_key(|(r, _)| *r);
                ExportStatus::Ready { revision, issues }
            }
            Phase::Aborted(unfinished) => ExportStatus::Aborted {
                unfinished: unfinished.clone(),
            },
            Phase::Cancelled => ExportStatus::Cancelled,
        }
    }
}
