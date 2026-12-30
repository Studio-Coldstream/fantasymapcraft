//! `scatter.fill`, `scatter.preview`, `scatter.update`, `scatter.rederive` and `scatter.spray`
//! (R5 SC4, N-W-08, D52): forests, hills and mountains filled into an area, sprayed along a stroke,
//! and derived again without losing what was pinned or deleted. The placement itself is the
//! `scatter` crate's (SC1); this module reads what it needs from the map, checks it, and stores
//! what it gives.
//!
//! **Areas.** A fill's area is a polygon (rings in map units, holes wound the other way, resolved
//! where the winding number is not zero), a lasso (one closed freehand path, its crossings resolved
//! the same way), or an object's area (a painted region, a realm, another fill, a river or a
//! route). A polygon or lasso is stored as the fill's own shape; an object's area is stored **as
//! the object's id** (a `doc::FillSource` with role `area`), with the shape the instances were
//! last derived on beside it, and is read again by every re-derivation.
//!
//! **Places and names** ([`stands`]). On a world map a new fill, unless told what to keep to or off, and a stroke of the editor keep
//! clear of every settlement, landmark and name (`places`, `doc::FillArea::off_places`), by all that is drawn of them.
//!
//! **Sources** (D110). What a fill keeps to (`bound`, and "kept on land", the land layer) and keeps
//! off (`avoid`: water, roads, other fills) is stored by reference: an object, a user layer or
//! group, a whole core layer. Sources are read from stored geometry at each derivation (land: land
//! regions less water, hidden or not). A fill adapts by default (`doc::FillArea::adapts`;
//! unlinked, a world fill keeps to land, off places and water): `scatter::adapt` (the engine's
//! dependents) derives it again as an edit to what it reads commits, in a window
//! (`scatter::local`) when it is settled (AD1c), else whole; a hand edit re-arranges at once
//! (D129); `scatter.rederive` is the manual form. See [`sources`].
//!
//! **Instances** are placed symbols (`doc::Payload::Instance`) in the fill's layer, each naming
//! the fill and its slot. `scatter.update` changes a fill's area, settings, sources or seed and
//! `scatter.rederive` derives it again on what its sources are now: both match the fresh fill to
//! the instances by slot (`scatter::rederive`), so every instance whose cells the change does not
//! reach stays as it is, a pin or a hand edit is kept, and a deleted instance's tombstone keeps
//! its slot empty (`object.delete` leaves a tombstone for an instance of a fill). What is kept
//! although its place is gone is said.
//!
//! **Spray.** `scatter.spray` takes the samples of one stroke, conditions them through the Hand
//! (`stroke`, with the device's defaults) into a spine, and places symbols in a band along it, as
//! hand-placed instances (`area` none, HP-05). A path without length (one sample or equal samples)
//! fills a disc of `half_width` radius; positive density falls back to its centre when no dart
//! survives, still respecting the full footprint's land and exclusion checks. The same samples give the same instances from the
//! editor and from an agent.
//!
//! **Stamps** (r5-plan §3.4). `scatter.preview` computes any of the four edits without changing
//! the map: what it would place, keep, update and remove, a digest of the instances that would
//! stand, and the stamp ([`crate::preview::Stamp`]). The edit sent with that stamp and the same
//! parameters commits exactly what was shown, or is refused with `base_changed` when anything it
//! read changed (the fill, its instances, its sources, the land and water it keeps to and off, the
//! packs, the map's settings), or when its target was deleted or locked since.
//! Stamps list the objects read by name and digest bulk reads (`preview::ManyRead`), and bind what
//! adapting fills read (`preview::Stamp::adapting`); a re-derivation's seed is resolved once (the
//! one given, else the stamp's) and alone decides the variants' seeds. Sprays are hand-placed.
//!
//! **Bounds** before any work: areas, sources, mixes, samples and settings by the parameter checks;
//! the instances placed, kept and re-derived by [`MAX_PLACED`] (what a fill would hold after an
//! edit, kept by hand included, too, so it can always be derived again); the areas read to keep to
//! and off, counted before any is built, by [`sources::MAX_SOURCE_AREAS`] and
//! [`sources::MAX_SOURCE_LINES`]; and the cells, mask vertices and spine by `scatter`'s budget. **Locks** (D54): a locked fill, layer, group, core layer or an
//! instance the edit would change refuses, naming it; `scatter.rederive` ("re-arrange now") holds a
//! locked instance as it is instead, as adapting does (D117 (2)), and lists it. Each edit is one transaction, one undo step.
//!
//! **Status** (moved from the card). R5 SC4: the five commands (the spray's samples through the
//! Hand) with stamps, over SC1's `scatter`; a preview gives counts, a digest, instances and a stamp,
//! no image; the editor's brushes, ghosts and lasso are V5's. Release timings: 1,400 instances
//! 20 ms, 5,500 0.24 s, 12,300 0.6 s (one `doc` insert each, linear in the map: a bulk insert is
//! #194). R5 AD1a: adaptive fills; `scatter.preview` (not the AD1a commands), `world.preview`,
//! `land.outline_preview` and `brush.preview` report what they re-arrange; the commit waits. R5
//! AD1c: windows on settled fills (chunk bounds; routes whole), hand edits as causes (D129), mutual
//! avoidance (#224).

pub mod adapt;
mod commands;
pub(crate) mod local;
mod open;
pub mod sources;
mod stands;

pub use commands::{AdaptScatter, AdaptingScatter, LinkRole, LinkScatter, MAX_ADAPT, ReleaseScatter};

use std::collections::BTreeMap;
use std::sync::Arc;

use fantasymapcraft_base::blake3::Hasher;
use fantasymapcraft_base::units::{Mu, QUANTA_PER_MU};
use fantasymapcraft_base::{Message, ObjectId, Sample, Seed, Tilt, Tool};
use fantasymapcraft_derive::CancelToken;
use fantasymapcraft_doc::object::{MAX_SPACING_MU, MAX_WEIGHT, ROTATION_STEPS, SCALE_ONE};
use fantasymapcraft_doc::{
    CoreKind, FillArea, FillSource, LayerId, Map, MixItem, NodeKind, ObjectContent, Payload, PayloadKind, PlacementOverrides, RoadRoom, SlotKey, SourceRef,
    SourceRole, StyleOverrides, SymbolChoice, Xform,
};
use fantasymapcraft_engine::tool::{Area, Effects, ModeSet, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use fantasymapcraft_engine::{Authority, Key, Keys, Loaded, ReadWriteSet, ToolError, Tx};
use fantasymapcraft_format::Patch;
use fantasymapcraft_geom::{BooleanBudget, GridPoint, GridRect, MultiPolygon};
use fantasymapcraft_pack::{Colour, Mode, Pack, Role, Symbol};
use fantasymapcraft_scatter::{Existing, Mask, Placed, RECIPE_VERSION, Rederived, Report, ScatterBudget, Spray};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::line::{Point, check_name, failed, lit};
use crate::object::{id, locate};
use crate::preview::{self, Basis, Stamp};
use crate::symbol::{
    Pick, TERRAIN, TREES, check_slot, core_kind, core_of_mix, default_core, find_item, instead_of, item_ref, mode_of, pack_ref, pick, refuse_kept, seed_for,
    slot_of, slot_ref,
};
use crate::transform::{check_degrees, check_factor, degrees_to_steps, factor_to_scale, within};

use sources::{Free, Ground, Meter, Rooms, area_of, check_given, land_core, metered_area, near_of, plan_ground, sparse, water_core};

/// The most instances one command places, or one fill holds when it is derived again.
pub const MAX_PLACED: usize = 1 << 14;
/// The most rings of a polygon area, and the most points in all of them.
pub const MAX_RINGS: usize = 64;
pub const MAX_POLYGON_POINTS: usize = 16_384;
/// The most points of a lasso.
pub const MAX_LASSO_POINTS: usize = 4096;
/// The most samples of one spray stroke (or river brush stroke), as the schema advertises them.
pub const MAX_SAMPLES: usize = 16_384;
/// The most points of a spray's path the scatter budget takes: one more than [`MAX_SAMPLES`], since
/// the Hand writes at most one knot per sample plus one at the flush, so every stroke the
/// parameters admit fits (#477). Within `scatter`'s own ceiling, checked when this builds.
pub const MAX_SPINE: usize = MAX_SAMPLES + 1;
const _: () = assert!(MAX_SPINE <= fantasymapcraft_scatter::MAX_SPINE);
/// The most sources (`avoid` and `bound` together) a call names, or a fill keeps after an update.
pub const MAX_SOURCES: usize = 63;

/// Polygons of 16,384 points, or strokes of 16,384 samples, written out.
const LIMITS: ParamLimits = ParamLimits { max_bytes: 4 << 20, max_depth: 8 };

/// The recipes stamps name: one per edit, at `scatter`'s placement recipe.
const FILL: &str = "scatter.fill";
const UPDATE: &str = "scatter.update";
const REDERIVE: &str = "scatter.rederive";
const SPRAY: &str = "scatter.spray";

pub const SPECS: &[ToolSpec] = &[
    ToolSpec {
        id: "scatter.adapt",
        title: "Adapt fills",
        summary: "Switches fills, or every fill in a layer or group, on or off. On, a fill re-arranges itself whenever the roads, rivers, water, land or other sources it keeps to or off change, and is derived again once now, keeping pins and deleted slots; off, it is frozen as it is.",
        beginner: "Let forests make room for roads and rivers, or freeze them.",
        area: Area::Scatter,
        modes: ModeSet::ALL,
        effects: Effects::EDITS,
        params: Params::of::<AdaptScatter>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: commands::adapt_deps,
        run: commands::adapt_run,
    },
    ToolSpec {
        id: "scatter.adapting",
        title: "Which fills adapt",
        summary: "Says whether the fills in a layer or group adapt: on, off, mixed, or none when it holds no fill, with the fills of each.",
        beginner: "See whether a layer's forests make room for roads and rivers.",
        area: Area::Scatter,
        modes: ModeSet::ALL,
        effects: Effects::READ_ONLY,
        params: Params::of::<AdaptingScatter>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: ReadWriteSet::reads_map,
        run: commands::adapting_run,
    },
    ToolSpec {
        id: "scatter.link",
        title: "Link a fill",
        summary: "Adds one source a fill keeps to (bound) or off (avoid): an object, a layer or group, or a core layer, with what is added to it later; not names, which `places` of scatter.fill and scatter.update keeps clear of. An adapting fill is derived again at once; a fill switched off only stores the link. A link that would close a circle of adapting fills is refused, naming them.",
        beginner: "Make a forest keep off a road layer.",
        area: Area::Scatter,
        modes: ModeSet::ALL,
        effects: Effects::EDITS,
        params: Params::of::<LinkScatter>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: commands::link_deps,
        run: commands::link_run,
    },
    ToolSpec {
        id: "scatter.release",
        title: "Let symbols adapt again",
        summary: "Clears what was changed by hand on a fill's symbols (moves, sizes, swaps, pins, deletions and, where its mix gives colours, colours), all of them or those named, and derives the fill again, so they take their places from the fill once more.",
        beginner: "Let trees you moved by hand follow the forest again.",
        area: Area::Scatter,
        modes: ModeSet::ALL,
        effects: Effects::EDITS,
        params: Params::of::<ReleaseScatter>(),
        limits: LIMITS,
        status: Status::Ready,
        deps: commands::release_deps,
        run: commands::release_run,
    },
    ToolSpec {
        id: "scatter.unlink",
        title: "Unlink a fill",
        summary: "Removes one source a fill keeps to (bound) or off (avoid). An adapting fill is derived again at once; a fill switched off only stores the change.",
        beginner: "Let a forest grow over a layer again.",
        area: Area::Scatter,
        modes: ModeSet::ALL,
        effects: Effects::EDITS,
        params: Params::of::<LinkScatter>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: commands::link_deps,
        run: commands::unlink_run,
    },
    ToolSpec {
        id: FILL,
        title: "Fill with symbols",
        summary: "Fills an area (a polygon, a lasso or an object's area) with symbols from a weighted mix, at least a spacing apart, optionally kept on land and off other shapes, which are stored by reference. With a stamp from scatter.preview, commits exactly that preview.",
        beginner: "Fill an area with mountains, hills or trees.",
        area: Area::Scatter,
        modes: ModeSet::ALL,
        effects: Effects::EDITS,
        params: Params::of::<FillScatter>(),
        limits: LIMITS,
        status: Status::Ready,
        deps: fill_deps,
        run: fill,
    },
    ToolSpec {
        id: "scatter.preview",
        title: "Preview symbols",
        summary: "Computes a scatter.fill, scatter.update, scatter.rederive or scatter.spray without changing the map: what it would place, keep, update and remove, a digest of the instances that would stand, and the stamp that keeps exactly this. The instances themselves with `instances`; a spray without length previews its half_width disc, as scatter.spray does. No rendered image yet.",
        beginner: "See where symbols would go before placing them.",
        area: Area::Scatter,
        modes: ModeSet::ALL,
        effects: Effects::READ_ONLY,
        params: Params::of::<PreviewScatter>(),
        limits: LIMITS,
        status: Status::Ready,
        deps: ReadWriteSet::reads_map,
        run: preview_run,
    },
    ToolSpec {
        id: UPDATE,
        title: "Change a fill",
        summary: "Changes a fill's visibility, area, symbols, settings, sources or seed. A visibility-only edit preserves every placement; other changes place its symbols again, keeping every instance the change does not reach, every pin and hand edit, and every deleted slot empty. With a stamp from scatter.preview, commits exactly that preview.",
        beginner: "Reshape a forest or change its trees without losing your edits.",
        area: Area::Scatter,
        modes: ModeSet::ALL,
        effects: Effects::EDITS,
        params: Params::of::<UpdateScatter>(),
        limits: LIMITS,
        status: Status::Ready,
        deps: update_deps,
        run: update,
    },
    ToolSpec {
        id: REDERIVE,
        title: "Derive a fill again",
        summary: "Places a fill's symbols again on what its area and sources are now (the object it was made from, the land and shapes it keeps to and off), keeping pins, hand edits and deleted slots. With a stamp from scatter.preview, commits exactly that preview.",
        beginner: "Make a fill follow the land and roads drawn since.",
        area: Area::Scatter,
        modes: ModeSet::ALL,
        effects: Effects::EDITS,
        params: Params::of::<RederiveScatter>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: rederive_deps,
        run: rederive,
    },
    ToolSpec {
        id: SPRAY,
        title: "Spray symbols",
        summary: "Places symbols from a weighted mix along one stroke: its timestamped samples are conditioned by the Hand into a path, and symbols stand in a band either side of it, at least a spacing apart. One sample or equal samples fill a disc of half_width radius, with a centre fallback at positive density when no candidate fits; optionally kept on land and off other shapes. With a stamp from scatter.preview, commits exactly that preview.",
        beginner: "Paint a line of mountains or a strip of trees.",
        area: Area::Scatter,
        modes: ModeSet::ALL,
        effects: Effects::EDITS,
        params: Params::of::<SprayScatter>(),
        limits: LIMITS,
        status: Status::Ready,
        deps: spray_deps,
        run: spray,
    },
];

// ---- parameters --------------------------------------------------------------------------------

/// One symbol of a mix.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MixParam {
    /// A slot (`terrain.mountain`): each instance shows one of its variants. Give this or `item`.
    #[serde(default)]
    pub slot: Option<String>,
    /// One symbol's id, pinned to the pack that has it. Give this or `slot`.
    #[serde(default)]
    pub item: Option<String>,
    /// The pack to take `item` from; when left out the first that has it, of the program's own and those the map has. With `slot`: that
    /// pack's drawings of this kind, whatever pack the map draws the kind from.
    #[serde(default)]
    pub pack: Option<String>,
    /// How often it is picked beside the others, 1 to 1,048,576; 1 when left out.
    #[serde(default)]
    pub weight: Option<u32>,
    /// Colours of its own, by colour role as `object.restyle` names them (`{"forest": "#8a3b2a"}`), each `#rrggbb` or
    /// `#rrggbbaa`; the look's when left out. Not for houses.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub colours: BTreeMap<String, String>,
    /// The colour of its main part (a tree's leaves, a mountain's rock), `#rrggbb`, its shaded side taking the shade that belongs
    /// to it, as `colour` of `symbol.place`; what `colours` names stays as given there. Not for houses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour: Option<String>,
}

/// A source a fill keeps to or off, by reference.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
#[schemars(transform = crate::describe_variant_fields)]
pub enum SourceParam {
    /// An object with an area: a painted region, a realm, a fill, a river or a route.
    Object(u64),
    /// A user layer or group, with everything in it now and later.
    Layer(u64),
    /// A whole core layer (`world.water`), with everything in it now and later.
    Core(String),
}

/// What draws a spray's samples; `synthetic` is an agent or a generated path (no filtering).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DeviceParam {
    Pen,
    Mouse,
    Touch,
    Synthetic,
}

/// One sample of a spray stroke, as `brush.stroke` takes it: map units with `y` down.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SampleParam {
    /// Milliseconds; never earlier than the sample before. A `synthetic` path may leave it out of every sample: it is
    /// then drawn at one pace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub t_ms: Option<f64>,
    /// Horizontal coordinate in map units, positive right.
    pub x: f64,
    /// Vertical coordinate in map units, positive down.
    pub y: f64,
    /// Map units per screen pixel at this sample; `default_scale` when left out, or 1.
    #[serde(default)]
    pub scale: Option<f64>,
    /// 0 to 1, where the device reports it.
    #[serde(default)]
    pub pressure: Option<f32>,
    /// Tilt from vertical in turns, -0.25 to 0.25 each.
    #[serde(default)]
    pub tilt: Option<[f32; 2]>,
    /// Rotation about the pen's axis in turns, 0 up to 1.
    #[serde(default)]
    pub twist: Option<f32>,
}

/// `scatter.fill`'s parameters.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FillScatter {
    /// The area as rings of `[x, y]` points in map units (holes wound the other way): 1 to 64
    /// rings, 16,384 points in all. Give this, `lasso` or `object`.
    #[serde(default)]
    pub polygon: Option<Vec<Vec<Point>>>,
    /// The area as one closed freehand path of 3 to 4,096 points `[x, y]` in map units.
    #[serde(default)]
    pub lasso: Option<Vec<Point>>,
    /// The area of this object (a painted region, a realm, a fill, a river or a route), stored by
    /// reference.
    #[serde(default)]
    pub object: Option<u64>,
    /// 1 to 64 symbols with their weights.
    pub mix: Vec<MixParam>,
    /// The least distance between two symbols at symbol size 1: it is multiplied by the map's
    /// symbol size (map scale x symbol scale x its layers' sizes: 28 on a new World map 2048 units
    /// across), so it keeps step with the symbols. When left out, the mix's symbols stand side by side, the widest footprint
    /// across apart, but for mountains, which overlap in rows as a range does, barrels, boulders, crates and sacks, which
    /// stand close and here and there touch, as in a full store, and trees, whose crowns overlap. New World woods use three quarters
    /// of the former spacing, by each kind's own footprint; slender conifers keep their already close spacing.
    #[serde(default)]
    pub spacing: Option<f64>,
    /// The share of places that hold a symbol, 0 to 1; 1 when left out. With no `spacing`, mountains of a lower density first
    /// stand wider apart, from a range of overlapping ones to side by side, and so do woods and the props of a full store.
    /// A new World wood at 0.5 targets half as many trees per area as at 1; boundaries and what it keeps off affect the count.
    #[serde(default)]
    pub density: Option<f64>,
    /// The sizes symbols take, `[least, most]`, each 1/64 to 64 times their own; `[1, 1]` when
    /// left out.
    #[serde(default)]
    pub size: Option<[f64; 2]>,
    /// The rotations symbols take, degrees clockwise from the first to the second (-360 to 360
    /// each; a whole turn when they are 360 apart); upright when left out.
    #[serde(default)]
    pub rotation: Option<[f64; 2]>,
    /// Whether symbols are mirrored at random; not when left out.
    #[serde(default)]
    pub flip: Option<bool>,
    /// How much symbols thin and shrink toward the edge, 0 to 1; 0 when left out.
    #[serde(default)]
    pub edge_falloff: Option<f64>,
    /// Keep every symbol's footprint on land and off water. On a world map given none of
    /// `keep_on_land`, `avoid` and `bound`, the fill keeps to land and off roads, rivers, lakes and
    /// the sea (`avoid` world.places and world.water) and `places`, and on a city map off its streets, walls, buildings and
    /// water, and on a battle map off its walls, the ways through them and what stands in its rooms (`avoid`
    /// battle.walls and battle.props); otherwise not when left out. On a battle map, which has no land, it keeps them on open ground: off
    /// laid floors and paving (flagstone, planks), walls and the ways through them, water, rock and pits, whatever lies uppermost counting,
    /// so that they stand on earth, grass, bog, bare stone and ground nobody painted; a fill in battle.trees or battle.terrain given none of the three does so,
    /// with `avoid` battle.props and battle.trees.
    #[serde(default)]
    pub keep_on_land: Option<bool>,
    /// What to keep off, by reference (see `keep_on_land` for what a map's fill gets when
    /// none is given; `[]` means none): the shapes in a layer, the other fills in it (each its whole area, not only
    /// its symbols), and the symbols in it that no fill placed.
    /// A fill in city.buildings that names that whole layer keeps off no other fill in it, nor does one in battle.props, battle.trees or
    /// battle.terrain that names any of these three.
    #[serde(default)]
    pub avoid: Option<Vec<SourceParam>>,
    /// Shapes to stay on, by reference (with land, when kept on land).
    #[serde(default)]
    pub bound: Option<Vec<SourceParam>>,
    /// How its symbols stand beside the roads it keeps off: `whole`, they stay clear of a road, no part of one reaching it, so trees and
    /// mountains below it stand well away; or `feet`, they may overlap it: trunks and the bases of mountains stay off the road, but a crown
    /// or a peak may reach across it.
    /// `whole` when left out.
    #[serde(default)]
    pub roads: Option<RoadRoom>,
    /// The same beside the rivers and lakes it keeps off: `whole`, no tree below a river reaches it, or `feet`. `whole` when left
    /// out. The line of a river's bank is kept clear of too, by the width the river itself gives it, or, where it
    /// leaves that to the look, as it is drawn now: what is placed stays there in any look.
    #[serde(default)]
    pub water: Option<RoadRoom>,
    /// Keep its symbols clear of every settlement, landmark and other single thing placed on a world map and of its names, in any layer:
    /// no part of a symbol reaches one, as with a road at `whole`. What stands there stays. On a world map given none of `keep_on_land`,
    /// `avoid` and `bound`, on when left out; otherwise off, which keeps off such things only in the layers of `avoid`, by their
    /// footprints, and off no name. On a city or battle map it does nothing to a fill.
    #[serde(default)]
    pub places: Option<bool>,
    /// Whether the fill re-arranges itself when what it keeps to or off changes (adaptive fills);
    /// on when left out.
    #[serde(default)]
    pub adapts: Option<bool>,
    /// The seed; the stamp's when a stamp is given, else derived from the transaction.
    #[serde(default)]
    pub seed: Option<u64>,
    /// The fill's name; "Fill" when left out.
    #[schemars(transform = fantasymapcraft_engine::tools::describe_name)]
    #[serde(default)]
    pub name: Option<String>,
    /// The core layer (`world.terrain`); the mode's symbol layer when left out, on a battle map battle.trees where a tree is in the mix and
    /// else battle.terrain where rocks or reeds of the ground are.
    #[serde(default)]
    pub core: Option<String>,
    /// The user layer of that core layer; its current one when left out.
    #[serde(default)]
    pub layer: Option<u64>,
    /// The stamp from scatter.preview with these parameters, unchanged: commit exactly that preview, or be
    /// refused with `base_changed` if what it read changed.
    #[serde(default)]
    pub stamp: Option<Stamp>,
}

/// `scatter.update`'s parameters: the fill, and what changes; what is left out stays.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateScatter {
    /// Show or hide this fill's symbols, retaining their ids and placements.
    #[serde(default)]
    pub visible: Option<bool>,
    /// The fill area to change.
    pub fill: u64,
    /// A new area: rings (as scatter.fill takes them), a lasso or an object's area.
    #[serde(default)]
    pub polygon: Option<Vec<Vec<Point>>>,
    /// Replace the area with one closed loop of 3 to 4096 points in map units; give only one of polygon, lasso or object. Omit all three to keep the area.
    #[serde(default)]
    pub lasso: Option<Vec<Point>>,
    /// Replace the area with this object's area; give only one of polygon, lasso or object. Omit all three to keep the area.
    #[serde(default)]
    pub object: Option<u64>,
    /// Replace the fill's mix with 1 to 64 symbols. Omit this field to keep its existing mix. Symbols coloured by hand keep their own colours. To change only the existing mix's weights or colours, use `weights` or `colours` instead.
    #[serde(default)]
    pub mix: Option<Vec<MixParam>>,
    /// How often each symbol of the fill's own mix is picked beside the others, in the mix's order (1 to 1048576 each):
    /// the symbols stay the very ones. Not with `mix`, which has weights of its own.
    #[serde(default)]
    pub weights: Option<Vec<u32>>,
    /// The colours of each symbol of the fill's own mix, in the mix's order, as `colours` of a mix's symbol; `{}` gives it the
    /// look's. Symbols coloured by hand keep theirs. Not with `mix`.
    #[serde(default)]
    pub colours: Option<Vec<BTreeMap<String, String>>>,
    /// The fill's own symbols its mix is made of from now on, each by its place in the mix as it is, from 0: one named twice
    /// stands in it twice, in two colours say, and one left out goes. `weights` and `colours` are then this list's. Not with
    /// `mix`.
    #[serde(default)]
    pub symbols: Option<Vec<u32>>,
    /// New least distance at symbol size 1, multiplied by the map and layer symbol sizes, as scatter-fill; omit to keep it.
    #[serde(default)]
    pub spacing: Option<f64>,
    /// New share of places holding a symbol, 0 to 1; omit to keep it.
    #[serde(default)]
    pub density: Option<f64>,
    /// New size range [least, most], each 1/64 to 64 times the symbol's own size; omit to keep it.
    #[serde(default)]
    pub size: Option<[f64; 2]>,
    /// New clockwise rotation range [least, most] in degrees, each -360 to 360; omit to keep it.
    #[serde(default)]
    pub rotation: Option<[f64; 2]>,
    /// Whether symbols are mirrored at random; omit to keep it.
    #[serde(default)]
    pub flip: Option<bool>,
    /// New edge thinning and shrinking, 0 to 1; omit to keep it.
    #[serde(default)]
    pub edge_falloff: Option<f64>,
    /// Keep footprints on land and off water, or on open ground in Battle, as scatter-fill; omit to keep it.
    #[serde(default)]
    pub keep_on_land: Option<bool>,
    /// New shapes to keep off, in place of the fill's.
    #[serde(default)]
    pub avoid: Option<Vec<SourceParam>>,
    /// New shapes to stay on, in place of the fill's.
    #[serde(default)]
    pub bound: Option<Vec<SourceParam>>,
    /// How much room it leaves the roads it keeps off, as scatter.fill takes it.
    #[serde(default)]
    pub roads: Option<RoadRoom>,
    /// How much room it leaves the rivers and lakes it keeps off, as scatter.fill takes it.
    #[serde(default)]
    pub water: Option<RoadRoom>,
    /// Whether it keeps clear of settlements, landmarks and names, as scatter.fill takes it.
    #[serde(default)]
    pub places: Option<bool>,
    /// A new seed ("try another"); the stamp's when a stamp is given, else the fill's.
    #[serde(default)]
    pub seed: Option<u64>,
    /// The stamp from scatter.preview with these parameters, unchanged.
    #[serde(default)]
    pub stamp: Option<Stamp>,
}

/// `scatter.rederive`'s parameters.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RederiveScatter {
    /// The fill area to derive again.
    pub fill: u64,
    /// The stamp from scatter.preview with these parameters, unchanged.
    #[serde(default)]
    pub stamp: Option<Stamp>,
}

/// `scatter.spray`'s parameters.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SprayScatter {
    /// Input device; use synthetic for an agent-generated path.
    pub device: DeviceParam,
    /// 1 to 16,384 samples of the stroke, in time order.
    #[schemars(length(min = 1, max = MAX_SAMPLES))]
    pub samples: Vec<SampleParam>,
    /// The scale of samples that give none, in map units per screen pixel; 1 when left out.
    #[serde(default)]
    pub default_scale: Option<f64>,
    /// 1 to 64 symbols with their weights.
    pub mix: Vec<MixParam>,
    /// The least distance between two symbols and the step along the stroke, at symbol size 1: it
    /// is multiplied by the map's symbol size (map scale x symbol scale x its layers' sizes: 28 on
    /// a new World map 2048 units across). When left out, side by side, but mountains, stored props and trees closer, as scatter.fill has them.
    #[serde(default)]
    pub spacing: Option<f64>,
    /// How far either side of the stroke symbols stand, in map units; the spacing when left out.
    #[serde(default)]
    pub half_width: Option<f64>,
    /// The share of places that hold a symbol, 0 to 1; 1 when left out. With no `spacing`, trees on a battle map close their crowns in one
    /// stroke at 1, and stand clear of one another at 0.4 and below. A new World wood at 0.5 targets half as many trees per area as at 1.
    #[serde(default)]
    pub density: Option<f64>,
    /// The sizes symbols take, `[least, most]`, each 1/64 to 64 times their own; `[1, 1]` when
    /// left out.
    #[serde(default)]
    pub size: Option<[f64; 2]>,
    /// The rotations symbols take, degrees clockwise from the first to the second (-360 to 360
    /// each; a whole turn when they are 360 apart); upright when left out.
    #[serde(default)]
    pub rotation: Option<[f64; 2]>,
    /// Whether symbols are mirrored at random; not when left out.
    #[serde(default)]
    pub flip: Option<bool>,
    /// How much symbols thin and shrink toward the band's sides, 0 to 1; 0 when left out.
    #[serde(default)]
    pub edge_falloff: Option<f64>,
    /// Keep every symbol on land and off water. One that would stand on water, or on anything else it keeps off, stands beside it
    /// instead, on the stroke's side and no farther off than it is large, and is left out where there is no room for it. On a battle map, on
    /// open ground, as scatter.fill has it. Off when left out, but for what goes into battle.trees or battle.terrain.
    #[serde(default)]
    pub keep_on_land: Option<bool>,
    /// What to keep off, by reference, as scatter.fill takes it, and of a town wall in a layer named its masonry too; nothing when left out.
    #[serde(default)]
    pub avoid: Vec<SourceParam>,
    /// Shapes to stay on, by reference (with land, when kept on land).
    #[serde(default)]
    pub bound: Vec<SourceParam>,
    /// How much room the roads it keeps off are left, as scatter.fill takes it.
    #[serde(default)]
    pub roads: Option<RoadRoom>,
    /// And the rivers and lakes.
    #[serde(default)]
    pub water: Option<RoadRoom>,
    /// Keep its symbols clear of settlements, landmarks and names, as scatter.fill has it, and on a city map, as no fill does, of the
    /// buildings set by hand in city.ground, by their footprints; off when left out.
    #[serde(default)]
    pub places: Option<bool>,
    /// The seed; the stamp's when a stamp is given, else derived from the transaction.
    #[serde(default)]
    pub seed: Option<u64>,
    /// The core layer (`world.terrain`); the mode's symbol layer when left out, on a battle map battle.trees where a tree is in the mix and
    /// else battle.terrain where rocks or reeds of the ground are.
    #[serde(default)]
    pub core: Option<String>,
    /// The user layer of that core layer; its current one when left out.
    #[serde(default)]
    pub layer: Option<u64>,
    /// The stamp from scatter.preview with these parameters, unchanged.
    #[serde(default)]
    pub stamp: Option<Stamp>,
    /// The main colour of every symbol sprayed, `#rrggbb`: its foliage, roofs or body, as its own
    /// (#787); the look's when left out.
    #[serde(default)]
    pub colour: Option<String>,
}

/// `scatter.preview`'s parameters: exactly one edit, given as that command takes it, without a
/// stamp.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PreviewScatter {
    /// Preview a new fill with scatter-fill parameters, without a stamp; give exactly one of fill, update, rederive or spray.
    #[serde(default)]
    pub fill: Option<FillScatter>,
    /// Preview a fill update with scatter-update parameters, without a stamp; give exactly one edit.
    #[serde(default)]
    pub update: Option<UpdateScatter>,
    /// Preview derivation with scatter-rederive parameters, without a stamp; give exactly one edit.
    #[serde(default)]
    pub rederive: Option<RederiveScatter>,
    /// Preview a spray with scatter-spray parameters, without a stamp; give exactly one edit.
    #[serde(default)]
    pub spray: Option<SprayScatter>,
    /// Also list the instances that would stand (for an update, those kept and created: at most
    /// 32,768).
    #[serde(default)]
    pub instances: bool,
}

// ---- the checks before any work ----------------------------------------------------------------

fn check_point(field: &'static str, p: &Point) -> Result<(), ToolError> {
    if p.iter().all(|&v| within(v)) { Ok(()) } else { Err(fantasymapcraft_engine::invalid!(field, "must have finite coordinates within the widest map")) }
}

pub(crate) fn check_area(polygon: Option<&Vec<Vec<Point>>>, lasso: Option<&Vec<Point>>, object: Option<u64>, required: bool) -> Result<(), ToolError> {
    let given = usize::from(polygon.is_some()) + usize::from(lasso.is_some()) + usize::from(object.is_some());
    if given > 1 || (required && given == 0) {
        return Err(if required {
            fantasymapcraft_engine::invalid!("polygon", "`lasso` or `object` must be given, one of them")
        } else {
            fantasymapcraft_engine::invalid!("polygon", "`lasso` and `object` cannot be given together")
        });
    }
    if let Some(rings) = polygon {
        if !(1..=MAX_RINGS).contains(&rings.len()) {
            return Err(fantasymapcraft_engine::invalid!("polygon", "must hold 1 to 64 rings"));
        }
        if rings.iter().any(|r| r.len() < 3) {
            return Err(fantasymapcraft_engine::invalid!("polygon", "must have at least 3 points in each ring"));
        }
        if rings.iter().map(Vec::len).sum::<usize>() > MAX_POLYGON_POINTS {
            return Err(fantasymapcraft_engine::invalid!("polygon", "must have at most 16384 points in all"));
        }
        rings.iter().flatten().try_for_each(|p| check_point("polygon", p))?;
    }
    if let Some(path) = lasso {
        if !(3..=MAX_LASSO_POINTS).contains(&path.len()) {
            return Err(fantasymapcraft_engine::invalid!("lasso", "must have 3 to 4096 points"));
        }
        path.iter().try_for_each(|p| check_point("lasso", p))?;
    }
    if let Some(raw) = object {
        id(raw)?;
    }
    Ok(())
}

fn check_mix(mix: &[MixParam]) -> Result<(), ToolError> {
    if !(1..=64).contains(&mix.len()) {
        return Err(fantasymapcraft_engine::invalid!("mix", "must hold 1 to 64 symbols"));
    }
    for m in mix {
        if pick(m.slot.as_deref(), m.item.as_deref(), m.pack.as_deref())?.is_none() {
            return Err(fantasymapcraft_engine::invalid!("mix", "needs a `slot` or an `item` in each symbol"));
        }
        if m.weight.is_some_and(|w| !(1..=MAX_WEIGHT).contains(&w)) {
            return Err(fantasymapcraft_engine::invalid!("mix", "weights must be 1 to 1048576"));
        }
        for (role, colour) in &m.colours {
            crate::symbol::role_colour(role, colour)?;
        }
        crate::symbol::main_colour_param(m.colour.as_deref())?;
    }
    Ok(())
}

fn check_sources(avoid: &[SourceParam], bound: &[SourceParam]) -> Result<(), ToolError> {
    if avoid.len() + bound.len() > MAX_SOURCES {
        return Err(fantasymapcraft_engine::invalid!("avoid", "and `bound` must name at most 63 sources together"));
    }
    for s in avoid.iter().chain(bound) {
        match s {
            SourceParam::Object(raw) | SourceParam::Layer(raw) => drop(id(*raw)?),
            SourceParam::Core(c) => drop(core_kind(c)?),
        }
    }
    Ok(())
}

/// The settings a fill or a spray may set, each checked by name.
#[derive(Clone, Copy, Debug, Default)]
struct Knobs {
    spacing: Option<f64>,
    density: Option<f64>,
    size: Option<[f64; 2]>,
    rotation: Option<[f64; 2]>,
    edge_falloff: Option<f64>,
}

impl Knobs {
    fn check(&self) -> Result<(), ToolError> {
        let least = 1.0 / QUANTA_PER_MU as f64;
        if self.spacing.is_some_and(|s| !(s.is_finite() && (least..=MAX_SPACING_MU).contains(&s))) {
            return Err(fantasymapcraft_engine::invalid!("spacing", "must be a number of map units from 1/1024 to 1048576"));
        }
        for (field, v) in [("density", self.density), ("edge_falloff", self.edge_falloff)] {
            if v.is_some_and(|v| !(v.is_finite() && (0.0..=1.0).contains(&v))) {
                return Err(fantasymapcraft_engine::invalid!(field, "must be a number from 0 to 1"));
            }
        }
        if let Some([a, b]) = self.size {
            check_factor("size", a, false)?;
            check_factor("size", b, false)?;
            if a > b {
                return Err(fantasymapcraft_engine::invalid!("size", "must give the least size first"));
            }
        }
        if let Some([a, b]) = self.rotation {
            check_degrees("rotation", a)?;
            check_degrees("rotation", b)?;
        }
        Ok(())
    }

    /// Lays the settings given over `area`'s.
    fn apply(&self, area: &mut FillArea) -> Result<(), ToolError> {
        if let Some(s) = self.spacing {
            area.spacing_mu = s;
        }
        if let Some(d) = self.density {
            area.density = d;
        }
        if let Some(f) = self.edge_falloff {
            area.edge_falloff = f;
        }
        if let Some(s) = self.size {
            area.size = sizes(s)?;
        }
        if let Some(r) = self.rotation {
            area.rotation = rotations(r)?;
        }
        Ok(())
    }
}

fn sizes([a, b]: [f64; 2]) -> Result<[u32; 2], ToolError> {
    Ok([factor_to_scale(a)?, factor_to_scale(b)?])
}

/// Degrees clockwise from `a` to `b` as rotation steps; a whole turn when they are 360 apart.
fn rotations([a, b]: [f64; 2]) -> Result<[u16; 2], ToolError> {
    let from = degrees_to_steps(a, 0)?;
    if b - a >= 360.0 {
        return Ok([from, from.wrapping_sub(1)]);
    }
    Ok([from, degrees_to_steps(b, 0)?])
}

/// A stroke's samples: 1 to [`MAX_SAMPLES`] (named when refused), each in range and in time order.
pub(crate) fn check_samples(device: DeviceParam, samples: &[SampleParam], default_scale: Option<f64>) -> Result<(), ToolError> {
    if !(1..=MAX_SAMPLES).contains(&samples.len()) {
        return Err(ToolError::BadParams {
            detail: Message::new("The parameters do not fit this command: `{field}` must hold 1 to {max} samples, not {got}")
                .with("field", fantasymapcraft_base::Arg::Literal("samples".to_owned()))
                .with("max", fantasymapcraft_base::Arg::Int(i64::try_from(MAX_SAMPLES).unwrap_or(i64::MAX)))
                .with("got", fantasymapcraft_base::Arg::Int(i64::try_from(samples.len()).unwrap_or(i64::MAX))),
        });
    }
    let scale = |s: f64| s.is_finite() && (fantasymapcraft_stroke::MIN_SCALE..=fantasymapcraft_stroke::MAX_SCALE).contains(&s);
    if default_scale.is_some_and(|s| !scale(s)) {
        return Err(fantasymapcraft_engine::invalid!("default_scale", "must be a finite scale from 1e-6 to 1e6 map units per pixel"));
    }
    let paced = fantasymapcraft_engine::tools::brush::paced(samples.iter().map(|s| s.t_ms), matches!(device, DeviceParam::Synthetic), "samples")?;
    let mut last = f64::NEG_INFINITY;
    for s in samples {
        let resolved = s.scale.or(default_scale).unwrap_or(1.0);
        if !scale(resolved) {
            return Err(fantasymapcraft_engine::invalid!("samples", "must have scales from 1e-6 to 1e6 map units per pixel"));
        }
        if !within(s.x) || !within(s.y) {
            return Err(fantasymapcraft_engine::invalid!("samples", "must lie within the widest map"));
        }
        let t_ms = s.t_ms.filter(|_| !paced).unwrap_or(0.0);
        sample(s, t_ms, resolved, DeviceParam::Pen).check().map_err(|e| ToolError::from_explain(&e))?;
        if t_ms < last {
            return Err(fantasymapcraft_engine::invalid!("samples", "must never go back in time"));
        }
        last = t_ms;
    }
    Ok(())
}

impl ParamType for FillScatter {
    fn check(&self) -> Result<(), ToolError> {
        check_area(self.polygon.as_ref(), self.lasso.as_ref(), self.object, true)?;
        check_mix(&self.mix)?;
        self.knobs().check()?;
        check_sources(self.avoid.as_deref().unwrap_or_default(), self.bound.as_deref().unwrap_or_default())?;
        check_name(self.name.as_deref(), false)?;
        if let Some(c) = &self.core {
            core_kind(c)?;
        }
        if let Some(raw) = self.layer {
            id(raw)?;
        }
        self.stamp.as_ref().map_or(Ok(()), Stamp::check)
    }
}

impl ParamType for UpdateScatter {
    fn check(&self) -> Result<(), ToolError> {
        id(self.fill)?;
        check_area(self.polygon.as_ref(), self.lasso.as_ref(), self.object, false)?;
        if let Some(mix) = &self.mix {
            check_mix(mix)?;
        }
        if self.mix.is_some() && (self.colours.is_some() || self.symbols.is_some()) {
            return Err(fantasymapcraft_engine::invalid!("mix", "cannot be given with `symbols` or `colours`, which are about the mix the fill has"));
        }
        if self.symbols.as_ref().is_some_and(|s| !(1..=64).contains(&s.len())) {
            return Err(fantasymapcraft_engine::invalid!("symbols", "must name 1 to 64 symbols"));
        }
        for (role, colour) in self.colours.iter().flatten().flatten() {
            crate::symbol::role_colour(role, colour)?;
        }
        if let Some(weights) = &self.weights {
            if self.mix.is_some() {
                return Err(fantasymapcraft_engine::invalid!("weights", "cannot be given with `mix`, whose symbols have weights of their own"));
            }
            if weights.iter().any(|w| !(1..=MAX_WEIGHT).contains(w)) {
                return Err(fantasymapcraft_engine::invalid!("weights", "must each be from 1 to 1048576"));
            }
        }
        self.knobs().check()?;
        check_sources(self.avoid.as_deref().unwrap_or_default(), self.bound.as_deref().unwrap_or_default())?;
        self.stamp.as_ref().map_or(Ok(()), Stamp::check)
    }
}

impl ParamType for RederiveScatter {
    fn check(&self) -> Result<(), ToolError> {
        id(self.fill)?;
        self.stamp.as_ref().map_or(Ok(()), Stamp::check)
    }
}

impl ParamType for SprayScatter {
    fn check(&self) -> Result<(), ToolError> {
        check_samples(self.device, &self.samples, self.default_scale)?;
        check_mix(&self.mix)?;
        self.knobs().check()?;
        if self.half_width.is_some_and(|h| !(h.is_finite() && (0.0..=MAX_SPACING_MU).contains(&h))) {
            return Err(fantasymapcraft_engine::invalid!("half_width", "must be a number of map units from 0 to 1048576"));
        }
        check_sources(&self.avoid, &self.bound)?;
        if let Some(c) = &self.core {
            core_kind(c)?;
        }
        if let Some(raw) = self.layer {
            id(raw)?;
        }
        crate::symbol::main_colour_param(self.colour.as_deref())?;
        self.stamp.as_ref().map_or(Ok(()), Stamp::check)
    }
}

impl ParamType for PreviewScatter {
    fn check(&self) -> Result<(), ToolError> {
        let given = [self.fill.is_some(), self.update.is_some(), self.rederive.is_some(), self.spray.is_some()].into_iter().filter(|&g| g).count();
        if given != 1 {
            return Err(fantasymapcraft_engine::invalid!("fill", "`update`, `rederive` or `spray` must be given, exactly one"));
        }
        let stamped = self.fill.as_ref().is_some_and(|p| p.stamp.is_some())
            || self.update.as_ref().is_some_and(|p| p.stamp.is_some())
            || self.rederive.as_ref().is_some_and(|p| p.stamp.is_some())
            || self.spray.as_ref().is_some_and(|p| p.stamp.is_some());
        if stamped {
            return Err(fantasymapcraft_engine::invalid!("stamp", "is what a preview gives, not what it takes"));
        }
        if let Some(p) = &self.fill {
            p.check()?;
        }
        if let Some(p) = &self.update {
            p.check()?;
        }
        if let Some(p) = &self.rederive {
            p.check()?;
        }
        if let Some(p) = &self.spray {
            p.check()?;
        }
        Ok(())
    }
}

macro_rules! knobs_of {
    ($t:ty) => {
        impl $t {
            fn knobs(&self) -> Knobs {
                Knobs { spacing: self.spacing, density: self.density, size: self.size, rotation: self.rotation, edge_falloff: self.edge_falloff }
            }
        }
    };
}
knobs_of!(FillScatter);
knobs_of!(UpdateScatter);
knobs_of!(SprayScatter);

// ---- reading what a command needs -------------------------------------------------------------

/// The sources a caller names, as the document stores them: sorted, unique.
fn given_sources(avoid: &[SourceParam], bound: &[SourceParam]) -> Result<Vec<FillSource>, ToolError> {
    let of = |s: &SourceParam| -> Result<SourceRef, ToolError> {
        Ok(match s {
            SourceParam::Object(raw) => SourceRef::Object(id(*raw)?),
            SourceParam::Layer(raw) => SourceRef::Layer(LayerId(id(*raw)?)),
            SourceParam::Core(c) => SourceRef::Core(core_kind(c)?),
        })
    };
    let mut out = Vec::with_capacity(avoid.len() + bound.len());
    for s in avoid {
        out.push(FillSource { role: SourceRole::Avoid, of: of(s)? });
    }
    for s in bound {
        out.push(FillSource { role: SourceRole::Bound, of: of(s)? });
    }
    out.sort_unstable();
    out.dedup();
    Ok(out)
}

/// The area a caller gives, and the object it is the area of (if it is one). `own` is the fill
/// it is for, which cannot be its own area.
pub(crate) fn given_area(
    map: &Map,
    polygon: Option<&Vec<Vec<Point>>>,
    lasso: Option<&Vec<Point>>,
    object: Option<u64>,
    own: Option<ObjectId>,
) -> Result<Option<(MultiPolygon, Option<ObjectId>)>, ToolError> {
    let limits = map.meta().limits;
    let loops = |rings: &[&Vec<Point>]| -> Result<MultiPolygon, ToolError> {
        let loops = rings.iter().map(|r| r.iter().map(|&p| crate::line::grid(map, p)).collect::<Result<Vec<_>, _>>()).collect::<Result<Vec<_>, _>>()?;
        MultiPolygon::from_loops(&loops, &limits, &BooleanBudget::default()).map_err(|e| failed(&e))
    };
    let (shape, of) = match (polygon, lasso, object) {
        (Some(rings), _, _) => (loops(&rings.iter().collect::<Vec<_>>())?, None),
        (None, Some(path), _) => (loops(&[path])?, None),
        (None, None, Some(raw)) => {
            let object = id(raw)?;
            if Some(object) == own {
                return Err(ToolError::Failed(Message::new("A fill cannot take its own area as its area.")));
            }
            (area_of(map, object)?, Some(object))
        }
        (None, None, None) => return Ok(None),
    };
    checked_shape(&shape)?;
    Ok(Some((shape, of)))
}

/// Refuses an area that encloses nothing or has more vertices than a fill area keeps.
fn checked_shape(shape: &MultiPolygon) -> Result<(), ToolError> {
    if shape.is_empty() {
        return Err(ToolError::Failed(Message::new("The area encloses no ground.")));
    }
    let vertices: usize = shape.rings().map(|r| r.points().len()).sum();
    let max = fantasymapcraft_doc::object::MAX_AREA_VERTICES;
    if vertices as u64 > max {
        return Err(ToolError::Failed(
            Message::new("The area has {vertices} points, more than an area may have ({max}).")
                .with("vertices", lit(vertices.to_string()))
                .with("max", lit(max.to_string())),
        ));
    }
    Ok(())
}

/// The footprint radius of `symbol` at scale one, in map quanta: the farthest point of its
/// footprint from its anchor, at its placed size.
fn radius(symbol: &Symbol) -> f64 {
    let (a, size) = (symbol.anchor(), symbol.size());
    let factor = symbol.info().default_size as f64 / size.x.max(1) as f64;
    let far = symbol
        .footprint()
        .rings()
        .flat_map(|r| r.points())
        .map(|p| {
            let (dx, dy) = ((p.x - a.x) as f64, (p.y - a.y) as f64);
            (dx * dx + dy * dy).sqrt()
        })
        .fold(0.0, f64::max);
    far * factor
}

/// How far a symbol's drawing reaches from its anchor, in quanta of its box times its placed size
/// (`default_size` over the box's width): to either side (it may be mirrored), up and down.
fn drawn(symbol: &Symbol) -> Clearance {
    let (a, size) = (symbol.anchor(), symbol.size());
    let factor = symbol.info().default_size as f64 / size.x.max(1) as f64;
    let mut c = Clearance::default();
    for part in symbol.parts() {
        for p in part_points(&part.geometry) {
            c.side = c.side.max(((p.x - a.x) as f64).abs() * factor);
            c.up = c.up.max((a.y - p.y) as f64 * factor);
            c.down = c.down.max((p.y - a.y) as f64 * factor);
        }
    }
    c
}

/// Whether the symbols of `area` keep off by their outlines ([`sources::Outlined`]).
fn by_outline(area: &FillArea) -> bool {
    area.recipe_version >= fantasymapcraft_doc::object::FILL_BY_OUTLINE
}

/// The points of `outline` of `symbol` (its drawing's, its footprint's) from its anchor, in quanta of its placed size.
fn placed_points(symbol: &Symbol, outline: impl Iterator<Item = GridPoint>) -> Vec<GridPoint> {
    let (a, size) = (symbol.anchor(), symbol.size());
    let factor = symbol.info().default_size as f64 / size.x.max(1) as f64;
    let to = |v: i64| (v as f64 * factor).round_ties_even() as i64;
    sources::hull(outline.map(|p| GridPoint::new(to(p.x - a.x), to(p.y - a.y))).collect())
}

/// The convex outlines of `symbol` from its anchor, in quanta of its placed size: its drawing's with its footprint, and its footprint's.
fn outlines(symbol: &Symbol) -> [Vec<GridPoint>; 2] {
    let drawn = symbol.parts().iter().flat_map(|p| part_points(&p.geometry));
    let feet = || symbol.footprint().rings().flat_map(|r| r.points().iter().copied());
    [placed_points(symbol, drawn.chain(feet())), placed_points(symbol, feet())]
}

/// Whether a symbol of `slot` is drawn from above and lies or stands on open ground: a Battle map's trees and bushes, rocks and reeds.
fn lies_flat(mode: Mode, slot: &str) -> bool {
    mode == Mode::Battle && (slot.starts_with(TREES) || slot.starts_with(TERRAIN))
}

/// The footprint radius of `symbol`, one that [`lies_flat`], how far it is drawn, and its outlines, all of what stands of it: every part
/// but what lies over its surroundings ([`Mode::laid_over`]), its shadow, which takes no ground.
fn ground_shapes(symbol: &Symbol) -> (f64, Clearance, [Vec<GridPoint>; 2]) {
    let over = symbol.mode().laid_over();
    let points = symbol.parts().iter().filter(|p| !over.contains(&p.role)).flat_map(|p| part_points(&p.geometry));
    let outline = placed_points(symbol, points);
    if outline.len() < 3 {
        return (radius(symbol), drawn(symbol), outlines(symbol));
    }
    let far = outline.iter().map(|p| (p.x as f64, p.y as f64)).map(|(x, y)| (x * x + y * y).sqrt()).fold(0.0, f64::max);
    let most = |of: fn(&GridPoint) -> i64| outline.iter().map(of).max().unwrap_or(0).max(0) as f64;
    let reach = Clearance { side: most(|p| p.x.abs()), up: most(|p| -p.y), down: most(|p| p.y) };
    (far, reach, [outline.clone(), outline])
}

/// The points of a part of a symbol, in its box.
fn part_points(part: &fantasymapcraft_pack::Geometry) -> Vec<GridPoint> {
    match part {
        fantasymapcraft_pack::Geometry::Fill(region) => region.rings().flat_map(|r| r.points().iter().copied()).collect(),
        fantasymapcraft_pack::Geometry::Line(line) => line.points().to_vec(),
    }
}

/// How far apart the brush sprays trees at its full density, as [`CROWNS`]: no ground is seen between them.
const CLOSED: f64 = 0.4;

/// What a mix's symbols need from the packs: each item's footprint, its instances' name, the
/// packs read, and how far the widest of them is drawn from its anchor at scale one.
#[derive(Default)]
struct Footprints {
    radii: Vec<Mu>,
    /// Whether they are all trees seen from above, a Battle map's.
    wood: bool,
    /// How far apart a new fill's or spray's stand from one another, each at scale one ([`own_spacing`]).
    apart: Vec<f64>,
    names: Vec<String>,
    packs: Vec<[u8; 32]>,
    drawn: Clearance,
    /// The convex outlines of all of them, from their anchors: their drawings' and their footprints', in quanta at scale one.
    outlines: [Vec<GridPoint>; 2],
}

impl Footprints {
    /// How far apart a new fill's or spray's symbols stand, in map units, and the share of places taken, for the density `share`
    /// and no spacing given, `most` being the largest size. Side by side a lower density leaves places empty; what stands closer
    /// than that ([`own_spacing`]) first stands wider apart, evenly, until it is side by side too.
    fn spread(&self, most: u32, share: f64) -> (f64, f64) {
        let own = default_spacing(&self.apart, most);
        let across: Vec<f64> = self.radii.iter().map(|r| 2.0 * r.0).collect();
        let beside = default_spacing(&across, most);
        if own >= beside || share <= 0.0 {
            return (own, share);
        }
        let wider = own / share.sqrt();
        if wider <= beside { (wider, 1.0) } else { (beside, share * (beside / own) * (beside / own)) }
    }

    /// [`Footprints::spread`] of a stroke of the brush: a Battle map's trees sprayed at the full share close their crowns in one pass
    /// ([`CLOSED`]), and at half of it they stand a little closer than those of a fill at half.
    fn spread_along(&self, most: u32, share: f64) -> (f64, f64) {
        if !self.wood {
            return self.spread(most, share);
        }
        let closer = Footprints { apart: self.apart.iter().map(|a| a * CLOSED / CROWNS).collect(), ..Footprints::default() };
        let closer = Footprints { radii: self.radii.clone(), ..closer };
        closer.spread(most, share * share)
    }

    /// The symbols others placed that the fill `area` of these symbols keeps off near `near`, as [`stands`] is asked for them.
    fn asks<'a>(&'a self, area: &'a FillArea, layer_scale: f64, near: Option<GridRect>) -> stands::Asks<'a> {
        let asks = self.asks_of(stands::Off::of(area), area.size, area.rotation, area.spacing_mu * layer_scale, near);
        if by_outline(area) { stands::Asks { beyond: Clearance::of(self.drawn, area.size, area.rotation), ..asks } } else { asks }
    }

    /// How the symbols of the fill `area` keep off, by its recipe, where that is by their outlines.
    fn outlined(&self, area: &FillArea) -> Option<sources::Outlined> {
        let at = area.shape.bounds().filter(|_| by_outline(area))?;
        Some(sources::Outlined { at, by: [0, 1].map(|i| sources::sweep_by(&self.outlines[i], area.size[1], area.rotation != [0, 0])) })
    }

    /// How far a symbol of the fill `area` reaches from its anchor at most, in quanta, footprint and all: `[left, up, right, down]` from what is
    /// kept off to where an anchor is.
    fn reach(&self, area: &FillArea) -> [i64; 4] {
        let rooms = Rooms::of(area);
        if let Some(way) = self.outlined(area) {
            return way.reach(rooms);
        }
        // Swept by the box about its drawing with a bank, followed that much farther (`sources::avoided_area`), and then its circle.
        let clear = Clearance::of(self.drawn, area.size, area.rotation);
        let bank = area.bank_mu.unwrap_or(fantasymapcraft_doc::object::USUAL_BANK_MU);
        let step = sources::followed(Clearance { side: clear.side + bank, up: clear.up + bank, down: clear.down + bank }) + bank;
        let [circle, ..] = self.beside(area);
        let to = |v: f64| ((v + step) * QUANTA_PER_MU as f64).ceil().clamp(0.0, 1e15) as i64 + circle;
        [to(clear.side), to(clear.down), to(clear.side), to(clear.up)]
    }

    /// [`Footprints::reach`] from what is swept already, a symbol another placed: by its circle alone.
    fn beside(&self, area: &FillArea) -> [i64; 4] {
        let circle = self.circles(area).iter().map(|r| r.0).fold(0.0, f64::max) * f64::from(area.size[1]) / f64::from(SCALE_ONE);
        [(circle * QUANTA_PER_MU as f64).ceil().clamp(0.0, 1e15) as i64 + 2; 4]
    }

    /// The circles about their anchors that `scatter` keeps off for the fill `area`: none where they keep off by their outlines.
    fn circles(&self, area: &FillArea) -> Vec<Mu> {
        if by_outline(area) { vec![Mu(0.0); self.radii.len()] } else { self.radii.clone() }
    }

    /// [`Footprints::asks`] of symbols placed at the scales `size` and rotations `rotation`, `spacing` map units apart.
    fn asks_of<'a>(&'a self, off: stands::Off<'a>, size: [u32; 2], rotation: [u16; 2], spacing: f64, near: Option<GridRect>) -> stands::Asks<'a> {
        let clear = Clearance::of(self.drawn, size, rotation);
        let widest = self.radii.iter().map(|r| r.0).fold(0.0, f64::max) * f64::from(size[1]) / f64::from(SCALE_ONE);
        stands::Asks { off, near, beyond: stands::beyond(clear, &self.radii, size[0]), kinds: &self.names, widest, spacing }
    }
}

/// How far from its anchor a fill's symbols are drawn, in map units, at the largest scale it
/// places them: to either side, up and down (`y` down). Shapes a fill keeps symbols clear of
/// (roads: [`sources`]) are swept by it, so no symbol is drawn over one. A fill that turns its
/// symbols reaches its farthest every way.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Clearance {
    pub side: f64,
    pub up: f64,
    pub down: f64,
}

impl Clearance {
    /// `drawn` (at scale one) for a fill of scales `size` and rotations `rotation`.
    fn max(self, o: Clearance) -> Clearance {
        Clearance { side: self.side.max(o.side), up: self.up.max(o.up), down: self.down.max(o.down) }
    }

    fn of(drawn: Clearance, size: [u32; 2], rotation: [u16; 2]) -> Clearance {
        let k = f64::from(size[1]) / f64::from(SCALE_ONE);
        let c = Clearance { side: drawn.side * k, up: drawn.up * k, down: drawn.down * k };
        if rotation == [0, 0] {
            return c;
        }
        let far = (c.side * c.side + c.up.max(c.down) * c.up.max(c.down)).sqrt();
        Clearance { side: far, up: far, down: far }
    }
}

/// The footprints of `mix`: a slot's widest variant in the first pack the map is filled from that
/// has it, else in its look's own, whatever look the map is drawn in (a change of look then never moves a fill's symbols,
/// though the look's own may be wider or narrower), a pinned symbol's own. Refused for a symbol no loaded pack
/// has for the map's mode.
fn footprints(map: &Map, layer: LayerId, packs: &[Arc<Pack>], mix: &[MixItem]) -> Result<Footprints, ToolError> {
    let mode = mode_of(map.kind());
    let asked = asked(map, packs);
    let mut out = Footprints {
        radii: Vec::with_capacity(mix.len()),
        wood: false,
        apart: Vec::with_capacity(mix.len()),
        names: Vec::with_capacity(mix.len()),
        packs: Vec::new(),
        drawn: Clearance::default(),
        outlines: [Vec::new(), Vec::new()],
    };
    let shapes_of = |s: &Symbol, slot: &str| if lies_flat(mode, slot) { ground_shapes(s) } else { (radius(s), drawn(s), outlines(s)) };
    let to_mu = |q: f64| q / QUANTA_PER_MU as f64 * map.effective_scale(layer, false);
    for m in mix {
        let (pack, r, middle, name, d, shapes) = match &m.symbol {
            SymbolChoice::Slot { slot, .. } => {
                let slot = slot_of(slot)?;
                check_slot(map, packs, &slot)?;
                let found = asked.iter().find_map(|p| {
                    let all: Vec<_> = p.symbols().filter(|s| s.slot() == &slot && s.mode() == mode).map(|s| shapes_of(s, slot.as_str())).collect();
                    let r = all.iter().map(|(r, ..)| *r).reduce(f64::max)?;
                    let middle = all.iter().map(|(r, ..)| *r).sum::<f64>() / all.len() as f64;
                    let d = all.iter().map(|(_, d, _)| *d).fold(Clearance::default(), Clearance::max);
                    Some((p, r, middle, d, all.into_iter().map(|(.., shapes)| shapes).collect::<Vec<_>>()))
                });
                let (p, r, middle, d, shapes) =
                    found.ok_or_else(|| ToolError::Failed(Message::new("No loaded package has a symbol for slot {slot}.").with("slot", lit(slot.as_str()))))?;
                (p.as_ref(), r, middle, slot.as_str().to_owned(), d, shapes)
            }
            SymbolChoice::Pinned { pack, symbol } => {
                let (p, s) = crate::symbol::pinned(packs, pack, symbol)?;
                let name = p.map_slot(s).as_str().to_owned();
                let (r, d, shapes) = shapes_of(s, &name);
                (p, r, r, name, d, vec![shapes])
            }
        };
        out.drawn = out.drawn.max(Clearance { side: to_mu(d.side), up: to_mu(d.up), down: to_mu(d.down) });
        for (all, one) in shapes.into_iter().flat_map(|s| [0, 1].into_iter().zip(s)) {
            if let Some(all) = out.outlines.get_mut(all) {
                all.extend(one);
            }
        }
        out.radii.push(Mu(to_mu(r)));
        // Crowns of many sizes: by the middle one, not by the widest, or the small ones would each stand in a clearing.
        let own = if mode == Mode::Battle && name.starts_with(TREES) { middle } else { r };
        out.apart.push(own_spacing(mode, &name, to_mu(own), to_mu(d.up)));
        out.names.push(name);
        out.packs.push(pack.content_hash());
    }
    // A wood is as close as its trees are wide between them, one kind with another.
    if mode == Mode::Battle && out.names.iter().any(|n| n.starts_with(TREES)) {
        let weights: f64 = mix.iter().map(|m| f64::from(m.weight)).sum();
        let mean = out.apart.iter().zip(mix).map(|(a, m)| a * f64::from(m.weight)).sum::<f64>() / weights.max(1.0);
        out.apart.fill(mean);
    }
    out.wood = mode == Mode::Battle && out.names.iter().all(|n| n.starts_with(TREES));
    let scale = map.effective_scale(layer, false);
    let to = |v: i64| (v as f64 * scale).round_ties_even() as i64;
    for all in &mut out.outlines {
        *all = sources::hull(all.iter().map(|p| GridPoint::new(to(p.x), to(p.y))).collect());
    }
    Ok(out)
}

/// A caller's mix as the document stores it: a slot with a variant seed from the fill's seed and
/// its place in the mix, an item pinned to the exact pack that has it. Of a kind a pack keeps for maps that have it, only what is in
/// `held`, the mix that is there already, may be named.
pub(crate) fn mix_of(map: &Map, loaded: Loaded<'_>, mix: &[MixParam], seed: Seed, held: &[MixItem]) -> Result<Vec<MixItem>, ToolError> {
    let (mode, packs) = (mode_of(map.kind()), loaded.packs);
    let mut out: Vec<MixItem> = Vec::with_capacity(mix.len());
    // A kind of one pack's that the map draws from another becomes that pack's drawings, which share its weight; for that every weight
    // is taken finer, as far as the largest leaves room.
    let mut split = Vec::new();
    for (i, m) in mix.iter().enumerate() {
        if let Some(Pick::Slot(slot, Some(id))) = pick(m.slot.as_deref(), m.item.as_deref(), m.pack.as_deref())? {
            let (pack, drawn) = crate::take::from_pack(map, loaded, &slot, &id)?;
            let of = match drawn {
                crate::take::Drawn::BySlot => Vec::new(),
                crate::take::Drawn::Each(of) => of,
                crate::take::Drawn::Nowhere => crate::take::drawings(pack, &slot, mode),
            };
            if !of.is_empty() {
                split.push((i, pack_ref(pack)?, of));
            }
        }
    }
    let largest = mix.iter().map(|m| m.weight.unwrap_or(1).max(1)).max().unwrap_or(1);
    let finer = if split.is_empty() { 1 } else { (fantasymapcraft_doc::object::MAX_WEIGHT / largest).clamp(1, 1 << 10) };
    for (i, m) in mix.iter().enumerate() {
        if let Some((_, pack, of)) = split.iter().find(|(at, ..)| *at == i) {
            let total = of.iter().map(|(_, w)| w).sum::<u64>().max(1);
            for (item, weight) in of {
                let symbol = SymbolChoice::Pinned { pack: pack.clone(), symbol: item_ref(item)? };
                let style = style_of(map, packs, &symbol, &m.colours)?;
                let share = u64::from(m.weight.unwrap_or(1)).saturating_mul(finer.into()).saturating_mul(*weight) / total;
                out.push(MixItem { symbol, weight: u32::try_from(share.max(1)).unwrap_or(fantasymapcraft_doc::object::MAX_WEIGHT), style });
            }
            continue;
        }
        let symbol = match pick(m.slot.as_deref(), m.item.as_deref(), m.pack.as_deref())? {
            Some(Pick::Slot(slot, _)) => {
                let there = |m: &MixItem| matches!(&m.symbol, SymbolChoice::Slot { slot: s, .. } if s.as_str() == slot.as_str());
                if !held.iter().any(there) {
                    refuse_kept(&slot, instead_of(map, packs, &slot).as_ref())?;
                }
                SymbolChoice::Slot { slot: slot_ref(&slot)?, variant_seed: seed_for(seed, i) }
            }
            Some(Pick::Item(item, pack)) => {
                let (pack, symbol) = find_item(map, loaded, &item, pack.as_ref(), mode)?;
                let kept = pack.instead_of(pack.map_slot(symbol).as_str());
                // The very drawing of the very pack: another pack's of that name was never there.
                let same = |m: &&MixItem| match &m.symbol {
                    SymbolChoice::Pinned { pack: of, symbol: s } if s.as_str() == item.as_str() => {
                        crate::symbol::pinned(packs, of, s).is_ok_and(|(p, _)| std::ptr::eq(p, pack))
                    }
                    _ => false,
                };
                match held.iter().find(same).filter(|_| kept.is_some()) {
                    Some(there) => there.symbol.clone(),
                    None => {
                        refuse_kept(pack.map_slot(symbol), kept)?;
                        SymbolChoice::Pinned { pack: pack_ref(pack)?, symbol: item_ref(&item)? }
                    }
                }
            }
            None => return Err(fantasymapcraft_engine::invalid!("mix", "needs a `slot` or an `item` in each symbol")),
        };
        let style = style_of(map, packs, &symbol, &m.colours)?;
        out.push(MixItem { symbol, weight: m.weight.unwrap_or(1).saturating_mul(finer), style });
    }
    Ok(out)
}

/// `mix` with every `colour` of it given out to the roles it paints: the main one of each drawing its symbol may show in the
/// map's look, and that drawing's shaded side. The `colours` it names itself stay.
fn painted_mix(tx: &Tx<'_>, mix: &[MixParam]) -> Result<Vec<MixParam>, ToolError> {
    let mut out = mix.to_vec();
    if mix.iter().all(|m| m.colour.is_none()) {
        return Ok(out);
    }
    let (map, packs) = (tx.map()?, tx.packs());
    let mode = mode_of(map.kind());
    let mut work = fantasymapcraft_derive::Work::new(
        fantasymapcraft_derive::Budget::new(fantasymapcraft_engine::dependents::WORK_ALLOWANCE).map_err(|e| ToolError::from_explain(&e))?,
        tx.cancel(),
        tx.progress(),
    );
    let mut resolver = fantasymapcraft_derive::Resolver::of(Some(map), packs, tx.look().ok());
    for m in &mut out {
        let Some(colour) = crate::symbol::main_colour_param(m.colour.take().as_deref())? else { continue };
        let drawings: Vec<SymbolChoice> = match pick(m.slot.as_deref(), m.item.as_deref(), m.pack.as_deref())? {
            Some(Pick::Slot(slot, Some(id))) => {
                let (pack, _) = crate::take::from_pack(map, tx.loaded(), &slot, &id)?;
                let of = crate::take::drawings(pack, &slot, mode);
                let pack = pack_ref(pack)?;
                of.iter().map(|(i, _)| Ok(SymbolChoice::Pinned { pack: pack.clone(), symbol: item_ref(i)? })).collect::<Result<_, ToolError>>()?
            }
            // What the look draws it with, and no other pack: one's roofs are another's doors.
            Some(Pick::Slot(slot, None)) => {
                let found = resolver.variants(packs, mode, &slot_ref(&slot)?, &mut work).map_err(|e| ToolError::from_explain(&e))?;
                match found.and_then(|(at, items)| Some((packs.get(at)?, items))) {
                    Some((pack, items)) => {
                        let pack = pack_ref(pack)?;
                        items.iter().map(|i| Ok(SymbolChoice::Pinned { pack: pack.clone(), symbol: item_ref(i)? })).collect::<Result<_, ToolError>>()?
                    }
                    None => Vec::new(),
                }
            }
            Some(Pick::Item(item, pack)) => {
                let (pack, _) = find_item(map, tx.loaded(), &item, pack.as_ref(), mode)?;
                vec![SymbolChoice::Pinned { pack: pack_ref(pack)?, symbol: item_ref(&item)? }]
            }
            None => Vec::new(),
        };
        let mut shades = Vec::new();
        for drawing in &drawings {
            for c in crate::symbol::main_colour(tx, drawing, colour, &mut work)?.map(|s| s.colours).unwrap_or_default() {
                let role = c.role.as_str().to_owned();
                if c.rgba == colour {
                    m.colours.entry(role).or_insert_with(|| Colour(colour).to_string());
                } else {
                    shades.push((role, Colour(c.rgba).to_string()));
                }
            }
        }
        if !drawings.is_empty() && m.colours.is_empty() {
            let name = m.slot.as_deref().or(m.item.as_deref()).unwrap_or_default();
            return Err(ToolError::Failed(Message::new("{symbol} is painted in no colours, so it cannot be given one.").with("symbol", lit(name))));
        }
        for (role, shade) in shades {
            m.colours.entry(role).or_insert(shade);
        }
    }
    Ok(out)
}

/// `p` with its mix painted ([`painted_mix`]), as what works it out takes it; its request is told by what was asked.
fn painted_fill(tx: &Tx<'_>, p: &FillScatter) -> Result<FillScatter, ToolError> {
    Ok(FillScatter { mix: painted_mix(tx, &p.mix)?, ..p.clone() })
}

fn painted_spray(tx: &Tx<'_>, p: &SprayScatter) -> Result<SprayScatter, ToolError> {
    Ok(SprayScatter { mix: painted_mix(tx, &p.mix)?, ..p.clone() })
}

fn painted_update(tx: &Tx<'_>, p: &UpdateScatter) -> Result<UpdateScatter, ToolError> {
    Ok(UpdateScatter { mix: p.mix.as_deref().map(|mix| painted_mix(tx, mix)).transpose()?, ..p.clone() })
}

/// The colours `given` to `symbol` of a mix, by role, as the document stores them. A role that the symbol paints nothing in is
/// refused; one that some drawing of a slot paints, in the packs the map draws from, is not.
fn style_of(map: &Map, packs: &[Arc<Pack>], symbol: &SymbolChoice, given: &BTreeMap<String, String>) -> Result<StyleOverrides, ToolError> {
    let mut style = StyleOverrides::default();
    if given.is_empty() {
        return Ok(style);
    }
    let mode = mode_of(map.kind());
    let painted = roles_of(map, packs, symbol)?;
    let name = match symbol {
        SymbolChoice::Slot { slot, .. } => slot.as_str(),
        SymbolChoice::Pinned { symbol, .. } => symbol.as_str(),
    };
    for (role, colour) in given {
        let (role, colour) = crate::symbol::role_colour(role, colour)?;
        if !painted.contains(&role) {
            let roles = painted.iter().map(|r| r.as_str()).collect::<Vec<_>>().join(", ");
            return Err(ToolError::Failed(
                Message::new("{symbol} has no {role} colour; its colour roles are: {roles}.")
                    .with("symbol", lit(name))
                    .with("role", lit(role.as_str()))
                    .with("roles", lit(roles)),
            ));
        }
        crate::symbol::check_opaque(mode, role, colour)?;
        style = style.with_colour(crate::symbol::role_key(role)?, colour.0).map_err(|e| ToolError::from_explain(&e))?;
    }
    Ok(style)
}

/// The colour roles that the symbol of a mix paints with, in the mode's order: of a slot, those any drawing of it has in the
/// packs the map draws from. These are the roles a mix may give it colours for.
pub fn roles_of(map: &Map, packs: &[Arc<Pack>], symbol: &SymbolChoice) -> Result<Vec<Role>, ToolError> {
    let mode = mode_of(map.kind());
    let mut painted = std::collections::BTreeSet::new();
    match symbol {
        SymbolChoice::Slot { slot, .. } => {
            for p in asked(map, packs) {
                // Its own drawings of the slot, and those a theme of it draws the slot with.
                let lent = |s: &Symbol| p.themes().flat_map(|t| &t.slots).any(|(of, set)| of.as_str() == slot.as_str() && set.variants.contains(s.id()));
                let shown = p.symbols().filter(|s| s.mode() == mode && (s.slot().as_str() == slot.as_str() || lent(s)));
                painted.extend(shown.flat_map(|s| s.parts()).map(|part| part.role));
            }
        }
        SymbolChoice::Pinned { pack, symbol } => painted.extend(crate::symbol::pinned(packs, pack, symbol)?.1.parts().iter().map(|part| part.role)),
    }
    Ok(mode.roles().iter().copied().filter(|r| painted.contains(r)).collect())
}

/// How many standing symbols of fill `fill` have colours chosen by hand, which its mix leaves as they are.
pub fn coloured_by_hand_in(map: &Map, fill: ObjectId) -> usize {
    let mix_coloured = map.object(fill).is_some_and(|f| gives_colours(f.content()));
    instances_of(map, fill).into_iter().filter(|(_, c)| kept_coloured(c, mix_coloured)).count()
}

fn kept_coloured(content: &ObjectContent, mix_coloured: bool) -> bool {
    coloured_by_hand(content, mix_coloured) && !matches!(&content.payload, Payload::Instance { placement, .. } if placement.tombstone)
}

/// Whether the colours of `object`'s own are those of the mix of the fill it stands in.
pub fn wears_its_mix(map: &Map, object: &fantasymapcraft_doc::Object) -> bool {
    in_coloured_mix(map, object) && !coloured_by_hand(object.content(), true)
}

/// The packs `map` draws a slot from ([`fantasymapcraft_derive::map_packs`]), the look's own last: every loaded one, for a
/// map that names none.
pub(crate) fn asked(map: &Map, packs: &[Arc<Pack>]) -> Vec<Arc<Pack>> {
    let mut out = fantasymapcraft_derive::map_packs(map, packs, None);
    out.extend(fantasymapcraft_derive::map_packs(map, packs, fantasymapcraft_derive::map_look(map, packs)).into_iter().take(1));
    out
}

/// New fills require explicit pack permission; stored fills deliberately bypass this check.
fn check_area_mix(map: &Map, packs: &[Arc<Pack>], mix: &[MixItem]) -> Result<(), ToolError> {
    let (mode, asked) = (mode_of(map.kind()), asked(map, packs));
    for item in mix {
        let (slot, allowed) = match &item.symbol {
            SymbolChoice::Slot { slot, .. } => {
                let allowed = asked.iter().any(|pack| crate::symbol_list::fills_areas(pack, slot.as_str(), mode));
                (slot.as_str(), allowed)
            }
            SymbolChoice::Pinned { pack, symbol } => {
                let (p, s) = crate::symbol::pinned(packs, pack, symbol)?;
                (p.map_slot(s).as_str(), p.may_fill_areas(s))
            }
        };
        if !allowed {
            return Err(ToolError::Failed(Message::new("Slot {slot} is not declared for filling areas by a loaded package.").with("slot", lit(slot))));
        }
    }
    Ok(())
}

/// The mix with its slots' variant seeds taken from `seed` again, so a new seed shows new variants.
fn reseeded(mix: &mut [MixItem], seed: Seed) {
    for (i, m) in mix.iter_mut().enumerate() {
        if let SymbolChoice::Slot { variant_seed, .. } = &mut m.symbol {
            *variant_seed = seed_for(seed, i);
        }
    }
}

/// How far apart mountains stand from one another unless a spacing is given: this much of a length between their width and their
/// height, nearer the height, as the rows of a range lie above one another. So they overlap, the nearer in front, steep ones
/// about half their width apart and low broad ones closer, and both still read one by one.
const RANGE: f64 = 0.52;

/// How far apart what is stored loose in a room stands unless a spacing is given: this much of the circle about the widest
/// drawing's footprint, which most of them leave half empty. So a full store stands close, and a few of it touch.
const STORED: f64 = 0.45;

/// How far apart trees seen from above stand unless a spacing is given: this much of a crown's width, of the middle one among those of
/// the mix, so crowns touch and lie over one another a little, and there is room between the trunks to walk in.
const CROWNS: f64 = 0.65;

/// New World woods (D362): close the crowns by each kind's own feet, rather than a fixed distance.
/// Slender conifers already stand thickly at their narrower pack footprint and keep their spacing.
/// This is only a default: existing woods always derive from their stored spacing and density.
pub(crate) const WORLD_CROWNS: f64 = 0.75;

/// How far apart symbols of `slot` stand unless a spacing is given: shoulder to shoulder, `r` being a footprint's radius, but for
/// mountains, drawn `up` high above their feet, which stand in a range ([`RANGE`]), stored goods ([`STORED`]) and a Battle map's trees
/// ([`CROWNS`]), and new World woods ([`WORLD_CROWNS`]), except the already narrow slender conifers.
fn own_spacing(mode: Mode, slot: &str, r: f64, up: f64) -> f64 {
    let ranges = ["terrain.mountain", "terrain.range"];
    let stored = ["prop.barrel", "prop.boulder", "prop.crate", "prop.sacks"];
    let is = |of: &&str| slot.strip_prefix(*of).is_some_and(|rest| rest.is_empty() || rest.starts_with('.'));
    let across = 2.0 * r;
    if mode == Mode::Battle && slot.starts_with(TREES) {
        CROWNS * across
    } else if mode == Mode::World && slot.starts_with(TREES) && slot != "tree.conifer.slender" {
        WORLD_CROWNS * across
    } else if ranges.iter().any(is) {
        across.min(RANGE * ((across * up).sqrt() * up).sqrt())
    } else if stored.iter().any(is) {
        STORED * across
    } else {
        across
    }
}

/// The fill `id` of `map`, the user layer it is in and what its symbols need.
fn fill_footprints<'a>(map: &'a Map, packs: &[Arc<Pack>], id: ObjectId) -> Option<(&'a FillArea, LayerId, Footprints)> {
    let Payload::FillArea(area) = map.object(id)?.payload() else { return None };
    let layer = crate::object::locate(map, id).ok()?.1.id;
    Some((area, layer, footprints(map, layer, packs, &area.mix).ok()?))
}

/// How densely the fill `id` stands beside a new one of its mix and size: 1 as `scatter.fill` makes it when nothing is said, more
/// where a spacing of its own puts its symbols closer.
pub fn density_of(map: &Map, packs: &[Arc<Pack>], id: ObjectId) -> Option<f64> {
    let (area, layer, fp) = fill_footprints(map, packs, id)?;
    let closer = default_spacing(&fp.apart, area.size[1]) / (area.spacing_mu * map.effective_scale(layer, false));
    Some(area.density * closer * closer)
}

/// The `spacing` and `density` `scatter.update` takes to make the fill `id` as dense as a new one of its mix and size given the
/// density `share`.
pub fn spread_of(map: &Map, packs: &[Arc<Pack>], id: ObjectId, share: f64) -> Option<(f64, f64)> {
    let (area, layer, fp) = fill_footprints(map, packs, id)?;
    let (spacing, density) = fp.spread(area.size[1], share);
    Some((spacing / map.effective_scale(layer, false), density.min(1.0)))
}

/// Resolve a new fill's default spacing before Decorate budgets all its fills together.
/// Return map-local numbers, just as a new fill stores them; the placement radii stay unchanged.
pub(crate) fn new_fill_spread(map: &Map, layer: LayerId, loaded: Loaded<'_>, fill: &FillScatter, seed: Seed) -> Result<(f64, f64), ToolError> {
    let mix = mix_of(map, loaded, &fill.mix, seed, &[])?;
    let fp = footprints(map, layer, loaded.packs, &mix)?;
    let most = sizes(fill.size.unwrap_or([1.0, 1.0]))?[1];
    let (spacing, density) = fp.spread(most, fill.density.unwrap_or(1.0));
    Ok((spacing / map.effective_scale(layer, false), density.min(1.0)))
}

/// The spacing when none is given: the widest of those the mix's symbols have ([`own_spacing`]) at the largest size.
fn default_spacing(apart: &[f64], most: u32) -> f64 {
    let widest = apart.iter().copied().fold(0.0, f64::max);
    (widest * f64::from(most) / f64::from(SCALE_ONE)).clamp(0.25, MAX_SPACING_MU)
}

/// Refuses a spacing too narrow for the mix's footprints, naming what it needs (`scatter` reads a
/// footprint at most eight spacings away).
fn check_reach(radii: &[Mu], most: u32, spacing: f64) -> Result<(), ToolError> {
    let r = radii.iter().map(|r| r.0).fold(0.0, f64::max) * f64::from(most) / f64::from(SCALE_ONE);
    let need = r / fantasymapcraft_scatter::MAX_FOOTPRINT_SPACINGS;
    if spacing < need {
        return Err(ToolError::Failed(
            Message::new("These symbols stand on footprints of up to {radius} map units, which needs a spacing of at least {need}.")
                .with("radius", lit(format!("{r:.3}")))
                .with("need", lit(format!("{need:.3}"))),
        ));
    }
    Ok(())
}

/// Where new objects go: a user layer of a core layer that takes `kind`, unlocked (D54).
pub(crate) fn target(map: &Map, core: Option<&str>, layer: Option<u64>, kind: PayloadKind) -> Result<(CoreKind, LayerId), ToolError> {
    let core = core.map_or(Ok(default_core(map.kind())), core_kind)?;
    if core.map_kind() != map.kind() || !core.accepts(kind) {
        return Err(ToolError::Failed(Message::new("The {core} layer does not take {kind}.").with("core", lit(core.id())).with("kind", lit(kind.english()))));
    }
    let layers = map.layer(core).ok_or(fantasymapcraft_engine::invalid!("core", "is not in this map"))?;
    let layer = match layer {
        Some(raw) => LayerId(id(raw)?),
        None => layers.insert_into,
    };
    match layers.node(layer).map(|n| &n.kind) {
        Some(NodeKind::Layer { .. }) => {}
        _ => return Err(fantasymapcraft_engine::invalid!("layer", "is not a user layer of that core layer")),
    }
    lock_of(layers, layer)?;
    Ok((core, layer))
}

/// Refuses user layer `layer` of `core` when it, a group it is in or the core layer is locked
/// (D54), naming the one that is.
fn lock_of(core: &fantasymapcraft_doc::CoreLayer, layer: LayerId) -> Result<(), ToolError> {
    if core.locked {
        return Err(ToolError::Failed(Message::new("The {core} layer is locked.").with("core", lit(core.kind.id()))));
    }
    let mut at = core.node(layer);
    for _ in 0..=fantasymapcraft_doc::layer::MAX_GROUP_DEPTH {
        match at {
            Some(n) if n.locked => {
                let text = match n.kind {
                    NodeKind::Group => "Group {name} ({id}) is locked.",
                    NodeKind::Layer { .. } => "Layer {name} ({id}) is locked.",
                };
                return Err(ToolError::Failed(Message::new(text).with("name", lit(n.name.clone())).with("id", lit(n.id.0.raw().to_string()))));
            }
            Some(n) => at = n.parent.and_then(|p| core.node(p)),
            None => return Ok(()),
        }
    }
    Ok(())
}

/// Refuses object `id` (`what`, a fill or an instance) when it or its layer is locked, naming
/// which.
fn object_lock(map: &Map, id: ObjectId, what: &'static str) -> Result<(), ToolError> {
    let (core, node, _) = locate(map, id)?;
    if map.object(id).is_some_and(|o| o.locked()) {
        let text = if what == "fill" { "Fill {id} is locked." } else { "Instance {id} is locked." };
        return Err(ToolError::Failed(Message::new(text).with("id", lit(id.raw().to_string()))));
    }
    lock_of(core, node.id)
}

/// The instances that name fill `fill`, by id.
fn instances_of(map: &Map, fill: ObjectId) -> Vec<(ObjectId, &ObjectContent)> {
    instances_counting(map, fill, None, &mut 0)
}

#[cfg(test)]
std::thread_local! { static OLD_INSTANCE_SCAN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }

fn instances_counting<'a>(
    map: &'a Map,
    fill: ObjectId,
    index: Option<&fantasymapcraft_engine::dependents::InstanceIndex>,
    visits: &mut u64,
) -> Vec<(ObjectId, &'a ObjectContent)> {
    #[cfg(test)]
    let index = if OLD_INSTANCE_SCAN.with(std::cell::Cell::get) { None } else { index };
    if let Some(index) = index {
        return index
            .ids(map, fill)
            .filter_map(|id| {
                *visits = visits.saturating_add(1);
                let object = map.object(id)?;
                matches!(object.payload(), Payload::Instance { area: Some((owner, _)), .. } if *owner == fill).then_some((id, object.content()))
            })
            .collect();
    }
    map.objects()
        .iter()
        .inspect(|_| *visits = visits.saturating_add(1))
        .filter_map(|o| match o.payload() {
            Payload::Instance { area: Some((a, _)), .. } if *a == fill => Some((o.id(), o.content())),
            _ => None,
        })
        .collect()
}

/// The digest a settled fill records (`doc::FillArea::settled`, R5 AD1c): of the pack footprints
/// it was derived with and how far its symbols are drawn (what roads are swept by), so a footprint
/// or a drawing that changed since makes it derive whole. Fills settled when they arranged themselves around the symbols
/// others placed, or kept off none (their digests had other dates), derive whole once, the first time they adapt. The symbols
/// it should have kept off but could not, for want of their drawings (`undrawn`), are in it too: it derives whole once they are here.
fn settled_against(area: &FillArea, fp: &Footprints, undrawn: &[ObjectId]) -> u64 {
    let (radii, drawn) = (&fp.radii, fp.drawn);
    let mut h = Hasher::new_derive_key(b"FantasyMapCraft 2026-12-21 settled fill footprints and drawing.");
    h.update(&(radii.len() as u64).to_le_bytes());
    for r in radii {
        h.update(&r.0.to_bits().to_le_bytes());
    }
    for d in [drawn.side, drawn.up, drawn.down] {
        h.update(&d.to_bits().to_le_bytes());
    }
    if by_outline(area) {
        for p in fp.outlines.iter().flatten() {
            h.update(&p.x.to_le_bytes());
            h.update(&p.y.to_le_bytes());
        }
    }
    // Nothing for none, as every fill settled before this was.
    for o in undrawn {
        h.update(&o.raw().to_le_bytes());
    }
    let out = h.finalize();
    let mut b = [0u8; 8];
    b.copy_from_slice(out.get(..8).unwrap_or(&[0; 8]));
    u64::from_le_bytes(b)
}

/// The budget every scatter command runs `scatter` with.
pub(crate) fn budget() -> ScatterBudget {
    ScatterBudget { max_instances: MAX_PLACED, max_existing: MAX_PLACED, max_spine: MAX_SPINE, ..ScatterBudget::default() }
}

/// A fill area with "kept on land" standing for whatever ground it keeps to, as `scatter` reads it.
fn as_scattered(map: &Map, layer: LayerId, area: &FillArea, ground: &Ground) -> FillArea {
    FillArea { spacing_mu: area.spacing_mu * map.effective_scale(layer, false), keep_on_land: ground.land.is_some(), ..area.clone() }
}

fn mask(ground: &Ground) -> Mask<'_> {
    Mask { land: ground.land.as_ref(), avoid: &ground.avoid, stands: &ground.stands, hulls: &ground.swept }
}

// ---- what each edit does, the same for its preview and its commit -----------------------------

/// What an edit read, besides its request and seed: for its stamp.
#[derive(Default)]
struct Reads {
    objects: Vec<ObjectId>,
    many: Vec<ObjectId>,
    packs: Vec<[u8; 32]>,
    /// The ground of the symbols kept off (`Ground::stood`), bound with what the edit re-arranges ([`Stamp::adapting`]).
    stood: Option<[u8; 32]>,
}

impl Reads {
    fn stamp(&self, map: &Map, loaded: &[Arc<Pack>], recipe: &str, request: [u8; 32], seed: Seed) -> Result<Stamp, ToolError> {
        // A river's area is that drawn, narrowed into the rivers on from it: they are read with it.
        let mut many = self.many.clone();
        many.extend(self.objects.iter().chain(&self.many).flat_map(|&id| crate::joins::laid_out_by(map, id)));
        let mut s = preview::stamp(
            map,
            seed,
            &Basis {
                recipe,
                recipe_version: RECIPE_VERSION,
                request,
                packs: &self.packs,
                objects: &self.objects,
                layers: &[],
                many: &many,
                adapting: Some(loaded),
                locks: &[],
            },
        )?;
        if let Some(stood) = self.stood {
            let mut h = fantasymapcraft_base::blake3::Hasher::new_derive_key(b"FantasyMapCraft 2026-12-19 adapting fills and the ground kept off.");
            h.update(s.adapting.as_deref().unwrap_or_default().as_bytes());
            h.update(&stood);
            s.adapting = Some(preview::hex(&h.finalize()));
        }
        if s.objects.len() > preview::MAX_READS {
            return Err(ToolError::Failed(
                Message::new("This edit reads {count} objects by name, more than a stamp holds ({max}).")
                    .with("count", lit(s.objects.len().to_string()))
                    .with("max", lit(preview::MAX_READS.to_string())),
            ));
        }
        Ok(s)
    }
}

/// What binds a preview to the width of the banks its look draws ([`sources::drawn_banks`]), with what its packs give: in a look that draws
/// them otherwise it would place others.
fn bound_banks(bank: Option<f64>) -> Option<[u8; 32]> {
    let mut drawn = fantasymapcraft_base::blake3::Hasher::new_derive_key(b"FantasyMapCraft width of the banks kept off.");
    bank.map(|b| drawn.update(&b.to_bits().to_le_bytes()).finalize())
}

/// A new fill, resolved and computed.
struct NewFill {
    core: CoreKind,
    layer: LayerId,
    name: String,
    area: FillArea,
    names: Vec<String>,
    placed: Vec<Placed>,
    report: Report,
    /// Why it places few symbols ([`sources::sparse`]).
    sparse: sources::Sparse,
}

/// A fill derived again, resolved and computed.
struct Again {
    fill: ObjectId,
    content: ObjectContent,
    core: CoreKind,
    layer: LayerId,
    area: FillArea,
    names: Vec<String>,
    existing: BTreeMap<ObjectId, ObjectContent>,
    plan: Rederived,
    report: Report,
    /// Why it places few symbols.
    why: sources::Sparse,
    /// Its instances a lock holds as they are (when held, not refused).
    locked: Vec<ObjectId>,
    /// What it keeps to and off, as it was read.
    ground: Ground,
    /// The instances whose own colours, or whether those are by hand, change with its mix.
    colours: BTreeMap<ObjectId, Colours>,
}

/// What becomes of an instance's own colours.
#[derive(Debug, PartialEq)]
struct Colours {
    style: StyleOverrides,
    by_hand: bool,
}

/// Whether `content`, an instance of a fill whose mix gave colours or not (`mix_coloured`), has colours chosen by hand: there it
/// says so itself, as the mix's are its own too ([`PlacementOverrides::coloured`]).
pub(crate) fn coloured_by_hand(content: &ObjectContent, mix_coloured: bool) -> bool {
    matches!(&content.payload, Payload::Instance { placement, .. } if placement.coloured) || !mix_coloured && !content.style.is_empty()
}

/// Whether `object` is an instance of a fill whose mix gives colours.
pub(crate) fn in_coloured_mix(map: &Map, object: &fantasymapcraft_doc::Object) -> bool {
    crate::object::fill_owner(map, object).and_then(|fill| map.object(fill)).is_some_and(|fill| gives_colours(fill.content()))
}

fn gives_colours(fill: &ObjectContent) -> bool {
    matches!(&fill.payload, Payload::FillArea(area) if area.gives_colours())
}

/// What the mix of `area`, derived again from the fill `was`, does to the colours of the instances that `plan` leaves. `mixes`:
/// the mix's item in each slot, where it is known to be looked at. One coloured by hand keeps its colours, and one kept as it is
/// ([`PlacementOverrides::pinned`]), those in `held` among them, all it has; the others wear their item's.
fn recoloured(
    was: &ObjectContent,
    area: &FillArea,
    existing: &BTreeMap<ObjectId, ObjectContent>,
    plan: &Rederived,
    mixes: &BTreeMap<SlotKey, usize>,
    held: &[ObjectId],
) -> BTreeMap<ObjectId, Colours> {
    let mut out = BTreeMap::new();
    let (had, gives) = (gives_colours(was), area.gives_colours());
    if !had && !gives {
        return out;
    }
    let set = |ids: &[ObjectId]| ids.iter().copied().collect::<std::collections::BTreeSet<_>>();
    let (gone, as_they_are) = (set(&plan.remove), set(&[&plan.duplicates, held].concat()));
    for (id, content) in existing.iter().filter(|(id, _)| !gone.contains(id)) {
        let Payload::Instance { area: Some((_, slot)), placement, .. } = &content.payload else { continue };
        let now = if coloured_by_hand(content, had) {
            // By hand from before the mix gave any: from now on that must be said.
            Colours { style: content.style.clone(), by_hand: gives || placement.coloured }
        } else {
            let item = mixes.get(slot).and_then(|i| area.mix.get(*i));
            let as_it_is = placement.pinned || placement.tombstone || as_they_are.contains(id);
            let Some(item) = item.filter(|_| !as_it_is) else { continue };
            Colours { style: item.style.clone(), by_hand: false }
        };
        if now.style != content.style || now.by_hand != placement.coloured {
            out.insert(*id, now);
        }
    }
    out
}

/// A spray, resolved and computed.
struct Sprayed {
    core: CoreKind,
    layer: LayerId,
    names: Vec<String>,
    mix: Vec<MixItem>,
    placed: Vec<Placed>,
    report: Report,
}

/// An edit's resolution: its ground, its reads, its notices, and a function of them that
/// computes the result (run only once the stamp, if any, holds).
struct Resolved<T> {
    reads: Reads,
    notices: Vec<Message>,
    work: T,
}

/// What a fill needs once resolved.
struct FillWork {
    core: CoreKind,
    layer: LayerId,
    name: String,
    area: FillArea,
    radii: Vec<Mu>,
    names: Vec<String>,
    ground: Ground,
}

/// Whether a new fill keeps clear of settlements, landmarks and names: as given, or on a world map with the defaults by role.
fn fill_places(map: &Map, p: &FillScatter) -> bool {
    let world = map.kind() == fantasymapcraft_doc::MapKind::World;
    p.places.unwrap_or(world && p.keep_on_land.is_none() && p.avoid.is_none() && p.bound.is_none())
}

/// Whether `core` is a layer of a Battle map for what grows and lies on open ground.
fn outdoors(core: &str) -> bool {
    [CoreKind::BattleTrees, CoreKind::BattleTerrain].iter().any(|k| k.id() == core)
}

/// Whether a spray keeps to land: as given, and on a Battle map's open ground for trees and rocks when nothing is.
fn sprays_on_land(p: &SprayScatter) -> bool {
    p.keep_on_land.unwrap_or(p.core.as_deref().is_some_and(outdoors))
}

/// What a new fill keeps to and off: as given, or, on a world map given none of them, the
/// defaults by role (D110 (2)): kept on land (and so off the sea and lakes), off roads
/// (world.places) and rivers and lakes (world.water), layers added to them later included; on a city
/// map off its streets, walls, buildings and water, its own layer left out but for Buildings; on a Battle map off the walls, out of
/// the doorways and off the furniture, but in its Trees and Terrain layers on open ground ([`open`]), off the furniture and the trees placed
/// one by one. What stands alone in those layers (a town, a house, a bed) is kept off too ([`stands`]).
fn fill_sources(map: &Map, p: &FillScatter) -> (bool, Vec<SourceParam>, Vec<SourceParam>) {
    let defaults = p.keep_on_land.is_none() && p.avoid.is_none() && p.bound.is_none();
    let core = |k: CoreKind| SourceParam::Core(k.id().to_owned());
    match map.kind() {
        fantasymapcraft_doc::MapKind::World if defaults => return (true, vec![core(CoreKind::WorldPlaces), core(CoreKind::WorldWater)], Vec::new()),
        fantasymapcraft_doc::MapKind::City if defaults => {
            let built = [CoreKind::CityStreets, CoreKind::CityWalls, CoreKind::CityBuildings, CoreKind::CityWater];
            let own = p.core.as_deref().unwrap_or(default_core(map.kind()).id());
            // Its own layer is kept off for what stands in it: a wood in Buildings is nowhere in a house.
            return (false, built.into_iter().filter(|k| *k == CoreKind::CityBuildings || k.id() != own).map(core).collect(), Vec::new());
        }
        // Trees and rocks stand on open ground, which the walls and the ways through them are no part of.
        fantasymapcraft_doc::MapKind::Battle if defaults && p.core.as_deref().is_some_and(outdoors) => {
            return (true, vec![core(CoreKind::BattleProps), core(CoreKind::BattleTrees)], Vec::new());
        }
        fantasymapcraft_doc::MapKind::Battle if defaults => {
            return (false, vec![core(CoreKind::BattleProps), core(CoreKind::BattleWalls)], Vec::new());
        }
        _ => {}
    }
    (p.keep_on_land.unwrap_or(false), p.avoid.clone().unwrap_or_default(), p.bound.clone().unwrap_or_default())
}

/// A fill's sources as the commands take them back (`object.describe`, the outcomes).
pub(crate) fn sources_json(sources: &[FillSource]) -> Value {
    let told = |s: &FillSource| {
        let role = match s.role {
            SourceRole::Area => "area",
            SourceRole::Bound => "bound",
            SourceRole::Avoid => "avoid",
        };
        json!({ "role": role, "of": source_json(s) })
    };
    sources.iter().map(told).collect()
}

/// One source, as `avoid` and `bound` take it.
pub(crate) fn source_json(s: &FillSource) -> Value {
    match s.of {
        SourceRef::Object(id) => json!({ "object": id.raw() }),
        SourceRef::Layer(l) => json!({ "layer": l.0.raw() }),
        SourceRef::Core(k) => json!({ "core": k.id() }),
    }
}

fn resolve_fill(tx: &Tx<'_>, map: &Map, p: &FillScatter, seed: Seed) -> Result<Resolved<FillWork>, ToolError> {
    let (packs, cancel) = (tx.packs(), tx.cancel());
    let mix = mix_of(map, tx.loaded(), &p.mix, seed, &[])?;
    check_area_mix(map, packs, &mix)?;
    let (core, layer) = target(map, p.core.as_deref(), p.layer, PayloadKind::FillArea)?;
    let (shape, of) = given_area(map, p.polygon.as_ref(), p.lasso.as_ref(), p.object, None)?
        .ok_or(fantasymapcraft_engine::invalid!("polygon", "`lasso` or `object` must be given"))?;
    let fp = footprints(map, layer, packs, &mix)?;
    let (keep_on_land, avoid, bound) = fill_sources(map, p);
    let mut sources = given_sources(&avoid, &bound)?;
    for &s in &sources {
        check_given(map, s)?;
    }
    if let Some(o) = of {
        sources.push(FillSource { role: SourceRole::Area, of: SourceRef::Object(o) });
        sources.sort_unstable();
    }
    let mut area = FillArea {
        shape,
        mix,
        spacing_mu: 1.0,
        density: 1.0,
        size: [SCALE_ONE, SCALE_ONE],
        rotation: [0, 0],
        flip: p.flip.unwrap_or(false),
        edge_falloff: 0.0,
        keep_on_land,
        seed,
        recipe_version: RECIPE_VERSION,
        sources,
        adapts: p.adapts.unwrap_or(true),
        hidden: false,
        roads: Some(p.roads.unwrap_or(RoadRoom::Whole)),
        water: Some(p.water.unwrap_or(RoadRoom::Whole)),
        // The line of a bank as it is drawn now: the fill keeps it, so no symbol moves for another look.
        bank_mu: sources::drawn_banks(tx.look().ok()),
        off_places: fill_places(map, p),
        settled: None,
    };
    p.knobs().apply(&mut area)?;
    if p.spacing.is_none() {
        let (spacing, density) = fp.spread(area.size[1], area.density);
        area.spacing_mu = spacing / map.effective_scale(layer, false);
        area.density = density.min(1.0);
    }
    check_reach(&fp.radii, area.size[1], area.spacing_mu * map.effective_scale(layer, false))?;
    area.validate().map_err(|e| failed(&e))?;
    let clear = Clearance::of(fp.drawn, area.size, area.rotation);
    let asks = fp.asks(&area, map.effective_scale(layer, false), near_of(map, layer, &area));
    let stands::Near { stands, undrawn } = stands::near(map, packs, asks, &mut Free)?;
    let ground = plan_ground(map, area.keep_on_land, &area.sources, None, Some(core), &area.sources, &mut Free)?
        .rooms(Rooms::of(&area))
        .near(asks.near)
        .outlined(fp.outlined(&area))
        .build(map, clear, stands, cancel, &mut Free)?;
    let packs = fp.packs.iter().copied().chain(bound_banks(area.bank_mu)).collect();
    let mut reads = Reads { objects: ground.objects.clone(), many: ground.many.clone(), packs, stood: ground.stood };
    reads.objects.extend(of);
    // A new fill is what deriving it whole gives (R5 AD1c).
    area.settled = area.adapts.then(|| settled_against(&area, &fp, &undrawn));
    let notices = ground.notices.clone();
    let name = p.name.clone().unwrap_or_else(|| "Fill".to_owned());
    let radii = fp.circles(&area);
    Ok(Resolved { reads, notices, work: FillWork { core, layer, name, area, radii, names: fp.names, ground } })
}

fn compute_fill(tx: &Tx<'_>, map: &Map, w: FillWork) -> Result<NewFill, ToolError> {
    if tx.cancel().is_cancelled() {
        return Err(ToolError::Cancelled);
    }
    let marks = sources::Marks::of(&w.ground, &w.area);
    let s = fantasymapcraft_scatter::fill_told(
        &as_scattered(map, w.layer, &w.area, &w.ground),
        &w.radii,
        (&mask(&w.ground), Some(marks.told())),
        &map.meta().limits,
        &budget(),
        &fantasymapcraft_derive::InOrder,
    )
    .map_err(|e| failed(&e))?;
    let sparse = sparse(map, &marks, &s);
    Ok(NewFill { core: w.core, layer: w.layer, name: w.name, area: w.area, names: w.names, placed: s.placed, report: s.report, sparse })
}

/// What a re-derivation needs once resolved.
struct AgainWork {
    fill: ObjectId,
    content: ObjectContent,
    core: CoreKind,
    layer: LayerId,
    area: FillArea,
    radii: Vec<Mu>,
    /// What it is settled against once derived whole ([`settled_against`]).
    settled: u64,
    names: Vec<String>,
    ground: Ground,
    existing: BTreeMap<ObjectId, ObjectContent>,
}

/// The fill `raw` names, unlocked, with its area, and where it is.
fn fill_of(map: &Map, raw: u64) -> Result<(ObjectId, ObjectContent, FillArea, CoreKind, LayerId), ToolError> {
    let fill = id(raw)?;
    let content = map.object(fill).ok_or_else(|| crate::symbol::not_found(raw))?.content().clone();
    let Payload::FillArea(area) = &content.payload else {
        return Err(ToolError::Failed(Message::new("Object {id} is not a fill area.").with("id", lit(raw.to_string()))));
    };
    let area = area.clone();
    object_lock(map, fill, "fill")?;
    let (core, node, _) = locate(map, fill)?;
    Ok((fill, content.clone(), area, core.kind, node.id))
}

/// The seed a re-derivation resolves, the same for its preview and its commit: given, else the
/// stamp's (a preview takes no stamp), else none (the fill's own). The stamp binds it: it is the
/// stamp's `seed`, a Keep that gives another is a bad parameter ([`preview::seed_of`]), and Keep
/// compares the whole stamp, recomputed with the seed resolved.
fn again_seed(p: &UpdateScatter) -> Result<Option<Seed>, ToolError> {
    preview::seed_of(p.seed, p.stamp.as_ref())
}

/// `seed` is the seed resolved for the edit ([`again_seed`]). Everything the seed decides is
/// decided on it alone, never on how it arrived: a seed other than the fill's gives the mix's
/// slots new variant seeds, so a preview with a seed and a Keep that has it only from the stamp
/// commit the same instances.
fn resolve_again(
    map: &Map,
    loaded: Loaded<'_>,
    p: &UpdateScatter,
    seed: Option<Seed>,
    cancel: &CancelToken,
    meter: &mut dyn Meter,
) -> Result<Resolved<AgainWork>, ToolError> {
    resolve_again_indexed(map, loaded, p, seed, cancel, meter, None)
}

fn resolve_again_indexed(
    map: &Map,
    loaded: Loaded<'_>,
    p: &UpdateScatter,
    seed: Option<Seed>,
    cancel: &CancelToken,
    meter: &mut dyn Meter,
    index: Option<&fantasymapcraft_engine::dependents::InstanceIndex>,
) -> Result<Resolved<AgainWork>, ToolError> {
    let packs = loaded.packs;
    let (fill, content, mut area, core, layer) = fill_of(map, p.fill)?;
    if let Some(visible) = p.visible {
        area.hidden = !visible;
    }
    let mut reads = Reads { objects: vec![fill], ..Reads::default() };
    // The area: a new one, or the object's it was made from read again.
    let new = given_area(map, p.polygon.as_ref(), p.lasso.as_ref(), p.object, Some(fill))?;
    area.sources.retain(|s| s.role != SourceRole::Area);
    let source = match new {
        Some((shape, of)) => {
            area.shape = shape;
            of
        }
        None => match fill_area_source(&content) {
            Some(of) => {
                if map.object(of).is_none() {
                    return Err(ToolError::Failed(
                        Message::new(
                            "Fill {fill} was made from the area of object {id}, which no longer exists: give it an area of its own with scatter.update.",
                        )
                        .with("fill", lit(fill.raw().to_string()))
                        .with("id", lit(of.raw().to_string())),
                    ));
                }
                let shape = metered_area(map, of, meter)?;
                checked_shape(&shape)?;
                area.shape = shape;
                Some(of)
            }
            None => None,
        },
    };
    let mut given = Vec::new();
    if p.avoid.is_some() || p.bound.is_some() {
        given = given_sources(p.avoid.as_deref().unwrap_or_default(), p.bound.as_deref().unwrap_or_default())?;
        for &s in &given {
            check_given(map, s)?;
        }
        // What is not given is kept: avoid sources when only `bound` is given, and the other way.
        let keep = |s: &FillSource| (s.role == SourceRole::Avoid && p.avoid.is_none()) || (s.role == SourceRole::Bound && p.bound.is_none());
        area.sources.retain(keep);
        area.sources.extend(given.iter().copied());
    }
    area.sources.extend(source.map(|o| FillSource { role: SourceRole::Area, of: SourceRef::Object(o) }));
    area.sources.sort_unstable();
    area.sources.dedup();
    // What it keeps and what is given count together, under the command's own bound (doc's
    // holds one more, the area).
    let kept = area.sources.iter().filter(|s| s.role != SourceRole::Area).count();
    if kept > MAX_SOURCES {
        return Err(ToolError::Failed(
            Message::new(
                "Fill {fill} would keep to and off {count} sources, more than a fill keeps ({max}): the `avoid` and `bound` it keeps and those given count together.",
            )
            .with("fill", lit(fill.raw().to_string()))
            .with("count", lit(kept.to_string()))
            .with("max", lit(MAX_SOURCES.to_string())),
        ));
    }
    reads.objects.extend(source);
    let reseed = seed.is_some_and(|s| s != area.seed);
    if let Some(s) = seed {
        area.seed = s;
    }
    // Every symbol goes to another place: by the newest way of placing them.
    if reseed {
        area.recipe_version = RECIPE_VERSION;
    }
    match &p.mix {
        Some(mix) => area.mix = mix_of(map, loaded, mix, area.seed, &area.mix)?,
        None if reseed => reseeded(&mut area.mix, area.seed),
        None => {}
    }
    let each = |given: usize, has: usize| {
        if given == has {
            return Ok(());
        }
        Err(ToolError::Failed(
            Message::new("Fill {fill} has {count} symbols in its mix: give as many `weights` and `colours`.")
                .with("fill", lit(fill.raw().to_string()))
                .with("count", lit(has.to_string())),
        ))
    };
    if let Some(symbols) = &p.symbols {
        let of = |i: &u32| {
            area.mix.get(usize::try_from(*i).unwrap_or(usize::MAX)).cloned().ok_or_else(|| {
                ToolError::Failed(
                    Message::new("Fill {fill} has no symbol {place} in its mix: its {count} are counted from 0.")
                        .with("fill", lit(fill.raw().to_string()))
                        .with("place", lit(i.to_string()))
                        .with("count", lit(area.mix.len().to_string())),
                )
            })
        };
        area.mix = symbols.iter().map(of).collect::<Result<_, _>>()?;
    }
    if let Some(colours) = &p.colours {
        each(colours.len(), area.mix.len())?;
        for (item, given) in area.mix.iter_mut().zip(colours) {
            item.style = style_of(map, packs, &item.symbol, given)?;
        }
    }
    if let Some(weights) = &p.weights {
        each(weights.len(), area.mix.len())?;
        for (item, weight) in area.mix.iter_mut().zip(weights) {
            item.weight = *weight;
        }
    }
    p.knobs().apply(&mut area)?;
    if let Some(f) = p.flip {
        area.flip = f;
    }
    if let Some(k) = p.keep_on_land {
        area.keep_on_land = k;
    }
    if p.roads.is_some() {
        area.roads = p.roads;
    }
    if p.water.is_some() {
        area.water = p.water;
    }
    if let Some(places) = p.places {
        area.off_places = places;
    }
    let fp = footprints(map, layer, packs, &area.mix)?;
    check_reach(&fp.radii, area.size[1], area.spacing_mu * map.effective_scale(layer, false))?;
    area.validate().map_err(|e| failed(&e))?;
    let clear = Clearance::of(fp.drawn, area.size, area.rotation);
    let asks = fp.asks(&area, map.effective_scale(layer, false), near_of(map, layer, &area));
    let stands::Near { stands, undrawn } = stands::near(map, packs, asks, meter)?;
    let ground = plan_ground(map, area.keep_on_land, &area.sources, Some(fill), None, &given, meter)?
        .rooms(Rooms::of(&area))
        .near(asks.near)
        .outlined(fp.outlined(&area))
        .build(map, clear, stands, cancel, meter)?;
    // Its instances: one walk of the map's objects.
    meter.charge(map.objects().len())?;
    let existing: BTreeMap<ObjectId, ObjectContent> = instances_counting(map, fill, index, &mut 0).into_iter().map(|(i, c)| (i, c.clone())).collect();
    if existing.len() > MAX_PLACED {
        return Err(ToolError::Failed(
            Message::new("Fill {fill} has {count} instances, more than one command derives again ({max}).")
                .with("fill", lit(fill.raw().to_string()))
                .with("count", lit(existing.len().to_string()))
                .with("max", lit(MAX_PLACED.to_string())),
        ));
    }
    reads.objects.extend(&ground.objects);
    reads.many.extend(&ground.many);
    reads.many.extend(existing.keys());
    reads.packs = fp.packs.clone();
    reads.stood = ground.stood;
    let notices = ground.notices.clone();
    let (settled, radii) = (settled_against(&area, &fp, &undrawn), fp.circles(&area));
    Ok(Resolved { reads, notices, work: AgainWork { fill, content, core, layer, area, radii, settled, names: fp.names, ground, existing } })
}

fn fill_area_source(content: &ObjectContent) -> Option<ObjectId> {
    match &content.payload {
        Payload::FillArea(a) => a.area_source(),
        _ => None,
    }
}

/// The objects among `ids` that a lock keeps as they are (D54): locked themselves, or in a locked
/// user layer, group or core layer. One walk of the layers, whatever their number.
pub(crate) fn locked_among(map: &Map, ids: &std::collections::BTreeSet<ObjectId>) -> std::collections::BTreeSet<ObjectId> {
    let mut out: std::collections::BTreeSet<ObjectId> = ids.iter().copied().filter(|&id| map.object(id).is_some_and(|o| o.locked())).collect();
    for core in map.layers() {
        for node in &core.nodes {
            if core.is_locked(node.id) {
                out.extend(node.objects().iter().copied().filter(|id| ids.contains(id)));
            }
        }
    }
    out
}

/// How a re-derivation treats a locked instance it would change or remove: a command refuses,
/// naming it; adapting holds it as it is, an obstacle like a pin (R5 AD1a, D54).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Locks {
    Refuse,
    Hold,
}

/// How an edit treats locked instances: "re-arrange now" (`scatter.rederive`) holds them as
/// adapting does (D117 (2)), so the two agree; an update of the fill's own settings refuses.
fn locks_for(recipe: &str) -> Locks {
    if recipe == REDERIVE { Locks::Hold } else { Locks::Refuse }
}

/// `tells` says that a person asked for it, who is told why it places few: nobody counts what keeps symbols off for a fill that adapts.
fn compute_again(cancel: &CancelToken, map: &Map, w: AgainWork, (locks, tells): (Locks, bool), budget: &ScatterBudget) -> Result<Again, ToolError> {
    if cancel.is_cancelled() {
        return Err(ToolError::Cancelled);
    }
    let marks = tells.then(|| sources::Marks::of(&w.ground, &w.area));
    let fresh = fantasymapcraft_scatter::fill_told(
        &as_scattered(map, w.layer, &w.area, &w.ground),
        &w.radii,
        (&mask(&w.ground), marks.as_ref().map(sources::Marks::told)),
        &map.meta().limits,
        budget,
        &fantasymapcraft_derive::InOrder,
    )
    .map_err(|e| failed(&e))?;
    let why = marks.map(|marks| sparse(map, &marks, &fresh)).unwrap_or_default();
    let locked = locked_among(map, &w.existing.keys().copied().collect());
    let had_colours = gives_colours(&w.content);
    let existing = w
        .existing
        .iter()
        .filter_map(|(&id, c)| match &c.payload {
            Payload::Instance { choice, xform, area: Some((_, slot)), placement } => {
                let mut placement = *placement;
                // Held: kept bit for bit, standing where it is as a pin does.
                placement.pinned |= locks == Locks::Hold && locked.contains(&id);
                // Recoloured by hand (SC5): kept as a symbol swapped by hand is, never removed.
                placement.variant |= coloured_by_hand(c, had_colours);
                Some(Existing { id, slot: *slot, choice: choice.clone(), xform: *xform, placement })
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    if cancel.is_cancelled() {
        return Err(ToolError::Cancelled);
    }
    let plan =
        fantasymapcraft_scatter::rederive(&fresh, &existing, Mu(w.area.spacing_mu * map.effective_scale(w.layer, false)), budget).map_err(|e| failed(&e))?;
    // What would stand (kept by hand, orphaned and held included) stays within what a fill can be
    // derived again with, so no edit leaves a fill that cannot be.
    let standing = w.existing.len().saturating_sub(plan.remove.len()).saturating_add(plan.create.len());
    if standing > MAX_PLACED {
        return Err(ToolError::Failed(
            Message::new(
                "Fill {fill} would hold {count} instances, with those kept by hand, more than a fill can hold and still be derived again ({max}): use a wider spacing, a lower density or a smaller area, or delete some instances first.",
            )
            .with("fill", lit(w.fill.raw().to_string()))
            .with("count", lit(standing.to_string()))
            .with("max", lit(MAX_PLACED.to_string())),
        ));
    }
    let mixes: BTreeMap<SlotKey, usize> = fresh.placed.iter().map(|p| (p.slot, p.mix)).collect();
    let held: Vec<ObjectId> = if locks == Locks::Hold { locked.iter().copied().collect() } else { Vec::new() };
    let colours = recoloured(&w.content, &w.area, &w.existing, &plan, &mixes, &held);
    // An instance the plan changes or removes must not be locked (D54). That its colours are by hand is no change to one.
    let repainted = colours.iter().filter(|(id, c)| w.existing.get(id).is_some_and(|old| old.style != c.style)).map(|(id, _)| id);
    for id in plan.update.iter().map(|(id, _)| id).chain(&plan.remove).chain(repainted) {
        if locked.contains(id) {
            object_lock(map, *id, "instance")?;
            return Err(ToolError::Failed(Message::new("Instance {id} is locked.").with("id", lit(id.raw().to_string()))));
        }
    }
    // Derived whole: settled, against these footprints (R5 AD1c). A fill switched off keeps what
    // it had; switching it on derives it whole again.
    let mut area = w.area;
    if area.adapts {
        area.settled = Some(w.settled);
    }
    Ok(Again {
        fill: w.fill,
        content: w.content,
        core: w.core,
        layer: w.layer,
        area,
        names: w.names,
        existing: w.existing,
        plan,
        report: fresh.report,
        why,
        locked: held,
        ground: w.ground,
        colours,
    })
}

/// What a spray needs once resolved.
struct SprayWork {
    core: CoreKind,
    layer: LayerId,
    spine: Vec<GridPoint>,
    spray: Spray,
    /// How far a symbol kept off where it fell may stand from there, in map units.
    aside: f64,
    radii: Vec<Mu>,
    names: Vec<String>,
    ground: Ground,
}

fn device(d: DeviceParam) -> fantasymapcraft_stroke::Device {
    match d {
        DeviceParam::Pen => fantasymapcraft_stroke::Device::Pen,
        DeviceParam::Mouse => fantasymapcraft_stroke::Device::Mouse,
        DeviceParam::Touch => fantasymapcraft_stroke::Device::Touch,
        DeviceParam::Synthetic => fantasymapcraft_stroke::Device::Synthetic,
    }
}

/// `s` as the Hand takes it, with `scale`.
fn sample(s: &SampleParam, t_ms: f64, scale: f64, d: DeviceParam) -> Sample {
    let tool = match d {
        DeviceParam::Mouse => Tool::Mouse,
        DeviceParam::Touch => Tool::Touch,
        DeviceParam::Pen | DeviceParam::Synthetic => Tool::Pen,
    };
    Sample { t_ms, x: s.x, y: s.y, scale, pressure: s.pressure, tilt: s.tilt.map(|[x, y]| Tilt { x, y }), twist: s.twist, tool }
}

/// The spray's path ([`hand_path`]).
fn spine(map: &Map, p: &SprayScatter) -> Result<Vec<GridPoint>, ToolError> {
    hand_path(map, p.device, &p.samples, p.default_scale)
}

/// A freehand stroke's path: its samples conditioned by the Hand with the device's defaults (the
/// same for every caller), its knots on the grid, repeats dropped. The spray's and the river
/// brush's (`crate::river::brush`).
pub(crate) fn hand_path(map: &Map, d: DeviceParam, samples: &[SampleParam], default_scale: Option<f64>) -> Result<Vec<GridPoint>, ToolError> {
    let device = device(d);
    let mut hand = fantasymapcraft_stroke::Hand::new(fantasymapcraft_stroke::DeviceDefaults::for_device(device), device)
        .map_err(|e| ToolError::from_explain(&e))?
        .with_limits(map.meta().limits);
    let scale = |s: &SampleParam| s.scale.or(default_scale).unwrap_or(1.0);
    let times = fantasymapcraft_engine::tools::brush::times(samples.iter().map(|s| (s.t_ms, [s.x, s.y], scale(s))));
    let samples: Vec<Sample> = samples.iter().zip(times).map(|(s, t_ms)| sample(s, t_ms, scale(s), d)).collect();
    let tail = hand.push(&samples).map_err(|e| ToolError::from_explain(&e))?;
    let mut points: Vec<GridPoint> = tail.final_knots.iter().chain(&hand.flush()).map(|k| GridPoint::new(k.x, k.y)).collect();
    points.dedup();
    Ok(points)
}

fn resolve_spray(tx: &Tx<'_>, map: &Map, p: &SprayScatter, seed: Seed) -> Result<Resolved<SprayWork>, ToolError> {
    let (packs, cancel) = (tx.packs(), tx.cancel());
    let (core, layer) = target(map, p.core.as_deref(), p.layer, PayloadKind::Instance)?;
    let mix = mix_of(map, tx.loaded(), &p.mix, seed, &[])?;
    let fp = footprints(map, layer, packs, &mix)?;
    let sources = given_sources(&p.avoid, &p.bound)?;
    for &s in &sources {
        check_given(map, s)?;
    }
    let size = p.size.map_or(Ok([SCALE_ONE, SCALE_ONE]), sizes)?;
    let share = p.density.unwrap_or(1.0);
    let (spacing, density) = p.spacing.map_or_else(|| fp.spread_along(size[1], share), |s| (s * map.effective_scale(layer, false), share));
    check_reach(&fp.radii, size[1], spacing)?;
    let rotation = p.rotation.map_or(Ok([0, 0]), rotations)?;
    let clear = Clearance::of(fp.drawn, size, rotation);
    let half_width = p.half_width.unwrap_or(spacing).min(MAX_SPACING_MU);
    // What it keeps off is read along the stroke alone.
    let spine = spine(map, p)?;
    let beside = (half_width * QUANTA_PER_MU as f64).ceil().clamp(0.0, 1e15) as i64;
    // One that would lie over a river, a road or the sea stands beside it, at most as far off as it is large.
    let aside = (2.0 * clear.side).max(clear.up + clear.down).min(MAX_SPACING_MU);
    let off = (aside * QUANTA_PER_MU as f64).ceil() as i64;
    let near = GridRect::bounding(spine.iter().copied()).map(|b| local::grown(b, beside.saturating_add(off).saturating_add(QUANTA_PER_MU)));
    // What it keeps off is swept by the outlines of its symbols themselves, so where one's anchor may stand is all there is to ask.
    let places = p.places.unwrap_or(false);
    let kept_off = stands::Off { sources: &sources, places, built: places && map.kind() == fantasymapcraft_doc::MapKind::City };
    let asks = stands::Asks { beyond: clear, ..fp.asks_of(kept_off, size, rotation, spacing, near) };
    let stands = stands::near(map, packs, asks, &mut Free)?.stands;
    // The line of a bank as it is drawn now: what the stroke places stays where it is in any look.
    let bank = sources::drawn_banks(tx.look().ok());
    let beside = local::Beside::new(&spine, beside.saturating_add(off).saturating_add(QUANTA_PER_MU));
    let close = beside.map(|near| sources::Close { near, by: [0, 1].map(|i| sources::sweep_by(&fp.outlines[i], size[1], rotation != [0, 0])) });
    let ground = plan_ground(map, sprays_on_land(p), &sources, None, Some(core).filter(|c| outdoors(c.id())), &sources, &mut Free)?
        .near(near)
        .close(close)
        .town_walls(map, &sources)?
        .rooms(Rooms { roads: Some(p.roads.unwrap_or(RoadRoom::Whole)), water: Some(p.water.unwrap_or(RoadRoom::Whole)), bank })
        .build(map, clear, stands, cancel, &mut Free)?;
    let spray = Spray {
        mix,
        spacing: Mu(spacing),
        half_width: Mu(half_width),
        density: density.min(1.0),
        size,
        rotation,
        flip: p.flip.unwrap_or(false),
        edge_falloff: p.edge_falloff.unwrap_or(0.0),
        keep_on_land: ground.land.is_some(),
        seed,
    };
    let packs = fp.packs.iter().copied().chain(bound_banks(bank)).collect();
    let reads = Reads { objects: ground.objects.clone(), many: ground.many.clone(), packs, stood: ground.stood };
    let notices = ground.notices.clone();
    Ok(Resolved { reads, notices, work: SprayWork { core, layer, spine, spray, aside, radii: vec![Mu(0.0); fp.radii.len()], names: fp.names, ground } })
}

fn compute_spray(tx: &Tx<'_>, map: &Map, w: SprayWork) -> Result<Sprayed, ToolError> {
    if tx.cancel().is_cancelled() {
        return Err(ToolError::Cancelled);
    }
    let aside = fantasymapcraft_scatter::Aside { by: Mu(w.aside), outlines: &w.ground.outlines, hulls: &w.ground.hulls };
    let s = fantasymapcraft_scatter::spray_aside(&w.spine, &w.spray, &w.radii, &mask(&w.ground), Some(aside), &map.meta().limits, &budget())
        .map_err(|e| failed(&e))?;
    Ok(Sprayed { core: w.core, layer: w.layer, names: w.names, mix: w.spray.mix, placed: s.placed, report: s.report })
}

// ---- requests, seeds and stamps ---------------------------------------------------------------

/// A request without its seed and stamp: what its digest is of.
fn request<T: Serialize + Clone>(recipe: &str, params: &T, strip: impl FnOnce(&mut T)) -> Result<[u8; 32], ToolError> {
    let mut p = params.clone();
    strip(&mut p);
    preview::request(recipe, &p)
}

fn fill_request(p: &FillScatter) -> Result<[u8; 32], ToolError> {
    request(FILL, p, |p| {
        p.seed = None;
        p.stamp = None;
    })
}

fn update_request(recipe: &str, p: &UpdateScatter) -> Result<[u8; 32], ToolError> {
    request(recipe, p, |p| {
        p.seed = None;
        p.stamp = None;
    })
}

fn spray_request(p: &SprayScatter) -> Result<[u8; 32], ToolError> {
    request(SPRAY, p, |p| {
        p.seed = None;
        p.stamp = None;
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Keep's first check: a stamp for other parameters is a bad parameter, before anything is read.
fn same_request(held: Option<&Stamp>, recipe: &str, request: &[u8; 32]) -> Result<(), ToolError> {
    match held {
        Some(h) if h.recipe != recipe || h.request != hex(request) => {
            Err(fantasymapcraft_engine::invalid!("stamp", "was made for other parameters: send the parameters it was previewed with, or preview again"))
        }
        _ => Ok(()),
    }
}

/// With a held stamp, what no longer resolves means the base changed: the preview resolved the
/// same request on the base it held. A cancellation stays one.
fn held<T>(stamp: Option<&Stamp>, r: Result<T, ToolError>) -> Result<T, ToolError> {
    match (stamp, r) {
        (Some(_), Err(ToolError::Cancelled)) => Err(ToolError::Cancelled),
        (Some(_), Err(_)) => Err(ToolError::BaseChanged),
        (_, r) => r,
    }
}

/// The seed of an edit: given, the stamp's, or `otherwise`.
fn seed(given: Option<u64>, stamp: Option<&Stamp>, otherwise: impl FnOnce() -> Result<Seed, ToolError>) -> Result<Seed, ToolError> {
    preview::seed_of(given, stamp)?.map_or_else(otherwise, Ok)
}

// ---- instances, digests and reports -----------------------------------------------------------

/// One instance as a digest and a preview read it: its slot (none for a sprayed one), symbol,
/// transform and overrides.
fn encode(slot: Option<SlotKey>, choice: &SymbolChoice, x: &Xform, p: PlacementOverrides) -> Vec<u8> {
    let mut b = Vec::with_capacity(96);
    match slot {
        Some(s) => {
            b.push(1);
            b.extend(s.cell[0].to_le_bytes());
            b.extend(s.cell[1].to_le_bytes());
            b.extend(s.ordinal.to_le_bytes());
        }
        None => b.push(0),
    }
    let text = |b: &mut Vec<u8>, s: &str| {
        b.extend((s.len() as u64).to_le_bytes());
        b.extend(s.as_bytes());
    };
    match choice {
        SymbolChoice::Slot { slot, variant_seed } => {
            b.push(0);
            text(&mut b, slot.as_str());
            b.extend(variant_seed.0.to_le_bytes());
        }
        SymbolChoice::Pinned { pack, symbol } => {
            b.push(1);
            text(&mut b, pack.id.as_str());
            b.extend(pack.version.to_le_bytes());
            b.extend(pack.content_hash);
            text(&mut b, symbol.as_str());
        }
    }
    b.extend(x.x.to_le_bytes());
    b.extend(x.y.to_le_bytes());
    b.extend(x.rotation.to_le_bytes());
    b.extend(x.scale.to_le_bytes());
    b.extend([u8::from(x.flip), u8::from(p.pinned), u8::from(p.tombstone), u8::from(p.moved), u8::from(p.scaled), u8::from(p.variant)]);
    b
}

/// The digest of a set of instances, whatever their order.
fn digest(mut encoded: Vec<Vec<u8>>) -> String {
    encoded.sort_unstable();
    let mut h = Hasher::new_derive_key(b"FantasyMapCraft 2026-11-27 scatter instances digest.");
    h.update(&(encoded.len() as u64).to_le_bytes());
    for e in &encoded {
        h.update(&(e.len() as u64).to_le_bytes()).update(e);
    }
    hex(&h.finalize())
}

/// The digest of the instances `ids` hold in `map` (as committed).
fn digest_of(map: &Map, ids: impl Iterator<Item = ObjectId>) -> String {
    digest(
        ids.filter_map(|id| match map.object(id).map(|o| o.payload()) {
            Some(Payload::Instance { choice, xform, area, placement }) => Some(encode(area.map(|(_, s)| s), choice, xform, *placement)),
            _ => None,
        })
        .collect(),
    )
}

fn choice_json(c: &SymbolChoice) -> Value {
    match c {
        SymbolChoice::Slot { slot, variant_seed } => json!({ "slot": slot.as_str(), "variant_seed": variant_seed.0 }),
        SymbolChoice::Pinned { pack, symbol } => json!({ "item": symbol.as_str(), "pack": pack.id.as_str() }),
    }
}

fn instance_json(id: Option<ObjectId>, slot: Option<SlotKey>, c: &SymbolChoice, x: &Xform, p: PlacementOverrides) -> Value {
    let (mx, my) = x.point().to_mu();
    json!({
        "id": id.map(ObjectId::raw),
        "slot": slot.map(|s| json!([s.cell[0], s.cell[1], s.ordinal])),
        "symbol": choice_json(c),
        "x": mx.0, "y": my.0,
        "rotation": f64::from(x.rotation) * 360.0 / f64::from(ROTATION_STEPS),
        "scale": f64::from(x.scale) / f64::from(SCALE_ONE),
        "flip": x.flip,
        "tombstone": p.tombstone,
    })
}

/// `why` gives what keeps symbols from its places, where they are few.
fn report_json(r: &Report, why: &sources::Sparse) -> Value {
    let mut out =
        json!({ "candidates": r.candidates, "outside": r.outside, "masked": r.masked, "crowded": r.crowded, "thinned": r.thinned, "placed": r.placed });
    if !why.stopped.is_empty() {
        out["tried"] = json!(why.tried);
        out["kept_off"] = why.stopped.iter().map(|(stop, n)| json!({ "by": stop.id(), "places": n })).collect();
    }
    out
}

/// The symbol `placed` of `mix`, in its item's colours.
fn content_of(name: &str, placed: &Placed, mix: &[MixItem], area: Option<ObjectId>) -> ObjectContent {
    let style = mix.get(placed.mix).map(|m| m.style.clone()).unwrap_or_default();
    let content = ObjectContent::new(
        name,
        Payload::Instance {
            choice: placed.choice.clone(),
            xform: placed.xform,
            area: area.map(|a| (a, placed.slot)),
            placement: PlacementOverrides::default(),
        },
    );
    ObjectContent { style, ..content }
}

fn name_of<'a>(names: &'a [String], placed: &Placed) -> &'a str {
    names.get(placed.mix).map_or("Symbol", String::as_str)
}

/// What a re-derivation would leave standing: each instance with its id (none for a new one).
fn standing(a: &Again) -> Vec<Standing> {
    let mut out = Vec::new();
    let updated: BTreeMap<ObjectId, &Placed> = a.plan.update.iter().map(|(id, p)| (*id, p)).collect();
    for (&id, c) in &a.existing {
        if a.plan.remove.contains(&id) {
            continue;
        }
        if let Payload::Instance { choice, xform, area, placement } = &c.payload {
            match updated.get(&id) {
                Some(p) => out.push((Some(id), Some(p.slot), p.choice.clone(), p.xform, *placement)),
                None => out.push((Some(id), area.map(|(_, s)| s), choice.clone(), *xform, *placement)),
            }
        }
    }
    out.extend(a.plan.create.iter().map(|p| (None, Some(p.slot), p.choice.clone(), p.xform, PlacementOverrides::default())));
    out
}

/// What a re-derivation did, `r` having been said while it was resolved: its report, and what to say, why it places few first.
fn again_said(a: &Again, r: Vec<Message>) -> (Value, Vec<Message>) {
    let value = again_json(a, &a.why);
    let mut out = a.why.notices.clone();
    out.extend(r);
    out.extend(again_notices(a));
    (value, out)
}

fn again_json(a: &Again, why: &sources::Sparse) -> Value {
    let ids = |v: &[ObjectId]| v.iter().map(|i| i.raw()).collect::<Vec<_>>();
    let mut v = json!({
        "fill": a.fill.raw(),
        "kept": a.plan.keep.len(), "updated": a.plan.update.len(), "created": a.plan.create.len(), "removed": ids(&a.plan.remove),
        "orphaned": ids(&a.plan.orphaned), "held": ids(&a.plan.held), "duplicates": ids(&a.plan.duplicates), "blocked": a.plan.blocked,
        "report": report_json(&a.report, why),
    });
    // Instances a lock holds as they are, said when there are some (D54).
    if !a.locked.is_empty() {
        v["locked"] = json!(ids(&a.locked));
    }
    v
}

/// What a re-derivation keeps that the user should hear of (rule 15).
fn again_notices(a: &Again) -> Vec<Message> {
    let list = |v: &[ObjectId]| v.iter().map(|i| i.raw().to_string()).collect::<Vec<_>>().join(", ");
    let mut out = Vec::new();
    let by_hand: Vec<ObjectId> = a.plan.orphaned.iter().copied().filter(|i| !a.locked.contains(i)).collect();
    if !by_hand.is_empty() {
        out.push(
            Message::new("Instances {ids} were changed by hand and are kept, although the fill no longer places a symbol there.")
                .with("ids", lit(list(&by_hand))),
        );
    }
    if !a.locked.is_empty() {
        out.push(Message::new("Instances {ids} are locked, so they were kept as they are.").with("ids", lit(list(&a.locked))));
    }
    if !a.plan.held.is_empty() {
        out.push(
            Message::new(
                "Instances {ids} were changed by hand and are kept where they were, because another symbol kept by hand stands too close to their new place.",
            )
            .with("ids", lit(list(&a.plan.held))),
        );
    }
    // Said when the mix's colours change, and only then.
    let colours = |c: &ObjectContent| match &c.payload {
        Payload::FillArea(area) => area.mix.iter().map(|m| m.style.clone()).collect::<Vec<_>>(),
        _ => Vec::new(),
    };
    if colours(&a.content) != a.area.mix.iter().map(|m| m.style.clone()).collect::<Vec<_>>() {
        let (gone, had) = (a.plan.remove.iter().collect::<std::collections::BTreeSet<_>>(), gives_colours(&a.content));
        let kept = a.existing.iter().filter(|(id, c)| !gone.contains(id) && kept_coloured(c, had)).count();
        if kept > 0 {
            out.push(Message::plural(
                "{n} symbol coloured by hand keeps its own colours.",
                "{n} symbols coloured by hand keep their own colours.",
                u64::try_from(kept).unwrap_or(u64::MAX),
            ));
        }
    }
    if !a.plan.duplicates.is_empty() {
        out.push(Message::new("Instances {ids} shared a slot with another instance of the fill.").with("ids", lit(list(&a.plan.duplicates))));
    }
    out
}

// ---- the commands ------------------------------------------------------------------------------

fn fill(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<FillScatter>(params)?;
    let request = fill_request(&p)?;
    let p = FillScatter { core: Some(core_given(tx, p.core.as_deref(), p.layer, &p.mix)?), ..p };
    let stamp = p.stamp.as_ref();
    same_request(stamp, FILL, &request)?;
    let (is, map) = maps_for(tx, p.core.as_deref())?;
    let seed = seed(p.seed, stamp, || tx.transaction_seed())?;
    let r = held(stamp, resolve_fill(tx, &map, &painted_fill(tx, &p)?, seed))?;
    if let Some(h) = stamp {
        preview::keep(h, &r.reads.stamp(&is, tx.packs(), FILL, request, seed)?)?;
    }
    let (fill, ids, made) = stage_fill(tx, &map, r.work)?;
    crate::take::list_packs(tx, packs_named(&p.mix))?;
    let digest = digest_of(tx.map()?, ids.iter().copied());
    tx.report_id("object", fill)?;
    tx.report_seed(seed)?;
    let mut outcome = Outcome::value(json!({ "fill": fill.raw(), "placed": ids.len(), "report": report_json(&made.report, &made.sparse), "digest": digest }));
    outcome.notices.extend(made.sparse.notices);
    outcome.notices.extend(r.notices);
    Ok(outcome)
}

/// Computes a new fill and stages it: the fill, its instances back to front, and what was computed.
fn stage_fill(tx: &mut Tx<'_>, map: &Map, work: FillWork) -> Result<(ObjectId, Vec<ObjectId>, NewFill), ToolError> {
    let made = compute_fill(tx, map, work)?;
    let (fill, ids, patches) = fill_patches(&made, &mut || tx.allocate())?;
    tx.apply_all(patches)?;
    adapt::refuse_cycle(tx.map()?, fill)?;
    Ok((fill, ids, made))
}

/// A fill another command laid.
pub(crate) struct Laid {
    pub fill: ObjectId,
    /// The symbols it placed.
    pub placed: usize,
    pub notices: Vec<Message>,
}

/// Lays the fill `p` asks for with `seed`, as [`fill`] does, for a command that makes several
/// things in one step.
pub(crate) fn lay(tx: &mut Tx<'_>, p: &FillScatter, seed: Seed) -> Result<Laid, ToolError> {
    p.check()?;
    let map = tx.map()?.clone();
    let r = resolve_fill(tx, &map, &painted_fill(tx, p)?, seed)?;
    let (fill, ids, _) = stage_fill(tx, &map, r.work)?;
    Ok(Laid { fill, placed: ids.len(), notices: r.notices })
}

/// A new fill's patches, its ids taken from `next`: the fill, then its instances back to front.
fn fill_patches(made: &NewFill, next: &mut dyn FnMut() -> Result<ObjectId, ToolError>) -> Result<(ObjectId, Vec<ObjectId>, Vec<Patch>), ToolError> {
    let fill = next()?;
    let mut patches = Vec::with_capacity(made.placed.len() + 1);
    patches.push(Patch::ObjectInsert {
        core: made.core,
        layer: Some(made.layer),
        id: fill,
        content: ObjectContent::new(made.name.clone(), Payload::FillArea(made.area.clone())),
    });
    let mut ids = Vec::with_capacity(made.placed.len());
    for placed in &made.placed {
        let object = next()?;
        patches.push(Patch::ObjectInsert {
            core: made.core,
            layer: Some(made.layer),
            id: object,
            content: content_of(name_of(&made.names, placed), placed, &made.area.mix, Some(fill)),
        });
        ids.push(object);
    }
    Ok((fill, ids, patches))
}

/// A spray's patches, its instances' ids taken from `next`.
fn spray_patches(s: &Sprayed, next: &mut dyn FnMut() -> Result<ObjectId, ToolError>) -> Result<(Vec<ObjectId>, Vec<Patch>), ToolError> {
    let mut ids = Vec::with_capacity(s.placed.len());
    let mut patches = Vec::with_capacity(s.placed.len());
    for placed in &s.placed {
        let object = next()?;
        patches.push(Patch::ObjectInsert {
            core: s.core,
            layer: Some(s.layer),
            id: object,
            content: content_of(name_of(&s.names, placed), placed, &s.mix, None),
        });
        ids.push(object);
    }
    Ok((ids, patches))
}

/// What a preview's edit would re-arrange as it commits (R5 AD1a): its patches (`make`, given
/// ids past every id `map` uses) laid on a copy of `map`, and the adapting fills' step run on them
/// as the commit runs it ([`adapt::rearranged`]).
fn rearranged(
    tx: &Tx<'_>,
    map: &Map,
    make: impl FnOnce(&mut dyn FnMut() -> Result<ObjectId, ToolError>) -> Result<Vec<Patch>, ToolError>,
) -> Result<(Value, Vec<Message>), ToolError> {
    use crate::world::Stager;
    let mut scratch = adapt::Scratch::new(map, tx.cancel(), tx.packs());
    let patches = make(&mut || scratch.allocate())?;
    if !adapt::any(map, &patches) {
        return Ok((json!({}), Vec::new()));
    }
    scratch.apply_all(patches)?;
    adapt::rearranged(tx, map, scratch)
}

/// `value` with what `rearranged` gave laid in.
pub(crate) fn with_rearranged(mut value: Value, (step, _): &(Value, Vec<Message>)) -> Value {
    if let (Value::Object(v), Value::Object(s)) = (&mut value, step) {
        v.extend(s.clone());
    }
    value
}

/// `scatter.update` and `scatter.rederive`: both derive a fill again, the second with no change.
fn again(tx: &mut Tx<'_>, recipe: &str, p: &UpdateScatter) -> Result<Outcome, ToolError> {
    if let Some(visible) = p.visible
        && *p == (UpdateScatter { fill: p.fill, visible: Some(visible), ..UpdateScatter::default() })
    {
        let (fill, mut content, mut area, _, _) = fill_of(tx.map()?, p.fill)?;
        area.hidden = !visible;
        content.payload = Payload::FillArea(area);
        tx.apply(Patch::ObjectReplace { id: fill, content })?;
        return Ok(Outcome::value(json!({ "fill": p.fill, "visible": visible })));
    }
    let request = update_request(recipe, p)?;
    let stamp = p.stamp.as_ref();
    same_request(stamp, recipe, &request)?;
    let map = tx.map()?.clone();
    let given = again_seed(p)?;
    let r = held(stamp, resolve_again(&map, tx.loaded(), &painted_update(tx, p)?, given, tx.cancel(), &mut Free))?;
    let seed = r.work.area.seed;
    if let Some(h) = stamp {
        preview::keep(h, &r.reads.stamp(&map, tx.packs(), recipe, request, seed)?)?;
    }
    let a = compute_again(tx.cancel(), &map, r.work, (locks_for(recipe), true), &budget())?;
    for p in again_patches(&a, true, &mut || tx.allocate())? {
        tx.apply(p)?;
    }
    adapt::refuse_cycle(tx.map()?, a.fill)?;
    let digest = digest_of(tx.map()?, instances_of(tx.map()?, a.fill).into_iter().map(|(i, _)| i));
    tx.report_seed(seed)?;
    let (mut value, notices) = again_said(&a, r.notices);
    value["digest"] = json!(digest);
    let mut outcome = Outcome::value(value);
    outcome.notices = notices;
    Ok(outcome)
}

/// The patches of re-derivation `a`, new instances taking ids from `next`: the fill (always when
/// `fill`, else only when it changed), then the instances updated, removed and created.
fn again_patches(a: &Again, fill: bool, next: &mut dyn FnMut() -> Result<ObjectId, ToolError>) -> Result<Vec<Patch>, ToolError> {
    let mut out = Vec::with_capacity(1 + a.plan.update.len() + a.plan.remove.len() + a.plan.create.len());
    if fill || !matches!(&a.content.payload, Payload::FillArea(old) if *old == a.area) {
        out.push(Patch::ObjectReplace { id: a.fill, content: ObjectContent { payload: Payload::FillArea(a.area.clone()), ..a.content.clone() } });
    }
    let had_colours = gives_colours(&a.content);
    for (id, placed) in &a.plan.update {
        let Some(old) = a.existing.get(id) else { continue };
        let mut placement = match &old.payload {
            Payload::Instance { placement, .. } => *placement,
            _ => PlacementOverrides::default(),
        };
        let mut style = old.style.clone();
        if let Some(c) = a.colours.get(id) {
            (style, placement.coloured) = (c.style.clone(), c.by_hand);
        }
        let payload = Payload::Instance { choice: placed.choice.clone(), xform: placed.xform, area: Some((a.fill, placed.slot)), placement };
        // A symbol the fill changed takes its mix item's name; one chosen or recoloured by hand
        // (SC5, kept as a swapped one is) keeps its own.
        let name = if placement.variant || coloured_by_hand(old, had_colours) { old.name.clone() } else { name_of(&a.names, placed).to_owned() };
        out.push(Patch::ObjectReplace { id: *id, content: ObjectContent { name, payload, style, ..old.clone() } });
    }
    let updated: std::collections::BTreeSet<&ObjectId> = a.plan.update.iter().map(|(id, _)| id).collect();
    for (id, c) in a.colours.iter().filter(|(id, _)| !updated.contains(id)) {
        let Some(mut content) = a.existing.get(id).cloned() else { continue };
        if let Payload::Instance { placement, .. } = &mut content.payload {
            placement.coloured = c.by_hand;
        }
        content.style = c.style.clone();
        out.push(Patch::ObjectReplace { id: *id, content });
    }
    for &id in &a.plan.remove {
        out.push(Patch::ObjectRemove { id });
    }
    for placed in &a.plan.create {
        let object = next()?;
        out.push(Patch::ObjectInsert {
            core: a.core,
            layer: Some(a.layer),
            id: object,
            content: content_of(name_of(&a.names, placed), placed, &a.area.mix, Some(a.fill)),
        });
    }
    Ok(out)
}

fn update(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<UpdateScatter>(params)?;
    let outcome = again(tx, UPDATE, &p)?;
    crate::take::list_packs(tx, packs_named(p.mix.as_deref().unwrap_or_default()))?;
    Ok(outcome)
}

fn rederive(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<RederiveScatter>(params)?;
    again(tx, REDERIVE, &UpdateScatter { fill: p.fill, stamp: p.stamp, ..UpdateScatter::default() })
}

fn spray(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<SprayScatter>(params)?;
    let request = spray_request(&p)?;
    let p = SprayScatter { core: Some(core_given(tx, p.core.as_deref(), p.layer, &p.mix)?), ..p };
    let stamp = p.stamp.as_ref();
    same_request(stamp, SPRAY, &request)?;
    let (is, map) = maps_for(tx, p.core.as_deref())?;
    let seed = seed(p.seed, stamp, || tx.transaction_seed())?;
    let r = held(stamp, resolve_spray(tx, &map, &painted_spray(tx, &p)?, seed))?;
    if let Some(h) = stamp {
        preview::keep(h, &r.reads.stamp(&is, tx.packs(), SPRAY, request, seed)?)?;
    }
    let s = compute_spray(tx, &map, r.work)?;
    let (ids, mut patches) = spray_patches(&s, &mut || tx.allocate())?;
    let mut unpainted = 0;
    if let Some(colour) = crate::symbol::main_colour_param(p.colour.as_deref())? {
        let mut work = fantasymapcraft_derive::Work::new(
            fantasymapcraft_derive::Budget::new(fantasymapcraft_engine::dependents::WORK_ALLOWANCE).map_err(|e| ToolError::from_explain(&e))?,
            tx.cancel(),
            tx.progress(),
        );
        for patch in &mut patches {
            if let Patch::ObjectInsert { content, .. } = patch
                && let Payload::Instance { choice, .. } = &content.payload
            {
                match crate::symbol::main_colour(tx, choice, colour, &mut work)? {
                    // One whose place in the mix gave it a main colour is left as that made it: a shaded side of another
                    // colour is none of its own.
                    Some(main) if main.colours.iter().any(|m| m.rgba == colour && content.style.colours.iter().any(|c| c.role == m.role)) => {}
                    // Beside the other colours its place in the mix gave it, which win where both name a role.
                    Some(main) => {
                        let own = std::mem::take(&mut content.style).colours;
                        content.style = own.into_iter().try_fold(main, |s, c| s.with_colour(c.role, c.rgba)).map_err(|e| ToolError::from_explain(&e))?;
                    }
                    None => unpainted += 1,
                }
            }
        }
    }
    tx.apply_all(patches)?;
    let digest = digest_of(tx.map()?, ids.iter().copied());
    tx.report_seed(seed)?;
    let mut outcome = Outcome::value(
        json!({ "instances": ids.iter().map(|i| i.raw()).collect::<Vec<_>>(), "report": report_json(&s.report, &sources::Sparse::default()), "digest": digest }),
    );
    outcome.notices.extend(r.notices);
    outcome.notices.extend(none_fits(&s));
    if unpainted > 0 {
        outcome.notices.push(crate::symbol::unpainted(unpainted));
    }
    Ok(outcome)
}

/// Why a spray placed nothing, where what it keeps off is the reason (rule 15).
fn none_fits(s: &Sprayed) -> Option<Message> {
    (s.placed.is_empty() && s.report.masked > 0).then(|| {
        Message::new("Nothing was placed: beside the water, roads and other things the stroke keeps off there is no room for symbols of this size. Make them smaller, or spray farther away.")
    })
}

fn preview_run(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<PreviewScatter>(params)?;
    // Worked out as the edit itself would, which has its request's digest from what was asked.
    let given = |core: &Option<String>, layer, mix: &[MixParam]| core_given(tx, core.as_deref(), layer, mix);
    let core = match (&p.fill, &p.spray) {
        (Some(f), _) => Some(given(&f.core, f.layer, &f.mix)?),
        (None, Some(s)) => Some(given(&s.core, s.layer, &s.mix)?),
        (None, None) => None,
    };
    let (is, map) = maps_for(tx, core.as_deref())?;
    let default = |request: &[u8; 32]| preview::default_seed(map.meta().seed, request);
    let (value, notices) = if let Some(f) = &p.fill {
        let request = fill_request(f)?;
        let seed = f.seed.map_or_else(|| default(&request), Seed);
        let r = resolve_fill(tx, &map, &FillScatter { core: core.clone(), ..painted_fill(tx, f)? }, seed)?;
        let stamp = r.reads.stamp(&is, tx.packs(), FILL, request, seed)?;
        let made = compute_fill(tx, &map, r.work)?;
        let items: Vec<_> = made.placed.iter().map(|q| (None, Some(q.slot), q.choice.clone(), q.xform, PlacementOverrides::default())).collect();
        let step = rearranged(tx, &map, |next| fill_patches(&made, next).map(|(_, _, p)| p))?;
        let value = with_rearranged(json!({ "placed": made.placed.len(), "report": report_json(&made.report, &made.sparse) }), &step);
        let mut notices = made.sparse.notices;
        notices.extend(r.notices);
        notices.extend(step.1);
        (shown(FILL, seed, stamp, value, &items, p.instances), notices)
    } else if let Some(s) = &p.spray {
        let request = spray_request(s)?;
        let seed = s.seed.map_or_else(|| default(&request), Seed);
        let r = resolve_spray(tx, &map, &SprayScatter { core: core.clone(), ..painted_spray(tx, s)? }, seed)?;
        let stamp = r.reads.stamp(&is, tx.packs(), SPRAY, request, seed)?;
        let made = compute_spray(tx, &map, r.work)?;
        let items: Vec<_> = made.placed.iter().map(|q| (None, None, q.choice.clone(), q.xform, PlacementOverrides::default())).collect();
        let step = rearranged(tx, &map, |next| spray_patches(&made, next).map(|(_, p)| p))?;
        let value = with_rearranged(json!({ "placed": made.placed.len(), "report": report_json(&made.report, &sources::Sparse::default()) }), &step);
        let mut notices = r.notices;
        notices.extend(none_fits(&made));
        notices.extend(step.1);
        (shown(SPRAY, seed, stamp, value, &items, p.instances), notices)
    } else {
        let (recipe, u) = match (&p.update, &p.rederive) {
            (Some(u), _) => (UPDATE, u.clone()),
            (None, Some(r)) => (REDERIVE, UpdateScatter { fill: r.fill, ..UpdateScatter::default() }),
            (None, None) => return Err(fantasymapcraft_engine::invalid!("fill", "`update`, `rederive` or `spray` must be given, exactly one")),
        };
        let request = update_request(recipe, &u)?;
        let r = resolve_again(&map, tx.loaded(), &painted_update(tx, &u)?, again_seed(&u)?, tx.cancel(), &mut Free)?;
        let seed = r.work.area.seed;
        let stamp = r.reads.stamp(&map, tx.packs(), recipe, request, seed)?;
        let a = compute_again(tx.cancel(), &map, r.work, (locks_for(recipe), true), &budget())?;
        let (value, mut notices) = again_said(&a, r.notices);
        let step = rearranged(tx, &map, |next| again_patches(&a, true, next))?;
        notices.extend(step.1.iter().cloned());
        (shown(recipe, seed, stamp, with_rearranged(value, &step), &standing(&a), p.instances), notices)
    };
    let mut outcome = Outcome::value(value);
    outcome.notices.push(Message::new("This preview has no image of the symbols yet: it lists what the edit would place, keep and remove."));
    outcome.notices.extend(notices);
    Ok(outcome)
}

type Standing = (Option<ObjectId>, Option<SlotKey>, SymbolChoice, Xform, PlacementOverrides);

/// A preview's result: what the edit would do, the digest of the instances that would stand,
/// their list when asked for, and the stamp.
fn shown(recipe: &str, seed: Seed, stamp: Stamp, mut value: Value, items: &[Standing], list: bool) -> Value {
    value["seed"] = json!(seed.0);
    value["recipe"] = json!({ "id": recipe, "version": RECIPE_VERSION });
    value["digest"] = json!(digest(items.iter().map(|(_, s, c, x, p)| encode(*s, c, x, *p)).collect()));
    value["stamp"] = json!(stamp);
    if list {
        value["instances"] = Value::Array(items.iter().map(|(i, s, c, x, p)| instance_json(*i, *s, c, x, *p)).collect());
    }
    value
}

// ---- what each command reads and writes -------------------------------------------------------

/// The keys a fill or spray reads besides its target: the objects and core layers of its area
/// object, its sources and, kept on land, the land and water layers.
fn source_keys(map: &Map, (keep_on_land, places): (bool, bool), sources: &[FillSource], object: Option<ObjectId>) -> Keys {
    let mut keys = Keys::NONE;
    let object_key = |keys: &mut Keys, id: ObjectId| {
        keys.insert(Key::Object(id));
        if let Some(c) = fantasymapcraft_engine::tx::core_of_object(map, id) {
            keys.insert(Key::Core(c));
        }
    };
    // With the rivers a river is drawn by.
    let read = |keys: &mut Keys, id: ObjectId| {
        object_key(keys, id);
        crate::joins::laid_out_by(map, id).into_iter().for_each(|id| object_key(keys, id));
    };
    let core_keys = |keys: &mut Keys, core: CoreKind| {
        keys.insert(Key::Core(core));
        for id in map.layer(core).into_iter().flat_map(|c| c.nodes.iter().flat_map(|n| n.objects().iter())) {
            keys.insert(Key::Object(*id));
            crate::joins::laid_out_by(map, *id).into_iter().for_each(|id| object_key(keys, id));
        }
    };
    if keep_on_land {
        let closed = if map.kind() == fantasymapcraft_doc::MapKind::Battle { &open::CORES[..] } else { &[] };
        for core in [land_core(map.kind()), water_core(map.kind())].into_iter().flatten().chain(closed.iter().copied()) {
            core_keys(&mut keys, core);
        }
    }
    if places {
        for core in stands::PLACES.into_iter().chain([stands::NAMES]).filter(|&c| map.layer(c).is_some()) {
            core_keys(&mut keys, core);
        }
        // How large its names are drawn.
        keys.insert(Key::Settings);
    }
    for s in sources {
        match s.of {
            SourceRef::Object(id) => read(&mut keys, id),
            SourceRef::Core(core) => core_keys(&mut keys, core),
            // Its core layer, whole: the layer's subtree is part of it.
            SourceRef::Layer(layer) => {
                if let Some(core) = fantasymapcraft_engine::tx::core_of_node(map, layer) {
                    core_keys(&mut keys, core);
                }
            }
        }
    }
    if let Some(o) = object {
        read(&mut keys, o);
    }
    keys
}

/// The ids a command reserves at admission: one per instance it may place (a command whose
/// parameters do not parse reserves none; it is refused when it runs).
fn ids_for(placed: usize) -> u32 {
    u32::try_from(placed).unwrap_or(u32::MAX)
}

/// Reads `reads` (with `writes`) and writes `writes`, reserving `placed` ids.
fn deps_of(mut reads: Keys, writes: Keys, placed: usize) -> ReadWriteSet {
    reads.extend(&writes);
    ReadWriteSet { reads, writes, ids: ids_for(placed) }
}

/// [`deps_of`] for an edit that may be sent with a stamp: a Keep commits with the fills it
/// re-arranges, which read anywhere in the map, so it reads the whole map and is staged again
/// (and its stamp checked again) whenever an edit before it changes anything (R5 AD1a).
fn stamped_deps(stamp: bool, reads: Keys, writes: Keys, placed: usize) -> ReadWriteSet {
    deps_of(if stamp { Keys::whole_map() } else { reads }, writes, placed)
}

/// The core layer a fill or a spray of `mix` goes into: as given, that `layer` is in where it is one such symbols go to, or theirs
/// ([`core_of_mix`]).
fn core_given(tx: &Tx<'_>, core: Option<&str>, layer: Option<u64>, mix: &[MixParam]) -> Result<String, ToolError> {
    if let Some(core) = core {
        return Ok(core.to_owned());
    }
    let map = tx.map()?;
    if map.kind() != fantasymapcraft_doc::MapKind::Battle {
        return Ok(default_core(map.kind()).id().to_owned());
    }
    if let Some(of) = layer.and_then(ObjectId::from_raw).and_then(|l| fantasymapcraft_engine::tx::core_of_node(map, LayerId(l))) {
        return Ok(of.id().to_owned());
    }
    let slots = mix.iter().map(|m| {
        Ok(match pick(m.slot.as_deref(), m.item.as_deref(), m.pack.as_deref())? {
            Some(Pick::Slot(slot, _)) => slot.as_str().to_owned(),
            Some(Pick::Item(item, pack)) => {
                let (pack, symbol) = find_item(map, tx.loaded(), &item, pack.as_ref(), Mode::Battle)?;
                pack.map_slot(symbol).as_str().to_owned()
            }
            None => String::new(),
        })
    });
    let slots = slots.collect::<Result<Vec<String>, ToolError>>()?;
    Ok(core_of_mix(map.kind(), slots.iter().map(String::as_str)).id().to_owned())
}

/// The core layers a new fill or spray may go into, before the packs are asked: one, but on a Battle map where an item or a layer says it.
fn may_go(map: &Map, core: Option<&str>, layer: Option<u64>, mix: &[MixParam]) -> Vec<CoreKind> {
    if let Some(core) = core {
        return core_kind(core).into_iter().collect();
    }
    let layer = layer.and_then(ObjectId::from_raw).and_then(|l| fantasymapcraft_engine::tx::core_of_node(map, LayerId(l)));
    match (map.kind(), layer) {
        (fantasymapcraft_doc::MapKind::Battle, Some(core)) => vec![core],
        (fantasymapcraft_doc::MapKind::Battle, None) if mix.iter().any(|m| m.slot.is_none()) => {
            vec![CoreKind::BattleProps, CoreKind::BattleTrees, CoreKind::BattleTerrain]
        }
        (kind, _) => vec![core_of_mix(kind, mix.iter().filter_map(|m| m.slot.as_deref()))],
    }
}

/// What an edit into one of `cores` does, `set` being what it does beside: it writes the layer, with an id for one that comes when it is needed.
fn into_cores(mut set: ReadWriteSet, cores: &[CoreKind]) -> ReadWriteSet {
    set.ids = set.ids.saturating_add(cores.iter().map(|&c| fantasymapcraft_engine::tx::core_ids(c)).max().unwrap_or(0));
    set
}

/// The map as it is, which a stamp is of, and the one a fill or a spray into `core` is worked out on ([`Tx::map_with`]): where that layer
/// comes with it, a preview knows no id for it, so nothing kept may hang on one.
fn maps_for(tx: &mut Tx<'_>, core: Option<&str>) -> Result<(Map, Map), ToolError> {
    let is = tx.map()?.clone();
    let on = core.and_then(|c| core_kind(c).ok()).map(|core| tx.map_with(core)).transpose()?;
    Ok((is.clone(), on.unwrap_or(is)))
}

/// The packs the kinds of `mix` are asked of by name.
pub(crate) fn packs_named(mix: &[MixParam]) -> impl Iterator<Item = &str> {
    mix.iter().filter_map(|m| m.pack.as_deref())
}

fn fill_deps(p: &Value, map: Option<&Map>) -> ReadWriteSet {
    let (Ok(p), Some(map)) = (parse_params::<FillScatter>(p), map) else { return ReadWriteSet::default() };
    let cores = may_go(map, p.core.as_deref(), p.layer, &p.mix);
    let mut reads = Keys::NONE;
    for core in &cores {
        let (keep_on_land, avoid, bound) = fill_sources(map, &FillScatter { core: Some(core.id().to_owned()), ..p.clone() });
        let sources = given_sources(&avoid, &bound).unwrap_or_default();
        reads.extend(&source_keys(map, (keep_on_land, fill_places(map, &p)), &sources, p.object.and_then(ObjectId::from_raw)));
    }
    // The look, which draws the banks it keeps off.
    reads.insert(Key::Settings);
    // The fill's id and one for each instance it may place.
    let set = into_cores(stamped_deps(p.stamp.is_some(), reads, Keys::of(cores.iter().map(|&c| Key::Core(c))), MAX_PLACED + 1), &cores);
    crate::take::naming(set, Some(map), packs_named(&p.mix))
}

/// What deriving fill `raw` again reads (its area object and sources, stored and given) and
/// writes (the fill, its instances and the core layers they are in).
fn again_keys(map: &Map, raw: u64, given: &[FillSource], object: Option<ObjectId>, (keep_on_land, places): (Option<bool>, Option<bool>)) -> (Keys, Keys) {
    let Some(fill) = ObjectId::from_raw(raw) else { return (Keys::NONE, Keys::NONE) };
    let Some(Payload::FillArea(area)) = map.object(fill).map(|o| o.payload()) else { return (Keys::NONE, Keys::of([Key::Object(fill)])) };
    let mut sources = area.sources.clone();
    sources.extend(given);
    let reads = source_keys(
        map,
        (keep_on_land.unwrap_or(false) || area.keep_on_land, places.unwrap_or(false) || area.off_places),
        &sources,
        object.or(area.area_source()),
    );
    let mut writes = Keys::of([Key::Object(fill)]);
    for id in std::iter::once(fill).chain(instances_of(map, fill).into_iter().map(|(id, _)| id)) {
        writes.insert(Key::Object(id));
        if let Some(c) = fantasymapcraft_engine::tx::core_of_object(map, id) {
            writes.insert(Key::Core(c));
        }
    }
    (reads, writes)
}

fn update_deps(p: &Value, map: Option<&Map>) -> ReadWriteSet {
    let (Ok(p), Some(map)) = (parse_params::<UpdateScatter>(p), map) else { return ReadWriteSet::default() };
    let given = given_sources(p.avoid.as_deref().unwrap_or_default(), p.bound.as_deref().unwrap_or_default()).unwrap_or_default();
    let (reads, writes) = again_keys(map, p.fill, &given, p.object.and_then(ObjectId::from_raw), (p.keep_on_land, p.places));
    crate::take::naming(stamped_deps(p.stamp.is_some(), reads, writes, MAX_PLACED), Some(map), packs_named(p.mix.as_deref().unwrap_or_default()))
}

fn rederive_deps(p: &Value, map: Option<&Map>) -> ReadWriteSet {
    let (Ok(p), Some(map)) = (parse_params::<RederiveScatter>(p), map) else { return ReadWriteSet::default() };
    let (reads, writes) = again_keys(map, p.fill, &[], None, (None, None));
    stamped_deps(p.stamp.is_some(), reads, writes, MAX_PLACED)
}

fn spray_deps(p: &Value, map: Option<&Map>) -> ReadWriteSet {
    let (Ok(p), Some(map)) = (parse_params::<SprayScatter>(p), map) else { return ReadWriteSet::default() };
    let sources = given_sources(&p.avoid, &p.bound).unwrap_or_default();
    let cores = may_go(map, p.core.as_deref(), p.layer, &p.mix);
    let on_land = p.keep_on_land.unwrap_or(cores.iter().any(|c| outdoors(c.id())));
    let places = p.places.unwrap_or(false);
    let mut reads = source_keys(map, (on_land, places), &sources, None);
    if places && map.layer(stands::GROUND).is_some() {
        // The buildings there.
        let ground = FillSource { role: SourceRole::Avoid, of: SourceRef::Core(stands::GROUND) };
        reads.extend(&source_keys(map, (false, false), &[ground], None));
    }
    // The look, which draws the banks it keeps off.
    reads.insert(Key::Settings);
    let set = into_cores(stamped_deps(p.stamp.is_some(), reads, Keys::of(cores.iter().map(|&c| Key::Core(c))), MAX_PLACED), &cores);
    crate::take::naming(set, Some(map), packs_named(&p.mix))
}

/// Re-space unlocked fills after a map scale edit, including fills whose adaptation is off.
/// The size pre-check, source work and whole-fill reservations share one allowance; all patches stay in this Tx.
pub(crate) fn rescale_all(tx: &mut Tx<'_>, spent: u64) -> Result<Outcome, ToolError> {
    rescale_layers(tx, spent, None)
}

pub(crate) fn rescale_layers(tx: &mut Tx<'_>, spent: u64, layers: Option<&std::collections::BTreeSet<LayerId>>) -> Result<Outcome, ToolError> {
    let map = tx.map()?;
    let mut fills: Vec<_> = map
        .layers()
        .iter()
        .flat_map(|c| &c.nodes)
        .filter(|n| layers.is_none_or(|ls| ls.contains(&n.id)))
        .flat_map(|n| n.objects())
        .copied()
        .filter(|id| matches!(map.object(*id).map(|o| o.payload()), Some(Payload::FillArea(_))))
        .collect();
    fills.sort_unstable();
    let mut meter = ScaleMeter(usize::try_from(fantasymapcraft_engine::dependents::WORK_ALLOWANCE).unwrap_or(usize::MAX));
    sources::Meter::charge(&mut meter, usize::try_from(spent).unwrap_or(usize::MAX))?;
    let locked = locked_among(tx.map()?, &fills.iter().copied().collect());
    let held: Vec<_> = locked.iter().map(|id| id.raw()).collect();
    let mut reports = Vec::new();
    let mut notices = Vec::new();
    if !held.is_empty() {
        notices.push(Message::plural(
            "{n} symbol fill was held because it is locked.",
            "{n} symbol fills were held because they are locked.",
            held.len() as u64,
        ));
    }
    for fill in fills {
        if locked.contains(&fill) {
            continue;
        }
        sources::Meter::charge(&mut meter, usize::try_from(fantasymapcraft_engine::dependents::WHOLE_FILL).unwrap_or(usize::MAX))?;
        let map = tx.map()?.clone();
        let r = resolve_again(&map, tx.loaded(), &UpdateScatter { fill: fill.raw(), ..UpdateScatter::default() }, None, tx.cancel(), &mut meter)?;
        let a = compute_again(tx.cancel(), &map, r.work, (Locks::Hold, true), &budget())?;
        for patch in again_patches(&a, true, &mut || tx.allocate())? {
            tx.apply(patch)?;
        }
        notices.extend(r.notices);
        // Which place few is in the reports: of all the map's fills at once it would be a wall of words.
        notices.extend(again_notices(&a));
        reports.push(again_said(&a, Vec::new()).0);
    }
    let mut outcome = Outcome::value(json!({"fills": reports, "held": held}));
    outcome.notices = notices;
    Ok(outcome)
}

struct ScaleMeter(usize);
impl sources::Meter for ScaleMeter {
    fn charge(&mut self, units: usize) -> Result<(), ToolError> {
        self.0 = self.0.checked_sub(units).ok_or_else(|| self.exhaust())?;
        Ok(())
    }
    fn remaining(&self) -> usize {
        self.0
    }
    fn exhaust(&mut self) -> ToolError {
        self.0 = 0;
        ToolError::Failed(Message::new("Changing this map's scale exceeds the fill work allowance."))
    }
}
