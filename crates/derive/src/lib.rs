//! FantasyMapCraft `derive` (layer 5): the derivation framework, the display list and the
//! `Backend` contract `render` implements (`gpu` composites tiles and implements none;
//! architecture §1.2, §1.3, §5.1; HP-11, HP-12).
//!
//! - [`graph`]: [`Spec`] and the acyclic [`Graph`] of derivations, checked when built (HP-11
//!   rule 3);
//! - [`cache`]: the [`Derivation`] trait, [`CacheKey`]s of [`Stamp`]s (generations, hashes,
//!   parameters, algorithm version) and the evictable [`Cache`] with its byte and entry budget and
//!   deterministic least-recently-used eviction (§3.4);
//! - [`work`]: [`Budget`], [`CancelToken`], [`Progress`] and the [`Work`] meter derivations and
//!   back ends charge before they work. No threads: scheduling is the engine's;
//! - [`list`]: the [`DisplayList`] and its [`Item`]s (§5.1);
//! - [`refit_list`], [`refit_area`]: a list for a close view, its coasts and lines drawn as curves (R5 CO2c);
//! - [`symbols`]: what symbol instances need: [`RolePaints`], [`Pattern`]s and the marked
//!   [`Placeholder`] for a missing symbol;
//! - [`stipple`]: a role a palette paints with the `stipple` pattern as dots in the symbol's shaded parts;
//! - [`build`]: [`build_display_list`] and [`build_painted_list`], its [`Notice`]s of what it does
//!   not draw yet, the [`Partition`] into runs at pending targets and their consequences (§5.3),
//!   and [`DisplayListDerivation`];
//! - [`backend`]: the [`Backend`] trait with [`Target`], [`Output`] and [`RenderError`]; `render`
//!   implements it (raster, SVG and PDF); `gpu` composites tiles instead.
//!
//! Determinism (§4.3): ordered maps and sorted lists only, no clock, no randomness; the same
//! view and look give a structurally equal list on every run.
//!
//! **Status: P1-6.** The only concrete derivation is the display list. It draws the paper as
//! `paper` makes it (R5-PA2: the trimmed, worn sheet in its age tint, clipping the map to it);
//! painted regions as flat fills, or, with [`Brushes`] ([`build_painted_list`]), with
//! their rough edges; mark groups with their dry ink (with brushes only); and the water line of a
//! region as its consequence (see [`build`]). Not here yet: per-object derivations cached on
//! their own (coasts, edges, deposits, consequences: P1-8), the paper's roll and warp,
//! levels of detail that simplify, and the background queue (the engine's, over
//! `base::Parallel`). Placed symbols are drawn as instances (R5-SC3), resolved in the view's
//! loaded packs; labels as glyph runs with halos (R5-TE2), in the faces the view passes in.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

pub mod backend;
pub mod build;
pub mod cache;
mod error;
pub mod graph;
pub mod list;
mod painted;
mod refit;
pub mod rolled;
pub mod stipple;
pub mod symbols;
pub mod work;

pub use backend::{Backend, MAX_RASTER_SIDE, Output, Pixels, RenderError, Target, TargetKind};
pub use build::{
    BALANCED_MIX, BoxCorners, BrushInputs, Built, BuiltWithLands, COAST_MAX_BYTES, CoastLand, CoastPaints, ConsequenceKey, Content, DisplayListDerivation,
    DrawnAs, EdgeKey, Fonts, GivenCoast, GivenCoasts, GivenEdge, GivenFor, GivenLands, GivenSet, InOrder, KEY_COLUMNS, KEY_ROWS, LandKeys, LandSettings,
    LandUse, LeaveOut, ListInput, MAX_FONTS, MAX_LEAVE_OUT, MAX_NAMED, MAX_PLACEHOLDERS, MIN_CONTRAST, MapColour, NamedLabel, NoBridgeWhy, Notice,
    OUTCROP_CELLS, PLACEHOLDER_SIDE, Partition, PlaceKeyWhy, Resolved, Resolver, Role, Run, RunKind, SUBTITLE, SetKey, Sheets, SymbolRole, Trouble, View,
    build_display_list, build_display_list_given, build_display_list_given_leaving_out, build_display_list_leaving_out, build_host_list,
    build_host_list_leaving_out, build_painted_list, build_painted_list_given, coast_items, coast_lands, coast_treatment, frame_inside, ground_colour,
    instance_boxes, instance_list, instances_list, is_line_or_lake, label_curve, label_letters, labels_list, land_keys, layer_colour, line_roles, listed_pack,
    listed_pack_of, look_given, look_palette, main_colours, main_role, map_colours, map_end, map_look, map_look_pack, map_packs, map_text_packs, memory_lacked,
    opening_turn, pack_order, redrawn, redrawn_message, shaded_sides, shadow_apart, styled_instance_list, symbol_roles, travel_grid_points, variant_of,
};
pub use cache::{Cache, CacheBudget, CacheKey, Derivation, Stamp, Stored};
pub use error::DeriveError;
/// The pack types the display list hands out (symbols, roles, colours), so back ends name them
/// without depending on `pack` themselves.
pub use fantasymapcraft_pack as pack;
/// The `text` crate (faces, layouts), so hosts name what labels are laid out with.
pub use fantasymapcraft_text as text;
pub use graph::{Graph, Spec};
pub use list::{
    ClipRef, Defs, DisplayList, GlyphRun, Item, Lod, MAX_INSTANCE_REACH, MAX_INSTANCE_SCALE, Opacity, Paint, PathStyle, PatternRef, SymbolRef, ViewId, Xform,
    hairline,
};
pub use painted::{Brushes, MarkInk, mark_group_ink, pinned_packs};
pub use refit::{refit_area, refit_list};
pub use rolled::{RolledPaper, paper_back, rolled_paper};
pub use symbols::{Missing, Pattern, Placeholder, PlaceholderPiece, PlaceholderUse, RolePaints, SymbolDef, pattern_grey};
pub use work::{Budget, CancelToken, NoProgress, Progress, Work};
