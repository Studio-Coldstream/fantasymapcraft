//! Objects and their payloads (architecture §2.3).
//!
//! **Payloads.** [`Payload::Painted`] (a `brush-model` [`Painted`] stack: polygon land is a
//! [`fantasymapcraft_brush_model::EntryContent::Polygon`] in a region); [`Payload::Instance`], a placed
//! symbol; [`Payload::FillArea`], an area filled with symbols (HP-05: the area and its parameters
//! are stored, and so are the instances it placed, each naming the area and its slot);
//! [`Payload::Line`], a river, road, trail or sea route ([`crate::line`]); [`Payload::Label`]
//! ([`crate::label`]); [`Payload::Realm`] ([`crate::realm`]); [`Payload::Decoration`], a scale bar,
//! a frame, a key of places or a title box ([`crate::finish`]); [`Payload::Junction`], a road junction
//! ([`crate::junction`]); [`Payload::Quarter`], a part of a town that fills itself
//! ([`crate::quarter`]); [`Payload::Wall`], a town wall ([`crate::wall`]); [`Payload::WallPlan`], a Battle map's
//! walls, rooms and openings ([`crate::wall_plan`]). The other payloads of §2.3 (reference images,
//! heightmaps, `Modulate`, and the City and Battle kinds) come with the features that make them,
//! Every object, whatever its payload, carries its style overrides ([`StyleOverrides`], R4 K1).
//!
//! **Symbols by document-owned ids** (r5-plan §3.5): a [`SymbolChoice`] names a pack's slot or
//! symbol by [`RefId`] and [`PackRef`], never by a `pack` type (`doc` and `pack` are both layer 3).
//! `tools` converts `pack`'s ids into these when it writes; `derive` resolves them when it draws.
//!
//! **Ids.** [`Payload::nested_ids`] lists the ids a payload owns (they come from the map's
//! allocator, so they are unique across the map); [`Payload::remap_ids`] passes every id a payload
//! holds, owned or named (an instance's area, a line's ends, a realm's parent), through a map: the engine's re-keying of
//! provisional ids. The two walk the same fields per kind, side by side below, so a kind that
//! adds an id adds it to both.
//!
//! **References are not checked by the map.** An instance names its fill area by id, a line the
//! objects its ends meet, a realm its parent; the map does not require those objects to exist (an
//! area deleted leaves its instances as hand-placed ones). The commands that make them check them.
//! The junctions a route names are the exception: reading a map checks them
//! ([`crate::Map::check_network`]). Every named id counts towards the ids the allocator must be
//! past ([`Payload::reserved_ids`]), so reading refuses a floor at or below one (#213).

use fantasymapcraft_base::{Limits, ObjectId, Seed};
use fantasymapcraft_brush_model::{Base, CheckWork, Entry, Outline, Owner, Painted};
use fantasymapcraft_geom::{GridPoint, MultiPolygon, Ring};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::check::{bounded_list, count, int, range, region_within, stored_struct, text};
use crate::layer::MAX_NAME;
use crate::line::{MAX_ROUTE_WIDTH_MU, MIN_ROUTE_WIDTH_MU};
use crate::{
    Biome, CoreKind, Decoration, DocError, Generation, Junction, Label, LayerId, Line, PackRef, PayloadKind, Quarter, Realm, RefId, StyleOverrides, Surface,
    TownWall, WallPlan,
};

/// Rotation steps in a whole turn: an instance's rotation is a `u16` count of them.
pub const ROTATION_STEPS: u32 = 1 << 16;
/// A scale of 1, as an instance stores it (16.16 fixed point).
pub const SCALE_ONE: u32 = 1 << 16;
/// The smallest scale an instance takes: 1/64.
pub const MIN_SCALE: u32 = SCALE_ONE / 64;
/// The largest scale an instance takes: 64.
pub const MAX_SCALE: u32 = SCALE_ONE * 64;
/// The most symbols in a fill area's mix.
pub const MAX_MIX: u64 = 64;
/// The largest weight of one symbol in a mix.
pub const MAX_WEIGHT: u32 = 1 << 20;
/// The most vertices of a fill area's shape.
pub const MAX_AREA_VERTICES: u64 = 1 << 16;
/// The widest spacing of a fill area, in map units: the widest extent [`Limits`] allow.
pub const MAX_SPACING_MU: f64 = (1u64 << 20) as f64;
/// The most sources a fill area names ([`FillSource`]).
pub const MAX_SOURCES: u64 = 64;

bounded_list!(max_mix, "mix", MAX_MIX);
bounded_list!(max_sources, "sources", MAX_SOURCES);

// Serde for a fill area's shape: written as any region, read within [`MAX_AREA_VERTICES`].
region_within!(area_shape, super::MAX_AREA_VERTICES);

/// How a painted object composes (§2.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PaintedKind {
    /// Membership by latest wins; settles by prefix (D22).
    #[schemars(description = "An area: the latest stroke decides what is inside.")]
    Region,
    /// Erase-then-compose, never settled in v1 (D24).
    #[schemars(description = "Ink: the strokes are drawn over each other.")]
    MarkGroup,
}

/// Which symbol an instance shows, by document-owned ids (see the [module](self) docs).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum SymbolChoice {
    /// A slot of the vocabulary (`mountain.peak`), resolved in the packs the map's look uses; the
    /// seed picks the variant.
    Slot { slot: RefId, variant_seed: Seed },
    /// One symbol of one exact pack.
    Pinned { pack: PackRef, symbol: RefId },
}

impl SymbolChoice {
    fn validate(&self) -> Result<(), DocError> {
        match self {
            SymbolChoice::Slot { .. } => Ok(()),
            SymbolChoice::Pinned { pack, .. } => no_name(pack),
        }
    }
}

/// `Ok` if `pack`, which is not in the map's list of packs, has no name: that is told there, once.
pub(crate) fn no_name(pack: &PackRef) -> Result<(), DocError> {
    if pack.name.is_none() { Ok(()) } else { Err(DocError::PackName) }
}

stored_struct! {
    /// Where and how an instance is placed, canonically: a grid point, a rotation in
    /// [`ROTATION_STEPS`] per turn, a 16.16 fixed-point scale and a mirror. The symbol is mirrored
    /// across the vertical line through its anchor first, then scaled and rotated (clockwise, `y`
    /// down) about its anchor, and moved so its anchor is at the point.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub struct Xform via RawXform = "RawXform", checked |x| x.validate();
    {
        /// The symbol's anchor, in quanta, inside the map's limits.
        #[schemars(range(min = -fantasymapcraft_brush_model::outline::MAX_COORDINATE, max = fantasymapcraft_brush_model::outline::MAX_COORDINATE))]
        pub x: i64,
        #[schemars(range(min = -fantasymapcraft_brush_model::outline::MAX_COORDINATE, max = fantasymapcraft_brush_model::outline::MAX_COORDINATE))]
        pub y: i64,
        pub rotation: u16,
        /// [`MIN_SCALE`] to [`MAX_SCALE`]; [`SCALE_ONE`] is the symbol's own size.
        #[schemars(range(min = MIN_SCALE, max = MAX_SCALE))]
        pub scale: u32,
        pub flip: bool,
    }
}

impl Xform {
    /// Unrotated, unscaled and unmirrored at `at`.
    pub fn at(at: GridPoint) -> Self {
        Self { x: at.x, y: at.y, rotation: 0, scale: SCALE_ONE, flip: false }
    }

    pub fn point(&self) -> GridPoint {
        GridPoint::new(self.x, self.y)
    }

    /// Checks the scale; the position is checked against the map's limits by the payload.
    pub fn validate(&self) -> Result<(), DocError> {
        int("instance scale", self.scale.into(), MIN_SCALE.into(), MAX_SCALE.into())
    }
}

/// Where in its fill area an instance came from (HP-05): a cell of the area's lattice and the
/// ordinal of the candidate in it. Its identity across re-derivations.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SlotKey {
    pub cell: [i32; 2],
    pub ordinal: u32,
}

/// What the user changed on an instance of a fill area, so re-deriving the area keeps it (HP-05's
/// placement record; its style overrides are the object's own, `ObjectContent::style`, R4 K1).
/// The changed values themselves are the instance's own: these say which of them to keep.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlacementOverrides {
    /// Kept as it is by every re-derivation.
    pub pinned: bool,
    /// Deleted: the slot stays empty (only an area's instance has one).
    pub tombstone: bool,
    /// Its position was set by hand.
    pub moved: bool,
    /// Its scale or rotation was set by hand.
    pub scaled: bool,
    /// Its symbol or variant was chosen by hand.
    pub variant: bool,
    /// Its colours were chosen by hand, the look's own among them, in an area whose mix gives colours ([`MixItem::style`]):
    /// they are kept, where the others' follow the mix. Elsewhere an instance's own colours are by hand anyway. Left out when
    /// not so, as in maps stored before mixes had colours.
    #[serde(default, skip_serializing_if = "is_false")]
    pub coloured: bool,
}

impl PlacementOverrides {
    /// Whether anything on it was changed by hand.
    pub fn any(&self) -> bool {
        self.pinned || self.tombstone || self.moved || self.scaled || self.variant || self.coloured
    }
}

stored_struct! {
    /// One symbol of a fill area's mix and its weight, 1 to [`MAX_WEIGHT`].
    #[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub struct MixItem via RawMixItem = "RawMixItem", checked |m| m.validate();
    {
        /// For a slot, the instance's variant seed is derived from this one and its slot key.
        pub symbol: SymbolChoice,
        #[schemars(range(min = 1, max = MAX_WEIGHT))]
        pub weight: u32,
        /// The colours of their own its instances are given, by role; only a fill area's mix may have some. Left out when
        /// there are none, so mixes stored before keep their bytes and their hash.
        #[serde(default, skip_serializing_if = "StyleOverrides::is_empty")]
        pub style: StyleOverrides,
    }
}

impl MixItem {
    /// `symbol` with a weight and no colours of its own.
    pub fn new(symbol: SymbolChoice, weight: u32) -> Self {
        Self { symbol, weight, style: StyleOverrides::default() }
    }

    pub fn validate(&self) -> Result<(), DocError> {
        self.style.validate()?;
        self.symbol.validate()?;
        int("mix weight", self.weight.into(), 1, MAX_WEIGHT.into())
    }

    /// [`MixItem::validate`] of the mix of a town's buildings or trees, which take their colours from elsewhere.
    pub(crate) fn validate_plain(&self) -> Result<(), DocError> {
        if !self.style.is_empty() {
            return Err(DocError::OutOfRange { field: "mix colours" });
        }
        self.validate()
    }
}

impl FillSource {
    /// This source with the object or layer it names passed through `map` (layer ids come from the
    /// same allocator as objects').
    pub fn remap(&self, map: &dyn Fn(ObjectId) -> ObjectId) -> FillSource {
        let of = match self.of {
            SourceRef::Object(id) => SourceRef::Object(map(id)),
            SourceRef::Layer(LayerId(id)) => SourceRef::Layer(LayerId(map(id))),
            core @ SourceRef::Core(_) => core,
        };
        FillSource { role: self.role, of }
    }
}

/// What a fill area's source is, by reference (D110): an object, a user layer or group (with what
/// is in it), or a whole core layer (with what is added to it later). Never a copy of its geometry:
/// the commands read the source when they derive the fill, so what it came from is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum SourceRef {
    Object(ObjectId),
    Layer(LayerId),
    Core(CoreKind),
}

/// How a fill area reads a source (the roles of the adaptive-layers design, D110).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SourceRole {
    /// The fill's area is this object's area (a region's outline, a realm's or another fill's
    /// shape); [`FillArea::shape`] holds it as the instances were last derived from it.
    Area,
    /// The fill stays on it (as [`FillArea::keep_on_land`] keeps it on land).
    Bound,
    /// Nothing is placed on it (water, roads, other fills).
    Avoid,
}

/// How much room a fill leaves the roads it keeps off, or the water.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RoadRoom {
    /// Symbols may overlap one: trunks and the bases of mountains stay off it, but a crown or a peak may reach across it.
    Feet,
    /// Symbols stay clear of one: no part of a symbol reaches it.
    Whole,
}

/// One source of a fill area and how it is read. A fill area's sources are sorted and unique;
/// at most one is its area, and that one is an object.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FillSource {
    pub role: SourceRole,
    pub of: SourceRef,
}

stored_struct! {
    /// An area filled with symbols (HP-05, N-W-08): its shape and parameters, the intent its
    /// instances were placed from. The instances are objects of their own that name it.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub struct FillArea via RawFillArea = "RawFillArea", checked |f| f.validate();
    {
        /// Canonical, not empty, at most [`MAX_AREA_VERTICES`] vertices: read against that budget,
        /// so a larger shape is refused before any of its geometry is built.
        #[serde(with = "area_shape")]
        #[schemars(with = "fantasymapcraft_brush_model::outline::Region", extend("minItems" = 1))]
        pub shape: MultiPolygon,
        /// 1 to [`MAX_MIX`] symbols.
        #[serde(deserialize_with = "max_mix")]
        #[schemars(length(min = 1, max = MAX_MIX))]
        pub mix: Vec<MixItem>,
        /// The lattice's cell side, in map units: more than 0, at most [`MAX_SPACING_MU`].
        #[schemars(range(max = MAX_SPACING_MU), extend("exclusiveMinimum" = 0))]
        pub spacing_mu: f64,
        /// The share of cells that hold a symbol, 0 to 1.
        #[schemars(range(min = 0.0, max = 1.0))]
        pub density: f64,
        /// The scales symbols take, `[least, most]`, each [`MIN_SCALE`] to [`MAX_SCALE`].
        #[schemars(inner(range(min = MIN_SCALE, max = MAX_SCALE)))]
        pub size: [u32; 2],
        /// The rotations symbols take, from the first to the second clockwise (wrapping through
        /// 0), in [`ROTATION_STEPS`] per turn.
        pub rotation: [u16; 2],
        /// Whether symbols are mirrored at random.
        pub flip: bool,
        /// How much symbols thin and shrink toward the area's edge, 0 (not at all) to 1.
        #[schemars(range(min = 0.0, max = 1.0))]
        pub edge_falloff: f64,
        /// Whether no symbol is placed on water (N-W-08's "kept on land").
        pub keep_on_land: bool,
        pub seed: Seed,
        /// The version of the placement recipe, 1 or 2; old versions stay evaluable (§5.4). They choose the same places and differ in what
        /// keeps a symbol from one: in 1 the circle about its anchor that holds its footprint, and the box about its drawing where whole
        /// symbols keep off; in 2 the outline of its footprint, or of its drawing itself.
        #[schemars(range(min = 1, max = FILL_RECIPES))]
        pub recipe_version: u32,
        /// What the area was made from and what it keeps to or off, by reference (R5 SC4, D110);
        /// at most [`MAX_SOURCES`]. Left out when empty, so areas stored before them keep their
        /// bytes and their hash.
        #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "max_sources")]
        #[schemars(length(max = MAX_SOURCES))]
        pub sources: Vec<FillSource>,
        /// Whether the fill re-arranges itself when what it reads changes (R5 AD1, D110): its
        /// sources, the land it keeps to and its area object. Off, it is frozen: nothing moves
        /// until it is switched on again or derived by hand. Left out when off, so fills stored
        /// before it keep their bytes and their hash, and read as off.
        #[serde(default, skip_serializing_if = "is_false")]
        pub adapts: bool,
        /// Hide the fill's placed symbols without changing their placement. Absent in older maps.
        #[serde(default, skip_serializing_if = "is_false")]
        pub hidden: bool,
        /// How much room it leaves the roads it keeps off. Left out in fills stored before it, which keep whole symbols off a
        /// road with a band, and nothing off one of dashes alone.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub roads: Option<RoadRoom>,
        /// How much room it leaves the rivers and lakes it keeps off. Left out in fills stored before it, whose symbols stand
        /// off them by their feet alone.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub water: Option<RoadRoom>,
        /// How wide, in map units, it takes the line of a bank to be that keeps whole symbols off, where the river gives its banks no
        /// width of its own, and of a lake: as the look drew them when the fill was made, 0 (none), or 0.01 to 1,000. Left out for
        /// 0.15, as in fills stored before it, so another look moves no symbol. One given as 0.15 is read as left out.
        #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "banks")]
        #[schemars(extend("anyOf" = [{ "minimum": 0.0, "maximum": 0.0 }, { "minimum": MIN_ROUTE_WIDTH_MU, "maximum": MAX_ROUTE_WIDTH_MU }]))]
        pub bank_mu: Option<f64>,
        /// Whether its symbols stand clear of the settlements, landmarks and other single things placed on its world map, and of the
        /// map's names, whatever layer they are in: no part of a symbol reaches one. Left out when not, as in fills stored before it,
        /// which keep off what stands in the layers of its sources by their footprints, and off no name.
        #[serde(default, skip_serializing_if = "is_false")]
        pub off_places: bool,
        /// That the fill is *settled* (R5 AD1c): what deriving it whole gives, against the pack
        /// footprints whose digest this is. Set by every whole derivation of an adapting fill and
        /// kept by a windowed one; cleared by what may leave it otherwise (an unlock of it or of
        /// what holds its instances). Absent, as in fills stored before it, the fill's next
        /// adapting edit derives it whole. Bookkeeping, not content: not in the semantic hash
        /// (a settled fill's windows give what the whole fill gives, so it changes no result,
        /// only how one is worked out); left out when absent, so stored fills keep their bytes.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub settled: Option<u64>,
    }
}

/// The versions of the recipe that fills are placed by ([`FillArea::recipe_version`]).
pub const FILL_RECIPES: u32 = 2;
/// The first of them whose symbols are kept off by their outlines.
pub const FILL_BY_OUTLINE: u32 = 2;

/// How wide banks count, in map units, for a fill that says nothing of it ([`FillArea::bank_mu`]): what the format means by one left out,
/// whatever a look draws.
pub const USUAL_BANK_MU: f64 = 0.15;

/// A stored [`FillArea::bank_mu`], in the one form its width has.
fn banks<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<f64>, D::Error> {
    Ok(Option::<f64>::deserialize(d)?.and_then(FillArea::banks_of))
}

fn is_false(b: &bool) -> bool {
    !*b
}

impl FillArea {
    /// The [`FillArea::bank_mu`] of banks `wide` map units: each width has one form, so that maps that mean the same are written, and hash,
    /// the same. Nothing for [`USUAL_BANK_MU`], and one zero, whatever its sign.
    pub fn banks_of(wide: f64) -> Option<f64> {
        // Adding 0 turns −0 into 0 and leaves every other number.
        (wide != USUAL_BANK_MU).then_some(wide + 0.0)
    }

    /// Whether its mix gives some of its instances colours of their own.
    pub fn gives_colours(&self) -> bool {
        self.mix.iter().any(|m| !m.style.is_empty())
    }

    /// Checks every parameter; the shape's coordinates are checked against the map's limits by
    /// the payload.
    pub fn validate(&self) -> Result<(), DocError> {
        if self.shape.is_empty() {
            return Err(DocError::OutOfRange { field: "fill area shape" });
        }
        int("fill area recipe", self.recipe_version.into(), 1, FILL_RECIPES.into())?;
        count("fill area vertices", self.shape.rings().map(|r| r.points().len()).sum(), 3, MAX_AREA_VERTICES)?;
        count("mix", self.mix.len(), 1, MAX_MIX)?;
        self.mix.iter().try_for_each(MixItem::validate)?;
        if self.spacing_mu <= 0.0 {
            return Err(DocError::OutOfRange { field: "fill area spacing" });
        }
        // Also refuses a spacing that is not a number.
        range("fill area spacing", self.spacing_mu, 0.0, MAX_SPACING_MU)?;
        range("fill area density", self.density, 0.0, 1.0)?;
        range("fill area edge falloff", self.edge_falloff, 0.0, 1.0)?;
        let [least, most] = self.size;
        for s in [least, most] {
            int("fill area size", s.into(), MIN_SCALE.into(), MAX_SCALE.into())?;
        }
        if least > most {
            return Err(DocError::OutOfRange { field: "fill area size" });
        }
        self.bank_mu.filter(|w| *w != 0.0).map_or(Ok(()), |w| range("fill area banks", w, MIN_ROUTE_WIDTH_MU, MAX_ROUTE_WIDTH_MU))?;
        // One made otherwise than by `banks_of` would be a second form of the same.
        if self.bank_mu.and_then(FillArea::banks_of).map(f64::to_bits) != self.bank_mu.map(f64::to_bits) {
            return Err(DocError::OutOfRange { field: "fill area banks" });
        }
        count("fill area sources", self.sources.len(), 0, MAX_SOURCES)?;
        if !self.sources.windows(2).all(|w| matches!(w, [a, b] if a < b)) {
            return Err(DocError::OutOfRange { field: "fill area sources" });
        }
        let areas = self.sources.iter().filter(|s| s.role == SourceRole::Area);
        if areas.clone().count() > 1 || areas.clone().any(|s| !matches!(s.of, SourceRef::Object(_))) {
            return Err(DocError::OutOfRange { field: "fill area source" });
        }
        Ok(())
    }

    /// The object the area was made from, if it was made from one.
    pub fn area_source(&self) -> Option<ObjectId> {
        self.sources.iter().find_map(|s| match (s.role, s.of) {
            (SourceRole::Area, SourceRef::Object(id)) => Some(id),
            _ => None,
        })
    }
}

/// What an object is. `#[non_exhaustive]`: more payloads come with their features, each with the next free
/// tag of the semantic hash (`hash`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
#[schemars(description = "What an object is: one of these kinds.")]
#[non_exhaustive]
pub enum Payload {
    /// A painted stack: entries (intent), base and outline (stored results). Its own
    /// deserializer checks it (`brush-model`); the map checks it again against its limits.
    Painted { kind: PaintedKind, painted: Painted },
    /// A placed symbol: which, where, the fill area and slot it came from (none when placed by
    /// hand), and what the user changed on it.
    Instance {
        choice: SymbolChoice,
        xform: Xform,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        area: Option<(ObjectId, SlotKey)>,
        #[serde(default)]
        placement: PlacementOverrides,
    },
    /// An area filled with symbols.
    FillArea(FillArea),
    /// A river, road, trail or sea route.
    Line(Line),
    /// Text at a point or along a curve.
    Label(Label),
    /// A named area of land, drawn inside land.
    Realm(Realm),
    /// A scale bar, frame, key of places or title box.
    Decoration(Decoration),
    /// A road junction (R5 LI5a): not drawn; the routes that meet there name it.
    Junction(Junction),
    /// A soft-edged area of ground colour, drawn inside land (R5 BI1).
    Biome(Biome),
    /// A flat area of a town with a hard edge (R6 C2).
    Surface(Surface),
    /// A part of a town that fills itself (R6 C7): not drawn; what stands in it names it.
    Quarter(Quarter),
    /// A town wall (R6 C5): its body is drawn; its towers and gates are instances that name it.
    Wall(TownWall),
    /// A Battle map's walls, rooms and openings (R7 §3): its rooms' floors and its walls are drawn.
    WallPlan(WallPlan),
}

impl Payload {
    /// Whether it is painted, with something in its base that only a draft's journal may still know
    /// ([`fantasymapcraft_brush_model::painted::RunOutput`]).
    pub fn has_former(&self) -> bool {
        matches!(self, Payload::Painted { painted, .. } if painted.has_former())
    }

    /// What kind of content this is, for the core layers' checks.
    pub fn kind(&self) -> PayloadKind {
        match self {
            Payload::Painted { kind: PaintedKind::Region, .. } => PayloadKind::PaintedRegion,
            Payload::Painted { kind: PaintedKind::MarkGroup, .. } => PayloadKind::PaintedMarks,
            Payload::Instance { .. } => PayloadKind::Instance,
            Payload::FillArea(_) => PayloadKind::FillArea,
            Payload::Line(_) => PayloadKind::Line,
            Payload::Label(_) => PayloadKind::Label,
            Payload::Realm(_) => PayloadKind::Realm,
            Payload::Decoration(_) => PayloadKind::Decoration,
            Payload::Junction(_) => PayloadKind::Junction,
            Payload::Biome(_) => PayloadKind::Biome,
            Payload::Surface(_) => PayloadKind::Surface,
            Payload::Quarter(_) => PayloadKind::Quarter,
            Payload::Wall(_) => PayloadKind::Wall,
            Payload::WallPlan(_) => PayloadKind::WallPlan,
        }
    }

    /// The ids inside the payload that name things of their own (a painted stack's entries and
    /// base runs; no other kind owns one: those that name objects name them, [`Payload::named_ids`]). They come from the map's allocator like
    /// object ids, so they are unique across the map and the allocator is raised past them on
    /// reading. [`Payload::remap_ids`] walks the same ids, and the ids the payload names.
    pub fn nested_ids(&self) -> impl Iterator<Item = ObjectId> + '_ {
        let painted = match self {
            Payload::Painted { painted, .. } => Some(painted),
            Payload::Instance { .. }
            | Payload::FillArea(_)
            | Payload::Line(_)
            | Payload::Label(_)
            | Payload::Realm(_)
            | Payload::Decoration(_)
            | Payload::Junction(_)
            | Payload::Biome(_)
            | Payload::Surface(_)
            | Payload::Quarter(_)
            | Payload::Wall(_)
            | Payload::WallPlan(_) => None,
        };
        painted.into_iter().flat_map(|p| p.base.iter().flat_map(|b| b.runs.iter().map(|r| r.id)).chain(p.entries.iter().map(|e| e.id())))
    }

    /// The ids of other objects the payload names, which it does not own: an instance's fill
    /// area, the objects a line's ends meet, the junctions its steps meet and the rivers its bridges are sized for, a realm's parent,
    /// the objects a fill area's sources name, the object a label points to, the places a key
    /// orders. [`Payload::remap_ids`] maps these too.
    pub fn named_ids(&self) -> impl Iterator<Item = ObjectId> + '_ {
        let (a, b) = match self {
            Payload::Instance { area, .. } => (area.map(|(id, _)| id), None),
            Payload::Line(l) => (l.ends[0].object(), l.ends[1].object()),
            Payload::Realm(r) => (r.parent, None),
            Payload::Label(l) => (l.leader, None),
            Payload::Painted { .. }
            | Payload::FillArea(_)
            | Payload::Decoration(_)
            | Payload::Junction(_)
            | Payload::Biome(_)
            | Payload::Surface(_)
            | Payload::Quarter(_)
            | Payload::Wall(_)
            | Payload::WallPlan(_) => (None, None),
        };
        let sources = match self {
            Payload::FillArea(f) => f.sources.as_slice(),
            _ => &[],
        };
        let ordered = match self {
            Payload::Decoration(crate::Decoration::PlaceKey(k)) => k.order.as_slice(),
            _ => &[],
        };
        a.into_iter()
            .chain(b)
            .chain(self.junction_ids())
            .chain(sources.iter().filter_map(|s| match s.of {
                SourceRef::Object(id) => Some(id),
                SourceRef::Layer(_) | SourceRef::Core(_) => None,
            }))
            .chain(ordered.iter().copied())
            .chain(self.bridged_ids())
    }

    /// The rivers a road's own bridges are sized for.
    fn bridged_ids(&self) -> impl Iterator<Item = ObjectId> + '_ {
        let over = match self {
            Payload::Line(crate::Line { bridges: Some(b), .. }) => b.over.as_slice(),
            _ => &[],
        };
        over.iter().map(|b| b.river)
    }

    /// The junctions a route's steps meet, in step order.
    fn junction_ids(&self) -> impl Iterator<Item = ObjectId> + '_ {
        let tags = match self {
            Payload::Line(l) => l.junctions.as_slice(),
            _ => &[],
        };
        tags.iter().map(|j| j.node)
    }

    /// The ids, besides those it owns, that the id allocator must be past: every object it names
    /// ([`Payload::named_ids`]) and the layers a fill area's sources name (a line's since R5 LI5a,
    /// the others since #213). They are references, not owned ids, so they count towards no
    /// uniqueness check; counting them towards the allocator means a named id is never handed out
    /// again, even after its object or layer is gone, so a new one never silently becomes a fill's
    /// source, an instance's fill or a realm's parent.
    pub fn reserved_ids(&self) -> impl Iterator<Item = ObjectId> + '_ {
        let sources = match self {
            Payload::FillArea(f) => f.sources.as_slice(),
            _ => &[],
        };
        self.named_ids().chain(sources.iter().filter_map(|s| match s.of {
            SourceRef::Layer(layer) => Some(layer.0),
            SourceRef::Object(_) | SourceRef::Core(_) => None,
        }))
    }

    /// The payload with every id it holds passed through `map`: those it owns
    /// ([`Payload::nested_ids`], and the owners in a painted outline) and those it names
    /// ([`Payload::named_ids`]). What the engine uses to re-key provisional ids (architecture §2.4);
    /// a kind added here needs no `engine` change. A fill area's sources are sorted again (a remap
    /// need not keep their order), and two that come to name one object or layer are merged when
    /// they have the same role. Refused when a painted outline it gives is not valid, and when two
    /// sources of different roles come to name one object or layer
    /// ([`DocError::SourceRoles`]).
    pub fn remap_ids(&self, map: &dyn Fn(ObjectId) -> ObjectId) -> Result<Payload, DocError> {
        Ok(match self {
            Payload::Painted { kind, painted } => Payload::Painted { kind: *kind, painted: remap_painted(painted, map)? },
            Payload::Instance { choice, xform, area, placement } => {
                Payload::Instance { choice: choice.clone(), xform: *xform, area: area.map(|(id, slot)| (map(id), slot)), placement: *placement }
            }
            Payload::FillArea(f) => Payload::FillArea(FillArea { sources: remap_sources(&f.sources, map)?, ..f.clone() }),
            Payload::Line(l) => Payload::Line(Line {
                ends: l.ends.map(|e| e.remap(map)),
                junctions: l.junctions.iter().map(|j| crate::StepJunction { node: map(j.node), ..*j }).collect(),
                bridges: l.bridges.as_ref().map(|b| {
                    let mut over: Vec<_> = b.over.iter().map(|b| crate::RiverBridge { river: map(b.river), ..*b }).collect();
                    over.sort_by_key(|b| b.river);
                    crate::RoadBridges { over, ..*b }
                }),
                ..l.clone()
            }),
            Payload::Label(l) => Payload::Label(Label { leader: l.leader.map(map), ..l.clone() }),
            Payload::Realm(r) => Payload::Realm(Realm { parent: r.parent.map(map), ..r.clone() }),
            Payload::Decoration(crate::Decoration::PlaceKey(k)) => {
                Payload::Decoration(crate::Decoration::PlaceKey(crate::PlaceKey { order: k.order.iter().map(|&id| map(id)).collect(), ..k.clone() }))
            }
            Payload::Decoration(d) => Payload::Decoration(d.clone()),
            Payload::Junction(j) => Payload::Junction(*j),
            Payload::Biome(b) => Payload::Biome(b.clone()),
            Payload::Surface(s) => Payload::Surface(s.clone()),
            Payload::Quarter(q) => Payload::Quarter(q.clone()),
            Payload::Wall(w) => Payload::Wall(w.clone()),
            // Its ids are its own, not the map's.
            Payload::WallPlan(p) => Payload::WallPlan(p.clone()),
        })
    }

    /// Checks the payload against the map's limits.
    pub fn validate(&self, limits: &Limits) -> Result<(), DocError> {
        match self {
            Payload::Painted { painted, .. } => Ok(painted.validate(limits)?),
            Payload::Instance { choice, xform, area, placement } => {
                choice.validate()?;
                xform.validate()?;
                xform.point().check(limits)?;
                if placement.tombstone && area.is_none() {
                    return Err(DocError::OutOfRange { field: "instance tombstone" });
                }
                Ok(())
            }
            Payload::FillArea(f) => {
                f.validate()?;
                f.shape.rings().flat_map(Ring::points).try_for_each(|p| p.check(limits))?;
                Ok(())
            }
            Payload::Line(l) => {
                l.validate()?;
                l.check_limits(limits)
            }
            Payload::Label(l) => {
                l.validate()?;
                l.check_limits(limits)
            }
            Payload::Realm(r) => {
                r.validate()?;
                r.check_limits(limits)
            }
            Payload::Decoration(d) => d.validate(limits),
            Payload::Junction(j) => j.check_limits(limits),
            Payload::Biome(b) => {
                b.validate()?;
                b.check_limits(limits)
            }
            Payload::Surface(s) => {
                s.validate()?;
                s.check_limits(limits)
            }
            Payload::Quarter(q) => {
                q.validate()?;
                q.check_limits(limits)
            }
            Payload::Wall(w) => {
                w.validate()?;
                w.check_limits(limits)
            }
            Payload::WallPlan(p) => {
                p.validate()?;
                p.check_limits(limits)
            }
        }
    }
}

/// A fill area's sources passed through `map`, sorted and unique again (see
/// [`Payload::remap_ids`]). Two sources that named different things and come to name the same
/// one are merged when they have the same role, and refused when they do not: a fill would then
/// keep to and off one shape, which no command makes.
fn remap_sources(sources: &[FillSource], map: &dyn Fn(ObjectId) -> ObjectId) -> Result<Vec<FillSource>, DocError> {
    let mut pairs: Vec<(FillSource, SourceRef)> = sources.iter().map(|s| (s.remap(map), s.of)).collect();
    pairs.sort_unstable_by_key(|(s, was)| (s.of, s.role, *was));
    for group in pairs.chunk_by(|a, b| a.0.of == b.0.of) {
        for (i, (a, was_a)) in group.iter().enumerate() {
            if group.iter().skip(i + 1).any(|(b, was_b)| b.role != a.role && was_b != was_a) {
                let id = match a.of {
                    SourceRef::Object(id) | SourceRef::Layer(LayerId(id)) => id,
                    // A core layer is never remapped, so it cannot meet another source's id.
                    SourceRef::Core(_) => continue,
                };
                return Err(DocError::SourceRoles { id });
            }
        }
    }
    let mut out: Vec<FillSource> = pairs.into_iter().map(|(s, _)| s).collect();
    out.sort_unstable();
    out.dedup();
    Ok(out)
}

/// An entry with its id passed through `map`.
/// The entry itself, shared, when `map` keeps its id (P1b-M1a).
pub fn remap_entry(e: &Entry, map: &dyn Fn(ObjectId) -> ObjectId) -> Entry {
    e.with_id(map(e.id()))
}

fn remap_painted(p: &Painted, map: &dyn Fn(ObjectId) -> ObjectId) -> Result<Painted, DocError> {
    let entries = p.entries.iter().map(|e| remap_entry(e, map)).collect();
    let base = match &p.base {
        None => None,
        Some(b) => Some(Base { outline: remap_outline(&b.outline, map)?, runs: b.runs.iter().map(|r| r.with_id(map(r.id))).collect() }),
    };
    Ok(Painted { base, entries, outline: remap_outline(&p.outline, map)? })
}

fn remap_outline(o: &Outline, map: &dyn Fn(ObjectId) -> ObjectId) -> Result<Outline, DocError> {
    Ok(o.with_owners(&|w: Owner| match w {
        Owner::Entry(id) => Owner::Entry(map(id)),
        Owner::BaseRun(id) => Owner::BaseRun(map(id)),
    }))
}

/// An object as the map stores it, shared between versions behind an `Arc` (§3.4). Built only by
/// the map's edits and its reader, which check it; its generation changes with every edit.
///
/// It records the heap bytes its content owns when it is made (architecture §3.3: every shared
/// node records its size at creation), so measuring memory walks pointers, not contents
/// ([`crate::memory`]). Equality compares the id, generation and content, not that record.
#[derive(Clone, Debug)]
pub struct Object {
    pub(crate) id: ObjectId,
    pub(crate) generation: Generation,
    pub(crate) content: ObjectContent,
    pub(crate) heap: crate::memory::ObjectHeap,
}

impl PartialEq for Object {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.generation == other.generation && self.content == other.content
    }
}

impl Object {
    /// An object, with the heap bytes of its content measured once, here.
    pub(crate) fn new(id: ObjectId, generation: Generation, content: ObjectContent) -> Object {
        let heap = crate::memory::ObjectHeap::of(&content);
        Object { id, generation, content, heap }
    }

    pub fn id(&self) -> ObjectId {
        self.id
    }

    /// The cache identity (§2.6); not content.
    pub fn generation(&self) -> Generation {
        self.generation
    }

    pub fn content(&self) -> &ObjectContent {
        &self.content
    }

    pub fn name(&self) -> &str {
        &self.content.name
    }

    pub fn locked(&self) -> bool {
        self.content.locked
    }

    pub fn payload(&self) -> &Payload {
        &self.content.payload
    }
}

/// An object's content: what an edit gives and what is stored, without the id and generation the
/// map assigns.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObjectContent {
    /// At most [`MAX_NAME`] bytes.
    #[serde(deserialize_with = "crate::layer::name_str")]
    #[schemars(length(max = MAX_NAME))]
    pub name: String,
    pub locked: bool,
    /// The object's own changes on top of the map's look (R4 K1; architecture §2.1's
    /// `Object::look`): written only when it has some, so objects from before it keep their
    /// bytes.
    #[serde(default, skip_serializing_if = "StyleOverrides::is_empty")]
    pub style: StyleOverrides,
    pub payload: Payload,
}

impl ObjectContent {
    /// An unlocked object with this name and payload, and no style overrides.
    pub fn new(name: impl Into<String>, payload: Payload) -> Self {
        Self { name: name.into(), locked: false, style: StyleOverrides::default(), payload }
    }

    /// Checks the name, the style overrides and the payload against the map's limits.
    pub fn validate(&self, limits: &Limits) -> Result<(), DocError> {
        text("name", &self.name, MAX_NAME)?;
        self.style.validate()?;
        self.payload.validate(limits)
    }

    /// [`ObjectContent::validate`]'s verdict, where `old`, the content this was made from, is valid
    /// under these same `limits`: a painted stack's is [`Painted::validate_after`]'s, which reads
    /// what changed; any other payload is checked whole.
    pub(crate) fn validate_after(&self, old: &ObjectContent, limits: &Limits, work: &mut CheckWork) -> Result<(), DocError> {
        let (Payload::Painted { painted, .. }, Payload::Painted { painted: before, .. }) = (&self.payload, &old.payload) else {
            return self.validate(limits);
        };
        text("name", &self.name, MAX_NAME)?;
        self.style.validate()?;
        Ok(painted.validate_after(before, limits, work)?)
    }
}

impl Payload {
    /// The things of packs that a title box's border, a ground, floors and walls are drawn as. What is named beside each decides what it does.
    pub fn drawing_refs(&self) -> impl Iterator<Item = &crate::PackItemRef> {
        let single = match self {
            Self::Surface(s) => s.drawn_as.as_ref(),
            Self::Decoration(crate::Decoration::Title(t)) => t.drawn_as.as_ref(),
            _ => None,
        };
        let plan = match self {
            Self::WallPlan(p) => Some(p),
            _ => None,
        };
        single.into_iter().chain(plan.into_iter().flat_map(crate::WallPlan::drawing_refs))
    }

    /// Without those of [`Payload::drawing_refs`] whose pack is not among `packs`: what is named beside each is drawn then.
    pub fn clear_unlisted_drawings(&mut self, packs: &[crate::PackRef]) {
        let retain = |item: &mut Option<crate::PackItemRef>| {
            if item.as_ref().is_some_and(|r| !packs.iter().any(|p| p.id == r.pack)) {
                *item = None;
            }
        };
        match self {
            Self::Surface(s) => retain(&mut s.drawn_as),
            Self::Decoration(crate::Decoration::Title(t)) => retain(&mut t.drawn_as),
            Self::WallPlan(p) => {
                for w in &mut p.walls {
                    retain(&mut w.drawn_as);
                }
                for r in &mut p.rooms {
                    retain(&mut r.drawn_as);
                }
            }
            _ => {}
        }
    }
}
