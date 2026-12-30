//! FantasyMapCraft `doc` (layer 3): the document model (architecture §2), its structural sharing
//! (§3.4) and its semantic hash (§2.6).
//!
//! - [`map`]: [`Map`], one immutable version of a document, with [`MapMeta`] (id, kind, title,
//!   extent, seed, cell grid, smallest feature, limits), look and pack references (opaque ids;
//!   `pack` resolves them), the generation records ([`GenerationRecord`]), and the pure edits that
//!   return the next version; [`LoadedMap`], the only way to read one;
//! - [`layer`]: [`MapKind`], the [`CoreKind`]s fixed per kind with stable ids and English names
//!   (translation keys), [`CoreLayer`] and its flat tree of user layers and groups
//!   ([`LayerNode`]);
//! - [`object`]: [`Object`] and its [`Payload`]: painted regions and mark groups (the `brush-model`
//!   [`fantasymapcraft_brush_model::Painted`] stack), placed symbols ([`SymbolChoice`],
//!   [`Xform`], [`SlotKey`], [`PlacementOverrides`]), fill areas ([`FillArea`]), lines, labels,
//!   realms and decorations, with the one walk of the ids a payload holds ([`Payload::remap_ids`]);
//! - [`line`]: [`Line`], a river, road, trail or sea route as `lines` takes it (steps, preset or
//!   style, seed, what its ends meet);
//! - [`junction`]: [`Junction`], a road junction, the steps of routes that meet it
//!   ([`StepJunction`]) and the network invariant every committed map holds
//!   ([`Map::check_network`]);
//! - [`look`]: [`MapLook`], the map's look by group with its [`LookOverrides`], and an object's
//!   [`StyleOverrides`] (R4 K1);
//! - [`label`]: [`Label`], text at a point or along a curve, with its style, alignment and
//!   overrides;
//! - [`biome`]: [`Biome`], a soft-edged area of ground colour kept as its core shape, drawn inside land;
//! - [`surface`]: [`Surface`], a flat area of a town with a hard edge: a square, a garden, a field, water, a quay;
//! - [`quarter`]: [`Quarter`], a part of a town that fills itself with houses, back buildings and trees;
//! - [`wall`]: [`TownWall`], a town wall, whose towers and gates follow the streets that cross it;
//! - [`wall_plan`]: [`WallPlan`], a Battle map's walls, rooms and openings as one planar arrangement;
//! - [`realm`]: [`Realm`], a named area kept as its intent shape, drawn inside land;
//! - [`finish`]: [`Decoration`], a scale bar, frame, key of places or title box;
//! - [`reference`]: the [`ReferencePicture`] under the map, to trace;
//! - [`paper`]: the [`PaperSheet`] singleton (parameters, the roll surface) and [`MapSettings`];
//! - [`store`]: [`ObjectStore`], the chunked, `Arc`-shared object map;
//! - [`memory`]: each version's shared nodes with the bytes they own, for retained-ownership
//!   accounting (§3.3);
//! - [`ids`]: [`LayerId`], [`Generation`] and [`Bookkeeping`] (the id allocator and generation
//!   counter, which are not undoable content), [`RefId`];
//! - [`hash`]: [`SemanticHash`] and its canonical encoding, defined there and independent of serde.
//!
//! **Versions and edits.** An edit (`Map::with_*`, `Map::without_object`, `Map::without_node`) borrows a version and
//! returns a new one, or a [`DocError`] (`base::Explain`); the version it started from is
//! unchanged. Commands, history and the journal are the engine's (layer 7).
//!
//! **Validation.** Values built in code are checked by their `validate` and by every edit; values
//! read with serde are checked on the way in, each through a private copy and a checked
//! conversion, and a whole map through [`LoadedMap`], which runs [`Map::validate`] (the map's own
//! limits, the exact core layers of its kind, every object in exactly one user layer of a core
//! layer that takes it, unique ids). Lists stop reading at their caps. As in `brush-model`, the
//! caps are per list: **the bundle decoder (`format`) must cap the bytes it hands to the reader.**
//!
//! Determinism: ordered maps and sorted lists only, no clock, no randomness.
//!
//! **Status: unstable P0c skeleton** (roadmap §10.1): the schema may change without migration
//! until format 1. Not here yet: reference images and the other payloads of §2.3, display units,
//! payload relationships checked by the map.

#![doc = "Unstable: provisional schema (P0c), may change without migration until format 1."]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

pub mod biome;
mod check;
pub use fantasymapcraft_base::unwritable;
mod error;
pub mod finish;
pub mod hash;
pub mod houses;
pub mod ids;
pub mod junction;
pub mod label;
pub mod layer;
pub mod line;
pub mod look;
pub mod map;
pub mod memory;
pub mod object;
pub mod paper;
pub mod quarter;
pub mod realm;
pub mod reference;
pub mod store;
pub mod surface;
pub mod travel;
pub mod wall;
pub mod wall_plan;

pub use biome::Biome;
pub use error::DocError;
pub use finish::{Decoration, Frame, FrameCorners, FrameOutside, FrameStyle, PlaceKey, ScaleBar, TitleBorder, TitleBox, TitleOutline};
pub use hash::{SemanticHash, semantic_hash};
pub use houses::{HouseRow, HouseStyle, StreetHouses, StreetSide};
pub use ids::{Bookkeeping, Generation, Generations, LayerId, RefId};
pub use junction::{Junction, NetworkBreak, StepJunction};
pub use label::{Align, Label, LabelAnchor, LabelOverrides};
pub use layer::{CoreKind, CoreLayer, Gathered, LayerNode, MapKind, NodeKind, PayloadKind};
pub use line::{DashPattern, Line, LineEnd, LineShape, LineSide, RiverBridge, RiverPreset, RoadBridges, RouteClass, RouteCurve, RouteStyle};
pub use look::{LookGroup, LookOverrides, MapLook, RoleColour, StyleOutline, StyleOverrides};
pub use map::{CellGrid, GenerationRecord, GridUnits, LayerTarget, LengthUnit, LoadedMap, MAX_PACK_NAME, Map, MapMeta, PackRef, RecipeParam};
pub use object::{
    FillArea, FillSource, MixItem, Object, ObjectContent, PaintedKind, Payload, PlacementOverrides, RoadRoom, SlotKey, SourceRef, SourceRole, SymbolChoice,
    Xform,
};
pub use paper::{Folds, GroundCover, MapDistance, MapSettings, OwnColour, PackItemRef, PaperMarks, PaperParams, PaperSheet, RollEdges, RollSurface};
pub use quarter::{BackBuildings, Quarter, QuarterTrees};
pub use realm::Realm;
pub use reference::{PictureFile, ReferencePicture, ReferencePlace};
pub use store::ObjectStore;
pub use surface::{Surface, SurfaceKind};
pub use travel::{GridShape, MAX_GRID_CELLS, MIN_GRID_CELL_MU, TravelGrid};
pub use wall::TownWall;
pub use wall_plan::{FloorKind, OpeningKind, OpeningState, PlanOpening, PlanRoom, PlanWall, WallMaterial, WallPlan, WallSide};
