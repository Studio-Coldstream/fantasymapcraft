//! The spray brushes (R5 V5b1, E3.3): Mountains, Hills, Forests and Scatter in the Terrain tray,
//! and Low, Hatched and Fine mountains, Soft hills, Bold hills, Branching trees, Slender conifers and Pines chosen on the Mountains', the
//! Hills' and the Forests' bar, place symbols along a freehand stroke through `scatter.spray` (AGENTS.md rule 14).
//!
//! **Their symbols.** All but Scatter ([`KINDS`]) spray the area slots of their kind in the first
//! loaded pack of the map's mode that has any ([`spray_slots`]): a slot's kind is read from what
//! the Symbols sheet reads for its tags (`panels::library`: its group, the words of its id and its
//! symbols' variant groups): Trees are Forests; in Terrain, hills are Hills and mountains are
//! Mountains (not a range's left, middle and right pieces, which read as a range only in their
//! order, and whose width would set the spray's spacing). A slot whose id says `low`, `hatched`, `fine`,
//! `soft`, `bold`, `open`, `slender` or `pine` (`terrain.mountain.low`, `terrain.mountain.low.hatched`, `terrain.mountain.low.fine`,
//! `terrain.hill.soft`, `terrain.hill.bold`, `tree.broadleaf.open`, `tree.conifer.slender`, `tree.pine`) is Low, Hatched or Fine
//! mountains', Soft hills', Bold hills', Branching trees', Slender conifers' or Pines' alone: Mountains,
//! Hills and Forests never draw it. Boulders, fields, and dry and bare trees (`tree.dry`, `tree.bare`) fill areas too, but have
//! no brush of their own. Taking the first such pack keeps one pack's art together (World Parchment's trees,
//! not the development placeholders beside them). Without one the brush is greyed out in the tray
//! with the reason (rule 15). Scatter sprays the symbols chosen in the Symbols sheet, the same mix
//! Fill with symbols takes, and opens the sheet to choose them when none are.
//!
//! **The stroke** is drawn as the River brush's (by pointer, or by keyboard: Space at the cursor,
//! the arrows, Space or Enter), its samples stamped the same and kept while the pen is down, with
//! the footprint's radius (map units, `[` and `]`) fixed at
//! pen-down as the spray's `half_width`. A click (movement within five screen points of the
//! press) sends one sample, filling that disc; Space, Space does the same. Holding still adds
//! nothing. Density and Keep on land come from the context bar (Keep
//! on land is `scatter.fill`'s world default: kept on land, off roads, rivers, lakes and the sea, and clear of settlements, landmarks
//! and names).
//!
//! **In a town** (Forests and Scatter on a City map's Ground) the tick is Keep clear of streets and houses, `scatter.fill`'s city
//! default: off streets, buildings (landmarks among them), walls and water. A City map has no land to keep to. What is sprayed goes into
//! Ground whether it is on or off, never into Buildings, where the houses along the streets would make way for each tree: off, a tree
//! may lie under a street or a house, which stay as they are.
//!
//! **Ghosts.** While the pen is down, the read-only `scatter.preview` of the samples so far lists
//! the instances it would place; they are drawn translucent through `derive::instances_list` (the
//! function the map's drawing of placed symbols goes through), over the canvas. A preview runs on
//! the frame when its input (the samples, density, Keep on land, the map's view) changed since the
//! last one tried, and no sooner than [`PREVIEW_GAP_MS`], or three times as long as the last
//! preview and its ghosts took, after that one ended. Every preview of a stroke has the seed
//! chosen at pen-down. A preview that fails, or whose ghosts cannot be made, clears the ghosts and
//! is said once; it is not tried again until its input changes.
//!
//! **Pen-up places the whole stroke.** A preview's ghosts are drawn by the next frame's
//! canvas, which says which preview it drew (a generation) and whether it could; only then does
//! that preview count as shown. When it holds every sample, pen-up sends one `scatter.spray` (one
//! undo step) with its request, seed and stamp, so it places exactly those ghosts, or is refused
//! with `base_changed` when what it read changed since (an agent's edit, a lock), and the editor
//! says so and keeps nothing. A pen let go before the previews caught up sends
//! the whole stroke without a stamp, worked out once and no longer than one that was shown: what a drag went along is never left out because the previews were
//! behind. The ghosts near the end shown last may then stand a little otherwise (each new sample
//! re-lays the Hand's provisional tail and the spine's last segment). Only when the whole stroke is
//! refused (more symbols than one spray takes) is the part shown last placed, and that is said with
//! the reason; so is a stroke that reached [`MAX_SAMPLES`] and was drawn on. When the last preview
//! failed, nothing is placed. A stroke whose preview places nothing commits nothing and says why.
//! What is placed stays drawn as ghosts after pen-up,
//! beside a next stroke's, until every tile on screen shows it (or the edit is withdrawn, fails or
//! is undone, or three seconds pass), so the symbols never vanish while their tiles are drawn
//! (#784). The sent parameters (without the stamp) are kept as a [`SprayRecord`], which replays through the CLI or MCP to the same instances. A stroke
//! keeps at most `scatter.spray`'s [`MAX_SAMPLES`] samples; past them it stops growing, and says
//! so once.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::Arc;

use fantasymapcraft_base::{Explain, Message, Sample, Seed, Tool, TxId};
use fantasymapcraft_derive::ViewId;
use fantasymapcraft_derive::{CancelToken, NoProgress, Opacity};
use fantasymapcraft_doc::object::{ROTATION_STEPS, SCALE_ONE};
use fantasymapcraft_doc::{CoreKind, MapKind, SymbolChoice, Xform};
use fantasymapcraft_engine::{Admission, Call, Caller, ToolError, TxState};
use fantasymapcraft_pack::{Mode, Pack};
use fantasymapcraft_tools::interact::overlay::Ghost;
use fantasymapcraft_tools::scatter::MAX_SAMPLES;
use serde_json::{Value, json};

use super::brush::{Brush, Pen};
use crate::app::sizes::Of;
use crate::app::{Editor, Focus, PendingEntry};
use crate::i18n::{message, tr, trf};
use crate::panels::library::{Group, group_of, mode_of, tags_of};

/// The footprint's reference radius; `Spraying::size` converts it to map units.
pub const RADIUS_PT: f64 = 40.0;
/// The density a spray brush starts with (the share of places that hold a symbol), and its range.
pub const DENSITY: f64 = 0.7;
pub const MIN_DENSITY: f64 = 0.05;
/// What it starts with on a Battle map.
pub const BATTLE_DENSITY: f64 = 0.5;
/// The footprint's radius on a City map at first, as a multiple of its symbol scale.
pub(super) const TOWN_RADIUS: f64 = 3.0;
/// The least time between two previews of a stroke, in milliseconds.
pub const PREVIEW_GAP_MS: f64 = 60.0;
/// How opaque the ghosts are drawn.
pub const GHOST_OPACITY: f64 = 0.6;
/// The spray records kept.
const RECORDS: usize = 16;

/// One instance a preview listed: what it shows and where.
#[derive(Clone, Debug, PartialEq)]
pub struct SprayInstance {
    pub choice: SymbolChoice,
    pub xform: Xform,
}

/// What one spray stroke sent (decision C7): its brush, the `scatter.spray` parameters without
/// the stamp (the seed included), which replay to the same instances, and what the preview it was
/// committed with listed.
#[derive(Clone, Debug, PartialEq)]
pub struct SprayRecord {
    pub brush: Brush,
    pub params: Value,
    pub shown: Vec<SprayInstance>,
    /// Whether what was placed was never drawn as ghosts (the pen let go before the previews caught
    /// up: it was worked out at pen-up, or previewed in its last frame).
    pub previewed_at_pen_up: bool,
    /// The stroke's samples left out (not sent): the whole stroke was refused, so the part shown was placed.
    pub left_out: usize,
}

/// What a preview of a stroke is made from: when none of it changed, it is not run again.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Input {
    samples: usize,
    density: u64,
    size: u64,
    keep_on_land: bool,
    view: ViewId,
    colour: Option<[u8; 4]>,
}

/// A preview of a stroke: the parameters it was made for (the seed included), what it answered.
#[derive(Clone, Debug)]
struct Previewed {
    /// Which preview of the stroke it is: the canvas says which one it drew last.
    generation: u64,
    params: Value,
    samples: usize,
    stamp: Value,
    seed: u64,
    masked: u64,
    instances: Vec<SprayInstance>,
}

/// The stroke while the pen is down.
#[derive(Debug)]
struct Stroke {
    brush: Brush,
    samples: Vec<Sample>,
    /// The footprint's radius in map units, fixed at pen-down.
    radius: f64,
    /// The Hand scale, proportional to the footprint and fixed at pen-down.
    scale: f64,
    /// As `scatter.spray` takes it.
    mix: Vec<Value>,
    /// The seed of every preview and of the commit, chosen at pen-down.
    seed: u64,
    /// The newest preview whose ghosts the canvas drew: what pen-up places when it holds every sample.
    drawn: Option<Previewed>,
    /// A newer preview whose ghosts are not drawn yet (the next frame draws them).
    pending: Option<Previewed>,
    /// The input of the last preview tried, shown or failed.
    tried: Option<Input>,
    /// When the next preview may run (the host's monotonic milliseconds).
    next_ms: f64,
    /// Why the last preview or its ghosts failed, said once.
    failed: Option<String>,
    /// Whether the stroke reached [`MAX_SAMPLES`] (said once).
    full: bool,
}

/// The spray brushes' settings and the stroke being drawn.
#[derive(Debug)]
pub struct Spraying {
    /// Map units per reference point of [`RADIUS_PT`], independent of the view.
    pub size: f64,
    /// Physical pixels per reference point at opening Fit, inverted.
    pub(crate) pixel_scale: f64,
    pub density: f64,
    pub keep_on_land: bool,
    stroke: Option<Stroke>,
    /// The ghosts to draw: the newest preview's instances, and which preview it is.
    pub(crate) ghosts: Arc<[Ghost]>,
    pub(crate) ghosts_generation: u64,
    /// Why the ghosts could not be made, if they could not (rule 15).
    pub(crate) ghosts_failed: Option<String>,
    /// The sprays placed whose ghosts are drawn until the canvas shows them (#784), beside the
    /// stroke's own.
    lifted: Vec<Lifted>,
    records: VecDeque<SprayRecord>,
    /// [`spray_slots`] of each kind for the loaded packs and mode they were found in.
    slots: RefCell<Option<SlotsFound>>,
    /// The previews tried, in all (tests).
    previews: u64,
}

/// A spray placed: its ghosts are drawn on until the tiles on screen show its edit (#784), so the
/// symbols never vanish between pen-up and the tiles drawn with them.
#[derive(Clone, Debug)]
struct Lifted {
    /// Its edit.
    tx: TxId,
    /// What it placed, as ghosts.
    ghosts: Vec<Ghost>,
    /// Or where what it erased stood ([`super::erase`]).
    marks: Vec<[f64; 2]>,
    /// The first generation of tiles drawn with the edit; `None` until the drawn map has it.
    shown_by: Option<u64>,
    /// The fewest redo steps the history had since it was placed (its commit clears them): more
    /// than that mean an undo, and the ghosts go.
    redo: usize,
    until_ms: f64,
}

/// How long a placed spray's ghosts are drawn at most while its tiles are on their way, in
/// milliseconds (the Biome brush's lifted stroke's).
const LINGER_MS: f64 = 3000.0;

/// How a stroke is sprayed, after the brush's name.
const HOW: &str = "click to fill the circle or drag to spray; press Space at the cursor to put it down, the arrows to draw and Space or Enter to lift it; [ and ] change the size.";

/// The brushes that each spray one kind of symbol, found in the loaded packs ([`spray_slots`]).
pub const KINDS: [Brush; 12] = [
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
];

/// The slots of each of [`KINDS`] for one set of packs (by content hash) and mode.
type SlotsFound = (Mode, Vec<[u8; 32]>, [Result<Vec<String>, &'static str>; KINDS.len()]);

impl Default for Spraying {
    fn default() -> Spraying {
        Spraying {
            size: 1.0,
            pixel_scale: 1.0,
            density: DENSITY,
            keep_on_land: true,
            stroke: None,
            ghosts: Arc::from(Vec::new()),
            ghosts_generation: 0,
            ghosts_failed: None,
            lifted: Vec::new(),
            records: VecDeque::new(),
            slots: RefCell::new(None),
            previews: 0,
        }
    }
}

impl Spraying {
    pub(crate) fn open_radius(&self) -> Option<f64> {
        self.stroke.as_ref().map(|s| s.radius)
    }

    /// Whether a stroke is being drawn.
    pub fn is_open(&self) -> bool {
        self.stroke.is_some()
    }

    /// [`spray_slots`] for `brush`, found again only when the packs or the mode change (the tray
    /// and the context bar ask every frame).
    fn slots(&self, brush: Brush, packs: &[Arc<Pack>], mode: Mode) -> Result<Vec<String>, &'static str> {
        let Some(i) = KINDS.iter().position(|b| *b == brush) else { return Err("This brush sprays no kind of symbol.") };
        let key: Vec<[u8; 32]> = packs.iter().map(|p| p.content_hash()).collect();
        let mut found = self.slots.borrow_mut();
        if !found.as_ref().is_some_and(|(m, k, _)| *m == mode && *k == key) {
            let all = KINDS.map(|b| spray_slots(b, packs, mode));
            *found = Some((mode, key, all));
        }
        found.as_ref().map_or(Err("This brush sprays no kind of symbol."), |(_, _, all)| all[i].clone())
    }

    /// Withdraws the stroke being drawn; whether there was one.
    pub(crate) fn cancel(&mut self) -> bool {
        self.ghosts = Arc::from(Vec::new());
        self.ghosts_failed = None;
        self.stroke.take().is_some()
    }

    /// How many instances the ghosts show.
    pub fn shown(&self) -> Option<usize> {
        self.stroke.as_ref().and_then(|s| s.drawn.as_ref()).map(|p| p.instances.len())
    }
}

/// The brush whose kind a slot is, by its group and the words of its tags and id (lowercased and
/// singular).
fn kind_of(slot: &str, words: &[String]) -> Option<Brush> {
    let has = |w: &str| words.iter().any(|x| x == w);
    let named = |w: &str| slot.split('.').any(|x| x == w);
    match group_of(slot) {
        // A wood of them is chosen, never drawn by a brush for green ones.
        Group::Trees if named("dry") || named("bare") => None,
        Group::Trees => Some(if named("open") {
            Brush::OpenTrees
        } else if named("slender") {
            Brush::SlenderConifers
        } else if named("pine") {
            Brush::Pines
        } else {
            Brush::Forests
        }),
        Group::Terrain if has("hill") => Some(if named("soft") {
            Brush::SoftHills
        } else if named("bold") {
            Brush::BoldHills
        } else {
            Brush::Hills
        }),
        Group::Terrain if has("mountain") => Some(if named("hatched") {
            Brush::HatchedMountains
        } else if named("fine") {
            Brush::FineMountains
        } else if named("low") {
            Brush::LowMountains
        } else {
            Brush::Mountains
        }),
        Group::Terrain if named("rocks") || named("boulder") => Some(Brush::Rocks),
        // Boulders in a room are props, those of a hillside rocks.
        _ if slot == "prop.boulder" => Some(Brush::Rocks),
        _ => None,
    }
}

/// The area slots a spray brush of a kind ([`KINDS`]) sprays: those of its kind
/// in the first loaded pack of `mode` that has any, in the pack's order; or why there are none
/// (rule 15).
pub fn spray_slots(brush: Brush, packs: &[Arc<Pack>], mode: Mode) -> Result<Vec<String>, &'static str> {
    for pack in packs {
        let slots: Vec<String> = pack
            .manifest()
            .area_slots
            .iter()
            .map(|s| s.as_str())
            .filter(|slot| pack.symbols().any(|s| s.mode() == mode && s.slot().as_str() == *slot))
            .filter(|slot| {
                let mut words: Vec<String> = tags_of(slot, group_of(slot), pack, mode, true).iter().map(|t| t.to_lowercase()).collect();
                words.extend(slot.split('.').map(str::to_owned));
                for w in &mut words {
                    if let Some(one) = w.strip_suffix('s') {
                        *w = one.to_owned();
                    }
                }
                kind_of(slot, &words) == Some(brush)
            })
            .map(str::to_owned)
            .collect();
        if !slots.is_empty() {
            return Ok(slots);
        }
    }
    Err(match brush {
        Brush::Mountains => "No package here has mountains to spray.",
        Brush::Hills => "No package here has hills to spray.",
        Brush::LowMountains => "No package here has low mountains to spray.",
        Brush::HatchedMountains => "No package here has hatched mountains to spray.",
        Brush::FineMountains => "No package here has fine mountains to spray.",
        Brush::SoftHills => "No package here has soft hills to spray.",
        Brush::BoldHills => "No package here has bold hills to spray.",
        Brush::OpenTrees => "No package here has branching trees to spray.",
        Brush::SlenderConifers => "No package here has slender conifers to spray.",
        Brush::Pines => "No package here has pines to spray.",
        Brush::Forests => "No package here has trees to spray.",
        Brush::Rocks => "No package here has rocks to spray.",
        _ => "This brush sprays no kind of symbol.",
    })
}

/// How many of a brush's symbols are of `slot`, beside its others: on a Battle map a wood of tall trees with a bush here and there, so
/// that one can walk in it; elsewhere as many of each.
fn share(slot: &str, mode: Option<Mode>) -> u32 {
    match slot {
        "tree.broadleaf" if mode == Some(Mode::Battle) => 3,
        "tree.conifer" if mode == Some(Mode::Battle) => 2,
        _ => 1,
    }
}

/// An instance as `scatter.preview` lists it (`instances`), back in the document's terms; one drawing of a package by the pack `session` takes
/// new things of that name from, as the command did.
fn instance_of(session: &fantasymapcraft_engine::Session, v: &Value) -> Option<SprayInstance> {
    let symbol = v.get("symbol")?;
    let choice = if let Some(item) = symbol.get("item").and_then(Value::as_str) {
        let listed = session.view().0.map(|map| map.packs()).unwrap_or_default();
        let pack = session.loaded().choose(listed, symbol.get("pack").and_then(Value::as_str)?)?;
        SymbolChoice::Pinned { pack: fantasymapcraft_tools::symbol::pack_ref(pack).ok()?, symbol: fantasymapcraft_doc::RefId::new(item).ok()? }
    } else {
        let slot = fantasymapcraft_pack::SlotId::new(symbol.get("slot").and_then(Value::as_str)?).ok()?;
        let seed = symbol.get("variant_seed").and_then(Value::as_u64)?;
        SymbolChoice::Slot { slot: fantasymapcraft_tools::symbol::slot_ref(&slot).ok()?, variant_seed: Seed(seed) }
    };
    let q = |k: &str| v.get(k).and_then(Value::as_f64).map(|mu| (mu * fantasymapcraft_base::units::QUANTA_PER_MU as f64).round() as i64);
    let rotation = (v.get("rotation").and_then(Value::as_f64)? * f64::from(ROTATION_STEPS) / 360.0).round().rem_euclid(f64::from(ROTATION_STEPS)) as u16;
    let scale = (v.get("scale").and_then(Value::as_f64)? * f64::from(SCALE_ONE)).round() as u32;
    let xform = Xform { x: q("x")?, y: q("y")?, rotation, scale, flip: v.get("flip").and_then(Value::as_bool)? };
    Some(SprayInstance { choice, xform })
}

/// The core layer a spray's `params` name.
fn core_of(params: &Value) -> CoreKind {
    params.get("core").and_then(Value::as_str).and_then(CoreKind::from_id).unwrap_or(CoreKind::WorldTerrain)
}

/// What is said once `stroke` placed `n` symbols; `refused`: only its first part, and why.
fn placed_said(stroke: &Stroke, n: usize, refused: Option<&str>) -> String {
    let n = n as u64;
    let words = match stroke.brush {
        Brush::Mountains => Message::plural("{n} mountain", "{n} mountains", n),
        Brush::Hills => Message::plural("{n} hill", "{n} hills", n),
        Brush::Forests => Message::plural("{n} tree", "{n} trees", n),
        Brush::Rocks => Message::plural("{n} rock", "{n} rocks", n),
        _ => Message::plural("{n} symbol", "{n} symbols", n),
    };
    let count = message(&words);
    match refused {
        Some(why) => trf("Placed {count}, along the first part of the drag only: {why} Drag again along the rest.", &[("count", &count), ("why", why)]),
        None if stroke.full => trf("Placed {count}. The drag was longer than one stroke can be: drag again from where they end.", &[("count", &count)]),
        None => trf("Placed {count}.", &[("count", &count)]),
    }
}

impl Editor {
    /// Why a spray brush cannot be taken on this map (rule 15), if it cannot.
    pub(crate) fn spray_unavailable(&self, brush: Brush) -> Option<String> {
        if !brush.sprays() || brush == Brush::Scatter {
            return None;
        }
        let mode = mode_of(self.kind()?);
        self.painting.spray.slots(brush, &self.asked_packs(), mode).err().map(|why| tr(why).to_owned())
    }

    /// The symbols the brush sprays: its kind's slots, or Scatter's chosen ones; or why none.
    pub(crate) fn spray_mix(&self, brush: Brush) -> Result<Vec<String>, String> {
        if brush == Brush::Scatter {
            if self.steps.mix.is_empty() {
                return Err(tr("Choose the symbols to scatter in Symbols first.").to_owned());
            }
            return Ok(self.steps.fill_slots());
        }
        let Some(kind) = self.kind() else { return Err(tr("Open a map to spray symbols.").to_owned()) };
        self.painting.spray.slots(brush, &self.asked_packs(), mode_of(kind)).map_err(|why| tr(why).to_owned())
    }

    /// Just taken (by [`Editor::choose_brush`]): the canvas has the keyboard and how to spray is
    /// said; Scatter with nothing chosen opens the Symbols sheet to choose the mix.
    pub(crate) fn took_spray_brush(&mut self, brush: Brush) {
        if brush == Brush::Scatter && self.steps.mix.is_empty() {
            self.tool_opens_symbols();
            self.focus = Some(Focus::SheetStart);
            let whole = trf("{brush}: choose symbols in Symbols, then {how}", &[("brush", tr(brush.name())), ("how", tr(HOW))]);
            self.say_hint(format!("{}: {}", tr(brush.name()), tr("Choose the symbols to scatter in Symbols first.")), whole);
            return;
        }
        // Symbols stays open beside Scatter, whose mix it holds.
        if !(brush == Brush::Scatter && self.sheet == Some(crate::Sheet::Symbols)) {
            self.leave_sheet_tool();
        }
        self.focus = Some(Focus::Canvas);
        self.say_how_to_spray(brush);
    }

    /// How `brush` sprays its mix, by pointer and by keyboard.
    pub(super) fn say_how_to_spray(&mut self, brush: Brush) {
        let mix = self.spray_mix(brush).map(|m| m.iter().map(|s| crate::panels::library::slot_label(s)).collect::<Vec<_>>().join(", ")).unwrap_or_default();
        let whole = trf("{brush} ({mix}): {how}", &[("brush", tr(brush.name())), ("mix", &mix), ("how", tr(HOW))]);
        self.say_hint(format!("{}: {}", tr(brush.name()), tr(brush.short_hint())), whole);
    }

    /// The layer the spray brush in hand places into: the one it was taken in; on a Battle map the Scatter brush's where a click would put
    /// its symbols.
    pub(crate) fn spray_core(&self) -> CoreKind {
        let here = self.active_core().filter(|core| self.painting.brush.is_some_and(|b| b.is_for(*core)));
        let here = here.unwrap_or(CoreKind::WorldTerrain);
        if self.painting.brush == Some(Brush::Scatter) { self.mix_core(&self.steps.fill_slots(), here) } else { here }
    }

    /// The footprint's radius now, in map units.
    pub(crate) fn spray_radius(&self) -> f64 {
        RADIUS_PT * self.painting.spray.size
    }

    /// Sets the density (the context bar), within its range.
    pub(crate) fn set_spray_density(&mut self, density: f64) {
        self.painting.spray.density = density.clamp(MIN_DENSITY, 1.0);
    }

    /// A spray brush's frame: its samples stamped as a stroke's and kept while the pen is down,
    /// the ghosts previewed now and then, the stroke sent at pen-up.
    pub(crate) fn draw_spray(&mut self, brush: Brush, pens: &[Pen]) {
        self.take_drawn_spray();
        let now = self.host.monotonic.now().as_secs_f64() * 1000.0;
        let positional = pens.iter().filter(|p| matches!(p, Pen::Down(_) | Pen::Move(_) | Pen::Up(Some(_)))).count();
        let mut times = self.painting.stamper.stamp(positional, now).into_iter();
        // The Hand's lengths follow the footprint, independently of zoom or current density.
        let scale = self.painting.spray.size * self.painting.spray.pixel_scale;
        let sample = |p: [f64; 2], t: f64| Sample { t_ms: t, x: p[0], y: p[1], scale, pressure: None, tilt: None, twist: None, tool: Tool::Mouse };
        for pen in pens {
            match *pen {
                Pen::Down(p) => {
                    let t = times.next().unwrap_or(now);
                    self.finish_spray();
                    if self.begin_spray(brush) {
                        if let Some(s) = self.painting.spray.stroke.as_mut() {
                            s.samples.push(sample(p, t));
                        }
                        self.painting.path = vec![p];
                    } else {
                        self.canvas.end_gesture();
                    }
                }
                Pen::Move(p) => {
                    let t = times.next().unwrap_or(now);
                    self.add_spray_sample(sample(p, t));
                }
                Pen::Up(at) => {
                    if let Some(p) = at {
                        let t = times.next().unwrap_or(now);
                        // A lift where the pen already is adds nothing.
                        if self.painting.spray.stroke.as_ref().is_some_and(|s| s.samples.last().is_none_or(|l| [l.x, l.y] != p)) {
                            self.add_spray_sample(sample(p, t));
                        }
                    }
                    self.finish_spray();
                }
                Pen::Cancel => {
                    if self.painting.spray.cancel() {
                        self.painting.path.clear();
                        self.say(tr("Stroke cancelled."));
                    }
                }
            }
        }
        self.preview_spray(now);
    }

    /// Adds a sample to the stroke and its drawn path, up to [`MAX_SAMPLES`] (said once when
    /// reached: the stroke stops growing there).
    fn add_spray_sample(&mut self, mut sample: Sample) {
        let Some(s) = self.painting.spray.stroke.as_mut() else { return };
        if s.samples.len() >= MAX_SAMPLES {
            if !std::mem::replace(&mut s.full, true) {
                self.warn(tr("This stroke is as long as one spray can be, so it grows no further: lift the pen to place it, then spray on."));
            }
            return;
        }
        sample.scale = s.scale;
        self.painting.path.push([sample.x, sample.y]);
        s.samples.push(sample);
    }

    /// Pen-down: whether the stroke may begin; a refusal is said.
    fn begin_spray(&mut self, brush: Brush) -> bool {
        let mix = match self.spray_mix(brush) {
            Ok(_) if brush == Brush::Scatter => self.steps.fill_mix(),
            Ok(mix) => mix.iter().map(|slot| crate::panels::mix::mix_item(slot, share(slot, self.kind().map(mode_of)))).collect(),
            Err(why) => {
                self.warn(why);
                return false;
            }
        };
        let core = self.spray_core();
        if self.refused_there(core, false) {
            return false;
        }
        if self.worked_locked(core) {
            self.warn(trf("The {layer} layer is locked: the brush places nothing there.", &[("layer", &self.worked_name(core))]));
            return false;
        }
        // One symbol placed by a click there is told of; a stroke would be a wood that nobody sees.
        if self.worked_hidden(core) {
            self.warn(trf(
                "The {layer} layer is hidden, so what the brush places there would not be seen. Show it in Layers.",
                &[("layer", &self.worked_name(core))],
            ));
            return false;
        }
        let radius = self.spray_radius();
        self.painting.spray.ghosts = Arc::from(Vec::new());
        self.painting.spray.ghosts_failed = None;
        let seed = self.place_seed();
        self.place_seq = self.place_seq.wrapping_add(1);
        self.painting.spray.stroke = Some(Stroke {
            brush,
            samples: Vec::new(),
            radius,
            scale: self.painting.spray.size * self.painting.spray.pixel_scale,
            mix,
            seed,
            drawn: None,
            pending: None,
            tried: None,
            next_ms: f64::NEG_INFINITY,
            failed: None,
            full: false,
        });
        true
    }

    /// What a preview of the stroke would be made from now.
    fn spray_input(&self, s: &Stroke) -> Input {
        let spray = &self.painting.spray;
        Input {
            samples: s.samples.len(),
            density: spray.density.to_bits(),
            size: self.next_size(&Of::Brush(s.brush)).to_bits(),
            keep_on_land: spray.keep_on_land,
            view: self.session.view().1,
            colour: self.next_colour(&Of::Brush(s.brush)).map(|(_, c)| c.0),
        }
    }

    /// `scatter.spray`'s parameters for the stroke as it stands, with its seed and without a
    /// stamp; `None` before pen-down. Movement within five screen points is a click disc.
    fn spray_params(&self, s: &Stroke) -> Option<Value> {
        let first = s.samples.first()?;
        let click = s.samples.iter().all(|p| {
            let (dx, dy) = (p.x - first.x, p.y - first.y);
            dx * dx + dy * dy <= (5.0 / self.canvas.shown_scale) * (5.0 / self.canvas.shown_scale)
        });
        let path = if click { &s.samples[..1] } else { &s.samples[..] };
        let samples: Vec<Value> = path.iter().map(|p| json!({ "t_ms": p.t_ms, "x": p.x, "y": p.y, "scale": p.scale })).collect();
        let spray = &self.painting.spray;
        let mut p = json!({
            "device": "mouse",
            "samples": samples,
            "mix": s.mix,
            "half_width": s.radius,
            "density": spray.density,
            "core": self.spray_core().id(),
            "seed": s.seed,
        });
        if let Some(size) = self.next_factor(&Of::Brush(s.brush)) {
            p["size"] = json!([size, size]);
        }
        if let Some((_, c)) = self.next_colour(&Of::Brush(s.brush)) {
            p["colour"] = json!(crate::panels::colours::hex(*c));
        }
        match self.kind() {
            // The open ground, clear of walls, doorways, furniture and trees placed one by one, is `scatter.spray`'s own there.
            Some(MapKind::Battle) => p["keep_on_land"] = json!(spray.keep_on_land),
            // `scatter.fill`'s city default. Not on land: a town has none, so nothing would be placed.
            // `places` are the buildings set by hand in Ground itself; a town's names lie over the trees.
            Some(MapKind::City) if spray.keep_on_land => {
                let built = [CoreKind::CityStreets, CoreKind::CityWalls, CoreKind::CityBuildings, CoreKind::CityWater];
                p["avoid"] = json!(built.map(|core| json!({ "core": core.id() })));
                p["places"] = json!(true);
            }
            // `scatter.fill`'s world default: on land, off roads, rivers, lakes and the sea, clear of settlements, landmarks and names.
            _ if spray.keep_on_land => {
                p["keep_on_land"] = json!(true);
                p["avoid"] = json!([{ "core": CoreKind::WorldPlaces.id() }, { "core": CoreKind::WorldWater.id() }]);
                p["places"] = json!(true);
            }
            _ => {}
        }
        self.name_worked(&mut p, self.spray_core());
        Some(p)
    }

    /// Runs the read-only `scatter.preview` of `params`: what it would place and its stamp.
    fn run_spray_preview(&mut self, params: &Value) -> Result<Previewed, String> {
        let authority = self.authority();
        let cancel = CancelToken::new();
        let call = Call { invocation: None, authority: &authority, cancel: &cancel, progress: &NoProgress };
        let registry = self.registry.clone();
        match registry.admit(&mut self.session, "scatter.preview", json!({ "spray": params, "instances": true }), &call) {
            Ok(Admission::Done(outcome)) => {
                let v = &outcome.value;
                let instances: Vec<SprayInstance> =
                    v.get("instances").and_then(Value::as_array).into_iter().flatten().filter_map(|v| instance_of(&self.session, v)).collect();
                let listed = v.get("instances").and_then(Value::as_array).map_or(0, Vec::len);
                if instances.len() != listed {
                    return Err(tr("The preview listed symbols the editor cannot read.").to_owned());
                }
                Ok(Previewed {
                    generation: 0,
                    params: params.clone(),
                    samples: params.get("samples").and_then(Value::as_array).map_or(0, Vec::len),
                    stamp: v.get("stamp").cloned().unwrap_or(Value::Null),
                    seed: v.get("seed").and_then(Value::as_u64).unwrap_or(0),
                    masked: v.get("report").and_then(|r| r.get("masked")).and_then(Value::as_u64).unwrap_or(0),
                    instances,
                })
            }
            // Read-only, so answered at once; were it ever left to run later, nothing is shown
            // or kept unchecked (#443).
            Ok(Admission::Pending { .. }) => Err(tr("The stroke could not be checked.").to_owned()),
            Err(r) => Err(self.told(&r.error.message())),
        }
    }

    /// The ghosts of `instances`: drawn as the target layer draws placed symbols.
    fn spray_ghosts_of(&self, instances: &[SprayInstance]) -> Result<Vec<Ghost>, String> {
        if instances.is_empty() {
            return Ok(Vec::new());
        }
        let map = self.session.view().0.ok_or_else(|| tr("No map is open.").to_owned())?;
        let look = self.session.look().ok_or_else(|| tr("The map has no look.").to_owned())?;
        let core = self.spray_core();
        // Into a layer the map does not have yet they go as into an empty one.
        let with = Some(map).filter(|m| m.lacks_core(core)).and_then(|m| m.with_core(core, crate::app::next_layer(m)?).ok());
        let map = with.as_ref().unwrap_or(map);
        let layer = self.worked_on(map, core).ok_or_else(|| tr("This map has no terrain layer.").to_owned())?;
        let items: Vec<(SymbolChoice, Xform)> = instances.iter().map(|i| (i.choice.clone(), i.xform)).collect();
        let cancel = CancelToken::new();
        let mut work = fantasymapcraft_derive::Work::new(fantasymapcraft_derive::Budget::default(), &cancel, &NoProgress);
        let made = fantasymapcraft_derive::instances_list(self.session.packs(), look, Some(map), &items, map.effective_scale(layer, false), &mut work)
            .map_err(|e| message(&e.message()))?;
        let opacity = Opacity::new(GHOST_OPACITY).map_err(|e| message(&e.message()))?;
        Ok(made.map(|(list, _)| vec![Ghost { list, opacity }]).unwrap_or_default())
    }

    /// The stroke's ghosts brought up to date with its input, when the throttle allows: the
    /// preview and its ghosts together, or neither (a failure clears the ghosts and is said once).
    fn preview_spray(&mut self, now: f64) {
        let Some(s) = self.painting.spray.stroke.as_ref() else { return };
        if now < s.next_ms {
            return;
        }
        let input = self.spray_input(s);
        if s.tried == Some(input) {
            return;
        }
        let Some(params) = self.spray_params(s) else { return };
        self.painting.spray.previews += 1;
        let started = self.host.monotonic.now().as_secs_f64() * 1000.0;
        let made = self.run_spray_preview(&params).and_then(|p| self.spray_ghosts_of(&p.instances).map(|g| (p, g)));
        let ended = self.host.monotonic.now().as_secs_f64() * 1000.0;
        let Some(s) = self.painting.spray.stroke.as_mut() else { return };
        s.tried = Some(input);
        s.next_ms = ended + PREVIEW_GAP_MS.max(3.0 * (ended - started).max(0.0));
        match made {
            Ok((mut p, ghosts)) => {
                // Drawn by the next frame's canvas; until then pen-up places the one drawn before.
                let generation = self.painting.spray.ghosts_generation.wrapping_add(1);
                p.generation = generation;
                p.samples = input.samples;
                s.pending = Some(p);
                s.failed = None;
                self.painting.spray.ghosts_generation = generation;
                self.painting.spray.ghosts = Arc::from(ghosts);
                self.painting.spray.ghosts_failed = None;
            }
            Err(why) => self.spray_failed(why),
        }
    }

    /// The stroke's preview whose ghosts the canvas drew last becomes what pen-up places; one it
    /// could not draw fails as a preview does.
    fn take_drawn_spray(&mut self) {
        let Some((generation, result)) = self.canvas.spray_drawn.clone() else { return };
        let Some(s) = self.painting.spray.stroke.as_mut() else { return };
        if !s.pending.as_ref().is_some_and(|p| p.generation == generation) {
            return;
        }
        match result {
            Ok(()) => s.drawn = s.pending.take(),
            Err(why) => self.spray_failed(why),
        }
    }

    /// A preview, or the drawing of its ghosts, failed: the ghosts go, pen-up places nothing until
    /// a later one is drawn, and that is said once.
    fn spray_failed(&mut self, why: String) {
        let Some(s) = self.painting.spray.stroke.as_mut() else { return };
        s.drawn = None;
        s.pending = None;
        let fresh = s.failed.as_deref() != Some(why.as_str());
        s.failed = Some(why.clone());
        self.painting.spray.ghosts = Arc::from(Vec::new());
        self.painting.spray.ghosts_failed = Some(why.clone());
        if fresh {
            self.warn(trf("What the stroke places cannot be shown, so lifting the pen now places nothing: {why}", &[("why", &why)]));
        }
    }

    /// Pen-up: the stroke as one `scatter.spray` edit with its preview's stamp, said with how many
    /// it placed; a refusal is said instead (rule 15) and nothing is kept.
    pub(crate) fn finish_spray(&mut self) {
        self.take_drawn_spray();
        let Some(mut stroke) = self.painting.spray.stroke.take() else { return };
        self.painting.path.clear();
        self.painting.spray.ghosts = Arc::from(Vec::new());
        self.painting.spray.ghosts_failed = None;
        let whole = |p: &Previewed| p.samples == stroke.samples.len();
        let mut refused = None;
        let (shown, at_pen_up) = match (stroke.drawn.take(), stroke.pending.take()) {
            (Some(p), _) if whole(&p) => (p, false),
            _ if stroke.failed.is_some() => {
                let why = stroke.failed.take().unwrap_or_default();
                self.warn(trf("Nothing was placed: {why}", &[("why", &why)]));
                return;
            }
            (_, Some(p)) if whole(&p) => (p, true),
            // The pen was let go before the previews caught up: the whole stroke is placed as it is, worked out once.
            (drawn, _) => {
                let Some(params) = self.spray_params(&stroke) else {
                    self.warn(tr("The stroke is too short to spray along: drag it further."));
                    return;
                };
                match (self.admit_spray(params.clone()), drawn) {
                    (Ok(Admission::Pending { admitted, spec }), _) => {
                        let shown = self.sprayed(&admitted.value);
                        if shown.is_empty() {
                            // An edit of nothing is none.
                            let _ = self.session.withdraw(admitted.tx);
                            let masked = admitted.value.get("report").and_then(|r| r.get("masked")).and_then(Value::as_u64).unwrap_or(0);
                            return self.nothing_fits(masked);
                        }
                        let ghosts = self.spray_ghosts_of(&shown).ok();
                        let said = self.placed_where(core_of(&params), placed_said(&stroke, shown.len(), None));
                        let record = SprayRecord { brush: stroke.brush, params, shown, previewed_at_pen_up: true, left_out: 0 };
                        return self.spray_admitted((admitted.tx, spec), said, record, ghosts);
                    }
                    (Ok(Admission::Done(_)), _) => return,
                    (Err(r), Some(p)) if !p.instances.is_empty() => {
                        refused = Some(self.told(&r.error.message()));
                        (p, false)
                    }
                    (Err(r), _) => {
                        self.warn(self.told(&r.error.message()));
                        return;
                    }
                }
            }
        };
        let left_out = stroke.samples.len().saturating_sub(shown.samples);
        let mut params = shown.params.clone();
        if shown.instances.is_empty() {
            return self.nothing_fits(shown.masked);
        }
        params["seed"] = json!(shown.seed);
        // What is placed, drawn on as ghosts until the tiles show it (#784).
        let placed_ghosts = self.spray_ghosts_of(&shown.instances).ok();
        let record = SprayRecord { brush: stroke.brush, params: params.clone(), shown: shown.instances.clone(), previewed_at_pen_up: at_pen_up, left_out };
        params["stamp"] = shown.stamp.clone();
        let said = self.placed_where(core_of(&params), placed_said(&stroke, shown.instances.len(), refused.as_deref()));
        match self.admit_spray(params) {
            Ok(Admission::Pending { admitted, spec }) => self.spray_admitted((admitted.tx, spec), said, record, placed_ghosts),
            // Only an invocation replayed (which the editor never sends) is done at once: a spray
            // edits, so it is admitted pending, and only then are its ghosts held.
            Ok(Admission::Done(_)) => {
                self.say(said);
                self.keep_spray(record);
            }
            Err(r) if matches!(r.error, ToolError::BaseChanged) => {
                self.warn(tr("The map changed while you sprayed, so nothing was placed: spray again."));
            }
            Err(r) => self.warn(self.told(&r.error.message())),
        }
    }

    /// Sends one `scatter.spray`.
    fn admit_spray(&mut self, params: Value) -> Result<Admission, fantasymapcraft_engine::Refusal> {
        let authority = self.authority();
        let cancel = CancelToken::new();
        let call = Call { invocation: None, authority: &authority, cancel: &cancel, progress: &NoProgress };
        let registry = self.registry.clone();
        registry.admit(&mut self.session, "scatter.spray", params, &call)
    }

    /// The symbols a `scatter.spray` just admitted, whose result is `value`, put on the map.
    fn sprayed(&self, value: &Value) -> Vec<SprayInstance> {
        let Some(map) = self.session.view().0 else { return Vec::new() };
        let ids = value.get("instances").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_u64);
        let of = |id| match map.object(fantasymapcraft_base::ObjectId::from_raw(id)?)?.payload() {
            fantasymapcraft_doc::Payload::Instance { choice, xform, .. } => Some(SprayInstance { choice: choice.clone(), xform: *xform }),
            _ => None,
        };
        ids.filter_map(of).collect()
    }

    /// Says why a stroke placed nothing: `masked` places of it lie where nothing may stand.
    fn nothing_fits(&mut self, masked: u64) {
        self.warn(if masked > 0 && self.cell_mu().is_some() {
            tr("Nothing was placed: rooms, laid floors, water, rock, walls or what stands there take the ground under the stroke. Make them smaller, or untick Keep clear of rooms and water.")
        } else if masked > 0 && self.kind() == Some(MapKind::City) {
            tr("Nothing was placed: streets, houses, walls or water take the ground under the stroke. Make the symbols smaller, or untick Keep clear of streets and houses.")
        } else if masked > 0 {
            tr("Nothing was placed: the stroke lies off land, or symbols of this size have no room beside it clear of water, roads, places and names. Make them smaller, or untick Keep on land.")
        } else {
            tr("No symbols fit under the stroke: make the brush bigger or drag further.")
        });
    }

    /// A spray is on its way: it is said, kept, and its ghosts drawn until the canvas shows it.
    fn spray_admitted(&mut self, (tx, tool): (TxId, &'static str), said: String, record: SprayRecord, ghosts: Option<Vec<Ghost>>) {
        let title = self.registry.get(tool).map_or(tool, |s| s.title);
        self.pending.push(PendingEntry { tx, tool, title, caller: Caller::Ui, run: None, shown: 0, said: None });
        self.say_edit(said);
        self.keep_spray(record);
        if let Some(ghosts) = ghosts.filter(|g| !g.is_empty()) {
            self.lift_spray(tx, ghosts);
        }
    }

    /// Draws `ghosts`, what spray `tx` placed, until the canvas shows it ([`Editor::settle_spray`]).
    fn lift_spray(&mut self, tx: TxId, ghosts: Vec<Ghost>) {
        self.lift_placed(tx, ghosts, Vec::new());
    }

    /// Keeps `marks`, where what `tx` erased stood, until the canvas shows the map without it.
    pub(super) fn linger_marks(&mut self, tx: TxId, marks: Vec<[f64; 2]>) {
        self.lift_placed(tx, Vec::new(), marks);
    }

    /// Where the symbols stand that a stroke would erase, or erased and the canvas still shows.
    pub(crate) fn erase_marks(&self) -> Vec<[f64; 2]> {
        self.painting.spray.lifted.iter().flat_map(|l| l.marks.iter().copied()).chain(self.painting.erase.feet()).collect()
    }

    fn lift_placed(&mut self, tx: TxId, ghosts: Vec<Ghost>, marks: Vec<[f64; 2]>) {
        let redo = self.session.history().redo_steps().count();
        let until_ms = self.host.monotonic.now().as_secs_f64() * 1000.0 + LINGER_MS;
        self.painting.spray.lifted.push(Lifted { tx, ghosts, marks, shown_by: None, redo, until_ms });
    }

    /// Lets go of each placed spray's ghosts once the canvas shows its edit, or the edit was
    /// withdrawn, failed or undone, or past [`LINGER_MS`]; once a frame, before the canvas draws
    /// `view`.
    pub(crate) fn settle_spray(&mut self, view: ViewId) {
        if self.painting.spray.lifted.is_empty() {
            return;
        }
        // The tiles of a view the canvas has not drawn are the next generation's.
        let by = self.canvas.generation() + u64::from(self.canvas.shown_view() != Some(view));
        let now = self.host.monotonic.now().as_secs_f64() * 1000.0;
        let redo = self.session.history().redo_steps().count();
        let mut lifted = std::mem::take(&mut self.painting.spray.lifted);
        lifted.retain_mut(|l| {
            if l.shown_by.is_none() && self.session.drawn_has(l.tx) {
                l.shown_by = Some(by);
            }
            let gone = matches!(self.session.state(l.tx), None | Some(TxState::Cancelled | TxState::Failed));
            let undone = redo > l.redo;
            l.redo = l.redo.min(redo);
            let shown = l.shown_by.is_some_and(|by| self.canvas.shows_by(by));
            !(gone || undone || shown || now >= l.until_ms)
        });
        self.painting.spray.lifted = lifted;
    }

    /// The ghosts the canvas draws: the placed sprays' held ones, then the stroke's own.
    pub(crate) fn spray_ghosts_to_draw(&self) -> Arc<[Ghost]> {
        let spray = &self.painting.spray;
        if spray.lifted.is_empty() {
            return Arc::clone(&spray.ghosts);
        }
        spray.lifted.iter().flat_map(|l| l.ghosts.iter().cloned()).chain(spray.ghosts.iter().cloned()).collect()
    }

    /// Whether a placed spray's ghosts are held, and drawn, while the canvas does not show it yet
    /// (tests).
    pub fn spray_lifted(&self) -> bool {
        !self.painting.spray.lifted.is_empty() && self.canvas.spray_ghosts.failed.is_none() && self.canvas.spray_ghosts.bytes() > 0
    }

    fn keep_spray(&mut self, record: SprayRecord) {
        let records = &mut self.painting.spray.records;
        if records.len() == RECORDS {
            records.pop_front();
        }
        records.push_back(record);
    }

    /// The spray strokes the editor sent, oldest first (the last 16; tests and bug reports).
    pub fn spray_records(&self) -> Vec<SprayRecord> {
        self.painting.spray.records.iter().cloned().collect()
    }

    /// What the stroke's ghosts show now: the instances of the newest preview the canvas drew,
    /// what pen-up places (tests).
    #[doc(hidden)]
    pub fn spray_shown(&self) -> Option<Vec<SprayInstance>> {
        self.painting.spray.stroke.as_ref().and_then(|s| s.drawn.as_ref()).map(|p| p.instances.clone())
    }

    /// Whether the stroke's ghosts are drawn on the canvas now (a list made and composed, neither
    /// failing; tests).
    #[doc(hidden)]
    pub fn spray_ghosts_drawn(&self) -> bool {
        !self.painting.spray.ghosts.is_empty()
            && self.painting.spray.ghosts_failed.is_none()
            && self.canvas.spray_ghosts.failed.is_none()
            && self.canvas.spray_ghosts.bytes() > 0
    }

    /// The stroke's samples and the points of its drawn path, while the pen is down (tests).
    #[doc(hidden)]
    pub fn spray_samples(&self) -> Option<(usize, usize)> {
        self.painting.spray.stroke.as_ref().map(|s| (s.samples.len(), self.painting.path.len()))
    }

    /// Paints `pens` as one frame's (tests: more samples in a frame than the harness sends).
    #[doc(hidden)]
    pub fn paint_pens(&mut self, pens: &[Pen]) {
        self.paint(pens);
    }

    /// How many previews spray strokes have tried (tests).
    #[doc(hidden)]
    pub fn spray_previews(&self) -> u64 {
        self.painting.spray.previews
    }

    /// The spray brushes' density (tests).
    pub fn spray_density(&self) -> f64 {
        self.painting.spray.density
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rule 15: a spray brush finds the area slots of its kind in the loaded packs, one pack's
    /// art together, and where no pack has any (another kind of map here) says why instead.
    #[test]
    fn a_spray_brush_takes_its_kinds_slots_or_says_why_none() {
        let packs = fantasymapcraft_tools::packs::host_packs().unwrap();
        let mountains = spray_slots(Brush::Mountains, &packs, Mode::World).unwrap();
        let hills = spray_slots(Brush::Hills, &packs, Mode::World).unwrap();
        let forests = spray_slots(Brush::Forests, &packs, Mode::World).unwrap();
        assert!(mountains.iter().any(|s| s == "terrain.mountain") && !mountains.iter().any(|s| s == "terrain.hill"), "{mountains:?}");
        assert!(hills.iter().any(|s| s == "terrain.hill") && !hills.iter().any(|s| mountains.contains(s)), "{hills:?}");
        assert!(forests.iter().all(|s| s.starts_with("tree.")) && forests.len() > 1, "one pack's trees, not the placeholders beside them: {forests:?}");
        let low = spray_slots(Brush::LowMountains, &packs, Mode::World).unwrap();
        let soft = spray_slots(Brush::SoftHills, &packs, Mode::World).unwrap();
        assert!(!low.is_empty() && !low.iter().any(|s| mountains.contains(s)), "Mountains draws none of Low mountains': {low:?}");
        assert!(!soft.is_empty() && !soft.iter().any(|s| hills.contains(s)), "Hills draws none of Soft hills': {soft:?}");
        let bold = spray_slots(Brush::BoldHills, &packs, Mode::World).unwrap();
        let open = spray_slots(Brush::OpenTrees, &packs, Mode::World).unwrap();
        assert!(!bold.is_empty() && !bold.iter().any(|s| hills.contains(s) || soft.contains(s)), "Hills and Soft hills draw none of Bold hills': {bold:?}");
        assert!(!open.is_empty() && !open.iter().any(|s| forests.contains(s)), "Forests draws none of Branching trees': {open:?}");
        for slot in ["tree.dry", "tree.bare"] {
            let brushes: Vec<Brush> =
                KINDS.into_iter().filter(|b| spray_slots(*b, &packs, Mode::World).is_ok_and(|slots| slots.iter().any(|s| s == slot))).collect();
            assert!(packs[0].is_area_slot(slot) && brushes.is_empty(), "{slot} fills areas, but is no brush's: {brushes:?}");
        }
        let above = packs.iter().find(|p| p.symbols().any(|s| s.mode() == Mode::Battle && s.slot().as_str() == "tree.bare")).unwrap();
        assert!(above.is_area_slot("tree.bare"), "a bare tree fills areas on a Battle map too");
        // A kind is told from the others by its slot's id, and is no other brush's.
        for (slot, word, brush) in [
            ("terrain.mountain.low.hatched", "mountain", Brush::HatchedMountains),
            ("terrain.mountain.low.hatched.short", "mountain", Brush::HatchedMountains),
            ("terrain.mountain.low.fine", "mountain", Brush::FineMountains),
            ("terrain.mountain.low", "mountain", Brush::LowMountains),
            ("tree.conifer.slender", "tree", Brush::SlenderConifers),
            ("tree.pine", "tree", Brush::Pines),
            ("tree.conifer", "tree", Brush::Forests),
        ] {
            assert_eq!(kind_of(slot, &[word.to_owned()]), Some(brush), "{slot}");
        }
        // Seen from above there are trees and bushes, and more of the first; what is no tree is no brush's.
        let mut above = spray_slots(Brush::Forests, &packs, Mode::Battle).unwrap();
        assert!(above.len() > 2 && above.iter().all(|s| group_of(s) == Group::Trees && s != "tree.bare"), "{above:?}");
        above.sort_by_key(|s| share(s, Some(Mode::Battle)));
        assert!(above[0] == "tree.bush" && share(&above[1], Some(Mode::Battle)) > share(&above[0], Some(Mode::Battle)), "{above:?}");
        let rocks = spray_slots(Brush::Rocks, &packs, Mode::Battle).unwrap();
        assert!(["terrain.rocks", "prop.boulder"].iter().all(|s| rocks.iter().any(|r| r == s)) && !rocks.iter().any(|r| r == "terrain.marsh"), "{rocks:?}");
        for brush in KINDS.into_iter().filter(|b| !matches!(b, Brush::Forests | Brush::Rocks)) {
            let why = spray_slots(brush, &packs, Mode::Battle).unwrap_err();
            assert!(why.starts_with("No package here has"), "{brush:?}: {why}");
        }
    }
}
