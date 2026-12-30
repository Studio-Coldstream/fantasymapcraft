//! `world.generate` and `world.preview`: a generated start (N-W-01) as ordinary land (E7.3), with a
//! preview that commits exactly what it showed (E7.4, [`crate::preview`]).
//!
//! **Generated land is ordinary land.** `worldgen`'s land for the whole map is one polygon entry
//! on a land region's stack, applied by the stack rule (`engine::apply_entry`): in a new region,
//! or on top of an existing one (`into`). The brush, the eraser and every land command edit it
//! like any land. Beside it the map keeps a [`GenerationRecord`]: the recipe and its version, the
//! seed, the parameters and the entry it made.
//!
//! **Generating again** (`replace`) replaces only generated land, and only when asked: the newest
//! land generation's entries are taken out of the stacks that hold them, the new land is put in
//! the first one's place, and each stack is applied again from its base, so what was painted on
//! top of generated land (land added, land erased) stays as it was painted; land painted in other
//! objects is not read or touched. The record is replaced in its place. Without `replace`, a
//! generation adds land and a record beside the ones there.
//!
//! One transaction, so one undo step, record included. Locked objects and layers refuse (D54);
//! every parameter is bounded before any work, and the work is cancellable between its stages.
//!
//! **Status** (moved from the card). R5 WG2: generator and outline-to-land commands, stamps
//! (E2.2, E7.3, E7.4); previews give statistics, a stamp and rings, no image. The whole map, or an
//! area of it (N-W-17): given, or an object's, such as a realm's; the record keeps the box round it.
//! P1b-M1a: land entries are made by `Entry::polygon`. The record is set by `format`'s `Records`
//! patch (a whole-map write); an outline's record (`src/land.rs`) omits the sketch.

use fantasymapcraft_base::units::{Mu, QUANTA_PER_MU};
use fantasymapcraft_base::{Explain, Message, ObjectId, Seed};
use fantasymapcraft_brush_model::{BrushId, BrushRef, Entry, EntryContent, Mode, Outline, Painted, PolygonEntry, Tips};
use fantasymapcraft_doc::{CoreKind, GenerationRecord, LayerId, Map, ObjectContent, PackRef, PaintedKind, Payload, RecipeParam, RefId};
use fantasymapcraft_engine::tool::{Area, Effects, ModeSet, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use fantasymapcraft_engine::tools::land::{FILL_BRUSH, FILL_BRUSH_VERSION};
use fantasymapcraft_engine::{Authority, Key, Keys, ReadWriteSet, ToolError, Tx, apply_entry};
use fantasymapcraft_format::Patch;
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GridPoint, MultiPolygon, Polygon, Ring, boolean};
use fantasymapcraft_pack::{BrushRefusal, resolve_brush};
use fantasymapcraft_worldgen::land::{MAX_ASPECT, MIN_SIDE_MU};
use fantasymapcraft_worldgen::{LAND_RECIPE, LandParams, LandReport, generate_land, generate_land_within};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::line::{Point, failed, lit, target_layer};
use crate::object::id;
use crate::preview::{self, Basis, Stamp};
use crate::scatter::{check_area, given_area};
use crate::symbol::check_unlocked;

/// An area's points, written out.
const LIMITS: ParamLimits = ParamLimits { max_bytes: 1 << 20, max_depth: 8 };

pub const SPECS: &[ToolSpec] = &[
    ToolSpec {
        id: "world.generate",
        title: "Generate world",
        summary: "Generates land for the whole map, or inside an area of it, from a land share, roughness, landmasses, size spread, detail and a seed, as ordinary land with a record of how it was made. What is there stays, inside the area too. With `replace`, replaces only the land the last generation made; with a stamp from world.preview, commits exactly that preview.",
        beginner: "Make a world to start from, or roll it again.",
        area: Area::World,
        modes: ModeSet::WORLD,
        effects: Effects::EDITS,
        params: Params::of::<GenerateWorld>(),
        limits: LIMITS,
        status: Status::Ready,
        deps: generate_deps,
        run: generate,
    },
    ToolSpec {
        id: "world.preview",
        title: "Preview world",
        summary: "Preview World land generation without changing the map. Parameters have the same meanings and limits as world-generate. The result contains the resolved seed and a stamp. To keep it, call world-generate with the same generation parameters and that stamp; omit `geometry`. Set `geometry: true` to return rings, up to 100,000 points. This tool returns no image.",
        beginner: "See a generated world before keeping it.",
        area: Area::World,
        modes: ModeSet::WORLD,
        effects: Effects::READ_ONLY,
        params: Params::of::<PreviewWorld>(),
        limits: LIMITS,
        status: Status::Ready,
        deps: ReadWriteSet::reads_map,
        run: preview_world,
    },
];

/// A ready-made kind of land: settings that go well together, each still free to be given its own
/// value. [`LandKind::ThreeLands`] when none is named.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LandKind {
    /// One large land with gulfs and peninsulas.
    OneLand,
    /// Two lands across a strait.
    TwoLands,
    /// Three lands, one of them larger.
    #[default]
    ThreeLands,
    /// A mainland with smaller islands about it.
    Mainland,
    /// A sea of islands of much the same size.
    Islands,
    /// Many small isles in open sea.
    Isles,
}

impl LandKind {
    pub const ALL: [LandKind; 6] = [Self::OneLand, Self::TwoLands, Self::ThreeLands, Self::Mainland, Self::Islands, Self::Isles];

    /// Its name for a person, in English.
    pub fn name(self) -> &'static str {
        match self {
            Self::OneLand => "One land",
            Self::TwoLands => "Two lands",
            Self::ThreeLands => "Three lands",
            Self::Mainland => "Mainland and islands",
            Self::Islands => "Islands",
            Self::Isles => "Small isles",
        }
    }

    /// Its settings, on a map of the default extent.
    pub fn settings(self) -> LandParams {
        let (landmasses, land_share, roughness, size_spread, detail) = match self {
            Self::OneLand => (1, 0.36, 0.6, 0.0, 5),
            Self::TwoLands => (2, 0.45, 0.6, 0.2, 5),
            Self::ThreeLands => (3, 0.4, 0.5, 0.5, 4),
            Self::Mainland => (7, 0.36, 0.7, 1.0, 5),
            Self::Islands => (14, 0.27, 0.6, 0.3, 5),
            Self::Isles => (40, 0.16, 0.7, 0.15, 5),
        };
        LandParams { width: Mu(1000.0), height: Mu(700.0), land_share, roughness, landmasses, size_spread, detail }
    }
}

/// `world.generate`'s parameters.
#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GenerateWorld {
    /// A ready-made kind of land: `one_land`, `two_lands`, `three_lands` (when left out), `mainland`, `islands` or
    /// `isles`. It gives `land_share`, `roughness`, `landmasses`, `size_spread` and `detail` where they are left out.
    #[serde(default)]
    pub kind: Option<LandKind>,
    /// The share of the map, or of the area given, that is land, 0 to 1.
    #[serde(default)]
    pub land_share: Option<f64>,
    /// How broken the coast is, 0 (smooth) to 1 (jagged, many islets).
    #[serde(default)]
    pub roughness: Option<f64>,
    /// How many landmasses, 1 to 64.
    #[serde(default)]
    pub landmasses: Option<u32>,
    /// 0 makes the landmasses alike in size, 1 one large and the rest smaller.
    #[serde(default)]
    pub size_spread: Option<f64>,
    /// The coast's finest detail, 1 to 10.
    #[serde(default)]
    pub detail: Option<u32>,
    /// The seed; the stamp's when a stamp is given, else derived from the transaction.
    #[serde(default)]
    pub seed: Option<u64>,
    /// A land region to add the land to; a new region when left out.
    #[serde(default)]
    pub into: Option<u64>,
    /// The user layer of the land layer a new region goes into; the current one when left out.
    #[serde(default)]
    pub layer: Option<u64>,
    /// Replace the land the newest generation made (and its record) instead of adding land.
    #[serde(default)]
    pub replace: bool,
    /// Make land only inside this area, its land share of the area's ground: rings in map units (even-odd), 1 to 64 of at
    /// least 3 points. The whole map when no area is given; what is there stays either way.
    #[serde(default)]
    pub polygon: Option<Vec<Vec<Point>>>,
    /// The area as one freehand loop, 3 to 4096 points.
    #[serde(default)]
    pub lasso: Option<Vec<Point>>,
    /// The area of an object: a realm, a biome or a land region.
    #[serde(default)]
    pub object: Option<u64>,
    /// The stamp from world.preview with these parameters, unchanged: commit exactly that preview, or be
    /// refused with `base_changed` if what it read changed.
    #[serde(default)]
    pub stamp: Option<Stamp>,
}

/// `world.preview`'s parameters: world.generate's, without a stamp.
#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PreviewWorld {
    /// A ready-made kind of land: `one_land`, `two_lands`, `three_lands` (when left out), `mainland`, `islands` or
    /// `isles`. It gives `land_share`, `roughness`, `landmasses`, `size_spread` and `detail` where they are left out.
    #[serde(default)]
    pub kind: Option<LandKind>,
    /// The share of the map, or of the area given, that is land, 0 to 1.
    #[serde(default)]
    pub land_share: Option<f64>,
    /// How broken the coast is, 0 (smooth) to 1 (jagged, many islets).
    #[serde(default)]
    pub roughness: Option<f64>,
    /// How many landmasses, 1 to 64.
    #[serde(default)]
    pub landmasses: Option<u32>,
    /// 0 makes the landmasses alike in size, 1 one large and the rest smaller.
    #[serde(default)]
    pub size_spread: Option<f64>,
    /// The coast's finest detail, 1 to 10.
    #[serde(default)]
    pub detail: Option<u32>,
    /// The seed; derived from the map's seed and these parameters when left out.
    #[serde(default)]
    pub seed: Option<u64>,
    /// A land region to add the land to; a new region when left out.
    #[serde(default)]
    pub into: Option<u64>,
    /// The user layer of the land layer a new region goes into; the current one when left out.
    #[serde(default)]
    pub layer: Option<u64>,
    /// Replace the land the newest generation made (and its record) instead of adding land.
    #[serde(default)]
    pub replace: bool,
    /// Make land only inside this area, its land share of the area's ground: rings in map units (even-odd), 1 to 64 of at
    /// least 3 points. The whole map when no area is given; what is there stays either way.
    #[serde(default)]
    pub polygon: Option<Vec<Vec<Point>>>,
    /// The area as one freehand loop, 3 to 4096 points.
    #[serde(default)]
    pub lasso: Option<Vec<Point>>,
    /// The area of an object: a realm, a biome or a land region.
    #[serde(default)]
    pub object: Option<u64>,
    /// Also return the land's rings in map units (up to 100,000 points).
    #[serde(default)]
    pub geometry: bool,
}

/// The resolved request: what the land and where it goes depend on, besides the seed and the map.
#[derive(Clone, Debug, PartialEq, Serialize)]
struct Request {
    land_share: f64,
    roughness: f64,
    landmasses: u32,
    size_spread: f64,
    detail: u32,
    into: Option<u64>,
    layer: Option<u64>,
    replace: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    polygon: Option<Vec<Vec<Point>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    lasso: Option<Vec<Point>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    object: Option<u64>,
}

impl Request {
    /// Refuses out-of-range settings before any work, by `worldgen`'s own bounds.
    fn check(&self) -> Result<(), ToolError> {
        let like = LandKind::default().settings();
        self.land(like.width, like.height).check(&fantasymapcraft_base::Limits::default()).map_err(|e| bad_params(&e))?;
        check_area(self.polygon.as_ref(), self.lasso.as_ref(), self.object, false)?;
        check_target(self.into, self.layer, self.replace)
    }

    fn land(&self, width: Mu, height: Mu) -> LandParams {
        LandParams {
            width,
            height,
            land_share: self.land_share,
            roughness: self.roughness,
            landmasses: self.landmasses,
            size_spread: self.size_spread,
            detail: self.detail,
        }
    }
}

pub(crate) fn bad_params(e: &dyn fantasymapcraft_base::Explain) -> ToolError {
    ToolError::BadParams { detail: e.message() }
}

/// `into`, `layer` and `replace` are ids or exclusive as they must be.
pub(crate) fn check_target(into: Option<u64>, layer: Option<u64>, replace: bool) -> Result<(), ToolError> {
    for raw in into.into_iter().chain(layer) {
        id(raw)?;
    }
    if into.is_some() && (layer.is_some() || replace) {
        return Err(fantasymapcraft_engine::invalid!("into", "cannot be given with `layer` or `replace`"));
    }
    Ok(())
}

macro_rules! request_of {
    ($p:expr) => {{
        let like = $p.kind.unwrap_or_default().settings();
        Request {
            land_share: $p.land_share.unwrap_or(like.land_share),
            roughness: $p.roughness.unwrap_or(like.roughness),
            landmasses: $p.landmasses.unwrap_or(like.landmasses),
            size_spread: $p.size_spread.unwrap_or(like.size_spread),
            detail: $p.detail.unwrap_or(like.detail),
            into: $p.into,
            layer: $p.layer,
            replace: $p.replace,
            polygon: $p.polygon.clone(),
            lasso: $p.lasso.clone(),
            object: $p.object,
        }
    }};
}

impl ParamType for GenerateWorld {
    fn check(&self) -> Result<(), ToolError> {
        request_of!(self).check()?;
        self.stamp.as_ref().map_or(Ok(()), Stamp::check)
    }
}

impl ParamType for PreviewWorld {
    fn check(&self) -> Result<(), ToolError> {
        request_of!(self).check()
    }
}

// ---- where generated land goes ----------------------------------------------------------------

/// Where a generator's land goes.
pub(crate) enum Target {
    /// A new region in user layer `layer` of the land layer (`explicit`: named by the caller).
    New { layer: LayerId, explicit: bool },
    /// On top of an existing region's stack.
    Into(ObjectId),
    /// In place of record `record`'s entries, held by `holders` (object, the entries it holds);
    /// a new region in `layer` when none is left.
    Replace { record: usize, holders: Vec<(ObjectId, Vec<ObjectId>)>, layer: LayerId },
}

impl Target {
    /// The objects the result depends on: the stack it is applied to, or that it replaces in.
    pub(crate) fn reads(&self) -> Vec<ObjectId> {
        match self {
            Target::New { .. } => Vec::new(),
            Target::Into(o) => vec![*o],
            Target::Replace { holders, .. } => holders.iter().map(|(o, _)| *o).collect(),
        }
    }

    pub(crate) fn json(&self) -> Value {
        match self {
            Target::New { layer, .. } => json!({ "new": { "layer": layer.0.raw() } }),
            Target::Into(o) => json!({ "into": o.raw() }),
            Target::Replace { record, holders, .. } => {
                json!({ "replace": { "record": record, "objects": holders.iter().map(|(o, _)| o.raw()).collect::<Vec<_>>() } })
            }
        }
    }
}

/// The painted land region `object` holds, in the land layer.
pub(crate) fn region(map: &Map, object: ObjectId) -> Result<&Painted, ToolError> {
    let o = map.object(object).ok_or_else(|| ToolError::Failed(Message::new("Object {id} does not exist.").with("id", lit(object.raw().to_string()))))?;
    let in_land = map.layer(CoreKind::WorldLand).is_some_and(|c| c.nodes.iter().any(|n| n.objects().contains(&object)));
    match o.payload() {
        Payload::Painted { kind: PaintedKind::Region, painted } if in_land => Ok(painted),
        _ => {
            Err(ToolError::Failed(Message::new("Object {id} is not land: only a land region takes generated land.").with("id", lit(object.raw().to_string()))))
        }
    }
}

/// The land objects holding any of `entries`, each with the ones it holds, in layer order.
fn holders(map: &Map, entries: &[ObjectId]) -> Vec<(ObjectId, Vec<ObjectId>)> {
    let Some(core) = map.layer(CoreKind::WorldLand) else { return Vec::new() };
    let mut out = Vec::new();
    for &o in core.nodes.iter().flat_map(|n| n.objects()) {
        if let Some(Payload::Painted { painted, .. }) = map.object(o).map(|x| x.payload()) {
            let held: Vec<ObjectId> = painted.entries.iter().map(Entry::id).filter(|e| entries.contains(e)).collect();
            if !held.is_empty() {
                out.push((o, held));
            }
        }
    }
    out
}

/// The newest record of `recipe`, by position.
fn newest(map: &Map, recipe: &str) -> Option<usize> {
    map.records().iter().rposition(|r| r.recipe.as_str() == recipe)
}

/// Whether `map` holds land the land generator made last, which `replace` would take the place of.
pub fn has_generated_land(map: &Map) -> bool {
    newest(map, LAND_RECIPE.id).and_then(|i| map.records().get(i)).is_some_and(|r| !holders(map, &r.outputs).is_empty())
}

/// What was changed by hand of the land generated last; `made`: the map as the generator left it, where there is one still. What was painted on it
/// and erased from it stays when it is replaced, so only the generated land itself counts, moved or sized, say.
pub fn by_hand(map: &Map, made: Option<&Map>) -> crate::dress::ByHand {
    let outputs = newest(map, LAND_RECIPE.id).and_then(|i| map.records().get(i)).map(|r| r.outputs.as_slice()).unwrap_or_default();
    let entries = |map: &Map, object: ObjectId| match map.object(object).map(|o| o.payload()) {
        Some(Payload::Painted { painted, .. }) => painted.entries.iter().filter(|e| outputs.contains(&e.id())).cloned().collect(),
        _ => Vec::new(),
    };
    let changed = made.map_or(0, |made| holders(map, outputs).iter().filter(|(o, _)| entries(map, *o) != entries(made, *o)).count());
    crate::dress::ByHand { changed, certain: made.is_some() }
}

/// Whether the land the land generator made last was settled into the land around it, so that no other can take its place.
pub fn generated_land_is_settled(map: &Map) -> bool {
    newest(map, LAND_RECIPE.id).and_then(|i| map.records().get(i)).is_some_and(|r| settled(map, &r.outputs))
}

/// Whether any land was settled.
fn has_settled_land(map: &Map) -> bool {
    bases(map).next().is_some()
}

/// The land objects' settled bases.
fn bases(map: &Map) -> impl Iterator<Item = &fantasymapcraft_brush_model::Base> {
    let objects = map.layer(CoreKind::WorldLand).into_iter().flat_map(|c| &c.nodes).flat_map(|n| n.objects());
    objects.filter_map(|&id| match map.object(id)?.payload() {
        Payload::Painted { painted, .. } => painted.base.as_ref(),
        _ => None,
    })
}

/// Whether any of `entries` was settled. Settling flattens an entry into its object's base, whose runs keep the
/// entries' ids; taking one out again would need geometry the map no longer has.
fn settled(map: &Map, entries: &[ObjectId]) -> bool {
    bases(map).any(|base| base.runs.iter().any(|run| entries.contains(&run.id)))
}

/// Whether that land lies in user layer `layer` alone.
pub fn has_generated_land_in(map: &Map, layer: LayerId) -> bool {
    let record = newest(map, LAND_RECIPE.id).and_then(|i| map.records().get(i));
    let held = record.map(|r| holders(map, &r.outputs)).unwrap_or_default();
    let own = map.layer(CoreKind::WorldLand).and_then(|c| c.node(layer));
    !held.is_empty() && own.is_some_and(|n| held.iter().all(|(o, _)| n.objects().contains(o)))
}

/// Where land goes on `map` for these target parameters: refused, by name, for a missing or
/// locked object or layer, or nothing to replace.
pub(crate) fn target(map: &Map, recipe: &str, into: Option<u64>, layer: Option<u64>, replace: bool) -> Result<Target, ToolError> {
    if let Some(raw) = into {
        let object = id(raw)?;
        region(map, object)?;
        check_unlocked(map, object)?;
        return Ok(Target::Into(object));
    }
    let new_layer = || target_layer(map, CoreKind::WorldLand, layer);
    if !replace {
        return Ok(Target::New { layer: new_layer()?, explicit: layer.is_some() });
    }
    let record = newest(map, recipe).ok_or_else(|| ToolError::Failed(Message::new("This map has no generated land to replace: generate it first.")))?;
    let outputs = map.records().get(record).map(|r| r.outputs.clone()).unwrap_or_default();
    if settled(map, &outputs) {
        return Err(ToolError::Failed(Message::new(
            "The land generated last was settled into the land around it, so it can no longer be replaced alone. Undo the settling, delete that land, or generate without replacing: the new land is then added to it.",
        )));
    }
    let holders = holders(map, &outputs);
    // Settling drops the number of an entry that owns no coast any more, so land painted over all round and then settled
    // looks as if it were deleted. The map does not tell which it was; made without replacing, the new land is the same.
    if holders.is_empty() && has_settled_land(map) {
        return Err(ToolError::Failed(Message::new(
            "The land generated last can no longer be told from the land around it: it was painted over and settled, or deleted. Generate without replacing: the new land is then added to the land that is there.",
        )));
    }
    for (o, _) in &holders {
        check_unlocked(map, *o)?;
    }
    Ok(Target::Replace { record, holders, layer: new_layer()? })
}

/// The read and written keys of a generator's command: the land layer, and the objects its target
/// reads on `map` (if it can be found yet).
pub(crate) fn deps(map: Option<&Map>, recipe: &str, into: Option<u64>, layer: Option<u64>, replace: bool, stamped: bool) -> ReadWriteSet {
    let mut keys = Keys::of([Key::Core(CoreKind::WorldLand)]);
    if let Some(t) = map.and_then(|m| target(m, recipe, into, layer, replace).ok()) {
        for o in t.reads() {
            keys.insert(Key::Object(o));
        }
    }
    // A Keep commits with the fills its land re-arranges, which read anywhere in the map: it
    // reads the whole map, so its stamp is checked again whenever an edit before it changes
    // anything (R5 AD1a). A new region's id and the entry's.
    let mut rw = ReadWriteSet::edits(keys, 2);
    if stamped {
        rw.reads = Keys::whole_map();
    }
    rw
}

// ---- staging ----------------------------------------------------------------------------------

/// Where generated land is staged: the edit's transaction, or a preview's scratch copy of the map
/// (`scatter::adapt::Scratch`), so a preview lays the same patches its Keep would and runs the
/// fills that adapt on them (R5 AD1a).
pub(crate) trait Stager {
    fn map(&self) -> Result<&Map, ToolError>;
    fn allocate(&mut self) -> Result<ObjectId, ToolError>;
    fn apply(&mut self, patch: Patch) -> Result<(), ToolError>;
    fn report_id(&mut self, name: &'static str, id: ObjectId) -> Result<(), ToolError>;
    fn report_seed(&mut self, seed: Seed) -> Result<(), ToolError>;
    fn cancel(&self) -> &fantasymapcraft_derive::CancelToken;
    fn packs(&self) -> &[std::sync::Arc<fantasymapcraft_pack::Pack>];
}

impl Stager for Tx<'_> {
    fn map(&self) -> Result<&Map, ToolError> {
        Tx::map(self)
    }
    fn allocate(&mut self) -> Result<ObjectId, ToolError> {
        Tx::allocate(self)
    }
    fn apply(&mut self, patch: Patch) -> Result<(), ToolError> {
        Tx::apply(self, patch)
    }
    fn report_id(&mut self, name: &'static str, id: ObjectId) -> Result<(), ToolError> {
        Tx::report_id(self, name, id)
    }
    fn report_seed(&mut self, seed: Seed) -> Result<(), ToolError> {
        Tx::report_seed(self, seed)
    }
    fn cancel(&self) -> &fantasymapcraft_derive::CancelToken {
        Tx::cancel(self)
    }
    fn packs(&self) -> &[std::sync::Arc<fantasymapcraft_pack::Pack>] {
        Tx::packs(self)
    }
}

/// The stack of `painted` with `entries`, applied again from its base (or nothing) by the stack
/// rule; a ribbon's brush resolved among the loaded packs. Cancellable between entries.
fn rebuild(tx: &dyn Stager, painted: &Painted, entries: Vec<Entry>, map: &Map) -> Result<Painted, ToolError> {
    let limits = map.meta().limits;
    let min_feature = Mu(map.meta().min_feature_mu);
    let mut outline = painted.base.as_ref().map_or_else(Outline::empty, |b| b.outline.clone());
    // Each brush as every consumer finds it (`pack::resolve_brush`), the map's pinned packs first.
    let pinned = fantasymapcraft_derive::pinned_packs(map);
    for e in &entries {
        if tx.cancel().is_cancelled() {
            return Err(ToolError::Cancelled);
        }
        let recipe = match &**e {
            EntryContent::Ribbon(r) => Some(resolve_brush(&pinned, tx.packs(), &r.brush).map_err(|why| {
                match why {
                    BrushRefusal::Missing { .. } => ToolError::Failed(
                        Message::new("Land painted with the brush {brush} cannot be laid again over new generated land: no loaded package has it.")
                            .with("brush", lit(r.brush.id.as_str())),
                    ),
                    conflict => ToolError::Failed(conflict.message()),
                }
            })?),
            EntryContent::Polygon(_) => None,
        };
        outline = apply_entry(&outline, e, recipe, min_feature, &limits)?.outline;
    }
    Ok(Painted { base: painted.base.clone(), entries, outline })
}

/// What a generator stages: its land, where, its seed, and the record of how it was made.
pub(crate) struct Made<'a> {
    pub target: Target,
    pub body: MultiPolygon,
    pub seed: Seed,
    pub recipe: &'a str,
    pub recipe_version: u32,
    /// Water on the land, in a new region of the Water layer, rather than land.
    pub lake: bool,
    pub params: Vec<(&'static str, f64)>,
    /// The entry's shore tips (outline to land's, R5 CO2a a4); `None`, smooth.
    pub tips: Option<Tips>,
    /// The packs it read (the tips'), by id, for the record.
    pub packs: Vec<PackRef>,
}

/// Stages generated land and its record (one transaction): the polygon entry into its target, the
/// record added or put in the replaced one's place. Returns the region's id and the entry's.
pub(crate) fn stage(tx: &mut dyn Stager, made: Made<'_>) -> Result<(ObjectId, ObjectId), ToolError> {
    let brush = BrushRef { id: BrushId::new(FILL_BRUSH).map_err(|e| failed(&e))?, version: FILL_BRUSH_VERSION };
    let new_object = match &made.target {
        Target::New { .. } => Some(tx.allocate()?),
        Target::Replace { holders, .. } if holders.is_empty() => Some(tx.allocate()?),
        _ => None,
    };
    let entry_id = tx.allocate()?;
    let entry = Entry::polygon(PolygonEntry { id: entry_id, brush, seed: made.seed, mode: Mode::Add, body: made.body, tips: made.tips })
        .map_err(|e| ToolError::from_explain(&e))?;
    let map = tx.map()?.clone();
    let (limits, min_feature) = (map.meta().limits, Mu(map.meta().min_feature_mu));
    let insert = |tx: &mut dyn Stager, object: ObjectId, layer: Option<LayerId>, entry: Entry| -> Result<(), ToolError> {
        let outline = apply_entry(&Outline::empty(), &entry, None, min_feature, &limits)?.outline;
        let painted = Painted { base: None, entries: vec![entry], outline };
        let (core, name) = if made.lake { (CoreKind::WorldWater, "Lake") } else { (CoreKind::WorldLand, "Land") };
        let content = ObjectContent::new(name, Payload::Painted { kind: PaintedKind::Region, painted });
        tx.apply(Patch::ObjectInsert { core, layer, id: object, content })
    };
    let replace = |tx: &mut dyn Stager, object: ObjectId, painted: Painted| write_region(tx, &map, object, painted);
    let (object, replaced) = match &made.target {
        Target::New { layer, explicit } => {
            let object = new_object.ok_or(ToolError::Failed(Message::new("No id for the new region.")))?;
            insert(tx, object, explicit.then_some(*layer), entry)?;
            (object, None)
        }
        Target::Into(object) => {
            let painted = region(&map, *object)?;
            let applied = apply_entry(&painted.outline, &entry, None, min_feature, &limits)?;
            let mut entries = painted.entries.clone();
            entries.push(entry);
            replace(tx, *object, Painted { base: painted.base.clone(), entries, outline: applied.outline })?;
            (*object, None)
        }
        Target::Replace { record, holders, layer } => {
            let mut entry = Some(entry);
            let mut first = None;
            for (o, held) in holders {
                let painted = region(&map, *o)?;
                let mut entries = Vec::with_capacity(painted.entries.len());
                for e in &painted.entries {
                    if held.contains(&e.id()) {
                        // The new land takes the first replaced entry's place.
                        entries.extend(entry.take());
                    } else {
                        entries.push(e.clone());
                    }
                }
                first.get_or_insert(*o);
                if entries.is_empty() && painted.base.is_none() {
                    tx.apply(Patch::ObjectRemove { id: *o })?;
                } else {
                    let rebuilt = rebuild(tx, painted, entries, &map)?;
                    replace(tx, *o, rebuilt)?;
                }
            }
            let object = match (first, new_object, entry) {
                (Some(o), _, None) => o,
                (_, Some(o), Some(entry)) => {
                    insert(tx, o, Some(*layer), entry)?;
                    o
                }
                _ => return Err(ToolError::Failed(Message::new("Generated land found no place."))),
            };
            (object, Some(*record))
        }
    };
    if tx.cancel().is_cancelled() {
        return Err(ToolError::Cancelled);
    }
    let mut params = made
        .params
        .iter()
        .map(|(name, value)| Ok(RecipeParam { name: RefId::new(*name).map_err(|e| failed(&e))?, value: *value }))
        .collect::<Result<Vec<_>, ToolError>>()?;
    params.sort_by(|a, b| a.name.cmp(&b.name));
    let record = GenerationRecord {
        recipe: RefId::new(made.recipe).map_err(|e| failed(&e))?,
        recipe_version: made.recipe_version,
        seed: made.seed,
        params,
        packs: made.packs,
        outputs: vec![entry_id],
    };
    let mut records = tx.map()?.records().to_vec();
    match replaced.and_then(|i| records.get_mut(i)) {
        Some(slot) => *slot = record,
        None => records.push(record),
    }
    tx.apply(Patch::Records { records })?;
    tx.report_id("object", object)?;
    tx.report_id("entry", entry_id)?;
    tx.report_seed(made.seed)?;
    Ok((object, entry_id))
}

/// Writes land object `object` of `map` with its new stack `painted`: by what changed
/// (`format::painted_patch`, P1b-D3b), or whole when no such patch is found.
pub(crate) fn write_region(tx: &mut dyn Stager, map: &Map, object: ObjectId, painted: Painted) -> Result<(), ToolError> {
    tx.apply(region_patch(map, object, painted)?)
}

/// The patch of that.
pub(crate) fn region_patch(map: &Map, object: ObjectId, painted: Painted) -> Result<Patch, ToolError> {
    let old = map.object(object).ok_or(ToolError::Failed(Message::new("A land target went missing.")))?.content();
    let by_change = match &old.payload {
        Payload::Painted { kind: PaintedKind::Region, painted: before } => {
            fantasymapcraft_format::painted_patch(object, before, &painted, &mut fantasymapcraft_brush_model::outline::DeltaWork::default())
        }
        _ => None,
    };
    Ok(by_change.unwrap_or_else(|| Patch::ObjectReplace {
        id: object,
        content: ObjectContent { payload: Payload::Painted { kind: PaintedKind::Region, painted }, ..old.clone() },
    }))
}

/// What land `made` would re-arrange as it commits: staged on a copy of `map`, as its Keep stages
/// it, and the fills that adapt run on it (R5 AD1a).
pub(crate) fn rearranged(tx: &Tx<'_>, map: &Map, made: Made<'_>) -> Result<(Value, Vec<Message>), ToolError> {
    let mut scratch = crate::scatter::adapt::Scratch::new(map, tx.cancel(), tx.packs());
    stage(&mut scratch, made)?;
    crate::scatter::adapt::rearranged(tx, map, scratch)
}

// ---- the land generator -----------------------------------------------------------------------

/// `land` moved by `by`: its rings put on the grid again where they are.
pub(crate) fn shifted(land: MultiPolygon, by: GridPoint, map: &Map) -> Result<MultiPolygon, ToolError> {
    if by == GridPoint::new(0, 0) {
        return Ok(land);
    }
    let limits = map.meta().limits;
    let ring = |r: &Ring| -> Result<Ring, ToolError> {
        let points = r
            .points()
            .iter()
            .map(|p| match (p.x.checked_add(by.x), p.y.checked_add(by.y)) {
                (Some(x), Some(y)) => Ok(GridPoint::new(x, y)),
                _ => Err(ToolError::Failed(Message::new("Generated land left the grid."))),
            })
            .collect::<Result<Vec<_>, ToolError>>()?;
        Ring::new(points, &limits).map_err(|e| failed(&e))
    };
    let polygons = land
        .polygons()
        .iter()
        .map(|p| Ok(Polygon::new(ring(p.outer())?, p.holes().iter().map(ring).collect::<Result<Vec<_>, ToolError>>()?)))
        .collect::<Result<Vec<_>, ToolError>>()?;
    Ok(MultiPolygon::new(polygons))
}

/// The box land is made for: the map, or round the area asked for, with what of that is on the map.
struct Place {
    min: GridPoint,
    max: GridPoint,
    area: Option<MultiPolygon>,
}

impl Place {
    fn new(map: &Map, request: &Request) -> Result<Place, ToolError> {
        let (extent, limits) = (map.meta().extent, map.meta().limits);
        let (min, max) = (extent.min(), extent.max());
        let Some((shape, _)) = given_area(map, request.polygon.as_ref(), request.lasso.as_ref(), request.object, None)? else {
            return Ok(Place { min, max, area: None });
        };
        let page = MultiPolygon::from_loops(&[[min, GridPoint::new(max.x, min.y), max, GridPoint::new(min.x, max.y)]], &limits, &BooleanBudget::default())
            .map_err(|e| failed(&e))?;
        let area = boolean(&shape, &page, BoolOp::Intersection, &limits, &BooleanBudget::default()).map_err(|e| failed(&e))?;
        let Some(around) = area.bounds() else {
            return Err(ToolError::Failed(Message::new("The area lies outside the map: land is made on the map only.")));
        };
        // A thin area's box is made as wide as the generator needs: the land keeps to the area.
        let (min, max) = (around.min(), around.max());
        let (w, h) = (max.x - min.x, max.y - min.y);
        let least = (w.max(h) / MAX_ASPECT as i64 + 1).max((MIN_SIDE_MU * QUANTA_PER_MU as f64) as i64);
        Ok(Place { min, max: GridPoint::new(min.x + w.max(least), min.y + h.max(least)), area: Some(area) })
    }
}

/// A generation for `request` in `place` on `map` with `seed`: the land placed on the map and its report.
fn land_for(tx: &Tx<'_>, map: &Map, request: &Request, place: &Place, seed: Seed) -> Result<(MultiPolygon, LandReport), ToolError> {
    let min = place.min;
    let side = |a: i64, b: i64| Mu((b - a) as f64 / QUANTA_PER_MU as f64);
    let params = request.land(side(min.x, place.max.x), side(min.y, place.max.y));
    if tx.cancel().is_cancelled() {
        return Err(ToolError::Cancelled);
    }
    // Commands run on the session's thread: the jobs one after another, in order.
    let (limits, workers) = (map.meta().limits, fantasymapcraft_derive::InOrder);
    let land = match &place.area {
        None => generate_land(&params, seed, &limits, &workers),
        Some(area) => {
            let area = shifted(area.clone(), GridPoint::new(-min.x, -min.y), map)?;
            generate_land_within(&params, &area, seed, &limits, &workers)
        }
    }
    .map_err(|e| failed(&e))?;
    if tx.cancel().is_cancelled() {
        return Err(ToolError::Cancelled);
    }
    if land.land.is_empty() {
        return Err(ToolError::Failed(Message::new("The generator made no land at this land share: raise the land share.")));
    }
    Ok((shifted(land.land, min, map)?, land.report))
}

fn report_json(r: &LandReport) -> Value {
    json!({
        "land_share": r.land_share, "asked_share": r.asked_share, "share_met": r.share_met(), "landmasses": r.landmasses,
        "asked": r.asked, "islets": r.islets, "left_out": r.left_out, "vertices": r.vertices,
    })
}

/// What both commands report about land: its size, digest and bounds.
pub(crate) fn land_json(land: &MultiPolygon) -> Value {
    json!({
        "digest": preview::land_digest(land),
        "rings": land.rings().count(),
        "vertices": land.rings().map(|r| r.points().len()).sum::<usize>(),
        "bounds": land.bounds().map(fantasymapcraft_engine::tools::rect_json),
    })
}

fn params_of(r: &Request, place: &Place) -> Vec<(&'static str, f64)> {
    let mu = |q: i64| q as f64 / QUANTA_PER_MU as f64;
    let mut params = vec![
        ("land_share", r.land_share),
        ("roughness", r.roughness),
        ("landmasses", f64::from(r.landmasses)),
        ("size_spread", r.size_spread),
        ("detail", f64::from(r.detail)),
        ("x0", mu(place.min.x)),
        ("y0", mu(place.min.y)),
        ("x1", mu(place.max.x)),
        ("y1", mu(place.max.y)),
    ];
    if place.area.is_some() {
        params.push(("in_area", 1.0));
    }
    params
}

/// The objects a generation depends on: its target's, and the one whose area it keeps to.
fn reads(target: &Target, request: &Request) -> Vec<ObjectId> {
    let mut out = target.reads();
    out.extend(request.object.and_then(ObjectId::from_raw));
    out.sort_unstable();
    out.dedup();
    out
}

fn basis<'a>(request: &'a [u8; 32], reads: &'a [ObjectId], loaded: &'a [std::sync::Arc<fantasymapcraft_pack::Pack>]) -> Basis<'a> {
    Basis {
        recipe: LAND_RECIPE.id,
        recipe_version: LAND_RECIPE.version,
        request: *request,
        packs: &[],
        objects: reads,
        layers: &[],
        many: &[],
        adapting: Some(loaded),
        locks: &[],
    }
}

fn generate_deps(p: &Value, map: Option<&Map>) -> ReadWriteSet {
    match parse_params::<GenerateWorld>(p) {
        Ok(p) => {
            let mut rw = deps(map, LAND_RECIPE.id, p.into, p.layer, p.replace, p.stamp.is_some());
            if let Some(o) = p.object.and_then(ObjectId::from_raw) {
                rw.reads.insert(Key::Object(o));
            }
            rw
        }
        Err(_) => ReadWriteSet::edits(Keys::of([Key::Core(CoreKind::WorldLand)]), 2),
    }
}

fn generate(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<GenerateWorld>(params)?;
    let r = request_of!(p);
    let digest = preview::request(LAND_RECIPE.id, &r)?;
    let map = tx.map()?.clone();
    let seed = match preview::seed_of(p.seed, p.stamp.as_ref())? {
        Some(s) => s,
        None => tx.transaction_seed()?,
    };
    if let Some(held) = &p.stamp {
        preview::hold(held, &map, &basis(&digest, &[], tx.packs()))?;
    }
    let target = preview::resolved(p.stamp.as_ref(), target(&map, LAND_RECIPE.id, r.into, r.layer, r.replace))?;
    if let Some(held) = &p.stamp {
        let reads = reads(&target, &r);
        preview::keep(held, &preview::stamp(&map, seed, &basis(&digest, &reads, tx.packs()))?)?;
    }
    let place = preview::resolved(p.stamp.as_ref(), Place::new(&map, &r))?;
    let (body, report) = land_for(tx, &map, &r, &place, seed)?;
    let land = land_json(&body);
    let where_ = target.json();
    let (object, _) = stage(
        tx,
        Made {
            target,
            body,
            seed,
            recipe: LAND_RECIPE.id,
            recipe_version: LAND_RECIPE.version,
            lake: false,
            params: params_of(&r, &place),
            tips: None,
            packs: Vec::new(),
        },
    )?;
    let mut outcome = Outcome::value(json!({ "object": object.raw(), "target": where_, "land": land, "report": report_json(&report) }));
    outcome.notices.extend(report.note());
    Ok(outcome)
}

/// The stamp `world.generate` with `params` (its seed among them) commits by on `map`: for a caller that ran the
/// command itself on a copy of the map to show its land, and keeps what it showed. The parameters are checked, not
/// the land made.
pub fn stamp_for(map: &Map, loaded: &[std::sync::Arc<fantasymapcraft_pack::Pack>], params: &Value) -> Result<Stamp, ToolError> {
    let p = parse_params::<GenerateWorld>(params)?;
    let r = request_of!(p);
    let digest = preview::request(LAND_RECIPE.id, &r)?;
    let target = target(map, LAND_RECIPE.id, r.into, r.layer, r.replace)?;
    let seed = p.seed.map(Seed).ok_or(fantasymapcraft_engine::invalid!("seed", "must be given"))?;
    preview::stamp(map, seed, &basis(&digest, &reads(&target, &r), loaded))
}

fn preview_world(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<PreviewWorld>(params)?;
    let r = request_of!(p);
    let digest = preview::request(LAND_RECIPE.id, &r)?;
    let map = tx.map()?.clone();
    let target = target(&map, LAND_RECIPE.id, r.into, r.layer, r.replace)?;
    let seed = p.seed.map_or_else(|| preview::default_seed(map.meta().seed, &digest), Seed);
    let place = Place::new(&map, &r)?;
    let (body, report) = land_for(tx, &map, &r, &place, seed)?;
    let reads = reads(&target, &r);
    let stamp = preview::stamp(&map, seed, &basis(&digest, &reads, tx.packs()))?;
    let mut value = json!({
        "seed": seed.0, "recipe": { "id": LAND_RECIPE.id, "version": LAND_RECIPE.version }, "target": target.json(),
        "land": land_json(&body), "report": report_json(&report), "stamp": stamp,
    });
    if p.geometry {
        value["geometry"] = preview::rings_json(&body);
    }
    // What the land would re-arrange as it commits, staged as its Keep stages it (R5 AD1a).
    let made = Made {
        target,
        body,
        seed,
        recipe: LAND_RECIPE.id,
        recipe_version: LAND_RECIPE.version,
        lake: false,
        params: params_of(&r, &place),
        tips: None,
        packs: Vec::new(),
    };
    let (step, said) = rearranged(tx, &map, made)?;
    let mut outcome = Outcome::value(crate::scatter::with_rearranged(value, &(step, Vec::new())));
    outcome.notices.extend(report.note());
    outcome.notices.extend(said);
    Ok(outcome)
}
