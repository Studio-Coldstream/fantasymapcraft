//! Laying out again only near an edit (`rederive_near`, `fill_near`) gives what laying out the whole town gives, over seeded
//! sequences of edits, with what was done by hand.

use std::collections::BTreeSet;

use fantasymapcraft_base::{Limits, ObjectId};
use fantasymapcraft_city::{CityBudget, HouseKind, Quarter, Rederived, Standing, Town, TreeKey, fill, fill_near, rederive, rederive_near};
use fantasymapcraft_geom::{GridPoint, GridRect};

use crate::quarters::{EVERYWHERE, Stands, change, pieces, planted, tangle, wooded};
use crate::support::{Stream, blocks as town_of, kind, move_step, quarter, style};
use crate::{apply, carry_out, detach};

/// The bounds of `points`, grown by `by` map units: what changed, with the width of the streets about it.
fn around(points: impl IntoIterator<Item = GridPoint>, by: f64) -> Option<GridRect> {
    let b = GridRect::bounding(points)?;
    let k = (by * 1024.0) as i64;
    Some(GridRect::new(GridPoint::new(b.min().x - k, b.min().y - k), GridPoint::new(b.max().x + k, b.max().y + k)))
}

/// The stretches of street that differ between `before` and `after`, as they were and as they are.
fn stretches_changed(before: &Town, after: &Town) -> Vec<GridPoint> {
    let (old, new) = (pieces(before), pieces(after));
    let differ = old.keys().chain(new.keys()).filter(|k| old.get(k) != new.get(k)).copied().collect::<Vec<_>>();
    differ.iter().flat_map(|k| [old.get(k), new.get(k)]).flatten().flat_map(|l| l.0.iter().copied()).collect()
}

/// `near`'s plan is `all`'s, but that it names as held or in the way only what it `laid_out` again.
fn same<K: PartialEq + std::fmt::Debug>(what: &str, near: &Rederived<K>, all: &Rederived<K>, laid_out: &BTreeSet<ObjectId>) {
    let names = ["kept", "removed", "orphaned", "adopted", "held", "in the way"];
    let ours = |v: &[ObjectId]| v.iter().filter(|i| laid_out.contains(i)).copied().collect::<Vec<_>>();
    let lists = |r: &Rederived<K>| [r.keep.clone(), r.remove.clone(), r.orphaned.clone(), r.adopted.clone(), ours(&r.held), ours(&r.in_the_way)];
    for ((name, a), b) in names.iter().zip(lists(near)).zip(lists(all)) {
        let only = |x: &[ObjectId], y: &[ObjectId]| x.iter().filter(|i| !y.contains(i)).copied().collect::<Vec<_>>();
        assert!(a == b, "{what}: {name} otherwise: near only {:?}, everywhere only {:?}", only(&a, &b), only(&b, &a));
    }
    let only = |x: &[(ObjectId, fantasymapcraft_city::House<K>)], y: &[(ObjectId, fantasymapcraft_city::House<K>)]| {
        x.iter().filter(|i| !y.contains(i)).map(|u| format!("{:?} {:?} {:?}", u.0, u.1.key, u.1.xform.point())).collect::<Vec<_>>()
    };
    assert!(
        near.update == all.update,
        "{what}: updated otherwise: near only {:?}, everywhere only {:?}",
        only(&near.update, &all.update),
        only(&all.update, &near.update)
    );
    let only = |x: &[fantasymapcraft_city::House<K>], y: &[fantasymapcraft_city::House<K>]| {
        x.iter().filter(|i| !y.contains(i)).map(|u| format!("{:?} {:?}", u.key, u.xform.point())).collect::<Vec<_>>()
    };
    assert!(
        near.create == all.create,
        "{what}: made otherwise: near only {:?}, everywhere only {:?}",
        only(&near.create, &all.create),
        only(&all.create, &near.create)
    );
}

/// Whether laying out again changes nothing: what an edit that orphans nothing leaves (*settled*), so laying out near the next
/// edit is laying out everywhere.
fn changes_nothing<K>(r: &Rederived<K>) -> bool {
    r.create.is_empty() && r.update.is_empty() && r.remove.is_empty() && r.orphaned.is_empty()
}

#[test]
fn rows_laid_out_near_an_edit_are_those_laid_out_everywhere() {
    let (limits, budget) = (Limits::default(), CityBudget::default());
    let (mut edits, mut fewer) = (0, 0);
    for seed in 0..12 {
        let mut s = Stream(seed * 104_729 + 7);
        let mut town = town_of(6, 6, 8.6, seed % 2 == 1, seed);
        let mut next = 0;
        let mut standing = apply(&town, &[], &rederive(&town, &[], &limits, &budget).expect("a plan"), &mut next);
        for (i, h) in standing.iter_mut().enumerate() {
            h.by_hand.pinned = i % 23 == 4;
            h.by_hand.tombstone = i % 31 == 9;
        }
        // The first pass carries out what the marks by hand change everywhere; the others are edits.
        for pass in 0..7 {
            let before = town.clone();
            let i = s.below(town.streets.len());
            match if pass == 0 { 3 } else { s.below(3) } {
                3 => {}
                0 => town.streets[i].width = fantasymapcraft_base::Mu([1.0, 1.8, 3.0][s.below(3)]),
                _ => {
                    let step = s.below(town.streets[i].steps.len());
                    move_step(&mut town.streets[i], step, [s.range(-3.0, 3.0), s.range(-3.0, 3.0)]);
                }
            }
            let all = rederive(&town, &standing, &limits, &budget).expect("a plan");
            if let Some(changed) = around(stretches_changed(&before, &town), 2.0) {
                let (near, laid_out) = rederive_near(&town, &standing, &limits, &budget, changed).expect("a plan");
                same(&format!("seed {seed}, edit {edits}"), &near, &all, &laid_out);
                fewer += usize::from(laid_out.len() * 2 < standing.len());
                edits += 1;
            }
            detach(&mut town, &standing, &all);
            standing = apply(&town, &standing, &all, &mut next);
            if all.orphaned.is_empty() {
                let again = rederive(&town, &standing, &limits, &budget).expect("a plan");
                assert!(changes_nothing(&again), "seed {seed}, pass {pass}: laid out again, the rows change");
            }
        }
    }
    assert!(edits > 50 && fewer > edits / 2, "{edits} edits, {fewer} with most houses kept");
}

/// The same for quarters with back buildings and trees: streets moved, widened and taken away, ponds moved, quarters drawn,
/// moved and restyled; on tangles, whose blocks the edits open and close, and on towns of blocks.
#[test]
fn quarters_laid_out_near_an_edit_are_those_laid_out_everywhere() {
    let (limits, budget) = (Limits::default(), CityBudget::default());
    let (mut edits, mut fewer) = (0, 0);
    for seed in 0..24 {
        let mut s = Stream(seed * 7919 + 3);
        let (mut town, mut quarters) = if seed % 2 == 0 {
            let q = [Quarter { style: 1, ..quarter(5, [13.0, 14.0, 66.0, 71.0], 0.9) }, quarter(6, EVERYWHERE, 0.8)];
            (tangle(&mut s, seed % 4 == 2, 110.0), wooded(&q, 0.4))
        } else {
            let town = town_of(12, 12, 8.6, seed % 4 == 3, seed);
            let styles = vec![town.styles[0].clone(), style(0.8, seed)];
            (Town { rows: Vec::new(), styles, ..town }, wooded(&[quarter(5, [-10.0, -10.0, 120.0, 120.0], 0.7)], 0.3))
        };
        let mut stands = Stands::new(&town, &quarters);
        let first = fill(&town, &quarters, &stands.houses, &stands.backs, &[], &limits, &budget).expect("a plan");
        let mut trees = planted(&quarters, &[], &first.trees, &mut 900_000);
        for (i, h) in stands.houses.iter_mut().enumerate() {
            h.by_hand.pinned = i % 17 == 3;
            h.by_hand.tombstone = i % 29 == 5;
        }
        for (i, b) in stands.backs.iter_mut().enumerate() {
            b.by_hand.tombstone = i % 13 == 2;
            b.by_hand.moved = i % 19 == 7;
        }
        for (i, t) in trees.iter_mut().enumerate() {
            t.by_hand.pinned = i % 11 == 1;
        }
        // The first pass carries out what the marks by hand change everywhere; the others are edits.
        for pass in 0..5 {
            let (before, was) = (town.clone(), quarters.clone());
            let ground = if pass == 0 { Vec::new() } else { change(&mut town, &mut quarters, &mut s) };
            let mut points = stretches_changed(&before, &town);
            points.extend(ground.iter().flat_map(|g| g.rings().flat_map(|r| r.points().to_vec())));
            if quarters != was {
                points.extend(was.iter().chain(&quarters).flat_map(|q| q.area.rings().flat_map(|r| r.points().to_vec())));
            }
            let all = fill(&town, &quarters, &stands.houses, &stands.backs, &trees, &limits, &budget).expect("a plan");
            let changed = around(points, 2.0);
            if let Some(changed) = changed.filter(|_| pass > 0) {
                let near = fill_near(&town, &quarters, (&stands.houses, &stands.backs, &trees), &limits, &budget, changed).expect("a plan");
                let what = format!("seed {seed}, edit {edits}");
                let laid_out = near.laid_out.clone().unwrap_or_default();
                same(&format!("{what}, houses"), &near.houses, &all.houses, &laid_out);
                same(&format!("{what}, back buildings"), &near.backs, &all.backs, &laid_out);
                same(&format!("{what}, trees"), &near.trees, &all.trees, &laid_out);
                let standing = stands.houses.len() + stands.backs.len() + trees.len();
                fewer += usize::from(seed % 2 == 1 && laid_out.len() * 2 < standing);
                edits += 1;
            }
            // Carried out as a command would.
            detach(&mut town, &stands.houses, &all.houses);
            detach(&mut town, &stands.backs, &all.backs);
            detach(&mut town, &trees, &all.trees);
            let kinds: Vec<HouseKind> = town.styles.iter().flat_map(|s| s.kinds.clone()).chain(quarters.iter().flat_map(|q| q.backs.kinds.clone())).collect();
            let drawing = |kind: u32| kinds.iter().find(|k| k.id == kind).map_or(crate::support::kind(0, 1.0, 1.0, 1).footprint, |k| k.footprint);
            let mut next = stands.next.max(1000);
            let houses = carry_out(&stands.houses, &all.houses, &|h| drawing(h.kind), &mut next);
            let backs = carry_out(&stands.backs, &all.backs, &|h| drawing(h.kind), &mut next);
            trees = tree_carry(&quarters, &trees, &all.trees, &mut next);
            stands = Stands { houses, backs, next };
            // (An orphan stands as an ordinary building, in the way of what comes after: so the town settles one step later.)
            if [all.houses.orphaned.len(), all.backs.orphaned.len(), all.trees.orphaned.len()] == [0; 3] {
                let again = fill(&town, &quarters, &stands.houses, &stands.backs, &trees, &limits, &budget).expect("a plan");
                let what = format!("seed {seed}, pass {pass}: laid out again");
                assert!(changes_nothing(&again.houses) && changes_nothing(&again.backs), "{what}, the houses change");
                assert!(changes_nothing(&again.trees), "{what}, the trees change");
            }
        }
    }
    // (A tangle is about as small as the reach: there an edit is laid out again nearly everywhere.)
    assert!(edits > 60 && fewer > edits / 4, "{edits} edits, {fewer} in towns of blocks laid out again in less than half");
}

/// Trees carried out, of whichever quarter's kinds.
fn tree_carry(quarters: &[Quarter], before: &[Standing<TreeKey>], plan: &Rederived<TreeKey>, next: &mut u64) -> Vec<Standing<TreeKey>> {
    let kinds: Vec<HouseKind> = quarters.iter().flat_map(|q| q.trees.kinds.clone()).chain([kind(0, 1.0, 1.0, 1)]).collect();
    carry_out(before, plan, &|h| kinds.iter().find(|k| k.id == h.kind).unwrap_or(&kinds[kinds.len() - 1]).footprint, next)
}
