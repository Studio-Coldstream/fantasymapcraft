//! How long one street edit takes on a town of capital size: about 1,500 stretches of street and 5,000
//! houses, every house worked out again and matched against those that stand. Prints the median and the
//! slowest of the edits; a measurement for a person, not a test. Laid out near the edit, it is laid out about the stretches the
//! edit changed; the app lays out about the old and new bounds of the whole street, which on a long street is more ground and
//! takes longer. Either way the plan is checked against the whole one, every list (what is kept, moved, made, removed, let go
//! and taken over) of the houses, back buildings and trees.
//!
//! `cargo run --release -p fantasymapcraft-city --example edit_timing`

#[path = "../tests/it/support.rs"]
mod support;

use fantasymapcraft_base::{Clock, Limits};
use fantasymapcraft_city::{
    BackKey, CityBudget, CityError, House, Line, Quarter, Rederived, Standing, Street, Town, TreeKey, TreeStyle, fill, fill_near, rederive, rederive_near,
};
use fantasymapcraft_doc::PlacementOverrides;
use fantasymapcraft_geom::{GridPoint, GridRect};
use fantasymapcraft_platform::SystemClock;
use support::{Stream, blocks, id, kinds, move_step, quarter, sheds};

const EDITS: usize = 60;

fn standing(houses: &[House]) -> Vec<Standing> {
    let kinds = kinds();
    let drawing = |h: &House| kinds.iter().find(|k| k.id == h.kind).map(|k| k.footprint);
    // Three in fifty were changed by hand.
    let pinned = |i: usize| PlacementOverrides { pinned: i % 50 == 3, variant: i % 50 == 1, tombstone: i % 50 == 2, ..PlacementOverrides::default() };
    let one =
        |(i, h): (usize, &House)| Some(Standing { id: id(i as u64 + 1), key: h.key, kind: h.kind, footprint: drawing(h)?, xform: h.xform, by_hand: pinned(i) });
    houses.iter().enumerate().filter_map(one).collect()
}

fn time(name: &str, town: &Town) -> Result<(), CityError> {
    let (limits, budget, clock) = (Limits::default(), CityBudget::default(), SystemClock::new());
    let houses = standing(&rederive(town, &[], &limits, &budget)?.create);
    // What was done by hand carried out once, so that an edit changes only what is about it.
    let kinds = kinds();
    let drawing = |kind: u32| kinds.iter().find(|k| k.id == kind).map(|k| k.footprint);
    let houses = settled(&houses, &rederive(town, &houses, &limits, &budget)?, &drawing, &mut 5_000_000);
    let mut s = Stream(3);
    let (mut took, mut kept, mut near) = (Vec::new(), 1.0f64, Vec::new());
    for _ in 0..EDITS {
        let mut after = town.clone();
        let street = s.below(after.streets.len());
        let step = s.below(after.streets[street].steps.len());
        move_step(&mut after.streets[street], step, [s.range(-1.6, 1.6), s.range(-1.6, 1.6)]);
        let t = clock.now();
        let plan = rederive(&after, &houses, &limits, &budget)?;
        took.push((clock.now() - t).as_secs_f64() * 1000.0);
        kept = kept.min(plan.keep.len() as f64 / houses.len() as f64);
        let t = clock.now();
        let (there, _) = rederive_near(&after, &houses, &limits, &budget, changed(&town.streets[street], &after.streets[street]))?;
        near.push((clock.now() - t).as_secs_f64() * 1000.0);
        if !same(&there, &plan) {
            println!("{name}: laid out near the edit, the plan differs");
        }
    }
    took.sort_by(f64::total_cmp);
    near.sort_by(f64::total_cmp);
    let stretches: usize = town.streets.iter().map(|s| s.steps.len() - 1).sum();
    println!(
        "{name}: {} houses, {stretches} stretches: one edit takes {:.1} ms (median of {EDITS}), {:.1} ms at the slowest; {:.1} % of the houses stay at the least",
        houses.len(),
        took[EDITS / 2],
        took[EDITS - 1],
        kept * 100.0
    );
    println!("{name}: laid out near the edit only, {:.1} ms (median), {:.1} ms at the slowest", near[EDITS / 2], near[EDITS - 1]);
    Ok(())
}

/// Whether two plans keep, move, make, remove, let go and take over the same (what is held or in the way is named only of
/// what was laid out again).
fn same<K: PartialEq>(a: &Rederived<K>, b: &Rederived<K>) -> bool {
    (&a.keep, &a.update, &a.create, &a.remove, &a.orphaned, &a.adopted) == (&b.keep, &b.update, &b.create, &b.remove, &b.orphaned, &b.adopted)
}

/// `standing` after `plan`, new ones with ids from `next` on.
fn settled<K: Copy>(standing: &[Standing<K>], plan: &Rederived<K>, drawing: &dyn Fn(u32) -> Option<GridRect>, next: &mut u64) -> Vec<Standing<K>> {
    let mut out: Vec<Standing<K>> = standing.iter().filter(|s| plan.keep.contains(&s.id)).copied().collect();
    for (id, h) in &plan.update {
        if let (Some(s), Some(footprint)) = (standing.iter().find(|s| s.id == *id), drawing(h.kind)) {
            out.push(Standing { key: h.key, kind: h.kind, xform: h.xform, footprint, ..*s });
        }
    }
    for h in &plan.create {
        *next += 1;
        if let Some(footprint) = drawing(h.kind) {
            out.push(Standing { id: id(*next), key: h.key, kind: h.kind, footprint, xform: h.xform, by_hand: PlacementOverrides::default() });
        }
    }
    out
}

/// Where the edit of `before` into `after` changed the street: the stretches that differ, as they were and are, with its width.
fn changed(before: &Street, after: &Street) -> GridRect {
    let lines = |s: &Street| match &s.line {
        Line::Straight => s.steps.windows(2).map(|w| vec![w[0].at, w[1].at]).collect::<Vec<_>>(),
        Line::Curved(spans) => spans.clone(),
    };
    let (a, b) = (lines(before), lines(after));
    let differ = a.iter().zip(&b).filter(|(x, y)| x != y).flat_map(|(x, y)| x.iter().chain(y)).copied();
    let r = GridRect::bounding(differ).unwrap_or(GridRect::new(before.steps[0].at, before.steps[0].at));
    let k = (after.width.0 * 1024.0) as i64;
    GridRect::new(GridPoint::new(r.min().x - k, r.min().y - k), GridPoint::new(r.max().x + k, r.max().y + k))
}

/// The same for a town that one quarter fills.
fn time_filled(name: &str, town: &Town) -> Result<(), CityError> {
    let (limits, budget, clock) = (Limits::default(), CityBudget::default(), SystemClock::new());
    let town = Town { rows: Vec::new(), ..town.clone() };
    let trees = TreeStyle { kinds: vec![support::kind(90, 0.9, 0.9, 1)], share: 0.3 };
    let quarters = [Quarter { trees, ..quarter(1, [-20.0, -20.0, 200.0, 200.0], 0.6) }];
    let first = fill(&town, &quarters, &[], &[], &[], &limits, &budget)?;
    let houses = standing(&first.houses.create);
    let drawing = |kind: u32| sheds().iter().find(|k| k.id == kind).map(|k| k.footprint);
    let back = |(h, n): (&House<BackKey>, u64)| {
        Some(Standing { id: id(n), key: h.key, kind: h.kind, footprint: drawing(h.kind)?, xform: h.xform, by_hand: PlacementOverrides::default() })
    };
    let backs: Vec<_> = first.backs.create.iter().zip(1_000_000..).filter_map(back).collect();
    let tree = |(h, n): (&House<TreeKey>, u64)| Standing {
        id: id(n),
        key: h.key,
        kind: h.kind,
        footprint: quarters[0].trees.kinds[0].footprint,
        xform: h.xform,
        by_hand: PlacementOverrides::default(),
    };
    let trees: Vec<_> = first.trees.create.iter().zip(2_000_000..).map(tree).collect();
    let again = fill(&town, &quarters, &houses, &backs, &trees, &limits, &budget)?;
    let all: Vec<_> = kinds().into_iter().chain(sheds()).chain(quarters[0].trees.kinds.clone()).collect();
    let drawing = |kind: u32| all.iter().find(|k| k.id == kind).map(|k| k.footprint);
    let next = &mut 5_000_000;
    let (houses, backs, trees) =
        (settled(&houses, &again.houses, &drawing, next), settled(&backs, &again.backs, &drawing, next), settled(&trees, &again.trees, &drawing, next));
    let mut s = Stream(3);
    let (mut took, mut kept, mut near) = (Vec::new(), 1.0f64, Vec::new());
    for _ in 0..EDITS {
        let mut after = town.clone();
        let street = s.below(after.streets.len());
        let step = s.below(after.streets[street].steps.len());
        move_step(&mut after.streets[street], step, [s.range(-1.6, 1.6), s.range(-1.6, 1.6)]);
        let t = clock.now();
        let plan = fill(&after, &quarters, &houses, &backs, &trees, &limits, &budget)?;
        took.push((clock.now() - t).as_secs_f64() * 1000.0);
        kept = kept.min((plan.houses.keep.len() + plan.backs.keep.len()) as f64 / (houses.len() + backs.len()) as f64);
        let t = clock.now();
        let there = fill_near(&after, &quarters, (&houses, &backs, &trees), &limits, &budget, changed(&town.streets[street], &after.streets[street]))?;
        near.push((clock.now() - t).as_secs_f64() * 1000.0);
        if !(same(&there.houses, &plan.houses) && same(&there.backs, &plan.backs) && same(&there.trees, &plan.trees)) {
            println!("{name}: filled near the edit, the plan differs");
        }
    }
    took.sort_by(f64::total_cmp);
    near.sort_by(f64::total_cmp);
    println!(
        "{name}, filled by a quarter: {} houses, {} back buildings, {} trees: one edit takes {:.1} ms (median of {EDITS}), {:.1} ms at the slowest; {:.1} % of them stay at the least",
        houses.len(),
        backs.len(),
        trees.len(),
        took[EDITS / 2],
        took[EDITS - 1],
        kept * 100.0
    );
    println!("{name}, filled by a quarter: laid out near the edit only, {:.1} ms (median), {:.1} ms at the slowest", near[EDITS / 2], near[EDITS - 1]);
    let t = clock.now();
    let found = fantasymapcraft_city::blocks(&town, &limits, &budget)?.len();
    println!("{name}: {found} blocks found in {:.1} ms", (clock.now() - t).as_secs_f64() * 1000.0);
    Ok(())
}

fn main() -> Result<(), CityError> {
    for (name, curved) in [("straight", false), ("curved", true)] {
        let town = blocks(19, 19, 8.6, curved, 5);
        time(name, &town)?;
        time_filled(name, &town)?;
    }
    Ok(())
}
