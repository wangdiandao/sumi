//! Dirty queue and batch timing (`docs/design/rendering.md#incremental-flow`,
//! `docs/design/rendering.md#unified-scheduling`).

use std::collections::HashMap;
use std::time::Duration;

use sumi_document::DocumentId;
use sumi_syntax::NodeId;

use crate::task::Epoch;

/// Normal syntax-decoration period.
pub const DIRTY_PERIOD: Duration = Duration::from_millis(200);
/// Period in busy mode.
pub const DIRTY_PERIOD_BUSY: Duration = Duration::from_millis(500);
/// Layout fallback schedule on platforms without a frame callback.
pub const FRAME_FALLBACK: Duration = Duration::from_millis(16);

/// Scope of a dirty entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DirtyScope {
    /// Inline decorations.
    Inline,
    /// Block structure.
    BlockStructure,
    /// Layout.
    Layout,
    /// Derived resources (math, diagrams, media).
    DerivedResources,
}

impl DirtyScope {
    fn bit(self) -> u8 {
        match self {
            Self::Inline => 1,
            Self::BlockStructure => 2,
            Self::Layout => 4,
            Self::DerivedResources => 8,
        }
    }
}

/// A merged set of scopes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ScopeSet(u8);

impl ScopeSet {
    /// Adds a scope.
    pub fn insert(&mut self, scope: DirtyScope) {
        self.0 |= scope.bit();
    }

    /// Whether the set contains a scope.
    #[must_use]
    pub fn contains(self, scope: DirtyScope) -> bool {
        self.0 & scope.bit() != 0
    }

    /// Whether the set is empty.
    #[must_use]
    pub fn is_empty(self) -> bool {
        self.0 == 0
    }
}

/// Queue key without the scope: (document, epoch, node).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DirtyNode {
    /// Document.
    pub document: DocumentId,
    /// Epoch.
    pub epoch: Epoch,
    /// Node.
    pub node: NodeId,
}

/// One entry of a taken batch, with its scopes merged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DirtyEntry {
    /// Node.
    pub key: DirtyNode,
    /// Merged scopes.
    pub scopes: ScopeSet,
}

/// Deduplicated dirty queue keyed by (document ID, epoch, node ID, scope).
///
/// [`DirtyQueue::take_batch`] removes only the entries present at that moment;
/// anything marked while the batch is processed waits for the next batch
/// (acceptance R03), and the queue is never cleared wholesale.
#[derive(Debug, Default)]
pub struct DirtyQueue {
    order: Vec<DirtyNode>,
    scopes: HashMap<DirtyNode, ScopeSet>,
    immediate: bool,
    busy: bool,
    last_batch_end: Option<Duration>,
    in_batch: bool,
}

impl DirtyQueue {
    /// An empty queue.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Marks a node dirty in a scope.
    pub fn mark(&mut self, key: DirtyNode, scope: DirtyScope) {
        let set = self.scopes.entry(key).or_insert_with(|| {
            self.order.push(key);
            ScopeSet::default()
        });
        set.insert(scope);
    }

    /// Number of distinct dirty nodes.
    #[must_use]
    pub fn len(&self) -> usize {
        self.order.len()
    }

    /// Whether nothing is dirty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    /// Explicit commands, Enter structural conversions and the save barrier
    /// request processing without waiting for the period.
    pub fn request_immediate(&mut self) {
        self.immediate = true;
    }

    /// Switches busy mode (500 ms period).
    pub fn set_busy(&mut self, busy: bool) {
        self.busy = busy;
    }

    /// When the next batch is due; `None` when empty or a batch is running.
    /// The next period starts after the previous batch completes.
    #[must_use]
    pub fn next_due(&self, now: Duration) -> Option<Duration> {
        if self.order.is_empty() || self.in_batch {
            return None;
        }
        if self.immediate {
            return Some(now);
        }
        let period = if self.busy {
            DIRTY_PERIOD_BUSY
        } else {
            DIRTY_PERIOD
        };
        Some(
            self.last_batch_end
                .map_or(now, |end| (end + period).max(now)),
        )
    }

    /// Takes the current batch, dropping entries whose (document, epoch) is no
    /// longer current. Call [`DirtyQueue::finish_batch`] when done.
    pub fn take_batch(
        &mut self,
        mut is_current: impl FnMut(DocumentId, Epoch) -> bool,
    ) -> Vec<DirtyEntry> {
        self.in_batch = true;
        self.immediate = false;
        let order = std::mem::take(&mut self.order);
        order
            .into_iter()
            .filter_map(|key| {
                let scopes = self.scopes.remove(&key)?;
                is_current(key.document, key.epoch).then_some(DirtyEntry { key, scopes })
            })
            .collect()
    }

    /// Ends the current batch at `now`; the next period starts here.
    pub fn finish_batch(&mut self, now: Duration) {
        self.in_batch = false;
        self.last_batch_end = Some(now);
    }

    /// Drops every entry of a document epoch other than `current`.
    pub fn retire_epochs(&mut self, document: DocumentId, current: Epoch) {
        self.order
            .retain(|k| k.document != document || k.epoch == current);
        self.scopes
            .retain(|k, _| k.document != document || k.epoch == current);
    }
}

/// Allows at most one layout batch commit per display frame
/// (`docs/design/rendering.md#unified-scheduling`).
#[derive(Debug, Default)]
pub struct FrameGate {
    last_frame: Option<u64>,
}

impl FrameGate {
    /// Whether a layout batch may commit in `frame`; records the commit.
    pub fn try_commit(&mut self, frame: u64) -> bool {
        if self.last_frame == Some(frame) {
            return false;
        }
        self.last_frame = Some(frame);
        true
    }
}
