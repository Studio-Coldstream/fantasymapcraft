//! Land as rivers and realms are drawn against it (R5 LI3): the map's land regions, less its
//! visible water regions (lakes), as this build draws them, worked out once per build and only
//! when a river or realm needs it.
//!
//! **Which regions.** Every painted region of the mode's land layer (`world.land`, `city.ground`),
//! hidden or not, as the line and realm commands find the coast (`tools::line`: hiding a layer does
//! not move the coast), less every region of its water layer (`world.water`, `city.water`) that
//! this build draws: a hidden lake cuts nothing. **As drawn:** with brushes, each region's
//! detailed outline (its rough edge) is worked out once per build ([`detail`]) and shared with the
//! region's own drawing (`build/regions.rs`), or taken from the edge a painted list was given for
//! it when its key is the build's (`build/given.rs`): a river is clipped to the land the export shows, a
//! realm's tint stays on it, and a mouth's cut is found on the drawn coast (seaward of a mouth
//! outside the stored outline when the drawn rough edge bulges past it, at most that edge's
//! amplitude twice plus the look's reach; the river itself still ends at its mouth step); without
//! brushes, the stored outline, which is what is drawn.
//!
//! **Only near the view.** Polygons whose bounds miss the view's region grown by [`MARGIN`] are
//! left out, so a tile works only with the land around it; what is drawn inside the region is the
//! same. The coasts a river's mouth crosses are looked for along its path instead, when that leaves
//! the land kept ([`coasts_at`]). A map without any land region has no land at all
//! ([`Land::None`]): rivers are then drawn whole, and realms show nothing.
//!
//! **Coasts.** Each region kept (land and lakes) is also listed with its id ([`Coast`]), so a
//! river's mouth can find the coasts it crosses and cut only those regions' lines (`build/mouths.rs`).
//!
//! **Bounds.** Every polygon, ring and vertex read is charged before it is copied or detailed; the
//! lakes are taken away by one boolean under [`budget`], checked before it runs. A refusal is
//! reported ([`super::Notice::OverLakes`]) and the land is used with its lakes, never a panic or a
//! silent drop.

use std::sync::Arc;

use std::collections::BTreeMap;

use fantasymapcraft_base::{Explain, Limits, ObjectId};
use fantasymapcraft_brush_model::Painted;
use fantasymapcraft_doc::{CoreKind, Map, MapKind, NodeKind, PaintedKind, Payload};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GridPoint, GridRect, MultiPolygon, Polygon, Ring, boolean};
use fantasymapcraft_pack::BrushRefusal;

use super::given::EdgeKey;
use super::plumbing::{Cx, Notes, drawn_outline, grown, ring_bounds, steps, vertices, water_layer};
use crate::list::{ClipRef, Defs};
use crate::painted::{Brushes, edge, edge_inputs};
use crate::{DeriveError, Work};
use fantasymapcraft_region::EdgeStyle;

/// How far past the view's region land is kept, in quanta (64 map units): past any river bank,
/// band or border that reaches into the region.
pub(super) const MARGIN: i64 = 64 * 1024;

/// The budget of the boolean that takes the lakes out of the land.
pub(super) fn budget() -> BooleanBudget {
    BooleanBudget::default()
}

/// The land of one build, once worked out.
#[derive(Clone, Debug)]
pub(super) enum Land {
    /// The map has no land region: nothing to clip to.
    None,
    /// The land near the view (possibly empty there), its clip once defined, and the coasts it
    /// was made of.
    Area { area: Arc<MultiPolygon>, clip: Option<ClipRef>, coasts: Arc<Vec<Coast>> },
}

/// One region near the view as this build draws it: a land region, or a lake.
#[derive(Clone, Debug)]
pub(super) struct Coast {
    pub(super) id: ObjectId,
    pub(super) region: Arc<MultiPolygon>,
    /// A land region (not a lake).
    pub(super) land: bool,
    /// How far its drawn edge may stray from its stored outline, in quanta: its owners' largest
    /// rough-edge amplitude with brushes, else 0.
    pub(super) amp: f64,
}

/// A region's outline as drawn with brushes, worked out once per build, and what working it out
/// found (reported by the region's own drawing).
#[derive(Clone, Debug)]
pub(super) struct Detail {
    /// The detailed outline, or the stored one when the detail was refused.
    pub(super) drawn: Arc<MultiPolygon>,
    /// Brushes no recipe was resolved for, and why.
    pub(super) refused_brushes: Vec<BrushRefusal>,
    /// Why part of the edge is drawn smooth, if it is.
    pub(super) plain: Option<String>,
    /// Why the whole edge is drawn as the stored outline, if it is.
    pub(super) refused: Option<String>,
    /// The largest amplitude of its owners' rough edges, in quanta (0 when smooth or refused).
    pub(super) amp: f64,
    /// Its edge's key, when the build was given anything for the land (#328): what a given
    /// consequence set is checked against.
    pub(super) key: Option<Arc<super::given::EdgeKey>>,
}

/// What a build has found of the land so far.
#[derive(Debug, Default)]
pub(super) struct State {
    land: Option<Land>,
    /// The clip to the land shown ([`shown_clip`]), once worked out.
    shown: Option<Option<ClipRef>>,
    details: BTreeMap<ObjectId, Detail>,
    /// Why the lakes could not be taken out, if they could not.
    pub(super) over_lakes: Option<String>,
}

impl State {
    /// Forgets the clips `defs` no longer defines ([`super::plumbing::Notes::back_to`]).
    pub(super) fn forget_undefined(&mut self, defs: &Defs) {
        let gone = |c: &ClipRef| defs.clip(*c).is_none();
        if let Some(Land::Area { clip, .. }) = &mut self.land {
            clip.take_if(|c| gone(c));
        }
        self.shown.take_if(|shown| shown.as_ref().is_some_and(gone));
    }
}

/// The mode's land layer, if it has one.
fn land_layer(kind: MapKind) -> Option<CoreKind> {
    match kind {
        MapKind::World => Some(CoreKind::WorldLand),
        MapKind::City => Some(CoreKind::CityGround),
        MapKind::Battle => None,
    }
}

/// Every object of core layer `core`, hidden or not, in layer order.
pub(super) fn objects_of(map: &Map, core: CoreKind) -> impl Iterator<Item = ObjectId> + '_ {
    map.layers()
        .iter()
        .filter(move |c| c.kind == core)
        .flat_map(|c| c.nodes.iter())
        .flat_map(|n| match &n.kind {
            NodeKind::Layer { objects } => objects.as_slice(),
            _ => &[],
        })
        .copied()
}

/// Every object a build draws in core layer `core`: those shown ([`shown_in`]) and not left out.
pub(super) fn visible_in(cx: &Cx<'_, '_>, core: CoreKind, work: &mut Work<'_>) -> Result<Vec<ObjectId>, DeriveError> {
    let mut out = shown_in(cx.map, core, work)?;
    out.retain(|&id| !cx.leaves_out(id));
    Ok(out)
}

/// Every object `map` shows in core layer `core`: in a visible core layer, not in a hidden layer
/// or group or one at 0 % opacity, in drawing order (as the layer walk in `build.rs` finds them).
/// Charges a step per node and object.
pub(super) fn shown_in(map: &Map, core: CoreKind, work: &mut Work<'_>) -> Result<Vec<ObjectId>, DeriveError> {
    let mut out = Vec::new();
    for layer in map.layers().iter().filter(|c| c.kind == core && c.visible) {
        let mut hidden = std::collections::BTreeSet::new();
        for node in &layer.nodes {
            work.spend(1)?;
            // A node at 0 % opacity draws nothing, as a hidden one (R5 LO1).
            if !node.visible || node.opacity == 0 || node.parent.is_some_and(|p| hidden.contains(&p)) {
                hidden.insert(node.id);
                continue;
            }
            if let NodeKind::Layer { objects } = &node.kind {
                work.spend(steps(objects.len()))?;
                out.extend(objects.iter().copied());
            }
        }
    }
    Ok(out)
}

/// The outline of region `id` as drawn with `brushes` (see the [module](self) docs): worked out
/// once per build, after its vertices are charged; or the edge given for it (#328,
/// `build/given.rs`) when its key is the one this build works out, drawn as the one worked out
/// would be (what the edge is drawn with, so what is said of it, is the key's).
pub(super) fn detail(
    cx: &Cx<'_, '_>,
    notes: &mut Notes<'_>,
    work: &mut Work<'_>,
    id: ObjectId,
    painted: &Painted,
    brushes: &Brushes<'_>,
) -> Result<Detail, DeriveError> {
    if let Some(d) = notes.land.details.get(&id) {
        return Ok(d.clone());
    }
    work.spend(steps(painted.outline.vertex_count()))?;
    let inputs = edge_inputs(painted, brushes, cx.settings.rough);
    let key = cx.lands.filter(|l| cx.host || l.has(id)).map(|_| Arc::new(EdgeKey::of(id, painted, brushes, &inputs, &cx.limits, &cx.settings)));
    let given = match (cx.lands, &key) {
        (Some(lands), Some(key)) => {
            let given = lands.edge(id).filter(|g| g.key() == &**key);
            notes.lands_used.entry(id).or_default().edge = given.is_some();
            given
        }
        _ => None,
    };
    // A host's list never works an edge out (#328 PR 4a): a land given none for its key (missing,
    // or made for an older land) is drawn flat from its stored outline, unsaid (the host says it
    // is being worked out).
    if cx.host && given.is_none() {
        let d = Detail { drawn: drawn_outline(&painted.outline, work)?, refused_brushes: inputs.refused, plain: None, refused: None, amp: 0.0, key };
        notes.land.details.insert(id, d.clone());
        return Ok(d);
    }
    let edge = match (given, &inputs.styles) {
        (Some(g), _) => g.edge().clone(),
        (None, Ok(styles)) => {
            if let Some(used) = notes.lands_used.get_mut(&id) {
                used.derived = true;
            }
            edge(painted, styles, brushes.edge_lod, &cx.limits, &cx.settings.edge_budget)
        }
        (None, Err(e)) => Err(e.clone()),
    };
    // A shore tip found but not drawable (R5 CO2a): its run is drawn smooth, and the list says so.
    let mut plain = inputs.tips.first().map(|tip| tip.message().english());
    let (drawn, refused) = match edge {
        Ok(edge) => {
            if edge.smoothed {
                plain.get_or_insert_with(|| "part of its rough edge would have crossed itself or left the map, so that part is drawn smooth".to_owned());
            }
            (edge.region, None)
        }
        Err(e) => (
            drawn_outline(&painted.outline, work)?,
            Some(format!("its rough edge could not be drawn ({}), so it is shown as a flat fill", e.message().english())),
        ),
    };
    let amp = match &inputs.styles {
        Ok(styles) if refused.is_none() => styles.values().map(EdgeStyle::limited_amp).filter(|a| a.is_finite()).fold(0.0, f64::max),
        _ => 0.0,
    };
    let d = Detail { drawn, refused_brushes: inputs.refused, plain, refused, amp, key };
    notes.land.details.insert(id, d.clone());
    Ok(d)
}

/// The polygons of a region's outline whose bounds meet one of the boxes `near`, as drawn: with
/// brushes its detail, else its stored outline (copied after it was charged). A polygon costs a
/// step a box.
fn drawn_near(
    cx: &Cx<'_, '_>,
    notes: &mut Notes<'_>,
    work: &mut Work<'_>,
    id: ObjectId,
    painted: &Painted,
    near: &[GridRect],
) -> Result<Option<Arc<MultiPolygon>>, DeriveError> {
    let close = |b: GridRect| near.iter().any(|n| b.intersects(n));
    let meets = |p: &Polygon| p.rings().map(fantasymapcraft_geom::Ring::bounds).reduce(GridRect::union).is_some_and(close);
    if let Some(b) = cx.brushes {
        let drawn = detail(cx, notes, work, id, painted, b)?.drawn;
        work.spend(vertices(&drawn).saturating_add(steps(drawn.polygons().len()).saturating_mul(steps(near.len()))))?;
        if drawn.polygons().iter().all(meets) {
            return Ok(Some(drawn).filter(|d| !d.is_empty()));
        }
        let kept = MultiPolygon::new(drawn.polygons().iter().filter(|p| meets(p)).cloned());
        return Ok(Some(Arc::new(kept)).filter(|d| !d.is_empty()));
    }
    let mut polygons = Vec::new();
    for polygon in painted.outline.polygons() {
        work.spend(steps(near.len()))?;
        let mut bounds: Option<GridRect> = None;
        for ring in polygon.rings() {
            for chunk in ring.chunks() {
                work.spend(steps(chunk.points().len()))?;
                bounds = GridRect::bounding(bounds.iter().flat_map(|b| [b.min(), b.max()]).chain(chunk.points().iter().copied()));
            }
        }
        if !bounds.is_some_and(close) {
            continue;
        }
        // Every stored ring was canonical, so none is dropped.
        let Some(outer) = polygon.outer().to_ring() else { continue };
        let holes: Vec<_> = polygon.holes().filter_map(|h| h.to_ring()).collect();
        polygons.push(Polygon::new(outer, holes));
    }
    Ok(Some(Arc::new(MultiPolygon::new(polygons))).filter(|d| !d.is_empty()))
}

/// The whole region `id` as this build draws it, every polygon wherever the view is: where a
/// river mouth's cut looks for another shore of its coast (`build/mouths.rs`), so a tile finds
/// what the whole map does. Each vertex read is charged.
pub(super) fn drawn_whole(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, work: &mut Work<'_>, id: ObjectId) -> Result<Option<Arc<MultiPolygon>>, DeriveError> {
    let Some(Payload::Painted { kind: PaintedKind::Region, painted }) = cx.map.object(id).map(|o| o.payload()) else { return Ok(None) };
    let max = cx.limits.max_extent_quanta();
    drawn_near(cx, notes, work, id, painted, &[GridRect::new(GridPoint::new(-max, -max), GridPoint::new(max, max))])
}

/// The regions of `ids` that meet one of the boxes `near`, as drawn, with their ids.
fn coasts_near(
    cx: &Cx<'_, '_>,
    notes: &mut Notes<'_>,
    work: &mut Work<'_>,
    ids: &[ObjectId],
    near: &[GridRect],
    land: bool,
) -> Result<Vec<Coast>, DeriveError> {
    let mut out = Vec::new();
    for &id in ids {
        work.spend(1)?;
        let Some(Payload::Painted { kind: PaintedKind::Region, painted }) = cx.map.object(id).map(|o| o.payload()) else { continue };
        if let Some(region) = drawn_near(cx, notes, work, id, painted, near)? {
            let amp = match cx.brushes {
                Some(b) => detail(cx, notes, work, id, painted, b)?.amp,
                None => 0.0,
            };
            out.push(Coast { id, region, land, amp });
        }
    }
    Ok(out)
}

/// The land of this build (see the [module](self) docs), worked out on first use.
pub(super) fn land(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, work: &mut Work<'_>) -> Result<Land, DeriveError> {
    if let Some(land) = &notes.land.land {
        return Ok(land.clone());
    }
    let land = dry(cx, notes, work, land_regions(cx))?;
    notes.land.land = Some(land.clone());
    Ok(land)
}

/// Every land region, hidden or not, that this build does not leave out.
pub(super) fn land_regions(cx: &Cx<'_, '_>) -> Vec<ObjectId> {
    land_layer(cx.map.kind()).map(|core| objects_of(cx.map, core).filter(|&id| !cx.leaves_out(id) && is_region(cx.map, id)).collect()).unwrap_or_default()
}

/// The coasts (land regions and visible lakes) whose polygons meet one of the boxes `paths`, wherever
/// they lie: what a river's mouth crosses there, as the whole map finds it, when the view is a
/// tile the mouth's cut reaches from afar (#512). This build's own ([`land`]) when it looked at
/// all the land the boxes cover; `None` when the map has no land region.
pub(super) fn coasts_at(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, work: &mut Work<'_>, paths: &[GridRect]) -> Result<Option<Arc<Vec<Coast>>>, DeriveError> {
    let Land::Area { area, coasts, .. } = land(cx, notes, work)? else { return Ok(None) };
    let looked = grown(cx.region, MARGIN);
    if !area.is_empty() && paths.iter().all(|b| looked.contains(b.min()) && looked.contains(b.max())) {
        return Ok(Some(coasts));
    }
    let mut coasts = coasts_near(cx, notes, work, &land_regions(cx), paths, true)?;
    if let Some(water) = water_layer(cx.map.kind()) {
        let visible = visible_in(cx, water, work)?;
        coasts.extend(coasts_near(cx, notes, work, &visible, paths, false)?);
    }
    Ok(Some(Arc::new(coasts)))
}

fn is_region(map: &Map, id: ObjectId) -> bool {
    matches!(map.object(id).map(|o| o.payload()), Some(Payload::Painted { kind: PaintedKind::Region, .. }))
}

/// The clip to the land this build *shows*: [`land_clip`]'s without the hidden regions, which is
/// what a biome colours (hiding land does not move the coast for rivers, but leaves nothing to
/// colour). `None` when none shows near the view.
pub(super) fn shown_clip(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, work: &mut Work<'_>) -> Result<Option<ClipRef>, DeriveError> {
    if let Some(clip) = notes.land.shown {
        return Ok(clip);
    }
    let Some(core) = land_layer(cx.map.kind()) else { return Ok(None) };
    let shown: Vec<ObjectId> = visible_in(cx, core, work)?.into_iter().filter(|&id| is_region(cx.map, id)).collect();
    let clip = if shown.len() == objects_of(cx.map, core).filter(|&id| !cx.leaves_out(id) && is_region(cx.map, id)).count() {
        land_clip(cx, notes, work)?.flatten()
    } else {
        match dry(cx, notes, work, shown)? {
            Land::Area { area, .. } if !area.is_empty() => Some(notes.defs.add_clip(area)?),
            _ => None,
        }
    };
    notes.land.shown = Some(clip);
    Ok(clip)
}

/// The land regions `ids` as drawn near the view, less the visible lakes.
fn dry(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, work: &mut Work<'_>, ids: Vec<ObjectId>) -> Result<Land, DeriveError> {
    let near = grown(cx.region, MARGIN);
    let land = match Some(ids).filter(|ids| !ids.is_empty()) {
        None => Land::None,
        Some(ids) => {
            let mut coasts = coasts_near(cx, notes, work, &ids, &[near], true)?;
            let mut area = MultiPolygon::new(coasts.iter().flat_map(|c| c.region.polygons().iter().cloned()));
            if let Some(water) = water_layer(cx.map.kind())
                && !area.is_empty()
            {
                let visible = visible_in(cx, water, work)?;
                let lakes = coasts_near(cx, notes, work, &visible, &[near], false)?;
                if !lakes.is_empty() {
                    let all = MultiPolygon::new(lakes.iter().flat_map(|c| c.region.polygons().iter().cloned()));
                    work.spend(vertices(&area).saturating_add(vertices(&all)))?;
                    match boolean(&area, &all, BoolOp::Difference, &cx.limits, &budget()) {
                        Ok(dry) => area = dry,
                        Err(e) => notes.land.over_lakes = notes.land.over_lakes.take().or_else(|| Some(e.message().english())),
                    }
                    coasts.extend(lakes);
                }
            }
            Land::Area { area: Arc::new(area), clip: None, coasts: Arc::new(coasts) }
        }
    };
    Ok(land)
}

/// The clip to the land of this build, defined once in the list's defs; `None` when the map has no
/// land (nothing to clip to). `Some(None)` when there is land but none near the view: whatever
/// would be clipped to it shows nothing here.
pub(super) fn land_clip(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, work: &mut Work<'_>) -> Result<Option<Option<ClipRef>>, DeriveError> {
    match land(cx, notes, work)? {
        Land::None => Ok(None),
        Land::Area { clip: Some(c), .. } => Ok(Some(Some(c))),
        Land::Area { area, clip: None, coasts } => {
            if area.is_empty() {
                return Ok(Some(None));
            }
            let c = notes.defs.add_clip(Arc::clone(&area))?;
            notes.land.land = Some(Land::Area { area, clip: Some(c), coasts });
            Ok(Some(Some(c)))
        }
    }
}

/// The polygons of `land` whose bounds meet `bounds`, as one region (shared when all do).
fn near(land: &Arc<MultiPolygon>, bounds: GridRect) -> Arc<MultiPolygon> {
    let meets = |p: &fantasymapcraft_geom::Polygon| p.outer().bounds().intersects(&bounds) || p.holes().iter().any(|h| h.bounds().intersects(&bounds));
    if land.polygons().iter().all(meets) {
        return Arc::clone(land);
    }
    Arc::new(MultiPolygon::new(land.polygons().iter().filter(|p| meets(p)).cloned()))
}

/// How far past a box [`around`] first cuts the land, in quanta (16 map units).
const AROUND: i64 = 16 * 1024;

/// The land as a boolean with a region inside `bounds` sees it, cut down to the land around
/// `bounds` (#337), so a realm pays for the coast near it, not for the whole coast.
///
/// The polygons that meet `bounds` have their rings cut at `bounds` grown by a margin
/// (Sutherland–Hodgman), which keeps their winding inside the cut. The engine rounds every
/// crossing to the grid, so a cut edge is another line, and canonical rings drop a vertex a cut
/// leaves straight-through: the cut is **checked, not assumed**. It stands only when every ring it
/// meets comes back a ring turning its way (a self-crossing ring's lobes can cancel, or the cut can
/// turn it: `Polygon::new` would then change its winding) and the edges whose box meets `bounds`
/// grown by a quantum are those of the land, one for one; otherwise the margin grows four times
/// over, up to the whole land. A boolean with a region inside `bounds`
/// then meets the same edges and crosses them where it crosses the land's (the rest lies past
/// them, and the engine works out a pass's crossings from that pass's segments), so its result is
/// the one the whole land gives, bit for bit: the rule `geom`'s restricted path keeps, "no edge
/// near the window is ever cut" (plan P1b-O1);
/// `derive/it::realms::a_realm_is_drawn_from_the_land_around_it_as_from_the_whole_land`; the
/// checks: `derive/it::realms::a_realm_on_a_self_crossing_coast_keeps_the_land_a_cut_would_cancel`,
/// `derive/it::realms::a_cut_that_turns_a_coast_ring_is_not_taken`,
/// `derive/it::realms::a_cut_that_leaves_a_coast_vertex_straight_through_is_not_taken`.
///
/// Every vertex read is charged, once per cut tried.
pub fn around(land: &Arc<MultiPolygon>, bounds: GridRect, limits: &Limits, work: &mut Work<'_>) -> Result<Arc<MultiPolygon>, DeriveError> {
    let near = near(land, bounds);
    work.spend(vertices(&near))?;
    let Some(all) = ring_bounds(&near) else { return Ok(near) };
    let keep = grown(bounds, 1);
    let max = limits.max_extent_quanta();
    let mut margin = AROUND;
    loop {
        let g = grown(keep, margin);
        // Never past the map: no land lies there to cut.
        let cut = GridRect::new(GridPoint::new(g.min().x.max(-max), g.min().y.max(-max)), GridPoint::new(g.max().x.min(max), g.max().y.min(max)));
        if cut.contains(all.min()) && cut.contains(all.max()) {
            return Ok(near);
        }
        work.spend(vertices(&near))?;
        if let Some(local) = cut_to(&near, cut, keep, limits) {
            return Ok(Arc::new(local));
        }
        margin = margin.saturating_mul(4);
    }
}

/// `land` cut at `cut`, or `None` where that changes an edge whose box meets `keep` (see
/// [`around`]).
fn cut_to(land: &MultiPolygon, cut: GridRect, keep: GridRect, limits: &Limits) -> Option<MultiPolygon> {
    // A ring wholly outside the cut winds 0 everywhere inside it. Any other must come back a ring
    // turning its way, so `Polygon::new` keeps its winding: a cut that leaves it no area (the
    // lobes of a self-crossing ring cancel; #345 review round 1) or turns it is not taken.
    let ring = |r: &Ring| match Ring::new(clip(r.points(), cut), limits) {
        _ if !r.bounds().intersects(&cut) => Some(None),
        Ok(c) if c.winding() == r.winding() => Some(Some(c)),
        _ => None,
    };
    let mut polygons = Vec::new();
    for polygon in land.polygons() {
        let mut holes = Vec::new();
        for h in polygon.holes() {
            holes.extend(ring(h)?);
        }
        match ring(polygon.outer())? {
            Some(outer) => polygons.push(Polygon::new(outer, holes)),
            // A hole left with no outer ring around it would make land of its inside.
            None if !holes.is_empty() => return None,
            None => {}
        }
    }
    let local = MultiPolygon::new(polygons);
    let near = |m: &MultiPolygon| {
        let mut edges: Vec<(GridPoint, GridPoint)> = m.rings().flat_map(Ring::edges).filter(|&(p, q)| GridRect::new(p, q).intersects(&keep)).collect();
        edges.sort_unstable();
        edges
    };
    (near(land) == near(&local)).then_some(local)
}

/// The closed loop `points` cut to `r` (Sutherland–Hodgman): the same winding everywhere inside
/// `r`, its walks outside replaced by walks along `r`'s sides; where an edge crosses a side, the
/// crossing rounded to the nearest grid point on that side.
fn clip(points: &[GridPoint], r: GridRect) -> Vec<GridPoint> {
    let mut out = points.to_vec();
    for side in 0..4u8 {
        let (lo, hi) = (r.min(), r.max());
        let inside = |p: GridPoint| match side {
            0 => p.x >= lo.x,
            1 => p.x <= hi.x,
            2 => p.y >= lo.y,
            _ => p.y <= hi.y,
        };
        // `p` and `q` on either side of the side's line, so they differ across it.
        let at = |p: GridPoint, q: GridPoint| match side {
            0 | 1 => {
                let x = if side == 0 { lo.x } else { hi.x };
                GridPoint::new(x, p.y + along(x - p.x, q.y - p.y, q.x - p.x))
            }
            _ => {
                let y = if side == 2 { lo.y } else { hi.y };
                GridPoint::new(p.x + along(y - p.y, q.x - p.x, q.y - p.y), y)
            }
        };
        let walk = std::mem::take(&mut out);
        for (&p, &q) in walk.iter().zip(walk.iter().cycle().skip(1)) {
            match (inside(p), inside(q)) {
                (true, true) => out.push(q),
                (true, false) => out.push(at(p, q)),
                (false, true) => out.extend([at(p, q), q]),
                (false, false) => {}
            }
        }
    }
    out
}

/// `a · b / c` rounded to the nearest integer (halves away from zero), exactly; `c` is not 0 and
/// `|a| ≤ |c|`, so the result is at most `|b|`.
fn along(a: i64, b: i64, c: i64) -> i64 {
    let (n, d) = (i128::from(a) * i128::from(b), i128::from(c));
    let (n, d) = if d < 0 { (-n, -d) } else { (n, d) };
    let q = (2 * n.abs() + d) / (2 * d);
    i64::try_from(if n < 0 { -q } else { q }).unwrap_or_default()
}
