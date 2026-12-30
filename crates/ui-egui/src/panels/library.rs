//! The Symbols sheet (D166 J3, R5 V5 lean): lists loaded symbols by slot, grouped into Terrain,
//! Trees, Settlements, Landmarks and Ornaments, each with a small picture rendered once on a
//! background [`Worker`] and cached (never per frame), and a search box filtering by slot name.
//!
//! Choosing a symbol (click, or Enter/Space on the focused tile) arms the canvas: each click or
//! Space at the keyboard cursor places it through `symbol.place` by slot (AGENTS.md rule 14), into
//! the active layer when it takes symbols else the slot's natural layer (terrain/tree -> Terrain,
//! settlement/landmark -> Places, ornament -> Finish), one undo step each; Escape disarms.
//!
//! **The Library** (R5 V5a, E3.4): the search box matches a symbol's name, slot id and tags; a
//! row of tag chips filters by one tag, and "In this map" by what the map already uses (read
//! through the registered query `symbol.used`, once per view, never by walking the document). Packs
//! carry no tags, so a slot's tags are derived from what they do carry ([`tags_of`]): its group,
//! the middle words of its slot id, its symbols' variant groups, and "Fills areas" for an area
//! slot. Every change of the search or the filters announces how many symbols are shown.
//!
//! **Keyboard and accessibility** (rule 21): the picture grid uses roving focus (one Tab stop),
//! arrow keys move egui's focus directly with `request_focus` across columns, rows and groups,
//! Home and End jump to the first and last visible item, and Enter chooses. Each item exposes
//! `Role::ListBoxOption`, a translated name starting with its visible label, and its selected
//! (armed) state; arming and disarming are announced through the status line's live region.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::thread::ThreadId;
use std::time::Duration;

use egui::{Color32, Context, Id, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui, UiBuilder, Vec2};
use fantasymapcraft_base::{Explain, Message};
use fantasymapcraft_derive::{Backend, CancelToken, Defs, DisplayList, Lod, NoProgress, Output, Pixels, Target, ViewId};
use fantasymapcraft_doc::{CoreKind, LookOverrides, MapKind, PayloadKind};
use fantasymapcraft_geom::{GridPoint, GridRect};
use fantasymapcraft_pack::{ItemId, Look, Mode, Pack, Palette, SlotId, Symbol};
use fantasymapcraft_render::CpuBackend;
use fantasymapcraft_tools::symbol::{instead_among, instead_of};
use fantasymapcraft_tools::symbol_list::{fills_areas, fitted, has_its_own_tool};

use fantasymapcraft_engine::{Admission, Call, Loaded, NotOffered, TxState};

use crate::app::{Editor, Focus};
use crate::i18n::{message, tr, tr_text, trf};
use crate::jobs::Worker;
use crate::theme::Tokens;

/// Thumbnail side in pixels (rendered once on a worker and uploaded as an egui texture).
pub const THUMB_PX: u32 = 64;
/// Columns in the picture grid inside the 340 pt right sheet.
const COLS: usize = 3;
/// Picture area height in points inside each symbol tile.
const PIC_SIDE: f32 = 58.0;
/// A sheet lower than this, in points, keeps what stands above the symbols to a line each.
const SHORT_SHEET: f32 = 520.0;
/// Label area height in points below the picture inside each symbol tile: for a name on one line, on a line more.
const LABEL_H: f32 = 22.0;
const LABEL_LINE: f32 = 14.0;

/// The symbol groups of World Parchment, Market Town and Stone and Timber, in the sheet's order,
/// plus a fallback for any other slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Group {
    Buildings,
    Terrain,
    Trees,
    Settlements,
    Landmarks,
    Walls,
    Waterside,
    Furniture,
    Containers,
    StoneAndFire,
    Stairs,
    Ornaments,
    SeaMonsters,
    Animals,
    Creatures,
    Other,
}

impl Group {
    /// All groups in display order.
    const ALL: [Group; 16] = [
        Group::Buildings,
        Group::Terrain,
        Group::Trees,
        Group::Settlements,
        Group::Landmarks,
        Group::Walls,
        Group::Waterside,
        Group::Furniture,
        Group::Containers,
        Group::StoneAndFire,
        Group::Stairs,
        Group::Ornaments,
        Group::SeaMonsters,
        Group::Animals,
        Group::Creatures,
        Group::Other,
    ];

    /// The translated heading for this group.
    pub(crate) fn title(self) -> &'static str {
        tr(self.english())
    }

    /// The heading in English: the translation key, and the group's tag.
    fn english(self) -> &'static str {
        match self {
            Group::Buildings => "Buildings",
            Group::Terrain => "Terrain",
            Group::Trees => "Trees",
            Group::Settlements => "Settlements",
            Group::Landmarks => "Landmarks",
            Group::Walls => "Walls",
            Group::Waterside => "Waterside",
            Group::Furniture => "Furniture",
            Group::Containers => "Containers",
            Group::StoneAndFire => "Stone and fire",
            Group::Stairs => "Stairs and ladders",
            Group::Ornaments => "Ornaments",
            Group::SeaMonsters => "Sea monsters",
            Group::Animals => "Animals",
            Group::Creatures => "Fantasy creatures",
            Group::Other => "Other",
        }
    }
}

/// The tag every area slot carries (a slot a fill can scatter).
const AREA_TAG: &str = "Fills areas";

/// `word` (a slot id's or variant group's) as a tag: its words spaced, the first capitalised.
fn tag_word(word: &str) -> String {
    let spaced = word.replace(['_', '-'], " ");
    let mut chars = spaced.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// The tags of `slot` (English, the translation keys), derived from what the packs carry: its
/// group, the middle words of its id (`terrain.range.left`: Range), the variant groups of its
/// symbols in `pack` and [`AREA_TAG`] when a loaded pack declares it an area slot. The group comes
/// first, the area tag last, the others in byte order.
pub(crate) fn tags_of(slot: &str, group: Group, pack: &Pack, mode: Mode, area: bool) -> Vec<String> {
    let mut words = std::collections::BTreeSet::new();
    let parts: Vec<&str> = slot.split('.').collect();
    // The middle word of an animal's or a monster's id says no more than its group does.
    let grouped = matches!(group, Group::SeaMonsters | Group::Animals | Group::Creatures);
    if let Some(middle) = parts.get(1..parts.len().saturating_sub(1)).filter(|_| !grouped) {
        for word in middle {
            words.insert(tag_word(word));
        }
    }
    for symbol in pack.symbols().filter(|s| s.mode() == mode && s.slot().as_str() == slot) {
        if let Some(g) = &symbol.info().variant_group {
            words.insert(tag_word(g.as_str()));
        }
    }
    words.remove(group.english());
    words.remove(AREA_TAG);
    let mut tags = vec![group.english().to_owned()];
    tags.extend(words);
    if area {
        tags.push(AREA_TAG.to_owned());
    }
    tags
}

/// Which group a slot belongs to, by its prefix.
pub(crate) fn group_of(slot: &str) -> Group {
    let (slot, _) = slot_and_pack(slot);
    if slot.starts_with("terrain.") {
        Group::Terrain
    } else if slot.starts_with("tree.") || slot.starts_with("forest.") {
        Group::Trees
    } else if slot.starts_with("settlement.") {
        Group::Settlements
    } else if slot.starts_with("landmark.") {
        Group::Landmarks
    } else if slot.starts_with("ornament.sea.") {
        Group::SeaMonsters
    } else if slot.starts_with("ornament.land.") {
        Group::Animals
    } else if slot.starts_with("ornament.creature.") {
        Group::Creatures
    } else if slot.starts_with("ornament.") {
        Group::Ornaments
    } else {
        match slot {
            "town.church" | "town.hall" | "town.cross" | "town.rotunda" | "town.guildhall" | "town.cathedral" | "town.abbey" | "town.mill" | "town.inn" => {
                Group::Landmarks
            }
            "town.wall" | "town.wall.corner" | "town.tower" | "town.gate" => Group::Walls,
            "town.quay" | "town.bridge" => Group::Waterside,
            "town.tree" | "town.hedge" => Group::Trees,
            "prop.bed" | "prop.bench" | "prop.bookshelf" | "prop.chair" | "prop.counter" | "prop.rack" | "prop.rug" | "prop.table" => Group::Furniture,
            "prop.barrel" | "prop.chest" | "prop.crate" | "prop.sacks" => Group::Containers,
            "prop.altar" | "prop.boulder" | "prop.brazier" | "prop.fire" | "prop.pillar" | "prop.rubble" | "prop.sarcophagus" | "prop.statue" | "prop.well" => {
                Group::StoneAndFire
            }
            "prop.ladder" | "prop.stairs" | "prop.trapdoor" => Group::Stairs,
            _ if slot.starts_with("town.") => Group::Buildings,
            _ => Group::Other,
        }
    }
}

/// Whether `slot` is a town's building, which can turn to face a street.
pub(crate) fn is_building(slot: &str) -> bool {
    slot.starts_with("town.") && matches!(group_of(slot), Group::Buildings | Group::Landmarks)
}

/// Display order rank inside a group for the standard World Parchment and Market Town slots, so
/// mountains come before hills, range pieces read left-middle-right, settlements grow from hamlet to
/// city, those of loose, of clustered and of close houses after them, and houses from small to large.
fn slot_order(slot: &str) -> (u8, &str) {
    let rank = match slot {
        "terrain.mountain" => 0,
        // The two whose names take two lines share a row of three, so that the next is whole in a small window too.
        "terrain.mountain.low.fine" => 1,
        "terrain.mountain.low.hatched" | "terrain.mountain.low.hatched.short" => 2,
        "terrain.mountain.low" => 3,
        "terrain.hill" => 4,
        "terrain.hill.soft" => 5,
        "terrain.hill.bold" => 6,
        "terrain.range.left" => 7,
        "terrain.range.middle" => 8,
        "terrain.range.right" => 9,
        "terrain.plain" => 10,
        "terrain.marsh" => 11,
        "terrain.boulder" | "terrain.rocks" => 12,
        "terrain.field" => 13,
        "tree.broadleaf" => 0,
        "tree.conifer" => 1,
        "tree.conifer.slender" => 2,
        "tree.pine" => 3,
        "tree.broadleaf.open" => 4,
        "tree.dry" => 5,
        "tree.bare" => 6,
        "tree.bush" => 7,
        "forest.tree" => 8,
        "settlement.hamlet" => 0,
        "settlement.village" => 1,
        "settlement.town" => 2,
        "settlement.walled" => 3,
        "settlement.city" => 4,
        "settlement.hamlet.loose" => 5,
        "settlement.village.loose" => 6,
        "settlement.town.loose" => 7,
        "settlement.hamlet.clustered" => 8,
        "settlement.village.clustered" => 9,
        "settlement.town.clustered" => 10,
        "settlement.village.close" => 11,
        "settlement.town.close" => 12,
        "landmark.castle" => 0,
        "landmark.tower" => 1,
        "landmark.temple" => 2,
        "landmark.ruin" => 3,
        "landmark.port" => 4,
        "landmark.windmill" => 5,
        "landmark.bridge" | "landmark.bridge.timber" => 6,
        "landmark.cave" => 7,
        "landmark.stones" => 8,
        "landmark.stones.ring" => 9,
        "landmark.tents" => 10,
        "landmark.lighthouse" => 11,
        "landmark.temple.columns" => 12,
        "landmark.pyramid" => 13,
        "landmark.keep" => 14,
        "landmark.arches" => 15,
        "landmark.dam" => 16,
        "ornament.compass.plain" => 0,
        "ornament.compass.ornate" => 1,
        "ornament.compass.lettered" => 2,
        "ornament.compass.star" => 3,
        "ornament.corner" => 4,
        "ornament.corner.stepped" => 5,
        "ornament.corner.stepped.double" => 6,
        "ornament.sea.serpent" | "ornament.land.elk" | "ornament.creature.dragon" => 0,
        "ornament.sea.leviathan" | "ornament.land.stag" | "ornament.creature.centaur" => 1,
        "ornament.sea.kraken" | "ornament.land.camel" | "ornament.creature.golem" => 2,
        "ornament.land.elephant" | "ornament.creature.warg" => 3,
        "ornament.land.bear" | "ornament.creature.cyclops" => 4,
        "ornament.land.lion" | "ornament.creature.mimic" => 5,
        "ornament.land.kangaroo" | "ornament.creature.watcher" => 6,
        "ornament.land.llama" => 7,
        "ornament.land.penguin" => 8,
        "town.house.small" | "town.wall" => 0,
        "town.house.medium" | "town.wall.corner" => 1,
        "town.house.large" | "town.tower" => 2,
        "town.row" | "town.gate" => 3,
        _ => u8::MAX,
    };
    (rank, slot)
}

thread_local! {
    /// The kind of the open map, whose symbols are spoken of: one slot's picture can be something else on another kind.
    static NAMED_ON: std::cell::Cell<MapKind> = const { std::cell::Cell::new(MapKind::World) };
}

/// What packages made by others call the kinds of things the program has no word for, by slot.
static NAMED_BY_OTHERS: std::sync::RwLock<BTreeMap<String, String>> = std::sync::RwLock::new(BTreeMap::new());

/// Kinds of things the program has no word for are called what `packs` call them from now on, the first that has one.
pub(crate) fn name_symbols_by(packs: &[Arc<Pack>]) {
    let mut names = BTreeMap::new();
    for pack in packs.iter().filter(|p| !p.is_ours()) {
        for slot in pack.about().into_iter().flat_map(|about| about.slot_names.keys()) {
            let kind = MapKind::World;
            let theirs = fantasymapcraft_tools::object::slot_label_of(pack, kind, slot);
            if theirs != fantasymapcraft_tools::object::slot_label_on(kind, slot.as_str()) {
                names.entry(slot.as_str().to_owned()).or_insert(theirs);
            }
        }
    }
    if let Ok(mut had) = NAMED_BY_OTHERS.write() {
        had.extend(names);
    }
}

/// What a kind of thing is known by in the lists of symbols: its slot, or, where it is asked of one package and not of the map's, that slot, `@`
/// and the package's id. No slot has that sign.
pub(crate) fn slot_key(slot: &str, pack: &str) -> String {
    format!("{slot}@{pack}")
}

/// The slot of `key`, and the package it is asked of, if of one ([`slot_key`]).
pub(crate) fn slot_and_pack(key: &str) -> (&str, Option<&str>) {
    key.split_once('@').map_or((key, None), |(slot, pack)| (slot, Some(pack)))
}

/// Symbols are called what they are on a map of `kind` from now on ([`slot_label`]); said each frame, before anything is.
pub(crate) fn name_symbols_on(kind: MapKind) {
    NAMED_ON.with(|k| k.set(kind));
}

/// Human-readable translated label for a symbol slot (rule 16), on the open map.
pub(crate) fn slot_label(slot: &str) -> String {
    let (slot, _) = slot_and_pack(slot);
    if let Some(name) = NAMED_BY_OTHERS.read().ok().and_then(|names| names.get(slot).cloned()) {
        return name;
    }
    tr_text(&fantasymapcraft_tools::object::slot_label_on(NAMED_ON.with(std::cell::Cell::get), slot))
}

/// [`slot_label`] of a name that is a slot's, by the program's words or those of an open pack.
pub(crate) fn label_if_slot(name: &str) -> Option<String> {
    let theirs = || NAMED_BY_OTHERS.read().is_ok_and(|names| names.contains_key(name));
    (fantasymapcraft_tools::object::has_label(name) || theirs()).then(|| slot_label(name))
}

/// Other words a slot is looked for by, in English and as shown.
fn slot_words(slot: &str) -> Vec<String> {
    let mut words: Vec<String> = fantasymapcraft_tools::object::slot_words(slot).iter().flat_map(|w| [(*w).to_owned(), tr_text(w)]).collect();
    words.dedup();
    words
}

/// The natural core layer a slot belongs to when the active layer does not take symbols.
pub(crate) fn natural_core(slot: &str, kind: MapKind) -> CoreKind {
    home(group_of(slot), kind)
}

/// The core layer the symbols of `group` go into on a map of `kind`.
fn home(group: Group, kind: MapKind) -> CoreKind {
    match kind {
        MapKind::World => match group {
            // Animals and creatures stand among the trees and the hills, a tree before them in front.
            Group::Terrain | Group::Trees | Group::Animals | Group::Creatures => CoreKind::WorldTerrain,
            Group::Settlements | Group::Landmarks => CoreKind::WorldPlaces,
            // A sea monster marks the map as a compass does.
            Group::Ornaments | Group::SeaMonsters => CoreKind::WorldFinish,
            _ => CoreKind::WorldTerrain,
        },
        MapKind::City => match group {
            Group::Walls => CoreKind::CityWalls,
            Group::Waterside => CoreKind::CityWater,
            Group::Terrain | Group::Trees => CoreKind::CityGround,
            Group::Ornaments => CoreKind::CityFinish,
            _ => CoreKind::CityBuildings,
        },
        // As `symbol.place` sorts them.
        MapKind::Battle if group == Group::Trees => CoreKind::BattleTrees,
        MapKind::Battle if group == Group::Terrain => CoreKind::BattleTerrain,
        MapKind::Battle => CoreKind::BattleProps,
    }
}

/// The core layer `symbol.place` writes into: the active layer when it accepts placed symbols,
/// else the slot's [`natural_core`]; for a World map's settlement always the latter, as by command: below the roads the way to it would
/// be drawn over its houses. On a City map always the latter: every layer but Paper and
/// Names takes symbols there, and a house on the Streets layer would lie under the next street. So on a Battle map: a prop placed from
/// the Walls tab is found again among the Props.
pub(crate) fn target_core(active: Option<CoreKind>, slot: &str, kind: MapKind) -> CoreKind {
    match active.filter(|_| kind == MapKind::World && group_of(slot) != Group::Settlements) {
        Some(core) if core.accepts(PayloadKind::Instance) => core,
        _ => natural_core(slot, kind),
    }
}

/// The pack mode matching `kind`.
pub(crate) fn mode_of(kind: MapKind) -> Mode {
    match kind {
        MapKind::World => Mode::World,
        MapKind::City => Mode::City,
        MapKind::Battle => Mode::Battle,
    }
}

/// What the lists of symbols offer: of the packs a map draws from, those whose package is shown, then what the person's packages have for its
/// kind, each in the version a command takes it by its name in (`Loaded::offered`).
#[derive(Clone, Debug, Default)]
pub(crate) struct OfferedPacks {
    /// The packs the map asks, then the others.
    pub(crate) packs: Vec<Arc<Pack>>,
    pub(crate) offers: Offers,
    /// The person's packages of which nothing is offered and that the map does not ask.
    without: Vec<Arc<Pack>>,
}

/// Which of the packs of [`OfferedPacks`] are offered.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Offers {
    /// How many of them the map asks.
    asked: usize,
    /// Where the person's packages that are offered are, one of each id.
    theirs: Vec<usize>,
    not: NotOffered,
}

impl OfferedPacks {
    /// The names of the packages that are not shown and that these lists would have more things with.
    fn not_here(&self, mode: Mode, look: Option<&Look>) -> Vec<String> {
        let asked = self.packs.get(..self.offers.asked).unwrap_or_default();
        let own = |p: &Pack| look.is_some_and(|l| p.look(&l.id) == Some(l));
        let hidden = |p: &&Pack| !own(p) && !self.offers.not.offers(p);
        let slots = collect_slots(asked, mode, look);
        let dropped = slots.iter().filter_map(|e| e.pack(asked)).filter(hidden);
        let others = self.without.iter().map(Arc::as_ref).filter(|p| p.symbols().any(|s| s.mode() == mode));
        let names: std::collections::BTreeSet<String> = dropped.chain(others).map(|p| tr_text(&p.manifest().name)).collect();
        names.into_iter().collect()
    }

    /// The kinds of things for `mode`, drawn in `look`. What the map draws itself, its look's own always; then each kind the person's packages
    /// have that it draws from elsewhere or not at all, named by its package ([`slot_key`]).
    pub(crate) fn slots(&self, mode: Mode, look: Option<&Look>) -> Vec<SlotEntry> {
        let asked = self.packs.get(..self.offers.asked).unwrap_or_default();
        let own = |p: &Pack| look.is_some_and(|l| p.look(&l.id) == Some(l));
        let mut all = collect_slots(asked, mode, look);
        all.retain(|e| e.pack(asked).is_some_and(|p| own(p) || self.offers.not.offers(p)));
        for &at in &self.offers.theirs {
            let Some(pack) = self.packs.get(at) else { continue };
            for mut entry in collect_slots(std::slice::from_ref(pack), mode, None) {
                if all.iter().any(|e| e.slot == entry.slot && e.pack_index == at) {
                    continue;
                }
                entry.slot = slot_key(&entry.slot, pack.manifest().id.as_str());
                entry.pack_index = at;
                entry.stand_in = false;
                entry.of = Some(pack.manifest().name.clone());
                entry.search = format!("{}\n{}", entry.search, pack.manifest().name.to_lowercase());
                all.push(entry);
            }
        }
        all
    }
}

/// The drawing of the kind `slot` that the package `id` gives for `seed`, as `symbol.place` picks it.
pub(crate) fn one_of(
    (map, packs): (Option<&fantasymapcraft_doc::Map>, Loaded<'_>),
    id: &str,
    slot: &str,
    mode: Mode,
    seed: fantasymapcraft_base::Seed,
) -> Option<fantasymapcraft_doc::SymbolChoice> {
    let pack = packs.choose(map.map_or(&[], fantasymapcraft_doc::Map::packs), id)?;
    let drawings: Vec<_> = pack.fills(&SlotId::new(slot).ok()?, mode, None).into_iter().map(|s| (s.id().clone(), u64::from(s.info().weight.max(1)))).collect();
    let item = fantasymapcraft_derive::variant_of(&drawings, seed)?;
    let symbol = fantasymapcraft_doc::RefId::new(item.as_str()).ok()?;
    Some(fantasymapcraft_doc::SymbolChoice::Pinned { pack: fantasymapcraft_tools::symbol::pack_ref(pack).ok()?, symbol })
}

/// One loaded slot entry shown in the Symbols sheet.
#[derive(Clone, Debug)]
pub(crate) struct SlotEntry {
    /// Its slot, or [`slot_key`].
    pub(crate) slot: String,
    /// The name of the package it is asked of, where that is not where the map draws the kind from.
    pub(crate) of: Option<String>,
    pub(crate) group: Group,
    pub(crate) label: String,
    /// The pack the map draws this slot from, and its first symbol for it (for the thumbnail).
    pack_index: usize,
    item: ItemId,
    variants: usize,
    /// Its tags ([`tags_of`]), in English, and as shown.
    pub(crate) tags: Vec<String>,
    pub(crate) shown_tags: Vec<String>,
    /// Other words it is looked for by, in English and as shown.
    pub(crate) words: Vec<String>,
    /// Whether a loaded pack lets it fill areas.
    area: bool,
    /// Whether it is a plain shape of the development pack's, while the look has drawings of its own in this group: not
    /// offered beside them, but for a map that uses it.
    stand_in: bool,
    /// Its slot id, name, tags and other words (English and shown), lowercased, one per line: what the search
    /// matches, made once rather than every frame.
    search: String,
}

impl SlotEntry {
    /// The pack of `packs` it is drawn from.
    pub(crate) fn pack<'p>(&self, packs: &'p [Arc<Pack>]) -> Option<&'p Pack> {
        packs.get(self.pack_index).map(Arc::as_ref)
    }

    /// Its thumbnail, as [`render_batch`] takes it.
    pub(crate) fn job(&self) -> (String, usize, ItemId) {
        (self.slot.clone(), self.pack_index, self.item.clone())
    }
}

/// Identifies the loaded packs, mode and look a cached set of thumbnails belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct CacheKey {
    mode: Mode,
    packs: Vec<(String, u32, [u8; 32])>,
    look: Option<Look>,
    /// The map's own changes to the look's colours.
    changes: LookOverrides,
}

impl CacheKey {
    pub(super) fn of(mode: Mode, packs: &[Arc<Pack>], look: Option<&Look>, changes: &LookOverrides) -> Self {
        let packs = packs
            .iter()
            .map(|p| {
                let m = p.manifest();
                (m.id.as_str().to_owned(), m.version, p.content_hash())
            })
            .collect();
        CacheKey { mode, packs, look: look.cloned(), changes: changes.clone() }
    }
}

/// What the background thumbnail worker returns.
pub(crate) struct RenderedBatch {
    thread: ThreadId,
    images: Vec<(String, Result<Pixels, String>)>,
}

impl RenderedBatch {
    /// The pictures that could be drawn, in order.
    pub(crate) fn into_pixels(self) -> Vec<Pixels> {
        self.images.into_iter().filter_map(|(_, p)| p.ok()).collect()
    }

    /// Each picture, in order, `None` for one that could not be drawn.
    pub(super) fn into_each(self) -> Vec<Option<Pixels>> {
        self.images.into_iter().map(|(_, p)| p.ok()).collect()
    }
}

/// The Symbols sheet's state: search query, roving focus, cached slot list and thumbnail worker.
#[derive(Default)]
pub(crate) struct Library {
    /// Current search filter text.
    query: String,
    /// Roving Tab stop in the picture grid (a slot id).
    current: Option<String>,
    /// Slot that had keyboard focus last frame (for scrolling into view on arrival).
    focused: Option<String>,
    /// Slot to scroll into view when drawn next.
    scroll_to: Option<String>,
    /// Cache key for `slots` and `textures`.
    key: Option<CacheKey>,
    /// How many of the key's packs the map asks, and which packages are not shown.
    offered: Offers,
    /// The names of the packages without which this list is shorter ([`OfferedPacks::not_here`]).
    not_here: Vec<String>,
    /// The language `slots`' shown text and search text were made in: a change makes them again,
    /// keeping the thumbnails (#475).
    lang: Option<craft_i18n::Lang>,
    /// Loaded slots for `key`, sorted by group and display order (shared, so a frame borrows
    /// them without copying).
    slots: Arc<Vec<SlotEntry>>,
    /// Cached thumbnail textures by slot id.
    textures: BTreeMap<String, TextureHandle>,
    /// Render errors by slot id (rule 15: never hidden silently).
    errors: BTreeMap<String, String>,
    /// Running thumbnail worker, if any.
    worker: Option<Worker<RenderedBatch>>,
    /// Result taken early by [`Library::wait`], ready for the next poll.
    taken: Option<Result<RenderedBatch, String>>,
    /// How many times a thumbnail build was started (tests).
    builds: u64,
    /// The worker thread id of the last completed build (tests).
    worker_thread: Option<ThreadId>,
    /// The one tag chip switched on (English), if any.
    tag: Option<String>,
    /// Whether only symbols the map uses are shown.
    used_only: bool,
    /// Whether a short sheet shows every tag chip, and not only the one switched on.
    kinds_open: bool,
    /// "Showing 45 of 45", as last worked out.
    showing: String,
    /// What `symbol.used` answered: per slot, placed symbols and fills naming it; whether it
    /// listed only some slots, and its notices; the view it was asked for, and why it could not
    /// answer (rule 15).
    used: BTreeMap<String, (u64, u64)>,
    used_truncated: bool,
    /// Whether it stopped before reading every object (the map too large to read whole within
    /// the query's work), so its counts are of the objects it read, lower bounds (#475).
    used_stopped: bool,
    /// Whether it listed only some of the slots the objects it read use (its 1024-slot cap).
    used_capped: bool,
    used_notes: Vec<String>,
    used_for: Option<fantasymapcraft_derive::ViewId>,
    used_failed: Option<String>,
    /// The search and filters as last drawn: a change announces the count.
    filters: Option<(String, Option<String>, bool)>,
}

impl Library {
    /// What was looked for hides nothing any more: another tab was entered. Nothing is said of how many are shown then.
    pub(crate) fn forget_search(&mut self) {
        self.query.clear();
        self.tag = None;
        self.used_only = false;
        self.filters = None;
    }

    /// The map was replaced: what the map uses is asked again.
    pub(crate) fn forget_map(&mut self) {
        self.used_for = None;
    }

    /// The pictures are gone with the graphics device: they are drawn again when the sheet is next shown.
    pub(crate) fn forget_pictures(&mut self) {
        self.key = None;
        self.textures.clear();
    }

    /// Whether the thumbnail worker is still running (or has a result ready to upload).
    pub(crate) fn working(&self) -> bool {
        self.worker.is_some() || self.taken.is_some()
    }

    /// Bytes held by cached thumbnail textures, for the session's cache ledger.
    pub(crate) fn bytes(&self) -> u64 {
        self.textures
            .values()
            .map(|tex| {
                let [w, h] = tex.size();
                u64::try_from(w.saturating_mul(h).saturating_mul(4)).unwrap_or(u64::MAX)
            })
            .fold(0u64, u64::saturating_add)
    }

    pub(crate) fn builds(&self) -> u64 {
        self.builds
    }

    pub(crate) fn ready_count(&self) -> usize {
        self.textures.len()
    }

    pub(crate) fn worker_thread(&self) -> Option<ThreadId> {
        self.worker_thread
    }

    /// Waits at most `within` for the running thumbnail worker to finish (tests).
    pub(crate) fn wait(&mut self, within: Duration) -> bool {
        if self.taken.is_some() || self.worker.is_none() {
            return true;
        }
        let Some(worker) = &self.worker else { return true };
        match worker.wait(within) {
            Some(done) => {
                self.taken = Some(done);
                true
            }
            None => false,
        }
    }

    /// Ensures slots and thumbnail work match `(mode, packs, look)`. Starts the worker once per
    /// distinct key; subsequent frames reuse the cache.
    /// A change of language makes the slots' text again in it, and only that.
    fn ensure(&mut self, mode: Mode, offered: &OfferedPacks, look: Option<&Look>, changes: &LookOverrides) {
        let packs = offered.packs.as_slice();
        let key = CacheKey::of(mode, packs, look, changes);
        let lang = crate::i18n::lang();
        if self.key.as_ref() == Some(&key) && self.offered == offered.offers {
            if self.lang != Some(lang) {
                self.lang = Some(lang);
                self.slots = Arc::new(offered.slots(mode, look));
            }
            return;
        }
        self.offered = offered.offers.clone();
        self.not_here = offered.not_here(mode, look);
        self.key = Some(key);
        self.lang = Some(lang);
        self.slots = Arc::new(offered.slots(mode, look));
        self.textures.clear();
        self.errors.clear();
        self.worker = None;
        self.taken = None;
        if self.slots.is_empty() {
            return;
        }
        let owned_packs: Vec<Arc<Pack>> = packs.to_vec();
        let owned_look = look.cloned();
        let jobs: Vec<(String, usize, ItemId)> = self.slots.iter().map(SlotEntry::job).collect();
        self.builds = self.builds.saturating_add(1);
        let changes = changes.clone();
        match Worker::start("symbol thumbnails", move |cancel| render_batch(&owned_packs, owned_look.as_ref(), &changes, mode, &jobs, cancel)) {
            Ok(w) => self.worker = Some(w),
            Err(why) => {
                for entry in self.slots.iter() {
                    self.errors.insert(entry.slot.clone(), why.clone());
                }
            }
        }
    }

    /// Polls the thumbnail worker and uploads finished images as egui textures once.
    pub(crate) fn poll(&mut self, ctx: &Context) {
        let finished = match self.taken.take() {
            Some(done) => Some(done),
            None => self.worker.as_ref().and_then(Worker::poll),
        };
        let Some(done) = finished else { return };
        self.worker = None;
        match done {
            Ok(batch) => {
                self.worker_thread = Some(batch.thread);
                for (slot, result) in batch.images {
                    match result {
                        Ok(pixels) => {
                            let size = [usize::try_from(pixels.width()).unwrap_or(1), usize::try_from(pixels.height()).unwrap_or(1)];
                            let image = egui::ColorImage::from_rgba_premultiplied(size, pixels.rgba());
                            let tex = ctx.load_texture(format!("symbol-thumb:{slot}"), image, TextureOptions::LINEAR);
                            self.textures.insert(slot, tex);
                        }
                        Err(why) => {
                            self.errors.insert(slot, why);
                        }
                    }
                }
            }
            Err(why) => {
                for entry in self.slots.iter() {
                    self.errors.insert(entry.slot.clone(), why.clone());
                }
            }
        }
    }
}

/// Collects every slot for `mode` of `packs`, those a map drawn in `look` asks for its symbols in the order it asks them
/// ([`Editor::asked_packs`]), each from the pack that map draws it from: the look's own, by its theme, then the first that has it. A
/// pack's own name for symbols its theme lends to other slots is not a slot of its own here, and one
/// with a tool of its own is left to it ([`has_its_own_tool`]), and one the pack
/// that shows it keeps only for maps that have it to those, as the commands decide it ([`instead_among`]).
pub(crate) fn collect_slots(packs: &[Arc<Pack>], mode: Mode, look: Option<&Look>) -> Vec<SlotEntry> {
    let mut by_slot: BTreeMap<String, (usize, ItemId, usize)> = BTreeMap::new();
    let own = look.and_then(|l| packs.iter().position(|p| p.look(&l.id) == Some(l)));
    let others = (0..packs.len()).filter(|i| Some(*i) != own);
    for pack_index in own.into_iter().chain(others) {
        let Some(pack) = packs.get(pack_index) else { continue };
        let theme = look.filter(|_| own == Some(pack_index)).and_then(|l| pack.look_theme(l));
        let filed = pack.symbols().filter(|s| s.mode() == mode).map(|s| s.slot()).filter(|slot| !pack.only_lent(slot, mode));
        let slots: std::collections::BTreeSet<_> =
            theme.into_iter().flat_map(|t| t.slots.keys()).chain(filed).filter(|s| !has_its_own_tool(s.as_str())).collect();
        for slot in slots {
            let variants = pack.fills(slot, mode, theme);
            if let Some(first) = variants.first() {
                by_slot.entry(slot.as_str().to_owned()).or_insert_with(|| (pack_index, first.id().clone(), variants.len()));
            }
        }
    }
    let retired = |slot: &str| SlotId::new(slot).is_ok_and(|s| instead_among(packs, look, mode, &s).is_some());
    let mut entries: Vec<SlotEntry> = by_slot
        .into_iter()
        .filter(|(slot, _)| !retired(slot))
        .filter_map(|(slot, (pack_index, item, variants))| {
            let group = group_of(&slot);
            let label = slot_label(&slot);
            let area = packs.iter().any(|pack| fills_areas(pack, &slot, mode));
            let tags = tags_of(&slot, group, packs.get(pack_index)?, mode, area);
            let shown_tags: Vec<String> = tags.iter().map(|t| tr_text(t)).collect();
            let words = slot_words(&slot);
            let search = [&slot, &label].into_iter().chain(&tags).chain(&shown_tags).chain(&words).map(|w| w.to_lowercase()).collect::<Vec<_>>().join("\n");
            Some(SlotEntry { slot, of: None, group, label, pack_index, item, variants, tags, shown_tags, words, area, stand_in: false, search })
        })
        .collect();
    let dev = |i: usize| packs.get(i).is_some_and(|p| p.manifest().id.as_str() == fantasymapcraft_tools::packs::DEV_WORLD);
    let drawn: Vec<Group> = entries.iter().filter(|e| Some(e.pack_index) == own && !dev(e.pack_index)).map(|e| e.group).collect();
    entries.iter_mut().for_each(|e| e.stand_in = dev(e.pack_index) && drawn.contains(&e.group));
    entries.sort_by(|a, b| a.group.cmp(&b.group).then_with(|| slot_order(&a.slot).cmp(&slot_order(&b.slot))));
    entries
}

/// Whether some loaded slot can fill an area in `mode`: whether the Symbols sheet offers any.
pub(crate) fn has_area_slot(packs: &[Arc<Pack>], mode: Mode) -> bool {
    packs.iter().any(|pack| pack.manifest().area_slots.iter().any(|slot| fills_areas(pack, slot.as_str(), mode)))
}

/// A line that folds or shows what is under it, with the triangle a [`egui::CollapsingHeader`] has.
fn fold_button(ui: &mut Ui, open: bool, text: &str) -> egui::Response {
    // The triangle's half side, and the room it and the gap after it take.
    const HALF: f32 = 3.0;
    const ROOM: f32 = 12.0;
    let text = RichText::new(text);
    let (width, height) = (super::text_width(ui, text.clone()), ui.spacing().interact_size.y);
    let (rect, r) = ui.allocate_exact_size(Vec2::new(ROOM + width, height), Sense::click());
    let ink = ui.style().interact(&r).text_color();
    let c = egui::pos2(rect.left() + HALF + 1.0, rect.center().y);
    let (h, t) = (HALF, HALF * 0.75);
    let points = if open { [[-h, -t], [h, -t], [0.0, t]] } else { [[-t, -h], [t, 0.0], [-t, h]] };
    ui.painter().add(egui::Shape::convex_polygon(points.map(|[x, y]| c + Vec2::new(x, y)).to_vec(), ink, Stroke::NONE));
    let words = egui::WidgetText::from(text.clone().color(ink)).into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::TextStyle::Body);
    ui.painter().galley(egui::pos2(rect.left() + ROOM, rect.center().y - words.size().y / 2.0), words, ink);
    if r.has_focus() {
        ui.painter().rect_stroke(rect.expand(2.0), 2.0, ui.visuals().selection.stroke, StrokeKind::Outside);
    }
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, text.text()));
    r
}

/// One of a map's two scale numbers (D217), as the window speaks of it: a share of the `usual` one, which a new map of its kind and size
/// has. A symbol scale is stored as how large the kind's symbols are drawn (28 on a usual World map, 64, a cell's side, on a Battle map):
/// that is for commands and files, and no size to a person.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Scale {
    /// Its name in English.
    pub(crate) name: &'static str,
    pub(crate) usual: f64,
    /// The most that is stored.
    most: f64,
    /// How far a point of a drag or a press of an arrow takes the share.
    speed: f64,
}

impl Scale {
    /// Map scale, which is stored as the share it is.
    pub(crate) const MAP: Scale = Scale { name: "Map scale", usual: 1.0, most: fantasymapcraft_doc::MapSettings::SCALE_MAX, speed: 0.05 };

    /// Symbol scale, beside the `usual` one.
    pub(crate) fn symbol(usual: f64) -> Scale {
        Scale { name: "Symbol scale", usual, most: fantasymapcraft_doc::MapSettings::SYMBOL_SCALE_MAX, speed: 0.01 }
    }

    /// The least and the most it may be, as shares: the whole percents within what is stored, so that what a person is told is what is taken.
    fn range(self) -> std::ops::RangeInclusive<f64> {
        let percent = |stored: f64| stored / self.usual * 100.0;
        percent(fantasymapcraft_doc::MapSettings::SCALE_MIN).ceil() / 100.0..=percent(self.most).floor() / 100.0
    }

    /// `value` as a message says what it became: "62.5 %".
    pub(crate) fn shown(self, value: f64) -> String {
        super::form::percent_whole(value / self.usual)
    }

    /// Why a typed number is refused: what it may be here.
    pub(crate) fn refusal(self) -> String {
        let (least, most) = ((self.range().start() * 100.0).round(), (self.range().end() * 100.0).round());
        trf("{name} is from {least} to {most} %.", &[("name", tr(self.name)), ("least", &least.to_string()), ("most", &most.to_string())])
    }
}

/// A scale number's control (D217, the Symbols sheet and the start screen): dragged and stepped
/// within its range, typed text read only when the field lets go of it (not at each key, so a
/// typed 1000 is never taken as the 10 on its way). A typed number outside the range, or no
/// number, is refused, `bad` set and the value left as it was, never clamped into range.
///
/// `value` is the stored number; it is shown, dragged and typed as a share of the usual one ([`Scale`]). Left as it was shown
/// it stays, whatever is rounded away there, and so does it where the same is typed again.
pub(crate) fn scale_value(ui: &mut Ui, wide: f32, value: &mut f64, scale: Scale, bad: &std::cell::Cell<bool>) -> egui::Response {
    use super::form::{self, bare};
    let t = Tokens::get(ui.ctx());
    let mut share = *value / scale.usual;
    let began = share;
    let r = form::number_field(ui, &t, wide, "%", |ui, typing| {
        let range = scale.range();
        // One stored past the whole percents, as a command may, is no smaller for being shown.
        let held = range.start().min(began)..=range.end().max(began);
        let field = egui::DragValue::new(&mut share).range(held).fixed_decimals(2).speed(scale.speed).update_while_editing(false);
        let field = field.custom_formatter(move |v, _| {
            let shown = form::percent(v);
            if typing { bare(&shown, "%").to_owned() } else { shown }
        });
        ui.add(field.custom_parser(move |text| {
            if bare(text, "%") == bare(&form::percent(began), "%") {
                return None;
            }
            let scale = form::factor(text).filter(|n| range.contains(n));
            bad.set(scale.is_none());
            scale
        }))
    });
    if share != began {
        // Its ends come back as they are stored.
        *value = (share * scale.usual).clamp(fantasymapcraft_doc::MapSettings::SCALE_MIN, scale.most);
    }
    r
}

/// Whether field `id`'s refusal of its typed text is news: egui reads the text again the frame
/// after the field lets go of it, and one refusal is said once.
pub(crate) fn refusal_is_new(ui: &Ui, id: Id) -> bool {
    let pass = ui.ctx().cumulative_pass_nr();
    let key = id.with("scale refused");
    let last = ui.data_mut(|d| d.get_temp::<u64>(key));
    ui.data_mut(|d| d.insert_temp(key, pass));
    last.is_none_or(|l| pass > l.saturating_add(2))
}

/// Renders every thumbnail in `jobs` on the worker thread.
pub(crate) fn render_batch(
    packs: &[Arc<Pack>],
    look: Option<&Look>,
    changes: &LookOverrides,
    mode: Mode,
    jobs: &[(String, usize, ItemId)],
    cancel: &CancelToken,
) -> RenderedBatch {
    render_batch_at(THUMB_PX, packs, (look, changes), mode, jobs, cancel)
}

/// [`render_batch`], each picture `px` pixels wide and high.
pub(crate) fn render_batch_at(
    px: u32,
    packs: &[Arc<Pack>],
    (look, changes): (Option<&Look>, &LookOverrides),
    mode: Mode,
    jobs: &[(String, usize, ItemId)],
    cancel: &CancelToken,
) -> RenderedBatch {
    let look_palette = look.and_then(|l| fantasymapcraft_derive::look_palette(packs, l, changes));
    let mut images = Vec::with_capacity(jobs.len());
    for (slot, pack_index, item) in jobs {
        if cancel.is_cancelled() {
            break;
        }
        let result = match packs.get(*pack_index).and_then(|p| p.symbol(item).map(|s| (p, s))) {
            Some((pack, symbol)) => render_thumbnail(px, symbol, (pack, look_palette.as_deref()), mode, cancel),
            None => Err(tr("The symbol could not be loaded from its package.").to_owned()),
        };
        images.push((slot.clone(), result));
    }
    RenderedBatch { thread: std::thread::current().id(), images }
}

/// Renders one `Symbol` into a `px × px` premultiplied RGBA thumbnail using `derive`
/// and `render::CpuBackend` with the same palette resolution and line width formula as the map.
fn render_thumbnail(px: u32, symbol: &Symbol, (pack, look_palette): (&Pack, Option<&Palette>), mode: Mode, cancel: &CancelToken) -> Result<Pixels, String> {
    let mut defs = Defs::default();
    let tile = GridRect::new(GridPoint::new(0, 0), GridPoint::new(1 << 16, 1 << 16));
    let own = pack.palettes().find(|p| p.mode == mode);
    let item = fitted(symbol, own, look_palette, mode, tile, &mut defs).map_err(|e| message(&e.message()))?;
    let list = DisplayList::new(vec![item], defs, ViewId(0), Lod::FULL).map_err(|e| message(&e.message()))?;
    let target = Target::raster(tile, px, px).map_err(|e| message(&e.message()))?;
    match CpuBackend.render(&list, target, cancel, &NoProgress).map_err(|e| message(&e.message()))? {
        Output::Pixels(p) => Ok(p),
        _ => Err(tr("The renderer returned a document for a raster.").to_owned()),
    }
}

/// A symbol of `packs` (its pack's place there, and its id) drawn as large as `px` pixels hold it, see-through round it.
pub(super) fn render_filling(
    px: [u32; 2],
    packs: &[Arc<Pack>],
    (look, changes): (&Look, &LookOverrides),
    mode: Mode,
    (pack, item): (usize, &ItemId),
    cancel: &CancelToken,
) -> Option<Pixels> {
    let pack = packs.get(pack)?;
    let symbol = pack.symbol(item)?;
    let palette = fantasymapcraft_derive::look_palette(packs, look, changes);
    let mut defs = Defs::default();
    let tile = GridRect::new(GridPoint::new(0, 0), GridPoint::new(1 << 16, 1 << 16));
    let own = pack.palettes().find(|p| p.mode == mode);
    let item = fitted(symbol, own, palette.as_deref(), mode, tile, &mut defs).ok()?;
    let list = DisplayList::new(vec![item], defs, ViewId(0), Lod::FULL).ok()?;
    let draw = |area: GridRect, [w, h]: [u32; 2]| match CpuBackend.render(&list, Target::raster(area, w, h).ok()?, cancel, &NoProgress).ok()? {
        Output::Pixels(p) => Some(p),
        _ => None,
    };
    // Where in the tile it is, found on a coarse drawing, then that part alone in the shape asked for.
    const COARSE: u32 = 64;
    let coarse = draw(tile, [COARSE; 2])?;
    let inked = coarse
        .rgba()
        .as_chunks::<4>()
        .0
        .iter()
        .enumerate()
        .filter(|(_, p)| p[3] > 0)
        .map(|(i, _)| [i as i64 % i64::from(COARSE), i as i64 / i64::from(COARSE)]);
    let (lo, hi) = inked.fold(([i64::MAX; 2], [i64::MIN; 2]), |(lo, hi), p| ([lo[0].min(p[0]), lo[1].min(p[1])], [hi[0].max(p[0] + 1), hi[1].max(p[1] + 1)]));
    if lo[0] > hi[0] {
        return None;
    }
    let step = (1i64 << 16) / i64::from(COARSE);
    // A little air round it.
    let (wide, high) = ((hi[0] - lo[0]) * step * 11 / 10, (hi[1] - lo[1]) * step * 11 / 10);
    let (pw, ph) = (i64::from(px[0]), i64::from(px[1]));
    let (wide, high) = if wide * ph >= high * pw { (wide, wide * ph / pw) } else { (high * pw / ph, high) };
    let middle = [(lo[0] + hi[0]) * step / 2, (lo[1] + hi[1]) * step / 2];
    let corner = GridPoint::new(middle[0] - wide / 2, middle[1] - high / 2);
    draw(GridRect::new(corner, GridPoint::new(corner.x + wide, corner.y + high)), px)
}

fn tile_id(slot: &str) -> Id {
    Id::unique(("symbol-library-tile", slot))
}

/// Whether `entry` matches the case-insensitive search query `needle`: its name, its slot id or
/// one of its tags, as shown or in English.
/// (The search box is one line, so a needle never spans two of `search`'s lines.)
fn matches_query(entry: &SlotEntry, needle: &str) -> bool {
    needle.is_empty() || entry.search.contains(needle)
}

/// `entry`'s tags in words, as shown.
fn tags_text(entry: &SlotEntry) -> String {
    trf("Tags: {tags}.", &[("tags", &entry.shown_tags.join(", "))])
}

/// What the map uses of a slot, as far as `symbol.used` said.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Use {
    /// Placed symbols show it: `n`, or at least `n` when the answer counted only part of the map.
    Placed { n: u64, at_least: bool },
    /// Only fills name it.
    Filled,
    /// The map does not use it.
    Absent,
    /// Not known: the answer failed, or listed only some slots and not this one (rule 15).
    Unknown,
}

/// What the map uses of `slot`, given `symbol.used`'s answer, whether that answer was whole, and
/// whether its counts were (it read every object). A slot the answer leaves out is absent only
/// from a whole answer.
fn use_of(used: &BTreeMap<String, (u64, u64)>, whole: bool, counts_whole: bool, slot: &str) -> Use {
    match used.get(slot) {
        Some(&(placed, _)) if placed > 0 => Use::Placed { n: placed, at_least: !counts_whole },
        Some(_) => Use::Filled,
        None if whole => Use::Absent,
        None => Use::Unknown,
    }
}

/// [`Use`] in words.
fn use_text(used: Use) -> String {
    match used {
        Use::Placed { n, at_least: false } => message(&Message::plural("Used {n} time in this map.", "Used {n} times in this map.", n)),
        Use::Placed { n, at_least: true } => message(&Message::plural("Used at least {n} time in this map.", "Used at least {n} times in this map.", n)),
        Use::Filled => tr("Named by a fill in this map.").to_owned(),
        Use::Absent => tr("Not in this map yet.").to_owned(),
        Use::Unknown => tr("Whether this map uses it is not known.").to_owned(),
    }
}

/// "{n} symbols", or that none match.
fn count_text(n: usize) -> String {
    if n == 0 { tr("No symbols match.").to_owned() } else { message(&Message::plural("{n} symbol", "{n} symbols", n as u64)) }
}

impl Editor {
    /// The loaded packs the open map asks for its symbols, in the order it asks them, as the commands do; every one while no map is open.
    pub(crate) fn asked_packs(&self) -> Vec<Arc<Pack>> {
        let packs = self.session.packs();
        self.session.view().0.map_or_else(|| packs.to_vec(), |map| fantasymapcraft_derive::map_packs(map, packs, fantasymapcraft_derive::map_look(map, packs)))
    }

    /// What the lists of symbols offer.
    pub(crate) fn offered_packs(&self) -> OfferedPacks {
        let loaded = self.session.loaded();
        let listed = self.session.view().0.map(|m| m.packs()).unwrap_or_default();
        let mut packs = self.asked_packs();
        let (asked, mut theirs, mut without) = (packs.len(), Vec::new(), Vec::new());
        let ids: std::collections::BTreeSet<&str> = loaded.packs.iter().filter(|p| !p.is_ours()).map(|p| p.manifest().id.as_str()).collect();
        for id in ids {
            let had = |pack: &Arc<Pack>| packs.iter().position(|p| Arc::ptr_eq(p, pack));
            match loaded.offered(listed, id) {
                Some(pack) => {
                    theirs.push(had(pack).unwrap_or(packs.len()));
                    if had(pack).is_none() {
                        packs.push(Arc::clone(pack));
                    }
                }
                None => without.extend(loaded.packs.iter().filter(|p| p.manifest().id.as_str() == id && had(p).is_none()).cloned()),
            }
        }
        OfferedPacks { packs, offers: Offers { asked, theirs, not: loaded.not_offered.clone() }, without }
    }

    /// Asks the registered query `symbol.used` what the map uses, once per view (rule 14: the
    /// sheet reads through the registry, as the CLI and MCP do). The view is the drawn one, and
    /// nothing is asked while a stroke is open: an open stroke stages nothing, and its view
    /// changes only at pen-down and sealing, so a stroke asks at most once, after it is sealed.
    fn refresh_used(&mut self) {
        if self.session.pending().any(|(_, state)| state == TxState::Open) {
            return;
        }
        let view = self.session.drawn_view().1;
        if self.library.used_for == Some(view) {
            return;
        }
        // Remembered before asking, so a failure is not asked again every frame: it is shown,
        // and asked again when the map changes (a busy session's view changes as its work ends).
        self.library.used_for = Some(view);
        let authority = self.authority();
        let cancel = CancelToken::new();
        let call = Call { invocation: None, authority: &authority, cancel: &cancel, progress: &NoProgress };
        let registry = self.registry.clone();
        let answer = match registry.admit(&mut self.session, "symbol.used", serde_json::json!({}), &call) {
            Ok(Admission::Done(outcome)) => Ok(outcome),
            Ok(Admission::Pending { .. }) => Err(tr("The map's symbols could not be read at once.").to_owned()),
            Err(r) => Err(message(&r.message())),
        };
        self.library.used.clear();
        self.library.used_truncated = false;
        self.library.used_stopped = false;
        self.library.used_capped = false;
        self.library.used_notes.clear();
        self.library.used_failed = None;
        match answer {
            Ok(outcome) => {
                let value = &outcome.value;
                // Anything but an explicit `false` is taken as a partial answer.
                self.library.used_truncated = value.get("truncated").and_then(serde_json::Value::as_bool) != Some(false);
                // The counts are whole only when it says it read every object.
                let count_of = |k: &str| value.get(k).and_then(serde_json::Value::as_u64);
                self.library.used_stopped = !count_of("read").is_some_and(|read| Some(read) == count_of("objects"));
                // A partial answer that read every object was capped; one that stopped says
                // whether it was capped too (taken as capped unless it says not).
                self.library.used_capped =
                    self.library.used_truncated && (!self.library.used_stopped || value.get("capped").and_then(serde_json::Value::as_bool) != Some(false));
                self.library.used_notes = outcome.notices.iter().map(message).collect();
                for entry in value.get("slots").and_then(serde_json::Value::as_array).into_iter().flatten() {
                    let count = |k: &str| entry.get(k).and_then(serde_json::Value::as_u64).unwrap_or(0);
                    if let Some(slot) = entry.get("slot").and_then(serde_json::Value::as_str) {
                        // What is kept for maps that have it is counted with what is offered in its stead: one kind, by one name.
                        let instead = self.session.drawn_view().0.zip(SlotId::new(slot).ok()).and_then(|(map, s)| instead_of(map, self.session.packs(), &s));
                        let shown = instead.as_ref().map_or(slot, |s| s.as_str()).to_owned();
                        let used = self.library.used.entry(shown).or_default();
                        *used = (used.0.saturating_add(count("placed")), used.1.saturating_add(count("fills")));
                    }
                }
            }
            Err(why) => self.library.used_failed = Some(why),
        }
    }

    /// Polls the Symbols sheet's thumbnail worker, if one is running.
    pub(crate) fn poll_library(&mut self, ctx: &Context) {
        if self.library.working() {
            self.library.poll(ctx);
        }
    }

    /// The map's two scale numbers (D217, #660), at the head of the Symbols sheet, folded under one line that says what they come
    /// to beside a usual map's; opened, it stays so while the program runs. "Map scale"
    /// sizes symbols and names together, "Symbol scale" symbols only. Each is dragged, stepped
    /// by the arrow keys or typed; the map's tiles are drawn at the new numbers, names too, while
    /// it changes ([`crate::app::draft`]), and letting go (the drag's release, Enter or leaving
    /// the field) keeps both by one `map.set_scale`, one undo step, fills re-spaced in it;
    /// Escape, Undo or the window losing focus puts them back. Typed text is read when it is let
    /// go: a number outside its range, or no number, is refused in words and the old one stays.
    fn scale_controls(&mut self, ui: &mut Ui) {
        let Some(line) = self.sizes_line() else { return };
        let led = self.props.lead == Some(crate::app::Lead::SymbolScale);
        let fold = egui::CollapsingHeader::new(line).id_salt("symbol-sizes").open(led.then_some(true)).show(ui, |ui| {
            let usual = self.session.view().0.map_or(1.0, fantasymapcraft_doc::Map::usual_symbol_scale);
            self.scale_field(ui, true, Scale::MAP, "Makes symbols and names bigger or smaller together.");
            self.scale_field(
                ui,
                false,
                Scale::symbol(usual),
                "Makes symbols only bigger or smaller, those on the map and new ones; names on the map stay as they are.",
            );
        });
        if fold.header_response.has_focus() {
            self.canvas.region_focus = Some(Focus::SheetStart);
        }
        let hint = tr("How large symbols and names are drawn on this map: opens or folds the two numbers.");
        ui.ctx().accesskit_node_builder(fold.header_response.id, |n| n.set_description(hint));
        fold.header_response.on_hover_text(hint);
        ui.separator();
    }

    /// "Sizes: as the look has them", or how many times as large, while a scale is changed too.
    fn sizes_line(&self) -> Option<String> {
        let map = self.session.view().0?;
        let set = map.settings();
        let (all, symbols) = self.props.scaling.as_ref().map_or((set.map_scale(), set.symbol_scale()), |d| (d.map_scale, d.symbol_scale));
        let times = |v: f64| super::form::percent((v * 100.0).round() / 100.0);
        let (all, symbols) = (times(all), times(symbols / map.usual_symbol_scale()));
        Some(match (all.as_str(), symbols.as_str()) {
            ("100 %", "100 %") => tr("Sizes: as the look has them").to_owned(),
            ("100 %", _) => trf("Sizes: symbols {symbols}", &[("symbols", &symbols)]),
            (_, "100 %") => trf("Sizes: symbols and names {all}", &[("all", &all)]),
            _ => trf("Sizes: symbols and names {all}, symbols {symbols} besides", &[("all", &all), ("symbols", &symbols)]),
        })
    }

    /// One of the two scale controls (see [`Self::scale_controls`]).
    fn scale_field(&mut self, ui: &mut Ui, is_map: bool, scale: Scale, help: &'static str) {
        let (Some(map), view) = self.session.view() else { return };
        let map = map.clone();
        let current = if is_map { map.settings().map_scale() } else { map.settings().symbol_scale() };
        let mut value = self.props.scaling.map_or(current, |d| if is_map { d.map_scale } else { d.symbol_scale });
        let bad = std::cell::Cell::new(false);
        ui.horizontal(|ui| {
            let label = ui.label(tr(scale.name));
            let field = scale_value(ui, super::form::VALUE, &mut value, scale, &bad).labelled_by(label.id);
            let how = tr("Drag, type a number or use the arrow keys: the map shows it as it changes, letting go or Enter keeps it, Escape puts it back.");
            let told = super::form::told_unit(ui, field.id, &format!("{} {how}", tr(help)));
            ui.ctx().accesskit_node_builder(field.id, |n| n.set_description(told));
            if !is_map && self.props.led_to(crate::app::Lead::SymbolScale) {
                field.request_focus();
            }
            if field.has_focus() {
                self.canvas.region_focus = Some(Focus::SheetStart);
            }
            let refused = bad.get();
            if refused && refusal_is_new(ui, field.id) {
                self.warn(scale.refusal());
            }
            if self.props.scale_refocus == Some(field.id) {
                self.props.scale_refocus = None;
                field.request_focus();
            }
            // The window losing focus ends a change without keeping it: nothing is stored but by
            // the control's own release (D217).
            if ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::WindowFocused(false)))) {
                if field.dragged() || field.has_focus() {
                    ui.ctx().stop_dragging();
                    field.surrender_focus();
                }
                if self.drop_scaling() {
                    self.say(tr("The map and symbol scales were put back."));
                }
                return;
            }
            // A dropped change stays dropped until its pointer or arrow key is let go: egui keeps
            // the dragged number, which would otherwise start the change again.
            let arrows = [egui::Key::ArrowUp, egui::Key::ArrowDown, egui::Key::ArrowLeft, egui::Key::ArrowRight];
            let held = ui.input(|i| i.pointer.any_down() || i.pointer.any_released() || arrows.iter().any(|k| i.key_down(*k)));
            self.props.scale_dropped &= held;
            if self.props.scale_dropped {
                if field.dragged() {
                    ui.ctx().stop_dragging();
                }
            } else if field.changed() {
                let draft = self.props.scaling.get_or_insert_with(|| crate::app::draft::ScaleDraft::new(&map, view));
                if is_map {
                    draft.map_scale = value;
                } else {
                    draft.symbol_scale = value;
                }
            }
            // A drag's Escape is this control's alone (as the selection size's is).
            let dragging = field.dragged() || field.drag_stopped();
            let (escape, enter) = ui.input_mut(|i| {
                let escape = if dragging { i.consume_key(egui::Modifiers::NONE, egui::Key::Escape) } else { i.key_pressed(egui::Key::Escape) };
                (escape, i.key_pressed(egui::Key::Enter))
            });
            if escape && (dragging || field.lost_focus()) {
                ui.ctx().stop_dragging();
                if self.drop_scaling() {
                    self.say(tr("The map and symbol scales were put back."));
                }
            } else if field.drag_stopped() || field.lost_focus() || (field.changed() && !field.dragged() && !field.has_focus()) {
                self.settle_drafts();
                if enter && refused {
                    // Taken back once egui has let go of the refused text, which it would show.
                    self.props.scale_refocus = Some(field.id);
                } else if enter {
                    field.request_focus();
                }
            }
        });
        let t = Tokens::get(ui.ctx());
        ui.label(RichText::new(format!("{} {}", tr(help), tr("100 % is as a new map has it."))).color(t.text_dim).small());
    }

    /// Draws the Symbols sheet (D166 J3): search box, grouped picture grid, keyboard navigation.
    pub(super) fn symbols_sheet(&mut self, ui: &mut Ui) {
        let t = Tokens::get(ui.ctx());
        // Opened for a tool it is that tool's, by its name.
        let title = if self.steps.is_fill() {
            tr("Fill with symbols")
        } else if self.painting.brush == Some(crate::canvas::brush::Brush::Scatter) {
            tr("Scatter brush")
        } else {
            tr("Symbols")
        };
        self.sheet_header(ui, title);

        let Some(kind) = self.kind() else {
            ui.label(RichText::new(tr("Open a map to place symbols.")).color(t.text_dim));
            return;
        };
        let mode = mode_of(kind);
        let offered = self.offered_packs();
        let look = self.session.look().cloned();
        let changes = self.map_changes();
        self.library.ensure(mode, &offered, look.as_ref(), &changes);
        self.library.poll(ui.ctx());

        // The map's two scale numbers (D217), above the search so they are always at hand, even
        // when no pack declares a symbol for this kind yet; and whether the sheet is so short that its head is kept to a
        // line each, for two rows of symbols to show.
        let short = ui.clip_rect().height() < SHORT_SHEET;
        self.scale_controls(ui);

        if self.library.slots.is_empty() {
            let text =
                if self.steps.is_fill() { tr("No package here has symbols for filling areas.") } else { tr("No symbols are loaded for this kind of map yet.") };
            let r = ui.add(egui::Label::new(RichText::new(text).color(t.text_dim)).sense(Sense::focusable_noninteractive()));
            let had_focus = r.has_focus();
            self.sheet_first(ui, &r);
            if r.has_focus() && !had_focus {
                self.say(text);
            }
            self.way_to_packages(ui, &t, &self.library.not_here.clone());
            return;
        }

        // Search box filtering by slot name (rule 16, 21).
        let search_id = ui.make_persistent_id("symbol-search");
        let mut focus_grid_from_search = false;
        let mut packages_below = false;
        ui.horizontal(|ui| {
            /// The least the field is wide.
            const FIELD: f32 = 80.0;
            let label = ui.label(tr("Search"));
            let mut packages = if short {
                let text = ui.painter().layout_no_wrap(tr("Asset packages…").to_owned(), egui::TextStyle::Button.resolve(ui.style()), t.text);
                text.size().x + 2.0 * ui.spacing().button_padding.x + ui.spacing().item_spacing.x
            } else {
                0.0
            };
            let clear = if self.library.query.is_empty() { 0.0 } else { super::controls_width(ui, &[tr("Clear")]).max(54.0) };
            // Where long words leave no room for both, the packages' button goes below.
            if short && ui.available_width() - packages - clear < FIELD {
                (packages, packages_below) = (0.0, true);
            }
            let available = (ui.available_width() - packages - clear).max(FIELD);
            let field = crate::theme::text_field(&mut self.library.query).id(search_id).hint_text(tr("Name or tag")).desired_width(available);
            let r = crate::theme::add_field(ui, field).labelled_by(label.id);
            ui.ctx().accesskit_node_builder(r.id, |b| {
                b.set_description(tr("Filters symbols by name, slot or tag; Down moves to the list."));
            });
            if r.has_focus() {
                self.canvas.region_focus = Some(Focus::SheetStart);
                if ui.input(|i| !i.modifiers.any() && i.key_pressed(egui::Key::ArrowDown)) {
                    focus_grid_from_search = true;
                }
            }
            if !self.library.query.is_empty() {
                let clear = ui.button(tr("Clear"));
                if clear.has_focus() {
                    self.canvas.region_focus = Some(Focus::SheetStart);
                }
                if clear.clicked() {
                    self.library.query.clear();
                    r.request_focus();
                }
            }
            if short && !packages_below {
                self.packages_button(ui);
            }
        });
        ui.add_space(6.0);

        // Fill with symbols and the Scatter brush choose a mix here (R5 V5b1).
        let fill_mode = self.mixing();
        let scatter = self.painting.brush == Some(crate::canvas::brush::Brush::Scatter);
        if fill_mode {
            if self.steps.mix.is_empty() {
                let text = if scatter { "Scatter mix: choose one or more symbols below." } else { "Fill mix: choose one or more symbols below." };
                ui.label(RichText::new(tr(text)).color(t.text_dim));
            } else {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(super::mix::summary(&self.steps.mix)).color(t.marker).strong());
                    if ui.button(tr("Go to the map")).clicked() {
                        self.focus = Some(Focus::Canvas);
                        self.say(tr(if scatter {
                            "Canvas focused: drag to spray, or press Space to put the brush down, the arrows to draw and Space to lift it."
                        } else {
                            "Canvas focused: drag a lasso, or press Space to place points and Enter to fill."
                        }));
                    }
                    if ui.button(tr("Clear mix")).clicked() {
                        self.clear_fill_slots();
                    }
                });
                self.chosen_mix(ui);
            }
            ui.add_space(4.0);
        } else if let Some(armed) = self.placing.clone() {
            let target = self.symbol_core(&armed, kind);
            let name = slot_label(&armed);
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(trf("Placing: {symbol} ({layer})", &[("symbol", &name), ("layer", &self.worked_name(target))])).color(t.marker).strong(),
                );
                // Named by its symbol too: the context bar has a Put away of its own.
                let away = ui.button(tr("Put away"));
                ui.ctx().accesskit_node_builder(away.id, |n| n.set_label(trf("Put away, {symbol}", &[("symbol", &name)])));
                if away.clicked() {
                    self.disarm_symbol();
                }
            });
            ui.add_space(4.0);
        }

        // Tag chips and "In this map" (R5 V5a), over what this tool offers.
        self.refresh_used();
        let slots = Arc::clone(&self.library.slots);
        // A stand-in is offered only where the map has it already.
        let kept = |e: &&SlotEntry| (!fill_mode || e.area) && (!e.stand_in || self.library.used.contains_key(&e.slot));
        let offered: Vec<&SlotEntry> = slots.iter().filter(kept).collect();
        let mut chips: Vec<String> =
            offered.iter().flat_map(|e| e.tags.iter().skip(1)).cloned().collect::<std::collections::BTreeSet<_>>().into_iter().collect();
        chips.sort_by_key(|c| c == AREA_TAG);
        if self.library.tag.as_ref().is_some_and(|tag| !chips.contains(tag)) {
            self.library.tag = None;
        }
        let in_map = offered.iter().filter(|e| self.library.used.contains_key(&e.slot)).count();
        // A partial or failed answer is not presented as whole (rule 15).
        let whole = self.library.used_failed.is_none() && !self.library.used_truncated;
        // The use and the tags of the symbol the keyboard is at, or of the one chosen, above the list, which they'd else be far
        // below; a line each however long, so that the list stays where it is as another is pointed out. In a short sheet they are
        // folded away with the kinds, for a second row of symbols.
        let shown = self.library.focused.as_ref().or(self.library.current.as_ref()).and_then(|slot| offered.iter().find(|e| &e.slot == slot));
        if let Some(entry) = shown.filter(|_| !short || self.library.kinds_open) {
            let used = use_text(use_of(&self.library.used, whole, !self.library.used_stopped, &entry.slot));
            let named = format!("{}. {used}", entry.label);
            let small = |ui: &mut Ui, words: String| ui.add(egui::Label::new(RichText::new(words).color(t.text_dim).small()).truncate());
            if short {
                small(ui, format!("{named} {}", tags_text(entry)));
            } else {
                small(ui, named);
                small(ui, tags_text(entry));
            }
            ui.add_space(4.0);
        }
        // A chip switched on is filled and bold, and says so as a pressed toggle (rule 21).
        let chip_button = |ui: &mut Ui, on: bool, text: String| {
            let ink = if on { t.on_accent } else { t.text };
            let shown = if on { RichText::new(&text).color(ink).strong() } else { RichText::new(&text).color(ink) };
            let r = ui.add(egui::Button::new(shown).selected(on).frame(true));
            r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, &text));
            r
        };
        let showing = self.library.showing.clone();
        ui.horizontal_wrapped(|ui| {
            let n = crate::i18n::integer(in_map as u64);
            let text = if whole { trf("In this map · {n}", &[("n", &n)]) } else { trf("In this map · at least {n}", &[("n", &n)]) };
            let r = chip_button(ui, self.library.used_only, text);
            ui.ctx().accesskit_node_builder(r.id, |b| b.set_description(tr("Shows only the symbols this map already uses.")));
            if r.has_focus() {
                self.canvas.region_focus = Some(Focus::SheetStart);
            }
            if r.clicked() {
                self.library.used_only = !self.library.used_only;
            }
            if short && !chips.is_empty() {
                let open = self.library.kinds_open;
                let r = fold_button(ui, open, tr("Kinds"));
                ui.ctx().accesskit_node_builder(r.id, |b| {
                    b.set_expanded(open);
                    b.set_description(tr("Shows the tags symbols can be narrowed to, or folds them away."));
                });
                if r.has_focus() {
                    self.canvas.region_focus = Some(Focus::SheetStart);
                }
                if r.clicked() {
                    self.library.kinds_open = !open;
                }
            }
            // On the same line in a short sheet, where a row of symbols needs the room under it.
            let count = |ui: &mut Ui| ui.label(RichText::new(&showing).color(t.text_dim).small());
            if short && !self.library.kinds_open && self.library.tag.is_none() {
                count(ui);
            }
            if packages_below {
                self.packages_button(ui);
            }
            for chip in &chips {
                let on = self.library.tag.as_deref() == Some(chip.as_str());
                if short && !self.library.kinds_open && !on {
                    continue;
                }
                let r = chip_button(ui, on, tr_text(chip));
                ui.ctx().accesskit_node_builder(r.id, |b| b.set_description(tr("Tag: shows only the symbols that carry it.")));
                if r.has_focus() {
                    self.canvas.region_focus = Some(Focus::SheetStart);
                }
                if r.clicked() {
                    self.library.tag = if on { None } else { Some(chip.clone()) };
                }
            }
        });
        if let Some(why) = &self.library.used_failed {
            ui.label(RichText::new(trf("Which symbols this map uses could not be read: {why}", &[("why", why)])).color(t.text));
        } else {
            let partial = match (self.library.used_stopped, self.library.used_capped) {
                (true, true) => Some(
                    "This map is too large to read whole, and uses more symbols than could be listed, so “In this map” and the use counts cover only part of it.",
                ),
                (true, false) => Some("This map is too large to read whole, so “In this map” and the use counts cover only part of it."),
                (false, true) => Some("This map uses more symbols than could be listed, so “In this map” shows only some of them."),
                (false, false) => None,
            };
            if let Some(text) = partial {
                ui.label(RichText::new(tr(text)).color(t.text));
            }
        }
        for note in &self.library.used_notes {
            ui.label(RichText::new(note).color(t.text_dim).small());
        }

        let needle = self.library.query.trim().to_lowercase();
        let visible: Vec<&SlotEntry> = offered
            .iter()
            .copied()
            .filter(|e| {
                matches_query(e, &needle)
                    && self.library.tag.as_ref().is_none_or(|tag| e.tags.contains(tag))
                    && (!self.library.used_only || self.library.used.contains_key(&e.slot))
            })
            .collect();
        // What goes into the layer the sheet was opened in comes first: the compass in Finish, towns in Places.
        let active = self.active_core();
        let ours = |g: Group| active.is_some_and(|a| home(g, kind) == a);
        let mut visible = visible;
        // Then what the person's own packages have, before what goes into other layers.
        let place = |e: &SlotEntry| if e.of.is_some() { 1 } else { 2 * u8::from(!ours(e.group)) };
        visible.sort_by_key(|e| place(e));
        // A change of the search or the filters says how many symbols are shown now (rule 21).
        let filters = (needle.clone(), self.library.tag.clone(), self.library.used_only);
        if self.library.filters.as_ref().is_some_and(|f| *f != filters) {
            self.say(count_text(visible.len()));
        }
        self.library.filters = Some(filters);
        let showing = trf("Showing {shown} of {all}", &[("shown", &visible.len().to_string()), ("all", &offered.len().to_string())]);
        if self.library.showing != showing {
            // The line above has it a frame later.
            self.library.showing.clone_from(&showing);
            ui.ctx().request_repaint();
        }
        if !short || self.library.kinds_open || self.library.tag.is_some() {
            ui.label(RichText::new(&showing).color(t.text_dim).small());
        }
        let start = self.take_focus(Focus::SheetStart);
        if !short {
            self.way_to_packages(ui, &t, &self.library.not_here.clone());
        } else if !self.library.not_here.is_empty() {
            ui.label(trf("Not shown here: {names}.", &[("names", &self.library.not_here.join(", "))]));
        }

        if visible.is_empty() {
            let narrowed = self.library.tag.is_some() || self.library.used_only;
            ui.label(
                RichText::new(tr(if fill_mode && offered.is_empty() {
                    "No package here has symbols for filling areas."
                } else if offered.is_empty() {
                    "No symbols are loaded for this kind of map yet."
                } else if self.library.used_only && whole && self.library.used.is_empty() {
                    "This map uses no symbols yet."
                } else if narrowed {
                    "No symbols match the search and filters."
                } else {
                    "No symbols match that search."
                }))
                .color(t.text_dim),
            );
            if (narrowed || !needle.is_empty()) && ui.button(tr("Clear search and filters")).clicked() {
                self.library.query.clear();
                self.library.tag = None;
                self.library.used_only = false;
                ui.memory_mut(|m| m.request_focus(search_id));
            }
            if start {
                ui.memory_mut(|m| m.request_focus(search_id));
            }
            return;
        }

        // Keep roving focus on a visible slot (preferring the first chosen/armed slot when newly opened).
        if self.library.current.as_ref().is_none_or(|c| !visible.iter().any(|v| &v.slot == c)) {
            let preferred = if fill_mode {
                self.steps.fill_slots().into_iter().find(|p| visible.iter().any(|v| &v.slot == p))
            } else {
                self.placing.clone().filter(|p| visible.iter().any(|v| &v.slot == p))
            };
            self.library.current = preferred.or_else(|| visible.first().map(|v| v.slot.clone()));
        }
        if focus_grid_from_search && let Some(cur) = self.library.current.clone() {
            ui.memory_mut(|m| m.request_focus(tile_id(&cur)));
            self.library.scroll_to = Some(cur);
        }

        // Build visual rows grouped by category, so Up/Down move by column across rows and groups.
        let mut grouped: Vec<(String, Vec<usize>)> = Vec::new();
        let mut visual_rows: Vec<Vec<usize>> = Vec::new();
        let mut groups = Group::ALL;
        groups.sort_by_key(|g| !ours(*g));
        for group in groups {
            let indices: Vec<usize> = visible.iter().enumerate().filter(|(_, e)| e.group == group && e.of.is_none()).map(|(i, _)| i).collect();
            grouped.push((group.title().to_owned(), indices));
        }
        // What the person's packages have beside that, each package by its name, after the groups of this layer.
        let mut theirs = Vec::new();
        for of in visible.iter().filter_map(|e| e.of.clone()).collect::<std::collections::BTreeSet<_>>() {
            let indices = visible.iter().enumerate().filter(|(_, e)| e.of.as_ref() == Some(&of)).map(|(i, _)| i).collect();
            theirs.push((trf("From {name}", &[("name", &of)]), indices));
        }
        let here = groups.iter().filter(|g| ours(**g)).count();
        grouped.splice(here..here, theirs);
        grouped.retain(|(_, indices)| !indices.is_empty());
        for chunk in grouped.iter().flat_map(|(_, indices)| indices.chunks(COLS)) {
            visual_rows.push(chunk.to_vec());
        }

        let total = visible.len();
        let by_pointer = super::by_pointer(ui.ctx());
        let [red, green, blue, _] = self.biome_colour(None).0;
        let ground = Color32::from_rgb(red, green, blue);
        let was_focused = self.library.focused.clone();
        let mut focused: Option<String> = None;
        let mut moved: Option<usize> = None;
        let mut chosen: Option<String> = None;
        let mut disarm = false;

        let spacing = ui.spacing().item_spacing.x;
        let tile_w = ((ui.available_width() - spacing * (COLS.saturating_sub(1) as f32)) / (COLS as f32)).max(64.0);
        // A tile's name, on two lines where it is long.
        let name = |ui: &Ui, label: &str, ink: Color32, strong: bool| {
            let text = RichText::new(label).color(ink).small();
            let text = egui::WidgetText::from(if strong { text.strong() } else { text });
            let mut job = (*text.into_layout_job(ui.style(), egui::TextStyle::Small.into(), egui::Align::Center)).clone();
            job.wrap = egui::text::TextWrapping { max_width: (tile_w - 10.0).max(8.0), max_rows: 2, ..Default::default() };
            job.halign = egui::Align::Center;
            ui.fonts_mut(|f| f.layout_job(job))
        };

        ui.scope_builder(UiBuilder::new().id_salt("symbol-library-grid"), |ui| {
            for (group, indices) in &grouped {
                ui.add_space(4.0);
                ui.label(RichText::new(group).strong().color(t.text));
                ui.add_space(2.0);
                ui.scope_builder(UiBuilder::new().id_salt(group), |ui| {
                    ui.ctx().accesskit_node_builder(ui.unique_id(), |b| {
                        b.set_role(egui::Role::ListBox);
                        b.set_label(group.as_str());
                        if fill_mode {
                            b.set_multiselectable();
                        }
                    });
                    for (row, chunk) in indices.chunks(COLS).enumerate() {
                        // As high for the whole row, as a chosen name is drawn.
                        let long = chunk.iter().filter_map(|&i| visible.get(i)).any(|e| name(ui, &e.label, t.text, true).rows.len() > 1);
                        let label_h = LABEL_H + if long { LABEL_LINE } else { 0.0 };
                        let tile_h = PIC_SIDE + label_h + 8.0;
                        ui.horizontal(|ui| {
                            for (column, &idx) in chunk.iter().enumerate() {
                                let Some(entry) = visible.get(idx) else { continue };
                                let id = tile_id(&entry.slot);
                                let selected =
                                    if fill_mode { self.steps.has_fill_slot(&entry.slot) } else { self.placing.as_deref() == Some(entry.slot.as_str()) };
                                let current = self.library.current.as_deref() == Some(entry.slot.as_str());

                                let (rect, _) = ui.allocate_exact_size(Vec2::new(tile_w, tile_h), Sense::hover());
                                let mut sense = Sense::CLICK;
                                if current {
                                    sense |= Sense::FOCUSABLE;
                                }
                                let r = ui.interact(rect, id, sense);

                                // Accessible name starts with the visible label, followed by its group (rule 21); the
                                // slot's id is on hover.
                                let used = use_of(&self.library.used, whole, !self.library.used_stopped, &entry.slot);
                                let mut named = format!("{}, {}", entry.label, entry.group.title());
                                if let Use::Placed { n, at_least } = used {
                                    let times = if at_least {
                                        Message::plural("used at least {n} time", "used at least {n} times", n)
                                    } else {
                                        Message::plural("used {n} time", "used {n} times", n)
                                    };
                                    named = format!("{named}, {}", message(&times));
                                }
                                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ListBoxOption, true, &named));
                                let hint = match (fill_mode, selected) {
                                    (true, true) if scatter => {
                                        tr("In the scatter mix: press Enter or click to remove; Shift+F6 or “Go to the map” goes on to the map.")
                                    }
                                    (true, false) if scatter => tr("Press Enter or click to add to the scatter mix."),
                                    (true, true) => tr("In fill mix: press Enter or click to remove; Shift+F6 or “Go to the map” goes on to the map."),
                                    (true, false) => tr("Press Enter or click to add to the fill mix."),
                                    (false, true) => tr("In hand: click or press Space on the map to place it; Escape puts it away."),
                                    (false, false) => tr("Press Enter or click to choose it for placing on the map."),
                                };
                                let desc = format!("{hint} {} {}", tags_text(entry), use_text(used));
                                ui.ctx().accesskit_node_builder(id, |b| {
                                    b.set_selected(selected);
                                    b.set_position_in_set(row * COLS + column + 1);
                                    b.set_size_of_set(indices.len());
                                    b.set_description(desc);
                                });

                                if current && start {
                                    r.request_focus();
                                }
                                if self.library.scroll_to.as_deref() == Some(entry.slot.as_str()) {
                                    self.library.scroll_to = None;
                                    r.scroll_to_me(None);
                                }

                                let has_focus = r.has_focus();
                                if has_focus {
                                    if was_focused.as_deref() != Some(entry.slot.as_str()) && !by_pointer {
                                        r.scroll_to_me(None);
                                    }
                                    focused = Some(entry.slot.clone());
                                    self.canvas.region_focus = Some(Focus::SheetStart);
                                    // Keep arrows inside the grid; Tab and F6 still leave (no keyboard trap, rule 21).
                                    ui.memory_mut(|m| {
                                        m.set_focus_lock_filter(
                                            id,
                                            egui::EventFilter {
                                                horizontal_arrows: true,
                                                vertical_arrows: true,
                                                escape: self.placing.is_some() || fill_mode,
                                                tab: false,
                                            },
                                        )
                                    });
                                    let [left, right, up, down, home, end, esc] = ui.input(|inp| {
                                        let plain = !inp.modifiers.any();
                                        let k = |key| plain && inp.key_pressed(key);
                                        [
                                            k(egui::Key::ArrowLeft),
                                            k(egui::Key::ArrowRight),
                                            k(egui::Key::ArrowUp),
                                            k(egui::Key::ArrowDown),
                                            k(egui::Key::Home),
                                            k(egui::Key::End),
                                            k(egui::Key::Escape),
                                        ]
                                    });
                                    if left || right || up || down || home || end {
                                        ui.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
                                    }
                                    if right {
                                        moved = Some((idx + 1).min(total.saturating_sub(1)));
                                    } else if left {
                                        moved = Some(idx.saturating_sub(1));
                                    } else if home {
                                        moved = Some(0);
                                    } else if end {
                                        moved = Some(total.saturating_sub(1));
                                    } else if up || down {
                                        if let Some((row_i, col_i)) = find_in_rows(&visual_rows, idx) {
                                            let target_row = if up { row_i.saturating_sub(1) } else { (row_i + 1).min(visual_rows.len().saturating_sub(1)) };
                                            if target_row != row_i
                                                && let Some(row) = visual_rows.get(target_row)
                                                && let Some(&next_idx) = row.get(col_i.min(row.len().saturating_sub(1)))
                                            {
                                                moved = Some(next_idx);
                                            }
                                        }
                                    } else if esc && (self.placing.is_some() || fill_mode) {
                                        disarm = true;
                                    }
                                }

                                // Paint tile using theme tokens only (rule 14, rule 21).
                                let painter = ui.painter();
                                let bg = if r.hovered() { t.hover } else { t.raised };
                                // Chosen: the accent, with its name filled and a tick below; nothing else looks chosen. With
                                // the keyboard, once a key is used: a dark ring round the tile, as every control has.
                                let border = if selected { Stroke::new(2.0, t.accent) } else { Stroke::new(1.0, t.text_dim) };
                                painter.rect(rect, t.r(), bg, border, StrokeKind::Inside);
                                if has_focus && !by_pointer {
                                    painter.rect_stroke(rect.expand(1.0), t.r(), Stroke::new(2.0, t.text), StrokeKind::Outside);
                                }

                                // Picture inset.
                                let pic_rect = Rect::from_min_max(
                                    Pos2::new(rect.left() + 4.0, rect.top() + 4.0),
                                    Pos2::new(rect.right() - 4.0, rect.top() + 4.0 + PIC_SIDE),
                                );
                                if let Some(tex) = self.library.textures.get(&entry.slot) {
                                    // On the map's ground, which its ink is drawn for, whatever the window's theme.
                                    painter.rect_filled(pic_rect, 3.0, ground);
                                    let side = pic_rect.width().min(pic_rect.height());
                                    let fit = Rect::from_center_size(pic_rect.center(), Vec2::splat(side));
                                    painter.image(tex.id(), fit, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                                } else {
                                    let note = if self.library.errors.contains_key(&entry.slot) { tr("Unavailable") } else { tr("Loading…") };
                                    let g = painter.layout_no_wrap(note.to_owned(), egui::TextStyle::Small.resolve(ui.style()), t.text_dim);
                                    painter.galley(pic_rect.center() - g.size() / 2.0, g, t.text_dim);
                                }
                                // What the map uses is said in words on the tile, not by colour (rule 21).
                                let badge = match used {
                                    Use::Placed { n, at_least: false } => Some(trf("Used {n}", &[("n", &crate::i18n::integer(n))])),
                                    Use::Placed { n, at_least: true } => Some(trf("Used {n} or more", &[("n", &crate::i18n::integer(n))])),
                                    Use::Filled => Some(tr("In a fill").to_owned()),
                                    Use::Absent | Use::Unknown => None,
                                };
                                if let Some(text) = badge {
                                    let g = painter.layout_no_wrap(text, egui::TextStyle::Small.resolve(ui.style()), t.text);
                                    let pill = Rect::from_min_size(Pos2::new(rect.left() + 4.0, rect.top() + 4.0), g.size() + Vec2::new(8.0, 2.0));
                                    painter.rect(pill, 3.0, t.raised, Stroke::new(1.0, t.text_dim), StrokeKind::Inside);
                                    painter.galley(pill.min + Vec2::new(4.0, 1.0), g, t.text);
                                }
                                // A vector checkmark badge in the corner, so what is chosen is never shown by colour
                                // alone (rule 21) and never depends on a font glyph.
                                if selected {
                                    let badge = Rect::from_min_size(Pos2::new(rect.right() - 18.0, rect.top() + 4.0), Vec2::splat(14.0));
                                    painter.rect_filled(badge, 3.0, t.accent);
                                    let check = vec![
                                        Pos2::new(badge.left() + 3.0, badge.center().y + 0.5),
                                        Pos2::new(badge.center().x - 1.0, badge.bottom() - 3.5),
                                        Pos2::new(badge.right() - 3.0, badge.top() + 3.5),
                                    ];
                                    painter.add(egui::Shape::line(check, Stroke::new(2.0, t.on_accent)));
                                }

                                // Label strip at bottom (selected state shown with accent fill + on_accent text + thick border).
                                let label_rect = Rect::from_min_max(
                                    Pos2::new(rect.left() + 2.0, rect.bottom() - label_h - 2.0),
                                    Pos2::new(rect.right() - 2.0, rect.bottom() - 2.0),
                                );
                                let label_color = if selected {
                                    painter.rect_filled(label_rect, t.r(), t.accent);
                                    t.on_accent
                                } else {
                                    t.text
                                };
                                let galley = name(ui, &entry.label, label_color, selected);
                                // Its lines are centred about the point it is drawn at.
                                let text_pos = Pos2::new(label_rect.center().x, label_rect.center().y - galley.size().y / 2.0);
                                painter.galley(text_pos, galley, label_color);

                                // Its whole name, which its tile may have had to cut, and how many drawings it has.
                                let variants = message(&Message::plural("{n} drawing", "{n} drawings", entry.variants as u64));
                                let tip = if let Some(err) = self.library.errors.get(&entry.slot) {
                                    trf(
                                        "{symbol} ({variants}): its picture could not be drawn: {err}",
                                        &[("symbol", &entry.label), ("variants", &variants), ("err", err)],
                                    )
                                } else {
                                    trf("{symbol} ({variants})", &[("symbol", &entry.label), ("variants", &variants)])
                                };
                                let tip = format!("{tip}\n{}", tags_text(entry));
                                if r.on_hover_text(tip).clicked() {
                                    self.library.current = Some(entry.slot.clone());
                                    chosen = Some(entry.slot.clone());
                                }
                            }
                        });
                        ui.add_space(4.0);
                    }
                });
            }
        });

        self.library.focused = focused;
        if let Some(to) = moved.and_then(|i| visible.get(i)) {
            self.library.current = Some(to.slot.clone());
            ui.memory_mut(|m| m.request_focus(tile_id(&to.slot)));
            self.library.focused = Some(to.slot.clone());
            self.library.scroll_to = Some(to.slot.clone());
        }
        if disarm {
            if scatter {
                // Escape leaves the mix as chosen and gives the map the keyboard.
                self.close_sheet();
                self.focus = Some(Focus::Canvas);
            } else if fill_mode {
                self.cancel_steps();
            } else {
                self.disarm_symbol();
            }
        }
        if let Some(slot) = chosen {
            if fill_mode {
                let first = self.steps.mix.is_empty();
                self.toggle_fill_slot(slot);
                // Not by keyboard, which stays on the tile.
                if first && ui.input(|i| i.pointer.any_released()) {
                    self.mix.show_rows();
                }
            } else {
                self.arm_symbol(slot);
            }
        }
    }
}

/// Finds `(row_index, col_index)` of `target` in `rows`.
fn find_in_rows(rows: &[Vec<usize>], target: usize) -> Option<(usize, usize)> {
    for (r, row) in rows.iter().enumerate() {
        if let Some(c) = row.iter().position(|&v| v == target) {
            return Some((r, c));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_and_target_core_follow_slot_and_active_layer_rules() {
        // Non-symbol active layers fall back to the slot's natural layer.
        assert_eq!(target_core(Some(CoreKind::WorldLand), "terrain.mountain", MapKind::World), CoreKind::WorldTerrain);
        assert_eq!(target_core(Some(CoreKind::WorldLand), "tree.broadleaf", MapKind::World), CoreKind::WorldTerrain);
        assert_eq!(target_core(Some(CoreKind::WorldLand), "settlement.town", MapKind::World), CoreKind::WorldPlaces);
        assert_eq!(target_core(Some(CoreKind::WorldLand), "landmark.castle", MapKind::World), CoreKind::WorldPlaces);
        assert_eq!(target_core(Some(CoreKind::WorldLand), "ornament.compass.plain", MapKind::World), CoreKind::WorldFinish);
        // A sea monster lies where the compass does; an animal or a creature stands among the trees.
        assert_eq!(target_core(None, "ornament.sea.kraken", MapKind::World), CoreKind::WorldFinish);
        for slot in ["ornament.land.elk", "ornament.creature.dragon"] {
            assert_eq!(target_core(Some(CoreKind::WorldLand), slot, MapKind::World), CoreKind::WorldTerrain, "{slot}");
        }

        // Active layers that accept symbols take them directly.
        assert_eq!(target_core(Some(CoreKind::WorldFinish), "ornament.compass.ornate", MapKind::World), CoreKind::WorldFinish);
        assert_eq!(target_core(Some(CoreKind::WorldWater), "landmark.port", MapKind::World), CoreKind::WorldWater);
        assert_eq!(target_core(Some(CoreKind::WorldTerrain), "landmark.windmill", MapKind::World), CoreKind::WorldTerrain);
        // But a settlement, over which a road would be drawn.
        assert_eq!(target_core(Some(CoreKind::WorldTerrain), "settlement.town", MapKind::World), CoreKind::WorldPlaces);

        // A town's pieces go to their own layers, whichever is active.
        for (slot, core) in [
            ("town.house.small", CoreKind::CityBuildings),
            ("town.church", CoreKind::CityBuildings),
            ("town.gate", CoreKind::CityWalls),
            ("town.bridge", CoreKind::CityWater),
            ("town.tree", CoreKind::CityGround),
        ] {
            assert_eq!(target_core(Some(CoreKind::CityStreets), slot, MapKind::City), core, "{slot}");
        }
    }

    /// #440: a slot one pack lists for another mode, and another pack only holds, is offered for
    /// placing but not for filling, which `scatter.fill` would refuse.
    #[test]
    fn a_slot_is_offered_for_areas_only_when_one_pack_lists_and_holds_it() {
        let load = |id: &str, mode: &str, area: &str, symbol: &str| {
            let manifest =
                format!("format = 1\nid = \"{id}\"\nversion = 1\nname = \"{id}\"\nlicence = \"CC0-1.0\"\nmodes = [\"{mode}\"]\narea_slots = [{area}]\n");
            let entry = if mode == "city" { "symbols/tree.1.toml" } else { "symbols/hill-a.toml" };
            let files = [("pack.toml", manifest.as_bytes()), (entry, symbol.as_bytes())];
            Arc::new(Pack::load(&files, &fantasymapcraft_pack::PackLimits::default()).unwrap())
        };
        let tree = include_str!("../../../../packs/city-market-town/symbols/tree.1.toml");
        let hill = include_str!("../../../../crates/tools/packs/dev-world/symbols/hill-a.toml").replace("\"terrain.hill\"", "\"town.tree\"");
        let lists = load("lists", "city", "\"town.tree\"", tree);
        let offered = |packs: &[Arc<Pack>]| collect_slots(packs, Mode::World, None).iter().map(|e| (e.slot.clone(), e.area)).collect::<Vec<_>>();

        let split = [lists.clone(), load("holds", "world", "", &hill)];
        assert_eq!(offered(&split), [("town.tree".to_owned(), false)]);
        assert!(!has_area_slot(&split, Mode::World));
        let both = [lists, load("both", "world", "\"town.tree\"", &hill)];
        assert_eq!(offered(&both), [("town.tree".to_owned(), true)]);
        assert!(has_area_slot(&both, Mode::World));
    }

    #[test]
    fn world_parchment_slots_group_into_all_five_categories() {
        let packs: Vec<Arc<Pack>> = fantasymapcraft_tools::packs::host_packs().unwrap().to_vec();
        let slots = collect_slots(&packs, Mode::World, None);
        for g in [Group::Terrain, Group::Trees, Group::Settlements, Group::Landmarks, Group::Ornaments] {
            assert!(slots.iter().any(|s| s.group == g), "missing group {g:?}");
        }
        // Pencil's own names for what its theme lends to a map's slots (`place.town` for
        // `settlement.town`) are not offered beside them.
        let world = packs.iter().flat_map(|pack| pack.symbols().map(move |s| (pack, s))).filter(|(_, s)| s.mode() == Mode::World);
        let source_slots: std::collections::BTreeSet<_> =
            world.filter(|(pack, s)| !pack.only_lent(s.slot(), Mode::World)).map(|(_, symbol)| symbol.slot().as_str()).collect();
        // Nor what a pack keeps only for the maps that have it, but what it offers instead is.
        let instead = |slot: &str| packs.iter().find_map(|p| p.instead_of(slot));
        let kept: std::collections::BTreeSet<_> = source_slots.iter().copied().filter(|slot| instead(slot).is_some()).collect();
        assert!(!kept.is_empty() && kept.iter().all(|slot| source_slots.contains(instead(slot).unwrap().as_str())));
        let source_slots = &source_slots - &kept;
        assert!(!source_slots.contains("place.town") && source_slots.contains("settlement.town"));
        assert_eq!(slots.len(), source_slots.len(), "every loaded World slot is represented");
        for entry in &slots {
            assert_eq!(
                Some(entry.pack_index),
                packs.iter().position(|pack| pack.symbols().any(|symbol| symbol.mode() == Mode::World && symbol.slot().as_str() == entry.slot)),
                "thumbnail uses the first loaded pack providing {}",
                entry.slot
            );
            let pack = &packs[entry.pack_index];
            assert!(pack.symbols().any(|symbol| symbol.slot().as_str() == entry.slot));
        }
    }

    /// The sheet offers what `symbol.list` lists, by the packs the map asks: another pack that keeps a kind only for its own maps hides none
    /// of ours, whether it is loaded first or last, and where a pack the map asks is not here neither offers what it might have had.
    #[test]
    fn the_sheet_offers_what_the_commands_take_whatever_is_loaded() {
        use fantasymapcraft_engine::{Authority, Caller, Session};
        let hill = include_str!("../../../tools/packs/dev-world/symbols/hill-a.toml");
        let soft = hill.replace("id = \"hill-a\"", "id = \"soft-a\"").replace("slot = \"terrain.hill\"", "slot = \"terrain.hill.round\"");
        let manifest = "format = 1\nid = \"elsewhere\"\nversion = 1\nname = \"Elsewhere\"\nlicence = \"CC0-1.0\"\nmodes = [\"world\"]\n[kept_slots]\n\"terrain.hill\" = \"terrain.hill.round\"\n";
        let files: [(&str, &[u8]); 4] = [
            ("pack.toml", manifest.as_bytes()),
            ("palettes/development.toml", include_bytes!("../../../tools/packs/dev-world/palettes/development.toml")),
            ("symbols/hill-a.toml", hill.as_bytes()),
            ("symbols/soft-a.toml", soft.as_bytes()),
        ];
        let elsewhere = Pack::load(&files, &fantasymapcraft_pack::PackLimits::default()).unwrap();
        let ours: Vec<Pack> = fantasymapcraft_tools::packs::host_packs().unwrap().iter().map(|p| p.as_ref().clone()).collect();
        let registry = fantasymapcraft_tools::registry().unwrap();
        let call = |s: &mut Session, tool: &str, p: serde_json::Value| {
            registry.invoke(s, tool, p, &Authority::without_files(Caller::Ui), &CancelToken::new(), &NoProgress).unwrap().value
        };
        let first: Vec<Pack> = std::iter::once(elsewhere.clone()).chain(ours.iter().cloned()).collect();
        let last: Vec<Pack> = ours.iter().cloned().chain([elsewhere]).collect();
        let without: Vec<Pack> = first.iter().filter(|p| p.manifest().id.as_str() != "world-parchment").cloned().collect();
        let mut offered = Vec::new();
        for packs in [first.clone(), last, without] {
            // Made with all there are, in Marker's look, which has few kinds of its own.
            let mut made = Session::new().with_look(fantasymapcraft_tools::packs::host_look(MapKind::World).unwrap()).with_packs(first.clone());
            call(&mut made, "map.new", serde_json::json!({ "kind": "world" }));
            call(&mut made, "look.apply", serde_json::json!({ "pack": "world-marker", "look": "black" }));
            let map = made.map().unwrap().clone();
            let mut s = Session::with_map(map, None).unwrap().with_look(made.look().unwrap().clone()).with_packs(packs);
            let listed = call(&mut s, "symbol.list", serde_json::json!({ "picture": false }));
            let listed: std::collections::BTreeSet<String> =
                listed["slots"].as_array().unwrap().iter().map(|e| e["slot"].as_str().unwrap().to_owned()).collect();
            let (map, look) = (s.map().unwrap(), s.look());
            let asked = fantasymapcraft_derive::map_packs(map, s.packs(), fantasymapcraft_derive::map_look(map, s.packs()));
            let sheet: std::collections::BTreeSet<String> = collect_slots(&asked, Mode::World, look).into_iter().map(|e| e.slot).collect();
            // What the look lends to a kind from a symbol of another name the commands ask of the packs beside it.
            let lent: Vec<&String> = sheet.difference(&listed).collect();
            let theme = asked[0].look_theme(look.unwrap()).unwrap();
            assert!(listed.is_subset(&sheet) && lent.iter().all(|s| theme.slots.keys().any(|t| t.as_str() == s.as_str())), "{lent:?}");
            offered.push((sheet, listed));
        }
        assert!(offered[0] == offered[1] && offered[0].0 == offered[0].1, "{offered:?}");
        assert!(offered[0].0.contains("terrain.hill") && !offered[0].0.contains("terrain.hill.round"), "{:?}", offered[0]);
        for of in [&offered[2].0, &offered[2].1] {
            assert!(of.contains("terrain.hill") && !of.contains("terrain.hill.round") && !of.contains("terrain.mountain.low.hatched.short"), "{of:?}");
        }
    }

    /// The sheet shows what a symbol placed by its slot will look like: the look's own drawing, also
    /// where its pack files it under another name, and another pack's where it has none.
    #[test]
    fn the_sheet_shows_the_drawings_of_the_look_the_map_is_in() {
        let packs: Vec<Arc<Pack>> = fantasymapcraft_tools::packs::host_packs().unwrap().to_vec();
        let pencil = packs.iter().find(|p| p.manifest().id.as_str() == fantasymapcraft_tools::packs::WORLD_PENCIL).unwrap();
        let slots = |look: Option<&Look>| {
            let from = |e: &SlotEntry| packs[e.pack_index].manifest().id.as_str().to_owned();
            collect_slots(&packs, Mode::World, look).iter().map(|e| (e.slot.clone(), from(e))).collect::<BTreeMap<_, _>>()
        };
        let (plain, drawn) = (slots(None), slots(pencil.looks().next()));
        assert!(plain.keys().eq(drawn.keys()), "the same kinds of symbol in every look");
        for slot in ["terrain.mountain", "settlement.town", "ornament.compass.plain"] {
            assert_eq!((plain[slot].as_str(), drawn[slot].as_str()), ("world-parchment", "world-pencil"), "{slot}");
        }
        // A kind Pencil has no drawing of comes from another pack.
        let others: Vec<&String> = drawn.iter().filter(|(_, from)| from.as_str() != "world-pencil").map(|(slot, _)| slot).collect();
        assert!(!others.is_empty(), "every kind is drawn in Pencil: the test needs one that is not");
        for slot in others {
            let id = fantasymapcraft_pack::SlotId::new(slot).unwrap();
            let theme = pencil.looks().next().and_then(|l| l.theme.as_ref()).and_then(|t| pencil.theme(t));
            assert!(pencil.fills(&id, Mode::World, theme).is_empty(), "{slot}");
        }
    }

    #[test]
    fn thumbnail_renders_ink_for_a_world_parchment_symbol() {
        let packs: Vec<Arc<Pack>> = fantasymapcraft_tools::packs::host_packs().unwrap().to_vec();
        let look = fantasymapcraft_tools::packs::host_look(MapKind::World).unwrap();
        let slots = collect_slots(&packs, Mode::World, None);
        let mountain = slots.iter().find(|s| s.slot == "terrain.mountain").unwrap();
        let batch = render_batch(
            &packs,
            Some(&look),
            &LookOverrides::default(),
            Mode::World,
            &[(mountain.slot.clone(), mountain.pack_index, mountain.item.clone())],
            &CancelToken::new(),
        );
        let pixels = batch.images[0].1.as_ref().unwrap();
        assert!(pixels.width() > 0 && pixels.height() > 0);
        assert!(pixels.rgba().as_chunks::<4>().0.iter().any(|px| px[3] > 0), "thumbnail has drawn ink");
        assert!(pixels.rgba().as_chunks::<4>().0.iter().any(|px| px[3] == 0), "thumbnail has transparent margin");
    }

    /// A symbol that fills a small part of its own box, as a Battle map's furniture does, fills its tile all the same.
    #[test]
    fn a_small_drawing_fills_its_tile() {
        let packs: Vec<Arc<Pack>> = fantasymapcraft_tools::packs::host_packs().unwrap().to_vec();
        let slots = collect_slots(&packs, Mode::Battle, None);
        let jobs: Vec<_> = slots.iter().map(|s| (s.slot.clone(), s.pack_index, s.item.clone())).collect();
        let batch = render_batch(&packs, None, &LookOverrides::default(), Mode::Battle, &jobs, &CancelToken::new());
        for (slot, pixels) in &batch.images {
            let pixels = pixels.as_ref().unwrap();
            let side = pixels.width() as usize;
            let inked: Vec<usize> = pixels.rgba().as_chunks::<4>().0.iter().enumerate().filter(|(_, px)| px[3] > 0).map(|(i, _)| i).collect();
            let across = |of: fn(usize, usize) -> usize| {
                let at = || inked.iter().map(|&i| of(i, side));
                at().max().unwrap_or(0) - at().min().unwrap_or(0)
            };
            assert!(across(|i, n| i % n).max(across(|i, n| i / n)) > side * 2 / 3, "{slot} is a speck in its tile");
        }
    }

    /// #475: the search matches the tags as shown in the editor's language, so a change of
    /// language makes the cached search text again: a word of the new language finds the symbols
    /// that carry it, and one of the old no longer does.
    #[test]
    fn a_change_of_language_changes_what_the_search_matches() {
        let packs: Vec<Arc<Pack>> = fantasymapcraft_tools::packs::host_packs().unwrap().to_vec();
        let mut library = Library::default();
        // The pseudo locale marks every word it shows: "Hills" is shown as "⟦Hills⟧".
        let shown = |library: &Library| library.slots.iter().filter(|e| matches_query(e, "⟦hills⟧")).count();
        let offered = OfferedPacks { offers: Offers { asked: packs.len(), ..Default::default() }, packs: packs.clone(), ..Default::default() };
        library.ensure(Mode::World, &offered, None, &LookOverrides::default());
        assert_eq!(shown(&library), 0, "in English nothing is shown as ⟦Hills⟧");
        let all = library.slots.len();
        crate::i18n::with_lang(craft_i18n::Lang::PSEUDO, || library.ensure(Mode::World, &offered, None, &LookOverrides::default()));
        assert!(shown(&library) > 0, "in the other language the tag as shown finds its symbols");
        assert_eq!(library.slots.len(), all, "the same symbols, in other words");
        assert_eq!(library.builds(), 1, "the thumbnails are kept");
        library.ensure(Mode::World, &offered, None, &LookOverrides::default());
        assert_eq!(shown(&library), 0, "back in English the other language's words find nothing");
    }

    /// A slot `symbol.used` left out is "not in this map" only when its answer was whole; from a
    /// truncated or failed answer it is unknown (rule 15).
    #[test]
    fn a_slot_left_out_of_a_partial_answer_is_unknown_not_absent() {
        let used = BTreeMap::from([("terrain.hill".to_owned(), (2, 0)), ("tree.conifer".to_owned(), (0, 1))]);
        for whole in [true, false] {
            assert_eq!(use_of(&used, whole, true, "terrain.hill"), Use::Placed { n: 2, at_least: false });
            assert_eq!(use_of(&used, whole, true, "tree.conifer"), Use::Filled);
        }
        assert_eq!(use_of(&used, true, true, "settlement.town"), Use::Absent);
        assert_eq!(use_of(&used, false, true, "settlement.town"), Use::Unknown);
        assert_ne!(use_text(Use::Unknown), use_text(Use::Absent));
        // Counts of part of the map are lower bounds, and said so (#475).
        assert_eq!(use_of(&used, false, false, "terrain.hill"), Use::Placed { n: 2, at_least: true });
        assert_ne!(use_text(Use::Placed { n: 2, at_least: true }), use_text(Use::Placed { n: 2, at_least: false }));
    }
}
