//! `brush.stroke`: one brush stroke, as the GUI seals it at pen-up and as the CLI and MCP send it
//! whole (CONCEPT §2.11; architecture §3.6). See [`crate::stroke`] for the transaction, the ribbon
//! and the stored result.
//!
//! **The envelope.** `{ target | new: { kind, core, layer? }, brush: { id, version }, mode, input:
//! { device, samples: [{ t_ms, x, y, scale?, pressure?, tilt?, twist? }] }, default_scale?, seed?,
//! preview_token? }`: positions in map units with `y` down, `scale` in map units per screen pixel
//! at that sample, `default_scale` used for a sample without one (there is no brush default: a
//! sample with neither is refused). `preview_token` is what `brush.preview` gave for this same
//! stroke in this session: the stroke takes its seed and is refused with `base_changed` when what
//! the preview read has changed, at admission, on a rebase and again when it enters `Committing`
//! ([`token`]); a token the session does not keep is refused with `unknown_preview`.
//!
//! **`brush.preview`** takes the same parameters, without a token, and stages the stroke against
//! the newest view as the next transaction would (its ids and seed), changing nothing: it returns
//! what `brush.stroke` would (`stroke`, `ids`, the resolved `seed`, `base_view`, `changes`, `bounds`,
//! …) and its `preview_token`. No image of the stroke yet: it says so with each result.
//!
//! **Bounded before any work (G2).** The text's length and nesting before it is parsed; the sample
//! count (1 to [`STROKE_SAMPLE_LIMIT`], so a complete input is one stroke) by the schema before
//! serde reads the samples; then every value finite and in range, every position on the map, times
//! never going back, scales within the Hand's range, all before the Hand runs.
//!
//! **The result**: `stroke` (the ribbon's id), `ids.object`, the resolved `seed`, `hand_version`,
//! `algorithms` (the Hand's and `brush`'s versions), `base_view` (the view it was computed on),
//! `changes`, `parts`, `knots`, `bounds` of its body, and `warnings`.

use fantasymapcraft_base::{Message, Sample, Seed, Tilt, Tool};
use fantasymapcraft_brush_model::ribbon::MAX_ROUGHNESS;
use fantasymapcraft_brush_model::{BrushId, BrushRef, Device, Mode};
use fantasymapcraft_doc::{CoreKind, Map, PaintedKind};
use fantasymapcraft_stroke::{MAX_SCALE, MIN_SCALE};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use super::layer_id;
use crate::error::ToolError;
use crate::stroke::{Eval, STROKE_SAMPLE_LIMIT, StrokeJob, StrokeStart, StrokeTarget, condition};
use crate::tool::{Area, Effects, ModeSet, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use crate::tx::{Authority, Key, Keys, ReadWriteSet, Tx, core_of_object};

pub(crate) mod token;

pub use token::MAX_PREVIEWS;

/// The command's id.
pub const STROKE: &str = "brush.stroke";
/// The preview's id.
pub const PREVIEW: &str = "brush.preview";

/// What every preview says (AGENTS.md rule 15).
pub const NO_IMAGE: &str = "This preview has no image of the stroke yet: it lists what the stroke would change.";

pub const SPECS: &[ToolSpec] = &[
    ToolSpec {
        id: STROKE,
        title: "Brush stroke",
        summary: "Paints one brush stroke (brush.list names the brushes) from timestamped samples onto a mark group or land, new or existing: the samples are conditioned by the brush's hand into a ribbon, stored as one undo step.",
        beginner: "Draw a stroke with a brush.",
        area: Area::Brush,
        modes: ModeSet::ALL,
        effects: Effects::EDITS,
        params: Params::of::<StrokeParams>(),
        // The largest parameters any command takes: about 80,000 samples written out in full.
        limits: ParamLimits { max_bytes: crate::tool::MAX_PARAM_BYTES, max_depth: 5 },
        status: Status::Ready,
        deps: stroke_deps,
        run: stroke,
    },
    ToolSpec {
        id: PREVIEW,
        title: "Brush preview",
        summary: "Shows what one brush stroke would change, without changing the map: its ids, resolved seed, changes and bounds, and a preview token. brush.stroke sent with that token commits exactly this result, or is refused with base_changed when what the preview read has changed.",
        beginner: "See what a stroke would do before making it.",
        area: Area::Brush,
        modes: ModeSet::ALL,
        effects: Effects::READ_ONLY,
        params: Params::of::<StrokeParams>(),
        limits: ParamLimits { max_bytes: crate::tool::MAX_PARAM_BYTES, max_depth: 5 },
        status: Status::Ready,
        deps: preview_deps,
        run: preview,
    },
    ToolSpec {
        id: "brush.list",
        title: "Brushes",
        summary: "Lists the brushes the loaded packs have, by id and version as brush.stroke takes them, each with its name, its pack and its `kind`: `region` brushes paint land (a new object of kind `region`), `mark` brushes paint ink and hatching (a new object of kind `mark_group`). `usable` is false for one brush.stroke would refuse because packs define it differently.",
        beginner: "See which brushes there are.",
        area: Area::Brush,
        modes: ModeSet::ALL,
        effects: Effects::READ_ONLY,
        params: Params::of::<ListBrushes>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: ReadWriteSet::reads_map,
        run: list,
    },
];

/// `brush.list`'s parameters: none.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListBrushes {}

impl ParamType for ListBrushes {
    fn check(&self) -> Result<(), ToolError> {
        Ok(())
    }
}

fn list(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    parse_params::<ListBrushes>(params)?;
    let map = tx.map()?;
    let pinned = fantasymapcraft_derive::pinned_packs(map);
    let mut seen = std::collections::BTreeSet::new();
    let mut brushes = Vec::new();
    for pack in tx.packs() {
        for recipe in pack.brushes() {
            let brush = BrushRef { id: recipe.id.clone(), version: recipe.version };
            if !seen.insert((brush.id.as_str().to_owned(), brush.version)) {
                continue;
            }
            // As brush.stroke takes it: a pack the map pins comes before one loaded earlier.
            let taken = fantasymapcraft_pack::resolve_brush_source(&pinned, tx.packs(), &brush).ok();
            let usable = taken.is_some();
            let (recipe, pack) = taken.unwrap_or((recipe, pack));
            if crate::looks::left_behind(map, pack.manifest().id.as_str()) {
                continue;
            }
            brushes.push(json!({
                "id": brush.id.as_str(),
                "version": brush.version,
                "name": recipe.name,
                "kind": recipe.kind,
                "pack": pack.manifest().id.as_str(),
                "usable": usable,
            }));
        }
    }
    Ok(Outcome::value(json!({ "brushes": brushes })))
}

/// `brush.stroke`'s spec.
pub(crate) fn stroke_spec() -> ToolSpec {
    SPECS[0]
}

/// The kind of a new painted object: a group of painted marks (ink, hatching), or a painted
/// region (land).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NewKind {
    MarkGroup,
    Region,
}

/// Where a new painted object goes.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NewObject {
    /// Kind of painted object: mark_group or region.
    pub kind: NewKind,
    /// A core layer id that takes the kind, such as `world.land`.
    #[schemars(length(min = 1, max = 64))]
    pub core: String,
    /// The user layer to put it in; the one the core layer adds to when left out.
    #[serde(default)]
    pub layer: Option<u64>,
}

/// The brush, as a pack names it.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BrushParam {
    /// Brush ID from brush-list.
    #[schemars(length(min = 1, max = 64))]
    pub id: String,
    /// Brush recipe version from brush-list.
    pub version: u32,
}

/// Whether the stroke adds or removes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ModeParam {
    Add,
    Remove,
}

/// What drew the samples; `synthetic` is an agent or a generated path (no filtering, pressure as
/// given).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DeviceParam {
    Pen,
    Mouse,
    Touch,
    Synthetic,
}

/// One sample, in map units with `y` down.
#[derive(Clone, Copy, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SampleParam {
    /// Milliseconds; never earlier than the sample before. A `synthetic` path may leave it out of every sample: it is
    /// then drawn at one pace.
    #[serde(default)]
    pub t_ms: Option<f64>,
    /// Horizontal coordinate in map units, positive right.
    pub x: f64,
    /// Vertical coordinate in map units, positive down.
    pub y: f64,
    /// Map units per screen pixel at this sample; `default_scale` when left out.
    #[serde(default)]
    pub scale: Option<f64>,
    /// 0 to 1, where the device reports it.
    #[serde(default)]
    pub pressure: Option<f32>,
    /// Tilt from vertical in turns, −0.25 to 0.25 each.
    #[serde(default)]
    pub tilt: Option<[f32; 2]>,
    /// Rotation about the pen's axis in turns, 0 up to 1.
    #[serde(default)]
    pub twist: Option<f32>,
}

/// How far a path without times goes in a millisecond, in screen pixels: a hand's unhurried pace.
const PACE: f64 = 1.0;

/// Whether a path is without times: every one of `times` left out. Refused, naming `field`, when only some are, or when
/// the path was drawn by a hand (not `synthetic`), whose times say how fast.
pub fn paced(times: impl Iterator<Item = Option<f64>>, synthetic: bool, field: &'static str) -> Result<bool, ToolError> {
    let (mut given, mut missing) = (false, false);
    times.for_each(|t| if t.is_some() { given = true } else { missing = true });
    match (given, missing) {
        (true, true) => Err(crate::invalid!(field, "must all have a `t_ms`, or none")),
        (false, true) if !synthetic => Err(crate::invalid!(field, "need a `t_ms` each: only a `synthetic` path may leave it out")),
        (_, missing) => Ok(missing),
    }
}

/// The times of a path's samples, each with its place and scale: as given, else at one pace ([`PACE`]) along it, each at
/// least a millisecond after the one before.
pub fn times(samples: impl Iterator<Item = (Option<f64>, [f64; 2], f64)>) -> Vec<f64> {
    let mut before: Option<([f64; 2], f64)> = None;
    samples
        .map(|(given, [x, y], scale)| {
            let paced = before.map_or(0.0, |([px, py], t)| t + (((x - px) * (x - px) + (y - py) * (y - py)).sqrt() / (scale * PACE)).max(1.0));
            let t = given.unwrap_or(paced);
            before = Some(([x, y], t));
            t
        })
        .collect()
}

/// The stroke's input.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InputParam {
    /// Input device; use synthetic for an agent-generated path.
    pub device: DeviceParam,
    /// 1 to 131,071 samples.
    #[schemars(length(min = 1, max = 131071))]
    pub samples: Vec<SampleParam>,
}

/// `brush.stroke`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StrokeParams {
    /// An existing painted object to paint on; or give `new`.
    #[serde(default)]
    pub target: Option<u64>,
    /// With `mode` remove and land as the `target`: takes away from every other piece of land in its core layer that the stroke
    /// crosses too, as the editor's Eraser does, all as one undo step. What is locked or hidden stays, and the result says so.
    #[serde(default)]
    pub through: bool,
    /// With `through`: only from the land in the user layer the `target` lies in; other layers stay, whatever is there.
    #[serde(default)]
    pub within_layer: bool,
    /// A new painted object to paint; or give `target`.
    #[serde(default)]
    pub new: Option<NewObject>,
    /// Brush ID and recipe version from brush-list.
    pub brush: BrushParam,
    /// Add paint or remove it: add or remove.
    pub mode: ModeParam,
    /// Input device and samples in path order, with coordinates in map units.
    pub input: InputParam,
    /// The scale of samples that give none, in map units per screen pixel.
    #[serde(default)]
    pub default_scale: Option<f64>,
    /// The stroke's seed; the transaction's when left out (and returned).
    #[serde(default)]
    pub seed: Option<u64>,
    /// How strong the brush's rough edge is: 0 smooth, 1 as the brush has it (when left out), up to
    /// 4 for land, whose bays and headlands go deeper and sharper; up to 1 for other brushes.
    #[serde(default)]
    pub roughness: Option<f64>,
    /// The token `brush.preview` gave for this same stroke in this session: the stroke takes its
    /// seed, and is refused with `base_changed` if what the preview read has changed. The session
    /// resolves it at admission ([`token::Previews::resolve`]).
    #[serde(default)]
    #[schemars(length(min = 1, max = 256))]
    pub preview_token: Option<String>,
}

impl ParamType for StrokeParams {
    fn check(&self) -> Result<(), ToolError> {
        if self.target.is_some() == self.new.is_some() {
            return Err(crate::invalid!("target", "or `new` must be given, not both"));
        }
        if self.through && (self.target.is_none() || self.mode != ModeParam::Remove) {
            return Err(crate::invalid!("through", "is for a stroke that takes away (`mode` remove) from land"));
        }
        if self.within_layer && !self.through {
            return Err(crate::invalid!("within_layer", "goes with `through`"));
        }
        if self.target == Some(0) {
            return Err(crate::invalid!("target", "must be an object id, which is never 0"));
        }
        if let Some(n) = &self.new {
            CoreKind::from_id(&n.core).ok_or(crate::invalid!("new.core", "is not a core layer id (such as world.land)"))?;
            if n.layer == Some(0) {
                return Err(crate::invalid!("new.layer", "must be a layer id, which is never 0"));
            }
        }
        BrushId::new(self.brush.id.clone()).map_err(|_| crate::invalid!("brush.id", "must be 1 to 64 of a-z, 0-9, '.', '_' and '-'"))?;
        let n = u64::try_from(self.input.samples.len()).unwrap_or(u64::MAX);
        if !(1..=STROKE_SAMPLE_LIMIT).contains(&n) {
            return Err(crate::invalid!("input.samples", "must hold 1 to 131071 samples"));
        }
        if self.roughness.is_some_and(|r| !(0.0..=MAX_ROUGHNESS).contains(&r)) {
            return Err(crate::invalid!("roughness", "must be a finite number from 0 to 4"));
        }
        let scale = |s: f64| s.is_finite() && (MIN_SCALE..=MAX_SCALE).contains(&s);
        if self.default_scale.is_some_and(|s| !scale(s)) {
            return Err(crate::invalid!("default_scale", "must be a finite scale from 1e-6 to 1e6 map units per pixel"));
        }
        let synthetic = matches!(self.input.device, DeviceParam::Synthetic);
        let paced = paced(self.input.samples.iter().map(|s| s.t_ms), synthetic, "input.samples")?;
        let mut last = f64::NEG_INFINITY;
        for s in &self.input.samples {
            let resolved = s.scale.or(self.default_scale).ok_or(crate::invalid!("input.samples", "need a scale each, or a default_scale"))?;
            if !scale(resolved) {
                return Err(crate::invalid!("input.samples", "must have scales from 1e-6 to 1e6 map units per pixel"));
            }
            let t_ms = s.t_ms.filter(|_| !paced).unwrap_or(0.0);
            let sample = self.sample(s, t_ms, resolved);
            sample.check().map_err(|e| ToolError::from_explain(&e))?;
            if t_ms < last {
                return Err(crate::invalid!("input.samples", "must never go back in time"));
            }
            last = t_ms;
        }
        Ok(())
    }
}

impl StrokeParams {
    fn device(&self) -> Device {
        match self.input.device {
            DeviceParam::Pen => Device::Pen,
            DeviceParam::Mouse => Device::Mouse,
            DeviceParam::Touch => Device::Touch,
            DeviceParam::Synthetic => Device::Synthetic,
        }
    }

    /// `s` as the Hand takes it, with `scale`. The Hand reads the device from the stroke, not the
    /// sample's tool.
    fn sample(&self, s: &SampleParam, t_ms: f64, scale: f64) -> Sample {
        let tool = match self.input.device {
            DeviceParam::Mouse => Tool::Mouse,
            DeviceParam::Touch => Tool::Touch,
            DeviceParam::Pen | DeviceParam::Synthetic => Tool::Pen,
        };
        Sample { t_ms, x: s.x, y: s.y, scale, pressure: s.pressure, tilt: s.tilt.map(|[x, y]| Tilt { x, y }), twist: s.twist, tool }
    }

    fn samples(&self) -> Vec<Sample> {
        let scale = |s: &SampleParam| s.scale.or(self.default_scale).unwrap_or(1.0);
        let times = times(self.input.samples.iter().map(|s| (s.t_ms, [s.x, s.y], scale(s))));
        self.input.samples.iter().zip(times).map(|(s, t_ms)| self.sample(s, t_ms, scale(s))).collect()
    }

    fn start(&self) -> Result<StrokeStart, ToolError> {
        let target = match (self.target, &self.new) {
            (Some(raw), None) => {
                let id = fantasymapcraft_base::ObjectId::from_raw(raw).ok_or(crate::invalid!("target", "must be an object id, which is never 0"))?;
                match (self.through, self.within_layer) {
                    (true, true) => StrokeTarget::Within(id),
                    (true, false) => StrokeTarget::Through(id),
                    _ => StrokeTarget::Object(id),
                }
            }
            (None, Some(n)) => StrokeTarget::New {
                kind: match n.kind {
                    NewKind::MarkGroup => PaintedKind::MarkGroup,
                    NewKind::Region => PaintedKind::Region,
                },
                core: CoreKind::from_id(&n.core).ok_or(crate::invalid!("new.core", "is not a core layer id (such as world.land)"))?,
                layer: n.layer.map(|raw| layer_id("new.layer", raw)).transpose()?,
            },
            _ => return Err(crate::invalid!("target", "or `new` must be given, not both")),
        };
        let id = BrushId::new(self.brush.id.clone()).map_err(|e| ToolError::from_explain(&e))?;
        let mode = match self.mode {
            ModeParam::Add => Mode::Add,
            ModeParam::Remove => Mode::Remove,
        };
        Ok(StrokeStart {
            target,
            brush: BrushRef { id, version: self.brush.version },
            mode,
            device: self.device(),
            seed: self.seed.map(Seed),
            roughness: self.roughness,
        })
    }
}

/// A redrawn stroke's device and samples (`stroke.reshape`, P1b-T3), checked as `brush.stroke`
/// checks its input (counts, finite values in range, positions on the map, times never going
/// back, scales resolved and within the Hand's range), before the Hand runs.
pub(crate) fn checked_input(input: &InputParam, default_scale: Option<f64>) -> Result<(Device, Vec<Sample>), ToolError> {
    let p = StrokeParams {
        target: Some(1),
        through: false,
        within_layer: false,
        new: None,
        brush: BrushParam { id: "reshape".into(), version: 1 },
        mode: ModeParam::Add,
        input: input.clone(),
        default_scale,
        seed: None,
        roughness: None,
        preview_token: None,
    };
    p.check()?;
    Ok((p.device(), p.samples()))
}

/// The start, the samples (their scales resolved) and the default scale of `brush.stroke`'s
/// parameters: what a whole request's recovery envelope holds (`format::StrokeRecovery`).
pub(crate) fn recovery_input(params: &Value) -> Result<(StrokeStart, Vec<Sample>, Option<f64>), ToolError> {
    let p = parse_params::<StrokeParams>(params)?;
    Ok((p.start()?, p.samples(), p.default_scale))
}

/// The parameters of a stroke the session began (pen-down): what [`stroke_deps`] reads.
pub(crate) fn start_params(start: &StrokeStart) -> Value {
    match start.target {
        StrokeTarget::Object(id) => json!({ "target": id.raw() }),
        StrokeTarget::Through(id) => json!({ "target": id.raw(), "through": true }),
        StrokeTarget::Within(id) => json!({ "target": id.raw(), "through": true, "within_layer": true }),
        StrokeTarget::New { core, .. } => json!({ "new": { "core": core.id() } }),
    }
}

/// Reads and writes the target object and its core layer, or the core layer a new object goes
/// into; takes the new object's id (if any) and the ribbon's. One through all land reads and writes every painted region of the core
/// layer: which it crosses is known once it is drawn.
fn stroke_deps(params: &Value, map: Option<&Map>) -> ReadWriteSet {
    let target = params.get("target").and_then(Value::as_u64).and_then(fantasymapcraft_base::ObjectId::from_raw);
    let core = params.get("new").and_then(|n| n.get("core")).and_then(Value::as_str).and_then(CoreKind::from_id);
    let through = params.get("through").and_then(Value::as_bool).unwrap_or(false);
    if let Some((map, kind)) = target.filter(|_| through).and_then(|id| map.and_then(|m| Some((m, core_of_object(m, id)?)))) {
        let land = crate::stroke::regions(map, kind).map(|(o, _)| Key::Object(o.id()));
        let keys: Vec<Key> = std::iter::once(Key::Core(kind)).chain(land).collect();
        return ReadWriteSet { reads: Keys::of(keys.iter().copied()), writes: Keys::of(keys), ids: 1 };
    }
    match (target, core) {
        // It reads the coast it paints, not the layer it lies in (§3.6: dependencies are semantic):
        // a stroke making new land in that layer leaves it as it is. A lock or a removal is still
        // seen: what it writes is applied through `doc`'s checked edits on every rebase.
        (Some(id), None) => match map.and_then(|m| core_of_object(m, id)) {
            Some(k) => ReadWriteSet { reads: Keys::of([Key::Object(id)]), writes: Keys::of([Key::Core(k), Key::Object(id)]), ids: 1 },
            None => ReadWriteSet { ids: 1, ..ReadWriteSet::writes_map(params, map) },
        },
        (None, Some(k)) => ReadWriteSet::edits(Keys::of([Key::Core(k)]), 2),
        _ => ReadWriteSet { ids: 2, ..ReadWriteSet::writes_map(params, map) },
    }
}

/// What a preview reads: the stroke's reads. It writes nothing and takes no ids (the session
/// stages it with the ids the stroke would take).
fn preview_deps(params: &Value, map: Option<&Map>) -> ReadWriteSet {
    ReadWriteSet { reads: stroke_deps(params, map).reads, ..ReadWriteSet::default() }
}

/// The whole input at once (the CLI and MCP): conditioned by the brush's hand, then staged as the
/// session stages a sealed stroke. Its preview token, if it was sent one, was resolved at its
/// admission and is checked whenever it is staged (`session::staging`).
fn stroke(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<StrokeParams>(params)?;
    if p.preview_token.is_some() {
        return Err(ToolError::internal("A stroke's preview token reached it without being resolved by its session."));
    }
    paint(tx, &p)
}

/// Stages stroke `p` in `tx`.
fn paint(tx: &mut Tx<'_>, p: &StrokeParams) -> Result<Outcome, ToolError> {
    let start = p.start()?;
    let limits = tx.map()?.meta().limits;
    let recipe = tx.brush_recipe(&start.brush)?.clone();
    if tx.cancel().is_cancelled() {
        return Err(ToolError::Cancelled);
    }
    // Refused before the Hand runs when the target or the brush cannot be painted.
    crate::stroke::stage(tx, &StrokeJob { start: start.clone(), sealed: None, notices: Vec::new(), eval: Eval::Inline })?;
    let sealed = condition(&recipe, start.device, &p.samples(), limits)?;
    crate::stroke::stage(tx, &StrokeJob { start, sealed: Some(sealed), notices: Vec::new(), eval: Eval::Inline })
}

/// `brush.preview`: the stroke staged as the next transaction would stage it, with its resolved
/// seed, on a scratch transaction the session never admits; the session keeps what it binds and
/// adds its token ([`crate::Session`]'s preview).
fn preview(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<StrokeParams>(params)?;
    if p.preview_token.is_some() {
        return Err(crate::invalid!("preview_token", "is what brush.preview gives: send it with brush.stroke"));
    }
    let seed = match p.seed {
        Some(s) => Seed(s),
        None => tx.transaction_seed()?,
    };
    let mut outcome = paint(tx, &StrokeParams { seed: Some(seed.0), ..p })?;
    outcome.notices.push(Message::new(NO_IMAGE));
    Ok(outcome)
}
