//! HP-10 §5 tests 1, 3 and 4: the identity corpus, 500 seeded operations on the 12-room fixture, with every
//! state checked.

use std::collections::{BTreeMap, BTreeSet};

use fantasymapcraft_battle::{MAX_COORD, Plan};

use crate::support::{Kind, Rng, Tally, fixture, identity, random_op};

/// The corpus from `seed`: the plan after 500 operations, and how many of each kind went through or were refused.
fn run(seed: u64, tally: &mut Tally) -> (Plan, BTreeMap<Kind, (u32, u32)>) {
    let mut plan = fixture(seed);
    let mut rng = Rng::new(seed);
    let mut ever = plan.walls().keys().copied().collect::<BTreeSet<_>>();
    let mut counts: BTreeMap<Kind, (u32, u32)> = BTreeMap::new();
    for _ in 0..500 {
        let (kind, style, out) = random_op(&plan, &mut rng);
        let entry = counts.entry(kind).or_default();
        match out {
            Ok((next, rep)) => {
                entry.0 += 1;
                identity(&plan, &next, &rep, kind, style, &mut ever, tally);
                plan = next;
            }
            // A refusal changes nothing: the plan is the one before, as the operation never touched it.
            Err(_) => entry.1 += 1,
        }
    }
    (plan, counts)
}

#[test]
fn the_identity_corpus_keeps_every_wall_id_style_and_opening_through_500_operations() {
    for seed in [1, 2, 3] {
        let mut tally = Tally::default();
        let (plan, counts) = run(seed, &mut tally);
        eprintln!("seed {seed}: {counts:?}, {tally:?}, {} walls, {} rooms, {} openings", plan.walls().len(), plan.rooms().len(), plan.openings().len());
        // Every kind of operation went through somewhere in the run, so each was checked.
        for kind in [Kind::Draw, Kind::Merge, Kind::Cut, Kind::Split, Kind::MoveVertex, Kind::Slide, Kind::Restyle, Kind::Place, Kind::DrawWall] {
            assert!(counts.get(&kind).is_some_and(|c| c.0 > 0), "seed {seed}: no {kind:?} went through: {counts:?}");
        }
        // The lines were followed across operations, so drift between them was measured.
        assert!(tally.followed > 0, "seed {seed}: no wall's line was followed from one operation to the next");
    }
}

/// HP-10 §5 test 4: after the 500 operations every corner is a sub-cell point (the type has no other), inside
/// the plane's bounds, and the same operations from the same seed give the same plan, bit for bit: nothing
/// drifts with hidden state.
#[test]
fn after_the_corpus_every_corner_is_on_the_grid_and_a_rerun_is_identical() {
    let (plan, _) = run(7, &mut Tally::default());
    for w in plan.walls().values() {
        for p in [w.a, w.b] {
            assert!(p.x.abs() <= MAX_COORD && p.y.abs() <= MAX_COORD, "{p:?}");
        }
    }
    let (again, _) = run(7, &mut Tally::default());
    assert_eq!(plan, again);
}
