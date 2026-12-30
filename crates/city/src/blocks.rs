//! Blocks: the ground that streets enclose, with walls, water and other obstacles where those close it.
//!
//! The streets' ground (their lines at their full width, with blunt ends) and the obstacles are joined into one
//! region by `geom`'s exact booleans; what that region goes round, its holes, is enclosed. So open ground about a
//! town is no block, a lane that only just reaches a wide street's edge closes one, and a square is none, being an
//! obstacle itself.
//!
//! **What a block is after an edit.** A block has no key, and nothing hangs on one: what stands in it is keyed by
//! the stretches of street beside it ([`crate::HouseKey`], [`crate::BackKey`]), which an edit leaves alone. A block is known by its
//! [`Block::sides`]. When a street in it moves, the sides are the same ones; when a new street splits it, each part has
//! some of the old sides and the new street's; when a street goes, the two blocks beside it become one with the sides of both but
//! for that street's.

use std::collections::BTreeSet;

use fantasymapcraft_base::Limits;
use fantasymapcraft_base::canon::to_grid;
use fantasymapcraft_geom::{BooleanBudget, GridPoint, GridRect, MultiPolygon, Ring, Winding};

use crate::ground::{Cells, Roads, Segment};
use crate::lots::Plan;
use crate::plane::{P, Q, add, dot, length, of, outward, sub, unit};
use crate::{CityBudget, CityError, MAX_POINTS, MIN_HOUSE_MU, Meter, Side, StepKey, Town, at_most};

/// Ground enclosed by streets, and by whatever else closes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    /// Up to the streets' edges. What stands in it without reaching its edge (a church, a lane that begins there) is not cut out.
    pub ground: Ring,
    /// The sides of streets that face it, in order: each stretch by the step it starts at.
    pub sides: Vec<(StepKey, Side)>,
}

/// The least half width a street's ground has here, in quanta, so one without width closes a block too.
const LEAST_HALF: f64 = 4.0;
/// The tangent of 22.5°: the corners of an eight-sided end.
const BLUNT: f64 = std::f64::consts::SQRT_2 - 1.0;

/// Every block of a town, whether or not its streets have rows, in the order of their first points.
pub fn blocks(town: &Town, limits: &Limits, budget: &CityBudget) -> Result<Vec<Block>, CityError> {
    let plan = Plan::new(town, limits, budget)?;
    let holes = enclosed(&plan.segments, &town.obstacles, limits, budget)?;
    let (mut cells, mut meter) = (Cells::new(budget), Meter::new(budget));
    let roads = Roads::new(plan.segments.clone(), plan.side(), &mut cells)?;
    let mut out = Vec::new();
    for ground in holes {
        let mut sides = BTreeSet::new();
        for (a, b) in ground.edges() {
            let found = beside(&roads, a, b, &mut meter)?;
            sides.extend(found.into_iter().filter_map(|(i, side)| Some((plan.stretches.get(i as usize)?.a, side))));
        }
        // Ground that only obstacles enclose, such as a courtyard, is theirs.
        if !sides.is_empty() {
            out.push(Block { ground, sides: sides.into_iter().collect() });
        }
    }
    Ok(out)
}

/// The stretches whose edge runs along the line from `a` to `b` for a while, and which of their sides it is; none on an obstacle's
/// edge or at a street's end.
fn beside(roads: &Roads, a: GridPoint, b: GridPoint, meter: &mut Meter) -> Result<Vec<(u32, Side)>, CityError> {
    let mut out = Vec::new();
    for s in roads.near(GridRect::new(a, b), LEAST_HALF, meter)? {
        let Some(u) = unit(sub(of(s.b), of(s.a))) else { continue };
        let local = |p: GridPoint| [dot(sub(of(p), of(s.a)), u), dot(sub(of(p), of(s.a)), outward(u))];
        let (p, q, long) = (local(a), local(b), local(s.b)[0]);
        let (from, to) = (p[0].min(q[0]).max(0.0), p[0].max(q[0]).min(long));
        if to - from < 1.0 {
            continue;
        }
        // The line's distance to the left of the street's where the two begin and end to run side by side.
        let off = [from, to].map(|x| p[1] + (q[1] - p[1]) * ((x - p[0]) / (q[0] - p[0])));
        let edge = s.half.max(LEAST_HALF);
        for (side, at) in [(Side::Left, edge), (Side::Right, -edge)] {
            if off.iter().all(|y| (y - at).abs() <= LEAST_HALF) {
                out.push((s.stretch, side));
            }
        }
    }
    Ok(out)
}

/// What streets and obstacles together go round, by the streets' lines: the holes of their joint ground.
pub(crate) fn enclosed(segments: &[Segment], obstacles: &[MultiPolygon], limits: &Limits, budget: &CityBudget) -> Result<Vec<Ring>, CityError> {
    let vertices = obstacles.iter().flat_map(MultiPolygon::rings).map(|r| r.points().len() as u64).sum();
    at_most("obstacle vertices", vertices, budget.max_vertices, MAX_POINTS)?;
    let mut loops: Vec<Vec<GridPoint>> = runs(segments).iter().filter_map(|r| corridor(r, limits)).collect();
    loops.extend(obstacles.iter().flat_map(MultiPolygon::rings).map(|r| r.points().to_vec()));
    let most = |n: u64| usize::try_from(n).unwrap_or(usize::MAX);
    let cap = BooleanBudget { max_segment_pairs: most(budget.max_checks.min(crate::MAX_CHECKS)), ..BooleanBudget::default() };
    let joined = MultiPolygon::from_loops(&loops, limits, &cap)?;
    // Where two shapes nearly meet, a sliver may be left between them that holds nothing.
    let holds = |r: &&Ring| r.twice_area().abs() as f64 >= 2.0 * (MIN_HOUSE_MU * Q) * (MIN_HOUSE_MU * Q);
    let mut holes: Vec<Ring> =
        joined.polygons().iter().flat_map(|p| p.holes()).filter(holds).map(|h| h.clone().with_winding(Winding::CounterClockwise)).collect();
    holes.sort_unstable();
    Ok(holes)
}

/// The line of a stretch, or a part of it that bends so gently that its two edges are lines of as many pieces;
/// the direction of each piece, and half the width.
struct Run {
    line: Vec<GridPoint>,
    along: Vec<P>,
    half: f64,
}

/// The cosine of the sharpest bend (about 25°) inside a run.
const GENTLE: f64 = 0.9;

/// The streets' lines cut into runs: one piece after another while each goes on from the last, bends little for its length and
/// width, and runs less than a right angle off the first. So no run's edge turns back on itself.
fn runs(segments: &[Segment]) -> Vec<Run> {
    let mut out: Vec<(u32, Run)> = Vec::new();
    let mut long = 0.0;
    for s in segments {
        let (half, d) = (s.half.max(LEAST_HALF), sub(of(s.b), of(s.a)));
        let (u, now) = (unit(d).unwrap_or([1.0, 0.0]), length(d));
        let on = out.last_mut().filter(|(stretch, _)| *stretch == s.stretch).map(|o| &mut o.1).filter(|r| {
            let (first, last) = (r.along.first().copied().unwrap_or(u), r.along.last().copied().unwrap_or(u));
            let turn = dot(last, u);
            // What the bend takes off both pieces on its inside.
            let takes = half * dot(outward(last), u).abs() / (1.0 + turn.max(0.0));
            r.line.last() == Some(&s.a) && turn > GENTLE && dot(first, u) > 0.0 && 2.0 * takes + LEAST_HALF < now.min(long)
        });
        match on {
            Some(r) => {
                r.line.push(s.b);
                r.along.push(u);
            }
            None => out.push((s.stretch, Run { line: vec![s.a, s.b], along: vec![u], half })),
        }
        long = now;
    }
    out.into_iter().map(|o| o.1).collect()
}

/// The ground of one run of a street, its ends blunted to eight-sided ones that hold the round ones it is drawn with; cut
/// to the map's square.
fn corridor(r: &Run, limits: &Limits) -> Option<Vec<GridPoint>> {
    let (h, t, most) = (r.half, r.half * BLUNT, limits.max_extent_quanta());
    let grid = |p: P| Some(GridPoint::new(to_grid(p[0])?.clamp(-most, most), to_grid(p[1])?.clamp(-most, most)));
    let at = |p: GridPoint, u: P, x: f64, y: f64| add(add(of(p), u, x), outward(u), y);
    let (first, last) = (*r.along.first()?, *r.along.last()?);
    let (a, b) = (*r.line.first()?, *r.line.last()?);
    // Where the edges of two pieces meet, `y` off the line.
    let bend = |i: usize, y: f64| {
        let (u, v) = (r.along.get(i)?, r.along.get(i + 1)?);
        let n = add(outward(*u), outward(*v), 1.0);
        Some(add(of(*r.line.get(i + 1)?), n, y / (1.0 + dot(*u, *v))))
    };
    let bends = r.along.len() - 1;
    let right = (0..bends).map(|i| bend(i, -h));
    let left = (0..bends).rev().map(|i| bend(i, h));
    let end = [(t, -h), (h, -t), (h, t), (t, h)].map(|(x, y)| Some(at(b, last, x, y)));
    let start = [(-t, h), (-h, t), (-h, -t), (-t, -h)].map(|(x, y)| Some(at(a, first, x, y)));
    right.chain(end).chain(left).chain(start).map(|p| grid(p?)).collect()
}
