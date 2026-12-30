//! `walls.draw` and `walls.edit` (R6 C5, HP-09): a town wall (`doc::TownWall`) in the Walls layer, with towers at
//! its steps and evenly between, and a gate wherever a street crosses it.
//!
//! The commands store the wall and nothing else. Its towers, its gates and its body (the wall cut at the gates and
//! the water) follow as the edit commits ([`plan`], run by the houses' dependents before the houses), in the same
//! undo step, as they do after every edit of a street or of water, and of the wall: a street drawn across the wall
//! gets a gate, one moved takes its gate with it. Houses keep off the wall's ground. Only what stands near an edit
//! changes, and what was done to a tower or gate by hand stays (`city::rewall`).
//!
//! **Which way it faces.** The pack's drawings show the field side of a wall up the page and the town side down; a
//! tower's front looks to the right of the wall's line. So a closed wall is kept clockwise, as the map is seen, with
//! the town on its inside: one drawn the other way round is turned, its steps' keys with it. An open wall faces as
//! it is drawn.

pub mod plan;

use fantasymapcraft_base::{Message, ObjectId, Seed};
use fantasymapcraft_doc::{CoreKind, LayerId, Map, ObjectContent, Payload, SymbolChoice, TownWall};
use fantasymapcraft_engine::tool::{Area, Effects, ModeSet, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use fantasymapcraft_engine::{Authority, Key, Keys, ReadWriteSet, ToolError, Tx};
use fantasymapcraft_format::Patch;
use fantasymapcraft_geom::{GridPoint, MultiPolygon};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::houses::town::Drawer;
use crate::line::{MAX_STEP_EDITS, Point, StepEdit, check_edits, check_name, check_steps, failed, grid, lit, target_layer};
use crate::object::id;
use crate::route::MU_PER_M;
use crate::scatter::{MixParam, mix_of};

/// How wide an ordinary street is, metres, as `route.draw` draws class `street`.
const ORDINARY_STREET_M: f64 = 7.0;

/// A wall's thickness when none is given and its gate's drawing has no masonry to measure, in the drawings' units:
/// times the layer's symbol scale, map units.
pub const WALL_UNITS: f64 = 0.2;
/// How far apart towers stand when no spacing is given, in towers' lengths.
pub const SPACING_TOWERS: f64 = 3.0;
/// The greatest thickness a command takes, in map units.
pub const MAX_WIDTH_MU: f64 = fantasymapcraft_doc::wall::MAX_WALL_WIDTH_MU;
/// The greatest spacing a command takes, in map units.
pub const MAX_SPACING_MU: f64 = fantasymapcraft_doc::wall::MAX_TOWER_SPACING_MU;

pub const SPECS: &[ToolSpec] = &[
    ToolSpec {
        id: "walls.draw",
        title: "Draw a town wall",
        summary: "Draws a town wall along steps, open or round the town, with towers at its corners and evenly between, and a gate wherever a street crosses it. The towers and gates follow when the wall, a street or the water changes; houses keep off the wall.",
        beginner: "Click points to build a wall round the town.",
        area: Area::Walls,
        modes: ModeSet::CITY,
        effects: Effects::EDITS,
        params: Params::of::<DrawWall>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: draw_deps,
        run: draw,
    },
    ToolSpec {
        id: "walls.edit",
        title: "Edit a town wall",
        summary: "Inserts, moves or deletes a town wall's steps, opens or closes it, or changes its thickness, its towers' spacing, its drawings or its name, keeping its id. Towers and gates away from the change keep theirs, and what was done to them by hand stays.",
        beginner: "Change a town wall's points or towers.",
        area: Area::Walls,
        modes: ModeSet::CITY,
        effects: Effects::EDITS,
        params: Params::of::<EditWall>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: edit_deps,
        run: edit,
    },
];

/// A drawing for the towers or the gates: a slot, or one symbol.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Drawing {
    /// A slot (`town.tower`): every tower or gate shows the same one of its drawings. Give this or `item`.
    #[serde(default)]
    pub slot: Option<String>,
    /// One symbol's id, pinned to the pack that has it. Give this or `slot`.
    #[serde(default)]
    pub item: Option<String>,
    /// The pack to take `item` or `slot` from; when left out the first that has the item, of the program's own and those the map has.
    #[serde(default)]
    pub pack: Option<String>,
}

/// `walls.draw`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DrawWall {
    /// 2 to 4096 points in map units, joined by straight stretches.
    pub steps: Vec<Point>,
    /// Whether the wall runs on from its last step back to its first, round the town; then it needs 3 points.
    #[serde(default)]
    pub closed: bool,
    /// How thick it is, in map units, more than 0 and at most 4096; as thick as its gates' masonry on an ordinary street when left out.
    #[serde(default)]
    pub width: Option<f64>,
    /// The most between two neighbouring towers, in map units, more than 0 and at most 8192: three towers' lengths
    /// when left out. Never less than two.
    #[serde(default)]
    pub spacing: Option<f64>,
    /// The towers' drawing: the slot `town.tower` when left out.
    #[serde(default)]
    pub tower: Option<Drawing>,
    /// The gates' drawing: the slot `town.gate` when left out.
    #[serde(default)]
    pub gate: Option<Drawing>,
    /// At most 256 bytes; `Town wall` when left out.
    #[schemars(transform = fantasymapcraft_engine::tools::describe_name)]
    #[serde(default)]
    pub name: Option<String>,
    /// The Walls layer's user layer to draw into; the current one when left out.
    #[serde(default)]
    pub layer: Option<u64>,
}

/// `walls.edit`'s parameters. A setting left out stays as it is.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EditWall {
    /// The wall.
    pub wall: u64,
    /// Changes to its steps, in order; indexes count the steps as the edits before left them. A step keeps its
    /// towers when it moves.
    #[serde(default)]
    pub steps: Vec<StepEdit>,
    /// Join the last step to the first; omitted, keep the current setting.
    #[serde(default)]
    pub closed: Option<bool>,
    /// In map units, more than 0 and at most 4096.
    #[serde(default)]
    pub width: Option<f64>,
    /// In map units, more than 0 and at most 8192.
    #[serde(default)]
    pub spacing: Option<f64>,
    /// New tower drawing, as walls-draw takes it; omitted, keep the current drawing.
    #[serde(default)]
    pub tower: Option<Drawing>,
    /// New gate drawing, as walls-draw takes it; omitted, keep the current drawing.
    #[serde(default)]
    pub gate: Option<Drawing>,
    #[schemars(transform = fantasymapcraft_engine::tools::describe_name)]
    #[serde(default)]
    pub name: Option<String>,
}

fn check_settings(width: Option<f64>, spacing: Option<f64>, drawings: [Option<&Drawing>; 2]) -> Result<(), ToolError> {
    if width.is_some_and(|w| !(w > 0.0 && w <= MAX_WIDTH_MU)) {
        return Err(fantasymapcraft_engine::invalid!("width", "must be more than 0 and at most 4096"));
    }
    if spacing.is_some_and(|s| !(s > 0.0 && s <= MAX_SPACING_MU)) {
        return Err(fantasymapcraft_engine::invalid!("spacing", "must be more than 0 and at most 8192"));
    }
    for (name, d) in ["tower", "gate"].into_iter().zip(drawings) {
        if d.is_some_and(|d| d.slot.is_some() == d.item.is_some()) {
            return Err(fantasymapcraft_engine::invalid!(name, "needs a `slot` or an `item`, not both"));
        }
    }
    Ok(())
}

impl ParamType for DrawWall {
    fn check(&self) -> Result<(), ToolError> {
        check_steps(&self.steps)?;
        if self.closed && self.steps.len() < 3 {
            return Err(fantasymapcraft_engine::invalid!("steps", "must hold at least 3 points for a closed wall"));
        }
        check_name(self.name.as_deref(), false)?;
        self.layer.map(id).transpose()?;
        check_settings(self.width, self.spacing, [self.tower.as_ref(), self.gate.as_ref()])
    }
}

impl ParamType for EditWall {
    fn check(&self) -> Result<(), ToolError> {
        id(self.wall)?;
        check_edits(&self.steps)?;
        check_name(self.name.as_deref(), false)?;
        check_settings(self.width, self.spacing, [self.tower.as_ref(), self.gate.as_ref()])
    }
}

/// The packs a tower's and a gate's drawings are asked of by name.
fn packs_named(p: &Value) -> impl Iterator<Item = &str> {
    ["tower", "gate"].into_iter().filter_map(|of| p.get(of)?.get("pack")?.as_str())
}

fn draw_deps(p: &Value, map: Option<&Map>) -> ReadWriteSet {
    let layer = p.get("layer").and_then(Value::as_u64).and_then(|raw| id(raw).ok()).map(Key::Object);
    crate::take::naming(ReadWriteSet::edits(Keys::of([Key::Core(CoreKind::CityWalls)].into_iter().chain(layer)), 1), map, packs_named(p))
}

fn edit_deps(p: &Value, map: Option<&Map>) -> ReadWriteSet {
    let there = p.get("wall").and_then(Value::as_u64).and_then(|raw| id(raw).ok()).map(Key::Object);
    crate::take::naming(ReadWriteSet::edits(Keys::of([Key::Core(CoreKind::CityWalls)].into_iter().chain(there)), 0), map, packs_named(p))
}

/// The choice a drawing names, or `slot` when none is given.
fn choice(map: &Map, tx: &Tx<'_>, d: Option<&Drawing>, slot: &str) -> Result<SymbolChoice, ToolError> {
    let d = d.cloned().unwrap_or(Drawing { slot: Some(slot.to_owned()), item: None, pack: None });
    let m = MixParam { slot: d.slot, item: d.item, pack: d.pack, weight: None, colours: Default::default(), colour: None };
    mix_of(map, tx.loaded(), &[m], Seed(0), &[])?
        .into_iter()
        .next()
        .map(|m| m.symbol)
        .ok_or(fantasymapcraft_engine::invalid!(if slot == "town.tower" { "tower" } else { "gate" }, "needs a `slot` or an `item`"))
}

/// The longer side of `choice`'s drawing in `layer`, map units; refused, naming it, when no loaded pack draws it.
fn drawn(map: &Map, tx: &Tx<'_>, choice: &SymbolChoice, layer: LayerId) -> Result<f64, ToolError> {
    let mut drawer = Drawer::new(map, tx.packs());
    let (_, rect) = drawer
        .drawing(choice, layer)?
        .ok_or_else(|| ToolError::Failed(Message::new("No loaded package draws {symbol}.").with("symbol", lit(crate::houses::town::name_of(choice)))))?;
    let (w, d) = ((rect.max().x - rect.min().x) as f64, (rect.max().y - rect.min().y) as f64);
    Ok(w.max(d) / fantasymapcraft_base::QUANTA_PER_MU as f64)
}

/// How thick a wall is that suits its gate's drawing, map units: as thick as the drawing's arms are where the road drawn through it is an
/// ordinary street. `None` when the drawing has no masonry or no way through to measure.
fn as_thick_as_its_gates(map: &Map, tx: &Tx<'_>, gate: &SymbolChoice, layer: LayerId) -> Result<Option<f64>, ToolError> {
    let mut drawer = Drawer::new(map, tx.packs());
    let (Some(masonry), Some(way)) = (drawer.masonry(gate, layer)?, drawer.gateway(gate, layer)?) else { return Ok(None) };
    Ok(Some(masonry * ORDINARY_STREET_M * MU_PER_M / way.road).filter(|w| w.is_finite() && *w > 0.0))
}

/// Twice the area `steps` enclose, more than 0 where they run clockwise as the map is seen (`y` down).
fn turning(steps: &[GridPoint]) -> f64 {
    let f = |p: &GridPoint| (p.x as f64, p.y as f64);
    steps.iter().zip(steps.iter().cycle().skip(1)).map(|(a, b)| f(a).0 * f(b).1 - f(b).0 * f(a).1).sum()
}

/// A closed wall turned clockwise, its keys with its steps (see the [module](self) docs).
fn clockwise(mut w: TownWall) -> TownWall {
    if w.closed && turning(&w.steps) < 0.0 {
        w.steps.reverse();
        w.keys.reverse();
    }
    w
}

/// `wall` checked as the map keeps it.
fn checked(map: &Map, wall: TownWall) -> Result<TownWall, ToolError> {
    let wall = clockwise(wall);
    wall.validate().map_err(|e| failed(&e))?;
    wall.check_limits(&map.meta().limits).map_err(|e| failed(&e))?;
    for (i, w) in wall.steps.windows(2).enumerate() {
        if w[0] == w[1] {
            return Err(ToolError::Failed(Message::new("Steps {index} and the next are on one spot.").with("index", lit(i.to_string()))));
        }
    }
    // A wall round the town closes itself: its last step on its first would be a stretch of nothing.
    if wall.closed && wall.steps.len() > 1 && wall.steps.first() == wall.steps.last() {
        return Err(ToolError::Failed(Message::new("A wall round the town closes itself: leave out the last step, which is on the first.")));
    }
    Ok(wall)
}

fn draw(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<DrawWall>(params)?;
    let map = tx.map()?;
    let layer = target_layer(map, CoreKind::CityWalls, p.layer)?;
    let steps = p.steps.iter().map(|&s| grid(map, s)).collect::<Result<Vec<_>, _>>()?;
    let (tower, gate) = (choice(map, tx, p.tower.as_ref(), "town.tower")?, choice(map, tx, p.gate.as_ref(), "town.gate")?);
    let longer = drawn(map, tx, &tower, layer)?;
    drawn(map, tx, &gate, layer)?;
    let width = match p.width {
        Some(w) => w,
        None => as_thick_as_its_gates(map, tx, &gate, layer)?.unwrap_or_else(|| WALL_UNITS * map.effective_scale(layer, false)),
    }
    .min(MAX_WIDTH_MU);
    let spacing = p.spacing.unwrap_or(SPACING_TOWERS * longer).min(MAX_SPACING_MU);
    let keys = (1..=u32::try_from(steps.len()).unwrap_or(u32::MAX)).collect();
    let wall = TownWall { steps, keys, closed: p.closed, width_mu: width, spacing_mu: spacing, tower, gate, body: MultiPolygon::default() };
    let wall = checked(map, wall)?;
    let name = p.name.clone().unwrap_or_else(|| "Town wall".to_owned());
    let object = tx.allocate()?;
    tx.apply(Patch::ObjectInsert { core: CoreKind::CityWalls, layer: Some(layer), id: object, content: ObjectContent::new(name, Payload::Wall(wall)) })?;
    crate::take::list_packs(tx, packs_named(params))?;
    tx.report_id("object", object)?;
    Ok(Outcome::value(json!({ "wall": object.raw(), "closed": p.closed })))
}

/// The unlocked wall `raw` names, with its content.
fn wall_of(map: &Map, raw: u64) -> Result<(ObjectId, ObjectContent, TownWall), ToolError> {
    let wall = id(raw)?;
    let named = |text| ToolError::Failed(Message::new(text).with("id", lit(raw.to_string())));
    let object = map.object(wall).ok_or_else(|| named("Object {id} does not exist."))?;
    let Payload::Wall(w) = object.payload() else { return Err(named("Object {id} is not a town wall.")) };
    if let Some(refused) = crate::object_edit::lock_on(map, wall) {
        return Err(refused);
    }
    Ok((wall, object.content().clone(), w.clone()))
}

/// The keys a wall's towers and gates were counted from, the steps' and those its parts still name.
fn used_keys(map: &Map, wall: ObjectId, w: &TownWall) -> u32 {
    let parts = crate::houses::town::objects_of(map, &[CoreKind::CityWalls]).map(|o| o.0);
    let named = parts.filter_map(|p| plan::part_of(map, p).filter(|(of, _)| *of == wall)).filter_map(|(_, k)| match k {
        fantasymapcraft_city::PartKey::Corner(s)
        | fantasymapcraft_city::PartKey::Bank { step: s, .. }
        | fantasymapcraft_city::PartKey::Between { step: s, .. } => Some(s.0),
        fantasymapcraft_city::PartKey::Gate { .. } => None,
    });
    w.keys.iter().copied().chain(named).max().unwrap_or(0)
}

/// `steps` with their keys and `edits` applied in order: a moved step keeps its key, a new one takes one above `top`.
fn edited(map: &Map, mut steps: Vec<(GridPoint, u32)>, mut top: u32, edits: &[StepEdit]) -> Result<Vec<(GridPoint, u32)>, ToolError> {
    let past = |n: usize, index: u32, len: usize| {
        ToolError::Failed(
            Message::new("Step edit {n} names step {index}, but the wall then has {count} steps.")
                .with("n", lit((n + 1).to_string()))
                .with("index", lit(index.to_string()))
                .with("count", lit(len.to_string())),
        )
    };
    let max = usize::try_from(fantasymapcraft_doc::wall::MAX_WALL_STEPS).unwrap_or(usize::MAX);
    for (n, e) in edits.iter().enumerate().take(MAX_STEP_EDITS) {
        match *e {
            StepEdit::Insert { at, x, y } => {
                if at as usize > steps.len() {
                    return Err(past(n, at, steps.len()));
                }
                if steps.len() >= max {
                    return Err(ToolError::Failed(Message::new("A wall keeps at most {max} steps.").with("max", lit(max.to_string()))));
                }
                top = top.checked_add(1).ok_or_else(|| ToolError::Failed(Message::new("This wall has used every key its steps can have.")))?;
                steps.insert(at as usize, (grid(map, [x, y])?, top));
            }
            StepEdit::Move { index, x, y } => {
                let p = grid(map, [x, y])?;
                let len = steps.len();
                steps.get_mut(index as usize).ok_or_else(|| past(n, index, len))?.0 = p;
            }
            StepEdit::Delete { index } => {
                if index as usize >= steps.len() {
                    return Err(past(n, index, steps.len()));
                }
                steps.remove(index as usize);
            }
        }
    }
    Ok(steps)
}

fn edit(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<EditWall>(params)?;
    let map = tx.map()?;
    let (wall, content, was) = wall_of(map, p.wall)?;
    let layer = crate::object::locate(map, wall)?.1.id;
    let top = used_keys(map, wall, &was);
    let steps = edited(map, was.steps.iter().copied().zip(was.keys.iter().copied()).collect(), top, &p.steps)?;
    let closed = p.closed.unwrap_or(was.closed);
    if closed && steps.len() < 3 {
        return Err(ToolError::Failed(Message::new("A closed wall needs at least 3 steps.")));
    }
    let tower = p.tower.as_ref().map(|d| choice(map, tx, Some(d), "town.tower")).transpose()?.unwrap_or_else(|| was.tower.clone());
    let gate = p.gate.as_ref().map(|d| choice(map, tx, Some(d), "town.gate")).transpose()?.unwrap_or_else(|| was.gate.clone());
    drawn(map, tx, &tower, layer)?;
    drawn(map, tx, &gate, layer)?;
    let now = TownWall {
        steps: steps.iter().map(|s| s.0).collect(),
        keys: steps.iter().map(|s| s.1).collect(),
        closed,
        width_mu: p.width.unwrap_or(was.width_mu),
        spacing_mu: p.spacing.unwrap_or(was.spacing_mu),
        tower,
        gate,
        body: was.body.clone(),
    };
    // A wall round the town is kept clockwise so its towers face out: an edit that turns its winding
    // turns the wall, and its towers and gates are placed again. Said, not hidden.
    let turned = now.closed && turning(&now.steps) < 0.0;
    let now = checked(map, now)?;
    let name = p.name.clone().unwrap_or_else(|| content.name.clone());
    let now = ObjectContent { name, payload: Payload::Wall(now), ..content.clone() };
    let changed = now != content;
    if changed {
        tx.apply(Patch::ObjectReplace { id: wall, content: now })?;
    }
    crate::take::list_packs(tx, packs_named(params))?;
    let mut out = Outcome::value(json!({ "wall": wall.raw(), "changed": changed, "turned": turned }));
    if turned {
        out.notices.push(Message::new(
            "The wall now runs the other way round, so its towers and gates are placed again; some changed by hand may be placed again too.",
        ));
    }
    Ok(out)
}
