//! The keys of a street's steps (`doc::StreetHouses`) through edits of the street: a step keeps its
//! key when it moves or others come and go beside it, so the houses counted from it keep theirs; a
//! new step takes one that no step of any street has. A street has keys while it has rows of its own or a quarter's
//! houses are counted from it.

use std::collections::BTreeMap;

use fantasymapcraft_base::Message;
use fantasymapcraft_city::BackKey;
use fantasymapcraft_doc::{LineShape, Map, ObjectContent, Payload, StreetHouses};
use fantasymapcraft_engine::ToolError;
use fantasymapcraft_geom::GridPoint;

use super::town::Part;

/// The first key given for one plan only, to the steps of a locked street that has none stored: a lock keeps the street
/// as it is, its keys too. They follow the order of the locked streets' ids and their steps, which a lock keeps, so they
/// are the same from one edit to the next while the same streets are locked (and the locked streets before them in that
/// order keep their steps). No stored key reaches them.
pub(crate) const PASSING: u32 = 1 << 31;

/// The refusal when a map has used up its step keys.
pub(crate) fn spent() -> ToolError {
    ToolError::Failed(Message::new("This map has used up the numbers of its streets' steps."))
}

/// The first key above every one in use: by a street's step, or by what stands behind one that is gone.
pub(crate) fn next(map: &Map) -> u32 {
    let of = |p: &Payload| match p {
        Payload::Line(l) if matches!(l.shape, LineShape::Route { .. }) => l.houses.as_ref().and_then(|h| h.keys.iter().copied().max()),
        _ => None,
    };
    let house = |id| match super::town::part(map, id) {
        Some((_, Part::House(key) | Part::Back(BackKey { lot: key, .. }))) => Some(key.step.0).filter(|&k| k < PASSING),
        _ => None,
    };
    map.objects().iter().filter_map(|o| of(o.payload()).max(house(o.id()))).max().unwrap_or(0).saturating_add(1)
}

/// `houses` once their street's steps went from `old` to `new`. A step found again at its point
/// keeps its key; where as many steps lie between two such steps as before, they are the same ones
/// moved. Any other step is new: its key is 0 until [`assign`] gives it one. A row ends at the
/// nearest step that is left of it, and goes with its last stretch.
pub(crate) fn carried(houses: &StreetHouses, old: &[GridPoint], new: &[GridPoint]) -> StreetHouses {
    let same = |a: &GridPoint, b: &GridPoint| a == b;
    let head = old.iter().zip(new).take_while(|(a, b)| same(a, b)).count();
    let tail = old[head..].iter().rev().zip(new[head..].iter().rev()).take_while(|(a, b)| same(a, b)).count();
    // Where each old step is in the new ones.
    let mut to: Vec<Option<usize>> = (0..old.len()).map(|i| (i < head).then_some(i)).collect();
    for i in 1..=tail {
        to[old.len() - i] = Some(new.len() - i);
    }
    let (end, stop) = (old.len() - tail, new.len() - tail);
    let (mut i, mut j) = (head, head);
    let mut gap = |from: (usize, usize), till: (usize, usize)| {
        if till.0 - from.0 == till.1 - from.1 {
            for k in 0..till.0 - from.0 {
                to[from.0 + k] = Some(from.1 + k);
            }
        }
    };
    let mut seek = head;
    while seek < stop {
        if let Some(found) = old[i..end].iter().position(|p| *p == new[seek]).map(|k| i + k) {
            gap((i, j), (found, seek));
            gap((found, seek), (found + 1, seek + 1));
            (i, j) = (found + 1, seek + 1);
        }
        seek += 1;
    }
    gap((i, j), (end, stop));
    let mut keys = vec![0; new.len()];
    for (key, to) in houses.keys.iter().zip(&to) {
        if let Some(k) = to.and_then(|t| keys.get_mut(t)) {
            *k = *key;
        }
    }
    let places: BTreeMap<u32, usize> = houses.keys.iter().enumerate().map(|(i, k)| (*k, i)).collect();
    let at = |key: u32| places.get(&key).copied();
    let rows: Vec<_> = houses
        .rows
        .iter()
        .filter_map(|row| {
            let Some([a, b]) = row.between else { return Some(row.clone()) };
            let (a, b) = (at(a)?, at(b)?);
            let first = (a..b).find(|&i| to[i].is_some())?;
            let last = (first + 1..=b).rev().find(|&i| to[i].is_some())?;
            (to[first] < to[last]).then(|| fantasymapcraft_doc::HouseRow { between: Some([houses.keys[first], houses.keys[last]]), ..row.clone() })
        })
        .collect();
    StreetHouses { keys, rows }
}

/// Gives every new step of the streets in `contents` a key of its own, and takes the keys of one whose last row went where no
/// quarter could count houses from it.
pub(crate) fn assign<'a>(map: &Map, contents: impl Iterator<Item = &'a mut ObjectContent>) -> Result<(), ToolError> {
    let mut free = None;
    for content in contents {
        let Payload::Line(line) = &mut content.payload else { continue };
        if line.houses.as_ref().is_some_and(|h| h.rows.is_empty()) && super::town::quarters(map).next().is_none() {
            line.houses = None;
        }
        for key in line.houses.iter_mut().flat_map(|h| h.keys.iter_mut()).filter(|k| **k == 0) {
            let at = free.unwrap_or_else(|| next(map));
            if at >= PASSING {
                return Err(spent());
            }
            *key = at;
            free = Some(at + 1);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use fantasymapcraft_base::Seed;
    use fantasymapcraft_doc::{HouseRow, HouseStyle, StreetSide};

    /// Every way of changing a street's steps: those that stay keep their keys, and a row ends at
    /// the nearest step left inside it.
    #[test]
    fn steps_keep_their_keys_through_edits_and_rows_their_ends() {
        let p = |v: &[i64]| v.iter().map(|&x| GridPoint::new(x, 0)).collect::<Vec<_>>();
        let style = HouseStyle {
            mix: Vec::new(),
            set_back_mu: 0.0,
            stagger_mu: 0.0,
            gap_mu: [0.0; 2],
            yards: 0.0,
            yard_mu: [0.0; 2],
            density: 1.0,
            variety: 0.0,
            seed: Seed(1),
            terraced: false,
        };
        let row = HouseRow { side: StreetSide::Left, between: Some([2, 4]), style };
        let houses = StreetHouses { keys: vec![1, 2, 3, 4, 5], rows: vec![row] };
        let old = p(&[10, 20, 30, 40, 50]);
        for (new, keys, between) in [
            // Moved; inserted; inserted at both ends; joined in two places at once.
            (vec![10, 20, 33, 40, 50], vec![1, 2, 3, 4, 5], Some([2, 4])),
            (vec![10, 20, 25, 30, 40, 50], vec![1, 2, 0, 3, 4, 5], Some([2, 4])),
            (vec![5, 10, 20, 30, 40, 50, 60], vec![0, 1, 2, 3, 4, 5, 0], Some([2, 4])),
            (vec![10, 15, 20, 30, 40, 45, 50], vec![1, 0, 2, 3, 4, 0, 5], Some([2, 4])),
            // One end moved and the other gone.
            (vec![11, 20, 30, 40], vec![1, 2, 3, 4], Some([2, 4])),
            // The row's first step, its last, and all but one of its steps gone.
            (vec![10, 30, 40, 50], vec![1, 3, 4, 5], Some([3, 4])),
            (vec![10, 20, 30, 50], vec![1, 2, 3, 5], Some([2, 3])),
            (vec![10, 30, 50], vec![1, 3, 5], None),
        ] {
            let got = carried(&houses, &old, &p(&new));
            assert_eq!(got.rows.first().and_then(|r| r.between), between, "{new:?}");
            assert_eq!(got.keys, keys, "{new:?}");
        }
    }
}
