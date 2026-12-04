//! Draft backup and autosave scheduling as a pure state machine
//! (`docs/design/workspace.md#draft-backup-scheduling`,
//! `docs/design/quality.md#controls-search-file-operations`).
//!
//! The scheduler owns no timers. The application feeds it the controlled
//! clock (`now`, milliseconds on a monotonic clock) and arms a single
//! platform timer for [`BackupScheduler::next_wake`]:
//!
//! - **On every committed content change** call
//!   [`on_change`](BackupScheduler::on_change).
//! - **When the timer fires** call [`poll`](BackupScheduler::poll).
//! - **When the UI becomes idle** (no pending input or frame work) call
//!   [`on_idle`](BackupScheduler::on_idle).
//! - **On a document switch or reload** call
//!   [`rebind`](BackupScheduler::rebind) (cancels the pending task, T04).
//!
//! A returned [`BackupTask`] is executed with
//! [`Persistence::run_backup_task`](crate::Persistence::run_backup_task),
//! which re-validates the document identity.

use sumi_document::DocumentId;

/// Outer delay after a content change before the backup becomes eligible.
pub const BACKUP_DELAY_MS: u64 = 1_000;
/// Longest time from the first unprotected change until the backup starts,
/// however long typing continues (U08, T05).
pub const BACKUP_MAX_DELAY_MS: u64 = 10_000;
/// Period of the timed save and backup task (10 minutes).
pub const PERIODIC_BACKUP_MS: u64 = 600_000;

/// A backup (and, with autosave on, save-then-backup) that is due now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BackupTask {
    /// Document the task was scheduled for.
    pub document: DocumentId,
    /// Session epoch the task was scheduled for.
    pub epoch: u64,
    /// Triggered by content changes.
    pub change: bool,
    /// Triggered by the 10-minute timer.
    pub periodic: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pending {
    None,
    /// Outer timer armed for `due`; must start by `deadline` at the latest.
    Delay {
        due: u64,
        deadline: u64,
    },
    /// Outer timer fired; waiting for an idle moment or `deadline`.
    Idle {
        deadline: u64,
    },
}

/// Per-document scheduler of the change-driven and periodic backup task.
#[derive(Debug, Clone)]
pub struct BackupScheduler {
    document: DocumentId,
    epoch: u64,
    pending: Pending,
    next_periodic: u64,
}

impl BackupScheduler {
    /// A scheduler for a document opened at `now`; the first periodic task
    /// is due at `now + PERIODIC_BACKUP_MS`.
    #[must_use]
    pub fn new(document: DocumentId, epoch: u64, now: u64) -> Self {
        Self {
            document,
            epoch,
            pending: Pending::None,
            next_periodic: now.saturating_add(PERIODIC_BACKUP_MS),
        }
    }

    /// Document the scheduler is bound to.
    #[must_use]
    pub fn document(&self) -> DocumentId {
        self.document
    }

    /// A committed content change at `now`: (re)arms the 1000 ms outer
    /// delay without ever moving the 10000 ms deadline of the first
    /// unprotected change.
    pub fn on_change(&mut self, now: u64) {
        self.pending = match self.pending {
            Pending::None => {
                let deadline = now.saturating_add(BACKUP_MAX_DELAY_MS);
                Pending::Delay {
                    due: now.saturating_add(BACKUP_DELAY_MS).min(deadline),
                    deadline,
                }
            }
            Pending::Delay { deadline, .. } => Pending::Delay {
                due: now.saturating_add(BACKUP_DELAY_MS).min(deadline),
                deadline,
            },
            // The outer callback already ran; the idle task will capture the
            // newest content anyway.
            idle @ Pending::Idle { .. } => idle,
        };
    }

    /// Timer callback: advances the outer delay and returns the task once
    /// its deadline or the periodic time has been reached.
    pub fn poll(&mut self, now: u64) -> Option<BackupTask> {
        if let Pending::Delay { due, deadline } = self.pending
            && now >= due
        {
            self.pending = Pending::Idle { deadline };
        }
        let change_due = match self.pending {
            Pending::None => false,
            Pending::Delay { deadline, .. } | Pending::Idle { deadline } => now >= deadline,
        };
        self.fire(now, change_due)
    }

    /// Idle callback: runs the change task if its outer delay has elapsed
    /// (and any periodic task that is due).
    pub fn on_idle(&mut self, now: u64) -> Option<BackupTask> {
        if let Some(task) = self.poll(now) {
            return Some(task);
        }
        let change_due = matches!(self.pending, Pending::Idle { .. });
        self.fire(now, change_due)
    }

    fn fire(&mut self, now: u64, change_due: bool) -> Option<BackupTask> {
        let periodic = now >= self.next_periodic;
        if periodic {
            let behind = (now - self.next_periodic) / PERIODIC_BACKUP_MS + 1;
            self.next_periodic = self
                .next_periodic
                .saturating_add(behind.saturating_mul(PERIODIC_BACKUP_MS));
        }
        if !(change_due || periodic) {
            return None;
        }
        // One task covers both triggers: it always captures the newest text.
        let change = change_due || self.pending != Pending::None;
        self.pending = Pending::None;
        Some(BackupTask {
            document: self.document,
            epoch: self.epoch,
            change,
            periodic,
        })
    }

    /// Absolute time at which [`poll`](Self::poll) must run next.
    #[must_use]
    pub fn next_wake(&self) -> u64 {
        let change = match self.pending {
            Pending::None => u64::MAX,
            Pending::Delay { due, .. } => due,
            Pending::Idle { deadline } => deadline,
        };
        change.min(self.next_periodic)
    }

    /// Whether an outer timer or idle callback is pending.
    #[must_use]
    pub fn is_pending(&self) -> bool {
        self.pending != Pending::None
    }

    /// Whether the outer delay has elapsed and the task waits for idle time.
    #[must_use]
    pub fn awaits_idle(&self) -> bool {
        matches!(self.pending, Pending::Idle { .. })
    }

    /// Cancels the pending change task (idempotent). The periodic timer
    /// keeps running.
    pub fn cancel(&mut self) {
        self.pending = Pending::None;
    }

    /// Binds the scheduler to another document or epoch (document switch,
    /// reload): the pending task of the old binding is cancelled so it can
    /// never write the new content to the old path (T04).
    pub fn rebind(&mut self, document: DocumentId, epoch: u64, now: u64) {
        if (document, epoch) != (self.document, self.epoch) {
            *self = Self::new(document, epoch, now);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOC: DocumentId = DocumentId(1);

    fn task(change: bool, periodic: bool) -> Option<BackupTask> {
        Some(BackupTask {
            document: DOC,
            epoch: 1,
            change,
            periodic,
        })
    }

    #[test]
    fn f10_single_change_backs_up_after_outer_delay_and_idle() {
        let mut s = BackupScheduler::new(DOC, 1, 0);
        assert_eq!(s.next_wake(), PERIODIC_BACKUP_MS);
        s.on_change(0);
        assert_eq!(s.next_wake(), 1_000);
        assert_eq!(s.on_idle(999), None);
        assert_eq!(s.poll(999), None);
        assert_eq!(s.poll(1_000), None);
        assert!(s.awaits_idle());
        assert_eq!(s.next_wake(), 10_000);
        assert_eq!(s.on_idle(1_200), task(true, false));
        assert!(!s.is_pending());
        assert_eq!(s.poll(5_000), None);
    }

    #[test]
    fn f10_busy_ui_runs_backup_at_the_deadline() {
        let mut s = BackupScheduler::new(DOC, 1, 0);
        s.on_change(500);
        assert_eq!(s.poll(1_500), None);
        assert_eq!(s.poll(10_499), None);
        assert_eq!(s.poll(10_500), task(true, false));
    }

    #[test]
    fn t05_u08_continuous_typing_cannot_postpone_past_ten_seconds() {
        let mut s = BackupScheduler::new(DOC, 1, 0);
        let mut fired = Vec::new();
        // A keystroke every 100 ms from 0 to 12 s; the UI is never idle.
        for now in (0..=12_000).step_by(100) {
            s.on_change(now);
            if let Some(t) = s.poll(now) {
                fired.push((now, t));
            }
            // A timer armed for next_wake fires before the next keystroke.
            let wake = s.next_wake();
            if wake < now + 100
                && let Some(t) = s.poll(wake)
            {
                fired.push((wake, t));
            }
        }
        assert!(!fired.is_empty());
        assert!(fired[0].0 <= 10_000, "first backup at {}", fired[0].0);
        assert_eq!(fired[0].0, 10_000);
        assert!(fired[0].1.change);
    }

    #[test]
    fn debounce_moves_due_but_not_deadline() {
        let mut s = BackupScheduler::new(DOC, 1, 0);
        s.on_change(0);
        s.on_change(800);
        assert_eq!(s.next_wake(), 1_800);
        s.on_change(9_500);
        // Capped by the deadline of the first change.
        assert_eq!(s.next_wake(), 10_000);
    }

    #[test]
    fn f10_periodic_task_every_ten_minutes() {
        let mut s = BackupScheduler::new(DOC, 1, 0);
        assert_eq!(s.poll(599_999), None);
        assert_eq!(s.poll(600_000), task(false, true));
        assert_eq!(s.next_wake(), 1_200_000);
        // A late wake-up skips missed periods instead of firing repeatedly.
        assert_eq!(s.poll(1_900_000), task(false, true));
        assert_eq!(s.poll(1_900_001), None);
        assert_eq!(s.next_wake(), 2_400_000);
    }

    #[test]
    fn periodic_and_pending_change_merge_into_one_task() {
        let mut s = BackupScheduler::new(DOC, 1, 0);
        s.on_change(599_500);
        assert_eq!(s.poll(600_000), task(true, true));
        assert!(!s.is_pending());
    }

    #[test]
    fn t04_rebind_cancels_the_pending_idle_task() {
        let mut s = BackupScheduler::new(DOC, 1, 0);
        s.on_change(0);
        assert_eq!(s.poll(1_000), None);
        assert!(s.awaits_idle());
        s.rebind(DocumentId(2), 1, 1_100);
        assert_eq!(s.on_idle(1_200), None);
        assert_eq!(s.poll(20_000), None);
        assert_eq!(s.document(), DocumentId(2));
        // Same binding: nothing is cancelled.
        s.on_change(30_000);
        s.rebind(DocumentId(2), 1, 30_001);
        assert!(s.is_pending());
    }

    #[test]
    fn cancel_is_idempotent() {
        let mut s = BackupScheduler::new(DOC, 1, 0);
        s.on_change(0);
        s.cancel();
        s.cancel();
        assert_eq!(s.on_idle(5_000), None);
        assert_eq!(s.next_wake(), PERIODIC_BACKUP_MS);
    }
}
