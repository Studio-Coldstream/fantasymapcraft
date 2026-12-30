//! What a virtual tabletop is told of a stored wall plan (R7 B9, HP-10 rule 3.10): the walls that stop sight, light
//! and movement, cut at their openings, the openings as ways through them, and the wall ends light goes round.
//!
//! Every place is in quanta, exactly where the plan is drawn ([`crate::stored::opening_ends`]), so the walls lie on
//! the picture's. A cave's edge stops sight too ([`Sight::rock`]), except where a room stands over it: there the room's
//! own walls do. A wall that does not block is left out with its openings and counted. An opening cannot be off its
//! wall and two walls cannot overlap ([`crate::Plan::check`]), so neither is looked for here.

use fantasymapcraft_doc::{OpeningKind, OpeningState, PlanOpening, PlanWall, WallPlan};
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon, Polygon};

use crate::BattleError;
use crate::grid::{SUB, cross, dot, strictly_on};
use crate::plan::scaled;
use crate::stored::opening_ends;

/// An opening as a way through its wall.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Way {
    pub opening: u64,
    pub kind: OpeningKind,
    pub state: OpeningState,
    /// Its ends on its wall's line, from the wall's start.
    pub ends: (GridPoint, GridPoint),
}

/// The end of a blocking wall that no other wall meets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LooseEnd {
    pub wall: u64,
    pub at: GridPoint,
    /// The wall it stops less than half a cell short of, as if it were meant to meet it.
    pub near: Option<u64>,
}

/// What stops sight on a plan, and what lets it through.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sight {
    /// The stretches of blocking walls between their openings, each with its wall's id, by wall and along it.
    pub walls: Vec<(u64, GridPoint, GridPoint)>,
    /// The faces of rock round the caves, outside the rooms, each a line of two points or more.
    pub rock: Vec<Vec<GridPoint>>,
    /// By opening id.
    pub ways: Vec<Way>,
    /// By wall id, its start before its end.
    pub loose: Vec<LooseEnd>,
    /// The walls left out for not blocking.
    pub unblocking: usize,
    /// The secret doors written as wall.
    pub secret: usize,
    /// The openings cut short, or left out, by another that begins before them on the same wall.
    pub overlapped: usize,
}

/// What stops sight on `plan` and round `caves`, in the order they are drawn: one drawn over another covers the rock
/// in it and has its own. A secret door is wall, as players see it, unless
/// `secret_doors`.
pub fn sight(plan: &WallPlan, caves: &[&MultiPolygon], secret_doors: bool) -> Result<Sight, BattleError> {
    let q = plan.sub_quanta();
    let mut out = Sight { rock: rock(plan, caves)?, ..Sight::default() };
    let mut openings: Vec<_> = plan.openings.iter().collect();
    openings.sort_unstable_by_key(|o| (o.host, o.at, o.id));
    for w in &plan.walls {
        if !w.blocks {
            out.unblocking += 1;
            continue;
        }
        // How far along the wall is written, in its sub-cells and as a place.
        let (mut done, mut from) = (0, scaled(w.a, q)?);
        let first = openings.partition_point(|o| o.host < w.id);
        for o in openings.iter().skip(first).take_while(|o| o.host == w.id) {
            if o.kind == OpeningKind::SecretDoor && !secret_doors {
                out.secret += 1;
                continue;
            }
            // Two openings may overlap: the first keeps its whole width.
            let (start, end) = (o.at.max(done), o.at.saturating_add(o.width));
            out.overlapped += usize::from(start > o.at);
            if start >= end {
                continue;
            }
            let ends = opening_ends(plan, &PlanOpening { at: start, width: end - start, ..**o })?;
            if from != ends.0 {
                out.walls.push((w.id, from, ends.0));
            }
            (done, from) = (end, ends.1);
            out.ways.push(Way { opening: o.id, kind: o.kind, state: o.state, ends });
        }
        let to = scaled(w.b, q)?;
        if from != to {
            out.walls.push((w.id, from, to));
        }
        for (at, other) in [(w.a, w.b), (w.b, w.a)] {
            // A wall that runs into the rock ends in it; its end in the cave is open.
            let sealed = || -> Result<bool, BattleError> {
                let (a, b) = (scaled(at, q)?, scaled(other, q)?);
                Ok(!caves.iter().any(|cave| within(cave, (a.x as f64, a.y as f64)))
                    && out.rock.iter().any(|l| l.array_windows().any(|&[c, d]| crosses(a, b, c, d))))
            };
            if let Some(near) = loose(plan, w, at, other)
                && !sealed()?
            {
                out.loose.push(LooseEnd { wall: w.id, at: scaled(at, q)?, near });
            }
        }
    }
    out.ways.sort_unstable_by_key(|way| way.opening);
    Ok(out)
}

/// Whether the segments `a`–`b` and `c`–`d` meet.
fn crosses(a: GridPoint, b: GridPoint, c: GridPoint, d: GridPoint) -> bool {
    let apart = |p: i128, q: i128| (p > 0 && q > 0) || (p < 0 && q < 0);
    let boxed = |p: GridPoint, q: GridPoint| (p.x.min(q.x), p.x.max(q.x), p.y.min(q.y), p.y.max(q.y));
    let (m, n) = (boxed(a, b), boxed(c, d));
    m.0 <= n.1 && n.0 <= m.1 && m.2 <= n.3 && n.2 <= m.3 && !apart(cross(a, b, c), cross(a, b, d)) && !apart(cross(c, d, a), cross(c, d, b))
}

/// The edges of `caves` outside the rooms of `plan` and the caves drawn after theirs, each stretch a line, without the points that move it less than a
/// thirty-second of a cell.
fn rock(plan: &WallPlan, caves: &[&MultiPolygon]) -> Result<Vec<Vec<GridPoint>>, BattleError> {
    if caves.is_empty() {
        return Ok(Vec::new());
    }
    let rooms: Vec<(GridRect, MultiPolygon)> =
        crate::stored::drawn(plan)?.floors.into_iter().filter_map(|(_, _, floor)| Some((floor.bounds()?, floor))).collect();
    let later: Vec<Option<GridRect>> = caves.iter().map(|c| c.bounds()).collect();
    let mut out: Vec<Vec<GridPoint>> = Vec::new();
    let rings = caves.iter().enumerate().flat_map(|(k, c)| c.polygons().iter().flat_map(Polygon::rings).map(move |r| (k, r)));
    for (k, ring) in rings {
        let over = || {
            let caves = caves.iter().zip(&later).skip(k + 1).filter_map(|(&c, b)| Some((b.as_ref()?, c)));
            rooms.iter().map(|(b, f)| (b, f)).chain(caves)
        };
        let points = ring.points();
        let first = out.len();
        for (i, &a) in points.iter().enumerate() {
            let b = points.get(i + 1).or(points.first()).copied().unwrap_or(a);
            let mut pieces = vec![(a, b)];
            for (bounds, floor) in over() {
                if GridRect::bounding([a, b]).is_some_and(|r| r.intersects(bounds)) {
                    pieces = pieces.into_iter().flat_map(|(a, b)| outside(a, b, floor)).collect();
                }
            }
            for (a, b) in pieces {
                match out.get_mut(first..).and_then(|of| of.last_mut()) {
                    Some(line) if line.last() == Some(&a) => line.push(b),
                    _ => out.push(vec![a, b]),
                }
            }
        }
        // The stretch the ring starts in the middle of is one line.
        if out.len() > first + 1 && out.last().and_then(|l| l.last()) == out.get(first).and_then(|l| l.first()) {
            let start = out.swap_remove(first);
            // The last line is now where the first was.
            if let Some(line) = out.get_mut(first) {
                line.extend(start.into_iter().skip(1));
            }
        }
    }
    let fine = plan.sub_quanta() / 2;
    Ok(out.into_iter().map(|line| simpler(&line, fine)).collect())
}

/// The edges of `area`'s rings.
fn edges(area: &MultiPolygon) -> impl Iterator<Item = (GridPoint, GridPoint)> {
    area.rings().flat_map(|r| r.points().iter().zip(r.points().iter().cycle().skip(1))).map(|(&c, &d)| (c, d))
}

/// Whether the place (`x`, `y`) is in `area`: a ray to the right crosses an odd number of its edges.
fn within(area: &MultiPolygon, (x, y): (f64, f64)) -> bool {
    let over = |(c, d): &(GridPoint, GridPoint)| {
        let (cx, cy, dx, dy) = (c.x as f64, c.y as f64, d.x as f64, d.y as f64);
        (cy > y) != (dy > y) && x < cx + (y - cy) / (dy - cy) * (dx - cx)
    };
    edges(area).filter(over).count() % 2 == 1
}

/// The parts of `a`–`b` outside `floor`.
fn outside(a: GridPoint, b: GridPoint, floor: &MultiPolygon) -> Vec<(GridPoint, GridPoint)> {
    let mut cuts = vec![0.0, 1.0];
    for (c, d) in edges(floor).filter(|&(c, d)| crosses(a, b, c, d)) {
        let (p, q) = (cross(c, d, a) as f64, cross(c, d, b) as f64);
        if p != q {
            cuts.push((p / (p - q)).clamp(0.0, 1.0));
        }
    }
    cuts.sort_unstable_by(f64::total_cmp);
    let at = |t: f64| (a.x as f64 + t * (b.x as f64 - a.x as f64), a.y as f64 + t * (b.y as f64 - a.y as f64));
    let place = |t: f64| {
        let (x, y) = at(t);
        GridPoint::new(x.round_ties_even() as i64, y.round_ties_even() as i64)
    };
    let mut out: Vec<(GridPoint, GridPoint)> = Vec::new();
    for &[s, t] in cuts.array_windows() {
        let (p, q) = (if s == 0.0 { a } else { place(s) }, if t == 1.0 { b } else { place(t) });
        if p == q || within(floor, at((s + t) / 2.0)) {
            continue;
        }
        match out.last_mut() {
            Some(last) if last.1 == p => last.1 = q,
            _ => out.push((p, q)),
        }
    }
    out
}

/// `line` with only the points it needs to stay within `fine` quanta of them all, its ends kept (Douglas–Peucker; a
/// closed line from its first point to the one farthest from it and back).
fn simpler(line: &[GridPoint], fine: i64) -> Vec<GridPoint> {
    let far = |i: usize, j: usize| -> Option<usize> {
        let (&a, &b) = (line.get(i)?, line.get(j)?);
        let way = |p: GridPoint| (p.x as f64 - a.x as f64, p.y as f64 - a.y as f64);
        let to = way(b);
        let long = to.0 * to.0 + to.1 * to.1;
        // Squared distance from the segment.
        let off = |p: GridPoint| {
            let p = way(p);
            let along = if long > 0.0 { ((p.0 * to.0 + p.1 * to.1) / long).clamp(0.0, 1.0) } else { 0.0 };
            let d = (p.0 - along * to.0, p.1 - along * to.1);
            d.0 * d.0 + d.1 * d.1
        };
        let (k, d) = (i + 1..j).filter_map(|k| Some((k, off(*line.get(k)?)))).max_by(|(_, a), (_, b)| a.total_cmp(b))?;
        (d > (fine as f64) * (fine as f64)).then_some(k)
    };
    let mut keep = vec![false; line.len()];
    let mut spans = vec![(0, line.len().saturating_sub(1))];
    while let Some((i, j)) = spans.pop() {
        for end in [i, j] {
            if let Some(k) = keep.get_mut(end) {
                *k = true;
            }
        }
        if let Some(k) = far(i, j) {
            spans.extend([(i, k), (k, j)]);
        }
    }
    line.iter().zip(keep).filter(|(_, k)| *k).map(|(&p, _)| p).collect()
}

/// Whether no other wall meets `w` at its end `at` (its other end is `other`), and then the wall it nearly meets.
fn loose(plan: &WallPlan, w: &PlanWall, at: GridPoint, other: GridPoint) -> Option<Option<u64>> {
    let meets = |v: &PlanWall, p: GridPoint| v.a == p || v.b == p || strictly_on(v.a, v.b, p);
    let half = SUB / 2;
    let boxed = |v: &PlanWall| {
        let (x, y) = ((v.a.x.min(v.b.x), v.a.x.max(v.b.x)), (v.a.y.min(v.b.y), v.a.y.max(v.b.y)));
        at.x >= x.0 - half && at.x <= x.1 + half && at.y >= y.0 - half && at.y <= y.1 + half
    };
    let beside: Vec<&PlanWall> = plan.walls.iter().filter(|v| v.id != w.id && boxed(v)).collect();
    if beside.iter().any(|v| meets(v, at)) {
        return None;
    }
    // One it meets at its other end is near for being short.
    Some(beside.iter().find(|v| !meets(v, other) && within_half_cell(v, at)).map(|v| v.id))
}

/// Whether `p` is less than half a cell from wall `v`.
fn within_half_cell(v: &PlanWall, p: GridPoint) -> bool {
    let reach = i128::from(SUB / 2) * i128::from(SUB / 2);
    let apart = |a: GridPoint| dot(a, p, p);
    let along = dot(v.a, v.b, p);
    let long = dot(v.a, v.b, v.b);
    if along <= 0 {
        apart(v.a) < reach
    } else if along >= long {
        apart(v.b) < reach
    } else {
        let c = cross(v.a, v.b, p);
        c * c < reach * long
    }
}
