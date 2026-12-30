//! `label.arrange`: names that cover something are moved to the nearest better place (D203).
//!
//! **What it moves.** Names at a point, all of them or those asked for. A name along a curve
//! stays on its curve, a locked name stays where it is (a lock is how to pin one), and a name that
//! is not drawn (a hidden layer, no font) is left: there is nothing to measure. All of these but the
//! last are still things the others keep clear of.
//!
//! **What is in the way** is what the map draws, read from its display list at full detail:
//! other names, symbols placed by hand, the compass, the scale bar and the frame most; a world
//! map's roads and trails (with their bridges and fords) by how much of them the name hides, up to
//! [`ROAD_MOST`]: a name across a road looks for a place off it, as one touching a symbol does, but
//! a symbol covered more costs more than any road, and a name left on a road is not said to cover
//! something; coasts, rivers, sea routes, streets and borders by how much of them the name hides,
//! less; the symbols of a fill least, as a forest's name may lie on the forest. Painted marks and names' halos are not read.
//!
//! **How.** A name's box is its drawn ink grown by a small gap. One that covers
//! little ([`CROWDED`]) stays: a name may lie across a road or a coast. Another is tried on
//! [`RINGS`] rings of 16 places, up to [`REACH`] text heights away; a place costs what it covers and
//! a little for its distance. A name beside a symbol placed by hand ([`BESIDE`]) is taken to be that
//! symbol's: its place also costs for being farther from it, and more when another such symbol is nearer, so
//! a town's name stays with its town. No name moves off the page or into the margin a paper's torn edge
//! lies in, whether or not the map is cut to it; one that is there already stays unless the edge or something else cuts it. The
//! names take turns, the largest first, each going to its cheapest place when that is clearly
//! better ([`WORTH_IT`]), until none moves. Every move lowers the sum of all costs, so that ends;
//! [`ROUNDS`] and [`TURN_STEPS`] bound it. No chance is involved: the same map gives the same names. Where every
//! name found room, running it again moves none.
//!
//! The approach (candidate places scored by overlap, improved one name at a time) is that of
//! Christensen, Marks and Shieber, "An Empirical Study of Algorithms for Point-Feature Label
//! Placement", ACM Transactions on Graphics 14(3), 1995.
//!
//! One transaction, so one undo step.

use std::collections::{BTreeMap, BTreeSet};

use fantasymapcraft_base::canon::canon_sin_cos;
use fantasymapcraft_base::{Message, ObjectId};
use fantasymapcraft_derive::build::is_road;
use fantasymapcraft_derive::{
    Budget, DeriveError, DisplayList, InOrder, Item, LeaveOut, Lod, Partition, PathStyle, SymbolRef, View, Work, Xform, build_display_list_leaving_out,
};
use fantasymapcraft_doc::{LabelAnchor, LineShape, Map, MapKind, Payload};
use fantasymapcraft_engine::tool::{Area, Effects, ModeSet, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use fantasymapcraft_engine::{Authority, EditCost, Keys, ReadWriteSet, ToolError, Tx};
use fantasymapcraft_format::Patch;
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::interact::select::{Inputs, quad};
use crate::object::ids;
use crate::object_edit::{places, unlocked};

/// The most names one run arranges.
pub const MAX_NAMES: usize = 2048;
/// The steps of finding what lies near each name; past them the names are refused.
const NEAR_STEPS: u64 = 1 << 26;
/// The comparisons the turns make in all. Past them the names stay where the turns so far put them:
/// each turn only ever betters a name, and the editor waits for this.
const TURN_STEPS: u64 = 1 << 26;
/// How far a name moves at most, in heights of its box.
const REACH: f64 = 6.0;
/// Rings of places tried around a name, and the places on each.
const RINGS: i32 = 12;
const PLACES: i32 = 16;
/// The gap kept around a name, as a share of its height.
const GAP: f64 = 0.1;
/// How much cheaper a place must be for a name to move there.
const WORTH_IT: f64 = 0.2;
/// The most turns each name takes.
const ROUNDS: usize = 8;
/// What a name covers may cost this much before it looks for another place, and after that before
/// it is said to cover something still: what the least touch of a symbol placed by hand costs.
const CROWDED: f64 = 1.0;
/// What a world road costs, per text height of its drawn edges a name covers: across a road's
/// casing and fill, four times its height, a little over [`CROWDED`].
const ROAD: f64 = 0.3;
/// The most a name's roads cost.
const ROAD_MOST: f64 = 2.0;
/// How near a name is to a symbol placed by hand to be its name, in heights of its box.
const BESIDE: f64 = 1.5;
/// The share of the page's shorter side the paper's torn edge lies within (`paper`'s `MARGIN_SHARE`).
const TORN: f64 = 0.08;
/// Cells along each side of the page for finding what lies near a name.
const CELLS: usize = 64;

pub const SPECS: &[ToolSpec] = &[ToolSpec {
    id: "label.arrange",
    title: "Tidy names",
    summary: "Moves names at a point that cover other names, symbols, coasts, rivers, roads or borders to the nearest place where they cover less, as one undo step. All names, or those in `ids`. Names with nothing under them, names along a curve and locked names stay. Reports the names moved and those that still cover something.",
    beginner: "Find room for names that cover something.",
    area: Area::Label,
    modes: ModeSet::WITH_PAPER,
    effects: Effects::EDITS,
    params: Params::of::<Arrange>(),
    limits: ParamLimits::SMALL,
    status: Status::Ready,
    deps,
    run: arrange,
}];

#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
/// Find room for names that cover something.
pub struct Arrange {
    /// The labels to find room for; every unlocked one when omitted.
    #[serde(default)]
    pub ids: Option<Vec<u64>>,
}
impl ParamType for Arrange {
    fn check(&self) -> Result<(), ToolError> {
        self.ids.as_deref().map_or(Ok(()), |raw| ids(raw, false))
    }
}

/// What is drawn anywhere may be in a name's way.
fn deps(_: &Value, _: Option<&Map>) -> ReadWriteSet {
    ReadWriteSet::edits(Keys::whole_map(), 0)
}

/// A box in quanta.
#[derive(Clone, Copy, Debug)]
struct Box2 {
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
}

impl Box2 {
    fn of(r: GridRect) -> Box2 {
        Box2 { x0: r.min().x as f64, y0: r.min().y as f64, x1: r.max().x as f64, y1: r.max().y as f64 }
    }
    fn height(&self) -> f64 {
        self.y1 - self.y0
    }
    fn area(&self) -> f64 {
        (self.x1 - self.x0) * (self.y1 - self.y0)
    }
    fn grown(&self, by: f64) -> Box2 {
        Box2 { x0: self.x0 - by, y0: self.y0 - by, x1: self.x1 + by, y1: self.y1 + by }
    }
    fn moved(&self, by: GridPoint) -> Box2 {
        let (x, y) = (by.x as f64, by.y as f64);
        Box2 { x0: self.x0 + x, y0: self.y0 + y, x1: self.x1 + x, y1: self.y1 + y }
    }
    fn within(&self, o: &Box2) -> bool {
        self.x0 >= o.x0 && self.y0 >= o.y0 && self.x1 <= o.x1 && self.y1 <= o.y1
    }
    /// The area shared with `o`.
    fn shared(&self, o: &Box2) -> f64 {
        (self.x1.min(o.x1) - self.x0.max(o.x0)).max(0.0) * (self.y1.min(o.y1) - self.y0.max(o.y0)).max(0.0)
    }
    /// The squared distance to `o`, 0 where they meet.
    fn apart(&self, o: &Box2) -> f64 {
        let (x, y) = ((o.x0 - self.x1).max(self.x0 - o.x1).max(0.0), (o.y0 - self.y1).max(self.y0 - o.y1).max(0.0));
        x * x + y * y
    }
    /// The length of the segment `a`–`b` inside.
    fn length_of(&self, a: [f64; 2], b: [f64; 2]) -> f64 {
        let d = [b[0] - a[0], b[1] - a[1]];
        let (mut from, mut to) = (0.0f64, 1.0f64);
        for (at, by, lo, hi) in [(a[0], d[0], self.x0, self.x1), (a[1], d[1], self.y0, self.y1)] {
            if by == 0.0 {
                if at < lo || at > hi {
                    return 0.0;
                }
                continue;
            }
            let (s, t) = ((lo - at) / by, (hi - at) / by);
            (from, to) = (from.max(s.min(t)), to.min(s.max(t)));
        }
        (to - from).max(0.0) * (d[0] * d[0] + d[1] * d[1]).sqrt()
    }
}

/// Something a name should not cover.
#[derive(Clone, Copy, Debug)]
enum Thing {
    /// A name that does not move, or one glyph of a name along a curve.
    Name(Box2),
    /// A symbol placed by hand, or the compass.
    Symbol(Box2),
    /// A symbol of a fill.
    Filling(Box2),
    /// A piece of a line, at this cost per text height covered.
    Line([f64; 2], [f64; 2], f64),
    /// A piece of a world road's drawing.
    Road([f64; 2], [f64; 2]),
}

impl Thing {
    fn bounds(&self) -> Box2 {
        match *self {
            Thing::Name(b) | Thing::Symbol(b) | Thing::Filling(b) => b,
            Thing::Line(a, b, _) | Thing::Road(a, b) => Box2 { x0: a[0].min(b[0]), y0: a[1].min(b[1]), x1: a[0].max(b[0]), y1: a[1].max(b[1]) },
        }
    }
}

/// A name that may move: its box as drawn, with its gap, and where it is now from there.
struct Name {
    id: ObjectId,
    drawn: Box2,
    by: GridPoint,
}

/// The boxes of what every symbol draws, part by part and without the shadow it casts, and of every piece of text drawn on the
/// map of `tx`.
pub(crate) fn boxes(tx: &Tx<'_>) -> Result<Vec<GridRect>, ToolError> {
    let refuse = |e: DeriveError| match e {
        DeriveError::Cancelled => ToolError::Cancelled,
        e => ToolError::from_explain(&e),
    };
    let map = tx.map()?;
    let inputs = Inputs::of_tx(tx)?;
    let view = View { id: inputs.view, map, packs: inputs.packs, fonts: inputs.fonts, workers: &InOrder };
    let mut work = Work::new(Budget::default(), tx.cancel(), tx.progress());
    let list = build_display_list_leaving_out(view, inputs.look(), LeaveOut::PICKING, Lod::FULL, map.meta().extent, &Partition::none(), &mut work)
        .map_err(refuse)?
        .list;
    let found = drawn(map, &list, &mut work).map_err(refuse)?;
    let placed = found.placed.into_iter().filter_map(|(symbol, xform)| Some(crate::dress_names::inked_parts(list.defs().symbol(symbol)?, xform)));
    Ok(placed.flatten().chain(found.names.into_values().flatten()).collect())
}

/// What a map draws, sorted for this: each name's ink (a scale bar's figures too), and the rest as
/// things in the way.
struct Drawn {
    names: BTreeMap<ObjectId, Vec<GridRect>>,
    symbols: Vec<(bool, GridRect)>,
    /// The drawing of each of `symbols`, and how it is laid.
    placed: Vec<(SymbolRef, Xform)>,
    lines: Vec<(std::sync::Arc<MultiPolygon>, f64)>,
    roads: Vec<std::sync::Arc<MultiPolygon>>,
}

fn drawn(map: &Map, list: &DisplayList, work: &mut Work<'_>) -> Result<Drawn, DeriveError> {
    let mut out = Drawn { names: BTreeMap::new(), symbols: Vec::new(), placed: Vec::new(), lines: Vec::new(), roads: Vec::new() };
    let mut last = None;
    let mut stack: Vec<(std::slice::Iter<'_, Item>, Option<ObjectId>)> = vec![(list.items().iter(), None)];
    while let Some((items, object)) = stack.last_mut() {
        let object = *object;
        let Some(item) = items.next() else {
            stack.pop();
            continue;
        };
        work.spend(1)?;
        if item.clips_as_one() {
            continue;
        }
        if let Item::Group { object: inner, consequence, clip, items, .. } = item {
            // What clips a whole layer is the paper's edge, when the map is cut to it, or the frame's, when it ends the map.
            if object.is_none()
                && inner.is_none()
                && let Some(edge) = clip.and_then(|c| list.defs().clip(c))
                && !out.lines.iter().any(|(known, _)| std::sync::Arc::ptr_eq(known, edge))
            {
                out.lines.push((edge.clone(), 2.0));
            }
            if !consequence {
                stack.push((items.iter(), inner.or(object)));
            }
            continue;
        }
        let Some(owner) = object.and_then(|o| map.object(o)) else { continue };
        match (item, owner.payload()) {
            (Item::Glyphs { run }, Payload::Label(l)) => {
                let boxes = out.names.entry(owner.id()).or_default();
                match l.anchor {
                    LabelAnchor::Point(_) => boxes.extend(run.ink().bounds()),
                    LabelAnchor::Curve(_) => boxes.extend(run.ink().rings().filter_map(|r| GridRect::bounding(r.points().iter().copied()))),
                }
            }
            (Item::Glyphs { run }, _) => out.names.entry(owner.id()).or_default().extend(run.ink().bounds()),
            (Item::Instance { symbol, xform, .. }, _) => {
                if let Some(def) = list.defs().symbol(*symbol) {
                    let found = (crate::object::fill_owner(map, owner).is_some(), quad(*xform, def.size()).1);
                    // Of one drawn in pieces, all at one place, the first is the whole.
                    if last != Some((owner.id(), found.1)) {
                        out.symbols.push(found);
                        out.placed.push((*symbol, *xform));
                    }
                    last = Some((owner.id(), found.1));
                }
            }
            (Item::Path { geom, .. }, Payload::Painted { .. }) => out.lines.push((geom.clone(), 0.2)),
            // A road is the two sides of its casing and of its fill (and its bridges and fords), a
            // river its two banks.
            (Item::Path { geom, .. }, Payload::Line(l)) if matches!(l.shape, LineShape::Route { class, .. } if map.kind() == MapKind::World && is_road(class)) => {
                out.roads.push(geom.clone())
            }
            (Item::Path { geom, .. }, Payload::Line(_)) => out.lines.push((geom.clone(), 0.05)),
            (Item::Path { geom, style: PathStyle::Stroke { .. }, .. }, Payload::Realm(_)) => out.lines.push((geom.clone(), 0.1)),
            (Item::Path { geom, .. }, Payload::Decoration(_)) => out.lines.push((geom.clone(), 2.0)),
            _ => {}
        }
    }
    Ok(out)
}

/// The things near some name, by the cells of the page they lie in.
struct Near {
    page: Box2,
    cells: Vec<Vec<u32>>,
    things: Vec<Thing>,
}

impl Near {
    /// The cells `b` meets, as column and row ranges.
    fn span(page: &Box2, b: &Box2) -> (std::ops::RangeInclusive<usize>, std::ops::RangeInclusive<usize>) {
        let at = |v: f64, lo: f64, hi: f64| (((v - lo) / (hi - lo).max(1.0) * CELLS as f64).floor().clamp(0.0, CELLS as f64 - 1.0)) as usize;
        (at(b.x0, page.x0, page.x1)..=at(b.x1, page.x0, page.x1), at(b.y0, page.y0, page.y1)..=at(b.y1, page.y0, page.y1))
    }

    /// Keeps of `things` those that come near one of `zones`.
    fn new(page: Box2, zones: &[Box2], things: impl Iterator<Item = Thing>, work: &mut Work<'_>) -> Result<Near, DeriveError> {
        let mut wanted = vec![false; CELLS * CELLS];
        let cells_of = |b: &Box2| {
            let (xs, ys) = Near::span(&page, b);
            ys.flat_map(move |y| xs.clone().map(move |x| y * CELLS + x))
        };
        for c in zones.iter().flat_map(cells_of) {
            if let Some(w) = wanted.get_mut(c) {
                *w = true;
            }
        }
        let mut near = Near { page, cells: vec![Vec::new(); CELLS * CELLS], things: Vec::new() };
        for thing in things {
            let mut kept = false;
            let at = u32::try_from(near.things.len()).map_err(|_| DeriveError::TooMany { field: "things names keep clear of", max: u64::from(u32::MAX) })?;
            for c in cells_of(&thing.bounds()) {
                work.spend(1)?;
                if wanted.get(c).is_some_and(|w| *w)
                    && let Some(cell) = near.cells.get_mut(c)
                {
                    cell.push(at);
                    kept = true;
                }
            }
            if kept {
                near.things.push(thing);
            }
        }
        Ok(near)
    }

    /// Which things meet `zone`, each once, in order.
    fn around(&self, zone: &Box2, work: &mut Work<'_>) -> Result<Vec<u32>, DeriveError> {
        let (xs, ys) = Near::span(&self.page, zone);
        let mut found = BTreeSet::new();
        for c in ys.flat_map(|y| xs.clone().map(move |x| y * CELLS + x)) {
            let cell = self.cells.get(c).map_or(&[][..], Vec::as_slice);
            work.spend(u64::try_from(cell.len()).unwrap_or(u64::MAX))?;
            found.extend(cell.iter().copied());
        }
        Ok(found.into_iter().filter(|&i| self.thing(i).is_some_and(|t| t.bounds().apart(zone) == 0.0)).collect())
    }

    fn thing(&self, i: u32) -> Option<&Thing> {
        self.things.get(usize::try_from(i).ok()?)
    }

    /// What a name at `at` covers of `things`, and of that what its roads cost.
    fn covered(&self, at: &Box2, things: &[u32]) -> (f64, f64) {
        let (mut cost, mut filling, mut lines, mut roads) = (0.0, 0.0, 0.0, 0.0);
        for thing in things.iter().filter_map(|&i| self.thing(i)) {
            match thing {
                Thing::Name(b) => cost += names_meet(at, b),
                Thing::Symbol(b) => {
                    let shared = at.shared(b);
                    if shared > 0.0 {
                        cost += CROWDED + 3.0 * shared / at.area().min(b.area()).max(1.0);
                    }
                }
                Thing::Filling(b) => filling += at.shared(b),
                Thing::Line(a, b, each) => lines += each * at.length_of(*a, *b),
                Thing::Road(a, b) => roads += at.length_of(*a, *b),
            }
        }
        let roads = (ROAD * roads / at.height().max(1.0)).min(ROAD_MOST);
        (cost + (filling / at.area().max(1.0)).min(1.0) * 0.4 + (lines / at.height().max(1.0)).min(4.0) + roads, roads)
    }

    /// The symbol placed by hand nearest to `at`, and how far it is.
    fn nearest(&self, at: &Box2, things: &[u32]) -> Option<(u32, f64)> {
        let symbols = things.iter().filter_map(|&i| if let Thing::Symbol(b) = self.thing(i)? { Some((i, at.apart(b).sqrt())) } else { None });
        symbols.min_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)))
    }
}

/// What two names one over the other cost, however little.
fn names_meet(a: &Box2, b: &Box2) -> f64 {
    let shared = a.shared(b);
    if shared > 0.0 { 3.0 + 6.0 * shared / a.area().min(b.area()).max(1.0) } else { 0.0 }
}

/// Moves `names` to where they cover less of `near` and of each other, within `inner`, the part of
/// the page a name may move to. Gives whether each still covers something.
fn settle(names: &mut [Name], near: &Near, inner: &Box2, work: &mut Work<'_>) -> Result<Vec<bool>, DeriveError> {
    let mut turns: Vec<([f64; 2], f64)> = vec![([0.0, 0.0], 0.0)];
    for ring in 1..=RINGS {
        for place in 0..PLACES {
            let (sin, cos) = canon_sin_cos(f64::from(place) / f64::from(PLACES));
            let far = REACH * f64::from(ring) / f64::from(RINGS);
            turns.push(([cos * far, sin * far], f64::from(ring) / f64::from(RINGS)));
        }
    }
    let zone = |n: &Name| n.drawn.grown(REACH * n.drawn.height() + 1.0);
    // Each name's things, its own symbol, and the other names it may come to meet.
    let mut about = Vec::with_capacity(names.len());
    for (i, n) in names.iter().enumerate() {
        work.spend(u64::try_from(names.len()).unwrap_or(u64::MAX))?;
        let z = zone(n);
        let others: Vec<usize> = names.iter().enumerate().filter(|(j, m)| *j != i && zone(m).apart(&z) == 0.0).map(|(j, _)| j).collect();
        let things = near.around(&z, work)?;
        let near_by = BESIDE * n.drawn.height();
        let own = near.nearest(&n.drawn, &things).filter(|(_, apart)| *apart <= near_by);
        about.push((things, own, others));
    }
    let mut order: Vec<usize> = (0..names.len()).collect();
    order.sort_by(|&a, &b| {
        let area = |i: usize| names.get(i).map_or(0.0, |n| n.drawn.area());
        area(b).total_cmp(&area(a)).then(a.cmp(&b))
    });
    // What name `i` covers at `by`, what being away from its symbol costs there, and what of the
    // first its roads cost; `None` where it may not be.
    let cost = |names: &[Name], i: usize, by: GridPoint| -> Option<(f64, f64, f64)> {
        let (n, (things, own, others)) = (names.get(i)?, about.get(i)?);
        let at = n.drawn.moved(by);
        let stays = by == GridPoint::new(0, 0) && at.within(&near.page);
        if !stays && !at.within(inner) {
            return None;
        }
        let met: f64 = others.iter().filter_map(|&j| names.get(j)).map(|m| names_meet(&at, &m.drawn.moved(m.by))).sum();
        let strayed = match (own, near.nearest(&at, things)) {
            (Some((own, was)), Some((now, _))) => {
                let apart = near.thing(*own).map_or(0.0, |t| at.apart(&t.bounds()).sqrt());
                (apart - was).max(0.0) / at.height().max(1.0) * 0.5 + if *own == now { 0.0 } else { 1.5 }
            }
            _ => 0.0,
        };
        let (covered, roads) = near.covered(&at, things);
        Some((covered + met, strayed, roads))
    };
    let mut left = TURN_STEPS;
    'rounds: for _ in 0..ROUNDS {
        let mut moved = false;
        for &i in &order {
            let Some((n, (things, _, others))) = names.get(i).zip(about.get(i)) else { continue };
            let each = u64::try_from(things.len() + others.len() + 1).unwrap_or(u64::MAX);
            work.check()?;
            let (now, height) = (n.by, n.drawn.height());
            let Some(rest) = left.checked_sub(each) else { break 'rounds };
            left = rest;
            let covered = cost(names, i, now);
            if covered.is_some_and(|(covered, _, _)| covered < CROWDED) {
                continue;
            }
            let place = |turn: &[f64; 2]| GridPoint::new((turn[0] * height).round() as i64, (turn[1] * height).round() as i64);
            // Off the page only where it is already: the worst place there is. A tiny name's rings
            // fall together, so the first place there counts.
            let far = turns.iter().find(|(turn, _)| place(turn) == now).map_or(1.0, |(_, far)| *far);
            let here = covered.map_or(f64::INFINITY, |(covered, strayed, _)| covered + strayed + 0.8 * far);
            let mut best: Option<(f64, GridPoint)> = None;
            for (turn, far) in &turns {
                // The places are tried from near to far, so none after this one is better.
                if best.is_some_and(|(b, _)| 0.8 * far >= b) {
                    break;
                }
                let Some(rest) = left.checked_sub(each) else { break 'rounds };
                left = rest;
                let by = place(turn);
                if let Some(total) = cost(names, i, by).map(|(covered, strayed, _)| covered + strayed + 0.8 * far)
                    && best.is_none_or(|(b, _)| total < b)
                {
                    best = Some((total, by));
                }
            }
            if let Some((total, by)) = best
                && total + WORTH_IT < here
                && let Some(n) = names.get_mut(i)
            {
                n.by = by;
                moved = true;
            }
        }
        if !moved {
            break;
        }
    }
    // A name left on a road is not said to cover something: a road is no symbol.
    let crowded =
        (0..names.len()).map(|i| names.get(i).and_then(|n| cost(names, i, n.by)).is_none_or(|(covered, _, roads)| covered - roads >= CROWDED)).collect();
    Ok(crowded)
}

pub(crate) fn arrange(tx: &mut Tx<'_>, _: &Authority, p: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<Arrange>(p)?;
    let refuse = |e: DeriveError| ToolError::from_explain(&e);
    let map = tx.map()?;
    // The names asked for that may move, in the map's order of ids, and those left for being curved.
    let (mut asked, mut curved) = (BTreeSet::new(), 0u64);
    let mut take = |object: ObjectId, label: &fantasymapcraft_doc::Label| match label.anchor {
        LabelAnchor::Point(_) => {
            asked.insert(object);
        }
        LabelAnchor::Curve(_) => curved += 1,
    };
    match &p.ids {
        Some(raw) => {
            for (&object, &(_, core, node)) in &places(map, raw)? {
                let o = unlocked(map, core, node, object, "Object {id} is locked. Unlock it to move it.")?;
                let Payload::Label(label) = o.payload() else {
                    return Err(ToolError::Failed(
                        Message::new("Object {id} is not a label.").with("id", fantasymapcraft_base::Arg::Literal(object.raw().to_string())),
                    ));
                };
                take(object, label);
            }
        }
        None => {
            for core in map.layers() {
                for node in core.nodes.iter().filter(|n| !core.is_locked(n.id)) {
                    for o in node.objects().iter().filter_map(|&o| map.object(o)).filter(|o| !o.locked()) {
                        if let Payload::Label(label) = o.payload() {
                            take(o.id(), label);
                        }
                    }
                }
            }
        }
    }
    if asked.len() > MAX_NAMES {
        return Err(ToolError::Failed(Message::new("There are too many names to arrange at once. Choose some of them.")));
    }
    if asked.is_empty() {
        let why = if curved > 0 { "Names along a curve stay where they are." } else { "There is no unlocked name to arrange." };
        let mut outcome = Outcome::value(json!({ "moved": [], "crowded": [], "curved": curved, "undrawn": 0, "changed": false }));
        outcome.notices.push(Message::new(why));
        return Ok(outcome);
    }
    let mut work = Work::new(Budget::default(), tx.cancel(), tx.progress());
    let extent = map.meta().extent;
    let inputs = Inputs::of_tx(tx)?;
    let view = View { id: inputs.view, map, packs: inputs.packs, fonts: inputs.fonts, workers: &InOrder };
    let list = build_display_list_leaving_out(view, inputs.look(), LeaveOut::PICKING, Lod::FULL, extent, &Partition::none(), &mut work).map_err(refuse)?.list;
    let mut work = Work::new(Budget::new(NEAR_STEPS).unwrap_or_default(), tx.cancel(), tx.progress());
    let Drawn { names: boxes, symbols, lines, roads, .. } = drawn(map, &list, &mut work).map_err(refuse)?;

    let mut names = Vec::new();
    let mut fixed = Vec::new();
    for (&object, boxes) in &boxes {
        match boxes.first() {
            Some(b) if asked.contains(&object) => {
                let b = Box2::of(*b);
                names.push(Name { id: object, drawn: b.grown(GAP * b.height()), by: GridPoint::new(0, 0) });
            }
            _ => fixed.extend(boxes.iter().map(|&b| Thing::Name(Box2::of(b)))),
        }
    }
    let page = Box2::of(extent);
    let torn = if map.paper().is_some() { TORN * page.height().min(page.x1 - page.x0) } else { 0.0 };
    let zones: Vec<Box2> = names.iter().map(|n| n.drawn.grown(REACH * n.drawn.height() + 1.0)).collect();
    let point = |p: GridPoint| [p.x as f64, p.y as f64];
    let things = fixed
        .into_iter()
        .chain(symbols.iter().map(|&(filling, b)| if filling { Thing::Filling(Box2::of(b)) } else { Thing::Symbol(Box2::of(b)) }))
        .chain(lines.iter().flat_map(|(geom, each)| geom.rings().flat_map(|r| r.edges()).map(move |(a, b)| Thing::Line(point(a), point(b), *each))))
        .chain(roads.iter().flat_map(|geom| geom.rings().flat_map(|r| r.edges()).map(move |(a, b)| Thing::Road(point(a), point(b)))));
    let near = Near::new(page, &zones, things, &mut work).map_err(refuse)?;
    let crowded = settle(&mut names, &near, &page.grown(-torn), &mut work).map_err(refuse)?;

    let mut patches = Vec::new();
    let mut cost = EditCost::new();
    for n in names.iter().filter(|n| n.by != GridPoint::new(0, 0)) {
        let mut content = map.object(n.id).ok_or_else(|| ToolError::Failed(Message::new("A name is gone.")))?.content().clone();
        if let Payload::Label(label) = &mut content.payload
            && let LabelAnchor::Point(at) = &mut label.anchor
        {
            *at = GridPoint::new(at.x.saturating_add(n.by.x), at.y.saturating_add(n.by.y));
            at.check(&map.meta().limits).map_err(|e| ToolError::from_explain(&e))?;
        }
        let patch = Patch::ObjectReplace { id: n.id, content };
        cost.add(&patch).check(tx.edit_limit())?;
        patches.push((n.id, patch));
    }
    let moved: Vec<u64> = patches.iter().map(|(id, _)| id.raw()).collect();
    let still: Vec<u64> = names.iter().zip(&crowded).filter(|(_, c)| **c).map(|(n, _)| n.id.raw()).collect();
    let undrawn = asked.len().saturating_sub(names.len()) as u64;
    for (_, patch) in patches {
        tx.apply(patch)?;
    }
    let mut outcome = Outcome::value(json!({ "moved": moved, "crowded": still, "curved": curved, "undrawn": undrawn, "changed": !moved.is_empty() }));
    if !still.is_empty() {
        outcome.notices.push(Message::plural(
            "{n} name still covers something: there is no better place near it.",
            "{n} names still cover something: there is no better place near them.",
            still.len() as u64,
        ));
    }
    if undrawn > 0 {
        outcome.notices.push(Message::plural(
            "{n} name is not drawn, so it was left where it is.",
            "{n} names are not drawn, so they were left where they are.",
            undrawn,
        ));
    }
    Ok(outcome)
}
