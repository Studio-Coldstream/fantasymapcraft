//! A treatment worked out in a window ([`super::treat_in`]): from the coast near it, so its work
//! follows the window, not the coast, and the same bits where it can be seen in the window.
//!
//! **Why it is the same.** Let the window grown by the ink's reach be `T` (what is kept), `T`
//! grown by [`CoastTreatment::change_reach`] be `K` (the coast it depends on) and `K` grown by a
//! slack (at first the treatment's reach less its ink's, so `T` grown by `change_reach + reach`)
//! be the cut. The land is cut to the cut (Sutherland–Hodgman, which keeps every ring's winding
//! inside it, its walks outside replaced by walks along the cut's sides) and made a region again
//! by `geom`'s non-zero union. Cutting is an edit of the coast, and the cut is **checked, not
//! assumed**: it stands only when the land's edges whose box meets `K` are those of the cut land,
//! one for one (as `derive`'s land around a realm is checked), but that an edge along an axis may
//! be cut short on its own line past `K`. Then the coast changed only outside `K`, farther than
//! `change_reach` from `T`, and nothing the treatment draws in `T` changes; else the slack grows
//! four times over, up to the whole land. `change_reach` holds where the treatment's
//! [`Treated::long_edge`] is no longer than [`super`]'s edge reach: the treatment checks that on
//! what it made (an edge longer than that near `T` is in the cut land too, at least an edge's
//! reach of it). Where it fails, `K` is made again for the long edge found
//! ([`CoastTreatment::change_reach_over`] it) and the window worked out again, at most
//! [`LONG_EDGES`] times and only while the cut covers at most one part in [`WIDER`] of the land's
//! box; then the whole land is. Every area is then cut to `T`
//! (a boolean with its box), so nothing the cut made up beyond `T` is drawn; so is the whole
//! land's treatment when it is worked out after a cut failed, so a tile never holds more than
//! `T`. Only where `K` grown by the first slack holds the whole land is nothing cut: the whole
//! coast's treatment, as [`super::treat_metered`] gives it.
//!
//! **The map's edge.** Land within the treatment's reach of the map's edge draws past it: there it
//! is worked out under limits wider by the reach, and everything is cut to `T` within the map. On
//! a map already as wide as the limits allow, the land is cut instead where what it draws would
//! leave the map (its extent less the treatment's reach), which makes a shore there. Neither is
//! checked (the whole coast is refused there, so there is nothing to be equal to); edges at the
//! map's cut are left out of the check.
//!
//! **Reading.** The land is read once for its rings' bounds (before anything else, the whole
//! coast's treatment too) and once for its edges near `K` (the check), each cut reads the rings that meet it twice (to count what it keeps, then to keep it),
//! and each is paid for, a step a vertex, before it is read: a window's work beyond reading the
//! coast follows the window, and its reading is streamed, holding only what it keeps.

use fantasymapcraft_base::{Limits, QUANTA_PER_MU};
use fantasymapcraft_brush::BrushError;
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon, Ring};

use super::{CoastTreatment, Meter, Treated, TreatmentBudget, Windowed, Worked, count, edge_reach, pay, treat_with};
use crate::Lod;

/// How many times a window is made wider for a long edge found in it. Each time it reaches several times that edge further,
/// so an edge found longer again runs on far past it.
const LONG_EDGES: usize = 3;
/// What part of the land's box a window made wider may cover at most, one in this many: all the tries together then cost
/// less than the whole land, where the coast is as dense everywhere.
const WIDER: f64 = 4.0;

/// `r` grown by `by` on every side.
pub(super) fn grown(r: GridRect, by: i64) -> GridRect {
    let (lo, hi) = (r.min(), r.max());
    GridRect::new(GridPoint::new(lo.x.saturating_sub(by), lo.y.saturating_sub(by)), GridPoint::new(hi.x.saturating_add(by), hi.y.saturating_add(by)))
}

/// Where `a` and `b` overlap, if they do.
fn overlap(a: GridRect, b: GridRect) -> Option<GridRect> {
    a.intersects(&b).then(|| {
        GridRect::new(GridPoint::new(a.min().x.max(b.min().x), a.min().y.max(b.min().y)), GridPoint::new(a.max().x.min(b.max().x), a.max().y.min(b.max().y)))
    })
}

/// What part of `bounds` `r` covers, by area.
pub(super) fn covered(r: GridRect, bounds: GridRect) -> f64 {
    let area = |r: GridRect| (r.max().x as f64 - r.min().x as f64) * (r.max().y as f64 - r.min().y as f64);
    overlap(r, bounds).map_or(0.0, |o| if area(bounds) > 0.0 { area(o) / area(bounds) } else { 1.0 })
}

/// Whether `outer` holds all of `inner`.
pub(super) fn holds(outer: GridRect, inner: GridRect) -> bool {
    outer.contains(inner.min()) && outer.contains(inner.max())
}

/// `a · b / c` rounded to the nearest integer (halves away from zero), exactly; `c` is not 0 and
/// `|a| ≤ |c|`, so the result is at most `|b|`.
fn along(a: i64, b: i64, c: i64) -> i64 {
    let (n, d) = (i128::from(a) * i128::from(b), i128::from(c));
    let (n, d) = if d < 0 { (-n, -d) } else { (n, d) };
    let q = (2 * n.abs() + d) / (2 * d);
    i64::try_from(if n < 0 { -q } else { q }).unwrap_or_default()
}

/// One side of the cut, as Sutherland–Hodgman walks it: 0 to 3 for the low `x`, high `x`, low `y`
/// and high `y` sides; the first point it was given and the last.
#[derive(Clone, Copy)]
struct Side {
    side: u8,
    first: Option<GridPoint>,
    last: Option<GridPoint>,
}

fn inside(side: u8, r: GridRect, p: GridPoint) -> bool {
    let (lo, hi) = (r.min(), r.max());
    match side {
        0 => p.x >= lo.x,
        1 => p.x <= hi.x,
        2 => p.y >= lo.y,
        _ => p.y <= hi.y,
    }
}

/// Where `p`–`q` crosses the line of `side` (`p` and `q` on either side of it), rounded to the
/// nearest grid point on it.
fn crossing(side: u8, r: GridRect, p: GridPoint, q: GridPoint) -> GridPoint {
    let (lo, hi) = (r.min(), r.max());
    match side {
        0 | 1 => {
            let x = if side == 0 { lo.x } else { hi.x };
            GridPoint::new(x, p.y + along(x - p.x, q.y - p.y, q.x - p.x))
        }
        _ => {
            let y = if side == 2 { lo.y } else { hi.y };
            GridPoint::new(p.x + along(y - p.y, q.x - p.x, q.y - p.y), y)
        }
    }
}

/// The edge `p`–`q` cut at `side`, what it keeps given to `rest`.
fn pass(side: u8, rest: &mut [Side], r: GridRect, p: GridPoint, q: GridPoint, out: &mut dyn FnMut(GridPoint)) {
    match (inside(side, r, p), inside(side, r, q)) {
        (true, true) => feed(rest, r, q, out),
        (true, false) => feed(rest, r, crossing(side, r, p, q), out),
        (false, true) => {
            feed(rest, r, crossing(side, r, p, q), out);
            feed(rest, r, q, out);
        }
        (false, false) => {}
    }
}

/// The next point of a loop given to the first of `sides` (with none left, kept).
fn feed(sides: &mut [Side], r: GridRect, q: GridPoint, out: &mut dyn FnMut(GridPoint)) {
    let Some((s, rest)) = sides.split_first_mut() else {
        out(q);
        return;
    };
    match s.last {
        Some(p) => pass(s.side, rest, r, p, q, out),
        None => s.first = Some(q),
    }
    s.last = Some(q);
}

/// The loop closed on every side in turn: each side's last edge, back to its first point.
fn close(sides: &mut [Side], r: GridRect, out: &mut dyn FnMut(GridPoint)) {
    let Some((s, rest)) = sides.split_first_mut() else { return };
    if let (Some(p), Some(q)) = (s.last, s.first) {
        pass(s.side, rest, r, p, q, out);
    }
    close(rest, r, out);
}

/// The closed loop `points` cut to `r` (Sutherland–Hodgman), each point it keeps given to `out`:
/// the same winding everywhere inside `r`, its walks outside replaced by walks along `r`'s sides;
/// where an edge crosses a side, the crossing rounded to the nearest grid point on that side.
/// Streamed through the four sides, so nothing but what is kept is held.
fn clip(points: &[GridPoint], r: GridRect, out: &mut dyn FnMut(GridPoint)) {
    let mut sides = [0u8, 1, 2, 3].map(|side| Side { side, first: None, last: None });
    for &p in points {
        feed(&mut sides, r, p, out);
    }
    close(&mut sides, r, out);
}

/// The rings of `land` with their bounds, read once: paid for, a step a vertex, before, and
/// charged to the run's byte account before they are listed ([`index_bytes`]; the caller lets
/// them go).
fn index<'a>(land: &'a MultiPolygon, meter: &mut dyn Meter) -> Result<Vec<(&'a Ring, GridRect)>, BrushError> {
    pay(meter, count(land))?;
    super::hold(meter, index_bytes(land))?;
    Ok(land.rings().map(|ring| (ring, ring.bounds())).collect())
}

/// What [`index`] of `land` holds: a ring and its bounds each, the list up to twice as long (#673).
fn index_bytes(land: &MultiPolygon) -> u64 {
    u64::try_from(land.rings().count().saturating_mul(2 * size_of::<(&Ring, GridRect)>())).unwrap_or(u64::MAX)
}

/// What [`edges_near`] of `rings` near `near` holds at most: an edge for each vertex it reads, the
/// list up to twice as long (#673).
fn edges_bytes(rings: &[(&Ring, GridRect)], near: GridRect) -> u64 {
    reading(rings, near).saturating_mul(2 * size_of::<(GridPoint, GridPoint)>() as u64)
}

/// What reading the rings of `rings` that meet `r` costs: a step a vertex.
fn reading(rings: &[(&Ring, GridRect)], r: GridRect) -> u64 {
    rings.iter().filter(|(_, b)| b.intersects(&r)).map(|(ring, _)| u64::try_from(ring.points().len()).unwrap_or(u64::MAX)).fold(0, u64::saturating_add)
}

/// The land of `rings` cut to `r` (see the [module](self) docs): the loops of its rings that meet
/// `r` (read twice, paid for first), each cut, counted and paid for before they are made, then the
/// region of them, its estimate reserved first.
fn cut(rings: &[(&Ring, GridRect)], r: GridRect, limits: &Limits, budget: &TreatmentBudget, meter: &mut dyn Meter) -> Result<MultiPolygon, BrushError> {
    // A ring whose bounds miss `r` winds 0 everywhere in it.
    let meeting = || rings.iter().filter(|(_, b)| b.intersects(&r)).map(|(ring, _)| ring);
    pay(meter, reading(rings, r).saturating_mul(2))?;
    let mut points = 0u64;
    for ring in meeting() {
        clip(ring.points(), r, &mut |_| points = points.saturating_add(1));
    }
    pay(meter, points)?;
    // The loops, charged to the run's byte account before they are made, let go once the land is
    // made of them.
    let held = super::loop_bytes(points, u64::try_from(meeting().count()).unwrap_or(u64::MAX));
    super::hold(meter, held)?;
    let mut loops: Vec<Vec<GridPoint>> = Vec::new();
    for ring in meeting() {
        let mut kept = Vec::new();
        clip(ring.points(), r, &mut |p| kept.push(p));
        if kept.len() >= 3 {
            loops.push(kept);
        }
    }
    let land = super::run_op(meter, super::Op::Loops(&loops), limits, &budget.boolean);
    super::let_go(meter, held);
    land
}

/// The edges of `rings` whose box meets `near` and lies inside `inside`, sorted; an edge along an
/// axis with its ends past `near` (by more than a quantum) put there, so one cut short on its own
/// line past `near` reads as it was. The rings that meet `near` are paid for before they are read,
/// and the edges charged to the run's byte account before they are listed ([`edges_bytes`]; the
/// caller lets them go).
fn edges_near(rings: &[(&Ring, GridRect)], near: GridRect, inside: GridRect, meter: &mut dyn Meter) -> Result<Vec<(GridPoint, GridPoint)>, BrushError> {
    pay(meter, reading(rings, near))?;
    super::hold(meter, edges_bytes(rings, near))?;
    let (lo, hi) = (grown(near, 1).min(), grown(near, 1).max());
    let at = |p: GridPoint| GridPoint::new(p.x.clamp(lo.x, hi.x), p.y.clamp(lo.y, hi.y));
    let mut edges: Vec<(GridPoint, GridPoint)> = rings
        .iter()
        .filter(|(_, b)| b.intersects(&near))
        .flat_map(|(ring, _)| ring.edges())
        .filter(|&(a, b)| {
            let e = GridRect::new(a, b);
            e.intersects(&near) && holds(inside, e)
        })
        .map(|(a, b)| if a.x == b.x || a.y == b.y { (at(a), at(b)) } else { (a, b) })
        .collect();
    edges.sort_unstable();
    Ok(edges)
}

/// The map's extent under `limits`.
fn extent_of(limits: &Limits) -> GridRect {
    let max = limits.max_extent_quanta();
    GridRect::new(GridPoint::new(-max, -max), GridPoint::new(max, max))
}

/// What a window's treatment keeps: the window grown by the ink's reach, in the map; nothing
/// where that has no area in it.
pub(super) fn kept(window: GridRect, t: &CoastTreatment, limits: &Limits) -> Option<GridRect> {
    overlap(grown(window, t.ink_reach()), extent_of(limits)).filter(|k| k.min().x < k.max().x && k.min().y < k.max().y)
}

/// Whether land within `bounds` lies within the treatment's reach of the map's edge: it draws past
/// it, so it is worked out under limits wider by the reach and cut to the map, or where they
/// cannot widen, from the land cut at the extent less the reach.
pub(super) fn near_the_edge(bounds: GridRect, t: &CoastTreatment, limits: &Limits) -> bool {
    let (reach, max) = (t.reach(), limits.max_extent_quanta());
    reach >= max || !holds(grown(extent_of(limits), -reach), bounds)
}

/// The first slack the land is cut with, past what is kept grown by the change reach.
pub(super) fn first_slack(t: &CoastTreatment) -> i64 {
    t.reach().saturating_sub(t.ink_reach()).max(1)
}

/// [`super::treat_in`] (see the [module](self) docs). In the run's byte account (#673), once it
/// has ended, only the treatment it gives stays charged, and on a refusal nothing: the land cut,
/// the rings' index and the edges near the window go with the rest.
pub(super) fn treat_in(
    land: &MultiPolygon,
    window: GridRect,
    t: &CoastTreatment,
    lod: Lod,
    limits: &Limits,
    budget: &TreatmentBudget,
    meter: &mut dyn Meter,
) -> Result<Treated, BrushError> {
    let asked = Asked { land, window, t, lod, limits, budget };
    super::balanced(meter, super::treated_bytes, |meter| treat_counted(&asked, meter))
}

/// [`treat_in`] from the coast near `asked`'s window only, for edges up to `edge` long: the long edge where it finds one
/// longer, `None` where that coast is the whole land. For land away from the map's edge ([`near_the_edge`]).
pub(super) fn treat_near(asked: &Asked<'_>, edge: i64, meter: &mut dyn Meter) -> Result<Option<Worked>, BrushError> {
    let bytes = |out: &Option<Worked>| out.as_ref().map_or(0, Worked::bytes);
    super::balanced(meter, bytes, |meter| {
        let rings = index(asked.land, meter)?;
        let bounds = rings.iter().map(|(_, b)| *b).reduce(GridRect::union);
        match bounds.zip(kept(asked.window, asked.t, asked.limits)) {
            Some((bounds, keep)) => near(&rings, (keep, extent_of(asked.limits), bounds), edge, asked, meter),
            None => Ok(Some(Worked::Out(Treated::default()))),
        }
    })
}

/// What a window is worked out of and by.
pub(super) struct Asked<'a> {
    pub land: &'a MultiPolygon,
    pub window: GridRect,
    pub t: &'a CoastTreatment,
    pub lod: Lod,
    pub limits: &'a Limits,
    pub budget: &'a TreatmentBudget,
}

/// [`treat_in`], what it holds charged to the meter's byte account as it goes.
fn treat_counted(asked: &Asked<'_>, meter: &mut dyn Meter) -> Result<Treated, BrushError> {
    let &Asked { land, window, t, lod, limits, budget } = asked;
    // Read once, paid for first: the rings' bounds (the land's), the cuts' index.
    let rings = index(land, meter)?;
    let Some(bounds) = rings.iter().map(|(_, b)| *b).reduce(GridRect::union) else { return Ok(Treated::default()) };
    let (reach, max) = (t.reach(), limits.max_extent_quanta());
    let extent = extent_of(limits);
    let Some(keep) = kept(window, t, limits) else { return Ok(Treated::default()) };
    let at_edge = near_the_edge(bounds, t, limits);
    let wider = limits.max_extent_mu().saturating_add(reach.saturating_add(QUANTA_PER_MU - 1) / QUANTA_PER_MU);
    let (limits, map) = match (at_edge, limits.with_max_extent_mu(wider)) {
        (false, _) => (*limits, extent),
        (true, Ok(wide)) => (wide, extent),
        (true, Err(_)) => {
            let edge = max.saturating_sub(reach);
            if edge <= 0 {
                // A map narrower than the treatment's reach: nothing to cut it to.
                return super::treat_metered(land, t, lod, limits, budget, meter);
            }
            (*limits, GridRect::new(GridPoint::new(-edge, -edge), GridPoint::new(edge, edge)))
        }
    };
    let limits = &limits;
    let mut edge = edge_reach(reach);
    let whole = |trimmed: bool, meter: &mut dyn Meter| -> Result<Treated, BrushError> {
        // The whole land, cut only where it would leave the map.
        let local = if holds(map, bounds) { None } else { Some(cut(&rings, map, limits, budget, meter)?) };
        let windowed = trimmed.then_some(Windowed { edge: i64::MAX, trim: keep });
        let treated = treat_with(local.as_ref().unwrap_or(land), t, lod, limits, budget, meter, windowed);
        if let Some(local) = local {
            super::let_go(meter, super::bytes_of(&local));
        }
        match treated? {
            Worked::Out(treated) => Ok(treated),
            // Nothing is longer than the longest.
            Worked::LongEdge(_) => Ok(Treated::default()),
        }
    };
    if holds(grown(grown(keep, t.change_reach()), first_slack(t)), bounds) {
        // The window holds the land with room to spare: the whole coast's treatment, cut only at
        // the map's edge.
        return whole(at_edge, meter);
    }
    for wider in 0..=LONG_EDGES {
        let cut = grown(grown(keep, t.change_reach_over(edge)), first_slack(t));
        if wider > 0 && covered(cut, bounds) * WIDER > 1.0 {
            break;
        }
        match near(&rings, (keep, map, bounds), edge, &Asked { limits, ..*asked }, meter)? {
            Some(Worked::Out(treated)) => return Ok(treated),
            Some(Worked::LongEdge(found)) => edge = found,
            None => break,
        }
    }
    whole(true, meter)
}

/// What the land of `rings`, within `bounds`, draws in `keep`, from its coast near that for edges up to `edge` long (the
/// [module](self) docs); `None` where that comes to the whole land. Nothing but what it gives stays charged.
fn near(
    rings: &[(&Ring, GridRect)],
    (keep, map, bounds): (GridRect, GridRect, GridRect),
    edge: i64,
    asked: &Asked<'_>,
    meter: &mut dyn Meter,
) -> Result<Option<Worked>, BrushError> {
    let &Asked { t, lod, limits, budget, .. } = asked;
    let near = grown(keep, t.change_reach_over(edge));
    let mut slack = first_slack(t);
    if holds(grown(near, slack), bounds) {
        return Ok(None);
    }
    // Read once: the land's edges near the window, the cuts' check.
    let checked = grown(map, -1);
    let near_checked = overlap(near, checked);
    let land_near = match near_checked {
        Some(n) => edges_near(rings, n, checked, meter)?,
        None => Vec::new(),
    };
    let listed = near_checked.map_or(0, |n| edges_bytes(rings, n));
    let out = loop {
        let wide = grown(near, slack);
        if holds(wide, bounds) {
            break None;
        }
        let Some(r) = overlap(wide, map) else { break Some(Worked::Out(Treated::default())) };
        let local = cut(rings, r, limits, budget, meter)?;
        let same = match near_checked {
            Some(n) => {
                let local_rings = index(&local, meter)?;
                let local_near = edges_near(&local_rings, n, checked, meter)?;
                super::let_go(meter, index_bytes(&local).saturating_add(edges_bytes(&local_rings, n)));
                land_near == local_near
            }
            None => true,
        };
        let treated = if same { Some(treat_with(&local, t, lod, limits, budget, meter, Some(Windowed { edge, trim: keep }))) } else { None };
        // The land cut here goes, whatever came of it.
        super::let_go(meter, super::bytes_of(&local));
        if let Some(treated) = treated {
            break Some(treated?);
        }
        slack = slack.saturating_mul(4);
    };
    super::let_go(meter, listed);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: i64, y: i64) -> GridPoint {
        GridPoint::new(x, y)
    }

    fn clipped(points: &[GridPoint], r: GridRect) -> Vec<GridPoint> {
        let mut out = Vec::new();
        clip(points, r, &mut |q| out.push(q));
        out
    }

    /// The streamed cut is the four passes of Sutherland–Hodgman one after another: a loop that
    /// leaves and comes back across every side, and one round the box, which comes back as the
    /// box's walk.
    #[test]
    fn the_streamed_cut_is_the_passes_one_after_another() {
        let r = GridRect::new(p(0, 0), p(100, 100));
        let passes = |points: &[GridPoint]| {
            let mut walk = points.to_vec();
            for side in 0..4u8 {
                let w = std::mem::take(&mut walk);
                for (&a, &b) in w.iter().zip(w.iter().cycle().skip(1)) {
                    match (inside(side, r, a), inside(side, r, b)) {
                        (true, true) => walk.push(b),
                        (true, false) => walk.push(crossing(side, r, a, b)),
                        (false, true) => walk.extend([crossing(side, r, a, b), b]),
                        (false, false) => {}
                    }
                }
            }
            walk
        };
        let star = [p(50, -40), p(70, 30), p(150, 50), p(70, 70), p(50, 150), p(30, 70), p(-50, 50), p(30, 30)];
        let around = [p(-10, -10), p(110, -10), p(110, 110), p(-10, 110)];
        for points in [&star[..], &around[..]] {
            assert_eq!(clipped(points, r), passes(points));
        }
        assert_eq!(clipped(&around, r).len(), 4, "round the box: its corners");
    }
}
