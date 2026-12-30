//! The map's look (R4 K2; themes design §1.5 to §1.8): `look.list` says which looks the loaded
//! packs have for the open map, `look.apply` draws the map in one of them. `look.colours` lists the
//! colours the map is drawn in and `look.recolour` gives the map its own colour for one of them
//! (#787), which everything drawn in it follows: the land, every symbol's ground, every swatch.
//!
//! **What a look changes.** `look.apply` stores which look the map has ([`fantasymapcraft_doc::MapLook`],
//! every group) and lists its pack with the map (exact version and content), in one undo step.
//! Nothing else is stored: no object, outline, name or paper changes. Colours, text styles, the
//! coast's lines and the art of symbols placed by slot follow from the look when the map is drawn.
//! A symbol picked by hand stays the one picked, an object's own colours stay its own, and the
//! paper stays, and so do the map's own colours ([`fantasymapcraft_doc::LookOverrides`]), which lie
//! over any look; the answer counts them, so they are no surprise.
//!
//! **Which version.** A pack the map already lists is used in the listed version while that is loaded; otherwise, and
//! for a pack new to the map, in the newest loaded, which is what the map is drawn from then too. Applying a look lists
//! the version it was taken from, so the map no longer names one that is not there: said, and undone with the look.
//! Symbols picked by hand name their own version, which stays.
//!
//! Not here yet: applying a look to some groups only, and resetting own colours with it.

use std::collections::BTreeSet;
use std::sync::Arc;

use fantasymapcraft_base::{Arg, Message};
use fantasymapcraft_doc::{Decoration, Frame, LookOverrides, Map, MapKind, MapLook, PackItemRef, PackRef, Payload, RefId, SymbolChoice};
use fantasymapcraft_engine::tool::{Area, Effects, ModeSet, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use fantasymapcraft_engine::{Authority, Keys, Loaded, ReadWriteSet, ToolError, Tx};
use fantasymapcraft_format::Patch;
use fantasymapcraft_pack::{Colour, ItemId, Look, Mode, Pack, Role, SlotId};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::symbol::{item_ref, listed_ref, mode_of};

pub const SPECS: &[ToolSpec] = &[
    ToolSpec {
        id: "look.apply",
        title: "Look",
        summary: "Draws the map in a look of a loaded pack (look.list names them), in one undo step: its colours, its names' styles, its coast lines and its art for symbols placed by kind. Nothing else changes: symbols picked by hand, objects' own colours, sizes, names and the paper stay, and `pinned` and `own_colours` count the first two. Colours the map has of its own (look.recolour) stay over the new look too: `map_colours` names them. `other_slots` lists the kinds of symbol on the map that the look's pack has no art for: they are drawn from another loaded pack. `version` is the pack's version the map names from then on: where the one it named is not loaded, the newest that is, and a notice says so.",
        beginner: "Change how the whole map looks, in one step.",
        area: Area::Look,
        modes: ModeSet::ALL,
        effects: Effects::EDITS,
        params: Params::of::<ApplyLook>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: apply_deps,
        run: apply,
    },
    ToolSpec {
        id: "look.colours",
        title: "The map's colours",
        summary: "Lists the colours the map is drawn in, each by the role look.recolour takes (`ground` is the land, `sea`, `ink`, `forest`, `realm_1`): its `colour` now and the look's, and whether it is the map's `own`.",
        beginner: "See the colours this map is drawn in.",
        area: Area::Look,
        modes: ModeSet::ALL,
        effects: Effects::READ_ONLY,
        params: Params::of::<ListColours>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: ReadWriteSet::reads_map,
        run: colours,
    },
    ToolSpec {
        id: "look.recolour",
        title: "Change a map colour",
        summary: "Gives the map its own colour for one role of its look, in one undo step: everything drawn in it changes, the land and the ground of its symbols for `ground`, every outline and name for `ink`. With `reset` the look's colour comes back, for `role` or, without one, for every role. Stored with the map and kept under another look. Symbols with a colour of their own keep it. `look.colours` lists the roles; all but `shade` and a Battle map's `grid` and `shadow` are opaque. Not followed yet: a look's shallows along the coast keep the look's own tint. Names a colour makes hard to read are said by the drawing's notice (low contrast), not in this answer. The editor's Palette sheet is on World and City maps' Paper tab; a Battle map's colours are changed by this command only.",
        beginner: "Change the colour of the land, the sea or the ink everywhere at once.",
        area: Area::Look,
        modes: ModeSet::ALL,
        effects: Effects::EDITS,
        params: Params::of::<Recolour>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: apply_deps,
        run: recolour,
    },
    ToolSpec {
        id: "look.outline",
        title: "Outline of names",
        summary: "Gives every name in one text style another outline (the halo of ground colour round its letters) than the look does, in one undo step: thin, wide, none, or a width in ems, and in `colour` if one is given; `style` takes the look's again. Stored with the map and kept under another look. A name with an outline of its own (label.restyle's `halo`) keeps it, unless it is one of `follow`; the answer says how many names look otherwise now (`names`) and how many keep their own (`own`). look.text_styles lists the styles.",
        beginner: "Make the outline of all names of one kind lighter or heavier.",
        area: Area::Look,
        modes: ModeSet::ALL,
        effects: Effects::EDITS,
        params: Params::of::<Outline>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: outline_deps,
        run: outline,
    },
    ToolSpec {
        id: "look.list",
        title: "Looks",
        summary: "Lists the looks the loaded packs have for this kind of map, by pack and id, as look.apply takes them, and says which the map is drawn in now (`current`); `missing` names the map's own look when no loaded pack has it. Each pack is listed in the version look.apply would use: the one the map names when it is loaded, else the newest. `drawings` says in a sentence what our looks' drawings are like, and `lettering` what places' names are written in: the font, whether all in capitals, and the room between letters in ems.",
        beginner: "See which looks the map can be drawn in.",
        area: Area::Look,
        modes: ModeSet::ALL,
        effects: Effects::READ_ONLY,
        params: Params::of::<ListLooks>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: ReadWriteSet::reads_map,
        run: list,
    },
    ToolSpec {
        id: "look.text_styles",
        title: "Text styles",
        summary: "Lists the text styles a name or note may take on this map, by id (`label.add`'s and `label.restyle`'s `style`) and name, in the order label.add looks them up: the look's own first, then each loaded pack's for this kind of map. The editor's Label tool uses the first. Each says its font, whether it writes all in capitals, the room between its letters in ems, and its size in map units before the map's own scale.",
        beginner: "See which text styles names can be written in.",
        area: Area::Look,
        // As `label.add` and `label.restyle`, which take them.
        modes: ModeSet::ALL,
        effects: Effects::READ_ONLY,
        params: Params::of::<ListTextStyles>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: ReadWriteSet::reads_map,
        run: text_styles,
    },
];

/// `look.apply`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ApplyLook {
    /// The pack that has the look, such as `world-parchment`.
    pub pack: String,
    /// The look's id in that pack, such as `parchment`.
    pub look: String,
}

impl ParamType for ApplyLook {
    fn check(&self) -> Result<(), ToolError> {
        RefId::new(self.pack.as_str()).map_err(|e| ToolError::from_explain(&e))?;
        ItemId::new(self.look.as_str()).map_err(|_| fantasymapcraft_engine::invalid!("look", "is not a look's id"))?;
        Ok(())
    }
}

/// `look.colours`' parameters: none.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListColours {}

impl ParamType for ListColours {
    fn check(&self) -> Result<(), ToolError> {
        Ok(())
    }
}

/// `look.recolour`'s parameters: a role with its colour, or `reset`.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Recolour {
    /// The colour role, such as `ground`, `sea` or `ink`. Left out only with `reset`, which then
    /// resets every role.
    #[serde(default)]
    pub role: Option<String>,
    /// The map's own colour for it, `#rrggbb` (`#rrggbbaa` for `shade`, `grid` and `shadow`). Give this or `reset`.
    #[serde(default)]
    pub colour: Option<String>,
    /// Back to the look's colour.
    #[serde(default)]
    pub reset: bool,
}

/// `look.outline`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Outline {
    /// The text style whose names it is for, such as `names.water`.
    pub style: String,
    /// How wide the outline is: "thin", "wide", "none", "style" for the look's, or in ems, 0.005 to 0.5; as it is when left out.
    #[serde(default)]
    pub halo: Option<crate::label::Halo>,
    /// Its colour, `#rrggbb`, or "style" for the look's; as it is when left out.
    #[serde(default)]
    pub colour: Option<String>,
    /// Names of that style (at most 1024) that give up an outline of their own and follow the map's from now on.
    #[serde(default)]
    pub follow: Vec<u64>,
}

impl ParamType for Outline {
    fn check(&self) -> Result<(), ToolError> {
        if !self.follow.is_empty() {
            crate::object::ids(&self.follow, false)?;
        }
        crate::label::own_colour("colour", self.colour.as_deref())?;
        match (self.halo, &self.colour) {
            (None, None) => Err(fantasymapcraft_engine::invalid!("halo", "or `colour` must be given")),
            (halo, _) => halo.map_or(Ok(()), crate::label::Halo::check),
        }
    }
}

impl Recolour {
    fn parsed(&self) -> Result<(Option<Role>, Option<Colour>), ToolError> {
        let role = self
            .role
            .as_deref()
            .map(Role::parse)
            .transpose()
            .map_err(|_| fantasymapcraft_engine::invalid!("role", "is not a colour role (look.colours lists them)"))?;
        let colour =
            self.colour.as_deref().map(Colour::parse).transpose().map_err(|_| fantasymapcraft_engine::invalid!("colour", "must be #rrggbb or #rrggbbaa"))?;
        match (colour, self.reset) {
            (Some(_), true) => Err(fantasymapcraft_engine::invalid!("colour", "and `reset` cannot both be given")),
            (None, false) => Err(fantasymapcraft_engine::invalid!("colour", "or `reset` must be given")),
            (Some(_), false) if role.is_none() => Err(fantasymapcraft_engine::invalid!("role", "must be given with `colour`")),
            (Some(c), false) if c.0[3] != u8::MAX && !role.is_some_and(Role::may_be_translucent) => {
                Err(fantasymapcraft_engine::invalid!("colour", "must be opaque: only `shade`, and a battle map's `grid` and `shadow`, can be see-through"))
            }
            _ => Ok((role, colour)),
        }
    }
}

impl ParamType for Recolour {
    fn check(&self) -> Result<(), ToolError> {
        self.parsed().map(drop)
    }
}

/// `look.list`'s parameters: none.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListLooks {}

impl ParamType for ListLooks {
    fn check(&self) -> Result<(), ToolError> {
        Ok(())
    }
}

/// `look.text_styles`' parameters: none.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListTextStyles {}

impl ParamType for ListTextStyles {
    fn check(&self) -> Result<(), ToolError> {
        Ok(())
    }
}

/// The pack `id` as a map that lists `listed` uses it: the version listed, or the newest loaded where that one is not
/// loaded or the map lists none. It is what the map is drawn from already ([`fantasymapcraft_derive::map_look`]).
fn pack_for<'p>(listed: &[PackRef], packs: Loaded<'p>, id: &str) -> Result<&'p Pack, ToolError> {
    packs.choose(listed, id).map(Arc::as_ref).ok_or(fantasymapcraft_engine::invalid!("pack", "is not loaded in this session"))
}

/// A loaded look the map can be drawn in.
#[derive(Clone, Debug)]
pub struct Offered<'p> {
    pub pack: &'p Pack,
    pub look: &'p Look,
    /// The map is drawn in it now.
    pub current: bool,
}

/// The looks `look.apply` takes for `map`, drawn in `now`: by pack in the order loaded, then by id.
pub fn offered<'p>(map: &Map, packs: &'p [Arc<Pack>], now: Option<&Look>) -> Vec<Offered<'p>> {
    offered_among(map, Loaded::all(packs), now)
}

/// [`offered`], of the packs that are offered; the look the map is in is always one.
pub fn offered_among<'p>(map: &Map, packs: Loaded<'p>, now: Option<&Look>) -> Vec<Offered<'p>> {
    offered_to(map.packs(), mode_of(map.kind()), packs, now)
}

/// The looks `look.apply` takes for a new map of `kind`, as [`offered`]; `now` is the look it would be drawn in.
pub fn offered_new<'p>(kind: MapKind, packs: &'p [Arc<Pack>], now: Option<&Look>) -> Vec<Offered<'p>> {
    offered_new_among(kind, Loaded::all(packs), now)
}

/// [`offered_new`], of the packs that are offered.
pub fn offered_new_among<'p>(kind: MapKind, packs: Loaded<'p>, now: Option<&Look>) -> Vec<Offered<'p>> {
    offered_to(&[], mode_of(kind), packs, now)
}

fn offered_to<'p>(listed: &[PackRef], mode: Mode, packs: Loaded<'p>, now: Option<&Look>) -> Vec<Offered<'p>> {
    let mut seen = BTreeSet::new();
    let ids = packs.packs.iter().map(|p| p.manifest().id.as_str()).filter(|id| seen.insert(*id));
    let looks = ids.filter_map(|id| pack_for(listed, packs, id).ok()).flat_map(|pack| pack.looks().map(move |look| (pack, look)));
    looks
        .filter(|(_, look)| look.mode == mode)
        .map(|(pack, look)| Offered { pack, look, current: now == Some(look) })
        .filter(|o| o.current || packs.not_offered.offers(o.pack))
        .collect()
}

fn list(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    parse_params::<ListLooks>(params)?;
    let looks: Vec<Value> = offered_among(tx.map()?, tx.loaded(), tx.look().ok())
        .into_iter()
        .map(|o| {
            let m = o.pack.manifest();
            let mut said =
                json!({ "pack": m.id.as_str(), "version": m.version, "look": o.look.id.as_str(), "name": o.look.name, "pack_name": m.name, "current": o.current });
            if let Some(drawings) = drawings(m.id.as_str(), o.look.id.as_str()) {
                said["drawings"] = json!(drawings.english());
            }
            let pack: Vec<Arc<Pack>> = tx.packs().iter().filter(|p| std::ptr::eq(p.as_ref(), o.pack)).cloned().collect();
            if let Some(id) = crate::label::styles(o.look, &pack).first()
                && let Some(lettering) = lettering(o.look, &pack, id)
            {
                said["lettering"] = lettering;
            }
            said
        })
        .collect();
    let mut answer = json!({ "looks": looks });
    // A map whose look is not the one drawn: said, or `current` would read as its own.
    let map = tx.map()?;
    if let Some(named) = map.look().uniform_look()
        && fantasymapcraft_derive::map_look(map, tx.packs()).is_none()
    {
        answer["missing"] = json!({ "pack": named.pack.as_str(), "look": named.id.as_str() });
    }
    Ok(Outcome::value(answer))
}

/// What the text style `id` of `look` writes like: its font (the first of its list; the others stand in for letters it has not), and how.
fn lettering(look: &Look, packs: &[Arc<Pack>], id: &str) -> Option<Value> {
    let style = crate::label::text_style_of(look, packs, &ItemId::new(id).ok()?)?;
    Some(json!({
        "font": style.fonts.first().map(|f| f.family.as_str()),
        "capitals": style.case == fantasymapcraft_pack::TextCase::Upper,
        "letter_spacing": style.spacing / style.size,
        "size": style.size,
    }))
}

/// What the drawings of our own packs' looks are like; `None` for any other pack's.
fn drawings(pack: &str, look: &str) -> Option<Message> {
    Some(match (pack, look) {
        ("world-parchment", "parchment") => {
            Message::new("Fine dark ink on tan parchment, coloured: ochre mountains with a hatched shaded side, green trees, towns and castles with red roofs.")
        }
        ("world-pencil", "graphite") => {
            Message::new("Thin pencil lines on pale paper, uncoloured: mountains, trees and towns in grey, their shaded sides hatched and washed in grey.")
        }
        ("world-pencil", "ink") => Message::new(
            "Thin black pen lines on near-white paper, uncoloured: mountains, trees and towns in outline, their shaded sides in dots and hatching.",
        ),
        ("world-marker", "black") => Message::new(
            "Thick black strokes of a felt pen on white, uncoloured and very simple: peaks and hills of one or two strokes with a flat grey shade, trees as small outlines.",
        ),
        ("city-market-town", "market-town") => {
            Message::new("A town seen from straight above, in colour: red, tan and slate roofs with short shadows on green ground, small green trees.")
        }
        ("battle-stone-and-timber", "stone-and-timber") => {
            Message::new("Rooms seen from straight above, in colour: brown wooden furniture and grey stone with bold dark outlines and soft shadows.")
        }
        _ => return None,
    })
}

fn text_styles(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    parse_params::<ListTextStyles>(params)?;
    let look = tx.look()?;
    let packs = fantasymapcraft_derive::map_text_packs(tx.map()?, tx.packs(), Some(look));
    let styles: Vec<Value> = crate::label::styles(look, &packs)
        .iter()
        .map(|id| {
            let mut said = lettering(look, &packs, id).unwrap_or_else(|| json!({}));
            said["id"] = json!(id);
            said["name"] = json!(crate::label::style_name(id));
            said
        })
        .collect();
    Ok(Outcome::value(json!({ "styles": styles })))
}

fn colours(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    parse_params::<ListColours>(params)?;
    let list: Vec<Value> = fantasymapcraft_derive::map_colours(tx.packs(), tx.look()?, &tx.map()?.look().overrides)
        .iter()
        .map(|c| json!({ "role": c.role.as_str(), "colour": c.shown(), "look": c.look, "own": c.own.is_some() }))
        .collect();
    Ok(Outcome::value(json!({ "colours": list })))
}

fn recolour(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let (role, colour) = parse_params::<Recolour>(params)?.parsed()?;
    let map = tx.map()?;
    let own = &map.look().overrides;
    let key = role.map(|r| RefId::new(r.as_str())).transpose().map_err(|_| fantasymapcraft_engine::invalid!("role", "cannot be stored in a map"))?;
    let new = match (role.zip(key), colour) {
        (Some((role, key)), Some(colour)) => {
            let known = fantasymapcraft_derive::map_colours(tx.packs(), tx.look()?, own);
            if !known.iter().any(|c| c.role == role) {
                let roles = known.iter().map(|c| c.role.as_str()).collect::<Vec<_>>().join(", ");
                return Err(ToolError::Failed(
                    Message::new("This map is not drawn in a {role} colour; its colours are: {roles}.")
                        .with("role", Arg::Literal(role.as_str().to_owned()))
                        .with("roles", Arg::Literal(roles)),
                ));
            }
            own.with_colour(key, colour.0).map_err(|e| ToolError::from_explain(&e))?
        }
        (Some((_, key)), None) => own.without_colour(&key),
        (None, _) => LookOverrides { colours: Vec::new(), ..own.clone() },
    };
    let changed = new != *own;
    if changed {
        let look = MapLook { overrides: new, ..map.look().clone() };
        let packs = map.packs().to_vec();
        tx.apply(Patch::Look { look, packs })?;
    }
    Ok(Outcome::value(json!({ "role": role.map(Role::as_str), "colour": colour, "changed": changed })))
}

fn outline(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<Outline>(params)?;
    let style = crate::label::style(tx, &p.style)?;
    let map = tx.map()?;
    let own = &map.look().overrides;
    let width = p.halo.map_or_else(|| own.outline(&style).map(|w| (w * 1000.0).round() as u16), crate::label::Halo::thousandths);
    let colour = crate::label::own_colour("colour", p.colour.as_deref())?.unwrap_or_else(|| own.outline_colour(&style));
    let new = own.with_outline(&style, width, colour).map_err(|e| ToolError::from_explain(&e))?;
    let width = new.outline(&style);
    let look = (new != *own).then(|| (MapLook { overrides: new, ..map.look().clone() }, map.packs().to_vec()));
    // Those that give up an outline of their own, then every name of the style by whether it has one.
    let mut following = BTreeSet::new();
    for raw in p.follow {
        let id = crate::object::id(raw)?;
        let label = match map.object(id).map(|o| o.payload()) {
            Some(Payload::Label(l)) if l.style == style => l,
            _ => return Err(fantasymapcraft_engine::invalid!("follow", "must be names of that text style")),
        };
        if crate::label::has_own_outline(&label.overrides) {
            following.insert(raw);
        }
    }
    let (mut names, mut kept) = (following.len(), 0);
    for object in map.objects().iter() {
        let Payload::Label(l) = object.payload() else { continue };
        if l.style != style || following.contains(&object.id().raw()) {
            continue;
        }
        if crate::label::has_own_outline(&l.overrides) {
            kept += 1;
        } else {
            names += usize::from(look.is_some());
        }
    }
    let changed = look.is_some() || !following.is_empty();
    if let Some((look, packs)) = look {
        tx.apply(Patch::Look { look, packs })?;
    }
    for raw in following {
        crate::label::follow_style(tx, raw)?;
    }
    Ok(Outcome::value(json!({ "style": style.as_str(), "width": width, "colour": colour.map(Colour), "changed": changed, "names": names, "own": kept })))
}

/// As [`apply_deps`], and the names that give up their own outline.
fn outline_deps(p: &Value, _: Option<&Map>) -> ReadWriteSet {
    let names = parse_params::<Outline>(p).map_or(0, |p| u32::try_from(p.follow.len()).unwrap_or(u32::MAX));
    ReadWriteSet::edits(Keys::whole_map(), names)
}

/// Writes the whole map: every object may be drawn another way.
fn apply_deps(_: &Value, _: Option<&Map>) -> ReadWriteSet {
    ReadWriteSet::edits(Keys::whole_map(), 0)
}

/// Said when a map comes to name the package called `name` as `now`, where it named `was`, which is not loaded.
pub(crate) fn names_another(was: &PackRef, now: &PackRef, name: String) -> Message {
    let text = if was.version == now.version {
        "This map was made with another copy of the package {pack}, which is not loaded: it names the loaded one now."
    } else {
        "This map was made with version {was} of the package {pack}, which is not loaded: it names version {now} now."
    };
    let message = Message::new(text).with("pack", Arg::Literal(name));
    if was.version == now.version { message } else { message.with("was", Arg::Int(was.version.into())).with("now", Arg::Int(now.version.into())) }
}

fn apply(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<ApplyLook>(params)?;
    let map = tx.map()?;
    let pack = pack_for(map.packs(), tx.loaded(), &p.pack)?;
    let id = ItemId::new(p.look.as_str()).map_err(|_| fantasymapcraft_engine::invalid!("look", "is not a look's id"))?;
    let look = pack.look(&id).ok_or(fantasymapcraft_engine::invalid!("look", "is not a look of that pack"))?;
    if look.mode != mode_of(map.kind()) {
        return Err(fantasymapcraft_engine::invalid!("look", "is for another kind of map"));
    }
    let (name, pack_name) = (look.name.clone(), pack.manifest().name.clone());
    let uses = uses(tx, map, pack, look)?;
    let reference = listed_ref(pack)?;
    let item = PackItemRef { pack: reference.id.clone(), id: item_ref(&id)? };
    let mut packs = map.packs().to_vec();
    let mut before = None;
    match packs.binary_search_by(|r| r.id.cmp(&reference.id)) {
        Err(at) => packs.insert(at, reference.clone()),
        // The version the look is taken from, where the one listed is not loaded.
        Ok(at) => before = packs.get_mut(at).map(|listed| std::mem::replace(listed, reference.clone())).filter(|was| *was != reference),
    }
    let mut list = |reference: PackRef| {
        if let Err(at) = packs.binary_search_by(|r| r.id.cmp(&reference.id)) {
            packs.insert(at, reference);
        }
    };
    // What the look's own pack has not comes from the packs the map names; a map from before it named any is given them.
    let mut filled_from = map.look().filled_from.clone();
    if filled_from.is_empty() {
        for id in crate::packs::filled_from_before(map.kind()) {
            if let Ok(pack) = pack_for(map.packs(), tx.loaded(), id) {
                let reference = listed_ref(pack)?;
                filled_from.push(reference.id.clone());
                list(reference);
            }
        }
    }
    // A map with nothing on it yet is as a new one in this look: what the look's own pack has not comes first from the pack it says.
    let by = pack.about().and_then(|about| about.filled_by.get(&id)).filter(|_| map.objects().iter().next().is_none());
    if let Some(pack) = by.and_then(|by| pack_for(map.packs(), tx.loaded(), by.as_str()).ok()) {
        let reference = listed_ref(pack)?;
        filled_from.retain(|f| *f != reference.id);
        filled_from.insert(0, reference.id.clone());
        filled_from.truncate(usize::try_from(fantasymapcraft_doc::look::MAX_FILLED_FROM).unwrap_or(usize::MAX));
        list(reference);
    }
    let new = MapLook { overrides: map.look().overrides.clone(), filled_from, ..fantasymapcraft_derive::look_given(item, pack, mode_of(map.kind())) };
    let own: Vec<String> = new.overrides.colours.iter().map(|c| c.role.as_str().to_owned()).collect();
    let changed = *map.look() != new || map.packs() != packs.as_slice();
    if changed {
        tx.apply(Patch::Look { look: new, packs })?;
    }
    let mut outcome = Outcome::value(json!({
        "pack": reference.id.as_str(), "version": reference.version, "look": p.look, "name": name, "changed": changed,
        "pinned": uses.pinned, "own_colours": uses.own_colours, "map_colours": own, "other_slots": uses.other_slots,
    }));
    outcome.notices.extend(before.map(|was| names_another(&was, &reference, pack_name)));
    if !uses.other_slots.is_empty() {
        // Two kinds with one name are one to a reader.
        let mut kinds: Vec<String> = Vec::new();
        for kind in uses.other_slots.iter().map(|s| crate::object::slot_label(s.as_str())) {
            if !kinds.contains(&kind) {
                kinds.push(kind);
            }
        }
        let kinds = kinds.join(", ");
        outcome.notices.push(
            Message::new("{look} has no art of its own for {kinds}: they are drawn from another package.")
                .with("look", Arg::Literal(name))
                .with("kinds", Arg::Literal(kinds)),
        );
    }
    Ok(outcome)
}

/// What on a map a look does not change, or has no art for.
#[derive(Default)]
struct Uses {
    /// Symbols picked by hand.
    pinned: u64,
    /// Objects with colours of their own.
    own_colours: u64,
    /// The slots shown on the map that the look's pack has no symbol for, in byte order.
    other_slots: BTreeSet<RefId>,
}

fn uses(tx: &Tx<'_>, map: &Map, pack: &Pack, look: &Look) -> Result<Uses, ToolError> {
    let mode = mode_of(map.kind());
    let filed = pack.symbols().filter(|s| s.mode() == mode).map(|s| s.slot());
    let own: BTreeSet<&SlotId> = filed.chain(pack.look_theme(look).into_iter().flat_map(|t| t.slots.keys())).collect();
    let mut uses = Uses::default();
    for (n, object) in map.objects().iter().enumerate() {
        if n % 1024 == 0 && tx.cancel().is_cancelled() {
            return Err(ToolError::Cancelled);
        }
        if !object.content().style.colours.is_empty() {
            uses.own_colours = uses.own_colours.saturating_add(1);
        }
        match object.payload() {
            Payload::Instance { choice: SymbolChoice::Pinned { .. }, .. } => uses.pinned = uses.pinned.saturating_add(1),
            Payload::Instance { choice: SymbolChoice::Slot { slot, .. }, placement, .. }
                if !placement.tombstone && !uses.other_slots.contains(slot) && !SlotId::new(slot.as_str()).is_ok_and(|s| own.contains(&s)) =>
            {
                uses.other_slots.insert(slot.clone());
            }
            Payload::Decoration(Decoration::Frame(Frame { corners: Some(c), .. })) if !SlotId::new(c.slot.as_str()).is_ok_and(|s| own.contains(&s)) => {
                uses.other_slots.insert(c.slot.clone());
            }
            _ => {}
        }
    }
    Ok(uses)
}
