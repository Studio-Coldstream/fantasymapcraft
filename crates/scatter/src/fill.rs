//! A fill area's instances (see the crate docs for the four steps and why each stays local).

use std::collections::BTreeMap;

use fantasymapcraft_base::parallel;
use fantasymapcraft_base::{Limits, Mu, Parallel};
use fantasymapcraft_doc::object::SCALE_ONE;
use fantasymapcraft_doc::{FillArea, SlotKey, Xform};
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon, Ring};

use crate::hash::{Stream, below, unit, word};
use crate::shape::{Edges, Hulls};
use crate::{DARTS, FALLOFF_SPACINGS, MAX_FOOTPRINT_SPACINGS, Mask, Params, Placed, ROUNDS, RawParams, Report, ScatterBudget, ScatterError, Scattered, Stand};

/// A candidate that may stand: where, its priority, its dart.
#[derive(Clone, Copy, Debug)]
struct Cand {
    at: GridPoint,
    priority: u64,
    dart: u32,
}

/// A candidate's place in the grid: row, cell in the row, dart in the cell.
type Where = (usize, usize, usize);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Undecided,
    In,
    Out,
}

/// The shapes of a mask as closed loops: the land to keep to, and each shape to keep off.
#[derive(Clone, Copy)]
pub(crate) struct Loops<'a> {
    pub(crate) land: Option<&'a [&'a [GridPoint]]>,
    pub(crate) avoid: &'a [Vec<&'a [GridPoint]>],
    pub(crate) stands: &'a [Stand],
    /// Whether the land is to be kept to.
    pub(crate) keep_on_land: bool,
}

/// The shapes a fill reads, indexed for its window.
pub(crate) struct Ground<'a> {
    pub(crate) land: Option<Edges>,
    pub(crate) avoid: Vec<Edges>,
    among: Among,
    hulls: Hulls<'a>,
}

/// The points of [`Stand::Among`], bucketed by cells of the side their own distance takes ([`side_of`]), so a far-reaching
/// one makes no larger cells for the others.
struct Among(BTreeMap<i64, Cells>);

/// Points and their distances, by cell.
type Cells = BTreeMap<(i64, i64), Vec<(GridPoint, i64)>>;

/// The side of the cells a [`Stand::Among`] of distance `by` is bucketed in: the least power of two not under it.
fn side_of(by: i64) -> i64 {
    by.clamp(1, 1 << 61).unsigned_abs().next_power_of_two() as i64
}

impl Stand {
    /// The most lattice cells of `within`, at `spacing` quanta, whose instances are compared with this one: what a caller
    /// charges for it, an instance or a few to a cell. None for ground, which is charged by its points.
    pub fn compared(&self, within: GridRect, spacing: i64) -> u64 {
        let Stand::Among { at, by } = self else { return 0 };
        let (side, s) = (side_of(*by), spacing.max(1));
        let across = |c: i64, lo: i64, hi: i64| {
            let first = c.div_euclid(side).saturating_sub(1).saturating_mul(side);
            let (lo, hi) = (lo.max(first), hi.min(first.saturating_add(side.saturating_mul(3)).saturating_sub(1)));
            if lo > hi { 0 } else { (hi.div_euclid(s) - lo.div_euclid(s) + 1).unsigned_abs() }
        };
        across(at.x, within.min().x, within.max().x).saturating_mul(across(at.y, within.min().y, within.max().y))
    }
}

impl Among {
    fn new(stands: &[Stand]) -> Among {
        let mut sides: BTreeMap<i64, Cells> = BTreeMap::new();
        for s in stands {
            if let Stand::Among { at, by } = s {
                let side = side_of(*by);
                sides.entry(side).or_default().entry((at.x.div_euclid(side), at.y.div_euclid(side))).or_default().push((*at, *by));
            }
        }
        Among(sides)
    }

    /// Those `p` is compared with: every one it can be nearer to than its distance.
    fn beside(&self, p: GridPoint) -> impl Iterator<Item = &(GridPoint, i64)> {
        self.0.iter().flat_map(move |(side, cells)| {
            let (cx, cy) = (p.x.div_euclid(*side), p.y.div_euclid(*side));
            (cx - 1..=cx + 1).flat_map(move |x| (cy - 1..=cy + 1).filter_map(move |y| cells.get(&(x, y)))).flatten()
        })
    }

    /// Whether `p` is nearer to one of them than its distance.
    fn takes(&self, p: GridPoint) -> bool {
        self.beside(p).any(|&(at, by)| {
            let (dx, dy) = (i128::from(p.x) - i128::from(at.x), i128::from(p.y) - i128::from(at.y));
            dx * dx + dy * dy < i128::from(by) * i128::from(by)
        })
    }
}

impl<'a> Ground<'a> {
    /// The mask's shapes near `window` (grown by `reach`), checked against the budget.
    pub(crate) fn new(
        mask: &Mask<'a>,
        keep_on_land: bool,
        window: GridRect,
        reach: f64,
        band: i64,
        max_rows: u64,
        budget: &ScatterBudget,
    ) -> Result<Self, ScatterError> {
        fn rings(m: &MultiPolygon) -> Vec<&[GridPoint]> {
            m.rings().map(Ring::points).collect()
        }
        let land = mask.land.map(rings);
        let avoid: Vec<Vec<&[GridPoint]>> = mask.avoid.iter().map(rings).collect();
        Self::of_loops(Loops { land: land.as_deref(), avoid: &avoid, stands: mask.stands, keep_on_land }, mask.hulls, window, reach, band, max_rows, budget)
    }

    /// [`Ground::new`] of shapes given as closed loops, each shape read by its loops' non-zero
    /// winding: a region's rings, or a shape read for a window ([`crate::Clip`]).
    pub(crate) fn of_loops(
        shapes: Loops<'_>,
        hulls: &'a [Vec<GridPoint>],
        window: GridRect,
        reach: f64,
        band: i64,
        max_rows: u64,
        budget: &ScatterBudget,
    ) -> Result<Self, ScatterError> {
        let Loops { land, avoid, stands, keep_on_land } = shapes;
        if keep_on_land && land.is_none() {
            return Err(ScatterError::NoLand);
        }
        let land = land.filter(|_| keep_on_land);
        let count = |l: &[&[GridPoint]]| l.iter().map(|r| r.len()).sum::<usize>();
        // The ground of the symbols others placed is one more shape to keep off.
        let taken = stands.iter().filter_map(|s| match s {
            Stand::Ground(points) => Some(points.as_slice()),
            Stand::Among { .. } => None,
        });
        let taken: Vec<&[GridPoint]> = taken.collect();
        let got = land.map_or(0, count) + avoid.iter().map(|a| count(a)).sum::<usize>() + count(&taken) + (stands.len() - taken.len());
        if got > budget.mask_vertices() {
            return Err(ScatterError::TooManyVertices { got, max: budget.mask_vertices() });
        }
        // Not united, they have many times the points of what they cover.
        let needed = hulls.iter().map(Vec::len).sum::<usize>() as u64;
        if needed > budget.inserts() {
            return Err(ScatterError::ShapeTooComplex { needed, max: budget.inserts() });
        }
        // `reach` is at most a few spacings, each at most 2³⁰ quanta.
        let r = reach.ceil() as i64 + 1;
        let grown = GridRect::new(
            GridPoint::new(window.min().x.saturating_sub(r), window.min().y.saturating_sub(r)),
            GridPoint::new(window.max().x.saturating_add(r), window.max().y.saturating_add(r)),
        );
        let index = |m: &[&[GridPoint]]| Edges::of_loops(m.iter().copied(), grown, band, max_rows, budget.inserts());
        let land = match land {
            Some(l) => Some(index(l)?),
            None => None,
        };
        let avoid = avoid.iter().map(Vec::as_slice).chain((!taken.is_empty()).then_some(&taken[..])).map(index).collect::<Result<Vec<_>, _>>()?;
        Ok(Ground { land, avoid, among: Among::new(stands), hulls: Hulls::new(hulls, window) })
    }

    /// Whether a footprint of radius `r` quanta at `p` lies wholly on the land (if kept to it)
    /// and wholly off every shape to avoid.
    pub(crate) fn allows(&self, p: GridPoint, r: f64) -> bool {
        let clear = |e: &Edges| r <= 0.0 || e.distance_within(p, r) >= r;
        !self.hulls.hold(p) && self.land.as_ref().is_none_or(|l| l.inside(p) && clear(l)) && self.avoid.iter().all(|a| !a.inside(p) && clear(a))
    }

    /// Whether a symbol others placed takes the instance at `p` ([`Stand::Among`]).
    pub(crate) fn takes(&self, p: GridPoint) -> bool {
        self.among.takes(p)
    }
}

/// What each shape of a mask is, for [`fill_told`]: marks of the caller's, one bit or more of a word each, in the order of the mask's shapes.
#[derive(Clone, Copy, Debug)]
pub struct Told<'a> {
    pub land: u64,
    pub avoid: &'a [u64],
    pub stands: &'a [u64],
    pub hulls: &'a [u64],
}

/// The shapes of a mask with their marks, to say of a place which of them keep a symbol from it.
pub(crate) struct Marks<'a> {
    told: Told<'a>,
    /// The symbols others placed, those of one mark together.
    stands: Vec<(u64, Option<Edges>, Among)>,
}

impl<'a> Marks<'a> {
    fn new(told: Told<'a>, stands: &[Stand], window: GridRect, (reach, band): (f64, i64), max_rows: u64, budget: &ScatterBudget) -> Result<Self, ScatterError> {
        let mut by: BTreeMap<u64, Vec<Stand>> = BTreeMap::new();
        for (stand, mark) in stands.iter().zip(told.stands) {
            by.entry(*mark).or_default().push(stand.clone());
        }
        let r = reach.ceil() as i64 + 1;
        let grown = GridRect::new(
            GridPoint::new(window.min().x.saturating_sub(r), window.min().y.saturating_sub(r)),
            GridPoint::new(window.max().x.saturating_add(r), window.max().y.saturating_add(r)),
        );
        let one = |(mark, stands): (u64, Vec<Stand>)| {
            let ground: Vec<&[GridPoint]> = stands.iter().filter_map(|s| if let Stand::Ground(p) = s { Some(p.as_slice()) } else { None }).collect();
            let ground = if ground.is_empty() { None } else { Some(Edges::of_loops(ground, grown, band, max_rows, budget.inserts())?) };
            Ok((mark, ground, Among::new(&stands)))
        };
        Ok(Marks { told, stands: by.into_iter().map(one).collect::<Result<_, ScatterError>>()? })
    }

    /// The marks of all that keep a footprint of radius `r` quanta from `p`, where `ground` does not allow one.
    fn at(&self, ground: &Ground, p: GridPoint, r: f64) -> u64 {
        let meets = |e: &Edges| e.inside(p) || r > 0.0 && e.distance_within(p, r) < r;
        let off_land = ground.land.as_ref().is_some_and(|l| !l.inside(p) || r > 0.0 && l.distance_within(p, r) < r);
        let mut marks = if off_land { self.told.land } else { 0 };
        // The symbols others placed are the last of these, all in one: they are asked for by their marks below.
        for (_, mark) in ground.avoid.iter().zip(self.told.avoid).filter(|(e, _)| meets(e)) {
            marks |= mark;
        }
        ground.hulls.each(p, &mut |i| marks |= self.told.hulls.get(i).copied().unwrap_or(0));
        for (mark, ..) in self.stands.iter().filter(|(_, e, _)| e.as_ref().is_some_and(meets)) {
            marks |= mark;
        }
        marks
    }

    /// The marks of the symbols that take the instance at `p` ([`Stand::Among`]).
    fn taking(&self, p: GridPoint) -> u64 {
        self.stands.iter().filter(|(.., among)| among.takes(p)).fold(0, |marks, (mark, ..)| marks | mark)
    }
}

/// How many places each set of marks keeps symbols from.
type Kept = BTreeMap<u64, u64>;

/// The instances of `area` (see the crate docs). `footprints` gives each mix item's footprint
/// radius at scale one, in map units; `mask` the shapes symbols keep to or off. Parameters and work budgets
/// are checked before the work they bound; the instance cap is checked after placement.
/// The instances come back to front.
pub fn fill(
    area: &FillArea,
    footprints: &[Mu],
    mask: &Mask,
    limits: &Limits,
    budget: &ScatterBudget,
    parallel: &dyn Parallel,
) -> Result<Scattered, ScatterError> {
    fill_told(area, footprints, (mask, None), limits, budget, parallel)
}

/// [`fill`], counting by the marks `told` gives the mask's shapes what keeps symbols from the places they are kept from
/// ([`Scattered::kept`]): each place once, for all the shapes that do.
pub fn fill_told(
    area: &FillArea,
    footprints: &[Mu],
    (mask, told): (&Mask, Option<Told>),
    limits: &Limits,
    budget: &ScatterBudget,
    parallel: &dyn Parallel,
) -> Result<Scattered, ScatterError> {
    let p = checked(area, footprints, limits)?;
    let Some(bounds) = area.shape.bounds() else {
        return Ok(Scattered { placed: Vec::new(), report: Report::default(), kept: Kept::new() });
    };
    let grid = Grid::of(bounds, p.spacing);
    if grid.cells() > budget.cells() {
        return Err(ScatterError::TooManyCells { needed: grid.cells(), max: budget.cells() });
    }
    let shape = Edges::new(&area.shape, bounds, p.spacing, budget.cells(), budget.inserts())?;
    let max_rows = budget.cells() + reach_rows();
    let ground = Ground::new(mask, area.keep_on_land, bounds, p.reach(), p.spacing, max_rows, budget)?;
    let marks = told.map(|told| Marks::new(told, mask.stands, bounds, (p.reach(), p.spacing), max_rows, budget)).transpose()?;
    finish(place(&p, bounds, &shape, (&ground, marks.as_ref()), grid, budget, parallel)?, budget)
}

/// The rows a mask's index holds beyond a window's cells: its footprints' reach.
pub(crate) fn reach_rows() -> u64 {
    (MAX_FOOTPRINT_SPACINGS as u64 + 2) * 2
}

/// `area`'s parameters, checked against `limits` and its footprints.
pub(crate) fn checked<'a>(area: &'a FillArea, footprints: &[Mu], limits: &Limits) -> Result<Params<'a>, ScatterError> {
    area.validate()?;
    area.shape.rings().flat_map(Ring::points).try_for_each(|p| p.check(limits))?;
    Params::check(
        RawParams {
            mix: &area.mix,
            spacing_mu: area.spacing_mu,
            density: area.density,
            size: area.size,
            rotation: area.rotation,
            flip: area.flip,
            falloff: area.edge_falloff,
            seed: area.seed,
        },
        footprints,
    )
}

/// A rectangle of lattice cells (cell side = the spacing, anchored to the map's origin), both ends
/// included.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Grid {
    pub(crate) x0: i64,
    pub(crate) y0: i64,
    pub(crate) x1: i64,
    pub(crate) y1: i64,
}

impl Grid {
    /// The cells `rect` meets, at spacing `s`.
    pub(crate) fn of(rect: GridRect, s: i64) -> Grid {
        let cell = |v: i64| v.div_euclid(s);
        Grid { x0: cell(rect.min().x), y0: cell(rect.min().y), x1: cell(rect.max().x), y1: cell(rect.max().y) }
    }

    pub(crate) fn cells(&self) -> u64 {
        let span = |a: i64, b: i64| u64::try_from(i128::from(b) - i128::from(a) + 1).unwrap_or(0);
        span(self.x0, self.x1).saturating_mul(span(self.y0, self.y1))
    }

    /// The quanta it covers, at spacing `s`.
    pub(crate) fn quanta(&self, s: i64) -> GridRect {
        let lo = |c: i64| c.saturating_mul(s);
        let hi = |c: i64| c.saturating_add(1).saturating_mul(s).saturating_sub(1);
        GridRect::new(GridPoint::new(lo(self.x0), lo(self.y0)), GridPoint::new(hi(self.x1), hi(self.y1)))
    }
}

/// Steps 1 to 3 (see the crate docs) over the candidates of `grid`'s cells: those inside `bounds`
/// (the area's) and the area (`shape`) that `ground` allows. The rounds read only the candidates of
/// `grid`, so a candidate's state is the whole fill's when `grid` holds every cell within
/// `2 · ROUNDS` cells of its own, or the whole fill's grid ends there too.
pub(crate) fn place(
    p: &Params,
    bounds: GridRect,
    shape: &Edges,
    (ground, marks): (&Ground, Option<&Marks>),
    grid: Grid,
    budget: &ScatterBudget,
    parallel: &dyn Parallel,
) -> Result<Scattered, ScatterError> {
    let s = p.spacing;
    let (cx0, cy0, cx1, cy1) = (grid.x0, grid.y0, grid.x1, grid.y1);
    let (cols, rows) = ((cx1 - cx0 + 1) as u64, (cy1 - cy0 + 1) as u64);
    let cells = grid.cells();
    if cells > budget.cells() {
        return Err(ScatterError::TooManyCells { needed: cells, max: budget.cells() });
    }

    // Step 1: candidates, by row, with what each row turned away.
    let row_ids: Vec<i64> = (cy0..=cy1).collect();
    let drawn = parallel::map(parallel, &row_ids, |&j| {
        let mut row: Vec<Vec<Cand>> = Vec::with_capacity(cols as usize);
        let (mut outside, mut masked, mut kept) = (0u64, 0u64, Kept::new());
        for i in cx0..=cx1 {
            let mut here = Vec::new();
            let key = [i as i32, j as i32];
            for dart in 0..DARTS {
                let at = GridPoint::new(
                    i * s + below(p.seed, Stream::JitterX, key, dart, s as u64) as i64,
                    j * s + below(p.seed, Stream::JitterY, key, dart, s as u64) as i64,
                );
                if !bounds.contains(at) || !shape.inside(at) {
                    outside += 1;
                    continue;
                }
                let (mix, _, scale, _, _) = p.dress(SlotKey { cell: key, ordinal: dart });
                let r = p.footprints.get(mix).copied().unwrap_or(0.0) * f64::from(scale) / f64::from(SCALE_ONE);
                if !ground.allows(at, r) {
                    masked += 1;
                    if let Some(marks) = marks {
                        *kept.entry(marks.at(ground, at, r)).or_default() += 1;
                    }
                    continue;
                }
                here.push(Cand { at, priority: word(p.seed, Stream::Priority, key, dart), dart });
            }
            row.push(here);
        }
        (row, outside, masked, kept)
    });
    let mut all_kept = Kept::new();
    let mut keep = |kept: Kept| kept.into_iter().for_each(|(marks, n)| *all_kept.entry(marks).or_default() += n);
    let mut report = Report { candidates: cells * u64::from(DARTS), ..Report::default() };
    let mut grid: Vec<Vec<Vec<Cand>>> = Vec::with_capacity(rows as usize);
    for (row, outside, masked, kept) in drawn {
        keep(kept);
        report.outside += outside;
        report.masked += masked;
        grid.push(row);
    }

    // Step 2: conflict rounds.
    let mut states: Vec<Vec<Vec<State>>> = grid.iter().map(|row| row.iter().map(|c| vec![State::Undecided; c.len()]).collect()).collect();
    let row_idx: Vec<usize> = (0..grid.len()).collect();
    let s2 = i128::from(s) * i128::from(s);
    let close = |a: GridPoint, b: GridPoint| {
        let (dx, dy) = (i128::from(a.x) - i128::from(b.x), i128::from(a.y) - i128::from(b.y));
        dx * dx + dy * dy < s2
    };
    // Calls `f` on every neighbour of candidate (`r`, `c`, `k`) within the 3 × 3 cells around it.
    let neighbours = |r: usize, c: usize, k: usize, f: &mut dyn FnMut(&Cand, Where)| {
        for nr in r.saturating_sub(1)..=(r + 1).min(grid.len() - 1) {
            let Some(row) = grid.get(nr) else { continue };
            for nc in c.saturating_sub(1)..=(c + 1).min(row.len().saturating_sub(1)) {
                for (nk, n) in row.get(nc).into_iter().flatten().enumerate() {
                    if (nr, nc, nk) != (r, c, k) {
                        f(n, (nr, nc, nk));
                    }
                }
            }
        }
    };
    // Ties in priority break on the slot's own cell (map-anchored), never on the window's rows.
    let rank = |cand: &Cand, r: usize, c: usize| (cand.priority, cy0 + r as i64, cx0 + c as i64, cand.dart);
    for _ in 0..ROUNDS {
        let won = parallel::map(parallel, &row_idx, |&r| {
            let mut out = states.get(r).cloned().unwrap_or_default();
            for (c, cands) in grid.get(r).into_iter().flatten().enumerate() {
                for (k, cand) in cands.iter().enumerate() {
                    if states.get(r).and_then(|x| x.get(c)).and_then(|x| x.get(k)) != Some(&State::Undecided) {
                        continue;
                    }
                    let mut best = true;
                    neighbours(r, c, k, &mut |n, (nr, nc, nk)| {
                        let undecided = states.get(nr).and_then(|x| x.get(nc)).and_then(|x| x.get(nk)) == Some(&State::Undecided);
                        if best && undecided && close(cand.at, n.at) && rank(n, nr, nc) > rank(cand, r, c) {
                            best = false;
                        }
                    });
                    if best && let Some(slot) = out.get_mut(c).and_then(|x| x.get_mut(k)) {
                        *slot = State::In;
                    }
                }
            }
            out
        });
        states = won;
        let dropped = parallel::map(parallel, &row_idx, |&r| {
            let mut out = states.get(r).cloned().unwrap_or_default();
            for (c, cands) in grid.get(r).into_iter().flatten().enumerate() {
                for (k, cand) in cands.iter().enumerate() {
                    if states.get(r).and_then(|x| x.get(c)).and_then(|x| x.get(k)) != Some(&State::Undecided) {
                        continue;
                    }
                    let mut beaten = false;
                    neighbours(r, c, k, &mut |n, (nr, nc, nk)| {
                        beaten |= states.get(nr).and_then(|x| x.get(nc)).and_then(|x| x.get(nk)) == Some(&State::In) && close(cand.at, n.at);
                    });
                    if beaten && let Some(slot) = out.get_mut(c).and_then(|x| x.get_mut(k)) {
                        *slot = State::Out;
                    }
                }
            }
            out
        });
        states = dropped;
    }

    // Step 3: what a symbol others placed takes (after the rounds, so nothing else moves for it); density and edge falloff, by
    // rank; the instances.
    let band = FALLOFF_SPACINGS * s as f64;
    let kept = parallel::map(parallel, &row_idx, |&r| {
        let mut placed = Vec::new();
        let (mut crowded, mut thinned, mut taken, mut kept) = (0u64, 0u64, 0u64, Kept::new());
        for (c, cands) in grid.get(r).into_iter().flatten().enumerate() {
            for (k, cand) in cands.iter().enumerate() {
                if states.get(r).and_then(|x| x.get(c)).and_then(|x| x.get(k)) != Some(&State::In) {
                    crowded += 1;
                    continue;
                }
                let key = [(cx0 + c as i64) as i32, (cy0 + r as i64) as i32];
                let slot = SlotKey { cell: key, ordinal: cand.dart };
                if ground.takes(cand.at) {
                    taken += 1;
                    if let Some(marks) = marks {
                        *kept.entry(marks.taking(cand.at)).or_default() += 1;
                    }
                    continue;
                }
                let t = if p.falloff > 0.0 { shape.distance_within(cand.at, band) / band } else { 1.0 };
                let (density, size) = p.edge(t);
                if unit(p.seed, Stream::Rank, key, cand.dart) >= p.density * density {
                    thinned += 1;
                    continue;
                }
                let (mix, choice, scale, rotation, flip) = p.dress(slot);
                let xform = Xform { x: cand.at.x, y: cand.at.y, rotation, scale: Params::shrunk(scale, size), flip };
                placed.push(Placed { slot, mix, choice, xform });
            }
        }
        (placed, crowded, thinned, taken, kept)
    });
    let mut placed = Vec::new();
    for (row, crowded, thinned, taken, by) in kept {
        keep(by);
        report.crowded += crowded;
        report.masked += taken;
        report.taken += taken;
        report.thinned += thinned;
        placed.extend(row);
    }
    Ok(Scattered { placed, report, kept: all_kept })
}

/// The instances back to front, checked against the budget.
pub(crate) fn finish(mut all: Scattered, budget: &ScatterBudget) -> Result<Scattered, ScatterError> {
    if all.placed.len() > budget.instances() {
        return Err(ScatterError::TooManyInstances { needed: all.placed.len(), max: budget.instances() });
    }
    all.placed.sort_by_key(|a| (a.xform.y, a.xform.x, a.slot));
    all.report.placed = all.placed.len() as u64;
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One reaching far over thousands of near ones, all beside a fill's instances: these are compared with few, never past
    /// what a caller is told to charge, and every one that takes an instance is among them.
    #[test]
    fn a_far_reaching_stand_does_not_have_every_other_compared() {
        let mut stands: Vec<Stand> = (0..2000).map(|i| Stand::Among { at: GridPoint::new(i % 50 * 40, i / 50 * 40), by: 60 + i % 30 }).collect();
        stands.push(Stand::Among { at: GridPoint::new(-60_000, 0), by: 50_000 });
        let among = Among::new(&stands);
        let (s, w) = (100, GridRect::new(GridPoint::new(0, 0), GridPoint::new(9999, 9999)));
        let at: Vec<GridPoint> = (0..10_000).map(|i| GridPoint::new(i % 100 * s, i / 100 * s)).collect();
        let compared: usize = at.iter().map(|&p| among.beside(p).count()).sum();
        assert!(compared < at.len() * stands.len() / 50, "{compared} comparisons");
        assert!(compared as u64 <= stands.iter().map(|t| t.compared(w, s)).sum(), "more than charged");
        for &p in &at {
            let near = |t: &Stand| matches!(t, Stand::Among { at, by } if (p.x - at.x).pow(2) + (p.y - at.y).pow(2) < by.pow(2));
            assert_eq!(among.takes(p), stands.iter().any(near), "{p:?}");
        }
    }
}
