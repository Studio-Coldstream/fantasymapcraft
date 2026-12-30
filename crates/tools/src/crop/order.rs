//! What is taken away keeps the rest in the order it is drawn in.
//!
//! A layer's standing symbols are drawn from the top of the map down, in the places the layer's list has standing symbols in
//! (`derive`'s `drawing_order`). Where one goes its place goes with it, and those that stay slip past the roads between them: a town that
//! lay over its road would lie under it. So as many symbols are put elsewhere in the list as it takes for each road to have those above and
//! below it that it had. Which ones is all the same, as they are drawn by where they stand.

use std::collections::BTreeSet;

use fantasymapcraft_base::ObjectId;
use fantasymapcraft_derive::LeaveOut;
use fantasymapcraft_derive::build::{Drawing, Resolver, drawing_order, map_palette, standing};
use fantasymapcraft_doc::{LayerId, Map, Payload};
use fantasymapcraft_engine::{ToolError, Tx};
use fantasymapcraft_format::Patch;

/// The most symbols put elsewhere in one layer.
const MAX_MOVED: usize = 1024;

/// A symbol put at a place of its layer's list, once what goes is gone and those before it are put.
pub(super) type Put = (ObjectId, LayerId, u32);

/// What of `gone` leaves the drawing's order as it was, `seen` being what the page shows: the symbols put elsewhere for it, and those of
/// `gone` that have to stay, as there are not symbols enough that may be put elsewhere.
pub(super) fn kept(
    tx: &Tx<'_>,
    map: &Map,
    gone: &BTreeSet<ObjectId>,
    seen: &BTreeSet<ObjectId>,
    left: &mut super::Left,
) -> Result<(Vec<Put>, BTreeSet<ObjectId>), ToolError> {
    let (mut puts, mut stay) = (Vec::new(), BTreeSet::new());
    let mut work = left.work(tx)?;
    let look = tx.look()?;
    let mut resolver = Resolver::of(Some(map), tx.packs(), look);
    let palette = map_palette(map, tx.packs(), look);
    let nothing = LeaveOut::default();
    for node in map.layers().iter().flat_map(|c| &c.nodes) {
        let objects = node.objects();
        if !objects.iter().any(|id| gone.contains(id)) {
            continue;
        }
        let drawing = Drawing { map, packs: tx.packs(), leave: &nothing, palette: palette.as_deref(), scale: map.effective_scale(node.id, false) };
        let up: BTreeSet<ObjectId> =
            standing(&drawing, &mut resolver, objects, &mut work).map_err(super::stopped)?.iter().filter_map(|s| objects.get(s.0)).copied().collect();
        // What is drawn between them, the roads: each keeps its place among the rest of its kind.
        let between = |id: &ObjectId| !up.contains(id) && !gone.contains(id) && seen.contains(id);
        if !gone.iter().any(|id| up.contains(id)) || !objects.iter().any(between) {
            continue;
        }
        let order = drawing_order(&drawing, &mut resolver, objects, &mut work).map_err(super::stopped)?;
        // How many symbols that stay are drawn before each of them, and after the last.
        let counts = |list: &[ObjectId]| {
            let mut out = vec![0usize];
            for id in list {
                if between(id) {
                    out.push(0);
                } else if up.contains(id) && !gone.contains(id) {
                    out.last_mut().into_iter().for_each(|n| *n += 1);
                }
            }
            out
        };
        let (want, mut have) = (counts(&order), counts(objects));
        if want == have {
            continue;
        }
        let free =
            |id: &ObjectId| map.object(*id).is_some_and(|o| !o.locked() && matches!(o.payload(), Payload::Instance { area: None, .. })) && up.contains(id);
        let (mut at, mut taken, mut list) = (0, Vec::new(), Vec::with_capacity(objects.len()));
        for &id in objects.iter().filter(|id| !gone.contains(id)) {
            at += usize::from(between(&id));
            match (have.get_mut(at), want.get(at)) {
                (Some(have), Some(want)) if *have > *want && free(&id) => {
                    *have -= 1;
                    taken.push(id);
                }
                _ => list.push(id),
            }
        }
        if taken.len() > MAX_MOVED || have.iter().zip(&want).any(|(h, w)| h > w) || node.locked {
            stay.extend(gone.iter().filter(|id| up.contains(id)));
            continue;
        }
        let mut missing = want.iter().zip(&have).map(|(w, h)| w.saturating_sub(*h));
        let (mut index, mut taken) = (0u32, taken.into_iter());
        let mut put = |n: usize, index: &mut u32| {
            for id in taken.by_ref().take(n) {
                puts.push((id, node.id, *index));
                *index = index.saturating_add(1);
            }
        };
        for id in &list {
            if between(id) {
                put(missing.next().unwrap_or(0), &mut index);
            }
            index = index.saturating_add(1);
        }
        put(missing.next().unwrap_or(0), &mut index);
    }
    left.took(&work);
    Ok((puts, stay))
}

/// The patches that put `puts` where they are to be.
pub(super) fn patches(map: &Map, puts: &[Put]) -> Vec<Patch> {
    let content = |id: ObjectId| map.object(id).map(|o| o.content().clone());
    let out = puts.iter().map(|&(id, ..)| Patch::ObjectRemove { id });
    out.chain(puts.iter().filter_map(|&(id, layer, index)| Some(Patch::ObjectRestore { layer, index, id, content: content(id)? }))).collect()
}
