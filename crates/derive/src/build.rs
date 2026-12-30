//! Building a view's display list (architecture §5.1, §5.3): `build_display_list(view, look, lod,
//! region, partition)`.
//!
//! **Order.** Core layers bottom to top as the map kind fixes them; inside each, its user layers
//! in the order the layer tree lists them (bottom to top), and each user layer's objects bottom to
//! top. Nothing depends on how the map got there: the same layer tree and objects give the same
//! list whatever the edit history or insertion order. A hidden core layer, user layer or group
//! (or a user layer inside a hidden group) draws nothing, and so does one at 0 % opacity (or inside
//! a group at 0 %), unreported.
//!
//! **Groups.** Each core layer's content is one [`Item::Group`] with `object: None`, holding one
//! group per object (`object: Some(id)`), so the canvas can find an object's items (§5.3). A
//! user layer or group below full opacity is one more group (`object: None`) at its opacity inside
//! the core group, around its objects' groups (R5 LO1, `build/layers.rs`): opacity applies to the
//! composed layer, never to each object, and nested groups multiply. Core groups are opaque;
//! dimming (D21) is the canvas's.
//! With paper and `clip_to_paper` on (D17a), every core group is clipped to the sheet's trimmed
//! outline, so nothing shows past its ragged edge.
//!
//! **What is drawn, and what is not** (each gap is reported as a [`Notice`], never shown as
//! finished):
//! - the paper sheet (R5 PA2, `build/paper.rs`) as `paper` makes it on the page the map's extent
//!   gives: its trimmed outline (edge displacement and wear) filled in the look's paper fill aged
//!   by its tint (D105; `paper`'s own colour, reported, when the look has none), at the bottom
//!   of the paper layer, made on the view's workers; and, on a World map whose look fills
//!   `world.water`, the sea over the sheet (or the map's page when there is no paper) in that fill,
//!   unaged (D166; an opaque water fill replaces the sheet fill item). What the paper asks for
//!   that `paper` does not draw yet is reported ([`Notice::PaperNotDrawn`]);
//!   a sheet `paper` refuses is the flat page in the look's paper fill
//!   ([`Notice::FlatPaper`]). The roll and warp are R5.8's;
//! - painted regions: with [`Brushes`] ([`build_painted_list`]), as fills of their **detailed
//!   outline**, the stored outline with each owner's rough edge (`brush::region`), at the
//!   brushes' level of detail; without them ([`build_display_list`]), as **flat fills** of their
//!   stored outline ([`Notice::FlatRegions`]). Either way in their core layer's fill colour;
//! - painted mark groups: with [`Brushes`], as their **dry ink** (each ribbon's tone levels from
//!   its lattice samples, erasers taken away, composed in stack order: `brush::compose`), one
//!   path per level in the core layer's **ink** colour with the level's tone as its opacity;
//!   without them, not at all ([`Notice::NotDrawn`]);
//! - the **water line** of a painted region whose core layer's style has one
//!   (`water_line` in the look): its line (`brush::consequence`) around the outline as drawn,
//!   stroked in the ink of the mode's water layer (the layer's own ink in a mode without one).
//!   It is the region's consequence: an [`Item::Group`] with `consequence` set, at the bottom of
//!   its core group, under every object of the layer, so a line never shows over land of the
//!   same layer. Each object has its own line: lines of two objects do not merge;
//! - placed symbols (R5-SC3, `build/instances.rs`): each as one [`Item::Instance`] in its object's
//!   group, resolved in the view's loaded packs with a paint per role; one not found or refused as
//!   a marked placeholder ([`Notice::Placeholder`]), one past the list's scale or reach left out
//!   ([`Notice::SymbolsTooLarge`]), a role painted with a pattern as dots ([`crate::stipple`]) or
//!   in its print grey ([`Notice::PatternGrey`]), one with no part painted in the look not at all
//!   ([`Notice::Uncoloured`]);
//! - road junctions (R5 LI5b, `build/junctions.rs`): nothing of their own; the roads that meet
//!   there joined across user layers and groups by a patch in the road fill, their dashes cut by
//!   the other roads' fills; what is not joined clean reported ([`Notice::JunctionSeam`],
//!   [`Notice::JunctionOpacity`]).
//!
//! A brush is found by `pack::resolve_brush` ([`Brushes::recipe`]). One no loaded pack holds at
//! the version a stroke names is reported ([`Notice::UnknownBrush`]), and so is one the candidate
//! packs define differently ([`Notice::ConflictingBrush`]): such a ribbon is drawn with a smooth
//! edge in a region, and left out of a mark group. What is drawn plainer than its brushes ask is reported
//! ([`Notice::Simplified`]): a region whose rough edge gave a ring or the whole outline back as
//! stored (detail not found safe) as it came; a region whose edge refuses (over a budget) as the
//! flat fill of its stored outline, its water line then following that; a water line that
//! refuses not at all; in a mark group, a stroke whose ink refuses (a drying limit) as its plain
//! body at full tone in its place in the stack, and one whose body refuses too left out, the
//! group's other strokes keeping their ink. A mark group whose composition refuses is not drawn
//! and reported so ([`Notice::Refused`]), and only so: what of it would have been drawn plain is
//! not reported as drawn.
//!
//! **Colours** come from the look's style for the core layer (`world.land`). A role the look does
//! not give falls back to [`FALLBACK_FILL`] (or [`FALLBACK_PAPER`] for paper, [`FALLBACK_INK`]
//! for ink), and the list reports it ([`Notice::MissingRole`]).
//!
//! **Culling.** An item is dropped only when the bounds of **all** its rings miss `region`
//! (touching counts as meeting). Holes are included because `geom` does not require them to lie
//! inside their outer ring, so nothing that meets the region is ever dropped. A region with a water
//! line is kept when its outline comes within the line's reach of `region`; the line is worked out
//! only when an edge of the coast comes within twice that reach, for none of it shows elsewhere
//! (#337). Painted objects are
//! evaluated before their results are culled, so a build with [`Brushes`] costs every painted
//! object on the map: caching per object is the engine's (P1-8).
//!
//! **Work.** One step per core layer, node and object, and per polygon, ring and vertex of each
//! outline scanned for culling, charged before the work (vertices in chunks); outlines are shared
//! with the document (`Arc`), never copied; the cancel token is seen at every charge, so even
//! a build that draws nothing stops when cancelled or over budget.
//!
//! **Partition** (§5.3): with targets, each core group holding a target is cut into pieces at
//! it, each piece a sibling core group with the same layer, opacity and clip, so each target's
//! items are a top-level item of their own; [`Built::runs`] lists the static and target runs.
//! A translucent user layer's or group's group holding a target is cut the same way, each piece at
//! its opacity: exact where the target does not overlap the rest of its layer; where it does, they
//! show through each other while it is pending (the canvas only; exports have no targets). A target's
//! consequence group is cut out the same way, at its own position, as a consequence run
//! ([`Run::consequence`]); consecutive consequence groups (of one target or several) are one run. Past [`MAX_RUNS`] runs, everything from the lowest target or consequence up becomes one
//! [`RunKind::Combined`] run, in the same order, reported as [`Notice::RunsCombined`] (§5.3's run
//! budget).

mod absent;
mod battle_floors;
mod battle_outdoors;
pub use battle_outdoors::OUTCROP_CELLS;
mod biomes;
mod body;
mod bridges;
pub(crate) mod coast;
mod crossings;
mod derivation;
mod finish;
mod foot;
pub use finish::{KEY_COLUMNS, KEY_ROWS, frame_inside, map_end};
mod gateways;
mod given;
mod grid;
mod ground;
mod instances;
mod joins;
mod junctions;
mod kept;
mod labels;
mod land;
mod layers;
mod lines;
mod looks;
mod marks;
mod mouths;
mod outcrop_tops;
mod paper;
mod partition;
mod plumbing;
mod realms;
mod regions;
mod surfaces;
mod title;
mod travel_grid;
pub use title::SUBTITLE;
pub use travel_grid::most_points as travel_grid_points;
mod wall_plans;
pub use wall_plans::opening_turn;
mod walls;

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use fantasymapcraft_base::{Arg, Explain, Message, Mu, ObjectId, Parallel};
use fantasymapcraft_doc::{CoreKind, Decoration, LayerId, LookGroup, Map, NodeKind, Object, PaintedKind, Payload, PayloadKind};
use fantasymapcraft_geom::GridRect;
use std::sync::Arc;

use fantasymapcraft_pack::{Colour, Look, Pack, Role as PaintRole};

use crate::list::{DisplayList, Item, Lod, Opacity, ViewId, items_bytes};
use crate::painted::Brushes;
use crate::symbols::{Missing, placeholder_message};
use crate::{DeriveError, Work};
use plumbing::{Counted, Cx, Layer, Notes, ask_room, mode_of, steps};

pub use biomes::{BAND_MIN_MU, FALLBACK_BIOMES, ground_colour};
pub use bridges::{
    ISLAND_M as BRIDGE_ISLAND_M, MAX_SPAN_M as BRIDGE_MAX_SPAN_M, MIN_SINE as BRIDGE_MIN_SINE, MIN_SPAN_M as BRIDGE_MIN_SPAN_M,
    REACH_PAST_MU as BRIDGE_REACH_PAST_MU, bridges_of, town_bridges, town_water,
};
pub use coast::{COAST_MAX_BYTES, CoastLand, CoastPaints, GivenCoast, GivenCoasts, GivenFor, coast_items, coast_lands, coast_treatment, memory_lacked};
pub use crossings::{bridge_shadow, crossings_of, is_road, line_scale};
pub use derivation::{DisplayListDerivation, ListInput};
pub use given::{BrushInputs, ConsequenceKey, EdgeKey, GivenEdge, GivenLands, GivenSet, LandKeys, LandSettings, LandUse, SetKey, land_keys};
pub use instances::{
    BoxCorners, Drawing, MAX_PLACEHOLDERS, PLACEHOLDER_SIDE, Resolved, Resolver, StandsAt, SymbolRole, drawing_order, draws, instance_boxes, instance_list,
    instances_list, line_width as symbol_line_width, main_colours, main_role, redrawn, shaded_sides, shadow_apart, standing, styled_instance_list,
    symbol_roles, variant_of,
};
pub use junctions::{MAX_JOIN_REACH, MAX_JOIN_VERTICES};
pub use kept::{Sheets, Shelf, process_bytes};
pub use labels::{Fonts, MAX_FONTS, MIN_CONTRAST, contrast, halo_ems, label_curve};
pub use land::around as land_around;
pub use lines::{
    BANK_MU, budget as lines_budget, laid_out_by, mouth as river_mouth, river_bank_mu, river_of, river_points, river_preset, river_reach, route_curve_reach,
    route_smooth, route_span, route_spans, route_style,
};
pub use looks::{
    BALANCED_MIX, MapColour, is_line_or_lake, layer_colour, line_roles, listed_pack, listed_pack_of, look_given, look_palette, map_colours, map_look,
    map_look_pack, map_packs, map_palette, map_text_packs, pack_order,
};
pub use mouths::{CELL, MAX_SPAN_CELLS, MAX_WALK, MIN_MOUTH_SINE, MOUTH_FLARE, SEAWARD_MU};
pub use realms::{BAND_MU, BAND_TONE, BORDER_MU, FALLBACK_REALMS, FILL_TONE, MAX_BORDER_EDGES};
pub use surfaces::{EDGE_MU as SURFACE_EDGE_MU, FALLBACK_SURFACES, GRASS_TONE};
/// The fill used when the look gives a core layer none: a mid grey.
pub const FALLBACK_FILL: Colour = Colour([0x80, 0x80, 0x80, 0xff]);
/// The paper used when the look gives the paper layer no fill: plain white.
pub const FALLBACK_PAPER: Colour = Colour([0xff, 0xff, 0xff, 0xff]);
/// The ink used when the look gives a core layer none: near black.
pub const FALLBACK_INK: Colour = Colour([0x20, 0x1c, 0x18, 0xff]);
/// The most targets a [`Partition`] cuts at.
pub const MAX_TARGETS: u64 = 32;
/// The most objects [`LeaveOut`] can leave out at once.
pub const MAX_LEAVE_OUT: usize = 64;
/// The most runs a partition gives (§5.3's run budget, proposal 32); past it the runs from the
/// lowest target up are combined.
pub const MAX_RUNS: usize = 32;

/// A view of a map: the version to draw, the view id the list is tagged with, the packs the
/// session has loaded, in order, where its placed symbols and labels' styles resolve
/// (`build/instances.rs`, `build/labels.rs`), and the faces its labels may be drawn in
/// ([`Fonts::none`] for none: every label is then reported for its missing face), and the
/// workers the paper sheet is made on (R5 PA2; [`InOrder`] for none): one worker and many give the
/// same list.
#[derive(Clone, Copy)]
pub struct View<'a> {
    pub id: ViewId,
    pub map: &'a Map,
    pub packs: &'a [Arc<Pack>],
    pub fonts: &'a Fonts,
    pub workers: &'a dyn Parallel,
}

impl std::fmt::Debug for View<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("View").field("id", &self.id).field("map", &self.map).field("packs", &self.packs).field("fonts", &self.fonts).finish_non_exhaustive()
    }
}

/// One worker: jobs in index order on the calling thread (a host's commands, tests).
#[derive(Clone, Copy, Debug, Default)]
pub struct InOrder;

impl Parallel for InOrder {
    fn for_each_index(&self, n: usize, job: &(dyn Fn(usize) + Sync)) {
        (0..n).for_each(job);
    }
}

/// The pending targets to cut the list at (§5.3); none for an export or a canvas at rest.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Partition {
    targets: BTreeSet<ObjectId>,
}

impl Partition {
    /// No cuts.
    pub fn none() -> Self {
        Self::default()
    }

    /// Cuts at `targets`; refused past [`MAX_TARGETS`] (reading stops there).
    pub fn at(targets: impl IntoIterator<Item = ObjectId>) -> Result<Self, DeriveError> {
        let mut set = BTreeSet::new();
        for t in targets {
            set.insert(t);
            if u64::try_from(set.len()).unwrap_or(u64::MAX) > MAX_TARGETS {
                return Err(DeriveError::TooMany { field: "partition targets", max: MAX_TARGETS });
            }
        }
        Ok(Self { targets: set })
    }

    pub fn targets(&self) -> &BTreeSet<ObjectId> {
        &self.targets
    }
}

/// A run of consecutive top-level items (§5.3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub kind: RunKind,
    /// Indices into [`DisplayList::items`].
    pub items: Range<usize>,
    /// A consequence run (§5.3): consecutive consequence groups of pending targets, drawn at their
    /// own position from the current consequence sets. Its kind is [`RunKind::Static`] (a run
    /// drawn from CPU tiles) and it never merges with a static run beside it. **Provisional:** it
    /// becomes a `RunKind::Consequence` once the canvas compositor (`gpu`, whose run constructor
    /// matches every kind) takes one.
    pub consequence: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunKind {
    /// Items that are not a pending target: one cache.
    Static,
    /// One pending target's items.
    Target(ObjectId),
    /// Everything from the lowest target or consequence up, drawn together in order, when the
    /// runs would pass [`MAX_RUNS`] (§5.3's run budget).
    Combined,
}

/// A colour role of a look's style.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Role {
    /// A region's area, and the paper.
    Fill,
    /// Marks, and the water line (the water layer's ink).
    Ink,
}

/// The most labels, or rivers, a notice names.
pub const MAX_NAMED: usize = 8;

/// A label or a river a notice names: its id and the beginning of its text or name.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NamedLabel {
    pub id: ObjectId,
    pub text: String,
    pub trouble: Trouble,
}

/// What is not as asked of a name that is drawn, as a person needs it: what is measured of it is in the notice's own reason.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Trouble {
    /// Longer than its curve by about so many map units, to two figures.
    Long(u64),
    /// Its curve bends too sharply for its letters.
    Sharp,
    /// Its style lacks these letters.
    Lacks(String),
    /// Something of it is beyond what can be drawn: why, in English.
    Beyond(String),
}

impl Trouble {
    fn of(w: &crate::text::LayoutWarning) -> Trouble {
        use crate::text::LayoutWarning as W;
        match w {
            W::Overflow { by } => Trouble::Long(two_figures(by.0)),
            W::TooTight { .. } => Trouble::Sharp,
            W::MissingGlyphs { chars, .. } | W::UnreadableGlyphs { chars } => Trouble::Lacks(W::chars(chars)),
            w => Trouble::Beyond(w.message().english().trim_end_matches('.').to_owned()),
        }
    }
}

/// `v` to its first two figures: 299.95 as 300.
fn two_figures(v: f64) -> u64 {
    let v = v.max(0.0).round().min(1e15) as u64;
    let mut unit = 1;
    while v / unit >= 100 {
        unit *= 10;
    }
    (v + unit / 2) / unit * unit
}

impl NamedLabel {
    /// What is wrong with it and what to do, for the person at the map.
    pub fn for_a_person(&self) -> Message {
        let name = Arg::Text(self.text.clone());
        match &self.trouble {
            Trouble::Long(by) => Message::new(
                "“{name}” is longer than its curve, by about {by} map units: its ends run straight on. Draw a longer curve, or make the name smaller.",
            )
            .with("by", Arg::Int(i64::try_from(*by).unwrap_or(i64::MAX))),
            Trouble::Sharp => Message::new(
                "The curve of “{name}” bends too sharply for its letters: they crowd or stray from it. Draw a gentler curve, or make the name smaller.",
            ),
            Trouble::Lacks(chars) => Message::new("“{name}” has letters its style lacks: {chars}. Choose another style, or write it without them.")
                .with("chars", Arg::Literal(chars.clone())),
            Trouble::Beyond(why) => Message::new("“{name}” is drawn more simply than asked: {why}.").with("why", Arg::Literal(why.clone())),
        }
        .with("name", name)
    }

    fn of(id: ObjectId, text: &str, trouble: Trouble) -> NamedLabel {
        const MOST: usize = 32;
        let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let cut = line.chars().count() > MOST;
        NamedLabel { id, trouble, text: line.chars().take(MOST).chain(cut.then_some('…')).collect() }
    }
}

/// `labels` as a notice of `count` names them, with their `ids` if asked.
fn named(labels: &[NamedLabel], count: u64, ids: bool) -> fantasymapcraft_base::Arg {
    let listed = labels.iter().map(|l| if ids { format!("\"{}\" ({})", l.text, l.id.raw()) } else { format!("\"{}\"", l.text) }).collect::<Vec<_>>().join(", ");
    let more = count.saturating_sub(labels.len() as u64);
    fantasymapcraft_base::Arg::Text(if more > 0 { format!("{listed}, … (+{more})") } else { listed })
}

/// A pack's version and content, shown as `2 (a1b2c3d4)`: the hash's first four bytes tell two that call themselves the same apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Content {
    pub version: u32,
    pub content_hash: [u8; 32],
}

impl Content {
    pub fn of(pack: &Pack) -> Content {
        Content { version: pack.manifest().version, content_hash: pack.content_hash() }
    }

    pub fn of_ref(r: &fantasymapcraft_doc::PackRef) -> Content {
        Content { version: r.version, content_hash: r.content_hash }
    }
}

impl std::fmt::Display for Content {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} (", self.version)?;
        self.content_hash.iter().take(4).try_for_each(|b| write!(f, "{b:02x}"))?;
        f.write_str(")")
    }
}

/// Something the list does not show as the finished map would, said so (AGENTS.md rule 15).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum Notice {
    /// The look gives `layer` no colour for `role`; the fallback is used.
    MissingRole { layer: CoreKind, role: Role },
    /// The paper is drawn as the flat page in the look's paper fill: `paper` refused the sheet.
    /// `reason` is its refusal, in English.
    FlatPaper { reason: String },
    /// The map names a look this list is not drawn in: `named` (pack/look; `None`: different
    /// looks for different groups) is not loaded, or the caller gave another. Drawn in `drawn`.
    OtherLook { named: Option<String>, drawn: String },
    /// The map's look is drawn from the version `drawn` of its pack; the map names the version `named`, which is not here.
    OtherLookVersion { look: String, named: Content, drawn: Content },
    /// Symbols placed by slot, text styles or a title's border were asked of the version `drawn` of the pack called `pack`, whether it gave
    /// them or a pack after it did, or symbols named by their drawing were taken from it, by its own record; the map names the version `named`,
    /// which is not here. Once for each version named, and
    /// not where the map's look says it of the same two ([`Notice::OtherLookVersion`]).
    OtherPackVersion { pack: String, named: Content, drawn: Content },
    /// The pack `pack`, which the map names in the version `version` (`None`: not listed), is not here, nor is another version that may speak for it, or that
    /// one is older and lacks this. So many of the whole map's symbols, of the drawings and slots `of` (each once, in order),
    /// are marked placeholders or left out where they stand in a frame's corner or a wall, and so many of its names are in
    /// plain letters; whatever part of the map the list draws. `copy`: another pack here calls itself the same
    /// (`build/absent.rs`). `border`: the title box's border is of it too, and the one stored beside it is drawn.
    PackNotHere { pack: String, name: Option<String>, version: Option<Content>, copy: bool, symbols: u64, of: Vec<String>, names: u64, border: bool },
    /// The title box's border `border` is of the pack `pack`, which is here and has none of that name: the one stored beside it is drawn.
    MissingTitleBorder { pack: String, border: String },
    /// The title box's border `border` of the pack `pack` takes more pieces or points than a list puts round one box: the one stored beside
    /// it is drawn.
    TitleBorderTooMuch { pack: String, border: String },
    /// Things of the map are drawn as `what` of the pack `pack`, which this program does not draw: the kind stored beside each is.
    DrawingFallback { what: DrawnAs, pack: String },
    /// The map's frame `frame` is none this program knows: it is drawn, and cuts the map, as the plain one.
    UnknownFrame { frame: String },
    /// `count` symbols the map names by their exact drawing, of a pack's version that is not loaded, are shown by the drawings the
    /// loaded version declares in their place (`pack::resolve_item`). `slots`: the kinds they are, each once, in order.
    Redrawn { count: u64, slots: Vec<String> },
    /// The map sets its grid's opacity, and it draws no grid (`build/grid.rs`).
    LookOverridesNotDrawn,
    /// A Battle map made before props were sized in cells (`MapSettings::cell_sized`) draws no grid, though its
    /// Grid layer is shown: its props would not fit the cells (`build/grid.rs`).
    GridNotDrawn,
    /// The map's cells are too small for every line of its grid to be drawn: only one line in `every` each way
    /// is (`build/grid.rs`).
    GridThinned { every: u64 },
    /// The paper asks for `what` (stains, foxing, folds, burn, grain, a roll), which `paper` does
    /// not draw yet: the sheet is drawn without it.
    PaperNotDrawn { what: fantasymapcraft_paper::NotDrawn },
    /// The map is to lie whole on its rolled paper, but is so large that no more paper fits beyond it: the sheet is drawn flat (D330).
    NoRoomForRolls,
    /// The look's palette lacks a colour some of a Battle map's walls or openings are drawn in: those are flat, or
    /// without shadows, an opening a bare gap where the look has no drawing of it.
    PlainPlan,
    /// An opening is in a state its drawing does not show: a pack's drawing, or a bare gap, is the same in every state.
    OpeningStateNotShown,
    /// Some of a Battle map's walls meet too many others for their outlines to be joined within the boolean budget
    /// (review of #887): those walls are drawn plain, each piece on its own, without tops or shadows, and a floor
    /// whose pattern could not be cut is flat.
    PlanSimplified,
    /// A frame's corners have an ornament, which neither the look nor the packs the map draws from have for its kind of map: its
    /// lines meet instead.
    NoCorners,
    /// A frame's corners have an ornament, but the frame lies so far inside the page's edge, or is so thick, that not even a small
    /// one has room: its lines meet instead.
    NoRoomForCorners,
    /// Painted areas in `layer` are drawn as flat fills of their outline: their brush edges and
    /// deposits are not derived yet.
    FlatRegions { layer: CoreKind },
    /// The partition would need more than [`MAX_RUNS`] runs, so everything from the lowest
    /// target up is one combined run ([`RunKind::Combined`]): slower, same order (§5.3).
    RunsCombined,
    /// `count` objects of `what` in `layer` are not drawn yet.
    NotDrawn { layer: CoreKind, what: PayloadKind, count: u64 },
    /// `count` objects of `what` in `layer` are left out of a list that keeps to a room, for each needs more of it than is left
    /// ([`Work::leaving_out`]).
    NoRoom { layer: CoreKind, what: PayloadKind, count: u64 },
    /// Strokes painted with `brush` (its id and version) are drawn without it: no loaded pack
    /// holds it.
    UnknownBrush { brush: String },
    /// Strokes painted with `brush` (its id and version) are drawn without it: the candidate packs
    /// (`packs`, as `pack::PackKey::shown` shows them) define it differently, and load order never
    /// decides (`pack::resolve_brush`). Land is drawn with a smooth edge, marks left out, until
    /// all but one of those packs are removed; nothing stored changes.
    ConflictingBrush { brush: String, packs: String },
    /// `count` painted objects in `layer` are drawn plainer than their brushes ask: a rough edge
    /// partly or wholly smooth, a flat fill, no water line, a stroke as its plain shape or left
    /// out. `reason` is the first object's, in English.
    Simplified { layer: CoreKind, count: u64, reason: String },
    /// `count` mark groups in `layer` are not drawn at all: their composition was refused.
    /// `reason` is the first refusal's message, in English.
    Refused { layer: CoreKind, count: u64, reason: String },
    /// A placed symbol `reference` names is drawn `count` times as a marked placeholder: it was
    /// not found in the loaded packs, or its pack refused it (R5 plan §3.5).
    Placeholder { reference: String, missing: Missing, count: u64 },
    /// What is painted `role` (parts of placed symbols, realms, label text and halos) is drawn in
    /// the role's print grey: the palette paints it with a pattern that is not drawn there. Only
    /// `stipple` is, and only in a symbol's shaded parts ([`crate::stipple`]; the rest is FL1).
    PatternGrey { role: PaintRole },
    /// `count` placed symbols in `layer` are left out: scaled or moved past what a list can draw.
    SymbolsTooLarge { layer: CoreKind, count: u64 },
    /// `count` placed symbols of pack `pack` are not drawn: neither the look nor the pack paints
    /// any of their parts.
    Uncoloured { pack: String, count: u64 },
    /// `count` objects of `what` (rivers and routes, or realms) in `layer` are not drawn: `lines`
    /// or a boolean refused them (R5 LI3). `reason` is the first's, in English.
    Undrawable { layer: CoreKind, what: PayloadKind, count: u64, reason: String },
    /// `count` river mouths are not opened, or not all of them, where something of that is seen: why, and what to do.
    MouthsUnbroken { count: u64, reason: String, rivers: Vec<NamedLabel> },
    /// `count` river sources at water do not break the line of the water they leave (#301).
    SourcesUnbroken { count: u64, reason: String, rivers: Vec<NamedLabel> },
    /// `count` realms in `layer` show nothing: no land lies inside them (they keep their shape).
    EmptyRealms { layer: CoreKind, count: u64 },
    /// The look paints no colour for the realm role `role`: realms of that role are drawn in a
    /// stand-in colour.
    RealmColour { role: String },
    /// The look paints no colour for the biome role `role`: biomes of that role are drawn in a
    /// stand-in colour.
    BiomeColour { role: String },
    /// The look paints no colour for the role `role`: a town's gardens and fields (`green`) or
    /// quays (`quay`) are drawn in a stand-in colour.
    SurfaceColour { role: String },
    /// `count` realm borders (chains of edges, or every one of the layer's realms) in `layer` are
    /// not drawn: past a budget, or refused by `lines`.
    BordersNotDrawn { layer: CoreKind, count: u64, reason: String },
    /// Rivers and realms are drawn over lakes: taking the lakes out of the land was refused.
    OverLakes { reason: String },
    /// `count` rivers in `layer` show nothing: no land lies under them (rivers are drawn over
    /// land only).
    RiversAtSea { layer: CoreKind, count: u64 },
    /// `count` places in `layer` where a street meets water have no bridge (R6 C8): it runs along
    /// the water, ends in it, or crosses more than a bridge spans, or its bridges or the town's water
    /// could not be worked out. `why` is the first's.
    NoBridge { layer: CoreKind, count: u64, why: NoBridgeWhy },
    /// The map's key of places does not show everything as asked (R6 C8).
    PlaceKey { why: PlaceKeyWhy },
    /// `count` labels in `layer` are drawn without their pointer lines: those could not be worked
    /// out; `reason` is the first's.
    NoPointerLine { layer: CoreKind, count: u64, reason: String },
    /// `count` labels in `layer` are not drawn: their style names the faces `font` (each one's family and
    /// version, comma separated), which were not given (R5 TE2).
    MissingFont { layer: CoreKind, font: String, count: u64 },
    /// `count` labels in `layer` are not drawn: the host supplied no faces for this session.
    NoFonts { layer: CoreKind, count: u64 },
    /// `count` labels in `layer` show nothing: their text is spaces only.
    BlankLabels { layer: CoreKind, count: u64 },
    /// `count` labels in `layer` are drawn plainer than they ask: a size, letter spacing or offset
    /// held to what `text` takes, a halo left out or narrowed. `reason` is the
    /// first's, in English; `labels` the first [`MAX_NAMED`] of them.
    LabelsPlainer { layer: CoreKind, count: u64, reason: String, labels: Vec<NamedLabel> },
    /// `count` labels in `layer` are drawn with something wrong `text` reported: missing glyphs,
    /// a curve too tight, text past its curve's end. `reason` is the first's, in English; `labels` the
    /// first [`MAX_NAMED`] of them.
    LabelWarnings { layer: CoreKind, count: u64, reason: String, labels: Vec<NamedLabel> },
    /// In `layer`, the text style `style` paints its text and halo in colours `hundredths` / 100 to 1 apart:
    /// below [`MIN_CONTRAST`], hard to read.
    LowContrast { layer: CoreKind, style: String, hundredths: u32 },
    /// `count` road junctions in `layer` are not drawn wholly joined (R5 LI5b,
    /// `build/junctions.rs`): an overlap at a shallow angle runs past the join's reach and stays a
    /// seam, something drawn between the roads lies over part of the join (no patch, the casing
    /// crossing the lower fill beside it), or the
    /// junction is drawn unjoined (its roads not on it, too many roads, too detailed, or refused).
    /// `reason` is the first's, in English.
    JunctionSeam { layer: CoreKind, count: u64, reason: String },
    /// `count` road junctions in `layer` join a road over a faded one below it (in a user layer or
    /// group below full opacity): the patch over the faded road's fill can show as a faint seam
    /// (R5 LI5b; since #196 a faded road over an opaque one opens a mouth in it, D121, and is not
    /// counted).
    JunctionOpacity { layer: CoreKind, count: u64 },
    /// `count` land areas in `layer` are drawn without their coast treatment (ripples, shallows,
    /// hatching): a list that draws only the treatments given (`GivenCoasts::only_given`, the
    /// canvas) was given none for them and why (`reason`, the first's, in the host's words and the
    /// reader's language), or what was given cannot draw them.
    CoastLeftOut { layer: CoreKind, count: u64, reason: String },
    /// `count` land areas in `layer` are drawn without their coast treatment by a list that draws
    /// only the treatments given: they lie within its reach of the edge of the map's limits,
    /// where a treatment worked out ahead cannot draw them (`region::treated_in`).
    CoastNearLimits { layer: CoreKind, count: u64 },
}

/// `id`, what a pack or something of it goes by, after what the pack calls itself, which is its maker's word.
fn with_its_name(name: Option<&str>, id: &str) -> String {
    name.map_or_else(|| id.to_owned(), |name| format!("“{name}”, {id}"))
}

impl Notice {
    /// The colour drawn instead of a missing fill.
    pub fn fallback(layer: CoreKind) -> Colour {
        if layer.is_paper() { FALLBACK_PAPER } else { FALLBACK_FILL }
    }

    /// The colour drawn instead of a missing `role`.
    pub fn fallback_for(layer: CoreKind, role: Role) -> Colour {
        match role {
            Role::Fill => Self::fallback(layer),
            Role::Ink => FALLBACK_INK,
        }
    }

    /// What a list says of a brush no recipe was resolved for (`pack::resolve_brush`):
    /// [`Notice::UnknownBrush`] or [`Notice::ConflictingBrush`]. A host that draws an object's
    /// look itself (the engine's scheduler) says the same, in the same words.
    pub fn of_refusal(why: &fantasymapcraft_pack::BrushRefusal) -> Notice {
        let brush = format!("{} {}", why.brush().id.as_str(), why.brush().version);
        match why {
            fantasymapcraft_pack::BrushRefusal::Missing { .. } => Notice::UnknownBrush { brush },
            fantasymapcraft_pack::BrushRefusal::Conflict { .. } => Notice::ConflictingBrush { brush, packs: why.packs_shown() },
        }
    }
}

/// The most drawings and slots of a pack that is not here a message names.
const MISSING_NAMED: usize = 6;

/// The most kinds of redrawn symbols a message names.
const REDRAWN_NAMED: usize = 6;

/// What is said of `count` symbols shown by the drawings that took the place of theirs ([`Notice::Redrawn`]), which are of `kinds`.
pub fn redrawn_message(count: u64, mut kinds: Vec<String>, arg: impl Fn(String) -> Arg) -> Message {
    if kinds.len() > REDRAWN_NAMED {
        kinds.truncate(REDRAWN_NAMED);
        kinds.push("…".to_owned());
    }
    Message::plural("{n} symbol is shown as it is drawn now ({kinds}).", "{n} symbols are shown as they are drawn now ({kinds}).", count)
        .with("kinds", arg(kinds.join(", ")))
}

impl Explain for Notice {
    /// As a program or the command line is told: names with their ids.
    fn message(&self) -> Message {
        self.worded(true)
    }
}

impl Notice {
    /// As a person at the map is told: without the numbers objects go by.
    pub fn for_a_person(&self) -> Message {
        self.worded(false)
    }

    fn worded(&self, ids: bool) -> Message {
        let literal = |s: &str| Arg::Literal(s.to_owned());
        match self {
            Notice::MissingRole { layer, role: Role::Fill } if layer.is_paper() => {
                Message::new("The look has no paper colour for the {layer} layer, so the paper is drawn in a stand-in colour.")
                    .with("layer", literal(layer.english_name()))
            }
            Notice::MissingRole { layer, role: Role::Fill } => Message::new("The look has no fill colour for the {layer} layer, so it is drawn in {colour}.")
                .with("layer", literal(layer.english_name()))
                .with("colour", literal(&Notice::fallback(*layer).to_string())),
            Notice::MissingRole { layer, role: Role::Ink } => Message::new("The look has no ink colour for the {layer} layer, so it is drawn in {colour}.")
                .with("layer", literal(layer.english_name()))
                .with("colour", literal(&FALLBACK_INK.to_string())),
            Notice::UnknownBrush { brush } => {
                Message::new("The brush {brush} is not in the loaded packages: its strokes are drawn without it.").with("brush", literal(brush))
            }
            Notice::ConflictingBrush { brush, packs } => Message::new(
                "The packages {packs} define the brush {brush} differently: its strokes are drawn without it until all but one of those packages are removed.",
            )
            .with("brush", literal(brush))
            .with("packs", literal(packs)),
            Notice::MissingTitleBorder { pack, border } => {
                Message::new("The package {pack} has no border “{border}” for the title box, so one of the program's own is drawn. The map keeps what it names.")
                    .with("pack", literal(pack))
                    .with("border", literal(border))
            }
            Notice::TitleBorderTooMuch { pack, border } => Message::new(
                "The border “{border}” of the package {pack} is too detailed to be drawn round this title box, so one of the program's own is drawn. A shorter title may do.",
            )
            .with("border", literal(border))
            .with("pack", literal(pack)),
            Notice::DrawingFallback { what, pack } => {
                let text = match what {
                    DrawnAs::Floor => "This version cannot draw the floors of the package {pack}: rooms that have one show a floor of the program's own. The map keeps what it names.",
                    DrawnAs::Wall => "This version cannot draw the walls of the package {pack}: those that are of it are shown as walls of the program's own. The map keeps what it names.",
                    DrawnAs::Ground => "This version cannot draw the grounds of the package {pack}: areas that have one show a ground of the program's own. The map keeps what it names.",
                    DrawnAs::MapGround => "This version cannot draw the grounds of the package {pack}: the map's own ground is shown as the program has it. The map keeps what it names.",
                };
                Message::new(text).with("pack", literal(pack))
            }
            Notice::UnknownFrame { frame } => {
                Message::new("This version does not know the map's frame ({frame}), so it is drawn as the plain one. The map keeps what it names.")
                    .with("frame", literal(frame))
            }
            Notice::Simplified { layer, count, reason } => Message::plural(
                "{n} painted area in the {layer} layer is drawn more simply than its brushes would: {reason}.",
                "{n} painted areas in the {layer} layer are drawn more simply than their brushes would. The first: {reason}.",
                *count,
            )
            .with("layer", literal(layer.english_name()))
            .with("reason", literal(reason)),
            Notice::Refused { layer, count, reason } => Message::plural(
                "{n} group of marks in the {layer} layer could not be drawn: {reason}",
                "{n} groups of marks in the {layer} layer could not be drawn; the first: {reason}",
                *count,
            )
            .with("layer", literal(layer.english_name()))
            .with("reason", literal(reason)),
            Notice::Placeholder { reference, missing, count } => placeholder_message(reference, *missing, *count),
            Notice::PatternGrey { role } => {
                Message::new("This look draws {role} in a pattern that cannot be shown yet, so it is plain grey.").with("role", literal(role.as_str()))
            }
            Notice::SymbolsTooLarge { layer, count } => Message::plural(
                "{n} placed symbol in the {layer} layer is too large to draw, so it is left out.",
                "{n} placed symbols in the {layer} layer are too large to draw, so they are left out.",
                *count,
            )
            .with("layer", literal(layer.english_name())),
            Notice::Uncoloured { pack, count } => Message::plural(
                "{n} placed symbol from package {pack} is not drawn: this look gives its parts no colours.",
                "{n} placed symbols from package {pack} are not drawn: this look gives their parts no colours.",
                *count,
            )
            .with("pack", literal(pack)),
            Notice::Undrawable { layer, what, count, reason } => Message::plural(
                "{n} object of {what} in the {layer} layer could not be drawn: {reason}",
                "{n} objects of {what} in the {layer} layer could not be drawn; the first: {reason}",
                *count,
            )
            .with("what", literal(what.english()))
            .with("layer", literal(layer.english_name()))
            .with("reason", literal(reason)),
            Notice::MouthsUnbroken { count, reason, rivers } => Message::plural(
                "{n} river mouth does not open into its water, that of {rivers}: {reason}",
                "{n} river mouths do not open into their water, those of {rivers}; the first: {reason}",
                *count,
            )
            .with("rivers", named(rivers, rivers.len() as u64, ids))
            .with("reason", literal(reason)),
            Notice::SourcesUnbroken { count, reason, rivers } => Message::plural(
                "{n} river source does not open from its water, that of {rivers}: {reason}",
                "{n} river sources do not open from their water, those of {rivers}; the first: {reason}",
                *count,
            )
            .with("rivers", named(rivers, rivers.len() as u64, ids))
            .with("reason", literal(reason)),
            Notice::EmptyRealms { layer, count } => Message::plural(
                "{n} realm in the {layer} layer shows nothing: no land lies inside it.",
                "{n} realms in the {layer} layer show nothing: no land lies inside them.",
                *count,
            )
            .with("layer", literal(layer.english_name())),
            Notice::RealmColour { role } => {
                Message::new("The look has no colour for {role}, so realms in {role} are drawn in a stand-in colour.").with("role", literal(role))
            }
            Notice::BiomeColour { role } => {
                Message::new("The look has no colour for {role}, so biomes in {role} are drawn in a stand-in colour.").with("role", literal(role))
            }
            Notice::SurfaceColour { role } => {
                Message::new("The look has no colour for {role}, so ground in {role} is drawn in a stand-in colour.").with("role", literal(role))
            }
            Notice::BordersNotDrawn { layer, count, reason } => Message::plural(
                "{n} realm border in the {layer} layer is not drawn: {reason}",
                "{n} realm borders in the {layer} layer are not drawn; the first: {reason}",
                *count,
            )
            .with("layer", literal(layer.english_name()))
            .with("reason", literal(reason)),
            Notice::NoBridge { layer, count, why } => why.message(*count).with("layer", literal(layer.english_name())),
            Notice::PlaceKey { why } => why.message(),
            Notice::NoPointerLine { layer, count, reason } => Message::plural(
                "{n} label in the {layer} layer is drawn without its pointer line: it could not be worked out ({reason}).",
                "{n} labels in the {layer} layer are drawn without their pointer lines: they could not be worked out; the first: {reason}.",
                *count,
            )
            .with("layer", literal(layer.english_name()))
            .with("reason", literal(reason)),
            Notice::RiversAtSea { layer, count } => Message::plural(
                "{n} river in the {layer} layer shows nothing: no land lies under it.",
                "{n} rivers in the {layer} layer show nothing: no land lies under them.",
                *count,
            )
            .with("layer", literal(layer.english_name())),
            Notice::OverLakes { reason } => {
                Message::new("Rivers and realms are drawn over lakes: the lakes could not be taken out of the land ({reason}).").with("reason", literal(reason))
            }
            Notice::MissingFont { font, count, .. } => Message::plural(
                "{n} label is not drawn: its style's fonts are not loaded: {font}.",
                "{n} labels are not drawn: their style's fonts are not loaded: {font}.",
                *count,
            )
            .with("font", literal(font)),
            Notice::NoFonts { count, .. } => Message::plural(
                "{n} label is not drawn: fonts for labels are not available here yet.",
                "{n} labels are not drawn: fonts for labels are not available here yet.",
                *count,
            ),
            Notice::BlankLabels { layer, count } => Message::plural(
                "{n} label in the {layer} layer shows nothing: its text is only spaces.",
                "{n} labels in the {layer} layer show nothing: their text is only spaces.",
                *count,
            )
            .with("layer", literal(layer.english_name())),
            Notice::LabelsPlainer { layer, count, reason, labels } => Message::plural(
                "{n} name in the {layer} layer, {labels}, is drawn more simply than asked: {reason}.",
                "{n} names in the {layer} layer are drawn more simply than asked: {labels}. The first: {reason}.",
                *count,
            )
            .with("labels", named(labels, *count, ids))
            .with("layer", literal(layer.english_name()))
            .with("reason", literal(reason)),
            Notice::LabelWarnings { layer, count, reason, labels } => Message::plural(
                "{n} name in the {layer} layer, {labels}, may not look as you want: {reason}",
                "{n} names in the {layer} layer may not look as you want: {labels}. The first: {reason}",
                *count,
            )
            .with("labels", named(labels, *count, ids))
            .with("layer", literal(layer.english_name()))
            .with("reason", literal(reason)),
            Notice::LowContrast { style, hundredths, .. } => Message::new(
                "Names in the style {style} are hard to read: their letters and the edge round them are too alike in brightness ({ratio} to 1; at least {min} to 1 reads easily).",
            )
            .with("style", literal(style))
            .with("ratio", f64::from(*hundredths) / 100.0)
            .with("min", MIN_CONTRAST),
            Notice::JunctionSeam { layer, count, reason } => Message::plural(
                "{n} place where roads meet in the {layer} layer shows a line across it: {reason}.",
                "{n} places where roads meet in the {layer} layer show a line across them. The first: {reason}.",
                *count,
            )
            .with("layer", literal(layer.english_name()))
            .with("reason", literal(reason)),
            Notice::JunctionOpacity { layer, count } => Message::plural(
                "{n} road junction in the {layer} layer joins a road over a faded road below it, so a faint seam can show there.",
                "{n} road junctions in the {layer} layer join a road over a faded road below it, so a faint seam can show there.",
                *count,
            )
            .with("layer", literal(layer.english_name())),
            Notice::CoastLeftOut { layer, count, reason } => Message::plural(
                "Coast ripples and shallows are left out around {n} land area in the {layer} layer: {reason}.",
                "Coast ripples and shallows are left out around {n} land areas in the {layer} layer; the first: {reason}.",
                *count,
            )
            .with("layer", literal(layer.english_name()))
            .with("reason", fantasymapcraft_base::Arg::Text(reason.clone())),
            Notice::CoastNearLimits { layer, count } => Message::plural(
                "Coast ripples and shallows are left out around {n} land area in the {layer} layer: it lies within their reach of the edge of the map's limits.",
                "Coast ripples and shallows are left out around {n} land areas in the {layer} layer: they lie within their reach of the edge of the map's limits.",
                *count,
            )
            .with("layer", literal(layer.english_name())),
            Notice::FlatPaper { reason } => Message::new("The paper is shown as a plain flat sheet: {reason}").with("reason", literal(reason)),
            Notice::OtherLook { named: Some(named), drawn } => {
                Message::new("The map's look, {named}, is not here: the map is shown in {drawn}.").with("named", literal(named)).with("drawn", literal(drawn))
            }
            Notice::OtherLook { named: None, drawn } => {
                Message::new("The map mixes several looks, which is not drawn yet: it is shown in {drawn}.").with("drawn", literal(drawn))
            }
            Notice::LookOverridesNotDrawn => Message::new("The map sets how clear its grid is for itself, but it draws no grid."),
            Notice::GridNotDrawn => {
                Message::new("This map was made before things on Battle maps were sized in cells, so its grid is not drawn: its props would not fit the cells.")
            }
            Notice::GridThinned { every } => Message::new(
                "This map's cells are too small to draw every line of its grid: one line in {every} is drawn each way.",
            )
            .with("every", fantasymapcraft_base::Arg::Int(i64::try_from(*every).unwrap_or(i64::MAX))),
            Notice::OtherLookVersion { look, named, drawn } => {
                Message::new("The map's look, {look}, is shown as version {drawn} of its package has it: the map was made with version {named}.")
                    .with("look", literal(look))
                    .with("drawn", literal(&drawn.to_string()))
                    .with("named", literal(&named.to_string()))
            }
            Notice::OtherPackVersion { pack, named, drawn } => {
                Message::new("Symbols, names or a border from the package {pack} are shown as its version {drawn} has them: the map was made with version {named}.")
                    .with("pack", literal(pack))
                    .with("drawn", literal(&drawn.to_string()))
                    .with("named", literal(&named.to_string()))
            }
            Notice::PackNotHere { pack, name, version, copy, symbols, of, names, border } => {
                let number = |n: u64| Arg::Int(i64::try_from(n).unwrap_or(i64::MAX));
                let text = match (copy, *symbols > 0) {
                    (false, false) if *border && *names == 0 => {
                        "The package {pack}, which this map uses, is not here: its title box has a border of the program's own. The map keeps what it names."
                    }
                    (true, false) if *border && *names == 0 => {
                        "The package {pack}, which this map uses, is not here; another package that calls itself the same is, and is not used for it: its title box has a border of the program's own. The map keeps what it names."
                    }
                    (false, true) => {
                        "The package {pack}, which this map uses, is not here: {symbols} of its symbols are marked placeholders or left out ({of}), and {names} of its names are in plain letters. The map keeps what it names."
                    }
                    (false, false) => "The package {pack}, which this map uses, is not here: {names} of its names are in plain letters. The map keeps what it names.",
                    (true, true) => {
                        "The package {pack}, which this map uses, is not here; another package that calls itself the same is, and is not used for it: {symbols} symbols of the map are marked placeholders or left out ({of}), and {names} of its names are in plain letters. The map keeps what it names."
                    }
                    (true, false) => {
                        "The package {pack}, which this map uses, is not here; another package that calls itself the same is, and is not used for it: {names} names of the map are in plain letters. The map keeps what it names."
                    }
                };
                let pack = version.map_or_else(|| pack.clone(), |v| format!("{pack} {v}"));
                let pack = with_its_name(name.as_deref(), &pack);
                let message = Message::new(text).with("pack", Arg::Literal(pack)).with("names", number(*names));
                if *symbols == 0 {
                    return message;
                }
                let mut some: Vec<&str> = of.iter().take(MISSING_NAMED).map(String::as_str).collect();
                if of.len() > MISSING_NAMED {
                    some.push("…");
                }
                message.with("symbols", number(*symbols)).with("of", literal(&some.join(", ")))
            }
            Notice::Redrawn { count, slots } => {
                // Without their families and finer kinds: `landmark.bridge.timber` is a bridge.
                let kinds: BTreeSet<&str> = slots.iter().map(|s| s.split('.').nth(1).unwrap_or(s)).collect();
                redrawn_message(*count, kinds.into_iter().map(str::to_owned).collect(), Arg::Literal)
            }
            Notice::PaperNotDrawn { what } => what.message(),
            Notice::NoRoomForRolls => {
                Message::new("This map is so large that no more paper fits beyond it for the rolls, so its paper is drawn flat.")
            }
            Notice::PlainPlan => Message::new(
                "This look lacks some of the colours walls and doors are drawn in, so they are drawn more simply: flat, without shadows, or an opening as a bare gap.",
            ),
            Notice::OpeningStateNotShown => Message::new(
                "An opening's state is kept but does not show: a window or an arch looks the same open, shut or locked, and a locked portcullis as a shut one.",
            ),
            Notice::PlanSimplified => Message::new(
                "Some walls meet too many others to be drawn in full: they are drawn plain, without their tops and shadows, and a floor whose pattern could not be cut is flat.",
            ),
            Notice::NoCorners => Message::new(
                "The frame's corner ornament is not drawn: no package this map draws from has one for this kind of map. The frame's lines meet at its corners instead.",
            ),
            Notice::NoRoomForCorners => Message::new(
                "The frame's corner ornament is not drawn: the frame lies too far inside the page's edge, or is too thick, to leave room for it. The frame's lines meet at its corners instead.",
            ),
            Notice::FlatRegions { layer } => {
                Message::new("Painted areas in the {layer} layer are shown as flat fills: their brush edges and texture are not drawn yet.")
                    .with("layer", literal(layer.english_name()))
            }
            Notice::RunsCombined => Message::new("Too many things are being edited at once, so the canvas draws them together: simplified."),
            Notice::NotDrawn { layer, what, count } => Message::plural(
                "{n} object of {what} in the {layer} layer is not drawn yet.",
                "{n} objects of {what} in the {layer} layer are not drawn yet.",
                *count,
            )
            .with("what", literal(what.english()))
            .with("layer", literal(layer.english_name())),
            Notice::NoRoom { layer, what, count } => Message::plural(
                "{n} object of {what} in the {layer} layer is not drawn: too little memory is left to draw it.",
                "{n} objects of {what} in the {layer} layer are not drawn: too little memory is left to draw them.",
                *count,
            )
            .with("what", literal(what.english()))
            .with("layer", literal(layer.english_name())),
        }
    }
}

/// A built list, its runs (one static run without a partition) and what it does not show yet.
#[derive(Clone, Debug, PartialEq)]
pub struct Built {
    pub list: DisplayList,
    pub runs: Vec<Run>,
    /// Sorted, without repeats.
    pub notices: Vec<Notice>,
    /// What clips the layers of the map itself, between its paper and its Finish layer: the sheet, what a frame that ends the map
    /// leaves of it, or nothing.
    pub content_clip: Option<crate::ClipRef>,
}

/// The display list of `view` in `look` at `lod`, culled to `region` and cut at `partition`'s
/// targets, without brushes: regions as flat fills, marks not drawn (see the [module](self)
/// docs). Placed symbols resolve in the view's loaded packs (`build/instances.rs`). Charges `work` one step per item and one per vertex before copying any geometry; refused if
/// the look is for another map kind or is not valid.
pub fn build_display_list(view: View<'_>, look: &Look, lod: Lod, region: GridRect, partition: &Partition, work: &mut Work<'_>) -> Result<Built, DeriveError> {
    build(view, look, (None, &LeaveOut::NOTHING, None, None, false), lod, region, partition, work).map(|(built, _)| built)
}

/// What a list may leave out that the look or map draws: coast treatments, water lines, the fades of soft edges and the paper's marks and travel grid
/// (for picking) and/or a small, bounded, sorted set of objects (e.g. symbols drawn changed in an editor overlay while a
/// change lasts, #676). No notice comes back for what is left out; with no objects left out, the
/// list is identical to today's, byte for byte.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LeaveOut {
    /// The land layer's coast treatments (ripples, shallows, hatching; D187): a list made to pick
    /// from leaves them out, since a pick never hits a consequence (a treatment is not the
    /// object) and working one out costs time and memory for nothing picked.
    pub coast_treatments: bool,
    /// The coasts' water lines, for the same reason: a consequence too, and worked out along a
    /// land's whole coast (#337).
    pub water_lines: bool,
    /// The paper's marks and grain (D240) and a travel grid, for the same reason: they are no object's, and an aged
    /// sheet's contours outweigh the rest of a small map's list. The sheet's fill and the clip to
    /// it stay.
    pub paper_marks: bool,
    /// The fades of soft edges, a biome's and a Battle map's ground's, and the shadow of its rock: what is stored ends where the colour is
    /// whole, and what is picked, marked and measured is that.
    pub fades: bool,
    /// Objects left out of the list, sorted and without repeats (at most [`MAX_LEAVE_OUT`]).
    objects: Vec<ObjectId>,
}

impl LeaveOut {
    /// Everything the look asks for is drawn: [`build_display_list`]'s lists.
    pub const NOTHING: LeaveOut = LeaveOut { coast_treatments: false, water_lines: false, paper_marks: false, fades: false, objects: Vec::new() };
    /// What a list made for picking leaves out: the hit index's and its whole-drawing check's
    /// (`tools`). The canvas draws coast treatments it works out ahead instead
    /// ([`build_display_list_given`], R5 CO1b B2 step 5a-ii).
    pub const PICKING: LeaveOut = LeaveOut { coast_treatments: true, water_lines: true, paper_marks: true, fades: true, objects: Vec::new() };

    /// Leaves out `ids` (sorted, without repeats); refused past [`MAX_LEAVE_OUT`] (reading stops
    /// there).
    pub fn of_objects(ids: impl IntoIterator<Item = ObjectId>) -> Result<LeaveOut, DeriveError> {
        LeaveOut::NOTHING.with_objects(ids)
    }

    /// Leaves out `ids` as well as what `self` already leaves out (sorted, without repeats);
    /// refused past [`MAX_LEAVE_OUT`] (reading stops there).
    pub fn with_objects(mut self, ids: impl IntoIterator<Item = ObjectId>) -> Result<LeaveOut, DeriveError> {
        let mut set: BTreeSet<ObjectId> = self.objects.into_iter().collect();
        for id in ids {
            set.insert(id);
            if set.len() > MAX_LEAVE_OUT {
                return Err(DeriveError::TooMany { field: "left-out objects", max: steps(MAX_LEAVE_OUT) });
            }
        }
        self.objects = set.into_iter().collect();
        Ok(self)
    }

    /// The objects left out, in id order.
    pub fn objects(&self) -> &[ObjectId] {
        &self.objects
    }

    /// Whether object `id` is left out.
    pub fn contains(&self, id: ObjectId) -> bool {
        !self.objects.is_empty() && self.objects.binary_search(&id).is_ok()
    }
}

/// [`build_display_list`] without what `leave` names; with [`LeaveOut::NOTHING`] the same list.
pub fn build_display_list_leaving_out(
    view: View<'_>,
    look: &Look,
    leave: LeaveOut,
    lod: Lod,
    region: GridRect,
    partition: &Partition,
    work: &mut Work<'_>,
) -> Result<Built, DeriveError> {
    build(view, look, (None, &leave, None, None, false), lod, region, partition, work).map(|(built, _)| built)
}

/// The labels `ids` of `view`'s map drawn on a list of their own, each as the map's own list draws
/// it (its layer's name scale, the look's text styles and faces, its halo under its letters), with
/// the map rectangle they cover. Every halo lies under every label's letters here, as within one
/// of the map's layers; across core layers or translucent groups the map orders them by layer: what an editor draws over its map while a
/// name is moved (#782). A label not on the map, in a hidden core layer or node (or one at 0 %
/// opacity), or not drawn (its style or faces missing) is left out; `None` when none is drawn. No
/// notice comes back. At most [`MAX_LEAVE_OUT`] labels.
pub fn labels_list(view: View<'_>, look: &Look, ids: &[ObjectId], work: &mut Work<'_>) -> Result<Option<(DisplayList, GridRect)>, DeriveError> {
    if ids.len() > MAX_LEAVE_OUT {
        return Err(DeriveError::TooMany { field: "labels drawn alone", max: steps(MAX_LEAVE_OUT) });
    }
    let map = view.map;
    let (mut halos, mut letters) = (Vec::new(), Vec::new());
    labels_alone(view, look, |cx, notes| {
        for core in map.layers().iter().filter(|c| c.visible) {
            let mut hidden: BTreeSet<LayerId> = BTreeSet::new();
            for node in &core.nodes {
                work.spend(1)?;
                if !node.visible || node.opacity == 0 || node.parent.is_some_and(|p| hidden.contains(&p)) {
                    hidden.insert(node.id);
                    continue;
                }
                let NodeKind::Layer { objects } = &node.kind else { continue };
                let mut lay = label_layer(map, core.kind, node.id);
                for &id in objects.iter().filter(|id| ids.contains(id)) {
                    if let Some(Payload::Label(label)) = map.object(id).map(|o| o.payload()) {
                        labels::draw(cx, notes, &mut lay, work, id, label)?;
                    }
                }
                halos.append(&mut lay.halos);
                letters.append(&mut lay.items);
            }
        }
        Ok(())
    })?;
    halos.append(&mut letters);
    let Some(covers) = items_bounds(&halos) else { return Ok(None) };
    let list = DisplayList::new(halos, Default::default(), ViewId(0), Lod::FULL)?;
    Ok(Some((list, covers)))
}

/// Gives `each` the letters of each of `labels`, as `view`'s map draws that object in the core and user layer beside it, whether or
/// not that is shown: without halo and pointer line, in map quanta. One that has none (its style or faces are missing, it is blank) is
/// left out. Each is charged to `work`; where that stops it, those before were given.
pub fn label_letters(
    view: View<'_>,
    look: &Look,
    labels: impl IntoIterator<Item = (CoreKind, LayerId, ObjectId)>,
    work: &mut Work<'_>,
    each: &mut dyn FnMut(ObjectId, &fantasymapcraft_geom::MultiPolygon),
) -> Result<(), DeriveError> {
    labels_alone(view, look, |cx, notes| {
        for (core, node, id) in labels {
            let Some(Payload::Label(label)) = view.map.object(id).map(|o| o.payload()) else { continue };
            let mut lay = label_layer(view.map, core, node);
            labels::draw_on(cx, notes, &mut lay, work, id, label, labels::Stand::Alone)?;
            for item in &lay.items {
                if let Item::Group { items, .. } = item
                    && let Some(run) = items.iter().find_map(|i| if let Item::Glyphs { run } = i { Some(run) } else { None })
                {
                    each(id, run.ink());
                }
            }
        }
        Ok(())
    })
}

/// Runs `draw` with what labels of `view`'s map in `look` are drawn with, wherever they lie, and nothing else is.
fn labels_alone(view: View<'_>, look: &Look, draw: impl FnOnce(&Cx<'_, '_>, &mut Notes<'_>) -> Result<(), DeriveError>) -> Result<(), DeriveError> {
    let map = view.map;
    look.validate()?;
    if look.mode != mode_of(map.kind()) {
        return Err(DeriveError::WrongLook { map: map.kind(), look: look.mode });
    }
    let limits = map.meta().limits;
    let e = limits.max_extent_quanta();
    let own = looks::look_pack(Some(map), view.packs, look).and_then(|i| view.packs.get(i));
    let palette = looks::painted(own.and_then(|p| p.look_palette(look)), look.mode, &map.look().overrides);
    let asked = [LookGroup::Symbols, LookGroup::Text].map(|g| looks::asked(Some(map), view.packs, Some(look), g));
    let [symbols, texts] = &asked;
    let cx = Cx {
        map,
        brushes: None,
        region: GridRect::new(fantasymapcraft_geom::GridPoint::new(-e, -e), fantasymapcraft_geom::GridPoint::new(e, e)),
        limits,
        min_feature: Mu(map.meta().min_feature_mu),
        paper_seed: map.paper().map_or(map.meta().seed, |p| p.seed),
        packs: view.packs,
        symbols,
        texts,
        palette: palette.as_deref(),
        look_theme: own.filter(|p| texts.asks(view.packs, p)).and_then(|p| p.look_theme(look).map(|t| (t, p))),
        fonts: view.fonts,
        workers: view.workers,
        coast_treatments: false,
        leave: &LeaveOut::NOTHING,
        given: None,
        lands: None,
        host: false,
        settings: given::LandSettings::painted(),
    };
    draw(&cx, &mut Notes::new(look, &map.look().overrides))
}

/// User layer `node` of core layer `kind` with nothing drawn yet, to draw labels on.
fn label_layer(map: &Map, kind: CoreKind, node: LayerId) -> Layer {
    Layer {
        node,
        symbol_scale: map.effective_scale(node, false),
        name_scale: map.effective_scale(node, true),
        kind,
        items: Vec::new(),
        lines: Vec::new(),
        fill: None,
        ink: None,
        line_ink: None,
        water_style: None,
        water_reach: 0,
        coast_reach: 0,
        coast: None,
        set: None,
        casings: Vec::new(),
        casings_at: None,
        halos: Vec::new(),
        halos_at: None,
    }
}

/// The map rectangle a label's items (halos, letters, the groups holding them) cover.
fn items_bounds(items: &[Item]) -> Option<GridRect> {
    items
        .iter()
        .filter_map(|item| match item {
            Item::Path { geom, .. } => geom.bounds(),
            Item::Glyphs { run } => run.ink().bounds(),
            Item::Group { items, .. } => items_bounds(items),
            _ => None,
        })
        .reduce(GridRect::union)
}

/// [`build_display_list`] taking the coast treatments `given` ([`GivenCoast`]) where each was
/// made from what this build would make it from (the stored outline the land is drawn from, the
/// treatment, the level of detail, the limits and the budget; `build/coast.rs`'s module docs),
/// instead of working them out: the same list, item for item, paying for reading a given
/// treatment's index down to the region and cutting what lies near it (as `region::treat_in`
/// would cut its own) instead of for working it out. A treatment
/// not given, or not made from the same, is worked out as before; so is one for land within its
/// reach of the map's edge.
pub fn build_display_list_given(
    view: View<'_>,
    look: &Look,
    given: &GivenCoasts,
    lod: Lod,
    region: GridRect,
    partition: &Partition,
    work: &mut Work<'_>,
) -> Result<Built, DeriveError> {
    build(view, look, (None, &LeaveOut::NOTHING, Some(given), None, false), lod, region, partition, work).map(|(built, _)| built)
}

/// [`build_display_list_given`] without what `leave` names; with [`LeaveOut::NOTHING`] the same
/// list.
pub fn build_display_list_given_leaving_out(
    view: View<'_>,
    look: &Look,
    (given, leave): (&GivenCoasts, &LeaveOut),
    lod: Lod,
    region: GridRect,
    partition: &Partition,
    work: &mut Work<'_>,
) -> Result<Built, DeriveError> {
    build(view, look, (None, leave, Some(given), None, false), lod, region, partition, work).map(|(built, _)| built)
}

/// [`build_display_list`] with painted objects drawn with `brushes`: regions with their rough
/// edges, mark groups with their dry ink (see the [module](self) docs). Charges besides one step
/// per knot of every ribbon and per vertex of every outline evaluated, before evaluating it.
pub fn build_painted_list(
    view: View<'_>,
    look: &Look,
    brushes: &Brushes<'_>,
    lod: Lod,
    region: GridRect,
    partition: &Partition,
    work: &mut Work<'_>,
) -> Result<Built, DeriveError> {
    build(view, look, (Some(brushes), &LeaveOut::NOTHING, None, None, false), lod, region, partition, work).map(|(built, _)| built)
}

/// A painted list given lands ([`build_painted_list_given`]), and per land given anything,
/// whether it took the edge and the set given.
#[derive(Clone, Debug, PartialEq)]
pub struct BuiltWithLands {
    pub built: Built,
    /// Each land object something was given for whose edge the build drew or read (rivers and
    /// realms read the land of a hidden layer too; `set` is then `false`).
    pub used: BTreeMap<ObjectId, LandUse>,
}

/// [`build_painted_list`] with lands' rough edges and consequence sets (water line, coast
/// treatment) worked out ahead (`build/given.rs`, #328), at `lands`' settings: a given edge or set
/// is taken where its key equals the one this build works out for the land ([`land_keys`]), and
/// drawn as the build would draw what it works out, shore tips included (a set's treatment cut to
/// the region, as `region::treat_in` would cut its own); one whose key differs is not used, and
/// the land is drawn as if nothing were given. With nothing given, and the settings of
/// [`LandSettings::painted`], the same list as [`build_painted_list`]. Drawn with `brushes` and
/// `lands` (one argument, as `build_painted_list`'s brushes are).
pub fn build_painted_list_given(
    view: View<'_>,
    look: &Look,
    (brushes, lands): (&Brushes<'_>, &GivenLands),
    lod: Lod,
    region: GridRect,
    partition: &Partition,
    work: &mut Work<'_>,
) -> Result<BuiltWithLands, DeriveError> {
    build(view, look, (Some(brushes), &LeaveOut::NOTHING, None, Some(lands), false), lod, region, partition, work)
        .map(|(built, used)| BuiltWithLands { built, used })
}

/// A host's list (the canvas's, #328 PR 4a): [`build_painted_list_given`] that never works a
/// land's edge or coast treatment out, so a frame or a tile never waits for one. A land drawn
/// from the edge `lands` gives it, when its key is this build's, is drawn rough, and one given
/// refused is drawn flat and said, as a painted list draws them; a land given none for its key
/// (missing, or made for an older land) is drawn flat from its stored outline, unsaid (the host
/// says it is still working the edge out). A rough land's coast treatment is that of the set
/// `lands` gives for its edge; a flat one's the one `coasts` gives for the stored outline (as
/// [`build_display_list_given`] with [`GivenCoasts::only_given`] takes them, whatever `coasts`
/// says); one not given is left out, unsaid. Mark groups are
/// left out, as a flat list leaves them ([`Notice::NotDrawn`]). `used` has every land drawn, and
/// [`LandUse::derived`] is never set.
pub fn build_host_list(
    view: View<'_>,
    look: &Look,
    (brushes, lands, coasts): (&Brushes<'_>, &GivenLands, &GivenCoasts),
    lod: Lod,
    region: GridRect,
    partition: &Partition,
    work: &mut Work<'_>,
) -> Result<BuiltWithLands, DeriveError> {
    build(view, look, (Some(brushes), &LeaveOut::NOTHING, Some(coasts), Some(lands), true), lod, region, partition, work)
        .map(|(built, used)| BuiltWithLands { built, used })
}

/// [`build_host_list`] without what `leave` names; with [`LeaveOut::NOTHING`] the same list.
pub fn build_host_list_leaving_out(
    view: View<'_>,
    look: &Look,
    (brushes, lands, coasts, leave): (&Brushes<'_>, &GivenLands, &GivenCoasts, &LeaveOut),
    lod: Lod,
    region: GridRect,
    partition: &Partition,
    work: &mut Work<'_>,
) -> Result<BuiltWithLands, DeriveError> {
    build(view, look, (Some(brushes), leave, Some(coasts), Some(lands), true), lod, region, partition, work).map(|(built, used)| BuiltWithLands { built, used })
}

fn build(
    view: View<'_>,
    look: &Look,
    // Drawn with these brushes (none: flat), leaving out what `leave` names, with the coast
    // treatments given (flat and host lists) and the lands given (painted lists), as a host's
    // list (`host`: nothing worked out, [`build_host_list`]).
    (brushes, leave, given, lands, host): (Option<&Brushes<'_>>, &LeaveOut, Option<&GivenCoasts>, Option<&GivenLands>, bool),
    lod: Lod,
    region: GridRect,
    partition: &Partition,
    work: &mut Work<'_>,
) -> Result<(Built, BTreeMap<ObjectId, LandUse>), DeriveError> {
    let map = view.map;
    let asked = [LookGroup::Symbols, LookGroup::Text].map(|g| looks::asked(Some(map), view.packs, Some(look), g));
    let [symbols, texts] = &asked;
    let own = looks::look_pack(Some(map), view.packs, look).and_then(|i| view.packs.get(i));
    let palette = looks::painted(own.and_then(|p| p.look_palette(look)), look.mode, &map.look().overrides);
    let cx = Cx {
        map,
        brushes,
        region,
        limits: map.meta().limits,
        min_feature: Mu(map.meta().min_feature_mu),
        paper_seed: map.paper().map_or(map.meta().seed, |p| p.seed),
        packs: view.packs,
        symbols,
        texts,
        palette: palette.as_deref(),
        look_theme: own.filter(|p| texts.asks(view.packs, p)).and_then(|p| p.look_theme(look).map(|t| (t, p))),
        fonts: view.fonts,
        workers: view.workers,
        coast_treatments: !leave.coast_treatments,
        leave,
        given,
        lands,
        host,
        settings: lands.map_or_else(LandSettings::painted, |l| *l.settings()),
    };
    look.validate()?;
    if look.mode != mode_of(map.kind()) {
        return Err(DeriveError::WrongLook { map: map.kind(), look: look.mode });
    }
    let mut notes = Notes::new(look, &map.look().overrides);
    notes.instances = instances::State::of(Some(map), view.packs, look, given.and_then(GivenCoasts::shared_sheets));
    notes.colours.notices.extend(looks::notice(map, view.packs, look));
    notes.colours.notices.extend(grid::notice(map));

    let (sheet, clip) = paper::sheet_and_clip(&cx, &mut notes, work)?;
    // A frame that ends the map cuts its layers, not its paper nor what finishes it.
    let ended = finish::ended(&cx, &mut notes, work, sheet.as_ref().map(paper::Sheet::region), clip.is_some())?;
    let content = ended.as_ref().map(|e| e.clip).or(clip);

    let layers = map.layers();
    let total = steps(layers.len());
    let mut groups: Vec<Item> = Vec::new();
    let mut counted = Counted::new();
    for (done, core) in (0u64..).zip(layers) {
        work.report(done, total);
        work.spend(1)?;
        // The travel grid, the Finish layer's, beneath the names: they are read over it.
        if core.kind == CoreKind::WorldNames
            && let Some(grid) = travel_grid::draw(&cx, &mut notes, work, content)?
        {
            work.hold(items_bytes(std::slice::from_ref(&grid)))?;
            groups.push(grid);
        }
        if !core.visible {
            continue;
        }
        let style = notes.colours.style(core.kind);
        let (water_style, coast_style) =
            (style.and_then(|s| s.water_line).filter(|_| !leave.water_lines), style.and_then(|s| s.coast).filter(|_| !leave.coast_treatments));
        // What given lands' consequence sets are checked against (#328), from the same style.
        let set = lands.map(|_| given::set_key(style, map, &cx.settings));
        // A table the look's own check passed is never refused here (`coast_treatment`): one
        // that is anyway is said, and the layer drawn without it.
        let coast = match coast_style.map(|c| (coast::flat_treatment(&c, map), c.shallows.map(|s| s.colour))) {
            Some((Ok(t), shallows)) => Some((t, shallows)),
            Some((Err(e), _)) => {
                notes.plain_by(core.kind, format!("its coast treatment could not be drawn ({})", e.message().english()));
                None
            }
            None => None,
        };
        let mut lay = Layer {
            node: core.insert_into,
            symbol_scale: 1.0,
            name_scale: 1.0,
            kind: core.kind,
            items: Vec::new(),
            lines: Vec::new(),
            fill: None,
            ink: None,
            line_ink: None,
            water_style,
            water_reach: water_style.map_or(0, |w| (((w.distance + w.width) * 1024.0).ceil() as i64).saturating_add(8)),
            coast_reach: coast.as_ref().map_or(0, |(t, _)| t.reach()),
            coast,
            set,
            casings: Vec::new(),
            casings_at: None,
            halos: Vec::new(),
            halos_at: None,
        };
        if core.kind.is_paper() {
            paper::draw(&cx, &mut notes, &mut lay, work, sheet.as_ref(), ended.as_ref().map(|e| &e.page))?;
        }
        if matches!(core.kind, CoreKind::CityGround | CoreKind::BattleGround) {
            surfaces::ground(&cx, &mut notes, &mut lay, work)?;
        }
        // A Battle map's rooms are floored under the layer's own objects (R7 B0).
        if core.kind == CoreKind::BattleFloors {
            wall_plans::floors(&cx, &mut notes, &mut lay, work)?;
        }
        // And its walls opened, under what the layer places by hand.
        if core.kind == CoreKind::BattleOpenings {
            wall_plans::openings(&cx, &mut notes, &mut lay, work)?;
        }
        if core.kind == CoreKind::BattleGrid {
            grid::draw(&cx, &mut notes, &mut lay, work)?;
        }
        counted.grow(&notes, &lay, work)?;
        // Parents come before their children (doc's layer tree), so one pass finds every node
        // hidden by itself or by a group it is in.
        // A node at 0 % opacity draws nothing either, its content included (R5 LO1).
        let mut hidden: BTreeSet<LayerId> = BTreeSet::new();
        // Road junctions (R5 LI5b): who is drawn at each, their arms and dash cuts, before the
        // walk.
        junctions::prepare(&cx, &mut notes, core, work)?;
        let mut composer = layers::Composer::new(core);
        for node in &core.nodes {
            work.spend(1)?;
            if !node.visible || node.opacity == 0 || node.parent.is_some_and(|p| hidden.contains(&p)) {
                hidden.insert(node.id);
                continue;
            }
            let NodeKind::Layer { objects } = &node.kind else { continue };
            if objects.is_empty() || (!cx.leave.objects().is_empty() && objects.iter().all(|&id| cx.leaves_out(id))) {
                continue;
            }
            lay.node = node.id;
            lay.symbol_scale = map.effective_scale(node.id, false);
            lay.name_scale = map.effective_scale(node.id, true);
            composer.enter(node.id, &mut notes, &mut lay, work)?;
            counted.moved(&notes, &lay, work)?;
            let cast = lay.lines.len();
            let mut trees_from = None;
            let mut biomes = Vec::new();
            // Standing symbols in painter's order (`build/instances.rs`).
            let drawing = instances::Drawing { map, packs: view.packs, leave: cx.leave, palette: cx.palette, scale: lay.symbol_scale };
            let objects = instances::drawing_order(&drawing, &mut notes.instances.resolver, objects, work)?;
            for &id in objects.iter() {
                // Every object costs a step, drawn or not, so cancellation is seen on any map.
                work.spend(1)?;
                let object = map.object(id).ok_or(DeriveError::MissingObject { id })?;
                // Whether that one is drawn here or not, so the shadows are in one place in every part of the map.
                if trees_from.is_none()
                    && let Payload::Instance { choice, .. } = object.payload()
                    && shadow_apart(core.kind, view.packs, choice)
                {
                    trees_from = Some(lay.items.len());
                }
                if cx.leaves_out(id) {
                    continue;
                }
                // Biomes colour the layer's land, so they are drawn over all of it (`build/biomes.rs`).
                if matches!(object.payload(), Payload::Biome(_)) {
                    biomes.push((id, object));
                } else {
                    draw_in_room(&cx, &mut notes, &mut lay, work, &mut counted, (id, object))?;
                }
            }
            for (id, object) in biomes {
                draw_in_room(&cx, &mut notes, &mut lay, work, &mut counted, (id, object))?;
            }
            if let Some(from) = trees_from {
                layers::one_shadow(&mut lay, cast, (core.kind != CoreKind::BattleTrees).then_some(from));
                counted.moved(&notes, &lay, work)?;
            }
        }
        composer.finish(&mut notes, &mut lay, work)?;
        let mut items = layers::compose(&mut lay);
        counted.moved(&notes, &lay, work)?;
        // Joins across composed groups: their patches, once the walk has placed every casing.
        let before = work.in_a_room().then(|| items_bytes(&items)).flatten().unwrap_or(0);
        junctions::patch(&cx, &mut notes, core.kind, &mut items, work)?;
        if work.in_a_room() {
            work.hold(items_bytes(&items).map(|after| after.saturating_sub(before)))?;
        }
        if !items.is_empty() {
            notes.count_items(1, work)?;
            items.shrink_to_fit();
            let clip = if core.kind.is_paper() || matches!(core.kind, CoreKind::WorldFinish | CoreKind::CityFinish) { clip } else { content };
            groups.push(Item::Group { layer: core.kind, object: None, consequence: false, opacity: Opacity::OPAQUE, clip, items });
        }
    }
    // Over everything (D240): the paper's marks after every layer, unless the paper is hidden. A
    // core group's own clip is the map's clip to paper and nothing else (the canvas masks the land
    // by it), so the marks' clip to the sheet goes on a group inside, with the core group's clip.
    if map.settings().paper_marks().over_all
        && let Some(sheet) = &sheet
        && let Some(core) = layers.iter().find(|c| c.kind.is_paper() && c.visible)
        && let Some(group) = paper::marks(&cx, &mut notes, work, sheet, core.kind, None)?
    {
        notes.count_items(1, work)?;
        work.hold(items_bytes(std::slice::from_ref(&group)))?;
        groups.push(Item::Group { layer: core.kind, object: None, consequence: false, opacity: Opacity::OPAQUE, clip, items: vec![group] });
    }
    work.report(total, total);
    // The progress sink may have cancelled.
    work.check()?;

    let (items, mut runs) = partition::cut(groups, &partition.targets);
    let mut notices = notes.colours.notices;
    if runs.len() > MAX_RUNS
        && let Some(first) = runs.iter().position(|r| r.kind != RunKind::Static || r.consequence)
    {
        let start = runs.get(first).map_or(0, |r| r.items.start);
        runs.truncate(first);
        runs.push(Run { kind: RunKind::Combined, items: start..items.len(), consequence: false });
        notices.insert(Notice::RunsCombined);
    }
    let list = DisplayList::new(items, notes.defs, view.id, lod)?;
    // Those for want of a pack are told with that pack, over the whole map.
    let of_absent = |u: &crate::PlaceholderUse<'_>| u.placeholder.missing() == Missing::NoPack;
    notices.extend(list.placeholders().filter(|u| !of_absent(u)).map(|u| Notice::Placeholder {
        reference: u.placeholder.reference().to_owned(),
        missing: u.placeholder.missing(),
        count: u.uses,
    }));
    notices.extend(absent::notices(&cx, &mut notes.instances.resolver, list.placeholders().any(|u| of_absent(&u)), work)?);
    notices.extend(looks::used_notices(map, view.packs, look, notes.instances.slot_packs.iter().chain(notes.labels.style_packs()).copied()));
    notices.extend(looks::pinned_notices(map, view.packs, look, &notes.instances.pinned_packs));
    let (redrawn, slots) = &notes.instances.redrawn;
    if *redrawn > 0 {
        notices.insert(Notice::Redrawn { count: *redrawn, slots: slots.iter().map(|s| s.as_str().to_owned()).collect() });
    }
    notices.extend(notes.instances.greyed.iter().map(|&role| Notice::PatternGrey { role }));
    notices.extend(notes.instances.too_large.iter().map(|(&layer, &count)| Notice::SymbolsTooLarge { layer, count }));
    notices.extend(notes.instances.uncoloured.iter().map(|(pack, &count)| Notice::Uncoloured { pack: pack.clone(), count }));
    notices.extend(notes.not_drawn.into_iter().map(|((layer, what), count)| Notice::NotDrawn { layer, what, count }));
    notices.extend(notes.no_room.into_iter().map(|((layer, what), count)| Notice::NoRoom { layer, what, count }));
    notices.extend(notes.missing.into_iter().map(|brush| Notice::UnknownBrush { brush }));
    notices.extend(notes.conflicting.into_iter().map(|(brush, packs)| Notice::ConflictingBrush { brush, packs }));
    notices.extend(notes.simplified.into_iter().map(|(layer, (count, reason))| Notice::Simplified { layer, count, reason }));
    notices.extend(notes.refused.into_iter().map(|(layer, (count, reason))| Notice::Refused { layer, count, reason }));
    notices.extend(notes.coast_left_out.into_iter().map(|(layer, (count, reason))| Notice::CoastLeftOut { layer, count, reason }));
    notices.extend(notes.coast_near_limits.into_iter().map(|(layer, count)| Notice::CoastNearLimits { layer, count }));
    notices.extend(notes.lines.notices());
    notices.extend(notes.no_bridge.into_iter().map(|(layer, (count, why))| Notice::NoBridge { layer, count, why }));
    notices.extend(notes.key.into_iter().map(|why| Notice::PlaceKey { why }));
    if notes.second_keys > 0 {
        notices.insert(Notice::PlaceKey { why: PlaceKeyWhy::Second { count: notes.second_keys } });
    }
    notices.extend(notes.no_pointer.into_iter().map(|(layer, (count, reason))| Notice::NoPointerLine { layer, count, reason }));
    notices.extend(notes.realms.notices());
    notices.extend(notes.biomes.notices());
    notices.extend(notes.surfaces.notices());
    notices.extend(notes.labels.notices());
    notices.extend(notes.land.over_lakes.map(|reason| Notice::OverLakes { reason }));
    notices.extend(notes.junctions.notices());
    runs.shrink_to_fit();
    let mut notices: Vec<Notice> = notices.into_iter().collect();
    notices.shrink_to_fit();
    work.check()?;
    Ok((Built { list, runs, notices, content_clip: content }, notes.lands_used))
}

/// [`draw_object`] in the room `work` is given, if any, counting what the list keeps of it: left out, and noted, where it does not
/// fit and the list is one that goes on without ([`Work::leaving_out`]).
fn draw_in_room(
    cx: &Cx<'_, '_>,
    notes: &mut Notes<'_>,
    lay: &mut Layer,
    work: &mut Work<'_>,
    counted: &mut Counted,
    (id, object): (ObjectId, &Object),
) -> Result<(), DeriveError> {
    let before = work.is_leaving_out().then(|| notes.so_far(lay));
    let drawn = ask_room(work, || 0.0).and_then(|()| draw_object(cx, notes, lay, work, id, object)).and_then(|()| counted.grow(notes, lay, work));
    match (drawn, before) {
        (Err(e), Some(before)) if work.leaves_out(&e) => {
            notes.back_to(before, lay, id);
            let n = notes.no_room.entry((lay.kind, object.payload().kind())).or_default();
            *n = n.saturating_add(1);
            Ok(())
        }
        (drawn, _) => drawn,
    }
}

/// Draws one object of the layer `lay` by its payload kind: one arm per kind the builder draws, the
/// rest counted as not drawn (but junctions, fill areas and quarters, which draw nothing).
fn draw_object(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, lay: &mut Layer, work: &mut Work<'_>, id: ObjectId, object: &Object) -> Result<(), DeriveError> {
    match object.payload() {
        Payload::Painted { kind: PaintedKind::Region, painted } => regions::draw(cx, notes, lay, work, id, painted)?,
        Payload::Painted { kind: PaintedKind::MarkGroup, painted } if cx.brushes.is_some() && !cx.host => marks::draw(cx, notes, lay, work, id, painted)?,
        Payload::Instance { .. } => instances::draw(cx, notes, lay, work, id, object.payload(), &object.content().style)?,
        Payload::Line(line) => lines::draw(cx, notes, lay, work, id, line)?,
        Payload::Realm(realm) => realms::draw(cx, notes, lay, work, id, realm)?,
        Payload::Biome(biome) => biomes::draw(cx, notes, lay, work, id, biome)?,
        Payload::Surface(surface) => {
            notes.colours.notices.extend(Notice::not_drawn(cx.map, DrawnAs::Ground, &surface.drawn_as));
            surfaces::draw(cx, notes, lay, work, id, surface)?;
        }
        Payload::Wall(wall) => walls::draw(cx, notes, lay, work, id, wall)?,
        Payload::WallPlan(plan) => {
            if plan.drawing_refs().next().is_some() {
                work.spend(steps(plan.walls.len() + plan.rooms.len()))?;
                let walls = plan.walls.iter().filter_map(|w| Notice::not_drawn(cx.map, DrawnAs::Wall, &w.drawn_as));
                notes.colours.notices.extend(walls.chain(plan.rooms.iter().filter_map(|r| Notice::not_drawn(cx.map, DrawnAs::Floor, &r.drawn_as))));
            }
            wall_plans::draw(cx, notes, lay, work, id, plan)?;
        }
        Payload::Label(label) => {
            labels::draw(cx, notes, lay, work, id, label)?;
        }
        Payload::Decoration(Decoration::ScaleBar(bar)) => finish::scale_bar(cx, notes, lay, work, id, bar)?,
        Payload::Decoration(Decoration::PlaceKey(key)) => finish::place_key(cx, notes, lay, work, id, key)?,
        Payload::Decoration(Decoration::Title(title)) => title::draw(cx, notes, lay, work, id, title)?,
        Payload::Decoration(Decoration::Frame(frame)) => finish::frame(cx, notes, lay, work, id, frame)?,
        // A road junction draws nothing of its own (R5 LI5a, D112): the roads that meet there are
        // drawn from their steps, joined within a layer by its casings' order. Not a gap to report.
        Payload::Junction(_) => {}
        // A fill draws nothing of its own either: its symbols are instances, drawn as such.
        Payload::FillArea(_) => {}
        // Nor does a quarter: its houses and trees are instances too.
        Payload::Quarter(_) => {}
        other => {
            let n = notes.not_drawn.entry((lay.kind, other.kind())).or_default();
            // At most doc's MAX_OBJECTS, so this cannot reach the cap.
            *n = n.checked_add(1).unwrap_or(u64::MAX);
        }
    }
    Ok(())
}

/// What a key of places does not show as asked ([`Notice::PlaceKey`], R6 C8).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PlaceKeyWhy {
    /// The map is not a town, so it has no places to number: the key is not drawn.
    NotATown,
    /// The town has no places yet: the key shows its heading only.
    NoPlaces,
    /// The panel lists the first `listed` of `total` places, then how many more there are; the
    /// numbers on the map go up to `numbered`.
    LeftOut { listed: u64, numbered: u64, total: u64 },
    /// `count` more keys of places are not drawn: a map has one.
    Second { count: u64 },
}

impl PlaceKeyWhy {
    fn message(&self) -> Message {
        let n = |v: u64| Arg::Int(i64::try_from(v).unwrap_or(i64::MAX));
        match self {
            PlaceKeyWhy::NotATown => Message::new("The key of places is not drawn: only a town map has places to number."),
            PlaceKeyWhy::NoPlaces => Message::new(
                "The key of places lists no places yet: a building placed on its own, such as a landmark, or a square is numbered as soon as it is on the map.",
            ),
            PlaceKeyWhy::LeftOut { listed, numbered, total } => Message::new(
                "The key of places lists the first {listed} of the town's {total} places, then how many more there are; the map numbers the first {numbered}.",
            )
            .with("listed", n(*listed))
            .with("numbered", n(*numbered))
            .with("total", n(*total)),
            PlaceKeyWhy::Second { count } => Message::plural(
                "{n} more key of places is not drawn: a map has one, the first made.",
                "{n} more keys of places are not drawn: a map has one, the first made.",
                *count,
            ),
        }
    }
}

/// Why a place where a street meets water has no bridge ([`Notice::NoBridge`]).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NoBridgeWhy {
    /// The street runs along the water there, not across it.
    Along,
    /// The street ends in the water.
    Ends,
    /// The water there is wider than a bridge spans.
    TooLong,
    /// The street's bridges could not be worked out: `lines`' reason, in English.
    Unworkable(String),
    /// The town's water could not be worked out: `lines`' reason, in English.
    NoWater(String),
    /// A world road's river crossings could not be worked out: `lines`' reason, in English.
    Uncrossed(String),
    /// The world's rivers could not be worked out as one water: `lines`' reason, in English.
    NoRivers(String),
}

impl NoBridgeWhy {
    /// The notice for `count` places, the first of which has no bridge for this reason; `{layer}` is
    /// left for the caller.
    fn message(&self, count: u64) -> Message {
        let reason = |r: &String| Arg::Literal(r.clone());
        match self {
            NoBridgeWhy::Along => Message::plural(
                "{n} place where a street meets water in the {layer} layer has no bridge: the street runs along the water there, not across it.",
                "{n} places where a street meets water in the {layer} layer have no bridge; the first because the street runs along the water there, not across it.",
                count,
            ),
            NoBridgeWhy::Ends => Message::plural(
                "{n} place where a street meets water in the {layer} layer has no bridge: the street ends in the water.",
                "{n} places where a street meets water in the {layer} layer have no bridge; the first because the street ends in the water.",
                count,
            ),
            NoBridgeWhy::TooLong => Message::plural(
                "{n} place where a street meets water in the {layer} layer has no bridge: the water there is wider than a bridge spans.",
                "{n} places where a street meets water in the {layer} layer have no bridge; the first because the water there is wider than a bridge spans.",
                count,
            ),
            NoBridgeWhy::Unworkable(r) => Message::plural(
                "{n} street in the {layer} layer is drawn without bridges: they could not be worked out ({reason}).",
                "{n} streets in the {layer} layer are drawn without bridges: they could not be worked out; the first: {reason}.",
                count,
            )
            .with("reason", reason(r)),
            NoBridgeWhy::NoWater(r) => Message::plural(
                "The streets in the {layer} layer are drawn without bridges: the town's water could not be worked out ({reason}).",
                "The streets in the {layer} layer are drawn without bridges: the town's water could not be worked out ({reason}).",
                count,
            )
            .with("reason", reason(r)),
            NoBridgeWhy::Uncrossed(r) => Message::plural(
                "{n} road in the {layer} layer is drawn without its bridges and fords: they could not be worked out ({reason}).",
                "{n} roads in the {layer} layer are drawn without their bridges and fords: they could not be worked out; the first: {reason}.",
                count,
            )
            .with("reason", reason(r)),
            NoBridgeWhy::NoRivers(r) => Message::plural(
                "The roads in the {layer} layer are drawn without bridges or fords: the rivers could not be worked out ({reason}).",
                "The roads in the {layer} layer are drawn without bridges or fords: the rivers could not be worked out ({reason}).",
                count,
            )
            .with("reason", reason(r)),
        }
    }
}

/// What something of a map can be drawn as, of a pack, that this program does not draw (`drawn_as`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DrawnAs {
    Floor,
    Wall,
    /// An area of ground, and the ground of the whole map.
    Ground,
    MapGround,
}

impl Notice {
    /// The pack `id` as a notice names it: by what it calls itself, where the map keeps that, and its id.
    pub(super) fn pack_named(map: &Map, id: &fantasymapcraft_doc::RefId) -> String {
        with_its_name(looks::name_of(map, id), id.as_str())
    }

    /// [`Notice::DrawingFallback`] where something is drawn as `item`.
    pub(super) fn not_drawn(map: &Map, what: DrawnAs, item: &Option<fantasymapcraft_doc::PackItemRef>) -> Option<Notice> {
        item.as_ref().map(|item| Notice::DrawingFallback { what, pack: Notice::pack_named(map, &item.pack) })
    }
}
