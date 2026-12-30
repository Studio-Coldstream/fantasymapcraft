//! Spraying symbols along a spine: a stroke's samples give a track (`track.rs`), and slots sit in
//! a band either side of it, a station every spacing along it and a column every spacing across.
//! Candidates settle greedily in station order, the higher priority first within a station, so
//! later stations never move earlier instances: a spray that grows keeps what it placed before its
//! old last segment, whose end tangent the next sample changes.

use std::collections::BTreeMap;

use fantasymapcraft_base::canon::to_grid;
use fantasymapcraft_base::{Limits, Mu, QUANTA_PER_MU, Seed};
use fantasymapcraft_doc::MixItem;
use fantasymapcraft_doc::object::{MAX_SPACING_MU, SCALE_ONE};
use fantasymapcraft_doc::{SlotKey, Xform};
use fantasymapcraft_geom::{GridPoint, GridRect};

use crate::error::within;
use crate::fill::{Ground, finish};
use crate::hash::{Stream, unit, word};
use crate::shape::{Hulls, Outlines};
use crate::track::{Track, normal};
use crate::{DARTS, Mask, Params, Placed, RawParams, Report, ScatterBudget, ScatterError, Scattered};

/// A spray's parameters: those of a fill area without its shape, and how far either side of the
/// spine symbols may stand.
#[derive(Clone, Debug, PartialEq)]
pub struct Spray {
    /// 1 to `doc`'s `MAX_MIX` symbols with their weights.
    pub mix: Vec<MixItem>,
    /// The least distance between two symbols, and the step of the stations along the spine.
    pub spacing: Mu,
    /// How far either side of the spine symbols may stand, 0 to `doc`'s `MAX_SPACING_MU`.
    pub half_width: Mu,
    /// The share of candidates kept, 0 to 1.
    pub density: f64,
    pub size: [u32; 2],
    pub rotation: [u16; 2],
    pub flip: bool,
    /// How much symbols thin and shrink toward the band's sides, 0 to 1.
    pub edge_falloff: f64,
    pub keep_on_land: bool,
    pub seed: Seed,
}

/// What a spray's symbols keep off beside its mask, by where they stand alone, and how far from there one stands that fell where it may not
/// ([`spray_aside`]).
#[derive(Clone, Copy, Debug)]
pub struct Aside<'a> {
    /// How far from where it fell one may stand at most.
    pub by: Mu,
    /// The outlines of what they keep off, closed loops read by their non-zero winding together, as a region's rings are: no symbol is moved
    /// across one, seen from the spine.
    pub outlines: &'a [Vec<GridPoint>],
    /// Convex loops they keep off too, which may lie over one another: each edge of those outlines swept by how far symbols are drawn. They
    /// are asked one by one, so nobody has to unite them.
    pub hulls: &'a [Vec<GridPoint>],
}

/// The rings of places tried about one kept off, the nearest first, and how many symbols of one spray are moved: the others are left out.
const RINGS: i32 = 8;
const MOVED: usize = 4096;

/// [`Aside`] ready for a spray.
struct Room<'a> {
    by: f64,
    across: Outlines,
    hulls: Hulls<'a>,
    left: usize,
}

impl<'a> Room<'a> {
    fn new(aside: Option<Aside<'a>>, window: GridRect, band: i64, max_rows: u64, budget: &ScatterBudget) -> Result<Room<'a>, ScatterError> {
        let Some(aside) = aside else { return Ok(Room { by: 0.0, across: Outlines::new(&[], window, band, max_rows, 0)?, hulls: Hulls::default(), left: 0 }) };
        let by = far(aside)?;
        let points = |loops: &[Vec<GridPoint>]| loops.iter().map(Vec::len).sum::<usize>();
        let got = points(aside.outlines);
        if got > budget.mask_vertices() {
            return Err(ScatterError::TooManyVertices { got, max: budget.mask_vertices() });
        }
        // Not united, they have many times the points of what they cover.
        let needed = points(aside.hulls) as u64;
        if needed > budget.inserts() {
            return Err(ScatterError::ShapeTooComplex { needed, max: budget.inserts() });
        }
        let across = Outlines::new(aside.outlines, window, band, max_rows, budget.inserts())?;
        let left = if by < 1.0 { 0 } else { MOVED };
        Ok(Room { by, across, hulls: Hulls::new(aside.hulls, window), left })
    }

    /// Whether a symbol of footprint `r` may stand at `p`: what turns most away, and is answered soonest, first.
    fn free(&mut self, ground: &Ground, p: GridPoint, r: f64) -> bool {
        !self.hulls.hold(p) && !self.across.inside(p) && ground.allows(p, r) && !ground.takes(p)
    }

    /// The place nearest to `at`, where `ground` keeps a symbol of footprint `r` off, that it allows one, on the side of what is not
    /// crossed that `from`, the spine beside it, is on; of places as near, the one nearest to `from`.
    fn spot(&mut self, ground: &Ground, (from, at): (GridPoint, GridPoint), r: f64, limits: &Limits) -> Option<GridPoint> {
        self.left = self.left.checked_sub(1)?;
        // From the middle of a river either bank will do.
        let either = self.across.inside(from);
        for ring in 1..=RINGS {
            let ring = self.by * f64::from(ring) / f64::from(RINGS);
            let mut spots: Vec<GridPoint> = Vec::new();
            for (x, y) in (-2i32..=2).flat_map(|x| (-2i32..=2).map(move |y| (x, y))).filter(|(x, y)| x.abs().max(y.abs()) == 2) {
                let long = f64::from(x * x + y * y).sqrt();
                let to = |c: i64, d: i32| to_grid(c as f64 + ring * f64::from(d) / long);
                let p = to(at.x, x).zip(to(at.y, y)).map(|(x, y)| GridPoint::new(x, y));
                spots.extend(p.filter(|p| p.check(limits).is_ok() && self.free(ground, *p, r)));
            }
            spots.sort_unstable_by_key(|p| {
                let (dx, dy) = (i128::from(p.x) - i128::from(from.x), i128::from(p.y) - i128::from(from.y));
                (dx * dx + dy * dy, p.x, p.y)
            });
            let spot = spots.into_iter().find(|p| either || !self.across.crosses(from, *p));
            if spot.is_some() {
                return spot;
            }
        }
        None
    }
}

/// How far `aside` lets a symbol move, in quanta, checked.
fn far(aside: Aside<'_>) -> Result<f64, ScatterError> {
    Ok(within("aside", aside.by.0, 0.0, MAX_SPACING_MU)? * QUANTA_PER_MU as f64)
}

struct Cand {
    station: i64,
    /// Moved aside: after those of its station that are not.
    moved: bool,
    priority: u64,
    slot: SlotKey,
    at: GridPoint,
    size: f64,
}

/// The instances sprayed along `spine` (a stroke's samples, first to last). Every parameter, the
/// spine and work budgets are checked before the work they bound; a nonempty spine without
/// length fills a disc of `half_width` radius, with a masked centre fallback at positive density;
/// the instance cap is checked after placement. The instances come back to front.
pub fn spray(spine: &[GridPoint], spray: &Spray, footprints: &[Mu], mask: &Mask, limits: &Limits, budget: &ScatterBudget) -> Result<Scattered, ScatterError> {
    spray_aside(spine, spray, footprints, mask, None, limits, budget)
}

/// [`spray`], what the mask keeps off where it fell standing `aside` instead, on the nearest ground free for it, where that is given: a
/// stroke along a river gives mountains along the river.
pub fn spray_aside(
    spine: &[GridPoint],
    spray: &Spray,
    footprints: &[Mu],
    mask: &Mask,
    aside: Option<Aside<'_>>,
    limits: &Limits,
    budget: &ScatterBudget,
) -> Result<Scattered, ScatterError> {
    if spine.len() > budget.spine() {
        return Err(ScatterError::Spine { got: spine.len(), max: budget.spine() });
    }
    spine.iter().try_for_each(|p| p.check(limits))?;
    let p = Params::check(
        RawParams {
            mix: &spray.mix,
            spacing_mu: spray.spacing.0,
            density: spray.density,
            size: spray.size,
            rotation: spray.rotation,
            flip: spray.flip,
            falloff: spray.edge_falloff,
            seed: spray.seed,
        },
        footprints,
    )?;
    let half = within("half_width", spray.half_width.0, 0.0, MAX_SPACING_MU)? * QUANTA_PER_MU as f64;
    let Some(track) = Track::new(spine) else {
        let Some(&centre) = spine.first() else {
            return Err(ScatterError::Spine { got: spine.len(), max: budget.spine() });
        };
        return disc(centre, half, &p, spray.keep_on_land, (mask, aside), limits, budget);
    };
    let s = p.spacing as f64;
    // Both within 2³¹ · 2²⁰ by the limits and the spacing, so the conversions are exact enough to
    // count with; the product is checked against the budget before anything is drawn.
    let stations = (track.len() / s).floor() as u64 + 1;
    let side = (half / s).ceil() as u64;
    let columns = (2 * side).max(1);
    let cells = stations.saturating_mul(columns);
    if cells > budget.cells() {
        return Err(ScatterError::TooManyStations { needed: cells, max: budget.cells() });
    }
    let grow = (half + p.reach() + aside.map_or(Ok(0.0), far)?).ceil() as i64 + 1;
    let Some(bounds) = GridRect::bounding(spine.iter().copied()) else {
        return Err(ScatterError::Spine { got: spine.len(), max: budget.spine() });
    };
    let window = GridRect::new(
        GridPoint::new(bounds.min().x.saturating_sub(grow), bounds.min().y.saturating_sub(grow)),
        GridPoint::new(bounds.max().x.saturating_add(grow), bounds.max().y.saturating_add(grow)),
    );
    let ground = Ground::new(mask, spray.keep_on_land, window, p.reach(), p.spacing, budget.cells() + 32, budget)?;
    let mut room = Room::new(aside, window, p.spacing, budget.cells() + 32, budget)?;

    let mut report = Report { candidates: cells * u64::from(DARTS), ..Report::default() };
    let mut cands = Vec::new();
    let first_column = if side == 0 { 0 } else { -(side as i64) };
    for k in 0..stations as i64 {
        for a in first_column..first_column + columns as i64 {
            for dart in 0..DARTS {
                let key = [k as i32, a as i32];
                let along = k as f64 * s + unit(p.seed, Stream::JitterX, key, dart) * s;
                let across = if side == 0 { 0.0 } else { (a as f64 + unit(p.seed, Stream::Across, key, dart)) * s };
                if along > track.len() || across.abs() > half {
                    report.outside += 1;
                    continue;
                }
                let (at, tangent) = track.frame(along);
                let n = normal(tangent);
                let from = to_grid(at[0]).zip(to_grid(at[1])).map(|(x, y)| GridPoint::new(x, y));
                let at = match (to_grid(at[0] + n[0] * across), to_grid(at[1] + n[1] * across)) {
                    (Some(x), Some(y)) if GridPoint::new(x, y).check(limits).is_ok() => GridPoint::new(x, y),
                    _ => {
                        report.outside += 1;
                        continue;
                    }
                };
                let slot = SlotKey { cell: key, ordinal: dart };
                let t = if half > 0.0 { (half - across.abs()) / half } else { 1.0 };
                let (density, size) = p.edge(t);
                if unit(p.seed, Stream::Rank, key, dart) >= p.density * density {
                    report.thinned += 1;
                    continue;
                }
                let (mix, _, scale, _, _) = p.dress(slot);
                let r = p.footprints.get(mix).copied().unwrap_or(0.0) * f64::from(scale) / f64::from(SCALE_ONE);
                let free = room.free(&ground, at, r);
                let stands = if free { Some(at) } else { from.and_then(|from| room.spot(&ground, (from, at), r, limits)) };
                let Some(at) = stands else {
                    report.masked += 1;
                    continue;
                };
                cands.push(Cand { station: k, moved: !free, priority: word(p.seed, Stream::Priority, key, dart), slot, at, size });
            }
        }
    }
    settle(cands, &p, report, budget)
}

/// Greedy, station by station, the higher priority first. Shared by bands and discs.
fn settle(mut cands: Vec<Cand>, p: &Params<'_>, mut report: Report, budget: &ScatterBudget) -> Result<Scattered, ScatterError> {
    cands.sort_by(|a, b| a.station.cmp(&b.station).then(a.moved.cmp(&b.moved)).then(b.priority.cmp(&a.priority)).then(a.slot.cmp(&b.slot)));
    let sp = p.spacing;
    let s2 = i128::from(sp) * i128::from(sp);
    let mut taken: BTreeMap<(i64, i64), Vec<GridPoint>> = BTreeMap::new();
    let mut placed = Vec::new();
    for c in cands {
        let (gx, gy) = (c.at.x.div_euclid(sp), c.at.y.div_euclid(sp));
        let crowded = (gx - 1..=gx + 1).any(|x| {
            (gy - 1..=gy + 1).any(|y| {
                taken.get(&(x, y)).is_some_and(|v| {
                    v.iter().any(|q| {
                        let (dx, dy) = (i128::from(q.x) - i128::from(c.at.x), i128::from(q.y) - i128::from(c.at.y));
                        dx * dx + dy * dy < s2
                    })
                })
            })
        });
        if crowded {
            report.crowded += 1;
            continue;
        }
        taken.entry((gx, gy)).or_default().push(c.at);
        let (mix, choice, scale, rotation, flip) = p.dress(c.slot);
        placed.push(Placed { slot: c.slot, mix, choice, xform: Xform { x: c.at.x, y: c.at.y, rotation, scale: Params::shrunk(scale, c.size), flip } });
    }
    finish(Scattered { placed, report, ..Scattered::default() }, budget)
}

/// A lengthless path covers its brush disc. Cells are anchored to the press, so translation
/// cannot change the arrangement. This branch never changes an existing path with length.
fn disc(
    centre: GridPoint,
    radius: f64,
    p: &Params<'_>,
    keep_on_land: bool,
    (mask, aside): (&Mask, Option<Aside<'_>>),
    limits: &Limits,
    budget: &ScatterBudget,
) -> Result<Scattered, ScatterError> {
    let side = (radius / p.spacing as f64).ceil() as i64;
    let width = (2 * side).max(1) as u64;
    let cells = width.saturating_mul(width);
    if cells > budget.cells() {
        return Err(ScatterError::TooManyStations { needed: cells, max: budget.cells() });
    }
    let grow = (radius + p.reach() + aside.map_or(Ok(0.0), far)?).ceil() as i64 + 1;
    let bounds = GridRect::new(
        GridPoint::new(centre.x.saturating_sub(grow), centre.y.saturating_sub(grow)),
        GridPoint::new(centre.x.saturating_add(grow), centre.y.saturating_add(grow)),
    );
    let ground = Ground::new(mask, keep_on_land, bounds, p.reach(), p.spacing, budget.cells() + 32, budget)?;
    let mut room = Room::new(aside, bounds, p.spacing, budget.cells() + 32, budget)?;
    let mut report = Report { candidates: cells * u64::from(DARTS), ..Report::default() };
    let mut cands = Vec::new();
    for x in -side..-side + width as i64 {
        for y in -side..-side + width as i64 {
            for dart in 0..DARTS {
                let key = [x as i32, y as i32];
                let dx = (x as f64 + unit(p.seed, Stream::JitterX, key, dart)) * p.spacing as f64;
                let dy = (y as f64 + unit(p.seed, Stream::Across, key, dart)) * p.spacing as f64;
                let at = match (to_grid(centre.x as f64 + dx), to_grid(centre.y as f64 + dy)) {
                    (Some(x), Some(y)) if GridPoint::new(x, y).check(limits).is_ok() => GridPoint::new(x, y),
                    _ => {
                        report.outside += 1;
                        continue;
                    }
                };
                let dx = (at.x - centre.x) as f64;
                let dy = (at.y - centre.y) as f64;
                let distance = (dx * dx + dy * dy).sqrt();
                if distance > radius {
                    report.outside += 1;
                    continue;
                }
                let (density, size) = p.edge(if radius > 0.0 { (radius - distance) / radius } else { 1.0 });
                if unit(p.seed, Stream::Rank, key, dart) >= p.density * density {
                    report.thinned += 1;
                    continue;
                }
                let slot = SlotKey { cell: key, ordinal: dart };
                let (mix, _, scale, _, _) = p.dress(slot);
                let r = p.footprints.get(mix).copied().unwrap_or(0.0) * f64::from(Params::shrunk(scale, size)) / f64::from(SCALE_ONE);
                let free = room.free(&ground, at, r);
                let stands = if free { Some(at) } else { room.spot(&ground, (centre, at), r, limits) };
                let Some(at) = stands else {
                    report.masked += 1;
                    continue;
                };
                cands.push(Cand { station: 0, moved: !free, priority: word(p.seed, Stream::Priority, key, dart), slot, at, size });
            }
        }
    }
    // Positive density must leave a usable click even when no lattice dart fits or survives.
    // The fallback still checks the full symbol footprint against land and exclusions.
    if cands.is_empty() && p.density > 0.0 {
        report.candidates += 1;
        let slot = SlotKey { cell: [0, 0], ordinal: DARTS };
        let (mix, _, scale, _, _) = p.dress(slot);
        let r = p.footprints.get(mix).copied().unwrap_or(0.0) * f64::from(scale) / f64::from(SCALE_ONE);
        let free = room.free(&ground, centre, r);
        let at = if free { Some(centre) } else { room.spot(&ground, (centre, centre), r, limits) };
        match at {
            Some(at) => cands.push(Cand { station: 0, moved: !free, priority: 0, slot, at, size: 1.0 }),
            None => report.masked += 1,
        }
    }
    settle(cands, p, report, budget)
}
