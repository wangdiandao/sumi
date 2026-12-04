//! Undo/redo history with typing merge rules and budget
//! (`docs/design/editing.md#undo-redo-history`).

use crate::model::{MergeKey, Transaction};

/// Merge window between two consecutive typing transactions.
pub const MERGE_INTERVAL_MS: u64 = 3000;
/// Maximum duration of one merged group.
pub const MERGE_GROUP_MAX_MS: u64 = 15_000;
/// Memory budget for in-memory history.
pub const HISTORY_BYTES: usize = 32 * 1024 * 1024;
/// Default maximum total weight (ordinary transaction 1, full replacement 8).
pub const HISTORY_MAX_WEIGHT: u32 = 160;

/// A group of transactions undone/redone together.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryGroup {
    /// Transactions in commit order.
    pub transactions: Vec<Transaction>,
    weight: u32,
    bytes: usize,
    started_ms: u64,
    last_ms: u64,
    key: Option<MergeKey>,
}

impl HistoryGroup {
    fn new(tx: Transaction, weight: u32) -> Self {
        Self {
            bytes: tx.byte_cost(),
            started_ms: tx.time_ms,
            last_ms: tx.time_ms,
            key: tx.merge,
            transactions: vec![tx],
            weight,
        }
    }
}

/// Document history for one editing surface domain.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct History {
    undo: Vec<HistoryGroup>,
    redo: Vec<HistoryGroup>,
    /// Whether the newest undo group may absorb another typing transaction.
    open: bool,
    max_weight: u32,
}

impl History {
    /// Empty history with the default budget.
    #[must_use]
    pub fn new() -> Self {
        Self {
            max_weight: HISTORY_MAX_WEIGHT,
            ..Self::default()
        }
    }

    /// Records a committed transaction. Discards the redo branch.
    pub fn record(&mut self, tx: Transaction, weight: u32) {
        self.redo.clear();
        if self.open {
            if let (Some(group), Some(key)) = (self.undo.last_mut(), tx.merge) {
                if group.key == Some(key)
                    && tx.time_ms.saturating_sub(group.last_ms) <= MERGE_INTERVAL_MS
                    && tx.time_ms.saturating_sub(group.started_ms) <= MERGE_GROUP_MAX_MS
                {
                    group.last_ms = tx.time_ms;
                    group.bytes += tx.byte_cost();
                    group.transactions.push(tx);
                    self.trim();
                    return;
                }
            }
        }
        self.open = tx.merge.is_some();
        self.undo.push(HistoryGroup::new(tx, weight.max(1)));
        self.trim();
    }

    /// Ends the current typing group (selection move, save, mode switch, …).
    pub fn end_group(&mut self) {
        self.open = false;
    }

    /// Drops all history (clean boundary).
    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.open = false;
    }

    /// Removes whole oldest groups until within budget; never splits a group.
    fn trim(&mut self) {
        loop {
            let weight: u32 = self.undo.iter().map(|g| g.weight).sum();
            let bytes: usize = self.undo.iter().map(|g| g.bytes).sum();
            if (weight <= self.max_weight && bytes <= HISTORY_BYTES) || self.undo.len() <= 1 {
                break;
            }
            self.undo.remove(0);
        }
    }

    /// Whether undo is available.
    #[must_use]
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// Whether redo is available.
    #[must_use]
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Number of undo groups.
    #[must_use]
    pub fn undo_len(&self) -> usize {
        self.undo.len()
    }

    pub(crate) fn pop_undo(&mut self) -> Option<HistoryGroup> {
        self.open = false;
        self.undo.pop()
    }

    pub(crate) fn push_redo(&mut self, g: HistoryGroup) {
        self.redo.push(g);
    }

    pub(crate) fn pop_redo(&mut self) -> Option<HistoryGroup> {
        self.open = false;
        self.redo.pop()
    }

    pub(crate) fn push_undo(&mut self, g: HistoryGroup) {
        self.undo.push(g);
    }
}
