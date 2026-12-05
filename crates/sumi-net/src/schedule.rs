//! Automatic update-check cadence and the "Remind Me Later" state, as pure
//! logic over an injected monotonic clock.
//!
//! The specification fixes the switch ("Automatically check for updates", on
//! by default) and the prompt actions but not the timing; the constants
//! below are Sumi's choices. The schedule is per process and not persisted:
//! every launch checks once shortly after startup.

use crate::update::CheckTrigger;
use std::time::{Duration, Instant};

/// Delay of the first automatic check after launch, keeping startup free of
/// network work.
pub const STARTUP_DELAY: Duration = Duration::from_secs(10);
/// Interval between automatic checks while the application keeps running.
pub const CHECK_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
/// Interval before retrying after a failed automatic check.
pub const RETRY_INTERVAL: Duration = Duration::from_secs(60 * 60);
/// How long "Remind Me Later" suppresses prompts from automatic checks.
pub const REMIND_LATER_DELAY: Duration = Duration::from_secs(24 * 60 * 60);

/// Scheduling state of automatic update checks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateSchedule {
    next_check: Instant,
    quiet_until: Option<Instant>,
    running: bool,
}

impl UpdateSchedule {
    /// The schedule of a process started at `start`.
    #[must_use]
    pub fn new(start: Instant) -> Self {
        Self {
            next_check: start + STARTUP_DELAY,
            quiet_until: None,
            running: false,
        }
    }

    /// When the next automatic check is due, or `None` while the switch is
    /// off or a check is running (the caller re-asks after either changes).
    #[must_use]
    pub fn next_wake(&self, auto_check: bool) -> Option<Instant> {
        (auto_check && !self.running).then_some(self.next_check)
    }

    /// Whether an automatic check should start at `now`.
    #[must_use]
    pub fn is_due(&self, now: Instant, auto_check: bool) -> bool {
        self.next_wake(auto_check).is_some_and(|at| now >= at)
    }

    /// Marks a check (automatic or manual) as started. Returns `false` when
    /// one is already running; the caller then joins or drops the request.
    pub fn begin(&mut self) -> bool {
        !std::mem::replace(&mut self.running, true)
    }

    /// Records the end of a check at `now` and schedules the next automatic
    /// one: a full interval after success, a shorter retry after failure.
    /// Cancelled checks count as failures.
    pub fn finish(&mut self, now: Instant, succeeded: bool) {
        self.running = false;
        self.next_check = now
            + if succeeded {
                CHECK_INTERVAL
            } else {
                RETRY_INTERVAL
            };
    }

    /// "Remind Me Later": automatic checks stay quiet until
    /// `now + REMIND_LATER_DELAY`.
    pub fn remind_later(&mut self, now: Instant) {
        self.quiet_until = Some(now + REMIND_LATER_DELAY);
        self.next_check = self.next_check.max(now + REMIND_LATER_DELAY);
    }

    /// Whether a found update should open the update window. Manual checks
    /// always prompt; automatic ones respect "Remind Me Later".
    #[must_use]
    pub fn should_prompt(&self, now: Instant, trigger: CheckTrigger) -> bool {
        match trigger {
            CheckTrigger::Manual => true,
            CheckTrigger::Automatic => self.quiet_until.is_none_or(|t| now >= t),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_check_after_startup_then_daily() {
        let t0 = Instant::now();
        let mut s = UpdateSchedule::new(t0);
        assert!(!s.is_due(t0, true));
        assert!(s.is_due(t0 + STARTUP_DELAY, true));
        assert!(!s.is_due(t0 + STARTUP_DELAY, false), "switch off");
        assert_eq!(s.next_wake(false), None);
        assert!(s.begin());
        assert!(!s.begin(), "no concurrent checks");
        assert_eq!(s.next_wake(true), None);
        let done = t0 + Duration::from_secs(12);
        s.finish(done, true);
        assert_eq!(s.next_wake(true), Some(done + CHECK_INTERVAL));
        assert!(!s.is_due(done + CHECK_INTERVAL - Duration::from_secs(1), true));
        assert!(s.is_due(done + CHECK_INTERVAL, true));
    }

    #[test]
    fn failure_retries_sooner() {
        let t0 = Instant::now();
        let mut s = UpdateSchedule::new(t0);
        assert!(s.begin());
        s.finish(t0 + STARTUP_DELAY, false);
        assert_eq!(s.next_wake(true), Some(t0 + STARTUP_DELAY + RETRY_INTERVAL));
    }

    #[test]
    fn remind_me_later() {
        let t0 = Instant::now();
        let mut s = UpdateSchedule::new(t0);
        assert!(s.should_prompt(t0, CheckTrigger::Automatic));
        let now = t0 + Duration::from_secs(60);
        s.remind_later(now);
        let later = now + REMIND_LATER_DELAY;
        assert!(!s.should_prompt(now, CheckTrigger::Automatic));
        assert!(s.should_prompt(now, CheckTrigger::Manual));
        assert!(!s.is_due(later - Duration::from_secs(1), true));
        assert!(s.is_due(later, true));
        assert!(s.should_prompt(later, CheckTrigger::Automatic));
    }
}
