//! Whether what a map names can be drawn, and if not, whether a pack that is not here could put that right (D328): what waits for
//! its pack is told from what is wrong for good.

use std::sync::Arc;

use fantasymapcraft_base::{Explain, Message};
use fantasymapcraft_doc::{Map, SymbolChoice};
use fantasymapcraft_pack::{ItemId, Pack, PackError, resolve_item};

use crate::symbol::{check_slot, pack_key, slot_of};

/// Why `choice` of `map` is not drawn, where other packs loaded could change that: its pack or the version it names is not here, two
/// here disagree on it, or no pack the map draws from has its slot. `None` for one that is drawn, and for one no pack can put
/// right: its very pack is here and has no such symbol, or it is no name of one.
pub(crate) fn waits(map: &Map, packs: &[Arc<Pack>], choice: &SymbolChoice) -> Option<Message> {
    match choice {
        SymbolChoice::Slot { slot, .. } => check_slot(map, packs, &slot_of(slot).ok()?).err().map(|e| e.message()),
        SymbolChoice::Pinned { pack, symbol } => {
            let (key, item) = (pack_key(pack).ok()?, ItemId::new(symbol.as_str()).ok()?);
            match resolve_item(&key, &item, packs.iter().map(|p| &**p)) {
                Err(e @ (PackError::ItemMissing { .. } | PackError::ItemConflict { .. })) => Some(e.message()),
                _ => None,
            }
        }
    }
}
