//! The Land brush and the land layer's Eraser (the Sea brush: [`Brush::Sea`]) on the CPU path (R5 V4a): a brush's gesture on the canvas, stamped and
//! fed to the engine's stroke session, sealed at pen-up, its stored result computed by the
//! scheduler on the frame and committed in admission order (architecture §3.6; CONCEPT §2.8).
//!
//! **Brushes.** The Land and Sea brushes paint with the recipe of the [`Shore`] chosen (the
//! `basics` pack's `land-rocky`, `land-beach` or `land-ragged`) into
//! the land layer's painted land: the Land brush adds (`mode: add`), the Sea brush removes (`mode:
//! remove`; a lake is painted with the Sea brush, D148). A stroke goes into the newest painted land
//! object of the land layer; the Land brush makes a new one when there is none, and the Sea brush,
//! with no land to paint sea into, says so and paints nothing.
//!
//! **The River brush** (Water, R5 LI4, D55) is drawn the same way, by pointer or by keyboard and
//! stamped the same, but runs no stroke session: at pen-up its samples go to `river.brush` as one
//! edit (one undo step), which draws the crack and, from the sea, cuts the coast. Its size control
//! sets the crack's mouth width (`tools::river::brush::CRACK`'s, times its own factor); nothing is
//! drawn wet, so the canvas shows the path as a thin dashed line until the river is drawn.
//!
//! **The Biome brush** (Land, R5 BI1c) colours the land through `biome.paint`: [`super::biome`].
//!
//! **The spray brushes** (Terrain, R5 V5b1: Mountains, Hills, Low mountains, Soft hills, Forests, Scatter; the last two on a City
//! map's Ground and a Battle map's Trees too) are drawn the same way too, and place symbols along the stroke through `scatter.spray`: [`super::spray`].
//!
//! **Input stage A** (the feel rig's `input.rs`, presentation only): egui hands a frame's pointer
//! events over together, without times, so a frame's positional events are stamped by
//! [`Stamper`] on the host's monotonic clock, spread evenly before the frame's drain; the times
//! are synthetic. Each sample carries the brush's map-units-per-recipe-pixel scale, fixed at
//! pen-down (D213). The initial scale is taken once from the opening Fit view; `[` and `]`
//! scale the width in map units and the Hand's other pixel lengths in proportion. Display density
//! never changes it, nor does the zoom unless Keep size on screen is on (#654, [`Kept`]). Mouse
//! samples have no pressure (D48, D60).
//!
//! **The engine path.** Pen-down begins a `StrokeSession` (refused with the engine's reason: a
//! locked layer, a full stack); every frame's samples go through the Hand with
//! `StrokeSession::push`, which seals and continues a gesture past the per-stroke limit
//! (`StrokeEvent::Continued`: the sealed stroke joins History pending and the message is said);
//! pen-up seals. A sealed stroke is pending in History until it commits; its stored result is
//! computed by `Session::work` on the frame (`Editor::settle`), and its tiles are drawn again as
//! the view changes. On the GPU canvas the stroke is drawn wet from pen-down until its tiles show
//! it dry (R5 V4c, [`super::wet`]): each frame's samples are fed first, then the open stroke's
//! chain, its provisional tail and predicted tip go to its overlay, and at pen-up the Hand is
//! flushed and its finished chain goes to its overlay without the tip. On the CPU canvas nothing
//! is drawn wet (D135), and the status line says so; the canvas
//! shows the path so far as a thin dashed line, as it does when a frame is simplified.
//!
//! **The sample record** (decision C7): what each stroke fed, in order, with its brush, target and
//! resolved seed, as [`StrokeRecord`]; [`StrokeRecord::params`] is the same stroke as
//! `brush.stroke` takes it, which a test or a bug report replays through the CLI or MCP.

use std::collections::VecDeque;

use fantasymapcraft_base::{Explain, ObjectId, Sample, Tool};
use fantasymapcraft_doc::{CoreKind, LayerId, Map, PaintedKind, Payload};
use fantasymapcraft_engine::{Caller, StrokeEvent, StrokeOutput, StrokeSession, StrokeStart, StrokeTarget, TxState};
use serde_json::{Value, json};

use fantasymapcraft_tools::river::brush::CRACK;

use crate::app::{Editor, Focus, PendingEntry};
use crate::i18n::{message, tr, trf};
use crate::panels::form;

use super::erase::What;

/// The recipe both brushes paint a rocky shore with.
pub const LAND_RECIPE: &str = "land-rocky";
/// The version of each [`Shore::recipe`]: strokes, the cursor and the size readout name the same one.
pub const LAND_VERSION: u32 = 1;

/// The shore the Land and Sea brushes leave (R5 CO2 a5): which land tip draws the edge their
/// strokes own. It is each stroke's own, so one coast can have all three.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shore {
    Beach,
    Ragged,
    #[default]
    Rocky,
}

impl Shore {
    /// The three, with their names (translation keys).
    pub const ALL: [(Shore, &'static str); 3] = [(Shore::Beach, "Beach"), (Shore::Ragged, "Ragged"), (Shore::Rocky, "Rocky")];

    /// The brush recipe its strokes name.
    pub fn recipe(self) -> &'static str {
        match self {
            Shore::Beach => "land-beach",
            Shore::Ragged => "land-ragged",
            Shore::Rocky => LAND_RECIPE,
        }
    }

    /// What it looks like, a translation key.
    pub fn summary(self) -> &'static str {
        match self {
            Shore::Beach => "Beach: long, smooth curves.",
            Shore::Ragged => "Ragged: a torn, finely notched edge.",
            Shore::Rocky => "Rocky: crags and headlands.",
        }
    }
}
/// The strongest shore the Roughness slider gives, as the engine's
/// (`brush_model::ribbon::MAX_ROUGHNESS`): 400 %.
pub const MAX_ROUGHNESS: f64 = 4.0;

/// The former screen-size factor range (still River's); map-unit limits cover it at every
/// allowed view. One `[` or `]` step is multiplicative in map units.
pub const MIN_SIZE: f64 = 0.125;
pub const MAX_SIZE: f64 = 8.0;
pub const SIZE_STEP: f64 = 1.25;
/// The records kept: the last strokes' inputs.
pub const RECORDS: usize = 16;
/// How far back before a drain its events are spread at most, in milliseconds (two frames at
/// 60 Hz), and the spacing stamps keep when the clock leaves room (the Hand's shortest step).
const MAX_SPREAD_MS: f64 = 34.0;
const MIN_GAP_MS: f64 = 0.001;

/// A brush of a layer's tray: Land, Sea and Biome in the land layer, River in the water layer, the spray
/// brushes in the terrain layer, those of trees and of chosen symbols in a City map's ground and a Battle map's trees too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Brush {
    Land,
    /// The Eraser of the land layer: it takes land away, which leaves sea, bays and lakes (the Sea brush, as the engine's strokes know it).
    Sea,
    Biome,
    /// A Battle map's: grass, earth, bog and bare stone (`surface.paint`, as the two below).
    Ground,
    /// Water, shallow or deep.
    Water,
    /// A mass of rock: a cliff.
    Cliff,
    River,
    Mountains,
    Hills,
    LowMountains,
    HatchedMountains,
    FineMountains,
    SoftHills,
    BoldHills,
    Forests,
    OpenTrees,
    SlenderConifers,
    Pines,
    /// Rocks and boulders of a Battle map's Terrain.
    Rocks,
    Scatter,
    /// It takes symbols away ([`super::erase`]), in every layer they are placed in.
    Eraser,
}

impl Brush {
    pub const ALL: [Brush; 21] = [
        Brush::Land,
        Brush::Biome,
        Brush::Ground,
        Brush::Water,
        Brush::Cliff,
        Brush::River,
        Brush::Mountains,
        Brush::Hills,
        Brush::LowMountains,
        Brush::HatchedMountains,
        Brush::FineMountains,
        Brush::SoftHills,
        Brush::BoldHills,
        Brush::Forests,
        Brush::OpenTrees,
        Brush::SlenderConifers,
        Brush::Pines,
        Brush::Rocks,
        Brush::Scatter,
        Brush::Sea,
        Brush::Eraser,
    ];

    /// The Eraser of layer `core`, by what the layer holds; `None` where there is nothing it could rub out.
    pub(crate) fn eraser_of(core: CoreKind) -> Option<Brush> {
        [Brush::Sea, Brush::Eraser].into_iter().find(|b| b.is_for(core))
    }

    /// Whether it is the Eraser, of whichever layer.
    pub fn is_eraser(self) -> bool {
        matches!(self, Brush::Sea | Brush::Eraser)
    }

    /// Whether the tray of layer `core` holds it.
    pub fn is_for(self, core: CoreKind) -> bool {
        match self {
            // Water takes no symbols, and what is painted there goes all the same.
            Brush::Eraser => core.accepts(fantasymapcraft_doc::PayloadKind::Instance) || core == CoreKind::BattleWater,
            // A Battle map's trees and what lies on its ground have a layer each; a town's trees stand on its Ground, where no house
            // makes way for them.
            Brush::Scatter => matches!(core, CoreKind::WorldTerrain | CoreKind::CityGround | CoreKind::BattleTerrain | CoreKind::BattleTrees),
            _ if self.entry() == Brush::Forests => matches!(core, CoreKind::WorldTerrain | CoreKind::CityGround | CoreKind::BattleTrees),
            _ => self.core() == core,
        }
    }

    /// Whether it lays or takes away what lies flat on the ground, by [`super::biome`]'s strokes: the Biome brush and a Battle map's.
    pub fn washes(self) -> bool {
        matches!(self, Brush::Biome | Brush::Ground | Brush::Water | Brush::Cliff)
    }

    /// Whether it sprays symbols (`scatter.spray`, [`super::spray`]).
    pub fn sprays(self) -> bool {
        super::spray::KINDS.contains(&self) || self == Brush::Scatter
    }

    /// The brush that lays what lies flat on layer `core`, which its Eraser takes away too.
    pub(crate) fn wash_of(core: CoreKind) -> Option<Brush> {
        match core {
            CoreKind::WorldLand => Some(Brush::Biome),
            CoreKind::BattleGround => Some(Brush::Ground),
            CoreKind::BattleWater => Some(Brush::Water),
            CoreKind::BattleTerrain => Some(Brush::Cliff),
            _ => None,
        }
    }

    /// The brush whose entry in the tray it is taken by: its own, or for the low, the hatched and the fine mountains, the soft and
    /// the bold hills, the open trees, the slender conifers and the pines the Mountains', the Hills' and the Forests', whose bar switches
    /// between them (D274, D285, D300).
    pub fn entry(self) -> Brush {
        match self {
            Brush::LowMountains | Brush::HatchedMountains | Brush::FineMountains => Brush::Mountains,
            Brush::SoftHills | Brush::BoldHills => Brush::Hills,
            Brush::OpenTrees | Brush::SlenderConifers | Brush::Pines => Brush::Forests,
            _ => self,
        }
    }

    /// The other kinds of its tray entry, each with its name on the bar, a translation key.
    pub fn kinds(self) -> &'static [(Brush, &'static str)] {
        match self.entry() {
            Brush::Mountains => &[(Brush::LowMountains, "Low"), (Brush::HatchedMountains, "Hatched"), (Brush::FineMountains, "Fine")],
            Brush::Hills => &[(Brush::SoftHills, "Soft"), (Brush::BoldHills, "Bold")],
            Brush::Forests => &[(Brush::OpenTrees, "Branching"), (Brush::SlenderConifers, "Slender"), (Brush::Pines, "Pine")],
            _ => &[],
        }
    }

    /// Every kind of its tray entry, the usual first; none for a brush of one kind.
    pub fn every_kind(self) -> impl Iterator<Item = (Brush, &'static str)> {
        let kinds = self.kinds();
        std::iter::once((self.entry(), "Usual")).filter(|_| !kinds.is_empty()).chain(kinds.iter().copied())
    }

    /// Whether its size is map units per screen point (the sprays' and Biome's, whose footprint is
    /// [`super::spray::RADIUS_PT`]), not per physical pixel.
    fn by_point(self) -> bool {
        self.sprays() || self.washes() || self == Brush::Eraser
    }

    /// Which of [`SIZES`] it has.
    fn size_kind(self) -> usize {
        match self {
            Brush::Land => 0,
            Brush::Sea => 5,
            Brush::River => 1,
            Brush::Biome => 3,
            Brush::Eraser => 4,
            Brush::Ground => 6,
            Brush::Water => 7,
            Brush::Cliff => 8,
            _ => 2,
        }
    }

    /// Its name, a translation key.
    pub fn name(self) -> &'static str {
        match self {
            Brush::Land => "Land brush",
            Brush::Biome => "Ground colour brush",
            Brush::Ground => "Ground brush",
            Brush::Water => "Water brush",
            Brush::Cliff => "Cliff brush",
            Brush::River => "Paint river",
            Brush::Mountains => "Mountains brush",
            Brush::Hills => "Hills brush",
            Brush::LowMountains => "Low mountains brush",
            Brush::HatchedMountains => "Hatched mountains brush",
            Brush::FineMountains => "Fine mountains brush",
            Brush::SoftHills => "Soft hills brush",
            Brush::BoldHills => "Bold hills brush",
            Brush::Forests => "Forests brush",
            Brush::OpenTrees => "Branching trees brush",
            Brush::SlenderConifers => "Slender conifers brush",
            Brush::Pines => "Pines brush",
            Brush::Rocks => "Rocks brush",
            Brush::Scatter => "Scatter brush",
            Brush::Sea | Brush::Eraser => "Eraser",
        }
    }

    /// Its icon in the catalogue.
    pub fn icon(self) -> &'static str {
        match self {
            Brush::Land => "land",
            Brush::Biome | Brush::Ground => "biome",
            Brush::Water => "shallows",
            Brush::Cliff => "wear-brush",
            Brush::River => "river-brush",
            Brush::Mountains => "mountains",
            Brush::Hills => "hills",
            Brush::LowMountains => "low-mountains",
            Brush::HatchedMountains => "hatched-mountains",
            Brush::FineMountains => "fine-mountains",
            Brush::SoftHills => "soft-hills",
            Brush::BoldHills => "bold-hills",
            Brush::Forests => "forests",
            Brush::OpenTrees => "open-trees",
            Brush::SlenderConifers => "slender-conifers",
            Brush::Pines => "pines",
            Brush::Rocks => "rocks",
            Brush::Scatter => "scatter",
            Brush::Sea | Brush::Eraser => "eraser",
        }
    }

    /// `brush.stroke`'s mode (only the Land and Sea brushes send `brush.stroke`).
    pub fn mode(self) -> &'static str {
        if self == Brush::Sea { "remove" } else { "add" }
    }

    /// What it does, a translation key.
    pub fn summary(self) -> &'static str {
        match self {
            Brush::Land => "Paints land.",
            Brush::Sea => "Takes land away: sea, bays and lakes.",
            Brush::Biome => "Colours the land with a soft edge: grassland, desert, marsh and so on.",
            Brush::Ground => "Paints grass, earth, bog or bare stone with a soft edge, or takes it away.",
            Brush::Water => "Paints a stream or a pool, shallow or deep, or takes it away.",
            Brush::Cliff => "Paints cliffs and masses of rock that rise from the ground, a boundary, or takes them away.",
            Brush::River => {
                "Draws a river as a sharp crack, widest at the sea or the lake at its end: there it cuts the coast, inland it leaves the land as it is."
            }
            Brush::Mountains => "Sprays mountains along the stroke.",
            Brush::Hills => "Sprays hills along the stroke.",
            Brush::LowMountains => "Sprays broad, low mountains along the stroke.",
            Brush::HatchedMountains => "Sprays low mountains whose shaded sides are drawn in loose strokes.",
            Brush::FineMountains => "Sprays low mountains in a fine, broken line with little shade.",
            Brush::SoftHills => "Sprays soft, rounded hills along the stroke.",
            Brush::BoldHills => "Sprays hills drawn with a stroke or two of a heavy brush.",
            Brush::Forests => "Sprays trees along the stroke.",
            Brush::OpenTrees => "Sprays broadleaf trees whose branches show, for open woods.",
            Brush::SlenderConifers => "Sprays tall, narrow conifers with a light outline, for dense woods.",
            Brush::Pines => "Sprays tall pines with a bare trunk under a high, flat crown.",
            Brush::Rocks => "Sprays rocks and boulders along the stroke.",
            Brush::Scatter => "Sprays the symbols chosen in Symbols along the stroke.",
            Brush::Eraser => "Rubs out the symbols it passes over in this layer.",
        }
    }

    /// How to paint, then how to cancel, then the brush's keys: short enough for the context bar and the status line.
    pub fn short_hint(self) -> &'static str {
        match self {
            Brush::River => "Drag a river either way: it flows toward the sea. Escape cancels the stroke. [ and ] change the width.",
            Brush::Sea | Brush::Eraser => "Click or drag over what is to go. Escape cancels the stroke. [ and ] change the size.",
            Brush::Cliff => "Drag to paint a cliff. Escape cancels the stroke. [ and ] change the size.",
            _ if self.sprays() => "Click or drag to spray. Escape cancels the stroke. [ and ] change the size.",
            _ => "Drag to paint. Escape cancels the stroke. [ and ] change the size.",
        }
    }

    /// The core layer whose tray holds it; of one that more than one holds ([`Brush::is_for`]), the first.
    pub fn core(self) -> CoreKind {
        match self {
            Brush::Land | Brush::Sea | Brush::Biome => CoreKind::WorldLand,
            Brush::River => CoreKind::WorldWater,
            Brush::Ground => CoreKind::BattleGround,
            Brush::Water => CoreKind::BattleWater,
            Brush::Cliff | Brush::Rocks => CoreKind::BattleTerrain,
            _ => CoreKind::WorldTerrain,
        }
    }

    /// The id of the command its strokes run.
    pub fn command(self) -> &'static str {
        match self {
            Brush::Land | Brush::Sea => "brush.stroke",
            Brush::Biome => "biome.paint",
            Brush::Ground | Brush::Water | Brush::Cliff => "surface.paint",
            Brush::River => "river.brush",
            Brush::Eraser => "object.erase",
            _ => "scatter.spray",
        }
    }
}

/// One step of a gesture as the canvas saw it, in map units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pen {
    Down([f64; 2]),
    Move([f64; 2]),
    /// Pen-up, at a last position when there is one (a focus loss has none).
    Up(Option<[f64; 2]>),
    Cancel,
}

/// Input stage A's stamper (the feel rig's `input::Stamper`, `FrameSpread`): the `n` positional
/// events of a frame, drained at `now`, get times spread evenly after the previous drain (no more
/// than [`MAX_SPREAD_MS`] back) and before `now`; never after the drain and never going back.
#[derive(Clone, Debug, Default)]
pub struct Stamper {
    last_drain: Option<f64>,
    last_stamp: Option<f64>,
}

impl Stamper {
    /// The times of `n` events drained at `now_ms`, in order. Called at every drain, with `n = 0`
    /// when nothing arrived, so the next spread starts there.
    pub fn stamp(&mut self, n: usize, now_ms: f64) -> Vec<f64> {
        let now = match (now_ms.is_finite(), self.last_drain) {
            (true, Some(d)) => now_ms.max(d),
            (true, None) => now_ms,
            (false, d) => d.unwrap_or(0.0),
        };
        let slots = (n + 1) as f64;
        let mut start = self.last_drain.map_or(now - MAX_SPREAD_MS, |d| d.max(now - MAX_SPREAD_MS));
        if (now - start) / slots < MIN_GAP_MS {
            start = now - slots * MIN_GAP_MS;
        }
        let end = match self.last_stamp {
            Some(last) if start <= last => {
                start = last;
                last + (now - last) / 2.0
            }
            _ => start + (now - start) * n as f64 / slots,
        };
        let span = (end - start).max(0.0);
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            let mut t = start + span * (i + 1) as f64 / n as f64;
            if let Some(last) = self.last_stamp
                && t <= last
            {
                t = last.next_up().min(now);
            }
            self.last_stamp = Some(t);
            out.push(t);
        }
        self.last_drain = Some(now);
        out
    }
}

/// What one stroke fed the engine (decision C7): replayed by `brush.stroke` it gives the same
/// stroke.
#[derive(Clone, Debug, PartialEq)]
pub struct StrokeRecord {
    pub brush: Brush,
    /// The shore it left, and how strong.
    pub shore: Shore,
    pub roughness: f64,
    /// The land object it painted into; `None` for a stroke that made a new one.
    pub target: Option<ObjectId>,
    /// The layer worked in that new land went into, where it was another than the first.
    pub layer: Option<LayerId>,
    /// Whether it took away from every piece of land it crossed (the Eraser where there are several), not from `target` alone.
    pub through: bool,
    /// Whether that was in the layer of `target` alone: where the tab has several.
    pub within: bool,
    /// The samples, as the Hand was fed them.
    pub samples: Vec<Sample>,
    /// The seed the stroke resolved, once sealed.
    pub seed: Option<u64>,
    /// The object it painted, once sealed (the new one for a stroke that made one).
    pub object: Option<ObjectId>,
    /// Whether the gesture went past the per-stroke limit and was continued as a new stroke: its
    /// samples are then more than one `brush.stroke`.
    pub continued: bool,
}

impl StrokeRecord {
    /// The stroke as `brush.stroke` takes it (the CLI's `run` and MCP send this).
    pub fn params(&self) -> Value {
        let samples: Vec<Value> = self.samples.iter().map(|s| json!({ "t_ms": s.t_ms, "x": s.x, "y": s.y, "scale": s.scale })).collect();
        let mut p = json!({
            "brush": { "id": self.shore.recipe(), "version": LAND_VERSION },
            "mode": self.brush.mode(),
            "input": { "device": "mouse", "samples": samples },
        });
        if let Some(roughness) = given(self.roughness) {
            p["roughness"] = json!(roughness);
        }
        match self.target {
            Some(id) => p["target"] = json!(id.raw()),
            None => {
                p["new"] = json!({ "kind": "region", "core": "world.land" });
                if let Some(layer) = self.layer {
                    p["new"]["layer"] = json!(layer);
                }
            }
        }
        if self.through {
            p["through"] = json!(true);
            if self.within {
                p["within_layer"] = json!(true);
            }
        }
        if let Some(seed) = self.seed {
            p["seed"] = json!(seed);
        }
        p
    }
}

/// The stroke while the pen is down.
struct Open {
    stroke: StrokeSession,
    scale: f64,
    record: StrokeRecord,
    /// What its last feed gave (its provisional tail and predicted tip), for the wet stroke.
    last: Option<StrokeOutput>,
}

impl Open {
    fn erases(&self) -> bool {
        self.record.brush == Brush::Sea
    }
}

/// A brush of each size: Land, River, Biome and a Battle map's three have their own and the spray brushes share one, and the Eraser has
/// its own, and another in the land layer (the order of [`Brush::size_kind`]).
const SIZES: [Brush; 9] = [Brush::Land, Brush::River, Brush::Mountains, Brush::Biome, Brush::Eraser, Brush::Sea, Brush::Ground, Brush::Water, Brush::Cliff];

/// A size kept on the screen (Keep size on screen, #654): `brush`'s `size` is right at `zoom`
/// (screen points per map unit), and at any other zoom the size that looks the same, within the
/// brush's limits.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Kept {
    brush: Brush,
    size: f64,
    zoom: f64,
}

impl Kept {
    /// The size at `zoom` on a display of `density`. Always worked out from the size chosen, so a
    /// limit met or a zoom there and back loses nothing.
    fn at(&self, zoom: f64, density: f64) -> f64 {
        // Past a limit that moved (the display's density), it stays until the next zoom.
        if zoom == self.zoom {
            return self.size;
        }
        let (least, most) = size_limits(Some(self.brush), density);
        (self.size * (self.zoom / zoom)).max(least).min(most)
    }
}

/// The least and most size of `brush` on a display of `density`: all former sizes at every allowed
/// zoom, including Fit's 0.9 margin. River is unchanged.
fn size_limits(brush: Option<Brush>, density: f64) -> (f64, f64) {
    if brush == Some(Brush::River) {
        return (MIN_SIZE, MAX_SIZE);
    }
    let per_pixel = if brush.is_some_and(Brush::by_point) { density } else { 1.0 };
    let qpm = fantasymapcraft_base::QUANTA_PER_MU as f64;
    // Include both the CPU view and every snapped GPU pixel grid. The spray recipe uses
    // reference points; Land/Sea use reference physical pixels, just as their old defaults.
    let smallest = (1.0 / (super::MAX_SCALE * density)).min(1.0 / qpm);
    let largest = (1.0 / (super::MIN_SCALE * 0.9 * density)).max(super::MAX_Q / qpm);
    let (least, most) = (MIN_SIZE * smallest * per_pixel, MAX_SIZE * largest * per_pixel);
    if brush.is_some_and(Brush::washes) {
        return (least.max(super::biome::SIZES.0), most.min(super::biome::SIZES.1));
    }
    (least, most)
}

/// The brushes' state in the editor.
pub struct Painting {
    /// The brush in hand, if any.
    pub brush: Option<Brush>,
    /// Map units per recipe pixel for Land (D213), independent of the view, and for the land layer's Eraser.
    pub size: f64,
    pub(crate) sea_size: f64,
    /// The shore the Land and Sea brushes leave, and how strong: a factor on its roughness, 0 to
    /// [`MAX_ROUGHNESS`].
    pub shore: Shore,
    pub roughness: f64,
    pub(crate) sized_at_fit: bool,
    /// Whether a stroke was begun since the brush was taken: the readout beside the pointer has been read then.
    pub(crate) stroked: bool,
    /// The River brush's size, a factor on the crack's mouth width, in the same range.
    pub river_size: f64,
    /// With Keep size on screen on, each size of [`SIZES`] as last chosen and the zoom it was
    /// chosen at: what zooming follows. `None` while it is off (the default, D213).
    kept: Option<[(f64, f64); 9]>,
    pub(crate) stamper: Stamper,
    open: Option<Open>,
    /// The River brush's samples while its pen is down.
    river: Option<Vec<Sample>>,
    /// The gesture's path so far, in map units (drawn as a thin line: no wet preview here).
    pub path: Vec<[f64; 2]>,
    records: VecDeque<StrokeRecord>,
    /// The spray brushes' settings and stroke ([`super::spray`]).
    pub(crate) spray: super::spray::Spraying,
    /// The Eraser's ([`super::erase`]).
    pub(crate) erase: super::erase::Erasing,
    /// The Biome brush's ([`super::biome`]).
    pub(crate) biome: super::biome::Biomes,
}

impl Default for Painting {
    fn default() -> Painting {
        Painting {
            brush: None,
            size: 1.0,
            sea_size: 1.0,
            shore: Shore::default(),
            roughness: 1.0,
            sized_at_fit: false,
            stroked: false,
            river_size: 1.0,
            kept: None,
            stamper: Stamper::default(),
            open: None,
            river: None,
            path: Vec::new(),
            records: VecDeque::new(),
            spray: super::spray::Spraying::default(),
            erase: super::erase::Erasing::default(),
            biome: super::biome::Biomes::default(),
        }
    }
}

impl Painting {
    /// Whether a stroke is being drawn.
    pub fn is_open(&self) -> bool {
        self.open.is_some() || self.river.is_some() || self.spray.is_open() || self.erase.is_open() || self.biome.is_open()
    }

    /// Map units per recipe pixel (Land/Sea) or point (spray, Biome); River uses a mouth-width factor.
    pub fn factor(&self) -> f64 {
        match self.brush {
            Some(Brush::River) => self.river_size,
            Some(b) if b.washes() => self.biome.wash(b).size,
            Some(Brush::Eraser) => self.erase.size,
            Some(Brush::Sea) => self.sea_size,
            Some(b) if b.sprays() => self.spray.size,
            _ => self.size,
        }
    }

    /// The size `brush` has, as [`Painting::factor`] gives the brush in hand's.
    fn size_of(&mut self, brush: Brush) -> &mut f64 {
        match brush {
            Brush::River => &mut self.river_size,
            b if b.washes() => &mut self.biome.wash_mut(b).size,
            Brush::Eraser => &mut self.erase.size,
            Brush::Sea => &mut self.sea_size,
            b if b.sprays() => &mut self.spray.size,
            _ => &mut self.size,
        }
    }

    /// The last strokes' records, oldest first.
    pub fn records(&self) -> impl Iterator<Item = &StrokeRecord> {
        self.records.iter()
    }

    fn keep(&mut self, record: StrokeRecord) {
        if self.records.len() == RECORDS {
            self.records.pop_front();
        }
        self.records.push_back(record);
    }
}

/// The land object a stroke paints into: the newest painted land of the land layer that is shown and not locked, in the layer
/// new objects go into first; the newest of all where each is locked or hidden, which the stroke then says. With a layer of its own to
/// work in (`own`) the newest of that alone.
pub fn land_target(map: &Map, own: Option<LayerId>) -> Option<ObjectId> {
    let layer = map.layer(CoreKind::WorldLand)?;
    let land = |id: &ObjectId| map.object(*id).filter(|o| matches!(o.payload(), Payload::Painted { kind: PaintedKind::Region, .. }));
    let nodes = || {
        let first = layer.node(own.unwrap_or(layer.insert_into)).into_iter();
        first.chain(layer.nodes.iter().filter(move |_| own.is_none()))
    };
    let open = nodes().filter(|n| !layer.is_locked(n.id) && crate::app::actions::shown(layer, n));
    let free = open.flat_map(|n| n.objects().iter().rev()).find(|id| land(id).is_some_and(|o| !o.locked())).copied();
    free.or_else(|| nodes().flat_map(|n| n.objects().iter().rev()).find(|id| land(id).is_some()).copied())
}

/// Whether the land layer of `map`, or `own` of its layers, holds more than one piece of land.
fn many_lands(map: &Map, own: Option<LayerId>) -> bool {
    let nodes = map.layer(CoreKind::WorldLand).into_iter().flat_map(|c| &c.nodes).filter(|n| own.is_none_or(|own| own == n.id));
    let objects = nodes.flat_map(|n| n.objects());
    let lands = objects.filter(|id| map.object(**id).is_some_and(|o| matches!(o.payload(), Payload::Painted { kind: PaintedKind::Region, .. })));
    lands.take(2).count() > 1
}

/// A stroke's roughness as it is stored: nothing for the shore's own.
fn given(roughness: f64) -> Option<f64> {
    (roughness != 1.0).then_some(roughness)
}

/// What a stroke begins with: the same JSON `brush.stroke` carries for the brush, mode and device,
/// read into the engine's types (`ui-egui` names no `brush-model` type).
fn start(target: StrokeTarget, brush: Brush, shore: Shore, roughness: f64) -> Result<StrokeStart, String> {
    let why = |e: serde_json::Error| e.to_string();
    Ok(StrokeStart {
        target,
        brush: serde_json::from_value(json!({ "id": shore.recipe(), "version": LAND_VERSION })).map_err(why)?,
        mode: serde_json::from_value(json!(brush.mode())).map_err(why)?,
        device: serde_json::from_value(json!("mouse")).map_err(why)?,
        seed: None,
        roughness: given(roughness),
    })
}

/// A number of map units as the readout writes it.
pub fn units(mu: f64) -> String {
    if mu >= 10.0 { format!("{mu:.0}") } else { format!("{mu:.1}") }
}

/// A number of cells as it is written: "3", "2.5", "0.25".
pub fn in_cells(n: f64) -> String {
    let steps = if n >= 1.0 { 10.0 } else { 100.0 };
    ((n * steps).round() / steps).to_string()
}

/// Half as wide as the cross on a symbol a stroke takes away, in points.
const CROSS: f32 = 5.0;
/// A cross is this much of what a map unit is on screen, from [`LEAST_CROSS`] to [`CROSS`] points to each side: smaller where the map is.
const CROSS_MU: f64 = 9.0;
const LEAST_CROSS: f32 = 2.5;
/// The room left between two crosses, in points: between them what is crossed out is seen.
const CROSS_GAP: f32 = 4.0;

/// Those of `marks`, places on screen, that are `apart` points from each other or more, the first of any two nearer kept: one that is
/// drawn stays as more come. Each is looked for among those kept near it alone.
fn thinned(marks: impl Iterator<Item = egui::Pos2>, apart: f32) -> Vec<egui::Pos2> {
    let cell = |p: egui::Pos2| ((p.x / apart).floor() as i64, (p.y / apart).floor() as i64);
    let mut kept: std::collections::BTreeMap<(i64, i64), Vec<egui::Pos2>> = std::collections::BTreeMap::new();
    let mut out = Vec::new();
    for p in marks {
        let (x, y) = cell(p);
        let near = (-1..=1).flat_map(|dx| (-1..=1).map(move |dy| (x + dx, y + dy)));
        // Side by side as squares are: crosses are as wide and as high as they are far apart.
        let meets = |q: &egui::Pos2| (q.x - p.x).abs() < apart && (q.y - p.y).abs() < apart;
        if !near.filter_map(|c| kept.get(&c)).flatten().any(meets) {
            kept.entry((x, y)).or_default().push(p);
            out.push(p);
        }
    }
    out
}

/// Why a brush whose recipe sets its size in map units has no other (#675).
pub(crate) const FIXED: &str = "This brush's recipe sets its size in map units, so it cannot be made bigger or smaller.";

impl Editor {
    /// Takes `brush` (the tray, `B`): enters its layer, ends the polygon tool, gives the canvas
    /// the keyboard and says how to paint.
    pub(crate) fn choose_brush(&mut self, brush: Brush) {
        // The eraser works in the layer one is in.
        let here = self.active_core().filter(|core| brush.is_for(*core)).map(|_| self.layer);
        let layer = here.or_else(|| self.cores().iter().position(|c| brush.is_for(*c)).filter(|_| brush != Brush::Eraser));
        let Some(layer) = layer else {
            self.warn(match brush {
                Brush::Eraser => {
                    tr("The eraser rubs out land and symbols, and this layer holds none: go to the layer they are in, such as Land, Terrain or Places.")
                }
                Brush::River => tr("This map has no water layer to draw rivers in."),
                Brush::Land | Brush::Sea | Brush::Biome => tr("This map has no land layer to paint."),
                Brush::Ground | Brush::Water | Brush::Cliff => tr("Ground, water and cliffs are painted on Battle maps."),
                _ => tr("This map has no terrain layer to spray symbols in."),
            });
            return;
        };
        if let Some(why) = self.spray_unavailable(brush) {
            self.warn(why);
            return;
        }
        self.lift_pen();
        let before = brush.is_eraser().then(|| self.before_eraser(brush));
        self.painting.erase.put_away();
        if self.layer != layer {
            self.enter_layer(layer, Focus::Canvas);
        }
        if let Some(before) = before {
            self.goes_back_to(before);
        }
        self.leave_steps();
        self.placing = None;
        if !self.leave_label_tool() {
            return;
        }
        self.canvas.pan = false;
        self.canvas.points.cancel();
        self.canvas.points.clear_handles();
        self.painting.stroked &= self.painting.brush == Some(brush);
        self.painting.brush = Some(brush);
        if brush.sprays() {
            self.took_spray_brush(brush);
            return;
        }
        self.leave_sheet_tool();
        self.focus = Some(Focus::Canvas);
        if brush.is_eraser() {
            return self.say_hint(self.erase_hint(), self.how_to_erase());
        }
        // It keeps its Erase while it is put away.
        if brush.washes() && self.painting.biome.wash(brush).what.is_none() {
            let (name, takes) = self.erase_words(brush);
            let short = trf("{erase} is on: {takes}", &[("erase", tr(name)), ("takes", tr(takes))]);
            let how = tr("Drag on the map, or press Space at the cursor to put it down and lift it. Press it again on the context bar (F6) to paint.");
            return self.say_hint(short.clone(), format!("{short} {how}"));
        }
        let how = match brush {
            Brush::River => tr(
                "Paint river: drag a river either way between the land and the sea, or anywhere inland; or press Space at the cursor to put it down, the arrows to draw and Space or Enter to lift it; [ and ] change the mouth width.",
            )
            .to_owned(),
            Brush::Biome => trf(
                "{brush} ({biome}): drag on the land to colour it, or press Space at the cursor to put it down and lift it; [ and ] change the size, F6 reaches the colours.",
                &[("brush", tr(brush.name())), ("biome", tr(self.painting.biome.wash(brush).what_name()))],
            ),
            Brush::Cliff => tr(
                "Cliff brush: drag on the map to paint a cliff or a mass of rock, or press Space at the cursor to put it down and lift it; [ and ] change the size, F6 reaches its settings.",
            )
            .to_owned(),
            Brush::Ground | Brush::Water => trf(
                "{brush} ({what}): drag on the map to paint, or press Space at the cursor to put it down and lift it; [ and ] change the size, F6 reaches what it paints.",
                &[("brush", tr(brush.name())), ("what", tr(self.painting.biome.wash(brush).what_name()))],
            ),
            _ => trf(
                "{brush}: drag on the map to paint, or press Space at the cursor to put it down and lift it; [ and ] change the size.",
                &[("brush", tr(brush.name()))],
            ),
        };
        self.say_hint(format!("{}: {}", tr(brush.name()), tr(brush.short_hint())), how);
    }

    /// Another kind of the brush's tray entry ([`Brush::kinds`]), from the bar: in hand in its place, the keyboard where
    /// it was.
    pub(crate) fn switch_kind(&mut self, brush: Brush) {
        if let Some(why) = self.spray_unavailable(brush) {
            self.warn(why);
            return;
        }
        self.lift_pen();
        self.painting.brush = Some(brush);
        self.say_how_to_spray(brush);
    }

    /// Puts the brush away, lifting the pen first.
    pub(crate) fn drop_brush(&mut self) {
        self.lift_pen();
        self.painting.brush = None;
        self.painting.erase.put_away();
    }

    /// Preserve the old default at the first fitted view, once per opened or made map.
    pub(crate) fn size_at_fit(&mut self) {
        if !self.painting.sized_at_fit
            && let Some((scale, density)) = self.canvas.fit_size
        {
            self.painting.size = 1.0 / (scale * density);
            self.painting.sea_size = self.painting.size;
            self.painting.spray.size = 1.0 / scale;
            self.painting.erase.size = 1.0 / scale;
            let biome = (1.0 / scale).clamp(super::biome::SIZES.0, super::biome::SIZES.1);
            let cell = self.cell_mu().unwrap_or(1.0);
            if self.cell_mu().is_some() {
                // Two broad crowns beside each other: one stroke is a wood, with room for the figures between its trees.
                self.painting.spray.size = 8.0 * cell / (2.0 * super::spray::RADIUS_PT);
                self.painting.spray.density = super::spray::BATTLE_DENSITY;
                self.painting.erase.size = 3.0 * cell / (2.0 * super::spray::RADIUS_PT);
            } else if let Some(map) = self.session.view().0.filter(|m| m.kind() == fantasymapcraft_doc::MapKind::City) {
                // A few trees beside each other, so a stroke goes between two streets; on a large map no smaller than the pointer can follow.
                let trees = super::spray::TOWN_RADIUS * map.settings().symbol_scale() / super::spray::RADIUS_PT;
                self.painting.spray.size = trees.max(0.25 / scale);
            }
            let on_grass = self.session.view().0.is_some_and(|m| m.settings().ground == Some(fantasymapcraft_doc::GroundCover::Grass));
            self.painting.biome.size_at_fit(biome, cell, on_grass);
            self.painting.spray.pixel_scale = 1.0 / density;
            self.painting.sized_at_fit = true;
            // Keep size on screen, switched on before there was a size to keep, keeps these.
            self.keep_size_on_screen(self.keeps_size_on_screen());
        }
    }

    /// Whether the brushes keep their size on the screen as the map is zoomed (#654).
    pub fn keeps_size_on_screen(&self) -> bool {
        self.painting.kept.is_some()
    }

    /// Switches Keep size on screen: on, every brush keeps the size it has on the screen now; off,
    /// the size it has on the map now. Either way nothing changes until the next zoom.
    fn keep_size_on_screen(&mut self, on: bool) {
        let zoom = self.canvas.on_screen().scale;
        let sizes = SIZES.map(|b| (*self.painting.size_of(b), zoom));
        self.painting.kept = on.then_some(sizes);
    }

    /// The Keep size on screen checkbox (the context bar's and Properties').
    pub(crate) fn keep_size_box(&mut self, ui: &mut egui::Ui) -> egui::Response {
        let mut on = self.keeps_size_on_screen();
        let r = ui.checkbox(&mut on, tr("Keep size on screen"));
        let r = r.on_hover_text(tr("Zooming then changes the brush's size on the map instead."));
        if r.changed() {
            self.keep_size_on_screen(on);
            self.say(tr(if on {
                "Keep size on screen: on. Zooming changes the brush's size on the map."
            } else {
                "Keep size on screen: off. The brush keeps its size on the map."
            }));
        }
        r
    }

    /// What `brush`'s size follows as the map is zoomed, with Keep size on screen on.
    fn kept(&self, brush: Brush) -> Option<Kept> {
        let (size, zoom) = self.painting.kept?[brush.size_kind()];
        Some(Kept { brush, size, zoom })
    }

    /// The footprint's radius at the zoom and display density a canvas draws at, as
    /// [`Editor::follow_zoom`] sizes the stroke after it; `None` when it does not follow: the
    /// option is off, or a stroke keeps its width.
    pub(crate) fn kept_radius(&self) -> Option<impl Fn(f64, f64) -> f64 + use<>> {
        let kept = self.kept(self.painting.brush.filter(|_| !self.painting.is_open())?)?;
        let width = self.width_by_size().ok()?;
        Some(move |zoom, density| width(kept.at(zoom, density)) / 2.0)
    }

    /// Keep size on screen after the canvas's zoom: every size is the chosen one at this zoom.
    /// Whether one changed. A stroke under way keeps the size it began with; the sizes follow once
    /// it ends.
    pub(crate) fn follow_zoom(&mut self) -> bool {
        if self.painting.is_open() {
            return false;
        }
        let (zoom, density) = (self.canvas.on_screen().scale, self.canvas.pixels_per_point);
        let mut changed = false;
        for brush in SIZES {
            let Some(size) = self.kept(brush).map(|k| k.at(zoom, density)) else { return false };
            changed |= std::mem::replace(self.painting.size_of(brush), size) != size;
        }
        changed
    }

    /// Sets the size of the brush in hand, as [`Painting::factor`] gives it. With Keep size on
    /// screen on, this is the size kept, as it looks at the present zoom.
    pub(crate) fn set_brush_size(&mut self, size: f64) {
        let Some(brush) = self.painting.brush else { return };
        *self.painting.size_of(brush) = size;
        let zoom = self.canvas.on_screen().scale;
        if let Some(kept) = self.painting.kept.as_mut() {
            kept[brush.size_kind()] = (size, zoom);
        }
    }

    /// The least and most size of the brush in hand.
    pub(crate) fn size_limits(&self) -> (f64, f64) {
        let (least, most) = size_limits(self.painting.brush, self.canvas.pixels_per_point);
        if !self.rubs_out_ground() {
            return (least, most);
        }
        match self.recipe_size() {
            // On the ground's colours the land's Eraser is as wide as the Biome brush can be, and no wider.
            Ok(fantasymapcraft_brush_model::recipe::Length::Px(at_one)) if at_one > 0.0 => {
                let (narrow, wide) = (2.0 * super::biome::RADII.0 / at_one, 2.0 * super::biome::RADII.1 / at_one);
                (least.max(narrow).min(wide), most.min(wide).max(narrow))
            }
            _ => (least, most),
        }
    }

    /// Whether the land's Eraser is in hand and rubs out the ground's colours.
    fn rubs_out_ground(&self) -> bool {
        self.painting.brush == Some(Brush::Sea) && self.washes()
    }

    /// The size of the brush in hand as it is used: within what it can be now.
    fn size_now(&self) -> f64 {
        let (least, most) = self.size_limits();
        let size = self.painting.factor();
        if self.rubs_out_ground() { size.max(least).min(most) } else { size }
    }

    /// Map units per recipe pixel; the Hand's smoothing and evaluator lengths follow the brush.
    pub(crate) fn sample_scale(&self) -> f64 {
        self.painting.factor()
    }

    /// The brush whose strokes the tool in hand makes: itself, or the Biome brush for the land layer's Eraser where it rubs out the
    /// ground's colours.
    pub(crate) fn stroke_of(&self) -> Option<Brush> {
        let brush = self.painting.brush?;
        if !brush.is_eraser() || self.painting.erase.what != What::Ground {
            return Some(brush);
        }
        Some(self.active_core().and_then(Brush::wash_of).unwrap_or(brush))
    }

    /// Whether the strokes of the tool in hand are [`super::biome`]'s.
    pub(crate) fn washes(&self) -> bool {
        self.stroke_of().is_some_and(Brush::washes)
    }

    /// What a width on the map is said in, and how many map units one of it is.
    pub(crate) fn measured_in(&self) -> (f64, &'static str) {
        self.cell_mu().map_or((1.0, tr("map units")), |cell| (cell, tr("cells")))
    }

    /// `mu` map units as a number of [`Editor::measured_in`].
    pub(crate) fn measured(&self, mu: f64) -> String {
        self.cell_mu().map_or_else(|| units(mu), |cell| in_cells(mu / cell))
    }

    /// The brush's width now, in map units ([`Editor::width_by_size`]). `None` when the Land and
    /// Sea brushes' recipe is refused.
    pub fn brush_width(&self) -> Option<f64> {
        self.width_by_size().ok().map(|width| width(self.painting.factor()))
    }

    /// The footprint follows the stroke under the pen, while the readout describes the next one.
    pub(crate) fn footprint_width(&self) -> Option<f64> {
        if self.painting.brush.is_some_and(Brush::sprays) {
            return self.painting.spray.open_radius().map(|r| r * 2.0).or_else(|| self.brush_width());
        }
        if self.painting.brush == Some(Brush::Eraser) {
            return self.painting.erase.open_radius().map(|r| r * 2.0).or_else(|| self.brush_width());
        }
        if self.washes() {
            return self.painting.biome.open_radius().map(|r| r * 2.0).or_else(|| self.brush_width());
        }
        let width = self.brush_width()?;
        Some(self.painting.open.as_ref().map_or(width, |o| width * o.scale / self.sample_scale()))
    }

    /// The width of the brush in hand, in map units, at a size as [`Painting::factor`] gives it:
    /// River's is the crack's mouth width; Land's and Sea's is their recipe's, found as a stroke's
    /// is (the brush at its version, the map's pinned packs first: `Session::brush_recipe`, CO2
    /// plan §2.1), so the cursor is the size the stroke will be. Refused with why, translated: a
    /// stroke would be refused too.
    fn width_by_size(&self) -> Result<Box<dyn Fn(f64) -> f64>, String> {
        match self.painting.brush {
            Some(Brush::River) => return Ok(Box::new(|size| CRACK.mouth_width * size)),
            Some(b) if b.by_point() => return Ok(Box::new(|size| 2.0 * super::spray::RADIUS_PT * size)),
            _ => {}
        }
        let body = self.recipe_size()?;
        if self.rubs_out_ground() {
            let (narrow, wide) = super::biome::RADII;
            return Ok(Box::new(move |size| body.to_mu(size).0.clamp(2.0 * narrow, 2.0 * wide)));
        }
        Ok(Box::new(move |size| body.to_mu(size).0))
    }

    /// The Land or Sea recipe's body size, found as a stroke's recipe is.
    fn recipe_size(&self) -> Result<fantasymapcraft_brush_model::recipe::Length, String> {
        let brush = serde_json::from_value(json!({ "id": self.painting.shore.recipe(), "version": LAND_VERSION })).map_err(|e| e.to_string())?;
        let recipe = self.session.brush_recipe(&brush).map_err(|e| message(&e.message()))?;
        Ok(recipe.body.size)
    }

    /// Whether the brush in hand is a Land or Sea brush whose recipe sets its size in map units
    /// (#675): the size controls cannot change such a brush, so they say so instead of
    /// announcing a size it is not drawn at. None of the built-in packs has one.
    pub(crate) fn size_set_by_recipe(&self) -> bool {
        let sized = matches!(self.painting.brush, Some(b) if b != Brush::River && !b.by_point());
        sized && matches!(self.recipe_size(), Ok(fantasymapcraft_brush_model::recipe::Length::MapUnits(_)))
    }

    /// Says that the brush's recipe fixes its size, if it does (#675); whether it did.
    pub(crate) fn refuse_fixed_size(&mut self) -> bool {
        if !self.size_set_by_recipe() {
            return false;
        }
        let readout = self.size_readout();
        self.say(trf("{readout}: this brush's recipe sets its size in map units, so it cannot be made bigger or smaller.", &[("readout", &readout)]));
        true
    }

    /// The brush size readout: "Brush size: 120 map units", or "River width: 16 map units"; for a Land
    /// or Sea brush whose recipe is refused, that it is and why.
    pub(crate) fn size_readout(&self) -> String {
        let sized = matches!(self.painting.brush, Some(b) if b != Brush::River && !b.by_point());
        if sized && let Err(why) = self.width_by_size() {
            return trf("Brush size: unknown, the brush cannot be used: {reason}", &[("reason", &why)]);
        }
        let size = self.brush_width().map(|w| self.measured(w)).unwrap_or_default();
        if self.cell_mu().is_some() {
            return trf(if size == "1" { "Brush size: {size} cell" } else { "Brush size: {size} cells" }, &[("size", &size)]);
        }
        if self.painting.brush == Some(Brush::River) {
            trf(if size == "1" { "River width: {size} map unit" } else { "River width: {size} map units" }, &[("size", &size)])
        } else {
            trf(if size == "1" { "Brush size: {size} map unit" } else { "Brush size: {size} map units" }, &[("size", &size)])
        }
    }

    /// Its size alone, with its unit.
    pub(crate) fn size_short(&self) -> String {
        let size = self.brush_width().map(|w| self.measured(w)).unwrap_or_default();
        let words = match (self.cell_mu().is_some(), size == "1") {
            (true, true) => "{size} cell",
            (true, false) => "{size} cells",
            (false, true) => "{size} map unit",
            (false, false) => "{size} map units",
        };
        trf(words, &[("size", &size)])
    }

    /// What the size of the brush in hand is called.
    pub(crate) fn size_name(&self) -> &'static str {
        if self.painting.brush == Some(Brush::River) { tr("River width") } else { tr("Brush size") }
    }

    /// The least and the most width of the brush in hand, in map units: what `[` and `]` stop at.
    pub fn brush_width_limits(&self) -> Option<(f64, f64)> {
        let width = self.width_by_size().ok()?;
        let (least, most) = self.size_limits();
        Some((width(least), width(most)))
    }

    /// Makes the brush in hand `asked` map units wide, or as near to it as its limits allow, and says it once it is `settled`.
    pub(crate) fn set_brush_width(&mut self, asked: f64, settled: bool) {
        if !self.painting.sized_at_fit && self.painting.brush != Some(Brush::River) {
            return self.say(tr("The brush size is ready after the canvas opens.").to_owned());
        }
        if self.refuse_fixed_size() {
            return;
        }
        let Some(width) = self.brush_width() else { return };
        let asked = asked / (width / self.size_now());
        let (min, max) = self.size_limits();
        let size = asked.clamp(min, max);
        self.set_brush_size(size);
        if !settled {
            return;
        }
        let readout = self.size_readout();
        // Not for what a limit is short of by a rounding.
        if (size / asked - 1.0).abs() > 1e-6 {
            let key = if size == max { "{readout}: the brush is as big as it goes." } else { "{readout}: the brush is as small as it goes." };
            self.say(trf(key, &[("readout", &readout)]));
        } else {
            self.say(format!("{readout}."));
        }
    }

    /// The size of the brush in hand as a slider, which gives each doubling as much of its length, and a number of map units;
    /// their arrow keys take the steps of `[` and `]`. Of a brush that cannot be used, why, and none.
    pub(crate) fn brush_size_amount(&mut self, ui: &mut egui::Ui, t: &crate::theme::Tokens, room: form::Room) -> Option<egui::Response> {
        let (Some(mut width), Some((least, most))) = (self.brush_width(), self.brush_width_limits()) else {
            ui.label(self.size_readout());
            return None;
        };
        let fixed = self.size_set_by_recipe();
        let keys = ["brush.smaller", "brush.bigger"].map(|c| self.keys.chord(ui.ctx(), c).unwrap_or_default());
        // Told in cells on a Battle map, and worked with in map units everywhere.
        let (one, unit) = self.measured_in();
        let in_cells_here = self.cell_mu().is_some();
        let about = if fixed {
            tr(FIXED).to_owned()
        } else if in_cells_here {
            trf("How wide it paints, in cells. The keys {smaller} and {bigger} change it too.", &[("smaller", &keys[0]), ("bigger", &keys[1])])
        } else {
            trf("How wide it paints, in map units. The keys {smaller} and {bigger} change it too.", &[("smaller", &keys[0]), ("bigger", &keys[1])])
        };
        let shown = |v: f64| if in_cells_here { in_cells(v) } else { units(v) };
        let told = |v: f64| format!("{} {unit}", shown(v));
        let (least, most) = (least / one, most / one);
        width /= one;
        // A size of a map unit or more is dragged to a number as it is shown.
        let amount = form::Amount {
            name: self.size_name(),
            about: &about,
            range: least..=most.max(least),
            step: None,
            shown: &shown,
            told: &told,
            unit,
            mixed: false,
            enabled: !fixed,
        };
        let had = width;
        let set = form::amount(ui, t, &amount, room, &mut width);
        for _ in 0..set.steps.unsigned_abs() {
            self.resize_brush(set.steps > 0);
        }
        match set.typed {
            Some(Ok(typed)) if typed > 0.0 => self.set_brush_width(typed * one, true),
            Some(Ok(_)) => self.warn(self.type_a_size()),
            // Which is said for every number.
            Some(Err(())) => {}
            None if width != had => {
                let at_end = width <= least || width >= most;
                let to = if at_end || width * one < 1.0 { width } else { shown(width).parse().unwrap_or(width) };
                self.set_brush_width(to * one, !set.response.dragged());
            }
            None if set.response.drag_stopped() => self.set_brush_width(had * one, true),
            None => {}
        }
        Some(set.response)
    }

    /// What to type for a brush's size, when something else was.
    pub(crate) fn type_a_size(&self) -> &'static str {
        if self.cell_mu().is_some() { tr("Type the brush size as a number of cells.") } else { tr("Type the brush size as a number of map units.") }
    }

    /// `[` and `]`: the brush smaller or bigger by one step, announced.
    pub(crate) fn resize_brush(&mut self, bigger: bool) {
        if self.painting.brush.is_none() {
            return;
        }
        if !self.painting.sized_at_fit && self.painting.brush != Some(Brush::River) {
            self.say(tr("The brush size is ready after the canvas opens.").to_owned());
            return;
        }
        if self.refuse_fixed_size() {
            return;
        }
        let factor = self.size_now();
        let size = if bigger { factor * SIZE_STEP } else { factor / SIZE_STEP };
        let (min, max) = self.size_limits();
        let size = if bigger { size.clamp(min, max).max(factor) } else { size.clamp(min, max).min(factor) };
        // Whole sentences, each translated as one (#319).
        if size == factor {
            let key = if bigger { "{readout}: the brush is as big as it goes." } else { "{readout}: the brush is as small as it goes." };
            self.say(trf(key, &[("readout", &self.size_readout())]));
            return;
        }
        self.set_brush_size(size);
        let key = if bigger { "Brush bigger. {readout}." } else { "Brush smaller. {readout}." };
        self.say(trf(key, &[("readout", &self.size_readout())]));
    }

    /// The strokes the editor fed the engine, oldest first (the last [`RECORDS`]).
    pub fn stroke_records(&self) -> Vec<StrokeRecord> {
        self.painting.records().cloned().collect()
    }

    /// The brush in hand.
    pub fn brush(&self) -> Option<Brush> {
        self.painting.brush
    }

    /// One frame's gesture: stamped on the host's clock, then begun, fed, sealed or cancelled in
    /// order.
    pub(crate) fn paint(&mut self, pens: &[Pen]) {
        let Some(brush) = self.painting.brush else { return };
        self.painting.stroked |= pens.iter().any(|p| matches!(p, Pen::Down(_)));
        if brush == Brush::River {
            self.draw_river(pens);
            return;
        }
        if self.washes() {
            self.draw_biome(pens);
            return;
        }
        if brush == Brush::Eraser {
            self.draw_erase(pens);
            return;
        }
        if brush.sprays() {
            self.draw_spray(brush, pens);
            return;
        }
        let now = self.host.monotonic.now().as_secs_f64() * 1000.0;
        let positional = pens.iter().filter(|p| matches!(p, Pen::Down(_) | Pen::Move(_) | Pen::Up(Some(_)))).count();
        let mut times = self.painting.stamper.stamp(positional, now).into_iter();
        let scale = self.sample_scale();
        let sample = |p: [f64; 2], t: f64| Sample { t_ms: t, x: p[0], y: p[1], scale, pressure: None, tilt: None, twist: None, tool: Tool::Mouse };
        let mut batch = Vec::new();
        for pen in pens {
            match *pen {
                Pen::Down(p) => {
                    let t = times.next().unwrap_or(now);
                    self.feed(std::mem::take(&mut batch));
                    self.seal();
                    if self.begin(brush) {
                        self.painting.path = vec![p];
                        batch.push(sample(p, t));
                    } else {
                        // Refused (and said): the canvas holds no pen down either.
                        self.canvas.end_gesture();
                    }
                }
                Pen::Move(p) => {
                    let t = times.next().unwrap_or(now);
                    if self.painting.is_open() {
                        self.painting.path.push(p);
                        batch.push(sample(p, t));
                    }
                }
                Pen::Up(at) => {
                    if let Some(p) = at {
                        let t = times.next().unwrap_or(now);
                        if self.painting.is_open() {
                            batch.push(sample(p, t));
                        }
                    }
                    self.feed(std::mem::take(&mut batch));
                    self.seal();
                }
                Pen::Cancel => {
                    batch.clear();
                    self.cancel_stroke();
                }
            }
        }
        self.feed(batch);
        self.draw_wet();
    }

    /// The open stroke as it stands drawn wet on the GPU canvas (nothing on the CPU path).
    fn draw_wet(&mut self) {
        let Some(open) = self.painting.open.as_ref() else { return };
        if let Some((wet, gpu, room)) = self.canvas.wet() {
            wet.feed(gpu, &open.stroke, open.last.as_ref(), open.erases(), room);
        }
        // The live coast (R5 CO1b B2 step 5b): the chain so far, its stable vertices and the
        // provisional tail from the last of them on, for a stroke into a land object.
        let tx = open.stroke.tx();
        if let (Some(target), Some(chain), Some(last)) = (open.record.target, open.stroke.chain(), open.last.as_ref().filter(|o| o.tx == tx)) {
            let mut vertices = chain.stable_vertices().to_vec();
            let tail = match (vertices.last(), last.tail.split_first()) {
                (Some(v), Some((first, rest))) if v == first => rest,
                _ => &last.tail[..],
            };
            vertices.extend_from_slice(tail);
            let batch = super::LiveBatch {
                tx,
                target,
                erase: open.erases(),
                vertices: vertices.into(),
                tolerance: chain.evaluator().tolerance(),
                sealed: false,
                from: last.revision,
            };
            self.canvas.live_feed(batch);
        }
    }

    /// Pen-down: begins a stroke into the land layer's land, or a new land object for the Land
    /// brush. The Eraser takes away from every piece of land it crosses. Whether a stroke is open; a refusal is said.
    fn begin(&mut self, brush: Brush) -> bool {
        let Some(map) = self.session.view().0.cloned() else { return false };
        let map = &map;
        let own = self.own_layer_on(map, CoreKind::WorldLand);
        let target = land_target(map, own);
        if own.is_some() && self.refused_there(CoreKind::WorldLand, brush == Brush::Sea) {
            return false;
        }
        if brush == Brush::Sea && target.is_none() {
            self.warn(match self.worked_of_several(CoreKind::WorldLand) {
                Some(name) => trf("There is no land in “{name}” to rub out: work in another layer to take its land away.", &[("name", &name)]),
                None => tr("There is no land to rub out yet: paint land with the Land brush first.").to_owned(),
            });
            return false;
        }
        // Land no one sees is not painted on: the stroke would be gone at pen-up.
        let layer = map.layer(CoreKind::WorldLand);
        let hidden = |id| layer.is_some_and(|l| l.nodes.iter().any(|n| n.objects().contains(&id) && !crate::app::actions::shown(l, n)));
        if target.is_some_and(hidden) {
            self.warn(tr("All land is hidden or locked: show or unlock it first."));
            return false;
        }
        let through = brush == Brush::Sea && many_lands(map, own);
        let within = through && own.is_some();
        let to = match target {
            Some(id) if within => StrokeTarget::Within(id),
            Some(id) if through => StrokeTarget::Through(id),
            Some(id) => StrokeTarget::Object(id),
            None => StrokeTarget::New { kind: PaintedKind::Region, core: CoreKind::WorldLand, layer: own },
        };
        let (shore, roughness) = (self.painting.shore, self.painting.roughness);
        let start = match start(to, brush, shore, roughness) {
            Ok(s) => s,
            Err(e) => {
                self.warn(e);
                return false;
            }
        };
        let authority = self.authority();
        match StrokeSession::begin(&mut self.session, start, &authority) {
            Ok(stroke) => {
                let record = StrokeRecord {
                    brush,
                    shore,
                    roughness,
                    target,
                    layer: own,
                    through,
                    within,
                    samples: Vec::new(),
                    seed: None,
                    object: None,
                    continued: false,
                };
                self.painting.open = Some(Open { stroke, record, scale: self.sample_scale(), last: None });
                true
            }
            Err(e) => {
                self.warn(self.told(&e.message()));
                false
            }
        }
    }

    /// Feeds `samples` to the open stroke through the Hand; a stroke sealed at the per-stroke
    /// limit joins History pending, and its message is said.
    fn feed(&mut self, mut samples: Vec<Sample>) {
        if samples.is_empty() {
            return;
        }
        let Some(mut open) = self.painting.open.take() else { return };
        for sample in &mut samples {
            sample.scale = open.scale;
        }
        let tolerance = open.stroke.chain().map(|c| c.evaluator().tolerance());
        match open.stroke.push(&mut self.session, &samples) {
            Ok(tail) => {
                open.record.samples.extend_from_slice(&samples);
                // A stroke sealed at the per-stroke limit is drawn wet whole, until it dries.
                for event in &tail.events {
                    if let (Some(tolerance), Some((wet, gpu, room))) = (tolerance, self.canvas.wet()) {
                        wet.continued(gpu, event, tolerance, open.erases(), room);
                    }
                    if let StrokeEvent::Continued { sealed, .. } = event {
                        self.canvas.live_continued(*sealed, open.stroke.tx());
                    }
                }
                open.last = tail.open().cloned();
                for (sealed, _, said) in tail.continued() {
                    open.record.continued = true;
                    self.pending.push(PendingEntry {
                        tx: sealed,
                        tool: "brush.stroke",
                        title: open.record.brush.name(),
                        caller: Caller::Ui,
                        run: None,
                        shown: 0,
                        said: None,
                    });
                    self.say_edit(message(said));
                }
                // Too many strokes wait for the disk: the gesture is over where the last one ended.
                for event in &tail.events {
                    if let StrokeEvent::Ended { sealed, notices, .. } = event {
                        self.canvas.live_continued(*sealed, *sealed);
                        let title = open.record.brush.name();
                        self.pending.push(PendingEntry { tx: *sealed, tool: "brush.stroke", title, caller: Caller::Ui, run: None, shown: 0, said: None });
                        self.warn_edit(notices.iter().map(|n| self.told(n)).collect::<Vec<_>>().join(" "));
                        self.painting.path.clear();
                        self.painting.keep(open.record);
                        return;
                    }
                }
                self.painting.open = Some(open);
            }
            Err(e) => {
                // A refused batch leaves the stroke as it was; a stroke no longer open is gone.
                self.warn(self.told(&e.message()));
                if self.session.state(open.stroke.tx()) == Some(TxState::Open) {
                    self.painting.open = Some(open);
                }
            }
        }
    }

    /// The River brush's frame: its samples, stamped as a stroke's, kept while the pen is down and
    /// sent to `river.brush` at pen-up.
    fn draw_river(&mut self, pens: &[Pen]) {
        let now = self.host.monotonic.now().as_secs_f64() * 1000.0;
        let positional = pens.iter().filter(|p| matches!(p, Pen::Down(_) | Pen::Move(_) | Pen::Up(Some(_)))).count();
        let mut times = self.painting.stamper.stamp(positional, now).into_iter();
        // Map units per physical pixel: the Hand's pixel lengths at the view (no size factor).
        let scale = 1.0 / self.canvas.pixels_per_unit();
        let sample = |p: [f64; 2], t: f64| Sample { t_ms: t, x: p[0], y: p[1], scale, pressure: None, tilt: None, twist: None, tool: Tool::Mouse };
        for pen in pens {
            match *pen {
                Pen::Down(p) => {
                    let t = times.next().unwrap_or(now);
                    self.finish_river();
                    if self.refused_there(CoreKind::WorldWater, false) {
                        continue;
                    }
                    self.painting.river = Some(vec![sample(p, t)]);
                    self.painting.path = vec![p];
                }
                Pen::Move(p) => {
                    let t = times.next().unwrap_or(now);
                    if let Some(samples) = self.painting.river.as_mut() {
                        samples.push(sample(p, t));
                        self.painting.path.push(p);
                    }
                }
                Pen::Up(at) => {
                    if let Some(p) = at {
                        let t = times.next().unwrap_or(now);
                        if let Some(samples) = self.painting.river.as_mut() {
                            samples.push(sample(p, t));
                        }
                    }
                    self.finish_river();
                }
                Pen::Cancel => self.cancel_stroke(),
            }
        }
    }

    /// The River brush's pen-up: its stroke as one `river.brush` edit (one undo step), said with
    /// what it did; a refusal is said instead (rule 15).
    fn finish_river(&mut self) {
        let Some(samples) = self.painting.river.take() else { return };
        self.painting.path.clear();
        if samples.len() < 2 {
            self.warn(tr("The stroke is too short for a river: drag it further."));
            return;
        }
        let samples: Vec<Value> = samples.iter().map(|s| json!({ "t_ms": s.t_ms, "x": s.x, "y": s.y, "scale": s.scale })).collect();
        let width = CRACK.mouth_width * self.painting.river_size;
        let mut params = json!({ "device": "mouse", "samples": samples, "recipe": { "mouth_width": width }, "snap": { "reach": self.canvas.snap_reach_mu() } });
        if self.steps.widths.even {
            params["recipe"]["taper"] = json!(fantasymapcraft_tools::river::EVEN);
        }
        self.name_worked(&mut params, CoreKind::WorldWater);
        if let Some(value) = self.edit("river.brush", params) {
            // `river.brush` cuts the coast whenever its mouth is at the sea and refuses otherwise.
            let at_sea = value.get("at_sea").and_then(Value::as_bool).unwrap_or(false);
            let drew = match (at_sea, value.get("in_lake") == Some(&json!(true))) {
                (true, false) => tr("Drew a river: its mouth cuts the coast."),
                (true, true) => tr("Drew a river: its mouth cuts the shore of the lake."),
                (false, _) => tr("Drew a river inland: the land is left as it is."),
            };
            let joined = self.river_joins(&value, [None; 2]);
            self.say_edit(
                [Some(drew.to_owned()), Some(Self::river_flows(&value, self.steps.widths.even)), joined].into_iter().flatten().collect::<Vec<_>>().join(" "),
            );
        }
    }

    /// Pen-up: seals the open stroke, which waits in History until it commits; its finished chain
    /// (after the Hand's flush, without the predicted tip) is drawn wet until its tiles dry.
    fn seal(&mut self) {
        self.finish_river();
        self.finish_spray();
        self.finish_erase();
        self.finish_biome();
        self.painting.path.clear();
        let Some(open) = self.painting.open.take() else { return };
        let (tx, erase) = (open.stroke.tx(), open.erases());
        let mut record = open.record;
        match open.stroke.seal(&mut self.session) {
            Ok(sealed) => {
                if let Some((wet, gpu, room)) = self.canvas.wet() {
                    wet.seal(gpu, &sealed, erase, room);
                }
                // The live coast's last batch: the sealed chain.
                if let Some(target) = record.target {
                    let batch =
                        super::LiveBatch { tx, target, erase, vertices: sealed.chain.clone().into(), tolerance: sealed.tolerance, sealed: true, from: 0 };
                    self.canvas.live_feed(batch);
                }
                record.seed = sealed.value.get("seed").and_then(Value::as_u64);
                record.object = sealed.value.get("ids").and_then(|i| i.get("object")).and_then(Value::as_u64).and_then(ObjectId::from_raw);
                let warnings: Vec<String> =
                    sealed.value.get("warnings").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect();
                self.pending.push(PendingEntry {
                    tx: sealed.tx,
                    tool: "brush.stroke",
                    title: record.brush.name(),
                    caller: Caller::Ui,
                    run: None,
                    shown: 0,
                    said: None,
                });
                if !warnings.is_empty() {
                    self.warn_edit(warnings.join(" "));
                }
                self.painting.keep(record);
            }
            Err(e) => {
                if let Some((wet, _, _)) = self.canvas.wet() {
                    wet.cancel(tx);
                }
                self.canvas.live_cancel(tx);
                self.warn(self.told(&e.message()));
            }
        }
    }

    /// Lifts the pen where it is: seals a stroke being drawn (a tool, layer or map change, `B`
    /// mid-stroke), and the canvas forgets the gesture, so no pen stays down there.
    pub(crate) fn lift_pen(&mut self) {
        self.seal();
        self.canvas.end_gesture();
    }

    /// Escape: withdraws the stroke being drawn; earlier strokes still commit.
    fn cancel_stroke(&mut self) {
        self.painting.path.clear();
        if self.painting.river.take().is_some() || self.painting.spray.cancel() || self.painting.erase.cancel() || self.cancel_biome() {
            self.say(tr("Stroke cancelled."));
            return;
        }
        let Some(open) = self.painting.open.take() else { return };
        if let Some((wet, _, _)) = self.canvas.wet() {
            wet.cancel(open.stroke.tx());
        }
        self.canvas.live_cancel(open.stroke.tx());
        match open.stroke.cancel(&mut self.session) {
            Ok(()) => self.say(tr("Stroke cancelled.")),
            Err(e) => self.warn(self.told(&e.message())),
        }
    }
}

impl super::Canvas {
    /// The brush's pointer gesture this frame: a primary press on the canvas puts the pen down
    /// (unless `held`: Space is down, so the drag pans, or the press closed the picker), moves
    /// while it is held paint, the release (or the window losing focus, or the pointer leaving
    /// it) lifts it. Positions are kept on the map. Returns whether the stroke ended because it went
    /// under the rolled paper ([`Self::ends_under_roll`]).
    pub(super) fn pointer_pens(
        &mut self,
        ui: &egui::Ui,
        response: &egui::Response,
        rect: egui::Rect,
        extent: [f64; 4],
        held: bool,
        pens: &mut Vec<Pen>,
    ) -> bool {
        use egui::{Event, PointerButton};
        let events = ui.input(|i| i.events.clone());
        let hovered = response.hovered();
        let on_map = |p: [f64; 2]| [p[0].clamp(extent[0], extent[2]), p[1].clamp(extent[1], extent[3])];
        let mut ended = false;
        for e in events {
            let pointer = self.gesture == Some(super::Gesture::Pointer);
            match e {
                Event::PointerButton { pos, button: PointerButton::Primary, pressed: true, .. }
                    if self.gesture.is_none() && hovered && !held && rect.contains(pos) =>
                {
                    pens.push(Pen::Down(on_map(self.to_map(rect, pos))));
                    self.gesture = Some(super::Gesture::Pointer);
                }
                Event::PointerMoved(pos) if pointer => {
                    let p = on_map(self.to_map(rect, pos));
                    if self.ends_under_roll(p, pens) {
                        ended = true;
                    } else {
                        pens.push(Pen::Move(p));
                    }
                }
                Event::PointerButton { pos, button: PointerButton::Primary, pressed: false, .. } if pointer => {
                    pens.push(Pen::Up(Some(on_map(self.to_map(rect, pos)))));
                    self.gesture = None;
                }
                // Escape cancels a drag whether or not the canvas has the keyboard.
                Event::Key { key: egui::Key::Escape, pressed: true, .. } if pointer => {
                    pens.push(Pen::Cancel);
                    self.gesture = None;
                }
                Event::WindowFocused(false) | Event::PointerGone if pointer => {
                    pens.push(Pen::Up(None));
                    self.gesture = None;
                }
                _ => {}
            }
        }
        ended
    }

    /// The brush by keyboard, while the canvas has focus: a tap of Space (`tap`: released with no
    /// Space drag) puts the pen down at the cursor and lifts it, the arrows (already applied: the
    /// cursor was at `before`) paint while it is down, Enter lifts it, Escape cancels the stroke.
    /// Returns whether the stroke ended because it went under the rolled paper.
    pub(super) fn key_pens(&mut self, i: &egui::InputState, before: [f64; 2], tap: bool, pens: &mut Vec<Pen>) -> bool {
        use egui::Key;
        let keys = self.gesture == Some(super::Gesture::Keys);
        if keys && self.cursor != before && self.ends_under_roll(self.cursor, pens) {
            return true;
        }
        if keys && self.cursor != before {
            pens.push(Pen::Move(self.cursor));
        }
        if i.key_pressed(Key::Escape) && self.gesture.is_some() {
            pens.push(Pen::Cancel);
            self.gesture = None;
        } else if keys && (tap || i.key_pressed(Key::Enter)) {
            pens.push(Pen::Up(Some(self.cursor)));
            self.gesture = None;
        } else if self.gesture.is_none() && tap {
            pens.push(Pen::Down(self.cursor));
            self.gesture = Some(super::Gesture::Keys);
        }
        false
    }

    /// The brush on the canvas: the path so far as a thin dashed line where no wet stroke is drawn
    /// (the CPU canvas, or a simplified frame), the footprint at the pointer (or the keyboard
    /// cursor) and, until the first stroke, the readout beside it, clear of the `navigator`.
    pub(super) fn draw_brush(
        &self,
        painter: &egui::Painter,
        t: &crate::theme::Tokens,
        [rect, navigator]: [egui::Rect; 2],
        response: &egui::Response,
        b: &super::BrushView<'_>,
    ) {
        use egui::{FontId, Pos2, Shape, Stroke, StrokeKind, Vec2};
        let wet = b.wet && self.route.is_gpu() && self.simplified.is_none();
        if b.path.len() >= 2 && !wet {
            let points: Vec<Pos2> = b.path.iter().map(|p| self.to_screen(rect, *p)).collect();
            // Light under dark, or dark under light, as the footprint is.
            for stroke in [Stroke::new(3.5, t.raised), Stroke::new(1.5, t.marker)] {
                painter.extend(Shape::dashed_line(&points, stroke, 6.0, 4.0));
            }
        }
        // A cross where each symbol stands that the stroke takes away, on a thin light edge; where they would run together, some.
        let half = ((CROSS_MU * self.shown_scale) as f32).clamp(LEAST_CROSS, CROSS);
        let line = half * 0.4;
        let marks = thinned(b.marks.iter().map(|p| self.to_screen(rect, *p)), 2.0 * half + CROSS_GAP);
        for stroke in [Stroke::new(line + 1.5, t.crossed_out_edge), Stroke::new(line, t.crossed_out)] {
            for &p in marks.iter().filter(|p| rect.expand(CROSS).contains(**p)) {
                painter.line_segment([p - Vec2::splat(half), p + Vec2::splat(half)], stroke);
                painter.line_segment([p + Vec2::new(-half, half), p + Vec2::new(half, -half)], stroke);
            }
        }
        let at = response.hover_pos().or_else(|| (response.has_focus() || self.gesture.is_some()).then(|| self.to_screen(rect, self.cursor)));
        let Some(at) = at else { return };
        let radius = b.kept.map_or(b.radius, |at| at(self.shown_scale, self.pixels_per_point));
        let r = (radius * self.shown_scale) as f32;
        // Two rings, light under dark, so the footprint shows on land, sea and paper alike.
        painter.circle_stroke(at, r, Stroke::new(3.0, t.raised));
        painter.circle_stroke(at, r, Stroke::new(1.5, t.marker));
        let Some(readout) = b.readout else { return };
        let galley = painter.layout(readout.to_owned(), FontId::proportional(crate::theme::SMALL_TEXT), t.text, (rect.width() - 16.0).max(80.0));
        let (size, off) = (galley.size() + Vec2::splat(8.0), r * 0.7 + 8.0);
        // Below and to the right of the footprint, else on another side of it.
        let side = |right: bool, below: bool| {
            let x = if right { at.x + off } else { at.x - off - size.x };
            let y = if below { at.y + off } else { at.y - off - size.y };
            egui::Rect::from_min_size(Pos2::new(x, y), size)
        };
        let sides = [side(true, true), side(false, true), side(true, false), side(false, false)];
        let clear = |card: &egui::Rect| rect.contains_rect(*card) && !card.intersects(navigator);
        // Too wide for every side, it is moved into the canvas.
        let within = |card: egui::Rect| card.translate(rect.min.max(rect.max.min(card.max) - card.size()) - card.min);
        let card = sides.into_iter().find(clear).or_else(|| sides.map(within).into_iter().find(clear)).unwrap_or_else(|| within(sides[0]));
        painter.rect(card, t.radius, t.raised, Stroke::new(1.0, t.card_border), StrokeKind::Inside);
        painter.galley(card.min + Vec2::splat(4.0), galley, t.text);
    }
}
