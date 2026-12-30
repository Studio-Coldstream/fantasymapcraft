//! The derivation itself: an outline made ready, [`derive`], the calm near the pen and
//! [`derive_calmed`].

use super::*;

/// An outline made ready: its pieces, its owners' fields and the index of its pieces.
pub(super) struct Prepared<'a> {
    pub(super) geometry: Geometry<'a>,
    /// Each owner's place in the geometry's fields.
    slots: Slots,
    stats: EdgeStats,
    /// The largest amplitude.
    top: f64,
    /// Nothing is displaced at this level of detail.
    pub(super) flat: bool,
}

pub(super) fn prepare<'a>(outline: &'a Outline, styles: &dyn OwnerStyles, lod: Lod, budget: &EdgeBudget) -> Result<Prepared<'a>, BrushError> {
    let local::Prepped { slots, prep, owners } = local::prep_of(outline.owners(), styles, lod)?;
    let top = amp_max(outline, styles);
    let size = cell_size(top)?;
    let mut stats = EdgeStats { octaves: prep.iter().map(|p| p.kept).max().unwrap_or(0), ..EdgeStats::default() };

    // The pieces, chunk by chunk, and the sample count before any sample. Rings come in the
    // outline's order: each outer ring starts a polygon, its holes follow it.
    let mut geometry = Geometry { rings: Vec::new(), prep, size, index: BTreeMap::new(), fade: JUNCTION_AMPS * top / 2.0, owners };
    let (mut polygon, mut ring) = (0usize, 0usize);
    for (k, node) in outline.ring_tree().items().enumerate() {
        if node.is_outer() {
            (polygon, ring) = (if k == 0 { 0 } else { polygon + 1 }, 0);
        } else {
            ring += 1;
        }
        let view = node.view();
        let tree = node.chunk_tree();
        let (mut pieces, mut chunks) = (Vec::new(), Vec::new());
        // Each chunk with the vertex after its last: the next chunk's first, or the ring's.
        let nexts = tree.items().skip(1).map(|c| c.points().first().copied()).chain([view.first()]);
        for (j, (c, next)) in tree.items().zip(nexts).enumerate() {
            let Some(next) = next else { continue };
            let from = pieces.len();
            chunk_pieces(c, next, &slots, &mut pieces);
            chunks.push(ChunkData { stored: Arc::clone(c), next, pieces: from..pieces.len(), samples: 0..0, index: j, old: None, work: true });
        }
        let perimeter = pieces.iter().map(|p| p.len).sum();
        // Every stored ring was canonical, so the copy is made.
        let Some(stored) = view.to_ring() else { continue };
        geometry.rings.push(RingData {
            stored: Some(std::borrow::Cow::Owned(stored)),
            id: u32::try_from(geometry.rings.len()).unwrap_or(u32::MAX),
            polygon,
            ring,
            total: pieces.len(),
            base: 0,
            pieces,
            perimeter,
            samples: Vec::new(),
            node: Some(Arc::clone(node)),
            chunks,
            seam: None,
        });
    }
    for piece in geometry.rings.iter().flat_map(|r| &r.pieces) {
        stats.samples = stats.samples.saturating_add(piece.steps(geometry.step_of(piece)));
        if stats.samples > budget.max_samples {
            return Err(BrushError::TooManyEdgeSamples { cap: budget.max_samples });
        }
    }
    let flat = top <= 0.0 || geometry.prep.iter().all(|p| p.step <= 0.0);
    if !flat {
        geometry.index = index_pieces(&geometry.rings, size, budget.max_index_entries)?;
    }
    Ok(Prepared { geometry, slots, stats, top, flat })
}

/// The detailed outline of `outline` at `lod`: each owner's rough edge from `styles` (every owner
/// of the outline must have one), limited and validated (see the [module](super) docs).
/// `previous` is an earlier derivation's cache and the area the stored outline's edges changed in
/// since ([`crate::Applied::changed`], or the union of several).
///
/// Refused before any sample is made: an owner without a style, a style that is not usable
/// numbers, and more than `budget.max_samples` samples. Refused before the work they count: more
/// index entries or pairings than the budget's.
pub fn derive(
    outline: &Outline,
    styles: &dyn OwnerStyles,
    lod: Lod,
    limits: &Limits,
    budget: &EdgeBudget,
    previous: Option<(&EdgeCache, GridRect)>,
) -> Result<Detailed, BrushError> {
    derive_calmed(outline, styles, lod, limits, budget, previous, None)
}

/// [`derive`] after a change in several areas (P1b-O5b): `previous` is an earlier derivation's
/// cache and the areas the stored outline's edges changed in since, kept apart (a deep edit's
/// `crate::Edited::changed`, or the changed areas of two outlines, [`crate::changed_areas`]).
/// Together they must hold every stored edge that changed, as `derive`'s one area must; the work
/// then follows each area, not the box around them all. The same result, bit for bit, as a fresh
/// derivation; with one area, the same derivation as [`derive`]'s.
pub fn derive_in(
    outline: &Outline,
    styles: &dyn OwnerStyles,
    lod: Lod,
    limits: &Limits,
    budget: &EdgeBudget,
    previous: Option<(&EdgeCache, &[GridRect])>,
) -> Result<Detailed, BrushError> {
    derive_over(outline, styles, lod, limits, budget, previous.map(|(c, d)| (c, Areas::of(d))), None)
}

/// Where a rough edge is calmed to its stored outline: discs (a centre and a radius, in quanta)
/// inside which a sample is not displaced, and a fade beyond them over which its displacement
/// before validation rises linearly to the whole. A tail result calms the provisional tail of an
/// open stroke this way (see [`crate::tail`]), so its edge meets the smooth tip without a step.
///
/// The factor at a point is `clamp(d ÷ fade, 0, 1)`, `d` the distance to the nearest disc's rim
/// (negative inside). It multiplies the displacement before validation, so validation checks the
/// calmed edge, and what is given back is still what was checked. The fade adds at most
/// `amp ÷ fade` to the edge's slope.
#[derive(Clone, Debug, PartialEq)]
pub struct Calm {
    discs: Vec<([f64; 2], f64)>,
    fade: f64,
}

impl Calm {
    /// Discs `(centre, radius)` in quanta and the fade in quanta. Refused: a value that is not a
    /// finite number, a negative radius, a fade that is not positive.
    pub fn new(discs: Vec<([f64; 2], f64)>, fade: f64) -> Result<Calm, BrushError> {
        let usable = |v: f64| v.is_finite();
        if !(usable(fade) && fade > 0.0) || discs.iter().any(|(c, r)| !(usable(c[0]) && usable(c[1]) && usable(*r) && *r >= 0.0)) {
            return Err(BrushError::BadCalm);
        }
        Ok(Calm { discs, fade })
    }

    /// The factor on the displacement at `p` (see the [type](Calm) docs); 1 with no disc.
    pub fn factor(&self, p: [f64; 2]) -> f64 {
        let d = self
            .discs
            .iter()
            .map(|(c, r)| {
                let (dx, dy) = (p[0] - c[0], p[1] - c[1]);
                (dx * dx + dy * dy).sqrt() - r
            })
            .fold(f64::INFINITY, f64::min);
        if d.is_finite() { (d / self.fade).clamp(0.0, 1.0) } else { 1.0 }
    }

    /// The fade length, in quanta.
    pub fn fade(&self) -> f64 {
        self.fade
    }

    /// The area where the factor is below 1: the discs grown by the fade; `None` with no disc.
    pub fn bounds(&self) -> Option<GridRect> {
        self.discs
            .iter()
            .filter_map(|(c, r)| {
                let reach = (r + self.fade).ceil() + 1.0;
                let at = |v: f64| canon::to_grid(v.floor());
                Some(GridRect::new(GridPoint::new(at(c[0] - reach)?, at(c[1] - reach)?), GridPoint::new(at(c[0] + reach)?, at(c[1] + reach)?)))
            })
            .reduce(GridRect::union)
    }
}

/// [`derive`] with the edge calmed by `calm` (see [`Calm`]). A cache from a derivation with
/// another calm (or none) is reused only as any cache is, so `previous`'s area must also hold
/// where either calm's factor is below 1 ([`Calm::bounds`] of both); then the result is the same,
/// bit for bit, as a fresh derivation with this calm.
///
/// With a cache that applies, the derivation is local ([`super::local`]'s docs: it reads and makes
/// only the chunks near the change); where it cannot show that what it does not read is as before,
/// it goes through the whole outline, reusing what the cache holds as a whole derivation does, and
/// [`EdgeWork::whole`] says why.
pub fn derive_calmed(
    outline: &Outline,
    styles: &dyn OwnerStyles,
    lod: Lod,
    limits: &Limits,
    budget: &EdgeBudget,
    previous: Option<(&EdgeCache, GridRect)>,
    calm: Option<&Calm>,
) -> Result<Detailed, BrushError> {
    derive_over(outline, styles, lod, limits, budget, previous.map(|(c, d)| (c, Areas::of(std::slice::from_ref(&d)))), calm)
}

/// [`derive_calmed`] that is local or nothing (P1b-M1c): the local derivation from `previous`, or
/// `Ok(Err(why))` when it cannot be local (the cache does not apply, or what it does not read
/// cannot be shown to be as before), having made nothing through the whole outline. A caller
/// given room only for a local derivation asks for the room of a whole one then.
pub fn derive_local(
    outline: &Outline,
    styles: &dyn OwnerStyles,
    lod: Lod,
    limits: &Limits,
    budget: &EdgeBudget,
    previous: (&EdgeCache, GridRect),
    calm: Option<&Calm>,
) -> Result<Result<Detailed, &'static str>, BrushError> {
    let asked = local::Asked { outline, styles, lod, limits, budget, calm, reads: u64::MAX };
    Ok(local::derive(&asked, previous.0, &Areas::of(std::slice::from_ref(&previous.1))).map_err(|why| why.unwrap_or("the cache did not apply")))
}

/// [`derive_in`] that is local or nothing (#485), as [`derive_local`] is for one area: the local
/// derivation from `previous` over the areas of a change, kept apart, or `Ok(Err(why))` when it
/// cannot be local, having made nothing through the whole outline. Its stretches hold at most
/// `reads` samples, counted chunk by chunk as they are gathered (a ring read whole, whether the
/// change rewrote it or it is small, short or was given back stored before, counts in full): past
/// that it is not local either. The same result, bit for bit, as [`derive_in`] when it is local.
pub fn derive_local_in(
    outline: &Outline,
    styles: &dyn OwnerStyles,
    lod: Lod,
    limits: &Limits,
    budget: &EdgeBudget,
    previous: (&EdgeCache, &[GridRect]),
    reads: u64,
) -> Result<Result<Detailed, &'static str>, BrushError> {
    let asked = local::Asked { outline, styles, lod, limits, budget, calm: None, reads };
    Ok(local::derive(&asked, previous.0, &Areas::of(previous.1)).map_err(|why| why.unwrap_or("the cache did not apply")))
}

/// [`derive_in`] without its local attempt (#485): through the whole outline, reusing what
/// `previous` holds as a whole derivation does, for a caller that knows the local derivation
/// cannot be (its [`derive_local_in`] made nothing). The same result, bit for bit, as
/// [`derive_in`], but for [`EdgeWork::whole`], which says it was asked whole.
pub fn derive_whole_in(
    outline: &Outline,
    styles: &dyn OwnerStyles,
    lod: Lod,
    limits: &Limits,
    budget: &EdgeBudget,
    previous: (&EdgeCache, &[GridRect]),
) -> Result<Detailed, BrushError> {
    let dirty = Areas::of(previous.1);
    let mut d = whole(outline, styles, lod, limits, budget, Some((previous.0, &dirty)), None)?;
    if !d.stats.fresh {
        d.stats.work.whole = Some("asked for a whole derivation");
    }
    Ok(d)
}

/// [`derive_calmed`] over the areas of a change, kept apart.
fn derive_over(
    outline: &Outline,
    styles: &dyn OwnerStyles,
    lod: Lod,
    limits: &Limits,
    budget: &EdgeBudget,
    previous: Option<(&EdgeCache, Areas)>,
    calm: Option<&Calm>,
) -> Result<Detailed, BrushError> {
    let mut why = None;
    if let Some((cache, dirty)) = &previous {
        let asked = local::Asked { outline, styles, lod, limits, budget, calm, reads: u64::MAX };
        match local::derive(&asked, cache, dirty) {
            Ok(d) => return Ok(d),
            Err(w) => why = w,
        }
    }
    let previous = previous.as_ref().map(|(c, d)| (*c, d));
    let mut d = whole(outline, styles, lod, limits, budget, previous, calm)?;
    if !d.stats.fresh {
        d.stats.work.whole = why.or(Some("the cache did not apply"));
    }
    Ok(d)
}

/// The derivation through the whole outline, reusing what `previous` holds (displacements, cell
/// factors, the last check before) where it applies.
fn whole(
    outline: &Outline,
    styles: &dyn OwnerStyles,
    lod: Lod,
    limits: &Limits,
    budget: &EdgeBudget,
    previous: Option<(&EdgeCache, &Areas)>,
    calm: Option<&Calm>,
) -> Result<Detailed, BrushError> {
    let Prepared { mut geometry, slots, mut stats, top, flat } = prepare(outline, styles, lod, budget)?;
    let size = geometry.size;
    let owners = Arc::new(local::owner_counts(outline));
    stats.work.rings = geometry.rings.len() as u64;
    stats.work.chunks = geometry.rings.iter().map(|r| r.chunks.len() as u64).sum();
    if flat {
        stats.fresh = true;
        let state = flat_state(outline, &geometry);
        return Ok(Detailed { stats, cache: EdgeCache { state: Arc::new(state), limits: *limits, owners, ..EdgeCache::default() } });
    }
    // The cache applies only to the same field: the same cells, amplitude and level of detail.
    let pitch = lod.pitch();
    let reuse = previous.filter(|(c, _)| c.cell_log2 == size.log2() && c.amp_bits == top.to_bits() && c.pitch_bits == pitch.to_bits());
    stats.fresh = reuse.is_none();
    // What the derivation before holds of the stored chunks this one reads.
    let olds = reuse.map(|(cache, _)| Olds::of(&geometry, outline, &cache.state, &slots)).unwrap_or_default();
    stats.compared_nodes = olds.work.nodes;
    // The displacements before validation: kept for the pieces the change cannot reach.
    let near = reuse.map(|(_, dirty)| dirty.grown(canon::to_grid(disp_reach(top).ceil()).unwrap_or(i64::MAX)));
    let work = Work::new(budget.max_pairs);
    let mut raws: Vec<Vec<Vec<[u64; 2]>>> = Vec::with_capacity(geometry.rings.len());
    for ri in 0..geometry.rings.len() {
        let mut samples = Vec::new();
        let mut ring_raws = Vec::new();
        // Each piece with its chunk and where its samples start among the chunk's.
        let mut places: Vec<(usize, usize, usize)> = Vec::new();
        let mut ranges = Vec::new();
        let mut first = 0usize;
        for (j, c) in geometry.rings.get(ri).map_or(&[][..], |r| &r.chunks).iter().enumerate() {
            let pieces = geometry.rings.get(ri).map_or(&[][..], |r| r.pieces.get(c.pieces.clone()).unwrap_or(&[]));
            let total: usize = pieces.iter().map(|p| usize::try_from(p.steps(geometry.step_of(p))).unwrap_or(usize::MAX)).sum();
            let mut at = 0usize;
            for p in pieces {
                places.push((j, at, total));
                at += usize::try_from(p.steps(geometry.step_of(p))).unwrap_or(usize::MAX);
            }
            ranges.push(first..first + total);
            first += total;
        }
        for (pi, piece) in geometry.rings.get(ri).map_or(&[][..], |r| &r.pieces).iter().enumerate() {
            let steps = piece.steps(geometry.step_of(piece));
            let kept = match (&near, places.get(pi)) {
                (Some(near), Some(&(j, at, total))) if !near.intersects(&GridRect::new(piece.a, piece.b)) => {
                    let next = geometry.rings.get(ri).and_then(|r| r.chunks.get(j)).map(|c| c.next);
                    olds.disp(ri, (j, at, total), next, steps, piece).filter(|v| v.len() as u64 == steps).map(<[_]>::to_vec)
                }
                _ => None,
            };
            let raw: Vec<[u64; 2]> = match kept {
                Some(raw) => raw,
                None => {
                    let mut raw = Vec::with_capacity(usize::try_from(steps).unwrap_or(0));
                    for i in 0..steps {
                        let off = piece.len * (i as f64 / steps as f64);
                        let disp = geometry.displace(ri, pi, off, piece.at(off), &work).disp;
                        work.check()?;
                        stats.work.displaced += 1;
                        raw.push(disp.map(f64::to_bits));
                    }
                    raw
                }
            };
            for (i, d) in (0..steps).zip(&raw) {
                let pos = piece.at(piece.len * (i as f64 / steps as f64));
                let mut disp = d.map(f64::from_bits);
                if let Some(calm) = calm {
                    let f = calm.factor(pos);
                    disp = if f > 0.0 { [disp[0] * f, disp[1] * f] } else { [0.0; 2] };
                }
                samples.push(Sample { pos, vertex: (i == 0).then_some(piece.a), disp });
            }
            ring_raws.push(raw);
        }
        stats.work.samples += samples.len() as u64;
        if let Some(ring) = geometry.rings.get_mut(ri) {
            ring.samples = samples;
            for (c, r) in ring.chunks.iter_mut().zip(ranges) {
                c.samples = r;
            }
        }
        raws.push(ring_raws);
    }

    // The cell factors: afresh, or only where the change can reach.
    let factors = reuse.map(|(_, dirty)| dirty.factor_cells(top, size));
    let mut new_h: BTreeMap<CellId, u8> = BTreeMap::new();
    let mut failed: Option<BTreeSet<CellId>> = None;
    for level in 0..=MAX_HALVINGS {
        let f = 1.0 / f64::from(1u32 << level);
        let wanted = |c: CellId| factors.as_ref().is_none_or(|r| r.contains(c)) && failed.as_ref().is_none_or(|s| s.contains(&c));
        let emitted = emit(&geometry.rings, &|_| f);
        stats.work.emitted += emitted.iter().map(|v| v.len() as u64).sum::<u64>();
        let bad = failing(&emitted, size, budget, &wanted, None)?;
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
    let halvings = match (reuse, &factors) {
        (Some((cache, _)), Some(ranges)) => ranges.replace(&cache.halvings, &new_h, &mut stats.work.made),
        _ => CellMap::of(&new_h),
    };

    // The blended outline, checked once more; then the rings as they are given back.
    let none = CellSet::default();
    let blend = Field::new(size, &halvings, &none);
    let blended = emit(&geometry.rings, &|s| blend.at(s.pos));
    let wide = factors.as_ref().map(|f| f.widened(2));
    let new_z: BTreeMap<CellId, u8> =
        failing(&blended, size, budget, &|c| wide.as_ref().is_none_or(|r| r.contains(c)), None)?.into_iter().map(|c| (c, 0)).collect();
    let zeroed = CellSet(match (reuse, &wide) {
        (Some((cache, _)), Some(wide)) => wide.replace(&cache.zeroed.0, &new_z, &mut stats.work.made),
        _ => CellMap::of(&new_z),
    });
    let field = Field::new(size, &halvings, &zeroed);
    let last = emit(&geometry.rings, &|s| field.at(s.pos));
    stats.work.emitted += (blended.iter().chain(&last)).map(|v| v.len() as u64).sum::<u64>();
    stats.zeroed_cells = halvings.count(MAX_HALVINGS + 1);
    stats.reduced_cells = halvings.len() - stats.zeroed_cells;
    stats.verify_zeroed_cells = zeroed.0.len();
    // The last check is local when the derivation before gave its detail back.
    let influence = match reuse {
        Some((cache, dirty)) if !cache.fallback => Some(dirty.influence(top)?),
        _ => None,
    };
    let prior_kept = reuse.map(|(c, _)| Arc::clone(&c.kept));
    let prior = influence.zip(prior_kept.as_deref()).map(|(influence, kept)| Prior { influence, kept: kept.as_slice() });
    let (given, kept) = settle(&geometry, last, top, limits, budget, &mut stats, prior.as_ref())?;
    let state = edge_state(outline, &geometry, given, raws, &olds);
    let cache = EdgeCache {
        cell_log2: size.log2(),
        amp_bits: top.to_bits(),
        pitch_bits: pitch.to_bits(),
        halvings,
        zeroed,
        state: Arc::new(state),
        kept: Arc::new(kept),
        fallback: stats.stored_fallback,
        limits: *limits,
        owners,
    };
    Ok(Detailed { stats, cache })
}

pub(super) fn addr<T: ?Sized>(a: &Arc<T>) -> usize {
    Arc::as_ptr(a).cast::<()>().addr()
}

/// What a derivation can take from the edge state of the one before it, found through the nodes
/// its outline shares with that one's ([`Outline::compare`]): for each ring, the derived chunk of
/// each of its stored chunks the two outlines share, the derived tree of a ring both hold, the
/// derived nodes of the highest stored nodes both hold, and the displacements of the pieces of the
/// chunks only the outline before holds (a chunk cut again, or what an edit replaced), by piece.
#[derive(Default)]
struct Olds {
    chunks: Vec<Vec<Option<Arc<DetailedChunk>>>>,
    roots: Vec<Option<Arc<EdgeNode>>>,
    nodes: BTreeMap<usize, Arc<EdgeNode>>,
    pieces: BTreeMap<PieceKey, (Arc<DetailedChunk>, std::ops::Range<usize>)>,
    /// What finding them read: the comparison of the two outlines and the changed rings' runs.
    work: CompareWork,
}

impl Olds {
    fn of(geometry: &Geometry<'_>, outline: &Outline, old: &EdgeState, slots: &Slots) -> Olds {
        let mut olds =
            Olds { chunks: geometry.rings.iter().map(|r| vec![None; r.chunks.len()]).collect(), roots: vec![None; geometry.rings.len()], ..Olds::default() };
        let by_ring: BTreeMap<usize, &RingEntry> = old.rings.iter().map(|e| (addr(&e.stored), e)).collect();
        let mut work = CompareWork::default();
        let compared = outline.compare(&old.outline, &mut work);
        olds.work = work;
        let Some(compared) = compared else {
            // Nothing is known to be shared: every old chunk's pieces may be found by piece.
            for e in &old.rings {
                if let Some(root) = &e.edge {
                    root.chunks().for_each(|c| olds.add_pieces(c, geometry, slots));
                }
            }
            return olds;
        };
        // The rings only the outline before holds: down their derived trees to what is shared.
        let mut shared_chunks: BTreeMap<usize, Arc<DetailedChunk>> = BTreeMap::new();
        for r in compared.older_rings() {
            if let Some(root) = by_ring.get(&addr(r)).and_then(|e| e.edge.as_ref()) {
                olds.walk(root, &compared, &mut shared_chunks, geometry, slots);
            }
        }
        let changed: BTreeSet<usize> = compared.newer_rings().iter().map(|r| addr(r)).collect();
        for (ri, ring) in geometry.rings.iter().enumerate() {
            let Some(node) = &ring.node else { continue };
            let mut found: Vec<Option<Arc<DetailedChunk>>> = Vec::with_capacity(ring.chunks.len());
            if !changed.contains(&addr(node)) {
                // Held by both: its derived tree is the one before's.
                let root = by_ring.get(&addr(node)).and_then(|e| e.edge.clone());
                if let Some(root) = &root {
                    found.extend(root.chunks().map(|c| Some(Arc::clone(c))));
                }
                if let Some(slot) = olds.roots.get_mut(ri) {
                    *slot = root;
                }
            } else {
                for run in compared.runs(node, &mut olds.work) {
                    match run {
                        RingRun::Shared(SharedRun::Node(t)) => match olds.nodes.get(&addr(t)) {
                            Some(d) => found.extend(d.chunks().map(|c| Some(Arc::clone(c)))),
                            None => found.extend(std::iter::repeat_n(None, t.len())),
                        },
                        RingRun::Shared(SharedRun::Chunk(c)) => found.push(shared_chunks.get(&addr(c)).cloned()),
                        RingRun::Own(_) => found.push(None),
                    }
                }
            }
            if found.len() == ring.chunks.len()
                && let Some(slot) = olds.chunks.get_mut(ri)
            {
                *slot = found;
            }
        }
        olds
    }

    /// Below `node` of a ring only the outline before holds: the highest derived nodes and chunks
    /// whose stored node both outlines hold, and the pieces of the chunks only it holds.
    fn walk(
        &mut self,
        node: &Arc<EdgeNode>,
        compared: &Comparison<'_>,
        shared_chunks: &mut BTreeMap<usize, Arc<DetailedChunk>>,
        geometry: &Geometry<'_>,
        slots: &Slots,
    ) {
        if compared.is_shared(node.stored()) {
            self.nodes.insert(addr(node.stored()), Arc::clone(node));
            return;
        }
        match node.children() {
            EdgeChildren::Nodes(v) => v.iter().for_each(|n| self.walk(n, compared, shared_chunks, geometry, slots)),
            EdgeChildren::Chunks(v) => {
                for c in v {
                    if compared.is_shared(c.stored()) {
                        shared_chunks.insert(addr(c.stored()), Arc::clone(c));
                    } else {
                        self.add_pieces(c, geometry, slots);
                    }
                }
            }
        }
    }

    /// The pieces of an old chunk, each with the range of its displacements.
    fn add_pieces(&mut self, c: &Arc<DetailedChunk>, geometry: &Geometry<'_>, slots: &Slots) {
        let mut pieces = Vec::new();
        chunk_pieces(c.stored(), c.next(), slots, &mut pieces);
        let steps = |p: &Piece| usize::try_from(p.steps(geometry.step_of(p))).unwrap_or(usize::MAX);
        // Sampled otherwise than now (another step): nothing of it is reused.
        if pieces.iter().map(steps).fold(0usize, usize::saturating_add) != c.disp().len() {
            return;
        }
        let mut at = 0usize;
        for p in &pieces {
            let range = at..at.saturating_add(steps(p));
            at = range.end;
            self.pieces.insert((p.a, p.b, p.owner, p.style), (Arc::clone(c), range));
        }
    }

    /// The displacements the derivation before gave `piece` (`steps` samples), which start at `at`
    /// of the `total` of chunk `j` of ring `ri`, whose last edge runs to `next`: from the derived
    /// chunk of the same stored chunk (when it holds as many samples, and, for the piece on its last
    /// edge, when that edge ran to the same vertex: the old rule's key, whose end differs only
    /// there), or by the piece from a chunk only the outline before holds.
    fn disp(&self, ri: usize, (j, at, total): (usize, usize, usize), next: Option<GridPoint>, steps: u64, piece: &Piece) -> Option<&[[u64; 2]]> {
        let steps = usize::try_from(steps).ok()?;
        if let Some(old) = self.chunks.get(ri).and_then(|v| v.get(j)).and_then(Option::as_ref) {
            let same_piece = Some(old.next()) == next || at.saturating_add(steps) < total;
            return (same_piece && old.disp().len() == total).then(|| old.disp().get(at..at + steps)).flatten();
        }
        let (old, range) = self.pieces.get(&(piece.a, piece.b, piece.owner, piece.style))?;
        old.disp().get(range.clone())
    }
}

/// The edge state of a derivation with nothing displaced: every ring given back as stored.
fn flat_state(outline: &Outline, geometry: &Geometry<'_>) -> EdgeState {
    let rings = geometry
        .rings
        .iter()
        .filter_map(|r| Some(RingEntry { polygon: r.polygon, ring: r.ring, stored: Arc::clone(r.node.as_ref()?), edge: None, form: Form::Stored }))
        .collect();
    EdgeState { outline: outline.clone(), rings }
}

/// The edge state of a derivation: each ring's derived chunks (its pieces' displacements `raws`
/// and the points `given` gave it), in a tree that mirrors the stored ring's, keeping what the
/// derivation before holds (`olds`) wherever it came out the same. Each ring's cleaned points are
/// dropped once its chunks hold them, and the chunks' buffers are made to size, so the points of
/// one ring at most are held twice (P3-5 of the O4c-a review).
fn edge_state(outline: &Outline, geometry: &Geometry<'_>, given: Vec<Given>, mut raws: Vec<Vec<Vec<[u64; 2]>>>, olds: &Olds) -> EdgeState {
    let mut rings = Vec::with_capacity(geometry.rings.len());
    for (ri, (data, given)) in geometry.rings.iter().zip(given).enumerate() {
        let Some(node) = &data.node else { continue };
        // Each chunk's samples, then the points given to the chunk of their first sample.
        let steps: Vec<usize> = data.pieces.iter().map(|p| usize::try_from(p.steps(geometry.step_of(p))).unwrap_or(usize::MAX)).collect();
        let mut ends = Vec::with_capacity(data.chunks.len());
        let mut at = 0usize;
        for c in &data.chunks {
            at += steps.get(c.pieces.clone()).map_or(0, |s| s.iter().sum());
            ends.push(at);
        }
        let mut points: Vec<Vec<GridPoint>> = vec![Vec::new(); data.chunks.len()];
        if let Given::Detailed(cleaned) = &given {
            let mut counts = vec![0usize; data.chunks.len()];
            let mut j = 0usize;
            for &(_, sample) in cleaned {
                while ends.get(j).is_some_and(|&e| (sample as usize) >= e) {
                    j += 1;
                }
                if let Some(n) = counts.get_mut(j) {
                    *n += 1;
                }
            }
            for (v, n) in points.iter_mut().zip(counts) {
                v.reserve_exact(n);
            }
            let mut j = 0usize;
            for &(p, sample) in cleaned {
                while ends.get(j).is_some_and(|&e| (sample as usize) >= e) {
                    j += 1;
                }
                if let Some(v) = points.get_mut(j) {
                    v.push(p);
                }
            }
        }
        // The cleaned points are in the chunks' buffers now.
        let kind = match given {
            Given::Detailed(_) => None,
            Given::Stored => Some(Form::Stored),
            Given::Kept => Some(Form::Kept),
        };
        drop(given);
        let mut ring_raws = raws.get_mut(ri).map(std::mem::take).unwrap_or_default();
        let fresh = data.chunks.iter().zip(points).enumerate().map(|(j, (c, pts))| {
            // Exactly as long as its samples, so what it holds does not depend on how it was made.
            let total = c.pieces.clone().map(|k| ring_raws.get(k).map_or(0, Vec::len)).sum();
            let mut disp: Vec<[u64; 2]> = Vec::with_capacity(total);
            for k in c.pieces.clone() {
                if let Some(raw) = ring_raws.get_mut(k) {
                    disp.append(raw);
                }
            }
            let mut pts = pts;
            pts.shrink_to_fit();
            let made = DetailedChunk::new(Arc::clone(&c.stored), c.next, disp, pts);
            match olds.chunks.get(ri).and_then(|v| v.get(j)).and_then(Option::as_ref) {
                Some(old) if old.same_as(&made) => Arc::clone(old),
                _ => Arc::new(made),
            }
        });
        let mut fresh = fresh;
        let old_root = olds.roots.get(ri).and_then(Option::as_ref);
        let root = mirror(node.chunk_tree(), &mut fresh, old_root, &|t| olds.nodes.get(&addr(t)).cloned());
        let form = kind.unwrap_or_else(|| Form::Detailed { start: canonical_start(&root) });
        rings.push(RingEntry { polygon: data.polygon, ring: data.ring, stored: Arc::clone(node), edge: Some(root), form });
    }
    EdgeState { outline: outline.clone(), rings }
}

/// How far from a change of the stored outline a sample's displacement before validation can
/// change, in quanta, for an object whose largest amplitude is `top`: a sample reads the outline
/// along its ring for its junctions (`l_j ÷ 2`), its normal (`λ ÷ 2`) and which pieces are adjacent
/// (`ADJACENT_RHO · ρ_c`), and around it for its clearance (`ρ_c`); a piece that starts within a
/// distance along the ring lies within that distance in the plane. The sum, with a quantum to spare.
pub(super) fn disp_reach(top: f64) -> f64 {
    (ADJACENT_RHO * RHO_C_AMPS + RHO_C_AMPS + JUNCTION_AMPS / 2.0 + LAMBDA_AMPS / 2.0) * top + 2.0
}
