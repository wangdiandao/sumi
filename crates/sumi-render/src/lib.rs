//! Derived rendering for Sumi (`docs/architecture.md#rendering-pipeline`).
//!
//! Zero GPUI: this crate produces GPUI-independent results (SVG, vector
//! display lists, token ranges, element trees) and holds no views. It also
//! turns document content into the HTML safe-subset element tree, resolved
//! image paths and code-highlighting token ranges, and it owns the
//! asynchronous task model shared by every renderer: task identity,
//! states, priorities and concurrency limits, the 64 MiB presentation cache,
//! cancellation, stale-result rejection and the save / export barriers.
//! Execution is injected by the caller (the GPUI executors in `sumi-app`, a
//! deterministic loop in tests).

mod barrier;
mod cache;
mod clock;
pub mod code;
pub mod command;
pub mod diagram;
mod dirty;
pub mod html;
pub mod image;
pub mod math;
mod presentation;
mod schedule;
mod task;
pub mod url;

pub use barrier::{
    COMPOSITION_COMMIT_TIMEOUT, CommitBarrier, CommitStatus, EXPORT_RESOURCE_TIMEOUT,
    ExportBarrier, ExportIssue, ExportResource, ExportStatus, LOCAL_COMMIT_TIMEOUT, PendingSurface,
    ReadinessStages, Stage, StageStatus,
};
pub use cache::{
    CacheKey, CacheWeight, DisplayMode, ImageVersion, PRESENTATION_CACHE_BUDGET, PresentationCache,
    digest,
};
pub use clock::{Clock, ManualClock, MonotonicClock};
pub use dirty::{
    DIRTY_PERIOD, DIRTY_PERIOD_BUSY, DirtyEntry, DirtyNode, DirtyQueue, DirtyScope, FRAME_FALLBACK,
    FrameGate, ScopeSet,
};
pub use presentation::{
    DEPENDENCY_FAILURE, DEPENDENCY_LOADING_NOTICE, DependencyInit, DependencyStatus, PreviewSlot,
    PreviewView,
};
pub use schedule::{
    CancelOutcome, CommitValidator, Completion, Dispatch, MAIN_THREAD_SLICE, RELEASE_DEADLINE,
    RENDER_TIMEOUT, Scheduler, SchedulerConfig, TaskRequest, TimedOut, WorkBudget,
};
pub use task::{
    CancellationToken, ConcurrencyClass, Dependency, DiagnosticSeverity, Epoch, LogicalSize,
    NodeRevision, Priority, RenderDiagnostic, RendererKind, ResourceHandle, TaskFailure, TaskId,
    TaskIdentity, TaskOutput, TaskResult, TaskSlot, TaskState, ThemeRevision,
};
