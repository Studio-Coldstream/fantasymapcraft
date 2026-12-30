//! The places of a town's things: each house, tree, tower and gate names the street, quarter or wall it is of and its place there
//! (docs/map-format.md, "City placement keys"). A place of a kind this program does not know is refused when a map is opened: a later version that
//! gives it a meaning lists that in `uses`, and must never find it in a map from before that said nothing.

use std::collections::{BTreeMap, BTreeSet};

use fantasymapcraft_base::ObjectId;
use fantasymapcraft_doc::{Object, Payload};

use crate::FormatError;

/// `Ok` if every place among `objects`, all that a map has, is one that its owner's kind has. Of a thing whose owner is gone nothing is known, and
/// nothing asked.
pub fn check_places<'a, I: Iterator<Item = &'a Object>>(objects: impl Fn() -> I) -> Result<(), FormatError> {
    let placed = |o: &'a Object| if let Payload::Instance { area, .. } = o.payload() { *area } else { None };
    let named: BTreeSet<ObjectId> = objects().filter_map(placed).map(|(of, _)| of).collect();
    let owners: BTreeMap<ObjectId, &Payload> = objects().filter(|o| named.contains(&o.id())).map(|o| (o.id(), o.payload())).collect();
    for (of, slot) in objects().filter_map(placed) {
        if let Some(owner) = owners.get(&of).filter(|owner| !fantasymapcraft_city::is_key(owner, slot)) {
            return Err(FormatError::UnknownPlace { of, kind: owner.kind() });
        }
    }
    Ok(())
}
