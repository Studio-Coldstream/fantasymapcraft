//! `object.erase` and `object.erase_preview`: symbols rubbed out along a brush's stroke.
//!
//! The brush is a circle drawn along a path. It takes the placed symbols of **one** user layer whose foot (the point they stand
//! on) lies in what the circle passes over, and of the kinds named. What is locked or hidden stays, and is counted; nothing of
//! another layer is ever taken. A symbol goes as [`crate::object`] deletes it: one of a fill leaves its place empty (a
//! tombstone), so it stays gone when the fill is arranged again. However many go, it is one undo step.
//!
//! Between a preview and the stroke the map may change under it. With `only` it takes those named and no others, so what was shown
//! is what goes; one of them that is no longer there stays, and is counted (`missed`).

use std::collections::BTreeSet;

use fantasymapcraft_base::{Message, ObjectId, QUANTA_PER_MU, units::Mu};
use fantasymapcraft_doc::{CoreKind, CoreLayer, LabelAnchor, LayerId, LayerNode, Map, MapKind, Payload};
use fantasymapcraft_engine::tool::{Area, Effects, ModeSet, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use fantasymapcraft_engine::{Authority, Key, Keys, ReadWriteSet, ToolError, Tx};
use fantasymapcraft_geom::GridPoint;
use fantasymapcraft_pack::SlotId;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::object::{MAX_CLEARED, fill_hidden, fill_owner, id, is_tombstone};

/// The most points of a stroke: as many as a spray has samples.
pub const MAX_POINTS: usize = crate::scatter::MAX_SAMPLES;
/// The widest brush, in map units across half of it.
pub const MAX_RADIUS: f64 = 4096.0;
/// The most kinds one stroke names.
pub const MAX_KINDS: usize = 64;

/// The most symbols it is kept to: more than one stroke may take, so that a preview's answer, however long, is one the stroke
/// answers itself.
pub const MAX_ONLY: usize = 1 << 16;

/// A stroke of [`MAX_POINTS`] points and the ids it is kept to, written out.
const LIMITS: ParamLimits = ParamLimits { max_bytes: 4 << 20, max_depth: 8 };

pub const SPECS: &[ToolSpec] = &[
    ToolSpec {
        id: "object.erase",
        title: "Erase symbols",
        summary: "Rubs out the placed symbols a round brush passes over: those of one user layer (the one new terrain goes into, unless `layer` names another) that stand, by the foot, inside the circle anywhere along `path`, and are of the kinds in `slots`, or of any kind with `every_kind`. Locked and hidden symbols stay and are counted; roads, rivers and names are never taken, and `lines` and `names` count those passed over. A symbol of a fill leaves its place empty, as one deleted with object.delete does. One undo step, however many go; object.erase_preview says what would go, and `only` keeps the stroke to that whatever was put there since.",
        beginner: "Take away the mountains or trees a brush passes over.",
        area: Area::Object,
        modes: ModeSet::ALL,
        effects: Effects::EDITS.union(Effects::DESTRUCTIVE),
        params: Params::of::<Erase>(),
        limits: LIMITS,
        status: Status::Ready,
        deps: erase_deps,
        run: erase,
    },
    ToolSpec {
        id: "object.erase_preview",
        title: "Preview erasing symbols",
        summary: "Says what object.erase would take away with the same parameters, without changing the map: the symbols by id, and how many stay under the brush because they are locked, hidden or of another kind, with the roads and rivers (`lines`) and `names` it passes over.",
        beginner: "See which symbols a brush would take away.",
        area: Area::Object,
        modes: ModeSet::ALL,
        effects: Effects::READ_ONLY,
        params: Params::of::<Erase>(),
        limits: LIMITS,
        status: Status::Ready,
        deps: ReadWriteSet::reads_map,
        run: preview,
    },
];

/// The parameters of both.
#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Erase {
    /// The way the middle of the brush goes, 1 to 16,384 points in map units: one is a click.
    #[schemars(length(min = 1, max = MAX_POINTS))]
    pub path: Vec<[f64; 2]>,
    /// Half the brush's width, in map units, above 0 and at most 4096.
    pub radius: f64,
    /// The kinds to take, 1 to 64 slots as symbol.list names them (`terrain.mountain`). Give this or `every_kind`.
    #[serde(default)]
    pub slots: Option<Vec<String>>,
    /// Takes symbols of every kind.
    #[serde(default)]
    pub every_kind: bool,
    /// The user layer to take them from; the one new terrain (a World map), ground (City) or props (Battle) go into when left out;
    /// where all `slots` are settlements or bridges of a World map its Places layer, and on a Battle map that of its Trees or Terrain layer where `slots` names a tree, or else rocks or reeds of the ground.
    #[serde(default)]
    pub layer: Option<u64>,
    /// Of what stands under the brush only these, 1 to 65,536 symbols, as object.erase_preview named them (`would_erase`): what was put there since
    /// stays. `missed` counts those of them that no longer stand there.
    #[serde(default)]
    #[schemars(length(min = 1, max = MAX_ONLY))]
    pub only: Option<Vec<u64>>,
}

impl ParamType for Erase {
    fn check(&self) -> Result<(), ToolError> {
        if !(1..=MAX_POINTS).contains(&self.path.len()) {
            return Err(fantasymapcraft_engine::invalid!("path", "must hold 1 to 16384 points"));
        }
        if self.path.iter().flatten().any(|v| !v.is_finite()) {
            return Err(fantasymapcraft_engine::invalid!("path", "must be finite"));
        }
        if !(self.radius > 0.0 && self.radius <= MAX_RADIUS) {
            return Err(fantasymapcraft_engine::invalid!("radius", "must be above 0 and at most 4096 map units"));
        }
        match (&self.slots, self.every_kind) {
            (Some(slots), false) => {
                if !(1..=MAX_KINDS).contains(&slots.len()) {
                    return Err(fantasymapcraft_engine::invalid!("slots", "must name 1 to 64 kinds"));
                }
                kinds(slots)?;
            }
            (None, true) => {}
            _ => return Err(fantasymapcraft_engine::invalid!("slots", "or `every_kind` must be given, one of them")),
        }
        if self.only.as_ref().is_some_and(|ids| !(1..=MAX_ONLY).contains(&ids.len())) {
            return Err(fantasymapcraft_engine::invalid!("only", "must name 1 to 65536 symbols"));
        }
        self.only.iter().flatten().chain(&self.layer).try_for_each(|raw| id(*raw).map(drop))
    }
}

fn kinds(slots: &[String]) -> Result<BTreeSet<SlotId>, ToolError> {
    slots.iter().map(|s| SlotId::new(s).map_err(|_| fantasymapcraft_engine::invalid!("slots", "must name slots, such as terrain.mountain"))).collect()
}

/// The layer `p` takes from.
fn layer_of<'a>(map: &'a Map, p: &Erase) -> Result<(&'a CoreLayer, &'a LayerNode), ToolError> {
    let found = match p.layer {
        Some(raw) => {
            let layer = LayerId(id(raw)?);
            map.layers().iter().find_map(|c| c.node(layer).map(|n| (c, n)))
        }
        None => {
            let core = match map.kind() {
                // The layer its kinds go to, where that is one: settlements are in Places.
                MapKind::World => {
                    let mut homes = p.slots.iter().flatten().map(|slot| crate::symbol::core_for(MapKind::World, slot));
                    homes.next().filter(|first| homes.all(|c| c == *first)).unwrap_or(CoreKind::WorldTerrain)
                }
                MapKind::City => CoreKind::CityGround,
                // The layer its kinds go to.
                MapKind::Battle => crate::symbol::core_of_mix(MapKind::Battle, p.slots.iter().flatten().map(String::as_str)),
            };
            map.layer(core).and_then(|c| c.node(c.insert_into).map(|n| (c, n)))
        }
    };
    found.ok_or(fantasymapcraft_engine::invalid!("layer", "is not in this map"))
}

/// What a circle along a path passes over.
struct Swept {
    /// The path in pieces of a few steps, each with the box all of it lies in, the circle included.
    pieces: Vec<(Vec<[f64; 2]>, [f64; 4])>,
    radius: f64,
}

impl Swept {
    fn new(path: &[[f64; 2]], radius: f64) -> Swept {
        const STEPS: usize = 32;
        let piece = |points: &[[f64; 2]]| {
            let all = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
            let b = points.iter().fold(all, |b, p| [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])]);
            (points.to_vec(), [b[0] - radius, b[1] - radius, b[2] + radius, b[3] + radius])
        };
        // Each piece begins where the one before it ends.
        let starts = (0..path.len().saturating_sub(1).max(1)).step_by(STEPS);
        Swept { pieces: starts.map(|from| piece(&path[from..path.len().min(from + STEPS + 1)])).collect(), radius }
    }

    fn over(&self, p: GridPoint) -> bool {
        let q = QUANTA_PER_MU as f64;
        let p = [p.x as f64 / q, p.y as f64 / q];
        let near = |a: [f64; 2], b: [f64; 2]| {
            let (along, to) = ([b[0] - a[0], b[1] - a[1]], [p[0] - a[0], p[1] - a[1]]);
            let long = along[0] * along[0] + along[1] * along[1];
            let t = if long > 0.0 { ((to[0] * along[0] + to[1] * along[1]) / long).clamp(0.0, 1.0) } else { 0.0 };
            let off = [to[0] - t * along[0], to[1] - t * along[1]];
            off[0] * off[0] + off[1] * off[1] <= self.radius * self.radius
        };
        self.pieces.iter().filter(|(_, b)| b[0] <= p[0] && p[0] <= b[2] && b[1] <= p[1] && p[1] <= b[3]).any(|(points, _)| match points.as_slice() {
            [only] => near(*only, *only),
            points => points.windows(2).any(|w| near(w[0], w[1])),
        })
    }
}

/// What is under a stroke.
#[derive(Default)]
struct Under {
    /// What goes, by id.
    taken: Vec<u64>,
    /// How many stay as they are locked, hidden, or of another kind.
    locked: u64,
    hidden: u64,
    other: u64,
    /// The roads and rivers, and the names, of any layer shown that the stroke passes over: it never takes them.
    lines: u64,
    names: u64,
    /// How many of those it is kept to do not stand there.
    missed: u64,
}

fn under(tx: &Tx<'_>, p: &Erase) -> Result<Under, ToolError> {
    for [x, y] in &p.path {
        GridPoint::from_mu(Mu(*x), Mu(*y)).map_err(|e| ToolError::from_explain(&e))?;
    }
    let map = tx.map()?;
    let (core, node) = layer_of(map, p)?;
    let refused = |text: &'static str| Err(ToolError::Failed(Message::new(text).with("layer", node.name.clone())));
    if core.is_locked(node.id) {
        return refused("The layer {layer} is locked: nothing is erased there.");
    }
    if !crate::interact::select::shown(core, node) {
        return refused("The layer {layer} is hidden: nothing is erased there.");
    }
    let named = p.slots.as_deref().map(kinds).transpose()?;
    let swept = Swept::new(&p.path, p.radius);
    let mut out = Under::default();
    let mut only: Option<BTreeSet<u64>> = p.only.as_ref().map(|ids| ids.iter().copied().collect());
    for (n, object) in node.objects().iter().filter_map(|&o| map.object(o)).enumerate() {
        if n % 256 == 0 && tx.cancel().is_cancelled() {
            return Err(ToolError::Cancelled);
        }
        let Payload::Instance { choice, xform, .. } = object.payload() else { continue };
        if is_tombstone(object) || !swept.over(xform.point()) {
            continue;
        }
        if only.as_mut().is_some_and(|only| !only.remove(&object.id().raw())) {
            continue;
        }
        let owner = fill_owner(map, object).and_then(|f| map.object(f));
        // A symbol whose drawing no loaded pack has is of no kind that can be named.
        let of_kind = named.as_ref().is_none_or(|k| crate::symbol::slot_of_choice(tx.packs(), choice).is_ok_and(|slot| k.contains(&slot)));
        if !of_kind {
            out.other += 1;
        } else if fill_hidden(map, object) {
            out.hidden += 1;
        } else if object.locked() || owner.is_some_and(|f| f.locked()) {
            out.locked += 1;
        } else {
            out.taken.push(object.id().raw());
        }
    }
    if out.taken.len() > MAX_CLEARED {
        return Err(ToolError::Failed(
            Message::new("{count} symbols are under this stroke, more than one stroke takes away ({max}): erase them in shorter strokes.")
                .with("count", out.taken.len().to_string())
                .with("max", MAX_CLEARED.to_string()),
        ));
    }
    out.missed = only.map_or(0, |left| left.len() as u64);
    (out.lines, out.names) = passed(map, &swept);
    Ok(out)
}

/// How many roads and rivers, and how many names, a stroke passes over in the layers shown: a line by its steps, joined straight, a
/// name by the points it was put at.
fn passed(map: &Map, swept: &Swept) -> (u64, u64) {
    let (mut lines, mut names) = (0, 0);
    let along = |steps: &[GridPoint]| {
        steps.windows(2).any(|w| {
            let (dx, dy) = ((w[1].x - w[0].x) as f64, (w[1].y - w[0].y) as f64);
            // Near enough together that none of the way between is missed.
            let pieces = ((dx * dx + dy * dy).sqrt() / (swept.radius * QUANTA_PER_MU as f64)).ceil().clamp(1.0, 4096.0) as i64;
            (0..=pieces).any(|i| swept.over(GridPoint::new(w[0].x + (w[1].x - w[0].x) * i / pieces, w[0].y + (w[1].y - w[0].y) * i / pieces)))
        })
    };
    for core in map.layers() {
        for node in core.nodes.iter().filter(|n| crate::interact::select::shown(core, n)) {
            for object in node.objects().iter().filter_map(|&id| map.object(id)) {
                match object.payload() {
                    Payload::Line(line) => lines += u64::from(along(&line.steps)),
                    Payload::Label(label) => {
                        names += u64::from(match &label.anchor {
                            LabelAnchor::Point(p) => swept.over(*p),
                            LabelAnchor::Curve(points) => along(points),
                        });
                    }
                    _ => {}
                }
            }
        }
    }
    (lines, names)
}

/// `outcome` with what `u` counts, and what is worth saying of it.
fn told(mut outcome: Outcome, u: &Under) -> Outcome {
    if let Some(value) = outcome.value.as_object_mut() {
        for (name, n) in [
            ("count", u.taken.len() as u64),
            ("locked", u.locked),
            ("hidden", u.hidden),
            ("other_kinds", u.other),
            ("lines", u.lines),
            ("names", u.names),
            ("missed", u.missed),
        ] {
            value.insert(name.into(), json!(n));
        }
    }
    if u.missed > 0 {
        outcome.notices.push(Message::plural(
            "{n} of the symbols named no longer stands under the brush, so it stays.",
            "{n} of the symbols named no longer stand under the brush, so they stay.",
            u.missed,
        ));
    }
    for (one, many, n) in [
        ("{n} locked symbol under the brush stays.", "{n} locked symbols under the brush stay.", u.locked),
        ("{n} hidden symbol under the brush stays.", "{n} hidden symbols under the brush stay.", u.hidden),
    ] {
        if n > 0 {
            outcome.notices.push(Message::plural(one, many, n));
        }
    }
    outcome
}

fn erase(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let found = under(tx, &parse_params::<Erase>(params)?)?;
    let gone = if found.taken.is_empty() { Outcome::value(json!({})) } else { crate::object::remove(tx, &found.taken)? };
    let mut outcome = Outcome::value(json!({ "erased": found.taken, "tombstoned": gone.value["tombstoned"].as_array().map_or(0, Vec::len) }));
    outcome.notices = gone.notices;
    Ok(told(outcome, &found))
}

fn preview(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let found = under(tx, &parse_params::<Erase>(params)?)?;
    Ok(told(Outcome::value(json!({ "would_erase": found.taken })), &found))
}

/// Every symbol of the layer under the brush, whatever its kind: the packs that tell kinds apart are not at hand here.
fn erase_deps(params: &Value, map: Option<&Map>) -> ReadWriteSet {
    let mut keys = Keys::NONE;
    if let (Ok(p), Some(map)) = (parse_params::<Erase>(params), map)
        && let Ok((core, node)) = layer_of(map, &p)
    {
        keys.insert(Key::Core(core.kind));
        let swept = Swept::new(&p.path, p.radius);
        for object in node.objects().iter().filter_map(|&o: &ObjectId| map.object(o)) {
            if let Payload::Instance { xform, area, .. } = object.payload()
                && swept.over(xform.point())
            {
                keys.insert(Key::Object(object.id()));
                keys.extend(&Keys::of(area.iter().map(|(owner, _)| Key::Object(*owner))));
            }
        }
    }
    ReadWriteSet::edits(keys, 0)
}
