//! Where a world map's road crosses a river: a bridge where the river is a band wider than the road
//! needs, a ford where it is narrower (`lines`' [`fantasymapcraft_lines::bridge::crossings`]).
//!
//! **Derived, never stored**, as a town's bridges are (`build/bridges.rs`): worked out from the road
//! and the rivers each time the list is built, so a road moved, drawn by hand or made by the dress
//! pass has its crossings where it crosses now, and there is nothing to keep in step.
//!
//! **The rivers** ([`State`]) are every river of the World Water layer as drawn (their outlines, all
//! of the map's, not of the region built, so every tile works out the same crossings). A river that is not shown (the
//! Water layer, its own or a group above it hidden or at 0 %) is not crossed: the road runs on. Nor is one `lines` refuses,
//! which is not drawn.
//!
//! **The roads.** Roads and trails ([`is_road`]) of a World map, whatever layer they are in; sea
//! routes and a town's streets are not. How a road crosses is in its own measure ([`style`]): its
//! widest band `w` (casing, fill or dashes), and its bridges in that of a road at least [`LEAST_ROAD`] wide. A bridge's deck is the road's band and a parapet of
//! [`PARAPET`] `w` either side, reaching [`REACH`] `w` onto each bank, with wings as long, and
//! planks across it ([`PLANKS`]); it is drawn
//! as a town's (deck in the layer's fill, parapets and wings in its ink, the planks in it toned, a shadow on the water in the
//! ink at [`SHADOW_TONE`]). A ford is the river drawn again over the road where it crosses, in the
//! Water layer's colours, banks and all, with stepping stones across in the layer's ink, toned.
//! A river at least [`BAND`] `w` wide across is bridged; a narrower one forded.
//!
//! **As the road says** (`doc::RoadBridges`): its bridges, or those over one river, are drawn as many times as large as they are
//! made (deck, parapets, planks, reach and shadow; the deck never narrower than the road and its parapets), or left out, and the
//! fords with them: the road runs on over the water. Where a road crosses does not hang on their size. Whose water a crossing is
//! over is the river it covers most of ([`river_under`]).

use std::sync::Arc;

use fantasymapcraft_base::{Mu, ObjectId, QUANTA_PER_MU, Quanta};
use fantasymapcraft_doc::{CoreKind, Line, LineShape, Map, MapKind, Payload, RouteClass};
use fantasymapcraft_geom::{BoolOp, GridPoint, GridRect, MultiPolygon, Ring, Winding, boolean};
use fantasymapcraft_lines::LinesError;
use fantasymapcraft_lines::bridge::{BridgeStyle, CrossingStyle, RoadCrossings, Water};
use fantasymapcraft_pack::{Colour, Look};

use super::Role;
use super::lines::{BANK_MU, budget, river_bank_mu, route_curve_reach, route_spans};
use super::plumbing::{Cx, Layer, Notes, grown, toned, vertices};
use crate::list::{Item, Opacity, Paint, PathStyle};
use crate::{DeriveError, NoBridgeWhy, Work};

const Q: f64 = QUANTA_PER_MU as f64;
/// Each parapet's width, as a share of the road's widest band.
pub const PARAPET: f64 = 0.2;
/// How far a bridge reaches onto each bank, and its wings' length, as shares of the road's band.
pub const REACH: f64 = 0.8;
/// How far apart a bridge's planks lie at most and how wide each is drawn, as shares of the road's band.
pub const PLANKS: [f64; 2] = [0.34, 0.07];
/// The planks are the layer's ink at this fraction of its opacity.
pub const PLANK_TONE: f64 = 0.6;
/// How far a bridge's shadow falls, across and down, as shares of the road's band.
pub const SHADOW: [f64; 2] = [0.1, 0.16];
/// The shadow is the layer's ink at this fraction of its opacity.
pub const SHADOW_TONE: f64 = 0.35;
/// The narrowest river a road bridges, as a share of its band: narrower, it is forded.
pub const BAND: f64 = 0.5;
/// A run of the road in the water shorter than this share of its band, meeting a bank less steeply
/// than [`BRUSH_SINE`], brushes the bank: no crossing. As short and steeper, it crosses a brook.
pub const BRUSH: f64 = 0.25;
/// The sine below which a short run only brushes the bank ([`BRUSH`]).
pub const BRUSH_SINE: f64 = 0.5;
/// Dry land narrower than this share of its band between two runs in the water is crossed with them:
/// a meander crossed twice is one crossing.
pub const ISLAND: f64 = 1.5;
/// A ford's stones' greatest radius, as a share of the road's band.
pub const STONE: f64 = 0.3;
/// The narrowest a ford's water shows across the road, as a share of its band: a brook narrower is
/// widened there, so the water reads between the stones.
pub const LEAST: f64 = 0.6;
/// A ford's stones are the layer's ink at this fraction of its opacity, outlined in it.
pub const STONE_TONE: f64 = 0.45;

/// Whether a route of `class` is a road that crosses rivers on a World map.
pub fn is_road(class: RouteClass) -> bool {
    matches!(class, RouteClass::Road | RouteClass::Trail)
}

/// The road's widest band, in map units: `None` for a line that is not a road or draws nothing.
fn width(line: &Line) -> Option<f64> {
    let LineShape::Route { class, style, .. } = &line.shape else { return None };
    let w = style.casing_mu.max(style.fill_mu).max(style.dash.map_or(0.0, |d| d.width_mu));
    (is_road(*class) && w.is_finite() && w > 0.0).then_some(w)
}

/// How far past a river's edge its banks are drawn, in map units, as its crossings take it: half the width of the widest of `map`,
/// `look`'s or a river's own, and never less than shows beside a ford's gap. One value for the whole map: a look at each object of the
/// Water layer, charged, so a build asks once ([`State::bank`]).
fn bank_mu(look: &Look, map: &Map, work: &mut Work<'_>) -> Result<f64, DeriveError> {
    let mut widest = river_bank_mu(look);
    for id in super::land::objects_of(map, CoreKind::WorldWater) {
        work.spend(1)?;
        if let Some(Payload::Line(Line { shape: LineShape::River { preset, .. }, .. })) = map.object(id).map(|o| o.payload()) {
            widest = preset.bank_mu.map_or(widest, |own| own.max(widest));
        }
    }
    Ok((widest / 2.0).max(BANK_MU))
}

/// [`bank_mu`] of the build's map, worked out the first time one of its roads asks.
fn bank(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, work: &mut Work<'_>) -> Result<f64, DeriveError> {
    if let Some(bank) = notes.crossings.bank {
        return Ok(bank);
    }
    let bank = bank_mu(notes.colours.look, cx.map, work)?;
    notes.crossings.bank = Some(bank);
    Ok(bank)
}

/// The size `line`'s bridges are of unless one river's are of another; 0: none.
fn usual_size(line: &Line) -> f64 {
    line.bridges.as_ref().and_then(|b| b.size).unwrap_or(1.0)
}

/// The map a road's and a river's usual widths are written for, in map units along its longer side.
const WRITTEN_FOR_EXTENT_MU: f64 = 512.0;
/// How wide the road a bridge is drawn for is at least, in map units on such a map: three quarters of a usual road. A
/// finer one, a trail of dots, has the bridge of a road as wide, or it would be too small to be read as one.
pub const LEAST_ROAD: f64 = 1.2;

/// How many times its written size a route class's style and the usual river are on this map: in
/// step with the map's longer side, so a road reads as a road on a large map. A new World
/// map's symbols follow its extent the same way (`MapSettings::scale_for_extent`). Never less than 1: finer dashes
/// would put a long route of a small map past `lines`' dash limit.
pub fn line_scale(map: &Map) -> f64 {
    let e = map.meta().extent;
    let longer = (e.max().x - e.min().x).max(e.max().y - e.min().y);
    (longer as f64 / Q / WRITTEN_FOR_EXTENT_MU).clamp(1.0, 64.0)
}

/// How wide the road whose bridges `line` has is taken to be: its own band, or [`LEAST_ROAD`].
fn bridged(own: f64, map: &Map) -> f64 {
    own.max(LEAST_ROAD * line_scale(map))
}

/// How the road `line` crosses the rivers of `map`, whose banks reach `bank` past them ([`bank_mu`]), its bridges `size` times as large as
/// they are made: `None` for a line that is not a road.
fn style(line: &Line, bank: f64, map: &Map, size: f64) -> Option<CrossingStyle> {
    let own = width(line)?;
    let made = bridged(own, map);
    let w = made * size;
    let band = w.max(own);
    let max = fantasymapcraft_lines::route::MAX_WIDTH_MU;
    let parapet = (PARAPET * w).max(fantasymapcraft_lines::route::MIN_WIDTH_MU);
    Some(CrossingStyle {
        bridge: BridgeStyle {
            deck: Mu((band + 2.0 * parapet).min(max)),
            parapet: Mu(parapet.min((band + 2.0 * parapet).min(max) / 2.0)),
            reach: Mu((REACH * w).min(max)),
            wing: Mu((REACH * w).min(max)),
            min_span: Mu(BRUSH * own),
            max_span: Mu(fantasymapcraft_lines::route::MAX_DASH_MU),
            min_sine: BRUSH_SINE,
            island: Mu(ISLAND * own),
            shadow: [Mu(SHADOW[0] * w), Mu(SHADOW[1] * w)],
            // A road so thin that its planks would be thinner than a line may be has none.
            planks: (PLANKS[1] * w >= fantasymapcraft_lines::route::MIN_WIDTH_MU).then(|| PLANKS.map(|share| Mu((share * w).min(max)))),
        },
        band: Mu(BAND * own),
        // One wide enough to be bridged as wide as it is joins what `ISLAND` says, as ever; for a finer one two bridges need room for
        // both ends on the bank between them, their wings included.
        join: Mu(if made > own { 2.0 * (REACH + REACH) * made } else { ISLAND * own }.min(fantasymapcraft_lines::route::MAX_DASH_MU)),
        gap: Mu((1.1 * own).min(max)),
        margin: Mu(bank),
        // At least the narrowest line a style takes, so the thinnest road still crosses.
        stone: Mu((STONE * own).max(fantasymapcraft_lines::route::MIN_WIDTH_MU).min(max)),
        least: Mu((LEAST * own).min(max)),
        bank: Mu(bank),
    })
}

/// How far past a road's own band its crossings may draw, in quanta: `None` for a line that is not a
/// road. Its reach onto the banks, a wing, a parapet and the shadow's fall, added together.
pub(super) fn beyond(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, work: &mut Work<'_>, line: &Line) -> Result<Option<i64>, DeriveError> {
    let Some(own) = width(line) else { return Ok(None) };
    let bank = bank(cx, notes, work)?;
    let over = line.bridges.as_ref().map_or(&[][..], |b| b.over.as_slice());
    work.spend(super::plumbing::steps(over.len()))?;
    let w = bridged(own, cx.map) * over.iter().map(|b| b.size).fold(usual_size(line), f64::max).max(1.0);
    let mu = (w - own) / 2.0 + w * (REACH + REACH + PARAPET + SHADOW[0] + SHADOW[1]) + 2.0 * bank;
    Ok(Some((mu * Q).ceil() as i64 + 8))
}

/// What a build has found of the rivers roads cross.
#[derive(Debug, Default)]
pub(super) struct State {
    /// The map's rivers as one area, once worked out: `None` inside when there are none.
    water: Option<Option<Arc<Water>>>,
    /// How far its rivers' banks reach past them ([`bank`]), once worked out.
    bank: Option<f64>,
}

impl State {
    /// Forgets that there is no water ([`super::plumbing::Notes::back_to`]).
    pub(super) fn forget_none(&mut self) {
        self.water.take_if(|w| w.is_none());
    }
}

/// The World Water layer's rivers that are shown, as one area ready for crossing (`None` when there are
/// none). Each river is built as the layer draws it (`build/lines.rs`, once per
/// build); one `lines` refuses is left out.
fn rivers(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, work: &mut Work<'_>) -> Result<Option<Arc<Water>>, DeriveError> {
    if let Some(w) = &notes.crossings.water {
        return Ok(w.clone());
    }
    let mut loops: Vec<Ring> = Vec::new();
    // Once for every road of the build, so as far as the farthest any of the map's crossings reach from their river: the bridges of a
    // wide road, or large ones, reach past the margin its rivers are made with.
    // Only a build that keeps to a room leaves any out.
    let mut reach = 0;
    let kinds = cx.map.kind().core_kinds().iter().filter(|k| work.in_a_room() && k.accepts(fantasymapcraft_doc::PayloadKind::Line));
    for kind in kinds.collect::<Vec<_>>() {
        for id in super::land::objects_of(cx.map, *kind) {
            work.spend(1)?;
            if let Some(Payload::Line(road)) = cx.map.object(id).map(|o| o.payload()) {
                reach = reach.max(beyond(cx, notes, work, road)?.unwrap_or(0));
            }
        }
    }
    for id in super::land::shown_in(cx.map, CoreKind::WorldWater, work)? {
        work.check()?;
        let Some(Payload::Line(line)) = cx.map.object(id).map(|o| o.payload()) else { continue };
        if !matches!(line.shape, LineShape::River { .. }) || super::lines::far_river_by(cx, notes, work, line, reach) {
            continue;
        }
        let Ok(shape) = super::lines::river(cx, notes, work, id, line)? else { continue };
        for p in shape.outline.polygons() {
            loops.push(p.outer().clone().with_winding(Winding::CounterClockwise));
            loops.extend(p.holes().iter().map(|h| h.clone().with_winding(Winding::Clockwise)));
        }
    }
    let water = if loops.is_empty() {
        None
    } else {
        work.spend(super::plumbing::steps(loops.iter().map(|r| r.points().len()).sum()))?;
        let area = MultiPolygon::from_loops(&loops, &cx.limits, &budget().boolean).map_err(LinesError::from)?;
        work.spend(vertices(&area))?;
        let water = Water::new(area, &budget())?;
        (!water.is_empty()).then(|| Arc::new(water))
    };
    notes.crossings.water = Some(water.clone());
    Ok(water)
}

/// Whether the road `line` comes near enough `water` to cross it: its steps' bounds, grown by how
/// far its curve may stray from them, meet the water's.
fn near(line: &Line, water: &Water) -> bool {
    let steps = line.steps.iter().map(|&p| GridRect::new(p, p)).reduce(GridRect::union);
    steps.zip(water.area().bounds()).is_some_and(|(a, b)| grown(a, route_curve_reach(line)).intersects(&b))
}

/// The road `line`'s crossings of `water`, as `look` draws it (`None` for a line that is not a road): none, without
/// working out its curve, where it does not come near the water. Its curve's points, every edge of
/// the water read and every crossing built are charged to `work` before the work is done, a
/// search that fails included; out of work or cancelled, it stops with `work`'s error.
pub fn crossings_of(map: &Map, line: &Line, look: &Look, water: &Water, work: &mut Work<'_>) -> Result<Option<Result<RoadCrossings, LinesError>>, DeriveError> {
    let size = Some(usual_size(line)).filter(|s| *s > 0.0).unwrap_or(1.0);
    if width(line).is_none() {
        return Ok(None);
    }
    let Some(style) = style(line, bank_mu(look, map, work)?, map, size) else { return Ok(None) };
    crossed(map, line, &style, water, work)
}

/// [`crossings_of`] in `style`.
fn crossed(
    map: &Map,
    line: &Line,
    style: &CrossingStyle,
    water: &Water,
    work: &mut Work<'_>,
) -> Result<Option<Result<RoadCrossings, LinesError>>, DeriveError> {
    if !near(line, water) {
        return Ok(Some(Ok(RoadCrossings::default())));
    }
    let limits = map.meta().limits;
    work.spend(super::plumbing::steps(line.steps.len()))?;
    let spans = match route_spans(line, &limits, &budget()) {
        Ok(s) => s,
        Err(e) => return Ok(Some(Err(e))),
    };
    let centre: Vec<GridPoint> = spans.iter().enumerate().flat_map(|(i, s)| s.iter().skip(usize::from(i != 0)).copied()).collect();
    work.spend(super::plumbing::steps(centre.len()))?;
    let mut stopped = None;
    let got = fantasymapcraft_lines::bridge::crossings(&centre, water, style, &limits, &budget(), &mut |n| match work.spend(n) {
        Ok(()) => true,
        Err(e) => {
            stopped = Some(e);
            false
        }
    });
    match (got, stopped) {
        (Err(LinesError::Stopped), Some(e)) => Err(e),
        (got, _) => Ok(Some(got)),
    }
}

/// The shadow of a bridge's `deck` on `water` ([`fantasymapcraft_lines::bridge::shadow`]), charged
/// to `work` as it reads: the deck's points, then the water's near it, before the boolean. Out of
/// work or cancelled, it fails with the build's error; refused by `lines`, the refusal is returned
/// for the caller to draw the bridge without a shadow and say why.
pub fn bridge_shadow(
    deck: &MultiPolygon,
    water: &Water,
    style: &BridgeStyle,
    limits: &fantasymapcraft_base::Limits,
    work: &mut Work<'_>,
) -> Result<Result<MultiPolygon, LinesError>, DeriveError> {
    let mut stopped = None;
    let got = fantasymapcraft_lines::bridge::shadow(deck, water, style, limits, &budget(), &mut |n| match work.spend(n) {
        Ok(()) => true,
        Err(e) => {
            stopped = Some(e);
            false
        }
    });
    match (got, stopped) {
        (Err(LinesError::Stopped), Some(e)) => Err(e),
        (got, _) => Ok(got),
    }
}

/// The river of the World Water layer `shape`, a crossing's deck or gap, covers most of.
fn river_under(cx: &Cx<'_, '_>, notes: &Notes<'_>, work: &mut Work<'_>, shape: &MultiPolygon) -> Result<Option<ObjectId>, DeriveError> {
    let ids = cx.map.layer(CoreKind::WorldWater).into_iter().flat_map(|c| c.nodes.iter().flat_map(|n| n.objects().iter().copied()));
    let mut most: Option<(i128, ObjectId)> = None;
    for id in ids {
        work.spend(1)?;
        let Some(river) = notes.lines.river(id) else { continue };
        if !river.outline.bounds().zip(shape.bounds()).is_some_and(|(a, b)| a.intersects(&b)) {
            continue;
        }
        work.spend(vertices(&river.outline).saturating_add(vertices(shape)))?;
        let part = boolean(&river.outline, shape, BoolOp::Intersection, &cx.limits, &budget().boolean).unwrap_or_else(|_| MultiPolygon::empty());
        let hollow = |p: &fantasymapcraft_geom::Polygon| p.holes().iter().map(|h| h.twice_area().abs()).sum::<i128>();
        let area: i128 = part.polygons().iter().map(|p| p.outer().twice_area().abs() - hollow(p)).sum();
        if area > most.map_or(0, |m| m.0) {
            most = Some((area, id));
        }
    }
    Ok(most.map(|m| m.1))
}

/// `r` moved by `by` quanta across and down.
fn moved(r: GridRect, by: [i64; 2]) -> GridRect {
    GridRect::new(
        GridPoint::new(r.min().x.saturating_add(by[0]), r.min().y.saturating_add(by[1])),
        GridPoint::new(r.max().x.saturating_add(by[0]), r.max().y.saturating_add(by[1])),
    )
}

/// Draws the crossings of the road `line` (object `id`) in the layer `lay`, after its band.
pub(super) fn draw(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, lay: &mut Layer, work: &mut Work<'_>, id: ObjectId, line: &Line) -> Result<(), DeriveError> {
    if cx.map.kind() != MapKind::World {
        return Ok(());
    }
    // The bridges as the road has them, 1 where it has none but over one river.
    let (usual, over) = (usual_size(line), line.bridges.as_ref().filter(|b| !b.over.is_empty()));
    if usual == 0.0 && over.is_none() {
        return Ok(());
    }
    let base = if usual > 0.0 { usual } else { 1.0 };
    if width(line).is_none() {
        return Ok(());
    }
    let bank_past = bank(cx, notes, work)?;
    let Some(style) = style(line, bank_past, cx.map, base) else { return Ok(()) };
    let water = match rivers(cx, notes, work) {
        Ok(w) => w,
        Err(DeriveError::Lines(e)) => {
            notes.crossings.water = Some(None);
            notes.no_bridge(lay.kind, NoBridgeWhy::NoRivers(english(&e)));
            None
        }
        Err(e) => return Err(e),
    };
    let Some(water) = water else { return Ok(()) };
    if !near(line, &water) {
        return Ok(());
    }
    let crossings = match crossed(cx.map, line, &style, &water, work)? {
        Some(Ok(c)) => c,
        Some(Err(e)) => {
            notes.no_bridge(lay.kind, NoBridgeWhy::Uncrossed(english(&e)));
            return Ok(());
        }
        None => return Ok(()),
    };
    let (fill, ink) = (notes.colours.line(cx.map, id, lay.kind, Role::Fill), notes.colours.line(cx.map, id, lay.kind, Role::Ink));
    let group = |items: Vec<Item>, clip| Item::Group { layer: lay.kind, object: Some(id), consequence: false, opacity: Opacity::OPAQUE, clip, items };
    // Of another size over some river: the same crossings, larger or smaller.
    let mut sizes: std::collections::BTreeMap<u64, (CrossingStyle, RoadCrossings)> = std::collections::BTreeMap::new();
    for (i, b) in crossings.bridges.into_iter().enumerate() {
        let size = match over {
            Some(sized) => river_under(cx, notes, work, &b.deck)?.map_or(usual, |river| sized.over(river)),
            None => usual,
        };
        if size == 0.0 {
            continue;
        }
        if size != base && !sizes.contains_key(&size.to_bits()) {
            let Some(own) = self::style(line, bank_past, cx.map, size) else { continue };
            let made = match crossed(cx.map, line, &own, &water, work)? {
                Some(Ok(c)) => c,
                Some(Err(e)) => {
                    notes.no_bridge(lay.kind, NoBridgeWhy::Uncrossed(english(&e)));
                    RoadCrossings::default()
                }
                None => RoadCrossings::default(),
            };
            sizes.insert(size.to_bits(), (own, made));
        }
        let (style, b) = match sizes.get(&size.to_bits()).filter(|_| size != base) {
            Some((own, made)) => match made.bridges.get(i) {
                Some(b) => (own, b.clone()),
                None => continue,
            },
            None => (&style, b),
        };
        let fall = style.bridge.shadow.map(|m| (m.0 * Q).ceil() as i64 + 1);
        let deck = b.deck.bounds();
        let drawn = [deck, b.parapets.bounds(), deck.map(|d| moved(d, fall))].into_iter().flatten().reduce(GridRect::union);
        if !drawn.is_some_and(|d| d.intersects(&cx.region)) {
            continue;
        }
        work.spend(vertices(&b.deck).saturating_add(vertices(&b.parapets)).saturating_add(vertices(&b.planks)))?;
        let shadow = match bridge_shadow(&b.deck, &water, &style.bridge, &cx.limits, work)? {
            Ok(s) => s,
            Err(e) => {
                notes.no_bridge(lay.kind, NoBridgeWhy::Uncrossed(english(&e)));
                MultiPolygon::empty()
            }
        };
        work.spend(vertices(&shadow))?;
        let mut items = Vec::with_capacity(4);
        if !shadow.is_empty() {
            items.push(Item::Path { geom: Arc::new(shadow), style: PathStyle::Fill, paint: Paint::Solid(toned(ink, SHADOW_TONE)) });
        }
        items.push(Item::Path { geom: Arc::new(b.deck), style: PathStyle::Fill, paint: Paint::Solid(fill) });
        if !b.planks.is_empty() {
            items.push(Item::Path { geom: Arc::new(b.planks), style: PathStyle::Fill, paint: Paint::Solid(toned(ink, PLANK_TONE)) });
        }
        items.push(Item::Path { geom: Arc::new(b.parapets), style: PathStyle::Fill, paint: Paint::Solid(ink) });
        notes.count_items(super::plumbing::steps(items.len()).saturating_add(1), work)?;
        lay.items.push(group(items, None));
    }
    // As wide either side of the edge as the gap's water reaches past it, so the cuts across the river never show.
    let bank = 2.0 * (river_bank_mu(notes.colours.look) / 2.0).max(BANK_MU);
    let edge = Quanta(((STONE * 0.3 * width(line).unwrap_or(0.0)) * Q).round().max(1.0) as i64);
    for f in crossings.fords {
        let drawn = [f.gap.bounds(), f.stones.bounds()].into_iter().flatten().reduce(GridRect::union);
        if !drawn.is_some_and(|d| d.intersects(&cx.region)) {
            continue;
        }
        let size = match over {
            Some(sized) => river_under(cx, notes, work, &f.gap)?.map_or(usual, |river| sized.over(river)),
            None => usual,
        };
        if size == 0.0 {
            continue;
        }
        work.spend(vertices(&f.gap).saturating_add(vertices(&f.water)).saturating_add(vertices(&f.stones)))?;
        // The river over the road, cut to the gap: its banks show, the cut across it does not.
        let clip = notes.defs.add_clip(Arc::new(f.gap))?;
        let rivers = ford_waters(cx, notes, work, f.water)?;
        notes.count_items(super::plumbing::steps(2 * rivers.len()).saturating_add(1), work)?;
        let mut items = Vec::with_capacity(2 * rivers.len());
        for (water, (fill, ink, own)) in rivers {
            let water = Arc::new(water);
            items.push(Item::Path { geom: Arc::clone(&water), style: PathStyle::Fill, paint: Paint::Solid(fill) });
            let width = Quanta((own.unwrap_or(bank) * Q).round() as i64);
            if width.0 > 0 {
                items.push(Item::Path { geom: water, style: PathStyle::Stroke { width }, paint: Paint::Solid(ink) });
            }
        }
        lay.items.push(group(items, Some(clip)));
        let stones = Arc::new(f.stones);
        notes.count_items(3, work)?;
        lay.items.push(group(
            vec![
                Item::Path { geom: Arc::clone(&stones), style: PathStyle::Fill, paint: Paint::Solid(toned(ink, STONE_TONE)) },
                Item::Path { geom: stones, style: PathStyle::Stroke { width: edge }, paint: Paint::Solid(ink) },
            ],
            None,
        ));
    }
    Ok(())
}

/// How a river is painted at a ford: its water, its banks, and their width where it has one of its own.
type Painted = (Colour, Colour, Option<f64>);

/// A ford's `water` with how it is painted, bottom to top: whole in those of the highest river it is part of (it may
/// be wider than the river there), and over that, where the rivers are not all of the same colours, its part on each.
fn ford_waters(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, work: &mut Work<'_>, water: MultiPolygon) -> Result<Vec<(MultiPolygon, Painted)>, DeriveError> {
    let core = CoreKind::WorldWater;
    let looks = (notes.colours.fill(core), notes.colours.role(core, Role::Ink), None);
    let bank = |id: ObjectId| match cx.map.object(id).map(|o| o.payload()) {
        Some(Payload::Line(Line { shape: LineShape::River { preset, .. }, .. })) => preset.bank_mu,
        _ => None,
    };
    let ids: Vec<ObjectId> = cx.map.layer(core).into_iter().flat_map(|c| c.nodes.iter().flat_map(|n| n.objects().iter().copied())).collect();
    work.spend(super::plumbing::steps(ids.len()))?;
    if !ids.iter().any(|&id| cx.map.object(id).is_some_and(|o| !o.content().style.is_empty()) || bank(id).is_some()) {
        return Ok(vec![(water, looks)]);
    }
    let mut parts = Vec::new();
    for id in ids {
        let Some(shape) = notes.lines.river(id) else { continue };
        if !shape.outline.bounds().zip(water.bounds()).is_some_and(|(a, b)| a.intersects(&b)) {
            continue;
        }
        work.spend(vertices(&shape.outline).saturating_add(vertices(&water)))?;
        let part = boolean(&shape.outline, &water, BoolOp::Intersection, &cx.limits, &budget().boolean).unwrap_or_else(|_| MultiPolygon::empty());
        if !part.is_empty() {
            let ink = notes.colours.line(cx.map, id, core, Role::Ink);
            parts.push((part, (notes.colours.line(cx.map, id, core, Role::Fill), ink, bank(id))));
        }
    }
    let top = parts.last().map_or(looks, |p| p.1);
    if parts.iter().all(|p| p.1 == top) {
        parts.clear();
    }
    let mut out = vec![(water, top)];
    out.extend(parts);
    Ok(out)
}

fn english(e: &LinesError) -> String {
    fantasymapcraft_base::Explain::message(e).english()
}
