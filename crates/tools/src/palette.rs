//! The map's palette (#787, D251): the user's own colours, kept with the map under names, beside
//! the map's colours (`look.colours`) and the balanced mix ([`fantasymapcraft_derive::BALANCED_MIX`]).
//!
//! `look.keep_colour` adds a colour or changes one, `look.drop_colour` takes one away, `look.palette`
//! lists them with how much of the map is painted in each. A symbol painted in a kept colour holds
//! the colour's value, not its name: changing the colour leaves it as it is unless the change is
//! asked to be followed (`follow`, D251 2a: asked each time), when every symbol painted in the old
//! colour, and every colour of the map's own in it, takes the new one in the same undo step.
//! Objects that are locked, or in a locked layer, keep theirs; the answer counts them.

use std::collections::{BTreeMap, BTreeSet};

use fantasymapcraft_base::{Arg, Message, ObjectId};
use fantasymapcraft_derive::{Budget, Work};
use fantasymapcraft_doc::{LookOverrides, Map, MapLook, OwnColour, Payload, RoleColour, StyleOverrides, SymbolChoice};
use fantasymapcraft_engine::tool::{Area, Effects, ModeSet, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use fantasymapcraft_engine::{Authority, Key, Keys, ReadWriteSet, ToolError, Tx};
use fantasymapcraft_format::Patch;
use fantasymapcraft_pack::Colour;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

pub const SPECS: &[ToolSpec] = &[
    ToolSpec {
        id: "look.keep_colour",
        title: "Keep a colour",
        summary: "Keeps a colour of your own with the map under a name, or with `was` changes the one of that name (its name, its colour or both), in one undo step. With `follow`, everything painted in the old colour takes the new one in the same step: symbols painted in it and colours of the map's own. Locked objects, those in a locked layer and those of a locked fill keep theirs and are counted (`locked_kept`); `repainted` counts what changed and `repainted_ids` names up to 1024 of them. Without it they keep the old colour. At most 64 colours, names unique whatever their case.",
        beginner: "Save a colour with the map under a name, to paint with again.",
        area: Area::Look,
        modes: ModeSet::ALL,
        effects: Effects::EDITS,
        params: Params::of::<KeepColour>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: keep_deps,
        run: keep,
    },
    ToolSpec {
        id: "look.palette",
        title: "Palette",
        summary: "Lists the colours you kept with the map (`yours`), each with how many objects are painted in it (`uses`), and the balanced mix of twelve colours offered beside them (`mix`). The map's own colours by role are in look.colours.",
        beginner: "See the colours kept with this map.",
        area: Area::Look,
        modes: ModeSet::ALL,
        effects: Effects::READ_ONLY,
        params: Params::of::<ListPalette>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: ReadWriteSet::reads_map,
        run: list,
    },
    ToolSpec {
        id: "look.drop_colour",
        title: "Remove a kept colour",
        summary: "Takes a colour you kept off the map's palette, in one undo step. What is painted in it keeps the colour.",
        beginner: "Take a saved colour off the palette.",
        area: Area::Look,
        modes: ModeSet::ALL,
        effects: Effects::EDITS,
        params: Params::of::<RemoveColour>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: settings_deps,
        run: remove,
    },
];

/// `look.keep_colour`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KeepColour {
    /// The colour's name: 1 to 32 characters on one line.
    pub name: String,
    /// `#rrggbb`.
    pub colour: String,
    /// The name of the kept colour to change; left out, a new one is kept.
    #[serde(default)]
    pub was: Option<String>,
    /// Repaint what is painted in the old colour (with `was`).
    #[serde(default)]
    pub follow: bool,
}

impl KeepColour {
    fn parsed(&self) -> Result<OwnColour, ToolError> {
        let Colour([r, g, b, a]) = Colour::parse(&self.colour).map_err(|_| fantasymapcraft_engine::invalid!("colour", "must be #rrggbb"))?;
        if a != u8::MAX {
            return Err(fantasymapcraft_engine::invalid!("colour", "must be opaque"));
        }
        let colour = OwnColour { name: self.name.trim().to_owned(), rgb: [r, g, b] };
        colour.validate().map_err(|_| fantasymapcraft_engine::invalid!("name", "must be 1 to 32 characters on one line"))?;
        if self.follow && self.was.is_none() {
            return Err(fantasymapcraft_engine::invalid!("follow", "needs `was`, the colour to change"));
        }
        Ok(colour)
    }
}

impl ParamType for KeepColour {
    fn check(&self) -> Result<(), ToolError> {
        self.parsed().map(drop)
    }
}

/// `look.drop_colour`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RemoveColour {
    /// The kept colour's name.
    pub name: String,
}

impl ParamType for RemoveColour {
    fn check(&self) -> Result<(), ToolError> {
        Ok(())
    }
}

/// `look.palette`'s parameters: none.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListPalette {}

impl ParamType for ListPalette {
    fn check(&self) -> Result<(), ToolError> {
        Ok(())
    }
}

fn settings_deps(_: &Value, _: Option<&Map>) -> ReadWriteSet {
    ReadWriteSet::edits(Keys::of([Key::Settings]), 0)
}

/// The settings alone, or the whole map when what is painted in the colour follows it.
fn keep_deps(p: &Value, _: Option<&Map>) -> ReadWriteSet {
    match parse_params::<KeepColour>(p) {
        Ok(p) if !p.follow => settings_deps(&Value::Null, None),
        _ => ReadWriteSet::edits(Keys::whole_map(), 0),
    }
}

fn hex(rgb: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2])
}

fn opaque([r, g, b]: [u8; 3]) -> [u8; 4] {
    [r, g, b, u8::MAX]
}

fn unknown(name: &str) -> ToolError {
    ToolError::Failed(Message::new("The palette has no colour named {name}.").with("name", Arg::Literal(name.to_owned())))
}

/// `colours` with every colour `from` painted `to` instead.
fn repainted(colours: &[RoleColour], from: [u8; 4], to: [u8; 4]) -> Option<Vec<RoleColour>> {
    colours.iter().any(|c| c.rgba == from).then(|| colours.iter().map(|c| RoleColour { rgba: if c.rgba == from { to } else { c.rgba }, ..c.clone() }).collect())
}

/// The most ids a follow names in its answer; it counts all.
const NAMED: usize = crate::object::MAX_IDS;

/// The objects a lock keeps as they are: locked themselves, or in a locked layer.
fn locked(map: &Map) -> BTreeSet<ObjectId> {
    let mut out: BTreeSet<ObjectId> = map.objects().iter().filter(|o| o.locked()).map(|o| o.id()).collect();
    for core in map.layers() {
        for node in &core.nodes {
            if core.is_locked(node.id) {
                out.extend(node.objects().iter().copied());
            }
        }
    }
    out
}

/// Whether `object` paints `rgba` as a colour of its own, or a fill's mix gives it: a tombstone paints nothing.
fn paints(object: &fantasymapcraft_doc::Object, rgba: [u8; 4]) -> bool {
    let tombstone = matches!(object.payload(), Payload::Instance { placement, .. } if placement.tombstone);
    let of = |style: &StyleOverrides| style.colours.iter().any(|c| c.rgba == rgba);
    !tombstone && (of(&object.content().style) || matches!(object.payload(), Payload::FillArea(f) if f.mix.iter().any(|m| of(&m.style))))
}

/// The objects painted in `rgb` that a follow repaints, and how many a lock keeps as they are:
/// locked, in a locked layer, or of a locked fill (D54, as `object.restyle` refuses them).
pub fn painted(map: &Map, rgb: [u8; 3]) -> (Vec<ObjectId>, usize) {
    let (rgba, locks) = (opaque(rgb), locked(map));
    let (mut free, mut kept) = (Vec::new(), 0);
    for object in map.objects().iter().filter(|o| paints(o, rgba)) {
        let held = locks.contains(&object.id()) || crate::object::fill_owner(map, object).is_some_and(|f| locks.contains(&f));
        if held {
            kept += 1;
        } else {
            free.push(object.id());
        }
    }
    (free, kept)
}

/// Gives the shaded sides of `style` that were made from the colour `from` ([`crate::symbol::main_colour`]) those made from `to`, so a mountain
/// painted in a colour stays of one piece; a side the user coloured apart keeps its colour. `made` holds the sides known by role and colour.
fn reshaded(
    tx: &Tx<'_>,
    choice: &SymbolChoice,
    mut colours: Vec<RoleColour>,
    [from, to]: [[u8; 4]; 2],
    made: &mut BTreeMap<(String, [u8; 4]), [u8; 4]>,
    work: &mut Work<'_>,
) -> Result<Vec<RoleColour>, ToolError> {
    let key = |c: &RoleColour| (c.role.as_str().to_owned(), c.rgba);
    let others = |colours: &[RoleColour], made: &BTreeMap<_, _>| colours.iter().any(|c| c.rgba != to && !made.contains_key(&key(c)));
    if tx.look().is_ok() && others(&colours, made) {
        let sides = |rgba, work: &mut Work<'_>| crate::symbol::main_colour(tx, choice, rgba, work).map(|s| s.map(|s| s.colours).unwrap_or_default());
        let (was, now) = (sides(from, work)?, sides(to, work)?);
        made.extend(was.iter().filter(|c| c.rgba != from).filter_map(|c| Some((key(c), now.iter().find(|n| n.role == c.role)?.rgba))));
    }
    for c in &mut colours {
        if let Some(&rgba) = made.get(&key(c)) {
            c.rgba = rgba;
        }
    }
    Ok(colours)
}

fn keep(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<KeepColour>(params)?;
    let new = p.parsed()?;
    let map = tx.map()?;
    let mut settings = map.settings().clone();
    let mut list = settings.own_colours().to_vec();
    let at = match &p.was {
        Some(was) => Some(list.iter().position(|c| c.is_named(was)).ok_or_else(|| unknown(was))?),
        None => None,
    };
    if list.iter().enumerate().any(|(i, c)| Some(i) != at && c.is_named(&new.name)) {
        return Err(ToolError::Failed(
            Message::new("The palette already has a colour named {name}; give this one another name.").with("name", Arg::Literal(new.name.clone())),
        ));
    }
    let old = at.and_then(|i| list.get(i)).map(|c| c.rgb);
    match at {
        Some(i) => list[i] = new.clone(),
        None if list.len() as u64 >= OwnColour::MAX => {
            return Err(ToolError::Failed(
                Message::new("The palette keeps at most {max} colours; remove one first.").with("max", Arg::Literal(OwnColour::MAX.to_string())),
            ));
        }
        None => list.push(new.clone()),
    }
    let (mut repainted_ids, mut kept_locked, mut look) = (Vec::new(), 0u64, None);
    if let Some(old) = old.filter(|o| p.follow && *o != new.rgb) {
        let (from, to) = (opaque(old), opaque(new.rgb));
        let (free, kept) = painted(map, old);
        let mut made = BTreeMap::new();
        let budget = Budget::new(fantasymapcraft_engine::dependents::WORK_ALLOWANCE).map_err(|e| ToolError::from_explain(&e))?;
        let mut work = Work::new(budget, tx.cancel(), tx.progress());
        kept_locked = kept as u64;
        for (i, id) in free.into_iter().enumerate() {
            if i % 1024 == 0 && tx.cancel().is_cancelled() {
                return Err(ToolError::Cancelled);
            }
            let Some(mut content) = map.object(id).map(|o| o.content().clone()) else { continue };
            if let Some(mut colours) = repainted(&content.style.colours, from, to) {
                if let Payload::Instance { choice, .. } = &content.payload {
                    colours = reshaded(tx, choice, colours, [from, to], &mut made, &mut work)?;
                }
                content.style = StyleOverrides { colours };
            }
            if let Payload::FillArea(fill) = &mut content.payload {
                for m in &mut fill.mix {
                    if let Some(colours) = repainted(&m.style.colours, from, to) {
                        m.style = StyleOverrides { colours: reshaded(tx, &m.symbol, colours, [from, to], &mut made, &mut work)? };
                    }
                }
            }
            repainted_ids.push((id, content));
        }
        let own = &map.look().overrides;
        if let Some(colours) = repainted(&own.colours, from, to) {
            look = Some((MapLook { overrides: LookOverrides { colours, ..own.clone() }, ..map.look().clone() }, map.packs().to_vec()));
        }
    }
    let changed = settings.own_colours() != list.as_slice() || !repainted_ids.is_empty() || look.is_some();
    settings.colours = (!list.is_empty()).then(|| std::sync::Arc::new(list));
    let ids: Vec<u64> = repainted_ids.iter().take(NAMED).map(|(id, _)| id.raw()).collect();
    let count = repainted_ids.len();
    let map_colours = look.is_some();
    if changed {
        tx.apply(Patch::Settings { settings })?;
        for (id, content) in repainted_ids {
            let fill = matches!(content.payload, Payload::FillArea(_));
            tx.apply(if fill { Patch::ObjectReplace { id, content } } else { Patch::ObjectStyle { id, style: content.style } })?;
        }
        if let Some((look, packs)) = look {
            tx.apply(Patch::Look { look, packs })?;
        }
    }
    let mut out = Outcome::value(json!({
        "name": new.name, "colour": hex(new.rgb), "changed": changed,
        "repainted": count, "repainted_ids": ids, "map_colours_repainted": map_colours, "locked_kept": kept_locked,
    }));
    if kept_locked > 0 {
        out.notices.push(
            Message::new("{count} locked objects keep the old colour; unlock them to repaint them.").with("count", Arg::Literal(kept_locked.to_string())),
        );
    }
    Ok(out)
}

fn remove(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<RemoveColour>(params)?;
    let mut settings = tx.map()?.settings().clone();
    let mut list = settings.own_colours().to_vec();
    let at = list.iter().position(|c| c.is_named(&p.name)).ok_or_else(|| unknown(&p.name))?;
    let gone = list.remove(at);
    settings.colours = (!list.is_empty()).then(|| std::sync::Arc::new(list));
    tx.apply(Patch::Settings { settings })?;
    Ok(Outcome::value(json!({ "removed": gone.name, "colour": hex(gone.rgb) })))
}

fn list(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    parse_params::<ListPalette>(params)?;
    let map = tx.map()?;
    let yours: Vec<Value> = map
        .settings()
        .own_colours()
        .iter()
        .map(|c| {
            let rgba = opaque(c.rgb);
            let uses = map.objects().iter().filter(|o| paints(o, rgba)).count();
            json!({ "name": c.name, "colour": hex(c.rgb), "uses": uses })
        })
        .collect();
    let mix: Vec<Value> = fantasymapcraft_derive::BALANCED_MIX.iter().map(|(name, rgb)| json!({ "name": name, "colour": hex(*rgb) })).collect();
    Ok(Outcome::value(json!({ "yours": yours, "mix": mix })))
}
