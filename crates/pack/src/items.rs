//! One resolver for a symbol a map names by its exact drawing: an item of an exact pack ([`PackKey`]).
//! Drawing, picking, counting, fills and sprays, landmarks and the commands all ask here (#992).
//!
//! **The rule.**
//!
//! 1. The exact pack, when it is loaded, says it all: its symbol of that id, or none.
//! 2. Otherwise a loaded pack of the same id and a **higher version** that may speak for it ([`Pack::may_speak_for`]) stands in, for this one symbol,
//!    when its own record says that its drawing is the one the map's pack held
//!    ([`Pack::same_in`], [`Pack::same_drawing`]). Of several, the newest, when what they
//!    hold is the same; when two that both claim it differ, one of them is wrong and none is taken
//!    ([`PackError::ItemConflict`]), as differing brushes are refused. Load order never decides.
//! 3. Otherwise the newest of those versions stands in with **another drawing**, where its own record declares that its
//!    symbol of that id takes the place of the one the map's pack held ([`Pack::replaces_in`]). [`Found::redrawn`]
//!    says so, for whoever draws it to say. Two contents of that version that differ are a conflict here too.
//! 4. Otherwise nothing does ([`PackError::ItemMissing`]): a symbol drawn anew with no such declaration, one taken out and one
//!    whose pack keeps no record are all missing, and said to be.
//!
//! The proof is of the drawing: its geometry, parts, roles, anchor, footprint, placed size, and what
//! its own pack paints those roles with where the map's look does not. The look itself is not part of
//! it, as it is not for a symbol placed by slot.
//!
//! **A stated limit.** The record is the word of the pack's author. For this repository's packs
//! `packtool` derives it from the history and checks it; nothing checks another author's. A program
//! can tell that a record is well formed, not that it is true, so a pack of the same id with a false
//! record would stand in with another drawing, as a pack of the same id already decides how every
//! symbol placed by slot is drawn.

use crate::{ItemId, Pack, PackError, PackKey, Symbol};

/// A symbol a map names by its exact drawing, as [`resolve_item`] finds it.
#[derive(Clone, Copy, Debug)]
pub struct Found<'a> {
    /// The loaded pack it is taken from.
    pub pack: &'a Pack,
    pub symbol: &'a Symbol,
    /// It is not the drawing the map names, but the one its pack declares in that one's place.
    pub redrawn: bool,
}

/// The symbol `item` of the pack `want` names, and the loaded pack it is taken from (see the
/// [module](self) docs). The order of `loaded` never changes the result.
pub fn resolve_item<'a>(want: &PackKey, item: &ItemId, loaded: impl IntoIterator<Item = &'a Pack>) -> Result<Found<'a>, PackError> {
    let of_id: Vec<&'a Pack> = loaded.into_iter().filter(|p| p.manifest().id == want.id).collect();
    if let Some(exact) = of_id.iter().copied().find(|p| p.manifest().version == want.version && p.content_hash() == want.content_hash) {
        return exact
            .symbol(item)
            .map(|symbol| Found { pack: exact, symbol, redrawn: false })
            .ok_or_else(|| PackError::NoSymbol { id: want.id.to_string(), item: item.to_string() });
    }
    let newer = |says: &dyn Fn(&Pack) -> bool| -> Vec<&'a Pack> {
        of_id.iter().copied().filter(|p| p.manifest().version > want.version && p.may_speak_for(want.version) && says(p)).collect()
    };
    let versions = |packs: &[&Pack]| {
        let mut versions: Vec<u32> = packs.iter().map(|p| p.manifest().version).collect();
        versions.sort_unstable();
        versions.dedup();
        versions
    };
    let same = newer(&|p| p.same_in(want, item));
    let redrawn = same.is_empty();
    let claim = if redrawn {
        // One drawn anew twice has two replacements: the last version's is how it is drawn now.
        let of = newer(&|p| p.replaces_in(want, item));
        let last = of.iter().map(|p| p.manifest().version).max();
        of.into_iter().filter(|p| Some(p.manifest().version) == last).collect()
    } else {
        same
    };
    let newest = claim.iter().copied().max_by_key(|p| (p.manifest().version, p.content_hash()));
    if newest.is_some_and(|newest| !claim.iter().all(|p| std::ptr::eq(*p, newest) || p.same_drawing(newest, item))) {
        return Err(PackError::ItemConflict { id: want.id.to_string(), item: item.to_string(), versions: versions(&claim) });
    }
    newest.and_then(|pack| pack.symbol(item).map(|symbol| Found { pack, symbol, redrawn })).ok_or_else(|| PackError::ItemMissing {
        id: want.id.to_string(),
        version: want.version,
        item: item.to_string(),
        others: versions(&of_id),
    })
}
