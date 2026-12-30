//! Battle props (R7 B5): snapping a placed symbol to the grid, and `symbol.table_set`, a table placed with its
//! chairs (D125).
//!
//! **Cells.** A Battle map's cell is its stored grid's, else the default, 5 ft as 64 map units
//! (`doc::map::DEFAULT_CELL_LOG2`, [`Map::cell_side`]); the grid's lines lie on multiples of the cell from the
//! map's origin. A new Battle map's symbol scale is the default cell in map units, so a Battle pack's sizes, in
//! 1/1024ths of a cell, are cells on it ([`fantasymapcraft_doc::MapSettings::scale_of`]).
//!
//! **Snapping** ([`Snap`], [`snapped`]): `cell` moves a point to the middle of the cell it is in, `corner` to the
//! nearest cell corner, `half` to the
//! nearest point of the half-cell lattice (a cell's corners, the middles of its sides and its middle), `quarter`
//! and `eighth` to the nearest point of those finer lattices (D263 1a: eighths are the finest offered), `off`
//! leaves it. `symbol.place` and `symbol.table_set` snap to half cells on a Battle map unless told otherwise;
//! another kind of map takes only `off`.
//!
//! **The table set** (D125: "usually it would be four - two on each side, which could then be slightly
//! misplaced"). A long table with its chairs in pairs on its long sides: four chairs three times in four, else
//! six, or as many as asked. Four sit at a table of [`TABLE_FOUR`], six at one of [`TABLE_SIX`]; the chairs are
//! [`CHAIR`]s, drawn with their backs up the page, so a chair below the table is turned half round to face it.
//! Each pair shares a place along the table, the places spread evenly over its length; each chair stands back
//! from the table's edge by a twentieth of a cell and is a little out of true by its seed: along the edge (at
//! most a twelfth of its width), back from it (at most a tenth of its depth) and turned (at most 5°). Its
//! footprint, turned, stays within its place along the table, so no two chairs meet: one with no room to turn
//! stands square. The table's and the chairs' sizes are read from their drawings as placed, so the
//! chairs follow the variant the seed picks.
//!
//! The pieces are ordinary placed symbols in Props, placed in one transaction (one undo step), as R6's
//! landmarks are: no group and no dependents, so a chair is moved, turned or deleted on its own and moving the
//! table leaves its chairs. A slot no loaded pack has is refused before anything is placed, naming it.

use std::sync::Arc;

use fantasymapcraft_base::canon::{canon_sin_cos, to_grid};
use fantasymapcraft_base::{Message, Seed, units::Mu};
use fantasymapcraft_derive::{Budget, CancelToken, NoProgress, Resolved, Resolver, Work};
use fantasymapcraft_doc::object::ROTATION_STEPS;
use fantasymapcraft_doc::{CoreKind, LayerId, Map, MapKind, NodeKind, ObjectContent, Payload, PlacementOverrides, SymbolChoice, Xform};
use fantasymapcraft_engine::tool::{Area, Effects, ModeSet, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use fantasymapcraft_engine::{Authority, Key, Keys, ReadWriteSet, ToolError, Tx};
use fantasymapcraft_format::Patch;
use fantasymapcraft_geom::GridPoint;
use fantasymapcraft_pack::{Mode, Pack, SlotId};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::object::id;
use crate::symbol::{check_slot, seed_for, slot_ref};
use crate::transform::{check_degrees, degrees_to_steps, within};

pub const SPECS: &[ToolSpec] = &[ToolSpec {
    id: "symbol.table_set",
    title: "Table with chairs",
    summary: "Places a long table with its chairs on a Battle map, in Props: chairs in pairs on its long sides, facing it, each a little out of true by the seed; four chairs three times in four, else six, or as many as `chairs` asks (4 or 6). The table's middle snaps to half cells unless `snap` says otherwise; `rotation` turns the whole set. The pieces are ordinary placed symbols, placed together as one undo step; each can then be moved or deleted on its own.",
    beginner: "Put a table with its chairs on a battle map.",
    area: Area::Symbol,
    modes: ModeSet::BATTLE,
    effects: Effects::EDITS,
    params: Params::of::<TableSet>(),
    limits: ParamLimits::SMALL,
    status: Status::Ready,
    deps: table_set_deps,
    run: table_set,
}];

/// The slot of the table four chairs sit at.
pub const TABLE_FOUR: &str = "prop.set-table-four";
/// The slot of the table six chairs sit at.
pub const TABLE_SIX: &str = "prop.set-table-six";
/// The slot of a table set's chairs: chairs with their backs up the page, facing down it.
pub const CHAIR: &str = "prop.set-chair";
/// The most chairs a table set has.
pub const MOST_CHAIRS: u32 = 6;

/// How a point is snapped to a Battle map's grid.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Snap {
    /// The middle of the cell the point is in.
    Cell,
    /// The nearest cell corner: the lattice of whole cells, where the editor's Cells choice puts a room's points
    /// (review of #896).
    Corner,
    /// The nearest corner, side's middle or middle of a cell (the default on a Battle map).
    #[default]
    Half,
    /// The nearest point of the quarter-cell lattice.
    Quarter,
    /// The nearest point of the eighth-cell lattice, the finest offered (D263 1a).
    Eighth,
    /// Where it is given.
    Off,
}

impl Snap {
    /// The snap a command applies: as given, else half cells on a Battle map and none on another. Refuses
    /// any but `off` on another kind of map.
    pub fn on(given: Option<Snap>, kind: MapKind) -> Result<Snap, ToolError> {
        match (given, kind) {
            (None, MapKind::Battle) => Ok(Snap::Half),
            (None, _) | (Some(Snap::Off), _) => Ok(Snap::Off),
            (Some(s), MapKind::Battle) => Ok(s),
            (Some(_), _) => Err(fantasymapcraft_engine::invalid!("snap", "is for Battle maps, which have a grid; give `off` or leave it out")),
        }
    }

    /// The lattice's steps to a cell, for the lattices of [`Snap::Corner`], [`Snap::Half`], [`Snap::Quarter`] and
    /// [`Snap::Eighth`].
    fn per_cell(self) -> i64 {
        match self {
            Snap::Corner => 1,
            Snap::Quarter => 4,
            Snap::Eighth => 8,
            _ => 2,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Snap::Cell => "cell",
            Snap::Corner => "corner",
            Snap::Half => "half",
            Snap::Quarter => "quarter",
            Snap::Eighth => "eighth",
            Snap::Off => "off",
        }
    }
}

/// `at` snapped to `map`'s cells by `snap` ([`Map::cell_side`]), exactly in quanta.
pub fn snapped(map: &Map, at: GridPoint, snap: Snap) -> GridPoint {
    let side = map.cell_side();
    GridPoint::new(snapped_quanta(at.x, side, snap), snapped_quanta(at.y, side, snap))
}

/// One coordinate `v`, in quanta, snapped by `snap` to cells `side` quanta wide from the origin: the one rule props and
/// the editor's room points both use (review of #896), a point halfway between two lattice points going to the greater.
pub fn snapped_quanta(v: i64, side: i64, snap: Snap) -> i64 {
    match snap {
        Snap::Off => v,
        Snap::Cell => v.div_euclid(side) * side + side / 2,
        Snap::Corner | Snap::Half | Snap::Quarter | Snap::Eighth => {
            let step = (side / snap.per_cell()).max(1);
            (v + step / 2).div_euclid(step) * step
        }
    }
}

/// `symbol.table_set`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TableSet {
    /// The table's middle, in map units.
    pub x: f64,
    /// Vertical coordinate in map units from the map's origin, positive down.
    pub y: f64,
    /// Degrees clockwise the set is turned, -360 to 360; the table's long sides lie across the page when left out.
    #[serde(default)]
    pub rotation: Option<f64>,
    /// How many chairs: 4 or 6. Four three times in four, else six, by the seed when left out.
    #[serde(default)]
    pub chairs: Option<u32>,
    /// The seed of the set: the table's and chairs' drawings, how many chairs when not given, and how each chair
    /// is out of true. Derived from the transaction when left out.
    #[serde(default)]
    pub seed: Option<u64>,
    /// `cell`, `corner`, `half` (the default), `quarter`, `eighth` or `off`: how the table's middle snaps to the grid.
    #[serde(default)]
    pub snap: Option<Snap>,
    /// The user layer of Props to place into; its current one when left out.
    #[serde(default)]
    pub layer: Option<u64>,
}

impl ParamType for TableSet {
    fn check(&self) -> Result<(), ToolError> {
        if !within(self.x) || !within(self.y) {
            return Err(fantasymapcraft_engine::invalid!("point", "must be finite and within the widest map"));
        }
        if let Some(r) = self.rotation {
            check_degrees("rotation", r)?;
        }
        if let Some(n) = self.chairs
            && n != 4
            && n != MOST_CHAIRS
        {
            return Err(fantasymapcraft_engine::invalid!("chairs", "must be 4 or 6"));
        }
        if let Some(layer) = self.layer {
            id(layer)?;
        }
        Ok(())
    }
}

/// Reads the map's settings and grid (the symbols' scale and the cell) and writes Props; takes the table's and
/// at most six chairs' ids.
fn table_set_deps(_: &Value, _: Option<&Map>) -> ReadWriteSet {
    let mut set = ReadWriteSet::edits(Keys::of([Key::Core(CoreKind::BattleProps)]), 1 + MOST_CHAIRS);
    set.reads.insert(Key::Settings);
    set
}

/// A uniform number in `[0, 1)` from `seed` (its top 53 bits).
fn unit(seed: Seed) -> f64 {
    (seed.0 >> 11) as f64 / (1u64 << 53) as f64
}

/// A drawing's footprint as placed, unturned, in quanta from its anchor: `[min x, min y, max x, max y]`. `None`
/// for a slot that resolves to no drawing.
fn reach(map: &Map, packs: &[Arc<Pack>], layer: LayerId, resolver: &mut Resolver, choice: &SymbolChoice) -> Result<Option<[f64; 4]>, ToolError> {
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let symbol = match resolver.resolve(packs, Mode::Battle, choice, &mut work).map_err(|e| ToolError::from_explain(&e))? {
        Resolved::Art { symbol, .. } => symbol,
        Resolved::Missing { .. } => return Ok(None),
    };
    let k = symbol.info().default_size as f64 / symbol.size().x.max(1) as f64 * map.effective_scale(layer, false);
    let a = symbol.anchor();
    let mut b = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for p in symbol.footprint().outer().points() {
        let (x, y) = ((p.x - a.x) as f64 * k, (p.y - a.y) as f64 * k);
        b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
    }
    Ok((b[0] <= b[2]).then_some(b))
}

/// The box round footprint bounds `c` (from the anchor, unturned) turned by `steps` of [`ROTATION_STEPS`] about the
/// anchor, as placed symbols turn: `[min x, min y, max x, max y]`.
fn turned(c: [f64; 4], steps: i64) -> [f64; 4] {
    let (sin, cos) = canon_sin_cos(steps.rem_euclid(i64::from(ROTATION_STEPS)) as f64 / f64::from(ROTATION_STEPS));
    let mut b = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for (x, y) in [(c[0], c[1]), (c[0], c[3]), (c[2], c[1]), (c[2], c[3])] {
        let (u, v) = (x * cos - y * sin, x * sin + y * cos);
        b = [b[0].min(u), b[1].min(v), b[2].max(u), b[3].max(v)];
    }
    b
}

fn slot(s: &str) -> Result<SlotId, ToolError> {
    SlotId::new(s).map_err(|_| fantasymapcraft_engine::invalid!("slot", "is not a slot id"))
}

fn table_set(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<TableSet>(params)?;
    let map = tx.map()?;
    if map.kind() != MapKind::Battle {
        return Err(ToolError::Failed(Message::new("A table set goes on a Battle map.")));
    }
    let props = map.layer(CoreKind::BattleProps).ok_or(fantasymapcraft_engine::invalid!("core", "is not in this map"))?;
    let layer = match p.layer {
        Some(raw) => LayerId(id(raw)?),
        None => props.insert_into,
    };
    if !matches!(props.node(layer).map(|n| &n.kind), Some(NodeKind::Layer { .. })) {
        return Err(fantasymapcraft_engine::invalid!("layer", "is not a user layer of Props"));
    }
    if props.is_locked(layer) {
        return Err(ToolError::Failed(Message::new("Layer {layer} is locked.").with("layer", fantasymapcraft_base::Arg::Literal(layer.0.raw().to_string()))));
    }
    let base = match p.seed {
        Some(s) => Seed(s),
        None => tx.transaction_seed()?,
    };
    let chairs = p.chairs.unwrap_or(if unit(seed_for(base, 1)) < 0.75 { 4 } else { MOST_CHAIRS });
    let (table_slot, chair_slot) = (slot(if chairs == 4 { TABLE_FOUR } else { TABLE_SIX })?, slot(CHAIR)?);
    for s in [&table_slot, &chair_slot] {
        check_slot(map, tx.packs(), s)?;
    }
    let snap = Snap::on(p.snap, map.kind())?;
    let given = GridPoint::from_mu(Mu(p.x), Mu(p.y)).map_err(|e| ToolError::from_explain(&e))?;
    let centre = snapped(map, given, snap);
    centre.check(&map.meta().limits).map_err(|e| ToolError::from_explain(&e))?;
    let turn = degrees_to_steps(p.rotation.unwrap_or(0.0), 0)?;

    let mut resolver = tx.look().map_or_else(|_| Resolver::default(), |look| Resolver::of(Some(map), tx.packs(), look));
    // The table's drawing from a share of the seed of its own, as each chair's is.
    let table = SymbolChoice::Slot { slot: slot_ref(&table_slot)?, variant_seed: seed_for(base, 2 + MOST_CHAIRS as usize) };
    let missing = || ToolError::Failed(Message::new("A table set's drawings are not loaded, so nothing was placed."));
    let t = reach(map, tx.packs(), layer, &mut resolver, &table)?.ok_or_else(missing)?;
    let pairs = chairs / 2;
    let spacing = (t[2] - t[0]) / f64::from(pairs);
    let gap = map.cell_side() as f64 / 20.0;
    let (sin, cos) = canon_sin_cos(f64::from(turn) / f64::from(ROTATION_STEPS));
    // From the table's own frame (x along its long sides, y across, down the page unturned) to the map.
    let to_map = |u: f64, v: f64| (centre.x as f64 + u * cos - v * sin, centre.y as f64 + u * sin + v * cos);

    let mut placed = Vec::with_capacity(1 + chairs as usize);
    placed.push(("Table", table.clone(), Xform { rotation: turn, ..Xform::at(centre) }));
    for k in 0..chairs {
        let (pair, below) = (k / 2, k % 2 == 1);
        let own = seed_for(base, 2 + k as usize);
        let chair = SymbolChoice::Slot { slot: slot_ref(&chair_slot)?, variant_seed: own };
        let c = reach(map, tx.packs(), layer, &mut resolver, &chair)?.ok_or_else(missing)?;
        let (width, depth) = (c[2] - c[0], c[3] - c[1]);
        if width > spacing {
            return Err(ToolError::Failed(
                Message::new("The table is too short for {n} chairs side by side.").with("n", fantasymapcraft_base::Arg::Literal(chairs.to_string())),
            ));
        }
        // Its jitters: along the edge, back from it, turned (each from its own share of the seed).
        let jitter = |n: usize| unit(seed_for(own, n));
        // A chair below the table is turned half round, its front (down the page as drawn) up to the table.
        let half = if below { i64::from(ROTATION_STEPS / 2) } else { 0 };
        let mut tilt = ((jitter(3) * 2.0 - 1.0) * 5.0 * f64::from(ROTATION_STEPS) / 360.0).round() as i64;
        // Its footprint as it stands in the table's frame, turned: kept within its share of the table's length, so
        // no two chairs meet (review of #882: a chair as wide as its share, turned, reached into the next one's).
        // A chair with no room to turn stands square.
        let mut b = turned(c, half + tilt);
        if b[2] - b[0] > spacing {
            tilt = 0;
            b = turned(c, half);
        }
        let along = (jitter(1) * 2.0 - 1.0) * (width / 12.0).min((spacing - (b[2] - b[0])) / 2.0).max(0.0);
        let back = jitter(2) * depth / 10.0;
        let rotation = u16::try_from((i64::from(turn) + half + tilt).rem_euclid(i64::from(ROTATION_STEPS)))
            .map_err(|_| fantasymapcraft_engine::invalid!("rotation", "is out of range"))?;
        let u = (t[0] + t[2]) / 2.0 + (f64::from(pair) + 0.5 - f64::from(pairs) / 2.0) * spacing + along - (b[0] + b[2]) / 2.0;
        // Its anchor, so that its turned footprint's nearest edge is `gap` (and its jitter) off the table's long side.
        let v = if below { t[3] + gap + back - b[1] } else { t[1] - gap - back - b[3] };
        let (x, y) = to_map(u, v);
        let (Some(x), Some(y)) = (to_grid(x), to_grid(y)) else { return Err(fantasymapcraft_engine::invalid!("point", "is out of range")) };
        let at = GridPoint::new(x, y);
        at.check(&map.meta().limits).map_err(|e| ToolError::from_explain(&e))?;
        placed.push(("Chair", chair, Xform { rotation, ..Xform::at(at) }));
    }

    let mut ids = Vec::with_capacity(placed.len());
    for (name, choice, xform) in placed {
        let object = tx.allocate()?;
        let payload = Payload::Instance { choice, xform, area: None, placement: PlacementOverrides::default() };
        tx.apply(Patch::ObjectInsert { core: CoreKind::BattleProps, layer: p.layer.map(|_| layer), id: object, content: ObjectContent::new(name, payload) })?;
        ids.push(object);
    }
    let Some((&table_id, chair_ids)) = ids.split_first() else { return Err(missing()) };
    let chair_ids: Vec<u64> = chair_ids.iter().map(|c| c.raw()).collect();
    tx.report_id("object", table_id)?;
    tx.report_seed(base)?;
    let (x, y) = centre.to_mu();
    Ok(Outcome::value(json!({
        "table": table_id.raw(),
        "chairs": chair_ids,
        "at": [x.0, y.0],
        "snap": snap.id(),
        "slots": { "table": table_slot.as_str(), "chair": chair_slot.as_str() },
    })))
}
