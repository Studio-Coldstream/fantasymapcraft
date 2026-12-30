//! The local nesting check.

use super::tree::{RAY_READS, by_first_ray, cells_along_meets, ray_parity};
use super::*;

/// What the local nesting check reads: the rings, the stretches (by ring), what each gives back,
/// the forms now (and before, `old_form`), the worked chunks, the rings that changed whole, the
/// influence, the largest amplitude and the owners' slots.
pub(super) struct Nest<'a, 'g> {
    pub(super) rings: &'a [NewRing<'g>],
    pub(super) geometry: &'a Geometry<'g>,
    pub(super) of_ring: &'a [Vec<usize>],
    pub(super) returned: &'a Emitted,
    pub(super) forms: &'a [Option<Form>],
    pub(super) old_form: &'a dyn Fn(&NewRing<'_>) -> Option<Form>,
    pub(super) worked: &'a [BTreeSet<usize>],
    pub(super) whole_changed: &'a [usize],
    pub(super) influence: &'a Areas,
    pub(super) top: f64,
    pub(super) slots: &'a Slots,
}

/// The local nesting check (see the [module](self) docs and [`super::check`]'s `nesting_kept`):
/// `Stop::Whole` when it fails, as the derivation then gives the stored outline back.
pub(super) fn nesting(nest: &Nest<'_, '_>, nodes: &mut u64) -> Result<(), Stop> {
    let Nest { rings, geometry, of_ring, returned, forms, old_form, worked, whole_changed, influence, top, slots } = *nest;
    let size = geometry.size;
    let side = size.side();
    let reach = canon::to_grid((2.0 * top).ceil()).unwrap_or(i64::MAX).saturating_add(2);
    let form_of = |k: usize| forms.get(k).copied().flatten().or_else(|| rings.get(k).and_then(old_form)).unwrap_or(Form::Stored);
    let block_of = |p: GridPoint| {
        let c = size.cell_of(p);
        CellRange { min: CellId { x: c.x - 1, y: c.y - 1 }, max: CellId { x: c.x + 1, y: c.y + 1 } }
    };
    let area_of = |b: CellRange| {
        GridRect::new(
            GridPoint::new(b.min.x.saturating_mul(side), b.min.y.saturating_mul(side)),
            GridPoint::new(b.max.x.saturating_add(1).saturating_mul(side), b.max.y.saturating_add(1).saturating_mul(side)),
        )
    };
    let whole_bounds: Vec<GridRect> = whole_changed.iter().filter_map(|&k| rings.get(k)).map(|nr| grow(nr.tree().sum().bounds.rect(), 1)).collect();
    for (i, nr) in rings.iter().enumerate() {
        let was = nr.first();
        let block = block_of(was);
        let area = area_of(block);
        let asked = influence.intersects(&area)
            || worked.get(i).is_some_and(|w| w.contains(&0))
            || whole_changed.contains(&i)
            || whole_bounds.iter().any(|b| b.intersects(&area));
        if !asked {
            continue;
        }
        // Its returned first point: the emitted point of its first sample.
        let now = if matches!(form_of(i), Form::Detailed { .. }) {
            let mut now = None;
            for &si in of_ring.get(i).map_or(&[][..], Vec::as_slice) {
                let (Some(st), Some(pts)) = (geometry.rings.get(si), returned.get(si)) else { continue };
                if let Some(c) = st.chunks.iter().find(|c| c.index == 0) {
                    let s = c.samples.start as u32;
                    now = pts.iter().find(|p| p.2 == s).map(|p| p.0);
                }
            }
            now.ok_or(Stop::Whole("a ring's first point is not among its stretches"))?
        } else {
            was
        };
        if !grow(GridRect::new(was, was), reach).contains(now) {
            return Err(Stop::Whole("the nesting check failed"));
        }
        // The rings with a stored piece in the block: the index's (`cells_along`), found down the
        // stored outline's trees.
        let mut near: BTreeSet<usize> = BTreeSet::new();
        for (j, other) in rings.iter().enumerate() {
            if !grow(other.tree().sum().bounds.rect(), 1).intersects(&area) {
                continue;
            }
            let mut found = Vec::new();
            chunks_meeting(other.tree(), other.first(), area, 1, nodes, &mut found);
            let n = other.count();
            for c in found {
                let Some((chunk, _)) = chunk_at(other.tree(), c, nodes) else { continue };
                let next = if c + 1 < n {
                    chunk_at(other.tree(), c + 1, nodes).and_then(|d| d.0.points().first().copied()).unwrap_or(other.first())
                } else {
                    other.first()
                };
                let mut pieces = Vec::new();
                chunk_pieces(&chunk, next, slots, &mut pieces);
                if pieces.iter().any(|p| cells_along_meets(size, p.a, p.b, &block)) {
                    near.insert(j);
                    break;
                }
            }
        }
        for j in near.into_iter().filter(|&j| j != i) {
            let Some(other) = rings.get(j) else { continue };
            let stored = inside_stored(other, was, nodes)?;
            let now_in = if matches!(form_of(j), Form::Detailed { .. }) {
                inside_detailed(other, of_ring.get(j).map_or(&[][..], Vec::as_slice), geometry, returned, now, nodes)?
            } else {
                inside_stored(other, now, nodes)?
            };
            if stored != now_in {
                return Err(Stop::Whole("the nesting check failed"));
            }
        }
    }
    Ok(())
}

/// Whether `p` is inside ring `nr` as it is given back with its detail, read in stretches `sts`:
/// the ray counted over the stored ring's edges outside the stretches and the emitted ones in them
/// (with the edges that join the two). `None` when `p` lies on one.
pub(super) fn inside_detailed(
    nr: &NewRing<'_>,
    sts: &[usize],
    geometry: &Geometry<'_>,
    returned: &Emitted,
    p: GridPoint,
    nodes: &mut u64,
) -> Result<Option<bool>, Stop> {
    let n = nr.count();
    let mut spans: Vec<Span> = Vec::new();
    // The emitted edges in the stretches, with the joins to the stored ring around them.
    let mut edges: Vec<(GridPoint, GridPoint)> = Vec::new();
    for &si in sts {
        let (Some(st), Some(pts)) = (geometry.rings.get(si), returned.get(si)) else { continue };
        if st.whole() {
            let ring = pts.iter().map(|q| q.0);
            let mut inside = false;
            for (a, b) in ring.clone().zip(ring.cycle().skip(1)) {
                match toggle(a, b, p) {
                    Some(t) => inside ^= t,
                    None => return Ok(None),
                }
            }
            return Ok(Some(inside));
        }
        let (Some(c0), Some(cl)) = (st.chunks.first(), st.chunks.last()) else { continue };
        spans.push(Span { lo: c0.index, len: st.chunks.len() });
        // The joins: from the stored point before the stretch to its first emitted point, and from
        // its last emitted point to the vertex after it.
        let before = chunk_at(nr.tree(), (c0.index + n - 1) % n, nodes).and_then(|c| c.0.points().last().copied()).ok_or(Stop::Whole("a chunk is missing"))?;
        let h: Vec<GridPoint> = std::iter::once(before).chain(pts.iter().map(|q| q.0)).chain(std::iter::once(cl.next)).collect();
        edges.extend(h.windows(2).filter_map(|w| Some((*w.first()?, *w.get(1)?))));
    }
    let skip = |j: usize| (spans.iter().any(|s| s.holds(j, n)), spans.iter().any(|s| s.lo == (j + 1) % n));
    // The first ray that reads near the point: its crossings of the stored edges left and of the
    // emitted ones.
    by_first_ray(p, nr.tree().sum().bounds.rect(), |ray| {
        let stored = ray_parity(nr.tree(), nr.first(), p, ray, &skip, RAY_READS, nodes)?;
        let mut odd = false;
        for &(a, b) in &edges {
            match toggle(ray.turn(a), ray.turn(b), ray.turn(p)) {
                Some(t) => odd ^= t,
                None => return Ok(None),
            }
        }
        Ok(stored.map(|o| o ^ odd))
    })
    .ok_or(Stop::Whole("the nesting check reads too far"))
}

/// Whether `p` is inside the stored ring `nr`, by the first ray that reads near it; `None` when
/// `p` lies on it, `Stop::Whole` when every ray reads too far.
fn inside_stored(nr: &NewRing<'_>, p: GridPoint, nodes: &mut u64) -> Result<Option<bool>, Stop> {
    by_first_ray(p, nr.tree().sum().bounds.rect(), |ray| ray_parity(nr.tree(), nr.first(), p, ray, &|_| (false, false), RAY_READS, nodes))
        .ok_or(Stop::Whole("the nesting check reads too far"))
}
