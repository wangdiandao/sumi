//! Global presentation cache (`docs/design/rendering.md#cache-keys`).

use std::collections::{BTreeMap, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;
use std::sync::Arc;

use crate::task::{RendererKind, ThemeRevision};

/// Global presentation cache budget: 64 MiB.
pub const PRESENTATION_CACHE_BUDGET: usize = 64 * 1024 * 1024;

/// Display mode part of a cache key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DisplayMode {
    /// Inline (math in a paragraph).
    Inline,
    /// Block / display.
    Block,
    /// The renderer has no display mode.
    None,
}

/// Image identity part of a cache key.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ImageVersion {
    /// Canonical path.
    pub canonical_path: PathBuf,
    /// File version (for example modification time + size, or content hash).
    pub file_version: u64,
}

/// Cache key; every field the specification requires is explicit.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CacheKey {
    /// Renderer kind.
    pub kind: RendererKind,
    /// Normalized input (kept verbatim, not only hashed).
    pub input: Arc<str>,
    /// Digest of dialect / macros / options.
    pub options: u64,
    /// Font-metrics version.
    pub font_metrics_version: u32,
    /// Theme revision.
    pub theme_revision: ThemeRevision,
    /// Display mode.
    pub display_mode: DisplayMode,
    /// Digest of the numbering environment (math only).
    pub numbering: Option<u64>,
    /// Canonical path and file version (images only).
    pub image: Option<ImageVersion>,
}

/// Deterministic in-process digest of hashable parts.
#[must_use]
pub fn digest<T: Hash + ?Sized>(value: &T) -> u64 {
    let mut h = DefaultHasher::new();
    value.hash(&mut h);
    h.finish()
}

/// Approximate retained size of a cached presentation.
pub trait CacheWeight {
    /// Approximate heap + inline size in bytes.
    fn weight(&self) -> usize;
}

#[derive(Debug)]
struct Slot<V> {
    value: Arc<V>,
    weight: usize,
    tick: u64,
    pins: usize,
}

/// Least-recently-used cache of pure presentation results, bounded by bytes.
///
/// Pinned entries (active tasks and displayed results) are never evicted; the
/// budget may be exceeded temporarily until they are unpinned. Editable
/// component instances are never stored here.
#[derive(Debug)]
pub struct PresentationCache<V> {
    budget: usize,
    used: usize,
    tick: u64,
    slots: HashMap<CacheKey, Slot<V>>,
    lru: BTreeMap<u64, CacheKey>,
}

impl<V: CacheWeight> Default for PresentationCache<V> {
    fn default() -> Self {
        Self::new(PRESENTATION_CACHE_BUDGET)
    }
}

impl<V: CacheWeight> PresentationCache<V> {
    /// A cache with a byte budget.
    #[must_use]
    pub fn new(budget: usize) -> Self {
        Self {
            budget,
            used: 0,
            tick: 0,
            slots: HashMap::new(),
            lru: BTreeMap::new(),
        }
    }

    /// Bytes in use.
    #[must_use]
    pub fn used(&self) -> usize {
        self.used
    }

    /// Number of entries.
    #[must_use]
    pub fn len(&self) -> usize {
        self.slots.len()
    }

    /// Whether the cache is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    fn bump(&mut self, key: &CacheKey) {
        self.tick += 1;
        let tick = self.tick;
        if let Some(slot) = self.slots.get_mut(key) {
            self.lru.remove(&slot.tick);
            slot.tick = tick;
            self.lru.insert(tick, key.clone());
        }
    }

    /// Looks up and marks as recently used.
    pub fn get(&mut self, key: &CacheKey) -> Option<Arc<V>> {
        let value = self.slots.get(key).map(|s| Arc::clone(&s.value))?;
        self.bump(key);
        Some(value)
    }

    /// Whether a key is present (does not touch recency).
    #[must_use]
    pub fn contains(&self, key: &CacheKey) -> bool {
        self.slots.contains_key(key)
    }

    /// Inserts (or replaces) a value and evicts least-recently-used unpinned
    /// entries over budget. Returns the shared value.
    pub fn insert(&mut self, key: CacheKey, value: V) -> Arc<V> {
        let weight = value.weight();
        let value = Arc::new(value);
        let pins = self.remove_inner(&key).map_or(0, |s| s.pins);
        self.tick += 1;
        self.lru.insert(self.tick, key.clone());
        self.used += weight;
        self.slots.insert(
            key,
            Slot {
                value: Arc::clone(&value),
                weight,
                tick: self.tick,
                pins,
            },
        );
        self.evict();
        value
    }

    fn remove_inner(&mut self, key: &CacheKey) -> Option<Slot<V>> {
        let slot = self.slots.remove(key)?;
        self.lru.remove(&slot.tick);
        self.used -= slot.weight;
        Some(slot)
    }

    fn evict(&mut self) {
        if self.used <= self.budget {
            return;
        }
        let order: Vec<CacheKey> = self.lru.values().cloned().collect();
        for key in order {
            if self.used <= self.budget {
                break;
            }
            if self.slots.get(&key).is_some_and(|s| s.pins == 0) {
                self.remove_inner(&key);
            }
        }
    }

    /// Pins an entry (displayed or used by an active task).
    pub fn pin(&mut self, key: &CacheKey) -> bool {
        self.slots.get_mut(key).map(|s| s.pins += 1).is_some()
    }

    /// Releases one pin; may trigger eviction.
    pub fn unpin(&mut self, key: &CacheKey) {
        if let Some(s) = self.slots.get_mut(key) {
            s.pins = s.pins.saturating_sub(1);
        }
        self.evict();
    }

    /// Removes an entry.
    pub fn remove(&mut self, key: &CacheKey) -> Option<Arc<V>> {
        self.remove_inner(key).map(|s| s.value)
    }

    /// Removes every entry for which `pred` returns `true` (for example
    /// "Refresh All Math" drops all math results). Displayed results keep their
    /// shared value; only the cache entry goes.
    pub fn invalidate_where(&mut self, mut pred: impl FnMut(&CacheKey) -> bool) -> usize {
        let keys: Vec<CacheKey> = self
            .slots
            .iter()
            .filter(|(k, _)| pred(k))
            .map(|(k, _)| k.clone())
            .collect();
        for k in &keys {
            self.remove_inner(k);
        }
        keys.len()
    }
}
