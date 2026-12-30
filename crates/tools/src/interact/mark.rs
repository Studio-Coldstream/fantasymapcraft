//! What marks a thing that is selected or under the pointer: the edge of what a person sees of it, once (D334). A thing is drawn
//! with more than its edge: stones, boards, tufts, ripples and furrows on an area, soft bands inside its edge, a casing round a road
//! and dashes along it, a room's shadows. None of that is marked, nor what a clip hides of it.
//!
//! - An area by what it is filled with: an area of ground, a realm or a town's wall by its ground, anything else by all its fills
//!   together, a line by its band (its casing, or its fill), without its bridges and fords. What lies in a clip of its own inside the
//!   thing is laid on it and not marked. A line of dashes alone is marked by the band they lie in, a cave by the outer edge of its rock.
//! - A Battle map's rooms and walls ([`plan`]): the outer edge of their floors and walls together, notched where a door, a window or an
//!   arch is, and round each of those between two rooms. Some of its rooms, or one wall, likewise, as if they were all there is ([`part`]).
//! - A title, a scale bar, a key, a frame: the box round it.
//!
//! A mark ends where the thing is seen to end: at the coast, the paper's edge or a frame that ends the map ([`cut`]). A thing that is wholly
//! hidden there has none. What cannot be worked out within [`STEPS`] is marked by the whole outlines of its fills, and is not kept.
//!
//! Symbols and names are marked by the hit index and the canvas themselves.

use std::collections::BTreeSet;
use std::sync::Arc;

use fantasymapcraft_base::{Limits, Mu, QUANTA_PER_MU};
use fantasymapcraft_derive::build::land_around;
use fantasymapcraft_derive::{DeriveError, Work};
use fantasymapcraft_doc::{Line, LineShape, Object, Payload, SurfaceKind, WallPlan};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GridPoint, MultiPolygon, Polygon, Ring, boolean};

use super::select::{crosses, lies_round};

/// The most steps the mark of one thing takes, so what else is selected changes nothing of it.
pub(super) const STEPS: u64 = 4_000_000;
/// The most steps the marks of one call take together; the things left then are marked by their whole outlines until they are asked for again.
pub(super) const STEPS_A_CALL: u64 = 16_000_000;

fn budget() -> BooleanBudget {
    BooleanBudget { max_vertices: 200_000, max_segment_pairs: 1 << 20, ..BooleanBudget::default() }
}

fn points(m: &MultiPolygon) -> u64 {
    m.rings().map(|r| u64::try_from(r.points().len()).unwrap_or(u64::MAX)).fold(0, u64::saturating_add)
}

/// The bytes `m` holds, an upper bound.
pub(super) fn bytes(m: &MultiPolygon) -> u64 {
    let rings = u64::try_from(m.rings().count()).unwrap_or(u64::MAX);
    points(m).saturating_mul(2 * size_of::<GridPoint>() as u64).saturating_add(rings.saturating_mul(256)).saturating_add(64)
}

/// One path a thing is drawn with.
pub(super) struct Part<'a> {
    pub geom: &'a Arc<MultiPolygon>,
    /// Half the width of a line along it; `None` where it is filled.
    pub half: Option<i64>,
    /// How many of the thing's own clips it is in.
    pub depth: usize,
    /// Every clip it is in, outermost first.
    pub clips: Vec<&'a Arc<MultiPolygon>>,
}

/// A thing's mark.
pub(super) struct Marked {
    /// Empty for a thing of which nothing is seen.
    pub areas: Vec<Arc<MultiPolygon>>,
    /// Worked out whole here, not one of its parts as it is: worth keeping.
    pub made: bool,
}

/// The parts of `object` its mark is made of: those that say how far it reaches (see the [module](self) docs).
fn structure<'p, 'a>(object: Option<&Object>, parts: &'p [Part<'a>]) -> Vec<&'p Part<'a>> {
    // What is in more clips of its own than the rest is laid on it.
    let least = parts.iter().map(|p| p.depth).min().unwrap_or(0);
    let on = |filled: bool| parts.iter().filter(move |p| p.depth == least && p.half.is_none() == filled);
    let mut found: Vec<&Part<'_>> = on(true).collect();
    if found.is_empty() {
        found.extend(on(false));
    }
    let size = |p: &Part<'_>| p.geom.bounds().map_or(0, |b| (i128::from(b.max().x) - i128::from(b.min().x)) * (i128::from(b.max().y) - i128::from(b.min().y)));
    match object.map(|o| o.payload()) {
        // Its ground comes first, furrows and all else on it after.
        Some(Payload::Surface(_) | Payload::Realm(_) | Payload::Wall(_)) => found.truncate(1),
        // Its band runs its whole length; its bridges and fords are on it, however far they stick out to the sides.
        Some(Payload::Line(_)) => {
            let band = found.iter().copied().reduce(|a, b| if size(b) > size(a) { b } else { a });
            found = band.into_iter().collect();
        }
        _ => {}
    }
    let mut seen = std::collections::BTreeSet::new();
    found.retain(|p| seen.insert(Arc::as_ptr(p.geom).addr()));
    found
}

/// The mark of `object`, drawn with `parts` (see the [module](self) docs), worked out within what is left of `work`.
pub(super) fn of(object: Option<&Object>, parts: &[Part<'_>], limits: &Limits, work: &mut Work<'_>) -> Marked {
    let structure = structure(object, parts);
    match whole(object, parts, &structure, limits, work) {
        Some(marked) => marked,
        None => Marked { areas: structure.iter().map(|p| Arc::clone(p.geom)).collect(), made: false },
    }
}

/// [`of`], `None` where any of it cannot be worked out.
fn whole(object: Option<&Object>, parts: &[Part<'_>], structure: &[&Part<'_>], limits: &Limits, work: &mut Work<'_>) -> Option<Marked> {
    let Some(first) = structure.first() else { return Some(Marked { areas: Vec::new(), made: false }) };
    let payload = object.map(|o| o.payload());
    let mut made = true;
    let area = match (payload, structure) {
        (Some(Payload::Line(l)), _) if is_dashed(l) => Arc::new(dashed(l, limits, work)?),
        (Some(Payload::Surface(s)), _) if s.kind == SurfaceKind::Cave => {
            let rock = parts.iter().filter(|p| p.depth == first.depth).filter_map(|p| p.half).max().unwrap_or(0);
            Arc::new(grown(first.geom, rock, limits, work)?)
        }
        (_, [one]) => {
            made = false;
            Arc::clone(one.geom)
        }
        _ => {
            let rings: Vec<&[GridPoint]> = structure.iter().flat_map(|p| p.geom.rings()).map(Ring::points).collect();
            work.spend(structure.iter().map(|p| points(p.geom)).fold(0, u64::saturating_add).saturating_mul(16)).ok()?;
            Arc::new(MultiPolygon::from_loops(&rings, limits, &budget()).ok()?)
        }
    };
    // They lie in the same clips but for the ground of one, so those of the first are those of all.
    let areas = cut(vec![area], &first.clips, limits, work)?;
    Some(Marked { made: made || areas.1, areas: areas.0 })
}

/// What of `areas` lies in every one of `clips`, those of which nothing does left out, and whether any was cut; `None` where it cannot
/// be worked out.
pub(super) fn cut(areas: Vec<Arc<MultiPolygon>>, clips: &[&Arc<MultiPolygon>], limits: &Limits, work: &mut Work<'_>) -> Option<(Vec<Arc<MultiPolygon>>, bool)> {
    let (mut out, mut any) = (Vec::with_capacity(areas.len()), false);
    'areas: for mut area in areas {
        for clip in clips {
            match within(&area, clip, limits, work)? {
                Within::All => {}
                Within::Some(left) => (area, any) = (Arc::new(left), true),
                Within::None => {
                    any = true;
                    continue 'areas;
                }
            }
        }
        out.push(area);
    }
    Some((out, any))
}

/// `area` grown by `half` quanta.
fn grown(area: &MultiPolygon, half: i64, limits: &Limits, work: &mut Work<'_>) -> Option<MultiPolygon> {
    work.spend(points(area).saturating_mul(64)).ok()?;
    let by = half as f64 / QUANTA_PER_MU as f64;
    fantasymapcraft_geom::grow(area, Mu(by), Mu((by / 16.0).max(0.01)), limits, &budget()).ok()
}

/// How much of an area lies in a clip.
enum Within {
    All,
    Some(MultiPolygon),
    None,
}

/// What of `area` lies in `clip`; `None` where it cannot be worked out.
fn within(area: &Arc<MultiPolygon>, clip: &Arc<MultiPolygon>, limits: &Limits, work: &mut Work<'_>) -> Option<Within> {
    let Some(bounds) = area.bounds() else { return Some(Within::None) };
    work.spend(points(clip)).ok()?;
    // With no edge of the clip through the box round it, it lies in it whole or not at all.
    if !clip.rings().flat_map(Ring::edges).any(|(a, b)| crosses(a, b, bounds)) {
        return Some(if lies_round(clip.rings().flat_map(Ring::edges), bounds) { Within::All } else { Within::None });
    }
    // Of a long coast only what is near the other is read.
    let near = land_around(clip, bounds, limits, work).ok()?;
    let area = match clip.bounds() {
        Some(b) => land_around(area, b, limits, work).ok()?,
        None => return Some(Within::None),
    };
    work.spend(points(&area).saturating_add(points(&near)).saturating_mul(16)).ok()?;
    let left = boolean(&area, &near, BoolOp::Intersection, limits, &budget()).ok()?;
    Some(if left.is_empty() { Within::None } else { Within::Some(left) })
}

/// Whether `line` is drawn as dashes alone.
fn is_dashed(line: &Line) -> bool {
    matches!(&line.shape, LineShape::Route { style, .. } if style.dash.is_some() && style.casing_mu <= 0.0 && style.fill_mu <= 0.0)
}

/// The band a line of dashes alone runs in.
fn dashed(line: &Line, limits: &Limits, work: &mut Work<'_>) -> Option<MultiPolygon> {
    let LineShape::Route { style, .. } = &line.shape else { return None };
    let dash = style.dash?;
    work.spend(u64::try_from(line.steps.len()).unwrap_or(u64::MAX).saturating_mul(256)).ok()?;
    let band = fantasymapcraft_lines::RouteStyle { casing: Mu(dash.width_mu), fill: Mu(0.0), dash: None };
    let smooth = fantasymapcraft_derive::build::route_smooth(line);
    let route = fantasymapcraft_lines::curved_route(&line.steps, smooth, &band, limits, &fantasymapcraft_derive::build::lines_budget()).ok()?;
    Some(route.casing).filter(|c| !c.is_empty())
}

/// Which parts of a Battle map's plan are drawn: a hidden layer hides its own.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Shows {
    pub floors: bool,
    pub walls: bool,
    pub openings: bool,
}

/// What `plan` is of some of its rooms, or of one wall, alone.
pub(crate) fn part(plan: &WallPlan, rooms: &BTreeSet<u64>, wall: Option<u64>) -> WallPlan {
    part_with(plan, rooms, &wall.into_iter().collect())
}

/// [`part`], with several `walls` besides.
pub(crate) fn part_with(plan: &WallPlan, rooms: &BTreeSet<u64>, walls: &BTreeSet<u64>) -> WallPlan {
    let mut out = plan.clone();
    out.rooms.retain(|r| rooms.contains(&r.id));
    out.walls.retain_mut(|w| {
        for side in [&mut w.left, &mut w.right] {
            *side = side.filter(|r| rooms.contains(r));
        }
        w.free |= walls.contains(&w.id);
        walls.contains(&w.id) || w.left.is_some() || w.right.is_some()
    });
    let left: BTreeSet<u64> = out.walls.iter().map(|w| w.id).collect();
    out.openings.retain(|o| left.contains(&o.host));
    out
}

/// The mark of a Battle map's plan (see the [module](self) docs). One too intricate to be made one is marked by its floors and
/// walls each.
pub(crate) fn plan(plan: &WallPlan, shows: Shows, limits: &Limits, work: &mut Work<'_>) -> Result<Vec<Arc<MultiPolygon>>, DeriveError> {
    let size = plan.walls.len().saturating_add(plan.openings.len());
    work.spend(u64::try_from(size).unwrap_or(u64::MAX).saturating_mul(64))?;
    let Ok(drawn) = fantasymapcraft_battle::stored::drawn(plan) else { return Ok(Vec::new()) };
    let floors = drawn.floors.into_iter().filter(|_| shows.floors).map(|(_, _, g)| g);
    let parts: Vec<MultiPolygon> = floors.chain(drawn.walls.into_iter().filter(|_| shows.walls).map(|(_, _, g)| g)).collect();
    let apart = |parts: Vec<MultiPolygon>| parts.into_iter().map(Arc::new).collect();
    let rings: Vec<&[GridPoint]> = parts.iter().flat_map(MultiPolygon::rings).map(Ring::points).collect();
    work.spend(parts.iter().map(points).sum::<u64>().saturating_mul(16))?;
    let Ok(whole) = MultiPolygon::from_loops(&rings, limits, &budget()) else { return Ok(apart(parts)) };
    if whole.is_empty() {
        return Ok(Vec::new());
    }
    let gaps: Vec<Polygon> = drawn.gaps.iter().filter(|_| shows.openings && shows.walls).flat_map(|g| g.region.polygons().iter().cloned()).collect();
    if gaps.is_empty() {
        return Ok(vec![Arc::new(whole)]);
    }
    let gaps = MultiPolygon::new(gaps);
    work.spend(points(&whole).saturating_add(points(&gaps)).saturating_mul(16))?;
    let cut = boolean(&whole, &gaps, BoolOp::Difference, limits, &budget()).ok().filter(|c| !c.is_empty());
    Ok(vec![Arc::new(cut.unwrap_or(whole))])
}

#[cfg(test)]
mod tests {
    use fantasymapcraft_derive::{Budget, CancelToken, NoProgress};

    use super::*;

    fn shape(loops: &[&[[i64; 2]]]) -> Arc<MultiPolygon> {
        let loops: Vec<Vec<GridPoint>> = loops.iter().map(|l| l.iter().map(|p| GridPoint::new(p[0] * 1024, p[1] * 1024)).collect()).collect();
        Arc::new(MultiPolygon::from_loops(&loops, &Limits::default(), &budget()).unwrap())
    }

    fn square(x: i64, y: i64, side: i64) -> Arc<MultiPolygon> {
        shape(&[&[[x, y], [x + side, y], [x + side, y + side], [x, y + side]]])
    }

    fn marked(parts: &[&Arc<MultiPolygon>], clips: &[&Arc<MultiPolygon>], steps: u64) -> Marked {
        let parts: Vec<Part<'_>> = parts.iter().map(|&geom| Part { geom, half: None, depth: 0, clips: clips.to_vec() }).collect();
        let cancel = CancelToken::new();
        of(None, &parts, &Limits::default(), &mut Work::new(Budget::new(steps).unwrap(), &cancel, &NoProgress))
    }

    /// Two parts that overlap have one edge round both, and one in the empty middle of another, inside its box, has its own.
    #[test]
    fn parts_are_told_apart_by_their_shapes_not_their_boxes() {
        let together = marked(&[&square(0, 0, 10), &square(5, 5, 10)], &[], STEPS);
        assert_eq!(together.areas.iter().map(|a| a.rings().count()).sum::<usize>(), 1);
        let bay = shape(&[&[[0, 0], [30, 0], [30, 5], [5, 5], [5, 25], [30, 25], [30, 30], [0, 30]]]);
        let inside = square(15, 10, 5);
        let both = marked(&[&bay, &inside], &[], STEPS);
        assert_eq!(both.areas.iter().map(|a| a.rings().count()).sum::<usize>(), 2);
    }

    /// What lies in a clip's hole, or in one clip and not the next, has no mark; what lies in all of them has it as it is.
    #[test]
    fn what_a_clip_hides_has_no_mark() {
        let holed = shape(&[&[[0, 0], [40, 0], [40, 40], [0, 40]], &[[10, 10], [10, 30], [30, 30], [30, 10]]]);
        let (hidden, seen, far) = (square(15, 15, 5), square(2, 2, 5), square(100, 100, 5));
        assert!(marked(&[&hidden], &[&holed], STEPS).areas.is_empty());
        assert!(marked(&[&seen], &[&holed, &far], STEPS).areas.is_empty());
        assert_eq!(marked(&[&seen], &[&holed], STEPS).areas, vec![Arc::clone(&seen)]);
        let half = marked(&[&square(5, 15, 10)], &[&holed], STEPS);
        assert_eq!(half.areas.iter().filter_map(|a| a.bounds()).map(|b| b.max().x / 1024).collect::<Vec<_>>(), [10], "up to the hole");
    }

    /// Whatever the steps end at, the mark is whole, cut by every clip or by none, and only the cut one is to be kept.
    #[test]
    fn a_mark_cut_short_is_the_whole_outline_and_not_kept() {
        let (area, left, top) = (square(0, 0, 40), square(-20, -20, 40), square(-30, -30, 45));
        let full = marked(&[&area], &[&left, &top], STEPS);
        assert!(full.made && full.areas != [Arc::clone(&area)]);
        let mut short = 0;
        for steps in 1..2_000 {
            let some = marked(&[&area], &[&left, &top], steps);
            if some.made {
                assert_eq!(some.areas, full.areas, "in {steps} steps");
            } else {
                short += 1;
                assert_eq!(some.areas, [Arc::clone(&area)], "in {steps} steps");
            }
        }
        assert!(short > 0 && short < 1_999, "{short}");
    }
}
