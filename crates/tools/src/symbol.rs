//! `symbol.place` and `symbol.swap`: placed symbols (N-W-09) from the packs the session loaded.
//!
//! **Ids.** This module is where `tools` turns `pack`'s ids into the document's (r5-plan §3.5):
//! a [`SlotId`] or [`ItemId`] the caller picked becomes a [`RefId`], and a pack its exact
//! [`PackRef`], when the payload is written; an id `RefId` cannot hold is refused before
//! admission. `derive` turns them back when it resolves (SC3).
//!
//! **Choices.** A slot (`terrain.mountain`) is stored as [`SymbolChoice::Slot`] with a variant
//! seed (given, or the transaction's, returned as the resolved seed); which variant the seed picks
//! is the derivation's rule, not stored. An item is stored pinned to the exact pack that has it.
//! A slot or item is refused unless a loaded pack has a symbol for it in the map's mode.
//!
//! **Locks** (D54): a locked object, layer, group or core layer refuses before anything is
//! staged, with the object or layer named. Each command is one transaction, so one undo step.
//!
//! **Recolouring** (`object.restyle`, R5 SC5, N-S-17's per-instance half): a placed symbol's own
//! colour for one of its colour roles, stored in the object's style overrides (R4 K1's
//! `StyleOverrides`), which the drawing paints over the look's colour for that role alone
//! (`derive::symbol_roles` says which roles a symbol paints). Only a role the symbol's parts paint
//! is taken; setting or resetting one role requires a loaded symbol (not a placeholder).
//! A tombstone, any object that is not a placed symbol and a locked one are refused by name
//! before anything is staged. Resetting all colours needs no loaded symbol; the other checks
//! still apply. Other kinds draw by role too (lines, realms, labels), but each by its own rules,
//! not per object yet: refusing them says so instead of storing a colour nothing would draw.
//! Resetting a role, or every role,
//! gives the look's colour back. In a Battle map only the roles drawn see-through by design take an
//! alpha, as in a pack's palettes. One transaction, so one undo step; nothing changed is said.
//!
//! **Status** (moved from the card). R5 SC2: `symbol.place`, `object.transform` and `symbol.swap`
//! over the fixture pack `packs/dev-world/` (every host loads it via `packs::host_packs()`, after
//! World Parchment). R5 SC3: drawn (`crates/derive/src/build/instances.rs`) in previews, exports
//! and the canvas; dev-world 2's own palette paints them under looks without one. The editor lists
//! them via its registry; placing tools and handles come with V5.

use std::sync::Arc;

use fantasymapcraft_base::{Arg, Message, ObjectId, Seed, units::Mu};
use fantasymapcraft_doc::{CoreKind, LayerId, Map, MapKind, NodeKind, ObjectContent, PackRef, Payload, PayloadKind, RefId, SymbolChoice, Xform};
use fantasymapcraft_engine::tool::{Area, Effects, ModeSet, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use fantasymapcraft_engine::{Authority, Key, Keys, Loaded, ReadWriteSet, ToolError, Tx};
use fantasymapcraft_format::Patch;
use fantasymapcraft_geom::GridPoint;
use fantasymapcraft_pack::{Colour, ItemId, Mode, Pack, PackId, PackKey, Role, SlotId, Symbol, resolve_item};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::object::{MAX_IDS, id, ids, locate};
use crate::transform::{check_degrees, check_factor, degrees_to_steps, factor_to_scale, within};

pub const SPECS: &[ToolSpec] = &[
    ToolSpec {
        id: "symbol.place",
        title: "Place symbol",
        summary: "Places a symbol from a loaded pack at a point (symbol.list names them): a slot (its variant picked by seed) or one pinned item, with an optional rotation, scale and mirror; `more` places the same symbol at many points in one step; a building can turn to face the nearest street. On a Battle map the point snaps to the nearest half cell unless `snap` says `cell`, `corner`, `quarter`, `eighth` or `off`.",
        beginner: "Put a mountain, tree, town or other symbol on the map.",
        area: Area::Symbol,
        modes: ModeSet::ALL,
        effects: Effects::EDITS,
        params: Params::of::<PlaceSymbol>(),
        limits: ParamLimits { max_bytes: 256 << 10, max_depth: 8 },
        status: Status::Ready,
        deps: place_deps,
        run: place,
    },
    ToolSpec {
        id: "symbol.swap",
        title: "Swap symbol",
        summary: "Changes placed symbols to another variant of their slot (by seed) or to one item that fills it, keeping their place, size, rotation, mirror and ids.",
        beginner: "Show a different version of the same kind of symbol.",
        area: Area::Symbol,
        modes: ModeSet::ALL,
        effects: Effects::EDITS,
        params: Params::of::<SwapSymbol>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: swap_deps,
        run: swap,
    },
    ToolSpec {
        id: "symbol.used",
        title: "Symbols used in this map",
        summary: "Lists the symbol slots this map uses, in byte order of their ids: for each, how many placed symbols show it (a fill's symbols included, its emptied places not) and how many fills name it in their mix. A pinned symbol counts for its slot. A placed symbol or mix entry whose slot or pinned symbol no loaded pack has is drawn as a placeholder: it is counted in `unresolved`, under no slot. At most the first 1024 slots are listed. `objects` is how many objects the map has and `read` how many were counted: on a map too large to read whole within the work allowed the count stops, and slots and counts are of the first `read` objects in the map's order. `truncated` says when the answer is partial: more slots than listed (`capped`), or fewer objects read than the map has.",
        beginner: "See which kinds of symbol the map already uses.",
        area: Area::Symbol,
        modes: ModeSet::ALL,
        effects: Effects::READ_ONLY,
        params: Params::of::<Used>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: crate::object::query_deps,
        run: used,
    },
    ToolSpec {
        id: "symbol.renew",
        title: "Use the drawings of now",
        summary: "Names every symbol the map holds by its exact drawing, placed or in the mix of a fill, a row of houses or a quarter, or as a wall's tower or gate, as the loaded version of its pack has it, where the version it names is not loaded: the same drawing, or the one the pack declares in its place. In one undo step; nothing on the map moves or looks otherwise than it is shown already. Those whose drawing no loaded pack has stay as they are (`left`), and so do those locked (`locked`): both are counted.",
        beginner: "Keep the symbols as they are drawn now.",
        area: Area::Symbol,
        modes: ModeSet::ALL,
        effects: Effects::EDITS,
        params: Params::of::<Renew>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: renew_deps,
        run: renew,
    },
];

/// The most slots `symbol.used` lists.
pub const MAX_USED_SLOTS: usize = 1024;

/// `symbol.used`'s parameters: none.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Used {}

impl ParamType for Used {
    fn check(&self) -> Result<(), ToolError> {
        Ok(())
    }
}

/// `symbol.renew`'s parameters: none.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Renew {}

impl ParamType for Renew {
    fn check(&self) -> Result<(), ToolError> {
        Ok(())
    }
}

/// What `symbol.used` counts for one slot: placed symbols showing it, and fills naming it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Usage {
    placed: u64,
    fills: u64,
}

/// The first `cap` slots in byte order, each counted from its first reference, however many
/// others are met: once full, a slot past the last kept is dropped, and one before it drops the
/// last kept. A dropped slot is past every slot kept from then on, so it never comes back with
/// part of its count.
struct FirstSlots {
    cap: usize,
    slots: std::collections::BTreeMap<String, Usage>,
    truncated: bool,
}

impl FirstSlots {
    fn new(cap: usize) -> Self {
        FirstSlots { cap, slots: std::collections::BTreeMap::new(), truncated: false }
    }

    fn count(&mut self, slot: String, fill: bool) {
        if !self.slots.contains_key(&slot) && self.slots.len() >= self.cap {
            self.truncated = true;
            if self.cap == 0 || self.slots.last_key_value().is_some_and(|(last, _)| *last < slot) {
                return;
            }
            self.slots.pop_last();
        }
        let usage = self.slots.entry(slot).or_default();
        if fill {
            usage.fills += 1;
        } else {
            usage.placed += 1;
        }
    }
}

/// What `symbol.used` read of a map: the slots it counted, the references no loaded pack has,
/// and how many of the map's objects it read (all of them, unless it ran out of work).
struct Counted {
    slots: FirstSlots,
    unresolved: u64,
    read: u64,
    objects: u64,
}

/// Counts what `map`, drawn in `look`, uses, object by object in the map's order, within `work`: past its budget
/// the walk stops, keeping the objects read whole (a fill counts only once its whole mix is
/// read), and says how far it got. Cancellation and other failures fail it.
fn count_used(
    map: &Map,
    packs: &[Arc<Pack>],
    look: Option<&fantasymapcraft_pack::Look>,
    work: &mut fantasymapcraft_derive::Work<'_>,
) -> Result<Counted, ToolError> {
    use fantasymapcraft_derive::DeriveError;
    let mode = mode_of(map.kind());
    let mut resolver = fantasymapcraft_derive::Resolver::of(Some(map), packs, look);
    // Each slot reference is resolved once (whether a loaded pack carries it); pinned symbols
    // each time (the resolver compares their pack per call).
    let mut carried: std::collections::BTreeMap<RefId, Option<String>> = std::collections::BTreeMap::new();
    let mut slot_of_choice = |choice: &SymbolChoice, work: &mut fantasymapcraft_derive::Work<'_>| -> Result<Option<String>, DeriveError> {
        let resolve = |resolver: &mut fantasymapcraft_derive::Resolver, work: &mut fantasymapcraft_derive::Work<'_>| {
            Ok::<_, DeriveError>(match resolver.resolve(packs, mode, choice, work)? {
                fantasymapcraft_derive::Resolved::Art { pack, symbol, .. } => packs.get(pack).map(|p| p.map_slot(symbol).as_str().to_owned()),
                fantasymapcraft_derive::Resolved::Missing { .. } => None,
            })
        };
        match choice {
            SymbolChoice::Slot { slot, .. } => match carried.get(slot) {
                Some(found) => Ok(found.clone()),
                None => {
                    // The slot the map names, not its drawing's: a theme can draw several slots with the same symbols
                    // (Pencil's one rose is both compasses).
                    let found = resolve(&mut resolver, work)?.map(|_| slot.as_str().to_owned());
                    carried.insert(slot.clone(), found.clone());
                    Ok(found)
                }
            },
            SymbolChoice::Pinned { .. } => resolve(&mut resolver, work),
        }
    };
    let objects = map.objects().len() as u64;
    let mut counted = Counted { slots: FirstSlots::new(MAX_USED_SLOTS), unresolved: 0, read: 0, objects };
    for object in map.objects().iter() {
        // One object, read whole or not at all.
        let read = (|| -> Result<(Vec<String>, bool, u64), DeriveError> {
            work.spend(1)?;
            Ok(match object.payload() {
                Payload::Instance { choice, placement, .. } if !placement.tombstone => match slot_of_choice(choice, work)? {
                    Some(slot) => (vec![slot], false, 0),
                    None => (Vec::new(), false, 1),
                },
                Payload::FillArea(fill) => {
                    let mut named = std::collections::BTreeSet::new();
                    let mut unresolved = 0u64;
                    for item in &fill.mix {
                        work.spend(1)?;
                        match slot_of_choice(&item.symbol, work)? {
                            Some(slot) => {
                                named.insert(slot);
                            }
                            None => unresolved += 1,
                        }
                    }
                    (named.into_iter().collect(), true, unresolved)
                }
                _ => (Vec::new(), false, 0),
            })
        })();
        match read {
            Ok((slots, fill, unresolved)) => {
                for slot in slots {
                    counted.slots.count(slot, fill);
                }
                counted.unresolved += unresolved;
                counted.read += 1;
            }
            Err(DeriveError::OverBudget { .. }) => break,
            Err(e) => return Err(ToolError::from_explain(&e)),
        }
    }
    Ok(counted)
}

fn used(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    parse_params::<Used>(params)?;
    let map = tx.map()?;
    let mut work = fantasymapcraft_derive::Work::new(fantasymapcraft_derive::Budget::default(), tx.cancel(), tx.progress());
    let Counted { slots, unresolved, read, objects } = count_used(map, tx.packs(), tx.look().ok(), &mut work)?;
    let stopped = read < objects;
    let truncated = slots.truncated || stopped;
    let listed: Vec<Value> = slots.slots.iter().map(|(slot, u)| json!({ "slot": slot, "placed": u.placed, "fills": u.fills })).collect();
    let mut outcome = Outcome::value(
        json!({ "slots": listed, "unresolved": unresolved, "truncated": truncated, "capped": slots.truncated, "read": read, "objects": objects }),
    );
    if stopped {
        outcome.notices.push(
            Message::new("The map is too large to read whole: only its first {read} of {objects} objects are counted.")
                .with("read", lit(read.to_string()))
                .with("objects", lit(objects.to_string())),
        );
    }
    if slots.truncated {
        outcome.notices.push(Message::new("Only the first {n} slots are listed.").with("n", lit(MAX_USED_SLOTS.to_string())));
    }
    // Of the objects read: a count that stopped early is a lower bound.
    if unresolved > 0 && stopped {
        outcome.notices.push(Message::plural(
            "At least {n} symbol reference is to a slot or symbol no loaded package has; it is counted under no slot.",
            "At least {n} symbol references are to slots or symbols no loaded package has; they are counted under no slot.",
            unresolved,
        ));
    } else if unresolved > 0 {
        outcome.notices.push(Message::plural(
            "{n} symbol reference is to a slot or symbol no loaded package has; it is counted under no slot.",
            "{n} symbol references are to slots or symbols no loaded package has; they are counted under no slot.",
            unresolved,
        ));
    }
    Ok(outcome)
}

/// `object.restyle`, registered with the object commands.
pub const RESTYLE_SPECS: &[ToolSpec] = &[ToolSpec {
    id: "object.restyle",
    title: "Recolour objects",
    summary: "Gives placed symbols, roads, rivers and lakes their own colour for one colour role, or puts a role, or every role, back to the look's colour. A symbol takes the roles it paints (ink, ground, settlement…; symbol.list names them). A World road takes `paper` (its surface) and `ink` (its edges and dashes), a City street `street` and `ink`; a World river takes `sea` (its water) and `water_ink` (its banks), a City one `water` and `ink`, and a lake only the first; a road of dashes alone has only `ink`. A line's colours are opaque. Of several objects, those without the role are left as they are and named in `without`. Other kinds of object, locked objects and missing symbols are refused. One undo step.",
    beginner: "Give one mountain, castle, road or river its own colours.",
    area: Area::Object,
    modes: ModeSet::ALL,
    effects: Effects::EDITS,
    params: Params::of::<Restyle>(),
    limits: ParamLimits::SMALL,
    status: Status::Ready,
    deps: restyle_deps,
    run: restyle,
}];

/// The colours of its own a road, river or lake is drawn with, by role.
#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct LineColours(std::collections::BTreeMap<String, String>);

impl LineColours {
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn check(&self) -> Result<(), ToolError> {
        for (role, colour) in &self.0 {
            Role::parse(role).map_err(|_| fantasymapcraft_engine::invalid!("colours", "must be named by colour roles, such as `ink`"))?;
            let opaque = Colour::parse(colour).is_ok_and(|c| c.0[3] == u8::MAX);
            if !opaque {
                return Err(fantasymapcraft_engine::invalid!("colours", "must be opaque, each #rrggbb"));
            }
        }
        Ok(())
    }

    /// Gives them to `line`, a road, river or lake drawn in this step. One it is not painted in is refused.
    pub(crate) fn give(&self, tx: &mut Tx<'_>, line: ObjectId) -> Result<(), ToolError> {
        if self.0.is_empty() {
            return Ok(());
        }
        let map = tx.map()?;
        let roles = fantasymapcraft_derive::line_roles(tx.look()?, map, line).unwrap_or_default();
        let mut style = map.object(line).ok_or_else(|| not_found(line.raw()))?.content().style.clone();
        for (role, colour) in &self.0 {
            if !roles.iter().any(|r| r.role.as_str() == role) {
                let names = roles.iter().map(|r| r.role.as_str()).collect::<Vec<_>>().join(", ");
                let said = Message::new("What is drawn has no {role} colour; its colour roles are: {roles}.");
                return Err(ToolError::Failed(said.with("role", lit(role.as_str())).with("roles", lit(names))));
            }
            let key = RefId::new(role.as_str()).map_err(|_| fantasymapcraft_engine::invalid!("colours", "cannot be stored in a map"))?;
            let colour = Colour::parse(colour).map_err(|_| fantasymapcraft_engine::invalid!("colours", "must be opaque, each #rrggbb"))?;
            style = style.with_colour(key, colour.0).map_err(|e| ToolError::from_explain(&e))?;
        }
        tx.apply(Patch::ObjectStyle { id: line, style })
    }
}

/// The own colours of placed symbols, roads and rivers: one colour role set to a colour, or reset to the look's colour
/// (one role, or every role).
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Restyle {
    /// 1 to 1024 placed symbols, roads, rivers and lakes.
    pub ids: Vec<u64>,
    /// The colour role to change, as the pack format names it (`ink`, `ground`, `settlement`): one
    /// that at least one of them is painted in. Left out only with `reset`, which then resets every role.
    #[serde(default)]
    pub role: Option<String>,
    /// The role's own colour, `#rrggbb` or `#rrggbbaa`. Give this or `reset`.
    #[serde(default)]
    pub colour: Option<String>,
    /// With `role` a symbol's main one (a tree's leaves, a mountain's rock), its shaded side takes the shade that belongs to the
    /// new colour, or goes back to the look's with it, as `colour` of `symbol.place` makes it; a shade of any other colour was
    /// chosen by itself and stays. Left out, only `role` changes.
    #[serde(default)]
    pub with_shade: bool,
    /// Back to the look's colour: for `role`, or for every role when `role` is left out. A symbol of a fill whose mix gives
    /// colours keeps the look's from then on; `scatter.release` gives it the mix's again.
    #[serde(default)]
    pub reset: bool,
}

impl ParamType for Restyle {
    fn check(&self) -> Result<(), ToolError> {
        ids(&self.ids, false)?;
        match (&self.colour, self.reset) {
            (Some(_), true) => return Err(fantasymapcraft_engine::invalid!("colour", "and `reset` cannot both be given")),
            (None, false) => return Err(fantasymapcraft_engine::invalid!("colour", "or `reset` must be given")),
            (Some(_), false) if self.role.is_none() => return Err(fantasymapcraft_engine::invalid!("role", "must be given with `colour`")),
            _ => {}
        }
        if let Some(role) = &self.role {
            Role::parse(role).map_err(|_| fantasymapcraft_engine::invalid!("role", "is not a colour role (such as ink, ground or settlement)"))?;
        }
        if let Some(colour) = &self.colour {
            Colour::parse(colour).map_err(|_| fantasymapcraft_engine::invalid!("colour", "must be #rrggbb or #rrggbbaa"))?;
        }
        if self.with_shade && self.role.is_none() {
            return Err(fantasymapcraft_engine::invalid!("with_shade", "goes with a `role`"));
        }
        Ok(())
    }
}

/// The most symbols one `symbol.place` places.
const MAX_PLACED: usize = 1024;

/// `symbol.place`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlaceSymbol {
    /// A slot (`terrain.mountain`); its variant is picked by `seed`. Give this or `item`.
    #[serde(default)]
    pub slot: Option<String>,
    /// One symbol's id, pinned to the pack that has it. Give this or `slot`.
    #[serde(default)]
    pub item: Option<String>,
    /// The pack to take `item` from; when left out, the map's look's pack if it has it, else the first of the program's own or of the map's
    /// that has it. With `slot`: that pack's drawings of this kind of thing, whatever pack the map draws the kind from; a kind it draws from no
    /// pack it draws from this one from now on.
    #[serde(default)]
    pub pack: Option<String>,
    /// The point the drawing is anchored at, in map units: the foot of a mountain, tree, building or town, the middle of a
    /// compass, a piece of furniture or a round table.
    pub x: f64,
    /// Vertical coordinate in map units from the map's origin, positive down.
    pub y: f64,
    /// Degrees clockwise, -360 to 360; upright when left out.
    #[serde(default)]
    pub rotation: Option<f64>,
    /// 1 is the symbol's own size; 1/64 to 64.
    #[serde(default)]
    pub scale: Option<f64>,
    /// Mirrored across its own vertical axis.
    #[serde(default)]
    pub flip: Option<bool>,
    /// The variant seed of a slot; derived from the transaction when left out.
    #[serde(default)]
    pub seed: Option<u64>,
    /// Turn its front (its bottom edge) to the nearest street or road within 82 map units (40 m on a
    /// new City map), and move it to stand just beside the street when it would stand in or close
    /// to it; placed as given when there is none (`faces` null in the result). Not with `rotation`.
    #[serde(default)]
    pub face_street: bool,
    /// The core layer (`world.terrain`); the mode's symbol layer when left out, but for a World map's settlements and bridges
    /// `world.places`, where its roads are, and for its sea monsters `world.finish`, over the sea; and for a battle map's trees and bushes `battle.trees`,
    /// for its rocks and reeds of the ground (`terrain.` slots) `battle.terrain`.
    #[serde(default)]
    pub core: Option<String>,
    /// The user layer to place into; the core layer's current one when left out.
    #[serde(default)]
    pub layer: Option<u64>,
    /// Its main colour, `#rrggbb`: the colour of its foliage, roofs or body, as its own (#787); the
    /// look's when left out. The shaded side of a mountain, a hill or a tree is made darker to go with it;
    /// object.restyle gives each role a colour of its own.
    #[serde(default)]
    pub colour: Option<String>,
    /// On a Battle map, how its point snaps to the grid: `cell` (the cell's middle), `corner` (the nearest cell corner), `half` (the nearest half
    /// cell, the default there), `quarter` or `eighth` (the nearest quarter or eighth of a cell) or `off`. Another
    /// kind of map takes only `off`.
    #[serde(default)]
    pub snap: Option<crate::battle::Snap>,
    /// More places for the same symbol, up to 1023, in the same step: a range of mountains or the houses of a village in one
    /// call. Each takes the rotation, scale and mirror above unless it has its own; a slot's variants differ by themselves.
    #[serde(default)]
    pub more: Vec<Also>,
}

/// Another place for the symbol `symbol.place` places.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Also {
    /// Horizontal coordinate in map units, positive right.
    pub x: f64,
    /// Vertical coordinate in map units from the map's origin, positive down.
    pub y: f64,
    /// Clockwise degrees; omitted, use the main placement.
    #[serde(default)]
    pub rotation: Option<f64>,
    /// Size factor; omitted, use the main placement.
    #[serde(default)]
    pub scale: Option<f64>,
    /// Mirror horizontally; omitted, use the main placement.
    #[serde(default)]
    pub flip: Option<bool>,
    /// Variant seed; omitted, derive from the main seed.
    #[serde(default)]
    pub seed: Option<u64>,
}

impl PlaceSymbol {
    /// Every place it names, each with its rotation, scale and mirror.
    fn places(&self) -> impl Iterator<Item = Also> + '_ {
        let first = Also { x: self.x, y: self.y, rotation: self.rotation, scale: self.scale, flip: self.flip, seed: self.seed };
        std::iter::once(first).chain(self.more.iter().map(|m| Also {
            rotation: m.rotation.or(self.rotation),
            scale: m.scale.or(self.scale),
            flip: m.flip.or(self.flip),
            ..m.clone()
        }))
    }
}

/// A colour role and the colour given for it, `#rrggbb` or `#rrggbbaa`.
pub(crate) fn role_colour(role: &str, colour: &str) -> Result<(Role, Colour), ToolError> {
    Ok((
        Role::parse(role).map_err(|_| fantasymapcraft_engine::invalid!("colours", "must be named by colour roles, such as `ink`"))?,
        Colour::parse(colour).map_err(|_| fantasymapcraft_engine::invalid!("colours", "must each be #rrggbb or #rrggbbaa"))?,
    ))
}

/// Refuses a see-through colour for a role that is opaque in Battle maps.
pub(crate) fn check_opaque(mode: Mode, role: Role, colour: Colour) -> Result<(), ToolError> {
    if mode == Mode::Battle && colour.0[3] != u8::MAX && !role.is_translucent() {
        return Err(ToolError::Failed(
            Message::new("In battle maps only the grid and shadows may be see-through; give {role} an opaque colour.").with("role", lit(role.as_str())),
        ));
    }
    Ok(())
}

/// The name `role` is stored by in a map.
pub(crate) fn role_key(role: Role) -> Result<RefId, ToolError> {
    RefId::new(role.as_str()).map_err(|_| fantasymapcraft_engine::invalid!("role", "cannot be stored in a map"))
}

/// A main colour (#787) as given: `#rrggbb`, opaque.
pub(crate) fn main_colour_param(colour: Option<&str>) -> Result<Option<[u8; 4]>, ToolError> {
    let Some(text) = colour else { return Ok(None) };
    match Colour::parse(text) {
        Ok(Colour(c)) if c[3] == u8::MAX => Ok(Some(c)),
        _ => Err(fantasymapcraft_engine::invalid!("colour", "must be an opaque colour, #rrggbb")),
    }
}

/// The style that paints the symbol `choice` in `colour` as its main colour, its shaded side darker (#787, D251 3a:
/// [`fantasymapcraft_derive::main_colours`]); `None` for a symbol that is not loaded or paints no
/// colour, which keeps the look's.
pub(crate) fn main_colour(
    tx: &Tx<'_>,
    choice: &SymbolChoice,
    colour: [u8; 4],
    work: &mut fantasymapcraft_derive::Work<'_>,
) -> Result<Option<fantasymapcraft_doc::StyleOverrides>, ToolError> {
    let map = tx.map()?;
    let colours = fantasymapcraft_derive::main_colours(tx.packs(), tx.look()?, Some(map), choice, Colour(colour), work);
    let Some(colours) = colours.map_err(|e| ToolError::from_explain(&e))? else { return Ok(None) };
    let mut style = fantasymapcraft_doc::StyleOverrides::default();
    for (role, colour) in colours {
        let key = RefId::new(role.as_str()).map_err(|_| fantasymapcraft_engine::invalid!("colour", "cannot be stored in a map"))?;
        style = style.with_colour(key, colour.0).map_err(|e| ToolError::from_explain(&e))?;
    }
    Ok(Some(style))
}

/// The notice for symbols a main colour could not paint.
pub(crate) fn unpainted(n: usize) -> Message {
    Message::plural(
        "{n} symbol is not loaded or has no colours, so it keeps the look's.",
        "{n} symbols are not loaded or have no colours, so they keep the look's.",
        n as u64,
    )
    .with("n", lit(n.to_string()))
}

/// What a placement or swap names: a slot, or an item (and optionally its pack).
pub(crate) enum Pick {
    /// A kind of thing, as the map draws it, or of one pack's.
    Slot(SlotId, Option<PackId>),
    Item(ItemId, Option<PackId>),
}

pub(crate) fn pick(slot: Option<&str>, item: Option<&str>, pack: Option<&str>) -> Result<Option<Pick>, ToolError> {
    let pack = pack.map(|p| PackId::new(p).map_err(|_| fantasymapcraft_engine::invalid!("pack", "is not a pack id"))).transpose()?;
    match (slot, item) {
        (Some(_), Some(_)) => Err(fantasymapcraft_engine::invalid!("slot", "and `item` cannot both be given")),
        (Some(s), None) => {
            let slot = SlotId::new(s).map_err(|_| fantasymapcraft_engine::invalid!("slot", "is not a slot id"))?;
            slot_ref(&slot)?;
            Ok(Some(Pick::Slot(slot, pack)))
        }
        (None, Some(i)) => {
            let item = ItemId::new(i).map_err(|_| fantasymapcraft_engine::invalid!("item", "is not a symbol id"))?;
            item_ref(&item)?;
            Ok(Some(Pick::Item(item, pack)))
        }
        (None, None) if pack.is_some() => Err(fantasymapcraft_engine::invalid!("pack", "is given only with `item` or `slot`")),
        (None, None) => Ok(None),
    }
}

impl ParamType for PlaceSymbol {
    fn check(&self) -> Result<(), ToolError> {
        let picked = pick(self.slot.as_deref(), self.item.as_deref(), self.pack.as_deref())?;
        match picked {
            None => return Err(fantasymapcraft_engine::invalid!("slot", "or `item` must be given")),
            Some(Pick::Item(..)) if self.places().any(|p| p.seed.is_some()) => {
                return Err(fantasymapcraft_engine::invalid!("seed", "is given only with `slot`"));
            }
            Some(_) => {}
        }
        if self.more.len() >= MAX_PLACED {
            return Err(fantasymapcraft_engine::invalid!("more", "must hold at most 1023 places"));
        }
        for p in self.places() {
            if !within(p.x) || !within(p.y) {
                return Err(fantasymapcraft_engine::invalid!("point", "must be finite and within the widest map"));
            }
            if let Some(r) = p.rotation {
                check_degrees("rotation", r)?;
                if self.face_street {
                    return Err(fantasymapcraft_engine::invalid!("rotation", "and `face_street` cannot both be given"));
                }
            }
            if let Some(s) = p.scale {
                check_factor("scale", s, false)?;
            }
        }
        if let Some(core) = &self.core {
            core_kind(core)?;
        }
        if let Some(layer) = self.layer {
            id(layer)?;
        }
        main_colour_param(self.colour.as_deref()).map(drop)
    }
}

/// `symbol.swap`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SwapSymbol {
    /// 1 to 1024 placed symbols.
    pub ids: Vec<u64>,
    /// One symbol that fills each instance's slot, pinned to the pack that has it. Left out, each
    /// instance shows its slot by a new variant seed.
    #[serde(default)]
    pub item: Option<String>,
    /// The pack to take `item` from; when left out, the map's look's pack if it has it, else the first loaded pack that has it.
    #[serde(default)]
    pub pack: Option<String>,
    /// The new variant seed; one per instance, derived from the transaction, when left out.
    #[serde(default)]
    pub seed: Option<u64>,
}

impl ParamType for SwapSymbol {
    fn check(&self) -> Result<(), ToolError> {
        ids(&self.ids, false)?;
        if pick(None, self.item.as_deref(), self.pack.as_deref())?.is_some() && self.seed.is_some() {
            return Err(fantasymapcraft_engine::invalid!("seed", "is given only without `item`"));
        }
        Ok(())
    }
}

pub(crate) fn core_kind(s: &str) -> Result<CoreKind, ToolError> {
    CoreKind::from_id(s).ok_or(fantasymapcraft_engine::invalid!("core", "is not a core layer"))
}

/// The core layer symbols go to when none is named.
pub(crate) fn default_core(kind: MapKind) -> CoreKind {
    match kind {
        MapKind::World => CoreKind::WorldTerrain,
        MapKind::City => CoreKind::CityBuildings,
        MapKind::Battle => CoreKind::BattleProps,
    }
}

/// The core layer a symbol of `slot` goes to when none is given: [`default_core`], but for a settlement or a bridge on a World map, which
/// goes where the roads are: below them the road to it, or that it carries, would be drawn over it; for a sea monster, which marks the map as a
/// compass does and lies over the sea, not among the hills; and for what grows and lies on a Battle map's open ground.
pub(crate) fn core_for(kind: MapKind, slot: &str) -> CoreKind {
    match kind {
        MapKind::World if slot.starts_with(SETTLEMENTS) => CoreKind::WorldPlaces,
        MapKind::World if slot == BRIDGE || slot.strip_prefix(BRIDGE).is_some_and(|rest| rest.starts_with('.')) => CoreKind::WorldPlaces,
        MapKind::World if slot.starts_with(SEA_MONSTERS) => CoreKind::WorldFinish,
        MapKind::Battle if slot.starts_with(TREES) => CoreKind::BattleTrees,
        MapKind::Battle if slot.starts_with(TERRAIN) => CoreKind::BattleTerrain,
        _ => default_core(kind),
    }
}

/// The core layer a mix of symbols goes to when none is given, by the `slots` of all of them: the usual one, but on a Battle map the
/// Trees layer where a tree is among them, and else the Terrain layer where rocks or reeds of the ground are.
pub fn core_of_mix<'a>(kind: MapKind, slots: impl IntoIterator<Item = &'a str>) -> CoreKind {
    let usual = default_core(kind);
    if kind != MapKind::Battle {
        return usual;
    }
    let of: Vec<CoreKind> = slots.into_iter().map(|s| core_for(kind, s)).collect();
    [CoreKind::BattleTrees, CoreKind::BattleTerrain].into_iter().find(|c| of.contains(c)).unwrap_or(usual)
}

/// What the slots of a World map's settlements begin with.
const SETTLEMENTS: &str = "settlement.";
/// The slot of a World map's bridges, those of other kinds below it.
const BRIDGE: &str = "landmark.bridge";
/// What the slots of its sea monsters begin with.
const SEA_MONSTERS: &str = "ornament.sea.";
/// What the slots of a Battle map's trees and bushes begin with, and those of what lies and grows on its ground.
pub(crate) const TREES: &str = "tree.";
pub(crate) const TERRAIN: &str = "terrain.";

/// The pack mode whose symbols a map of `kind` places.
pub(crate) fn mode_of(kind: MapKind) -> Mode {
    match kind {
        MapKind::World => Mode::World,
        MapKind::City => Mode::City,
        MapKind::Battle => Mode::Battle,
    }
}

// ---- the conversions between pack ids and document ids (r5-plan §3.5) -------------------------

/// An id, a slot or a pack, shown as written.
fn lit(s: impl Into<String>) -> Arg {
    Arg::Literal(s.into())
}

fn unstorable(what: &'static str) -> ToolError {
    fantasymapcraft_engine::invalid!(what, "cannot be stored in a map")
}

/// A pack's slot id as the document stores it.
pub fn slot_ref(slot: &SlotId) -> Result<RefId, ToolError> {
    RefId::new(slot.as_str()).map_err(|_| unstorable("slot"))
}

/// A pack's symbol id as the document stores it.
pub fn item_ref(item: &ItemId) -> Result<RefId, ToolError> {
    RefId::new(item.as_str()).map_err(|_| unstorable("item"))
}

/// A pack's exact reference as the document stores it: id, version and content hash.
pub fn pack_ref(pack: &Pack) -> Result<PackRef, ToolError> {
    let m = pack.manifest();
    Ok(PackRef { id: RefId::new(m.id.as_str()).map_err(|_| unstorable("pack"))?, version: m.version, content_hash: pack.content_hash(), name: None })
}

/// [`pack_ref`] as it stands in the map's own list of packs: with the name of one made by others.
pub fn listed_ref(pack: &Pack) -> Result<PackRef, ToolError> {
    Ok(PackRef { name: fantasymapcraft_engine::looks::told_name(pack), ..pack_ref(pack)? })
}

/// A stored slot as `pack` names it.
pub fn slot_of(slot: &RefId) -> Result<SlotId, ToolError> {
    SlotId::new(slot.as_str()).map_err(|_| fantasymapcraft_engine::invalid!("slot", "is not a slot id"))
}

/// A stored pack reference as `pack` resolves it.
pub fn pack_key(r: &PackRef) -> Result<PackKey, ToolError> {
    Ok(PackKey {
        id: PackId::new(r.id.as_str()).map_err(|_| fantasymapcraft_engine::invalid!("pack", "is not a pack id"))?,
        version: r.version,
        content_hash: r.content_hash,
    })
}

// ---- finding symbols in the loaded packs -------------------------------------------------------

fn loaded(packs: &[Arc<Pack>]) -> impl Iterator<Item = &Pack> {
    packs.iter().map(Arc::as_ref)
}

/// Refuses a slot that none of the packs `map` draws its slots from ([`fantasymapcraft_derive::map_packs`]) has a symbol
/// for. A pack's own name for what its theme
/// gives to other slots ([`Pack::only_lent`]) is none: a map stores the slot every look fills.
pub(crate) fn check_slot(map: &Map, packs: &[Arc<Pack>], slot: &SlotId) -> Result<(), ToolError> {
    let mode = mode_of(map.kind());
    let asked = fantasymapcraft_derive::map_packs(map, packs, fantasymapcraft_derive::map_look(map, packs));
    if loaded(&asked).any(|p| p.symbols().any(|s| s.slot() == slot && s.mode() == mode) && !p.only_lent(slot, mode)) {
        return Ok(());
    }
    Err(no_symbol(slot, mode))
}

/// The slot to take for something new instead of `slot` on `map`, where the pack that gives `slot` its drawings there (the first that
/// has any, by the map's look and the kind of map) keeps it only for maps that have it ([`Pack::instead_of`]). What another loaded pack
/// keeps says nothing.
pub fn instead_of(map: &Map, packs: &[Arc<Pack>], slot: &SlotId) -> Option<SlotId> {
    let look = fantasymapcraft_derive::map_look(map, packs);
    instead_among(&fantasymapcraft_derive::map_packs(map, packs, look), look, mode_of(map.kind()), slot).cloned()
}

/// [`instead_of`] for a map of `mode` drawn in `look` whose slots are asked of the packs `asked`, in that order
/// ([`fantasymapcraft_derive::map_packs`]). A pack that has the slot only as its own name for what its themes give to others
/// ([`Pack::only_lent`]) does not give it: no map can be given it from there.
pub fn instead_among<'p>(asked: &'p [Arc<Pack>], look: Option<&fantasymapcraft_pack::Look>, mode: Mode, slot: &SlotId) -> Option<&'p SlotId> {
    let gives = loaded(asked).find(|p| {
        let theme = look.and_then(|l| p.look_theme(l));
        let its_own_name = p.only_lent(slot, mode) && !theme.is_some_and(|t| t.slots.contains_key(slot));
        !its_own_name && !p.fills(slot, mode, theme).is_empty()
    })?;
    gives.instead_of(slot.as_str())
}

/// As [`instead_of`], for what `choice` shows: of a drawing picked by itself its own pack is asked.
pub fn instead_of_choice(map: &Map, packs: &[Arc<Pack>], choice: &SymbolChoice) -> Option<SlotId> {
    match choice {
        SymbolChoice::Slot { slot, .. } => instead_of(map, packs, &slot_of(slot).ok()?),
        SymbolChoice::Pinned { pack, symbol } => {
            let (p, s) = pinned(packs, pack, symbol).ok()?;
            p.instead_of(p.map_slot(s).as_str()).cloned()
        }
    }
}

/// Refuses `slot` for something newly made, whatever the map has, where `instead` is to be taken for it: what is kept is what stands
/// there, its copies, and a fill's own when it is arranged again.
pub(crate) fn refuse_kept(slot: &SlotId, instead: Option<&SlotId>) -> Result<(), ToolError> {
    let Some(instead) = instead else { return Ok(()) };
    let text = Message::new("Slot {slot} is kept only for what maps have of it already. Take {instead} for anything new.");
    Err(ToolError::Failed(text.with("slot", lit(slot.as_str())).with("instead", lit(instead.as_str()))))
}

/// The refusal of a slot the map's packs have no symbol for.
pub(crate) fn no_symbol(slot: &SlotId, mode: Mode) -> ToolError {
    ToolError::Failed(
        Message::new("No package this map draws from has a symbol for slot {slot} in {mode} maps.")
            .with("slot", lit(slot.as_str()))
            .with("mode", lit(mode.id())),
    )
}

/// The pack and symbol `item` a person picks now names: from pack `pack` as the map uses it ([`picked_from`]), or the
/// first pack that has it: the map's look's, those it is filled from, then any loaded of ours, or listed by the map, that it may be given. Refused when none has it in `mode`.
pub(crate) fn find_item<'a>(map: &Map, packs: Loaded<'a>, item: &ItemId, pack: Option<&PackId>, mode: Mode) -> Result<(&'a Pack, &'a Symbol), ToolError> {
    let found = match pack {
        Some(want) => {
            check_offered(map, want.as_str())?;
            picked_from(map, packs, item, want.as_str())?
        }
        // The look's own pack first, then those it is filled from, then any loaded pack.
        None => {
            let look = map.look();
            let first = look.symbols.iter().map(|r| r.pack.as_str()).chain(look.filled_from.iter().map(|r| r.as_str()));
            let ours = first.filter_map(|id| picked_from(map, packs, item, id).ok().flatten());
            // A pack made by others is used where the map has it already or a person names it, not for want of a name.
            let used = |p: &&Pack| p.is_ours() || map.packs().iter().any(|r| r.id.as_str() == p.manifest().id.as_str());
            let any = loaded(packs.packs).filter(|p| used(p) && crate::packs::offered(map, p.manifest().id.as_str()));
            ours.chain(any.filter_map(|p| p.symbol(item).map(|s| (p, s)))).next()
        }
    };
    match found {
        Some((p, s)) if s.mode() == mode => Ok((p, s)),
        Some(_) => Err(ToolError::Failed(Message::new("Symbol {item} is not for {mode} maps.").with("item", lit(item.as_str())).with("mode", lit(mode.id())))),
        None => Err(ToolError::Failed(
            Message::new("No loaded package has a symbol called {item}: symbol.list names those there are, and with `pack` those of another look's package.")
                .with("item", lit(item.as_str())),
        )),
    }
}

/// Refuses the pack `id` where `map` is not to name it ([`crate::packs::offered`]).
fn check_offered(map: &Map, id: &str) -> Result<(), ToolError> {
    if crate::packs::offered(map, id) {
        return Ok(());
    }
    let text = Message::new(
        "The package {pack} holds placeholder shapes from development, for the maps that name it already. Use {pack_of_ours}, or a `slot`: symbol.list names what there is.",
    );
    let ours = crate::packs::filled_from(map.kind()).first().copied().unwrap_or_default();
    Err(ToolError::Failed(text.with("pack", lit(id)).with("pack_of_ours", lit(ours))))
}

/// The symbol `item` picked now from the pack `id`, `None` when that has none: from the version the map lists while it is
/// loaded, else from the newest loaded. What is stored is the version it is taken from, so nothing the map holds already
/// is drawn otherwise.
fn picked_from<'a>(map: &Map, packs: Loaded<'a>, item: &ItemId, id: &str) -> Result<Option<(&'a Pack, &'a Symbol)>, ToolError> {
    let pack = loaded_as(map, packs, id)?;
    Ok(pack.symbol(item).map(|s| (&**pack, s)))
}

fn loaded_as<'a>(map: &Map, packs: Loaded<'a>, id: &str) -> Result<&'a Arc<Pack>, ToolError> {
    packs.choose(map.packs(), id).ok_or_else(|| ToolError::Failed(Message::new("Package {pack} is not loaded in this session.").with("pack", lit(id))))
}

/// The pack `id` that a person names for something on `map`: in the version the map lists while it is loaded, else the newest loaded.
pub(crate) fn chosen_pack<'a>(map: &Map, packs: Loaded<'a>, id: &PackId) -> Result<&'a Arc<Pack>, ToolError> {
    check_offered(map, id.as_str())?;
    loaded_as(map, packs, id.as_str())
}

/// The symbol `symbol` of the pack `pack` a map names, and the loaded pack it is drawn from
/// ([`resolve_item`]: the exact pack, or a newer version that records the same drawing or declares one in its place).
pub(crate) fn pinned<'a>(packs: &'a [Arc<Pack>], pack: &PackRef, symbol: &RefId) -> Result<(&'a Pack, &'a Symbol), ToolError> {
    let item = ItemId::new(symbol.as_str()).map_err(|_| fantasymapcraft_engine::invalid!("item", "is not a symbol id"))?;
    resolve_item(&pack_key(pack)?, &item, loaded(packs)).map(|f| (f.pack, f.symbol)).map_err(|e| ToolError::from_explain(&e))
}

/// The slot an instance's choice shows: stored for a slot, the pinned symbol's for an item ([`pinned`]).
pub fn slot_of_choice(packs: &[Arc<Pack>], choice: &SymbolChoice) -> Result<SlotId, ToolError> {
    match choice {
        SymbolChoice::Slot { slot, .. } => slot_of(slot),
        SymbolChoice::Pinned { pack, symbol } => {
            let (p, s) = pinned(packs, pack, symbol)?;
            Ok(p.map_slot(s).clone())
        }
    }
}

/// Refuses a choice this map cannot draw: a slot none of its packs has, or a symbol whose drawing no loaded pack has ([`pinned`]).
pub(crate) fn check_choice(map: &Map, packs: &[Arc<Pack>], choice: &SymbolChoice) -> Result<(), ToolError> {
    match choice {
        SymbolChoice::Slot { slot, .. } => check_slot(map, packs, &slot_of(slot)?),
        SymbolChoice::Pinned { pack, symbol } => {
            let mode = mode_of(map.kind());
            check_offered(map, pack.id.as_str())?;
            if pinned(packs, pack, symbol)?.1.mode() != mode {
                let text = Message::new("Symbol {item} is not for {mode} maps.");
                return Err(ToolError::Failed(text.with("item", lit(symbol.as_str())).with("mode", lit(mode.id()))));
            }
            Ok(())
        }
    }
}

/// Refuses an object, or the layer it is in, that is locked (D54), naming it.
pub(crate) fn check_unlocked(map: &Map, object: ObjectId) -> Result<(), ToolError> {
    locate(map, object)?;
    crate::object_edit::lock_on(map, object).map_or(Ok(()), Err)
}

/// The instance `raw` names, unlocked, with its content; refused for any other object and for a
/// tombstone.
pub(crate) fn instance(map: &Map, raw: u64) -> Result<(ObjectId, ObjectContent), ToolError> {
    let object = id(raw)?;
    let content = map.object(object).ok_or_else(|| not_found(raw))?.content().clone();
    match &content.payload {
        Payload::Instance { placement, .. } if placement.tombstone => {
            return Err(ToolError::Failed(
                Message::new("Object {id} is a tombstone, a deleted symbol of a fill that keeps its place empty: it cannot be changed. Delete it to clear it.")
                    .with("id", lit(raw.to_string())),
            ));
        }
        Payload::Instance { .. } => {}
        _ => return Err(ToolError::Failed(Message::new("Object {id} is not a placed symbol.").with("id", lit(raw.to_string())))),
    }
    check_unlocked(map, object)?;
    Ok((object, content))
}

/// The object `raw` and what it holds, when it is one that takes colours of its own and is not locked: a placed symbol, a
/// road, a river or a lake.
fn coloured(map: &Map, raw: u64) -> Result<(ObjectId, ObjectContent), ToolError> {
    let object = id(raw)?;
    match map.object(object).map(|o| o.payload()) {
        Some(Payload::Line(_) | Payload::Painted { .. }) if fantasymapcraft_derive::is_line_or_lake(map, object) => {
            check_unlocked(map, object)?;
            Ok((object, map.object(object).ok_or_else(|| not_found(raw))?.content().clone()))
        }
        None | Some(Payload::Instance { .. }) => instance(map, raw),
        Some(Payload::Decoration(fantasymapcraft_doc::Decoration::Title(_))) => {
            let text = "Object {id} is the title box: finish.title gives its letters, their outline and its panel colours of their own.";
            Err(ToolError::Failed(Message::new(text).with("id", lit(raw.to_string()))))
        }
        Some(Payload::Label(_)) => {
            let text = "Object {id} is a name: label.restyle gives it another style, weight or outline, and its outline a colour.";
            Err(ToolError::Failed(Message::new(text).with("id", lit(raw.to_string()))))
        }
        Some(_) => Err(ToolError::Failed(Message::new("Object {id} is not a placed symbol, a road, a river or a lake.").with("id", lit(raw.to_string())))),
    }
}

pub(crate) fn not_found(raw: u64) -> ToolError {
    ToolError::Failed(Message::new("Object {id} does not exist.").with("id", lit(raw.to_string())))
}

/// Reads and writes each named object, reading the core layer that holds it (its locks).
pub(crate) fn objects_deps(raw: &[u64], map: Option<&Map>) -> ReadWriteSet {
    let (mut reads, mut writes) = (Keys::NONE, Keys::NONE);
    for &raw in raw {
        if let Ok(id) = id(raw) {
            reads.insert(Key::Object(id));
            writes.insert(Key::Object(id));
            if let Some(fill) = map.and_then(|m| m.object(id).and_then(|o| crate::object::fill_owner(m, o))) {
                reads.insert(Key::Object(fill));
            }
            if let Some((core, _, _)) = map.and_then(|m| locate(m, id).ok()) {
                reads.insert(Key::Core(core.kind));
            }
        }
    }
    ReadWriteSet { reads, writes, ids: 0 }
}

// ---- symbol.place ------------------------------------------------------------------------------

/// Reads and writes the core layer it places into, and reads every street when it faces one; takes
/// the object's id.
fn place_deps(p: &Value, map: Option<&Map>) -> ReadWriteSet {
    let Ok(p) = parse_params::<PlaceSymbol>(p) else { return ReadWriteSet::edits(Keys::NONE, 1) };
    let core: Vec<CoreKind> = match (p.core, map.map(Map::kind)) {
        (Some(c), _) => CoreKind::from_id(&c).into_iter().collect(),
        (None, None) => Vec::new(),
        // What kind of symbol an item is, only the packs say; a layer given may be either's.
        (None, Some(kind)) if p.slot.is_none() || p.layer.is_some() => {
            ["", SETTLEMENTS, BRIDGE, SEA_MONSTERS, TREES, TERRAIN].into_iter().map(|slot| core_for(kind, slot)).collect()
        }
        (None, Some(kind)) => vec![core_for(kind, p.slot.as_deref().unwrap_or_default())],
    };
    let made = core.iter().map(|&c| fantasymapcraft_engine::tx::core_ids(c)).max().unwrap_or(0);
    let count = u32::try_from(p.more.len()).map_or(u32::MAX, |n| n.saturating_add(1).saturating_add(made));
    let mut set = ReadWriteSet::edits(Keys::of(core.into_iter().map(Key::Core)), count);
    // Snapping reads the cell (the map's grid).
    if map.is_some_and(|m| m.kind() == MapKind::Battle) && p.snap != Some(crate::battle::Snap::Off) {
        set.reads.insert(Key::Settings);
    }
    if p.face_street {
        set.reads.extend(&crate::junction::network_keys(map));
        // The map's symbol scale is part of how far the building's front is from its middle.
        set.reads.insert(Key::Settings);
    }
    // The first of a kind from a pack may add that pack to what the map is filled from.
    let joins = p.slot.is_some() && p.pack.as_deref().zip(map).is_some_and(|(pack, map)| crate::take::may_join(map, pack));
    if joins { ReadWriteSet::edits(Keys::whole_map(), set.ids) } else { crate::take::naming(set, map, p.pack.as_deref()) }
}

fn place(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<PlaceSymbol>(params)?;
    if let Some(Pick::Slot(slot, Some(pack))) = pick(p.slot.as_deref(), p.item.as_deref(), p.pack.as_deref())? {
        crate::take::join(tx, &slot, &pack)?;
    }
    let map = tx.map()?;
    let kind = map.kind();
    let mode = mode_of(kind);
    let snap = crate::battle::Snap::on(p.snap, kind)?;
    // The drawings each place shows one of by its own seed, where a pack is named that the map does not draw the kind from.
    let mut each: Option<(PackRef, Vec<(ItemId, u64)>)> = None;
    let (choice, name, seed, picked) = match pick(p.slot.as_deref(), p.item.as_deref(), p.pack.as_deref())? {
        Some(Pick::Slot(slot, pack)) => {
            let mut picked = json!({ "slot": slot.as_str() });
            if let Some(id) = &pack {
                let (pack, drawn) = crate::take::from_pack(map, tx.loaded(), &slot, id)?;
                picked["pack"] = json!(id.as_str());
                each = match drawn {
                    crate::take::Drawn::BySlot => None,
                    crate::take::Drawn::Each(of) => Some((pack_ref(pack)?, of)),
                    crate::take::Drawn::Nowhere => Some((pack_ref(pack)?, crate::take::drawings(pack, &slot, mode))),
                };
            }
            if each.is_none() {
                check_slot(map, tx.packs(), &slot)?;
                refuse_kept(&slot, instead_of(map, tx.packs(), &slot).as_ref())?;
            }
            let seed = match p.seed {
                Some(s) => Seed(s),
                None => tx.transaction_seed()?,
            };
            let name = slot.as_str().to_owned();
            (SymbolChoice::Slot { slot: slot_ref(&slot)?, variant_seed: seed }, name, Some(seed), picked)
        }
        Some(Pick::Item(item, pack)) => {
            let (pack, symbol) = find_item(map, tx.loaded(), &item, pack.as_ref(), mode)?;
            refuse_kept(pack.map_slot(symbol), pack.instead_of(pack.map_slot(symbol).as_str()))?;
            let name = pack.map_slot(symbol).as_str().to_owned();
            let picked = json!({ "item": item.as_str(), "pack": pack.manifest().id.as_str(), "slot": name });
            (SymbolChoice::Pinned { pack: pack_ref(pack)?, symbol: item_ref(&item)? }, name, None, picked)
        }
        None => return Err(fantasymapcraft_engine::invalid!("slot", "or `item` must be given")),
    };
    let core = match &p.core {
        Some(core) => core_kind(core)?,
        // A layer given alone is one of the layer symbols go to when none is.
        None => {
            let own = core_for(kind, &name);
            let holds = |raw: u64| map.layers().iter().any(|c| c.kind == own && c.nodes.iter().any(|n| n.id.0.raw() == raw));
            if p.layer.is_none_or(holds) { own } else { default_core(kind) }
        }
    };
    // The layer itself, where this symbol is the first thing in it.
    let map = &tx.map_with(core)?;
    let layers = map.layers().iter().find(|c| c.kind == core).ok_or(fantasymapcraft_engine::invalid!("core", "is not in this map"))?;
    if !core.accepts(PayloadKind::Instance) {
        return Err(ToolError::Failed(Message::new("The {core} layer does not take placed symbols.").with("core", lit(core.id()))));
    }
    let layer = match p.layer {
        Some(raw) => LayerId(id(raw)?),
        None => layers.insert_into,
    };
    match layers.node(layer).map(|n| &n.kind) {
        Some(NodeKind::Layer { .. }) => {}
        _ => return Err(fantasymapcraft_engine::invalid!("layer", "is not a user layer of that core layer")),
    }
    if layers.is_locked(layer) {
        return Err(ToolError::Failed(Message::new("Layer {layer} is locked.").with("layer", lit(layer.0.raw().to_string()))));
    }
    let colour = main_colour_param(p.colour.as_deref())?;
    let mut unpainted_ones = 0;
    // Where each went, when it is not where it was asked to.
    let mut told = Vec::new();
    let mut placed = Vec::new();
    {
        let mut work = fantasymapcraft_derive::Work::new(
            fantasymapcraft_derive::Budget::new(fantasymapcraft_engine::dependents::WORK_ALLOWANCE).map_err(|e| ToolError::from_explain(&e))?,
            tx.cancel(),
            tx.progress(),
        );
        let mut streets = p.face_street.then(|| crate::facing::Streets::of(map));
        for (i, place) in p.places().enumerate() {
            work.check().map_err(|e| ToolError::from_explain(&e))?;
            let choice = match (&choice, seed) {
                (SymbolChoice::Slot { slot, .. }, Some(seed)) => {
                    SymbolChoice::Slot { slot: slot.clone(), variant_seed: place.seed.map_or_else(|| seed_for(seed, i), Seed) }
                }
                (choice, _) => choice.clone(),
            };
            let choice = match (&each, &choice) {
                (Some((pack, of)), SymbolChoice::Slot { variant_seed, .. }) => match fantasymapcraft_derive::variant_of(of, *variant_seed) {
                    Some(item) => SymbolChoice::Pinned { pack: pack.clone(), symbol: item_ref(item)? },
                    None => choice,
                },
                _ => choice,
            };
            let (mut xform, mut at) = (standing(map, &place, snap)?, json!({}));
            if snap != crate::battle::Snap::Off {
                let (x, y) = xform.point().to_mu();
                at["at"] = json!([x.0, y.0]);
                at["snap"] = json!(snap.id());
            }
            if let Some(streets) = &mut streets {
                let faced = crate::facing::beside(streets, tx.packs(), tx.look().ok(), layer, &choice, xform, &mut work)?;
                if let Some((to, _)) = faced {
                    xform = to;
                }
                let (x, y) = xform.point().to_mu();
                at["at"] = json!([x.0, y.0]);
                at["rotation"] = json!(f64::from(xform.rotation) * crate::transform::MAX_DEGREES / f64::from(fantasymapcraft_doc::object::ROTATION_STEPS));
                at["faces"] = json!(faced.map(|(_, street)| street.raw()));
            }
            told.push(at);
            let style = colour.map(|colour| main_colour(tx, &choice, colour, &mut work)).transpose()?;
            unpainted_ones += usize::from(matches!(style, Some(None)));
            let mut content = ObjectContent::new(name.clone(), Payload::Instance { choice, xform, area: None, placement: Default::default() });
            if let Some(style) = style.flatten() {
                content.style = style;
            }
            placed.push(content);
        }
    }
    let mut told = told.into_iter();
    let mut value = told.next().unwrap_or_else(|| json!({}));
    value["placed"] = picked;
    if !p.more.is_empty() {
        value["count"] = json!(placed.len());
        let told: Vec<Value> = told.collect();
        if told.iter().any(|at| at.get("at").is_some()) {
            value["more"] = json!(told);
        }
    }
    for content in placed {
        let object = tx.allocate()?;
        tx.apply(Patch::ObjectInsert { core, layer: p.layer.map(|_| layer), id: object, content })?;
        tx.report_id("object", object)?;
    }
    crate::take::list_packs(tx, p.pack.as_deref())?;
    if let Some(seed) = seed {
        tx.report_seed(seed)?;
    }
    let mut out = Outcome::value(value);
    if unpainted_ones > 0 {
        out.notices = vec![unpainted(unpainted_ones)];
    }
    Ok(out)
}

/// Where and how a symbol stands at `place`, its point snapped.
fn standing(map: &Map, place: &Also, snap: crate::battle::Snap) -> Result<Xform, ToolError> {
    let given = GridPoint::from_mu(Mu(place.x), Mu(place.y)).map_err(|e| ToolError::from_explain(&e))?;
    let point = crate::battle::snapped(map, given, snap);
    point.check(&map.meta().limits).map_err(|e| ToolError::from_explain(&e))?;
    let mut xform = Xform::at(point);
    if let Some(r) = place.rotation {
        xform.rotation = degrees_to_steps(r, 0)?;
    }
    if let Some(s) = place.scale {
        xform.scale = factor_to_scale(s)?;
    }
    xform.flip = place.flip.unwrap_or(false);
    Ok(xform)
}

// ---- symbol.swap -------------------------------------------------------------------------------

fn swap_deps(p: &Value, map: Option<&Map>) -> ReadWriteSet {
    parse_params::<SwapSymbol>(p).map_or_else(|_| ReadWriteSet::default(), |p| crate::take::naming(objects_deps(&p.ids, map), map, p.pack.as_deref()))
}

/// A variant seed per instance from one seed: the first instance takes it, the others a mix of it
/// and their position in the call (SplitMix64's finaliser), so a swap of many shows many variants.
pub(crate) fn seed_for(base: Seed, index: usize) -> Seed {
    seed_at(base, index as u64)
}

/// [`seed_for`] at a number that may be past what a 32-bit build counts with.
pub(crate) fn seed_at(base: Seed, index: u64) -> Seed {
    if index == 0 {
        return base;
    }
    let mut z = base.0.wrapping_add(index.wrapping_mul(0x9e37_79b9_7f4a_7c15));
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    Seed(z ^ (z >> 31))
}

fn swap(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<SwapSymbol>(params)?;
    let map = tx.map()?;
    let mode = mode_of(map.kind());
    let item = match pick(None, p.item.as_deref(), p.pack.as_deref())? {
        Some(Pick::Item(item, pack)) => {
            let (pack, s) = find_item(map, tx.loaded(), &item, pack.as_ref(), mode)?;
            refuse_kept(pack.map_slot(s), pack.instead_of(pack.map_slot(s).as_str()))?;
            Some((pack, s, item))
        }
        _ => None,
    };
    let base = match (&item, p.seed) {
        (Some(_), _) => None,
        (None, Some(s)) => Some(Seed(s)),
        (None, None) => Some(tx.transaction_seed()?),
    };
    // Every instance is checked and its new content built before anything is staged.
    let mut staged = Vec::with_capacity(p.ids.len());
    for (index, &raw) in p.ids.iter().enumerate() {
        let (object, mut content) = instance(map, raw)?;
        let Payload::Instance { choice, area, placement, .. } = &mut content.payload else {
            return Err(ToolError::Failed(Message::new("Object {id} is not a placed symbol.").with("id", lit(raw.to_string()))));
        };
        // A symbol whose drawing is not loaded has no slot to hold another to: one named takes its place, a seed cannot.
        // Of a kind kept for maps that have it, another drawing is one of what is taken instead.
        let instead = instead_of_choice(map, tx.packs(), choice);
        let slot = match slot_of_choice(tx.packs(), choice) {
            Ok(slot) => Some(slot),
            Err(_) if item.is_some() => None,
            Err(e) => return Err(e),
        };
        *choice = match (&item, base) {
            (Some((pack, symbol, item)), _) => {
                let fills = |slot: &SlotId| pack.may_fill(symbol, slot) || instead.as_ref().is_some_and(|s| pack.may_fill(symbol, s));
                if let Some(slot) = slot.filter(|slot| !fills(slot)) {
                    return Err(ToolError::Failed(
                        Message::new("Symbol {item} fills slot {its}, not slot {slot} of object {id}.")
                            .with("item", lit(item.as_str()))
                            .with("its", lit(pack.map_slot(symbol).as_str()))
                            .with("slot", lit(slot.as_str()))
                            .with("id", lit(raw.to_string())),
                    ));
                }
                SymbolChoice::Pinned { pack: pack_ref(pack)?, symbol: item_ref(item)? }
            }
            (None, Some(base)) => {
                let slot = slot.ok_or(fantasymapcraft_engine::invalid!("seed", "could not be resolved"))?;
                // By its kind it is drawn by the packs the map draws from, so those must have it.
                if let Some(instead) = &instead {
                    check_slot(map, tx.packs(), instead)?;
                }
                let slot = instead.unwrap_or(slot);
                SymbolChoice::Slot { slot: slot_ref(&slot)?, variant_seed: seed_for(base, index) }
            }
            (None, None) => return Err(fantasymapcraft_engine::invalid!("seed", "could not be resolved")),
        };
        // An area's instance keeps its hand-chosen symbol when the area is derived again (HP-05).
        if area.is_some() {
            placement.variant = true;
        }
        staged.push((object, content));
    }
    for (id, content) in staged {
        tx.apply(Patch::ObjectReplace { id, content })?;
    }
    crate::take::list_packs(tx, p.pack.as_deref())?;
    if let Some(seed) = base {
        tx.report_seed(seed)?;
    }
    Ok(Outcome::value(json!({ "swapped": p.ids })))
}

// ---- symbol.renew ------------------------------------------------------------------------------

/// Writes the whole map: any object may name a symbol, and only the packs say which are renamed.
fn renew_deps(_: &Value, _: Option<&Map>) -> ReadWriteSet {
    ReadWriteSet::edits(Keys::whole_map(), 0)
}

/// Every choice of a symbol `payload` holds.
fn choices(payload: &mut Payload) -> Vec<&mut SymbolChoice> {
    fn of(mix: &mut [fantasymapcraft_doc::MixItem]) -> impl Iterator<Item = &mut SymbolChoice> {
        mix.iter_mut().map(|m| &mut m.symbol)
    }
    match payload {
        Payload::Instance { choice, .. } => vec![choice],
        Payload::FillArea(fill) => of(&mut fill.mix).collect(),
        Payload::Line(line) => line.houses.iter_mut().flat_map(|h| &mut h.rows).flat_map(|row| of(&mut row.style.mix)).collect(),
        Payload::Quarter(q) => of(&mut q.style.mix).chain(of(&mut q.backs.mix)).chain(of(&mut q.trees.mix)).collect(),
        Payload::Wall(wall) => vec![&mut wall.tower, &mut wall.gate],
        _ => Vec::new(),
    }
}

/// See the spec's summary: what is drawn stays, and the map names what is drawn.
fn renew(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    parse_params::<Renew>(params)?;
    let map = tx.map()?;
    let (mut staged, mut renamed, mut left, mut locked) = (Vec::new(), 0u64, 0u64, 0u64);
    for (n, object) in map.objects().iter().enumerate() {
        if n % 1024 == 0 && tx.cancel().is_cancelled() {
            return Err(ToolError::Cancelled);
        }
        // Those that can hold none are not copied: a painted land is large.
        let may = match object.payload() {
            Payload::Instance { choice, .. } => matches!(choice, SymbolChoice::Pinned { .. }),
            Payload::FillArea(_) | Payload::Line(_) | Payload::Quarter(_) | Payload::Wall(_) => true,
            _ => false,
        };
        if !may {
            continue;
        }
        let mut content = object.content().clone();
        let mut of_this = 0u64;
        for choice in choices(&mut content.payload) {
            let SymbolChoice::Pinned { pack, symbol } = choice else { continue };
            match pinned(tx.packs(), pack, symbol) {
                Ok((from, _)) => {
                    let now = pack_ref(from)?;
                    if *pack != now {
                        *pack = now;
                        of_this = of_this.saturating_add(1);
                    }
                }
                Err(_) => left = left.saturating_add(1),
            }
        }
        if of_this == 0 {
            continue;
        }
        if check_unlocked(map, object.id()).is_err() {
            locked = locked.saturating_add(of_this);
        } else {
            renamed = renamed.saturating_add(of_this);
            staged.push((object.id(), content));
        }
    }
    // Each is shown by the very drawing it names from now on, so no house, fill or tower moves for it.
    tx.changes_nothing_drawn()?;
    for (id, content) in staged {
        tx.apply(Patch::ObjectReplace { id, content })?;
    }
    let mut outcome = Outcome::value(json!({ "renamed": renamed, "left": left, "locked": locked }));
    if renamed == 0 {
        outcome.notices.push(Message::new("Every symbol that can be is named as it is drawn now already; nothing changed."));
    }
    if locked > 0 {
        outcome.notices.push(Message::plural("{n} symbol is locked and was left as it was.", "{n} symbols are locked and were left as they were.", locked));
    }
    Ok(outcome)
}

// ---- object.restyle ----------------------------------------------------------------------------

fn restyle_deps(p: &Value, map: Option<&Map>) -> ReadWriteSet {
    parse_params::<Restyle>(p).map_or_else(|_| ReadWriteSet::default(), |p| objects_deps(&p.ids, map))
}

/// What a restyle sets: one role's own colour, one role back to the look, or every role back.
enum Change {
    Set(Role, Colour),
    Reset(Role),
    ResetAll,
}

fn restyle(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<Restyle>(params)?;
    let map = tx.map()?;
    let look = tx.look()?;
    let mode = look.mode;
    let role = p.role.as_deref().map(|r| Role::parse(r).map_err(|_| fantasymapcraft_engine::invalid!("role", "is not a colour role"))).transpose()?;
    let change = match (role, &p.colour) {
        (Some(role), Some(c)) => Change::Set(role, Colour::parse(c).map_err(|_| fantasymapcraft_engine::invalid!("colour", "must be #rrggbb or #rrggbbaa"))?),
        (Some(role), None) => Change::Reset(role),
        (None, _) => Change::ResetAll,
    };
    if let Change::Set(role, colour) = &change {
        check_opaque(mode, *role, *colour)?;
    }
    let mut work = fantasymapcraft_derive::Work::new(
        fantasymapcraft_derive::Budget::new(fantasymapcraft_engine::dependents::WORK_ALLOWANCE).map_err(|e| ToolError::from_explain(&e))?,
        tx.cancel(),
        tx.progress(),
    );
    // Every object is checked and its new style worked out before anything is staged.
    let (mut staged, mut changed, mut unchanged) = (Vec::with_capacity(p.ids.len().min(MAX_IDS)), Vec::new(), Vec::new());
    // Those not painted in the role, and what the first of them says.
    let (mut without, mut why) = (Vec::new(), None);
    for &raw in &p.ids {
        let (object, content) = coloured(map, raw)?;
        let mut style = match &change {
            Change::ResetAll => Default::default(),
            Change::Set(role, _) | Change::Reset(role) => {
                let line = !matches!(content.payload, Payload::Instance { .. });
                let roles = match &content.payload {
                    Payload::Line(_) | Payload::Painted { .. } => fantasymapcraft_derive::line_roles(look, map, object),
                    Payload::Instance { choice, .. } => fantasymapcraft_derive::symbol_roles(tx.packs(), look, Some(map), choice, &content.style, &mut work)
                        .map_err(|e| ToolError::from_explain(&e))?,
                    _ => None,
                }
                .ok_or_else(|| {
                    ToolError::Failed(Message::new("Object {id}'s symbol is not loaded, so it has no colours to change.").with("id", lit(raw.to_string())))
                })?;
                let key = role_key(*role)?;
                let has = roles.iter().any(|r| r.role == *role);
                match &change {
                    Change::Set(_, colour) if has && line && colour.0[3] != u8::MAX => {
                        return Err(ToolError::Failed(Message::new("A road's, river's or lake's colour is opaque: give #rrggbb.")));
                    }
                    Change::Set(_, colour) if has => content.style.with_colour(key, colour.0).map_err(|e| ToolError::from_explain(&e))?,
                    // A colour stored for a role the symbol no longer paints (another variant)
                    // can still be reset.
                    Change::Reset(_) if has || content.style.colours.iter().any(|c| c.role == key) => content.style.without_colour(&key),
                    _ => {
                        let names = roles.iter().map(|r| r.role.as_str()).collect::<Vec<_>>().join(", ");
                        without.push(raw);
                        why.get_or_insert_with(|| {
                            Message::new("Object {id} has no {role} colour; its colour roles are: {roles}.")
                                .with("id", lit(raw.to_string()))
                                .with("role", lit(role.as_str()))
                                .with("roles", lit(names))
                        });
                        continue;
                    }
                }
            }
        };
        let shaded = match (&change, &content.payload) {
            (Change::Set(role, _) | Change::Reset(role), Payload::Instance { choice, .. }) if p.with_shade => {
                let to = if let Change::Set(_, colour) = &change { Some(*colour) } else { None };
                fantasymapcraft_derive::shaded_sides(tx.packs(), look, Some(map), (choice, &content.style), (*role, to), &mut work)
                    .map_err(|e| ToolError::from_explain(&e))?
            }
            _ => Vec::new(),
        };
        for (side, colour) in shaded {
            style = match colour {
                Some(colour) => style.with_colour(role_key(side)?, colour.0).map_err(|e| ToolError::from_explain(&e))?,
                None => style.without_colour(&role_key(side)?),
            };
        }
        // In a fill whose mix gives colours, one chosen by hand is told apart, so that it stays when the mix changes: the colour
        // it has already too, and the look's.
        let mix_coloured = map.object(object).is_some_and(|o| crate::scatter::in_coloured_mix(map, o));
        let to_mark = mix_coloured && matches!(&content.payload, Payload::Instance { placement, .. } if !placement.coloured);
        if to_mark {
            let mut content = content;
            if let Payload::Instance { placement, .. } = &mut content.payload {
                placement.coloured = true;
            }
            changed.push(raw);
            staged.push(Patch::ObjectReplace { id: object, content: ObjectContent { style, ..content } });
        } else if style == content.style {
            unchanged.push(raw);
        } else {
            changed.push(raw);
            staged.push(Patch::ObjectStyle { id: object, style });
        }
    }
    if let Some(why) = &why
        && changed.is_empty()
        && unchanged.is_empty()
    {
        return Err(ToolError::Failed(why.clone()));
    }
    for patch in staged {
        tx.apply(patch)?;
    }
    let mut outcome = Outcome::value(json!({ "restyled": changed, "unchanged": unchanged }));
    if !without.is_empty() {
        outcome.notices.push(Message::plural(
            "{n} object is not painted in that colour and was left as it is.",
            "{n} objects are not painted in that colour and were left as they are.",
            u64::try_from(without.len()).unwrap_or(u64::MAX),
        ));
        outcome.value["without"] = json!(without);
    }
    if changed.is_empty() {
        outcome.notices.push(Message::new("Everything that takes those colours already has them; nothing changed."));
    }
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where a symbol goes when no layer is given: a sea monster over the sea with the compass, never among the hills, where an
    /// animal or a creature of the land stands; on a City map there is no such layer to choose.
    #[test]
    fn a_sea_monster_goes_to_finish_and_a_land_animal_to_terrain() {
        assert_eq!(core_for(MapKind::World, "ornament.sea.serpent"), CoreKind::WorldFinish);
        for slot in ["ornament.land.elk", "ornament.creature.dragon", "terrain.hill"] {
            assert_eq!(core_for(MapKind::World, slot), CoreKind::WorldTerrain, "{slot}");
        }
        assert_eq!(core_for(MapKind::City, "ornament.sea.serpent"), default_core(MapKind::City));
        // What the command says it will touch holds the layer it writes, whatever kind an item turns out to be.
        let r = crate::registry().unwrap();
        let mut s = fantasymapcraft_engine::Session::new();
        let (cancel, progress) = (fantasymapcraft_derive::CancelToken::new(), fantasymapcraft_derive::NoProgress);
        r.invoke(&mut s, "map.new", json!({"kind":"world"}), &Authority::without_files(fantasymapcraft_engine::Caller::Mcp), &cancel, &progress).unwrap();
        let deps = place_deps(&json!({"item":"sea-serpent.1","x":0,"y":0}), s.map());
        assert!([CoreKind::WorldFinish, CoreKind::WorldTerrain].into_iter().all(|core| deps.writes.contains(Key::Core(core))));
    }

    /// #475: `symbol.used` on a map too large to count within its work stops and answers with
    /// what it read, saying how far it got, instead of failing whole: every count is at most the
    /// whole map's, and the objects read are fewer than the map has. Cancelling still fails it.
    #[test]
    fn the_used_count_past_its_work_is_partial_and_says_how_far_it_got() {
        use fantasymapcraft_derive::{Budget, CancelToken, NoProgress, Work};
        use fantasymapcraft_engine::{Caller, Session};
        let r = crate::registry().unwrap();
        let look = fantasymapcraft_engine::looks::development(MapKind::World).unwrap();
        let mut s = Session::new().with_look(look).with_packs(crate::packs::development_packs().unwrap());
        let call = |s: &mut Session, name: &str, p: Value| {
            r.invoke(s, name, p, &Authority::without_files(Caller::Mcp), &CancelToken::new(), &NoProgress).unwrap();
        };
        call(&mut s, "map.new", json!({"kind":"world"}));
        for (i, slot) in ["terrain.mountain", "terrain.hill", "terrain.mountain", "settlement.town", "terrain.hill", "terrain.mountain"].iter().enumerate() {
            call(&mut s, "symbol.place", json!({"slot": slot, "x": 10 * i, "y": 10}));
        }
        let map = s.map().unwrap();
        let cancel = CancelToken::new();
        let mut roomy = Work::new(Budget::default(), &cancel, &NoProgress);
        let whole = count_used(map, s.packs(), s.look(), &mut roomy).unwrap();
        assert_eq!(whole.read, whole.objects, "with room, every object is read");
        assert!(!whole.slots.slots.is_empty());
        let mut tight = Work::new(Budget::new(roomy.spent() / 2).unwrap(), &cancel, &NoProgress);
        let part = count_used(map, s.packs(), s.look(), &mut tight).unwrap();
        assert!(part.read < part.objects, "the walk stopped short: {} of {}", part.read, part.objects);
        assert_eq!(part.objects, whole.objects);
        for (slot, usage) in &part.slots.slots {
            let all = whole.slots.slots.get(slot).expect("a slot counted is used");
            assert!(usage.placed <= all.placed && usage.fills <= all.fills, "{slot}: part of the count");
        }
        let total = |c: &Counted| c.slots.slots.values().map(|u| u.placed).sum::<u64>();
        assert!(total(&part) < total(&whole), "fewer symbols were counted");
        cancel.cancel();
        let mut cancelled = Work::new(Budget::default(), &cancel, &NoProgress);
        assert!(count_used(map, s.packs(), s.look(), &mut cancelled).is_err(), "a cancelled count fails");
    }

    /// `symbol.used`'s cap keeps the first slots in byte order with their whole counts, whatever
    /// order the map gives them in, and says it dropped others.
    #[test]
    fn the_used_slots_cap_keeps_the_first_slots_with_their_whole_counts() {
        let refs = ["e", "b", "d", "a", "e", "c", "b", "a", "d", "c", "a", "b"];
        let mut all = std::collections::BTreeMap::<String, Usage>::new();
        let mut capped = FirstSlots::new(3);
        for (i, slot) in refs.iter().enumerate() {
            let fill = i % 3 == 0;
            capped.count((*slot).to_owned(), fill);
            let u = all.entry((*slot).to_owned()).or_default();
            if fill { u.fills += 1 } else { u.placed += 1 }
        }
        let first: Vec<_> = all.into_iter().take(3).collect();
        assert_eq!(capped.slots.into_iter().collect::<Vec<_>>(), first);
        assert!(capped.truncated);
        let mut roomy = FirstSlots::new(8);
        for slot in refs {
            roomy.count(slot.to_owned(), false);
        }
        assert!(!roomy.truncated, "nothing was dropped");
    }
}
