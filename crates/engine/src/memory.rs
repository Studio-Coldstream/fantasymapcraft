//! The working-memory ledger (architecture §3.3): one set of [`Accounts`] for what a session
//! holds, measured by retained ownership, and the limits it enforces.
//!
//! **Retained ownership.** A mark walk visits the shared nodes of every map version the session
//! holds (`doc::memory`), by pointer, with one visited set, so each distinct node counts once, in
//! the first account that reaches it, in this order: the committed map, the pending (speculative)
//! views, the pinned job snapshots, then the history steps from the one dropped last to the one
//! dropped first. So the history account is what history alone keeps alive, and the bytes each
//! step is charged are exactly what dropping it frees (nothing a later step, a view, a pin or the
//! committed map reaches is charged to it).
//!
//! **Incremental history accounting.** Instead of walking every step in History on each commit
//! and undo, [`HistoryLedger`] maintains the set of distinct `Arc` nodes reachable from the steps
//! currently in History with lazy DAG reference counts: adding a step retains its `after` and
//! `before` maps (descending only into nodes transitioning `0 -> 1`, skipping shared subtrees),
//! moving a step between undo and redo is O(1) (the step set does not change), dropping a step
//! releases its maps (descending only into nodes transitioning `1 -> 0`), and clearing empties the
//! table. A measurement walks only the foreground maps (committed, pending, pinned) and the
//! scheduler's shared allocations, metered against [`MemoryLimits::max_visits`]: subtracting the
//! bytes of foreground nodes also present in [`HistoryLedger`] gives the exact `history` account,
//! and dropping a step in drop order counts the nodes leaving [`HistoryLedger`] that are not in
//! the foreground, matching the full walk ([`measure`], kept for empty-history queries and test
//! verification).
//!
//! **Cost.** The foreground walk follows node pointers, not contents: per distinct map version a
//! constant number of nodes and its layer tree, per distinct store root its 256 chunk pointers,
//! and each distinct object and region once. It runs synchronously after every commit (no worker
//! in P0c) and is metered: each node costs one unit, plus one per layer node when a layer list is
//! measured, charged before the work is done; past [`MemoryLimits::max_visits`] units the walk
//! stops at once, reports itself incomplete, and drops nothing on its strength (the outcome says
//! so). An incomplete measurement is an underestimate, so it is never used as one: the session
//! grants no cache allowance and refuses jobs until a measurement completes
//! ([`ToolError::MemoryUnknown`]). Save, close and attach still admit and count encoding
//! reservations so the user can keep work. The step limit ([`MemoryLimits::max_steps`]) keeps
//! the number of versions bounded.
//!
//! **Over budget**, in order (§3.3): caches are evicted first, which the host does (the session
//! does not own them; it reports [`crate::Session::cache_allowance`]); then the scheduler's derived
//! looks, which the session evicts to what is left and to [`MemoryLimits::derived_cap`]
//! ([`crate::schedule`]); then history steps are
//! dropped, oldest first, each announced, until history fits both its cap and what the budget
//! leaves with no cache at all; then new large jobs are refused ([`crate::Session::check_job`]).
//! Pending views are never dropped: they are counted, never evicted. Nor are the GPU's surfaces
//! ([`Accounts::surfaces`], §5.3, D135), which the host reports: everything evictable gives way to
//! them, and the host sizes them from [`crate::Session::surface_allowance`]. Nor are the symbol packs ([`Accounts::packs`]).

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};

use fantasymapcraft_doc::Map;
use fantasymapcraft_doc::memory::{Node, Visit};

use crate::error::ToolError;
use crate::history::Step;

/// The default working-memory budget: 2 GiB (desktop, §3.3).
pub const DEFAULT_BUDGET: u64 = 2 << 30;
/// The default cap on retained history: 512 MiB.
pub const DEFAULT_HISTORY_CAP: u64 = 512 << 20;
/// The default limit on history steps.
pub const DEFAULT_MAX_STEPS: usize = 1000;
/// The default limit on node visits per measurement.
pub const DEFAULT_MAX_VISITS: u64 = 1 << 23;
/// The default cap on what the scheduler's derived looks and open tail hold: 256 MiB.
pub const DEFAULT_DERIVED_CAP: u64 = 256 << 20;

/// What the ledger enforces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryLimits {
    /// The session's working memory, every account together, in bytes.
    pub budget: u64,
    /// The most retained history, in bytes; at most the budget.
    pub history_cap: u64,
    /// The most history steps, undo and redo together; at least 1.
    pub max_steps: usize,
    /// The most work one measurement does, in node visits (a layer list measured counts its
    /// nodes too); at least 1. Since #497 it bounds the walk of the foreground (committed,
    /// pending and pinned maps) and the scheduler's allocations only: History is not walked, so a
    /// long History no longer makes a measurement incomplete. Adding a step to the
    /// [`HistoryLedger`] visits only the nodes it adds, which its commit just made.
    pub max_visits: u64,
    /// The most the scheduler's derived looks and open land tail may hold ([`Accounts::derived`]),
    /// and never more than the budget leaves beside everything else but the caches. Looks past it
    /// are evicted (see [`crate::schedule`]).
    pub derived_cap: u64,
}

impl Default for MemoryLimits {
    fn default() -> Self {
        MemoryLimits {
            budget: DEFAULT_BUDGET,
            history_cap: DEFAULT_HISTORY_CAP,
            max_steps: DEFAULT_MAX_STEPS,
            max_visits: DEFAULT_MAX_VISITS,
            derived_cap: DEFAULT_DERIVED_CAP,
        }
    }
}

impl MemoryLimits {
    pub fn validate(&self) -> Result<(), ToolError> {
        if self.history_cap > self.budget {
            return Err(crate::invalid!("history_cap", "must be at most the budget"));
        }
        if self.max_steps == 0 {
            return Err(crate::invalid!("max_steps", "must be at least 1"));
        }
        if self.max_visits == 0 {
            return Err(crate::invalid!("max_visits", "must be at least 1"));
        }
        Ok(())
    }
}

/// What the session holds, by account, in bytes (see the [module](self) docs).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Accounts {
    pub committed: u64,
    /// Pending transactions' views, and the maps those in `Committing` or in doubt will write,
    /// beyond the committed map.
    pub speculative: u64,
    /// Job snapshots still held, beyond the above.
    pub pinned: u64,
    /// History steps, beyond everything above.
    pub history: u64,
    /// Working memory reserved for jobs ([`crate::PreparedJob`]) and bundle buffers,
    /// including off-thread save snapshots, while they hold their reservation. Bundle peaks
    /// estimate two uncompressed copies (JSON and ZIP) for saves and three for checkpoints
    /// (also the envelope), with a size margin; first encodings use measured committed
    /// ownership with a margin, falling back to the archive cap when measurement is incomplete.
    /// These are estimates of buffers, not hard allocation bounds. With writes apart, also the
    /// seals that wait for the disk, each copy ([`crate::Session::set_writes_apart`]).
    pub reserved: u64,
    /// Caches, as the host last reported them (`derive`'s `Cache::bytes`).
    pub caches: u64,
    /// The GPU's textures, each at its size (D135), as the host last reported them
    /// ([`crate::Session::set_surface_bytes`]): the tile atlas, the canvas target, the pending
    /// target and consequence surfaces, the wet overlays and the page mirrors. Never evicted:
    /// the caches, the scheduler's looks and history give way to it.
    pub surfaces: u64,
    /// What the scheduler keeps alive ([`crate::schedule`]): its looks, the open land stroke's
    /// tail and the pending strokes' inputs and stored results; what they own alone, by capacity,
    /// and the shared objects and regions no map or history step holds (counted once by the walk).
    /// Two parts are estimates: edge validation caches and the tail worker's reservation. Kept
    /// within [`MemoryLimits::derived_cap`] and what the budget leaves by admission and eviction
    /// (see [`crate::schedule`]); in [`Accounts::held`], so the host's cache allowance and job
    /// admission leave room for it. Between measurements it is the scheduler's own upper count.
    pub derived: u64,
    /// The symbol packs the session has loaded, and those it had before that a job or the host still holds
    /// ([`crate::Session::set_packs`]), each once, at its own count (`pack::Pack::bytes`). Never evicted.
    pub packs: u64,
}

impl Accounts {
    /// Every account together.
    pub fn total(&self) -> u64 {
        self.held().saturating_add(self.caches)
    }

    /// Every account but the caches: what evicting the host's caches cannot free.
    pub fn held(&self) -> u64 {
        self.beside_surfaces().saturating_add(self.surfaces)
    }

    /// Every account but the caches and the GPU's surfaces, summed without the surfaces (not
    /// `held` less them, which a saturated sum would turn into nothing).
    pub(crate) fn beside_surfaces(&self) -> u64 {
        self.committed
            .saturating_add(self.speculative)
            .saturating_add(self.pinned)
            .saturating_add(self.reserved)
            .saturating_add(self.history)
            .saturating_add(self.derived)
            .saturating_add(self.packs)
    }

    /// What the ledger never evicts: the committed map, the pending views, the pins, the jobs'
    /// reservations, the packs and the GPU's surfaces. History and the scheduler's looks give way to it.
    pub(crate) fn fixed(&self) -> u64 {
        self.committed
            .saturating_add(self.speculative)
            .saturating_add(self.pinned)
            .saturating_add(self.reserved)
            .saturating_add(self.surfaces)
            .saturating_add(self.packs)
    }
}

/// Incremental node-reference ledger for the maps held in [`crate::History`].
///
/// Tracks the set of distinct `Arc` nodes reachable from every [`Step`] currently in History
/// (both `before` and `after`) using lazy DAG reference counting:
///
/// - Retaining a map visits top down. A node transitioning `0 -> 1` is inserted with its byte
///   size, added to `total_bytes`, and descended into; a node already present (`>= 1`) increments
///   its reference count and skips its subtree.
/// - Releasing a map visits top down. A node transitioning `1 -> 0` is removed, subtracted from
///   `total_bytes`, and descended into; a node still held (`>= 2`) decrements its reference count
///   and skips its subtree.
///
/// Because `Map` nodes are immutable `Arc`s forming a finite DAG, `nodes` holds the exact set of
/// distinct nodes reachable from at least one step in History, and `total_bytes` is the exact sum
/// of their byte sizes.
#[derive(Clone, Debug, Default)]
pub(crate) struct HistoryLedger {
    /// Distinct reachable node address -> (node bytes, lazy root/parent reference count).
    nodes: BTreeMap<usize, (u64, u64)>,
    /// Exact sum of `bytes` over `nodes` (`u128` avoids intermediate `u64` saturation).
    total_bytes: u128,
}

impl HistoryLedger {
    /// Retains a step's `after` and `before` maps.
    pub(crate) fn retain_step(&mut self, step: &Step) {
        self.retain_map(&step.after);
        self.retain_map(&step.before);
    }

    /// Releases a step's `after` and `before` maps.
    pub(crate) fn release_step(&mut self, step: &Step) {
        self.release_map(&step.after, |_, _| {});
        self.release_map(&step.before, |_, _| {});
    }

    /// Releases a step's `after` and `before` maps and returns the bytes of nodes that left
    /// History and are not in `foreground`: equal to the step's charge in the full walk when
    /// steps are dropped in drop order.
    pub(crate) fn release_step_beyond(&mut self, step: &Step, foreground: &BTreeSet<usize>) -> u64 {
        let mut freed = 0u128;
        let mut count = |addr: usize, bytes: u64| {
            if !foreground.contains(&addr) {
                freed = freed.saturating_add(u128::from(bytes));
            }
        };
        self.release_map(&step.after, &mut count);
        self.release_map(&step.before, &mut count);
        u64::try_from(freed).unwrap_or(u64::MAX)
    }

    /// Drops every tracked node (called when History is cleared).
    pub(crate) fn clear(&mut self) {
        self.nodes.clear();
        self.total_bytes = 0;
    }

    /// Whether `addr` is reachable from at least one step currently in History.
    pub(crate) fn contains(&self, addr: usize) -> bool {
        self.nodes.contains_key(&addr)
    }

    /// The recorded byte size of `addr` if it is currently in History.
    pub(crate) fn bytes_of(&self, addr: usize) -> Option<u64> {
        self.nodes.get(&addr).map(|&(bytes, _)| bytes)
    }

    /// The exact sum of bytes of all distinct nodes reachable from History.
    pub(crate) fn total_bytes(&self) -> u128 {
        self.total_bytes
    }

    #[cfg(test)]
    pub(crate) fn node_bytes(&self) -> BTreeMap<usize, u64> {
        self.nodes.iter().map(|(&addr, &(bytes, _))| (addr, bytes)).collect()
    }

    fn retain_map(&mut self, map: &Map) {
        let _ = map.visit_nodes(&mut |n: &Node<'_>| match self.nodes.entry(n.addr) {
            Entry::Occupied(mut e) => {
                let (_, refs) = e.get_mut();
                *refs = refs.saturating_add(1);
                Visit::Skip
            }
            Entry::Vacant(e) => {
                let bytes = n.bytes();
                e.insert((bytes, 1));
                self.total_bytes = self.total_bytes.saturating_add(u128::from(bytes));
                Visit::Descend
            }
        });
    }

    fn release_map(&mut self, map: &Map, mut on_freed: impl FnMut(usize, u64)) {
        let _ = map.visit_nodes(&mut |n: &Node<'_>| match self.nodes.entry(n.addr) {
            Entry::Occupied(mut e) => {
                let (bytes, refs) = *e.get();
                if refs > 1 {
                    e.get_mut().1 = refs - 1;
                    Visit::Skip
                } else {
                    e.remove();
                    self.total_bytes = self.total_bytes.saturating_sub(u128::from(bytes));
                    on_freed(n.addr, bytes);
                    Visit::Descend
                }
            }
            // Every node a step reaches was retained when the step was added, so this does not
            // happen; skipping keeps the ledger unchanged (the property test compares it with the
            // full walk after every operation).
            Entry::Vacant(_) => Visit::Skip,
        });
    }
}

/// One measurement using the full walk ([`measure`]).
#[derive(Clone, Debug, Default)]
pub(crate) struct Measure {
    pub accounts: Accounts,
    /// What each step is charged, in drop order.
    #[cfg(test)]
    pub steps: Vec<u64>,
    /// Whether the walk visited everything within its limit.
    pub complete: bool,
}

/// One measurement using the incremental [`HistoryLedger`] ([`measure_incremental`]).
#[derive(Clone, Debug, Default)]
pub(crate) struct IncrementalMeasure {
    pub accounts: Accounts,
    /// Nodes visited in the foreground (`committed`, `pending`, `pinned`), used if enforcement
    /// drops history steps to report each dropped step's exact bytes freed beyond the foreground.
    pub foreground: BTreeSet<usize>,
    /// Whether the foreground and scheduler walk completed within `max_visits`.
    pub complete: bool,
}

/// The walk with its visited set and its meter.
struct Walk {
    seen: BTreeSet<usize>,
    visits: u64,
    max: u64,
    complete: bool,
}

impl Walk {
    /// The bytes of `map`'s nodes not seen before. Each node is charged its cost against the
    /// meter before it is measured (a node seen before, one); past the meter the walk stops.
    fn map(&mut self, map: &Map) -> u64 {
        self.map_with(map, |_, _| {})
    }

    /// [`Walk::map`], calling `on_fresh(addr, bytes)` once for each newly seen node.
    fn map_with(&mut self, map: &Map, mut on_fresh: impl FnMut(usize, u64)) -> u64 {
        if !self.complete {
            return 0;
        }
        let mut bytes = 0u64;
        let finished = map.visit_nodes(&mut |n: &Node<'_>| {
            let fresh = !self.seen.contains(&n.addr);
            let cost = if fresh { n.cost.max(1) } else { 1 };
            if self.visits.saturating_add(cost) > self.max {
                return Visit::Stop;
            }
            self.visits += cost;
            if fresh {
                self.seen.insert(n.addr);
                let b = n.bytes();
                on_fresh(n.addr, b);
                bytes = bytes.saturating_add(b);
                Visit::Descend
            } else {
                Visit::Skip
            }
        });
        self.complete &= finished;
        bytes
    }

    /// The bytes of the allocations in `shared` (address, bytes) not seen before, one unit each.
    fn shared(&mut self, shared: &BTreeMap<usize, u64>) -> u64 {
        let mut bytes = 0u64;
        for (&addr, &b) in shared {
            if !self.complete || self.visits >= self.max {
                self.complete = false;
                break;
            }
            self.visits += 1;
            if self.seen.insert(addr) {
                bytes = bytes.saturating_add(b);
            }
        }
        bytes
    }

    fn maps<'a>(&mut self, maps: impl Iterator<Item = &'a Map>) -> u64 {
        maps.fold(0u64, |t, m| t.saturating_add(self.map(m)))
    }
}

/// Measures the session's maps by full walk (see the [module](self) docs); `steps` in drop order.
/// Used for empty-history queries (`admit_bundle_memory`, `committed_room`) and in tests to check
/// [`measure_incremental`].
pub(crate) fn measure<'a>(
    committed: Option<&Map>,
    pending: impl Iterator<Item = &'a Map>,
    pinned: impl Iterator<Item = &'a Map>,
    steps: &[&Step],
    scheduler: &BTreeMap<usize, u64>,
    max_visits: u64,
) -> Measure {
    let mut w = Walk { seen: BTreeSet::new(), visits: 0, max: max_visits, complete: true };
    let committed = committed.map_or(0, |m| w.map(m));
    let speculative = w.maps(pending);
    let pinned = w.maps(pinned);
    let mut charged: Vec<u64> = steps.iter().rev().map(|s| w.map(&s.after).saturating_add(w.map(&s.before))).collect();
    charged.reverse();
    let history = charged.iter().fold(0u64, |t, b| t.saturating_add(*b));
    // What the scheduler keeps alive of shared allocations, past every map and history step: an
    // object or region one of those holds is not counted again.
    let derived = w.shared(scheduler);
    Measure {
        accounts: Accounts { committed, speculative, pinned, history, reserved: 0, caches: 0, surfaces: 0, derived, packs: 0 },
        #[cfg(test)]
        steps: charged,
        complete: w.complete,
    }
}

/// Measures the session's maps using the incremental [`HistoryLedger`] instead of walking every
/// step in History; `scheduler` yields distinct shared allocations sorted by address (as
/// `Held::shared` does). Produces the exact same [`Accounts`] as [`measure`] whenever both
/// complete.
pub(crate) fn measure_incremental<'a>(
    committed: Option<&Map>,
    pending: impl Iterator<Item = &'a Map>,
    pinned: impl Iterator<Item = &'a Map>,
    history: &HistoryLedger,
    scheduler: impl Iterator<Item = (usize, u64)>,
    max_visits: u64,
) -> IncrementalMeasure {
    let mut w = Walk { seen: BTreeSet::new(), visits: 0, max: max_visits, complete: true };
    let mut overlap = 0u128;
    let mut walk_map = |w: &mut Walk, map: &Map| -> u64 {
        w.map_with(map, |addr, bytes| {
            if let Some(h_bytes) = history.bytes_of(addr) {
                debug_assert_eq!(h_bytes, bytes, "immutable node bytes changed at {addr:#x}");
                overlap = overlap.saturating_add(u128::from(h_bytes));
            }
        })
    };
    let committed = committed.map_or(0, |m| walk_map(&mut w, m));
    let speculative = pending.fold(0u64, |t, m| t.saturating_add(walk_map(&mut w, m)));
    let pinned = pinned.fold(0u64, |t, m| t.saturating_add(walk_map(&mut w, m)));
    let history_bytes = if w.complete { u64::try_from(history.total_bytes().saturating_sub(overlap)).unwrap_or(u64::MAX) } else { 0 };
    let mut derived = 0u64;
    #[cfg(debug_assertions)]
    let mut prev: Option<usize> = None;
    for (addr, b) in scheduler {
        #[cfg(debug_assertions)]
        {
            debug_assert!(prev.is_none_or(|p| p < addr), "scheduler addresses must be strictly sorted and unique");
            prev = Some(addr);
        }
        if !w.complete || w.visits >= w.max {
            w.complete = false;
            break;
        }
        w.visits += 1;
        if !w.seen.contains(&addr) && !history.contains(addr) {
            derived = derived.saturating_add(b);
        }
    }
    IncrementalMeasure {
        accounts: Accounts { committed, speculative, pinned, history: history_bytes, reserved: 0, caches: 0, surfaces: 0, derived, packs: 0 },
        foreground: w.seen,
        complete: w.complete,
    }
}

/// What a measurement found and did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemoryReport {
    pub accounts: Accounts,
    /// Whether the walk visited everything within [`MemoryLimits::max_visits`]; when not, no step
    /// was dropped for memory.
    pub complete: bool,
    /// The steps dropped, in the order they were.
    pub dropped: Vec<crate::history::Dropped>,
}

impl MemoryReport {
    /// The announcements: one per dropped step, and one if the walk was cut short.
    pub fn notices(&self) -> Vec<fantasymapcraft_base::Message> {
        let mut out: Vec<_> = self.dropped.iter().map(crate::history::Dropped::message).collect();
        if !self.complete {
            out.push(fantasymapcraft_base::Message::new(
                "Memory use could not be measured fully within the measuring limit, so no step was dropped from History for memory.",
            ));
        }
        out
    }
}
