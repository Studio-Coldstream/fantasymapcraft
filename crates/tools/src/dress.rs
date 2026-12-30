//! `world.dress`: rivers, mountains, hills, forests, settlements and names on the map's land
//! (N-W-24, HP-08 requirement 8, R5.7), as ordinary rivers, fills, symbols and labels.
//!
//! **What it dresses.** All the map's land, painted or generated, without its lakes and the sea
//! painted in the water layer. `worldgen::dress_land` says where rivers run and what grows where;
//! this command draws them: each river as `river.draw` keeps one, its mouth at the sea or on the
//! river it joins, and each area as a `scatter.fill` fills one, so every one is edited, adapts and
//! is deleted as any other. Symbols come from the slots `terrain.mountain`, `terrain.hill`,
//! `tree.conifer` and `tree.broadleaf`, at the map's symbol size; rivers follow the map's extent.
//!
//! **Settlements and names** ([`crate::dress_names`]): cities, towns and villages where people would
//! live, as symbols in the Places layer, and names (of our own making, `worldgen::names`) for them,
//! the greater rivers, the larger ranges and forests and the waters, as labels in the Names layer,
//! arranged so that none covers another.
//!
//! **Roads** ([`crate::dress_roads`]): trunk roads between the cities and towns, lanes to the
//! villages, few or many, along the easiest ground, as routes of the Places layer joined at
//! junctions. They are laid before the fills, which keep off them. Where one crosses a river the map
//! draws a bridge or a ford, as for any road.
//!
//! **A tributary** starts on the drawn course of the river it joins (its first step is moved onto
//! that course) and is never wider than that river is there.
//!
//! **Dressing again** (`replace`) first deletes what the newest dressing made that is still there,
//! as `object.delete` does, with every change made to it since, and takes its record's place;
//! rivers and symbols drawn by hand stay. Without it a dressing adds to what is there. Rivers
//! already on the map are not read: new ones may cross them.
//!
//! **Shown before it is kept.** There is no preview command: a caller runs this one on a copy of the
//! map and sends [`stamp_for`]'s stamp with the same parameters to keep exactly what it showed. A
//! dressing reads the whole map, so any change to it since is `base_changed` ([`crate::preview`]).
//!
//! One transaction, so one undo step, record included. What falls short is said: rivers there was
//! no room for or that `lines` refuses, and areas that found no room.

use std::sync::Arc;

use fantasymapcraft_base::units::{Mu, QUANTA_PER_MU};
use fantasymapcraft_base::{Arg, Message, ObjectId, Seed};
use fantasymapcraft_derive::CancelToken;
use fantasymapcraft_doc::object::{MAX_SCALE, MAX_SPACING_MU, SCALE_ONE};
use fantasymapcraft_doc::{
    CoreKind, GenerationRecord, Line, LineEnd, LineShape, LineSide, Map, ObjectContent, Payload, PayloadKind, RecipeParam, RefId, RiverPreset,
};
use fantasymapcraft_engine::tool::{Area, Effects, ModeSet, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use fantasymapcraft_engine::{Authority, Key, Keys, ReadWriteSet, ToolError, Tx};
use fantasymapcraft_format::Patch;
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GridPoint, GridRect, MultiPolygon, Ring, boolean};
use fantasymapcraft_lines::RECIPE_VERSION;
use fantasymapcraft_pack::{Look, Pack};
use fantasymapcraft_worldgen::dress::{Language, NameForms, NameLength, NameStyle};
use fantasymapcraft_worldgen::dress::{MAX_NAMES, MAX_ROADS};
pub use fantasymapcraft_worldgen::dress::{MAX_RIVERS, MAX_TOWNS};
use fantasymapcraft_worldgen::{DRESS_RECIPE, Dress, DressParams, River, Roads, dress_land};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::line::{detect, failed, line_scale, target_layer};
use crate::object::MAX_CLEARED;
use crate::preview::{self, Basis, Stamp};
use crate::river::NATURAL_IRREGULARITY;
use crate::scatter::{FillScatter, MAX_PLACED, MixParam};
use crate::symbol::seed_for;
use crate::world::shifted;

pub const SPECS: &[ToolSpec] = &[ToolSpec {
    id: "world.dress",
    title: "Decorate world",
    summary: "Draws rivers, mountains, hills, forests and settlements on the map's land from a seed and how much of each, and names them, as ordinary rivers, fills, symbols and labels with a record of how they were made. With `replace`, first deletes what the last dressing made, with any change made to it.",
    beginner: "Fill the land with rivers, mountains, forests and towns, with names, to start from.",
    area: Area::World,
    modes: ModeSet::WORLD,
    effects: Effects::EDITS,
    params: Params::of::<DressWorld>(),
    limits: ParamLimits::SMALL,
    status: Status::Ready,
    deps,
    run: dress,
}];

/// `world.dress`'s parameters.
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DressWorld {
    /// The most rivers to the sea, 0 to 32; 7 when left out. As many tributaries may join them.
    #[serde(default)]
    pub rivers: Option<u32>,
    /// The share of the land under mountains, 0 to 1; 0.1 when left out.
    #[serde(default)]
    pub mountains: Option<f64>,
    /// The share of the land under hills, 0 to 1; 0.1 when left out.
    #[serde(default)]
    pub hills: Option<f64>,
    /// The share of the land under forest, 0 to 1 (pines in the north, broadleaves in the south);
    /// 0.22 when left out.
    #[serde(default)]
    pub forests: Option<f64>,
    /// The most settlements, 0 to 60 (a few cities, more towns, most of them villages); 12 when left out.
    #[serde(default)]
    pub towns: Option<u32>,
    /// Whether settlements, the greater rivers, ranges, forests and waters are named; true when left out.
    #[serde(default)]
    pub names: Option<bool>,
    /// The language the names are made in; the look's when left out (`old_english` for the pencil
    /// looks, `plain` for the others).
    #[serde(default)]
    pub language: Option<NameLanguage>,
    /// How long names run; `medium` when left out.
    #[serde(default)]
    pub name_length: Option<NameLengthParam>,
    /// How often places take an ending or a descriptive form ("Port …", "… Green"); `some` when left out.
    #[serde(default)]
    pub name_forms: Option<NameFormsParam>,
    /// How many roads join the settlements: `none`; `few`, a tree of trunk roads between the cities
    /// and towns and a lane to each village; or `many`, with towns near each other joined directly
    /// and a second lane from each village. `few` when left out.
    #[serde(default)]
    pub roads: Option<RoadAmount>,
    /// The seed; derived from the transaction when left out.
    #[serde(default)]
    pub seed: Option<u64>,
    /// Delete what the newest dressing made, and take its place, instead of adding to it.
    #[serde(default)]
    pub replace: bool,
    /// A stamp for these parameters, from a caller that showed this dressing on a copy of the map:
    /// commit exactly that, or be refused with `base_changed` if the map changed.
    #[serde(default)]
    pub stamp: Option<Stamp>,
}

/// The languages names are made in: each a style of our own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NameLanguage {
    /// Short, plain syllables, with English words for kinds of places ("River", "Sea of").
    #[default]
    Plain,
    /// Hard clusters and closed syllables: a cold northern sound.
    Northern,
    /// Open vowels and soft consonants: a flowing, airy sound.
    Flowing,
    /// Long vowels and throaty consonants: a southern, desert sound.
    Southern,
    /// Compounds of common English words and old endings ("-ford", "-wick", "-mere").
    OldEnglish,
}

/// How many roads a dressing lays.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RoadAmount {
    None,
    #[default]
    Few,
    Many,
}

impl RoadAmount {
    /// Every amount, from none to many.
    pub const ALL: [RoadAmount; 3] = [Self::None, Self::Few, Self::Many];

    /// The amount `roads` is.
    pub fn of(roads: Roads) -> RoadAmount {
        match roads {
            Roads::None => Self::None,
            Roads::Few => Self::Few,
            Roads::Many => Self::Many,
        }
    }

    pub fn worldgen(self) -> Roads {
        match self {
            Self::None => Roads::None,
            Self::Few => Roads::Few,
            Self::Many => Roads::Many,
        }
    }
}

/// How the record keeps how many roads were asked for: 0 none, 1 few, 2 many. A record of recipe 2,
/// which has no roads, has no such parameter: read as none.
fn roads_param(roads: Roads) -> f64 {
    match roads {
        Roads::None => 0.0,
        Roads::Few => 1.0,
        Roads::Many => 2.0,
    }
}

impl NameLanguage {
    /// Every language, in order.
    pub const ALL: [NameLanguage; 5] = [Self::Plain, Self::Northern, Self::Flowing, Self::Southern, Self::OldEnglish];

    fn worldgen(self) -> Language {
        match self {
            Self::Plain => Language::Plain,
            Self::Northern => Language::Northern,
            Self::Flowing => Language::Flowing,
            Self::Southern => Language::Southern,
            Self::OldEnglish => Language::OldEnglish,
        }
    }

    /// The language a look names in when none is asked for: old English for the pencil looks,
    /// plain for the others. Matched on the theme id until the look's pack can say it (#895).
    pub fn of_look(look: Option<&Look>) -> NameLanguage {
        match look.and_then(|l| l.theme.as_ref()) {
            Some(theme) if theme.as_str() == "pencil" => Self::OldEnglish,
            _ => Self::Plain,
        }
    }
}

/// How long names run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NameLengthParam {
    /// Mostly one syllable or word.
    Short,
    /// Mostly two.
    #[default]
    Medium,
    /// Mostly three syllables, or two words.
    Long,
}

impl NameLengthParam {
    pub const ALL: [NameLengthParam; 3] = [Self::Short, Self::Medium, Self::Long];

    fn worldgen(self) -> NameLength {
        match self {
            Self::Short => NameLength::Short,
            Self::Medium => NameLength::Medium,
            Self::Long => NameLength::Long,
        }
    }
}

/// How often places take an ending or a descriptive form.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NameFormsParam {
    /// Bare names, and the plainest form for rivers, ranges, forests and waters.
    Few,
    /// As the language mixes them.
    #[default]
    Some,
    /// An ending on most settlements (left off where the name would grow too long or its join run
    /// too many consonants together), and a descriptive form ("Port …") on about one in three.
    Many,
}

impl NameFormsParam {
    pub const ALL: [NameFormsParam; 3] = [Self::Few, Self::Some, Self::Many];

    fn worldgen(self) -> NameForms {
        match self {
            Self::Few => NameForms::Few,
            Self::Some => NameForms::Some,
            Self::Many => NameForms::Many,
        }
    }
}

impl DressWorld {
    /// The settings for a map of these sides, drawn in `look`.
    fn settings(&self, width: Mu, height: Mu, look: Option<&Look>) -> DressParams {
        let d = DressParams::default();
        DressParams {
            width,
            height,
            rivers: self.rivers.unwrap_or(d.rivers),
            mountains: self.mountains.unwrap_or(d.mountains),
            hills: self.hills.unwrap_or(d.hills),
            forests: self.forests.unwrap_or(d.forests),
            towns: self.towns.unwrap_or(d.towns),
            settlement_widths: d.settlement_widths,
            names: self.names.unwrap_or(true).then(|| self.style(look)),
            roads: self.roads.unwrap_or_default().worldgen(),
        }
    }

    /// The style names are made in, drawn in `look`.
    fn style(&self, look: Option<&Look>) -> NameStyle {
        NameStyle {
            language: self.language.unwrap_or_else(|| NameLanguage::of_look(look)).worldgen(),
            length: self.name_length.unwrap_or_default().worldgen(),
            forms: self.name_forms.unwrap_or_default().worldgen(),
        }
    }
}

/// How the record keeps whether names were given and in what: 0 for none, then each language from
/// 1; and their length and forms, each from 0 (short, few).
fn names_params(names: Option<NameStyle>) -> [f64; 3] {
    let Some(style) = names else { return [0.0; 3] };
    let language = match style.language {
        Language::Plain => 1.0,
        Language::Northern => 2.0,
        Language::Flowing => 3.0,
        Language::Southern => 4.0,
        Language::OldEnglish => 5.0,
    };
    let length = match style.length {
        NameLength::Short => 0.0,
        NameLength::Medium => 1.0,
        NameLength::Long => 2.0,
    };
    let forms = match style.forms {
        NameForms::Few => 0.0,
        NameForms::Some => 1.0,
        NameForms::Many => 2.0,
    };
    [language, length, forms]
}

impl ParamType for DressWorld {
    fn check(&self) -> Result<(), ToolError> {
        let d = DressParams::default();
        self.settings(d.width, d.height, None).check(&fantasymapcraft_base::Limits::default()).map_err(|e| failed(&e))?;
        self.stamp.as_ref().map_or(Ok(()), Stamp::check)
    }
}

/// The stamp of a dressing of `map` drawn in `look` as `p` asks, with `seed`: every object of the
/// map and every pack is read, the language names are made in (asked for, or the look's), and the
/// layers it goes into (in the stamp's `map`).
fn stamp(map: &Map, packs: &[Arc<Pack>], look: Option<&Look>, p: &DressWorld, seed: Seed) -> Result<Stamp, ToolError> {
    let d = DressParams::default();
    let s = p.settings(d.width, d.height, look);
    // The language as made: left out, the look's, so a copy drawn in another look is not kept.
    let names = (p.names.unwrap_or(true), names_params(s.names).to_vec());
    let request = preview::request(DRESS_RECIPE.id, &(s.rivers, s.mountains, s.hills, s.forests, p.replace, s.towns, names, roads_param(s.roads)))?;
    let hashes: Vec<[u8; 32]> = packs.iter().map(|p| p.as_loaded()).collect();
    let many: Vec<ObjectId> = map.objects().iter().map(|o| o.id()).collect();
    let basis = Basis {
        recipe: DRESS_RECIPE.id,
        recipe_version: DRESS_RECIPE.version,
        request,
        packs: &hashes,
        objects: &[],
        layers: &[],
        locks: &[],
        many: &many,
        adapting: Some(packs),
    };
    let mut stamp = preview::stamp(map, seed, &basis)?;
    // Where it lands too: the layers of rivers, terrain, places and names and the one new objects go into.
    let layers: Vec<_> = [CoreKind::WorldWater, CoreKind::WorldTerrain, CoreKind::WorldPlaces, CoreKind::WorldNames]
        .into_iter()
        .filter_map(|core| map.layer(core))
        .map(|c| (c.insert_into.0.raw(), c.nodes.iter().map(|n| (n.id.0.raw(), n.parent.map(|p| p.0.raw()))).collect::<Vec<_>>()))
        .collect();
    stamp.map = preview::hex(&preview::request(&stamp.map, &layers)?);
    Ok(stamp)
}

/// The stamp `world.dress` with `params` (its seed among them) commits by on `map` drawn in
/// `look`, for a caller that ran it on a copy of the map and keeps what it showed. The parameters
/// are checked, nothing is drawn.
pub fn stamp_for(map: &Map, packs: &[Arc<Pack>], look: Option<&Look>, params: &Value) -> Result<Stamp, ToolError> {
    let p = parse_params::<DressWorld>(params)?;
    let seed = p.seed.map(Seed).ok_or(fantasymapcraft_engine::invalid!("seed", "must be given"))?;
    stamp(map, packs, look, &p, seed)
}

/// The settings a dressing takes when they are left out, for a caller that shows them.
pub fn usual() -> DressParams {
    DressParams::default()
}

/// Whether `map` holds anything the last dressing made, which `replace` would take the place of.
pub fn is_dressed(map: &Map) -> bool {
    last(map).is_some_and(|(_, made)| !made.is_empty())
}

/// What was changed by hand of what a generator made last, and would go with it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ByHand {
    /// How many things were changed or taken away, as far as it can be told.
    pub changed: usize,
    /// Whether that is all: a change to a river, a road, a settlement or a name, or its move to another layer, is seen only beside the map as the generator left
    /// it.
    pub certain: bool,
}

/// What was changed by hand of what the last dressing made; `made`: the map as it left it, where there is one still. A fill's symbols say
/// themselves what was done to them by hand ([`fantasymapcraft_doc::PlacementOverrides`]); what they gave way to since is no change of that kind.
pub fn by_hand(map: &Map, made: Option<&Map>) -> ByHand {
    let Some(record) = map.records().iter().rfind(|r| r.recipe.as_str() == DRESS_RECIPE.id) else { return ByHand { changed: 0, certain: true } };
    let mut by_hand = ByHand { changed: 0, certain: made.is_some() };
    let mut fills = std::collections::BTreeSet::new();
    let outputs = record.outputs.iter().copied().collect();
    let (layers, were) = (layers_of(map, &outputs), made.map(|m| layers_of(m, &outputs)).unwrap_or_default());
    for &id in &record.outputs {
        let Some(now) = map.object(id) else {
            by_hand.changed += 1;
            continue;
        };
        if matches!(now.payload(), Payload::FillArea(_)) {
            fills.insert(id);
        }
        let changed = |was: &std::sync::Arc<fantasymapcraft_doc::Object>| !as_it_was(was.content(), now.content()) || layers.get(&id) != were.get(&id);
        by_hand.changed += usize::from(made.and_then(|m| m.object(id)).is_some_and(changed));
    }
    by_hand.changed += map
        .objects()
        .iter()
        .filter(|o| matches!(o.payload(), Payload::Instance { area: Some((fill, _)), placement, .. } if placement.any() && fills.contains(fill)))
        .count();
    by_hand
}

/// The layer that each of `objects` on `map` is in.
fn layers_of(map: &Map, objects: &std::collections::BTreeSet<ObjectId>) -> std::collections::BTreeMap<ObjectId, fantasymapcraft_doc::LayerId> {
    let nodes = map.layers().iter().flat_map(|core| &core.nodes);
    nodes.flat_map(|node| node.objects().iter().filter(|id| objects.contains(id)).map(|id| (*id, node.id))).collect()
}

/// Whether nobody changed it: a fill may keep off other things than it did, which it does by itself.
fn as_it_was(was: &fantasymapcraft_doc::ObjectContent, now: &fantasymapcraft_doc::ObjectContent) -> bool {
    match (&was.payload, &now.payload) {
        (Payload::FillArea(a), Payload::FillArea(b)) => {
            let own = |f: &fantasymapcraft_doc::FillArea| fantasymapcraft_doc::FillArea { sources: Vec::new(), ..f.clone() };
            (&was.name, was.locked) == (&now.name, now.locked) && own(a) == own(b)
        }
        _ => was == now,
    }
}

/// The newest dressing's record, by position, and what it made that is still on the map.
fn last(map: &Map) -> Option<(usize, Vec<ObjectId>)> {
    let n = map.records().iter().rposition(|r| r.recipe.as_str() == DRESS_RECIPE.id)?;
    let made = map.records().get(n)?.outputs.iter().copied().filter(|&o| map.object(o).is_some()).collect();
    Some((n, made))
}

/// Reads the whole map (its land, its water and what fills keep off); writes the layers of rivers
/// and terrain and, replacing, what the last dressing made.
fn deps(p: &Value, map: Option<&Map>) -> ReadWriteSet {
    let Ok(p) = parse_params::<DressWorld>(p) else { return ReadWriteSet::default() };
    let mut writes = Keys::of([CoreKind::WorldWater, CoreKind::WorldTerrain, CoreKind::WorldPlaces, CoreKind::WorldNames].map(Key::Core));
    if let Some((_, made)) = map.filter(|_| p.replace).and_then(last) {
        let ids: Vec<u64> = made.iter().map(|o| o.raw()).collect();
        writes.extend(&crate::object::delete_deps(&json!({ "ids": ids }), map).writes);
    }
    let rivers = 2 * fantasymapcraft_worldgen::dress::MAX_RIVERS;
    let ids = u32::try_from(4 * (MAX_PLACED + 1) + MAX_TOWNS as usize + MAX_NAMES + 2 * MAX_ROADS).map_or(u32::MAX, |made| made.saturating_add(rivers));
    ReadWriteSet { reads: Keys::whole_map(), writes, ids }
}

/// The map's dry land: its land regions without its painted water; with `near`, only the regions that
/// reach into it, so right only there.
pub(crate) fn dry_land(cancel: &CancelToken, map: &Map, near: Option<GridRect>, budget: &BooleanBudget) -> Result<MultiPolygon, ToolError> {
    let painted = |core: CoreKind| {
        map.layer(core).into_iter().flat_map(|c| c.nodes.iter().flat_map(|n| n.objects())).filter_map(|&id| match map.object(id).map(|o| o.payload()) {
            Some(Payload::Painted { kind: fantasymapcraft_doc::PaintedKind::Region, painted }) => Some(painted.outline.to_region()),
            _ => None,
        })
    };
    let mut land = MultiPolygon::empty();
    for (core, op) in [(CoreKind::WorldLand, BoolOp::Union), (CoreKind::WorldWater, BoolOp::Difference)] {
        for region in painted(core) {
            if near.is_some_and(|n| region.bounds().is_none_or(|b| !b.intersects(&n))) {
                continue;
            }
            if cancel.is_cancelled() {
                return Err(ToolError::Cancelled);
            }
            land = boolean(&land, &region, op, &map.meta().limits, budget).map_err(|e| failed(&e))?;
        }
    }
    Ok(land)
}

fn dress(tx: &mut Tx<'_>, authority: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<DressWorld>(params)?;
    let seed = match preview::seed_of(p.seed, p.stamp.as_ref())? {
        Some(s) => s,
        None => tx.transaction_seed()?,
    };
    if let Some(held) = &p.stamp {
        preview::keep(held, &stamp(tx.map()?, tx.packs(), tx.look().ok(), &p, seed)?)?;
    }
    let mut record = None;
    let mut replaced = Vec::new();
    if p.replace {
        let (n, made) =
            last(tx.map()?).ok_or_else(|| ToolError::Failed(Message::new("This map has no decoration to replace: decorate it first, without `replace`.")))?;
        record = Some(n);
        replaced = made.iter().map(|o| o.raw()).collect();
        if !replaced.is_empty() {
            crate::object::delete(tx, authority, &json!({ "ids": replaced }))?;
        }
    }
    let map = tx.map()?.clone();
    let land = dry_land(tx.cancel(), &map, None, &BooleanBudget::default())?;
    if land.is_empty() {
        return Err(ToolError::Failed(Message::new("This map has no land to decorate: paint or generate some first.")));
    }
    let (min, max) = (map.meta().extent.min(), map.meta().extent.max());
    let side = |a: i64, b: i64| Mu((b - a) as f64 / QUANTA_PER_MU as f64);
    let mut settings = p.settings(side(min.x, max.x), side(min.y, max.y), tx.look().ok());
    // Only read when settlements are asked for: none asked, the Places layer is not touched.
    if settings.towns > 0 {
        settings.settlement_widths = crate::dress_names::widths(&map, tx.packs())?;
    }
    let land = shifted(land, GridPoint::new(-min.x, -min.y), &map)?;
    // The roads' searches are charged to the command's work: a cancel stops them.
    let mut work = fantasymapcraft_derive::Work::new(fantasymapcraft_derive::Budget::default(), tx.cancel(), tx.progress());
    let mut stopped = None;
    let dressed = dress_land(&land, &settings, seed, &map.meta().limits, &fantasymapcraft_derive::InOrder, &mut |n| match work.spend(n) {
        Ok(()) => true,
        Err(e) => {
            stopped = Some(e);
            false
        }
    });
    let dress = match (dressed, stopped) {
        (Ok(dress), _) => dress,
        (Err(_), Some(fantasymapcraft_derive::DeriveError::Cancelled)) => return Err(ToolError::Cancelled),
        (Err(_), Some(e)) => return Err(ToolError::from_explain(&e)),
        (Err(e), None) => return Err(failed(&e)),
    };

    // Resolve forests against the new World defaults and tighten their former recipe too,
    // before measuring them: the spread bound counts the spacing actually used.
    let (_, forest_layer) = crate::scatter::target(&map, None, None, PayloadKind::FillArea)?;
    let forest = |area: &MultiPolygon, mut kind: Kind| -> Result<Kind, ToolError> {
        if area.is_empty() {
            return Ok(kind);
        }
        let fill = kind.fill(&MultiPolygon::empty(), Spread { size: 1.0, spacing: 1.0 });
        let (spacing, density) = crate::scatter::new_fill_spread(&map, forest_layer, tx.loaded(), &fill, seed)?;
        // These woods already stood closer than hand-filled woods. Tighten that recipe too:
        // a new default must never make decoration thinner than it was (D362).
        kind.spacing = spacing.min(kind.spacing * crate::scatter::WORLD_CROWNS);
        kind.density = density.max(kind.density);
        Ok(kind)
    };
    let areas = [
        ("mountains", &dress.mountains, settings.mountains, MOUNTAINS),
        ("hills", &dress.hills, settings.hills, HILLS),
        ("pines", &dress.pines, 0.0, forest(&dress.pines, PINES)?),
        ("broadleaves", &dress.broadleaves, 0.0, forest(&dress.broadleaves, BROADLEAVES)?),
    ];
    // Before anything is drawn: how much larger and farther apart than the map's own its symbols
    // must be to fit.
    let (_, layer) = crate::scatter::target(&map, None, None, PayloadKind::FillArea)?;
    let previous = [
        Measured::of(&dress.mountains, &MOUNTAINS),
        Measured::of(&dress.hills, &HILLS),
        Measured::of(&dress.pines, &PINES),
        Measured::of(&dress.broadleaves, &BROADLEAVES),
    ];
    let too_large = || {
        ToolError::Failed(Message::new(
            "This map is too large beside its symbols to decorate, even with its mountains, hills and forests as large and as far apart as they go: make the map's symbols larger first.",
        ))
    };
    let symbol_scale = map.effective_scale(layer, false);
    // Keep the old terrain recipe, including its budget enlargement. Only the forests may
    // grow farther to fit: their tighter defaults must not change mountains or hills (D362).
    let terrain = Spread::fitting(&previous, symbol_scale, None).ok_or_else(too_large)?;
    let measured: Vec<Measured> = areas.iter().map(|(_, area, _, kind)| Measured::of(area, kind)).collect();
    let spread = Spread::fitting(&measured, symbol_scale, Some(terrain.spacing)).ok_or_else(too_large)?;

    let mut notices: Vec<Message> = dress.notes();
    if settings.rivers == 0 && settings.towns == 0 && [settings.mountains, settings.hills, settings.forests].iter().all(|&s| s <= 0.0) {
        notices.push(Message::new("Nothing was asked for: no rivers, mountains, hills, forests or settlements, so none were drawn."));
    }
    notices.extend(terrain.notice(false));
    notices.extend(spread.notice(true));
    let rivers = lay_rivers(tx, &dress, min, seed, &mut notices)?;
    let mut outputs: Vec<ObjectId> = rivers.iter().copied().flatten().collect();
    // Before the fills, which keep off them.
    let roads = crate::dress_roads::lay_roads(tx, &dress, &land, min, seed, &mut notices)?;
    outputs.extend(roads.roads.iter().chain(&roads.junctions));
    let drawn = outputs.len();
    let (mut fills, mut placed) = (serde_json::Map::new(), 0);
    for (n, (key, area, asked, kind)) in areas.into_iter().enumerate() {
        if tx.cancel().is_cancelled() {
            return Err(ToolError::Cancelled);
        }
        if area.is_empty() {
            if asked > 0.0 {
                notices.push(Message::new(kind.no_room));
            }
            continue;
        }
        let fill_spread = if kind.slot.starts_with("tree.") { spread } else { terrain };
        let fill = kind.fill(&shifted(area.clone(), min, &map)?, fill_spread);
        let laid = crate::scatter::lay(tx, &fill, seed_for(seed, MAX_PLACED + n))?;
        fills.insert(key.to_owned(), json!({ "fill": laid.fill.raw(), "placed": laid.placed }));
        placed += laid.placed;
        // What one deletion removes, with the rivers, settlements and names, so a dressing can always be replaced.
        if placed > MAX_CLEARED - RESERVED {
            return Err(ToolError::Failed(
                Message::new("This decoration would place more than {max} symbols: ask for less of it, or make the map's symbols larger first.")
                    .with("max", (MAX_CLEARED - RESERVED).to_string()),
            ));
        }
        outputs.push(laid.fill);
        notices.extend(laid.notices);
    }
    if dress.pines.is_empty() && dress.broadleaves.is_empty() && settings.forests > 0.0 {
        notices.push(Message::new("The land has no room for forests."));
    }
    let towns = crate::dress_names::lay_towns(tx, &dress, min, seed, &mut notices)?;
    outputs.extend(towns.iter().flatten());
    let named = crate::dress_names::lay_names(tx, authority, &dress, min, &towns, &rivers, &mut notices)?;
    outputs.extend(&named.names);

    outputs.sort_unstable();
    let made = GenerationRecord {
        recipe: RefId::new(DRESS_RECIPE.id).map_err(|e| failed(&e))?,
        recipe_version: DRESS_RECIPE.version,
        seed,
        // By name, as records keep them.
        params: [
            ("forests", settings.forests),
            ("hills", settings.hills),
            ("mountains", settings.mountains),
            ("name_forms", names_params(settings.names)[2]),
            ("name_length", names_params(settings.names)[1]),
            ("names", names_params(settings.names)[0]),
            ("rivers", f64::from(settings.rivers)),
            ("roads", roads_param(settings.roads)),
            ("towns", f64::from(settings.towns)),
        ]
        .into_iter()
        .map(|(name, value)| Ok(RecipeParam { name: RefId::new(name).map_err(|e| failed(&e))?, value }))
        .collect::<Result<_, ToolError>>()?,
        packs: Vec::new(),
        outputs,
    };
    let mut records = tx.map()?.records().to_vec();
    match record.and_then(|n| records.get_mut(n)) {
        Some(slot) => *slot = made,
        None if made.outputs.is_empty() => {}
        None => records.push(made),
    }
    tx.apply(Patch::Records { records })?;
    tx.report_seed(seed)?;
    let ids: Vec<u64> = rivers.iter().flatten().map(|o| o.raw()).collect();
    let towns: Vec<u64> = towns.iter().flatten().map(|o| o.raw()).collect();
    let names: Vec<u64> = named.names.iter().map(|o| o.raw()).collect();
    let made = drawn + fills.len() + towns.len() + names.len();
    let junctions: Vec<u64> = roads.junctions.iter().map(|o| o.raw()).collect();
    let roads: Vec<u64> = roads.roads.iter().map(|o| o.raw()).collect();
    let mut outcome = Outcome::value(json!({
        "rivers": ids, "fills": fills, "placed": placed, "towns": towns, "names": names, "arranged": named.arranged,
        "roads": roads, "junctions": junctions, "crossings": dress.crossings,
        "replaced": replaced, "made": made, "enlarged": spread.size, "spread": spread.spacing,
    }));
    outcome.notices = notices;
    Ok(outcome)
}

/// What one deletion removes that a dressing keeps for its rivers, fills, settlements and names, so all it makes
/// can be deleted at once.
const RESERVED: usize = 2 * MAX_RIVERS as usize + 4 + MAX_TOWNS as usize + MAX_NAMES + 2 * MAX_ROADS;

// ---- rivers ------------------------------------------------------------------------------------

/// A river's lengths on a map 512 map units across; they follow the extent as `river.draw`'s do.
const AMPLITUDE: f64 = 2.25;
const WAVELENGTH: f64 = 17.5;
/// The mouth of a brook, and what the greatest river's adds to it.
const MOUTH: (f64, f64) = (1.6, 2.8);

/// Draws the rivers; `None` for one `lines` refuses (and for those that would join it), which
/// `notices` says.
fn lay_rivers(tx: &mut Tx<'_>, dress: &Dress, min: GridPoint, seed: Seed, notices: &mut Vec<Message>) -> Result<Vec<Option<ObjectId>>, ToolError> {
    let map = tx.map()?.clone();
    let core = CoreKind::WorldWater;
    let layer = target_layer(&map, core, None)?;
    let bank = crate::river::new_bank(tx);
    let mut laid: Vec<Option<(ObjectId, fantasymapcraft_lines::River)>> = Vec::new();
    for (n, river) in dress.rivers.iter().enumerate() {
        if tx.cancel().is_cancelled() {
            return Err(ToolError::Cancelled);
        }
        let joins = match river.joins.map(|j| laid.get(j)) {
            None => None,
            Some(Some(Some((id, drawn)))) => Some((*id, drawn)),
            Some(_) => {
                laid.push(None);
                continue;
            }
        };
        let Ok((line, drawn)) = course(&map, river, min, joins, (seed_for(seed, n), bank)) else {
            laid.push(None);
            continue;
        };
        let id = tx.allocate()?;
        tx.apply(Patch::ObjectInsert { core, layer: Some(layer), id, content: ObjectContent::new("River", Payload::Line(line)) })?;
        laid.push(Some((id, drawn)));
    }
    let refused = laid.iter().filter(|r| r.is_none()).count();
    if refused > 0 {
        notices.push(Message::plural(
            "{n} river was left out: its course, or that of the river it joins, turns too sharply to draw.",
            "{n} rivers were left out: their courses, or those of the rivers they join, turn too sharply to draw.",
            refused as u64,
        ));
    }
    Ok(laid.into_iter().map(|r| r.map(|(id, _)| id)).collect())
}

/// `river` as a line on the map, and as `lines` draws it; its mouth on the river it joins, its banks `bank` wide.
fn course(
    map: &Map,
    river: &River,
    min: GridPoint,
    joins: Option<(ObjectId, &fantasymapcraft_lines::River)>,
    (seed, bank): (Seed, Option<f64>),
) -> Result<(Line, fantasymapcraft_lines::River), ToolError> {
    let k = line_scale(map);
    let mut steps: Vec<GridPoint> = river.steps.iter().map(|p| GridPoint::new(p.x + min.x, p.y + min.y)).collect();
    // Water to width: a river four times as great is twice as wide.
    let mut mouth_width = k * (MOUTH.0 + MOUTH.1 * river.size.sqrt());
    let mut end = steps.first().map_or(LineEnd::Free, |&p| detect(map, p));
    if let (Some((id, stem)), Some(first)) = (joins, steps.first_mut()) {
        let off = |p: &GridPoint| (i128::from(p.x - first.x)).pow(2) + (i128::from(p.y - first.y)).pow(2);
        if let Some((at, half)) = stem.centreline.iter().zip(&stem.half_widths).min_by_key(|(p, _)| off(p)) {
            mouth_width = mouth_width.min(2.0 * half.0 as f64 / QUANTA_PER_MU as f64).max(0.25 * k);
            *first = *at;
        }
        end = LineEnd::Joins(id);
    }
    let preset = RiverPreset {
        amplitude_mu: AMPLITUDE * k,
        wavelength_mu: WAVELENGTH * k,
        mouth_width_mu: mouth_width,
        taper: 0.45,
        jaggedness: 0.3,
        irregularity: NATURAL_IRREGULARITY,
        bank_mu: bank,
    };
    let shape = LineShape::River { preset, mouth: LineSide::First, recipe_version: RECIPE_VERSION };
    let line = crate::line::checked(map, Line { shape, steps, seed, ends: [end, LineEnd::Free], junctions: Vec::new(), houses: None, bridges: None })?;
    let drawn = crate::line::drawn_river(map, &line)?;
    Ok((line, drawn))
}

// ---- areas -------------------------------------------------------------------------------------

/// How one kind of area is filled.
struct Kind {
    name: &'static str,
    slot: &'static str,
    size: [f64; 2],
    spacing: f64,
    density: f64,
    edge_falloff: f64,
    no_room: &'static str,
}

const MOUNTAINS: Kind = Kind {
    name: "Mountains",
    slot: "terrain.mountain",
    size: [0.62, 1.0],
    spacing: 0.72,
    density: 1.0,
    edge_falloff: 0.3,
    no_room: "The land has no room for mountains.",
};
const HILLS: Kind = Kind {
    name: "Hills",
    slot: "terrain.hill",
    size: [0.55, 0.75],
    spacing: 0.75,
    density: 0.7,
    edge_falloff: 0.0,
    no_room: "The land has no room for hills.",
};
const PINES: Kind = Kind { name: "Pine forest", slot: "tree.conifer", size: [0.42, 0.6], spacing: 0.36, density: 0.97, edge_falloff: 0.25, no_room: "" };
const BROADLEAVES: Kind = Kind { name: "Forest", slot: "tree.broadleaf", ..PINES };

impl Kind {
    /// `scatter.fill`'s parameters for `area`, its symbols' size and spacing times `spread`'s;
    /// on a world map those keep symbols on land and off water and roads when nothing else is said.
    fn fill(&self, area: &MultiPolygon, spread: Spread) -> FillScatter {
        let mu = |p: &GridPoint| {
            let (x, y) = p.to_mu();
            [x.0, y.0]
        };
        FillScatter {
            polygon: Some(area.rings().map(|r| r.points().iter().map(mu).collect()).collect()),
            mix: vec![MixParam { slot: Some(self.slot.to_owned()), item: None, pack: None, weight: None, colours: Default::default(), colour: None }],
            spacing: Some(self.spacing * spread.spacing),
            density: Some(self.density),
            size: Some(self.size.map(|s| s * spread.size)),
            edge_falloff: Some(self.edge_falloff),
            name: Some(self.name.to_owned()),
            // Its towns and names are laid around them, and what was dressed before is dressed so again.
            places: Some(false),
            ..FillScatter::default()
        }
    }
}

/// What bounds the symbols one area's fill places: its bounding box's sides, its area and its
/// rim, in quanta, with its kind's spacing and largest size.
struct Measured {
    sides: (f64, f64),
    area: f64,
    rim: f64,
    rings: f64,
    spacing: f64,
    size: f64,
    forest: bool,
}

impl Measured {
    fn of(area: &MultiPolygon, kind: &Kind) -> Self {
        let sides = area.bounds().map_or((0.0, 0.0), |b| ((b.max().x - b.min().x) as f64, (b.max().y - b.min().y) as f64));
        let rim = area
            .rings()
            .flat_map(Ring::edges)
            .map(|(a, b)| {
                let (x, y) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
                (x * x + y * y).sqrt()
            })
            .sum();
        let area_q = if area.is_empty() { 0.0 } else { area.twice_area() as f64 / 2.0 };
        Self { sides, area: area_q, rim, rings: area.rings().count() as f64, spacing: kind.spacing, size: kind.size[1], forest: kind.slot.starts_with("tree.") }
    }
}

/// How many times larger than the map's own and how many times farther apart a dressing's symbols
/// are drawn: 1 and 1 when they fit at the map's own size.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Spread {
    size: f64,
    spacing: f64,
}

impl Spread {
    /// The least spread, from 1 up, for which each area's fill keeps its grid within `scatter`'s
    /// cells and all of them together place no more than one deletion removes ([`MAX_CLEARED`], less [`RESERVED`]),
    /// so the dressing can always be replaced: symbols larger and farther apart alike until the
    /// largest of them reaches the largest size a symbol takes, then only farther apart. `symbol`
    /// is the map's symbol size where the fills go. `None` past the widest spacing a fill takes.
    ///
    /// The symbols are counted from above: no two of a fill stand closer than its spacing, so they
    /// are at most as many as discs of that spacing packed as closely as discs pack (2/√3 to a
    /// spacing's square) over the area and half a spacing round its rim. With `terrain` given,
    /// its mountain and hill contribution stays fixed while only the forests grow to fit.
    fn fitting(areas: &[Measured], symbol: f64, terrain: Option<f64>) -> Option<Self> {
        let cells = crate::scatter::budget().max_cells.min(fantasymapcraft_scatter::MAX_CELLS) as f64;
        let quanta = symbol * QUANTA_PER_MU as f64;
        let fits = |spread: f64| {
            let mut most = 0.0;
            for a in areas.iter().filter(|a| a.area > 0.0) {
                let factor = if a.forest { spread } else { terrain.unwrap_or(spread) };
                let s = a.spacing * factor * quanta;
                if (a.sides.0 / s + 2.0) * (a.sides.1 / s + 2.0) > cells {
                    return false;
                }
                most += 2.0 / 3f64.sqrt() * (a.area + a.rim * s / 2.0) / (s * s) + a.rings;
            }
            most <= (MAX_CLEARED - RESERVED) as f64
        };
        let widest = areas.iter().filter(|a| terrain.is_none() || a.forest).map(|a| MAX_SPACING_MU / (a.spacing * symbol)).fold(f64::INFINITY, f64::min);
        let largest = areas.iter().map(|a| f64::from(MAX_SCALE) / f64::from(SCALE_ONE) / a.size).fold(f64::INFINITY, f64::min).max(1.0);
        // In quarters to 4, then a quarter more each step: a few dozen steps to the widest.
        let mut spread = 1.0;
        while !fits(spread) {
            spread = if spread < 4.0 { spread + 0.25 } else { spread * 1.25 };
            if spread > widest {
                return None;
            }
        }
        Some(Self { size: spread.min(largest), spacing: spread })
    }

    /// What the person is told when the symbols are not drawn at the map's own size.
    fn notice(self, forest: bool) -> Option<Message> {
        let max = (MAX_CLEARED - RESERVED).to_string();
        if self.spacing > self.size {
            Some(
                Message::new(if forest {
                    "This map is large beside its symbols, so its forests were drawn {size} times as large and {spacing} times as far apart, to stay within {max} symbols: make the map's symbols larger for a fuller decoration."
                } else {
                    "This map is large beside its symbols, so its mountains and hills were drawn {size} times as large and {spacing} times as far apart, to stay within {max} symbols: make the map's symbols larger for a fuller decoration."
                })
                .with("size", Arg::Literal(times(self.size)))
                .with("spacing", Arg::Literal(times(self.spacing)))
                .with("max", max),
            )
        } else {
            (self.size > 1.0).then(|| {
                Message::new(if forest {
                    "This map's symbols are small for its size, so its forests were drawn {times} times as large and as far apart, to stay within {max} symbols."
                } else {
                    "This map's symbols are small for its size, so its mountains and hills were drawn {times} times as large and as far apart, to stay within {max} symbols."
                })
                    .with("times", Arg::Literal(times(self.size)))
                    .with("max", max)
            })
        }
    }
}

/// A factor as said: two decimals at most.
fn times(f: f64) -> String {
    let s = format!("{f:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}
