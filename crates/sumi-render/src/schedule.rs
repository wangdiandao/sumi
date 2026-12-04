//! Executor-agnostic task scheduler
//! (`docs/design/rendering.md#asynchronous-tasks-caching-rendering-barriers`).
//!
//! [`Scheduler`] is a pure state machine. The owner (the GPUI app, or a test)
//! drives it:
//!
//! 1. [`Scheduler::schedule`] a [`TaskRequest`] whenever a node needs a derived
//!    result. A newer version of the same (document, node, renderer) slot
//!    supersedes the older one: a task still waiting is cancelled, a running
//!    one keeps running but can no longer commit.
//! 2. On every wake-up, call [`Scheduler::dispatch`] and run each returned
//!    [`Dispatch`] on a background executor, and [`Scheduler::expire`] to time
//!    out hung work. [`Scheduler::next_wakeup`] says when to wake up next.
//! 3. Back on the owning thread, hand the worker's outcome to
//!    [`Scheduler::complete`] together with a [`CommitValidator`] that knows the
//!    current document state. Only a [`Completion::Committed`] result may enter
//!    the view.
//! 4. Drain [`Scheduler::take_releases`] and release those resources.

use std::collections::HashMap;
use std::time::Duration;

use sumi_document::DocumentId;
use sumi_syntax::NodeId;

use crate::task::{
    CancellationToken, ConcurrencyClass, Epoch, Priority, ResourceHandle, TaskFailure, TaskId,
    TaskIdentity, TaskOutput, TaskResult, TaskSlot, TaskState,
};

/// Per-node render timeout (`docs/design/rendering.md#error-presentation`).
pub const RENDER_TIMEOUT: Duration = Duration::from_secs(5);
/// Deadline for releasing a terminal task's temporary resources
/// (`docs/design/rendering.md#cancellation-cleanup`).
pub const RELEASE_DEADLINE: Duration = Duration::from_secs(1);
/// Longest continuous main-thread slice of a per-document batch
/// (`docs/design/rendering.md#priority-concurrency`).
pub const MAIN_THREAD_SLICE: Duration = Duration::from_millis(8);

/// Concurrency limits and timeouts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SchedulerConfig {
    /// Expensive (math/diagram) tasks running per document.
    pub expensive_per_document: usize,
    /// Expensive tasks running per application.
    pub expensive_per_app: usize,
    /// Image decoding tasks running.
    pub image_decode: usize,
    /// Directory reading tasks running.
    pub directory_read: usize,
    /// Light tasks running (not set by the specification).
    pub light: usize,
    /// Per-node render timeout.
    pub render_timeout: Duration,
}

impl Default for SchedulerConfig {
    fn default() -> Self {
        Self {
            expensive_per_document: 2,
            expensive_per_app: 4,
            image_decode: 4,
            directory_read: 8,
            light: 8,
            render_timeout: RENDER_TIMEOUT,
        }
    }
}

/// A request to produce a derived result.
#[derive(Debug, Clone)]
pub struct TaskRequest<I> {
    /// Identity of the version to render.
    pub identity: TaskIdentity,
    /// Priority.
    pub priority: Priority,
    /// Trailing debounce: the task is not dispatched before `now + debounce`.
    pub debounce: Duration,
    /// Executor input (for example a prepared formula).
    pub input: I,
}

/// A task handed to the executor.
#[derive(Debug)]
pub struct Dispatch<I> {
    /// Task handle for [`Scheduler::complete`].
    pub id: TaskId,
    /// Identity.
    pub identity: TaskIdentity,
    /// Cancellation token to poll while working.
    pub token: CancellationToken,
    /// Input.
    pub input: I,
}

/// Result of [`Scheduler::cancel`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CancelOutcome {
    /// A pending (timer / queue) task was removed before it started.
    TimerCancelled,
    /// A running task was signalled; its result will not commit.
    RunningSignalled,
    /// The task had already finished or was already cancelled (idempotent).
    AlreadyFinished,
    /// The handle is unknown.
    Unknown,
}

/// Checks whether a finished task still matches the live document: same
/// epoch, node still exists with the same revision, same theme revision.
pub trait CommitValidator {
    /// Whether `identity` is still current.
    fn is_current(&self, identity: &TaskIdentity) -> bool;
}

impl<F: Fn(&TaskIdentity) -> bool> CommitValidator for F {
    fn is_current(&self, identity: &TaskIdentity) -> bool {
        self(identity)
    }
}

/// Outcome of [`Scheduler::complete`].
#[derive(Debug, Clone, PartialEq)]
pub enum Completion<P> {
    /// Validated and committed (state [`TaskState::Ready`] or [`TaskState::Error`]).
    Committed(TaskResult<P>),
    /// Rejected because it was superseded or no longer matches the document;
    /// its resources were queued for release.
    Stale,
    /// Rejected because it was cancelled (including timed out); resources queued.
    Cancelled,
    /// The handle is unknown (already completed); resources queued.
    Unknown,
}

/// A task that exceeded the render timeout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimedOut {
    /// Task.
    pub id: TaskId,
    /// Identity, to show the timeout error on the node.
    pub identity: TaskIdentity,
}

#[derive(Debug)]
struct Entry<I> {
    identity: TaskIdentity,
    priority: Priority,
    state: TaskState,
    token: CancellationToken,
    not_before: Duration,
    started_at: Option<Duration>,
    /// Running work still counts against concurrency limits.
    occupies: bool,
    /// Commit is no longer allowed (superseded / cancelled / timed out).
    doomed: Option<TaskState>,
    input: Option<I>,
}

/// The derived-rendering task scheduler. `I` is the executor input type.
#[derive(Debug)]
pub struct Scheduler<I> {
    config: SchedulerConfig,
    next_id: u64,
    entries: HashMap<TaskId, Entry<I>>,
    current: HashMap<TaskSlot, TaskId>,
    last: HashMap<TaskSlot, (TaskId, TaskState)>,
    releases: Vec<ResourceHandle>,
}

impl<I> Default for Scheduler<I> {
    fn default() -> Self {
        Self::new(SchedulerConfig::default())
    }
}

impl<I> Scheduler<I> {
    /// An empty scheduler.
    #[must_use]
    pub fn new(config: SchedulerConfig) -> Self {
        Self {
            config,
            next_id: 1,
            entries: HashMap::new(),
            current: HashMap::new(),
            last: HashMap::new(),
            releases: Vec::new(),
        }
    }

    /// Configuration.
    #[must_use]
    pub fn config(&self) -> &SchedulerConfig {
        &self.config
    }

    /// Schedules a new version for the request's slot.
    ///
    /// Re-requesting the identical identity while it is still pending or running
    /// returns the existing task (raising its priority if needed) and drops the
    /// new input.
    pub fn schedule(&mut self, request: TaskRequest<I>, now: Duration) -> TaskId {
        let slot = request.identity.slot();
        if let Some(&old) = self.current.get(&slot)
            && let Some(entry) = self.entries.get_mut(&old)
        {
            if entry.identity == request.identity && entry.doomed.is_none() {
                entry.priority = entry.priority.min(request.priority);
                return old;
            }
            self.supersede(old);
        }
        let id = TaskId(self.next_id);
        self.next_id += 1;
        self.entries.insert(
            id,
            Entry {
                identity: request.identity,
                priority: request.priority,
                state: TaskState::Scheduled,
                token: CancellationToken::new(),
                not_before: now + request.debounce,
                started_at: None,
                occupies: false,
                doomed: None,
                input: Some(request.input),
            },
        );
        self.current.insert(slot, id);
        id
    }

    fn supersede(&mut self, id: TaskId) {
        self.doom(id, TaskState::Stale);
    }

    /// Cancels the timer of a pending task, or signals a running one.
    fn doom(&mut self, id: TaskId, as_state: TaskState) -> CancelOutcome {
        let Some(entry) = self.entries.get_mut(&id) else {
            return CancelOutcome::Unknown;
        };
        let slot = entry.identity.slot();
        match entry.state {
            TaskState::Scheduled => {
                entry.token.cancel();
                self.entries.remove(&id);
                self.finish_slot(slot, id, as_state);
                CancelOutcome::TimerCancelled
            }
            TaskState::Running if entry.doomed.is_none() => {
                entry.token.cancel();
                entry.doomed = Some(as_state);
                if self.current.get(&slot) == Some(&id) {
                    self.current.remove(&slot);
                }
                self.last.insert(slot, (id, as_state));
                CancelOutcome::RunningSignalled
            }
            _ => CancelOutcome::AlreadyFinished,
        }
    }

    fn finish_slot(&mut self, slot: TaskSlot, id: TaskId, state: TaskState) {
        if self.current.get(&slot) == Some(&id) {
            self.current.remove(&slot);
        }
        let newer = self
            .last
            .get(&slot)
            .is_some_and(|&(last_id, _)| last_id > id);
        if !newer {
            self.last.insert(slot, (id, state));
        }
    }

    /// Cancels one task (idempotent). Cancelling a pending timer and signalling
    /// running work are distinguished in the outcome.
    pub fn cancel(&mut self, id: TaskId) -> CancelOutcome {
        if !self.entries.contains_key(&id) {
            return if self.last.values().any(|&(last, _)| last == id) {
                CancelOutcome::AlreadyFinished
            } else {
                CancelOutcome::Unknown
            };
        }
        self.doom(id, TaskState::Cancelled)
    }

    /// Cancels every live task whose identity matches `pred`; returns how many
    /// were affected.
    pub fn cancel_where(&mut self, mut pred: impl FnMut(&TaskIdentity) -> bool) -> usize {
        let ids: Vec<TaskId> = self
            .entries
            .iter()
            .filter(|(_, e)| e.doomed.is_none() && pred(&e.identity))
            .map(|(&id, _)| id)
            .collect();
        ids.into_iter()
            .filter(|&id| self.doom(id, TaskState::Cancelled) != CancelOutcome::AlreadyFinished)
            .count()
    }

    /// Cancels all tasks of a node (node deleted).
    pub fn cancel_node(&mut self, document: DocumentId, node: NodeId) -> usize {
        self.cancel_where(|i| i.document == document && i.node == node)
    }

    /// Cancels all tasks of a document (document closed).
    pub fn cancel_document(&mut self, document: DocumentId) -> usize {
        self.cancel_where(|i| i.document == document)
    }

    /// Cancels every task of `document` from an epoch other than `current`
    /// (document switch / reload, `docs/design/rendering.md#derived-invalidation-scope`).
    pub fn retire_epochs(&mut self, document: DocumentId, current: Epoch) -> usize {
        self.cancel_where(|i| i.document == document && i.epoch != current)
    }

    /// Raises queued export tasks of a document to visible priority once the
    /// user actively starts an export; they still yield to the edited block.
    pub fn raise_export(&mut self, document: DocumentId) {
        for e in self.entries.values_mut() {
            if e.identity.document == document && e.priority == Priority::Export {
                e.priority = Priority::Visible;
            }
        }
    }

    /// Changes the priority of a pending task (for example after scrolling).
    pub fn set_priority(&mut self, id: TaskId, priority: Priority) {
        if let Some(e) = self.entries.get_mut(&id) {
            e.priority = priority;
        }
    }

    fn running_count(&self, class: ConcurrencyClass, document: Option<DocumentId>) -> usize {
        self.entries
            .values()
            .filter(|e| {
                e.occupies
                    && e.identity.kind.class() == class
                    && document.is_none_or(|d| e.identity.document == d)
            })
            .count()
    }

    fn has_capacity(&self, identity: &TaskIdentity) -> bool {
        let c = &self.config;
        match identity.kind.class() {
            ConcurrencyClass::Expensive => {
                self.running_count(ConcurrencyClass::Expensive, None) < c.expensive_per_app
                    && self.running_count(ConcurrencyClass::Expensive, Some(identity.document))
                        < c.expensive_per_document
            }
            ConcurrencyClass::ImageDecode => {
                self.running_count(ConcurrencyClass::ImageDecode, None) < c.image_decode
            }
            ConcurrencyClass::DirectoryRead => {
                self.running_count(ConcurrencyClass::DirectoryRead, None) < c.directory_read
            }
            ConcurrencyClass::Light => self.running_count(ConcurrencyClass::Light, None) < c.light,
        }
    }

    /// Starts every due task that fits the concurrency limits, highest
    /// priority first (ties: oldest first).
    pub fn dispatch(&mut self, now: Duration) -> Vec<Dispatch<I>> {
        let mut due: Vec<(Priority, TaskId)> = self
            .entries
            .iter()
            .filter(|(_, e)| e.state == TaskState::Scheduled && e.not_before <= now)
            .map(|(&id, e)| (e.priority, id))
            .collect();
        due.sort_unstable();
        let mut out = Vec::new();
        for (_, id) in due {
            let Some(identity) = self.entries.get(&id).map(|e| e.identity) else {
                continue;
            };
            if !self.has_capacity(&identity) {
                continue;
            }
            let Some(entry) = self.entries.get_mut(&id) else {
                continue;
            };
            let Some(input) = entry.input.take() else {
                continue;
            };
            entry.state = TaskState::Running;
            entry.started_at = Some(now);
            entry.occupies = true;
            out.push(Dispatch {
                id,
                identity,
                token: entry.token.clone(),
                input,
            });
        }
        out
    }

    /// Times out running tasks older than the render timeout. Their tokens are
    /// cancelled, their concurrency slot is freed (the computation may be
    /// unabortable; its late result is rejected), and the owner should show a
    /// timeout error for each returned identity.
    pub fn expire(&mut self, now: Duration) -> Vec<TimedOut> {
        let timeout = self.config.render_timeout;
        let mut out = Vec::new();
        let mut finished = Vec::new();
        for (&id, e) in &mut self.entries {
            let Some(started) = e.started_at else {
                continue;
            };
            if !e.occupies || now < started + timeout {
                continue;
            }
            e.occupies = false;
            e.token.cancel();
            if e.doomed.is_none() {
                e.doomed = Some(TaskState::Cancelled);
                out.push(TimedOut {
                    id,
                    identity: e.identity,
                });
                finished.push((e.identity.slot(), id));
            }
        }
        for (slot, id) in finished {
            self.finish_slot(slot, id, TaskState::Error);
        }
        out.sort_unstable_by_key(|t| t.id);
        out
    }

    /// Earliest time the owner must call back (debounce expiry, timeout, or
    /// pending releases). `None` when idle. Tasks waiting only for a
    /// concurrency slot do not wake the owner; call [`Scheduler::dispatch`]
    /// again after each [`Scheduler::complete`] or [`Scheduler::expire`].
    #[must_use]
    pub fn next_wakeup(&self, now: Duration) -> Option<Duration> {
        if !self.releases.is_empty() {
            return Some(now);
        }
        self.entries
            .values()
            .filter_map(|e| match e.state {
                // Due but blocked by a concurrency limit: woken by `complete`.
                TaskState::Scheduled if e.not_before <= now && !self.has_capacity(&e.identity) => {
                    None
                }
                TaskState::Scheduled => Some(e.not_before.max(now)),
                TaskState::Running if e.occupies => {
                    e.started_at.map(|s| s + self.config.render_timeout)
                }
                _ => None,
            })
            .min()
    }

    /// Commits a finished task after re-validating every identity field.
    pub fn complete<P>(
        &mut self,
        id: TaskId,
        outcome: Result<TaskOutput<P>, TaskFailure>,
        validator: &impl CommitValidator,
    ) -> Completion<P> {
        let resources = match &outcome {
            Ok(o) => o.resources.clone(),
            Err(f) => f.resources.clone(),
        };
        let Some(entry) = self.entries.remove(&id) else {
            self.releases.extend(resources);
            return Completion::Unknown;
        };
        let slot = entry.identity.slot();
        if let Some(doomed) = entry.doomed {
            self.releases.extend(resources);
            return if doomed == TaskState::Stale {
                Completion::Stale
            } else {
                Completion::Cancelled
            };
        }
        if entry.token.is_cancelled() {
            self.releases.extend(resources);
            self.finish_slot(slot, id, TaskState::Cancelled);
            return Completion::Cancelled;
        }
        if self.current.get(&slot) != Some(&id) || !validator.is_current(&entry.identity) {
            self.releases.extend(resources);
            self.finish_slot(slot, id, TaskState::Stale);
            return Completion::Stale;
        }
        let result = match outcome {
            Ok(o) => TaskResult {
                identity: entry.identity,
                state: TaskState::Ready,
                presentation: Some(o.presentation),
                diagnostics: o.diagnostics,
                dependencies: o.dependencies,
                size: o.size,
                resources: o.resources,
            },
            Err(f) => TaskResult {
                identity: entry.identity,
                state: TaskState::Error,
                presentation: None,
                diagnostics: f.diagnostics,
                dependencies: Default::default(),
                size: Default::default(),
                // A failed task keeps nothing; everything it created is released.
                resources: Vec::new(),
            },
        };
        if result.state == TaskState::Error {
            self.releases.extend(resources);
        }
        self.finish_slot(slot, id, result.state);
        Completion::Committed(result)
    }

    /// Resources of terminal, uncommitted results to release now (within
    /// [`RELEASE_DEADLINE`] of the terminal state).
    pub fn take_releases(&mut self) -> Vec<ResourceHandle> {
        std::mem::take(&mut self.releases)
    }

    /// State of a task handle (`None` once forgotten).
    #[must_use]
    pub fn state(&self, id: TaskId) -> Option<TaskState> {
        if let Some(e) = self.entries.get(&id) {
            return Some(e.doomed.unwrap_or(e.state));
        }
        self.last
            .values()
            .find(|&&(last, _)| last == id)
            .map(|&(_, s)| s)
    }

    /// State of the latest version in a slot.
    #[must_use]
    pub fn slot_state(&self, slot: TaskSlot) -> TaskState {
        if let Some(id) = self.current.get(&slot)
            && let Some(e) = self.entries.get(id)
        {
            return e.state;
        }
        self.last
            .get(&slot)
            .map_or(TaskState::Idle, |&(_, state)| state)
    }

    /// Number of live (pending or running) tasks, including doomed running work.
    #[must_use]
    pub fn live_count(&self) -> usize {
        self.entries.len()
    }
}

/// Main-thread work slice: yields after [`MAIN_THREAD_SLICE`] of continuous
/// work or after `max_items` items, whichever comes first.
#[derive(Debug, Clone, Copy)]
pub struct WorkBudget {
    slice: Duration,
    max_items: usize,
    started: Option<Duration>,
    items: usize,
}

impl WorkBudget {
    /// A budget of `slice` time and at most `max_items` items per slice.
    #[must_use]
    pub fn new(slice: Duration, max_items: usize) -> Self {
        Self {
            slice,
            max_items,
            started: None,
            items: 0,
        }
    }

    /// Records one processed item at `now`; returns `true` when the caller
    /// must yield before processing the next item.
    pub fn record(&mut self, now: Duration) -> bool {
        let started = *self.started.get_or_insert(now);
        self.items += 1;
        let exhausted = self.items >= self.max_items || now.saturating_sub(started) >= self.slice;
        if exhausted {
            self.reset();
        }
        exhausted
    }

    /// Starts a new slice (call after yielding).
    pub fn reset(&mut self) {
        self.started = None;
        self.items = 0;
    }

    /// Marks the start of continuous work at `now`.
    pub fn begin(&mut self, now: Duration) {
        self.started.get_or_insert(now);
    }
}
