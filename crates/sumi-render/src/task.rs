//! Task identity, states and results
//! (`docs/design/rendering.md#committing-asynchronous-results`,
//! `docs/design/rendering.md#task-states`).

use std::collections::BTreeSet;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use sumi_document::DocumentId;
use sumi_syntax::NodeId;

/// Document session epoch; a document switch or reload starts a new epoch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct Epoch(pub u64);

/// Revision of one node's content.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct NodeRevision(pub u64);

/// Revision of the effective (editing or export) theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct ThemeRevision(pub u64);

/// Which renderer produces a derived result.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum RendererKind {
    /// TeX math (RaTeX).
    Math,
    /// Mermaid / `flow` / `sequence` diagrams.
    Diagram,
    /// Code-highlighting tokens.
    CodeHighlight,
    /// The raw-HTML safe-subset element tree.
    Html,
    /// Image decoding and size probing.
    ImageDecode,
    /// Directory reading (file tree, image folders).
    DirectoryRead,
}

impl RendererKind {
    /// Concurrency class this renderer is limited by
    /// (`docs/design/rendering.md#priority-concurrency`).
    #[must_use]
    pub fn class(self) -> ConcurrencyClass {
        match self {
            Self::Math | Self::Diagram => ConcurrencyClass::Expensive,
            Self::ImageDecode => ConcurrencyClass::ImageDecode,
            Self::DirectoryRead => ConcurrencyClass::DirectoryRead,
            Self::CodeHighlight | Self::Html => ConcurrencyClass::Light,
        }
    }

    /// Stable lowercase name.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Math => "math",
            Self::Diagram => "diagram",
            Self::CodeHighlight => "code_highlight",
            Self::Html => "html",
            Self::ImageDecode => "image_decode",
            Self::DirectoryRead => "directory_read",
        }
    }
}

/// Concurrency budget a task counts against.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ConcurrencyClass {
    /// Math and diagrams: 2 per document, 4 per application.
    Expensive,
    /// Image decoding: 4.
    ImageDecode,
    /// Directory reading: 8.
    DirectoryRead,
    /// Cheap derived work (highlight tokens, HTML trees); not limited by the
    /// specification, bounded by [`crate::SchedulerConfig::light`].
    Light,
}

/// Full identity of a derived-rendering task
/// (`docs/design/rendering.md#committing-asynchronous-results`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TaskIdentity {
    /// Owning document session.
    pub document: DocumentId,
    /// Document epoch.
    pub epoch: Epoch,
    /// Target node.
    pub node: NodeId,
    /// Revision of the node content the task was built from.
    pub node_revision: NodeRevision,
    /// Theme revision the task was built for.
    pub theme_revision: ThemeRevision,
    /// Renderer.
    pub kind: RendererKind,
}

impl TaskIdentity {
    /// The slot this task occupies: one valid-version task per node and renderer.
    #[must_use]
    pub fn slot(&self) -> TaskSlot {
        TaskSlot {
            document: self.document,
            node: self.node,
            kind: self.kind,
        }
    }
}

/// One valid version per (document, node, renderer) (`docs/design/rendering.md#task-states`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TaskSlot {
    /// Document session.
    pub document: DocumentId,
    /// Node.
    pub node: NodeId,
    /// Renderer.
    pub kind: RendererKind,
}

/// Scheduler-assigned task handle; never reused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TaskId(pub u64);

/// Cooperative cancellation flag shared between the owner and the worker.
///
/// Cancelling is idempotent. Work that cannot be aborted ignores it; its
/// result is still rejected on commit.
#[derive(Debug, Clone, Default)]
pub struct CancellationToken(Arc<AtomicBool>);

impl CancellationToken {
    /// A fresh, uncancelled token.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Requests cancellation (idempotent).
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }

    /// Whether cancellation has been requested.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

/// Task state (`docs/design/rendering.md#task-states`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TaskState {
    /// No task for the slot.
    Idle,
    /// Queued (possibly waiting for its debounce timer or a concurrency slot).
    Scheduled,
    /// Handed to an executor.
    Running,
    /// Result validated and committed.
    Ready,
    /// Failed (syntax error, timeout, …); the error was validated and committed.
    Error,
    /// Cancelled by its owner.
    Cancelled,
    /// Superseded or identity mismatch on commit; never enters the view.
    Stale,
}

impl TaskState {
    /// Whether the state is final.
    #[must_use]
    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Ready | Self::Error | Self::Cancelled | Self::Stale
        )
    }
}

/// Scheduling priority; lower sorts first
/// (`docs/design/rendering.md#priority-concurrency`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Priority {
    /// The block being edited.
    ActiveEdit,
    /// Blocks in the visible area.
    Visible,
    /// Blocks around the visible area.
    Preload,
    /// Export snapshot.
    Export,
    /// Other off-screen blocks.
    Offscreen,
}

/// Opaque handle of a resource a task created (temporary file, presentation
/// object, listener, …). The owner maps it to the real resource and releases it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ResourceHandle(pub u64);

/// Something a derived result depends on; used for targeted invalidation
/// (`docs/design/rendering.md#derived-invalidation-scope`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Dependency {
    /// A math label referenced by `\ref` / `\eqref`.
    MathLabel(String),
    /// A document-level macro.
    MathMacro(String),
    /// The automatic numbering sequence.
    MathNumbering,
    /// A file (image, include).
    File(PathBuf),
    /// The theme.
    Theme,
}

/// Size of a presentation in the renderer's logical units (em for math).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LogicalSize {
    /// Width.
    pub width: f64,
    /// Height above the baseline.
    pub height: f64,
    /// Depth below the baseline.
    pub depth: f64,
}

/// Severity of a [`RenderDiagnostic`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DiagnosticSeverity {
    /// The preview could not be produced.
    Error,
    /// The preview was produced with a caveat.
    Warning,
}

/// A diagnostic shown next to the block (`docs/design/rendering.md#error-presentation`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderDiagnostic {
    /// Severity.
    pub severity: DiagnosticSeverity,
    /// Stable error code (also the localization message key suffix).
    pub code: &'static str,
    /// Human-readable detail (not localized; from the renderer).
    pub message: String,
    /// Exact range in the node's source, in Unicode scalar offsets.
    pub range: Option<Range<usize>>,
    /// 1-based line and column (scalar) of `range.start`.
    pub line_column: Option<(usize, usize)>,
}

/// What a worker hands back on success.
#[derive(Debug, Clone, PartialEq)]
pub struct TaskOutput<P> {
    /// Presentation object.
    pub presentation: P,
    /// Non-fatal diagnostics.
    pub diagnostics: Vec<RenderDiagnostic>,
    /// Dependency set.
    pub dependencies: BTreeSet<Dependency>,
    /// Logical size.
    pub size: LogicalSize,
    /// Resources created.
    pub resources: Vec<ResourceHandle>,
}

impl<P> TaskOutput<P> {
    /// An output with only a presentation.
    #[must_use]
    pub fn new(presentation: P, size: LogicalSize) -> Self {
        Self {
            presentation,
            diagnostics: Vec::new(),
            dependencies: BTreeSet::new(),
            size,
            resources: Vec::new(),
        }
    }
}

/// What a worker hands back on failure.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TaskFailure {
    /// Diagnostics (at least one error).
    pub diagnostics: Vec<RenderDiagnostic>,
    /// Resources created before failing.
    pub resources: Vec<ResourceHandle>,
}

/// A committed task result (`docs/design/rendering.md#task-states`).
#[derive(Debug, Clone, PartialEq)]
pub struct TaskResult<P> {
    /// Identity the result was validated against.
    pub identity: TaskIdentity,
    /// [`TaskState::Ready`] or [`TaskState::Error`].
    pub state: TaskState,
    /// Presentation (absent on error).
    pub presentation: Option<P>,
    /// Diagnostics.
    pub diagnostics: Vec<RenderDiagnostic>,
    /// Dependency set.
    pub dependencies: BTreeSet<Dependency>,
    /// Logical size (zero on error).
    pub size: LogicalSize,
    /// Resources now owned by the committed result.
    pub resources: Vec<ResourceHandle>,
}
