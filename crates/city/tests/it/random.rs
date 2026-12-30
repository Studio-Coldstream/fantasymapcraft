//! The guarantee, and what was done by hand, on towns that are not tidy: long stretches and very short
//! ones, sharp bends, closed streets, streets that cross anywhere, straight and smooth.

use std::collections::BTreeSet;

use fantasymapcraft_base::canon::canon_sin_cos;
use fantasymapcraft_base::{Mu, ObjectId};
use fantasymapcraft_city::{Line, Standing, Step, StepKey, Street, Town};
use fantasymapcraft_doc::PlacementOverrides;
use fantasymapcraft_geom::GridPoint;

use crate::edits::{gardens, left, settles};
use crate::support::{Stream, both_sides, grid, id, kind, redraw, smooth, style};
use crate::{again, apply, detach, nothing_collides, yards_are_clear};

const WIDTHS: [f64; 4] = [0.6, 1.2, 1.8, 3.0];

fn town(s: &mut Stream, curved: bool) -> Town {
    let mut key = 0;
    let streets: Vec<Street> = (0..2 + s.below(4))
        .map(|i| {
            let (mut at, mut turn) = ([s.range(-15.0, 15.0), s.range(-15.0, 15.0)], s.range(0.0, 1.0));
            let mut steps: Vec<Step> = (0..2 + s.below(5))
                .map(|_| {
                    let step = Step { key: StepKey(key), at: grid(at[0], at[1]) };
                    key += 1;
                    let length = match s.below(6) {
                        0 => s.range(0.05, 2.0),
                        1 => s.range(2.0, 8.0),
                        2 => s.range(60.0, 160.0),
                        _ => s.range(8.0, 40.0),
                    };
                    // Mostly gentle turns; one in three up to a hairpin.
                    let most = if s.below(3) == 0 { 0.45 } else { 0.08 };
                    turn += s.range(-most, most);
                    let (sin, cos) = canon_sin_cos(turn);
                    at = [at[0] + cos * length, at[1] + sin * length];
                    step
                })
                .collect();
            if steps.len() > 3 && s.below(4) == 0 {
                steps.push(steps[0]);
            }
            let line = if curved { smooth(&steps) } else { Line::Straight };
            Street { id: id(i as u64 + 1), steps, width: Mu(WIDTHS[s.below(4)]), line }
        })
        .collect();
    let mut rows = both_sides(&streets, 0);
    rows.iter_mut().for_each(|r| r.style = s.below(2));
    Town { streets, rows, styles: vec![style(0.95, s.word()), style(0.8, s.word())], obstacles: Vec::new() }
}

/// One seeded edit to a street: a step moved (both ends of a closed one together), its width, or the
/// style of its rows.
fn change(town: &mut Town, s: &mut Stream) {
    let i = s.below(town.streets.len());
    let street = &mut town.streets[i];
    match s.below(4) {
        0 => street.width = Mu(WIDTHS[s.below(4)]),
        1 => {
            let of = street.id;
            town.rows.iter_mut().filter(|r| r.street == of).for_each(|r| r.style = 1 - r.style);
        }
        _ => {
            let (key, by) = (street.steps[s.below(street.steps.len())].key, [s.range(-4096.0, 4096.0) as i64, s.range(-4096.0, 4096.0) as i64]);
            street.steps.iter_mut().filter(|t| t.key == key).for_each(|t| t.at = GridPoint::new(t.at.x + by[0], t.at.y + by[1]));
            redraw(street);
        }
    }
}

#[test]
fn any_edit_leaves_houses_out_of_its_reach_bit_for_bit() {
    let (mut kept, mut promised, mut edits) = (0.0, 0.0, 0.0);
    for seed in 0..240 {
        let mut s = Stream(seed * 7919 + 1);
        let before = town(&mut s, seed % 2 == 1);
        let houses = apply(&before, &[], &again(&before, &[]), &mut 1000);
        nothing_collides(&before, &houses);
        let plan = again(&before, &houses);
        yards_are_clear(&before, &houses, &plan.yards);
        let was = gardens(&plan);
        for _ in 0..3 {
            let mut after = before.clone();
            change(&mut after, &mut s);
            if houses.is_empty() {
                continue;
            }
            let [k, _, p] = left(&before, &after, &houses, &was);
            (kept, promised, edits) = (kept + k, promised + p, edits + 1.0);
        }
    }
    println!("{edits} edits: {:.1} % of the houses stay on average, {:.1} % are promised", kept / edits * 100.0, promised / edits * 100.0);
    assert!(promised / edits > 0.5, "the guarantee promises next to nothing");
}

#[test]
fn one_key_holds_one_house_and_a_second_look_changes_nothing() {
    let (mut orphans, mut edits) = (0, 0);
    for seed in 0..300u64 {
        let mut s = Stream(seed * 104_729 + 3);
        let mut town = town(&mut s, seed % 4 == 3);
        let mut next = 1000;
        let mut houses = apply(&town, &[], &again(&town, &[]), &mut next);
        let o = PlacementOverrides::default();
        for h in &mut houses {
            match s.below(10) {
                0 => h.by_hand.pinned = true,
                1 => h.by_hand.tombstone = true,
                2 => {
                    h.by_hand.moved = true;
                    h.xform.x += s.range(-1500.0, 1500.0) as i64;
                    h.xform.y += s.range(-1500.0, 1500.0) as i64;
                }
                4 => (h.xform.scale, h.by_hand.scaled) = (h.xform.scale / 10 * 11, true),
                3 => (h.kind, h.footprint, h.by_hand.variant) = (77, kind(77, 1.6, 2.4, 1).footprint, true),
                _ => {}
            }
        }
        let mut key = 1000;
        for _ in 0..4 {
            let i = s.below(town.streets.len());
            let closed = town.streets[i].steps.first().map(|s| s.key) == town.streets[i].steps.last().map(|s| s.key);
            let (n, street) = (town.streets[i].steps.len(), &mut town.streets[i]);
            match s.below(5) {
                0 => {
                    let (j, jog) = (1 + s.below(n - 1), [s.range(-2048.0, 2048.0) as i64, s.range(-2048.0, 2048.0) as i64]);
                    let (a, b) = (street.steps[j - 1].at, street.steps[j].at);
                    key += 1;
                    street.steps.insert(j, Step { key: StepKey(key), at: GridPoint::new((a.x + b.x) / 2 + jog[0], (a.y + b.y) / 2 + jog[1]) });
                    redraw(street);
                }
                1 => {
                    street.steps.reverse();
                    redraw(street);
                }
                2 if n > 2 && !closed => {
                    street.steps.remove(s.below(n));
                    redraw(street);
                }
                _ => change(&mut town, &mut s),
            }
            let plan = again(&town, &houses);
            edits += 1;
            orphans += plan.orphaned.len();
            let by_hand: Vec<ObjectId> = houses.iter().filter(|h| h.by_hand != o).map(|h| h.id).collect();
            assert!(plan.orphaned.iter().all(|i| by_hand.contains(i)) && !plan.remove.iter().any(|i| by_hand.contains(i)), "seed {seed}");
            detach(&mut town, &houses, &plan);
            houses = apply(&town, &houses, &plan, &mut next);
            let mut keys = BTreeSet::new();
            assert!(houses.iter().all(|h: &Standing| keys.insert(h.key)), "seed {seed}: two houses with one key");
            let rest = again(&town, &houses);
            yards_are_clear(&town, &houses, &rest.yards);
            assert!(settles(&rest), "seed {seed} was not settled: {rest:?}");
        }
    }
    println!("{edits} edits, {orphans} orphans");
    assert!(orphans > 0);
}
