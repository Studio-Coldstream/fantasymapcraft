//! `surface.paint`: the Ground brush of a Battle map (D338): a freehand stroke lays grass, earth, bog, bare stone, water, deep water
//! or rock, or takes ground away (`erase`). `biome.paint`'s stroke, its rough edge and its half strength at the brush's edge
//! ([`crate::biome`]).
//!
//! **Where it lies.** Grass, dirt, bog and stone in Ground, water and deep water in Water, rock in Terrain (`doc`'s `surface::home`), one over
//! the other, and all under the rooms. A map gets the last two with the first thing in them (`Tx::map_with`). Maps made before there were
//! such layers have their water in Ground: a stroke of water that meets it is joined to it, and it stays where it is ([`older`]). What
//! follows goes by what is drawn over what, through all three.
//!
//! **Water runs on.** What lies in the Water layer gives way to water and to erasing alone: ground painted over it lies under it, a path
//! makes a ford. Nor does it take anything from the rock of Terrain, which is drawn without what of it the water covers (`derive`'s
//! `battle_outdoors::dry`), whichever came first, and is whole again once the water is gone. So there is one rule: **of water, ground
//! and rock, the water is seen.** A stroke that such water runs through says so (`water_runs_on`). The rock says that it is so
//! ([`Surface::water_through`]) from the first water it meets on, for the programs that do not know the rule. On a map from before, rock
//! painted over water covers it, and goes on doing so until the water is painted again, which then takes its place out of the rock.
//!
//! **What it changes** (`doc::Surface`):
//!
//! - **The target** gains the stroke: the topmost area of the same kind and softness, visible and unlocked, in the user layer painted
//!   into; else a new one on top of it. So the same kind joins, and one water has one bank.
//! - **Later wins.** Every other area drawn above the target, but that water, loses the stroke. One with a soft edge is cut wider, so that it is at half
//!   strength on the brush's edge, and what it loses is added under it where the target is soft too: the two fade into each other and
//!   never into the cover between them. What lies below the target stays, covered.
//! - **Deep water lies in water,** in the same user layer, directly above it, so whatever hides or erases a layer has both. Painting it lays
//!   water along the whole stroke, joined to the water there, and the deep part inside, as far
//!   from the water's edge as it fades and a rim ([`RIM`]) more, whatever the edge's shape: there is always a shallow bank, and its colour
//!   never lies on dry ground. Other ground painted over an older map's takes both away, the deep part as much farther; water makes it shallow.
//! - **Erasing** takes every kind away along the stroke, areas drawn by their outline too, down to the map's cover; or with a `core`, or a
//!   user `layer`, only what lies in that, and what is beneath shows: water, and the grass under it stays. A layer the map has not is empty and stays away.
//! - **Caves** keep their shape: `battle.cave` digs and fills them, and their edge blocks sight. What is painted inside one lies on it.
//!
//! **Drawn by its outline** (`surface.draw`, outdoors, with no layer named) an area does the same to what lies over it ([`drawn`]), and is an
//! object of its own that joins nothing. With a `roughness` it is laid as a stroke is ([`poured`]): its edge as uneven, joined to its own kind,
//! and deep water with water round it.
//!
//! Painting into a hidden layer is refused. An area left empty goes in the same undo step. Locked ones are left alone, counted, and so is
//! the water that holds a locked deep part: it would be left on dry ground.
//!
//! **Bounds.** As `biome.paint`'s: a target that would pass an area's most points starts a new one, one that would by being cut refuses
//! the stroke, and all of it is worked out and checked against the session's limit before any of it is staged.

use std::collections::BTreeMap;

use fantasymapcraft_base::{Message, Mu, ObjectId, QUANTA_PER_MU};
use fantasymapcraft_derive::{Budget, CancelToken, DeriveError, NoProgress, Work};
use fantasymapcraft_doc::surface::{MAX_SURFACE_SOFTNESS, MAX_SURFACE_VERTICES, home};
use fantasymapcraft_doc::{CoreKind, LayerId, Map, MapKind, NodeKind, ObjectContent, Payload, Surface, SurfaceKind};
use fantasymapcraft_engine::tool::{Area, Effects, ModeSet, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use fantasymapcraft_engine::{Authority, EditCost, Key, Keys, ReadWriteSet, ToolError, Tx};
use fantasymapcraft_format::Patch;
use fantasymapcraft_geom::{BoolOp, GridPoint, MultiPolygon, boolean, grow};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use super::kind_name;
use crate::biome::{Asked, Brushed, MAX_RADIUS_MU, MIN_RADIUS_MU, ROUGHEST, budget, cut_radius, near, vertices};
use crate::interact::select::shown;
use crate::line::{failed, lit, target_layer};
use crate::scatter::{DeviceParam, SampleParam, check_samples};

/// The layers what is painted lies in, in the order they are drawn.
const CORES: [CoreKind; 3] = [CoreKind::BattleGround, CoreKind::BattleWater, CoreKind::BattleTerrain];
/// The shallow water kept round deep water beyond its fade, a share of the brush's radius.
const RIM: f64 = 0.125;
/// Strokes of 16,384 samples, written out.
const LIMITS: ParamLimits = ParamLimits { max_bytes: 4 << 20, max_depth: 6 };

pub const SPECS: &[ToolSpec] = &[ToolSpec {
    id: "surface.paint",
    title: "Paint ground",
    summary: "Paints ground on a Battle map along a freehand stroke with a round brush: grass, dirt (a path), bog, bare stone, water (a stream), deep water or a mass of rock, or takes ground away down to the map's cover. The same kind joins, and what is painted later wins, but water runs on over ground and through rock, whichever came first (a path across a stream makes a ford): erase it with `core` `battle.water` to fill it in. Grass, dirt, bog and stone have a soft edge unless `softness` is 0; with `roughness` the edge is irregular. It lies under the rooms. Rock is a drawing: it blocks no sight.",
    beginner: "Brush on grass, a bog, a stream or rock.",
    area: Area::Surface,
    modes: ModeSet::BATTLE,
    effects: Effects::EDITS,
    params: Params::of::<PaintSurface>(),
    limits: LIMITS,
    status: Status::Ready,
    deps: paint_deps,
    run: paint,
}];

/// What the brush lays.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Ground {
    Grass,
    Dirt,
    Bog,
    Stone,
    Water,
    DeepWater,
    Rock,
}

impl Ground {
    fn stored(self) -> SurfaceKind {
        match self {
            Ground::Grass => SurfaceKind::Grass,
            Ground::Dirt => SurfaceKind::Dirt,
            Ground::Bog => SurfaceKind::Bog,
            Ground::Stone => SurfaceKind::Stone,
            Ground::Water => SurfaceKind::Water,
            Ground::DeepWater => SurfaceKind::DeepWater,
            Ground::Rock => SurfaceKind::Rock,
        }
    }
}

/// `surface.paint`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PaintSurface {
    /// What to paint: `grass`, `dirt`, `bog`, `stone` (bare rock underfoot), `water`, `deep_water` (lays water round it) or `rock`
    /// (a mass that rises, a boundary). Left out to erase.
    #[serde(default)]
    pub kind: Option<Ground>,
    /// Take ground of every kind but caves away along the stroke instead of painting it.
    #[serde(default)]
    pub erase: bool,
    /// Only when erasing: the one core layer to take ground from, `battle.ground`, `battle.water` or `battle.terrain`; all three when left out.
    #[serde(default)]
    pub core: Option<String>,
    /// What drew the stroke; `synthetic` for an agent's path (no filtering).
    pub device: DeviceParam,
    /// 1 to 16,384 samples of the stroke in map units, in time order, as `brush.stroke` takes them.
    pub samples: Vec<SampleParam>,
    /// The scale of samples that give none, in map units per screen pixel.
    #[serde(default)]
    pub default_scale: Option<f64>,
    /// The brush's radius in map units, 0.25 to 2048; a cell is 64 on a new map.
    pub radius: f64,
    /// How wide the edge fades, in map units, 0 (hard) to 64, at most the radius: for `grass`, `dirt`, `bog`, `stone` and
    /// `deep_water` (at most half the radius) alone; half the radius, at most 32, when left out.
    #[serde(default)]
    pub softness: Option<f64>,
    /// How irregular the stroke's edge is, 0 (the round brush's own) to 1 (moved in and out by up to half the radius); 0 when left out.
    #[serde(default)]
    pub roughness: Option<f64>,
    /// The seed of a rough edge; the map's when left out, so strokes that meet agree on their edge.
    #[serde(default)]
    pub seed: Option<u64>,
    /// The user layer to paint into, of the core layer the kind lies in: `battle.water` for water and deep water, `battle.terrain` for
    /// rock, `battle.ground` for the others; its current one when left out. When erasing, the one user layer to take ground from; all when
    /// left out.
    #[serde(default)]
    pub layer: Option<u64>,
}

impl ParamType for PaintSurface {
    fn check(&self) -> Result<(), ToolError> {
        check_samples(self.device, &self.samples, self.default_scale)?;
        if !(MIN_RADIUS_MU..=MAX_RADIUS_MU).contains(&self.radius) {
            return Err(fantasymapcraft_engine::invalid!("radius", "must be a number from 0.25 to 2048 map units"));
        }
        let widest = f64::from(MAX_SURFACE_SOFTNESS) / QUANTA_PER_MU as f64;
        if self.softness.is_some_and(|s| !(0.0..=widest).contains(&s)) {
            return Err(fantasymapcraft_engine::invalid!("softness", "must be a number from 0 to 64 map units"));
        }
        if self.roughness.is_some_and(|r| !(0.0..=1.0).contains(&r)) {
            return Err(fantasymapcraft_engine::invalid!("roughness", "must be a number from 0 to 1"));
        }
        match self.kind {
            Some(_) if self.erase => return Err(fantasymapcraft_engine::invalid!("kind", "is left out to erase")),
            None if !self.erase => return Err(fantasymapcraft_engine::invalid!("kind", "is needed to paint, or set erase")),
            Some(kind) if !kind.stored().may_fade() && self.softness.is_some_and(|s| s > 0.0) => {
                return Err(fantasymapcraft_engine::invalid!("softness", "must be 0 for water and rock, whose edge is hard"));
            }
            _ => {}
        }
        if self.erase && self.softness.is_some() {
            return Err(fantasymapcraft_engine::invalid!("erase", "takes no softness: each area is cut by its own"));
        }
        if self.core.is_some() && !self.erase {
            return Err(fantasymapcraft_engine::invalid!("core", "is only for erasing: what is painted goes into the layer of its kind"));
        }
        self.erased_core()?;
        if let Some(layer) = self.layer {
            crate::object::id(layer)?;
        }
        Ok(())
    }
}

impl PaintSurface {
    /// The one core layer to erase in, if one is named.
    fn erased_core(&self) -> Result<Option<CoreKind>, ToolError> {
        let Some(named) = &self.core else { return Ok(None) };
        let core = CoreKind::from_id(named).filter(|c| CORES.contains(c));
        core.map(Some).ok_or(fantasymapcraft_engine::invalid!("core", "must be battle.ground, battle.water or battle.terrain"))
    }

    /// The one user layer of `map` to erase in, if one is named, with its name.
    fn erased_layer<'m>(&self, map: &'m Map) -> Result<Option<(LayerId, &'m str)>, ToolError> {
        let Some(raw) = self.layer.filter(|_| self.erase) else { return Ok(None) };
        let (id, core) = (LayerId(crate::object::id(raw)?), self.erased_core()?);
        let mut nodes = CORES.into_iter().filter(|c| core.is_none_or(|core| core == *c)).filter_map(|c| map.layer(c)).flat_map(|c| &c.nodes);
        let node = nodes.find(|n| n.id == id && matches!(n.kind, NodeKind::Layer { .. }));
        let node = node.ok_or(fantasymapcraft_engine::invalid!("layer", "is not a user layer of the ground, water or terrain there is erased from"))?;
        Ok(Some((id, &node.name)))
    }
}

/// The areas of ground of `map`, in drawing order, with where each is and whether it may be changed and is drawn.
pub(super) fn grounds(map: &Map) -> impl Iterator<Item = (ObjectId, (CoreKind, LayerId), &ObjectContent, &Surface, bool, bool)> {
    CORES.into_iter().filter_map(|core| map.layer(core)).flat_map(move |core| {
        let layers = core.nodes.iter().filter_map(|n| if let NodeKind::Layer { objects } = &n.kind { Some((n, objects)) } else { None });
        layers.flat_map(move |(node, objects)| {
            objects.iter().filter_map(move |&id| {
                let object = map.object(id)?;
                let Payload::Surface(surface) = object.payload() else { return None };
                Some((id, (core.kind, node.id), object.content(), surface, object.locked() || core.is_locked(node.id), shown(core, node)))
            })
        })
    })
}

/// The layers what is painted lies in, and every area of ground in them: a stroke may reach any.
pub(super) fn reached(map: Option<&Map>) -> Keys {
    let mut keys = Keys::of(CORES.map(Key::Core));
    for (id, ..) in map.into_iter().flat_map(grounds) {
        keys.insert(Key::Object(id));
    }
    keys
}

/// Whether an area of `kind` in `core` is water that runs through rock, or rock it may run through.
fn meet(core: CoreKind, kind: SurfaceKind) -> bool {
    core == CoreKind::BattleWater || core == CoreKind::BattleTerrain && kind == SurfaceKind::Rock
}

/// What [`run_through`] reads and may write after an edit of the core layers `cores`: the water and the rock of the map, where either is theirs.
pub(crate) fn rocks_and_waters(map: Option<&Map>, cores: impl IntoIterator<Item = CoreKind>) -> Keys {
    if !cores.into_iter().any(|c| matches!(c, CoreKind::BattleWater | CoreKind::BattleTerrain)) {
        return Keys::NONE;
    }
    let mut keys = Keys::of([Key::Core(CoreKind::BattleWater), Key::Core(CoreKind::BattleTerrain)]);
    for (id, _) in map.into_iter().flat_map(grounds).map(|(id, (core, _), _, s, ..)| (id, meet(core, s.kind))).filter(|(_, meet)| *meet) {
        keys.insert(Key::Object(id));
    }
    keys
}

/// The most steps [`run_through`] takes, all that an edit moved together.
const RUN_STEPS: u64 = 64_000_000;

/// Whether water of the Water layer of `map` lies in `rock`, looking at that of `only` alone where it is given.
fn covers(map: &Map, rock: &MultiPolygon, only: Option<&Moved>, work: &mut Work<'_>) -> Result<bool, DeriveError> {
    let Some(round) = rock.bounds() else { return Ok(false) };
    for (id, (core, _), _, s, ..) in grounds(map) {
        work.spend(1)?;
        let near = core == CoreKind::BattleWater && s.area.bounds().is_some_and(|b| b.intersects(&round));
        if !near || only.is_some_and(|m| !m.contains_key(&id)) {
            continue;
        }
        work.spend(vertices(rock).saturating_add(vertices(&s.area)).saturating_mul(16))?;
        if !boolean(rock, &s.area, BoolOp::Intersection, &map.meta().limits, &budget())?.is_empty() {
            return Ok(true);
        }
    }
    Ok(false)
}

/// What an edit moved or copied whole, each with what it was on the map before: itself, or what it is a copy of; `None` where that was on
/// another map.
pub(crate) type Moved = BTreeMap<ObjectId, Option<ObjectId>>;

/// After an edit of the map `before` that `moved` some of it, at `cost`: water runs through the rock it lies over now and did not before, as
/// where either is painted over the other. Rock that covered some before, or came with what it covers, or is locked, goes on covering it. Only
/// what was moved, and what the water among it reaches, is looked at.
pub(crate) fn run_through(tx: &mut Tx<'_>, before: &Map, moved: &Moved, cost: &mut EditCost) -> Result<(), ToolError> {
    let map = tx.map()?;
    if map.kind() != MapKind::Battle || !grounds(map).any(|(id, (core, _), _, s, ..)| meet(core, s.kind) && moved.contains_key(&id)) {
        return Ok(());
    }
    let map = map.clone();
    let patches = {
        let mut work = Work::new(Budget::new(RUN_STEPS).map_err(|e| stopped(&e))?, tx.cancel(), &NoProgress);
        reached_by(&map, before, moved, &mut work).map_err(|e| stopped(&e))?
    };
    for patch in &patches {
        cost.add(patch).check(tx.edit_limit())?;
    }
    patches.into_iter().try_for_each(|patch| tx.apply(patch).map(|_| ()))
}

fn stopped(e: &DeriveError) -> ToolError {
    match e {
        DeriveError::Cancelled => ToolError::Cancelled,
        DeriveError::OverBudget { .. } => ToolError::Failed(Message::new(
            "The water and the cliffs here are too detailed to work out where they meet. Nothing was changed: move or copy fewer of them at once.",
        )),
        e => failed(e),
    }
}

/// The rock of `map` that comes to have water running through it ([`run_through`]).
fn reached_by(map: &Map, before: &Map, moved: &Moved, work: &mut Work<'_>) -> Result<Vec<Patch>, DeriveError> {
    let mut patches = Vec::new();
    for (id, (core, _), content, s, locked, _) in grounds(map) {
        work.spend(1)?;
        if core != CoreKind::BattleTerrain || s.kind != SurfaceKind::Rock || s.water_through || locked {
            continue;
        }
        let came = moved.get(&id);
        if !covers(map, &s.area, if came.is_some() { None } else { Some(moved) }, work)? {
            continue;
        }
        let covered = match came.copied().unwrap_or(Some(id)).map(|was| before.object(was).map(|o| o.payload())) {
            Some(Some(Payload::Surface(was))) => covers(before, &was.area, None, work)?,
            Some(_) => false,
            // It lay over what came with it where it comes from.
            None => covers(map, &s.area, Some(moved), work)?,
        };
        if !covered {
            let payload = Payload::Surface(Surface { water_through: true, ..s.clone() });
            patches.push(Patch::ObjectReplace { id, content: ObjectContent { payload, ..content.clone() } });
        }
    }
    Ok(patches)
}

/// Water, its deep part and their layer may be new.
fn paint_deps(_: &Value, map: Option<&Map>) -> ReadWriteSet {
    ReadWriteSet::edits(reached(map), 3)
}

/// Where the topmost area of `kind` that `stroke` meets lies, of those that are shown and not locked.
pub(super) fn met(map: &Map, kind: SurfaceKind, stroke: &MultiPolygon) -> Result<Option<(CoreKind, LayerId)>, ToolError> {
    let mut found = None;
    for (_, layer, _, s, locked, shown) in grounds(map) {
        let near = s.area.bounds().zip(stroke.bounds()).is_some_and(|(a, b)| a.intersects(&b));
        if s.kind != kind || locked || !shown || !near {
            continue;
        }
        if !boolean(&s.area, stroke, BoolOp::Intersection, &map.meta().limits, &budget()).map_err(|e| failed(&e))?.is_empty() {
            found = Some(layer);
        }
    }
    Ok(found)
}

/// Where water or rock that `stroke` meets lies in Ground, as it did before each had a layer of its own ([`home`]): what is painted joins it
/// there, and what is deep in it lies there too. None where it meets some in its own layer, which is drawn over that.
fn older(map: &Map, kind: SurfaceKind, stroke: &MultiPolygon) -> Result<Option<(CoreKind, LayerId)>, ToolError> {
    Ok(met(map, kind, stroke)?.filter(|(core, _)| *core != home(kind, MapKind::Battle)))
}

/// An area of ground while a stroke is worked out.
struct Lying<'a> {
    /// `None` for one the stroke makes.
    was: Option<(ObjectId, &'a ObjectContent)>,
    /// Its core layer and its user layer in that.
    layer: (CoreKind, LayerId),
    kind: SurfaceKind,
    softness: u32,
    area: MultiPolygon,
    /// Rock that water runs through ([`Surface::water_through`]).
    water_through: bool,
    /// Visible and unlocked.
    open: bool,
    shown: bool,
    changed: bool,
    /// Whether some of it was taken away.
    cut: bool,
}

/// What is laid over the ground of a map: a stroke of the brush, or an area drawn by its outline, whose edge is hard.
#[derive(Clone, Copy)]
enum By<'a> {
    Stroke(&'a Brushed),
    Outline(&'a MultiPolygon),
    /// An outline that joins its own kind, as a stroke does.
    Poured(&'a MultiPolygon),
}

impl By<'_> {
    /// How far it reaches from what it goes along: a stroke's steps, an outline itself.
    fn reach(self) -> f64 {
        if let By::Stroke(b) = self { b.radius } else { 0.0 }
    }

    /// The shallow water kept round deep water beyond its fade where this takes the water.
    fn rim(self, map: &Map) -> f64 {
        if let By::Stroke(b) = self { RIM * b.radius } else { map.cell_side() as f64 / 16.0 }
    }

    /// How wide ([`Painting::sweep`]) an area that fades over `softness` is cut: so that it is at half strength on this one's edge, or `whole`
    /// off it with its fade and a rim.
    fn wide(self, map: &Map, softness: u32, whole: bool) -> [f64; 2] {
        match self {
            _ if whole => [self.reach(), f64::from(softness) + self.rim(map)],
            By::Stroke(b) => [cut_radius(b.radius, softness), 0.0],
            By::Outline(_) | By::Poured(_) => [0.0, f64::from(softness) / 2.0],
        }
    }

    /// Whether it may reach `area`, so wide.
    fn reaches(self, area: &MultiPolygon, [reach, by]: [f64; 2]) -> bool {
        let Some(bounds) = area.bounds() else { return false };
        match self {
            By::Stroke(b) => near(bounds, &b.steps, (reach + by + b.roughness * ROUGHEST * b.radius).ceil() as i64 + 1),
            By::Outline(o) | By::Poured(o) => near(bounds, &o.bounds().map_or(Vec::new(), |o| vec![o.min(), o.max()]), by.ceil() as i64 + 1),
        }
    }

    fn too_many(self, id: Option<ObjectId>) -> ToolError {
        let message = match (self, id) {
            (By::Stroke(_), Some(_)) => {
                "Area {id} would have more than {max} points, so the stroke was not painted. Paint with a wider brush or a shorter stroke."
            }
            (By::Stroke(_), None) => "The stroke would have more than {max} points, so it was not painted. Paint with a wider brush or a shorter stroke.",
            (_, Some(_)) => "Area {id} would have more than {max} points, so nothing was drawn. Draw a simpler outline.",
            (_, None) => "The area would have more than {max} points, so nothing was drawn. Draw a simpler outline.",
        };
        let message = Message::new(message).with("max", lit(MAX_SURFACE_VERTICES.to_string()));
        ToolError::Failed(id.into_iter().fold(message, |m, id| m.with("id", lit(id.raw().to_string()))))
    }
}

/// What is laid, over the ground of a map.
struct Painting<'a, 't> {
    map: &'a Map,
    cancel: &'t CancelToken,
    by: By<'a>,
    /// In drawing order.
    lying: Vec<Lying<'a>>,
    /// The stroke swept so wide and grown by so much more, for what is cut by it.
    sweeps: Vec<([f64; 2], MultiPolygon)>,
    locked: u64,
    /// Whether water gave way, and whether some runs through what is laid.
    water: bool,
    runs_on: bool,
    /// The one core layer, and the one user layer, to cut in; all when `None`.
    only: (Option<CoreKind>, Option<LayerId>),
}

impl<'a, 't> Painting<'a, 't> {
    /// Over all the ground of `map` as it is.
    fn new(map: &'a Map, cancel: &'t CancelToken, by: By<'a>) -> Painting<'a, 't> {
        let lying = grounds(map).map(|(id, layer, content, s, locked, shown)| Lying {
            was: Some((id, content)),
            layer,
            kind: s.kind,
            softness: s.softness,
            area: s.area.clone(),
            water_through: s.water_through,
            open: shown && !locked,
            shown,
            changed: false,
            cut: false,
        });
        Painting { map, cancel, by, lying: lying.collect(), sweeps: Vec::new(), locked: 0, water: false, runs_on: false, only: (None, None) }
    }

    fn run(&self, a: &MultiPolygon, b: &MultiPolygon, op: BoolOp) -> Result<MultiPolygon, ToolError> {
        if self.cancel.is_cancelled() {
            return Err(ToolError::Cancelled);
        }
        boolean(a, b, op, &self.map.meta().limits, &budget()).map_err(|e| failed(&e))
    }

    /// The stroke swept `reach` wide, its edge as rough as asked, or the area drawn, and `by` more round that edge.
    fn sweep(&mut self, [reach, by]: [f64; 2]) -> Result<MultiPolygon, ToolError> {
        if let Some((_, sweep)) = self.sweeps.iter().find(|(r, _)| *r == [reach, by]) {
            return Ok(sweep.clone());
        }
        let mut sweep = match self.by {
            By::Stroke(b) => b.area(self.cancel, self.map, reach, true)?,
            By::Outline(o) | By::Poured(o) => o.clone(),
        };
        if by > 0.0 {
            sweep = grown(self.map, self.cancel, &sweep, by)?;
        }
        if self.sweeps.len() >= 4 {
            self.sweeps.remove(0);
        }
        self.sweeps.push(([reach, by], sweep.clone()));
        Ok(sweep)
    }

    /// Whether water of the Water layer, shown or not, lies in `area`.
    fn holds_water(&self, area: &MultiPolygon, shown: bool) -> Result<bool, ToolError> {
        for l in self.lying.iter().filter(|l| l.layer.0 == CoreKind::BattleWater && (l.shown || !shown)) {
            if l.area.bounds().zip(area.bounds()).is_some_and(|(a, b)| a.intersects(&b)) && !self.run(&l.area, area, BoolOp::Intersection)?.is_empty() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Whether the area at place `i`, which the stroke `meets`, stays whole though what is laid into `into` is seen there: the water of its own
    /// layer, but for other water, and the rock of Terrain that water runs through. Rock comes to be so with the first water painted over
    /// it. One that covers some already, on a map from before there was such rock, or that is locked, does not.
    fn stays(&mut self, i: usize, into: CoreKind, watery: bool) -> Result<bool, ToolError> {
        let Some(l) = self.lying.get(i) else { return Ok(false) };
        match l.layer.0 {
            CoreKind::BattleWater => Ok(!watery),
            CoreKind::BattleTerrain if into == CoreKind::BattleWater => {
                let may = l.water_through || l.open && !self.holds_water(&l.area, false)?;
                if let Some(l) = self.lying.get_mut(i).filter(|l| may && !l.water_through) {
                    (l.water_through, l.changed) = (true, true);
                }
                Ok(may)
            }
            _ => Ok(false),
        }
    }

    /// Takes the stroke out of every area from place `from` in the drawing order on but caves, the kinds of `keeps` and, where it is laid
    /// in a layer `into` and does not erase, what [`stays`](Self::stays); what of them that leaves with nothing beneath it.
    fn cut(&mut self, from: usize, into: Option<CoreKind>, keeps: &[SurfaceKind]) -> Result<Vec<MultiPolygon>, ToolError> {
        let watery = keeps.contains(&SurfaceKind::Water);
        let mut freed = Vec::new();
        for i in from..self.lying.len() {
            let Some(l) = self.lying.get(i) else { break };
            let deep = l.kind == SurfaceKind::DeepWater;
            if !l.shown || l.kind == SurfaceKind::Cave || keeps.contains(&l.kind) || self.left_alone(l.layer) {
                continue;
            }
            // Deep water leaves with its whole fade and a rim where what is painted is no water, for the water round it ends there.
            let wide = self.by.wide(self.map, l.softness, deep && !watery);
            if !self.by.reaches(&l.area, wide) {
                continue;
            }
            let (sweep, area) = (self.sweep(wide)?, self.lying.get(i).map(|l| l.area.clone()).unwrap_or_default());
            let meets = self.run(&area, &sweep, BoolOp::Intersection)?;
            if meets.is_empty() {
                continue;
            }
            if let Some(into) = into
                && self.stays(i, into, watery)?
            {
                self.runs_on |= !watery && self.lying.get(i).is_some_and(|l| l.kind == SurfaceKind::Water);
                continue;
            }
            if !self.lying.get(i).is_some_and(|l| l.open) || self.holds_locked(i, &meets)? {
                self.locked += 1;
                continue;
            }
            let area = self.run(&area, &sweep, BoolOp::Difference)?;
            let Some(l) = self.lying.get_mut(i) else { break };
            if vertices(&area) > MAX_SURFACE_VERTICES {
                return Err(self.by.too_many(l.was.map(|(id, _)| id)));
            }
            (l.area, l.changed, l.cut) = (area, true, true);
            self.water |= !watery && matches!(l.kind, SurfaceKind::Water | SurfaceKind::DeepWater);
            // Under deep water there is water already.
            if !deep {
                freed.push(meets);
            }
        }
        Ok(freed)
    }

    /// Whether nothing in `layer` is to be cut.
    fn left_alone(&self, (core, layer): (CoreKind, LayerId)) -> bool {
        self.only.0.is_some_and(|only| only != core) || self.only.1.is_some_and(|only| only != layer)
    }

    /// Whether the area at place `i` is water in which a locked deep part lies, where `meets` would be taken from it.
    fn holds_locked(&self, i: usize, meets: &MultiPolygon) -> Result<bool, ToolError> {
        let Some(water) = self.lying.get(i).filter(|l| l.kind == SurfaceKind::Water) else { return Ok(false) };
        for deep in self.lying.iter().skip(i + 1).filter(|l| l.kind == SurfaceKind::DeepWater && l.layer == water.layer && l.shown && !l.open) {
            let faded = grown(self.map, self.cancel, &deep.area, f64::from(deep.softness))?;
            if !self.run(&faded, meets, BoolOp::Intersection)?.is_empty() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Lays `core` in `kind`, joined to what is there of it above place `above`, through all above it but the kinds of `keeps`; its place
    /// in the drawing order.
    fn lay(
        &mut self,
        (kind, softness): (SurfaceKind, u32),
        layer: (CoreKind, LayerId),
        core: MultiPolygon,
        above: Option<usize>,
        keeps: &[SurfaceKind],
    ) -> Result<usize, ToolError> {
        let joins = |l: &Lying<'_>| {
            l.layer == layer
                && l.open
                && l.kind == kind
                && l.softness == softness
                && !l.area.is_empty()
                && l.was.is_none_or(|(_, c)| !matches!(&c.payload, Payload::Surface(s) if s.drawn_as.is_some()))
        };
        // What is drawn by its outline is an object of its own.
        let mut target = self.lying.iter().rposition(joins).filter(|&t| above.is_none_or(|a| t > a) && !matches!(self.by, By::Outline(_)));
        // Painted inside a cave that was dug since, it would not show.
        if let Some(t) = target {
            for l in self.lying.iter().skip(t + 1).filter(|l| l.shown && l.kind == SurfaceKind::Cave && self.by.reaches(&l.area, [self.by.reach(), 0.0])) {
                if !self.run(&l.area, &core, BoolOp::Intersection)?.is_empty() {
                    target = None;
                    break;
                }
            }
        }
        // On top of the layer painted into, so only later layers' areas are above a new one.
        let end = self.lying.iter().rposition(|l| l.layer == layer).map_or_else(|| self.after(layer), |i| i + 1);
        let freed = self.cut(target.unwrap_or(end), Some(layer.0), keeps)?;
        let mut stroke = core;
        if softness > 0 && kind != SurfaceKind::DeepWater {
            for under in &freed {
                stroke = self.run(&stroke, under, BoolOp::Union)?;
            }
        }
        // Water runs through the rock laid over it, but where that joins rock that covers some as it is.
        let mut water_through = kind == SurfaceKind::Rock && layer.0 == CoreKind::BattleTerrain && self.holds_water(&stroke, false)?;
        if let Some(l) = target.and_then(|t| self.lying.get(t)).filter(|_| water_through) {
            water_through = l.water_through || !self.holds_water(&l.area, false)?;
            let seen = self.holds_water(&stroke, true)?;
            (self.runs_on, self.water) = (self.runs_on || water_through && seen, self.water || !water_through && seen);
        } else if water_through {
            self.runs_on |= self.holds_water(&stroke, true)?;
        }
        if let Some(l) = target.and_then(|t| self.lying.get(t)) {
            let area = self.run(&l.area, &stroke, BoolOp::Union)?;
            if vertices(&area) <= MAX_SURFACE_VERTICES
                && let Some(l) = target.and_then(|t| self.lying.get_mut(t))
            {
                l.changed |= area != l.area || water_through && !l.water_through;
                l.area = area;
                l.water_through |= water_through;
                return Ok(target.unwrap_or(end));
            }
        }
        if vertices(&stroke) > MAX_SURFACE_VERTICES {
            return Err(self.by.too_many(None));
        }
        let at = end.min(self.lying.len());
        self.lying.insert(at, Lying { was: None, layer, kind, softness, area: stroke, water_through, open: true, shown: true, changed: true, cut: false });
        Ok(at)
    }

    /// Lays `parts` into `layer`, from the bottom, what of them may fade over `softness`; the place of the last in the drawing order.
    fn lay_all(&mut self, softness: u32, Laid { layer, deep, parts, .. }: Laid) -> Result<Option<usize>, ToolError> {
        // Deep water lies in the water laid with it, so neither takes the other away.
        let watery = [SurfaceKind::Water, SurfaceKind::DeepWater];
        let mut top = None;
        for (kind, area) in parts {
            let softness = if kind.may_fade() { softness } else { 0 };
            top = Some(self.lay((kind, softness), layer, area, top, if deep { &watery } else { std::slice::from_ref(&kind) })?);
        }
        Ok(top)
    }

    /// Makes the edit of it: what was cut and what was laid, `laid` by its place in the drawing order and, where it is new, called `name`.
    fn done(self, tx: &mut Tx<'_>, laid: Option<usize>, name: Option<String>) -> Result<Done, ToolError> {
        let (locked, water, runs_on, lying) = (self.locked, self.water, self.runs_on, self.lying);
        // What was cut, and what of that is gone; what the stroke was laid in is neither.
        let changed = |i: usize, l: &Lying<'_>| l.cut && Some(i) != laid && l.was.is_some();
        let cut = lying.iter().enumerate().filter(|(i, l)| changed(*i, l)).count();
        let removed = lying.iter().enumerate().filter(|(i, l)| changed(*i, l) && l.area.is_empty()).count();
        let mut target = None;
        let mut patches = Vec::new();
        for (i, l) in lying.into_iter().enumerate() {
            let id = match l.was {
                Some((id, _)) => id,
                None => tx.allocate()?,
            };
            if Some(i) == laid {
                target = Some(id);
            }
            if !l.changed {
                continue;
            }
            let drawn_as = l.was.and_then(|(_, c)| match &c.payload {
                Payload::Surface(s) => s.drawn_as.clone(),
                _ => None,
            });
            let surface = Surface { drawn_as, kind: l.kind, softness: l.softness, area: l.area, water_through: l.water_through };
            patches.push(match l.was {
                Some(_) if surface.area.is_empty() => Patch::ObjectRemove { id },
                Some((_, content)) => Patch::ObjectReplace { id, content: ObjectContent { payload: Payload::Surface(surface), ..content.clone() } },
                None => {
                    surface.validate().map_err(|e| failed(&e))?;
                    tx.report_id("object", id)?;
                    Patch::ObjectInsert {
                        core: l.layer.0,
                        layer: Some(l.layer.1),
                        id,
                        content: ObjectContent::new(name.clone().unwrap_or_else(|| kind_name(l.kind).to_owned()), Payload::Surface(surface)),
                    }
                }
            });
        }
        let mut cost = EditCost::new();
        for patch in &patches {
            cost.add(patch).check(tx.edit_limit())?;
        }
        let nothing = patches.is_empty();
        for patch in patches {
            tx.apply(patch)?;
        }
        Ok(Done { object: target, cut, removed, locked, water, runs_on, nothing })
    }

    /// The first place in the drawing order of an area in a layer after `layer`.
    fn after(&self, layer: (CoreKind, LayerId)) -> usize {
        let rank =
            |(core, l): (CoreKind, LayerId)| (CORES.iter().position(|c| *c == core), self.map.layer(core).and_then(|c| c.nodes.iter().position(|n| n.id == l)));
        self.lying.iter().position(|l| rank(l.layer) > rank(layer)).unwrap_or(self.lying.len())
    }
}

/// `area` with `by` quanta more all round.
fn grown(map: &Map, cancel: &CancelToken, area: &MultiPolygon, by: f64) -> Result<MultiPolygon, ToolError> {
    if cancel.is_cancelled() {
        return Err(ToolError::Cancelled);
    }
    // Its rounds fall short of true ones by so much, so it is grown by as much more.
    let slack = (by / 32.0).max(1.0);
    let mu = |quanta: f64| Mu(quanta / QUANTA_PER_MU as f64);
    grow(area, mu(by + slack), mu(slack), &map.meta().limits, &budget()).map_err(|e| failed(&e))
}

/// What of `area` is `by` quanta or more inside its edge.
fn inset(map: &Map, cancel: &CancelToken, area: &MultiPolygon, by: f64) -> Result<MultiPolygon, ToolError> {
    let Some(bounds) = area.bounds() else { return Ok(MultiPolygon::empty()) };
    let limits = map.meta().limits;
    let (a, b) = (bounds.min(), bounds.max());
    // All round it, so far that its own outer edge is grown nowhere near the area.
    let out = by.ceil() as i64 + 1;
    let (a, b) = (GridPoint::new(a.x - out, a.y - out), GridPoint::new(b.x + out, b.y + out));
    let round = MultiPolygon::from_loops(&[vec![a, GridPoint::new(b.x, a.y), b, GridPoint::new(a.x, b.y)]], &limits, &budget()).map_err(|e| failed(&e))?;
    let outside = boolean(&round, area, BoolOp::Difference, &limits, &budget()).map_err(|e| failed(&e))?;
    boolean(area, &grown(map, cancel, &outside, by)?, BoolOp::Difference, &limits, &budget()).map_err(|e| failed(&e))
}

/// What laying something did beside it: how many areas it cut, how many of those are gone, and how many locked ones were left.
pub(super) struct Done {
    pub(super) object: Option<ObjectId>,
    pub(super) cut: usize,
    pub(super) removed: usize,
    pub(super) locked: u64,
    /// Whether water, shallow or deep, gave way.
    pub(super) water: bool,
    /// Whether water runs on through what was laid.
    pub(super) runs_on: bool,
    /// Whether the map is as it was.
    nothing: bool,
}

impl Done {
    pub(super) fn notice(&self) -> Option<Message> {
        (self.locked > 0).then(|| {
            Message::plural("{n} locked area under the stroke was left as it is.", "{n} locked areas under the stroke were left as they are.", self.locked)
        })
    }
}

/// Lays `area` of `kind`, drawn by its outline and called `name`, on top of `layer`: what lies over that gives way as it does to a stroke of
/// the brush. Its layer is there ([`Tx::map_with`]).
pub(super) fn drawn(tx: &mut Tx<'_>, (kind, name): (SurfaceKind, String), layer: (CoreKind, LayerId), area: MultiPolygon) -> Result<Done, ToolError> {
    let (map, cancel) = (tx.map()?.clone(), tx.cancel().clone());
    let mut painting = Painting::new(&map, &cancel, By::Outline(&area));
    let watery = [SurfaceKind::Water, SurfaceKind::DeepWater];
    let keeps = if kind == SurfaceKind::DeepWater { &watery[..] } else { std::slice::from_ref(&kind) };
    let laid = painting.lay((kind, 0), layer, area.clone(), None, keeps)?;
    painting.done(tx, Some(laid), Some(name))
}

/// How wide the water of a pool lies round what is deep in it and how far its edge wanders go by a brush so wide, in cells, or by the pool where
/// that is narrower: the Water brush's own width.
const POURED: f64 = 0.75;

/// Half the width of `area` where it is long, the radius of a round one: twice what it holds over what goes round it, in quanta.
fn half_width(area: &MultiPolygon) -> f64 {
    let round: f64 = area
        .rings()
        .flat_map(fantasymapcraft_geom::Ring::edges)
        .map(|(a, b)| {
            let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
            (dx * dx + dy * dy).sqrt()
        })
        .sum();
    if round > 0.0 { area.twice_area() as f64 / round } else { 0.0 }
}

/// Lays `area` of `kind`, drawn by its outline, as a stroke of the brush is laid: its edge `roughness` rough, joined to its own kind but where it
/// is given a `name`, and deep water inside water with a bank. Into user layer `layer` of the kind's own, or where its kind lies already.
/// The layer it went into, and what it did.
pub(super) fn poured(
    tx: &mut Tx<'_>,
    (kind, name): (SurfaceKind, Option<String>),
    layer: Option<u64>,
    area: &MultiPolygon,
    roughness: f64,
) -> Result<((CoreKind, LayerId), Done), ToolError> {
    let (map, cancel) = (tx.map()?.clone(), tx.cancel().clone());
    let brush = half_width(area).min(POURED * map.cell_side() as f64);
    let long = "The area is too long for a rough edge. Draw it smaller, or with roughness 0.";
    let whole = if roughness > 0.0 { crate::biome::edged(&map, area, (brush, brush), roughness, map.meta().seed.0, long)? } else { area.clone() };
    let softness = if kind == SurfaceKind::DeepWater { (brush / 2.0).round() as u32 } else { 0 };
    let lays = laid(tx, (kind, layer), &whole, whole.clone(), (softness, RIM * brush))?;
    let (map, layer) = (lays.map.clone(), lays.layer);
    let mut painting = Painting::new(&map, &cancel, if name.is_some() { By::Outline(&whole) } else { By::Poured(&whole) });
    let top = painting.lay_all(softness, lays)?;
    Ok((layer, painting.done(tx, top, name)?))
}

/// What is laid, from the bottom, on the map with the layer that needs.
struct Laid {
    map: Map,
    layer: (CoreKind, LayerId),
    /// Whether deep water was asked for, whatever there was room for.
    deep: bool,
    parts: Vec<(SurfaceKind, MultiPolygon)>,
}

/// `kind` laid in `core`, or deep water in the `whole` of what is laid, `softness` and `rim` inside its edge, in water: into user layer `layer`
/// of the kind's own, which must be shown, or where its kind lies already.
fn laid(
    tx: &mut Tx<'_>,
    (kind, layer): (SurfaceKind, Option<u64>),
    whole: &MultiPolygon,
    core: MultiPolygon,
    (softness, rim): (u32, f64),
) -> Result<Laid, ToolError> {
    let (mut map, cancel) = (tx.map()?.clone(), tx.cancel().clone());
    let deep = kind == SurfaceKind::DeepWater;
    let mut parts = if deep {
        // Too narrow a stroke with a very rough edge has no deep part, but its water.
        vec![(SurfaceKind::Water, whole.clone()), (kind, inset(&map, &cancel, whole, f64::from(softness) + rim)?)]
    } else {
        vec![(kind, core)]
    };
    parts.retain(|(_, area)| !area.is_empty());
    // One place for all of it: deep water where its water is.
    let holder = if deep { SurfaceKind::Water } else { kind };
    let layer = match older(&map, holder, whole)?.filter(|_| layer.is_none()) {
        Some(older) => older,
        None => {
            let core = home(holder, MapKind::Battle);
            map = tx.map_with(core)?;
            (core, target_layer(&map, core, layer)?)
        }
    };
    if !map.layer(layer.0).is_some_and(|c| c.node(layer.1).is_some_and(|n| shown(c, n))) {
        return Err(ToolError::Failed(
            Message::new("Layer {layer} is hidden, so what is painted there would not show. Show it, or choose another layer.")
                .with("layer", lit(layer.1.0.raw().to_string())),
        ));
    }
    Ok(Laid { map, layer, deep, parts })
}

/// How many areas of water and rock that are shown lie over the area `id`, and so hide some of it.
pub(super) fn over(map: &Map, id: ObjectId) -> Result<u64, ToolError> {
    let mut above = grounds(map).skip_while(|(other, ..)| *other != id);
    let Some((_, _, _, area, ..)) = above.next() else { return Ok(0) };
    let mut n = 0;
    for (_, _, _, s, _, shown) in above {
        let hides = matches!(s.kind, SurfaceKind::Water | SurfaceKind::DeepWater | SurfaceKind::Rock);
        if hides && shown && s.area.bounds().zip(area.area.bounds()).is_some_and(|(a, b)| a.intersects(&b)) {
            let both = boolean(&s.area, &area.area, BoolOp::Intersection, &map.meta().limits, &budget()).map_err(|e| failed(&e))?;
            n += u64::from(!both.is_empty());
        }
    }
    Ok(n)
}

/// What History calls a stroke of `kind`, or one that erases in `core`.
fn step_name(kind: Option<Ground>, core: Option<CoreKind>) -> &'static str {
    match (kind, core) {
        (Some(Ground::Water | Ground::DeepWater), _) => "Paint water",
        (Some(Ground::Rock), _) => "Paint a cliff",
        (Some(_), _) => "Paint ground",
        (None, Some(CoreKind::BattleWater)) => "Erase water",
        (None, Some(CoreKind::BattleTerrain)) => "Erase a cliff",
        (None, _) => "Erase ground",
    }
}

fn paint(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<PaintSurface>(params)?;
    tx.call_it(step_name(p.kind, p.core.as_deref().and_then(CoreKind::from_id)))?;
    let map = tx.map()?.clone();
    if map.kind() != MapKind::Battle {
        return Err(ToolError::Failed(Message::new("{kind} maps have no ground to paint.").with("kind", lit(map.kind().english()))));
    }
    let fades = p.kind.is_some_and(|k| k.stored().may_fade());
    let mut softness = if fades { p.softness.unwrap_or((p.radius / 2.0).min(32.0)) } else { 0.0 };
    if p.kind == Some(Ground::DeepWater) {
        softness = softness.min(p.radius / 2.0);
    }
    let asked =
        Asked { device: p.device, samples: &p.samples, default_scale: p.default_scale, radius: p.radius, softness, roughness: p.roughness, seed: p.seed };
    let brushed = Brushed::along(&map, &asked)?;
    let cancel = tx.cancel().clone();
    let lays = match p.kind.map(Ground::stored) {
        Some(kind) => {
            let whole = brushed.area(&cancel, &map, brushed.radius, false)?;
            let core = if brushed.softness > 0 && kind != SurfaceKind::DeepWater { brushed.core(&cancel, &map)? } else { whole.clone() };
            Some(laid(tx, (kind, p.layer), &whole, core, (brushed.softness, RIM * brushed.radius))?)
        }
        None => None,
    };
    let map = lays.as_ref().map_or(map, |l| l.map.clone());
    let mut painting = Painting::new(&map, &cancel, By::Stroke(&brushed));
    let only = p.erased_layer(&map)?;
    painting.only = (p.erased_core()?, only.map(|(id, _)| id));
    if p.erase {
        painting.cut(0, None, &[])?;
    }
    let top = match lays {
        Some(l) => painting.lay_all(brushed.softness, l)?,
        None => None,
    };
    let done = painting.done(tx, top, None)?;
    let mut out = Outcome::value(json!({ "object": done.object.map(ObjectId::raw), "cut": done.cut, "removed": done.removed, "locked": done.locked }));
    if !p.erase && done.water {
        out.value["covers_water"] = json!(true);
    }
    if done.runs_on {
        out.value["water_runs_on"] = json!(true);
    }
    match only {
        Some((id, name)) => {
            if let Some(value) = out.value.as_object_mut() {
                value.insert("layer".to_owned(), json!(id.0.raw()));
            }
            let nothing = done.nothing && done.locked == 0;
            let said = if nothing { "Nothing changed: no ground of layer “{layer}” lies there to erase." } else { "Erased in layer “{layer}” alone." };
            out.notices.push(Message::new(said).with("layer", lit(name.to_owned())));
        }
        None if done.nothing && done.locked == 0 => {
            out.notices.push(Message::new("Nothing changed: no ground lies there to erase, or it is painted so already."));
        }
        None => {}
    }
    out.notices.extend(done.notice());
    Ok(out)
}

#[cfg(test)]
mod tests {
    use fantasymapcraft_base::{Limits, MapId, Seed};
    use fantasymapcraft_doc::{Bookkeeping, MapMeta};
    use fantasymapcraft_geom::{GridRect, Polygon, Ring};

    use super::*;

    /// A map with a river along the middle and `cliffs` across it, and one far from it.
    fn crossed(cliffs: i64) -> (Map, Vec<ObjectId>) {
        let mut bk = Bookkeeping::default();
        let meta = MapMeta {
            id: MapId::from_bytes([1; 16]),
            kind: MapKind::Battle,
            title: "Test".into(),
            extent: GridRect::new(GridPoint::new(0, 0), GridPoint::new(1 << 20, 1 << 20)),
            seed: Seed(1),
            grid: None,
            min_feature_mu: 0.5,
            limits: Limits::default(),
        };
        let mut map = Map::new(meta, &mut bk).unwrap();
        for core in [CoreKind::BattleWater, CoreKind::BattleTerrain] {
            map = map.with_core(core, LayerId(bk.ids.allocate().unwrap())).unwrap();
        }
        let mut lay = |core, kind, [x0, y0, x1, y1]: [i64; 4]| {
            let ring = Ring::new([(x0, y0), (x1, y0), (x1, y1), (x0, y1)].map(|(x, y)| GridPoint::new(x * 1024, y * 1024)), &Limits::default()).unwrap();
            let surface = Surface::new(kind, MultiPolygon::new([Polygon::new(ring, [])]));
            let (next, id) = map.with_new_object(core, None, ObjectContent::new("Ground", Payload::Surface(surface)), &mut bk).unwrap();
            map = next;
            id
        };
        let mut ids = vec![lay(CoreKind::BattleWater, SurfaceKind::Water, [0, 500, 1000, 520])];
        ids.extend((0..cliffs).map(|n| lay(CoreKind::BattleTerrain, SurfaceKind::Rock, [n * 20, 400, n * 20 + 10, 600])));
        lay(CoreKind::BattleTerrain, SurfaceKind::Rock, [0, 0, 1000, 100]);
        (map, ids)
    }

    /// All the cliffs an edit reaches are paid for out of one budget, those whose box no moved water meets cost next to nothing, and it stops
    /// when it is asked to.
    #[test]
    fn what_a_moved_river_reaches_is_worked_out_within_one_budget() {
        let cancel = CancelToken::new();
        let run = |map: &Map, moved: &Moved, steps: u64, cancel: &CancelToken| {
            let mut work = Work::new(Budget::new(steps).unwrap(), cancel, &NoProgress);
            let before = crossed(0).0;
            reached_by(map, &before, moved, &mut work).map(|patches| (patches.len(), work.spent()))
        };
        let of = |ids: &[ObjectId]| -> Moved { ids.iter().map(|&id| (id, None)).collect() };
        let ((few, one), (many, ids)) = (crossed(1), crossed(12));
        let (found, spent) = run(&few, &of(&one[..1]), 1 << 20, &cancel).unwrap();
        assert_eq!(found, 1, "the cliff across it, and not the one far away");
        assert!(matches!(run(&many, &of(&ids[..1]), 4 * spent, &cancel), Err(DeriveError::OverBudget { .. })), "enough for each alone, not for all");
        let (found, all) = run(&many, &of(&ids[..1]), 1 << 20, &cancel).unwrap();
        assert_eq!(found, 12);
        let (found, idle) = run(&many, &of(&ids[1..2]), 1 << 20, &cancel).unwrap();
        assert!(found == 1 && idle * 4 < all, "one cliff moved: {idle} steps of {all}");
        cancel.cancel();
        assert!(matches!(run(&many, &of(&ids[1..2]), 1 << 20, &cancel), Err(DeriveError::Cancelled)));
    }
}
