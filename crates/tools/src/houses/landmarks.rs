//! `houses.landmarks` and `houses.landmarks_preview` (R6 C9, D250): the special buildings a town is found by,
//! suggested by its size and put where such buildings stood.
//!
//! **One town to a map.** The houses are counted, and the middle found, over the whole map: two towns on one map are
//! taken for one.
//!
//! **By size.** The houses of the town's rows and quarters are counted (back buildings with them, not trees, not
//! those deleted). Under 100 it is a village: a church, and a mill or an inn. Under 1,000 it is a town: a market
//! hall and a market cross on its square, a church in its yard, a round building. From 1,000 it is a city: a
//! guildhall, a cathedral in its close, parish churches (one for each 400 houses, two to four) and an abbey. Houses
//! make way for landmarks, so the count falls when they are placed: the size is never taken smaller than the
//! landmarks standing show (a cathedral, a guildhall, an abbey or a parish church a city; a market hall, a market
//! cross or a round building a town), and a town just past a threshold is not offered a smaller town's set once its
//! own stands. A kind that already stands on the map (an ordinary building showing its slot, or a pinned symbol
//! of it in a loaded pack) is not suggested again.
//!
//! **Where.** The town's middle is its largest open square, or else where its two widest streets cross, or else the
//! middle of its widest street. The hall and the guildhall stand nearest it, the cross on the square itself (clear of
//! the streets that cross it, water and what stands there; else as the hall), the church and the cathedral near it
//! with a yard round them (an open green, so houses keep off it; without one where none fits), the round building and
//! the inn a third of the way out along the widest street, the mill at the edge of the houses, and parish churches
//! and the abbey half way out, as far from the other landmarks as that allows. Each stands on a street as a house would, facing
//! it at the set-back, kept off other streets, water, squares, walls, buildings placed by hand and houses that will
//! not make way (moved, sized or pinned by hand, or locked): `city` is asked where a row of nothing but that building
//! would put it (C7's contract, [`super::town::Sites`]). The other houses are not in its way: when the landmark is
//! placed they make way, as they do for any building placed by hand ([`super::adapt`]), in the same undo step.
//!
//! **Bounded.** The town is read once a call; each ground (a drawing, with or without its yard) is asked of `city`
//! once, at most twice a kind, each asking a bounded number of re-derivations within `city`'s budget.
//!
//! **Only drawings the map's packs have.** A kind whose slot no loaded pack draws is said, by name, in `missing`
//! and in a notice, never placed as something else (rule 15). Market Town draws every kind (the owner approved the
//! last seven drawings in D258), so with the host packs nothing is missing; a map whose packs lack one still says so.
//!
//! **A preview, then Keep.** `houses.landmarks_preview` changes nothing: it says what would be placed and where,
//! and returns a [`Stamp`], which binds the objects of the layers read and those layers' locks. `houses.landmarks`
//! with that stamp places exactly that, or refuses with `base_changed` when the town or a lock changed since; without
//! one it places what the same request suggests now. Each landmark is an ordinary building with its name, which the
//! user can move, swap or delete.

use std::collections::BTreeMap;
use std::sync::Arc;

use fantasymapcraft_base::canon::canon_sin_cos;
use fantasymapcraft_base::{Message, ObjectId, QUANTA_PER_MU, Seed};
use fantasymapcraft_city::House;
use fantasymapcraft_derive::CancelToken;
use fantasymapcraft_doc::object::ROTATION_STEPS;
use fantasymapcraft_doc::{CoreKind, LayerId, LineShape, Map, ObjectContent, Payload, PlacementOverrides, RefId, Surface, SurfaceKind, SymbolChoice, Xform};
use fantasymapcraft_engine::tool::{Area, Effects, ModeSet, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use fantasymapcraft_engine::{Authority, Key, Keys, ReadWriteSet, ToolError, Tx};
use fantasymapcraft_format::Patch;
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GridPoint, GridRect, MultiPolygon, boolean};
use fantasymapcraft_pack::Pack;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::town::{self, Drawer, Part};
use crate::line::{failed, lit};
use crate::preview::{self, Basis, Stamp};
use crate::route::MU_PER_M;

/// The recipe a stamp names, and its version: raised when the same town would get other landmarks.
pub const RECIPE: &str = "houses.landmarks";
pub const RECIPE_VERSION: u32 = 1;

/// Below this many houses a town is a village; from the second, a city.
pub const VILLAGE: usize = 100;
pub const CITY: usize = 1000;
/// Houses for each parish church of a city, and how many it has at the least and the most.
const PER_PARISH: usize = 400;
const PARISHES: [usize; 2] = [2, 4];
/// The most objects one call places: landmarks and their yards.
pub const MOST: u32 = 16;

/// How wide the open ground round a church, and round a cathedral, is (sides and back), in metres.
const CHURCHYARD_M: f64 = 5.0;
const CLOSE_M: f64 = 10.0;
/// How far apart two landmarks stand at the least, in metres.
const APART_M: f64 = 6.0;
/// A building on a square that does not fit at its middle is tried this far apart, in metres, on so many rings of
/// eight points round it.
const SQUARE_STEP_M: f64 = 3.0;
const SQUARE_RINGS: u32 = 4;

/// The core layers the suggestion reads.
const READS: [CoreKind; 5] = [CoreKind::CityStreets, CoreKind::CityBuildings, CoreKind::CityGround, CoreKind::CityWater, CoreKind::CityWalls];

pub(super) const SPECS: [ToolSpec; 2] = [
    ToolSpec {
        id: "houses.landmarks",
        title: "Place a town's landmarks",
        summary: "Puts the special buildings a town of its size has where they would stand: a church, a hall and a market cross by the square, and more in a larger town. Houses make way. With a preview's stamp it places exactly what was previewed. Kinds no loaded pack draws yet are named, not placed.",
        beginner: "Add a church, a hall and the town's other landmarks.",
        area: Area::Houses,
        modes: ModeSet::CITY,
        effects: Effects::EDITS,
        params: Params::of::<PlaceLandmarks>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: place_deps,
        run: place,
    },
    ToolSpec {
        id: "houses.landmarks_preview",
        title: "Preview a town's landmarks",
        summary: "Says which special buildings houses.landmarks would place for a town of this size, and where, without changing the map; its stamp keeps them. Kinds no loaded pack draws yet are named.",
        beginner: "See which landmarks the town would get.",
        area: Area::Houses,
        modes: ModeSet::CITY,
        effects: Effects::READ_ONLY,
        params: Params::of::<PreviewLandmarks>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: ReadWriteSet::reads_map,
        run: preview_run,
    },
];

/// `houses.landmarks_preview`'s parameters.
#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PreviewLandmarks {
    /// Which drawing of each kind, and whether a village gets a mill or an inn: from the map and the town when left
    /// out.
    #[serde(default)]
    pub seed: Option<u64>,
}

impl ParamType for PreviewLandmarks {
    fn check(&self) -> Result<(), ToolError> {
        Ok(())
    }
}

/// `houses.landmarks`' parameters.
#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlaceLandmarks {
    /// As the preview's; left out with a stamp, the stamp's.
    #[serde(default)]
    pub seed: Option<u64>,
    /// The stamp `houses.landmarks_preview` returned: places exactly what it showed, or refuses with `base_changed`.
    #[serde(default)]
    pub stamp: Option<Stamp>,
}

impl ParamType for PlaceLandmarks {
    fn check(&self) -> Result<(), ToolError> {
        self.stamp.as_ref().map_or(Ok(()), Stamp::check)
    }
}

/// The kinds of special building.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Church,
    Mill,
    Inn,
    Hall,
    MarketCross,
    Round,
    Guildhall,
    Cathedral,
    ParishChurch,
    Abbey,
}

impl Kind {
    /// The pack slot that draws it.
    pub fn slot(self) -> &'static str {
        match self {
            Kind::Church | Kind::ParishChurch => "town.church",
            Kind::Mill => "town.mill",
            Kind::Inn => "town.inn",
            Kind::Hall => "town.hall",
            Kind::MarketCross => "town.cross",
            Kind::Round => "town.rotunda",
            Kind::Guildhall => "town.guildhall",
            Kind::Cathedral => "town.cathedral",
            Kind::Abbey => "town.abbey",
        }
    }

    /// Its name on the map (English: a name is the user's text once placed).
    pub fn name(self) -> &'static str {
        match self {
            Kind::Church => "Church",
            Kind::Mill => "Mill",
            Kind::Inn => "Inn",
            Kind::Hall => "Market hall",
            Kind::MarketCross => "Market cross",
            Kind::Round => "Round building",
            Kind::Guildhall => "Guildhall",
            Kind::Cathedral => "Cathedral",
            Kind::ParishChurch => "Parish church",
            Kind::Abbey => "Abbey",
        }
    }

    /// The open ground round it, and its name: (metres, name).
    fn yard(self) -> Option<(f64, &'static str)> {
        match self {
            Kind::Church | Kind::ParishChurch => Some((CHURCHYARD_M, "Churchyard")),
            Kind::Cathedral => Some((CLOSE_M, "Cathedral close")),
            _ => None,
        }
    }

    /// Where it stands.
    fn stands(self) -> Where {
        match self {
            Kind::Hall | Kind::Guildhall | Kind::Church | Kind::Cathedral => Where::Near,
            Kind::MarketCross => Where::OnSquare,
            Kind::Round | Kind::Inn => Where::Along,
            Kind::Mill => Where::Edge,
            Kind::ParishChurch | Kind::Abbey => Where::Apart,
        }
    }
}

/// Where a kind stands, from the town's middle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Where {
    /// As near the middle as it fits.
    Near,
    /// On the square itself, at its middle; as `Near` without a square.
    OnSquare,
    /// Along the widest street, a third of the way out.
    Along,
    /// As far out along the streets as the town goes.
    Edge,
    /// As far from the other landmarks as it can, within the town.
    Apart,
}

/// How large a town is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Size {
    Village,
    Town,
    City,
}

impl Size {
    pub fn of(houses: usize) -> Size {
        if houses < VILLAGE {
            Size::Village
        } else if houses < CITY {
            Size::Town
        } else {
            Size::City
        }
    }

    /// The set a town of this size has, in the order they are placed; `mill` chooses a village's mill over its inn.
    fn set(self, houses: usize, mill: bool) -> Vec<Kind> {
        match self {
            Size::Village => vec![Kind::Church, if mill { Kind::Mill } else { Kind::Inn }],
            Size::Town => vec![Kind::Hall, Kind::MarketCross, Kind::Church, Kind::Round],
            Size::City => {
                let parishes = (houses / PER_PARISH).clamp(PARISHES[0], PARISHES[1]);
                let mut set = vec![Kind::Guildhall, Kind::Cathedral];
                set.extend(std::iter::repeat_n(Kind::ParishChurch, parishes));
                set.push(Kind::Abbey);
                set
            }
        }
    }
}

/// One landmark suggested.
#[derive(Clone, Debug, PartialEq)]
pub struct Landmark {
    pub kind: Kind,
    pub choice: SymbolChoice,
    pub xform: Xform,
    /// Its yard, on the map, when it has one.
    pub yard: Option<(MultiPolygon, &'static str)>,
}

/// What the town gets.
#[derive(Clone, Debug, Default)]
pub struct Suggestion {
    pub houses: usize,
    /// How large the town is taken to be: by its houses, and never smaller than its standing landmarks show.
    pub size: Option<Size>,
    pub landmarks: Vec<Landmark>,
    /// Kinds no loaded pack draws.
    pub missing: Vec<Kind>,
    /// Kinds that fit nowhere on the streets.
    pub unplaced: Vec<Kind>,
    /// Kinds that stand already, each with the building that shows it.
    pub standing: Vec<(Kind, ObjectId)>,
    /// The town's middle, map units.
    pub middle: Option<[f64; 2]>,
}

/// The houses standing in the town: those of rows and quarters and their back buildings, not trees, not deleted.
pub fn houses_in(map: &Map) -> usize {
    town::objects_of(map, &[CoreKind::CityBuildings])
        .filter(|(id, _, _)| matches!(town::part(map, *id), Some((_, Part::House(_) | Part::Back(_)))))
        .filter(|(id, _, _)| !matches!(map.object(*id).map(|o| o.payload()), Some(Payload::Instance { placement, .. }) if placement.tombstone))
        .count()
}

/// The ordinary buildings of `map` (not a row's or a quarter's, not deleted), each with the slot it shows and its
/// name: a slot's own, or a pinned symbol's in the loaded pack that holds its drawing.
fn buildings(map: &Map, packs: &[Arc<Pack>]) -> Vec<(ObjectId, String, String)> {
    let pinned =
        |pack: &fantasymapcraft_doc::PackRef, symbol: &RefId| crate::symbol::pinned(packs, pack, symbol).ok().map(|(_, s)| s.slot().as_str().to_owned());
    town::objects_of(map, &[CoreKind::CityBuildings])
        .filter(|(id, _, _)| town::part(map, *id).is_none())
        .filter_map(|(id, _, _)| {
            let o = map.object(id)?;
            let Payload::Instance { choice, placement, .. } = o.payload() else { return None };
            if placement.tombstone {
                return None;
            }
            let slot = match choice {
                SymbolChoice::Slot { slot, .. } => Some(slot.as_str().to_owned()),
                SymbolChoice::Pinned { pack, symbol } => pinned(pack, symbol),
            }?;
            Some((id, slot, o.content().name.clone()))
        })
        .collect()
}

/// The least size the landmarks standing on `map` show (`buildings`' list), so a town whose houses made way for
/// them is not taken for a smaller one: a cathedral, a guildhall, an abbey or a parish church (a church by the name
/// this command gives a city's) mean a city; a market hall, a market cross or a round building a town.
fn shown(standing: &[(ObjectId, String, String)]) -> Size {
    let has = |slot: &str| standing.iter().filter(|b| b.1 == slot).count();
    let city = [Kind::Cathedral, Kind::Guildhall, Kind::Abbey].iter().any(|k| has(k.slot()) > 0)
        || standing.iter().any(|b| b.1 == Kind::ParishChurch.slot() && b.2 == Kind::ParishChurch.name());
    if city {
        Size::City
    } else if [Kind::Hall, Kind::MarketCross, Kind::Round].iter().any(|k| has(k.slot()) > 0) {
        Size::Town
    } else {
        Size::Village
    }
}

/// A point in quanta from map units, and back.
fn q(p: GridPoint) -> [f64; 2] {
    [p.x as f64, p.y as f64]
}

fn mu(p: [f64; 2]) -> [f64; 2] {
    [p[0] / QUANTA_PER_MU as f64, p[1] / QUANTA_PER_MU as f64]
}

fn dist(a: [f64; 2], b: [f64; 2]) -> f64 {
    ((a[0] - b[0]) * (a[0] - b[0]) + (a[1] - b[1]) * (a[1] - b[1])).sqrt()
}

/// The middle of a region's area (each ring's signed area, so holes count against), in quanta; `None` for none.
fn centroid(region: &MultiPolygon) -> Option<([f64; 2], f64)> {
    let (mut area, mut x, mut y) = (0.0, 0.0, 0.0);
    for ring in region.rings() {
        let p = ring.points();
        for i in 0..p.len() {
            let (a, b) = (q(p[i]), q(p[(i + 1) % p.len()]));
            let cross = a[0] * b[1] - b[0] * a[1];
            area += cross;
            x += (a[0] + b[0]) * cross;
            y += (a[1] + b[1]) * cross;
        }
    }
    (area.abs() > 0.0).then(|| ([x / (3.0 * area), y / (3.0 * area)], area.abs() / 2.0))
}

/// Whether `p` (quanta) lies in `region`: an odd number of its edges cross a ray from it.
fn inside(region: &MultiPolygon, p: [f64; 2]) -> bool {
    let mut odd = false;
    for ring in region.rings() {
        let pts = ring.points();
        for i in 0..pts.len() {
            let (a, b) = (q(pts[i]), q(pts[(i + 1) % pts.len()]));
            if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < a[0] + (p[1] - a[1]) * (b[0] - a[0]) / (b[1] - a[1]) {
                odd = !odd;
            }
        }
    }
    odd
}

/// Where two segments cross, if they do.
fn crossing(a: [f64; 2], b: [f64; 2], c: [f64; 2], d: [f64; 2]) -> Option<[f64; 2]> {
    let r = [b[0] - a[0], b[1] - a[1]];
    let s = [d[0] - c[0], d[1] - c[1]];
    let den = r[0] * s[1] - r[1] * s[0];
    if den == 0.0 {
        return None;
    }
    let t = ((c[0] - a[0]) * s[1] - (c[1] - a[1]) * s[0]) / den;
    let u = ((c[0] - a[0]) * r[1] - (c[1] - a[1]) * r[0]) / den;
    ((0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u)).then(|| [a[0] + t * r[0], a[1] + t * r[1]])
}

/// The town's streets, widest first (then longest, then by id): each its id and its steps in quanta.
fn streets(map: &Map) -> Vec<(ObjectId, f64, Vec<[f64; 2]>)> {
    let mut out: Vec<(ObjectId, f64, f64, Vec<[f64; 2]>)> = town::objects_of(map, &[CoreKind::CityStreets])
        .filter_map(|(id, _, _)| match map.object(id).map(|o| o.payload()) {
            Some(Payload::Line(l)) => match &l.shape {
                LineShape::Route { style, .. } if town::wide(style) > 0.0 => {
                    let steps: Vec<[f64; 2]> = l.steps.iter().map(|&p| q(p)).collect();
                    let length = steps.windows(2).map(|w| dist(w[0], w[1])).sum();
                    Some((id, town::wide(style), length, steps))
                }
                _ => None,
            },
            _ => None,
        })
        .collect();
    out.sort_by(|a, b| b.1.total_cmp(&a.1).then(b.2.total_cmp(&a.2)).then(a.0.cmp(&b.0)));
    out.into_iter().map(|(id, w, _, steps)| (id, w, steps)).collect()
}

/// The town's largest open square: its middle and its area, quanta.
fn square(map: &Map) -> Option<(MultiPolygon, [f64; 2])> {
    let mut best: Option<(MultiPolygon, [f64; 2], f64)> = None;
    for (id, _, _) in town::objects_of(map, &[CoreKind::CityGround]) {
        let Some(Payload::Surface(Surface { kind: SurfaceKind::Square, area, .. })) = map.object(id).map(|o| o.payload()) else { continue };
        let Some((c, a)) = centroid(area) else { continue };
        if best.as_ref().is_none_or(|b| a > b.2) {
            best = Some((area.clone(), c, a));
        }
    }
    best.map(|(area, c, _)| (area, c))
}

/// The town's middle (see the [module](self) docs), quanta.
fn middle(map: &Map, streets: &[(ObjectId, f64, Vec<[f64; 2]>)]) -> Option<[f64; 2]> {
    if let Some((_, c)) = square(map) {
        return Some(c);
    }
    if let [(_, _, a), (_, _, b), ..] = streets {
        for s in a.windows(2) {
            for t in b.windows(2) {
                if let Some(at) = crossing(s[0], s[1], t[0], t[1]) {
                    return Some(at);
                }
            }
        }
    }
    let (_, _, steps) = streets.first()?;
    let total: f64 = steps.windows(2).map(|w| dist(w[0], w[1])).sum();
    let mut left = total / 2.0;
    for w in steps.windows(2) {
        let d = dist(w[0], w[1]);
        if d >= left && d > 0.0 {
            let t = left / d;
            return Some([w[0][0] + t * (w[1][0] - w[0][0]), w[0][1] + t * (w[1][1] - w[0][1])]);
        }
        left -= d;
    }
    steps.first().copied()
}

/// `rect` (about a drawing's anchor, its front the bottom edge) grown by `by` quanta on its sides and back.
fn with_yard(rect: GridRect, by: i64) -> GridRect {
    GridRect::new(GridPoint::new(rect.min().x - by, rect.min().y - by), GridPoint::new(rect.max().x + by, rect.max().y))
}

/// The bounds of a place's ground, grown by `by` quanta.
fn bounds(ring: &fantasymapcraft_geom::Ring, by: f64) -> Option<[f64; 4]> {
    let mut b: Option<[f64; 4]> = None;
    for p in ring.points() {
        let p = q(*p);
        b = Some(b.map_or([p[0], p[1], p[0], p[1]], |[l, t, r, u]| [l.min(p[0]), t.min(p[1]), r.max(p[0]), u.max(p[1])]));
    }
    b.map(|[l, t, r, u]| [l - by, t - by, r + by, u + by])
}

fn overlap(a: [f64; 4], b: [f64; 4]) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}

/// Where the houses of rows and quarters stand, quanta.
fn standing_houses(map: &Map) -> impl Iterator<Item = [f64; 2]> + '_ {
    town::objects_of(map, &[CoreKind::CityBuildings]).filter(|(id, _, _)| town::part(map, *id).is_some()).filter_map(|(id, _, _)| {
        match map.object(id).map(|o| o.payload()) {
            Some(Payload::Instance { xform, placement, .. }) if !placement.tombstone => Some(q(xform.point())),
            _ => None,
        }
    })
}

/// What choosing a place goes by.
struct Pick<'a> {
    /// The town's middle, how far out its houses stand, and how far its streets reach, quanta.
    centre: [f64; 2],
    radius: f64,
    reach: f64,
    /// The widest street.
    main: Option<ObjectId>,
    /// The town's quarters: within one is within the town.
    quarters: &'a [MultiPolygon],
    /// How far apart landmarks stand, quanta.
    apart: f64,
    /// The ground of those placed, grown by half that.
    taken: &'a [[f64; 4]],
}

/// The middle of bounds.
fn mid(b: &[f64; 4]) -> [f64; 2] {
    [(b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0]
}

/// The best of `places` for `kind`, its ground's bounds (grown by half the gap) and whether it is within the town:
/// those within it first, then the others; `None` when every place is taken.
fn best<'p>(places: &'p [(ObjectId, House)], kind: Kind, k: &Pick<'_>) -> Option<(&'p House, [f64; 4], bool)> {
    let free = places
        .iter()
        .filter_map(|(street, h)| bounds(&h.footprint, k.apart / 2.0).map(|b| (*street, h, b)))
        .filter(|(_, _, b)| !k.taken.iter().any(|t| overlap(*t, *b)));
    let score = |street: ObjectId, b: &[f64; 4]| -> (bool, f64) {
        let d = dist(mid(b), k.centre);
        let within = if k.quarters.is_empty() { d <= k.radius } else { k.quarters.iter().any(|q| inside(q, mid(b))) };
        let s = match kind.stands() {
            Where::Near | Where::OnSquare => d,
            // A third of the way out, on the widest street if it can.
            Where::Along => (d - k.radius / 3.0).abs() + if Some(street) == k.main { 0.0 } else { k.reach },
            // At the edge of the houses, just in or just out.
            Where::Edge => (d - k.radius).abs(),
            // Half way out, as far from the other landmarks as that allows.
            Where::Apart => {
                let from = k.taken.iter().map(|t| dist(mid(t), mid(b))).fold(k.reach, f64::min);
                (d - k.radius / 2.0).abs() - from
            }
        };
        // A mill stands at the edge, whatever side of it.
        (!within && kind.stands() != Where::Edge, s)
    };
    free.map(|(street, h, b)| (score(street, &b), h, b))
        .min_by(|a, b| a.0.0.cmp(&b.0.0).then(a.0.1.total_cmp(&b.0.1)).then(a.1.key.cmp(&b.1.key)))
        .map(|((outside, _), h, b)| (h, b, !outside))
}

/// The streets' casings (or fills, where they have no casing), as drawn: what a building on a square keeps off.
fn street_bands(map: &Map) -> Vec<MultiPolygon> {
    town::objects_of(map, &[CoreKind::CityStreets])
        .filter_map(|(id, _, _)| match map.object(id).map(|o| o.payload()) {
            Some(Payload::Line(l)) if matches!(l.shape, LineShape::Route { .. }) => crate::line::band_within(map, l, &crate::line::budget()).ok(),
            _ => None,
        })
        .collect()
}

/// Whether `a` and `b` have ground in common.
fn meet(a: &MultiPolygon, b: &MultiPolygon, limits: &fantasymapcraft_base::Limits) -> Result<bool, ToolError> {
    if !a.bounds().zip(b.bounds()).is_some_and(|(x, y)| x.intersects(&y)) {
        return Ok(false);
    }
    let met = boolean(a, b, BoolOp::Intersection, limits, &BooleanBudget::default()).map_err(|e| failed(&e))?;
    Ok(!met.is_empty())
}

/// Where on `square` (near its middle `c`) a building of ground `rect` stands clear of `off` and of the landmarks
/// placed (`taken`), wholly on the square: its middle, else the nearest of the points [`SQUARE_RINGS`] rings round it hold.
fn on_square(
    square: &MultiPolygon,
    c: [f64; 2],
    rect: GridRect,
    off: &[&MultiPolygon],
    taken: &[[f64; 4]],
    k: &Clear<'_>,
) -> Result<Option<(Xform, [f64; 4])>, ToolError> {
    let step = SQUARE_STEP_M * MU_PER_M * QUANTA_PER_MU as f64;
    let margin = (k.apart / 2.0) as i64;
    let grown = GridRect::new(GridPoint::new(rect.min().x - margin, rect.min().y - margin), GridPoint::new(rect.max().x + margin, rect.max().y + margin));
    let tries = std::iter::once([0.0, 0.0]).chain((1..=SQUARE_RINGS).flat_map(|r| {
        (0..8).map(move |i| {
            let (sin, cos) = canon_sin_cos(f64::from(i) / 8.0);
            [cos * step * f64::from(r), sin * step * f64::from(r)]
        })
    }));
    for d in tries {
        let at = GridPoint::new((c[0] + d[0]).round() as i64, (c[1] + d[1]).round() as i64);
        let xform = Xform::at(at);
        let (Some(ground), Some(wide)) = (town::placed(rect, &xform), town::placed(grown, &xform)) else { continue };
        let Some(b) = ground.rings().next().and_then(|r| bounds(r, k.apart / 2.0)) else { continue };
        if taken.iter().any(|t| overlap(*t, b)) {
            continue;
        }
        let off_square = boolean(&ground, square, BoolOp::Difference, k.limits, &BooleanBudget::default()).map_err(|e| failed(&e))?;
        if !off_square.is_empty() {
            continue;
        }
        let mut clear = true;
        for o in off {
            if meet(&wide, o, k.limits)? {
                clear = false;
                break;
            }
        }
        if clear {
            return Ok(Some((xform, b)));
        }
    }
    Ok(None)
}

/// What a place on a square is checked against.
struct Clear<'a> {
    limits: &'a fantasymapcraft_base::Limits,
    apart: f64,
}

/// The suggestion for `map` with `seed` (see the [module](self) docs).
pub fn suggest(map: &Map, packs: &[Arc<Pack>], seed: Seed, cancel: &CancelToken) -> Result<Suggestion, ToolError> {
    let houses = houses_in(map);
    let streets = streets(map);
    let found = middle(map, &streets);
    let mut out = Suggestion { houses, middle: found.map(mu), ..Suggestion::default() };
    let Some(centre) = found else { return Ok(out) };
    let Some(layer) = town::home(map) else { return Ok(out) };
    let mut there = buildings(map, packs);
    let size = Size::of(houses).max(shown(&there));
    out.size = Some(size);
    let mut set = size.set(houses, seed.0 % 2 == 1);
    // What stands already is not suggested again: each building showing a kind's slot stands for one of it.
    set.retain(|&kind| match there.iter().position(|(_, slot, _)| slot == kind.slot()) {
        Some(at) => {
            out.standing.push((kind, there.remove(at).0));
            false
        }
        None => true,
    });
    let Some(sites) = town::Sites::read(map, packs, cancel)? else { return Ok(out) };
    let mut drawer = Drawer::new(map, packs);
    let apart = APART_M * MU_PER_M * QUANTA_PER_MU as f64;
    // The ground each placed landmark takes, with its yard, grown by half the gap kept between them.
    let mut taken: Vec<[f64; 4]> = Vec::new();
    // How far out the town reaches along its streets.
    let reach = streets.iter().flat_map(|s| s.2.iter()).map(|&p| dist(p, centre)).fold(0.0, f64::max);
    let main = streets.first().map(|s| s.0);
    let square = square(map);
    // How far out its houses stand: the town, as against the open land its streets run on into.
    let radius = standing_houses(map).map(|p| dist(p, centre)).fold(0.0, f64::max);
    let radius = if radius > 0.0 { radius } else { reach };
    let quarters: Vec<MultiPolygon> = town::quarters(map).map(|(_, q, _)| q.area.clone()).collect();
    let limits = map.meta().limits;
    // Where a ground fits, asked once for each ground: a kind's drawings share few.
    let mut asked: BTreeMap<[i64; 4], Vec<(ObjectId, House)>> = BTreeMap::new();
    let bands = if set.iter().any(|k| k.stands() == Where::OnSquare) && square.is_some() { street_bands(map) } else { Vec::new() };
    for (index, kind) in set.into_iter().enumerate() {
        if cancel.is_cancelled() {
            return Err(ToolError::Cancelled);
        }
        let slot = RefId::new(kind.slot()).map_err(|e| failed(&e))?;
        let choice = SymbolChoice::Slot { slot, variant_seed: crate::symbol::seed_for(seed, index) };
        let Some((_, rect)) = drawer.drawing(&choice, layer)? else {
            out.missing.push(kind);
            continue;
        };
        let yard = kind.yard().map(|(m, name)| (with_yard(rect, (m * MU_PER_M * QUANTA_PER_MU as f64) as i64), name));
        let ground = yard.map_or(rect, |(r, _)| r);
        // The cross on the square itself, clear of the streets that cross it, water and what stands there.
        if let (Where::OnSquare, Some((area, c))) = (kind.stands(), square.as_ref()) {
            let off: Vec<&MultiPolygon> = sites.hard().iter().chain(&bands).collect();
            if let Some((xform, b)) = on_square(area, *c, rect, &off, &taken, &Clear { limits: &limits, apart })? {
                taken.push(b);
                out.landmarks.push(Landmark { kind, choice, xform, yard: None });
                continue;
            }
        }
        // With its yard if a place in the town has room for both; else without one.
        let mut found = None;
        for (ground, yard) in [(ground, yard), (rect, None)] {
            let key = [ground.min().x, ground.min().y, ground.max().x, ground.max().y];
            let places = match asked.entry(key) {
                std::collections::btree_map::Entry::Occupied(e) => e.into_mut(),
                std::collections::btree_map::Entry::Vacant(e) => e.insert(sites.places(ground, seed, cancel)?),
            };
            let pick = best(places, kind, &Pick { centre, radius, reach, main, quarters: &quarters, apart, taken: &taken });
            if let Some((house, b, inside)) = pick {
                found = Some((house.clone(), b, yard));
                if inside || yard.is_none() {
                    break;
                }
            }
            if yard.is_none() {
                break;
            }
        }
        let Some((house, b, yard)) = found else {
            out.unplaced.push(kind);
            continue;
        };
        taken.push(b);
        let xform = house.xform;
        let yard = yard.and_then(|(r, name)| town::placed(r, &xform).map(|p| (p, name)));
        out.landmarks.push(Landmark { kind, choice, xform, yard });
    }
    Ok(out)
}

/// The landmark's place in map units and its turn in degrees.
fn where_of(x: &Xform) -> ([f64; 2], f64) {
    let (px, py) = x.point().to_mu();
    ([px.0, py.0], f64::from(x.rotation) * crate::transform::MAX_DEGREES / f64::from(ROTATION_STEPS))
}

fn listed(kinds: &[Kind]) -> Value {
    Value::Array(kinds.iter().map(|k| json!({ "kind": k, "name": k.name(), "slot": k.slot() })).collect())
}

/// The suggestion as a command's value.
fn value_of(s: &Suggestion, seed: Seed) -> Value {
    let landmarks: Vec<Value> = s
        .landmarks
        .iter()
        .map(|l| {
            let (at, rotation) = where_of(&l.xform);
            json!({ "kind": l.kind, "name": l.kind.name(), "slot": l.kind.slot(), "at": at, "rotation": rotation, "yard": l.yard.as_ref().map(|y| y.1) })
        })
        .collect();
    let standing: Vec<Value> = s.standing.iter().map(|(k, id)| json!({ "kind": k, "name": k.name(), "id": id.raw() })).collect();
    json!({
        "houses": s.houses,
        "size": s.size.unwrap_or(Size::of(s.houses)),
        "middle": s.middle,
        "landmarks": landmarks,
        "missing": listed(&s.missing),
        "unplaced": listed(&s.unplaced),
        "standing": standing,
        "seed": seed.0,
    })
}

/// What a suggestion could not do, said (rule 15).
fn notices(s: &Suggestion) -> Vec<Message> {
    let names = |kinds: &[Kind]| kinds.iter().map(|k| k.name()).collect::<Vec<_>>().join(", ");
    let mut out = Vec::new();
    if s.middle.is_none() {
        out.push(Message::new("The town has no streets yet, so there is nowhere to put landmarks. Draw its streets first."));
    }
    if !s.missing.is_empty() {
        out.push(Message::new("No loaded package draws these yet, so they were not placed: {kinds}.").with("kinds", lit(names(&s.missing))));
    }
    if !s.unplaced.is_empty() {
        out.push(Message::new("No street had room for these: {kinds}.").with("kinds", lit(names(&s.unplaced))));
    }
    out
}

/// The request's resolved form, for its digest.
#[derive(Serialize)]
struct Request {
    seed: u64,
}

/// Everything in the layers the suggestion reads, by id and generation.
fn read_objects(map: &Map) -> Vec<ObjectId> {
    town::objects_of(map, &READS).map(|(id, _, _)| id).collect()
}

/// The seed and the stamp of a suggestion on `map`.
fn stamped(map: &Map, packs: &[Arc<Pack>], given: Option<u64>) -> Result<(Seed, Stamp), ToolError> {
    let base = preview::request(RECIPE, &Request { seed: given.unwrap_or(0) })?;
    let seed = given.map_or_else(|| preview::default_seed(map.meta().seed, &base), Seed);
    let request = preview::request(RECIPE, &Request { seed: seed.0 })?;
    let packs: Vec<[u8; 32]> = packs.iter().map(|p| p.as_loaded()).collect();
    let many = read_objects(map);
    let basis =
        Basis { recipe: RECIPE, recipe_version: RECIPE_VERSION, request, packs: &packs, objects: &[], layers: &[], many: &many, adapting: None, locks: &READS };
    Ok((seed, preview::stamp(map, seed, &basis)?))
}

fn preview_run(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<PreviewLandmarks>(params)?;
    let map = tx.map()?;
    let (seed, stamp) = stamped(map, tx.packs(), p.seed)?;
    let s = suggest(map, tx.packs(), seed, tx.cancel())?;
    let mut value = value_of(&s, seed);
    value["stamp"] = serde_json::to_value(&stamp).map_err(|_| ToolError::Failed(Message::new("A preview's stamp could not be written.")))?;
    Ok(Outcome { notices: notices(&s), ..Outcome::value(value) })
}

fn place_deps(_: &Value, _: Option<&Map>) -> ReadWriteSet {
    let reads = Keys::of(READS.iter().map(|&c| Key::Core(c)).chain([Key::Settings]));
    let writes = Keys::of([Key::Core(CoreKind::CityBuildings), Key::Core(CoreKind::CityGround)]);
    ReadWriteSet { reads, writes, ids: MOST }
}

/// The unlocked layer of `core` new objects go into.
fn unlocked(map: &Map, core: CoreKind, what: &'static str) -> Result<LayerId, ToolError> {
    let c = map.layer(core).ok_or_else(|| ToolError::Failed(Message::new("This map has no {layer} layer.").with("layer", lit(what))))?;
    if c.is_locked(c.insert_into) {
        return Err(ToolError::Failed(Message::new("The {layer} layer is locked, so landmarks cannot be placed. Unlock it first.").with("layer", lit(what))));
    }
    Ok(c.insert_into)
}

fn place(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<PlaceLandmarks>(params)?;
    let map = tx.map()?;
    let given = preview::seed_of(p.seed, p.stamp.as_ref())?.map(|s| s.0);
    let (seed, now) = stamped(map, tx.packs(), given)?;
    if let Some(held) = &p.stamp {
        preview::keep(held, &now)?;
    }
    let buildings = unlocked(map, CoreKind::CityBuildings, "Buildings")?;
    let s = suggest(map, tx.packs(), seed, tx.cancel())?;
    if s.landmarks.iter().any(|l| l.yard.is_some()) {
        unlocked(map, CoreKind::CityGround, "Ground")?;
    }
    let mut placed = Vec::new();
    for l in &s.landmarks {
        if let Some((area, name)) = &l.yard {
            let id = tx.allocate()?;
            let content = ObjectContent::new(*name, Payload::Surface(Surface::new(SurfaceKind::Garden, area.clone())));
            tx.apply(Patch::ObjectInsert { core: CoreKind::CityGround, layer: None, id, content })?;
        }
        let id = tx.allocate()?;
        let payload = Payload::Instance { choice: l.choice.clone(), xform: l.xform, area: None, placement: PlacementOverrides::default() };
        tx.apply(Patch::ObjectInsert { core: CoreKind::CityBuildings, layer: Some(buildings), id, content: ObjectContent::new(l.kind.name(), payload) })?;
        placed.push(json!({ "id": id.raw(), "kind": l.kind, "name": l.kind.name() }));
    }
    tx.report_seed(seed)?;
    let mut value = value_of(&s, seed);
    value["placed"] = Value::Array(placed);
    Ok(Outcome { notices: notices(&s), ..Outcome::value(value) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use fantasymapcraft_base::Limits;
    use fantasymapcraft_geom::{Polygon, Ring};

    const Q: i64 = QUANTA_PER_MU;

    fn rect(x0: i64, y0: i64, x1: i64, y1: i64) -> MultiPolygon {
        let pts = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)].map(|(x, y)| GridPoint::new(x * Q, y * Q));
        MultiPolygon::new([Polygon::new(Ring::new(pts.to_vec(), &Limits::default()).unwrap(), [])])
    }

    /// A market cross keeps off a street that crosses its square through the middle, and stays wholly on the
    /// square; with nothing in the way it stands at the middle.
    #[test]
    fn a_building_on_a_square_keeps_off_a_street_through_it() {
        let limits = Limits::default();
        let square = rect(-45, -35, 45, 35);
        let cross = GridRect::new(GridPoint::new(-3 * Q, -3 * Q), GridPoint::new(3 * Q, 3 * Q));
        let k = Clear { limits: &limits, apart: APART_M * MU_PER_M * QUANTA_PER_MU as f64 };
        let (free, _) = on_square(&square, [0.0, 0.0], cross, &[], &[], &k).unwrap().unwrap();
        assert_eq!(free.point(), GridPoint::new(0, 0));
        let street = rect(-60, -7, 60, 7);
        let (x, _) = on_square(&square, [0.0, 0.0], cross, &[&street], &[], &k).unwrap().unwrap();
        let ground = town::placed(cross, &x).unwrap();
        assert!(!meet(&ground, &street, &limits).unwrap(), "on the street at {:?}", x.point());
        let off = boolean(&ground, &square, BoolOp::Difference, &limits, &BooleanBudget::default()).unwrap();
        assert!(off.is_empty(), "off the square at {:?}", x.point());
        // A square the street fills leaves it nowhere.
        assert!(on_square(&rect(-10, -6, 10, 6), [0.0, 0.0], cross, &[&street], &[], &k).unwrap().is_none());
    }
}
