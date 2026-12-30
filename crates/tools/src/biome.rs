//! `biome.paint`: the Biome brush (R5 BI1; N-W-07). A freehand stroke colours land softly with a
//! biome, or takes biomes away (`erase`).
//!
//! **The stroke.** Its samples are conditioned by the Hand, as `scatter.spray`'s are
//! (`hand_path`), and thinned to steps a quarter of the radius apart. `S(r)` below is the swept
//! stroke of a round brush of radius `r`: the union of the hulls of neighbouring discs
//! ([`SIDES`]-gons), in integers.
//!
//! **What it changes** (`doc::Biome`: a core in full colour, fading over its softness around it).
//! Every biome a stroke reaches is at half strength on the stroke's edge:
//!
//! - **The target** gains `S(radius − softness/2)`. It is the topmost visible, unlocked biome of
//!   the same colour *and* softness in the user layer painted into, else a new object on top of that
//!   layer: softness belongs to the object, so a new softness never changes what is painted. A
//!   softness is held to the radius.
//! - **Biomes of other colours drawn above it**, visible and unlocked, lose `S(cut)`, with
//!   `cut = max(radius + s/2, s)` by their *own* softness `s`: their fade is gone at the stroke's
//!   middle at the latest. What is cut from one is added under it to the target, so it fades into
//!   the target and never into bare ground between them. One below the target is left as it is: the target covers it.
//! - **Erasing** cuts every visible, unlocked biome so, whatever its colour, and whatever its layer unless one is named.
//!
//! Painting into a hidden layer is refused: it would cut what shows and show nothing for it.
//! A biome left empty is deleted in the same undo step. Locked biomes are left alone, and the
//! result counts those above the stroke's target or under the eraser (`locked`).
//!
//! **A rough edge** (`roughness`): each `S(r)` has its outline moved in and out by noise
//! (`worldgen`'s [`rough_edge`]), up to [`ROUGHEST`] of the radius, about where it was. The noise is
//! read where the brush's own edge lies on the map, so what is painted and what is cut for it keep
//! one shape, and strokes with one seed (the map's, unless given) agree where they meet. It is
//! part of the area stored: a biome has no roughness of its own.
//!
//! **Bounds.** A biome holds at most `doc`'s `MAX_BIOME_VERTICES`: a target that would pass it
//! starts a new biome of its colour and softness, and one that would pass it by being cut refuses
//! the stroke. Each boolean is checked against a budget before it runs, and the edit against the
//! session's limit, before anything is staged: a stroke is done whole or not at all.

use fantasymapcraft_base::canon::canon_sin_cos;
use fantasymapcraft_base::{Message, ObjectId, QUANTA_PER_MU};
use fantasymapcraft_derive::CancelToken;
use fantasymapcraft_doc::biome::{MAX_BIOME_VERTICES, MAX_SOFTNESS};
use fantasymapcraft_doc::{Biome, CoreKind, LayerId, Map, NodeKind, ObjectContent, Payload, RefId};
use fantasymapcraft_engine::tool::{Area, Effects, ModeSet, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use fantasymapcraft_engine::{Authority, EditCost, Key, Keys, ReadWriteSet, ToolError, Tx};
use fantasymapcraft_format::Patch;
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GridPoint, GridRect, MultiPolygon, boolean};
use fantasymapcraft_pack::Role;
use fantasymapcraft_worldgen::{RoughEdge, WorldgenError, rough_edge};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::interact::select::shown;
use crate::line::{failed, lit, target_layer};
use crate::scatter::{DeviceParam, SampleParam, check_samples, hand_path};

/// Strokes of 16,384 samples, written out.
const LIMITS: ParamLimits = ParamLimits { max_bytes: 4 << 20, max_depth: 6 };

/// The widest brush, in map units.
pub const MAX_RADIUS_MU: f64 = 2048.0;
/// The narrowest brush, in map units.
pub const MIN_RADIUS_MU: f64 = 0.25;
/// The sides of the brush's disc: within half a percent of its radius of round.
const SIDES: u32 = 32;
/// The most steps of a stroke, thinned: a longer one has its steps further apart.
const MAX_STEPS: usize = 2048;
/// How far a stroke's edge moves in and out at roughness 1, a share of the brush's radius.
pub(crate) const ROUGHEST: f64 = 0.5;
/// How wide the widest notches of a rough edge are, a share of the brush's radius.
const NOTCH: f64 = 1.5;
/// How far in a rough edge may reach, a share of the width swept on each side of the stroke.
const DEEPEST: f64 = 0.85;
/// How many steps of a stroke are swept at once.
const RUN: usize = 32;
/// How many sweeps of one stroke, one to a softness of the biomes it cuts, are kept for the next.
const SWEEPS: usize = 4;

/// The colour roles of biomes with their names (translation keys), in the order the editor shows them.
pub const BIOMES: [(Role, &str); 8] = [
    (Role::BiomeGrass, "Grassland"),
    (Role::BiomeForest, "Woodland"),
    (Role::BiomeFarmland, "Farmland"),
    (Role::BiomeMarsh, "Marsh"),
    (Role::BiomeDesert, "Desert"),
    (Role::BiomeHighland, "Highland"),
    (Role::BiomeTundra, "Tundra"),
    (Role::BiomeWaste, "Wasteland"),
];

/// What History calls a stroke, by what the brush is called in the window.
const PAINTED: &str = "Paint ground colour";
const ERASED: &str = "Erase ground colour";

pub const SPECS: &[ToolSpec] = &[ToolSpec {
    id: "biome.paint",
    title: "Paint biome",
    summary: "Paints a soft-edged area of ground colour (grassland, desert, marsh and so on) along a freehand stroke, or erases biomes along it, with a round brush or, with `roughness`, an irregular edge. It shows on land only, over the land's colour and under everything else. Painting over another biome replaces it. One undo step.",
    beginner: "Colour the land: brush on grassland, desert or marsh.",
    area: Area::Biome,
    modes: ModeSet::WORLD,
    effects: Effects::EDITS,
    params: Params::of::<PaintBiome>(),
    limits: LIMITS,
    status: Status::Ready,
    deps: paint_deps,
    run: paint,
}];

/// `biome.paint`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PaintBiome {
    /// What to paint: `biome_grass`, `biome_forest`, `biome_farmland`, `biome_marsh`,
    /// `biome_desert`, `biome_highland`, `biome_tundra` or `biome_waste`. Left out to erase.
    #[serde(default)]
    pub colour: Option<String>,
    /// Take biomes away along the stroke instead of painting one.
    #[serde(default)]
    pub erase: bool,
    /// What drew the stroke; `synthetic` for an agent's path (no filtering).
    pub device: DeviceParam,
    /// 1 to 16,384 samples of the stroke in map units, in time order, as `brush.stroke` takes them.
    pub samples: Vec<SampleParam>,
    /// The scale of samples that give none, in map units per screen pixel.
    #[serde(default)]
    pub default_scale: Option<f64>,
    /// The brush's radius in map units, 0.25 to 2048.
    pub radius: f64,
    /// How wide the edge fades, in map units, 0 (hard) to 64, at most the radius; half the radius
    /// when left out (64 at most). Not for erasing: each biome keeps its own.
    #[serde(default)]
    pub softness: Option<f64>,
    /// How irregular the stroke's edge is, 0 (the round brush's own) to 1 (moved in and out by up to
    /// half the radius); 0 when left out. A wide soft edge hides the finest of it. Erasing takes it too.
    #[serde(default)]
    pub roughness: Option<f64>,
    /// The seed of a rough edge; the map's when left out, so strokes that meet agree on their edge.
    #[serde(default)]
    pub seed: Option<u64>,
    /// The user layer of the land layer to paint into; its current one when left out. When erasing, the one user layer to take colour from;
    /// all when left out.
    #[serde(default)]
    pub layer: Option<u64>,
}

impl ParamType for PaintBiome {
    fn check(&self) -> Result<(), ToolError> {
        check_samples(self.device, &self.samples, self.default_scale)?;
        if !(MIN_RADIUS_MU..=MAX_RADIUS_MU).contains(&self.radius) {
            return Err(fantasymapcraft_engine::invalid!("radius", "must be a number from 0.25 to 2048 map units"));
        }
        let widest = f64::from(MAX_SOFTNESS) / QUANTA_PER_MU as f64;
        if self.softness.is_some_and(|s| !(0.0..=widest).contains(&s)) {
            return Err(fantasymapcraft_engine::invalid!("softness", "must be a number from 0 to 64 map units"));
        }
        if self.roughness.is_some_and(|r| !(0.0..=1.0).contains(&r)) {
            return Err(fantasymapcraft_engine::invalid!("roughness", "must be a number from 0 to 1"));
        }
        match &self.colour {
            Some(_) if self.erase => return Err(fantasymapcraft_engine::invalid!("colour", "is left out to erase")),
            None if !self.erase => return Err(fantasymapcraft_engine::invalid!("colour", "is needed to paint, or set erase")),
            Some(c) => {
                colour(c)?;
            }
            None => {}
        }
        if self.erase && self.softness.is_some() {
            return Err(fantasymapcraft_engine::invalid!("erase", "takes no softness: each biome keeps its own"));
        }
        if let Some(layer) = self.layer {
            crate::object::id(layer)?;
        }
        Ok(())
    }
}

/// The role and name of biome colour `s`, refused when it is none.
pub(crate) fn colour(s: &str) -> Result<(RefId, &'static str), ToolError> {
    let (role, name) =
        BIOMES.iter().find(|(r, _)| r.as_str() == s).ok_or(fantasymapcraft_engine::invalid!("colour", "must be a biome colour, such as biome_grass"))?;
    Ok((RefId::new(role.as_str()).map_err(|_| fantasymapcraft_engine::invalid!("colour", "cannot be stored in a map"))?, name))
}

/// Reads and writes the land layer and every biome in it (a stroke may reach any).
fn paint_deps(_: &Value, map: Option<&Map>) -> ReadWriteSet {
    let mut keys = Keys::of([Key::Core(CoreKind::WorldLand)]);
    for found in map.into_iter().flat_map(biomes) {
        keys.insert(Key::Object(found.id));
    }
    ReadWriteSet::edits(keys, 1)
}

/// A biome of the map, with where it is and whether it may be changed and is drawn.
struct Found<'a> {
    id: ObjectId,
    layer: LayerId,
    content: &'a ObjectContent,
    biome: &'a Biome,
    locked: bool,
    shown: bool,
}

/// Every biome of `map`, in drawing order.
fn biomes(map: &Map) -> Vec<Found<'_>> {
    let Some(core) = map.layer(CoreKind::WorldLand) else { return Vec::new() };
    let mut out = Vec::new();
    for node in &core.nodes {
        let NodeKind::Layer { objects } = &node.kind else { continue };
        for &id in objects {
            let Some(object) = map.object(id) else { continue };
            let Payload::Biome(biome) = object.payload() else { continue };
            let locked = object.locked() || core.is_locked(node.id);
            out.push(Found { id, layer: node.id, content: object.content(), biome, locked, shown: shown(core, node) });
        }
    }
    out
}

/// The budget of a stroke's booleans: two biomes' vertices, or a biome's and a stroke's.
pub(crate) fn budget() -> BooleanBudget {
    let most = usize::try_from(MAX_BIOME_VERTICES).unwrap_or(usize::MAX);
    BooleanBudget { max_vertices: 3 * most, ..BooleanBudget::default() }
}

/// `path` with steps at least `spacing` quanta apart, its first and last kept.
fn thinned(path: &[GridPoint], spacing: f64) -> Vec<GridPoint> {
    let d = |a: GridPoint, b: GridPoint| {
        let (x, y) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
        (x * x + y * y).sqrt()
    };
    let length: f64 = path.windows(2).map(|w| d(w[0], w[1])).sum();
    let spacing = spacing.max(length / (MAX_STEPS as f64 - 2.0));
    let mut out: Vec<GridPoint> = Vec::new();
    for &p in path {
        if out.last().is_none_or(|&s| d(s, p) >= spacing) {
            out.push(p);
        }
    }
    if let Some(&last) = path.last()
        && out.last() != Some(&last)
    {
        out.push(last);
    }
    out
}

/// The convex hull of `points`, counter-clockwise; exact, in integers.
fn hull(mut points: Vec<GridPoint>) -> Vec<GridPoint> {
    points.sort_unstable();
    points.dedup();
    if points.len() < 3 {
        return points;
    }
    let turn = |a: GridPoint, b: GridPoint, c: GridPoint| i128::from(b.x - a.x) * i128::from(c.y - a.y) - i128::from(b.y - a.y) * i128::from(c.x - a.x);
    let half = |points: &mut dyn Iterator<Item = GridPoint>| {
        let mut out: Vec<GridPoint> = Vec::new();
        for p in points {
            while let [.., a, b] = out[..]
                && turn(a, b, p) <= 0
            {
                out.pop();
            }
            out.push(p);
        }
        out.pop();
        out
    };
    let mut out = half(&mut points.iter().copied());
    out.extend(half(&mut points.iter().rev().copied()));
    out
}

/// Whether a round brush of `reach` quanta along `steps` comes near `area`: by the box of each step,
/// so a long stroke across the map is not near what lies beside it.
pub(crate) fn near(area: GridRect, steps: &[GridPoint], reach: i64) -> bool {
    let area = grown(area, reach);
    steps.windows(2).any(|w| GridRect::bounding(w.iter().copied()).is_some_and(|b| b.intersects(&area))) || steps.first().is_some_and(|&p| area.contains(p))
}

/// The area a round brush of `radius` quanta sweeps along `steps`, held to the map's limits when
/// `to_limits` (nothing is past them to cut), else refused past them.
fn swept(cancel: &CancelToken, map: &Map, steps: &[GridPoint], radius: f64, to_limits: bool) -> Result<MultiPolygon, ToolError> {
    let disc: Vec<GridPoint> = (0..SIDES)
        .map(|k| {
            let (sin, cos) = canon_sin_cos(f64::from(k) / f64::from(SIDES));
            GridPoint::new((radius * cos).round() as i64, (radius * sin).round() as i64)
        })
        .collect();
    let limits = map.meta().limits;
    let most = if to_limits { limits.max_extent_quanta() } else { i64::MAX };
    let at = |p: GridPoint| disc.iter().map(move |d| GridPoint::new((p.x + d.x).clamp(-most, most), (p.y + d.y).clamp(-most, most)));
    let loops: Vec<Vec<GridPoint>> = match steps {
        [one] => vec![hull(at(*one).collect())],
        _ => steps.windows(2).map(|w| hull(at(w[0]).chain(at(w[1])).collect())).collect(),
    };
    if loops.iter().flatten().any(|p| p.check(&limits).is_err()) {
        return Err(ToolError::Failed(Message::new("The stroke reaches past the map's limits.")));
    }
    // In runs, joined two by two: a stroke scribbled over one place has every disc over every other,
    // which one union of them all would refuse.
    let go_on = || if cancel.is_cancelled() { Err(ToolError::Cancelled) } else { Ok(()) };
    let mut parts = Vec::with_capacity(loops.len().div_ceil(RUN));
    for run in loops.chunks(RUN) {
        go_on()?;
        parts.push(MultiPolygon::from_loops(run, &limits, &budget()).map_err(|e| failed(&e))?);
    }
    while parts.len() > 1 {
        go_on()?;
        let join = |pair: &[MultiPolygon]| match pair {
            [a, b] => boolean(a, b, BoolOp::Union, &limits, &budget()),
            rest => Ok(rest.first().cloned().unwrap_or_default()),
        };
        parts = parts.chunks(2).map(join).collect::<Result<Vec<_>, _>>().map_err(|e| failed(&e))?;
    }
    Ok(parts.pop().unwrap_or_default())
}

/// `r` with `by` quanta more on every side.
fn grown(r: GridRect, by: i64) -> GridRect {
    GridRect::new(GridPoint::new(r.min().x - by, r.min().y - by), GridPoint::new(r.max().x + by, r.max().y + by))
}

pub(crate) fn vertices(area: &MultiPolygon) -> u64 {
    area.rings().map(|r| r.points().len() as u64).sum()
}

fn too_many(id: ObjectId) -> ToolError {
    ToolError::Failed(
        Message::new("Biome {id} would have more than {max} points, so the stroke was not painted. Paint with a wider brush or a simpler stroke.")
            .with("id", lit(id.raw().to_string()))
            .with("max", lit(MAX_BIOME_VERTICES.to_string())),
    )
}

/// How far from the stroke a biome of `softness` is cut, for a brush of `radius` (quanta).
pub(crate) fn cut_radius(radius: f64, softness: u32) -> f64 {
    let s = f64::from(softness);
    (radius + s / 2.0).max(s)
}

/// `area`, a stroke of the brush `radius` quanta wide swept `reach` wide, with an edge as rough as
/// `roughness` asks (see the [module](self) docs).
fn roughened(cancel: &CancelToken, map: &Map, area: MultiPolygon, reach: f64, radius: f64, roughness: f64, seed: u64) -> Result<MultiPolygon, ToolError> {
    if roughness <= 0.0 || area.is_empty() {
        return Ok(area);
    }
    if cancel.is_cancelled() {
        return Err(ToolError::Cancelled);
    }
    let long = "The stroke is too long for a rough edge with so narrow a brush. Paint with a wider brush or a shorter stroke.";
    edged(map, &area, (reach, radius), roughness, seed, long)
}

/// `area` with the edge a brush `radius` quanta wide gives what it sweeps `reach` wide, as rough as `roughness` asks; `long` is said where
/// that would be too long.
pub(crate) fn edged(
    map: &Map,
    area: &MultiPolygon,
    (reach, radius): (f64, f64),
    roughness: f64,
    seed: u64,
    long: &'static str,
) -> Result<MultiPolygon, ToolError> {
    let by = roughness * ROUGHEST * radius;
    let edge = RoughEdge { out: by, inward: by.min(DEEPEST * reach), notch: NOTCH * radius, beyond: reach - radius, seed };
    rough_edge(area, &edge, &map.meta().limits, &budget()).map_err(|e| match e {
        WorldgenError::TooDetailed { .. } => ToolError::Failed(Message::new(long)),
        e => failed(&e),
    })
}

/// A stroke as it is painted: its path, brush and edge. `surface.paint`'s too.
pub(crate) struct Brushed {
    /// Its path on the grid, thinned.
    pub(crate) steps: Vec<GridPoint>,
    /// The brush's radius, in quanta.
    pub(crate) radius: f64,
    /// How wide what it paints fades, in quanta; 0 for an eraser.
    pub(crate) softness: u32,
    pub(crate) roughness: f64,
    seed: u64,
}

/// What a stroke is asked for: its samples, and the brush in map units.
pub(crate) struct Asked<'a> {
    pub(crate) device: DeviceParam,
    pub(crate) samples: &'a [SampleParam],
    pub(crate) default_scale: Option<f64>,
    pub(crate) radius: f64,
    pub(crate) softness: f64,
    pub(crate) roughness: Option<f64>,
    pub(crate) seed: Option<u64>,
}

impl Brushed {
    fn of(map: &Map, p: &PaintBiome) -> Result<Brushed, ToolError> {
        let softness = if p.erase { 0.0 } else { p.softness.unwrap_or(p.radius / 2.0) };
        let (radius, roughness, seed) = (p.radius, p.roughness, p.seed);
        Brushed::along(map, &Asked { device: p.device, samples: &p.samples, default_scale: p.default_scale, radius, softness, roughness, seed })
    }

    /// Its softness held to the brush's radius.
    pub(crate) fn along(map: &Map, p: &Asked<'_>) -> Result<Brushed, ToolError> {
        let q = QUANTA_PER_MU as f64;
        let radius = p.radius * q;
        let steps = thinned(&hand_path(map, p.device, p.samples, p.default_scale)?, radius / 4.0);
        if steps.is_empty() {
            return Err(ToolError::Failed(Message::new("The stroke has no length, so nothing was painted.")));
        }
        let softness = (p.softness.min(p.radius) * q).round().min(f64::from(MAX_SOFTNESS));
        Ok(Brushed { steps, radius, softness: softness as u32, roughness: p.roughness.unwrap_or(0.0), seed: p.seed.unwrap_or(map.meta().seed.0) })
    }

    /// What it covers swept `reach` quanta wide on each side, its edge as rough as asked.
    pub(crate) fn area(&self, cancel: &CancelToken, map: &Map, reach: f64, to_limits: bool) -> Result<MultiPolygon, ToolError> {
        roughened(cancel, map, swept(cancel, map, &self.steps, reach, to_limits)?, reach, self.radius, self.roughness, self.seed)
    }

    /// The core of what it paints: half strength on the brush's edge, so it ends half the fade inside it.
    pub(crate) fn core(&self, cancel: &CancelToken, map: &Map) -> Result<MultiPolygon, ToolError> {
        self.area(cancel, map, self.radius - f64::from(self.softness) / 2.0, false)
    }
}

/// The area `p` paints in full colour on `map`, before what it is joined to or cuts, or for an eraser what it clears of
/// a biome with a hard edge: what the editor shows under the pen is what the command keeps.
pub fn stroke_core(map: &Map, p: &PaintBiome, cancel: &CancelToken) -> Result<MultiPolygon, ToolError> {
    p.check()?;
    Brushed::of(map, p)?.core(cancel, map)
}

fn paint(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<PaintBiome>(params)?;
    tx.call_it(if p.erase { ERASED } else { PAINTED })?;
    let map = tx.map()?.clone();
    if map.layer(CoreKind::WorldLand).is_none() {
        return Err(ToolError::Failed(Message::new("{kind} maps have no biomes.").with("kind", lit(map.kind().english()))));
    }
    let brushed = Brushed::of(&map, &p)?;
    let Brushed { ref steps, radius, softness, roughness, .. } = brushed;
    let found = biomes(&map);
    let limits = map.meta().limits;
    let run = |a: &MultiPolygon, b: &MultiPolygon, op| boolean(a, b, op, &limits, &budget()).map_err(|e| failed(&e));
    // What is painted: its colour, name and layer, and the biome it is added to.
    let painting = match &p.colour {
        Some(c) => {
            let (role, name) = colour(c)?;
            let layer = target_layer(&map, CoreKind::WorldLand, p.layer)?;
            if !map.layer(CoreKind::WorldLand).is_some_and(|c| c.node(layer).is_some_and(|n| shown(c, n))) {
                return Err(ToolError::Failed(
                    Message::new("Layer {layer} is hidden, so what is painted there would not show. Show it, or choose another layer.")
                        .with("layer", lit(layer.0.raw().to_string())),
                ));
            }
            let target = found.iter().rposition(|f| f.layer == layer && f.shown && !f.locked && f.biome.colour == role && f.biome.softness == softness);
            Some((role, name, layer, target))
        }
        None => None,
    };
    // Erasing in one layer, if it is named: a locked one is refused, as painting there is.
    let only = p.layer.filter(|_| p.erase).map(|raw| target_layer(&map, CoreKind::WorldLand, Some(raw))).transpose()?;
    let rank = |layer: LayerId| map.layer(CoreKind::WorldLand).and_then(|c| c.nodes.iter().position(|n| n.id == layer));
    let covers = |i: usize, f: &Found<'_>| match &painting {
        None => only.is_none_or(|layer| f.layer == layer),
        // A new biome goes on top of its layer, so only later layers' are above it.
        Some((role, _, layer, target)) => f.biome.colour != *role && target.map_or_else(|| rank(f.layer) > rank(*layer), |t| i > t),
    };
    // What is cut from the biomes above the target (or all, erasing), and what that frees.
    let mut changed: Vec<(ObjectId, Option<ObjectContent>)> = Vec::new();
    let mut freed: Vec<MultiPolygon> = Vec::new();
    let mut locked = 0u64;
    let mut sweeps: Vec<(u32, MultiPolygon)> = Vec::new();
    for (i, f) in found.iter().enumerate() {
        if tx.cancel().is_cancelled() {
            return Err(ToolError::Cancelled);
        }
        if !f.shown || !covers(i, f) {
            continue;
        }
        // Only a biome the stroke can reach has a sweep made for it.
        let reach = (cut_radius(radius, f.biome.softness) + roughness * ROUGHEST * radius).ceil() as i64 + 1;
        if !f.biome.area.bounds().is_some_and(|b| near(b, steps, reach)) {
            continue;
        }
        if !sweeps.iter().any(|(s, _)| *s == f.biome.softness) {
            if sweeps.len() >= SWEEPS {
                sweeps.remove(0);
            }
            sweeps.push((f.biome.softness, brushed.area(tx.cancel(), &map, cut_radius(radius, f.biome.softness), true)?));
        }
        let Some((_, sweep)) = sweeps.iter().find(|(s, _)| *s == f.biome.softness) else { continue };
        let meets = run(&f.biome.area, sweep, BoolOp::Intersection)?;
        if meets.is_empty() {
            continue;
        }
        if f.locked {
            locked += 1;
            continue;
        }
        let area = run(&f.biome.area, sweep, BoolOp::Difference)?;
        if vertices(&area) > MAX_BIOME_VERTICES {
            return Err(too_many(f.id));
        }
        freed.push(meets);
        let content = (!area.is_empty()).then(|| ObjectContent { payload: Payload::Biome(Biome { area, ..f.biome.clone() }), ..f.content.clone() });
        changed.push((f.id, content));
    }
    let cut = changed.len();
    let removed = changed.iter().filter(|(_, c)| c.is_none()).count();
    let mut insert = None;
    let mut target_id = None;
    if let Some((role, name, layer, target)) = painting {
        let mut stroke = brushed.core(tx.cancel(), &map)?;
        for under in &freed {
            stroke = run(&stroke, under, BoolOp::Union)?;
        }
        let grown = match target.and_then(|t| found.get(t)) {
            Some(t) => Some((t, run(&t.biome.area, &stroke, BoolOp::Union)?)).filter(|(_, area)| vertices(area) <= MAX_BIOME_VERTICES),
            None => None,
        };
        match grown {
            Some((t, area)) => {
                target_id = Some(t.id);
                if area != t.biome.area {
                    changed.push((t.id, Some(ObjectContent { payload: Payload::Biome(Biome { area, ..t.biome.clone() }), ..t.content.clone() })));
                }
            }
            None => {
                let biome = Biome { colour: role, softness, area: stroke };
                biome.validate().map_err(|e| failed(&e))?;
                insert = Some((layer, ObjectContent::new(name, Payload::Biome(biome))));
            }
        }
    }
    if changed.is_empty() && insert.is_none() {
        let mut outcome = Outcome::value(json!({ "object": target_id.map(ObjectId::raw), "cut": 0, "removed": 0, "locked": locked }));
        outcome.notices.push(if locked > 0 {
            locked_notice(locked)
        } else {
            Message::new("Nothing changed: no biome lies there to erase, or it is painted so already.")
        });
        return Ok(outcome);
    }
    let mut patches: Vec<Patch> = changed
        .into_iter()
        .map(|(id, content)| match content {
            Some(content) => Patch::ObjectReplace { id, content },
            None => Patch::ObjectRemove { id },
        })
        .collect();
    if let Some((layer, content)) = insert {
        let id = tx.allocate()?;
        target_id = Some(id);
        patches.push(Patch::ObjectInsert { core: CoreKind::WorldLand, layer: Some(layer), id, content });
        tx.report_id("object", id)?;
    }
    let mut cost = EditCost::new();
    for patch in &patches {
        cost.add(patch).check(tx.edit_limit())?;
    }
    for patch in patches {
        tx.apply(patch)?;
    }
    let mut outcome = Outcome::value(json!({ "object": target_id.map(ObjectId::raw), "cut": cut, "removed": removed, "locked": locked }));
    if locked > 0 {
        outcome.notices.push(locked_notice(locked));
    }
    Ok(outcome)
}

fn locked_notice(n: u64) -> Message {
    Message::plural("{n} locked biome under the stroke was left as it is.", "{n} locked biomes under the stroke were left as they are.", n)
}
