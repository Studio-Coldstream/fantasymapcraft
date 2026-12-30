//! Derivations, their keys and the cache of their outputs (HP-11 §2, rules 1, 2, 6; architecture
//! §2.6, §3.4).
//!
//! **Keys.** A derivation's output is a function of its inputs, its algorithm version and its
//! parameters (rule 1), so its [`CacheKey`] is exactly those: the derivation's id and version and
//! a set of [`Stamp`]s naming the inputs by their cache identities (an object's generation, a
//! semantic or content hash) and the parameters by value. Two keys are equal only when all of that
//! is; the cache compares whole keys, never a digest of them, so a hit cannot alias another
//! state.
//!
//! **The cache** is evictable (§3.4): it holds outputs within a byte and entry budget and evicts
//! the least recently used first. **The byte budget bounds the bytes we account**, an upper
//! bound of what each entry keeps alive: the output's own count ([`Derivation::bytes`]: buffers
//! by capacity, owned strings, `Arc`s), the key in both maps with its stamps, a worst-case share
//! of the maps' B-tree nodes, and the `Arc`'s counts. Allocator headers and fragmentation are not
//! counted. Use is counted by a logical counter, not a clock, so the same
//! sequence of calls evicts the same entries on every run.

use std::collections::BTreeMap;
use std::sync::Arc;

use fantasymapcraft_base::ObjectId;
use fantasymapcraft_doc::Generation;

use crate::graph::{Graph, Spec};
use crate::{DeriveError, Work};

/// The most stamps a key holds.
pub const MAX_STAMPS: u64 = 1 << 16;
/// The largest byte budget [`CacheBudget::new`] accepts (1 TiB).
pub const MAX_CACHE_BYTES: u64 = 1 << 40;
/// The most entries [`CacheBudget::new`] accepts.
pub const MAX_CACHE_ENTRIES: u64 = 1 << 24;

/// One input or parameter of a derivation, by its identity.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Stamp {
    /// An object at one generation: equal generations name equal content (§2.6).
    Object { id: ObjectId, generation: Generation },
    /// Content named by a hash: a map's semantic hash, a pack's content hash.
    Hash { input: &'static str, hash: [u8; 32] },
    /// A parameter by value: a level of detail, a coordinate, an id, a recipe version (wide
    /// enough for any `i64` or `u64`).
    Value { input: &'static str, value: i128 },
}

/// A derivation's id and version with its stamps, sorted and without repeats, so the order in
/// which inputs were listed does not matter.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CacheKey {
    derivation: &'static str,
    version: u32,
    stamps: Vec<Stamp>,
}

impl CacheKey {
    /// The key of `spec` over `stamps`: refused past [`MAX_STAMPS`] stamps or for a spec that is
    /// not valid.
    pub fn new(spec: &Spec, stamps: Vec<Stamp>) -> Result<Self, DeriveError> {
        spec.validate()?;
        if u64::try_from(stamps.len()).unwrap_or(u64::MAX) > MAX_STAMPS {
            return Err(DeriveError::TooMany { field: "stamps", max: MAX_STAMPS });
        }
        let mut stamps = stamps;
        stamps.sort();
        stamps.dedup();
        Ok(Self { derivation: spec.id, version: spec.version, stamps })
    }

    pub fn derivation(&self) -> &'static str {
        self.derivation
    }

    pub fn version(&self) -> u32 {
        self.version
    }

    pub fn stamps(&self) -> &[Stamp] {
        &self.stamps
    }
}

/// A derivation (HP-11 §2): a pure function of its declared inputs (rule 1).
///
/// [`Derivation::stamps`] names every input and parameter [`Derivation::derive`] reads; reading
/// anything else breaks the cache. Both charge their [`Work`] before the work they do.
pub trait Derivation {
    const SPEC: Spec;
    type Input<'a>;
    type Output;

    /// The inputs' identities and the parameters, for the [`CacheKey`].
    fn stamps(input: &Self::Input<'_>, work: &mut Work<'_>) -> Result<Vec<Stamp>, DeriveError>;

    fn derive(input: &Self::Input<'_>, work: &mut Work<'_>) -> Result<Self::Output, DeriveError>;

    /// The bytes the output keeps alive, nested allocations included, for the cache's budget;
    /// `None` when the count passes `u64::MAX` (such an output is not cached).
    fn bytes(output: &Self::Output) -> Option<u64>;
}

/// How much a [`Cache`] may hold: 1 to [`MAX_CACHE_BYTES`] bytes and 1 to [`MAX_CACHE_ENTRIES`]
/// entries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CacheBudget {
    max_bytes: u64,
    max_entries: u64,
}

impl CacheBudget {
    pub fn new(max_bytes: u64, max_entries: u64) -> Result<Self, DeriveError> {
        if !(1..=MAX_CACHE_BYTES).contains(&max_bytes) {
            return Err(DeriveError::OutOfRange { field: "cache.max_bytes" });
        }
        if !(1..=MAX_CACHE_ENTRIES).contains(&max_entries) {
            return Err(DeriveError::OutOfRange { field: "cache.max_entries" });
        }
        Ok(Self { max_bytes, max_entries })
    }

    pub fn max_bytes(&self) -> u64 {
        self.max_bytes
    }

    pub fn max_entries(&self) -> u64 {
        self.max_entries
    }
}

/// What [`Cache::insert`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stored {
    /// The output is cached; `evicted` older entries made room.
    Yes { evicted: u64 },
    /// The output alone is larger than the whole budget, so it was not cached.
    TooLarge,
}

/// An upper bound on the bytes of one `BTreeMap<K, V>` node in the standard library: at most 11
/// keys and 11 values (its `B` is 6, so a node holds up to `2B − 1`), 12 child pointers for an
/// internal node, and a header (parent pointer, index and length) with padding, bounded by four
/// words.
///
/// **Why one node per entry bounds a map:** every node of a non-empty map holds at least one entry
/// (the root at least one, every other node at least `B − 1`), so a map of `n` entries has at most
/// `n` nodes. The cache drops its maps when it empties, so an empty cache holds no node.
fn btree_node_bound(key: usize, value: usize) -> Option<usize> {
    key.checked_add(value)?.checked_mul(11)?.checked_add(12 * size_of::<usize>())?.checked_add(4 * size_of::<usize>())
}

/// What the cache itself keeps for an entry under `key`: the key in both maps (the original with
/// its stamps' capacity, the clone with their length), one worst-case node of each map
/// ([`btree_node_bound`]), and the `Arc`'s counts. `None` past `u64::MAX`.
fn entry_bytes<V>(key: &CacheKey) -> Option<u64> {
    let each = |count: usize, size: usize| u64::try_from(count).ok()?.checked_mul(u64::try_from(size).ok()?);
    let slots_node = btree_node_bound(size_of::<CacheKey>(), size_of::<Slot<V>>())?;
    let by_use_node = btree_node_bound(size_of::<u64>(), size_of::<CacheKey>())?;
    let fixed = each(1, slots_node.checked_add(by_use_node)?.checked_add(2 * size_of::<usize>())?)?;
    let stamps = each(key.stamps.capacity().checked_add(key.stamps.len())?, size_of::<Stamp>())?;
    fixed.checked_add(stamps)
}

#[derive(Debug)]
struct Slot<V> {
    value: Arc<V>,
    bytes: u64,
    used: u64,
}

/// Outputs of type `V` by key, within a [`CacheBudget`], least recently used evicted first.
#[derive(Debug)]
pub struct Cache<V> {
    budget: CacheBudget,
    slots: BTreeMap<CacheKey, Slot<V>>,
    /// Keys by last use, oldest first; every slot appears once.
    by_use: BTreeMap<u64, CacheKey>,
    clock: u64,
    bytes: u64,
}

impl<V> Cache<V> {
    pub fn new(budget: CacheBudget) -> Self {
        Self { budget, slots: BTreeMap::new(), by_use: BTreeMap::new(), clock: 0, bytes: 0 }
    }

    pub fn budget(&self) -> CacheBudget {
        self.budget
    }

    /// The bytes held: each output's own count plus what the cache keeps for its entry (both
    /// copies of the key with its stamps, the slot, the map nodes and the `Arc`); never more than
    /// the budget.
    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    pub fn len(&self) -> usize {
        self.slots.len()
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// Whether `key` is cached, without counting a use.
    pub fn contains(&self, key: &CacheKey) -> bool {
        self.slots.contains_key(key)
    }

    /// The keys held, from least to most recently used: the order they would be evicted in.
    pub fn eviction_order(&self) -> impl Iterator<Item = &CacheKey> {
        self.by_use.values()
    }

    /// The next use number. After 2⁶⁴ − 1 uses the numbers are compacted, keeping their order.
    fn tick(&mut self) -> u64 {
        if let Some(next) = self.clock.checked_add(1) {
            self.clock = next;
            return next;
        }
        let old = std::mem::take(&mut self.by_use);
        for (n, key) in (1u64..).zip(old.into_values()) {
            if let Some(slot) = self.slots.get_mut(&key) {
                slot.used = n;
            }
            self.by_use.insert(n, key);
            self.clock = n;
        }
        self.clock = self.clock.saturating_add(1);
        self.clock
    }

    /// The output cached under `key`, counted as a use.
    pub fn get(&mut self, key: &CacheKey) -> Option<Arc<V>> {
        if !self.slots.contains_key(key) {
            return None;
        }
        // Read the old use after `tick`, which may have renumbered it.
        let now = self.tick();
        let slot = self.slots.get_mut(key)?;
        let old = std::mem::replace(&mut slot.used, now);
        let value = Arc::clone(&slot.value);
        self.by_use.remove(&old);
        self.by_use.insert(now, key.clone());
        Some(value)
    }

    /// Removes `key`; whether it was cached.
    pub fn remove(&mut self, key: &CacheKey) -> bool {
        match self.slots.remove(key) {
            Some(slot) => {
                self.by_use.remove(&slot.used);
                self.bytes = self.bytes.saturating_sub(slot.bytes);
                if self.slots.is_empty() {
                    // Free the emptied maps' last nodes (see `btree_node_bound`).
                    self.clear();
                }
                true
            }
            None => false,
        }
    }

    /// Drops every output of the derivation `id` (any version).
    pub fn remove_derivation(&mut self, id: &str) {
        let keys: Vec<CacheKey> = self.slots.keys().filter(|k| k.derivation == id).cloned().collect();
        for k in &keys {
            self.remove(k);
        }
    }

    pub fn clear(&mut self) {
        self.slots.clear();
        self.by_use.clear();
        self.bytes = 0;
    }

    /// Caches `value` under `key` (replacing what was there), evicting least recently used
    /// entries until it fits. `bytes` is what the output keeps alive; the entry's own cost is
    /// added to it. An entry larger than the whole byte budget is not cached.
    pub fn insert(&mut self, key: CacheKey, value: Arc<V>, bytes: u64) -> Stored {
        self.remove(&key);
        let Some(bytes) = entry_bytes::<V>(&key).and_then(|e| e.checked_add(bytes)).filter(|&b| b <= self.budget.max_bytes) else {
            return Stored::TooLarge;
        };
        let mut evicted = 0;
        // Both stay within the budget, so the sums below cannot overflow; `checked_add` only
        // keeps that visible.
        while self.bytes.checked_add(bytes).is_none_or(|b| b > self.budget.max_bytes)
            || u64::try_from(self.slots.len()).unwrap_or(u64::MAX) >= self.budget.max_entries
        {
            let Some((_, oldest)) = self.by_use.first_key_value() else { break };
            let oldest = oldest.clone();
            self.remove(&oldest);
            evicted += 1;
        }
        let used = self.tick();
        self.by_use.insert(used, key.clone());
        self.slots.insert(key, Slot { value, bytes, used });
        self.bytes = self.bytes.checked_add(bytes).unwrap_or(self.budget.max_bytes);
        Stored::Yes { evicted }
    }

    /// The output of `D` for `input`: cached if its key is, derived and cached otherwise.
    /// Refused if `D` is not registered in `graph` exactly as its [`Derivation::SPEC`] says.
    pub fn get_or_derive<D>(&mut self, graph: &Graph, input: &D::Input<'_>, work: &mut Work<'_>) -> Result<Arc<V>, DeriveError>
    where
        D: Derivation<Output = V>,
    {
        if !graph.contains(&D::SPEC) {
            return Err(DeriveError::Unregistered { id: D::SPEC.id });
        }
        let key = CacheKey::new(&D::SPEC, D::stamps(input, work)?)?;
        if let Some(hit) = self.get(&key) {
            return Ok(hit);
        }
        let out = D::derive(input, work)?;
        let bytes = D::bytes(&out);
        let out = Arc::new(out);
        if let Some(bytes) = bytes {
            self.insert(key, Arc::clone(&out), bytes);
        }
        Ok(out)
    }
}
