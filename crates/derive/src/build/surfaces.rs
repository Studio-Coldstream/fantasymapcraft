//! Surfaces (R6 C2): a town's squares, gardens, fields, water and quays, drawn from their kind and
//! their stored area, in the order of their layer.
//!
//! **Edges.** Every surface has an edge [`EDGE_MU`] wide, as a street's kerb is, in the layer's
//! ink. Those of squares and water lie just outside the area and are placed with the layer's route
//! casings (`build/lines.rs`), below every fill there: a street opens into a square, a river into
//! a harbour (a town's rivers have the same edge, placed with these), and two waters that overlap
//! are one. A garden, a field and a quay keep their edge, drawn along their outline, whatever they
//! touch.
//!
//! **Colours.** A square is filled as the streets are and water as the water layer is, by their
//! styles in the look. Gardens, fields and quays are in the palette's roles `green` and `quay`, a
//! garden a little ([`GARDEN_TONE`]) and a field much paler ([`FIELD_TONE`]): a pattern in its print grey, as a realm's, and a role the palette
//! does not paint in a stand-in ([`FALLBACK_SURFACES`]), each reported.
//!
//! **The ground** (R6 C10). Where a map's ground is grass (`MapSettings::ground`), the whole page is
//! covered in a pale green below everything in the Ground layer, clipped to the paper and hidden
//! when the whole Ground layer is; where it is stone (a Battle map's, D263 6a), in the look's stone
//! below the Battle Ground layer, and so below its floors. It belongs to the map and not to one of the user's layers
//! inside Ground, so hiding or fading one of those leaves it.
//!
//! **Furrows.** A field has parallel furrows along the longest of its edges, or the way most of its
//! outline runs where no edge is long (a smooth outline is many short ones), [`FURROW_MU`] apart,
//! counted from that edge, so moving the field moves them with it. Each is cut where it crosses
//! the field's edges (even-odd), worked out from the whole field, so every tile draws the same.
//! Past [`MAX_FURROWS`] they are left out, reported ([`Notice::Simplified`]).

use std::collections::BTreeSet;
use std::sync::Arc;

use fantasymapcraft_base::canon::to_grid;
use fantasymapcraft_base::{ObjectId, QUANTA_PER_MU, Quanta};
use fantasymapcraft_doc::{CoreKind, GroundCover, MapKind, Surface, SurfaceKind};
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon, Polygon, Ring};
use fantasymapcraft_pack::{Colour, Role as PaintRole};

use super::biomes::painted_by;
use super::plumbing::{Cx, Layer, Notes, grown, steps, toned, vertices};
use super::{Notice, Role};
use crate::list::{Item, Opacity, Paint, PathStyle};
use crate::{DeriveError, Work};

/// How wide a surface's edge is, in map units: a street's kerb on a new City map.
pub const EDGE_MU: f64 = 0.7;
/// One over the share of a field's outline its longest edge must be for the furrows to run along it.
const LONG_EDGE: f64 = 12.0;
/// How far apart a field's furrows are, in map units: 3 m on a new City map.
pub const FURROW_MU: f64 = 6.0;
/// How wide a furrow is, in map units.
pub const FURROW_WIDTH_MU: f64 = 0.8;
/// A garden is drawn in the green at this fraction of its opacity, so the paper shows in it.
pub const GARDEN_TONE: f64 = 0.8;
/// A field is drawn in the green at this fraction of its opacity.
pub const FIELD_TONE: f64 = 0.45;
/// A town's open ground, where it is grass, is drawn in the green at this fraction of its opacity:
/// paler than a garden on it.
pub const GRASS_TONE: f64 = 0.5;
/// A furrow is drawn in the ink at this fraction of its opacity.
pub const FURROW_TONE: f64 = 0.16;
/// The most crossings of a field's furrows with its edges.
pub const MAX_FURROWS: usize = 1 << 16;
/// The stand-ins of the palette roles surfaces are drawn in, for a look that does not paint them:
/// our own choice.
pub const FALLBACK_SURFACES: [(PaintRole, Colour); 2] =
    [(PaintRole::Green, Colour([0xa1, 0xae, 0x78, 0xff])), (PaintRole::Quay, Colour([0xc5, 0xba, 0xa4, 0xff]))];
/// The same for a Battle map's ground (`battle_floors`): a moss green that sits beside its stone, and the rest.
pub const FALLBACK_BATTLE: [(PaintRole, Colour); 6] = [
    (PaintRole::Green, Colour([0x7c, 0x88, 0x58, 0xff])),
    (PaintRole::Floor, Colour([0xa8, 0xa0, 0x92, 0xff])),
    (PaintRole::Planks, Colour([0xa0, 0x7a, 0x58, 0xff])),
    (PaintRole::Stone, Colour([0x90, 0x88, 0x7c, 0xff])),
    (PaintRole::Water, Colour([0x50, 0x80, 0x8e, 0xff])),
    (PaintRole::Surround, Colour([0x48, 0x43, 0x3d, 0xff])),
];

const Q: f64 = QUANTA_PER_MU as f64;

/// What a build has found of surfaces so far.
#[derive(Clone, Debug, Default)]
pub(super) struct State {
    stand_ins: BTreeSet<PaintRole>,
    greyed: BTreeSet<PaintRole>,
}

impl State {
    /// What this build reports of surfaces.
    pub(super) fn notices(&self) -> impl Iterator<Item = Notice> + '_ {
        let stand_ins = self.stand_ins.iter().map(|role| Notice::SurfaceColour { role: role.as_str().to_owned() });
        stand_ins.chain(self.greyed.iter().map(|&role| Notice::PatternGrey { role }))
    }
}

/// The colour palette role `role` is painted in, its print grey for a pattern, or its stand-in
/// (each but the first reported).
pub(super) fn painted(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, role: PaintRole) -> Colour {
    match cx.palette.and_then(|p| painted_by(p, role)) {
        Some((c, greyed)) => {
            notes.surfaces.greyed.extend(greyed);
            c
        }
        None => {
            notes.surfaces.stand_ins.insert(role);
            let stand_ins: &[(PaintRole, Colour)] = if cx.map.kind() == MapKind::Battle { &FALLBACK_BATTLE } else { &FALLBACK_SURFACES };
            stand_ins.iter().find(|(r, _)| *r == role).map_or(super::FALLBACK_FILL, |(_, c)| *c)
        }
    }
}

/// The open ground of the layer `lay`, a City or Battle map's Ground layer (see the [module](self) docs).
pub(super) fn ground(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, lay: &mut Layer, work: &mut Work<'_>) -> Result<(), DeriveError> {
    notes.colours.notices.extend(Notice::not_drawn(cx.map, super::DrawnAs::MapGround, &cx.map.settings().ground_drawn_as));
    let Some(cover) = cx.map.settings().ground else { return Ok(()) };
    let page = cx.map.meta().extent;
    if !page.intersects(&cx.region) {
        return Ok(());
    }
    let (lo, hi) = (page.min(), page.max());
    // An extent the map's limits hold is a ring; one that were not would have no ground.
    let Ok(ring) = Ring::new([lo, GridPoint::new(hi.x, lo.y), hi, GridPoint::new(lo.x, hi.y)], &cx.limits) else { return Ok(()) };
    if cover == GroundCover::Grass && cx.map.kind() == MapKind::Battle {
        // As grass that is painted or laid in a yard: the same stuff looks the same.
        let page = MultiPolygon::new([Polygon::new(ring, [])]);
        let floor = super::battle_floors::Floor { kind: fantasymapcraft_doc::FloorKind::Grass, region: &page, seed: 0, cell: cx.map.cell_side(), whole: false };
        return super::battle_floors::lay(cx, notes, work, &mut lay.items, lay.kind, &floor);
    }
    let fill = match cover {
        GroundCover::Grass => toned(painted(cx, notes, PaintRole::Green), GRASS_TONE),
        // The look's stone, else its Ground layer's fill: the rock a Battle map's rooms are cut from (D263 6a).
        GroundCover::Stone => {
            cx.palette.and_then(|p| super::biomes::painted_by(p, PaintRole::Stone)).map_or_else(|| notes.colours.fill(CoreKind::BattleGround), |(c, _)| c)
        }
    };
    notes.count_items(1, work)?;
    lay.items.push(Item::Path { geom: Arc::new(MultiPolygon::new([Polygon::new(ring, [])])), style: PathStyle::Fill, paint: Paint::Solid(fill) });
    Ok(())
}

/// Draws one surface of the layer `lay` (see the [module](self) docs).
pub(super) fn draw(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, lay: &mut Layer, work: &mut Work<'_>, id: ObjectId, surface: &Surface) -> Result<(), DeriveError> {
    if cx.map.kind() == MapKind::Battle {
        return super::battle_floors::draw(cx, notes, lay, work, id, surface);
    }
    work.spend(steps(surface.area.polygons().len()))?;
    let edge = (EDGE_MU * Q).round() as i64;
    let near = |b: GridRect| grown(b, edge.saturating_add(1)).intersects(&cx.region);
    if !surface.area.bounds().is_some_and(near) {
        return Ok(());
    }
    let parts: Vec<Polygon> = surface.area.polygons().iter().filter(|p| near(p.outer().bounds())).cloned().collect();
    if parts.is_empty() {
        return Ok(());
    }
    let area = Arc::new(MultiPolygon::new(parts));
    work.spend(vertices(&area).saturating_mul(2))?;
    let ink = notes.colours.role(lay.kind, Role::Ink);
    let fill = match surface.kind {
        SurfaceKind::Square => notes.colours.fill(CoreKind::CityStreets),
        SurfaceKind::Water => notes.colours.fill(CoreKind::CityWater),
        SurfaceKind::Garden => toned(painted(cx, notes, PaintRole::Green), GARDEN_TONE),
        SurfaceKind::Field => toned(painted(cx, notes, PaintRole::Green), FIELD_TONE),
        SurfaceKind::Quay => painted(cx, notes, PaintRole::Quay),
        // A Battle map's kinds, which a town has none of (`SurfaceKind::is_of`).
        SurfaceKind::Flagstone
        | SurfaceKind::Planks
        | SurfaceKind::Dirt
        | SurfaceKind::Grass
        | SurfaceKind::Pit
        | SurfaceKind::Cave
        | SurfaceKind::Bog
        | SurfaceKind::Stone
        | SurfaceKind::Rock
        | SurfaceKind::DeepWater => return Ok(()),
    };
    let group = |items: Vec<Item>| Item::Group { layer: lay.kind, object: Some(id), consequence: false, opacity: Opacity::OPAQUE, clip: None, items };
    let outline = |width| Item::Path { geom: Arc::clone(&area), style: PathStyle::Stroke { width: Quanta(width) }, paint: Paint::Solid(ink) };
    let joined = matches!(surface.kind, SurfaceKind::Square | SurfaceKind::Water);
    if joined {
        // Twice as wide as it shows: the fill covers the inner half.
        notes.count_items(2, work)?;
        lay.casings_at.get_or_insert(lay.items.len());
        lay.casings.push(group(vec![outline(2 * edge)]));
    }
    let mut items = vec![Item::Path { geom: Arc::clone(&area), style: PathStyle::Fill, paint: Paint::Solid(fill) }];
    if surface.kind == SurfaceKind::Field {
        match furrows(cx, &surface.area, work)? {
            Some(f) if !f.is_empty() => {
                items.push(Item::Path { geom: Arc::new(f), style: PathStyle::Fill, paint: Paint::Solid(toned(ink, FURROW_TONE)) });
            }
            Some(_) => {}
            None => notes.plain_by(lay.kind, format!("a field has more than {MAX_FURROWS} furrow ends, so its furrows are left out")),
        }
    }
    if !joined {
        items.push(outline(edge));
    }
    notes.count_items(steps(items.len()).saturating_add(1), work)?;
    lay.items.push(group(items));
    Ok(())
}

/// The way most of `edges` runs, as a unit vector: each edge counts by its length, and the same
/// both ways along it, by the double of its angle. Across the map where none stands out.
fn lie(edges: impl Iterator<Item = ([f64; 2], [f64; 2])>) -> [f64; 2] {
    let (mut x, mut y) = (0.0f64, 0.0f64);
    for (a, b) in edges {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let long = (dx * dx + dy * dy).sqrt();
        if long > 0.0 {
            x += (dx * dx - dy * dy) / long;
            y += 2.0 * dx * dy / long;
        }
    }
    let long = (x * x + y * y).sqrt();
    if long < 1.0 {
        return [1.0, 0.0];
    }
    // Half the angle of (x, y).
    let c = ((1.0 + x / long) / 2.0).max(0.0).sqrt();
    let s = ((1.0 - x / long) / 2.0).max(0.0).sqrt();
    [c, if y < 0.0 { -s } else { s }]
}

/// The furrows of a field that meet the view, each a thin rectangle; `None` past [`MAX_FURROWS`].
fn furrows(cx: &Cx<'_, '_>, area: &MultiPolygon, work: &mut Work<'_>) -> Result<Option<MultiPolygon>, DeriveError> {
    work.spend(vertices(area).saturating_mul(2))?;
    let edges = || area.rings().flat_map(Ring::edges).map(|(a, b)| ([a.x as f64, a.y as f64], [b.x as f64, b.y as f64]));
    let length2 = |(a, b): &([f64; 2], [f64; 2])| (b[0] - a[0]) * (b[0] - a[0]) + (b[1] - a[1]) * (b[1] - a[1]);
    // The first of the longest edges: `max_by` would give the last.
    let Some((from, to)) = edges().reduce(|x, y| if length2(&y) > length2(&x) { y } else { x }) else { return Ok(Some(MultiPolygon::empty())) };
    let long = length2(&(from, to)).sqrt();
    let round: f64 = edges().map(|e| length2(&e).sqrt()).sum();
    let u = if long * LONG_EDGE >= round { [(to[0] - from[0]) / long, (to[1] - from[1]) / long] } else { lie(edges()) };
    let n = [-u[1], u[0]];
    // Along the furrows, and across them in furrows' distances, half a distance in from the edge.
    let gap = FURROW_MU * Q;
    let turned = |p: [f64; 2]| {
        let d = [p[0] - from[0], p[1] - from[1]];
        (d[0] * u[0] + d[1] * u[1], (d[0] * n[0] + d[1] * n[1]) / gap - 0.5)
    };
    // Where each furrow crosses the field's edges: the furrow's number and how far along it.
    let mut crossings: Vec<(i64, f64)> = Vec::new();
    for (a, b) in edges() {
        let ((ax, ay), (bx, by)) = (turned(a), turned(b));
        // Half open, so a furrow through a corner crosses one of its two edges, or both or none.
        let (lo, hi) = (ay.min(by).ceil() as i64, ay.max(by).ceil() as i64);
        if crossings.len().saturating_add(usize::try_from(hi - lo).unwrap_or(usize::MAX)) > MAX_FURROWS {
            return Ok(None);
        }
        work.spend(hi.abs_diff(lo))?;
        crossings.extend((lo..hi).map(|k| (k, ax + (bx - ax) * (k as f64 - ay) / (by - ay))));
    }
    crossings.sort_unstable_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let half = FURROW_WIDTH_MU * Q / 2.0;
    let mut out = Vec::new();
    for pair in crossings.chunk_by(|a, b| a.0 == b.0).flat_map(|furrow| furrow.as_chunks::<2>().0) {
        let [(k, start), (_, end)] = pair;
        let across = (*k as f64 + 0.5) * gap;
        let corner = |along: f64, across: f64| {
            let p = [from[0] + u[0] * along + n[0] * across, from[1] + u[1] * along + n[1] * across];
            Some(GridPoint::new(to_grid(p[0])?, to_grid(p[1])?))
        };
        let corners = [corner(*start, across - half), corner(*end, across - half), corner(*end, across + half), corner(*start, across + half)];
        let [Some(a), Some(b), Some(c), Some(d)] = corners else { continue };
        if !GridRect::bounding([a, b, c, d]).is_some_and(|r| r.intersects(&cx.region)) {
            continue;
        }
        // One shorter than it is wide, or past the map's limits, is no furrow.
        if let Ok(ring) = Ring::new([a, b, c, d], &cx.limits) {
            work.spend(4)?;
            out.push(Polygon::new(ring, []));
        }
    }
    Ok(Some(MultiPolygon::new(out)))
}
