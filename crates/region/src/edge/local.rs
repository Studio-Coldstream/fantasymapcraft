//! The local derivation (P1b-O4c-b2): a derivation that reuses the one before it reads and makes
//! only the chunks near the change, and gives what a fresh derivation gives, bit for bit.
//!
//! **What may differ.** Between two outlines that differ inside the dirty area `D`, a sample's
//! displacement differs only within [`disp_reach`] of `D`, a cell factor only inside the factor
//! cells `F`, and the blended and last fields only inside [`edge_influence`] `I` (the module docs,
//! "Incremental"). So a stored chunk the two outlines share whose extent (its points and the vertex
//! after its last) lies outside `I` emits, under every field the passes use, what it emitted before.
//! The chunks that may emit otherwise (the stored outline's own chunks, the chunk before each run of
//! them, and every chunk meeting `I`) are *worked*: their samples are made again (displacements
//! reused as before where the change cannot reach). The rest are read from the derived chunks
//! before.
//!
//! **Stretches.** Each ring is read as runs of its chunks ([`RingData`]): the worked chunks, a
//! reach along the ring on each side (whatever a sample's normal, junctions and clearance read
//! along its ring), every chunk with an edge within a displacement of the *covered area* (`I` grown
//! by a cell, the first points of the rings whose nesting may be asked, the rings that may change
//! whole), and a chunk more at each end, so that every segment that meets the covered area is
//! whole in some stretch. Chunks are found down the stored trees by their boxes, then edge by edge,
//! so a long edge does not draw in a chunk it is not near. A ring with few chunks, a short one, or one with nothing before it to anchor to, is
//! read whole. A check whose segments reach out of the covered area names them, and the derivation
//! covers them too and runs again ([`EdgeWork::covered`]; P1b-M1c: a long smooth stored edge near
//! the change, such as a fill's straight side, is checked along its whole length). A read along a
//! ring that leaves its stretch, or a check that still reaches out after [`COVER_ROUNDS`], makes the
//! derivation go whole ([`EdgeWork::whole`] says why).
//!
//! **The passes** (halving levels, the blend, the last emission) run over the stretches, the
//! factors made again inside `F` and `widen(F, 2)` and kept elsewhere ([`CellMap::replace`]).
//!
//! **Cleaning near a change.** A ring's detailed points are `geom`'s cleaning of its whole
//! emission. Cleaning is local but for chains of coincidences, so it is run on a stretch between
//! two *anchors*: on each side, two consecutive emitted points of chunks that were not worked,
//! both kept by the cleaning before (they are among the derived chunk's points) and by the local
//! cleaning. A point's fate in a pass depends only on its two neighbours, and an anchor's never
//! change, so the whole cleaning gives the cleaning before outside the anchors and the local one
//! between them. For a ring the change rewrote (a new stored ring), the chunks between one
//! stretch's anchors and the next's must be a run of one ring before, in the same order (compared
//! by the runs of shared nodes, [`Comparison::runs`]: rings the change joined or cut pass), with
//! the ring's start at the same place of them or between anchors both times.
//!
//! **The last check** compares the segments that may differ (with a sample inside `I`, or of a ring
//! given back otherwise than before) with every other segment that meets them: the derivation
//! before gave its detail back, so two segments that are both as before did not clash. The nesting
//! check asks the rings whose first point's cells meet `I`, whose first chunk was worked, or near a
//! ring that changed whole; whether a point is inside a ring is counted along a ray through the
//! ring's trees, the stored ring's edges far from the point and the emitted ones near it (a ring
//! displaced by less than `δ` is crossed by a ray from a point farther than `δ` as its stored ring
//! is).
//!
//! **The edge state** keeps every ring entry, derived node and chunk below which nothing was made
//! ([`mirror_local`]). The list of rings is copied (one entry per ring, [`EdgeWork::rings`]).
//!
//! **Also** (moved from the card's Status): the cell factors are held in a persistent quadtree
//! (`src/edge/cellmap.rs`); kept rings are shared (`EdgeWork::kept`); rays are capped
//! (`RAY_READS`); `DetailedRing::points` finds a ring's start in one descent;
//! `EdgeStats::uncanonical_rings` became `Detailed::uncanonical_rings`; the copy of the ring list
//! and long near-change edges still count as "flat" work.

use std::borrow::Cow;

use fantasymapcraft_brush_model::outline::{Item, OutlineChunk, RingNode, Tree, TreeChildren};

use super::check::{Changed, Cover, Emitted, RingChange, Stop, WHOLE_RING, emit_one, failing_in, given, samples_in, stored_points, toggle, turn};
use super::derive::{addr, disp_reach};
use super::rings::{Before, area_term, mirror_local};
use super::*;

mod clean;
mod nest;
mod tree;

use clean::{check_gaps, clean_stretch};
use nest::{Nest, nesting};
use tree::{Span, chunk_at, chunks_meeting, point, spans_of};

/// A ring of at most this many chunks is read whole.
const FULL_CHUNKS: usize = 4;
/// At least this many chunks are read on each side of a run of worked chunks.
const SIDE_CHUNKS: usize = 2;

type ChunkTree = Tree<OutlineChunk>;

/// What the derivation before made of a run of a ring's chunks.
#[derive(Clone)]
enum Was {
    /// A stored node both outlines hold: its derived node, its old ring and the place there of its
    /// first chunk.
    Node(Arc<EdgeNode>, usize, usize),
    /// A stored chunk both hold: its derived chunk, its old ring and its place there.
    Chunk(Arc<DetailedChunk>, usize, usize),
    /// Held by both, but not found among the derived nodes before.
    Lost,
    /// Only the new outline holds it.
    Own,
}

/// A run of a changed ring's chunks: its first chunk's place, how many, the address of its stored
/// node or chunk, and what was made of it.
#[derive(Clone)]
struct Run {
    start: usize,
    len: usize,
    addr: usize,
    was: Was,
}

/// A ring of the new outline, as the plan reads it.
struct NewRing<'a> {
    node: &'a Arc<RingNode>,
    polygon: usize,
    ring: usize,
    /// The entry before of the same stored ring (the same allocation), if any.
    same: Option<usize>,
    /// Its runs, for a ring only the new outline holds.
    runs: Option<Vec<Run>>,
}

impl NewRing<'_> {
    fn tree(&self) -> &Arc<ChunkTree> {
        self.node.chunk_tree()
    }

    fn count(&self) -> usize {
        self.tree().len()
    }

    fn first(&self) -> GridPoint {
        self.tree().sum().first
    }
}

/// What a local derivation keeps of the derivation before: its derived nodes and chunks by the
/// stored node or chunk they mirror (for the rings only it holds), and the pieces of the chunks
/// only it holds, by piece.
struct Olds {
    nodes: BTreeMap<usize, (Arc<EdgeNode>, usize, usize)>,
    chunks: BTreeMap<usize, (Arc<DetailedChunk>, usize, usize)>,
    pieces: BTreeMap<PieceKey, (Arc<DetailedChunk>, std::ops::Range<usize>)>,
}

impl Olds {
    fn walk(&mut self, node: &Arc<EdgeNode>, ring: usize, at: usize, compared: &Comparison<'_>, prep: &Prepped, count: &mut u64) {
        *count += 1;
        if compared.is_shared(node.stored()) {
            self.nodes.insert(addr(node.stored()), (Arc::clone(node), ring, at));
            return;
        }
        match node.children() {
            EdgeChildren::Nodes(v) => {
                let mut place = at;
                for n in v {
                    self.walk(n, ring, place, compared, prep, count);
                    place += n.stored().len();
                }
            }
            EdgeChildren::Chunks(v) => {
                for (k, c) in v.iter().enumerate() {
                    *count += 1;
                    if compared.is_shared(c.stored()) {
                        self.chunks.insert(addr(c.stored()), (Arc::clone(c), ring, at + k));
                    } else {
                        let mut pieces = Vec::new();
                        chunk_pieces(c.stored(), c.next(), &prep.slots, &mut pieces);
                        let steps = |p: &Piece| usize::try_from(p.steps(prep.step_of(p))).unwrap_or(usize::MAX);
                        if pieces.iter().map(steps).fold(0usize, usize::saturating_add) != c.disp().len() {
                            continue;
                        }
                        let mut from = 0usize;
                        for p in &pieces {
                            let range = from..from.saturating_add(steps(p));
                            from = range.end;
                            self.pieces.insert((p.a, p.b, p.owner, p.style), (Arc::clone(c), range));
                        }
                    }
                }
            }
        }
    }
}

/// The owners' fields, made ready.
pub(super) struct Prepped {
    pub(super) slots: Slots,
    pub(super) prep: Vec<Prep>,
    pub(super) owners: Vec<Owner>,
}

impl Prepped {
    fn step_of(&self, piece: &Piece) -> f64 {
        self.prep.get(piece.style).map_or(0.0, |s| s.step)
    }

    /// `style`'s field, made ready and added for `owner`: its slot.
    fn push(&mut self, owner: Owner, style: &EdgeStyle, lod: Lod) -> Result<usize, BrushError> {
        style.check()?;
        let (amp, fractal) = (style.limited_amp(), style.fractal(lod));
        let kept = (0..style.octaves).filter(|&k| fractal.octave_share(usize::from(k)) > 0.0).count();
        let finest = (0..style.octaves)
            .filter(|&k| fractal.octave_share(usize::from(k)) > 0.0)
            .map(|k| style.scale / f64::from(1u32 << k))
            .fold(f64::INFINITY, f64::min);
        let step = if amp > 0.0 && finest.is_finite() { (finest / 2.0).min(STEP_MAX_AMPS * amp).max(1.0) } else { 0.0 };
        self.owners.push(owner);
        self.prep.push(Prep { amp: if step > 0.0 { amp } else { 0.0 }, fractal, step, kept: u8::try_from(kept).unwrap_or(u8::MAX) });
        Ok(self.prep.len() - 1)
    }
}

/// The fields of `owners`, in their order, from `styles`; refused for an owner without a style.
/// An owner whose edge changes along it (shore tips, R5 CO2a) has a field per distinct style of
/// its runs, in the order its runs first use them, so runs in a row with one style are one
/// stretch of one field and a change of style cross-fades as a change of owner does.
pub(super) fn prep_of(owners: impl Iterator<Item = Owner>, styles: &dyn OwnerStyles, lod: Lod) -> Result<Prepped, BrushError> {
    let mut out = Prepped { slots: Slots::default(), prep: Vec::new(), owners: Vec::new() };
    for owner in owners {
        if out.slots.contains(&owner) {
            continue;
        }
        let (style, runs) = styles.style_runs(&owner).ok_or(BrushModelError::UnknownOwner { id: owner.id() })?;
        if runs.is_empty() {
            let slot = out.push(owner, style, lod)?;
            out.slots.insert_one(owner, slot);
            continue;
        }
        let mut made: Vec<(&EdgeStyle, usize)> = Vec::new();
        let mut table = Vec::with_capacity(runs.len());
        for (first, style) in runs {
            let slot = match made.iter().find(|(s, _)| *s == style) {
                Some(&(_, slot)) => slot,
                None => {
                    let slot = out.push(owner, style, lod)?;
                    made.push((style, slot));
                    slot
                }
            };
            table.push((*first, slot));
        }
        out.slots.insert_runs(owner, table);
    }
    Ok(out)
}

/// How many spans each owner of `outline` has (a whole derivation's count, every span read).
pub(super) fn owner_counts(outline: &Outline) -> BTreeMap<Owner, u64> {
    let mut out: BTreeMap<Owner, u64> = BTreeMap::new();
    for o in outline.owners() {
        *out.entry(o).or_default() += 1;
    }
    out
}

/// The derivation before, at the place `j` of ring `nr`: its derived chunk.
fn was_chunk(nr: &NewRing<'_>, old: &EdgeState, j: usize, nodes: &mut u64) -> Option<Arc<DetailedChunk>> {
    if let Some(e) = nr.same {
        return old.rings.get(e).and_then(|e| e.edge.as_ref()).and_then(|r| r.chunks_from(j).next().cloned());
    }
    let runs = nr.runs.as_ref()?;
    let k = runs.partition_point(|r| r.start <= j).checked_sub(1)?;
    let run = runs.get(k)?;
    *nodes += 1;
    match &run.was {
        Was::Node(n, _, _) => n.chunks_from(j - run.start).next().cloned(),
        Was::Chunk(c, _, _) => Some(Arc::clone(c)),
        Was::Lost | Was::Own => None,
    }
}

/// Whether a local derivation whose largest amplitude is `top` reads `ring` whole wherever it works
/// on it: it is small (at most [`FULL_CHUNKS`] chunks) or short (no wider than the reach of its
/// checks along it).
fn small_or_short(ring: &RingNode, top: f64) -> bool {
    let b = ring.chunk_tree().sum().bounds.rect();
    let reach = i128::from(b.max().x) - i128::from(b.min().x);
    let reach = reach.max(i128::from(b.max().y) - i128::from(b.min().y));
    let long = 2.0 * reach as f64 > 2.0 * LAMBDA_AMPS * top * (1.0 + 1e-6) + 2.0;
    ring.chunk_tree().len() <= FULL_CHUNKS || !long
}

/// [`EdgeCache::local_reads`], as `local` plans its stretches, from the rings' and chunks' bounds:
/// the rings it works on are those the change rewrote and those meeting the change's influence,
/// and it reads whole those of them that are small, short or not given back detailed before (a
/// rewritten ring is counted whole whatever its form); their bounds, grown as `local` grows them,
/// widen what it covers. Of every other ring the cover meets, it reads the chunks within a
/// stretch's reach of the cover, with [`SIDE_CHUNKS`] and one more each side of each of them.
/// Samples are counted as `local` counts them, by its pieces' steps (a ring this cache holds and
/// that is read whole, by its derived chunks' samples). One box holds the cover. Without cells for
/// the amplitude or a style for an owner, every ring counts whole.
pub(super) fn local_reads(cache: &EdgeCache, outline: &Outline, styles: &dyn OwnerStyles, lod: Lod, changed: GridRect) -> u64 {
    let top = f64::from_bits(cache.amp_bits);
    let entries: BTreeMap<usize, &RingEntry> = cache.state.rings.iter().map(|e| (addr(&e.stored), e)).collect();
    let Ok(prepped) = prep_of(styles.styled_owners(), styles, lod) else { return u64::MAX };
    let step_by: Vec<f64> = prepped.prep.iter().map(|p| p.step).collect();
    // The samples of chunks `from..from + len` of `node` (cyclic), by their pieces' steps.
    let steps_of = |node: &Arc<RingNode>, from: usize, len: usize| -> u64 {
        let (tree, n) = (node.chunk_tree(), node.chunk_tree().len());
        let mut pieces = Vec::new();
        let first = tree.sum().first;
        let mut items = tree.items_from(from % n.max(1)).chain(tree.items()).peekable();
        let mut total = 0u64;
        for i in 0..len.min(n) {
            let Some(c) = items.next() else { break };
            let next = if (from + i + 1).is_multiple_of(n.max(1)) { first } else { items.peek().and_then(|d| d.points().first().copied()).unwrap_or(first) };
            pieces.clear();
            chunk_pieces(c, next, &prepped.slots, &mut pieces);
            total = pieces.iter().fold(total, |t, p| t.saturating_add(p.steps(step_by.get(p.style).copied().unwrap_or(0.0))));
        }
        total
    };
    let whole = |node: &Arc<RingNode>| match entries.get(&addr(node)).and_then(|e| e.edge.as_ref()) {
        Some(r) => r.sum().samples as u64,
        None => steps_of(node, 0, node.chunk_tree().len()),
    };
    let (Ok(size), Ok(influence)) = (cell_size(top), edge_influence(changed, top)) else {
        return outline.ring_tree().items().fold(0u64, |t, node| t.saturating_add(whole(node)));
    };
    let side = size.side();
    let delta = canon::to_grid((2.0 * top).ceil()).unwrap_or(i64::MAX).saturating_add(2);
    let rho = RHO_C_AMPS * top;
    let along = (ADJACENT_RHO * rho).max(LAMBDA_AMPS * top / 2.0).max(JUNCTION_AMPS * top / 2.0) + 2.0 * STEP_MAX_AMPS * top + 2.0;
    let along = canon::to_grid(along.ceil()).unwrap_or(i64::MAX);
    let bounds = |node: &Arc<RingNode>| node.chunk_tree().sum().bounds.rect();
    let near = grow(influence, 2);
    let worked_whole = |node: &Arc<RingNode>| match entries.get(&addr(node)) {
        None => true,
        Some(e) => bounds(node).intersects(&near) && (small_or_short(node, top) || !matches!(e.form, Form::Detailed { .. })),
    };
    let mut cover = grow(influence, side);
    for node in outline.ring_tree().items().filter(|n| worked_whole(n)) {
        cover = cover.union(grow(bounds(node), 3 * side + 4 * delta));
    }
    // The first points asked about, and a chunk's reach past the cover; then a stretch's.
    let cover = grow(cover, 4 * delta + side);
    let reach = grow(cover, along);
    let (mut nodes, mut found) = (0u64, Vec::new());
    let mut total = 0u64;
    for node in outline.ring_tree().items() {
        let read = if worked_whole(node) {
            whole(node)
        } else if !bounds(node).intersects(&reach) {
            0
        } else {
            found.clear();
            chunks_meeting(node.chunk_tree(), node.chunk_tree().sum().first, reach, delta + 2, &mut nodes, &mut found);
            let n = node.chunk_tree().len();
            let wide = SIDE_CHUNKS + 1;
            let marked: BTreeSet<usize> = found.iter().flat_map(|&j| (0..=2 * wide).map(move |d| (j + n + d - wide.min(n)) % n.max(1))).collect();
            if marked.len() >= n { whole(node) } else { spans_of(&marked, n).iter().fold(0u64, |t, s| t.saturating_add(steps_of(node, s.lo, s.len))) }
        };
        total = total.saturating_add(read);
    }
    total
}

/// What a derivation is asked for: the stored outline, its owners' styles, the level of detail,
/// limits, budget and calm ([`super::derive_calmed`]'s arguments).
pub(super) struct Asked<'a> {
    pub(super) outline: &'a Outline,
    pub(super) styles: &'a dyn OwnerStyles,
    pub(super) lod: Lod,
    pub(super) limits: &'a Limits,
    pub(super) budget: &'a EdgeBudget,
    pub(super) calm: Option<&'a Calm>,
    /// The most samples a local derivation's stretches may hold, counted as they are gathered:
    /// past it the derivation is not local (`u64::MAX`: no such bound).
    pub(super) reads: u64,
}

/// The derivation asked for from `cache` and the area `dirty` (see the [module](self) docs);
/// `Err(None)` when the cache does not apply (the field differs: a fresh derivation), and
/// `Err(Some(why))` when it cannot be local.
///
/// A check whose segments reach out of the covered area (a long stored edge near the change, read
/// along its whole length) is not a reason to go whole: the derivation covers those segments too
/// and runs again, at most [`COVER_ROUNDS`] times. The work of every round is counted.
pub(super) fn derive(asked: &Asked<'_>, cache: &EdgeCache, dirty: &Areas) -> Result<Detailed, Option<&'static str>> {
    let mut work = EdgeWork::default();
    let mut extra: Vec<GridRect> = Vec::new();
    for round in 0..COVER_ROUNDS {
        let mut stats = EdgeStats::default();
        work.covered = round as u64;
        match local(asked, cache, dirty, &extra, &mut work, &mut stats) {
            Ok(Some(d)) => return Ok(d),
            Ok(None) => return Err(None),
            Err(Stop::Whole(why)) => return Err(Some(why)),
            Err(Stop::Refused(_)) => return Err(Some("refused by a budget")),
            Err(Stop::Reaches(more)) => extra.extend(more),
        }
    }
    Err(Some("a check reaches out of the stretches it has"))
}

/// How many times a local derivation covers the segments a check reached and runs again.
const COVER_ROUNDS: usize = 3;

fn local(
    asked: &Asked<'_>,
    cache: &EdgeCache,
    dirty: &Areas,
    extra: &[GridRect],
    work: &mut EdgeWork,
    stats: &mut EdgeStats,
) -> Result<Option<Detailed>, Stop> {
    let Asked { outline, styles, lod, limits, budget, calm, reads } = *asked;
    let old = &*cache.state;
    if cache.fallback {
        return Err(Stop::Whole("the derivation before gave the stored outline back whole"));
    }
    if cache.limits != *limits {
        return Err(Stop::Whole("other limits than the derivation before's"));
    }
    if old.rings.is_empty() {
        return Err(Stop::Whole("no edge state before"));
    }
    // The owners, from what the change replaced.
    let mut cw = CompareWork::default();
    let compared = outline.compare(&old.outline, &mut cw);
    stats.compared_nodes = cw.nodes;
    let Some(compared) = compared else { return Err(Stop::Whole("the outlines cannot be compared")) };
    let mut owners: BTreeMap<Owner, u64> = (*cache.owners).clone();
    for c in compared.older_chunks() {
        for s in c.spans() {
            if let Some(n) = owners.get_mut(&s.interval.owner) {
                *n = n.saturating_sub(1);
            }
        }
    }
    for c in compared.newer_chunks() {
        for s in c.spans() {
            *owners.entry(s.interval.owner).or_default() += 1;
        }
    }
    owners.retain(|_, n| *n > 0);
    let prepped = prep_of(owners.keys().copied(), styles, lod).map_err(|_| Stop::Whole("an owner without a style"))?;
    let top = crate::styles::styles_of(styles, owners.keys().copied()).map(EdgeStyle::limited_amp).filter(|a| a.is_finite()).fold(0.0, f64::max);
    let size = cell_size(top).map_err(|_| Stop::Whole("no cells for the amplitude"))?;
    if top <= 0.0 || prepped.prep.iter().all(|p| p.step <= 0.0) {
        return Err(Stop::Whole("nothing is displaced"));
    }
    if !(cache.cell_log2 == size.log2() && cache.amp_bits == top.to_bits() && cache.pitch_bits == lod.pitch().to_bits()) {
        return Ok(None);
    }
    stats.octaves = prepped.prep.iter().map(|p| p.kept).max().unwrap_or(0);
    let side = size.side();
    let influence = dirty.influence(top)?;
    let range = dirty.factor_cells(top, size);
    let near = dirty.grown(canon::to_grid(disp_reach(top).ceil()).unwrap_or(i64::MAX));
    // `δ`: how far an emitted point lies from its sample's stored position, and more.
    let delta = canon::to_grid((2.0 * top).ceil()).unwrap_or(i64::MAX).saturating_add(2);
    let rho = RHO_C_AMPS * top;
    let along = (ADJACENT_RHO * rho).max(LAMBDA_AMPS * top / 2.0).max(JUNCTION_AMPS * top / 2.0) + 2.0 * STEP_MAX_AMPS * top + 2.0;

    // What the derivation before holds of the rings only it holds.
    let by_node: BTreeMap<usize, usize> = old.rings.iter().enumerate().map(|(k, e)| (addr(&e.stored), k)).collect();
    let mut olds = Olds { nodes: BTreeMap::new(), chunks: BTreeMap::new(), pieces: BTreeMap::new() };
    for r in compared.older_rings() {
        if let Some(&k) = by_node.get(&addr(r))
            && let Some(root) = old.rings.get(k).and_then(|e| e.edge.as_ref())
        {
            olds.walk(root, k, 0, &compared, &prepped, &mut work.made);
        }
    }
    // The rings of the new outline.
    let changed: BTreeSet<usize> = compared.newer_rings().iter().map(|r| addr(r)).collect();
    let mut rings: Vec<NewRing<'_>> = Vec::new();
    let (mut polygon, mut ring) = (0usize, 0usize);
    for (k, node) in outline.ring_tree().items().enumerate() {
        if node.is_outer() {
            (polygon, ring) = (if k == 0 { 0 } else { polygon + 1 }, 0);
        } else {
            ring += 1;
        }
        let same = if changed.contains(&addr(node)) { None } else { by_node.get(&addr(node)).copied() };
        let runs = if same.is_some() {
            None
        } else {
            let mut out = Vec::new();
            let mut place = 0usize;
            for run in compared.runs(node, &mut cw) {
                let (len, a) = (run.chunks(), run.addr());
                let was = match run {
                    RingRun::Shared(SharedRun::Node(_)) => olds.nodes.get(&a).map_or(Was::Lost, |(n, r, at)| Was::Node(Arc::clone(n), *r, *at)),
                    RingRun::Shared(SharedRun::Chunk(_)) => olds.chunks.get(&a).map_or(Was::Lost, |(c, r, at)| Was::Chunk(Arc::clone(c), *r, *at)),
                    RingRun::Own(_) => Was::Own,
                };
                out.push(Run { start: place, len, addr: a, was });
                place += len;
            }
            Some(out)
        };
        rings.push(NewRing { node, polygon, ring, same, runs });
    }
    stats.compared_nodes = cw.nodes;
    work.rings = rings.len() as u64;

    // The worked chunks.
    let mut worked: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); rings.len()];
    let mut found = Vec::new();
    for (k, nr) in rings.iter().enumerate() {
        let n = nr.count();
        if let Some(runs) = &nr.runs {
            for run in runs {
                if matches!(run.was, Was::Own | Was::Lost) {
                    worked[k].extend(run.start..run.start + run.len);
                    // The chunk before, whose last edge runs to the run's first vertex.
                    worked[k].insert((run.start + n - 1) % n.max(1));
                }
            }
        }
        found.clear();
        for &area in influence.rects() {
            chunks_meeting(nr.tree(), nr.first(), area, 2, &mut work.nodes, &mut found);
        }
        worked[k].extend(found.iter().copied());
    }
    // A ring is read whole when it is small, short, new or had no detail before to anchor to.
    let old_form = |nr: &NewRing<'_>| -> Option<Form> {
        let e = match (nr.same, &nr.runs) {
            (Some(e), _) => Some(e),
            (None, Some(runs)) => runs.iter().find_map(|r| match r.was {
                Was::Node(_, e, _) | Was::Chunk(_, e, _) => Some(e),
                _ => None,
            }),
            _ => None,
        };
        e.and_then(|e| old.rings.get(e)).map(|e| e.form)
    };
    let whole_ring = |k: usize, nr: &NewRing<'_>| -> bool {
        small_or_short(nr.node, top) || (!worked[k].is_empty() && !matches!(old_form(nr), Some(Form::Detailed { .. })))
    };
    // The covered area: the influence grown by a cell, the first points of the rings whose nesting
    // may be asked, and the rings that may change whole.
    let block = |p: GridPoint| {
        let c = size.cell_of(p);
        GridRect::new(
            GridPoint::new((c.x - 1).saturating_mul(side), (c.y - 1).saturating_mul(side)),
            GridPoint::new((c.x + 2).saturating_mul(side), (c.y + 2).saturating_mul(side)),
        )
    };
    let mut cover: Vec<GridRect> = influence.grown(side).rects().to_vec();
    // The segments an earlier round's checks reached beyond it.
    cover.extend(extra.iter().copied());
    let mut maybe_whole: Vec<GridRect> = Vec::new();
    for (k, nr) in rings.iter().enumerate() {
        if !worked[k].is_empty() && whole_ring(k, nr) {
            let b = grow(nr.tree().sum().bounds.rect(), 3 * side + 4 * delta);
            maybe_whole.push(b);
            cover.push(b);
        }
    }
    for (k, nr) in rings.iter().enumerate() {
        let was = nr.first();
        let asked = influence.intersects(&block(was)) || worked[k].contains(&0) || maybe_whole.iter().any(|w| w.intersects(&block(was)));
        if asked {
            // Its first point moves less than `δ`; the emitted rings it is asked against are needed
            // within `3δ` of where it lands.
            cover.push(grow(point(was), 4 * delta));
        }
    }
    // The stretches.
    let mut marked: Vec<BTreeSet<usize>> = worked.clone();
    for (k, nr) in rings.iter().enumerate() {
        found.clear();
        for &area in &cover {
            chunks_meeting(nr.tree(), nr.first(), area, delta + 2, &mut work.nodes, &mut found);
        }
        marked[k].extend(found.iter().copied());
    }
    let mut stretches: Vec<RingData<'static>> = Vec::new();
    // The samples the stretches hold, counted chunk by chunk as they are gathered (`reads`): a ring
    // read whole that is large counts in full before more than a chunk of it is held.
    let step_by: Vec<f64> = prepped.prep.iter().map(|p| p.step).collect();
    let steps = |p: &Piece| usize::try_from(p.steps(step_by.get(p.style).copied().unwrap_or(0.0))).unwrap_or(usize::MAX);
    let mut read = 0u64;
    // For each ring, its stretches' places among `stretches`.
    let mut of_ring: Vec<Vec<usize>> = vec![Vec::new(); rings.len()];
    for (k, nr) in rings.iter().enumerate() {
        if marked[k].is_empty() {
            continue;
        }
        let n = nr.count();
        let tree = nr.tree();
        let spans: Vec<Span> = if whole_ring(k, nr) && !worked[k].is_empty() {
            vec![Span { lo: 0, len: n }]
        } else {
            // A reach along the ring on each side of each run of worked chunks, then a chunk more.
            let mut take = marked[k].clone();
            let length = |j: usize, nodes: &mut u64| -> f64 {
                let Some((c, _)) = chunk_at(tree, j, nodes) else { return 0.0 };
                let next = if j + 1 < n { chunk_at(tree, j + 1, nodes).and_then(|d| d.0.points().first().copied()).unwrap_or(nr.first()) } else { nr.first() };
                let mut pieces = Vec::new();
                chunk_pieces(&c, next, &prepped.slots, &mut pieces);
                pieces.iter().map(|p| p.len).sum()
            };
            for run in spans_of(&worked[k], n) {
                for dir in [false, true] {
                    let (mut got, mut count, mut j) = (0.0, 0usize, if dir { (run.lo + run.len) % n } else { (run.lo + n - 1) % n });
                    while (got < along || count < SIDE_CHUNKS) && count < n {
                        take.insert(j);
                        got += length(j, &mut work.nodes);
                        count += 1;
                        j = if dir { (j + 1) % n } else { (j + n - 1) % n };
                    }
                }
            }
            let mut spans = spans_of(&take, n);
            for s in &mut spans {
                if s.len < n {
                    s.lo = (s.lo + n - 1) % n;
                    s.len = (s.len + 2).min(n);
                }
            }
            // Runs that now meet are one.
            let mut all = BTreeSet::new();
            for s in &spans {
                all.extend((0..s.len).map(|i| (s.lo + i) % n));
            }
            let spans = spans_of(&all, n);
            if spans.iter().any(|s| s.len >= n) || (!worked[k].is_empty() && whole_ring(k, nr)) { vec![Span { lo: 0, len: n }] } else { spans }
        };
        for span in spans {
            let whole = span.len >= n;
            let (lo, len) = if whole { (0, n) } else { (span.lo, span.len) };
            let Some((_, base)) = chunk_at(tree, lo, &mut work.nodes) else { return Err(Stop::Whole("a chunk is missing")) };
            let mut chunks: Vec<ChunkData> = Vec::with_capacity(len);
            let mut pieces = Vec::new();
            let mut items = tree.items_from(lo).chain(tree.items()).peekable();
            for i in 0..len {
                let j = (lo + i) % n;
                let Some(c) = items.next() else { return Err(Stop::Whole("a chunk is missing")) };
                let next = if j + 1 == n { nr.first() } else { items.peek().and_then(|d| d.points().first().copied()).unwrap_or(nr.first()) };
                let from = pieces.len();
                chunk_pieces(c, next, &prepped.slots, &mut pieces);
                read = pieces.get(from..).unwrap_or(&[]).iter().fold(read, |t, p| t.saturating_add(steps(p) as u64));
                if read > reads {
                    return Err(Stop::Whole("its stretches hold more samples than it may read"));
                }
                let was = was_chunk(nr, old, j, &mut work.nodes);
                chunks.push(ChunkData {
                    stored: Arc::clone(c),
                    next,
                    pieces: from..pieces.len(),
                    samples: 0..0,
                    index: j,
                    old: was,
                    work: worked[k].contains(&j),
                });
            }
            work.chunks += chunks.len() as u64;
            let stored = if whole { Some(Cow::Owned(nr.node.view().to_ring().ok_or(Stop::Whole("a stored ring is not canonical"))?)) } else { None };
            let perimeter = if whole { pieces.iter().map(|p| p.len).sum() } else { f64::INFINITY };
            of_ring[k].push(stretches.len());
            stretches.push(RingData {
                stored,
                id: u32::try_from(k).unwrap_or(u32::MAX),
                polygon: nr.polygon,
                ring: nr.ring,
                pieces,
                base,
                total: tree.sum().spans,
                perimeter,
                samples: Vec::new(),
                node: Some(Arc::clone(nr.node)),
                chunks,
                seam: None,
            });
        }
    }

    // Every sample of the outline, counted before any is made.
    let mut total = 0u64;
    let mut own_steps: BTreeMap<(usize, usize), u64> = BTreeMap::new();
    for st in &stretches {
        for c in &st.chunks {
            own_steps.insert((st.id as usize, c.index), st.pieces.get(c.pieces.clone()).unwrap_or(&[]).iter().map(|p| steps(p) as u64).sum());
        }
    }
    for (k, nr) in rings.iter().enumerate() {
        let n = match (nr.same, &nr.runs) {
            (Some(e), _) => old.rings.get(e).and_then(|e| e.edge.as_ref()).map_or(0, |r| r.sum().samples as u64),
            (None, Some(runs)) => runs
                .iter()
                .map(|r| match &r.was {
                    Was::Node(n, _, _) => n.sum().samples as u64,
                    Was::Chunk(c, _, _) => c.sum().samples as u64,
                    Was::Own | Was::Lost => (r.start..r.start + r.len).map(|j| own_steps.get(&(k, j)).copied().unwrap_or(0)).sum(),
                })
                .sum(),
            _ => 0,
        };
        total = total.saturating_add(n);
    }
    if total > budget.max_samples {
        return Err(Stop::Refused(BrushError::TooManyEdgeSamples { cap: budget.max_samples }));
    }

    // The index of the pieces near the worked samples, for their clearance: around where those
    // samples lie, piece by piece (a piece of one step has its one sample at its start), in areas
    // that join only pieces near each other, not the worked chunks' bounds (P1b-M1c: a chunk
    // holding a fill's long straight side, its ends a coast apart, made the index read the whole
    // comb, its chunks growing with the coast).
    let reach = canon::to_grid(rho.ceil()).unwrap_or(i64::MAX).saturating_add(side).saturating_add(2);
    let mut read: Vec<GridRect> = Vec::new();
    for st in &stretches {
        for c in st.chunks.iter().filter(|c| c.work) {
            for p in st.pieces.get(c.pieces.clone()).unwrap_or(&[]) {
                let e = grow(if steps(p) <= 1 { point(p.a) } else { GridRect::new(p.a, p.b) }, reach);
                match read.last_mut() {
                    Some(r) if r.intersects(&e) => *r = r.union(e),
                    _ => read.push(e),
                }
            }
        }
    }
    let mut geometry = Geometry { rings: stretches, prep: prepped.prep, size, index: BTreeMap::new(), fade: JUNCTION_AMPS * top / 2.0, owners: prepped.owners };
    if !read.is_empty() {
        let mut entries: Vec<IndexEntry> = Vec::new();
        for (k, nr) in rings.iter().enumerate() {
            found.clear();
            for &area in &read {
                chunks_meeting(nr.tree(), nr.first(), area, 1, &mut work.nodes, &mut found);
            }
            found.sort_unstable();
            found.dedup();
            let n = nr.count();
            for &j in &found {
                let Some((c, spans)) = chunk_at(nr.tree(), j, &mut work.nodes) else { continue };
                let next = if j + 1 < n {
                    chunk_at(nr.tree(), j + 1, &mut work.nodes).and_then(|d| d.0.points().first().copied()).unwrap_or(nr.first())
                } else {
                    nr.first()
                };
                let mut pieces = Vec::new();
                chunk_pieces(&c, next, &prepped.slots, &mut pieces);
                work.chunks += 1;
                let ring = u32::try_from(k).unwrap_or(u32::MAX);
                entries.extend(pieces.iter().enumerate().map(|(i, p)| IndexEntry {
                    ring,
                    piece: u32::try_from(spans + i).unwrap_or(u32::MAX),
                    a: p.a,
                    b: p.b,
                }));
            }
        }
        geometry.index = index_entries(entries.into_iter(), size, budget.max_index_entries)?;
    }

    // The samples: worked ones made (their displacement reused where the change cannot reach), the
    // others read from the derived chunks before.
    let pass = Work::new(budget.max_pairs);
    let mut raws: Vec<Vec<Vec<[u64; 2]>>> = Vec::with_capacity(geometry.rings.len());
    for si in 0..geometry.rings.len() {
        let mut samples = Vec::new();
        let mut chunk_raws = Vec::new();
        let (mut ranges, mut seam) = (Vec::new(), None);
        let count = geometry.rings.get(si).map_or(0, |r| r.chunks.len());
        for ci in 0..count {
            let Some(st) = geometry.rings.get(si) else { break };
            let Some(c) = st.chunks.get(ci) else { break };
            if c.index == 0 && ci > 0 {
                seam = Some(samples.len());
            }
            let pieces = st.pieces.get(c.pieces.clone()).unwrap_or(&[]);
            let total: usize = pieces.iter().map(steps).sum();
            let from = samples.len();
            let mut raw_all: Vec<[u64; 2]> = Vec::with_capacity(total);
            if !c.work {
                let Some(old) = c.old.as_ref().filter(|o| o.disp().len() == total) else { return Err(Stop::Whole("a chunk with no displacements to reuse")) };
                raw_all.extend_from_slice(old.disp());
            } else {
                let mut at = 0usize;
                for (k, piece) in pieces.iter().enumerate() {
                    let n = steps(piece);
                    let kept = if near.intersects(&GridRect::new(piece.a, piece.b)) {
                        None
                    } else if let Some(old) = c.old.as_ref() {
                        let same_piece = old.next() == c.next || at.saturating_add(n) < total;
                        (same_piece && old.disp().len() == total).then(|| old.disp().get(at..at + n)).flatten()
                    } else {
                        olds.pieces.get(&(piece.a, piece.b, piece.owner, piece.style)).and_then(|(o, r)| o.disp().get(r.clone()))
                    };
                    match kept.filter(|v| v.len() == n) {
                        Some(v) => raw_all.extend_from_slice(v),
                        None => {
                            for i in 0..n {
                                let off = piece.len * (i as f64 / n as f64);
                                let d = geometry.displace(si, c.pieces.start + k, off, piece.at(off), &pass).disp;
                                pass.check()?;
                                if pass.missed.get() {
                                    return Err(Stop::Whole("a sample reads past its stretch"));
                                }
                                work.displaced += 1;
                                raw_all.push(d.map(f64::to_bits));
                            }
                        }
                    }
                    at += n;
                }
            }
            let mut at = 0usize;
            for piece in pieces {
                let n = steps(piece);
                for i in 0..n {
                    let pos = piece.at(piece.len * (i as f64 / n as f64));
                    let mut disp = raw_all.get(at + i).copied().unwrap_or([0; 2]).map(f64::from_bits);
                    if let Some(calm) = calm {
                        let f = calm.factor(pos);
                        disp = if f > 0.0 { [disp[0] * f, disp[1] * f] } else { [0.0; 2] };
                    }
                    samples.push(Sample { pos, vertex: (i == 0).then_some(piece.a), disp });
                }
                at += n;
            }
            ranges.push(from..samples.len());
            chunk_raws.push(raw_all);
        }
        work.samples += samples.len() as u64;
        if let Some(st) = geometry.rings.get_mut(si) {
            st.samples = samples;
            st.seam = if st.stored.is_some() { None } else { seam };
            for (c, r) in st.chunks.iter_mut().zip(ranges) {
                c.samples = r;
            }
        }
        raws.push(chunk_raws);
    }

    // The passes.
    let whole: Vec<bool> = geometry.rings.iter().map(RingData::whole).collect();
    let cov = Cover { whole: &whole, areas: &cover };
    let emit_all = |factor: &dyn Fn(&Sample) -> f64, emitted: &mut u64| -> Emitted {
        let out: Emitted = geometry.rings.iter().map(|r| emit_one(r, factor)).collect();
        *emitted += out.iter().map(|v| v.len() as u64).sum::<u64>();
        out
    };
    let mut new_h: BTreeMap<CellId, u8> = BTreeMap::new();
    let mut failed: Option<BTreeSet<CellId>> = None;
    for level in 0..=MAX_HALVINGS {
        let f = 1.0 / f64::from(1u32 << level);
        let wanted = |c: CellId| range.contains(c) && failed.as_ref().is_none_or(|s| s.contains(&c));
        let bad = failing_in(&emit_all(&|_| f, &mut work.emitted), size, budget, &wanted, None, Some(&cov), &mut work.segments)?;
        for c in failed.iter().flatten().filter(|c| !bad.contains(c)) {
            new_h.insert(*c, level);
        }
        let done = bad.is_empty();
        failed = Some(bad);
        if done {
            break;
        }
    }
    new_h.extend(failed.into_iter().flatten().map(|c| (c, MAX_HALVINGS + 1)));
    let halvings = range.replace(&cache.halvings, &new_h, &mut work.made);
    let none = CellSet::default();
    let blend = Field::new(size, &halvings, &none);
    let wide = range.widened(2);
    let bad = failing_in(&emit_all(&|s| blend.at(s.pos), &mut work.emitted), size, budget, &|c| wide.contains(c), None, Some(&cov), &mut work.segments)?;
    let new_z: BTreeMap<CellId, u8> = bad.into_iter().map(|c| (c, 0)).collect();
    let zeroed = CellSet(wide.replace(&cache.zeroed.0, &new_z, &mut work.made));
    let field = Field::new(size, &halvings, &zeroed);
    let last = emit_all(&|s| field.at(s.pos), &mut work.emitted);
    stats.zeroed_cells = halvings.count(MAX_HALVINGS + 1);
    stats.reduced_cells = halvings.len() - stats.zeroed_cells;
    stats.verify_zeroed_cells = zeroed.0.len();

    // What each ring gives back.
    let winding = |nr: &NewRing<'_>| {
        let s = nr.tree().sum();
        if s.area + area_term(s.last, s.first) > 0 { fantasymapcraft_geom::Winding::CounterClockwise } else { fantasymapcraft_geom::Winding::Clockwise }
    };
    // Per ring: its form now, the points made for its chunks (by place), and its change.
    let mut forms: Vec<Option<Form>> = vec![None; rings.len()];
    let mut made_points: Vec<BTreeMap<usize, Vec<GridPoint>>> = vec![BTreeMap::new(); rings.len()];
    let mut changes: Vec<RingChange> = Vec::with_capacity(geometry.rings.len());
    let mut whole_changed: Vec<usize> = Vec::new();
    for (k, nr) in rings.iter().enumerate() {
        let sts = &of_ring[k];
        if worked[k].is_empty() {
            continue;
        }
        let Some(&first) = sts.first() else { return Err(Stop::Whole("a worked ring has no stretch")) };
        let before = old_form(nr);
        if sts.len() == 1 && geometry.rings.get(first).is_some_and(RingData::whole) {
            let (Some(st), Some(pts)) = (geometry.rings.get(first), last.get(first)) else { continue };
            let g = given(pts, winding(nr), limits);
            let form = match &g {
                None => Form::Kept,
                Some(Given::Stored) => Form::Stored,
                Some(Given::Kept) => Form::Kept,
                Some(Given::Detailed(cleaned)) => {
                    work.cleaned += pts.len() as u64;
                    let mut by: BTreeMap<usize, Vec<GridPoint>> = BTreeMap::new();
                    let mut j = 0usize;
                    for &(p, sample) in cleaned {
                        while st.chunks.get(j).is_some_and(|c| (sample as usize) >= c.samples.end) {
                            j += 1;
                        }
                        by.entry(j).or_default().push(p);
                    }
                    for (j, c) in st.chunks.iter().enumerate() {
                        made_points[k].insert(c.index, by.remove(&j).unwrap_or_default());
                    }
                    Form::Detailed { start: 0 }
                }
            };
            if !matches!(form, Form::Detailed { .. }) {
                for c in &st.chunks {
                    made_points[k].insert(c.index, Vec::new());
                }
            }
            // Every ring before that it holds chunks of was given back the same way (a ring held by
            // both is only itself); otherwise what was stored is detailed now, or the other way,
            // also outside the influence.
            let kind = |f: Form| match f {
                Form::Detailed { .. } => 0u8,
                Form::Stored => 1,
                Form::Kept => 2,
            };
            let befores: BTreeSet<u8> = match (&nr.runs, before) {
                (Some(runs), _) => runs
                    .iter()
                    .filter_map(|r| match r.was {
                        Was::Node(_, e, _) | Was::Chunk(_, e, _) => old.rings.get(e).map(|e| kind(e.form)),
                        _ => None,
                    })
                    .collect(),
                (None, Some(f)) => BTreeSet::from([kind(f)]),
                (None, None) => BTreeSet::new(),
            };
            let same_kind = befores.len() == 1 && befores.contains(&kind(form)) && (nr.same.is_some() || kind(form) == 0);
            if !same_kind {
                whole_changed.push(k);
            }
            forms[k] = Some(form);
            continue;
        }
        // A ring read in stretches: cleaned between anchors.
        let mut anchors = Vec::new();
        for &si in sts {
            let (Some(st), Some(pts)) = (geometry.rings.get(si), last.get(si)) else { continue };
            if pts.iter().any(|p| p.0.check(limits).is_err()) {
                return Err(Stop::Whole("a ring's detail leaves the limits"));
            }
            if !st.chunks.iter().any(|c| c.work) {
                continue;
            }
            let cleaned = clean_stretch(st, pts, &mut work.cleaned)?;
            for (j, v) in cleaned.points {
                if let Some(c) = st.chunks.get(j) {
                    made_points[k].insert(c.index, v);
                }
            }
            anchors.push((cleaned.left, cleaned.right));
        }
        if nr.same.is_none() {
            check_gaps(nr, anchors, &compared, old, &mut work.nodes)?;
        }
        forms[k] = Some(Form::Detailed { start: 0 });
    }
    // Which samples of a stretch have no displacement and had none before (`samples_in`): outside
    // `near` a sample's displacement is the one before; inside it, the one before is read from
    // the derived chunk before at the same sample (of the same stored chunk, whose pieces are the
    // same but for its last one's end, whose first sample is its stored vertex).
    let still = |si: usize, st: &RingData<'_>| -> Vec<bool> {
        let zero = |d: &[u64; 2]| d.map(f64::from_bits) == [0.0; 2];
        let near = near.grown(1);
        let mut out = Vec::with_capacity(st.samples.len());
        for (ci, c) in st.chunks.iter().enumerate() {
            let raw = raws.get(si).and_then(|r| r.get(ci)).map_or(&[][..], Vec::as_slice);
            let last = st.pieces.get(c.pieces.clone()).and_then(<[Piece]>::last).map_or(0, steps);
            let same_upto =
                if c.old.as_ref().is_some_and(|o| o.next() == c.next && o.disp().len() == raw.len()) { raw.len() } else { raw.len().saturating_sub(last) + 1 };
            for (t, d) in raw.iter().enumerate() {
                let Some(s) = st.samples.get(out.len()) else { break };
                let far = !near.contains(GridPoint::new(s.pos[0].floor() as i64, s.pos[1].floor() as i64));
                let before = t < same_upto && c.old.as_ref().and_then(|o| o.disp().get(t)).is_some_and(zero);
                out.push(zero(d) && (far || before));
            }
        }
        out
    };
    // The returned outline and what of it may differ.
    let mut returned: Emitted = Vec::with_capacity(geometry.rings.len());
    for (si, st) in geometry.rings.iter().enumerate() {
        let k = st.id as usize;
        let nr = rings.get(k).ok_or(Stop::Whole("a stretch of no ring"))?;
        let form = forms.get(k).copied().flatten().or_else(|| old_form(nr)).unwrap_or(Form::Stored);
        let detailed = matches!(form, Form::Detailed { .. });
        returned.push(if detailed {
            last.get(si).cloned().unwrap_or_default()
        } else if let Some(stored) = &st.stored {
            stored_points(stored)
        } else {
            st.chunks.iter().flat_map(|c| c.stored.points().iter().map(|&p| (p, false, WHOLE_RING))).collect()
        });
        changes.push(if whole_changed.contains(&k) {
            RingChange::Whole
        } else if worked[k].is_empty() || !detailed {
            RingChange::None
        } else {
            samples_in(&st.samples, &influence, &still(si, st))
        });
    }
    for &k in &whole_changed {
        let Some(b) = rings.get(k).map(|nr| grow(nr.tree().sum().bounds.rect(), 3 * side + 4 * delta)) else {
            return Err(Stop::Whole("a ring changed whole that was not foreseen"));
        };
        if !maybe_whole.iter().any(|w| w.contains(b.min()) && w.contains(b.max())) {
            return Err(Stop::Whole("a ring changed whole that was not foreseen"));
        }
    }
    let changed_seg = |ring: u32, idx: u32| -> bool {
        let (Some(change), Some(points)) = (changes.get(ring as usize), returned.get(ring as usize)) else { return true };
        let whole = whole.get(ring as usize).copied().unwrap_or(false);
        let n = points.len().max(1);
        let (Some(a), Some(b)) = (points.get(idx as usize), points.get(if whole { (idx as usize + 1) % n } else { idx as usize + 1 })) else { return true };
        change.segment(a.2, b.2)
    };
    let unresolved = failing_in(&returned, size, budget, &|_| true, Some(&changed_seg as Changed<'_>), Some(&cov), &mut work.segments)?;
    if !unresolved.is_empty() {
        return Err(Stop::Whole("the last check found a clash"));
    }
    let nest = Nest {
        rings: &rings,
        geometry: &geometry,
        of_ring: &of_ring,
        returned: &returned,
        forms: &forms,
        old_form: &old_form,
        worked: &worked,
        whole_changed: &whole_changed,
        influence: &influence,
        top,
        slots: &prepped.slots,
    };
    nesting(&nest, &mut work.nodes)?;

    // The edge state.
    let mut entries: Vec<RingEntry> = Vec::with_capacity(rings.len());
    for (k, nr) in rings.iter().enumerate() {
        let before_entry = nr.same.and_then(|e| old.rings.get(e));
        if worked[k].is_empty() {
            if let Some(e) = before_entry {
                entries.push(RingEntry { polygon: nr.polygon, ring: nr.ring, ..e.clone() });
                continue;
            }
            // A ring the change rewrote without changing its chunks: its tree before, as it was.
            let Some(runs) = &nr.runs else { return Err(Stop::Whole("a ring with nothing before it")) };
            let (Some(Run { was: Was::Node(root, e, 0), len, .. }), 1) = (runs.first(), runs.len()) else {
                return Err(Stop::Whole("a ring rewritten from parts"));
            };
            if *len != nr.count() || !Arc::ptr_eq(root.stored(), nr.tree()) {
                return Err(Stop::Whole("a ring rewritten from parts"));
            }
            let form = old.rings.get(*e).map_or(Form::Stored, |e| e.form);
            let form = if let Form::Detailed { .. } = form { Form::Detailed { start: canonical_start(root) } } else { form };
            entries.push(RingEntry { polygon: nr.polygon, ring: nr.ring, stored: Arc::clone(nr.node), edge: Some(Arc::clone(root)), form });
            continue;
        }
        // The derived chunks made.
        let mut made: BTreeMap<usize, Arc<DetailedChunk>> = BTreeMap::new();
        for &si in &of_ring[k] {
            let (Some(st), Some(rw)) = (geometry.rings.get(si), raws.get_mut(si)) else { continue };
            for (ci, c) in st.chunks.iter().enumerate() {
                let Some(mut pts) = made_points[k].remove(&c.index) else { continue };
                let disp = rw.get_mut(ci).map(std::mem::take).unwrap_or_default();
                pts.shrink_to_fit();
                let fresh = DetailedChunk::new(Arc::clone(&c.stored), c.next, disp, pts);
                work.made += 1;
                made.insert(
                    c.index,
                    match &c.old {
                        Some(o) if o.same_as(&fresh) => Arc::clone(o),
                        _ => Arc::new(fresh),
                    },
                );
            }
        }
        let node_of = |t: &Arc<ChunkTree>| olds.nodes.get(&addr(t)).map(|(n, _, _)| Arc::clone(n));
        let mut lookups = 0u64;
        let chunk_of = |j: usize| -> Option<Arc<DetailedChunk>> {
            let mut n = 0;
            was_chunk(nr, old, j, &mut n)
        };
        let before = Before { node: &node_of, chunk: &chunk_of };
        let lockstep = before_entry.and_then(|e| e.edge.as_ref());
        let Some(root) = mirror_local(nr.tree(), 0, lockstep, &made, &before, &mut lookups) else {
            return Err(Stop::Whole("a chunk with nothing derived before"));
        };
        work.made += lookups;
        let form = match forms.get(k).copied().flatten() {
            Some(Form::Detailed { .. }) => {
                let s = root.sum();
                let area = s.area + area_term(s.last, s.first);
                let turned = if area > 0 { fantasymapcraft_geom::Winding::CounterClockwise } else { fantasymapcraft_geom::Winding::Clockwise };
                if s.points < 3 || area == 0 || turned != winding(nr) {
                    return Err(Stop::Whole("a ring's detail is no ring"));
                }
                Form::Detailed { start: canonical_start(&root) }
            }
            Some(f) => f,
            None => Form::Stored,
        };
        entries.push(RingEntry { polygon: nr.polygon, ring: nr.ring, stored: Arc::clone(nr.node), edge: Some(root), form });
    }
    // The kept rings: those before, less the ones gone or given back otherwise, with the new. Only
    // the rings that went or came are read; the list is made again only when one did, and then
    // shares every ring that stayed.
    let present: BTreeMap<usize, &RingEntry> = entries.iter().map(|e| (addr(&e.stored), e)).collect();
    let mut gone: Vec<Ring> = Vec::new();
    for e in &old.rings {
        if e.form == Form::Kept
            && present.get(&addr(&e.stored)).is_none_or(|n| n.form != Form::Kept)
            && let Some(r) = e.stored.view().to_ring()
        {
            work.kept += r.points().len() as u64;
            gone.push(r);
        }
    }
    let was_kept: BTreeSet<usize> = old.rings.iter().filter(|e| e.form == Form::Kept).map(|e| addr(&e.stored)).collect();
    let mut came: Vec<Ring> = Vec::new();
    for e in &entries {
        if e.form == Form::Kept
            && !was_kept.contains(&addr(&e.stored))
            && let Some(r) = e.stored.view().to_ring()
        {
            work.kept += r.points().len() as u64;
            came.push(r);
        }
    }
    let kept = if gone.is_empty() && came.is_empty() {
        Arc::clone(&cache.kept)
    } else {
        let mut list: Vec<Arc<Ring>> = cache.kept.iter().cloned().collect();
        for r in &gone {
            if let Ok(i) = list.binary_search_by(|k| (**k).cmp(r)) {
                list.remove(i);
            }
        }
        for r in came {
            let i = list.binary_search_by(|k| (**k).cmp(&r)).unwrap_or_else(|i| i);
            list.insert(i, Arc::new(r));
        }
        Arc::new(list)
    };
    stats.samples = entries.iter().filter_map(|e| e.edge.as_ref()).map(|r| r.sum().samples as u64).sum();
    if stats.samples != total {
        return Err(Stop::Whole("the samples did not add up"));
    }
    stats.rings_kept = entries.iter().filter(|e| e.form == Form::Kept).count() as u64;
    stats.work = *work;
    let cache = EdgeCache {
        cell_log2: size.log2(),
        amp_bits: top.to_bits(),
        pitch_bits: lod.pitch().to_bits(),
        halvings,
        zeroed,
        state: Arc::new(EdgeState { outline: outline.clone(), rings: entries }),
        kept,
        fallback: false,
        limits: *limits,
        owners: if owners == *cache.owners { Arc::clone(&cache.owners) } else { Arc::new(owners) },
    };
    Ok(Some(Detailed { stats: *stats, cache }))
}
