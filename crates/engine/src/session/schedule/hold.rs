//! What the scheduler keeps alive, and what its jobs reserve before they run (see the parent
//! module's **Memory** section).
//!
//! **Held** ([`Holding`]): the bytes a scheduler structure owns alone, by capacity where it holds
//! the `Vec`, and the shared `Arc` allocations it keeps alive by address (objects, outline indexes
//! and chunks, regions, results), with how many owners keep each. The ledger's walk ([`crate::memory`])
//! charges each shared allocation once, after the maps and history, so one an older map or
//! history already holds is not counted again. Between measurements the scheduler compares its
//! own union ([`Holding::upper`], each allocation once) with its allowance, which can only
//! overstate. A detailed edge's state and validation cache (its trees' nodes and derived chunks,
//! its cell maps' nodes, its kept rings) are shared allocations too, counted once whoever holds
//! them: the looks, the tail's results, and the edge the tail worker keeps for its next derivation
//! (`TailWorker::edge`: the committed outline's, handed over from the look at its first result,
//! then its last result's, with the speculative outline it pins; P1b-O4c-c). The tail worker is
//! measured for what it holds alone (`TailWorker::retained_bytes`, #74), and so is the cell index
//! kept for the next stroke of the object last painted (`OutlineCells::heap_bytes`).
//!
//! **Reservations** ([`worker`], [`tail_result`], [`look`], [`look_local`], [`stroke`]): what a job may need while
//! it runs and once it is published, charged against the room before the job is admitted. They
//! are estimates from the geometry the job reads (outline length, the chain with its provisional
//! tail and radii, knots at the brush's size, the previous result), read without copying and
//! scaled generously, not proofs: a result larger than its reservation is evicted to the cap after it is
//! published, like any other.

use std::collections::BTreeMap;
use std::mem::size_of;
use std::sync::Arc;

use fantasymapcraft_base::{Limits, Mu};
use fantasymapcraft_brush::hand::MouseOutTaper;
use fantasymapcraft_brush::{BodyBudget, ChainVertex, Evaluator, Spine};
use fantasymapcraft_brush_model::outline::NodeVisit;
use fantasymapcraft_brush_model::outline::OutlineRing;
use fantasymapcraft_brush_model::{BrushRef, Device, Entry, EntryContent, Knot, Outline, Painted, Part, Recipe, Ribbon, Tips};
use fantasymapcraft_doc::Object;
use fantasymapcraft_doc::memory::ARC_HEADER;
use fantasymapcraft_geom::{BYTES_PER_EDGE, BYTES_PER_FRAGMENT, BYTES_PER_MARK, BYTES_PER_REPEAT, FRAGMENT_MIN_SEGMENTS, GridPoint, GridRect, MultiPolygon};
use fantasymapcraft_region::tail::TailResult;
use fantasymapcraft_region::{Checkpoints, CoastTreatment, ConsequenceSet, Detailed, Lod, SHARE_PER_VERTEX, TreatedBand, TreatedLine, edge_styles};

use crate::stroke::{EntryEdit, painted_of, replay_vectors};

/// Per cell of an edge's validation cache (an ordered-map entry), about.
const CACHE_CELL: u64 = 64;
/// The side of the smallest validation cell reserved for, in map units: the cache holds an entry
/// per cell the outline passes, not per sample (P1b-M1c; a Land-rough edge's cells are 64 map
/// units across at zoom 1, so four times generous).
const CACHE_CELL_MU: u64 = 16;
/// What every reservation adds, for the containers and the job's own bookkeeping.
pub(crate) const SLACK: u64 = 16 << 10;
/// Quanta per map unit.
const Q: u64 = 1024;
/// A land outline's cell index (`brush-model`'s `OutlineCells`, cells of 64 map units), per vertex
/// of the outline, reserved for a tail worker: a fresh index of a 250k-vertex comb holds 71 MB
/// (P1b-O4a), 284 bytes a vertex. A worker handed the kept index reserves the larger of this and
/// what that index holds (`pick.rs`); one that builds its own reserves this, low against what an
/// index holds now (400–547 bytes a vertex, D146 PR 2; #325). A deep edit's replay is reserved by
/// its own measured figure ([`REPLAY_INDEX_PER_VERTEX`]).
const INDEX_PER_VERTEX: u64 = 320;
/// Edge samples reserved per map unit of outline length: a sample every quarter map unit, about
/// nine times what the development brushes' edges take.
const SAMPLES_PER_MU: u64 = 4;

fn size<T>() -> u64 {
    u64::try_from(size_of::<T>()).unwrap_or(u64::MAX)
}

fn times(n: usize, each: u64) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX).saturating_mul(each)
}

fn addr<T: ?Sized>(a: &Arc<T>) -> usize {
    Arc::as_ptr(a).cast::<()>().addr()
}

thread_local! {
    /// The allocations counted into [`Holding`]s on this thread.
    static COUNTED: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// The allocations counted into holdings on the calling thread so far (`Session::scheduler_counted`).
pub(crate) fn counted_here() -> u64 {
    COUNTED.with(std::cell::Cell::get)
}

/// What a scheduler structure keeps alive (see the [module](self) docs), as it is counted: every
/// allocation met, in the order met, each with its bytes and one owner. [`Holding::freeze`] sorts
/// them into a [`Held`], each address once with its owners counted (P1b-M1c: appending and one
/// sort cost a fraction of an ordered map's inserts, on the threads that count).
#[derive(Clone, Debug, Default)]
pub(crate) struct Holding {
    /// Bytes no map shares.
    pub owned: u64,
    /// Shared allocations met: address, bytes, owners.
    shared: Vec<(usize, u64, u32)>,
}

impl Holding {
    pub(crate) fn arc<T: ?Sized>(&mut self, a: &Arc<T>, bytes: impl FnOnce() -> u64) {
        self.push(addr(a), bytes());
    }

    /// A shared allocation of `bytes` at `addr`.
    pub(crate) fn at(&mut self, addr: usize, bytes: u64) {
        self.push(addr, bytes);
    }

    fn push(&mut self, addr: usize, bytes: u64) {
        COUNTED.with(|c| c.set(c.get().saturating_add(1)));
        self.shared.push((addr, bytes, 1));
    }

    /// A shared region.
    pub(crate) fn region(&mut self, r: &Arc<MultiPolygon>) {
        self.arc(r, || ARC_HEADER.saturating_add(size::<MultiPolygon>()).saturating_add(heap(r)));
    }

    /// A stored outline: every node it holds (its index, trees, rings and chunks), as the map's
    /// walk counts them.
    pub(crate) fn outline(&mut self, o: &Outline) {
        o.visit_nodes(&mut |n| {
            self.push(n.addr(), n.bytes());
            NodeVisit::Descend
        });
    }

    /// An object and its stack, as the map's walk counts them.
    pub(crate) fn object(&mut self, o: &Arc<Object>) {
        self.arc(o, || o.heap_bytes());
        if let Some(p) = painted_of(o) {
            self.painted(p);
        }
    }

    /// A stack's shared allocations, as the map's walk counts them: each entry and base run by
    /// address (P1b-M1a: shared with the maps and every version that holds them), then its
    /// outlines. Its entry and run lists are the holder's own ([`painted_lists`]).
    pub(crate) fn painted(&mut self, p: &Painted) {
        let runs = p.base.iter().flat_map(|b| &b.runs).map(|r| (r.addr(), r.bytes()));
        for (a, bytes) in p.entries.iter().map(|e| (e.addr(), e.bytes())).chain(runs) {
            self.push(a, bytes);
        }
        self.outline(&p.outline);
        if let Some(b) = &p.base {
            self.outline(&b.outline);
        }
    }

    pub(crate) fn add(&mut self, other: &Holding) {
        self.owned = self.owned.saturating_add(other.owned);
        self.shared.extend_from_slice(&other.shared);
    }

    /// Everything, shared allocations once each: never less than what is retained.
    #[cfg(test)]
    pub(crate) fn upper(&self) -> u64 {
        self.clone().freeze().upper()
    }

    /// [`Holding::freeze`] for a holding the scheduler keeps (P1b-M1c, review P2-2): its table is
    /// memory the scheduler holds too, charged as its own (with an `Arc`'s header when `in_arc`).
    pub(crate) fn freeze_kept(self, in_arc: bool) -> Held {
        self.freeze().keep(in_arc)
    }

    /// A compact kept table for the pending queue's cache: duplicate addresses retain no slots.
    pub(crate) fn freeze_kept_compact(self) -> Held {
        let mut h = self.freeze();
        h.shared.shrink_to_fit();
        h.keep(false)
    }

    /// The same holding, frozen for merging ([`Held`]): sorted by address, each once with its
    /// owners added up and the bytes it was first met with.
    pub(crate) fn freeze(self) -> Held {
        // In place: the count's peak is what was met and the table made from it.
        let mut all = self.shared;
        all.sort_by_key(|e| e.0);
        let mut shared: Vec<(usize, u64, u32)> = Vec::with_capacity(all.len());
        for e in all {
            match shared.last_mut() {
                Some(last) if last.0 == e.0 => last.2 = last.2.saturating_add(e.2),
                _ => shared.push(e),
            }
        }
        let shared_bytes = shared.iter().fold(0u64, |t, e| t.saturating_add(e.1));
        Held { owned: self.owned, shared, shared_bytes }
    }
}

/// A [`Holding`] frozen (P1b-M1c): its shared allocations sorted by address, each once with its
/// bytes and owners, and their bytes summed, so holdings merge and part in one linear pass and
/// their upper count is read in constant time. What a scheduler structure holds is counted once
/// when it is made (a look when it is published, a tail result and its worker's edge on the thread
/// that computed them, the object beneath a stroke when the tail is set up over it) and merged
/// from those counts after, never counted again from the structures (F1).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Held {
    /// Bytes no map shares.
    pub owned: u64,
    shared: Vec<(usize, u64, u32)>,
    shared_bytes: u64,
}

impl Held {
    fn keep(mut self, in_arc: bool) -> Self {
        self.owned = self.owned.saturating_add(self.table_bytes()).saturating_add(if in_arc { ARC_HEADER } else { 0 });
        self
    }

    /// Everything, shared allocations once each (as [`Holding::upper`]).
    pub(crate) fn upper(&self) -> u64 {
        self.owned.saturating_add(self.shared_bytes)
    }

    /// A shared allocation's bytes and owners.
    pub(crate) fn get(&self, addr: usize) -> Option<(u64, u32)> {
        self.shared.binary_search_by_key(&addr, |e| e.0).ok().and_then(|i| self.shared.get(i)).map(|e| (e.1, e.2))
    }

    /// The bytes of what it holds that `other` does not hold (its own bytes included): what a
    /// holder made beside what another already held.
    pub(crate) fn bytes_beyond(&self, other: &Held) -> u64 {
        let mut j = 0;
        let mut bytes = self.owned;
        for e in &self.shared {
            while other.shared.get(j).is_some_and(|o| o.0 < e.0) {
                j += 1;
            }
            if other.shared.get(j).is_none_or(|o| o.0 != e.0) {
                bytes = bytes.saturating_add(e.1);
            }
        }
        bytes
    }

    /// The same allocations but the one at `addr`, each with one owner: a holder of all but that
    /// one (a tail worker's edge, which is its last result's but for the result itself), kept by
    /// the scheduler (its own table charged, [`Holding::freeze_kept`]).
    pub(crate) fn but(&self, addr: usize) -> Held {
        let shared: Vec<(usize, u64, u32)> = self.shared.iter().filter(|e| e.0 != addr).map(|e| (e.0, e.1, 1)).collect();
        let shared_bytes = shared.iter().fold(0u64, |t, e| t.saturating_add(e.1));
        let mut h = Held { owned: 0, shared, shared_bytes };
        h.owned = h.table_bytes();
        h
    }

    /// Its shared allocations alone, with their owners, and none of its own bytes: what a second
    /// holder of the very same allocations adds to a union beside the first (owners, no bytes).
    #[cfg(test)]
    pub(crate) fn shared_part(&self) -> Held {
        Held { owned: 0, shared: self.shared.clone(), shared_bytes: self.shared_bytes }
    }

    /// The bytes of its own table (its capacity).
    pub(crate) fn table_bytes(&self) -> u64 {
        times(self.shared.capacity(), size::<(usize, u64, u32)>())
    }

    /// Its shared allocations: address, bytes, owners, by address.
    pub(crate) fn shared(&self) -> impl Iterator<Item = (usize, u64, u32)> + '_ {
        self.shared.iter().copied()
    }

    /// The shared allocations' bytes by address, for the ledger's walk.
    pub(crate) fn addresses(&self) -> BTreeMap<usize, u64> {
        self.shared.iter().map(|e| (e.0, e.1)).collect()
    }

    /// Merges `other` in ([`Holding::add`]): its owners added to each allocation's.
    pub(crate) fn add(&mut self, other: &Held) {
        self.owned = self.owned.saturating_add(other.owned);
        if other.shared.is_empty() {
            return;
        }
        if self.shared.is_empty() {
            self.shared.clone_from(&other.shared);
            self.shared_bytes = other.shared_bytes;
            return;
        }
        let merged = Self::shared_union(self, other);
        self.shared = merged.shared;
        self.shared_bytes = merged.shared_bytes;
    }

    /// Merges borrowed shared holdings in one allocation, with no owned bytes or temporary
    /// tables. The sum of the source capacities bounds both its peak and retained allocation.
    pub(crate) fn shared_union(a: &Held, b: &Held) -> Held {
        let (mut out, mut bytes) = (Vec::with_capacity(a.shared.len() + b.shared.len()), 0u64);
        let (mut i, mut j) = (0, 0);
        while i < a.shared.len() || j < b.shared.len() {
            let e = match (a.shared.get(i), b.shared.get(j)) {
                (Some(a), Some(b)) if a.0 == b.0 => {
                    i += 1;
                    j += 1;
                    (a.0, a.1, a.2.saturating_add(b.2))
                }
                (Some(a), Some(b)) if a.0 < b.0 => {
                    i += 1;
                    *a
                }
                (Some(a), None) => {
                    i += 1;
                    *a
                }
                (_, Some(b)) => {
                    j += 1;
                    *b
                }
                (None, None) => break,
            };
            bytes = bytes.saturating_add(e.1);
            out.push(e);
        }
        Held { owned: 0, shared: out, shared_bytes: bytes }
    }

    /// Takes away `other`, merged here before ([`Holding::remove`]): its own bytes, and each
    /// shared allocation it was the last owner of.
    pub(crate) fn remove(&mut self, other: &Held) {
        self.owned = self.owned.saturating_sub(other.owned);
        if other.shared.is_empty() {
            return;
        }
        let mut j = 0;
        let mut bytes = 0u64;
        self.shared.retain_mut(|e| {
            while other.shared.get(j).is_some_and(|o| o.0 < e.0) {
                j += 1;
            }
            if let Some(o) = other.shared.get(j).filter(|o| o.0 == e.0) {
                e.2 = e.2.saturating_sub(o.2);
            }
            let keep = e.2 > 0;
            if keep {
                bytes = bytes.saturating_add(e.1);
            }
            keep
        });
        self.shared_bytes = bytes;
    }

    /// The union of `parts` (each merged in, owners added).
    pub(crate) fn union<'a>(parts: impl IntoIterator<Item = &'a Held>) -> Held {
        let mut h = Held::default();
        for p in parts {
            h.add(p);
        }
        h
    }
}

pub(crate) fn heap(m: &MultiPolygon) -> u64 {
    m.heap_bytes().unwrap_or(u64::MAX)
}

/// A stored outline's bytes: every node it holds (shared or not), as the walk counts them.
fn outline_bytes(o: &Outline) -> u64 {
    let mut total = 0u64;
    o.visit_nodes(&mut |n| {
        total = total.saturating_add(n.bytes());
        NodeVisit::Descend
    });
    total
}

/// A stored stack entry's body as a deep edit's replay makes it, reserved: a polygon fill's own
/// polygon; a ribbon's dry body as a sealed stroke's is reserved ([`stroke`]: a vertex every
/// quarter map unit of the boundary along its knots at the brush's full size, here twice over),
/// never more than its brush's budget allows (`max_vertices_per_mu` over the stroke's extent, its
/// length and diameter, as `brush` checks the body). `recipe` is the entry's brush, `None` when no
/// pack has it (the replay is then refused before any body is made).
fn body(e: &Entry, recipe: Option<&Recipe>, min_feature: Mu) -> u64 {
    let r = match &**e {
        EntryContent::Polygon(g) => return heap(&g.body),
        EntryContent::Ribbon(r) => r,
    };
    let Some(diameter) = recipe.and_then(|rec| Evaluator::new(rec, r.draw_scale, &r.overrides, min_feature).ok()).map(|ev| ev.reference_diameter().0) else {
        return SLACK;
    };
    let radius = diameter * Q as f64 / 2.0;
    let boundary = body_length(r.knots().map(|k| (k.x, k.y)), radius);
    let along = polygon(boundary).saturating_mul(2);
    let extent = mu(boundary / 2).saturating_add(if diameter.is_finite() { diameter.ceil() as u64 } else { 0 }).saturating_add(1);
    let cap = recipe.map_or(u64::MAX, |rec| {
        extent.saturating_mul(u64::from(rec.budget.max_vertices_per_mu)).saturating_mul(size::<fantasymapcraft_geom::GridPoint>()).saturating_add(SLACK)
    });
    along.min(cap)
}

/// A step's stored outline per vertex as the replay makes it (its point, its owner span, its share
/// of the nodes): 75 bytes measured (P1b-T3, review round 4: the kill workload's 3,010-vertex lake
/// coast, a polygon fill applied on the empty base), with a margin.
const OUTLINE_PER_VERTEX: u64 = 120;

/// The vertices of a polygon fill's polygon.
fn vertices(m: &MultiPolygon) -> usize {
    m.rings().map(|r| r.points().len()).sum()
}

/// Crossing marks reserved per pair of a ribbon's hulls whose bounds overlap: 2.8 to 3.9 measured
/// (#271b: the development land brush at sizes ½× to 8× on the 3,000-vertex comb, a scribble
/// across one place), with a margin.
const MARKS_PER_HULL_PAIR: u64 = 5;

/// The bound of a boolean of `edges` input edges, `segments` of them segments of the engine's
/// (at most `edges`), with `marks` crossing marks (`geom`'s terms, `geom::boolean_bound`),
/// reserved: past the column layout's threshold, two fragments a segment (a short edge reaches one
/// or two columns) and every mark repeated once.
fn bound(edges: u64, segments: u64, marks: u64) -> u64 {
    let columns = if segments > FRAGMENT_MIN_SEGMENTS {
        BYTES_PER_FRAGMENT.saturating_mul(2).saturating_mul(segments).saturating_add(BYTES_PER_REPEAT.saturating_mul(marks))
    } else {
        0
    };
    BYTES_PER_EDGE.saturating_mul(edges).saturating_add(BYTES_PER_MARK.saturating_mul(marks)).saturating_add(columns)
}

/// A ribbon's body union as a deep edit's replay makes it, reserved (#271b), and the most vertices
/// its body can have: its working memory by `geom`'s bound, estimated from the chain the brush
/// unites the hulls of (made here as the replay makes it, without a polygon: its brush `recipe`,
/// `None` when no pack has it, and then nothing, since the replay is refused before any body).
/// The input edges are those the brush counts for the union (`brush::body::union_input`, which it
/// refuses first under a cap), and the engine's segments at most as many (each hull holds at most
/// its two discs' points), with the loops themselves beside them; the marks
/// [`MARKS_PER_HULL_PAIR`] for each pair of hulls whose bounds overlap, counted exactly
/// (`geom::overlap_pairs`), wherever along the stroke they are. The body's vertices are at most
/// that input. An estimate: its marks and, past the column layout's threshold, its repeats are
/// measured rates, so a union past it is retried with its real need (see [`deep`]).
fn union(r: &Ribbon, recipe: Option<&Recipe>, min_feature: Mu, limits: &Limits) -> Option<(u64, u64)> {
    let recipe = recipe?;
    let ev = Evaluator::new(recipe, r.draw_scale, &r.overrides, min_feature).ok()?;
    let budget = BodyBudget::of(&recipe.budget);
    let spine = Spine::of_ribbon(r, ev.tolerance(), budget.max_chain_vertices, limits).ok()?;
    let taper = matches!(r.device, Device::Mouse | Device::Touch).then(|| MouseOutTaper::of_ribbon(recipe, r)).flatten();
    let out = taper.as_ref().map(MouseOutTaper::as_out_taper);
    let chain = ev.chain(&spine, out.as_ref()).ok()?;
    let input = fantasymapcraft_brush::body::union_input(&chain.vertices, ev.tolerance(), &budget).ok()?;
    let marks = hull_pairs(&chain.vertices).saturating_mul(MARKS_PER_HULL_PAIR);
    let loops = times(usize::try_from(input).unwrap_or(usize::MAX), size::<fantasymapcraft_geom::GridPoint>());
    Some((bound(input, input, marks).saturating_add(loops).saturating_add(SLACK), input))
}

/// The pairs of a chain's hulls (one per segment: its two discs) whose bounds overlap, touching
/// included, counted exactly in O(n log n) (`geom::overlap_pairs`).
fn hull_pairs(v: &[ChainVertex]) -> u64 {
    // Each hull's bounds: its two centres, grown by the larger radius and a quantum of rounding.
    let boxes: Vec<GridRect> = v
        .windows(2)
        .filter_map(|w| {
            let [a, b] = w else { return None };
            let r = a.radius.max(b.radius);
            let r = if r.is_finite() { r.ceil() as i64 + 1 } else { i64::MAX / 4 };
            Some(GridRect::new(
                fantasymapcraft_geom::GridPoint::new(a.pos.x.min(b.pos.x).saturating_sub(r), a.pos.y.min(b.pos.y).saturating_sub(r)),
                fantasymapcraft_geom::GridPoint::new(a.pos.x.max(b.pos.x).saturating_add(r), a.pos.y.max(b.pos.y).saturating_add(r)),
            ))
        })
        .collect();
    fantasymapcraft_geom::overlap_pairs(&boxes, usize::MAX).unwrap_or(u64::MAX)
}

/// A step of a deep edit's replay, reserved (#271b): its boolean's working memory by `geom`'s
/// bound ([`bound`]), for the most of the outline a step reads (`outline` vertices: its window in
/// the cells, D146 PR 2) and the largest body (`body` vertices), two marks a body edge where it cuts
/// the coast.
fn step(outline: u64, body: u64) -> u64 {
    let edges = outline.saturating_add(body);
    bound(edges, edges, body.saturating_mul(2))
}

/// What a deep edit's replay holds per vertex of a cell index of its outline (`brush-model`'s
/// `OutlineCells`, cells of 64 map units, D146): the index's heap and, while it is built or grows,
/// the buffer a growth replaces (alive during the copy, which `geom`'s cap counts). Measured on the
/// comb coasts of §5 (P1b deep edits, PR 2): heap 400–413 bytes a vertex, a build's peak 471–484,
/// the least cap a build is taken at 452–465, at 15k, 60k and 250k vertices; with a margin. The
/// index is built before anything else the replay holds but its bodies, so the rest of the
/// reservation (the sharing's 160 bytes a vertex, the windows, the boolean) is room for it too:
/// `geom`'s jagged comb (547 bytes a vertex) is built. Shapes past that (squares 2.7–4.3 KB a
/// vertex, 20-vertex fills of long edges 7.1–7.4 KB, a long-spiked star 12.6 KB) fall back to the
/// whole ring past [`INDEX_FLOOR`]: the index refuses at its cap before it allocates (D146 PR 1,
/// ruling (C)), which costs speed, not safety.
const REPLAY_INDEX_PER_VERTEX: u64 = 512;
/// The least a cell index is reserved, whatever its outline's vertices: a small outline of long
/// edges holds far more a vertex (a 21-vertex outline's index 105 KB, 20-vertex fills' 141–149 KB).
const INDEX_FLOOR: u64 = 256 << 10;

/// The cell index a replay builds of an outline of `vertices` vertices, reserved
/// ([`REPLAY_INDEX_PER_VERTEX`], at least [`INDEX_FLOOR`]).
fn cell_index(vertices: usize) -> u64 {
    times(vertices, REPLAY_INDEX_PER_VERTEX).max(INDEX_FLOOR)
}

/// What the set of node addresses a replay keeps costs per address, at most (`region`'s
/// `ADDRESS_BYTES`: a B-tree of `usize` keys, its nodes at least half full).
const ADDRESS_BYTES: u64 = 32;

/// How far beyond an operation's body a step in the cells reads and rewrites the outline, in
/// quanta: `region`'s `EXPANSION` cells around the body's, and one more for the cell a box's edge
/// falls in.
const WINDOW_REACH: i64 = ((fantasymapcraft_region::EXPANSION as i64) + 1) << fantasymapcraft_region::CELL_LOG2;

/// Where a deep edit's replay starts and what it applies, as its reservation reads them (D146 PR 2):
/// the outline it starts from (`None`: the empty base), and the entries from there to the top as
/// the edit leaves them.
struct Replayed<'a> {
    start: Option<&'a Outline>,
    /// The start's length (0: the base).
    from: usize,
    applied: Vec<&'a Entry>,
}

impl<'a> Replayed<'a> {
    /// The replay of `p` from the highest checkpoint of `checkpoints` holding at most the first
    /// `below` entries (`region`'s `Checkpoints::best`), else from the base, applying `applied`
    /// (the entries from that start on, as the edit leaves them).
    ///
    /// The checkpoints' keys are not checked here (`stroke::edit_entry` keys every entry). A
    /// checkpoint of length `c` is trusted when the stack's first `c` entries are the very handles
    /// the set was last brought up to (`Checkpoints::stack`, recorded by the appends and deep edits
    /// that fed it) over the same base: a prefix an undo or a redo leaves as it was. Any other may
    /// be stale, and the replay may start lower: the base is reserved for.
    fn of(p: &'a Painted, checkpoints: &'a Checkpoints, below: usize, applied: impl Fn(usize) -> Vec<&'a Entry>) -> Replayed<'a> {
        let base = p.base.as_ref().map(|b| &b.outline).filter(|o| !o.is_empty());
        let same_base = |b: &Outline| match base {
            Some(o) => Arc::ptr_eq(o.shared_index(), b.shared_index()),
            None => b.is_empty(),
        };
        // How many of the stack's first entries are the handles the set was brought up to.
        let prefix = checkpoints
            .stack()
            .filter(|(b, _)| same_base(b))
            .map_or(0, |(_, entries)| entries.iter().zip(&p.entries).take_while(|(a, b)| a.addr() == b.addr()).count());
        let checkpoint = checkpoints.kept().iter().rev().find(|c| c.len <= below && c.len <= prefix);
        let (start, from) = checkpoint.map_or((base, 0), |c| (Some(&c.outline), c.len));
        Replayed { start, from, applied: applied(from) }
    }
}

/// The box of what an entry's body may cover, in quanta: a polygon fill's polygon's; a ribbon's
/// knots grown by its brush's full size twice over (`recipe`: its brush, `None` when no pack has it,
/// and then none, since the replay is refused before any body).
fn body_box(e: &Entry, recipe: Option<&Recipe>, min_feature: Mu) -> Option<GridRect> {
    match &**e {
        EntryContent::Polygon(g) => g.body.bounds(),
        EntryContent::Ribbon(r) => {
            let diameter = recipe.and_then(|rec| Evaluator::new(rec, r.draw_scale, &r.overrides, min_feature).ok()).map(|ev| ev.reference_diameter().0)?;
            let reach = if diameter.is_finite() { (diameter * Q as f64).ceil() as i64 } else { i64::MAX / 4 };
            let knots = GridRect::bounding(r.knots().map(|k| fantasymapcraft_geom::GridPoint::new(k.x, k.y)))?;
            Some(grown(knots, reach))
        }
    }
}

fn grown(r: GridRect, by: i64) -> GridRect {
    GridRect::new(
        fantasymapcraft_geom::GridPoint::new(r.min().x.saturating_sub(by), r.min().y.saturating_sub(by)),
        fantasymapcraft_geom::GridPoint::new(r.max().x.saturating_add(by), r.max().y.saturating_add(by)),
    )
}

/// The vertices of `o`'s chunks within an operation's reach of `body` ([`WINDOW_REACH`]), through
/// its trees' node boxes (`Outline::vertices_meeting`): what a step in the cells may read and
/// rewrite. 0 for the empty outline.
fn window(o: Option<&Outline>, body: GridRect) -> u64 {
    let mut work = fantasymapcraft_brush_model::outline::FindWork::default();
    o.map_or(0, |o| o.vertices_meeting(grown(body, WINDOW_REACH), &mut work) as u64)
}

/// The vertices of the polygon fills a replay applied so far, counted by cells of
/// [`WINDOW_REACH`] quanta (columns, then rows): what a later step may read of them though
/// neither the start nor the stored outline holds them. Each fill is counted once, when it is
/// applied (linear in its vertices); a window sums the cells its box meets, so admission does not
/// grow with entries times fill vertices (review of #324, verify).
#[derive(Default)]
struct FillGrid {
    columns: BTreeMap<i64, BTreeMap<i64, u64>>,
}

impl FillGrid {
    fn cell(v: i64) -> i64 {
        v.div_euclid(WINDOW_REACH)
    }

    fn add(&mut self, fill: &MultiPolygon) {
        for p in fill.rings().flat_map(|r| r.points().iter()) {
            let n = self.columns.entry(Self::cell(p.x)).or_default().entry(Self::cell(p.y)).or_default();
            *n = n.saturating_add(1);
        }
    }

    /// The vertices in the cells within an operation's reach of `body`: never fewer than lie
    /// within that reach.
    fn meeting(&self, body: GridRect) -> u64 {
        let r = grown(body, WINDOW_REACH);
        let (y0, y1) = (Self::cell(r.min().y), Self::cell(r.max().y));
        self.columns
            .range(Self::cell(r.min().x)..=Self::cell(r.max().x))
            .flat_map(|(_, rows)| rows.range(y0..=y1).map(|(_, n)| *n))
            .fold(0u64, u64::saturating_add)
    }
}

/// The replay's part of a deep edit's reservation (D146 PR 2): what it holds by what it touches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct ReplayTerms {
    /// The cell index of the widest outline a step reads, and the start's copy it is built from
    /// and the set of its nodes' addresses.
    index: u64,
    /// Of it, the set of the start's node addresses.
    set: u64,
    /// The outline nodes the steps make: each operation's window and body
    /// ([`OUTLINE_PER_VERTEX`]).
    touched: u64,
    /// The largest step's boolean in the cells: the widest window and the thickest body.
    cell_step: u64,
    /// A step the cells cannot take (`region::Whole`: an outline awaiting the pairing rule,
    /// #243's `Refused`, `Split`, `Carved`, `Crowded`, `Unhomed`, `Inconsistent`), through the
    /// whole ring with the index dropped: its copy of the widest outline and the larger of its
    /// boolean's bound and the stack rule's maps (`region::WHOLE_STEP_PER_VERTEX`).
    whole: u64,
    /// Its boolean's bound alone.
    whole_bound: u64,
    /// A first step whose body has more vertices than the start (a coast's own fill over the
    /// empty base), which `region` takes through the whole ring before it builds the index: as a
    /// whole step over the start (0 when the first step goes in the cells).
    first: u64,
    /// Its boolean's bound alone.
    first_bound: u64,
}

/// A step through the whole ring of an outline of `outline` vertices and a body of `body`, the
/// index dropped: its copy of the outline and the larger of its boolean's bound ([`step`]) and
/// the stack rule's maps and the outline it makes (`region::WHOLE_STEP_PER_VERTEX`, which follow
/// the boolean); and the bound alone.
fn whole_step(outline: u64, body: u64) -> (u64, u64) {
    let bound = step(outline, body);
    let maps = fantasymapcraft_region::WHOLE_STEP_PER_VERTEX.saturating_mul(outline.saturating_add(body));
    let copy = outline.saturating_mul(fantasymapcraft_brush_model::Outline::REGION_COPY_PER_VERTEX);
    (copy.saturating_add(bound.max(maps)), bound)
}

/// [`ReplayTerms`] of `r`, the replay of `p` (stored outline `p.outline`), each entry's body as
/// `made` gives its vertices.
fn replay_terms<'r>(
    p: &Painted,
    r: &Replayed<'_>,
    recipes: &dyn Fn(&BrushRef) -> Option<&'r Recipe>,
    min_feature: Mu,
    made: &dyn Fn(&Entry) -> u64,
) -> ReplayTerms {
    let brush_of = |e: &Entry| match &**e {
        EntryContent::Ribbon(rb) => recipes(&rb.brush),
        EntryContent::Polygon(_) => None,
    };
    let start_vertices = r.start.map_or(0, Outline::vertex_count);
    let mut nodes = 0usize;
    if let Some(o) = r.start {
        o.visit_nodes(&mut |_| {
            nodes += 1;
            NodeVisit::Descend
        });
    }
    // The first step goes through the whole ring when its body outnumbers the start's vertices.
    let first_body = r.applied.first().map_or(0, |e| made(e));
    let first_whole = first_body > start_vertices as u64;
    let (mut touched, mut widest_window, mut thickest, mut fill) = (0u64, 0u64, 0u64, 0usize);
    // The polygon fills applied before each step: their vertices may lie beneath it though neither
    // the start nor the stored outline holds them (a coast's own fill a later stroke cuts away).
    let mut fills = FillGrid::default();
    for (n, e) in r.applied.iter().enumerate() {
        let body = made(e);
        // The first step reads the start itself; a later one an outline between the start and the
        // stored one, read on the larger, or on the fills applied before it.
        let w = body_box(e, brush_of(e), min_feature)
            .map_or(0, |b| if n == 0 { window(r.start, b) } else { window(r.start, b).max(window(Some(&p.outline), b)).max(fills.meeting(b)) });
        if let EntryContent::Polygon(g) = &***e {
            fills.add(&g.body);
        }
        touched = touched.saturating_add(w.saturating_add(body).saturating_mul(OUTLINE_PER_VERTEX));
        if n > 0 || !first_whole {
            widest_window = widest_window.max(w);
            thickest = thickest.max(body);
        }
        if let EntryContent::Polygon(g) = &***e {
            fill = fill.max(vertices(&g.body));
        }
    }
    // The index grows with the outline beneath each step: at most the stored outline, or the start
    // with a polygon fill applied on it (a bite's detail a later step hides, a coast's own fill
    // over the empty base).
    let widest = start_vertices.saturating_add(fill).max(p.outline.vertex_count());
    let set = times(nodes, ADDRESS_BYTES);
    let index = cell_index(widest).saturating_add(times(start_vertices, fantasymapcraft_brush_model::Outline::REGION_COPY_PER_VERTEX)).saturating_add(set);
    let (whole, whole_bound) = whole_step(widest as u64, thickest);
    let (first, first_bound) = if first_whole { whole_step(start_vertices as u64, first_body) } else { (0, 0) };
    ReplayTerms { index, set, touched, cell_step: step(widest_window, thickest), whole, whole_bound, first, first_bound }
}

/// A deep edit `edit` of entry `k` (P1b-T3), reserved before it runs (D146 PR 2: by what its
/// replay touches, the replay going through the cells). Each phase is reserved the larger of what
/// it may hold, not the sum, since `region` holds them one after another:
///
/// ```text
/// max(largest union, first, touched + max(index + cell step, whole), touched + share)
///       + the bodies made (from the start up, and the replacement) + own + SLACK
/// ```
///
/// - The replay's start: the highest checkpoint at or below `k` of `checkpoints` (the object's, as
///   the replay is given them) that holds a prefix of the stack, by its entries' handles, else
///   the base ([`Replayed`]); it applies the entries from there to the top, with the edit.
/// - `index`: the cell index the replay builds of its start and keeps through every step, for the
///   widest outline it may describe ([`REPLAY_INDEX_PER_VERTEX`], at least [`INDEX_FLOOR`]: the
///   larger of the start and the stored outline, and a polygon fill applied on top of it), the
///   start's copy it is built from, and the set of the start's node addresses.
/// - `touched`: the outline nodes the steps make (kept by the checkpoints made and by the step's
///   outline), per vertex of each applied entry's window (the vertices of the outline's chunks
///   within [`WINDOW_REACH`] of its body's box, on the start for the first step, else on the
///   larger of the start, the stored outline and the polygon fills applied before it) and of its
///   body ([`OUTLINE_PER_VERTEX`]).
/// - The cell step: one step's boolean in the cells ([`step`], the widest window and the
///   thickest body applied in the cells), whose bound the replay checks against what is left
///   before it runs (#271b).
/// - `whole`: a step the cells cannot take, through the whole ring with the index dropped first
///   unless both fit (`region` holds them together only then): an outline awaiting the pairing
///   rule (`region::Whole::Unpaired`), #243's kept piece (`Refused`), a polygon cut in two or
///   carved through a hole (`Split`, `Carved`), nested rings past the find cap (`Crowded`), an
///   unsettled hole (`Unhomed`), or an inconsistent change (`Inconsistent`). Its copy of the
///   widest outline and the larger of its boolean's bound and the stack rule's maps
///   (`region::WHOLE_STEP_PER_VERTEX`, which follow the boolean).
/// - `first`: a first step whose body outnumbers the start's vertices (a coast's own fill over
///   the empty base, the first deep edit of a loaded coast), which `region` takes through the whole
///   ring before it builds the index of its result: as a whole step over the start.
/// - One body's union ([`union`]; one at a time, each released before the next, before any step).
///   [`DeepReservation::bounds`] is the largest of the bounds above.
/// - The bodies the edit makes ([`body`], with `recipes` the brushes of the session's packs; D146
///   PR 3): those of the entries from the replay's start up, the edited one's old body among them,
///   and the replacement's (`edit`'s entry, 0 for a deletion); the final sharing ([`SHARE_PER_VERTEX`],
///   after the steps, the index gone: `region` holds the index it built through the sharing only
///   where both fit the last step's room, #341); the result's copy of the stack's entries
///   ([`painted_own`]) and the replay's vectors per entry (`stroke::replay_vectors`).
///
/// Measured, a delete ten deep on a 250k comb is reserved 177 MB from a checkpoint and 219 MB from
/// the empty base (594 MB before): both run on the scheduler under the default limits (F12, #302).
///
/// **Advisory** (#271b, review round 1). An estimate from the object read, not a proof, as every
/// reservation is: the replay is charged as it goes, a step's boolean and a body's union refused
/// before they allocate (by their bounds), the index's every growth refused before it allocates
/// past its cap (D146 PR 1), the rest after the step that passes it. A replay past
/// this estimate is not refused for it: the edit is staged again, once, its allowance for the
/// refused part replaced by that part's real need (`stroke::deep`), and run within the budget the
/// committed document leaves; a real need past that is refused, and so, rarely, is one whose
/// second run meets a later part larger still (refused with its real need: split the edit or
/// settle the stack). As in T3, an estimate past the room still runs at its commit.
///
/// **Bounded overshoot** (D146 PR 2, ruling 1(b)), measured once, not a bound proven. A step's
/// output is charged once made, against its window's estimate. A step whose outline grows past it
/// (steps over detail an earlier step exposed and a later one hides, which neither the start nor
/// the stored outline holds) is caught after it, and the replay refused (and restaged) before the
/// next: at most one step's output passes the reservation. Worst found: a bite of 80,000 vertices
/// out of a tooth, thin fills over it, one hiding it; one step's output past its estimate at most
/// 2.94 MB, the same at 60k and 250k vertices (about 37 bytes a vertex of that detail within the
/// step's reach). A step through the whole ring is held beside the index only where both fit, and
/// the reservation holds the larger, so it does not pass the reservation by the coast (review
/// round 1: before, 360 bytes a vertex of the outline beneath).
///
/// What the replay holds and is never charged: the stack rule's own maps
/// around a step's boolean, the comparison with the outline before, the
/// brush's spine, chain and hull loops beside a body's union (refused by their edge term, not
/// charged), the chain [`union`] builds here, near-collinear stacks the bound does not bound
/// (#276), and a step in the cells' own working buffers beside its index (D146 PR 1: the index is
/// held within its byte cap, but `geom`'s edit of it reads and lists the changed edges outside
/// that cap; they follow the step's change, measured at about 196 bytes per changed vertex, geom
/// card invariant 9).
pub(crate) fn deep<'r>(
    before: &Object,
    k: usize,
    edit: &EntryEdit,
    checkpoints: &Checkpoints,
    recipes: &dyn Fn(&BrushRef) -> Option<&'r Recipe>,
    min_feature: Mu,
    limits: &Limits,
) -> DeepReservation {
    let Some(p) = painted_of(before) else { return DeepReservation { bytes: SLACK, bounds: 0, coast: 0, with_index: None } };
    let replaced = match edit {
        EntryEdit::Replace(e) => Some(e),
        EntryEdit::Delete => None,
    };
    let replay =
        Replayed::of(p, checkpoints, k, |from| p.entries.iter().enumerate().skip(from).filter_map(|(i, e)| if i == k { replaced } else { Some(e) }).collect());
    // The bodies made: the entries' from the start up (the edited one's old body too) and the
    // replacement's.
    let made: Vec<&Entry> = p.entries.iter().skip(replay.from).chain(replaced).collect();
    replay_reservation(p, &replay, &made, recipes, min_feature, limits)
}

/// [`deep`]'s terms for the replay `replay` of `p`, the bodies of `made` made (D146 PR 3: a deep
/// edit's from its start up and its replacement's, a settle's of the entries it folds and settles).
fn replay_reservation<'r>(
    p: &Painted,
    replay: &Replayed<'_>,
    made: &[&Entry],
    recipes: &dyn Fn(&BrushRef) -> Option<&'r Recipe>,
    min_feature: Mu,
    limits: &Limits,
) -> DeepReservation {
    let brush_of = |e: &Entry| match &**e {
        EntryContent::Ribbon(r) => recipes(&r.brush),
        EntryContent::Polygon(_) => None,
    };
    let bodies = made.iter().map(|e| body(e, brush_of(e), min_feature)).fold(0u64, u64::saturating_add);
    let share = times(p.outline.vertex_count(), SHARE_PER_VERTEX);
    let own = painted_own(p).saturating_add(replay_vectors(p.entries.len()));
    // Each body's union and its vertices (at most the body's reservation's, and at most its
    // union's input), by the entry's address: one for each body made.
    let made: Vec<(usize, u64, u64)> = made
        .iter()
        .map(|&e| {
            let reserved = body(e, brush_of(e), min_feature) / size::<fantasymapcraft_geom::GridPoint>();
            let (u, v) = match &**e {
                EntryContent::Ribbon(r) => union(r, recipes(&r.brush), min_feature, limits).map_or((0, reserved), |(u, v)| (u, v.min(reserved))),
                EntryContent::Polygon(g) => (0, vertices(&g.body) as u64),
            };
            (e.addr(), u, v)
        })
        .collect();
    let vertices_of = |e: &Entry| made.iter().find(|m| m.0 == e.addr()).map_or(0, |m| m.2);
    let t = replay_terms(p, replay, recipes, min_feature, &vertices_of);
    let union = made.iter().map(|m| m.1).max().unwrap_or(0);
    // Each phase holds the larger of what it may, not their sum: a first step through the whole
    // ring before the index is built; the steps, beside the outline nodes they make, in the cells
    // or one of them through the whole ring with the index dropped; the final sharing beside the
    // nodes the steps kept, the index and booleans gone; a body's union, before any step.
    let steps = t.touched.saturating_add(t.index.saturating_add(t.cell_step).max(t.whole));
    let shared = t.touched.saturating_add(share);
    let rest = bodies.saturating_add(own).saturating_add(SLACK);
    // The phases below are restated, with a handed index in place of the estimate, by
    // `WithIndex::bytes`: a change to one is a change to the other.
    let bytes = union.max(t.first).max(steps).max(shared).saturating_add(rest);
    let bounds = union.max(t.cell_step).max(t.whole_bound).max(t.first_bound);
    let built = t.index.saturating_sub(t.set);
    let with_index = WithIndex { union, first: t.first, built, touched: t.touched, set: t.set, cell_step: t.cell_step, whole: t.whole, share, rest };
    DeepReservation { bytes, bounds, coast: t.index.max(t.whole).max(t.first).max(share), with_index: Some(with_index) }
}

/// A deep edit's reservation remade for the cell index its scheduler keeps for the object, handed
/// to its replay (D146 PR 4, [`WithIndex::bytes`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct WithIndex {
    union: u64,
    /// A first step through the whole ring before any index (as [`deep`]'s), and the index the
    /// replay then builds of its result (the index term but the set).
    first: u64,
    built: u64,
    touched: u64,
    /// The set of the start's node addresses (the index term's part that is not the index).
    set: u64,
    cell_step: u64,
    whole: u64,
    share: u64,
    /// The bodies made, the copy of the stack's entries, the replay's vectors and [`SLACK`].
    rest: u64,
}

impl WithIndex {
    /// The reservation of a replay handed an index of `index` bytes (`OutlineCells::heap_bytes`):
    /// [`deep`]'s terms with the index term made of that index alone (no estimate, no copy to build
    /// it from: it is carried to the start, not built), held from the start of the job to its end,
    /// beside each body's union and the final sharing too, since it is carried to the published
    /// outline and handed back:
    ///
    /// ```text
    /// max(index + largest union, first, touched + max(index + set + cell step, whole), touched + share + index)
    ///       + the bodies made + own + SLACK
    /// ```
    ///
    /// Where a first step may go through the whole ring before any index (`first`, from the
    /// bodies' reserved vertices, which over-count), `region` drops the handed index before it when
    /// it does and builds one of its result, so `index` is then the larger of the two.
    ///
    /// The scheduler holds that index already (the kept index, charged as it holds it), so admission
    /// reserves this less the index: the index term is 0 (design §2.2). A step through the whole ring
    /// that does not fit beside it drops it (`region`), as it does an index the replay built.
    ///
    /// It restates [`replay_reservation`]'s phases (the union, `first`, the steps, the share) with
    /// that index: a change to one is a change to the other.
    pub(crate) fn bytes(&self, handed: u64) -> u64 {
        let index = if self.first > 0 { handed.max(self.built) } else { handed };
        let steps = self.touched.saturating_add(index.saturating_add(self.set).saturating_add(self.cell_step).max(self.whole));
        let shared = self.touched.saturating_add(self.share).saturating_add(index);
        handed.saturating_add(self.union).max(self.first).max(steps).max(shared).saturating_add(self.rest)
    }
}

/// What a deep edit is reserved ([`deep`]): in all, and the part of it for one step's or one
/// body union's bound, which `geom` checks without handing it back, reported in its peak; and of
/// it, the part that follows the coast (the larger of the cell index, a step through the whole
/// ring and the final sharing).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DeepReservation {
    pub bytes: u64,
    pub bounds: u64,
    pub coast: u64,
    /// Its terms for a replay handed the scheduler's kept index of the object (D146 PR 4); `None`
    /// for a settle, which takes none.
    pub with_index: Option<WithIndex>,
}

/// A settle of the oldest `len` entries (P1b-T4), reserved before it runs: its fold's terms as a
/// deep edit's ([`deep`]: from the highest checkpoint at or below its lowest candidate, the
/// entries up to `len` applied; their bodies and those beneath the start, the sharing, the copy
/// of the entries and the vectors),
/// and four times the largest outline besides: the stored outline and the new base with their
/// owners renamed, and the settle-time check's index of the base's and the stored outline's
/// settled pieces (a point pair, a key and an interval each, under an outline vertex's bytes). The
/// fold keeps the outlines of its candidates (at most `region::SETTLE_TRIES`), sharing nodes; they
/// are charged by address as it goes, as a deep edit's checkpoints are, and reserved as its
/// steps' outlines are. An estimate, as [`deep`] is, advisory as its is (#271b).
pub(crate) fn settle<'r>(
    before: &Object,
    len: usize,
    checkpoints: &Checkpoints,
    recipes: &dyn Fn(&BrushRef) -> Option<&'r Recipe>,
    min_feature: Mu,
    limits: &Limits,
) -> DeepReservation {
    let Some(p) = painted_of(before) else { return DeepReservation { bytes: SLACK, bounds: 0, coast: 0, with_index: None } };
    let lo = len.saturating_sub(fantasymapcraft_region::SETTLE_TRIES - 1).max(1);
    let replay = Replayed::of(p, checkpoints, lo, |from| p.entries.iter().take(len).skip(from).collect());
    // The bodies made: those of the entries the fold may apply and settle, none above them.
    let made: Vec<&Entry> = p.entries.iter().take(len).collect();
    let folded = replay_reservation(p, &replay, &made, recipes, min_feature, limits);
    let largest = checkpoints.outlines().map(outline_bytes).fold(outline_bytes(&p.outline), u64::max);
    DeepReservation { bytes: folded.bytes.saturating_add(largest.saturating_mul(4)), with_index: None, ..folded }
}

/// A ribbon's own buffers: its brush id's bytes, its parts, their knots and its pressure-curve
/// override's points (the heap fields [`entries_heap`] lists).
pub(crate) fn ribbon_own(r: &Ribbon) -> u64 {
    let parts = r.parts.iter().fold(times(r.parts.capacity(), size::<Part>()), |t, p| t.saturating_add(times(p.knots.capacity(), size::<Knot>())));
    parts.saturating_add(brush_id(&r.brush)).saturating_add(r.overrides.pressure.as_ref().map_or(0, |c| times(c.points.capacity(), size::<[f64; 2]>())))
}

/// A brush id's string: its bytes (a clone allocates exactly as many).
fn brush_id(b: &BrushRef) -> u64 {
    times(b.id.as_str().len(), 1)
}

/// What a held stack owns alone: its entry list and its base's run list, a pointer each (the
/// entries and runs are shared allocations, [`Holding::painted`]).
pub(crate) fn painted_lists(p: &Painted) -> u64 {
    let runs = p.base.as_ref().map_or(0, |b| times(b.runs.capacity(), size::<fantasymapcraft_brush_model::BaseRun>()));
    times(p.entries.capacity(), size::<Entry>()).saturating_add(runs)
}

/// A stack's own buffers (its entries and theirs, [`entries_heap`]), not its outlines' shared nodes:
/// what a reservation counts for a copy of its entries.
pub(crate) fn painted_own(p: &Painted) -> u64 {
    times(p.entries.capacity(), size::<Entry>()).saturating_add(entries_heap(&p.entries))
}

/// What a copy of `entries` allocates: a vector of exactly that many and each entry's own buffers
/// (P1b-T4: a settle's copy of the entries it keeps, bounded before it is made).
pub(crate) fn entries_own(entries: &[Entry]) -> u64 {
    times(entries.len(), size::<Entry>()).saturating_add(entries_heap(entries))
}

/// Every buffer a clone of `entries`' entries allocates (review of T4, verify: the brush ids and
/// pressure curves were missed). The heap fields of `brush-model`'s entry types, each counted:
/// - `EntryContent::Ribbon` (`Ribbon`): `brush.id` (a `BrushId`'s string), `parts` and each part's
///   `knots`, `overrides.pressure`'s `points` ([`ribbon_own`]);
/// - `EntryContent::Polygon` (`PolygonEntry`): `brush.id`, `body` (its polygons, rings and holes,
///   [`heap`]), `tips` (its runs and their brush ids, `Tips::heap_bytes`).
///
/// The other fields (ids, seeds, modes, numbers, `Knot`'s) are inline. A heap field added to
/// these types must be added here.
fn entries_heap(entries: &[Entry]) -> u64 {
    entries.iter().fold(0u64, |t, e| {
        t.saturating_add(match &**e {
            EntryContent::Ribbon(r) => ribbon_own(r),
            EntryContent::Polygon(g) => brush_id(&g.brush).saturating_add(heap(&g.body)).saturating_add(g.tips.as_ref().map_or(0, Tips::heap_bytes)),
        })
    })
}

/// A detailed outline's own bytes: itself. Not its edge state or validation cache (the rings'
/// trees and derived chunks, the cell maps' nodes, the kept rings), which detailed outlines share
/// ([`detailed_shared`]).
pub(crate) fn detailed(_d: &Detailed) -> u64 {
    size::<Detailed>()
}

/// A detailed outline's edge state and validation cache, each allocation (the state, every tree
/// node, every derived chunk, every cell map node, the kept rings) a shared one counted once
/// however many detailed outlines (looks, results, their copies, later derivations of the same
/// stroke) hold it; and the stored outline it was derived from, node by node.
pub(crate) fn detailed_shared(h: &mut Holding, d: &Detailed) {
    d.visit_shared(&mut |addr, bytes| {
        h.at(addr, bytes);
    });
    h.outline(d.outline());
}

pub(crate) fn detailed_arc(h: &mut Holding, d: &Arc<Detailed>) {
    h.arc(d, || ARC_HEADER.saturating_add(detailed(d)));
    detailed_shared(h, d);
}

/// A tail result: its detailed edge (its state shared), and its outline's index and chunks
/// (shared with the committed outline where it did not change).
pub(crate) fn tail_result_held(h: &mut Holding, t: &Arc<TailResult>) {
    h.arc(t, || ARC_HEADER.saturating_add(size::<TailResult>()).saturating_add(detailed(&t.detailed)));
    detailed_shared(h, &t.detailed);
    h.outline(&t.outline);
}

pub(crate) fn chain(capacity: usize) -> u64 {
    times(capacity, size::<ChainVertex>())
}

/// Map units from quanta, rounded up.
fn mu(quanta: u64) -> u64 {
    quanta / Q + 1
}

/// An outline's length in quanta, measured along both axes (never less than its length).
fn length(o: &Outline) -> u64 {
    o.rings().flat_map(OutlineRing::edges).map(|(a, b)| a.x.abs_diff(b.x).saturating_add(a.y.abs_diff(b.y))).fold(0u64, u64::saturating_add)
}

/// The length in quanta of the boundary of a stroke's body along `points` with the largest
/// radius `radius` (quanta): both sides of the path and its round ends, each measured along both
/// axes.
fn body_length(points: impl Iterator<Item = (i64, i64)>, radius: f64) -> u64 {
    let mut path = 0u64;
    let mut last: Option<(i64, i64)> = None;
    for p in points {
        if let Some(l) = last {
            path = path.saturating_add(l.0.abs_diff(p.0).saturating_add(l.1.abs_diff(p.1)));
        }
        last = Some(p);
    }
    let ends = if radius.is_finite() && radius > 0.0 { (radius * 8.0).ceil() as u64 } else { 0 };
    path.saturating_mul(2).saturating_add(ends)
}

/// An edge derived along `quanta` of outline, reserved: its samples, each a point, and its
/// validation cache, an entry per cell of [`CACHE_CELL_MU`] it passes (P1b-M1c: an entry per
/// sample before, which overstated a 60k comb's first look 40-fold, past the default derived cap).
fn edge(quanta: u64) -> u64 {
    let mu = mu(quanta);
    mu.saturating_mul(SAMPLES_PER_MU)
        .saturating_mul(size::<fantasymapcraft_geom::GridPoint>())
        .saturating_add((mu / CACHE_CELL_MU + 1).saturating_mul(CACHE_CELL))
}

/// A polygon along `quanta` of boundary, reserved: a vertex every quarter map unit.
fn polygon(quanta: u64) -> u64 {
    mu(quanta).saturating_mul(SAMPLES_PER_MU).saturating_mul(size::<fantasymapcraft_geom::GridPoint>()).saturating_add(SLACK)
}

/// The numbers a tail reservation is made from, read from a borrowed stack and chain (nothing is
/// copied).
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct TailSize {
    /// The committed outline's bytes (its index and chunks), its length in quanta and its vertices.
    pub outline: u64,
    pub outline_len: u64,
    pub outline_vertices: usize,
    pub owners: usize,
    /// The chain's vertices, stable and provisional, and its body's boundary length in quanta.
    pub vertices: usize,
    pub body_len: u64,
}

/// The committed outline's part of a [`TailSize`], read once when a tail is set up over it
/// (P1b-M1c, F1: not on every frame).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct BaseSize {
    pub outline: u64,
    pub outline_len: u64,
    pub outline_vertices: usize,
    pub owners: usize,
}

impl BaseSize {
    pub(crate) fn of(committed: Option<&Painted>) -> BaseSize {
        BaseSize {
            outline: committed.map_or(0, |p| outline_bytes(&p.outline)),
            outline_len: committed.map_or(0, |p| length(&p.outline)),
            outline_vertices: committed.map_or(0, |p| p.outline.vertex_count()),
            owners: committed.map_or(0, |p| p.entries.len()),
        }
    }
}

impl TailSize {
    pub(crate) fn of(base: BaseSize, stable: &[ChainVertex], tail: &[ChainVertex]) -> TailSize {
        let all = || stable.iter().chain(tail);
        let radius = all().map(|v| v.radius).fold(0.0, f64::max);
        TailSize {
            outline: base.outline,
            outline_len: base.outline_len,
            outline_vertices: base.outline_vertices,
            owners: base.owners,
            vertices: stable.len().saturating_add(tail.len()),
            body_len: body_length(all().map(|v| (v.pos.x, v.pos.y)), radius),
        }
    }
}

/// The tail worker, reserved: the committed outline and the speculative one beside it with the
/// stroke's body, their spans, the committed outline's cell index, its styles and its last
/// validation cache along both, each counted generously. Grows with the geometry fed. What the
/// worker is charged is what it holds (`TailWorker::retained_bytes`, #74); this is the room a
/// computation of it is given to grow into (less what it holds already).
///
/// **Local** (P1b-M1c, F2): a worker that derives from an edge it holds (handed over, or its last
/// result's) derives locally, and its outlines share every node the stroke does not reach: it is
/// given room for what it reads and makes around the stroke ([`local_length`]), not along the
/// whole coast. Its cell index is reserved by the outline's vertices until it has one (the room
/// less what it holds, as before).
///
/// **Whole, beside a look** (P1b-M1c, (c)): a whole derivation of the outline beneath the stroke,
/// when the object's look is of that outline, its region drawn at the tail's level of detail (the
/// look whose edge a worker is handed), holds about what that look holds (`look`, its counted
/// holding), and the stroke's own part around it: it is reserved twice the look and a local
/// revision's room, never more than from the coast's length. An estimate, measured on the comb,
/// not a bound: eviction and refusal guard it, as every reservation. A first rough stroke on a coast whose
/// look has no rough owner is such a revision: its cache's field (the largest amplitude) changes,
/// so it cannot be local.
pub(crate) fn worker(t: &TailSize, local: bool, look: Option<u64>) -> u64 {
    // Locally never more than through the whole outline (a small object's whole is the less).
    let whole = (t.outline_len.saturating_add(t.body_len), t.outline.saturating_mul(4));
    let l = local_length(t);
    let near = (l.min(whole.0), polygon(l).saturating_mul(4).min(whole.1.saturating_add(polygon(t.body_len))));
    let of = |(length, outlines): (u64, u64)| {
        outlines
            .saturating_add(times(t.outline_vertices, INDEX_PER_VERTEX))
            .saturating_add(edge(length).saturating_mul(2))
            .saturating_add(polygon(t.body_len))
            .saturating_add(chain(t.vertices).saturating_mul(4))
            .saturating_add(times(t.owners.saturating_add(1), 256))
            .saturating_add(SLACK)
    };
    match (local, look) {
        (true, _) => of(near),
        (false, Some(look)) => of(whole).min(of(near).saturating_add(look.saturating_mul(2))),
        (false, None) => of(whole),
    }
}

/// One tail result, reserved: the speculative outline (the committed one with the body) and its
/// detailed edge along all of it; at least twice the newest one held.
/// `newest` is what the newest result held keeps alive of its own (not shared with the edge it
/// was derived from), as counted when it came. A local result (F2) is reserved by what it makes
/// around the stroke, its outline and edge along [`local_length`]. `table` is the table its count
/// is made into ([`Held`]): counting it takes three times that at its peak (what is met, sorted
/// in place into the table, and its worker's edge's), reserved too (review of M1c, P2-2; measured:
/// `engine/memory::a_land_tail_revision_peaks_within_the_room_reserved_for_it`).
/// A whole result beside a look (`look`, its counted holding) is reserved as [`worker`] says.
pub(crate) fn tail_result(t: &TailSize, newest: Option<u64>, table: u64, local: bool, look: Option<u64>) -> u64 {
    let length = t.outline_len.saturating_add(t.body_len);
    let whole = t.outline.saturating_mul(2).saturating_add(polygon(t.body_len)).saturating_add(edge(length)).saturating_add(SLACK);
    let l = local_length(t);
    // Locally never more than through the whole outline.
    let near = whole.min(polygon(l).saturating_mul(2).saturating_add(polygon(t.body_len)).saturating_add(edge(l)).saturating_add(SLACK));
    let estimate = match (local, look) {
        (true, _) => near,
        (false, Some(look)) => whole.min(near.saturating_add(look.saturating_mul(2))),
        (false, None) => whole,
    };
    estimate.max(newest.unwrap_or(0).saturating_mul(2)).saturating_add(table.saturating_mul(3))
}

/// The outline a local tail derivation reads and makes around the stroke, in quanta: its body's
/// boundary four times over (the stretches each side of the chunks it changes) and
/// [`LOCAL_REACH_MU`] more (the reach of a sample, the checks' cells and a long stored edge they
/// cover). Generous: an estimate, as every reservation is.
fn local_length(t: &TailSize) -> u64 {
    t.body_len.saturating_mul(4).saturating_add(LOCAL_REACH_MU.saturating_mul(Q))
}

/// See [`local_length`].
const LOCAL_REACH_MU: u64 = 4096;

/// The cell index a tail worker builds, reserved (the part of [`worker`] a worker handed the kept
/// index does not build).
pub(crate) fn index(t: &TailSize) -> u64 {
    times(t.outline_vertices, INDEX_PER_VERTEX)
}

/// A look of `object`, reserved: the larger of twice what its previous look holds and an estimate
/// from the object (an edge and a water line along its outline; ink along each ribbon's body,
/// at every deposit level).
pub(crate) fn look(object: &Object, previous: Option<u64>) -> u64 {
    let estimate = painted_of(object).map_or(0, |p| {
        let outline = edge(length(&p.outline)).saturating_mul(2);
        let ink = p.entries.iter().fold(0u64, |t, e| {
            let EntryContent::Ribbon(r) = &**e else { return t };
            t.saturating_add(polygon(body_length(r.knots().map(|k| (k.x, k.y)), 0.0)).saturating_mul(4))
        });
        outline.saturating_add(ink)
    });
    estimate.saturating_add(SLACK).max(previous.unwrap_or(0).saturating_mul(2))
}

/// What a water set keeps alive: the set itself (its own allocation, with its treatment's lists of
/// bands and lines) by address, its line, and each region of its treatment (areas, inks and the
/// spines left in the lines), each by address.
pub(crate) fn water_set(h: &mut Holding, set: &Arc<ConsequenceSet>) {
    h.arc(set, || ARC_HEADER.saturating_add(size::<ConsequenceSet>()).saturating_add(coast_lists(set)));
    h.region(&set.line);
    coast_regions(h, set);
}

/// The bytes of a water set's treatment's lists of bands and lines, held in the set's allocation.
fn coast_lists(set: &ConsequenceSet) -> u64 {
    set.coast
        .as_ref()
        .map_or(0, |c| times(c.treated.shallows.capacity(), size::<TreatedBand>()).saturating_add(times(c.treated.ripples.capacity(), size::<TreatedLine>())))
}

/// Each region of a water set's treatment (areas, inks and the spines left in the lines), by
/// address.
fn coast_regions(h: &mut Holding, set: &ConsequenceSet) {
    if let Some(c) = &set.coast {
        let t = &c.treated;
        for area in t.shallows.iter().map(|b| &b.area).chain(t.hatching.iter().chain(&t.ripples).flat_map(|l| [&l.spine, &l.ink])) {
            h.region(area);
        }
    }
}

/// What a water set's coast treatment alone holds ([`water_set`] less the set's line and the rest
/// of its own allocation): the part of a previous look that a treatment derived again replaces,
/// and whose room [`treatment`] reserves instead.
pub(crate) fn coast_held(set: &ConsequenceSet) -> u64 {
    let mut h = Holding::default();
    coast_regions(&mut h, set);
    h.freeze().upper().saturating_add(coast_lists(set))
}

/// The bytes a coast treatment's meter step is given (see [`treatment`]). Measured, the
/// allocator's peak over a whole treatment against the steps its meter kept charged at its end
/// (net of the estimates given back), on islands of 200, 2,000 and 8,000 vertices and combs of
/// 15k and 60k, with World Parchment's ripples and with HP-02's ripples, shallows and hatching:
/// 16 to 52 bytes a step.
pub(crate) const TREATMENT_STEP_BYTES: u64 = 64;

/// Steps a ripple is reserved per map unit of coast (stored outline, measured along both axes):
/// measured 4.5–4.7 (World Parchment's pen, smooth, rough and generated coasts; less on combs,
/// whose ripples close over the bays).
const RIPPLE_STEPS_PER_MU: u64 = 8;
/// Steps a shallow band is reserved per map unit of coast: measured 0.2–0.5.
const BAND_STEPS_PER_MU: u64 = 2;
/// Steps the hatching is reserved per map unit of coast, times `(depth / spacing + 1) / spacing`
/// (spacing and depth in map units: its stations, and the marks near each that its queries
/// test): measured 30 at a spacing of 1 and a depth of 4 (12 × 5 = 60 reserved).
const HATCH_STEPS_PER_MU: u64 = 12;
/// Steps each grow of the coast (a ripple, a band, the hatching's two edges) is reserved per
/// vertex of the stored outline: its input paid, and the vertices it gives, about three times the
/// land's vertices where the rough edge has more than the stored outline.
const GROW_STEPS_PER_VERTEX: u64 = 8;
/// Steps every treatment is reserved beside what follows its coast (1 MiB at
/// [`TREATMENT_STEP_BYTES`]): a small coast's unions cost more than their steps.
const TREATMENT_FLOOR_STEPS: u64 = 16 << 10;

/// A coast treatment `t` of land `object`, reserved (R5 CO1b B2): the bytes it is asked for, from
/// which its job's meter is given one step per [`TREATMENT_STEP_BYTES`] and every `geom`
/// operation of the treatment a byte cap of the room it was given (see below). Estimated from the
/// stored outline: its length, each ring grown round by the treatment's reach (a small island's
/// lines are longer than its coast), times the steps each line drawn keeps per map unit; the
/// vertices each grow reads and gives; and [`TREATMENT_FLOOR_STEPS`]; with [`SLACK`]. An
/// estimate, measured at about 1.7 to 4 times the steps a treatment keeps, not a bound: the meter
/// and the cap are, and refuse the treatment past them.
///
/// **What it bounds.** The steps the meter keeps charged (`region::treat_metered`: the smoothed
/// copy's points, each grow's input, the vertices each grow, union and region of loops gave, the
/// points each stage makes, the hatching's index entries and the edges its queries test): the
/// treatment stops at the first charge past them, before what it was for, or is left out at its
/// end if what an operation gave took it past them. And each boolean, and each grow's union, by
/// `geom`'s bound of its working memory (`BooleanBound::bytes`, output included), checked before
/// its engine runs against the room (`BooleanBudget::max_bytes`): refused past it.
///
/// **What it does not.** An operation's own estimate of the vertices it gives is not held against
/// the steps before it runs (`Meter::reserve`: for a grow it counts every pair of grown segments
/// whose bounds overlap: on an island of 200 vertices one grow's estimate was 80 times the steps
/// the whole treatment kept, so held against them a treatment would be reserved that many times
/// what it needs); what it gave is charged after it runs.
/// A grow's outline (before its union) is held to `geom`'s vertex and pair budget only: its own
/// byte bound is far looser than what it uses (`BooleanBudget::max_outline_bytes`: 400 to 11,000
/// times), so it is not capped. One operation's working memory comes on top of what the meter
/// has charged, so in principle a treatment can pass its room by up to one operation's cap;
/// measured, its peak stays within 52 bytes a step, four fifths of the room. The water line
/// beside it is bounded by no reservation yet (#508). Edges the hatching tests are charged as
/// steps though they allocate nothing, so a hatched coast is reserved more than it holds.
pub(crate) fn treatment(object: &Object, t: &CoastTreatment) -> u64 {
    let Some(p) = painted_of(object) else { return SLACK };
    let reach = mu(u64::try_from(t.reach()).unwrap_or(u64::MAX));
    let rings = p.outline.rings().count();
    // Each ring's lines lie round it at up to the reach: at most 2π · reach longer than it (7 > 2π).
    let along = mu(length(&p.outline)).saturating_add(times(rings, reach.saturating_mul(7)));
    let ripples = t.ripples().map_or(0, |r| u64::from(r.count()));
    let bands = t.shallows().map_or(0, |s| u64::from(s.bands()));
    let (hatch, hatch_grows) = t.hatching().map_or((0, 0), |h| {
        let q = Q as f64;
        let spacing = (h.spacing() / q).max(1.0 / q);
        let depth = ((h.far() - h.near()) / q).max(0.0);
        let per_mu = (HATCH_STEPS_PER_MU as f64 * (depth / spacing + 1.0) / spacing).ceil();
        (if per_mu.is_finite() && per_mu < u64::MAX as f64 { per_mu as u64 } else { u64::MAX }, 2)
    });
    let per_mu = ripples.saturating_mul(RIPPLE_STEPS_PER_MU).saturating_add(bands.saturating_mul(BAND_STEPS_PER_MU)).saturating_add(hatch);
    let grows = ripples.saturating_add(bands).saturating_add(hatch_grows);
    let steps = along
        .saturating_mul(per_mu)
        .saturating_add(times(p.outline.vertex_count(), GROW_STEPS_PER_VERTEX).saturating_mul(grows))
        .saturating_add(TREATMENT_FLOOR_STEPS);
    steps.saturating_mul(TREATMENT_STEP_BYTES).saturating_add(SLACK)
}

/// A land look derived locally beside its previous one (#485), reserved, and the most samples its
/// edge's derivation may read on that room: `(room, reads)`. `None` when it cannot be derived
/// locally on such a room: the previous look is not a land object's rough edge, the object is not
/// painted, its base differs, or a brush is in no pack (a changed body's size, an owner's style
/// are not known). The caller asks only for a look whose water line it does not derive in the same
/// call: the water line is derived through the whole outline whatever the edge's derivation, and
/// its working memory is bounded by no reservation yet (#508), so such a look takes the whole room
/// ([`look`]).
///
/// - **The edge, around the change**, by the samples it reads: `region::derive_local_in` reads
///   and makes only the stored chunks near the areas the outline changed in, holding at most
///   `reads` samples in its stretches, counted chunk by chunk as they are gathered, or makes
///   nothing (the job then comes back unmade and the object's next look is admitted whole:
///   `State::whole_next`). `reads` is `EdgeCache::local_reads`' estimate over the box of the
///   changed entries' bodies (those one stack has and the other lacks, by address: an added
///   stroke, a deleted, reshaped or restyled one), planned as the derivation plans its stretches:
///   every ring the change rewrote (a comb's one ring: a stroke of §5's window on the 60k comb has
///   the derivation read 28 % of its samples), the rings near the change it reads whole (small or
///   short, or given back stored or kept before), and its stretches of the others; with a quarter
///   more and [`READS_SLACK`]. [`SAMPLE_BYTES`] each.
/// - **The rings' bookkeeping**: the edge state's list of rings, copied whole, and the
///   derivation's own per-ring entries ([`RING_ENTRY`] a ring).
/// - **What the new look holds that the previous one does not**: the object's allocations, counted
///   exactly (`previous_held`: the previous look's count, F1), and the new look's count of what it
///   holds, three times the previous one's table at its peak (as [`tail_result`]'s).
///
/// The bound rests on the samples counted, which the derivation enforces, and on the measured
/// figures [`SAMPLE_BYTES`] and [`RING_ENTRY`], with their margins; what a look holds past its
/// room is still evicted to the cap after the call, as any look is
/// (`engine/memory::an_incremental_look_peaks_within_the_room_reserved_for_it` measures the peak).
/// Counting the rewritten rings' samples reads each of their chunks (linear in those rings).
pub(crate) fn look_local<'r>(
    object: &Arc<Object>,
    previous: (&Object, &Detailed),
    previous_held: &Held,
    recipe: impl Fn(&BrushRef) -> Option<&'r Recipe>,
    min_feature: Mu,
    lod: Lod,
) -> Option<(u64, u64)> {
    let (now, before) = (painted_of(object)?, painted_of(previous.0)?);
    let runs = |p: &Painted| p.base.as_ref().map(|b| b.runs.iter().map(|r| r.addr()).collect::<Vec<_>>());
    if runs(now) != runs(before) {
        return None;
    }
    let addrs = |p: &Painted| p.entries.iter().map(|e| e.addr()).collect::<std::collections::BTreeSet<_>>();
    let (kept_now, kept_before) = (addrs(now), addrs(before));
    let changed = now.entries.iter().filter(|e| !kept_before.contains(&e.addr())).chain(before.entries.iter().filter(|e| !kept_now.contains(&e.addr())));
    // The box holding every area the outline changed in: the changed entries' bodies.
    let mut near = None::<GridRect>;
    for e in changed {
        let bounds = match &**e {
            EntryContent::Polygon(g) => GridRect::bounding(g.body.rings().flat_map(|r| r.points().iter().copied())),
            EntryContent::Ribbon(r) => {
                let radius = Evaluator::new(recipe(&r.brush)?, r.draw_scale, &r.overrides, min_feature).ok()?.reference_diameter().0 * Q as f64 / 2.0;
                GridRect::bounding(r.knots().map(|k| GridPoint::new(k.x, k.y))).map(|b| grown(b, radius.ceil() as i64))
            }
        };
        near = match (near, bounds) {
            (Some(a), Some(b)) => Some(a.union(b)),
            (a, b) => a.or(b),
        };
    }
    // What it reads (`EdgeCache::local_reads`: the rings the change rewrote, those near it it
    // reads whole, and its stretches of the others near it).
    let near = near.or_else(|| now.outline.bounds());
    let styles = edge_styles(now, &recipe).ok()?.0;
    let estimate = near.map_or(0, |b| previous.1.cache.local_reads(&now.outline, &styles, lod, b));
    // A quarter more and [`READS_SLACK`]: what a cover round adds (a long stored edge a check reaches
    // along), so that an estimate that falls just short does not send the look back whole.
    let reads = estimate.saturating_add(estimate / 4).saturating_add(READS_SLACK);
    let rings = previous.1.rings().len().max(now.outline.rings().count());
    let mut h = Holding::default();
    h.object(object);
    let beyond = h.freeze().bytes_beyond(previous_held).saturating_add(previous_held.table_bytes().saturating_mul(3));
    let room = reads.saturating_mul(SAMPLE_BYTES).saturating_add(times(rings, RING_ENTRY)).saturating_add(beyond).saturating_add(SLACK);
    Some((room, reads))
}

/// Samples a local look may read past its estimate, beside a quarter more (see [`look_local`]).
const READS_SLACK: u64 = 256;

/// What an edge derivation allocates per sample of the rings it reads, at its peak: the sample (its
/// position and displacement, the stored vertex it starts at), its raw displacement, the points the
/// passes emit from it (3 to 6 a sample, `EdgeWork::emitted`) and the segments the checks read
/// beside them, in `Vec`s up to twice their length. Measured: 470–520 bytes a sample for a whole
/// derivation (the 60k comb, the 250k generated land), 455–550 per sample read for a local one
/// (#485); about twice that.
const SAMPLE_BYTES: u64 = 1024;

/// What a local edge derivation allocates per ring of the outline, whether it reads the ring or
/// not, reserved: the edge state's entry for it, copied with the list, and the derivation's own
/// per-ring entries (its place by stored ring, its new ring and runs, the worked and marked sets,
/// its stretches, its form and points made, the rings present and kept). Measured on archipelagos
/// of 256 to 4096 islands (`engine/memory::an_incremental_look_peaks_within_the_room_reserved_for_it`'s
/// many rings): about 500 bytes a ring beside the samples read (a fit of the peak over rings and
/// samples), and at 4096 rings the whole peak is 730 bytes a ring; about twice the fit.
const RING_ENTRY: u64 = 1024;

/// A sealed stroke's stored result, reserved: the stack it is added to, twice (the copy it builds
/// and the one kept for rebases), the ribbon's body along its knots at the brush's full size, and
/// for land an edge along the outline with the body.
pub(crate) fn stroke(before: Option<&Arc<Object>>, ribbon: &Ribbon, radius_quanta: f64) -> u64 {
    let painted = before.and_then(|o| painted_of(o));
    let stack = painted.map_or(0, |p| painted_own(p).saturating_add(outline_bytes(&p.outline)));
    let body = body_length(ribbon.knots().map(|k| (k.x, k.y)), radius_quanta);
    let outline = painted.map_or(0, |p| length(&p.outline));
    stack
        .saturating_add(ribbon_own(ribbon))
        .saturating_mul(2)
        .saturating_add(polygon(body))
        .saturating_add(edge(outline.saturating_add(body)))
        .saturating_add(SLACK)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use fantasymapcraft_base::{Limits, ObjectId, Seed};
    use fantasymapcraft_brush_model::recipe::RoughStyle;
    use fantasymapcraft_brush_model::{Mode, Outline, Owner};
    use fantasymapcraft_doc::memory::ARC_HEADER;
    use fantasymapcraft_geom::{BooleanBudget, GridPoint, MultiPolygon};
    use fantasymapcraft_region::{Detailed, EdgeBudget, EdgeStyle, Lod, RegionBudget, derive, stack_apply};

    use super::{BaseSize, Held, Holding, detailed_arc};

    #[test]
    fn a_record_union_fits_its_sources_even_with_one_entry() {
        let empty = Held::default();
        let a = Held { owned: 7, shared: vec![(1, 100, 1)], shared_bytes: 100 };
        let b = Held { owned: 9, shared: vec![(1, 100, 2), (2, 200, 1)], shared_bytes: 300 };
        for (left, right) in [(&empty, &a), (&a, &empty), (&a, &b), (&empty, &empty)] {
            let merged = Held::shared_union(left, right);
            assert!(merged.table_bytes() <= left.table_bytes() + right.table_bytes());
            let mut expected = left.shared_part();
            expected.add(&right.shared_part());
            assert_eq!(merged.shared, expected.shared);
            assert_eq!(merged.shared_bytes, expected.shared_bytes);
            assert_eq!(merged.owned, 0);
        }
    }

    const ISLAND_STYLE: EdgeStyle = EdgeStyle {
        steepest: fantasymapcraft_region::edge::SLOPE_MAX,
        moved: [0; 2],
        amp: 4096.0,
        scale: 28_672.0,
        octaves: 4,
        style: RoughStyle::Rocky,
        seed: Seed(7),
    };

    /// A rough island's detailed edge, derived afresh.
    fn island() -> Detailed {
        let limits = Limits::default();
        let owner = ObjectId::from_raw(1).unwrap();
        let ring: Vec<GridPoint> =
            (0..40).map(|k| GridPoint::new(k * 100_000, (k % 2) * 3_000)).chain([GridPoint::new(3_900_000, 900_000), GridPoint::new(0, 900_000)]).collect();
        let land = MultiPolygon::from_loops(&[ring], &limits, &BooleanBudget::default()).unwrap();
        let outline = stack_apply(&Outline::empty(), &land, Mode::Add, owner, &limits, &RegionBudget::default()).unwrap().outline;
        let styles: BTreeMap<Owner, EdgeStyle> = outline.owners().map(|o| (o, ISLAND_STYLE)).collect();
        derive(&outline, &styles, Lod::FULL, &limits, &EdgeBudget::default(), None).unwrap()
    }

    /// An open land tail over [`island`]'s outline whose worker was handed `edge` (its mirror held
    /// too), the worker out in its job (`Job::Open`) when `out`.
    fn tail_over(edge: &Detailed, out: bool) -> super::super::OpenLand {
        use super::super::{Board, OpenLand, TailStart};
        use fantasymapcraft_base::{Mu, TxId};
        use fantasymapcraft_brush::{BodyBudget, Evaluator};
        use fantasymapcraft_region::tail::{TailSetup, TailWorker};
        let recipe = crate::looks::development_pack().unwrap().brush("land-rough").unwrap().clone();
        let owner = ObjectId::from_raw(9).unwrap();
        let overrides = Default::default();
        let evaluator = Evaluator::new(&recipe, 1.0, &overrides, Mu(0.0)).unwrap();
        let mut styles: BTreeMap<Owner, EdgeStyle> = edge.outline().owners().map(|o| (o, ISLAND_STYLE)).collect();
        styles.insert(Owner::Entry(owner), EdgeStyle::of(&recipe, Seed(1), 1.0, &overrides).unwrap());
        let setup = TailSetup {
            committed: edge.outline().clone(),
            owner,
            mode: Mode::Add,
            recipe: &recipe,
            evaluator: &evaluator,
            styles: styles.into(),
            lod: Lod::FULL,
            limits: Limits::default(),
            body: BodyBudget::of(&recipe.budget),
            edge: EdgeBudget::default(),
        };
        let worker = TailWorker::new(setup).unwrap().with_edge(edge);
        assert!(worker.edge().is_some(), "the edge was not handed over");
        let start =
            TailStart { target: None, owner, mode: Mode::Add, recipe, seed: Seed(1), draw_scale: 1.0, min_feature: Mu(0.0), overrides: Default::default() };
        let edge_held = super::super::edge_held(worker.edge());
        OpenLand {
            tx: TxId::new(1).unwrap(),
            setup: start,
            brushes: super::super::BrushInputs::default(),
            base: None,
            base_held: Held::default(),
            base_size: BaseSize::default(),
            worker_bytes: worker.retained_bytes(),
            edge: worker.edge().cloned(),
            edge_held: Arc::new(edge_held),
            newest_own: None,
            newest_table: 0,
            whole_next: false,
            worker: (!out).then_some(worker),
            broken: false,
            paused: false,
            fresh: false,
            lent: false,
            lent_local: false,
            yield_on_return: false,
            stable: Arc::new(Vec::new()),
            tail: Vec::new(),
            fed: 0,
            computed: 0,
            board: Board::default(),
        }
    }

    /// P1b-M1c (review P2-1): a tail job admitted with a local revision's room derives locally or
    /// not at all. Its worker keeping no edge (released for memory after its admission), the job
    /// gives the restage (`Ok(None)`) and computes nothing: the revision stays due, and the
    /// scheduler admits it next as a whole one (`OpenLand::whole_next`).
    #[test]
    fn a_local_tail_job_whose_edge_is_gone_asks_to_be_admitted_whole() {
        use super::super::{Done, Job, OpenJob};
        let open = tail_over(&island(), false);
        let mut worker = open.worker.clone().unwrap();
        assert!(worker.release_edge().is_some());
        let job = |local: bool, worker| {
            Job::Open(Box::new(OpenJob {
                tx: open.tx,
                base: None,
                revision: 1,
                worker: std::sync::RwLock::new(Some(worker)),
                stable: Arc::new(Vec::new()),
                tail: Vec::new(),
                edge_held: Arc::default(),
                local,
                brushes: super::super::BrushInputs::default(),
                target: None,
                is_final: false,
                miss: false,
                fail: false,
            }))
        };
        let Done::Open(done) = job(true, worker.clone()).run(&fantasymapcraft_derive::CancelToken::new()) else { panic!("not a tail's result") };
        let (back, result, _) = *done;
        assert!(matches!(result, Ok(None)), "a local job with no edge derived: {:?}", result.map(|r| r.is_some()));
        assert_eq!(back.unwrap().newest(), None, "it counted the revision computed");
        // Admitted whole, the same job derives.
        let Done::Open(done) = job(false, worker).run(&fantasymapcraft_derive::CancelToken::new()) else { panic!("not a tail's result") };
        assert!(matches!(done.1, Ok(Some(_))), "the whole job did not derive");
    }

    /// P1b-O4c-c: the edge an open tail's worker keeps for its next derivation is charged by
    /// address with what it pins (the outline it was derived from), so it is counted when nothing
    /// else holds it (its results dropped, its look evicted) and once beside a look or result that
    /// shares it. Released for room only when that frees something; then the charge drops to what
    /// the others hold.
    #[test]
    fn the_tail_edge_counts_once_and_goes_when_that_frees_room() {
        let edge = island();
        let mut with = tail_over(&edge, false);
        let mut bare = with.clone();
        bare.set_edge(None, None);
        // What the edge alone holds: its state, cache and the outline it was derived from.
        let mut alone = Holding::default();
        super::detailed_shared(&mut alone, &edge);
        assert!(alone.upper() > 0);
        // Beside its count's own table (review of M1c, P2-2).
        assert_eq!(with.held().upper(), bare.held().upper() + alone.upper() + with.edge_held.table_bytes(), "the tail's edge is not charged with what it pins");
        // Beside a look of the same edge: counted once, and releasing it would free nothing.
        let look = Arc::new(edge.clone());
        let mut union = with.held();
        let mut look_held = Holding::default();
        detailed_arc(&mut look_held, &look);
        union.add(&look_held.freeze());
        let both = union.upper();
        assert_eq!(both, with.held().upper() + (ARC_HEADER + super::detailed(&edge)), "the edge is counted again beside the look");
        assert!(!with.release_edge(&mut union) && with.edge.is_some() && union.upper() == both, "released though it frees nothing");
        // Alone: released from the worker too, and the charge is the tail's without it.
        let mut union = with.held();
        assert!(with.release_edge(&mut union) && with.edge.is_none());
        assert!(with.worker.as_ref().is_some_and(|w| w.edge().is_none()), "the worker still holds the edge");
        assert_eq!(union.upper(), with.held().upper());
        assert!(union.upper() < bare.held().upper() + alone.upper());
    }

    /// Review of O4c-c, P2-1: the scheduling sequence of one call under memory pressure. The tail's
    /// worker is out in its job (picked first); a look's reservation evicts the look the edge was
    /// handed from (`State::evict_sparing`, the eviction every reservation runs); a second
    /// reservation then finds the edge held by the tail alone. Releasing it would free nothing
    /// while the job holds the worker, so it stays charged, and the tail keeps it.
    #[test]
    fn a_tail_edge_stays_charged_while_its_job_holds_it() {
        use super::super::{Drawing, ObjectLook, State};
        use fantasymapcraft_doc::{Bookkeeping, CoreKind, Map, MapKind, MapMeta, ObjectContent, PaintedKind, Payload};
        use fantasymapcraft_geom::GridRect;
        let edge = island();
        let mut bk = Bookkeeping::default();
        let extent = GridRect::new(GridPoint::new(-(1 << 20), -(1 << 20)), GridPoint::new(1 << 20, 1 << 20));
        let meta = MapMeta {
            id: fantasymapcraft_base::MapId::from_bytes([7; 16]),
            kind: MapKind::World,
            title: "Test".into(),
            extent,
            seed: Seed(42),
            grid: None,
            min_feature_mu: 0.5,
            limits: Limits::default(),
        };
        let map = Map::new(meta, &mut bk).unwrap();
        // The object as stored (its entry's id the map's own); the look holds the edge.
        let entry_id = bk.ids.allocate().unwrap();
        let entry = fantasymapcraft_brush_model::PolygonEntry {
            id: entry_id,
            brush: fantasymapcraft_brush_model::BrushRef { id: fantasymapcraft_brush_model::BrushId::new("land.fill").unwrap(), version: 1 },
            seed: Seed(9),
            mode: Mode::Add,
            body: edge.outline().to_region(),
            tips: None,
        };
        let painted = fantasymapcraft_brush_model::Painted {
            base: None,
            entries: vec![fantasymapcraft_brush_model::Entry::polygon(entry).unwrap()],
            outline: edge.outline().with_owners(&|_| Owner::Entry(entry_id)),
        };
        let content = ObjectContent::new("Area", Payload::Painted { kind: PaintedKind::Region, painted });
        let (map, id) = map.with_new_object(CoreKind::WorldLand, None, content, &mut bk).unwrap();
        let object = Arc::clone(map.object(id).unwrap());
        let mut state = State::default();
        state.insert(ObjectLook {
            object,
            drawing: Drawing::Region { detailed: Arc::new(edge.clone()), water: None, lod_bits: 0 },
            simplified: false,
            coast_left_out: None,
            water_left_out: None,
            brushes_refused: Vec::new(),
            brushes: super::super::BrushInputs::default(),
            styles: super::super::StyleInputs::default(),
        });
        state.open = Some(tail_over(&edge, true));
        let held = |s: &State| {
            let mut h = Held::default();
            for l in s.look_held.values() {
                h.add(l);
            }
            if let Some(o) = &s.open {
                h.add(&o.held());
            }
            h
        };
        let mut union = held(&state);
        let tail = state.open.as_ref().map(|o| o.held().upper()).unwrap_or(0);
        // The first reservation: the look gives way; the edge is now the tail's alone.
        state.evict_sparing(tail, &mut union, 1, &super::super::pins::Spare::default());
        assert!(state.looks.is_empty(), "the look was not evicted");
        assert_eq!(union.upper(), tail);
        // The second: nothing may be taken out that the job still holds.
        state.evict_sparing(tail, &mut union, 1, &super::super::pins::Spare::default());
        assert!(state.open.as_ref().is_some_and(|o| o.edge.is_some()), "the tail let go of an edge its worker still holds");
        assert_eq!(union.upper(), tail, "the edge's charge was taken out while the job holds it");
        assert_eq!(union.upper(), held(&state).upper());
    }

    /// P1b-M1a (review of #283, P2): a stack's entries and runs are allocations of their own, so a
    /// scheduler holder of an object charges them by address. With every map and history version
    /// gone and two looks' objects left (two versions sharing the first entry and the run), the
    /// walk charges each entry and run once, the shared ones once for both; dropping one holder
    /// keeps what the other still holds, and dropping both charges nothing.
    #[test]
    fn a_held_objects_entries_and_runs_are_charged_once_until_the_last_holder_goes() {
        use fantasymapcraft_base::MapId;
        use fantasymapcraft_brush_model::{Base, BaseRun, BaseRunContent, BrushId, BrushRef, Entry, Painted, PolygonEntry};
        use fantasymapcraft_doc::{Bookkeeping, CoreKind, Map, MapKind, MapMeta, ObjectContent, PaintedKind, Payload};
        use fantasymapcraft_geom::GridRect;
        let limits = Limits::default();
        let mut bk = Bookkeeping::default();
        let extent = GridRect::new(GridPoint::new(-(1 << 20), -(1 << 20)), GridPoint::new(1 << 20, 1 << 20));
        let meta = MapMeta {
            id: MapId::from_bytes([7; 16]),
            kind: MapKind::World,
            title: "Test".into(),
            extent,
            seed: Seed(42),
            grid: None,
            min_feature_mu: 0.5,
            limits,
        };
        let map = Map::new(meta, &mut bk).unwrap();
        let brush = BrushRef { id: BrushId::new("land.fill").unwrap(), version: 1 };
        let square = |x: i64| {
            let ring = [(x, 0), (x + 90_000, 0), (x + 90_000, 90_000), (x, 90_000)].map(|(x, y)| GridPoint::new(x, y)).to_vec();
            MultiPolygon::from_loops(&[ring], &limits, &BooleanBudget::default()).unwrap()
        };
        let fill = |id: ObjectId, x: i64| {
            Entry::polygon(PolygonEntry { id, brush: brush.clone(), seed: Seed(9), mode: Mode::Add, body: square(x), tips: None }).unwrap()
        };
        let (a, b, c, run) = (bk.ids.allocate().unwrap(), bk.ids.allocate().unwrap(), bk.ids.allocate().unwrap(), bk.ids.allocate().unwrap());
        let (first, second, third) = (fill(a, 0), fill(b, 200_000), fill(c, 400_000));
        let run =
            BaseRun::new(BaseRunContent { id: run, brush: brush.clone(), seed: Seed(2), overrides: Default::default(), channels: Vec::new(), settled: None })
                .unwrap();
        let base = Base { outline: Outline::empty(), runs: vec![run.clone()] };
        let stack = |entries: Vec<Entry>| {
            let mut outline = Outline::empty();
            for e in &entries {
                if let fantasymapcraft_brush_model::EntryContent::Polygon(p) = &**e {
                    outline = stack_apply(&outline, &p.body, p.mode, p.id, &limits, &RegionBudget::default()).unwrap().outline;
                }
            }
            Painted { base: Some(base.clone()), entries, outline }
        };
        let content = |p: Painted| ObjectContent::new("Area", Payload::Painted { kind: PaintedKind::Region, painted: p });
        let (v1, id) = map.with_new_object(CoreKind::WorldLand, None, content(stack(vec![first.clone(), second.clone()])), &mut bk).unwrap();
        let v2 = v1.with_object(id, content(stack(vec![first.clone(), third.clone()])), &mut bk).unwrap();
        let (o1, o2) = (Arc::clone(v1.object(id).unwrap()), Arc::clone(v2.object(id).unwrap()));
        drop((v1, v2, map));
        let held = |o: &Arc<fantasymapcraft_doc::Object>| {
            let mut h = Holding::default();
            h.object(o);
            h.freeze()
        };
        let (h1, h2) = (held(&o1), held(&o2));
        let mut all = Held::default();
        all.add(&h1);
        all.add(&h2);
        let charged = |h: &Held| crate::memory::measure(None, std::iter::empty(), std::iter::empty(), &[], &h.addresses(), u64::MAX).accounts.derived;
        let has = |h: &Held, e: usize| h.get(e).is_some();
        for e in [&first, &second, &third] {
            assert!(has(&all, e.addr()), "an entry a held object keeps is charged");
        }
        assert!(has(&all, run.addr()), "a held object's base run is charged");
        assert_eq!(all.get(first.addr()).map(|(_, n)| n), Some(2), "the shared entry has both holders");
        let entries = first.bytes() + second.bytes() + third.bytes() + run.bytes();
        assert!(charged(&all) >= entries + o1.heap_bytes() + o2.heap_bytes(), "each entry and run charged once");
        assert!(charged(&all) < charged(&h1) + charged(&h2), "the shared entry, run and outline nodes are charged once for both");
        all.remove(&h1);
        assert!(
            has(&all, first.addr()) && has(&all, run.addr()) && has(&all, third.addr()) && !has(&all, second.addr()),
            "the other holder keeps what it holds"
        );
        all.remove(&h2);
        assert_eq!(charged(&all), 0, "with no holder nothing is charged");
    }

    /// P1b-O4c-a: a detailed edge's chunks are shared allocations. Two edges holding the same
    /// chunks (a copy) count them once, and they stay counted until the last holder goes; two
    /// edges with equal points in chunks of their own count both.
    #[test]
    fn a_shared_detailed_chunk_counts_once() {
        let a = Arc::new(island());
        let chunks: usize = a.rings().map(|r| r.chunks().count()).sum();
        assert!(chunks > 1, "the edge is one chunk ({chunks})");
        let held = |ds: &[&Arc<Detailed>]| {
            let mut h = Holding::default();
            for d in ds {
                detailed_arc(&mut h, d);
            }
            h.freeze()
        };
        // A copy shares the chunks; a second derivation has equal points in chunks of its own.
        let (copy, fresh) = (Arc::new(Detailed::clone(&a)), Arc::new(island()));
        assert!(a.rings().eq(fresh.rings()) && !Arc::ptr_eq(&a, &copy));
        let shares = |x: &Detailed, y: &Detailed| x.rings().flat_map(|r| r.chunks()).zip(y.rings().flat_map(|r| r.chunks())).all(|(p, q)| Arc::ptr_eq(p, q));
        assert!(shares(&a, &copy) && !shares(&a, &fresh));
        let (one, shared, apart) = (held(&[&a]).upper(), held(&[&a, &copy]).upper(), held(&[&a, &fresh]).upper());
        let own = held(&[&copy]).shared().filter(|(addr, _, _)| *addr == Arc::as_ptr(&copy).cast::<()>().addr()).map(|(_, b, _)| b).sum::<u64>();
        // The copy adds only its own lists; equal chunks of its own add their bytes again.
        assert_eq!(shared, one + own);
        assert_eq!(apart, 2 * one);
        // Taking one holder away keeps the chunks the other holds.
        let mut h = held(&[&a, &copy]);
        h.remove(&held(&[&copy]));
        assert_eq!(h.upper(), one);
    }

    /// A comb coast of about `vertices` vertices (teeth 4,096 map units long, a vertex every 8,
    /// one every 256 map units, as §5's workload), in quanta.
    fn comb(vertices: i64) -> Vec<GridPoint> {
        const MU: i64 = 1024;
        let jitter = |t: i64, i: i64, salt: i64| (t.wrapping_mul(7919) ^ i.wrapping_mul(104_729) ^ salt).rem_euclid(16 * MU);
        let teeth = (vertices / 1026).max(1);
        let mut points = Vec::new();
        for t in 0..teeth {
            points.extend((0..=512).map(|i| GridPoint::new(i * 8 * MU, t * 256 * MU + jitter(t, i, 1))));
            points.extend((0..=512).rev().map(|i| GridPoint::new(i * 8 * MU, (t * 256 + 128) * MU + jitter(t, i, 2))));
        }
        points.extend([GridPoint::new(-128 * MU, teeth * 256 * MU), GridPoint::new(-128 * MU, -64 * MU)]);
        points
    }

    /// D146 PR 2 (F12, #302): a deep edit is reserved by what its replay touches, not by the
    /// coast. On combs of 15k and 60k vertices settled into the base, under the same sixteen fills
    /// across a tooth's edge, a delete ten deep is reserved, past what follows the coast (the
    /// larger of the start's cell index, a step through the whole ring with the index dropped, and
    /// the final sharing: four times as much on the longer coast), at most 1.25 times as much plus
    /// 64 KiB: its windows, bodies and booleans in the cells are the same. Before, every step was
    /// reserved the whole outline, the boolean through the whole ring and a whole outline per
    /// checkpoint, all summed, four times as much on the longer coast.
    #[test]
    fn a_deep_edits_reservation_is_flat_past_its_coast_terms() {
        use fantasymapcraft_brush_model::{Base, BaseRun, BaseRunContent, BrushId, BrushRef, Entry, Painted, PolygonEntry};
        use fantasymapcraft_doc::{Bookkeeping, CoreKind, Map, MapKind, MapMeta, ObjectContent, PaintedKind, Payload};
        use fantasymapcraft_geom::GridRect;
        use fantasymapcraft_region::Checkpoints;
        const MU: i64 = 1024;
        let limits = Limits::default();
        let reserved = |vertices: i64| {
            let mut bk = Bookkeeping::default();
            let half = 500_000 * MU;
            let extent = GridRect::new(GridPoint::new(-half, -half), GridPoint::new(half, half));
            let meta = MapMeta {
                id: fantasymapcraft_base::MapId::from_bytes([7; 16]),
                kind: MapKind::World,
                title: "Test".into(),
                extent,
                seed: Seed(42),
                grid: None,
                min_feature_mu: 0.5,
                limits,
            };
            let map = Map::new(meta, &mut bk).unwrap();
            let brush = BrushRef { id: BrushId::new("land.fill").unwrap(), version: 1 };
            let run = bk.ids.allocate().unwrap();
            let land = MultiPolygon::from_loops(&[comb(vertices)], &limits, &BooleanBudget::default()).unwrap();
            let base =
                stack_apply(&Outline::empty(), &land, Mode::Add, run, &limits, &RegionBudget::default()).unwrap().outline.with_owners(&|_| Owner::BaseRun(run));
            let run = BaseRun::new(BaseRunContent {
                id: run,
                brush: brush.clone(),
                seed: Seed(2),
                overrides: Default::default(),
                channels: Vec::new(),
                settled: None,
            })
            .unwrap();
            // Sixteen fills across the first tooth's lower edge, in the same window at every size.
            let mut outline = base.clone();
            let mut entries = Vec::new();
            for k in 0..16 {
                let x = (200 + 40 * k) * MU;
                let ring = [(x, -30 * MU), (x + 20 * MU, -30 * MU), (x + 20 * MU, 30 * MU), (x, 30 * MU)].map(|(x, y)| GridPoint::new(x, y)).to_vec();
                let body = MultiPolygon::from_loops(&[ring], &limits, &BooleanBudget::default()).unwrap();
                let id = bk.ids.allocate().unwrap();
                outline = stack_apply(&outline, &body, Mode::Add, id, &limits, &RegionBudget::default()).unwrap().outline;
                entries.push(Entry::polygon(PolygonEntry { id, brush: brush.clone(), seed: Seed(9), mode: Mode::Add, body, tips: None }).unwrap());
            }
            let painted = Painted { base: Some(Base { outline: base.clone(), runs: vec![run] }), entries, outline };
            let content = ObjectContent::new("Area", Payload::Painted { kind: PaintedKind::Region, painted });
            let (map, id) = map.with_new_object(CoreKind::WorldLand, None, content, &mut bk).unwrap();
            let object = Arc::clone(map.object(id).unwrap());
            let none = |_: &fantasymapcraft_brush_model::BrushRef| None;
            super::deep(&object, 6, &crate::stroke::EntryEdit::Delete, &Checkpoints::new(&base), &none, fantasymapcraft_base::Mu(0.5), &limits)
        };
        let (small, large) = (reserved(15_000), reserved(60_000));
        assert!(large.coast > 3 * small.coast, "what follows the coast does not: {small:?} {large:?}");
        let (a, b) = (small.bytes - small.coast, large.bytes - large.coast);
        assert!(b <= a + a / 4 + (64 << 10), "past what follows the coast, the reservation grew from {a} at 15k to {b} at 60k");
    }

    /// D146 PR 3 (F9, #299): a deep edit makes the bodies of the entries from its replay's start up
    /// and its replacement's, and is reserved those alone. Over a checkpoint above 8 fills inside
    /// the land, or above 64, a delete three deep under the same six fills is reserved the same but
    /// for the stack's own bytes; before, every body of the stack was reserved.
    #[test]
    fn a_deep_edit_is_reserved_only_the_bodies_it_makes() {
        use fantasymapcraft_brush_model::{BrushId, BrushRef, Entry, Painted, PolygonEntry};
        use fantasymapcraft_doc::{Bookkeeping, CoreKind, Map, MapKind, MapMeta, ObjectContent, PaintedKind, Payload};
        use fantasymapcraft_geom::GridRect;
        use fantasymapcraft_region::Checkpoints;
        const MU: i64 = 1024;
        let limits = Limits::default();
        let square = |x: i64, y: i64, side: i64| {
            let ring = [(x, y), (x + side, y), (x + side, y + side), (x, y + side)].map(|(x, y)| GridPoint::new(x, y)).to_vec();
            MultiPolygon::from_loops(&[ring], &limits, &BooleanBudget::default()).unwrap()
        };
        let reserved = |beneath: i64| {
            let mut bk = Bookkeeping::default();
            let half = 500_000 * MU;
            let extent = GridRect::new(GridPoint::new(-half, -half), GridPoint::new(half, half));
            let meta = MapMeta {
                id: fantasymapcraft_base::MapId::from_bytes([7; 16]),
                kind: MapKind::World,
                title: "Test".into(),
                extent,
                seed: Seed(42),
                grid: None,
                min_feature_mu: 0.5,
                limits,
            };
            let map = Map::new(meta, &mut bk).unwrap();
            let brush = BrushRef { id: BrushId::new("land.fill").unwrap(), version: 1 };
            let mut fill = |body: MultiPolygon| {
                Entry::polygon(PolygonEntry { id: bk.ids.allocate().unwrap(), brush: brush.clone(), seed: Seed(9), mode: Mode::Add, body, tips: None }).unwrap()
            };
            let land = MultiPolygon::from_loops(&[comb(15_000)], &limits, &BooleanBudget::default()).unwrap();
            let mut entries = vec![fill(land.clone())];
            // Fills inside the first tooth, which change no coast, then six across its edge.
            entries.extend((0..beneath).map(|i| fill(square((1000 + 20 * i) * MU, 50 * MU, 10 * MU))));
            let tops: Vec<MultiPolygon> = (0..6).map(|k| square((200 + 40 * k) * MU, -30 * MU, 20 * MU)).collect();
            entries.extend(tops.iter().map(|body| fill(body.clone())));
            let start = stack_apply(&Outline::empty(), &land, Mode::Add, entries[0].id(), &limits, &RegionBudget::default()).unwrap().outline;
            let mut set = Checkpoints::new(&Outline::empty());
            for _ in 0..=beneath {
                set.appended_keyed(&[0; 32], &start);
            }
            set.set_stack(&Outline::empty(), &entries);
            let mut outline = start;
            for (e, body) in entries.iter().skip(1 + beneath as usize).zip(&tops) {
                outline = stack_apply(&outline, body, Mode::Add, e.id(), &limits, &RegionBudget::default()).unwrap().outline;
            }
            let k = entries.len() - 4;
            let painted = Painted { base: None, entries, outline };
            let own = super::painted_own(&painted).saturating_add(super::replay_vectors(painted.entries.len()));
            let content = ObjectContent::new("Area", Payload::Painted { kind: PaintedKind::Region, painted });
            let (map, id) = map.with_new_object(CoreKind::WorldLand, None, content, &mut bk).unwrap();
            let none = |_: &BrushRef| None;
            let r = super::deep(map.object(id).unwrap(), k, &crate::stroke::EntryEdit::Delete, &set, &none, fantasymapcraft_base::Mu(0.5), &limits);
            (r.bytes, own)
        };
        let ((few, few_own), (many, many_own)) = (reserved(8), reserved(64));
        assert!(many_own > few_own, "the stack's own bytes grow with it");
        assert_eq!(many - many_own, few - few_own, "past the stack's own bytes, 56 more bodies beneath the start were reserved");
    }

    /// P1b-O5b: a land object's prefix checkpoints are charged by address with the looks: the
    /// nodes their outlines share with the object a look holds (its committed outline) once, and
    /// what only an earlier checkpoint holds besides; and when room is short they go before the
    /// look.
    #[test]
    fn checkpoints_count_once_by_address_and_go_before_the_look() {
        use super::super::{Drawing, ObjectLook, State};
        use fantasymapcraft_doc::{Bookkeeping, CoreKind, Map, MapKind, MapMeta, ObjectContent, PaintedKind, Payload};
        use fantasymapcraft_geom::GridRect;
        use fantasymapcraft_region::{Checkpoints, StackOp};
        let limits = Limits::default();
        let edge = island();
        let mut bk = Bookkeeping::default();
        let extent = GridRect::new(GridPoint::new(-(1 << 20), -(1 << 20)), GridPoint::new(1 << 20, 1 << 20));
        let meta = MapMeta {
            id: fantasymapcraft_base::MapId::from_bytes([7; 16]),
            kind: MapKind::World,
            title: "Test".into(),
            extent,
            seed: Seed(42),
            grid: None,
            min_feature_mu: 0.5,
            limits,
        };
        let map = Map::new(meta, &mut bk).unwrap();
        // Two entries: the island, then a notch cut out of its far end; the stored outline after
        // each is a checkpoint, the second the committed one, sharing most of the first's nodes.
        let (a, b) = (bk.ids.allocate().unwrap(), bk.ids.allocate().unwrap());
        let land = edge.outline().to_region();
        let ring: Vec<GridPoint> =
            [(3_500_000, 400_000), (3_800_000, 400_000), (3_800_000, 600_000), (3_500_000, 600_000)].map(|(x, y)| GridPoint::new(x, y)).to_vec();
        let notch = MultiPolygon::from_loops(&[ring], &limits, &BooleanBudget::default()).unwrap();
        let first = stack_apply(&Outline::empty(), &land, Mode::Add, a, &limits, &RegionBudget::default()).unwrap().outline;
        let second = stack_apply(&first, &notch, Mode::Remove, b, &limits, &RegionBudget::default()).unwrap().outline;
        let mut ladder = Checkpoints::new(&Outline::empty());
        ladder.appended(&StackOp::Body { body: &land, mode: Mode::Add, owner: a, budget: RegionBudget::default() }, &first);
        ladder.appended(&StackOp::Body { body: &notch, mode: Mode::Remove, owner: b, budget: RegionBudget::default() }, &second);
        assert_eq!(ladder.kept().len(), 2);
        let fill = |id, mode, body| {
            fantasymapcraft_brush_model::Entry::polygon(fantasymapcraft_brush_model::PolygonEntry {
                id,
                brush: fantasymapcraft_brush_model::BrushRef { id: fantasymapcraft_brush_model::BrushId::new("land.fill").unwrap(), version: 1 },
                seed: Seed(9),
                mode,
                body,
                tips: None,
            })
            .unwrap()
        };
        let painted = fantasymapcraft_brush_model::Painted {
            base: None,
            entries: vec![fill(a, Mode::Add, land.clone()), fill(b, Mode::Remove, notch.clone())],
            outline: second.clone(),
        };
        let content = ObjectContent::new("Area", Payload::Painted { kind: PaintedKind::Region, painted });
        let (map, id) = map.with_new_object(CoreKind::WorldLand, None, content, &mut bk).unwrap();
        let object = Arc::clone(map.object(id).unwrap());
        let mut state = State::default();
        state.insert(ObjectLook {
            object,
            drawing: Drawing::Smooth { region: Arc::new(second.to_region()) },
            simplified: false,
            coast_left_out: None,
            water_left_out: None,
            brushes_refused: Vec::new(),
            brushes: super::super::BrushInputs::default(),
            styles: super::super::StyleInputs::default(),
        });
        state.ladders.insert(id, ladder.clone());
        state.ladders_charge = state.ladders_held();
        let look = state.look_held.values().fold(Held::default(), |mut h, l| {
            h.add(l);
            h
        });
        // What only the first checkpoint holds: its nodes the committed outline does not share.
        let mut committed = Holding::default();
        committed.outline(&second);
        let mut only_first = Holding::default();
        only_first.outline(&first);
        let committed = committed.freeze();
        let first_upper = only_first.upper();
        let own: u64 = only_first.freeze().shared().filter(|(addr, _, _)| committed.get(*addr).is_none()).map(|(_, b, _)| b).sum();
        assert!(own > 0 && own < first_upper, "the checkpoints share nothing, or everything: {own} of {first_upper}");
        let mut union = look.clone();
        union.add(&state.ladders_charge);
        assert_eq!(union.upper(), look.upper() + own + state.ladders_charge.table_bytes(), "the checkpoints are not charged once by address beside the look");
        // Room for the look alone: the checkpoints go, the look stays.
        state.evict_sparing(look.upper(), &mut union, 0, &super::super::pins::Spare::default());
        assert!(state.ladders.is_empty() && state.looks.len() == 1, "the checkpoints did not give way before the look");
        assert_eq!(union.upper(), look.upper());
    }
}
