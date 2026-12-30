//! Re-deriving: locality of area edits, and pins, tombstones and hand edits kept.

use std::collections::BTreeSet;

use fantasymapcraft_base::{Limits, Mu, ObjectId, Seed};
use fantasymapcraft_doc::object::SCALE_ONE;
use fantasymapcraft_doc::{FillArea, PlacementOverrides, SlotKey};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GridPoint, MultiPolygon, boolean};
use fantasymapcraft_scatter::{
    Existing, LOCALITY_SPACINGS, MASK_LOCALITY_SPACINGS, MAX_FOOTPRINT_SPACINGS, Mask, Placed, ScatterBudget, Scattered, fill, rederive,
};

use crate::{Q, Stream, Threads, area, blob, closest_pair, grid, make, rect, region, to_region};

fn existing(f: &Scattered) -> Vec<Existing> {
    f.placed
        .iter()
        .enumerate()
        .map(|(i, p)| Existing {
            id: ObjectId::from_raw(i as u64 + 1).unwrap(),
            slot: p.slot,
            choice: p.choice.clone(),
            xform: p.xform,
            placement: PlacementOverrides::default(),
        })
        .collect()
}

/// A polygon of `n` vertices round a centre, and the same with vertex `k` moved by `by` map units.
fn polygon_and_edit(s: &mut Stream, n: usize, k: usize, by: [f64; 2]) -> (MultiPolygon, MultiPolygon) {
    let pts: Vec<[f64; 2]> = (0..n)
        .map(|i| {
            let (sin, cos) = fantasymapcraft_base::canon::canon_sin_cos(i as f64 / n as f64);
            let r = 180.0 * (1.0 + s.range(0.0, 0.25));
            [r * cos, r * sin]
        })
        .collect();
    let before = region(pts.iter().map(|p| grid(*p)));
    let after = region(pts.iter().enumerate().map(|(i, p)| if i == k { grid([p[0] + by[0], p[1] + by[1]]) } else { grid(*p) }));
    (before, after)
}

/// Every instance of `old` farther than `r` quanta from `changed` is in `new` unchanged, and
/// re-deriving keeps it by id; at least seven in ten instances lie that far.
fn far_instances_stay(what: &str, old: &Scattered, new: &Scattered, changed: &MultiPolygon, r: f64, spacing: f64) {
    let fresh: BTreeSet<_> = new.placed.iter().map(|p| format!("{p:?}")).collect();
    let far: Vec<&Placed> = old.placed.iter().filter(|p| to_region(changed, p.xform.point()) > r).collect();
    for p in &far {
        assert!(fresh.contains(&format!("{p:?}")), "{what}: an instance far from the edit changed or vanished: {p:?}");
    }
    assert!(far.len() * 10 >= old.placed.len() * 7, "{what}: only {} of {} instances lie beyond r", far.len(), old.placed.len());
    // Re-deriving keeps them by id, unchanged.
    let ex = existing(old);
    let plan = rederive(new, &ex, Mu(spacing), &ScatterBudget::default()).unwrap();
    let kept: BTreeSet<ObjectId> = plan.keep.iter().copied().collect();
    for (e, p) in ex.iter().zip(&old.placed) {
        if to_region(changed, p.xform.point()) > r {
            assert!(kept.contains(&e.id), "{what}: a far instance was not kept by re-deriving");
        }
    }
    assert!(!plan.create.is_empty() || !plan.remove.is_empty() || !plan.update.is_empty(), "{what}: the edit changed nothing");
}

#[test]
fn an_area_edit_keeps_the_slots_of_untouched_cells() {
    let mut s = Stream::new(77);
    let xor = |a: &MultiPolygon, b: &MultiPolygon| boolean(a, b, BoolOp::Xor, &Limits::default(), &BooleanBudget::default()).unwrap();
    for case in 0..6 {
        let n = 12 + case * 5;
        let spacing = s.range(3.0, 6.0);
        let by = [s.range(-3.0, 3.0) * spacing, s.range(-3.0, 3.0) * spacing];
        let (before, after) = polygon_and_edit(&mut s, n, case % n, by);
        let a = FillArea { edge_falloff: (case % 3) as f64 * 0.5, ..area(before.clone(), spacing, s.range(0.4, 1.0), s.word()) };
        let old = make(&a, 0.0);
        let new = make(&FillArea { shape: after.clone(), ..a.clone() }, 0.0);
        far_instances_stay(&format!("case {case}"), &old, &new, &xor(&before, &after), LOCALITY_SPACINGS * spacing * Q as f64, spacing);
    }
    // Edits that move the area's bounds: the whole area shifted by a fraction of a spacing, and
    // its leftmost vertex pulled further left. A lattice anchored to the area instead of the map
    // would move every instance.
    for case in 0..6 {
        let n = 24 + case * 4;
        let spacing = s.range(2.5, 3.5);
        let (before, after) = if case % 2 == 0 {
            let by = [s.range(0.1, 0.9) * spacing, -s.range(0.1, 0.9) * spacing];
            let (before, _) = polygon_and_edit(&mut s, n, 0, [0.0, 0.0]);
            let shifted = region(
                before.rings().next().unwrap().points().iter().map(|p| GridPoint::new(p.x + (by[0] * Q as f64) as i64, p.y + (by[1] * Q as f64) as i64)),
            );
            (before, shifted)
        } else {
            // Vertex n / 2 lies half a turn round; pulled 50 map units out, past every other
            // vertex's radius, it becomes the leftmost.
            let by = [-50.0 - s.range(0.0, 1.0) * spacing, s.range(-0.5, 0.5) * spacing];
            polygon_and_edit(&mut s, n, n / 2, by)
        };
        assert!(before.bounds().unwrap().min() != after.bounds().unwrap().min(), "case {case}: the edit should move the bounds' corner");
        let a = FillArea { edge_falloff: (case % 3) as f64 * 0.5, ..area(before.clone(), spacing, s.range(0.4, 1.0), s.word()) };
        let old = make(&a, 0.0);
        let new = make(&FillArea { shape: after.clone(), ..a.clone() }, 0.0);
        far_instances_stay(&format!("bounds case {case}"), &old, &new, &xor(&before, &after), LOCALITY_SPACINGS * spacing * Q as f64, spacing);
    }
}

#[test]
fn a_mask_edit_keeps_the_slots_far_from_it() {
    // The largest footprints a fill takes: a mask edit reaches the farthest here.
    let mut s = Stream::new(91);
    for case in 0..4 {
        let spacing = 5.0;
        let a = FillArea { size: [SCALE_ONE, SCALE_ONE], edge_falloff: 0.0, ..area(rect(0.0, 0.0, 300.0, 300.0), spacing, 1.0, s.word()) };
        let footprint = s.range(0.9, 0.99) * MAX_FOOTPRINT_SPACINGS * spacing;
        let fp = [Mu(footprint), Mu(footprint)];
        let (cx, cy) = (s.range(120.0, 180.0), s.range(120.0, 180.0));
        let square = rect(cx, cy, cx + 1.0 + case as f64, cy + 1.0);
        let run = |avoid: &[MultiPolygon]| {
            fill(&a, &fp, &Mask { land: None, avoid, stands: &[], hulls: &[] }, &Limits::default(), &ScatterBudget::default(), &Threads(3)).unwrap()
        };
        let old = run(&[]);
        let new = run(std::slice::from_ref(&square));
        let r = MASK_LOCALITY_SPACINGS * spacing * Q as f64;
        let fresh: BTreeSet<_> = new.placed.iter().map(|p| format!("{p:?}")).collect();
        let far: Vec<&Placed> = old.placed.iter().filter(|p| to_region(&square, p.xform.point()) > r).collect();
        assert!(!far.is_empty() && new.placed.len() < old.placed.len(), "case {case}: the hole should clear some and leave many far");
        for p in far {
            assert!(fresh.contains(&format!("{p:?}")), "case {case}: an instance beyond the mask radius changed: {p:?}");
        }
    }
}

#[test]
fn rederiving_an_unchanged_area_keeps_everything() {
    let a = area(blob(&mut Stream::new(2), [0.0, 0.0], 100.0, 0.5, 30), 5.0, 0.8, 5);
    let f = make(&a, 0.0);
    let plan = rederive(&f, &existing(&f), Mu(5.0), &ScatterBudget::default()).unwrap();
    assert_eq!(plan.keep.len(), f.placed.len());
    assert!(plan.create.is_empty() && plan.update.is_empty() && plan.remove.is_empty() && plan.orphaned.is_empty() && plan.blocked == 0);
}

#[test]
fn rederiving_keeps_pins_and_tombstones() {
    let spacing = 5.0;
    let mut s = Stream::new(31);
    let shape = blob(&mut s, [0.0, 0.0], 120.0, 0.4, 32);
    let a = area(shape, spacing, 0.9, 8);
    let old = make(&a, 0.0);
    let mut ex = existing(&old);
    assert!(ex.len() > 200);
    let (mut pinned, mut dead, mut moved, mut swapped) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for (i, e) in ex.iter_mut().enumerate() {
        match i % 9 {
            0 => {
                e.placement.pinned = true;
                pinned.push(e.clone());
            }
            1 => {
                e.placement.tombstone = true;
                dead.push(e.clone());
            }
            2 => {
                e.placement.moved = true;
                e.xform.x += Q / 3;
                moved.push(e.clone());
            }
            3 => {
                e.placement.variant = true;
                e.choice = crate::slot("rock.big", 99);
                swapped.push(e.clone());
            }
            _ => {}
        }
    }
    let ids = |v: &[Existing]| v.iter().map(|e| e.id).collect::<BTreeSet<_>>();
    // A re-roll (new seed), a shrunk area and a moved one: overrides survive each.
    let shrunk = blob(&mut Stream::new(31), [0.0, 0.0], 80.0, 0.4, 32);
    let shifted = blob(&mut Stream::new(31), [40.0, 10.0], 120.0, 0.4, 32);
    for (what, next) in [
        ("re-roll", FillArea { seed: Seed(9), ..a.clone() }),
        ("shrunk", FillArea { shape: shrunk, ..a.clone() }),
        ("moved", FillArea { shape: shifted, ..a.clone() }),
    ] {
        let fresh = fill(&next, &[Mu(0.0), Mu(0.0)], &Mask::default(), &Limits::default(), &ScatterBudget::default(), &Threads(4)).unwrap();
        let plan = rederive(&fresh, &ex, Mu(spacing), &ScatterBudget::default()).unwrap();
        let kept: BTreeSet<_> = plan.keep.iter().copied().collect();
        let updated: Vec<_> = plan.update.iter().map(|(id, _)| *id).collect();
        let removed: BTreeSet<_> = plan.remove.iter().copied().collect();
        // Every existing id lands in exactly one place.
        assert_eq!(kept.len() + updated.len() + removed.len(), ex.len(), "{what}: ids lost or repeated");
        assert!(ids(&pinned).is_subset(&kept), "{what}: a pinned instance was not kept");
        assert!(ids(&dead).is_subset(&kept), "{what}: a tombstone was dropped");
        let dead_slots: BTreeSet<SlotKey> = dead.iter().map(|e| e.slot).collect();
        assert!(plan.create.iter().all(|p| !dead_slots.contains(&p.slot)), "{what}: a tombstoned slot was filled again");
        for e in moved.iter().chain(&swapped) {
            assert!(!removed.contains(&e.id), "{what}: an instance edited by hand was removed");
        }
        for (id, p) in &plan.update {
            if let Some(m) = moved.iter().find(|m| m.id == *id) {
                assert_eq!(p.xform.point(), m.xform.point(), "{what}: a moved instance lost its position");
            }
            if let Some(m) = swapped.iter().find(|m| m.id == *id) {
                assert_eq!(p.choice, m.choice, "{what}: a swapped instance lost its symbol");
            }
        }
        // An override whose slot is gone is kept and reported.
        let fresh_slots: BTreeSet<SlotKey> = fresh.placed.iter().map(|p| p.slot).collect();
        let gone: BTreeSet<ObjectId> =
            ex.iter().filter(|e| e.placement != PlacementOverrides::default() && !fresh_slots.contains(&e.slot)).map(|e| e.id).collect();
        let orphaned: BTreeSet<_> = plan.orphaned.iter().copied().collect();
        assert!(gone.is_subset(&orphaned), "{what}: an override outside the fresh fill went unreported");
        if what != "re-roll" {
            assert!(!gone.is_empty(), "{what}: the edit should strand some overrides");
        }
        // What stands afterwards (kept where the user put it, updated, created) keeps the spacing
        // from every pinned or moved instance.
        let stands: Vec<GridPoint> = pinned.iter().chain(&moved).map(|e| e.xform.point()).collect();
        for p in plan.create.iter().chain(plan.update.iter().filter(|(id, _)| !moved.iter().any(|m| m.id == *id)).map(|(_, p)| p)) {
            let mut two = stands.clone();
            two.retain(|q| *q != p.xform.point());
            let d = two.iter().map(|q| closest_pair(&[*q, p.xform.point()])).fold(f64::INFINITY, f64::min);
            assert!(d >= spacing * Q as f64 - 1.0, "{what}: a fresh instance crowds one kept by hand ({d} quanta)");
        }
    }
}

#[test]
fn instances_kept_by_hand_keep_fresh_ones_the_spacing_away() {
    // Every instance swapped, scaled or pinned by hand, then the area re-rolled and reshaped:
    // whatever stands afterwards (kept, updated, created) keeps the spacing, orphans included.
    let spacing = 5.0;
    let mut s = Stream::new(31);
    let shape = blob(&mut s, [0.0, 0.0], 120.0, 0.4, 32);
    let a = area(shape, spacing, 0.9, 8);
    let old = make(&a, 0.0);
    let mut ex = existing(&old);
    for (i, e) in ex.iter_mut().enumerate() {
        match i % 3 {
            0 => e.placement.variant = true,
            1 => e.placement.scaled = true,
            _ => e.placement.pinned = true,
        }
    }
    let shifted = blob(&mut Stream::new(31), [17.0, -9.0], 120.0, 0.4, 32);
    for (what, next) in [("re-roll", FillArea { seed: Seed(9), ..a.clone() }), ("moved", FillArea { shape: shifted, seed: Seed(10), ..a.clone() })] {
        let fresh = make(&next, 0.0);
        let plan = rederive(&fresh, &ex, Mu(spacing), &ScatterBudget::default()).unwrap();
        assert!(!plan.orphaned.is_empty() && !plan.create.is_empty(), "{what}: the case should strand overrides and create fresh ones");
        let kept: BTreeSet<ObjectId> = plan.keep.iter().copied().collect();
        let mut stands: Vec<GridPoint> = ex.iter().filter(|e| kept.contains(&e.id)).map(|e| e.xform.point()).collect();
        stands.extend(plan.update.iter().map(|(_, p)| p.xform.point()));
        stands.extend(plan.create.iter().map(|p| p.xform.point()));
        let closest = closest_pair(&stands);
        assert!(closest >= spacing * Q as f64 - 1.0, "{what}: two instances stand {closest} quanta apart after re-deriving");
        assert_eq!(plan.keep.len() + plan.update.len() + plan.remove.len(), ex.len(), "{what}: ids lost or repeated");
        let removed: BTreeSet<ObjectId> = plan.remove.iter().copied().collect();
        assert!(ex.iter().all(|e| !removed.contains(&e.id)), "{what}: an instance changed by hand was removed");
    }
}

#[test]
fn no_instance_changed_by_hand_is_removed_when_held_ones_crowd_it() {
    // Thirty blobs, half their instances swapped and every seventh pinned, re-rolled: holding one
    // instance where it was can block another's fresh place, which must then be held too. Each
    // blob twice: as drawn, and shifted by a fraction of the spacing so the lattice meets it
    // elsewhere.
    let spacing = 5.0;
    let mut s = Stream::new(4242);
    for case in 0..30 {
        let (centre, r, wobble) = ([s.range(-200.0, 200.0), s.range(-200.0, 200.0)], s.range(50.0, 110.0), s.range(0.0, 0.6));
        let (seed, reroll) = (s.word(), s.word());
        let shift = [s.range(0.1, 0.9) * spacing, s.range(0.1, 0.9) * spacing];
        for (what, at) in [("drawn", centre), ("shifted", [centre[0] + shift[0], centre[1] + shift[1]])] {
            let shape = blob(&mut Stream::new(case), at, r, wobble, 28);
            let a = area(shape, spacing, 0.9, seed);
            let old = make(&a, 0.0);
            let mut ex = existing(&old);
            for (i, e) in ex.iter_mut().enumerate() {
                if i % 2 == 0 {
                    e.placement.variant = true;
                    e.choice = crate::slot("rock.big", i as u64);
                }
                if i % 7 == 0 {
                    e.placement.pinned = true;
                }
            }
            let fresh = make(&FillArea { seed: Seed(reroll), ..a.clone() }, 0.0);
            let plan = rederive(&fresh, &ex, Mu(spacing), &ScatterBudget::default()).unwrap();
            let removed: BTreeSet<ObjectId> = plan.remove.iter().copied().collect();
            for e in &ex {
                assert!(
                    e.placement == PlacementOverrides::default() || !removed.contains(&e.id),
                    "case {case} {what}: an instance changed by hand was removed"
                );
            }
            let kept: BTreeSet<ObjectId> = plan.keep.iter().copied().collect();
            let mut stands: Vec<GridPoint> = ex.iter().filter(|e| kept.contains(&e.id)).map(|e| e.xform.point()).collect();
            stands.extend(plan.update.iter().map(|(_, p)| p.xform.point()));
            stands.extend(plan.create.iter().map(|p| p.xform.point()));
            let closest = closest_pair(&stands);
            assert!(closest >= spacing * Q as f64 - 1.0, "case {case} {what}: two instances stand {closest} quanta apart");
            assert_eq!(plan.keep.len() + plan.update.len() + plan.remove.len(), ex.len(), "case {case} {what}: ids lost or repeated");
        }
    }
}

/// `plan` applied to `ex`: kept and held as they are, updated with the fresh place, created with
/// ids past every id there is, removed gone.
fn applied(ex: &[Existing], plan: &fantasymapcraft_scatter::Rederived) -> Vec<Existing> {
    let removed: BTreeSet<ObjectId> = plan.remove.iter().copied().collect();
    let updated: std::collections::BTreeMap<ObjectId, &Placed> = plan.update.iter().map(|(i, p)| (*i, p)).collect();
    let first = ex.iter().map(|e| e.id.raw()).max().unwrap_or(0) + 1;
    let mut out: Vec<Existing> = ex
        .iter()
        .filter(|e| !removed.contains(&e.id))
        .map(|e| match updated.get(&e.id) {
            Some(p) => Existing { slot: p.slot, choice: p.choice.clone(), xform: p.xform, ..e.clone() },
            None => e.clone(),
        })
        .collect();
    for (next, p) in (first..).zip(&plan.create) {
        out.push(Existing {
            id: ObjectId::from_raw(next).unwrap(),
            slot: p.slot,
            choice: p.choice.clone(),
            xform: p.xform,
            placement: PlacementOverrides::default(),
        });
    }
    out
}

/// What a plan changes, as the patches would write it: updates, removals and creations in order.
fn changes(plan: &fantasymapcraft_scatter::Rederived) -> (Vec<(ObjectId, Placed)>, Vec<ObjectId>, Vec<Placed>) {
    (plan.update.clone(), plan.remove.clone(), plan.create.clone())
}

/// AD1c's central claim (design note §5): on a settled fill (deriving it whole would change
/// nothing), a windowed re-derivation that stops changes exactly what the whole fill's would.
/// Seeded fills kept on land and off shapes, with pins, moves (some far, into the window),
/// scalings and swaps (held chains across the window's edge), tombstones and a second instance of
/// a slot; edits that add, move or take away a shape kept off, with a hand move in the same edit.
#[test]
fn a_windowed_rederivation_that_stops_equals_the_whole_fill() {
    use fantasymapcraft_scatter::{Clip, Dirty, Settled, Shapes, Within, rederive_within};
    let read = |shape: &MultiPolygon, clip: &Clip| -> Vec<Vec<GridPoint>> { shape.rings().filter_map(|r| clip.points(r.points())).collect() };
    let mut s = Stream::new(0xad1c);
    let (mut local, mut whole, mut grew, mut matched, mut total) = (0, 0, 0, 0u64, 0u64);
    for case in 0..48 {
        let spacing = s.range(3.0, 6.0);
        let land = blob(&mut s, [0.0, 0.0], 320.0, 0.3, 48);
        let a = FillArea {
            keep_on_land: true,
            edge_falloff: if case % 2 == 0 { 0.0 } else { s.range(0.2, 1.0) },
            size: [SCALE_ONE / 2, SCALE_ONE],
            ..{
                let c = [s.range(-20.0, 20.0), s.range(-20.0, 20.0)];
                let shape = blob(&mut s, c, 250.0, 0.4, 40);
                area(shape, spacing, s.range(0.5, 1.0), s.word())
            }
        };
        let fp = vec![Mu(s.range(0.0, 0.95) * MAX_FOOTPRINT_SPACINGS * spacing); 2];
        let lakes: Vec<MultiPolygon> = (0..3)
            .map(|_| {
                let (c, r) = ([s.range(-120.0, 120.0), s.range(-120.0, 120.0)], s.range(5.0, 20.0));
                blob(&mut s, c, r, 0.5, 12)
            })
            .collect();
        let budget = ScatterBudget::default();
        let fresh_of = |avoid: &[MultiPolygon]| {
            fill(&a, &fp, &Mask { land: Some(&land), avoid, stands: &[], hulls: &[] }, &Limits::default(), &budget, &Threads(2)).unwrap()
        };
        // Hand edits, then settled: what deriving it whole gives with them.
        let mut ex = existing(&fresh_of(&lakes));
        let n = ex.len();
        let road_at = [s.range(-80.0, 80.0), s.range(-80.0, 80.0)];
        let far_target = grid(road_at);
        for e in ex.iter_mut() {
            let r = s.word() % 100;
            match r {
                0 => e.placement.pinned = true,
                1 => {
                    e.placement.moved = true;
                    e.xform.x += (s.range(-1.5, 1.5) * spacing * Q as f64) as i64;
                    e.xform.y += (s.range(-1.5, 1.5) * spacing * Q as f64) as i64;
                }
                2 | 3 => e.placement.scaled = true,
                4 => e.placement.variant = true,
                5 => e.placement.tombstone = true,
                // Moved far: into where the edit will be.
                6 if s.word().is_multiple_of(4) => {
                    e.placement.moved = true;
                    e.xform.x = far_target.x + (s.range(-30.0, 30.0) * Q as f64) as i64;
                    e.xform.y = far_target.y + (s.range(-30.0, 30.0) * Q as f64) as i64;
                }
                _ => {}
            }
        }
        // A second instance of a slot, kept for its override.
        let mut twin = ex[n / 2].clone();
        twin.id = ObjectId::from_raw(10_000_000).unwrap();
        twin.placement.pinned = true;
        twin.xform.x += Q;
        ex.push(twin);
        let settle = |ex: &[Existing], avoid: &[MultiPolygon]| applied(ex, &rederive(&fresh_of(avoid), ex, Mu(spacing), &budget).unwrap());
        let ex = settle(&ex, &lakes);
        let again = rederive(&fresh_of(&lakes), &ex, Mu(spacing), &budget).unwrap();
        assert!(again.update.is_empty() && again.create.is_empty() && again.remove.is_empty(), "case {case}: settling twice changes nothing");
        // The edit: a road (a long thin shape) added, a lake moved, or a lake taken away; and
        // in some cases a tree moved by hand with it.
        let mut after = lakes.clone();
        let mut mask_dirty = Vec::new();
        let bounds = |m: &MultiPolygon| m.bounds().unwrap();
        match case % 3 {
            0 => {
                let (x, y) = (road_at[0], road_at[1]);
                let road = region([grid([x - 60.0, y]), grid([x + 60.0, y + 8.0]), grid([x + 60.0, y + 10.0]), grid([x - 60.0, y + 2.0])]);
                mask_dirty.push(bounds(&road));
                after.push(road);
            }
            1 => {
                let moved = blob(&mut Stream::new(case), road_at, 12.0, 0.5, 12);
                mask_dirty.push(bounds(&after[0]));
                mask_dirty.push(bounds(&moved));
                after[0] = moved;
            }
            _ => {
                mask_dirty.push(bounds(&after[1]));
                after.remove(1);
            }
        }
        let mut ex1 = ex.clone();
        let mut near = Vec::new();
        if case % 4 == 1 {
            let k = (s.word() % ex1.len() as u64) as usize;
            let e = &mut ex1[k];
            let (from, slot) = (e.xform.point(), e.slot);
            e.placement.moved = true;
            e.xform.x += (s.range(-2.0, 2.0) * spacing * Q as f64) as i64;
            let to = e.xform.point();
            let sq = (spacing * Q as f64).round() as i64;
            let cell = fantasymapcraft_geom::GridRect::new(
                GridPoint::new(i64::from(slot.cell[0]) * sq, i64::from(slot.cell[1]) * sq),
                GridPoint::new(i64::from(slot.cell[0]) * sq + sq - 1, i64::from(slot.cell[1]) * sq + sq - 1),
            );
            near.extend([fantasymapcraft_geom::GridRect::new(from, from), fantasymapcraft_geom::GridRect::new(to, to), cell]);
        }
        let whole_plan = rederive(&fresh_of(&after), &ex1, Mu(spacing), &budget).unwrap();
        let mut shapes = |window| -> Result<Shapes, fantasymapcraft_scatter::ScatterError> {
            let clip = Clip::new(window);
            Ok(Shapes { land: Some(read(&land, &clip)), avoid: after.iter().map(|m| read(m, &clip)).collect(), stands: Vec::new(), hulls: Vec::new() })
        };
        let got = rederive_within(
            Settled { area: &a, footprints: &fp, existing: &ex1 },
            Dirty { mask: &mask_dirty, near: &near },
            &Limits::default(),
            &budget,
            &Threads(2),
            &mut shapes,
        )
        .unwrap();
        match got {
            Within::Local { plan, counters, window } => {
                local += 1;
                grew += usize::from(counters.growths > 0);
                assert_eq!(changes(&plan), changes(&whole_plan), "case {case}: the window's plan is not the whole fill's");
                let whole_keep: BTreeSet<ObjectId> = whole_plan.keep.iter().copied().collect();
                assert!(plan.keep.iter().all(|i| whole_keep.contains(i)), "case {case}");
                same_reports(&format!("case {case}"), &plan, &whole_plan, &ex1, &window, spacing);
                matched += counters.matched;
                total += ex1.len() as u64;
            }
            Within::Whole { .. } => whole += 1,
        }
    }
    assert!(local >= 36, "most windows stop: {local} stopped, {whole} fell back");
    assert!(matched * 2 < total, "windows matched {matched} of {total} instances");
    assert!(grew > 0, "some windows grew around what was kept by hand near their edge");
}

/// Issue #559: a pinned instance the user moved and then deleted is a tombstone, and a tombstone
/// is never an obstacle. A shape to avoid hides a fresh place in the settled fill; taking the
/// shape away (the edit) makes that place a creation, within the spacing of the tombstone's moved
/// point, while the tombstone's own slot lies far outside the window. The whole fill must create
/// it too, exactly as the window does.
#[test]
fn a_windowed_rederivation_beside_a_pinned_moved_tombstone_equals_the_whole_fill() {
    use fantasymapcraft_scatter::{Dirty, Settled, Shapes, Within, rederive_within};
    let spacing = 4.0;
    let sq = (spacing * Q as f64).round() as i64;
    let budget = ScatterBudget::default();
    let a = FillArea { size: [SCALE_ONE, SCALE_ONE], ..area(rect(0.0, 0.0, 400.0, 400.0), spacing, 1.0, 11) };
    let fp = vec![Mu(0.0); 2];
    let after = fill(&a, &fp, &Mask::default(), &Limits::default(), &budget, &Threads(2)).unwrap();
    let within_spacing = |p: GridPoint, q: GridPoint| {
        let (dx, dy) = (i128::from(p.x - q.x), i128::from(p.y - q.y));
        dx * dx + dy * dy < i128::from(sq) * i128::from(sq)
    };
    let cell_of_slot = |slot: SlotKey| (i64::from(slot.cell[0]), i64::from(slot.cell[1]));
    // A fresh place to hide, a moved point beside it within the spacing (and within the spacing
    // of no other fresh place), and a far slot whose instance is the one deleted.
    let mut found = None;
    'search: for target in &after.placed {
        let tc = cell_of_slot(target.slot);
        if !(25..=75).contains(&tc.0) || !(25..=75).contains(&tc.1) {
            continue;
        }
        for off in [(Q / 4, 0), (-Q / 4, 0), (0, Q / 4), (0, -Q / 4)] {
            let moved = GridPoint::new(target.xform.point().x + off.0, target.xform.point().y + off.1);
            let near: Vec<&Placed> = after.placed.iter().filter(|p| within_spacing(p.xform.point(), moved)).collect();
            if near.len() != 1 || near[0].slot != target.slot {
                continue;
            }
            let q = target.xform.point();
            let half = Q / 2;
            let avoid = region([
                GridPoint::new(q.x - half, q.y - half),
                GridPoint::new(q.x + half, q.y - half),
                GridPoint::new(q.x + half, q.y + half),
                GridPoint::new(q.x - half, q.y + half),
            ]);
            let before =
                fill(&a, &fp, &Mask { land: None, avoid: std::slice::from_ref(&avoid), stands: &[], hulls: &[] }, &Limits::default(), &budget, &Threads(2))
                    .unwrap();
            // Hiding the place changes no other fresh place (it frees no neighbouring dart).
            let before_set: BTreeSet<String> = before.placed.iter().map(|p| format!("{p:?}")).collect();
            let after_set: BTreeSet<String> = after.placed.iter().filter(|p| p.slot != target.slot).map(|p| format!("{p:?}")).collect();
            if before_set != after_set {
                continue;
            }
            let dead = before.placed.iter().enumerate().find(|(_, p)| {
                let dc = cell_of_slot(p.slot);
                (dc.0 - tc.0).abs().max((dc.1 - tc.1).abs()) >= 30
            });
            let Some((dead, _)) = dead else { continue };
            found = Some((target.clone(), avoid, before, dead, moved));
            break 'search;
        }
    }
    let Some((target, avoid, before, dead, moved)) = found else {
        panic!("no fresh place with a far slot beside it");
    };
    let mut ex = existing(&before);
    ex[dead].placement.pinned = true;
    ex[dead].placement.moved = true;
    ex[dead].placement.tombstone = true;
    ex[dead].xform.x = moved.x;
    ex[dead].xform.y = moved.y;
    let dead_slot_cell = GridPoint::new(cell_of_slot(ex[dead].slot).0 * sq, cell_of_slot(ex[dead].slot).1 * sq);
    // Settled: deriving the fill as it stands (the place still hidden) changes nothing.
    let settled = rederive(&before, &ex, Mu(spacing), &budget).unwrap();
    assert!(settled.update.is_empty() && settled.create.is_empty() && settled.remove.is_empty(), "the fill with the tombstone should be settled");
    // The edit: the shape to avoid is gone, so the hidden place should be created.
    let whole = rederive(&after, &ex, Mu(spacing), &budget).unwrap();
    let mask_dirty = [avoid.bounds().unwrap()];
    let mut shapes = |_| -> Result<Shapes, fantasymapcraft_scatter::ScatterError> { Ok(Shapes::default()) };
    let got = rederive_within(
        Settled { area: &a, footprints: &fp, existing: &ex },
        Dirty { mask: &mask_dirty, near: &[] },
        &Limits::default(),
        &budget,
        &Threads(2),
        &mut shapes,
    )
    .unwrap();
    match got {
        Within::Local { plan, window, .. } => {
            assert!(window.iter().all(|w| !w.contains(dead_slot_cell)), "the window should exclude the deleted slot");
            assert_eq!(changes(&plan), changes(&whole), "the window's plan is not the whole fill's");
            assert!(plan.create.iter().any(|p| p.slot == target.slot), "the window should create the place beside the tombstone");
            assert!(whole.create.iter().any(|p| p.slot == target.slot), "the whole fill should create the place beside the tombstone");
            same_reports("pinned moved tombstone", &plan, &whole, &ex, &window, spacing);
        }
        Within::Whole { why, .. } => panic!("the window fell back ({why:?})"),
    }
}

/// Issue #584 (F2): an orphan left from a larger area, scaled by hand, far outside the fill; its
/// override reset (the edit) with `near` covering its slot and place. Its slot holds no fresh
/// place, so the whole fill removes it, and the window, which must decide its slot however far
/// outside the fill it lies, removes it too.
#[test]
fn an_orphan_far_outside_the_fill_with_its_override_reset_is_removed_as_the_whole_fill_removes_it() {
    use fantasymapcraft_scatter::{Dirty, Settled, Shapes, Within, rederive_within};
    let spacing = 4.0;
    let sq = (spacing * Q as f64).round() as i64;
    let budget = ScatterBudget::default();
    let fp = vec![Mu(0.0); 2];
    let large = area(rect(0.0, 0.0, 200.0, 200.0), spacing, 1.0, 1);
    let small = area(rect(0.0, 0.0, 40.0, 40.0), spacing, 1.0, 1);
    let of = |a: &FillArea| fill(a, &fp, &Mask::default(), &Limits::default(), &budget, &Threads(1)).unwrap();
    let (fl, fs) = (of(&large), of(&small));
    let far = fl.placed.iter().find(|p| p.xform.x > 150 * Q && p.xform.y > 150 * Q).expect("a place far outside the small area").clone();
    let mut ex = existing(&fs);
    let id = ObjectId::from_raw(1_000_000).unwrap();
    ex.push(Existing {
        id,
        slot: far.slot,
        choice: far.choice.clone(),
        xform: far.xform,
        placement: PlacementOverrides { scaled: true, ..PlacementOverrides::default() },
    });
    let settled = rederive(&fs, &ex, Mu(spacing), &budget).unwrap();
    assert!(settled.update.is_empty() && settled.create.is_empty() && settled.remove.is_empty(), "the fill with the orphan should be settled");
    assert!(settled.orphaned.contains(&id), "the scaled instance should be an orphan");
    // The edit: the orphan's override is reset.
    if let Some(e) = ex.last_mut() {
        e.placement.scaled = false;
    }
    let whole = rederive(&fs, &ex, Mu(spacing), &budget).unwrap();
    assert!(whole.remove.contains(&id), "the whole fill should remove the orphan");
    let (cx, cy) = (i64::from(far.slot.cell[0]) * sq, i64::from(far.slot.cell[1]) * sq);
    let q = far.xform.point();
    let near = [fantasymapcraft_geom::GridRect::new(GridPoint::new(q.x.min(cx), q.y.min(cy)), GridPoint::new(q.x.max(cx + sq - 1), q.y.max(cy + sq - 1)))];
    let mut shapes = |_| -> Result<Shapes, fantasymapcraft_scatter::ScatterError> { Ok(Shapes::default()) };
    let got = rederive_within(
        Settled { area: &small, footprints: &fp, existing: &ex },
        Dirty { mask: &[], near: &near },
        &Limits::default(),
        &budget,
        &Threads(1),
        &mut shapes,
    )
    .unwrap();
    match got {
        Within::Local { plan, window, .. } => {
            assert_eq!(changes(&plan), changes(&whole), "the window's plan is not the whole fill's");
            same_reports("orphan far outside", &plan, &whole, &ex, &window, spacing);
        }
        Within::Whole { why, .. } => panic!("the window fell back ({why:?})"),
    }
}

/// What a window's plan reports held and orphaned is the whole plan's, for the instances whose
/// slot lies in the window: the report and the notices are built from them.
fn same_reports(
    what: &str,
    plan: &fantasymapcraft_scatter::Rederived,
    whole: &fantasymapcraft_scatter::Rederived,
    ex: &[Existing],
    window: &[fantasymapcraft_geom::GridRect],
    spacing: f64,
) {
    let sq = (spacing * Q as f64).round() as i64;
    let mine: BTreeSet<ObjectId> = ex
        .iter()
        .filter(|e| {
            let c = GridPoint::new(i64::from(e.slot.cell[0]) * sq, i64::from(e.slot.cell[1]) * sq);
            window.iter().any(|w| w.contains(c))
        })
        .map(|e| e.id)
        .collect();
    let within = |v: &[ObjectId]| v.iter().copied().filter(|i| mine.contains(i)).collect::<BTreeSet<_>>();
    assert_eq!(within(&plan.held), within(&whole.held), "{what}: held");
    assert_eq!(within(&plan.orphaned), within(&whole.orphaned), "{what}: orphaned");
}

fn cell_of(q: GridPoint, sq: i64) -> (i64, i64) {
    (q.x.div_euclid(sq), q.y.div_euclid(sq))
}

/// The point of cell `c` (side `sq`) nearest to `q`.
fn nearest_in(c: (i64, i64), sq: i64, q: GridPoint) -> GridPoint {
    GridPoint::new(q.x.clamp(c.0 * sq, c.0 * sq + sq - 1), q.y.clamp(c.1 * sq, c.1 * sq + sq - 1))
}

/// Review finding 4, the held chain: a pin held next to a row of trees scaled by hand, each
/// kept where it blocks the next one's fresh place, so the settled fill holds the whole chain and
/// removes the plain tree it ends on.
/// The pin moved far away frees the chain, which re-arranges more than 15 cells from it; the
/// window follows it there (the held spread and rule (b)) and equals the whole fill.
#[test]
fn a_held_chain_freed_far_from_its_window_is_followed_to_its_end() {
    use fantasymapcraft_scatter::{Dirty, Settled, Shapes, Within, rederive_within};
    let spacing = 4.0;
    let sq = (spacing * Q as f64).round() as i64;
    let budget = ScatterBudget::default();
    let mut found = 0;
    let a = FillArea { size: [SCALE_ONE, SCALE_ONE], ..area(rect(0.0, 0.0, 400.0, 400.0), spacing, 1.0, 11) };
    let fp = vec![Mu(0.0); 2];
    let fresh = fill(&a, &fp, &Mask::default(), &Limits::default(), &budget, &Threads(2)).unwrap();
    let at: std::collections::BTreeMap<(i64, i64), Vec<usize>> = existing(&fresh).iter().enumerate().fold(Default::default(), |mut m, (i, e)| {
        m.entry((i64::from(e.slot.cell[0]), i64::from(e.slot.cell[1]))).or_default().push(i);
        m
    });
    for row in 5..95i64 {
        if found >= 2 {
            break;
        }
        let seed = row;
        let mut ex = existing(&fresh);
        // The pin, in cell (9, row), at the point of its cell nearest the first tree of the chain.
        let (Some(&pin), Some(&first)) = (at.get(&(9, row)).and_then(|v| v.first()), at.get(&(10, row)).and_then(|v| v.first())) else { continue };
        let mut chain = vec![first];
        let fresh_of = |i: usize, ex: &[Existing]| ex[i].xform.point();
        let close = |p: GridPoint, q: GridPoint| {
            let (dx, dy) = (i128::from(p.x - q.x), i128::from(p.y - q.y));
            dx * dx + dy * dy < i128::from(sq) * i128::from(sq)
        };
        let target = nearest_in((9, row), sq, fresh_of(first, &ex));
        if !close(target, fresh_of(first, &ex)) {
            continue;
        }
        ex[pin].placement.pinned = true;
        ex[pin].xform.x = target.x;
        ex[pin].xform.y = target.y;
        // Each next tree in the next column, the one nearest the last one's fresh place.
        loop {
            let last = *chain.last().unwrap();
            let c = cell_of(fresh_of(last, &ex), sq);
            let next = (c.1 - 1..=c.1 + 1).flat_map(|y| at.get(&(c.0 + 1, y)).into_iter().flatten().copied()).min_by_key(|&j| {
                let (p, q) = (fresh_of(j, &ex), fresh_of(last, &ex));
                (i128::from(p.x - q.x).pow(2) + i128::from(p.y - q.y).pow(2), j)
            });
            let Some(next) = next else { break };
            let to = nearest_in(cell_of(fresh_of(last, &ex), sq), sq, fresh_of(next, &ex));
            if !close(to, fresh_of(next, &ex)) {
                break;
            }
            ex[last].placement.scaled = true;
            ex[last].xform.x = to.x;
            ex[last].xform.y = to.y;
            chain.push(next);
        }
        // The last one is left plain: blocked by the one before, the settled fill removes it, and
        // freed it comes back next to the chain's last cell, where only rule (b) looks.
        let plan = rederive(&fresh, &ex, Mu(spacing), &budget).unwrap();
        let ex = applied(&ex, &plan);
        let again = rederive(&fresh, &ex, Mu(spacing), &budget).unwrap();
        assert!(again.update.is_empty() && again.create.is_empty() && again.remove.is_empty(), "seed {seed}: settled");
        // The pin moved far by hand.
        let mut ex1 = ex.clone();
        let k = ex1.iter().position(|e| e.id == ObjectId::from_raw(pin as u64 + 1).unwrap()).unwrap();
        let (from, slot) = (ex1[k].xform.point(), ex1[k].slot);
        ex1[k].placement.moved = true;
        ex1[k].xform.x = 300 * Q;
        ex1[k].xform.y = 300 * Q;
        let to = ex1[k].xform.point();
        let cell = fantasymapcraft_geom::GridRect::new(
            GridPoint::new(i64::from(slot.cell[0]) * sq, i64::from(slot.cell[1]) * sq),
            GridPoint::new(i64::from(slot.cell[0]) * sq + sq - 1, i64::from(slot.cell[1]) * sq + sq - 1),
        );
        let near = [fantasymapcraft_geom::GridRect::new(from, from), fantasymapcraft_geom::GridRect::new(to, to), cell];
        let whole = rederive(&fresh, &ex1, Mu(spacing), &budget).unwrap();
        let far = whole.update.iter().map(|(_, p)| p.slot).chain(whole.create.iter().map(|p| p.slot)).any(|s| (i64::from(s.cell[0]) - 9).abs() > 15);
        if !far {
            continue;
        }
        found += 1;
        let mut shapes = |_| -> Result<Shapes, fantasymapcraft_scatter::ScatterError> { Ok(Shapes::default()) };
        let got = rederive_within(
            Settled { area: &a, footprints: &fp, existing: &ex1 },
            Dirty { mask: &[], near: &near },
            &Limits::default(),
            &budget,
            &Threads(2),
            &mut shapes,
        )
        .unwrap();
        match got {
            Within::Local { plan, window, .. } => {
                assert_eq!(changes(&plan), changes(&whole), "seed {seed}: the window does not follow the chain");
                same_reports(&format!("seed {seed}"), &plan, &whole, &ex1, &window, spacing);
            }
            Within::Whole { why, .. } => panic!("seed {seed}: the window fell back ({why:?})"),
        }
    }
    assert!(found > 0, "some chain re-arranges more than 15 cells from the pin");
}

/// Review finding 4, the mask radius: the largest footprints (0.99 of the most) and a long thin
/// road change fresh places more than 10 spacings from it, so a window started any closer than
/// the stated radius would miss them; the window equals the whole fill.
#[test]
fn the_largest_footprints_and_a_long_road_change_fresh_places_far_from_it() {
    use fantasymapcraft_scatter::{Clip, Dirty, Settled, Shapes, Within, rederive_within};
    let spacing = 3.0;
    let budget = ScatterBudget::default();
    let mut witnesses = 0;
    let mut s = Stream::new(100);
    for seed in 0..16u64 {
        let a = FillArea { size: [SCALE_ONE, SCALE_ONE], ..area(rect(0.0, 0.0, 600.0, 300.0), spacing, 1.0, 100 + seed) };
        let fp = vec![Mu(0.99 * MAX_FOOTPRINT_SPACINGS * spacing); 2];
        let (y, w) = (s.range(120.0, 180.0), s.range(1.5, 2.6));
        let road = region([grid([10.0, y]), grid([590.0, y + 1.0]), grid([590.0, y + 1.0 + w]), grid([10.0, y + w])]);
        let run =
            |avoid: &[MultiPolygon]| fill(&a, &fp, &Mask { land: None, avoid, stands: &[], hulls: &[] }, &Limits::default(), &budget, &Threads(2)).unwrap();
        let (old, new) = (run(&[]), run(std::slice::from_ref(&road)));
        let fresh: BTreeSet<String> = new.placed.iter().map(|p| format!("{p:?}")).collect();
        let r = 10.0 * spacing * Q as f64;
        witnesses += usize::from(old.placed.iter().any(|p| to_region(&road, p.xform.point()) > r && !fresh.contains(&format!("{p:?}"))));
        let ex = existing(&old);
        let whole = rederive(&new, &ex, Mu(spacing), &budget).unwrap();
        let mut shapes = |window| -> Result<Shapes, fantasymapcraft_scatter::ScatterError> {
            let clip = Clip::new(window);
            Ok(Shapes { land: None, avoid: vec![road.rings().filter_map(|g| clip.points(g.points())).collect()], stands: Vec::new(), hulls: Vec::new() })
        };
        let dirty = [road.bounds().unwrap()];
        let got = rederive_within(
            Settled { area: &a, footprints: &fp, existing: &ex },
            Dirty { mask: &dirty, near: &[] },
            &Limits::default(),
            &budget,
            &Threads(2),
            &mut shapes,
        )
        .unwrap();
        if let Within::Local { plan, .. } = got {
            assert_eq!(changes(&plan), changes(&whole), "seed {seed}: the window is not the whole fill");
        }
    }
    assert!(witnesses > 0, "some fresh place changes more than 10 spacings from the road");
}

#[test]
fn two_instances_moved_together_are_kept_even_inside_the_spacing() {
    let a = area(rect(0.0, 0.0, 60.0, 60.0), 4.0, 1.0, 8);
    let fresh = make(&a, 0.0);
    let mut ex = existing(&fresh);
    assert!(ex.len() > 2);
    for (i, e) in ex.iter_mut().take(2).enumerate() {
        e.placement.moved = true;
        e.xform.x = 20 * Q + i as i64;
        e.xform.y = 20 * Q;
    }
    let plan = rederive(&fresh, &ex, Mu(a.spacing_mu), &ScatterBudget::default()).unwrap();
    let after = applied(&ex, &plan);
    for e in &ex[..2] {
        let kept = after.iter().find(|p| p.id == e.id).expect("a moved instance survives");
        assert_eq!(kept.xform.point(), e.xform.point(), "the hand-moved position survives");
    }
    assert!(closest_pair(&ex[..2].iter().map(|e| e.xform.point()).collect::<Vec<_>>()) < a.spacing_mu * Q as f64);
}
