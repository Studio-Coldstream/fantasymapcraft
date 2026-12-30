//! What a map takes from a pack that a person names for it: a kind of thing (a slot) or one drawing (docs/map-format.md §4.4).
//!
//! | The kind | The map gets |
//! |---|---|
//! | is drawn from that pack already | the kind, by its slot |
//! | is drawn from no pack | the kind, and the pack at the end of those the map is filled from ([`joined`]), where it changes nothing else |
//! | is drawn from another pack, or the map takes no more packs | that pack's own drawings, each by itself ([`Drawn::Each`]) |
//!
//! So nothing the map has is drawn otherwise. A pack made by others that is named by a drawing stands in the map's list of packs too
//! ([`list_packs`]), for the name it gave itself is kept there, for whoever opens the map without it. All of it is one edit with what is placed.

use std::sync::Arc;

use fantasymapcraft_base::{Arg, Message};
use fantasymapcraft_derive::{map_look, map_packs};
use fantasymapcraft_doc::{Map, MapLook, PackRef, look::MAX_FILLED_FROM, map::MAX_PACKS};
use fantasymapcraft_engine::tx::Keys;
use fantasymapcraft_engine::{Loaded, ReadWriteSet, ToolError, Tx};
use fantasymapcraft_format::Patch;
use fantasymapcraft_pack::{ItemId, Mode, Pack, PackId, SlotId};

use crate::symbol::{chosen_pack, listed_ref, mode_of, refuse_kept};

/// How a map draws a kind of thing that is asked of a pack.
pub(crate) enum Drawn {
    /// From that very pack: the slot says it.
    BySlot,
    /// From no pack.
    Nowhere,
    /// From another: these are the pack's own drawings of it, in id order, each as likely as its weight.
    Each(Vec<(ItemId, u64)>),
}

/// The loaded pack `id` as `map` takes from it, and how the map draws `slot` beside it. Refused when the pack has no such thing for maps of
/// this kind, or keeps it only for maps that have it.
pub(crate) fn from_pack<'p>(map: &Map, loaded: Loaded<'p>, slot: &SlotId, id: &PackId) -> Result<(&'p Arc<Pack>, Drawn), ToolError> {
    let mode = mode_of(map.kind());
    let packs = loaded.packs;
    let pack = chosen_pack(map, loaded, id)?;
    let drawings = drawings(pack, slot, mode);
    if drawings.is_empty() {
        let text = Message::new("Package {pack} has no symbol for slot {slot} in {mode} maps: list the package without a slot to see what it has.");
        let lit = |s: &str| Arg::Literal(s.to_owned());
        return Err(ToolError::Failed(text.with("pack", lit(id.as_str())).with("slot", lit(slot.as_str())).with("mode", lit(mode.id()))));
    }
    refuse_kept(slot, pack.instead_of(slot.as_str()))?;
    let look = map_look(map, packs);
    let gives = |p: &Arc<Pack>| !p.fills(slot, mode, look.and_then(|l| p.look_theme(l))).is_empty();
    let drawn = match map_packs(map, packs, look).iter().find(|p| gives(p)) {
        Some(giver) if Arc::ptr_eq(giver, pack) => Drawn::BySlot,
        Some(_) => Drawn::Each(drawings),
        None => Drawn::Nowhere,
    };
    Ok((pack, drawn))
}

/// `pack`'s drawings of `slot` for maps of `mode`, with their weights.
pub(crate) fn drawings(pack: &Pack, slot: &SlotId, mode: Mode) -> Vec<(ItemId, u64)> {
    pack.fills(slot, mode, None).into_iter().map(|s| (s.id().clone(), u64::from(s.info().weight.max(1)))).collect()
}

/// The map's look and list of packs with `pack` as the last it is filled from; `None` where it is that already, the map takes no more, or
/// names none to be filled from (a map from development, which is filled from all of ours).
pub(crate) fn joined(map: &Map, pack: &Pack) -> Result<Option<(MapLook, Vec<PackRef>)>, ToolError> {
    let filled = &map.look().filled_from;
    let id = pack.manifest().id.as_str();
    if filled.is_empty() || filled.iter().any(|f| f.as_str() == id) || u64::try_from(filled.len()).is_ok_and(|n| n >= MAX_FILLED_FROM) {
        return Ok(None);
    }
    let packs = match with_pack(map, pack)? {
        Some(packs) => packs,
        None if map.packs().iter().any(|r| r.id.as_str() == id) => map.packs().to_vec(),
        None => return Ok(None),
    };
    let mut look = map.look().clone();
    look.filled_from.push(listed_ref(pack)?.id);
    Ok(Some((look, packs)))
}

/// The map's list of packs with `pack` in it; `None` where one of its id is there, whatever its version, or there is no more room.
fn with_pack(map: &Map, pack: &Pack) -> Result<Option<Vec<PackRef>>, ToolError> {
    listed_with(map.packs(), pack)
}

/// [`with_pack`], of the list `listed`.
fn listed_with(listed: &[PackRef], pack: &Pack) -> Result<Option<Vec<PackRef>>, ToolError> {
    let reference = listed_ref(pack)?;
    let mut packs = listed.to_vec();
    match packs.binary_search_by(|r| r.id.cmp(&reference.id)) {
        Err(at) if u64::try_from(packs.len()).is_ok_and(|n| n < MAX_PACKS) => {
            packs.insert(at, reference);
            Ok(Some(packs))
        }
        _ => Ok(None),
    }
}

/// Makes the map draw `slot` from the pack `id` by its slot where it draws it from none and can ([`joined`]).
pub(crate) fn join(tx: &mut Tx<'_>, slot: &SlotId, id: &PackId) -> Result<(), ToolError> {
    let map = tx.map()?;
    let (pack, Drawn::Nowhere) = from_pack(map, tx.loaded(), slot, id)? else { return Ok(()) };
    let Some((look, packs)) = joined(map, pack)? else { return Ok(()) };
    // A pack that is not here may have the kind, and then none after it is asked: this one's drawings are named one by one instead.
    let with = map.with_look(look.clone(), packs.clone()).map_err(|e| ToolError::from_explain(&e))?;
    if matches!(from_pack(&with, tx.loaded(), slot, id)?, (_, Drawn::BySlot)) {
        tx.apply(Patch::Look { look, packs })?;
    }
    Ok(())
}

/// Lists those of the packs `named` that others made, once what they gave is on the map: their own names come with it.
pub(crate) fn list_packs<'a>(tx: &mut Tx<'_>, named: impl IntoIterator<Item = &'a str>) -> Result<(), ToolError> {
    for id in named {
        let map = tx.map()?;
        if !is_new(map, id) {
            continue;
        }
        let Some(pack) = PackId::new(id).ok().and_then(|id| chosen_pack(map, tx.loaded(), &id).ok()) else { continue };
        if let Some(packs) = with_pack(map, pack)? {
            let look = map.look().clone();
            tx.apply(Patch::Look { look, packs })?;
        }
    }
    Ok(())
}

/// The map's list of packs with those of the packs `named` that are loaded: what is drawn as a thing of one (`drawn_as`) must have it there.
pub(crate) fn packs_with<'a>(map: &Map, loaded: Loaded<'_>, named: impl IntoIterator<Item = &'a str>) -> Result<Vec<PackRef>, ToolError> {
    let mut packs = map.packs().to_vec();
    for id in named {
        let Some(pack) = PackId::new(id).ok().and_then(|id| chosen_pack(map, loaded, &id).ok()) else { continue };
        packs = listed_with(&packs, pack)?.unwrap_or(packs);
    }
    Ok(packs)
}

/// Whether `id` is a pack made by others that `map` does not list.
fn is_new(map: &Map, id: &str) -> bool {
    id.contains('.') && !map.packs().iter().any(|r| r.id.as_str() == id)
}

/// `set`, an edit's reads and writes, and all of the map where it names one of the packs `named` for the first time ([`list_packs`]).
pub(crate) fn naming<'a>(set: ReadWriteSet, map: Option<&Map>, named: impl IntoIterator<Item = &'a str>) -> ReadWriteSet {
    if !map.is_some_and(|map| named.into_iter().any(|id| is_new(map, id))) {
        return set;
    }
    ReadWriteSet { writes: Keys::whole_map(), ..set }
}

/// Whether [`join`] may change what `map` is filled from for the pack `id`.
pub(crate) fn may_join(map: &Map, id: &str) -> bool {
    let filled = &map.look().filled_from;
    !filled.is_empty() && !filled.iter().any(|f| f.as_str() == id)
}
