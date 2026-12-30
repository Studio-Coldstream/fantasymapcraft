//! Validation on canonical cells: the displaced outline emitted under a factor field, the clash
//! check, the nesting check and what is given back ([`settle`]).

use fantasymapcraft_geom::Winding;

use super::*;

/// A ring's points under one factor field, each with whether it was moved from the stored outline
/// and the index of the sample it came from in its ring ([`WHOLE_RING`] for a ring given back as
/// stored, whose points stand for all its samples).
pub(super) type Emitted = Vec<Vec<(GridPoint, bool, u32)>>;

/// The sample index of a point that stands for its whole ring.
pub(super) const WHOLE_RING: u32 = u32::MAX;

pub(super) fn emit(rings: &[RingData<'_>], factor: &dyn Fn(&Sample) -> f64) -> Emitted {
    rings.iter().map(|ring| emit_one(ring, factor)).collect()
}

/// One stretch's points under `factor`, each tagged with its sample's place in the stretch. A
/// whole ring drops a closing repeat of its first point and is given back as stored with fewer
/// than three; a stretch is a run of the ring's emission as the whole ring makes it (at its
/// seam, the ring's first point takes the place of the repeats of it before it, as the closing
/// repeat is dropped), but for its first point, which the point before the stretch may hold.
pub(super) fn emit_one(ring: &RingData<'_>, factor: &dyn Fn(&Sample) -> f64) -> Vec<(GridPoint, bool, u32)> {
    let mut out: Vec<(GridPoint, bool, u32)> = Vec::with_capacity(ring.samples.len());
    for (i, s) in (0u32..).zip(&ring.samples) {
        let f = if s.disp == [0.0; 2] { 0.0 } else { factor(s) };
        let moved = if f > 0.0 {
            match (canon::to_grid(s.pos[0] + f * s.disp[0]), canon::to_grid(s.pos[1] + f * s.disp[1])) {
                (Some(x), Some(y)) => Some((GridPoint::new(x, y), true)),
                _ => None,
            }
        } else {
            None
        };
        // An unmoved sample inside a stored edge adds nothing; a stored vertex stays.
        let Some(p) = moved.or(s.vertex.map(|v| (v, false))) else { continue };
        if ring.seam == Some(i as usize) {
            while out.last().is_some_and(|l| l.0 == p.0) {
                out.pop();
            }
            out.push((p.0, p.1, i));
            continue;
        }
        match out.last_mut() {
            Some(last) if last.0 == p.0 => last.1 |= p.1,
            _ => out.push((p.0, p.1, i)),
        }
    }
    let Some(stored) = &ring.stored else { return out };
    while out.len() > 1 && out.first().map(|p| p.0) == out.last().map(|p| p.0) {
        out.pop();
    }
    if out.len() < 3 { stored.points().iter().map(|&p| (p, false, WHOLE_RING)).collect() } else { out }
}

#[derive(Clone, Copy)]
struct Seg {
    p: GridPoint,
    q: GridPoint,
    ring: u32,
    idx: u32,
    count: u32,
    p_moved: bool,
    q_moved: bool,
}

fn within(a: GridPoint, b: GridPoint, p: GridPoint) -> bool {
    GridRect::new(a, b).contains(p)
}

/// Whether two segments cross, touch or overlap in a way a simple outline does not.
fn clash(s: &Seg, t: &Seg) -> bool {
    if !GridRect::new(s.p, s.q).intersects(&GridRect::new(t.p, t.q)) {
        return false;
    }
    if s.ring == t.ring {
        // Neighbours share an end; they clash only when one folds back over the other.
        let fold = |shared: GridPoint, a: GridPoint, b: GridPoint| cross(shared, a, b) == 0 && dot(shared, a, b) > 0;
        if (s.idx + 1) % s.count == t.idx && s.q == t.p {
            return fold(s.q, s.p, t.q);
        }
        if (t.idx + 1) % t.count == s.idx && t.q == s.p {
            return fold(t.q, t.p, s.q);
        }
    }
    let (o1, o2, o3, o4) = (cross(s.p, s.q, t.p).signum(), cross(s.p, s.q, t.q).signum(), cross(t.p, t.q, s.p).signum(), cross(t.p, t.q, s.q).signum());
    (o1 * o2 < 0 && o3 * o4 < 0)
        || (o1 == 0 && within(s.p, s.q, t.p))
        || (o2 == 0 && within(s.p, s.q, t.q))
        || (o3 == 0 && within(t.p, t.q, s.p))
        || (o4 == 0 && within(t.p, t.q, s.q))
}

/// Which segments of an emitted outline may differ from those a check before found clean: the
/// segment from point `idx` of ring `ring` to the next. Pairs of two others are not compared.
pub(super) type Changed<'a> = &'a dyn Fn(u32, u32) -> bool;

/// Where a local check has every segment (P1b-O4c-b2): whether each stretch is a whole ring (else
/// its segments run between its points only), and the areas every segment that meets one is among
/// the stretches'. Only segments whose bounds meet are compared, so a check whose active segments
/// each lie inside an area has every segment it compares; one whose do not cannot be local.
pub(super) struct Cover<'a> {
    pub(super) whole: &'a [bool],
    pub(super) areas: &'a [GridRect],
}

/// The wanted cells that hold a moved end of a segment that clashes with another. Refused, before
/// the index is filled or any pair compared, over the budget's index entries or pairings.
///
/// A pair matters only when one of its segments has a moved end in a wanted cell, and, with
/// `changed`, when one of them is changed; so only the segments that meet the bounds of those
/// (the *active* ones) are indexed, and the work follows the active part of the outline.
pub(super) fn failing(
    emitted: &Emitted,
    size: CellSize,
    budget: &EdgeBudget,
    wanted: &dyn Fn(CellId) -> bool,
    changed: Option<Changed<'_>>,
) -> Result<BTreeSet<CellId>, BrushError> {
    match failing_in(emitted, size, budget, wanted, changed, None, &mut 0) {
        Ok(bad) => Ok(bad),
        Err(Stop::Refused(e)) => Err(e),
        Err(Stop::Whole(_) | Stop::Reaches(_)) => Err(BrushError::TooManyEdgePairs { cap: budget.max_pairs }),
    }
}

/// [`failing`] over stretches, with `cover` (a local check): `Stop::Reaches` with the active
/// segments that reach out of its area (`Stop::Whole` past [`MAX_REACHES`] of them). `segments`
/// counts the segments looked at.
pub(super) fn failing_in(
    emitted: &Emitted,
    size: CellSize,
    budget: &EdgeBudget,
    wanted: &dyn Fn(CellId) -> bool,
    changed: Option<Changed<'_>>,
    cover: Option<&Cover<'_>>,
    segments: &mut u64,
) -> Result<BTreeSet<CellId>, Stop> {
    let blamed = |s: &Seg| -> [Option<CellId>; 2] { [(s.p, s.p_moved), (s.q, s.q_moved)].map(|e| Some(size.cell_of(e.0)).filter(|&c| e.1 && wanted(c))) };
    let none = |b: &[Option<CellId>; 2]| b.iter().all(Option::is_none);
    // Every segment with its blamed cells and whether it is active.
    let mut segs: Vec<(Seg, [Option<CellId>; 2], bool)> = Vec::new();
    let mut reach: Option<GridRect> = None;
    let mut out_of_cover: Vec<GridRect> = Vec::new();
    for (ring, points) in (0u32..).zip(emitted) {
        // A stretch's segments run between its points; a whole ring's close.
        let whole = cover.is_none_or(|c| c.whole.get(ring as usize).copied().unwrap_or(false));
        let count = if whole { u32::try_from(points.len()).unwrap_or(u32::MAX) } else { u32::MAX };
        let n = if whole { points.len() } else { points.len().saturating_sub(1) };
        for (idx, (&(p, p_moved, _), &(q, q_moved, _))) in (0u32..).zip(points.iter().zip(points.iter().cycle().skip(1))).take(n) {
            *segments += 1;
            let s = Seg { p, q, ring, idx, count, p_moved, q_moved };
            let mine = blamed(&s);
            let active = match changed {
                Some(c) => c(ring, idx),
                None => !none(&mine),
            };
            if active {
                let b = GridRect::new(p, q);
                // A local check has every segment that meets an active one.
                let g = grow(b, 1);
                if cover.is_some_and(|c| !c.areas.iter().any(|a| a.contains(g.min()) && a.contains(g.max()))) {
                    if out_of_cover.len() >= MAX_REACHES {
                        return Err(Stop::Whole("a check reaches out of the stretches it has"));
                    }
                    out_of_cover.push(g);
                }
                reach = Some(reach.map_or(b, |r| r.union(b)));
            }
            segs.push((s, mine, active));
        }
    }
    if !out_of_cover.is_empty() {
        return Err(Stop::Reaches(out_of_cover));
    }
    let Some(reach) = reach.map(|r| grow(r, 1)) else { return Ok(BTreeSet::new()) };
    // The cells along the active segments, then each other segment in those of its cells that hold
    // one: a pair is compared only with an active segment in it, and two segments that clash share
    // a cell along both, so no cell without an active segment is needed (P1b-M1c: not the cells of
    // every segment within the active ones' union, which a dense coast near the pen fills). The
    // entries are counted as before, every segment within that union; the pairs, those compared.
    let cap = budget.max_index_entries;
    let mut buckets: BTreeMap<CellId, Vec<u32>> = BTreeMap::new();
    let mut entries = 0u64;
    for actives in [true, false] {
        for (i, (s, _, active)) in (0u32..).zip(&segs) {
            if *active != actives || !GridRect::new(s.p, s.q).intersects(&reach) {
                continue;
            }
            let cells = cells_along(size, s.p, s.q, cap.saturating_sub(entries)).ok_or(BrushError::TooManyEdgeCells { cap })?;
            entries = entries.saturating_add(cells.len() as u64);
            for cell in cells {
                if actives {
                    buckets.entry(cell).or_default().push(i);
                } else if let Some(list) = buckets.get_mut(&cell) {
                    list.push(i);
                }
            }
        }
    }
    let pairs = buckets.values().map(|l| l.len() as u64).fold(0u64, |sum, n| sum.saturating_add(n.saturating_mul(n.saturating_sub(1)) / 2));
    if pairs > budget.max_pairs {
        return Err(BrushError::TooManyEdgePairs { cap: budget.max_pairs }.into());
    }
    let mut bad = BTreeSet::new();
    for list in buckets.values() {
        for (n, &i) in list.iter().enumerate() {
            let Some((s, mine, s_active)) = segs.get(i as usize) else { continue };
            for &j in list.iter().skip(n + 1) {
                let Some((t, theirs, t_active)) = segs.get(j as usize) else { continue };
                if !(s_active | t_active) || (none(mine) && none(theirs)) || !clash(s, t) {
                    continue;
                }
                bad.extend(mine.iter().chain(theirs).flatten().copied());
            }
        }
    }
    Ok(bad)
}

/// Whether `p` is inside the closed ring through `points` (crossing number, exact); `None` on it.
fn holds(points: impl Iterator<Item = GridPoint> + Clone, p: GridPoint) -> Option<bool> {
    let mut inside = false;
    for (a, b) in points.clone().zip(points.cycle().skip(1)) {
        inside ^= toggle(a, b, p)?;
    }
    Some(inside)
}

/// The edge `a → b`'s part in [`holds`]: whether it crosses the ray from `p` along `+x`; `None`
/// when `p` lies on it. An edge whose bounds lie wholly above or below `p`'s row, or left of `p`,
/// gives `Some(false)`.
pub(super) fn toggle(a: GridPoint, b: GridPoint, p: GridPoint) -> Option<bool> {
    let side = cross(a, b, p);
    if side == 0 && within(a, b, p) {
        return None;
    }
    Some((a.y > p.y) != (b.y > p.y) && (side > 0) == (b.y > a.y))
}

/// Why a local derivation stops (P1b-O4c-b2): refused (as a whole one would be), or unable to
/// show what it does not read is as before, so the derivation goes through the whole outline.
#[derive(Debug)]
pub(super) enum Stop {
    Refused(BrushError),
    Whole(&'static str),
    /// A local check's active segments reach out of the covered area: their bounds, grown as the
    /// check needs them (at most [`MAX_REACHES`]). The derivation can cover them and try again.
    Reaches(Vec<GridRect>),
}

/// The most segments a local check names that reach out of its covered area; past it, the
/// derivation goes whole.
pub(super) const MAX_REACHES: usize = 64;

impl From<BrushError> for Stop {
    fn from(e: BrushError) -> Self {
        Stop::Refused(e)
    }
}

/// How [`settle`] gives a ring back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Given {
    /// Its detail: the canonical ring of its last emitted points, in the stored ring's order (from
    /// its first sample, not rotated), each point with the index of the first sample that made it.
    Detailed(Vec<(GridPoint, u32)>),
    /// The stored ring: its emission stood for the whole ring, or the whole outline went back.
    Stored,
    /// The stored ring, because its detail was not a ring turned the stored way
    /// ([`EdgeStats::rings_kept`]).
    Kept,
}

impl Given {
    /// The points given back for a ring stored as `stored`, as `geom` holds a ring (tests).
    #[cfg(test)]
    pub(super) fn ring(&self, stored: &Ring) -> Option<Ring> {
        match self {
            Given::Detailed(points) => Ring::new(points.iter().map(|p| p.0), &Limits::default()).ok(),
            Given::Stored | Given::Kept => Some(stored.clone()),
        }
    }
}

/// `(a − o) × (b − o)` in exact integer arithmetic, as `geom` takes it.
pub(super) fn turn(o: GridPoint, a: GridPoint, b: GridPoint) -> i128 {
    let (ax, ay) = (i128::from(a.x) - i128::from(o.x), i128::from(a.y) - i128::from(o.y));
    let (bx, by) = (i128::from(b.x) - i128::from(o.x), i128::from(b.y) - i128::from(o.y));
    ax * by - ay * bx
}

/// `geom`'s cleaning of a loop (`Ring::new`, B.6 "Order"), keeping each point's tag: repeated points
/// (the first of a run kept, and a closing repeat of the first dropped) and points on the straight
/// line through their neighbours removed, all of them in one pass, until none is left. The same
/// points `Ring::new` keeps, in the order given (it then rotates them).
pub(super) fn clean<T: Copy>(mut points: Vec<(GridPoint, T)>) -> Vec<(GridPoint, T)> {
    loop {
        points.dedup_by(|a, b| a.0 == b.0);
        while points.len() > 1 && points.first().map(|p| p.0) == points.last().map(|p| p.0) {
            points.pop();
        }
        let n = points.len();
        if n < 3 {
            return points;
        }
        let at = |i: usize| points.get(i % n).map_or(GridPoint::default(), |p| p.0);
        let keep: Vec<bool> = (0..n).map(|i| turn(at(i + n - 1), at(i), at(i + 1)) != 0).collect();
        if keep.iter().all(|&k| k) {
            return points;
        }
        let mut keep = keep.into_iter();
        points.retain(|_| keep.next().unwrap_or(true));
    }
}

/// Twice the signed area of the loop through `points`, as `geom` sums it.
pub(super) fn twice_area<T>(points: &[(GridPoint, T)]) -> i128 {
    let n = points.len();
    (0..n)
        .map(|i| {
            let (Some(p), Some(q)) = (points.get(i), points.get((i + 1) % n.max(1))) else { return 0 };
            i128::from(q.0.x) * i128::from(p.0.y) - i128::from(p.0.x) * i128::from(q.0.y)
        })
        .sum()
}

/// What a ring's last emitted points give back (see [`settle`]): its detail when they are a ring
/// within `limits` turned as the stored ring is (`Ring::new`'s refusals: a point outside the
/// limits, fewer than three points once cleaned, no area), and `None` when the ring must be given
/// back as stored. Points that stand for the whole stored ring (an emission of fewer than three
/// points) give the stored ring back as its detail.
pub(super) fn given(points: &[(GridPoint, bool, u32)], stored: Winding, limits: &Limits) -> Option<Given> {
    if points.iter().any(|p| p.0.check(limits).is_err()) {
        return None;
    }
    if points.first().is_some_and(|p| p.2 == WHOLE_RING) {
        return Some(Given::Stored);
    }
    let cleaned = clean(points.iter().map(|p| (p.0, p.2)).collect());
    let area = twice_area(&cleaned);
    let winding = if area > 0 { fantasymapcraft_geom::Winding::CounterClockwise } else { fantasymapcraft_geom::Winding::Clockwise };
    (cleaned.len() >= 3 && area != 0 && winding == stored).then_some(Given::Detailed(cleaned))
}

/// A stored ring's points as an emission that stands for the whole ring.
pub(super) fn stored_points(stored: &Ring) -> Vec<(GridPoint, bool, u32)> {
    stored.points().iter().map(|&p| (p, false, WHOLE_RING)).collect()
}

pub(super) fn stored_rings(geometry: &Geometry<'_>) -> Vec<Given> {
    geometry.rings.iter().map(|_| Given::Stored).collect()
}

/// What a derivation may take as checked by the one before it (whose cache it reuses, which gave
/// back its detail): where the samples can differ from that one's, and the stored rings it gave
/// back as stored (see [`settle`]).
pub(super) struct Prior<'a> {
    /// The stored positions of the samples that can differ: [`edge_influence`] of each area of
    /// the change.
    pub(super) influence: Areas,
    /// The stored rings the derivation before gave back as stored, sorted.
    pub(super) kept: &'a [Arc<Ring>],
}

/// How a ring given back may differ from the same ring given back before (see [`settle`]).
pub(super) enum RingChange {
    /// Not at all: given back as the same stored ring both times.
    None,
    /// Anywhere: given back as stored one time and detailed the other.
    Whole,
    /// Where its samples can differ: a running count of the samples inside the influence.
    Samples(Vec<u32>),
}

impl RingChange {
    /// Whether the segment from the point of sample `a` to that of sample `b` (the next point; a
    /// segment wraps when `b < a`) may differ.
    pub(super) fn segment(&self, a: u32, b: u32) -> bool {
        let RingChange::Samples(count) = self else { return matches!(self, RingChange::Whole) };
        let total = count.last().copied().unwrap_or(0);
        let upto = |i: u32| count.get(i as usize).copied().unwrap_or(total);
        if a == WHOLE_RING || b == WHOLE_RING {
            return total > 0;
        }
        if a <= b { upto(b + 1) > upto(a) } else { total - upto(a) + upto(b + 1) > 0 }
    }
}

/// The change of a ring whose samples can differ only inside `influence`: a running count of the
/// samples inside it (each area grown by a quantum) that may emit otherwise. `still` says, for a
/// local derivation, which samples have no displacement and had none before: whatever the
/// factors, such a sample emits its stored vertex, or nothing, as before (P1b-M1c: a smooth edge's
/// long straight segment near the change is as before, and is not checked along its length).
pub(super) fn samples_in(samples: &[Sample], influence: &Areas, still: &[bool]) -> RingChange {
    let mut count = Vec::with_capacity(samples.len() + 1);
    let mut n = 0u32;
    count.push(0);
    let grown = influence.grown(1);
    for (i, s) in samples.iter().enumerate() {
        let p = GridPoint::new(s.pos[0].floor() as i64, s.pos[1].floor() as i64);
        n += u32::from(grown.contains(p) && !still.get(i).copied().unwrap_or(false));
        count.push(n);
    }
    RingChange::Samples(count)
}

/// Whether every ring of `returned` is nested as its stored ring is: its first point is inside
/// the same rings. Only the rings with a stored piece in the cells around the stored first point
/// are asked: a displacement is under `2 · top` quanta and a cell is at least sixteen amplitudes
/// wide, so the boundary of a ring further away, stored or returned, comes nowhere near the path
/// of the point, and cannot have passed over it. A first point that went further than that is
/// taken as a failure.
///
/// With `changes` (a [`Prior`] that passed this check), a ring is asked only when its first point
/// or a ring asked about it may have moved: when it, or a ring near it, changed whole, or the
/// cells around its first point meet `influence`. Elsewhere both its first point and the rings
/// near it are as before; a ring that changed only inside the influence, away from the point,
/// cannot have passed over it (the rings are simple, and differ only where they changed).
fn nesting_kept(
    geometry: &Geometry<'_>,
    returned: &Emitted,
    top: f64,
    budget: &EdgeBudget,
    changes: Option<(&[RingChange], &Areas)>,
) -> Result<bool, BrushError> {
    let work = Work::new(budget.max_pairs);
    let reach = canon::to_grid((2.0 * top).ceil()).unwrap_or(i64::MAX).saturating_add(2);
    let side = geometry.size.side();
    for (i, (data, points)) in geometry.rings.iter().zip(returned).enumerate() {
        let Some(stored) = &data.stored else { continue };
        let (Some(&was), Some(&(now, _, _))) = (stored.points().first(), points.first()) else { continue };
        if !grow(GridRect::new(was, was), reach).contains(now) {
            return Ok(false);
        }
        let cell = geometry.size.cell_of(was);
        let block = widen(CellRange { min: cell, max: cell }, 1);
        let near: BTreeSet<u32> = block.iter().filter_map(|c| geometry.index.get(&c)).flatten().map(|entry| entry.ring).collect();
        if let Some((changes, influence)) = changes {
            let whole = |k: usize| matches!(changes.get(k), Some(RingChange::Whole));
            let area = GridRect::new(
                GridPoint::new(block.min.x.saturating_mul(side), block.min.y.saturating_mul(side)),
                GridPoint::new(block.max.x.saturating_add(1).saturating_mul(side), block.max.y.saturating_add(1).saturating_mul(side)),
            );
            if !whole(i) && !near.iter().any(|&j| whole(j as usize)) && !influence.intersects(&area) {
                continue;
            }
        }
        for j in near.into_iter().map(|j| j as usize).filter(|&j| j != i) {
            let (Some(other), Some(other_now)) = (geometry.rings.get(j).and_then(|r| r.stored.as_ref()), returned.get(j)) else { continue };
            if !work.take(other.points().len().saturating_add(other_now.len())) {
                work.check()?;
            }
            if holds(other.points().iter().copied(), was) != holds(other_now.iter().map(|p| p.0), now) {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

/// The rings to give back for the last displaced outline: each ring detailed, or as stored when
/// its detailed form is not a ring turned the stored way; then all of them checked as they are
/// given back, and the stored outline whole when that check fails (see the [module](super) docs).
/// Also the stored rings given back as stored, sorted, for the cache.
///
/// **Local check.** With a [`Prior`], whose rings were all found clean, only the segments that may
/// differ from its rings are compared with the others: a segment whose samples (from its first
/// point's to its second's) include one inside the influence, and every segment of a ring given
/// back as stored one time and detailed the other. A ring not given back as stored before whose
/// bounds meet one that was counts as such (it may be what that ring became). Two segments that
/// are both as before were compared before and did not clash, so the cells found are those a
/// whole check finds, and the result is the same.
pub(super) fn settle(
    geometry: &Geometry<'_>,
    last: Emitted,
    top: f64,
    limits: &Limits,
    budget: &EdgeBudget,
    stats: &mut EdgeStats,
    prior: Option<&Prior<'_>>,
) -> Result<(Vec<Given>, Vec<Arc<Ring>>), BrushError> {
    let mut rings = Vec::with_capacity(geometry.rings.len());
    let mut returned: Emitted = Vec::with_capacity(geometry.rings.len());
    let mut kept: Vec<Arc<Ring>> = Vec::new();
    let mut changes: Vec<RingChange> = Vec::with_capacity(geometry.rings.len());
    for (data, points) in geometry.rings.iter().zip(last) {
        let Some(stored) = &data.stored else { continue };
        let detailed = given(&points, stored.winding(), limits);
        let now_kept = detailed.is_none();
        if let Some(detailed) = detailed {
            returned.push(points);
            rings.push(detailed);
        } else {
            stats.rings_kept += 1;
            kept.push(Arc::new(Ring::clone(stored)));
            returned.push(stored_points(stored));
            rings.push(Given::Kept);
        }
        if let Some(prior) = prior {
            let was_kept = prior.kept.binary_search_by(|k| (**k).cmp(&**stored)).is_ok();
            let bounds = stored.bounds();
            let became = !was_kept && prior.kept.iter().any(|k| k.bounds().intersects(&bounds));
            changes.push(match (now_kept, was_kept) {
                (true, true) => RingChange::None,
                (true, false) | (false, true) => RingChange::Whole,
                (false, false) if became => RingChange::Whole,
                (false, false) => samples_in(&data.samples, &prior.influence, &[]),
            });
        }
    }
    kept.sort();
    let changed = |ring: u32, idx: u32| -> bool {
        let (Some(change), Some(points)) = (changes.get(ring as usize), returned.get(ring as usize)) else { return true };
        let (Some(a), Some(b)) = (points.get(idx as usize), points.get((idx as usize + 1) % points.len().max(1))) else { return true };
        change.segment(a.2, b.2)
    };
    let local = prior.is_some();
    stats.unresolved_cells = failing(&returned, geometry.size, budget, &|_| true, local.then_some(&changed as Changed<'_>))?.len() as u64;
    let nesting = nesting_kept(geometry, &returned, top, budget, prior.map(|p| (changes.as_slice(), &p.influence)))?;
    if stats.unresolved_cells > 0 || !nesting {
        stats.stored_fallback = true;
        return Ok((stored_rings(geometry), kept));
    }
    Ok((rings, kept))
}

/// The blended factor field of the cell factors.
pub(super) struct Field<'a> {
    size: CellSize,
    halvings: &'a CellMap,
    zeroed: &'a CellSet,
    /// The corners of the cell asked last (samples along a ring keep to a cell for a while).
    memo: Cell<Option<(CellId, [f64; 4])>>,
}

impl<'a> Field<'a> {
    pub(super) fn new(size: CellSize, halvings: &'a CellMap, zeroed: &'a CellSet) -> Self {
        Field { size, halvings, zeroed, memo: Cell::new(None) }
    }

    fn cell(&self, x: i64, y: i64) -> f64 {
        let c = CellId { x, y };
        if self.zeroed.0.get(c).is_some() {
            return 0.0;
        }
        match self.halvings.get(c) {
            None => 1.0,
            Some(h) if h > MAX_HALVINGS => 0.0,
            Some(h) => 1.0 / f64::from(1u32 << h),
        }
    }

    /// The corner at the low end of cell `(x, y)`: the smallest factor of the four cells around it.
    pub(super) fn corner(&self, x: i64, y: i64) -> f64 {
        self.cell(x - 1, y - 1).min(self.cell(x, y - 1)).min(self.cell(x - 1, y)).min(self.cell(x, y))
    }

    pub(super) fn at(&self, pos: [f64; 2]) -> f64 {
        if self.halvings.is_empty() && self.zeroed.0.is_empty() {
            return 1.0;
        }
        let c = cell_of(self.size, pos);
        let k = match self.memo.get() {
            Some((m, k)) if m == c => k,
            _ => {
                let k = [self.corner(c.x, c.y), self.corner(c.x + 1, c.y), self.corner(c.x, c.y + 1), self.corner(c.x + 1, c.y + 1)];
                self.memo.set(Some((c, k)));
                k
            }
        };
        let side = self.size.side() as f64;
        let (fx, fy) = ((pos[0] - c.x as f64 * side) / side, (pos[1] - c.y as f64 * side) / side);
        let low = k[0] + fx * (k[1] - k[0]);
        let high = k[2] + fx * (k[3] - k[2]);
        (low + fy * (high - low)).clamp(0.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// P1b-M1c: `failing` finds exactly the clashes a comparison of every pair finds (a pair with
    /// an active segment and a clash blames the moved ends in wanted cells), with the segments
    /// indexed only in the cells of active ones. Seeded outlines dense in clashes, a third of their
    /// ends moved, half of the cells wanted; with `changed` and without.
    #[test]
    fn the_clashes_found_are_those_of_every_pair() {
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let mut next = move |n: u64| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) % n
        };
        let size = CellSize::new(8).unwrap();
        let budget = EdgeBudget::default();
        let mut found = 0usize;
        for case in 0..64 {
            let emitted: Emitted = (0..1 + next(4))
                .map(|_| {
                    let (cx, cy) = (next(8192) as i64, next(8192) as i64);
                    (0..3 + next(30)).map(|i| (GridPoint::new(cx + next(1500) as i64, cy + next(1500) as i64), next(3) == 0, i as u32)).collect()
                })
                .collect();
            let wanted = |c: CellId| (c.x + c.y).rem_euclid(2) == 0;
            let active_set: BTreeSet<(u32, u32)> =
                (0..emitted.len() as u32).flat_map(|r| (0..40u32).map(move |i| (r, i))).filter(|&(r, i)| (r * 7 + i * 13 + case) % 5 == 0).collect();
            let changed = |r: u32, i: u32| active_set.contains(&(r, i));
            for with_changed in [false, true] {
                // Every pair, compared.
                let blamed =
                    |s: &Seg| -> [Option<CellId>; 2] { [(s.p, s.p_moved), (s.q, s.q_moved)].map(|e| Some(size.cell_of(e.0)).filter(|&c| e.1 && wanted(c))) };
                let mut segs = Vec::new();
                for (ring, points) in (0u32..).zip(&emitted) {
                    let count = points.len() as u32;
                    for (idx, (a, b)) in (0u32..).zip(points.iter().zip(points.iter().cycle().skip(1))) {
                        let s = Seg { p: a.0, q: b.0, ring, idx, count, p_moved: a.1, q_moved: b.1 };
                        let mine = blamed(&s);
                        let active = if with_changed { changed(ring, idx) } else { mine.iter().any(Option::is_some) };
                        segs.push((s, mine, active));
                    }
                }
                let mut want = BTreeSet::new();
                for (n, (s, mine, sa)) in segs.iter().enumerate() {
                    for (t, theirs, ta) in segs.iter().skip(n + 1) {
                        if (*sa || *ta) && mine.iter().chain(theirs).any(Option::is_some) && clash(s, t) {
                            want.extend(mine.iter().chain(theirs).flatten().copied());
                        }
                    }
                }
                let got = failing(&emitted, size, &budget, &wanted, with_changed.then_some(&changed as Changed<'_>)).unwrap();
                assert_eq!(got, want, "case {case}, with changed {with_changed}");
                found += want.len();
            }
        }
        assert!(found > 100, "the cases clash too little to test the index: {found}");
    }
}
