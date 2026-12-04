//! Request identity and cancellation for workspace queries
//! (`docs/design/workspace.md#search-execution`).
//!
//! Every query gets a request id; starting a new query cancels the previous
//! one, and results whose id is no longer current MUST be discarded
//! (acceptance F03: only the latest Quick Open query is kept).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// Cooperative cancellation flag shared between the UI and a background task.
#[derive(Debug, Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    /// A fresh, not yet cancelled token.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Requests cancellation; the task stops at its next check.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }

    /// Whether cancellation was requested.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

/// Identity of one query.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RequestId(pub u64);

/// A started query: its id and the token that cancels it.
#[derive(Debug, Clone)]
pub struct RequestTicket {
    /// Request id to tag results with.
    pub id: RequestId,
    /// Cancelled as soon as a newer request begins.
    pub cancel: CancelToken,
}

/// Hands out request ids and keeps only the latest request alive.
#[derive(Debug, Default)]
pub struct RequestGate {
    latest: AtomicU64,
    current: std::sync::Mutex<Option<CancelToken>>,
}

impl RequestGate {
    /// A gate with no request started yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Starts a new request, cancelling the previous one.
    pub fn begin(&self) -> RequestTicket {
        let id = RequestId(self.latest.fetch_add(1, Ordering::AcqRel) + 1);
        let cancel = CancelToken::new();
        let mut current = self
            .current
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(previous) = current.replace(cancel.clone()) {
            previous.cancel();
        }
        RequestTicket { id, cancel }
    }

    /// Cancels the current request without starting a new one (panel closed).
    pub fn cancel_current(&self) {
        let current = self
            .current
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(token) = current.as_ref() {
            token.cancel();
        }
    }

    /// Whether results tagged with `id` may still be shown.
    #[must_use]
    pub fn is_current(&self, id: RequestId) -> bool {
        self.latest.load(Ordering::Acquire) == id.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newer_request_cancels_and_supersedes_older_one() {
        let gate = RequestGate::new();
        let first = gate.begin();
        assert!(gate.is_current(first.id));
        let second = gate.begin();
        assert!(first.cancel.is_cancelled());
        assert!(!gate.is_current(first.id));
        assert!(gate.is_current(second.id));
        assert!(!second.cancel.is_cancelled());
        gate.cancel_current();
        assert!(second.cancel.is_cancelled());
    }
}
