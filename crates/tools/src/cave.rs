//! `battle.cave` (R7 B10, N-B-06): a cave dug in a Battle map's rock, or filled in again, from an outline or along a
//! tunnel, its edge a rough one made once from a seed.
//!
//! **A cave is an area of ground** (`doc::Surface` of the kind `cave`) in the Ground layer, off the rooms' grid and
//! apart from their plan (HP-10 §8 question 3): its edge is as fine as a World map's rocky coast, and made as one is
//! (`worldgen::outline`, every stretch rocky, no inlets), where a room's walls keep ids and meet on sixteenths of a
//! cell. A room drawn over a cave stands on it, inside its own walls; an opening in one of those walls leads out. A tunnel
//! drawn up to a cave or a room is carried on into it, so no rock is left between.
//!
//! **One cave where they meet.** What is dug joins every cave it meets into the one drawn first, which keeps its id and
//! name, its edge elsewhere staying to the point; filling in takes rock back from every cave it meets, and one with
//! nothing left goes. Each is one undo step. A locked cave is left alone, said, as is one in a hidden layer: joined, what is
//! dug would hide with it.

use fantasymapcraft_base::units::Mu;
use fantasymapcraft_base::{Message, ObjectId, Seed};
use fantasymapcraft_doc::surface::MAX_SURFACE_VERTICES;
use fantasymapcraft_doc::{CoreKind, LayerId, Map, ObjectContent, Payload, Surface, SurfaceKind};
use fantasymapcraft_engine::tool::{Area, Effects, ModeSet, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use fantasymapcraft_engine::{Authority, Key, Keys, ReadWriteSet, ToolError, Tx};
use fantasymapcraft_format::Patch;
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GridPoint, MultiPolygon, Polygon, Ring, boolean};
use fantasymapcraft_worldgen::outline::{MAX_SKETCH_POINTS, MIN_BAND_MU, OutlineParams, outline_to_land};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::interact::select::node_shown;
use crate::line::{Point, budget, check_name, check_point, failed, grid, lit, target_layer};
use crate::object::id;

/// How wide a tunnel is when left out, and at most, in cells.
const TUNNEL_CELLS: f64 = 2.0;
const MAX_TUNNEL_CELLS: f64 = 20.0;
/// How rough an edge is when left out.
const ROUGH: f64 = 0.5;

pub const SPECS: &[ToolSpec] = &[ToolSpec {
    id: "battle.cave",
    title: "Dig a cave",
    summary: "Digs a cave in the rock of a Battle map, round an outline or along a tunnel, with a rough rocky edge that blocks sight. It joins the caves it meets into one. With fill it puts rock back instead. Rooms drawn over a cave keep their walls; an opening in one leads into the cave.",
    beginner: "Dig a cave or a tunnel with rough rock walls.",
    area: Area::Battle,
    modes: ModeSet::BATTLE,
    effects: Effects::EDITS,
    params: Params::of::<DigCave>(),
    limits: ParamLimits::SMALL,
    status: Status::Ready,
    deps: cave_deps,
    run: dig,
}];

/// `battle.cave`'s parameters.
#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DigCave {
    /// What to dig: 3 to 4,096 points in map units, the last joined to the first; or give `tunnel`.
    #[serde(default)]
    pub outline: Vec<Point>,
    /// The line a tunnel follows: 2 to 4,096 points in map units; or give `outline`.
    #[serde(default)]
    pub tunnel: Vec<Point>,
    /// How wide the tunnel is, in cells, 0.5 to 20; 2 when left out.
    #[serde(default)]
    pub width: Option<f64>,
    /// How rough its edge is, 0 (as drawn) to 1 (half a cell either way); 0.5 when left out.
    #[serde(default)]
    pub rough: Option<f64>,
    /// The seed of its edge; derived from the transaction when left out.
    #[serde(default)]
    pub seed: Option<u64>,
    /// Whether to put rock back there instead of digging.
    #[serde(default)]
    pub fill: bool,
    /// What a new cave is called, at most 256 bytes; Cave when left out.
    #[schemars(transform = fantasymapcraft_engine::tools::describe_name)]
    #[serde(default)]
    pub name: Option<String>,
    /// The user layer of `battle.ground` a new cave goes into; its current one when left out.
    #[serde(default)]
    pub layer: Option<u64>,
}

impl ParamType for DigCave {
    fn check(&self) -> Result<(), ToolError> {
        let (given, name, least) = match (self.outline.is_empty(), self.tunnel.is_empty()) {
            (false, true) => (&self.outline, "outline", 3),
            (true, false) => (&self.tunnel, "tunnel", 2),
            _ => return Err(fantasymapcraft_engine::invalid!("outline", "or `tunnel` must be given, not both")),
        };
        if given.len() < least {
            return Err(match name {
                "outline" => fantasymapcraft_engine::invalid!("outline", "must have at least 3 points"),
                _ => fantasymapcraft_engine::invalid!("tunnel", "must have at least 2 points"),
            });
        }
        if given.len() > MAX_SKETCH_POINTS {
            return Err(fantasymapcraft_engine::invalid!("outline", "or `tunnel` must have at most 4096 points"));
        }
        given.iter().try_for_each(|&p| check_point(name, p))?;
        if self.width.is_some() && self.tunnel.is_empty() {
            return Err(fantasymapcraft_engine::invalid!("width", "goes with `tunnel`"));
        }
        if self.width.is_some_and(|w| !(0.5..=MAX_TUNNEL_CELLS).contains(&w)) {
            return Err(fantasymapcraft_engine::invalid!("width", "must be 0.5 to 20 cells"));
        }
        if self.rough.is_some_and(|r| !(0.0..=1.0).contains(&r)) {
            return Err(fantasymapcraft_engine::invalid!("rough", "must be 0 to 1"));
        }
        check_name(self.name.as_deref(), false)?;
        self.layer.map(id).transpose()?;
        Ok(())
    }
}

/// A cave of `map`.
struct Cave<'a> {
    id: ObjectId,
    content: &'a ObjectContent,
    area: &'a MultiPolygon,
    locked: bool,
    /// Whether its user layer and the groups it is in are shown.
    shown: bool,
}

/// The caves of `map` in the order they are drawn.
fn caves(map: &Map) -> Vec<Cave<'_>> {
    let Some(core) = map.layer(CoreKind::BattleGround) else { return Vec::new() };
    let mut out = Vec::new();
    for node in &core.nodes {
        let held = core.locked || core.is_locked(node.id);
        let shown = node_shown(core, node);
        for object in node.objects().iter().filter_map(|&id| map.object(id)) {
            if let Payload::Surface(Surface { kind: SurfaceKind::Cave, area, .. }) = object.payload() {
                out.push(Cave { id: object.id(), content: object.content(), area, locked: held || object.locked(), shown });
            }
        }
    }
    out
}

fn cave_deps(_: &Value, map: Option<&Map>) -> ReadWriteSet {
    let mut keys = Keys::of([Key::Core(CoreKind::BattleGround)]);
    for cave in map.into_iter().flat_map(caves) {
        keys.insert(Key::Object(cave.id));
    }
    let mut set = ReadWriteSet::edits(keys, 1);
    // The cell, and the rooms a tunnel is carried on into.
    set.reads.extend(&Keys::whole_map());
    set
}

/// The boolean budget of one cave.
fn room() -> BooleanBudget {
    let most = usize::try_from(MAX_SURFACE_VERTICES).unwrap_or(usize::MAX);
    BooleanBudget { max_vertices: 4 * most, max_segment_pairs: 16 * most, ..BooleanBudget::default() }
}

/// A tunnel's `line`, each end that comes up to a cave or a room carried on into it by `reach`: their edges and its own
/// wander by up to `band` and half a cell, and would leave rock between.
fn reaching(map: &Map, line: Vec<GridPoint>, width: Mu, band: Mu, reach: Mu) -> Result<Vec<GridPoint>, ToolError> {
    let limits = map.meta().limits;
    let mut open: Vec<MultiPolygon> = caves(map).into_iter().filter(|c| c.shown && !c.locked).map(|c| c.area.clone()).collect();
    for o in map.layer(CoreKind::BattleWalls).into_iter().flat_map(|c| c.nodes.iter()).flat_map(|n| n.objects().iter()).filter_map(|&id| map.object(id)) {
        if let Payload::WallPlan(plan) = o.payload() {
            open.extend(fantasymapcraft_battle::stored::drawn(plan).map_err(|e| failed(&e))?.floors.into_iter().map(|(_, _, floor)| floor));
        }
    }
    // The end of the line at its first point, with that point `by` farther out (less, inward).
    let end = |line: &[GridPoint], by: Mu| -> Option<[GridPoint; 2]> {
        let (&a, b) = (line.first()?, line.iter().find(|&p| Some(p) != line.first())?);
        let (dx, dy) = ((a.x - b.x) as f64, (a.y - b.y) as f64);
        let by = by.0 * fantasymapcraft_base::QUANTA_PER_MU as f64 / (dx * dx + dy * dy).sqrt();
        Some([a, GridPoint::new(a.x + (dx * by).round_ties_even() as i64, a.y + (dy * by).round_ties_even() as i64)])
    };
    let piece = |of: [GridPoint; 2]| fantasymapcraft_lines::bridge::swath(&of, width, &limits, &budget()).map_err(|e| failed(&e));
    let op = |a: &MultiPolygon, b: &MultiPolygon, op: BoolOp| boolean(a, b, op, &limits, &room()).map(|r| !r.is_empty()).map_err(|e| failed(&e));
    let mut out = line;
    for _ in 0..2 {
        if let (Some(on), Some(back)) = (end(&out, reach), end(&out, Mu(-band.0.max(MIN_BAND_MU)))) {
            let (ahead, last) = (piece(on)?, piece(back)?);
            for area in &open {
                // One that has the whole end already is met as it is.
                if op(&ahead, area, BoolOp::Intersection)? && op(&last, area, BoolOp::Difference)? {
                    out.insert(0, on[1]);
                    break;
                }
            }
        }
        out.reverse();
    }
    Ok(out)
}

/// What `p` asks to dig on `map`, its edge as rough as asked.
fn dug(tx: &Tx<'_>, map: &Map, p: &DigCave, seed: Seed) -> Result<MultiPolygon, ToolError> {
    let limits = map.meta().limits;
    let points = |of: &[Point]| of.iter().map(|&p| grid(map, p)).collect::<Result<Vec<GridPoint>, _>>();
    let cell = map.cell_side() as f64 / fantasymapcraft_base::QUANTA_PER_MU as f64;
    let mut band = p.rough.unwrap_or(ROUGH) * cell / 2.0;
    let smooth = if p.tunnel.is_empty() {
        MultiPolygon::from_loops(&[points(&p.outline)?], &limits, &room()).map_err(|e| failed(&e))?
    } else {
        let width = p.width.unwrap_or(TUNNEL_CELLS) * cell;
        // Never so rough that rock closes it.
        band = band.min(width / 4.0);
        let mut line = points(&p.tunnel)?;
        if !p.fill {
            line = reaching(map, line, Mu(width), Mu(band), Mu(cell * 0.625 + band))?;
        }
        fantasymapcraft_lines::bridge::swath(&line, Mu(width), &limits, &budget()).map_err(|e| failed(&e))?
    };
    if smooth.is_empty() {
        return Err(fantasymapcraft_engine::invalid!("outline", "encloses no area"));
    }
    if band < MIN_BAND_MU {
        return Ok(smooth);
    }
    let params = OutlineParams { band: Mu(band), rockiness: 1.0, detail: 4, inlets: 0, mouths: Vec::new() };
    let mut made = 0;
    let mut rough = |ring: &Ring| {
        if tx.cancel().is_cancelled() {
            return Err(ToolError::Cancelled);
        }
        made += 1;
        outline_to_land(ring.points(), &params, Seed(seed.0.wrapping_add(made)), &limits).map(|c| c.land).map_err(|e| failed(&e))
    };
    let mut out = MultiPolygon::empty();
    for part in smooth.polygons() {
        let mut area = rough(part.outer())?;
        for hole in part.holes() {
            area = boolean(&area, &rough(hole)?, BoolOp::Difference, &limits, &room()).map_err(|e| failed(&e))?;
        }
        out = boolean(&out, &area, BoolOp::Union, &limits, &room()).map_err(|e| failed(&e))?;
    }
    Ok(out)
}

/// `area` as a cave keeps it: at most [`MAX_SURFACE_VERTICES`] points.
fn within(area: MultiPolygon) -> Result<MultiPolygon, ToolError> {
    let count: usize = area.polygons().iter().flat_map(Polygon::rings).map(|r| r.points().len()).sum();
    if u64::try_from(count).is_ok_and(|n| n <= MAX_SURFACE_VERTICES) {
        return Ok(area);
    }
    Err(ToolError::Failed(
        Message::new("The cave would have {count} points on its edge; it keeps at most {max}. Dig it as caves that do not touch, or less rough.")
            .with("count", lit(count.to_string()))
            .with("max", lit(MAX_SURFACE_VERTICES.to_string())),
    ))
}

/// What History calls it.
fn step_name(p: &DigCave) -> &'static str {
    match (p.fill, p.tunnel.is_empty()) {
        (true, _) => "Put rock back",
        (_, true) => "Dig a cave",
        (_, false) => "Dig a tunnel",
    }
}

fn dig(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<DigCave>(params)?;
    tx.call_it(step_name(&p))?;
    let seed = p.seed.map_or_else(|| tx.transaction_seed(), |s| Ok(Seed(s)))?;
    let map = tx.map()?.clone();
    let limits = map.meta().limits;
    let asked = dug(tx, &map, &p, seed)?;
    let op = |a: &MultiPolygon, b: &MultiPolygon, op: BoolOp| boolean(a, b, op, &limits, &room()).map_err(|e| failed(&e));
    let mut met = Vec::new();
    let (mut held, mut unseen) = (0u64, 0u64);
    // What is dug shows as its layer does, so it joins no cave that shows otherwise.
    let into = map.layer(CoreKind::BattleGround).and_then(|core| {
        let layer = p.layer.and_then(|raw| id(raw).ok()).map_or(core.insert_into, LayerId);
        core.node(layer).map(|node| node_shown(core, node))
    });
    let as_shown = p.fill || into != Some(false);
    for cave in caves(&map) {
        if tx.cancel().is_cancelled() {
            return Err(ToolError::Cancelled);
        }
        if !cave.area.bounds().zip(asked.bounds()).is_some_and(|(a, b)| a.intersects(&b)) {
            continue;
        }
        // Dug along a cave's edge, the rock between is gone too: the two are one area.
        let beside = || op(cave.area, &asked, BoolOp::Union).map(|u| !p.fill && u.polygons().len() < cave.area.polygons().len() + asked.polygons().len());
        if op(cave.area, &asked, BoolOp::Intersection)?.is_empty() && !beside()? {
            continue;
        }
        if cave.shown != as_shown {
            unseen += 1;
        } else if cave.locked {
            held += 1;
        } else {
            met.push(cave);
        }
    }
    let surface = |area: MultiPolygon| Payload::Surface(Surface::new(SurfaceKind::Cave, area));
    let (mut notices, mut joined, mut gone) = (Vec::new(), Vec::new(), Vec::new());
    if held > 0 {
        notices.push(if p.fill {
            Message::plural("{n} locked cave there is left as it is.", "{n} locked caves there are left as they are.", held)
        } else {
            Message::plural(
                "{n} locked cave there is left as it is, with rock between; unlock it and dig again to join it.",
                "{n} locked caves there are left as they are, with rock between; unlock them and dig again to join them.",
                held,
            )
        });
    }
    if unseen > 0 {
        notices.push(if as_shown {
            Message::plural("{n} hidden cave there is left as it is.", "{n} hidden caves there are left as they are.", unseen)
        } else {
            Message::plural(
                "This layer is hidden, so {n} cave that shows is left as it is.",
                "This layer is hidden, so {n} caves that show are left as they are.",
                unseen,
            )
        });
    }
    let mut value = if p.fill {
        if met.is_empty() {
            return Err(ToolError::Failed(Message::new("No cave that can be changed is there to fill in.")));
        }
        let mut changed = Vec::new();
        for cave in &met {
            let left = op(cave.area, &asked, BoolOp::Difference)?;
            if left.is_empty() {
                tx.apply(Patch::ObjectRemove { id: cave.id })?;
                gone.push(cave.id);
            } else {
                let content = ObjectContent { payload: surface(within(left)?), ..cave.content.clone() };
                tx.apply(Patch::ObjectReplace { id: cave.id, content })?;
                changed.push(cave.id);
            }
        }
        json!({ "changed": ids(&changed) })
    } else {
        let mut area = asked;
        for cave in &met {
            area = op(&area, cave.area, BoolOp::Union)?;
        }
        let area = within(area)?;
        let parts = area.polygons().len();
        let object = match met.split_first() {
            Some((first, rest)) => {
                for cave in rest {
                    tx.apply(Patch::ObjectRemove { id: cave.id })?;
                    joined.push(cave.id);
                }
                let content = ObjectContent { payload: surface(area), ..first.content.clone() };
                tx.apply(Patch::ObjectReplace { id: first.id, content })?;
                first.id
            }
            None => {
                let layer = target_layer(&map, CoreKind::BattleGround, p.layer)?;
                let object = tx.allocate()?;
                let name = p.name.clone().unwrap_or_else(|| "Cave".to_owned());
                let content = ObjectContent::new(name, surface(area));
                tx.apply(Patch::ObjectInsert { core: CoreKind::BattleGround, layer: Some(layer), id: object, content })?;
                object
            }
        };
        tx.report_id("object", object)?;
        json!({ "parts": parts, "new": met.is_empty(), "joined": ids(&joined) })
    };
    if let Some(v) = value.as_object_mut() {
        v.insert("gone".to_owned(), ids(&gone));
        v.insert("seed".to_owned(), json!(seed.0));
    }
    let mut out = Outcome::value(value);
    out.notices = notices;
    Ok(out)
}

fn ids(of: &[ObjectId]) -> Value {
    of.iter().map(|i| i.raw()).collect::<Vec<_>>().into()
}
