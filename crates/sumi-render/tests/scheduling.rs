//! Task scheduling, cache, dirty queue and barrier tests with a controlled
//! clock (`docs/design/rendering.md#asynchronous-tasks-caching-rendering-barriers`).

use std::sync::Arc;
use std::time::Duration;

use pretty_assertions::assert_eq;
use sumi_document::DocumentId;
use sumi_render::math::{BatchStep, MathBatch, split_initial};
use sumi_render::{
    CacheKey, CacheWeight, CancelOutcome, Clock, CommitBarrier, CommitStatus, Completion,
    DependencyInit, DependencyStatus, DiagnosticSeverity, DirtyNode, DirtyQueue, DirtyScope,
    DisplayMode, Epoch, ExportBarrier, ExportIssue, ExportResource, ExportStatus, FrameGate,
    LogicalSize, ManualClock, NodeRevision, PendingSurface, PresentationCache, PreviewSlot,
    Priority, ReadinessStages, RenderDiagnostic, RendererKind, ResourceHandle, Scheduler,
    SchedulerConfig, Stage, StageStatus, TaskFailure, TaskIdentity, TaskOutput, TaskRequest,
    TaskState, ThemeRevision,
};
use sumi_syntax::NodeId;

const MS: Duration = Duration::from_millis(1);

fn identity(doc: u64, node: u64, rev: u64, kind: RendererKind) -> TaskIdentity {
    TaskIdentity {
        document: DocumentId(doc),
        epoch: Epoch(1),
        node: NodeId(node),
        node_revision: NodeRevision(rev),
        theme_revision: ThemeRevision(1),
        kind,
    }
}

fn request(identity: TaskIdentity, priority: Priority) -> TaskRequest<u64> {
    TaskRequest {
        identity,
        priority,
        debounce: Duration::ZERO,
        input: identity.node.0,
    }
}

fn output(resources: &[u64]) -> Result<TaskOutput<&'static str>, TaskFailure> {
    let mut o = TaskOutput::new("svg", LogicalSize::default());
    o.resources = resources.iter().copied().map(ResourceHandle).collect();
    Ok(o)
}

fn always(_: &TaskIdentity) -> bool {
    true
}

#[test]
fn ready_only_after_validated_commit() {
    let clock = ManualClock::new();
    let mut s = Scheduler::default();
    let id = s.schedule(
        TaskRequest {
            debounce: 100 * MS,
            ..request(identity(1, 1, 1, RendererKind::Math), Priority::ActiveEdit)
        },
        clock.now(),
    );
    assert_eq!(s.state(id), Some(TaskState::Scheduled));
    assert!(s.dispatch(clock.now()).is_empty(), "debounce pending");
    assert_eq!(s.next_wakeup(clock.now()), Some(100 * MS));
    clock.advance(100 * MS);
    let work = s.dispatch(clock.now());
    assert_eq!(work.len(), 1);
    assert_eq!(s.state(id), Some(TaskState::Running));
    let Completion::Committed(r) = s.complete(id, output(&[]), &always) else {
        panic!()
    };
    assert_eq!(r.state, TaskState::Ready);
    assert_eq!(s.state(id), Some(TaskState::Ready));
    assert_eq!(
        s.slot_state(identity(1, 1, 1, RendererKind::Math).slot()),
        TaskState::Ready
    );
}

#[test]
fn continuous_input_cancels_unstarted_tasks() {
    let mut s = Scheduler::default();
    let mut ids = Vec::new();
    for rev in 1..=3 {
        ids.push(s.schedule(
            TaskRequest {
                debounce: 100 * MS,
                ..request(
                    identity(1, 1, rev, RendererKind::Math),
                    Priority::ActiveEdit,
                )
            },
            rev as u32 * 30 * MS,
        ));
    }
    // Superseded timers are cancelled; only the latest version is remembered.
    assert_eq!(s.state(ids[1]), Some(TaskState::Stale));
    assert_ne!(s.state(ids[0]), Some(TaskState::Scheduled));
    assert_eq!(s.live_count(), 1);
    let work = s.dispatch(190 * MS);
    assert_eq!(work.len(), 1);
    assert_eq!(work[0].identity.node_revision, NodeRevision(3));
}

#[test]
fn identical_request_is_deduplicated() {
    let mut s = Scheduler::default();
    let i = identity(1, 1, 1, RendererKind::Math);
    let a = s.schedule(request(i, Priority::Offscreen), Duration::ZERO);
    let b = s.schedule(request(i, Priority::Visible), Duration::ZERO);
    assert_eq!(a, b);
    assert_eq!(s.live_count(), 1);
}

#[test]
fn concurrency_limits_and_priority_order() {
    let mut s = Scheduler::new(SchedulerConfig::default());
    // Document 1: 3 math tasks; document 2: 3 diagram tasks; plus images.
    for n in 1..=3 {
        s.schedule(
            request(identity(1, n, 1, RendererKind::Math), Priority::Offscreen),
            Duration::ZERO,
        );
        s.schedule(
            request(identity(2, n, 1, RendererKind::Diagram), Priority::Visible),
            Duration::ZERO,
        );
    }
    for n in 10..16 {
        s.schedule(
            request(
                identity(1, n, 1, RendererKind::ImageDecode),
                Priority::Visible,
            ),
            Duration::ZERO,
        );
    }
    let work = s.dispatch(Duration::ZERO);
    let count = |doc: u64, kind| {
        work.iter()
            .filter(|w| w.identity.document == DocumentId(doc) && w.identity.kind == kind)
            .count()
    };
    // 2 per document, 4 per app; visible document 2 goes first.
    assert_eq!(count(2, RendererKind::Diagram), 2);
    assert_eq!(count(1, RendererKind::Math), 2);
    assert_eq!(count(1, RendererKind::ImageDecode), 4);
    assert!(s.dispatch(Duration::ZERO).is_empty());
    // Finishing one frees a slot.
    let done = work
        .iter()
        .find(|w| w.identity.kind == RendererKind::Math)
        .unwrap();
    s.complete(done.id, output(&[]), &always);
    let more = s.dispatch(Duration::ZERO);
    assert_eq!(more.len(), 1);
    assert_eq!(more[0].identity.kind, RendererKind::Math);
}

#[test]
fn export_priority_is_raised_but_stays_below_active_edit() {
    let mut s = Scheduler::new(SchedulerConfig {
        expensive_per_document: 1,
        ..SchedulerConfig::default()
    });
    s.schedule(
        request(identity(1, 1, 1, RendererKind::Math), Priority::Export),
        Duration::ZERO,
    );
    s.schedule(
        request(identity(1, 2, 1, RendererKind::Math), Priority::Preload),
        Duration::ZERO,
    );
    s.raise_export(DocumentId(1));
    let w = s.dispatch(Duration::ZERO);
    assert_eq!(w[0].identity.node, NodeId(1));
}

#[test]
fn r05_deleted_node_and_epoch_switch_are_not_resurrected() {
    let mut s = Scheduler::default();
    let a = identity(1, 1, 1, RendererKind::Diagram);
    let id = s.schedule(request(a, Priority::Visible), Duration::ZERO);
    let work = s.dispatch(Duration::ZERO);
    assert_eq!(s.cancel_node(DocumentId(1), NodeId(1)), 1);
    assert!(work[0].token.is_cancelled());
    assert!(matches!(
        s.complete(id, output(&[7]), &always),
        Completion::Cancelled
    ));
    assert_eq!(s.take_releases(), [ResourceHandle(7)]);

    // Old epoch finishes after a document switch.
    let old = s.schedule(request(a, Priority::Visible), Duration::ZERO);
    s.dispatch(Duration::ZERO);
    s.retire_epochs(DocumentId(1), Epoch(2));
    let fresh = TaskIdentity {
        epoch: Epoch(2),
        ..a
    };
    let new = s.schedule(request(fresh, Priority::Visible), Duration::ZERO);
    s.dispatch(Duration::ZERO);
    let current = |i: &TaskIdentity| i.epoch == Epoch(2);
    assert!(matches!(
        s.complete(old, output(&[]), &current),
        Completion::Cancelled
    ));
    assert!(matches!(
        s.complete(new, output(&[]), &current),
        Completion::Committed(_)
    ));
}

#[test]
fn r06_old_theme_result_is_discarded() {
    let mut s = Scheduler::default();
    let i = identity(1, 1, 1, RendererKind::Diagram);
    let id = s.schedule(request(i, Priority::Visible), Duration::ZERO);
    s.dispatch(Duration::ZERO);
    let theme2 = |i: &TaskIdentity| i.theme_revision == ThemeRevision(2);
    assert!(matches!(
        s.complete(id, output(&[3]), &theme2),
        Completion::Stale
    ));
    assert_eq!(s.state(id), Some(TaskState::Stale));
    assert_eq!(s.take_releases(), [ResourceHandle(3)]);
}

#[test]
fn cancellation_is_idempotent_and_distinguishes_timer_from_running() {
    let mut s = Scheduler::default();
    let pending = s.schedule(
        TaskRequest {
            debounce: 100 * MS,
            ..request(identity(1, 1, 1, RendererKind::Math), Priority::Visible)
        },
        Duration::ZERO,
    );
    let running = s.schedule(
        request(identity(1, 2, 1, RendererKind::Math), Priority::Visible),
        Duration::ZERO,
    );
    s.dispatch(Duration::ZERO);
    assert_eq!(s.cancel(pending), CancelOutcome::TimerCancelled);
    assert_eq!(s.cancel(pending), CancelOutcome::AlreadyFinished);
    assert_eq!(s.cancel(running), CancelOutcome::RunningSignalled);
    assert_eq!(s.cancel(running), CancelOutcome::AlreadyFinished);
    assert_eq!(s.state(running), Some(TaskState::Cancelled));
    assert!(matches!(
        s.complete(running, output(&[]), &always),
        Completion::Cancelled
    ));
    assert!(matches!(
        s.complete(running, output(&[9]), &always),
        Completion::Unknown
    ));
    assert_eq!(s.take_releases(), [ResourceHandle(9)]);
    assert_eq!(s.cancel(sumi_render::TaskId(999)), CancelOutcome::Unknown);
}

#[test]
fn r09_timeouts_free_the_slot_and_reject_late_results() {
    let clock = ManualClock::new();
    let mut s = Scheduler::new(SchedulerConfig {
        expensive_per_document: 1,
        ..SchedulerConfig::default()
    });
    let slow = s.schedule(
        request(identity(1, 1, 1, RendererKind::Diagram), Priority::Visible),
        clock.now(),
    );
    s.schedule(
        request(identity(1, 2, 1, RendererKind::Diagram), Priority::Visible),
        clock.now(),
    );
    assert_eq!(s.dispatch(clock.now()).len(), 1);
    assert_eq!(s.next_wakeup(clock.now()), Some(Duration::from_secs(5)));
    clock.advance(Duration::from_millis(4999));
    assert!(s.expire(clock.now()).is_empty());
    clock.advance(MS);
    let timed_out = s.expire(clock.now());
    assert_eq!(timed_out.len(), 1);
    assert_eq!(timed_out[0].id, slow);
    assert_eq!(s.state(slow), Some(TaskState::Cancelled));
    assert_eq!(
        s.slot_state(identity(1, 1, 1, RendererKind::Diagram).slot()),
        TaskState::Error
    );
    assert_eq!(s.dispatch(clock.now()).len(), 1, "slot freed");
    assert!(matches!(
        s.complete(slow, output(&[1]), &always),
        Completion::Cancelled
    ));
}

#[test]
fn failure_commits_error_and_releases_resources() {
    let mut s: Scheduler<u64> = Scheduler::default();
    let id = s.schedule(
        request(identity(1, 1, 1, RendererKind::Math), Priority::Visible),
        Duration::ZERO,
    );
    s.dispatch(Duration::ZERO);
    let diag = RenderDiagnostic {
        severity: DiagnosticSeverity::Error,
        code: "math.parse",
        message: "x".into(),
        range: Some(0..1),
        line_column: Some((1, 1)),
    };
    let c = s.complete::<()>(
        id,
        Err(TaskFailure {
            diagnostics: vec![diag.clone()],
            resources: vec![ResourceHandle(4)],
        }),
        &always,
    );
    let Completion::Committed(r) = c else {
        panic!()
    };
    assert_eq!(r.state, TaskState::Error);
    assert_eq!(r.diagnostics, [diag]);
    assert_eq!(s.take_releases(), [ResourceHandle(4)]);
}

struct Blob(usize);

impl CacheWeight for Blob {
    fn weight(&self) -> usize {
        self.0
    }
}

fn key(n: u64) -> CacheKey {
    CacheKey {
        kind: RendererKind::Math,
        input: Arc::from(n.to_string()),
        options: 0,
        font_metrics_version: 1,
        theme_revision: ThemeRevision(1),
        display_mode: DisplayMode::Block,
        numbering: None,
        image: None,
    }
}

#[test]
fn cache_evicts_least_recently_used_but_keeps_pinned() {
    let mut c = PresentationCache::new(100);
    c.insert(key(1), Blob(40));
    c.insert(key(2), Blob(40));
    assert!(c.pin(&key(1)));
    c.get(&key(2));
    c.insert(key(3), Blob(40));
    // 1 is least recently used but pinned; 2 goes instead.
    assert!(c.contains(&key(1)) && !c.contains(&key(2)) && c.contains(&key(3)));
    assert_eq!(c.used(), 80);
    c.insert(key(4), Blob(40));
    assert!(c.contains(&key(1)) && !c.contains(&key(3)));
    c.unpin(&key(1));
    c.insert(key(5), Blob(40));
    assert!(!c.contains(&key(1)));
    assert_eq!(c.used(), 80);
    assert_eq!(c.invalidate_where(|k| k.kind == RendererKind::Math), 2);
    assert!(c.is_empty());
    assert_eq!(PresentationCache::<Blob>::default().len(), 0);
    assert_eq!(sumi_render::PRESENTATION_CACHE_BUDGET, 64 * 1024 * 1024);
}

#[test]
fn r03_dirty_entries_added_while_processing_are_kept() {
    let mut q = DirtyQueue::new();
    let node = |n| DirtyNode {
        document: DocumentId(1),
        epoch: Epoch(1),
        node: NodeId(n),
    };
    q.mark(node(1), DirtyScope::Inline);
    q.mark(node(1), DirtyScope::Layout);
    q.mark(node(2), DirtyScope::Inline);
    q.mark(
        DirtyNode {
            epoch: Epoch(0),
            ..node(3)
        },
        DirtyScope::Inline,
    );
    assert_eq!(q.next_due(Duration::ZERO), Some(Duration::ZERO));
    let batch = q.take_batch(|_, e| e == Epoch(1));
    assert_eq!(batch.len(), 2);
    assert!(
        batch[0].scopes.contains(DirtyScope::Inline)
            && batch[0].scopes.contains(DirtyScope::Layout)
    );
    q.mark(node(1), DirtyScope::Inline);
    assert_eq!(q.next_due(10 * MS), None, "batch in progress");
    q.finish_batch(10 * MS);
    assert_eq!(q.len(), 1);
    assert_eq!(q.next_due(10 * MS), Some(210 * MS));
    q.set_busy(true);
    assert_eq!(q.next_due(10 * MS), Some(510 * MS));
    q.request_immediate();
    assert_eq!(q.next_due(10 * MS), Some(10 * MS));

    let mut gate = FrameGate::default();
    assert!(gate.try_commit(1));
    assert!(!gate.try_commit(1));
    assert!(gate.try_commit(2));
}

#[test]
fn save_barrier_timeouts() {
    let comp = PendingSurface {
        surface: 1,
        composition: true,
    };
    let local = PendingSurface {
        surface: 2,
        composition: false,
    };
    let mut b = CommitBarrier::new(Duration::ZERO, vec![comp, local]);
    assert_eq!(
        b.poll(Duration::ZERO, true),
        CommitStatus::Waiting {
            until: Duration::from_secs(2)
        }
    );
    assert!(matches!(
        b.poll(Duration::from_secs(2), true),
        CommitStatus::TimedOut { .. }
    ));
    b.committed(1);
    assert_eq!(
        b.poll(Duration::from_secs(2), true),
        CommitStatus::Waiting {
            until: Duration::from_secs(5)
        }
    );
    assert_eq!(
        b.poll(Duration::from_secs(5), true),
        CommitStatus::TimedOut {
            unfinished: vec![local],
            model_inconsistent: false
        }
    );
    b.committed(2);
    assert_eq!(b.poll(Duration::from_secs(6), true), CommitStatus::Ready);
    assert!(matches!(
        b.poll(Duration::from_secs(6), false),
        CommitStatus::TimedOut {
            model_inconsistent: true,
            ..
        }
    ));
}

#[test]
fn export_barrier_commit_freeze_resources_and_decisions() {
    let math = ExportResource {
        node: NodeId(1),
        kind: RendererKind::Math,
    };
    let image = ExportResource {
        node: NodeId(2),
        kind: RendererKind::ImageDecode,
    };
    let local = PendingSurface {
        surface: 9,
        composition: false,
    };
    // Commit step aborts on timeout.
    let mut aborted = ExportBarrier::new(Duration::ZERO, vec![local]);
    assert!(matches!(
        aborted.poll(Duration::from_secs(5), true),
        ExportStatus::Aborted { .. }
    ));

    let mut b = ExportBarrier::new(Duration::ZERO, vec![local]);
    assert!(matches!(
        b.poll(Duration::ZERO, true),
        ExportStatus::Committing(_)
    ));
    b.committed(9);
    assert!(matches!(
        b.poll(Duration::from_secs(1), true),
        ExportStatus::Committing(CommitStatus::Ready)
    ));
    assert!(b.freeze(42, Duration::from_secs(1), [math, image]));
    assert_eq!(
        b.poll(Duration::from_secs(2), true),
        ExportStatus::Preparing {
            revision: 42,
            pending: 2,
            deadline: Duration::from_secs(31)
        }
    );
    b.resource_ready(math);
    assert!(matches!(
        b.poll(Duration::from_secs(31), true),
        ExportStatus::NeedsDecision { revision: 42, ref issues } if issues == &[(image, ExportIssue::TimedOut)]
    ));
    b.continue_with_placeholders();
    assert_eq!(
        b.poll(Duration::from_secs(32), true),
        ExportStatus::Ready {
            revision: 42,
            issues: vec![(image, ExportIssue::TimedOut)]
        }
    );

    let mut strict = ExportBarrier::new(Duration::ZERO, vec![]);
    strict.freeze(1, Duration::ZERO, [math]);
    strict.resource_failed(math, vec![]);
    assert!(matches!(
        strict.poll(MS, true),
        ExportStatus::NeedsDecision { .. }
    ));
    strict.cancel();
    assert_eq!(strict.poll(MS, true), ExportStatus::Cancelled);

    let mut ok = ExportBarrier::new(Duration::ZERO, vec![]);
    ok.freeze(1, Duration::ZERO, [math]);
    ok.resource_ready(math);
    assert_eq!(
        ok.poll(MS, true),
        ExportStatus::Ready {
            revision: 1,
            issues: vec![]
        }
    );
}

#[test]
fn readiness_stages_are_independent() {
    let mut s = ReadinessStages::new();
    s.ready(Stage::TextAvailable);
    s.set(Stage::VisibleResourcesStable, StageStatus::Failed(vec![]));
    s.cancel_pending();
    assert_eq!(*s.status(Stage::TextAvailable), StageStatus::Ready);
    assert_eq!(*s.status(Stage::ModelValid), StageStatus::Cancelled);
    assert_eq!(
        *s.status(Stage::VisibleResourcesStable),
        StageStatus::Failed(vec![])
    );
    s.invalidate(Stage::ModelValid);
    assert_eq!(*s.status(Stage::ModelValid), StageStatus::Pending);
}

#[test]
fn preview_not_updated_is_flagged() {
    let mut slot = PreviewSlot::new();
    let v = slot.view(NodeRevision(1));
    assert!(
        v.presentation.is_none() && !v.not_updated,
        "source text, never blank"
    );
    slot.commit_ready(NodeRevision(1), Arc::new("old"));
    slot.commit_error(NodeRevision(2), vec![]);
    let v = slot.view(NodeRevision(2));
    assert_eq!(v.presentation.as_deref(), Some(&"old"));
    assert!(v.not_updated);
    slot.set_keep_last_good(false);
    assert!(slot.view(NodeRevision(2)).presentation.is_none());
    slot.commit_ready(NodeRevision(3), Arc::new("new"));
    let v = slot.view(NodeRevision(3));
    assert!(!v.not_updated && v.diagnostics.is_empty());
}

#[test]
fn dependency_init_notice_failure_and_single_auto_retry() {
    let mut d = DependencyInit::start(Duration::ZERO);
    assert_eq!(
        d.poll(Duration::from_secs(4)),
        DependencyStatus::Initializing
    );
    assert_eq!(
        d.poll(Duration::from_secs(5)),
        DependencyStatus::LoadingNotice
    );
    assert_eq!(d.poll(Duration::from_secs(10)), DependencyStatus::Retrying);
    assert_eq!(
        d.poll(Duration::from_secs(11)),
        DependencyStatus::Initializing
    );
    assert_eq!(d.poll(Duration::from_secs(20)), DependencyStatus::Retryable);
    assert_eq!(d.poll(Duration::from_secs(60)), DependencyStatus::Retryable);
    d.user_retry(Duration::from_secs(60));
    d.succeed();
    assert_eq!(d.poll(Duration::from_secs(61)), DependencyStatus::Ready);
}

#[test]
fn math_batch_yields_per_spec() {
    assert_eq!(split_initial(&[0; 12]).0.len(), 8);
    let mut small = MathBatch::new(30);
    assert_eq!(small.step(), BatchStep::Process);

    let mut b = MathBatch::new(130);
    assert_eq!(b.step(), BatchStep::Yield);
    b.resume(Duration::ZERO);
    let mut processed = 0;
    let mut yields = Vec::new();
    loop {
        match b.step() {
            BatchStep::Done => break,
            BatchStep::Yield => {
                yields.push(processed);
                b.resume(Duration::ZERO);
            }
            BatchStep::Process => {
                processed += 1;
                b.processed(Duration::ZERO);
            }
        }
    }
    assert_eq!(processed, 130);
    assert_eq!(yields, [60, 120]);

    // 8 ms of continuous work forces a yield before 60 formulas.
    let mut b = MathBatch::new(10);
    b.resume(Duration::ZERO);
    b.processed(MS);
    assert_eq!(b.step(), BatchStep::Process);
    b.processed(8 * MS);
    assert_eq!(b.step(), BatchStep::Yield);
}
