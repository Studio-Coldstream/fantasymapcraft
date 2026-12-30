//! The roads of `world.dress` (R5.7): where `worldgen::dress_land` lays them, each stretch as a
//! route of the Places layer, trunk roads as `road` and lanes to villages as `trail`, in their
//! class's own style at the map's extent, smooth through their steps.
//!
//! **One network.** Stretches meet only at their ends; where two or more do, a junction joins them
//! (R5 LI5a), so moving it moves every road that meets there, and the roads are drawn joined. All of
//! it goes through `junction::settle`, which checks the network as it would be before anything is
//! staged. A stretch `lines` refuses to draw (one that turns straight back) is left out, which the
//! dressing says, and so are its junctions if fewer than two roads are left at one.
//!
//! **On the land.** A road's steps and the straight pieces between them lie on the land, exactly
//! (`worldgen`'s); its smooth curve through them is drawn only where it keeps to the land too, the
//! curve as drawn, flattened as `derive` flattens it. Where it would cut a cape or a strait it is
//! drawn straight through its steps instead.
//!
//! **Before the fills.** The roads are laid before the dressing's fills, which keep off the Places
//! layer, so mountains, hills and forests are placed clear of them.
//!
//! **Crossings.** Where a road crosses a river the map draws a bridge or a ford (`derive`'s
//! `build/crossings.rs`), worked out from the road and the river as drawn, as for a road drawn by
//! hand: nothing of it is stored here. The result counts the crossings the dress pass made.

use std::collections::BTreeMap;

use fantasymapcraft_base::{Message, ObjectId, Seed};
use fantasymapcraft_doc::{CoreKind, Line, LineEnd, LineShape, ObjectContent, Payload, RouteCurve, RouteStyle};
use fantasymapcraft_engine::{ToolError, Tx};
use fantasymapcraft_geom::{GridPoint, MultiPolygon};
use fantasymapcraft_worldgen::{Dress, RoadClass, keeps_to};

use crate::junction::{Net, Plan, Work, junction_content, settle, with_tagged};
use crate::line::{line_scale, target_layer};
use crate::route::Class;
use crate::symbol::{seed_at, seed_for};

/// What was laid: the roads, then the junctions, each by id.
pub(crate) struct Laid {
    pub roads: Vec<ObjectId>,
    pub junctions: Vec<ObjectId>,
}

/// A class's own style; a trail's with a fill under its dashes as wide as they are, so that the
/// dressing's fills, which keep off what a road covers, keep off it too (a route's dashes alone
/// cover nothing a fill reads).
fn style(class: Class, scale: f64) -> RouteStyle {
    let own = class.style(scale);
    match own.dash {
        Some(dash) if own.casing_mu <= 0.0 && own.fill_mu <= 0.0 => RouteStyle { fill_mu: dash.width_mu, ..own },
        _ => own,
    }
}

/// Where the roads' seeds start in the dressing's: apart from the rivers', which take the first,
/// so that no road has a river's seed, nor the seed of a road of a dressing whose seed is one of
/// this one's first (a caller's next seed may be the dressing's second).
const ROAD_SEEDS: u64 = 1 << 40;

/// How a road through `steps` (on the map) is drawn on `land` (the map's corner at the origin, which
/// is at `min` on the map): smooth where its curve, flattened as drawn, keeps to the land as its
/// steps do; else straight through them.
fn curve_on(land: &MultiPolygon, steps: &[GridPoint], min: GridPoint, limits: &fantasymapcraft_base::Limits) -> RouteCurve {
    let smooth = fantasymapcraft_lines::route_spans(steps, true, limits, &crate::line::budget()).is_ok_and(|spans| {
        let curve: Vec<GridPoint> = spans.concat().into_iter().map(|p| GridPoint::new(p.x - min.x, p.y - min.y)).collect();
        keeps_to(land, &curve)
    });
    if smooth { RouteCurve::Smooth } else { RouteCurve::Straight }
}

/// Lays `dress`'s roads, made on `land` (both with the map's corner at the origin), shifted by
/// `min`, as one network.
pub(crate) fn lay_roads(
    tx: &mut Tx<'_>,
    dress: &Dress,
    land: &MultiPolygon,
    min: GridPoint,
    seed: Seed,
    notices: &mut Vec<Message>,
) -> Result<Laid, ToolError> {
    let mut laid = Laid { roads: Vec::new(), junctions: Vec::new() };
    if dress.roads.is_empty() {
        return Ok(laid);
    }
    let map = tx.map()?.clone();
    let core = CoreKind::WorldPlaces;
    let layer = target_layer(&map, core, None)?;
    let scale = line_scale(&map);
    let mut lines = Vec::new();
    let mut refused = 0u64;
    for (n, road) in dress.roads.iter().enumerate() {
        if tx.cancel().is_cancelled() {
            return Err(ToolError::Cancelled);
        }
        let class = match road.class {
            RoadClass::Trunk => Class::Road,
            RoadClass::Lane => Class::Trail,
        };
        let steps: Vec<GridPoint> = road.steps.iter().map(|p| GridPoint::new(p.x + min.x, p.y + min.y)).collect();
        let curve = curve_on(land, &steps, min, &map.meta().limits);
        let line = Line {
            shape: LineShape::Route { class: class.stored(), style: style(class, scale), curve: Some(curve) },
            steps,
            seed: seed_for(seed_at(seed, ROAD_SEEDS), n),
            ends: [LineEnd::Free; 2],
            junctions: Vec::new(),
            houses: None,
            bridges: None,
        };
        match crate::line::checked(&map, line) {
            Ok(line) => lines.push((class, line)),
            Err(_) => refused += 1,
        }
    }
    if refused > 0 {
        notices.push(Message::plural(
            "{n} stretch of road was left out: it turns too sharply to draw.",
            "{n} stretches of road were left out: they turn too sharply to draw.",
            refused,
        ));
    }
    // Where two or more ends meet, a junction.
    let mut meeting: BTreeMap<(i64, i64), usize> = BTreeMap::new();
    for (_, line) in &lines {
        for end in [line.steps.first(), line.steps.last()].into_iter().flatten() {
            *meeting.entry((end.x, end.y)).or_default() += 1;
        }
    }
    let mut plan = Plan::default();
    let mut at_junction: BTreeMap<(i64, i64), ObjectId> = BTreeMap::new();
    for (&(x, y), _) in meeting.iter().filter(|(_, n)| **n >= 2) {
        let id = tx.allocate()?;
        plan.inserts.push((core, layer, id, junction_content(GridPoint::new(x, y))));
        at_junction.insert((x, y), id);
        laid.junctions.push(id);
    }
    for (class, line) in lines {
        let last = line.steps.len().saturating_sub(1);
        let tagged: Vec<(GridPoint, Option<ObjectId>)> =
            line.steps.iter().enumerate().map(|(i, &p)| (p, if i == 0 || i == last { at_junction.get(&(p.x, p.y)).copied() } else { None })).collect();
        let id = tx.allocate()?;
        plan.inserts.push((core, layer, id, ObjectContent::new(class.name(), Payload::Line(with_tagged(&line, &tagged)))));
        laid.roads.push(id);
    }
    let mut work = Work::new();
    let net = Net::scan(&map, &mut work)?;
    settle(tx, &net, plan)?;
    Ok(laid)
}

#[cfg(test)]
mod tests {
    use super::*;
    use fantasymapcraft_base::{Limits, QUANTA_PER_MU};
    use fantasymapcraft_geom::{Polygon, Ring};

    /// #890's review: a road whose smooth curve would leave the land (here, swinging out round the
    /// corner of a narrow bend) is drawn straight through its steps, which keep to it; one whose
    /// curve keeps to the land is drawn smooth.
    #[test]
    fn a_road_is_drawn_smooth_only_where_its_curve_keeps_to_the_land() {
        let q = QUANTA_PER_MU;
        let p = |x: f64, y: f64| GridPoint::new((x * q as f64) as i64, (y * q as f64) as i64);
        let limits = Limits::default();
        let ring = |points: Vec<GridPoint>| Polygon::new(Ring::new(points, &limits).unwrap(), []);
        let min = GridPoint::new(-50 * q, -50 * q);
        let shifted = |v: Vec<GridPoint>| v.into_iter().map(|g| GridPoint::new(g.x - min.x, g.y - min.y)).collect::<Vec<_>>();
        let steps = vec![p(0.0, 0.0), p(10.0, 0.0), p(10.0, 10.0)];
        // A bend a fifth of a unit either side of the steps.
        let narrow = MultiPolygon::new([ring(shifted(vec![p(-1.0, -0.2), p(10.2, -0.2), p(10.2, 11.0), p(9.8, 11.0), p(9.8, 0.2), p(-1.0, 0.2)]))]);
        assert!(keeps_to(&narrow, &shifted(steps.clone())), "the steps keep to the bend");
        assert_eq!(curve_on(&narrow, &steps, min, &limits), RouteCurve::Straight);
        let wide = MultiPolygon::new([ring(shifted(vec![p(-5.0, -5.0), p(15.0, -5.0), p(15.0, 15.0), p(-5.0, 15.0)]))]);
        assert_eq!(curve_on(&wide, &steps, min, &limits), RouteCurve::Smooth);
    }
}
