//! `river.brush`: the river brush (D55, R5 LI4). A freehand stroke becomes a river drawn as a
//! sharp, tapering crack, widest at its mouth and narrowing to a fine point at its source, its
//! banks jagged; when its mouth is at the sea it also cuts the land along the crack's mouth reach,
//! so the coast and its water line follow the river mouth in.
//!
//! **The stroke.** Its samples are conditioned by the Hand with the device's defaults, as
//! `scatter.spray`'s are ([`crate::scatter`]'s `hand_path`: the same knots for every caller), then
//! thinned to steps about half a mouth width apart (more apart past [`MAX_LINE_STEPS`] steps), the
//! first and last kept. A stroke shorter than [`MIN_LENGTH`] mouth widths is refused.
//!
//! **The river** is a river as `river.draw` stores it ([`super`]): an end drawn into another river or a lake, or with `snap` short of
//! it, joins it and is let into it; its mouth the end at water, else the first step, whichever way it was drawn ([`crate::joins::mouth`]); its preset the recipe's; its seed the caller's or the transaction's. A mouth at
//! the sea starts at the coast: the steps further out at sea are left out and the mouth is put half
//! a mouth width out from where the stroke crosses the coast, however far out it began, so the
//! widest part of the crack meets the coast. It is built by `lines` before anything is staged, so a
//! recipe or stroke `lines` refuses changes nothing. Its report adds `cut` (the land regions cut)
//! and `at_sea` (whether its mouth is at the sea, or in a lake cut out of the land, which `in_lake` tells apart).
//!
//! **The cut.** When the mouth end is at the sea (outside every land region; a lake in the water
//! layer is not cut, its line is broken by `derive` as for any river), the crack's banks from the
//! mouth up to [`Crack::reach`] mouth widths past where its centreline first enters land, and no
//! more than [`MAX_CUT_MU`] from the mouth, enclose the cut, kept within the river's outline. Each land region it overlaps takes it as one `Remove`
//! polygon entry on top of its stack (the stack rule, `engine::apply_entry`, as generated land's
//! entries are applied), written by what changed. An inland crack (no end at water) cuts nothing
//! and leaves the land as it is; a crack that never enters land is refused (rivers are drawn over
//! land only), and so is one from the sea whose cut overlaps no land: a crack from the sea always
//! cuts the coast. `from_water` refuses a crack with no end at water.
//!
//! **One gesture, one step.** The river and every cut are one transaction, so one undo step; its
//! entries' ids derive from the river's. Locks (D54): the water layer the river goes into, and
//! each land region the cut would change, refuse the whole command with nothing changed.
//!
//! **The recipe** is [`CRACK`] with the caller's changes (`recipe`). Packs have no river recipe item
//! yet (as `river.draw`'s presets are not pack items), so the look's pack cannot supply one: the
//! editor sends the mouth width its size control sets and takes the rest from [`CRACK`].
//!
//! **Why a command, not a stroke.** The engine's open gesture (`brush.stroke`, P1b-T1's
//! `StrokeEvaluator::also`) writes painted objects only, each painted with the stroke's ribbon; a
//! river is a line. One command transaction writes the line and the land entries together, as
//! `world.generate` writes land with its record.

use fantasymapcraft_base::units::Mu;
use fantasymapcraft_base::{Message, ObjectId, QUANTA_PER_MU, Seed};
use fantasymapcraft_brush_model::{BrushId, BrushRef, Entry, Mode, Painted, PolygonEntry};
use fantasymapcraft_doc::line::MAX_LINE_STEPS;
use fantasymapcraft_doc::{CoreKind, Line, LineEnd, LineShape, LineSide, Map, ObjectContent, PaintedKind, Payload, RiverPreset};
use fantasymapcraft_engine::tool::{Area, Effects, ModeSet, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use fantasymapcraft_engine::tools::land::{FILL_BRUSH, FILL_BRUSH_VERSION};
use fantasymapcraft_engine::{Authority, Key, Keys, ReadWriteSet, ToolError, Tx, apply_entry};
use fantasymapcraft_format::Patch;
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GridPoint, MultiPolygon, boolean};
use fantasymapcraft_lines::RECIPE_VERSION;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::line::{End, Kind, Snap, check_name, checked, detect, failed, lit, target_core, target_layer};
use crate::scatter::{DeviceParam, SampleParam, check_samples, hand_path};
use crate::symbol::check_unlocked;

/// Strokes of 16,384 samples, written out.
const LIMITS: ParamLimits = ParamLimits { max_bytes: 4 << 20, max_depth: 6 };

pub const SPEC: ToolSpec = ToolSpec {
    id: "river.brush",
    title: "Paint river",
    summary: "Draws a river from a freehand stroke as a sharp, tapering crack, widest at its mouth and jagged; its mouth is chosen as river.draw's is, and an end inside another river or a lake joins it, and one whose mouth joins a river with colours of its own has them too; when its mouth is at the sea it also cuts the land along the mouth, so the coast follows the river in. One undo step.",
    beginner: "Drag a river either way between land and sea, or anywhere inland.",
    area: Area::River,
    modes: ModeSet::WORLD,
    effects: Effects::EDITS,
    params: Params::of::<BrushRiver>(),
    limits: LIMITS,
    status: Status::Ready,
    deps: brush_deps,
    run: brush,
};

/// The shortest stroke, in mouth widths.
pub const MIN_LENGTH: f64 = 2.0;
/// The longest cut, in mouth widths past where the crack enters land.
pub const MAX_REACH: f64 = 16.0;
/// The longest cut along the river from its mouth, in map units: `derive` walks a mouth's
/// centreline up at most 64 map units for the coast whose line it breaks, so a longer cut would
/// leave the coast's line drawn across the river where the cut ends.
pub const MAX_CUT_MU: f64 = 48.0;

/// The river brush's recipe (D55): the crack's shape, in map units where it has a length.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Crack {
    /// Its width at the mouth.
    pub mouth_width: f64,
    /// How long the inland point is, 0 to 1.
    pub taper: f64,
    /// How rough the banks are, 0 to 1.
    pub jaggedness: f64,
    /// How far it may wander from the stroke.
    pub amplitude: f64,
    /// One wander's length along it.
    pub wavelength: f64,
    /// How often and how far it breaks its rhythm, 0 to 1.
    pub irregularity: f64,
    /// How far the cut goes in past the coast, in mouth widths, 0.5 to [`MAX_REACH`].
    pub reach: f64,
}

/// The default crack: sharp (a long point), rough-banked, following the hand closely.
pub const CRACK: Crack = Crack { mouth_width: 16.0, taper: 0.35, jaggedness: 0.8, amplitude: 2.0, wavelength: 16.0, irregularity: 0.6, reach: 2.5 };

impl Crack {
    fn preset(&self) -> RiverPreset {
        RiverPreset {
            amplitude_mu: self.amplitude,
            wavelength_mu: self.wavelength,
            mouth_width_mu: self.mouth_width,
            taper: self.taper,
            jaggedness: self.jaggedness,
            irregularity: self.irregularity,
            bank_mu: None,
        }
    }
}

/// Changes to [`CRACK`]; a setting left out keeps its value.
#[derive(Clone, Copy, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CrackChange {
    /// Width at the mouth, 0.01 to 5000 map units.
    #[serde(default)]
    pub mouth_width: Option<f64>,
    /// How long the inland point is, 0 to 1; below 0 it comes to no point, as river.draw's, and at -1 it is as wide all along. Left
    /// out, one that comes out of a lake starts with 0.4 of its mouth's width.
    #[serde(default)]
    pub taper: Option<f64>,
    /// How rough the banks are, 0 to 1.
    #[serde(default)]
    pub jaggedness: Option<f64>,
    /// How far it may wander from the stroke, 0 to 10000 map units.
    #[serde(default)]
    pub amplitude: Option<f64>,
    /// One wander's length, 1 to 100000 map units.
    #[serde(default)]
    pub wavelength: Option<f64>,
    /// How often and how far it breaks its rhythm, 0 to 1.
    #[serde(default)]
    pub irregularity: Option<f64>,
    /// How far the cut goes in past the coast, in mouth widths, 0.5 to 16.
    #[serde(default)]
    pub reach: Option<f64>,
}

impl CrackChange {
    /// [`CRACK`] with these changes.
    pub fn applied(&self) -> Crack {
        Crack {
            mouth_width: self.mouth_width.unwrap_or(CRACK.mouth_width),
            taper: self.taper.unwrap_or(CRACK.taper),
            jaggedness: self.jaggedness.unwrap_or(CRACK.jaggedness),
            amplitude: self.amplitude.unwrap_or(CRACK.amplitude),
            wavelength: self.wavelength.unwrap_or(CRACK.wavelength),
            irregularity: self.irregularity.unwrap_or(CRACK.irregularity),
            reach: self.reach.unwrap_or(CRACK.reach),
        }
    }
}

/// `river.brush`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BrushRiver {
    /// What drew the stroke; `synthetic` for an agent's path (no filtering).
    pub device: DeviceParam,
    /// 2 to 16,384 samples of the stroke in map units, in time order, as `brush.stroke` takes
    /// them; the mouth is the end at water (the sea before a river, a river before a lake), else the first.
    pub samples: Vec<SampleParam>,
    /// The scale of samples that give none, in map units per screen pixel.
    #[serde(default)]
    pub default_scale: Option<f64>,
    /// Changes to the crack's recipe.
    #[serde(default)]
    pub recipe: Option<CrackChange>,
    /// Join an end that meets no water to the river or lake nearest it within this reach, as `river.draw`'s `ends` do; when left out,
    /// only an end drawn into a river or a lake joins it.
    #[serde(default)]
    pub snap: Option<Snap>,
    /// Refuse a crack with neither end at water (the sea, a lake or another river).
    #[serde(default)]
    pub from_water: bool,
    /// The seed of its shape; derived from the transaction when left out.
    #[serde(default)]
    pub seed: Option<u64>,
    /// At most 256 bytes; "River" when left out.
    #[schemars(transform = fantasymapcraft_engine::tools::describe_name)]
    #[serde(default)]
    pub name: Option<String>,
    /// The user layer of the water layer to draw into; its current one when left out.
    #[serde(default)]
    pub layer: Option<u64>,
}

impl ParamType for BrushRiver {
    fn check(&self) -> Result<(), ToolError> {
        check_samples(self.device, &self.samples, self.default_scale)?;
        if self.samples.len() < 2 {
            return Err(fantasymapcraft_engine::invalid!("samples", "must hold at least 2 samples"));
        }
        let crack = self.recipe.unwrap_or_default().applied();
        if !(crack.reach.is_finite() && (0.5..=MAX_REACH).contains(&crack.reach)) {
            return Err(fantasymapcraft_engine::invalid!("recipe.reach", "must be a number from 0.5 to 16"));
        }
        super::check_preset(&crack.preset())?;
        crate::junction::check_reach(self.snap.and_then(|s| s.reach))?;
        check_name(self.name.as_deref(), false)?;
        if let Some(layer) = self.layer {
            crate::object::id(layer)?;
        }
        Ok(())
    }
}

/// Reads the land and water it finds the mouth and the coast by; writes the water layer and every
/// land region (a cut may reach any).
fn brush_deps(_: &Value, map: Option<&Map>) -> ReadWriteSet {
    let mut reads = super::meets_reads(map);
    reads.insert(Key::Core(CoreKind::WorldWater));
    let mut writes = Keys::of([Key::Core(CoreKind::WorldWater), Key::Core(CoreKind::WorldLand)]);
    for (id, _) in land_regions(map) {
        writes.insert(Key::Object(id));
    }
    ReadWriteSet { reads, writes, ids: 1 }
}

/// The land regions of `map`, with their stacks, in layer order.
fn land_regions(map: Option<&Map>) -> Vec<(ObjectId, &Painted)> {
    let Some(map) = map else { return Vec::new() };
    let land = map.layer(CoreKind::WorldLand).into_iter().flat_map(|c| c.nodes.iter().flat_map(|n| n.objects().iter()));
    land.filter_map(|&id| match map.object(id).map(|o| o.payload()) {
        Some(Payload::Painted { kind: PaintedKind::Region, painted }) => Some((id, painted)),
        _ => None,
    })
    .collect()
}

/// The distance from `a` to `b`, in quanta.
fn distance(a: GridPoint, b: GridPoint) -> f64 {
    let (x, y) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
    (x * x + y * y).sqrt()
}

/// Where the step from `sea` (at the sea) to `land` (not) first meets land, by halving: the last
/// point found at the sea, within a quantum of the first found on land.
fn coast_crossing(map: &Map, sea: GridPoint, land: GridPoint) -> GridPoint {
    let (mut lo, mut hi) = (sea, land);
    while distance(lo, hi) > 1.0 {
        let mid = GridPoint::new(lo.x + (hi.x - lo.x) / 2, lo.y + (hi.y - lo.y) / 2);
        if mid == lo || mid == hi {
            break;
        }
        if detect(map, mid) == LineEnd::Coast {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    lo
}

/// The mouth for a crack whose first step `sea` is at the sea and next `land` is not: `back`
/// quanta seaward of where the step meets the coast (no further out than `sea`), so the mouth's
/// width meets the coast however far out the stroke began.
fn mouth_at_coast(map: &Map, sea: GridPoint, land: GridPoint, back: f64) -> GridPoint {
    let crossing = coast_crossing(map, sea, land);
    let out = distance(crossing, sea);
    if out <= back {
        return sea;
    }
    let f = back / out;
    let at = GridPoint::new(crossing.x + ((sea.x - crossing.x) as f64 * f).round() as i64, crossing.y + ((sea.y - crossing.y) as f64 * f).round() as i64);
    if detect(map, at) == LineEnd::Coast { at } else { crossing }
}

fn no_land() -> ToolError {
    ToolError::Failed(Message::new("The crack does not reach land: a river is drawn over land, so draw it from the sea into the land."))
}

fn too_short(min: f64) -> ToolError {
    ToolError::Failed(Message::new("The stroke is too short for a river: draw it at least {length} map units long.").with("length", lit(format!("{min:.1}"))))
}

/// The stroke's path thinned to steps about `spacing` quanta apart, the first and last kept, no
/// step turning straight back; refused when it is shorter than `min_length` quanta.
pub(crate) fn steps_of(path: &[GridPoint], spacing: f64, min_length: f64) -> Result<Vec<GridPoint>, ToolError> {
    let d = distance;
    let length: f64 = path.windows(2).map(|w| d(w[0], w[1])).sum();
    let q = QUANTA_PER_MU as f64;
    if length < min_length {
        return Err(too_short(min_length / q));
    }
    let spacing = spacing.max(length / (MAX_LINE_STEPS as f64 - 2.0)).max(q);
    let (Some(&first), Some(&last)) = (path.first(), path.last()) else { return Err(too_short(min_length / q)) };
    let mut steps = vec![first];
    for &p in &path[1..] {
        if steps.last().is_some_and(|&s| d(s, p) >= spacing) {
            steps.push(p);
        }
    }
    // The last point ends it: it takes the place of a kept step closer than half the spacing.
    if steps.len() >= 2 && steps.last().is_some_and(|&s| d(s, last) < spacing / 2.0) {
        steps.pop();
    }
    if steps.last() != Some(&last) {
        steps.push(last);
    }
    // No step turning straight back along the one before (`lines` would draw nothing a hand meant):
    // one pass, each kept step checked again against the next once the one after it goes.
    let mut kept: Vec<GridPoint> = Vec::with_capacity(steps.len());
    for p in steps {
        while let [.., a, b] = kept[..]
            && crate::realm::cut::folds(a, b, p)
        {
            kept.pop();
        }
        kept.push(p);
    }
    let mut steps = kept;
    steps.dedup();
    if steps.len() < 2 {
        return Err(too_short(min_length / q));
    }
    Ok(steps)
}

/// The cut of `line` (a river checked by `lines`): its banks from the mouth to `reach` quanta along
/// its centreline past where it first enters land (at most [`MAX_CUT_MU`] from the mouth), within
/// its outline. `None` when the centreline never enters land.
fn cut_of(map: &Map, line: &Line, reach: f64) -> Result<Option<MultiPolygon>, ToolError> {
    let LineShape::River { preset, mouth, recipe_version } = &line.shape else { return Ok(None) };
    let limits = map.meta().limits;
    let lines_preset = crate::line::river_preset(preset, line.seed, *recipe_version);
    let river = fantasymapcraft_lines::river(&line.steps, fantasymapcraft_derive::build::river_mouth(*mouth), &lines_preset, &limits, &crate::line::budget())
        .map_err(|e| failed(&e))?;
    let land = land_regions(Some(map));
    let on_land = |p: GridPoint| land.iter().any(|(_, painted)| crate::object::contains(painted.outline.rings().flat_map(|r| r.edges()), p));
    let Some(start) = river.centreline.iter().position(|&p| on_land(p)) else { return Ok(None) };
    let (centre, n) = (&river.centreline, river.centreline.len().min(river.left.len()).min(river.right.len()));
    if n < 2 || start >= n {
        return Ok(None);
    }
    let along = |i: usize| centre[..=i].windows(2).map(|w| distance(w[0], w[1])).sum::<f64>();
    let length = (along(start) + reach).min(MAX_CUT_MU * QUANTA_PER_MU as f64);
    let (mut end, mut walked) = (0, 0.0);
    while end + 1 < n && walked < length {
        walked += distance(centre[end], centre[end + 1]);
        end += 1;
    }
    let mut ring: Vec<GridPoint> = river.left[..=end].to_vec();
    ring.extend(river.right[..=end].iter().rev());
    let budget = BooleanBudget::default();
    let band = MultiPolygon::from_loops(&[ring], &limits, &budget).map_err(|e| failed(&e))?;
    let body = boolean(&band, &river.outline, BoolOp::Intersection, &limits, &budget).map_err(|e| failed(&e))?;
    Ok((!body.is_empty()).then_some(body))
}

fn brush(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<BrushRiver>(params)?;
    let map = tx.map()?.clone();
    let core = target_core(map.kind(), Kind::River, None)?;
    let layer = target_layer(&map, core, p.layer)?;
    let crack = p.recipe.unwrap_or_default().applied();
    let q = QUANTA_PER_MU as f64;
    let path = hand_path(&map, p.device, &p.samples, p.default_scale)?;
    let mut steps = steps_of(&path, crack.mouth_width * q / 2.0, crack.mouth_width * MIN_LENGTH * q)?;
    if tx.cancel().is_cancelled() {
        return Err(ToolError::Cancelled);
    }
    let ends_of = |steps: &[GridPoint]| [detect(&map, steps.first().copied().unwrap_or_default()), detect(&map, steps.last().copied().unwrap_or_default())];
    let mut ends = ends_of(&steps);
    // A mouth at the sea starts at the coast: the steps out at sea before the last one there are
    // left out, so the mouth's width meets the coast and `derive` finds the coast it breaks.
    if ends.contains(&LineEnd::Coast) {
        let side = crate::joins::mouth(&map, &steps, ends, ends, [false; 2]);
        if side == LineSide::Last {
            steps.reverse();
        }
        let Some(inland) = steps.iter().position(|&s| detect(&map, s) != LineEnd::Coast) else { return Err(no_land()) };
        steps.drain(..inland.saturating_sub(1));
        // However long the step that crosses the coast, the mouth is just out from the crossing.
        if let [sea, land, ..] = steps[..]
            && detect(&map, sea) == LineEnd::Coast
        {
            steps[0] = mouth_at_coast(&map, sea, land, crack.mouth_width * q / 2.0);
        }
        if side == LineSide::Last {
            steps.reverse();
        }
        ends = ends_of(&steps);
    }
    // An end drawn into another river joins it.
    for (end, step) in ends.iter_mut().zip([steps.first(), steps.last()]) {
        if let (LineEnd::Free, Some(&step)) = (*end, step) {
            *end = super::meets(&map, None, step);
        }
    }
    let seed = match p.seed {
        Some(s) => Seed(s),
        None => tx.transaction_seed()?,
    };
    let preset = RiverPreset { bank_mu: super::new_bank(tx), ..crack.preset() };
    let shape = LineShape::River { preset, mouth: LineSide::First, recipe_version: RECIPE_VERSION };
    let line = Line { shape, steps, seed, ends, junctions: Vec::new(), houses: None, bridges: None };
    let line = super::snapped(&map, None, line, [p.snap.map(End::Snap); 2])?;
    if p.from_water && line.ends == [LineEnd::Free, LineEnd::Free] {
        return Err(ToolError::Failed(Message::new(
            "The crack touches no water: start or end it in the sea, a lake or another river, or draw it without `from_water` to make an inland river.",
        )));
    }
    let side = crate::joins::mouth(&map, &line.steps, ends, line.ends, [false; 2]);
    let (line, let_in) = crate::joins::both_in(&map, super::flowing(line, side), [true; 2])?;
    let line = checked(&map, super::out_of_a_lake(&map, line, p.recipe.is_some_and(|c| c.taper.is_some())))?;
    let at_sea = line.ends[usize::from(side == LineSide::Last)] == LineEnd::Coast;
    // Water that land lies all round is a lake, though it is cut out of the land as the sea is.
    let mouth_step = if side == LineSide::Last { line.steps.last() } else { line.steps.first() };
    let in_lake = at_sea && mouth_step.is_some_and(|&p| crate::joins::enclosed(&map, p).is_some());
    let body = if at_sea {
        let body = cut_of(&map, &line, crack.reach * crack.mouth_width * q)?;
        if body.is_none() {
            return Err(no_land());
        }
        body
    } else {
        None
    };
    // Every land region the cut changes, checked for locks before anything is staged.
    let limits = map.meta().limits;
    let min_feature = Mu(map.meta().min_feature_mu);
    let mut cuts = Vec::new();
    if let Some(body) = &body {
        let bounds = body.bounds();
        for (id, painted) in land_regions(Some(&map)) {
            if tx.cancel().is_cancelled() {
                return Err(ToolError::Cancelled);
            }
            let near = painted.outline.bounds().zip(bounds).is_some_and(|(a, b)| a.intersects(&b));
            if !near
                || boolean(&painted.outline.to_region(), body, BoolOp::Intersection, &limits, &BooleanBudget::default()).map_err(|e| failed(&e))?.is_empty()
            {
                continue;
            }
            check_unlocked(&map, id)?;
            cuts.push(id);
        }
        // A crack from the sea always cuts the coast: one that would draw a river alone is refused.
        if cuts.is_empty() {
            return Err(no_land());
        }
    }
    let mut value = super::report(&line, let_in);
    if let Value::Object(o) = &mut value {
        o.insert("cut".into(), json!(cuts.iter().map(|c| c.raw()).collect::<Vec<_>>()));
        o.insert("at_sea".into(), json!(at_sea));
        o.insert("in_lake".into(), json!(in_lake));
    }
    let colours = super::colours_of(&map, &line, [LineEnd::Free; 2]);
    let mut content = ObjectContent::new(p.name.unwrap_or_else(|| "River".to_owned()), Payload::Line(line));
    let of = colours.map(|(of, style)| {
        content.style = style;
        of
    });
    let object = tx.allocate()?;
    tx.apply(Patch::ObjectInsert { core, layer: Some(layer), id: object, content })?;
    if let Some(body) = body {
        let brush = BrushRef { id: BrushId::new(FILL_BRUSH).map_err(|e| failed(&e))?, version: FILL_BRUSH_VERSION };
        for (ordinal, &land) in (1u64..).zip(&cuts) {
            let entry_id = tx.provisional_id(object, ordinal)?;
            let entry = Entry::polygon(PolygonEntry { id: entry_id, brush: brush.clone(), seed, mode: Mode::Remove, body: body.clone(), tips: None })
                .map_err(|e| ToolError::from_explain(&e))?;
            let painted = crate::world::region(&map, land)?;
            let applied = apply_entry(&painted.outline, &entry, None, min_feature, &limits)?;
            let mut entries = painted.entries.clone();
            entries.push(entry);
            crate::world::write_region(tx, &map, land, Painted { base: painted.base.clone(), entries, outline: applied.outline })?;
        }
    }
    tx.report_id("object", object)?;
    tx.report_seed(seed)?;
    let mut out = Outcome::value(value);
    super::told_colours(&mut out, of);
    Ok(out)
}
