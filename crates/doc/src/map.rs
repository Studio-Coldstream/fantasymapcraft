//! The map: one immutable version of a document, and the pure edits that make the next one
//! (architecture §2.1, §3.4).
//!
//! Every edit borrows a version and returns a new one; the version it started from is never
//! changed, so the engine keeps old versions for undo by keeping the values. Versions share what
//! an edit did not touch: the object store chunk by chunk ([`ObjectStore`]), the layer tree, the
//! pack list and the paper behind their own `Arc`s.
//!
//! **Written form.** The layer tree is written without its objects; each object is written with
//! the user layer it is in, in stacking order. So every object is in exactly one user layer by
//! construction, and the placements a reader indexes are exactly the objects, whose list stops
//! reading at [`MAX_OBJECTS`].
//!
//! **Ids.** Layers, groups, objects, the paper and the ids inside payloads (a painted stack's
//! entries and base runs, [`crate::Payload::nested_ids`]) all come from the one allocator and are
//! unique across the map; reading raises the allocator past every one of them, and past the ids a
//! payload names (a line's junctions and what its ends join, an instance's fill, a realm's parent,
//! a fill area's sources, [`crate::Payload::reserved_ids`]), which are references and need not be
//! unique. A generation record names the objects it made; it owns no
//! id.
//!
//! **Status: P0c skeleton.** Layer edits copy the layer list (its object id lists included), and
//! finding an object's layer and the ids in use are scans: all linear in the map's size, which is
//! enough until the engine measures otherwise. Not here yet: display units, the
//! history and the commands (engine).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use fantasymapcraft_base::{Limits, MapId, ObjectId, Seed};
use fantasymapcraft_brush_model::CheckWork;
use fantasymapcraft_geom::{CellSize, GridPoint, GridRect};
use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::check::{bounded_list, bounded_str, count, len64, range, stored_struct, text};
use crate::layer::{FULL_OPACITY, Gathered, MAX_NAME, MAX_OBJECTS, max_nodes, name_str};
use crate::{
    Bookkeeping, CoreKind, CoreLayer, DocError, LayerId, LayerNode, MapKind, MapLook, MapSettings, NodeKind, Object, ObjectContent, ObjectStore, PackItemRef,
    PaperSheet, Payload, RefId, ReferencePicture, ReferencePlace, SemanticHash,
};

#[cfg(test)]
mod history_tests;
#[cfg(test)]
mod replacement_tests;

/// The longest map title, in bytes.
pub const MAX_TITLE: u64 = 1024;
/// The most core layers a map lists: what a reader takes, whatever its kind has.
pub const MAX_CORE_LAYERS: u64 = 16;
/// The most packs a map names.
pub const MAX_PACKS: u64 = 256;
/// The most generation records a map keeps.
pub const MAX_RECORDS: u64 = 1024;
/// The most parameters one generation record keeps.
pub const MAX_RECORD_PARAMS: u64 = 256;

bounded_str!(title_str, "title", MAX_TITLE);
bounded_list!(max_packs, "packs", MAX_PACKS);
bounded_list!(max_core_layers, "layers", MAX_CORE_LAYERS);
bounded_list!(max_objects, "objects", MAX_OBJECTS);
bounded_list!(max_records, "generation records", MAX_RECORDS);
bounded_list!(max_record_params, "generation record params", MAX_RECORD_PARAMS);
bounded_list!(max_record_outputs, "generation record outputs", MAX_OBJECTS);

/// A Battle map's cell grid: square cells of a power-of-two side in quanta (§2.4), and optionally how long a
/// cell's side is in the world (R7 §3: a grid in feet or metres).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CellGrid {
    pub size: CellSize,
    pub units: Option<GridUnits>,
}

impl CellGrid {
    /// A grid of cells of `size`, with no units.
    pub fn new(size: CellSize) -> CellGrid {
        CellGrid { size, units: None }
    }
}

/// A unit of length in the world.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LengthUnit {
    Feet,
    Metres,
}

/// The greatest length of a cell's side in the world, in its unit.
pub const MAX_CELL_AMOUNT: f64 = 1000.0;

/// How long a cell's side is in the world: `amount` (more than 0, at most [`MAX_CELL_AMOUNT`]) of `unit`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GridUnits {
    #[schemars(range(max = MAX_CELL_AMOUNT), extend("exclusiveMinimum" = 0))]
    pub amount: f64,
    pub unit: LengthUnit,
}

/// The side of a Battle map's cell when the map stores no grid (R7 B5): 2¹⁶ quanta, 64 map units, standing for
/// 5 ft (D13 Q7's feet; metres come with the stored grid's units). A new Battle map's symbol scale is this side in
/// map units ([`crate::MapSettings::scale_of`]), so a pack's Battle sizes, in 1/1024ths of a cell, are cells on it.
pub const DEFAULT_CELL_LOG2: u32 = 16;

/// [`DEFAULT_CELL_LOG2`]'s side in map units.
pub const DEFAULT_CELL_MU: f64 = (1u64 << (DEFAULT_CELL_LOG2 - 10)) as f64;

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
/// The square cells of a map, and how long a cell's side is in the world.
struct RawCellGrid {
    /// A cell is two to this power quanta wide.
    #[schemars(range(min = 0, max = 62))]
    log2: u32,
    /// How long a cell's side is; not said when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    units: Option<GridUnits>,
}

impl Serialize for CellGrid {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        RawCellGrid { log2: self.size.log2(), units: self.units }.serialize(s)
    }
}

impl JsonSchema for CellGrid {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "CellGrid".into()
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        RawCellGrid::json_schema(generator)
    }
}

impl<'de> Deserialize<'de> for CellGrid {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let raw = RawCellGrid::deserialize(d)?;
        if let Some(u) = raw.units
            && !(u.amount.is_finite() && u.amount > 0.0 && u.amount <= MAX_CELL_AMOUNT)
        {
            return Err(serde::de::Error::custom(DocError::OutOfRange { field: "grid units" }));
        }
        let size = CellSize::new(raw.log2).map_err(serde::de::Error::custom)?;
        Ok(CellGrid { size, units: raw.units })
    }
}

/// A rectangle written as `[min x, min y, max x, max y]`, corners in that order.
mod rect_serde {
    use super::*;

    pub fn serialize<S: Serializer>(r: &GridRect, s: S) -> Result<S::Ok, S::Error> {
        [r.min().x, r.min().y, r.max().x, r.max().y].serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<GridRect, D::Error> {
        let [x0, y0, x1, y1] = <[i64; 4]>::deserialize(d)?;
        if x0 < x1 && y0 < y1 { Ok(GridRect::new(GridPoint::new(x0, y0), GridPoint::new(x1, y1))) } else { Err(serde::de::Error::custom(DocError::BadExtent)) }
    }
}

stored_struct! {
    /// What the map is (§2.1, §2.4).
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub struct MapMeta via RawMapMeta = "RawMapMeta", checked |m| m.validate();
    {
        /// The map's identity (it names the recovery folder). Not content: the semantic hash
        /// leaves it out.
        pub id: MapId,
        pub kind: MapKind,
        /// At most [`MAX_TITLE`] bytes.
        #[serde(deserialize_with = "title_str")]
        #[schemars(length(max = MAX_TITLE))]
        pub title: String,
        /// The drawing area, in quanta, inside the limits and not empty.
        #[serde(with = "rect_serde")]
        #[schemars(with = "[i64; 4]", inner(range(min = -fantasymapcraft_brush_model::outline::MAX_COORDINATE, max = fantasymapcraft_brush_model::outline::MAX_COORDINATE)))]
        pub extent: GridRect,
        /// The visible map seed (E3).
        pub seed: Seed,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub grid: Option<CellGrid>,
        /// The smallest feature worth keeping, in map units: more than 0, at most the extent
        /// limit. Feeds the flattening tolerance (B.6).
        #[schemars(range(max = fantasymapcraft_base::limits::MAX_EXTENT_MU_CEILING), extend("exclusiveMinimum" = 0))]
        pub min_feature_mu: f64,
        pub limits: Limits,
    }
}

impl MapMeta {
    pub fn validate(&self) -> Result<(), DocError> {
        text("title", &self.title, MAX_TITLE)?;
        let (min, max) = (self.extent.min(), self.extent.max());
        if min.x >= max.x || min.y >= max.y || min.check(&self.limits).is_err() || max.check(&self.limits).is_err() {
            return Err(DocError::BadExtent);
        }
        if let Some(u) = self.grid.and_then(|g| g.units) {
            range("grid units", u.amount, 0.0, MAX_CELL_AMOUNT)?;
            if u.amount <= 0.0 {
                return Err(DocError::OutOfRange { field: "grid units" });
            }
        }
        // The limit is at most 2²⁰ map units, exactly an f64.
        let most = self.limits.max_extent_mu() as f64;
        if self.min_feature_mu > 0.0 { range("min_feature_mu", self.min_feature_mu, 0.0, most) } else { Err(DocError::OutOfRange { field: "min_feature_mu" }) }
    }
}

/// A pack the map uses, exactly: id, version and content hash (§6.4). Opaque here; `pack`
/// resolves it.
///
/// Two references are equal by these three alone: `name` is only for a person to read, says nothing that the content does not, and is
/// no part of the map's content (the semantic hash leaves it out).
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PackRef {
    pub id: RefId,
    pub version: u32,
    pub content_hash: [u8; 32],
    /// What a pack made by others calls itself, for whoever does not have it: its maker's words, shown beside the id and never gone by. In the
    /// map's own list of packs alone; none for the app's own packs, whose ids have no dot. 1 to 64 characters on one line, none of which turns
    /// the direction of text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1, max = MAX_PACK_NAME))]
    pub name: Option<String>,
}

/// The longest [`PackRef::name`], in characters.
pub const MAX_PACK_NAME: usize = 64;

impl PackRef {
    fn told(&self) -> (&RefId, u32, &[u8; 32]) {
        (&self.id, self.version, &self.content_hash)
    }

    /// The reference as it stands outside the map's list of packs.
    pub fn unnamed(self) -> PackRef {
        PackRef { name: None, ..self }
    }

    /// Whether `name` may be there and be what it is.
    fn check_name(&self) -> Result<(), DocError> {
        let Some(name) = &self.name else { return Ok(()) };
        let fits = (1..=MAX_PACK_NAME).contains(&name.chars().count()) && !name.trim().is_empty() && !name.chars().any(crate::unwritable);
        if fits && self.id.as_str().contains('.') { Ok(()) } else { Err(DocError::PackName) }
    }
}

impl PartialEq for PackRef {
    fn eq(&self, other: &PackRef) -> bool {
        self.told() == other.told()
    }
}

impl Eq for PackRef {}

impl PartialOrd for PackRef {
    fn partial_cmp(&self, other: &PackRef) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for PackRef {
    fn cmp(&self, other: &PackRef) -> std::cmp::Ordering {
        self.told().cmp(&other.told())
    }
}

impl std::hash::Hash for PackRef {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.told().hash(state);
    }
}

/// One parameter a generator was run with: its name and value.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RecipeParam {
    pub name: RefId,
    /// A finite number.
    pub value: f64,
}

stored_struct! {
    /// What a generator made, and how (architecture §2.1, HP-08, §5.4): the recipe and its
    /// version, the seed, the parameters and the packs it ran with, and the objects it made.
    /// Opening a map never runs it again; generating again reads it ("replace generated land
    /// only", N-W-02). The objects it names may since have been deleted.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub struct GenerationRecord via RawGenerationRecord = "RawGenerationRecord", checked |r| r.validate();
    {
        pub recipe: RefId,
        pub recipe_version: u32,
        pub seed: Seed,
        /// At most [`MAX_RECORD_PARAMS`], by name, names unique.
        #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "max_record_params")]
        #[schemars(length(max = MAX_RECORD_PARAMS))]
        pub params: Vec<RecipeParam>,
        /// The packs it used, exactly: at most [`MAX_PACKS`], by id, ids unique.
        #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "max_packs")]
        #[schemars(length(max = MAX_PACKS))]
        pub packs: Vec<PackRef>,
        /// The objects it made, at most [`MAX_OBJECTS`], in increasing order.
        #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "max_record_outputs")]
        #[schemars(length(max = MAX_OBJECTS))]
        pub outputs: Vec<ObjectId>,
    }
}

impl GenerationRecord {
    pub fn validate(&self) -> Result<(), DocError> {
        count("generation record params", self.params.len(), 0, MAX_RECORD_PARAMS)?;
        if !self.params.windows(2).all(|w| matches!(w, [a, b] if a.name < b.name)) {
            return Err(DocError::OutOfRange { field: "generation record params" });
        }
        if self.params.iter().any(|p| !p.value.is_finite()) {
            return Err(DocError::OutOfRange { field: "generation record param value" });
        }
        check_packs(&self.packs)?;
        self.packs.iter().try_for_each(crate::object::no_name)?;
        count("generation record outputs", self.outputs.len(), 0, MAX_OBJECTS)?;
        if self.outputs.windows(2).all(|w| matches!(w, [a, b] if a < b)) { Ok(()) } else { Err(DocError::OutOfRange { field: "generation record outputs" }) }
    }
}

fn check_records(records: &[GenerationRecord]) -> Result<(), DocError> {
    count("generation records", records.len(), 0, MAX_RECORDS)?;
    records.iter().try_for_each(GenerationRecord::validate)
}

/// Which part of the layer tree a visibility or lock edit is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayerTarget {
    Core(CoreKind),
    Node(LayerId),
}

/// One version of a map. Cheap to clone; never changed in place (see the [module](self) docs).
#[derive(Clone, Debug)]
pub struct Map {
    // Crate-visible so the semantic hash takes the map apart with a full pattern.
    pub(crate) meta: Arc<MapMeta>,
    pub(crate) look: Arc<MapLook>,
    pub(crate) packs: Arc<Vec<PackRef>>,
    pub(crate) layers: Arc<Vec<CoreLayer>>,
    pub(crate) objects: ObjectStore,
    pub(crate) paper: Option<Arc<PaperSheet>>,
    pub(crate) reference: Option<Arc<ReferencePicture>>,
    pub(crate) settings: MapSettings,
    pub(crate) records: Arc<Vec<GenerationRecord>>,
}

/// Whether a layer of kind `core` may hold `payload`: its kind, and for an area of ground one that lies there.
fn holds(core: CoreKind, payload: &Payload) -> bool {
    core.accepts(payload.kind()) && !matches!(payload, Payload::Surface(s) if !s.kind.lies_in(core))
}

impl Map {
    /// A new, empty map of `meta.kind`: the core layers it is made with ([`MapKind::first_core_kinds`]), each with one user layer named after it
    /// to insert into, the paper layer locked (D19), no paper sheet yet, clipping on (D17a).
    pub fn new(meta: MapMeta, bk: &mut Bookkeeping) -> Result<Map, DocError> {
        meta.validate()?;
        let mut layers = Vec::new();
        for &kind in meta.kind.first_core_kinds() {
            layers.push(CoreLayer::empty(kind, LayerId(bk.ids.allocate()?)));
        }
        let settings = MapSettings::default();
        Ok(Map {
            meta: Arc::new(meta),
            look: Arc::default(),
            packs: Arc::default(),
            layers: Arc::new(layers),
            objects: ObjectStore::default(),
            paper: None,
            reference: None,
            settings,
            records: Arc::default(),
        })
    }

    pub fn meta(&self) -> &MapMeta {
        &self.meta
    }

    pub fn kind(&self) -> MapKind {
        self.meta.kind
    }

    /// The side of a cell, in quanta: the stored grid's, else [`DEFAULT_CELL_LOG2`]'s (R7 B5). Any kind of map
    /// answers; only a Battle map's props and snapping read it.
    pub fn cell_side(&self) -> i64 {
        self.meta.grid.map_or(1 << DEFAULT_CELL_LOG2, |g| g.size.side())
    }

    /// The map's look, by group, with its overrides (R4 K1, [`crate::look`]). A caller that knows
    /// one look per map reads [`MapLook::uniform_look`]; one that needs a group,
    /// [`MapLook::group`].
    pub fn look(&self) -> &MapLook {
        &self.look
    }

    pub fn packs(&self) -> &[PackRef] {
        &self.packs
    }

    /// The core layers, bottom to top.
    pub fn layers(&self) -> &[CoreLayer] {
        &self.layers
    }

    pub fn layer(&self, kind: CoreKind) -> Option<&CoreLayer> {
        self.layers.iter().find(|l| l.kind == kind)
    }

    pub fn objects(&self) -> &ObjectStore {
        &self.objects
    }

    pub fn object(&self, id: ObjectId) -> Option<&Arc<Object>> {
        self.objects.get(id)
    }

    pub fn paper(&self) -> Option<&PaperSheet> {
        self.paper.as_deref()
    }

    /// The picture under the map to trace; nothing drawn of the map reads it.
    pub fn reference(&self) -> Option<&ReferencePicture> {
        self.reference.as_deref()
    }

    /// How long the map's longer side is, in map units.
    pub fn longer_side_mu(&self) -> f64 {
        let e = self.meta.extent;
        (e.max().x - e.min().x).max(e.max().y - e.min().y) as f64 / fantasymapcraft_base::QUANTA_PER_MU as f64
    }

    /// Whether it is a World map made with a size of their own for its names ([`MapSettings::fitted`]).
    pub fn is_fitted(&self) -> bool {
        self.settings().fitted(self.kind(), self.longer_side_mu())
    }

    /// The symbol scale it had when it was made ([`MapSettings::first_symbol_scale`]).
    pub fn first_symbol_scale(&self) -> f64 {
        self.settings().first_symbol_scale(self.kind(), self.longer_side_mu())
    }

    /// The symbol scale a new map of its kind and size has, whatever this one stores or had when it was made: what a person is told this
    /// one's beside, which so does not change as its settings are edited.
    pub fn usual_symbol_scale(&self) -> f64 {
        MapSettings::scale_for_extent(self.kind(), self.longer_side_mu())
    }

    pub fn settings(&self) -> &MapSettings {
        &self.settings
    }

    /// The generation records, oldest first.
    pub fn records(&self) -> &[GenerationRecord] {
        &self.records
    }

    /// The highest allocated (not derived) id the map uses: layer, group, object, paper, or
    /// inside a payload, named by one ([`crate::Payload::reserved_ids`]), or recorded as a
    /// generator's output (even after deletion). An id allocator
    /// that persists with the map must be past it.
    pub fn max_id(&self) -> Option<ObjectId> {
        let outputs = self.records.iter().flat_map(|r| r.outputs.iter().copied());
        self.max_content_id().into_iter().chain(outputs).filter(|id| !id.is_derived()).max()
    }

    /// The highest id in the content, excluding historical generation outputs. Kept separate
    /// so a bundle reader can repair a historical floor without concealing damaged live content.
    fn max_content_id(&self) -> Option<ObjectId> {
        let named = self.objects.iter().flat_map(|o| o.content.payload.reserved_ids());
        self.ids_in_use(None).into_iter().chain(named).filter(|id| !id.is_derived()).max()
    }

    /// Whether this version and `other` share their layer tree: the same allocation, so it is
    /// equal without comparing it.
    pub fn shares_layers(&self, other: &Map) -> bool {
        Arc::ptr_eq(&self.layers, &other.layers)
    }

    /// The canonical hash of the undoable content ([`crate::hash`]).
    pub fn semantic_hash(&self) -> SemanticHash {
        crate::hash::semantic_hash(self)
    }

    // ---- where things are -------------------------------------------------------------------

    /// The core layer and user layer an object is in.
    fn place_of(&self, id: ObjectId) -> Option<(usize, LayerId)> {
        self.layers.iter().enumerate().find_map(|(i, c)| c.nodes.iter().find(|n| n.objects().contains(&id)).map(|n| (i, n.id)))
    }

    fn core_index(&self, kind: CoreKind) -> Result<usize, DocError> {
        self.layers.iter().position(|l| l.kind == kind).ok_or(DocError::WrongCoreLayers { kind: self.meta.kind })
    }

    /// Whether the map uses `id` anywhere [`Map::ids_in_use`] looks, without collecting them.
    fn uses_id(&self, id: ObjectId, work: &mut u64) -> bool {
        self.objects.contains(id)
            || self.paper.as_ref().is_some_and(|p| p.id == id)
            || self.layers.iter().flat_map(|c| &c.nodes).any(|n| {
                *work = work.saturating_add(1);
                n.id.0 == id
            })
            || self.objects.any(|o| {
                *work = work.saturating_add(1);
                o.content.payload.nested_ids().any(|n| n == id)
            })
    }

    /// Every id the map uses: layers and groups, objects, the ids inside their payloads (except
    /// those of object `except`, whose content an edit replaces) and the paper.
    fn ids_in_use(&self, except: Option<ObjectId>) -> BTreeSet<ObjectId> {
        self.ids_in_use_counting(except, &mut 0)
    }

    /// [`Map::ids_in_use`], adding to `work` the ids it collected.
    fn ids_in_use_counting(&self, except: Option<ObjectId>, work: &mut u64) -> BTreeSet<ObjectId> {
        let mut ids: BTreeSet<ObjectId> = self.layers.iter().flat_map(|c| c.nodes.iter().map(|n| n.id.0)).collect();
        for o in self.objects.iter() {
            ids.insert(o.id);
            if Some(o.id) != except {
                ids.extend(o.content.payload.nested_ids());
            }
        }
        ids.extend(self.paper.as_ref().map(|p| p.id));
        *work = work.saturating_add(len64(ids.len()));
        ids
    }

    // ---- edits --------------------------------------------------------------------------------

    /// Whether `core` is a layer of this map's kind that it does not have yet: an edit that needs it adds it first ([`Map::with_core`]).
    pub fn lacks_core(&self, core: CoreKind) -> bool {
        core.map_kind() == self.meta.kind && self.layer(core).is_none()
    }

    /// This map with the core layer `core` it lacks ([`Map::lacks_core`]), empty, in its place among its kind's, its user layer under `id`.
    /// The id is one allocated for it, now or before an undo, so the allocator is not asked; it must not be in use.
    pub fn with_core(&self, core: CoreKind, id: LayerId) -> Result<Map, DocError> {
        if !self.lacks_core(core) {
            return Err(DocError::WrongCoreLayers { kind: self.meta.kind });
        }
        if id.0.is_derived() || self.ids_in_use(None).contains(&id.0) {
            return Err(DocError::DuplicateId { id: id.0 });
        }
        let mut layers = (*self.layers).clone();
        let place = |k: CoreKind| self.meta.kind.core_kinds().iter().position(|c| *c == k);
        let at = layers.iter().position(|l| place(l.kind) > place(core)).unwrap_or(layers.len());
        layers.insert(at, CoreLayer::empty(core, id));
        Ok(Map { layers: Arc::new(layers), ..self.clone() })
    }

    /// This map without the later core layer `core` ([`CoreKind::is_later`]), as it was before [`Map::with_core`]: only as empty as that made
    /// it, for undo.
    pub fn without_core(&self, core: CoreKind) -> Result<Map, DocError> {
        let i = self.core_index(core)?;
        let c = self.layers.get(i).ok_or(DocError::WrongCoreLayers { kind: self.meta.kind })?;
        if !core.is_later() {
            return Err(DocError::WrongCoreLayers { kind: self.meta.kind });
        }
        if *c != CoreLayer::empty(core, c.insert_into) {
            return Err(DocError::NotEmpty { id: c.insert_into });
        }
        let mut layers = (*self.layers).clone();
        layers.remove(i);
        Ok(Map { layers: Arc::new(layers), ..self.clone() })
    }

    /// This map with another title.
    pub fn with_title(&self, title: impl Into<String>) -> Result<Map, DocError> {
        let meta = MapMeta { title: title.into(), ..(*self.meta).clone() };
        meta.validate()?;
        Ok(Map { meta: Arc::new(meta), ..self.clone() })
    }

    /// This map with another look, whole (every group and the overrides; [`MapLook::default`]:
    /// the app's default) and pack list (sorted, unique ids), which must list every pack a group
    /// names, but for a look of one pack item in every group and no overrides, as before K1
    /// ([`MapLook::check_packs`]).
    pub fn with_look(&self, look: MapLook, packs: Vec<PackRef>) -> Result<Map, DocError> {
        check_packs(&packs)?;
        look.validate()?;
        look.check_packs(&packs)?;
        if let Some(item) = &self.settings.ground_drawn_as {
            Self::check_drawing_pack(item, &packs)?;
        }
        for object in self.objects.iter() {
            Self::check_drawings(&object.content, &packs)?;
        }
        Ok(Map { look: Arc::new(look), packs: Arc::new(packs), ..self.clone() })
    }

    /// This map with other settings.
    pub fn with_settings(&self, settings: MapSettings) -> Result<Map, DocError> {
        settings.validate()?;
        if let Some(item) = &settings.ground_drawn_as {
            Self::check_drawing_pack(item, &self.packs)?;
        }
        Ok(Map { settings, ..self.clone() })
    }

    /// This map with these generation records (oldest first), replacing the ones it had.
    pub fn with_records(&self, records: Vec<GenerationRecord>) -> Result<Map, DocError> {
        check_records(&records)?;
        Ok(Map { records: Arc::new(records), ..self.clone() })
    }

    /// This map with another paper sheet, or none. A property edit of the singleton: the paper
    /// layer's lock does not refuse it (D19). Battle maps have no paper.
    pub fn with_paper(&self, paper: Option<PaperSheet>) -> Result<Map, DocError> {
        if let Some(p) = &paper {
            if !self.meta.kind.has_paper() {
                return Err(DocError::NoPaperHere);
            }
            p.validate()?;
            let same = self.paper.as_ref().is_some_and(|old| old.id == p.id);
            if !same && self.ids_in_use(None).contains(&p.id) {
                return Err(DocError::DuplicateId { id: p.id });
            }
        }
        Ok(Map { paper: paper.map(Arc::new), ..self.clone() })
    }

    /// This map with another reference picture, or none.
    pub fn with_reference(&self, picture: Option<ReferencePicture>) -> Result<Map, DocError> {
        if let Some(p) = &picture {
            p.validate()?;
            p.check_limits(&self.meta.limits)?;
        }
        Ok(Map { reference: picture.map(Arc::new), ..self.clone() })
    }

    /// This map with its reference picture laid as `place` says.
    pub fn with_reference_place(&self, place: ReferencePlace) -> Result<Map, DocError> {
        let old = self.reference().ok_or(DocError::NoReference)?;
        self.with_reference(Some(ReferencePicture { place, ..old.clone() }))
    }

    /// This map with a new user layer (`group: false`) or group in core layer `core`, inside
    /// `parent` (a group of that core layer) or at its top level, on top of the core layer's whole list:
    /// one in a group with something over it is a step of an edit, which then moves it to its group
    /// ([`Map::check_groups`]).
    /// Refused when the core layer, or the parent or a group it is in, is locked.
    pub fn with_new_node(
        &self,
        core: CoreKind,
        parent: Option<LayerId>,
        name: impl Into<String>,
        group: bool,
        bk: &mut Bookkeeping,
    ) -> Result<(Map, LayerId), DocError> {
        let i = self.core_index(core)?;
        let c = self.layers.get(i).ok_or(DocError::WrongCoreLayers { kind: self.meta.kind })?;
        if parent.map_or(c.locked, |p| c.is_locked(p)) {
            return Err(DocError::Locked { what: "layer" });
        }
        let id = LayerId(fresh_id(&self.ids_in_use(None), bk)?);
        let mut node = LayerNode::layer(id, parent, name);
        if group {
            node.kind = NodeKind::Group;
        }
        let mut layers = (*self.layers).clone();
        let c = layers.get_mut(i).ok_or(DocError::WrongCoreLayers { kind: self.meta.kind })?;
        c.nodes.push(node);
        c.validate()?;
        Ok((Map { layers: Arc::new(layers), ..self.clone() }, id))
    }

    /// This map with a core layer, user layer or group shown or hidden.
    pub fn with_visible(&self, target: LayerTarget, visible: bool) -> Result<Map, DocError> {
        self.with_flags(target, |v, _| *v = visible)
    }

    /// This map with a core layer, user layer or group locked or unlocked. Locks apply to every
    /// origin, agents included (§2.2).
    pub fn with_locked(&self, target: LayerTarget, locked: bool) -> Result<Map, DocError> {
        self.with_flags(target, |_, l| *l = locked)
    }

    /// This map with user layer or group `id` renamed. Refused when the node, a group it is in or
    /// its core layer is locked (D54).
    pub fn with_node_renamed(&self, id: LayerId, name: impl Into<String>) -> Result<Map, DocError> {
        let name = name.into();
        text("name", &name, MAX_NAME)?;
        self.with_node(id, |n| n.name = name)
    }

    /// This map with user layer or group `id` at `opacity` percent (0 to [`FULL_OPACITY`]),
    /// applied to it composed, never to each object. Refused when the node, a group it is in or its
    /// core layer is locked (D54).
    pub fn with_node_opacity(&self, id: LayerId, opacity: u8) -> Result<Map, DocError> {
        if opacity > FULL_OPACITY {
            return Err(DocError::OutOfRange { field: "layer opacity" });
        }
        self.with_node(id, |n| n.opacity = opacity)
    }

    /// Sets a layer or group's optional size factor, checked before editing.
    pub fn with_node_size_multiplier(&self, id: LayerId, scale: Option<f64>) -> Result<Map, DocError> {
        if let Some(scale) = scale {
            crate::check::range("size_multiplier", scale, 0.1, 10.0)?;
        }
        self.with_node(id, |n| n.size_multiplier = scale)
    }

    /// Effective content scale at a user layer, including all enclosing groups.
    /// Names use map scale × the map's name calibration; symbols and fills use map scale ×
    /// symbol scale (D217: the symbol scale never moves a name). A Battle map's names use map scale ×
    /// its cell over the default cell.
    /// The bounded walk matches the validated tree's nesting limit.
    pub fn effective_scale(&self, layer: LayerId, names: bool) -> f64 {
        let mut scale = match (names, self.kind()) {
            // A Battle map's numbers and notes (R7 B6) are sized in cells as the look gives them, on a default cell.
            (true, MapKind::Battle) => self.settings().map_scale() * self.cell_side() as f64 / f64::from(1u32 << DEFAULT_CELL_LOG2),
            (true, _) => self.settings().name_scale(),
            (false, _) => self.settings().symbol_product(),
        };
        // A Battle map's symbols are sized in cells (R7 B5): on a map made so (`cell_sized`), a stored grid whose
        // cell is not the default one sizes them by its own. A map made before B5 draws as it did, whatever grid
        // it stores.
        if !names && self.kind() == MapKind::Battle && self.settings().cell_sized && self.meta.grid.is_some() {
            scale *= self.cell_side() as f64 / f64::from(1u32 << DEFAULT_CELL_LOG2);
        }
        if let Some(core) = self.layers().iter().find(|c| c.node(layer).is_some()) {
            let mut at = core.node(layer);
            for _ in 0..=crate::layer::MAX_GROUP_DEPTH {
                let Some(node) = at else { break };
                scale *= node.size_multiplier.unwrap_or(1.0);
                at = node.parent.and_then(|id| core.node(id));
            }
        }
        scale
    }

    /// This map with `edit` applied to user layer or group `id`, refused under any lock on it.
    fn with_node(&self, id: LayerId, edit: impl FnOnce(&mut LayerNode)) -> Result<Map, DocError> {
        let (ci, ni) = self.node_place(id)?;
        if self.layers.get(ci).is_none_or(|c| c.is_locked(id)) {
            return Err(DocError::Locked { what: "layer" });
        }
        let mut layers = (*self.layers).clone();
        let node = layers.get_mut(ci).and_then(|c| c.nodes.get_mut(ni)).ok_or(DocError::UnknownLayer { id })?;
        edit(node);
        node.validate()?;
        Ok(Map { layers: Arc::new(layers), ..self.clone() })
    }

    /// This map with `edit` applied to the target's visibility and lock.
    fn with_flags(&self, target: LayerTarget, edit: impl FnOnce(&mut bool, &mut bool)) -> Result<Map, DocError> {
        let mut layers = (*self.layers).clone();
        let flags = match target {
            LayerTarget::Core(kind) => layers.iter_mut().find(|c| c.kind == kind).map(|c| (&mut c.visible, &mut c.locked)),
            LayerTarget::Node(id) => layers.iter_mut().find_map(|c| c.nodes.iter_mut().find(|n| n.id == id)).map(|n| (&mut n.visible, &mut n.locked)),
        };
        let (visible, locked) = flags.ok_or(match target {
            LayerTarget::Core(_) => DocError::WrongCoreLayers { kind: self.meta.kind },
            LayerTarget::Node(id) => DocError::UnknownLayer { id },
        })?;
        edit(visible, locked);
        Ok(Map { layers: Arc::new(layers), ..self.clone() })
    }

    /// The core layer index and node index of user layer or group `id`.
    fn node_place(&self, id: LayerId) -> Result<(usize, usize), DocError> {
        self.layers.iter().enumerate().find_map(|(ci, c)| c.nodes.iter().position(|n| n.id == id).map(|ni| (ci, ni))).ok_or(DocError::UnknownLayer { id })
    }

    /// This map without user layer or group `id`. Only an empty node goes: a user layer with no
    /// objects that is not its core layer's `insert_into`, or a group with nothing in it. Refused
    /// when the node, a group it is in or its core layer is locked.
    pub fn without_node(&self, id: LayerId) -> Result<Map, DocError> {
        let (ci, ni) = self.node_place(id)?;
        let c = self.layers.get(ci).ok_or(DocError::UnknownLayer { id })?;
        if c.is_locked(id) {
            return Err(DocError::Locked { what: "layer" });
        }
        let has_objects = c.nodes.get(ni).is_some_and(|n| !n.objects().is_empty());
        if has_objects || c.insert_into == id || c.nodes.iter().any(|n| n.parent == Some(id)) {
            return Err(DocError::NotEmpty { id });
        }
        let mut layers = (*self.layers).clone();
        let c = layers.get_mut(ci).ok_or(DocError::UnknownLayer { id })?;
        c.nodes.remove(ni);
        c.validate()?;
        Ok(Map { layers: Arc::new(layers), ..self.clone() })
    }

    /// This map with user layer or group `id` moved to position `to` (0 at the bottom) of its core
    /// layer's flat node list, keeping its parent: alone, so what is in a group is moved by several such
    /// steps ([`CoreLayer::block_moves`]). Refused when the node, a group it is in or the
    /// core layer is locked, when `to` is past the end, and when the result would list a group
    /// after a node in it ([`CoreLayer::validate`]).
    pub fn with_node_moved(&self, id: LayerId, to: usize) -> Result<Map, DocError> {
        let (ci, ni) = self.node_place(id)?;
        let c = self.layers.get(ci).ok_or(DocError::UnknownLayer { id })?;
        if c.is_locked(id) {
            return Err(DocError::Locked { what: "layer" });
        }
        if to >= c.nodes.len() {
            return Err(DocError::OutOfRange { field: "layer position" });
        }
        let mut layers = (*self.layers).clone();
        let c = layers.get_mut(ci).ok_or(DocError::UnknownLayer { id })?;
        let node = c.nodes.remove(ni);
        c.nodes.insert(to, node);
        c.validate()?;
        Ok(Map { layers: Arc::new(layers), ..self.clone() })
    }

    /// This map with a new object in user layer `layer` of core layer `core` (its `insert_into`
    /// when `None`), on top. Refused when the core layer does not take the payload's kind or the
    /// layer, a group it is in or the core layer is locked. Linear in the map's size: many objects
    /// go in together with [`Map::with_new_objects`].
    pub fn with_new_object(&self, core: CoreKind, layer: Option<LayerId>, content: ObjectContent, bk: &mut Bookkeeping) -> Result<(Map, ObjectId), DocError> {
        self.new_object_counting(core, layer, content, bk, &mut 0)
    }

    /// [`Map::with_new_object`], adding to `work` the ids and object pointers it looked at or copied.
    fn new_object_counting(
        &self,
        core: CoreKind,
        layer: Option<LayerId>,
        content: ObjectContent,
        bk: &mut Bookkeeping,
        work: &mut u64,
    ) -> Result<(Map, ObjectId), DocError> {
        let (i, layer) = self.insert_target(core, layer)?;
        self.check_new(core, &content, self.objects.len())?;
        self.check_one_plan(&content, None)?;
        let id = if content.payload.nested_ids().next().is_none() {
            // Nothing nested to check: whether the new id is in use, without collecting every id.
            let id = bk.ids.allocate()?;
            if self.uses_id(id, work) {
                return Err(DocError::DuplicateId { id });
            }
            id
        } else {
            let mut in_use = self.ids_in_use_counting(None, work);
            let id = fresh_id(&in_use, bk)?;
            in_use.insert(id);
            check_nested(&in_use, &content)?;
            id
        };
        let object = Object::new(id, bk.generations.issue()?, content);
        let layers = self.layers_with(i, layer, &[id], work);
        let mut objects = self.objects.clone();
        objects.insert_counting(Arc::new(object), work);
        Ok((Map { layers, objects, ..self.clone() }, id))
    }

    /// This map with `contents` as new objects in one user layer, on top in their order: what
    /// inserting them one by one with [`Map::with_new_object`] gives (the same ids, generations,
    /// order and refusal), but the map's ids are collected, its layers copied and each chunk of
    /// its objects unshared once for them all, not once each, so a fill's many instances cost
    /// about the map's size and theirs together, not their product (#194). Refused as a whole; an
    /// empty list changes nothing.
    ///
    /// It equals one-by-one [`Map::with_new_object`], not one-by-one `format` `Patch::ObjectInsert`
    /// patches: applying each of those first checks that the allocator can reach its recorded id
    /// (`reach`) and afterwards raises the floor past the ids the object owns and names (a line's
    /// junctions and ends, [`crate::Payload::reserved_ids`]). A batch that replaces a run of them
    /// must do both per item too, so a later item is never given an id an earlier one names.
    pub fn with_new_objects(
        &self,
        core: CoreKind,
        layer: Option<LayerId>,
        contents: Vec<ObjectContent>,
        bk: &mut Bookkeeping,
    ) -> Result<(Map, Vec<ObjectId>), DocError> {
        self.with_new_objects_counting(core, layer, contents, bk).map(|(map, ids, _)| (map, ids))
    }

    /// [`Map::with_new_objects`], with its work: the ids and object pointers it looked at or
    /// copied, counted as it went.
    pub fn with_new_objects_counting(
        &self,
        core: CoreKind,
        layer: Option<LayerId>,
        contents: Vec<ObjectContent>,
        bk: &mut Bookkeeping,
    ) -> Result<(Map, Vec<ObjectId>, u64), DocError> {
        if contents.is_empty() {
            return Ok((self.clone(), Vec::new(), 0));
        }
        let mut work = 0;
        let (i, layer) = self.insert_target(core, layer)?;
        let mut in_use = self.ids_in_use_counting(None, &mut work);
        let mut objects = self.objects.clone();
        let mut ids = Vec::with_capacity(contents.len());
        let mut plans = usize::from(self.plan_besides(None).is_some());
        for content in contents {
            self.check_new(core, &content, objects.len())?;
            if matches!(content.payload, Payload::WallPlan(_)) {
                plans += 1;
                if plans > 1 {
                    return Err(SECOND_PLAN);
                }
            }
            let id = fresh_id(&in_use, bk)?;
            in_use.insert(id);
            check_nested(&in_use, &content)?;
            for nested in content.payload.nested_ids() {
                work += 1;
                in_use.insert(nested);
            }
            objects.insert_counting(Arc::new(Object::new(id, bk.generations.issue()?, content)), &mut work);
            ids.push(id);
        }
        let layers = self.layers_with(i, layer, &ids, &mut work);
        Ok((Map { layers, objects, ..self.clone() }, ids, work))
    }

    /// The core layer at `core`'s index and the user layer new objects go into (`layer`, or its
    /// `insert_into`), refused when that is no user layer or is locked.
    fn insert_target(&self, core: CoreKind, layer: Option<LayerId>) -> Result<(usize, LayerId), DocError> {
        let i = self.core_index(core)?;
        let c = self.layers.get(i).ok_or(DocError::WrongCoreLayers { kind: self.meta.kind })?;
        let layer = layer.unwrap_or(c.insert_into);
        match c.node(layer).map(|n| &n.kind) {
            None => return Err(DocError::UnknownLayer { id: layer }),
            Some(NodeKind::Group) => return Err(DocError::WrongNodeKind { id: layer }),
            Some(NodeKind::Layer { .. }) => {}
        }
        if c.is_locked(layer) {
            return Err(DocError::Locked { what: "layer" });
        }
        Ok((i, layer))
    }

    /// `Ok` if `core` takes `content` and it is valid, in a map of `objects` objects.
    fn check_new(&self, core: CoreKind, content: &ObjectContent, objects: usize) -> Result<(), DocError> {
        let kind = content.payload.kind();
        if !holds(core, &content.payload) {
            return Err(DocError::Refused { layer: core, kind });
        }
        content.validate(&self.meta.limits)?;
        Self::check_drawings(content, &self.packs)?;
        if len64(objects) >= MAX_OBJECTS {
            return Err(DocError::Count { field: "objects", found: len64(objects), min: 0, max: MAX_OBJECTS });
        }
        Ok(())
    }

    /// What `content` is drawn as is of packs the map lists, whether they are here or not.
    fn check_drawings(content: &ObjectContent, packs: &[PackRef]) -> Result<(), DocError> {
        if let Payload::Decoration(crate::Decoration::Title(t)) = &content.payload
            && let Some(item) = &t.drawn_as
            && !packs.iter().any(|p| p.id == item.pack)
        {
            return Err(DocError::BorderPack { pack: item.pack.clone() });
        }
        for item in content.payload.drawing_refs() {
            Self::check_drawing_pack(item, packs)?;
        }
        Ok(())
    }

    fn check_drawing_pack(item: &PackItemRef, packs: &[PackRef]) -> Result<(), DocError> {
        if packs.iter().any(|p| p.id == item.pack) { Ok(()) } else { Err(DocError::DrawingPack { pack: item.pack.clone() }) }
    }

    /// Everything of a pack that something of the map is drawn as (`drawn_as`), whether the pack is here or not.
    pub fn drawing_refs(&self) -> impl Iterator<Item = &PackItemRef> {
        self.settings.ground_drawn_as.iter().chain(self.objects.iter().flat_map(|o| o.payload().drawing_refs()))
    }

    /// Refused when `content` is a wall plan and the map holds one already, but for object `except`
    /// (the one it replaces): a map has at most one ([`crate::wall_plan`]). Only the objects of the
    /// Battle Walls layer, the one that takes plans, are looked at.
    fn check_one_plan(&self, content: &ObjectContent, except: Option<ObjectId>) -> Result<(), DocError> {
        if !matches!(content.payload, Payload::WallPlan(_)) || self.plan_besides(except).is_none() {
            return Ok(());
        }
        Err(SECOND_PLAN)
    }

    /// A wall plan of this map other than object `except`.
    fn plan_besides(&self, except: Option<ObjectId>) -> Option<ObjectId> {
        let walls = self.layers.iter().find(|c| c.kind == CoreKind::BattleWalls)?;
        walls
            .nodes
            .iter()
            .flat_map(|n| n.objects())
            .copied()
            .find(|&id| Some(id) != except && self.objects.get(id).is_some_and(|o| matches!(o.content.payload, Payload::WallPlan(_))))
    }

    /// A copy of the layer list with `ids` on top of user layer `layer` of the core layer at
    /// index `i`, adding to `work` the object ids copied.
    fn layers_with(&self, i: usize, layer: LayerId, ids: &[ObjectId], work: &mut u64) -> Arc<Vec<CoreLayer>> {
        let mut layers = (*self.layers).clone();
        for n in layers.iter().flat_map(|c| &c.nodes) {
            if let NodeKind::Layer { objects } = &n.kind {
                *work = work.saturating_add(len64(objects.len()));
            }
        }
        if let Some(NodeKind::Layer { objects }) = layers.get_mut(i).and_then(|c| c.nodes.iter_mut().find(|n| n.id == layer)).map(|n| &mut n.kind) {
            objects.extend_from_slice(ids);
        }
        Arc::new(layers)
    }

    /// The layer lock that applies to object `id`, as an error.
    fn check_object_unlocked(&self, id: ObjectId) -> Result<(), DocError> {
        let (i, layer) = self.place_of(id).ok_or(DocError::UnknownObject { id })?;
        if self.layers.get(i).is_none_or(|c| c.is_locked(layer)) { Err(DocError::Locked { what: "layer" }) } else { Ok(()) }
    }

    /// This map with object `id`'s content replaced, under a fresh generation (an edit that
    /// changes nothing still gives one; the semantic hash is unchanged). A locked object refuses
    /// any edit but unlocking it; a locked layer refuses every edit.
    pub fn with_object(&self, id: ObjectId, content: ObjectContent, bk: &mut Bookkeeping) -> Result<Map, DocError> {
        self.with_object_checked(id, content, bk, |new, _| new.validate(&self.meta.limits))
    }

    /// [`Map::with_object`] for an edit this process made from the object as it is here: the same
    /// map, the same refusals in the same order, but of a painted stack only what the edit changed
    /// is checked ([`fantasymapcraft_brush_model::Painted::validate_after`], whose argument this is
    /// the caller of). The old stack is valid under this map's limits because it is in this map:
    /// its fields are private, every edit that puts an object in one checks it, as loading does, and
    /// no edit changes the limits. For bytes read back from a disk (a journal's replay) use
    /// [`Map::with_object`]. What the check read is added to `work`.
    pub fn with_object_edited(&self, id: ObjectId, content: ObjectContent, bk: &mut Bookkeeping, work: &mut CheckWork) -> Result<Map, DocError> {
        self.with_object_checked(id, content, bk, |new, old| new.validate_after(old, &self.meta.limits, work))
    }

    /// [`Map::with_object`], the new content (first) checked by `check`, given the old.
    fn with_object_checked(
        &self,
        id: ObjectId,
        content: ObjectContent,
        bk: &mut Bookkeeping,
        check: impl FnOnce(&ObjectContent, &ObjectContent) -> Result<(), DocError>,
    ) -> Result<Map, DocError> {
        let old = self.objects.get(id).ok_or(DocError::UnknownObject { id })?;
        self.check_object_unlocked(id)?;
        if old.content.locked && content != (ObjectContent { locked: false, ..old.content.clone() }) {
            return Err(DocError::Locked { what: "object" });
        }
        let (i, _) = self.place_of(id).ok_or(DocError::UnknownObject { id })?;
        let core = self.layers.get(i).map(|c| c.kind).ok_or(DocError::UnknownObject { id })?;
        let kind = content.payload.kind();
        if !holds(core, &content.payload) {
            return Err(DocError::Refused { layer: core, kind });
        }
        check(&content, &old.content)?;
        Self::check_drawings(&content, &self.packs)?;
        self.check_one_plan(&content, Some(id))?;
        self.check_replacement_ids(id, &content, &mut 0)?;
        let mut objects = self.objects.clone();
        objects.insert(Arc::new(Object::new(id, bk.generations.issue()?, content)));
        Ok(Map { objects, ..self.clone() })
    }

    /// Check the ids a replacement owns, counting the ids collected for collision checks.
    fn check_replacement_ids(&self, id: ObjectId, content: &ObjectContent, work: &mut u64) -> Result<(), DocError> {
        if content.payload.nested_ids().next().is_none() {
            return Ok(());
        }
        check_nested(&self.ids_in_use_counting(Some(id), work), content)
    }

    /// This map without object `id`. Refused for a locked object or layer.
    pub fn without_object(&self, id: ObjectId) -> Result<Map, DocError> {
        let old = self.objects.get(id).ok_or(DocError::UnknownObject { id })?;
        self.check_object_unlocked(id)?;
        if old.content.locked {
            return Err(DocError::Locked { what: "object" });
        }
        let mut layers = (*self.layers).clone();
        for n in layers.iter_mut().flat_map(|c| c.nodes.iter_mut()) {
            if let NodeKind::Layer { objects } = &mut n.kind {
                objects.retain(|o| *o != id);
            }
        }
        let mut objects = self.objects.clone();
        objects.remove(id);
        Ok(Map { layers: Arc::new(layers), objects, ..self.clone() })
    }

    // ---- putting back what an edit took away (undo and redo, architecture §3.3) ---------------

    /// This map with the empty user layer or group `node` put back at position `index` of core
    /// layer `core`'s flat node list, under its own id: what undo and redo use to reverse
    /// [`Map::without_node`] and [`Map::with_new_node`]. The id was allocated before, so the
    /// allocator is not asked; it must not be in use. Refused as a new node would be (locks, the
    /// tree's checks), when `index` is past the end, and for a node that holds objects (they are
    /// put back one by one, [`Map::with_object_restored`]).
    pub fn with_node_restored(&self, core: CoreKind, index: usize, node: LayerNode) -> Result<Map, DocError> {
        let i = self.core_index(core)?;
        let c = self.layers.get(i).ok_or(DocError::WrongCoreLayers { kind: self.meta.kind })?;
        if node.parent.map_or(c.locked, |p| c.is_locked(p)) {
            return Err(DocError::Locked { what: "layer" });
        }
        if !node.objects().is_empty() {
            return Err(DocError::NotEmpty { id: node.id });
        }
        if index > c.nodes.len() {
            return Err(DocError::OutOfRange { field: "layer position" });
        }
        if node.id.0.is_derived() || self.ids_in_use(None).contains(&node.id.0) {
            return Err(DocError::DuplicateId { id: node.id.0 });
        }
        node.validate()?;
        let mut layers = (*self.layers).clone();
        let c = layers.get_mut(i).ok_or(DocError::WrongCoreLayers { kind: self.meta.kind })?;
        c.nodes.insert(index, node);
        c.validate()?;
        Ok(Map { layers: Arc::new(layers), ..self.clone() })
    }

    /// This map with object `id` put back at position `index` (0 at the bottom) of user layer
    /// `layer`, under its own id and a fresh generation: what undo and redo use to reverse
    /// [`Map::without_object`] and [`Map::with_new_object`]. Refused as a new object would be
    /// (locks, the core layer's kinds, the limits, ids in use) and when `index` is past the end.
    pub fn with_object_restored(&self, layer: LayerId, index: usize, id: ObjectId, content: ObjectContent, bk: &mut Bookkeeping) -> Result<Map, DocError> {
        let (ci, ni) = self.node_place(layer)?;
        let c = self.layers.get(ci).ok_or(DocError::UnknownLayer { id: layer })?;
        let Some(NodeKind::Layer { objects: listed }) = c.nodes.get(ni).map(|n| &n.kind) else { return Err(DocError::WrongNodeKind { id: layer }) };
        if c.is_locked(layer) {
            return Err(DocError::Locked { what: "layer" });
        }
        let kind = content.payload.kind();
        if !holds(c.kind, &content.payload) {
            return Err(DocError::Refused { layer: c.kind, kind });
        }
        if index > listed.len() {
            return Err(DocError::OutOfRange { field: "object position" });
        }
        content.validate(&self.meta.limits)?;
        Self::check_drawings(&content, &self.packs)?;
        self.check_one_plan(&content, None)?;
        if len64(self.objects.len()) >= MAX_OBJECTS {
            return Err(DocError::Count { field: "objects", found: len64(self.objects.len()), min: 0, max: MAX_OBJECTS });
        }
        let mut in_use = self.ids_in_use(None);
        if id.is_derived() || !in_use.insert(id) {
            return Err(DocError::DuplicateId { id });
        }
        check_nested(&in_use, &content)?;
        let object = Object::new(id, bk.generations.issue()?, content);
        let mut layers = (*self.layers).clone();
        if let Some(NodeKind::Layer { objects }) = layers.get_mut(ci).and_then(|c| c.nodes.get_mut(ni)).map(|n| &mut n.kind) {
            objects.insert(index, id);
        }
        let mut objects = self.objects.clone();
        objects.insert(Arc::new(object));
        Ok(Map { layers: Arc::new(layers), objects, ..self.clone() })
    }

    /// Restores objects to one layer, with the positions each successive insertion sees.
    /// Equivalent to calling `with_object_restored` in order, including refusals and generations.
    pub fn with_objects_restored(&self, layer: LayerId, restores: Vec<(usize, ObjectId, ObjectContent)>, bk: &mut Bookkeeping) -> Result<Map, DocError> {
        self.with_objects_restored_tracked(layer, restores, bk, &mut 0)
    }

    /// As `with_objects_restored`, also reporting how many entries succeeded before a refusal.
    /// A patch caller uses this to advance its allocator without replaying or rewinding generations.
    pub fn with_objects_restored_tracked(
        &self,
        layer: LayerId,
        restores: Vec<(usize, ObjectId, ObjectContent)>,
        bk: &mut Bookkeeping,
        completed: &mut usize,
    ) -> Result<Map, DocError> {
        self.restore_many_counting(layer, restores, bk, &mut 0, completed)
    }

    fn restore_many_counting(
        &self,
        layer: LayerId,
        restores: Vec<(usize, ObjectId, ObjectContent)>,
        bk: &mut Bookkeeping,
        work: &mut u64,
        completed: &mut usize,
    ) -> Result<Map, DocError> {
        *completed = 0;
        if restores.is_empty() {
            return Ok(self.clone());
        }
        let (ci, ni) = self.node_place(layer)?;
        let c = self.layers.get(ci).ok_or(DocError::UnknownLayer { id: layer })?;
        let Some(NodeKind::Layer { objects: listed }) = c.nodes.get(ni).map(|n| &n.kind) else { return Err(DocError::WrongNodeKind { id: layer }) };
        if c.is_locked(layer) {
            return Err(DocError::Locked { what: "layer" });
        }
        let mut in_use = None;
        let mut objects = self.objects.clone();
        let mut positions = Vec::with_capacity(restores.len());
        let mut added_plan = false;
        for (index, id, content) in restores {
            let kind = content.payload.kind();
            if !holds(c.kind, &content.payload) {
                return Err(DocError::Refused { layer: c.kind, kind });
            }
            if index > listed.len() + positions.len() {
                return Err(DocError::OutOfRange { field: "object position" });
            }
            content.validate(&self.meta.limits)?;
            Self::check_drawings(&content, &self.packs)?;
            if matches!(content.payload, Payload::WallPlan(_)) {
                self.check_one_plan(&content, None)?;
                if added_plan {
                    return Err(SECOND_PLAN);
                }
                added_plan = true;
            }
            if len64(objects.len()) >= MAX_OBJECTS {
                return Err(DocError::Count { field: "objects", found: len64(objects.len()), min: 0, max: MAX_OBJECTS });
            }
            let ids = in_use.get_or_insert_with(|| self.ids_in_use_counting(None, work));
            if id.is_derived() || !ids.insert(id) {
                return Err(DocError::DuplicateId { id });
            }
            check_nested(ids, &content)?;
            ids.extend(content.payload.nested_ids());
            objects.insert_counting(Arc::new(Object::new(id, bk.generations.issue()?, content)), work);
            positions.push((index, id));
            *completed += 1;
        }
        *work = work.saturating_add(self.layers.iter().flat_map(|c| &c.nodes).map(|n| n.objects().len() as u64).sum());
        let mut layers = (*self.layers).clone();
        if let Some(NodeKind::Layer { objects }) = layers.get_mut(ci).and_then(|c| c.nodes.get_mut(ni)).map(|n| &mut n.kind) {
            if positions.windows(2).all(|p| p[0].0 < p[1].0) {
                // The positions are those after preceding inserts. Merge once, keeping the old order.
                let mut merged = Vec::with_capacity(objects.len() + positions.len());
                let mut old = objects.iter().copied();
                for (index, id) in positions {
                    merged.extend(old.by_ref().take(index - merged.len()));
                    merged.push(id);
                }
                merged.extend(old);
                *objects = merged;
            } else {
                // Arbitrary patch input may insert backwards or at the same position again.
                for (index, id) in positions {
                    objects.insert(index, id);
                }
            }
        }
        Ok(Map { layers: Arc::new(layers), objects, ..self.clone() })
    }

    /// Removes objects in order, copying each layer list and object-store chunk once.
    /// A refusal leaves this map unchanged, as successive `without_object` calls do.
    pub fn without_objects(&self, ids: &[ObjectId]) -> Result<Map, DocError> {
        if let [id] = ids {
            return self.without_object(*id);
        }
        if ids.is_empty() {
            return Ok(self.clone());
        }
        // Whether the layer of each is locked: one walk of the lists, holding only what goes.
        let wanted: BTreeSet<ObjectId> = ids.iter().copied().collect();
        let mut locked = BTreeMap::new();
        for core in self.layers.iter() {
            for node in &core.nodes {
                let held = core.is_locked(node.id);
                locked.extend(node.objects().iter().filter(|id| wanted.contains(id)).map(|id| (*id, held)));
            }
        }
        let mut gone = BTreeSet::new();
        let mut objects = self.objects.clone();
        for &id in ids {
            let old = objects.get(id).ok_or(DocError::UnknownObject { id })?;
            if *locked.get(&id).ok_or(DocError::UnknownObject { id })? {
                return Err(DocError::Locked { what: "layer" });
            }
            if old.content.locked {
                return Err(DocError::Locked { what: "object" });
            }
            objects.remove(id);
            gone.insert(id);
        }
        let mut layers = (*self.layers).clone();
        for n in layers.iter_mut().flat_map(|c| &mut c.nodes) {
            if let NodeKind::Layer { objects } = &mut n.kind {
                objects.retain(|id| !gone.contains(id));
            }
        }
        Ok(Map { layers: Arc::new(layers), objects, ..self.clone() })
    }

    // ---- whole-map checks ---------------------------------------------------------------------

    /// Checks that what is in each group follows it directly in its core layer's list
    /// ([`CoreLayer::check_groups`]): what every edit leaves, and every file of the final format has. The
    /// steps of an edit do not each ask it, nor does [`Map::validate`].
    pub fn check_groups(&self) -> Result<(), DocError> {
        self.layers.iter().try_for_each(CoreLayer::check_groups)
    }

    /// Whether it has what only a draft's journal may still know ([`crate::Payload::has_former`]): no map that is edited or written does.
    pub fn has_former(&self) -> bool {
        self.objects.iter().any(|o| o.payload().has_former())
    }

    /// This map without it ([`Map::has_former`]), whatever is locked; what is drawn is the same.
    pub fn without_former(&self, bk: &mut Bookkeeping) -> Result<Map, DocError> {
        let mut objects = self.objects.clone();
        for o in self.objects.iter() {
            if let Payload::Painted { kind, painted } = o.payload()
                && painted.has_former()
            {
                let content = ObjectContent { payload: Payload::Painted { kind: *kind, painted: painted.without_former()? }, ..o.content().clone() };
                objects.insert(Arc::new(Object::new(o.id(), bk.generations.issue()?, content)));
            }
        }
        Ok(Map { objects, ..self.clone() })
    }

    /// This map with what is in each group together, and the groups where it was not: none, and the same
    /// map, in any but one of a draft of the format. A group's layers go where the fewest drawn ones
    /// change places with others ([`Gathered`]).
    pub fn with_groups_together(&self) -> (Map, Vec<Gathered>) {
        let mut layers = (*self.layers).clone();
        let gathered: Vec<Gathered> = layers.iter_mut().flat_map(CoreLayer::put_groups_together).collect();
        if gathered.is_empty() { (self.clone(), gathered) } else { (Map { layers: Arc::new(layers), ..self.clone() }, gathered) }
    }

    /// Checks everything a map must hold: the meta, the core layers of its kind (a later one may be left out), every
    /// layer tree, unique ids across layers, objects and paper, every object in exactly one user
    /// layer of a core layer that takes it and within the limits, the paper (none on Battle
    /// maps), the packs, the look (every pack it names among
    /// the packs), the settings and the generation records.
    pub fn validate(&self) -> Result<(), DocError> {
        self.meta.validate()?;
        // Those it is made with, and of the later ones those it has, each once in the kind's order.
        let has = |k: &&CoreKind| !k.is_later() || self.layer(**k).is_some();
        if !self.layers.iter().map(|l| &l.kind).eq(self.meta.kind.core_kinds().iter().filter(has)) {
            return Err(DocError::WrongCoreLayers { kind: self.meta.kind });
        }
        let mut ids: BTreeMap<ObjectId, ()> = BTreeMap::new();
        let mut unique = |id: ObjectId| if ids.insert(id, ()).is_none() { Ok(()) } else { Err(DocError::DuplicateId { id }) };
        let mut placed: BTreeMap<ObjectId, CoreKind> = BTreeMap::new();
        let mut plans = 0usize;
        for c in self.layers.iter() {
            c.validate()?;
            for n in &c.nodes {
                unique(n.id.0)?;
                for &o in n.objects() {
                    if placed.insert(o, c.kind).is_some() {
                        return Err(DocError::Misplaced { id: o });
                    }
                }
            }
        }
        for o in self.objects.iter() {
            unique(o.id)?;
            o.content.payload.nested_ids().try_for_each(&mut unique)?;
            let core = placed.remove(&o.id).ok_or(DocError::Misplaced { id: o.id })?;
            let kind = o.content.payload.kind();
            if !holds(core, &o.content.payload) {
                return Err(DocError::Refused { layer: core, kind });
            }
            o.content.validate(&self.meta.limits)?;
            Self::check_drawings(&o.content, &self.packs)?;
            if matches!(o.content.payload, Payload::WallPlan(_)) {
                plans += 1;
                if plans > 1 {
                    return Err(SECOND_PLAN);
                }
            }
        }
        if let Some((&id, _)) = placed.first_key_value() {
            return Err(DocError::UnknownObject { id });
        }
        if let Some(p) = &self.paper {
            if !self.meta.kind.has_paper() {
                return Err(DocError::NoPaperHere);
            }
            unique(p.id)?;
            p.validate()?;
        }
        if let Some(p) = &self.reference {
            p.validate()?;
            p.check_limits(&self.meta.limits)?;
        }
        check_packs(&self.packs)?;
        self.look.validate()?;
        self.look.check_packs(&self.packs)?;
        check_records(&self.records)?;
        if let Some(item) = &self.settings.ground_drawn_as {
            Self::check_drawing_pack(item, &self.packs)?;
        }
        self.settings.validate()
    }
}

/// A second wall plan in one map: refused, as tools address only one ([`crate::wall_plan`]).
const SECOND_PLAN: DocError = DocError::WallPlan { what: "a map holds one wall plan at most, and this would be a second" };

/// An id from the allocator, refused if the map uses it already (an allocator that was not raised
/// past the map's ids, [`LoadedMap::into_map`]).
fn fresh_id(in_use: &BTreeSet<ObjectId>, bk: &mut Bookkeeping) -> Result<ObjectId, DocError> {
    let id = bk.ids.allocate()?;
    if in_use.contains(&id) { Err(DocError::DuplicateId { id }) } else { Ok(id) }
}

/// `Ok` if no id inside `content`'s payload is one the map uses.
fn check_nested(in_use: &BTreeSet<ObjectId>, content: &ObjectContent) -> Result<(), DocError> {
    content.payload.nested_ids().find(|id| in_use.contains(id)).map_or(Ok(()), |id| Err(DocError::DuplicateId { id }))
}

fn check_packs(packs: &[PackRef]) -> Result<(), DocError> {
    count("packs", packs.len(), 0, MAX_PACKS)?;
    packs.iter().try_for_each(PackRef::check_name)?;
    if packs.windows(2).all(|w| matches!(w, [a, b] if a.id < b.id)) { Ok(()) } else { Err(DocError::OutOfRange { field: "packs" }) }
}

// ---- reading and writing ------------------------------------------------------------------------

/// A core layer as written: its user layers and groups without their objects.
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "CoreLayer")]
struct StoredCore {
    kind: CoreKind,
    visible: bool,
    locked: bool,
    #[serde(deserialize_with = "max_nodes")]
    #[schemars(length(min = 1, max = crate::layer::MAX_LAYER_NODES))]
    nodes: Vec<StoredNode>,
    insert_into: LayerId,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "Layer")]
struct StoredNode {
    id: LayerId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    parent: Option<LayerId>,
    #[serde(deserialize_with = "name_str")]
    #[schemars(length(max = crate::layer::MAX_NAME))]
    name: String,
    visible: bool,
    locked: bool,
    /// Left out when opaque.
    #[serde(default = "full_opacity", skip_serializing_if = "is_full_opacity")]
    #[schemars(range(min = 0, max = FULL_OPACITY))]
    opacity: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 0.1, max = 10.0))]
    size_multiplier: Option<f64>,
    group: bool,
}

fn full_opacity() -> u8 {
    FULL_OPACITY
}

fn is_full_opacity(opacity: &u8) -> bool {
    *opacity == FULL_OPACITY
}

/// An object as written: its id, its user layer and its content (its generation is not
/// persisted, §2.6).
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "Object")]
struct StoredObject<C> {
    id: ObjectId,
    layer: LayerId,
    content: C,
}

#[derive(Serialize)]
struct MapOut<'a> {
    meta: &'a MapMeta,
    /// A look from before K1: all six groups one look, no overrides.
    #[serde(skip_serializing_if = "Option::is_none")]
    look: Option<&'a PackItemRef>,
    /// Any other look but the default ([`MapLook`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    map_look: Option<&'a MapLook>,
    packs: &'a [PackRef],
    layers: Vec<StoredCore>,
    objects: Vec<StoredObject<&'a ObjectContent>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    paper: Option<&'a PaperSheet>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reference: Option<&'a ReferencePicture>,
    settings: &'a MapSettings,
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    records: &'a [GenerationRecord],
}

/// Written as its meta, look (as before K1, `look`, when it is one look for every group with no
/// overrides; otherwise `map_look`; neither for the default), packs, core layers (without objects), objects with their user
/// layers in stacking order (without generations), paper, reference picture, settings and generation records; read
/// back through
/// [`LoadedMap`].
impl Serialize for Map {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let layers = self
            .layers
            .iter()
            .map(|c| StoredCore {
                kind: c.kind,
                visible: c.visible,
                locked: c.locked,
                nodes: c
                    .nodes
                    .iter()
                    .map(|n| StoredNode {
                        id: n.id,
                        parent: n.parent,
                        name: n.name.clone(),
                        visible: n.visible,
                        locked: n.locked,
                        opacity: n.opacity,
                        size_multiplier: n.size_multiplier,
                        group: matches!(n.kind, NodeKind::Group),
                    })
                    .collect(),
                insert_into: c.insert_into,
            })
            .collect();
        let objects = self
            .layers
            .iter()
            .flat_map(|c| &c.nodes)
            .flat_map(|n| n.objects().iter().filter_map(move |&id| self.objects.get(id).map(|o| StoredObject { id, layer: n.id, content: &o.content })))
            .collect();
        let single = self.look.single();
        MapOut {
            meta: &self.meta,
            look: single,
            map_look: (single.is_none() && !self.look.is_default()).then_some(&*self.look),
            packs: &self.packs,
            layers,
            objects,
            paper: self.paper.as_deref(),
            reference: self.reference.as_deref(),
            settings: &self.settings,
            records: &self.records,
        }
        .serialize(s)
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "Document")]
struct RawMap {
    meta: MapMeta,
    #[serde(default)]
    look: Option<PackItemRef>,
    #[serde(default)]
    map_look: Option<MapLook>,
    #[serde(deserialize_with = "max_packs")]
    #[schemars(length(max = MAX_PACKS))]
    packs: Vec<PackRef>,
    #[serde(deserialize_with = "max_core_layers")]
    #[schemars(length(min = 7, max = MAX_CORE_LAYERS))]
    layers: Vec<StoredCore>,
    #[serde(deserialize_with = "max_objects")]
    #[schemars(length(max = MAX_OBJECTS))]
    objects: Vec<StoredObject<ObjectContent>>,
    #[serde(default)]
    paper: Option<PaperSheet>,
    #[serde(default)]
    reference: Option<ReferencePicture>,
    settings: MapSettings,
    #[serde(default, deserialize_with = "max_records")]
    #[schemars(length(max = MAX_RECORDS))]
    records: Vec<GenerationRecord>,
}

/// A map read from data and checked whole ([`Map::validate`], then [`Map::check_network`]), waiting for the session's
/// generations: the only way to read a [`Map`].
#[derive(Debug, Deserialize)]
#[serde(try_from = "RawMap")]
pub struct LoadedMap(Map);

impl JsonSchema for LoadedMap {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        RawMap::schema_name()
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        RawMap::json_schema(generator)
    }
}

impl TryFrom<RawMap> for LoadedMap {
    type Error = DocError;

    fn try_from(raw: RawMap) -> Result<Self, DocError> {
        // The user layers, by id: at most 8 core layers of MAX_LAYER_NODES nodes each.
        let mut user_layers: BTreeMap<LayerId, (usize, usize)> = BTreeMap::new();
        let mut layers = Vec::with_capacity(raw.layers.len());
        for (ci, c) in raw.layers.into_iter().enumerate() {
            let mut nodes = Vec::with_capacity(c.nodes.len());
            for (ni, n) in c.nodes.into_iter().enumerate() {
                let kind = if n.group { NodeKind::Group } else { NodeKind::Layer { objects: Vec::new() } };
                if !n.group && user_layers.insert(n.id, (ci, ni)).is_some() {
                    return Err(DocError::DuplicateId { id: n.id.0 });
                }
                nodes.push(LayerNode {
                    id: n.id,
                    parent: n.parent,
                    name: n.name,
                    visible: n.visible,
                    locked: n.locked,
                    opacity: n.opacity,
                    size_multiplier: n.size_multiplier,
                    kind,
                });
            }
            layers.push(CoreLayer { kind: c.kind, visible: c.visible, locked: c.locked, nodes, insert_into: c.insert_into });
        }
        // Each object names its user layer: the placements are the objects, as many as were read.
        // Generations come from a counter of this read only; `into_map` replaces every one.
        let mut local = crate::Generations::default();
        let mut objects = ObjectStore::default();
        for o in raw.objects {
            let &(ci, ni) = user_layers.get(&o.layer).ok_or(DocError::UnknownLayer { id: o.layer })?;
            if let Some(NodeKind::Layer { objects }) = layers.get_mut(ci).and_then(|c: &mut CoreLayer| c.nodes.get_mut(ni)).map(|n| &mut n.kind) {
                objects.push(o.id);
            }
            let object = Object::new(o.id, local.issue()?, o.content);
            if objects.insert(Arc::new(object)).is_some() {
                return Err(DocError::DuplicateId { id: o.id });
            }
        }
        // One written form per look: `look` for a look from before K1, `map_look` for any other
        // but the default, never both.
        let look = match (raw.look, raw.map_look) {
            (None, None) => MapLook::default(),
            (Some(one), None) => MapLook::uniform(one),
            (None, Some(l)) if l.single().is_none() && !l.is_default() => l,
            _ => return Err(DocError::OutOfRange { field: "map_look" }),
        };
        let map = Map {
            meta: Arc::new(raw.meta),
            look: Arc::new(look),
            packs: Arc::new(raw.packs),
            layers: Arc::new(layers),
            objects,
            paper: raw.paper.map(Arc::new),
            reference: raw.reference.map(Arc::new),
            settings: raw.settings,
            records: Arc::new(raw.records),
        };
        map.validate()?;
        map.check_network()?;
        Ok(LoadedMap(map))
    }
}

impl LoadedMap {
    /// The map, every object under a fresh generation of this session (§2.6: generations are not
    /// persisted).
    /// The session's id allocator is raised past every allocated id the map uses, so none is
    /// handed out again.
    ///
    /// All or nothing: refused with `bk` unchanged when its ids or generations cannot cover the
    /// map (the generations for every object are issued as one block).
    pub fn into_map(self, bk: &mut Bookkeeping) -> Result<Map, DocError> {
        let floor = self.max_id().map(|max| max.raw().checked_add(1).ok_or(DocError::Exhausted)).transpose()?;
        let map = self.0;
        let generations = bk.generations.issue_block(len64(map.objects.len()))?;
        // Nothing below can fail.
        let mut objects = ObjectStore::default();
        for (o, generation) in map.objects.iter().zip(generations) {
            objects.insert(Arc::new(Object::new(o.id, generation, o.content.clone())));
        }
        if let Some(floor) = floor {
            bk.ids.raise_floor(floor);
        }
        Ok(Map { objects, ..map })
    }

    /// [`Map::has_former`] of the map read.
    pub fn has_former(&self) -> bool {
        self.0.has_former()
    }

    /// [`Map::check_groups`] of the map read.
    pub fn check_groups(&self) -> Result<(), DocError> {
        self.0.check_groups()
    }

    /// The highest allocated (not derived) id the map uses: layer, object, paper, or inside a
    /// payload, or named by one ([`Map::max_id`]).
    pub fn max_id(&self) -> Option<ObjectId> {
        self.0.max_id()
    }

    /// The highest allocated id outside generation history. A floor behind this is damage,
    /// rather than the historical-output omission older writers can be repaired for.
    pub fn max_content_id(&self) -> Option<ObjectId> {
        self.0.max_content_id()
    }

    /// The map's meta, to check before it is taken into a session.
    pub fn meta(&self) -> &MapMeta {
        &self.0.meta
    }

    /// The map's packs, to check before it is taken into a session.
    pub fn packs(&self) -> &[PackRef] {
        &self.0.packs
    }

    /// Whether `is` holds of the map, to check before it is taken into a session. Only the answer leaves here: the map's generations are not
    /// yet a session's.
    pub fn is(&self, is: fn(&Map) -> bool) -> bool {
        is(&self.0)
    }

    /// The map's objects, to check before it is taken into a session (a reader above `doc` checks what `doc` cannot,
    /// such as a wall plan's walls meeting only at their ends).
    pub fn objects(&self) -> impl Iterator<Item = &Object> + '_ {
        self.0.objects.iter().map(|o| o.as_ref())
    }
}

// Names are bounded the same everywhere.
const _: () = assert!(MAX_NAME <= MAX_TITLE);
