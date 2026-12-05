//! Math batching (`docs/design/rendering.md#caching-batching`,
//! `docs/design/rendering.md#block-math`).

use std::time::Duration;

use crate::schedule::{MAIN_THREAD_SLICE, WorkBudget};

/// Trailing debounce before a block-math preview starts after a change.
pub const MATH_PREVIEW_DEBOUNCE: Duration = Duration::from_millis(100);
/// Formulas in the initial visible area that may synchronously show a
/// lightweight placeholder or an existing cached result.
pub const INITIAL_SYNC_LIMIT: usize = 8;
/// A batch larger than this yields once before starting.
pub const YIELD_BEFORE_ABOVE: usize = 30;
/// Formulas processed per slice at most.
pub const FORMULAS_PER_SLICE: usize = 60;

/// Splits the initial visible formulas into those handled synchronously and
/// those deferred to tasks.
#[must_use]
pub fn split_initial<T>(visible: &[T]) -> (&[T], &[T]) {
    visible.split_at(visible.len().min(INITIAL_SYNC_LIMIT))
}

/// Next step of a [`MathBatch`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatchStep {
    /// Yield to the event loop, then call [`MathBatch::step`] again.
    Yield,
    /// Process one formula, then call [`MathBatch::processed`].
    Process,
    /// Nothing left.
    Done,
}

/// Main-thread batch over many formulas (for example "Refresh All Math" or
/// preparing cache lookups): more than 30 formulas yield once before starting;
/// afterwards it yields after 60 formulas or 8 ms of continuous work.
#[derive(Debug, Clone, Copy)]
pub struct MathBatch {
    remaining: usize,
    must_yield: bool,
    budget: WorkBudget,
}

impl MathBatch {
    /// A batch of `total` formulas.
    #[must_use]
    pub fn new(total: usize) -> Self {
        Self {
            remaining: total,
            must_yield: total > YIELD_BEFORE_ABOVE,
            budget: WorkBudget::new(MAIN_THREAD_SLICE, FORMULAS_PER_SLICE),
        }
    }

    /// What to do next. Call [`MathBatch::resume`] after yielding.
    pub fn step(&mut self) -> BatchStep {
        if self.remaining == 0 {
            BatchStep::Done
        } else if self.must_yield {
            BatchStep::Yield
        } else {
            BatchStep::Process
        }
    }

    /// The event loop ran; continuous work restarts at `now`.
    pub fn resume(&mut self, now: Duration) {
        self.must_yield = false;
        self.budget.reset();
        self.budget.begin(now);
    }

    /// One formula was processed at `now`.
    pub fn processed(&mut self, now: Duration) {
        self.remaining = self.remaining.saturating_sub(1);
        if self.budget.record(now) && self.remaining > 0 {
            self.must_yield = true;
        }
    }
}
