//! A town's bridges (R6 C8, N-C-11): where a street crosses water, it is drawn as a bridge.
//!
//! **Derived, never stored.** A bridge is worked out from the street and the water each time the
//! list is built, so moving either moves it, and there is nothing to delete or keep in step. The
//! geometry is `lines`' ([`fantasymapcraft_lines::bridge`]); this module says what is water and what
//! a street's bridge looks like, and paints and orders it (the crate's contract: `lines` lays out,
//! `derive` draws).
//!
//! **The water** ([`town_water`]) is everything of the Water layer that is water: its water
//! areas, its rivers as drawn and its painted water, all of the map (not of the region built, so
//! every tile works out the same bridge), less its quays and piers, which are built ground. What of it is not shown (the
//! Water layer, its own or a group above it hidden or at 0 %) is not there for a street that is drawn: it runs on without a
//! bridge. Houses keep off the bridges of all of it ([`town_bridges`]), so hiding water moves nothing.
//!
//! **The streets.** Main streets, streets and alleys of the Streets layer: each run of a street's
//! centreline in the water gets a bridge when it crosses it ([`style`]): steeply enough (20° or more
//! from the water's edge, going in and coming out), at least [`MIN_SPAN_M`] and at most
//! [`MAX_SPAN_M`] long. A street that runs along the water, ends in it, or crosses more of it than
//! that has none there, and the list says so ([`Notice::NoBridge`]), where the place is in the region
//! built.
//!
//! **How it looks.** The deck is the street's casing and a parapet [`PARAPET_M`] wide either side,
//! from [`REACH_M`] onto the land before the water to as far after it; it is filled as the street
//! is, over the street's own casing, and the parapets, turned out onto each bank as wings
//! [`WING_M`] long, are drawn in the layer's ink: the street's kerb becomes the bridge's walls. Its
//! shadow falls on the water [`SHADOW_M`] down and to the right, in the ink at [`SHADOW_TONE`], with
//! the layer's casings (below every street's fill). All in the look's own colours: no new picture.

use std::sync::Arc;

use fantasymapcraft_base::{Mu, ObjectId};
use fantasymapcraft_doc::{CoreKind, Line, LineShape, Map, PaintedKind, Payload, RouteClass, SurfaceKind};
use fantasymapcraft_geom::{BoolOp, GridPoint, MultiPolygon, Ring, Winding, boolean};
use fantasymapcraft_lines::LinesError;
use fantasymapcraft_lines::bridge::{BridgeStyle, Crossings, Unbridged, Water};

use super::Role;
use super::lines::{budget, route_spans};
use super::plumbing::{Cx, Layer, Notes, toned, vertices};
use crate::list::{Item, Opacity, Paint, PathStyle};
use crate::{DeriveError, NoBridgeWhy, Work};

/// Map units to a metre on a new City map (`doc::MapSettings::distance_for`), as a town's
/// streets and houses are measured.
pub const MU_PER_M: f64 = 2048.0 / 1000.0;
/// How wide each parapet is, in metres.
pub const PARAPET_M: f64 = 0.9;
/// How far a bridge reaches onto the land past each bank, in metres.
pub const REACH_M: f64 = 2.0;
/// How long each parapet's wing is, in metres.
pub const WING_M: f64 = 2.5;
/// How far a bridge's ground reaches past its street's casing and its water's edge, in map units on a new City map: onto the
/// land, and its parapets with their wings along the banks. A plan that works only near an edit grows the edit by it.
pub const REACH_PAST_MU: f64 = (REACH_M + PARAPET_M + WING_M) * MU_PER_M;
/// A street in the water for less than this, in metres, brushes its edge: no bridge.
pub const MIN_SPAN_M: f64 = 1.0;
/// The longest bridge, in metres.
pub const MAX_SPAN_M: f64 = 200.0;
/// The least sine of the angle between a street and the water's edge for a bridge: 20°.
pub const MIN_SINE: f64 = 0.342;
/// Dry ground narrower than this between two crossings, in metres, is bridged over.
pub const ISLAND_M: f64 = 6.0;
/// How far a bridge's shadow falls, across and down, in metres.
pub const SHADOW_M: [f64; 2] = [1.0, 1.6];
/// The shadow is the layer's ink at this fraction of its opacity.
pub const SHADOW_TONE: f64 = 0.35;

/// Whether a route of `class` is a town's street, which gets bridges.
pub fn is_street(class: RouteClass) -> bool {
    matches!(class, RouteClass::MainStreet | RouteClass::Street | RouteClass::Alley)
}

/// How the street `line` is bridged: `None` for a line that is not a street.
pub fn style(line: &Line) -> Option<BridgeStyle> {
    let LineShape::Route { class, style, .. } = &line.shape else { return None };
    if !is_street(*class) {
        return None;
    }
    let width = if style.casing_mu > 0.0 { style.casing_mu } else { style.fill_mu };
    let m = |metres: f64| Mu(metres * MU_PER_M);
    // A street near the widest a line may be keeps its parapets inside that width.
    Some(BridgeStyle {
        deck: Mu((width + 2.0 * PARAPET_M * MU_PER_M).min(fantasymapcraft_lines::route::MAX_WIDTH_MU)),
        parapet: m(PARAPET_M),
        reach: m(REACH_M),
        wing: m(WING_M),
        min_span: m(MIN_SPAN_M),
        max_span: m(MAX_SPAN_M),
        min_sine: MIN_SINE,
        island: m(ISLAND_M),
        shadow: [m(SHADOW_M[0]), m(SHADOW_M[1])],
        planks: None,
    })
}

/// How far past a street's own band its bridges may draw, in quanta: `None` for a line that is not a
/// street. Conservative: a parapet outside the casing, a wing turned out from it, the reach past a
/// bank along the street and the shadow's fall across and down, all added together, so a tile that
/// holds only a wing or a shadow still works the bridge out.
pub(super) fn beyond(line: &Line) -> Option<i64> {
    style(line)?;
    let metres = PARAPET_M + WING_M + REACH_M + SHADOW_M[0] + SHADOW_M[1];
    Some((metres * MU_PER_M * fantasymapcraft_base::QUANTA_PER_MU as f64).ceil() as i64 + 8)
}

/// What a bridge draws covers, in quanta: its deck, its parapets and wings, and its shadow, which is
/// the deck moved by `shadow` (quanta across and down) and cut to the water, so within the deck's
/// bounds moved so.
fn drawn_bounds(deck: &MultiPolygon, parapets: &MultiPolygon, shadow: [i64; 2]) -> Option<fantasymapcraft_geom::GridRect> {
    let moved = |r: fantasymapcraft_geom::GridRect| {
        fantasymapcraft_geom::GridRect::new(
            GridPoint::new(r.min().x.saturating_add(shadow[0]), r.min().y.saturating_add(shadow[1])),
            GridPoint::new(r.max().x.saturating_add(shadow[0]), r.max().y.saturating_add(shadow[1])),
        )
    };
    let deck = deck.bounds();
    [deck, parapets.bounds(), deck.map(moved)].into_iter().flatten().reduce(fantasymapcraft_geom::GridRect::union)
}

/// The objects of `core` on `map`, in its layers' order.
fn objects(map: &Map, core: CoreKind) -> impl Iterator<Item = ObjectId> + '_ {
    map.layer(core).into_iter().flat_map(|c| c.nodes.iter().flat_map(|n| n.objects().iter().copied()))
}

/// `area`'s rings as loops whose non-zero winding is the area: outers counter-clockwise, holes
/// clockwise.
fn loops(area: &MultiPolygon, out: &mut Vec<Ring>) {
    for p in area.polygons() {
        out.push(p.outer().clone().with_winding(Winding::CounterClockwise));
        out.extend(p.holes().iter().map(|h| h.clone().with_winding(Winding::Clockwise)));
    }
}

/// A town's water, as the [module](self) docs say, shown or not, indexed for crossing: what a street crosses on
/// a bridge and a pier stands in. A river `lines` refuses is left out, as it is not drawn either.
/// Charged to `work` as [`water_area`] is, and its index by the water's vertices.
pub fn town_water(map: &Map, work: &mut Work<'_>) -> Result<Water, DeriveError> {
    water_of(map, &objects(map, CoreKind::CityWater).collect::<Vec<_>>(), work)
}

/// [`town_water`] of the Water layer's objects `ids` alone.
fn water_of(map: &Map, ids: &[ObjectId], work: &mut Work<'_>) -> Result<Water, DeriveError> {
    let area = water_area(map, ids, work)?;
    work.spend(vertices(&area))?;
    Ok(Water::new(area, &budget())?)
}

/// The steps a ring list costs: one a vertex.
fn loop_steps(loops: &[Ring]) -> u64 {
    super::plumbing::steps(loops.iter().map(|r| r.points().len()).sum())
}

/// The union of the water among `ids`, the Water layer's, less the quays and piers among them. Each object is charged to `work`
/// before it is read (its vertices; a river its steps, and its outline once made), and the unions
/// and the difference by the vertices they are made from before they are made; a cancel stops it
/// between objects and before each of them.
fn water_area(map: &Map, ids: &[ObjectId], work: &mut Work<'_>) -> Result<MultiPolygon, DeriveError> {
    water_area_seen(map, ids, work, &mut |_, _| {})
}

/// A step of [`water_area`]'s work, as `seen` is told of it: once it is charged, before it is done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// The Water layer's object read, by its place in the layer.
    Object(usize),
    /// The union of the water, of the quays and piers, and the one less the other.
    Water,
    Built,
    Difference,
}

/// [`water_area`], telling `seen` of each step it takes, with the meter, once charged and before it is done:
/// what its tests watch, so a charge or a cancel moved after the work it guards is caught. Production tells no one.
fn water_area_seen(map: &Map, ids: &[ObjectId], work: &mut Work<'_>, seen: &mut dyn FnMut(Stage, &Work<'_>)) -> Result<MultiPolygon, DeriveError> {
    let limits = map.meta().limits;
    let (mut water, mut built) = (Vec::new(), Vec::new());
    let mut laid = super::lines::Laid::new();
    for (i, &id) in ids.iter().enumerate() {
        work.check()?;
        match map.object(id).map(|o| o.payload()) {
            Some(Payload::Surface(s)) if s.kind == SurfaceKind::Water => {
                work.spend(vertices(&s.area))?;
                seen(Stage::Object(i), work);
                loops(&s.area, &mut water);
            }
            Some(Payload::Surface(s)) if s.kind == SurfaceKind::Quay => {
                work.spend(vertices(&s.area))?;
                seen(Stage::Object(i), work);
                loops(&s.area, &mut built);
            }
            Some(Payload::Line(l)) => {
                if let LineShape::River { .. } = &l.shape {
                    work.spend(super::plumbing::steps(l.steps.len()))?;
                    seen(Stage::Object(i), work);
                    if let Ok(r) = super::lines::river_among(map, l, &mut laid, work)? {
                        work.spend(vertices(&r.outline))?;
                        loops(&r.outline, &mut water);
                    }
                }
            }
            Some(Payload::Painted { kind: PaintedKind::Region, painted }) => {
                work.spend(super::plumbing::steps(painted.outline.vertex_count()))?;
                seen(Stage::Object(i), work);
                loops(&painted.outline.to_region(), &mut water);
            }
            _ => {}
        }
    }
    work.spend(loop_steps(&water))?;
    seen(Stage::Water, work);
    // A geometry refusal is the water's (`DeriveError::Lines`), said as `NoBridgeWhy::NoWater` as before.
    let water = MultiPolygon::from_loops(&water, &limits, &budget().boolean).map_err(LinesError::from)?;
    if built.is_empty() || water.is_empty() {
        return Ok(water);
    }
    work.spend(loop_steps(&built))?;
    seen(Stage::Built, work);
    let built = MultiPolygon::from_loops(&built, &limits, &budget().boolean).map_err(LinesError::from)?;
    work.spend(vertices(&water).saturating_add(vertices(&built)))?;
    seen(Stage::Difference, work);
    Ok(boolean(&water, &built, BoolOp::Difference, &limits, &budget().boolean).map_err(LinesError::from)?)
}

/// Whether the street `line` comes near enough `water` to cross it: its steps' bounds, grown by
/// how far its curve may stray from them, meet the water's.
fn near(line: &Line, water: &Water) -> bool {
    let steps = line.steps.iter().map(|&p| fantasymapcraft_geom::GridRect::new(p, p)).reduce(fantasymapcraft_geom::GridRect::union);
    steps.zip(water.area().bounds()).is_some_and(|(a, b)| super::plumbing::grown(a, super::lines::route_curve_reach(line)).intersects(&b))
}

/// The street `line`'s bridges over `water` (`None` for a line that is not a street): none,
/// without working out its curve, where it does not come near the water.
pub fn bridges_of(map: &Map, line: &Line, water: &Water) -> Option<Result<Crossings, LinesError>> {
    let style = style(line)?;
    if !near(line, water) {
        return Some(Ok(Crossings::default()));
    }
    let limits = map.meta().limits;
    let crossings = route_spans(line, &limits, &budget()).and_then(|spans| {
        let centre: Vec<GridPoint> = spans.iter().enumerate().flat_map(|(i, s)| s.iter().skip(usize::from(i != 0)).copied()).collect();
        fantasymapcraft_lines::bridge::bridges(&centre, water, &style, &limits, &budget())
    });
    Some(crossings)
}

/// Every street's bridges on `map`, as a list draws them with all of its water shown:
/// the ground each stands on, its deck with its parapets and wings. What houses keep off. Charged to
/// `work` (the water's vertices, each street's steps and the water's edges it read) and stopped by
/// its cancel token; refused, never left out, where the water or a street's bridges cannot be worked
/// out ([`DeriveError::Lines`]), as the list then says it draws none there either.
pub fn town_bridges(map: &Map, work: &mut Work<'_>) -> Result<Vec<(ObjectId, MultiPolygon)>, DeriveError> {
    work.check()?;
    let mut out = Vec::new();
    if !objects(map, CoreKind::CityStreets).any(|id| map.object(id).is_some_and(|o| matches!(o.payload(), Payload::Line(l) if style(l).is_some()))) {
        return Ok(out);
    }
    let water = town_water(map, work)?;
    if water.is_empty() {
        return Ok(out);
    }
    let limits = map.meta().limits;
    for id in objects(map, CoreKind::CityStreets) {
        let Some(Payload::Line(line)) = map.object(id).map(|o| o.payload()) else { continue };
        work.spend(super::plumbing::steps(line.steps.len()))?;
        let Some(c) = bridges_of(map, line, &water) else { continue };
        let c = c?;
        work.spend(c.read)?;
        for b in c.bridges {
            work.spend(vertices(&b.deck).saturating_add(vertices(&b.parapets)))?;
            let ground = boolean(&b.deck, &b.parapets, BoolOp::Union, &limits, &budget().boolean)?;
            out.push((id, ground));
        }
    }
    Ok(out)
}

/// Why a street has no bridge at a crossing.
fn why(u: Unbridged) -> NoBridgeWhy {
    match u {
        Unbridged::Along => NoBridgeWhy::Along,
        Unbridged::Ends => NoBridgeWhy::Ends,
        Unbridged::TooLong => NoBridgeWhy::TooLong,
    }
}

/// What a build has found of bridges so far.
#[derive(Debug, Default)]
pub(super) struct State {
    /// The town's water, once worked out: `None` inside when there is none, or `lines` refused it.
    water: Option<Option<Arc<Water>>>,
}

impl State {
    /// Forgets that there is no water ([`super::plumbing::Notes::back_to`]).
    pub(super) fn forget_none(&mut self) {
        self.water.take_if(|w| w.is_none());
    }
}

/// Draws the bridges of the street `line` (object `id`) in the layer `lay`, after its fill.
pub(super) fn draw(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, lay: &mut Layer, work: &mut Work<'_>, id: ObjectId, line: &Line) -> Result<(), DeriveError> {
    if lay.kind != CoreKind::CityStreets || style(line).is_none() {
        return Ok(());
    }
    let water = match &notes.bridges.water {
        Some(w) => w.clone(),
        None => {
            let shown = super::land::shown_in(cx.map, CoreKind::CityWater, work)?;
            let w = match water_of(cx.map, &shown, work) {
                Ok(w) if !w.is_empty() => Some(Arc::new(w)),
                Ok(_) => None,
                Err(DeriveError::Lines(e)) => {
                    notes.no_bridge(CoreKind::CityStreets, NoBridgeWhy::NoWater(english(&e)));
                    None
                }
                Err(e) => return Err(e),
            };
            notes.bridges.water = Some(w.clone());
            w
        }
    };
    let Some(water) = water else { return Ok(()) };
    if !near(line, &water) {
        return Ok(());
    }
    work.spend(super::plumbing::steps(line.steps.len()))?;
    let crossings = match bridges_of(cx.map, line, &water) {
        Some(Ok(c)) => c,
        Some(Err(e)) => {
            notes.no_bridge(lay.kind, NoBridgeWhy::Unworkable(english(&e)));
            return Ok(());
        }
        None => return Ok(()),
    };
    work.spend(crossings.read)?;
    for (u, at) in &crossings.unbridged {
        if cx.region.contains(*at) {
            notes.no_bridge(lay.kind, why(*u));
        }
    }
    let Some(bstyle) = style(line) else { return Ok(()) };
    let ink = notes.colours.line(cx.map, id, lay.kind, Role::Ink);
    let fill = notes.colours.line(cx.map, id, lay.kind, Role::Fill);
    let group = |items: Vec<Item>| Item::Group { layer: lay.kind, object: Some(id), consequence: false, opacity: Opacity::OPAQUE, clip: None, items };
    let fall = bstyle.shadow.map(|m| (m.0 * fantasymapcraft_base::QUANTA_PER_MU as f64).ceil() as i64 + 1);
    for b in crossings.bridges {
        // Deck, parapets, wings and shadow: a tile that holds only a wing or the shadow draws it.
        if !drawn_bounds(&b.deck, &b.parapets, fall).is_some_and(|d| d.intersects(&cx.region)) {
            continue;
        }
        work.spend(vertices(&b.deck).saturating_add(vertices(&b.parapets)))?;
        let shadow = match super::crossings::bridge_shadow(&b.deck, &water, &bstyle, &cx.map.meta().limits, work)? {
            Ok(s) => s,
            Err(e) => {
                notes.no_bridge(lay.kind, NoBridgeWhy::Unworkable(english(&e)));
                MultiPolygon::empty()
            }
        };
        work.spend(vertices(&shadow))?;
        if !shadow.is_empty() {
            notes.count_items(2, work)?;
            lay.casings_at.get_or_insert(lay.items.len());
            lay.casings.push(group(vec![Item::Path { geom: Arc::new(shadow), style: PathStyle::Fill, paint: Paint::Solid(toned(ink, SHADOW_TONE)) }]));
        }
        notes.count_items(3, work)?;
        lay.items.push(group(vec![
            Item::Path { geom: Arc::new(b.deck), style: PathStyle::Fill, paint: Paint::Solid(fill) },
            Item::Path { geom: Arc::new(b.parapets), style: PathStyle::Fill, paint: Paint::Solid(ink) },
        ]));
    }
    Ok(())
}

fn english(e: &LinesError) -> String {
    fantasymapcraft_base::Explain::message(e).english()
}

#[cfg(test)]
mod tests {
    use fantasymapcraft_base::{Limits, MapId, Seed};
    use fantasymapcraft_doc::{Bookkeeping, MapKind, MapMeta, ObjectContent, Surface};
    use fantasymapcraft_geom::{GridRect, Polygon};

    use super::*;
    use crate::{Budget, CancelToken, NoProgress};

    /// A town with `n` waters, all one square, and a quay across them.
    fn town(n: usize) -> Map {
        let mut bk = Bookkeeping::default();
        let meta = MapMeta {
            id: MapId::from_bytes([7; 16]),
            kind: MapKind::City,
            title: "Untitled".into(),
            extent: GridRect::new(GridPoint::new(-1 << 20, -1 << 20), GridPoint::new(1 << 20, 1 << 20)),
            seed: Seed(42),
            grid: None,
            min_feature_mu: 0.5,
            limits: Limits::default(),
        };
        let square = |x0: i64, y0: i64, x1: i64, y1: i64| {
            let ring = Ring::new([GridPoint::new(x0, y0), GridPoint::new(x1, y0), GridPoint::new(x1, y1), GridPoint::new(x0, y1)], &Limits::default()).unwrap();
            MultiPolygon::new([Polygon::new(ring, [])])
        };
        let surface = |kind, area| ObjectContent::new("", Payload::Surface(Surface::new(kind, area)));
        let mut map = Map::new(meta, &mut bk).unwrap();
        for _ in 0..n {
            map = map.with_new_object(CoreKind::CityWater, None, surface(SurfaceKind::Water, square(0, 0, 1 << 16, 1 << 16)), &mut bk).unwrap().0;
        }
        map.with_new_object(CoreKind::CityWater, None, surface(SurfaceKind::Quay, square(1 << 14, -1 << 12, 1 << 15, 1 << 17)), &mut bk).unwrap().0
    }

    /// The stages `water_area` reaches on `map` with `budget`, with what was spent at each, `stop` cancelling it
    /// as it is told of one; and its answer.
    fn run(map: &Map, budget: u64, stop: Option<Stage>) -> (Vec<(Stage, u64)>, Result<MultiPolygon, DeriveError>) {
        let cancel = CancelToken::new();
        let mut work = Work::new(Budget::new(budget).unwrap(), &cancel, &NoProgress);
        let mut stages = Vec::new();
        let r = water_area_seen(map, &objects(map, CoreKind::CityWater).collect::<Vec<_>>(), &mut work, &mut |s, w| {
            stages.push((s, w.spent()));
            if Some(s) == stop {
                cancel.cancel();
            }
        });
        (stages, r)
    }

    /// A cancel stops the water between its objects: none is read after it.
    #[test]
    fn a_cancel_stops_the_water_between_its_objects() {
        let map = town(8);
        let (all, r) = run(&map, crate::work::DEFAULT_STEPS, None);
        assert!(r.is_ok() && all.iter().any(|s| s.0 == Stage::Difference), "{all:?}");
        let (stages, r) = run(&map, crate::work::DEFAULT_STEPS, Some(Stage::Object(2)));
        assert!(matches!(r, Err(DeriveError::Cancelled)), "{:?}", r.map(|_| ()));
        let read: Vec<Stage> = stages.iter().map(|s| s.0).collect();
        assert_eq!(read, [Stage::Object(0), Stage::Object(1), Stage::Object(2)], "nothing read after the cancel");
    }

    /// Each step is charged before it is done: with a budget one short of what was spent once it was charged, it
    /// is refused and never done, and the steps before it are.
    #[test]
    fn a_step_the_budget_does_not_reach_is_never_done() {
        let map = town(8);
        let (all, r) = run(&map, crate::work::DEFAULT_STEPS, None);
        assert!(r.is_ok() && all.len() > 10, "{all:?}");
        for (k, &(stage, spent)) in all.iter().enumerate() {
            let (stages, r) = run(&map, spent - 1, None);
            assert!(matches!(r, Err(DeriveError::OverBudget { .. })), "{stage:?}: {:?}", r.map(|_| ()));
            let done: Vec<Stage> = stages.iter().map(|s| s.0).collect();
            let before: Vec<Stage> = all[..k].iter().map(|s| s.0).collect();
            assert_eq!(done, before, "{stage:?} refused before it is done, the steps before it done");
        }
    }
}
