//! What `object.transform` makes of everything but symbols and names: land, lakes, rivers, roads, fills, realms, biomes, ground, quarters,
//! town walls and what stands in the Finish layer.
//!
//! Their points are carried about one point: `about`, or the middle of each. **What grows with a resize**: a land's coast (its rough edge
//! stays as rough as it was, [`Painted::carried`](fantasymapcraft_brush_model::Painted::carried)), a river's bends, a fill's spacing and
//! the sizes it takes, the title. **What stays**: how wide lines and walls are, unless `line_widths` asks for it, and how soft a biome's
//! edge is. A title, a scale bar and a key of places stand upright whatever is turned round them, and the last two keep their size, said.
//! A frame, painted marks and a Battle map's walls, which lie on its grid, are refused.
//!
//! **What follows by itself**: a fill's symbols are carried with it; the houses of a street or a quarter and the towers and gates of a wall
//! are laid out again along it, as when it is moved, and only those changed by hand are carried. Lines that meet are carried together or
//! not at all, as `object.move` moves them.

use std::collections::BTreeSet;

use fantasymapcraft_base::{Message, ObjectId};
use fantasymapcraft_doc::finish::{MAX_TITLE_SIZE, MIN_TITLE_SIZE};
use fantasymapcraft_doc::line::{
    MAX_AMPLITUDE_MU, MAX_DASH_MU, MAX_MOUTH_WIDTH_MU, MAX_ROUTE_WIDTH_MU, MAX_WAVELENGTH_MU, MIN_DASH_MU, MIN_MOUTH_WIDTH_MU, MIN_ROUTE_WIDTH_MU,
    MIN_WAVELENGTH_MU,
};
use fantasymapcraft_doc::object::{MAX_SCALE, MAX_SPACING_MU, MIN_SCALE};
use fantasymapcraft_doc::wall::MAX_WALL_WIDTH_MU;
use fantasymapcraft_doc::{Decoration, LineEnd, LineShape, Map, Object, ObjectContent, PaintedKind, Payload};
use fantasymapcraft_engine::{ToolError, Tx};
use fantasymapcraft_geom::{BooleanBudget, GridPoint, GridRect, MultiPolygon};

use super::{TurnScale, carried};
use crate::object_edit::{raw_of, travelling};

/// The change, as every such object takes it: a turn and a resize about a point, then a move.
pub(super) struct Carry<'a> {
    pub turn: Option<&'a TurnScale>,
    pub by: Option<GridPoint>,
    /// Whether how wide lines and walls are grows too.
    pub widths: bool,
}

/// What was not carried as the rest was, for the outcome's words.
#[derive(Default)]
pub(super) struct Kept {
    upright: bool,
    sized: bool,
}

impl Kept {
    pub(super) fn notices(&self) -> Vec<Message> {
        let mut out = Vec::new();
        if self.upright {
            out.push(Message::new("The title, the scale bar and the key of places stand upright: they were moved, not turned."));
        }
        if self.sized {
            out.push(Message::new("The scale bar and the key of places keep their size: they were moved, not resized."));
        }
        out
    }
}

/// Whether `payload` is a symbol or a name, which take a turn and a size of their own.
pub(super) fn stands_alone(payload: &Payload) -> bool {
    matches!(payload, Payload::Instance { .. } | Payload::Label(_))
}

/// `wanted` with what goes with it: a fill's symbols, junctions, and what was changed by hand of the houses, trees, towers and gates of a
/// street, a quarter or a wall that is among them; without those of them that were not, which follow by themselves, and how many of these
/// were named. `one_point`: whether all goes about one point, as lines that meet must, or none is turned or resized.
pub(super) fn gathered(map: &Map, wanted: &BTreeSet<ObjectId>, one_point: bool) -> Result<(BTreeSet<ObjectId>, usize), ToolError> {
    if wanted.iter().all(|id| map.object(*id).is_none_or(|o| stands_alone(o.payload()))) {
        return Ok((wanted.clone(), 0));
    }
    let mut all = travelling(map, wanted.clone())?;
    let joined = |o: &Object| match o.payload() {
        Payload::Line(line) => !line.junctions.is_empty() || line.ends.iter().filter_map(LineEnd::object).any(|e| all.contains(&e)),
        _ => false,
    };
    if !one_point && let Some(line) = all.iter().find(|id| map.object(**id).is_some_and(|o| joined(o))) {
        let text = "Object {id} meets another line: give `about`, one point they turn and grow round together.";
        return Err(ToolError::Failed(Message::new(text).with("id", raw_of(*line))));
    }
    let owner = |id: ObjectId| crate::houses::town::part(map, id).map(|p| p.0).or_else(|| crate::walls::plan::part_of(map, id).map(|p| p.0));
    let by_hand = |id: ObjectId| matches!(map.object(id).map(|o| o.payload()), Some(Payload::Instance { placement, .. }) if placement.any());
    let goes = |id: ObjectId| owner(id).is_some_and(|o| all.contains(&o));
    let follow: Vec<ObjectId> = all.iter().copied().filter(|&id| !by_hand(id) && goes(id)).collect();
    let changed: Vec<ObjectId> = map.objects().iter().map(|o| o.id()).filter(|&id| by_hand(id) && !all.contains(&id) && goes(id)).collect();
    all.extend(changed);
    for id in &follow {
        all.remove(id);
    }
    Ok((all, follow.len()))
}

impl Carry<'_> {
    fn factor(&self) -> f64 {
        self.turn.and_then(|t| t.factor).unwrap_or(1.0)
    }

    fn turns(&self) -> bool {
        self.turn.is_some_and(|t| t.steps != 0)
    }

    /// Where `p` of object `id` goes, on the map.
    fn place(&self, map: &Map, id: ObjectId, p: GridPoint, pivot: GridPoint) -> Result<GridPoint, ToolError> {
        self.to(p, pivot).filter(|q| q.check(&map.meta().limits).is_ok()).ok_or_else(|| outside(id))
    }

    fn to(&self, p: GridPoint, pivot: GridPoint) -> Option<GridPoint> {
        let q = match self.turn {
            Some(t) => carried(p, pivot, t.sin_cos, self.factor())?,
            None => p,
        };
        let by = self.by.unwrap_or_default();
        Some(GridPoint::new(q.x.checked_add(by.x)?, q.y.checked_add(by.y)?))
    }

    fn places(&self, map: &Map, id: ObjectId, points: &[GridPoint], pivot: GridPoint) -> Result<Vec<GridPoint>, ToolError> {
        points.iter().map(|&p| self.place(map, id, p, pivot)).collect()
    }

    fn area(&self, map: &Map, id: ObjectId, area: &MultiPolygon, pivot: GridPoint) -> Result<MultiPolygon, ToolError> {
        let loops = area.rings().map(|r| self.places(map, id, r.points(), pivot)).collect::<Result<Vec<_>, _>>()?;
        let made = MultiPolygon::from_loops(&loops, &map.meta().limits, &BooleanBudget::default()).map_err(|e| ToolError::from_explain(&e))?;
        if made.is_empty() { Err(too_small(id)) } else { Ok(made) }
    }

    /// `length`, in map units, made as many times as long, from `least` to `most`; none stays none.
    fn length(&self, length: f64, least: f64, most: f64) -> f64 {
        if length == 0.0 { 0.0 } else { (length * self.factor()).clamp(least, most) }
    }

    /// The content of symbol `id` where it goes with the fill, street, quarter or wall `owner` it stands in: about the point that is
    /// carried about, a place kept empty too. `None` for one that stands alone, or whose owner is not carried.
    pub(super) fn part(&self, map: &Map, id: ObjectId, all: &BTreeSet<ObjectId>) -> Result<Option<ObjectContent>, ToolError> {
        let Some(o) = map.object(id) else { return Ok(None) };
        let mut content = o.content().clone();
        let Payload::Instance { xform, area: Some((owner, _)), placement, .. } = &mut content.payload else { return Ok(None) };
        let Some(owner) = map.object(*owner).filter(|o| all.contains(&o.id())) else { return Ok(None) };
        crate::symbol::check_unlocked(map, id)?;
        let pivot = self.pivot(owner.payload()).unwrap_or_else(|| xform.point());
        let at = self.place(map, id, xform.point(), pivot)?;
        if let Some(t) = self.turn {
            *xform = t.apply(xform).map_err(|b| match b {
                super::Beyond::Grid => outside(id),
                super::Beyond::Scale => stays(id, "Object {id} would be scaled outside 1/64 to 64 times its size."),
            })?;
            placement.scaled = true;
        }
        (xform.x, xform.y) = (at.x, at.y);
        placement.moved = true;
        Ok(Some(content))
    }

    /// The point an object of `payload` is carried about: the one asked for, or its middle.
    fn pivot(&self, payload: &Payload) -> Option<GridPoint> {
        if let Some(pivot) = self.turn.and_then(|t| t.pivot) {
            return Some(pivot);
        }
        let area = |a: &MultiPolygon| a.bounds().map(middle);
        match payload {
            Payload::Painted { painted, .. } => painted.outline.bounds().map(middle),
            Payload::Line(line) => GridRect::bounding(line.steps.iter().copied()).map(middle),
            Payload::Wall(wall) => GridRect::bounding(wall.steps.iter().copied()).map(middle),
            Payload::FillArea(fill) => area(&fill.shape),
            Payload::Realm(realm) => area(&realm.intent),
            Payload::Biome(biome) => area(&biome.area),
            Payload::Surface(s) => area(&s.area),
            Payload::Quarter(q) => area(&q.area),
            Payload::Junction(j) => Some(j.at),
            Payload::Decoration(Decoration::Title(title)) => Some(title.at),
            Payload::Decoration(Decoration::PlaceKey(key)) => Some(key.at),
            Payload::Decoration(Decoration::ScaleBar(bar)) => Some(GridPoint::new(bar.at.x + bar_half(bar), bar.at.y)),
            _ => None,
        }
    }

    /// Carries painted land or a lake.
    pub(super) fn land(&self, tx: &mut Tx<'_>, map: &Map, id: ObjectId, cost: &mut fantasymapcraft_engine::EditCost) -> Result<(), ToolError> {
        let Some(payload @ Payload::Painted { painted, .. }) = map.object(id).map(|o| o.payload()) else { return Ok(()) };
        let (Some(bounds), Some(pivot)) = (painted.outline.bounds(), self.pivot(payload)) else { return Ok(()) };
        for corner in corners(bounds) {
            self.place(map, id, corner, pivot).map(drop)?;
        }
        let rough = |brush: &fantasymapcraft_brush_model::BrushRef| {
            tx.brush_recipe(brush).is_ok_and(|r| r.edge.iter().any(|t| matches!(t, fantasymapcraft_brush_model::recipe::EdgeTerm::Rough { .. })))
        };
        let made = painted.carried(&|p| self.to(p, pivot), &rough, &map.meta().limits).map_err(|e| ToolError::from_explain(&e))?;
        let patch = crate::world::region_patch(map, id, made)?;
        cost.add(&patch).check(tx.edit_limit())?;
        tx.apply(patch)
    }

    /// The content of object `id` after the change: any but painted land, a symbol or a name.
    pub(super) fn content(&self, map: &Map, id: ObjectId, o: &Object, kept: &mut Kept) -> Result<ObjectContent, ToolError> {
        let mut content = o.content().clone();
        let pivot = self.pivot(o.payload()).unwrap_or_default();
        let f = self.factor();
        match &mut content.payload {
            Payload::Line(line) => {
                line.steps = self.places(map, id, &line.steps, pivot)?;
                match &mut line.shape {
                    LineShape::River { preset, .. } => {
                        preset.amplitude_mu = self.length(preset.amplitude_mu, 0.0, MAX_AMPLITUDE_MU);
                        preset.wavelength_mu = self.length(preset.wavelength_mu, MIN_WAVELENGTH_MU, MAX_WAVELENGTH_MU);
                        if self.widths {
                            preset.mouth_width_mu = self.length(preset.mouth_width_mu, MIN_MOUTH_WIDTH_MU, MAX_MOUTH_WIDTH_MU);
                            preset.bank_mu = preset.bank_mu.map(|w| self.length(w, MIN_ROUTE_WIDTH_MU, MAX_ROUTE_WIDTH_MU));
                        }
                    }
                    LineShape::Route { style, .. } if self.widths => {
                        style.casing_mu = self.length(style.casing_mu, MIN_ROUTE_WIDTH_MU, MAX_ROUTE_WIDTH_MU);
                        style.fill_mu = self.length(style.fill_mu, MIN_ROUTE_WIDTH_MU, MAX_ROUTE_WIDTH_MU);
                        if let Some(d) = &mut style.dash {
                            d.width_mu = self.length(d.width_mu, MIN_ROUTE_WIDTH_MU, MAX_ROUTE_WIDTH_MU);
                            d.on_mu = self.length(d.on_mu, MIN_DASH_MU, MAX_DASH_MU);
                            d.off_mu = self.length(d.off_mu, MIN_DASH_MU, MAX_DASH_MU);
                        }
                    }
                    LineShape::Route { .. } => {}
                }
                *line = crate::line::checked(map, line.clone())?;
            }
            Payload::FillArea(fill) => {
                fill.shape = self.area(map, id, &fill.shape, pivot)?;
                fill.spacing_mu = (fill.spacing_mu * f).min(MAX_SPACING_MU);
                fill.size = fill.size.map(|s| (f64::from(s) * f).round().clamp(f64::from(MIN_SCALE), f64::from(MAX_SCALE)) as u32);
                fill.settled = None;
            }
            Payload::Junction(j) => j.at = self.place(map, id, j.at, pivot)?,
            Payload::Realm(realm) => realm.intent = self.area(map, id, &realm.intent, pivot)?,
            Payload::Biome(biome) => biome.area = self.area(map, id, &biome.area, pivot)?,
            Payload::Surface(s) => s.area = self.area(map, id, &s.area, pivot)?,
            Payload::Quarter(q) => q.area = self.area(map, id, &q.area, pivot)?,
            Payload::Wall(wall) => {
                wall.steps = self.places(map, id, &wall.steps, pivot)?;
                if self.widths {
                    wall.width_mu = (wall.width_mu * f).min(MAX_WALL_WIDTH_MU);
                }
                // Worked out again with its towers.
                wall.body = MultiPolygon::default();
            }
            Payload::Decoration(Decoration::Title(title)) => {
                title.at = self.place(map, id, title.at, pivot)?;
                if f != 1.0 {
                    title.size = Some((title.size() * f).clamp(MIN_TITLE_SIZE, MAX_TITLE_SIZE));
                }
                kept.upright |= self.turns();
            }
            Payload::Decoration(Decoration::ScaleBar(bar)) => {
                // By its middle, as it stays as long as it is.
                let half = bar_half(bar);
                let to = self.place(map, id, GridPoint::new(bar.at.x + half, bar.at.y), pivot)?;
                bar.at = GridPoint::new(to.x - half, to.y);
                for end in [bar.at, crate::finish::right_end(bar.at, bar.length_mu)] {
                    end.check(&map.meta().limits).map_err(|_| outside(id))?;
                }
                (kept.upright, kept.sized) = (kept.upright | self.turns(), kept.sized | (f != 1.0));
            }
            Payload::Decoration(Decoration::PlaceKey(key)) => {
                key.at = self.place(map, id, key.at, pivot)?;
                (kept.upright, kept.sized) = (kept.upright | self.turns(), kept.sized | (f != 1.0));
            }
            Payload::Decoration(Decoration::Frame(_)) => {
                return Err(stays(id, "Object {id} is the map's frame, which lies along its edges: it cannot be carried."));
            }
            Payload::WallPlan(_) => return Err(stays(id, "Object {id} is a Battle map's walls and rooms, which lie on its grid: they cannot be carried.")),
            Payload::Painted { kind: PaintedKind::MarkGroup, .. } => {
                return Err(stays(id, "Object {id} is a group of painted marks, which cannot be carried yet."));
            }
            _ => return Err(stays(id, "Object {id} is of a kind that cannot be carried yet.")),
        }
        Ok(content)
    }
}

/// Half as far as a scale bar reaches.
fn bar_half(bar: &fantasymapcraft_doc::ScaleBar) -> i64 {
    (crate::finish::right_end(bar.at, bar.length_mu).x - bar.at.x) / 2
}

fn middle(b: GridRect) -> GridPoint {
    let half = |a: i64, b: i64| a + (b - a) / 2;
    GridPoint::new(half(b.min().x, b.max().x), half(b.min().y, b.max().y))
}

fn corners(b: GridRect) -> [GridPoint; 4] {
    let (lo, hi) = (b.min(), b.max());
    [lo, GridPoint::new(hi.x, lo.y), hi, GridPoint::new(lo.x, hi.y)]
}

fn stays(id: ObjectId, why: &'static str) -> ToolError {
    ToolError::Failed(Message::new(why).with("id", raw_of(id)))
}

fn outside(id: ObjectId) -> ToolError {
    stays(id, "Object {id} would lie outside the map's limits.")
}

fn too_small(id: ObjectId) -> ToolError {
    stays(id, "Object {id} would be too small to keep.")
}
