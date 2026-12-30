//! What edits do to houses that stand: the guarantee of the crate's documentation, and what the user
//! did by hand.

use std::collections::{BTreeMap, BTreeSet};

use fantasymapcraft_base::canon::canon_sin_cos;
use fantasymapcraft_base::{Limits, Mu, ObjectId};
use fantasymapcraft_city::{CityBudget, HouseKey, HouseKind, Line, Rederived, RowStyle, SIZE_VARY, Side, Standing, Step, StepKey, Street, Town, Yards, reach};
use fantasymapcraft_doc::PlacementOverrides;
use fantasymapcraft_geom::{GridPoint, Ring};

use crate::support::{Stream, blocks, both_sides, grid, id, kind, move_step, redraw, shape, smooth};
use crate::{again, apply, build, corners, detach, f, gap, nothing_collides, shuffle, spans, stretch};

/// The fixture: 40 blocks and about 2,000 houses.
fn town(curved: bool) -> Town {
    blocks(8, 5, 20.0, curved, 77)
}

fn settled(town: &Town, next: &mut u64) -> Vec<Standing> {
    let plan = again(town, &[]);
    let rows = build(town);
    assert_eq!((&plan.create, &plan.yards), (&rows.houses, &rows.yards), "with nothing standing the plan is the rows");
    apply(town, &[], &plan, next)
}

type Pieces = Vec<([f64; 2], [f64; 2])>;

/// Every stretch by its two step keys: its line, its street's width and its rows' styles.
type Stretches = BTreeMap<(StepKey, StepKey), (Vec<GridPoint>, u64, Vec<(Side, RowStyle)>)>;

fn stretches(town: &Town) -> Stretches {
    let mut out = BTreeMap::new();
    for s in &town.streets {
        // Rows here run along whole streets.
        let mut rows: Vec<(Side, RowStyle)> = town.rows.iter().filter(|r| r.street == s.id).map(|r| (r.side, town.styles[r.style].clone())).collect();
        rows.sort_by_key(|r| r.0);
        for (w, line) in s.steps.windows(2).zip(spans(s)) {
            out.insert((w[0].key, w[1].key), (line, s.width.0.to_bits(), rows.clone()));
        }
    }
    out
}

fn pieces(line: &[GridPoint]) -> Pieces {
    line.windows(2).map(|w| (f(w[0]), f(w[1]))).collect()
}

fn near(p: [f64; 2], pieces: &Pieces, r: f64) -> bool {
    pieces.iter().any(|s| gap(p, s.0, s.1) <= r)
}

/// The reach by the words of its documentation, in quanta.
fn carried(town: &Town) -> f64 {
    let most = |of: &dyn Fn(&RowStyle) -> f64| town.styles.iter().map(of).fold(0.0, f64::max);
    let kinds = |s: &RowStyle, size: fn(&HouseKind) -> i64| s.kinds.iter().map(size).max().unwrap_or(0) as f64 / 1024.0 * (1.0 + SIZE_VARY);
    let deep = most(&|s| s.set_back.0 + s.stagger.0 + s.yards.depth[1].0 + kinds(s, |k| k.footprint.max().y - k.footprint.min().y));
    let wide = most(&|s| kinds(s, |k| k.footprint.max().x - k.footprint.min().x));
    let street = town.streets.iter().map(|s| s.width.0).fold(0.0, f64::max);
    let narrow = |s: &RowStyle| {
        let least = s.kinds.iter().map(|k| k.footprint.max().x - k.footprint.min().x).min().unwrap_or(0);
        least as f64 / 1024.0 * (1.0 - s.variety * SIZE_VARY)
    };
    let narrowest = town.styles.iter().map(narrow).fold(wide, f64::min);
    let aside = (wide - narrowest).max(wide / 2.0);
    (street + 2.0 * deep + wide + most(&narrow) + aside + most(&|s| s.set_back.0) + most(&|s| s.gap[1].0)) * 1024.0
}

/// The houses the guarantee keeps for an edit of streets and rows, by the words of the documentation.
fn guaranteed(before: &Town, after: &Town, houses: &[Standing]) -> Vec<HouseKey> {
    let r = carried(before).max(carried(after));
    let told = reach(after, &Limits::default(), &CityBudget::default()).expect("a reach").0 * 1024.0;
    assert!((told - carried(after)).abs() <= 1.0, "reach says {told}");
    let (old, new) = (stretches(before), stretches(after));
    let ground: Pieces =
        old.iter().filter(|(k, l)| new.get(k) != Some(l)).chain(new.iter().filter(|(k, l)| old.get(k) != Some(l))).flat_map(|(_, l)| pieces(&l.0)).collect();
    let own = |k: HouseKey| stretch(before, k).map(|(s, i)| (s.steps[i].key, s.steps[i + 1].key)).expect("its stretch");
    houses.iter().filter(|h| old.get(&own(h.key)) == new.get(&own(h.key)) && !corners(h).iter().any(|&c| near(c, &ground, r))).map(|h| h.key).collect()
}

/// The front yards by their houses' keys.
pub type Gardens = BTreeMap<HouseKey, Ring>;

pub fn gardens(plan: &Rederived) -> Gardens {
    plan.yards.iter().cloned().collect()
}

/// What one edit leaves of the houses: the share that stays bit for bit, the share that keeps its id, and the
/// share the guarantee promises, which must all be among the first, their yards too (`was` before).
pub fn left(before: &Town, after: &Town, houses: &[Standing], was: &Gardens) -> [f64; 3] {
    let plan = again(after, houses);
    let kept: BTreeSet<ObjectId> = plan.keep.iter().copied().collect();
    let promise = guaranteed(before, after, houses);
    let by_key: BTreeMap<HouseKey, ObjectId> = houses.iter().map(|h| (h.key, h.id)).collect();
    let now = gardens(&plan);
    for k in &promise {
        assert!(kept.contains(&by_key[k]), "{k:?} changed, beyond the edit's reach");
        assert_eq!(was.get(k), now.get(k), "the yard of {k:?} changed, beyond the edit's reach");
    }
    [kept.len(), houses.len() - plan.remove.len(), promise.len()].map(|n| n as f64 / houses.len() as f64)
}

#[test]
fn moving_a_step_by_a_lots_depth_leaves_the_rest_bit_for_bit() {
    for curved in [false, true] {
        let before = town(curved);
        let mut s = Stream(5);
        let houses = settled(&before, &mut 1000);
        assert!(houses.len() > 1800, "{} houses", houses.len());
        let was = gardens(&again(&before, &houses));
        // Every step of one street, then every crossing with both its streets.
        let steps: Vec<(usize, usize)> = before.streets.iter().enumerate().flat_map(|(i, s)| (0..s.steps.len()).map(move |k| (i, k))).collect();
        let at = |&(i, k): &(usize, usize)| before.streets[i].steps[k].at;
        let crossings: Vec<Vec<(usize, usize)>> = steps.iter().filter_map(|a| steps.iter().find(|b| *b > a && at(b) == at(a)).map(|b| vec![*a, *b])).collect();
        for (what, edits) in [("steps", steps.iter().map(|&a| vec![a]).collect()), ("crossings", crossings)] {
            let results: Vec<[f64; 3]> = edits
                .iter()
                .map(|edit| {
                    // 1.6 map units, the depth of a house and its set-back, in a seeded direction.
                    let (sin, cos) = canon_sin_cos(s.range(0.0, 1.0));
                    let mut after = before.clone();
                    edit.iter().for_each(|&(i, k)| move_step(&mut after.streets[i], k, [1.6 * cos, 1.6 * sin]));
                    left(&before, &after, &houses, &was)
                })
                .collect();
            let least = |k: usize| results.iter().map(|r| r[k]).fold(1.0, f64::min);
            let mean = |k: usize| results.iter().map(|r| r[k]).sum::<f64>() / results.len() as f64;
            println!(
                "curved {curved}, {} houses, {} {what}: {:.1} % stay bit for bit at the least, {:.1} % on average; {:.1} % keep their ids at the least; {:.1} % are promised on average",
                houses.len(),
                results.len(),
                least(0) * 100.0,
                mean(0) * 100.0,
                least(1) * 100.0,
                mean(2) * 100.0
            );
            assert!(least(0) >= 0.9, "only {} of the houses stay", least(0));
            assert!(mean(2) > 0.85, "the guarantee promises next to nothing");
        }
    }
}

#[test]
fn a_landmark_or_a_house_moved_by_hand_changes_only_the_houses_about_it() {
    let before = town(true);
    let houses = settled(&before, &mut 1000);
    let r = reach(&before, &Limits::default(), &CityBudget::default()).expect("a reach").0 * 1024.0;
    let mut after = before.clone();
    after.obstacles.push(shape(&[[77.0, 57.0], [83.0, 57.0], [83.0, 63.0], [77.0, 63.0]]));
    let plan = again(&after, &houses);
    assert!(!plan.remove.is_empty());
    let far = |p: [f64; 2]| houses.iter().filter(move |h| corners(h).iter().all(|&c| gap(c, p, p) > r + 5.0 * 1024.0));
    let place = f(grid(80.0, 60.0));
    assert!(far(place).count() > houses.len() / 2 && far(place).all(|h| plan.keep.contains(&h.id)));
    // A house dragged along its row: its neighbours make room, nobody else.
    let mut dragged = houses.clone();
    let one = houses.iter().position(|h| h.key.ordinal == 2).expect("a house");
    dragged[one].xform.x += 900;
    dragged[one].by_hand.moved = true;
    let plan = again(&before, &dragged);
    let place = corners(&houses[one])[0];
    assert!(plan.keep.contains(&houses[one].id) && far(place).all(|h| plan.keep.contains(&h.id)));
}

#[derive(Clone, Copy, Debug)]
enum Edit {
    Move,
    Insert,
    Delete,
    Cut,
    Join,
    Turn,
    Remove,
    Add,
}

/// One seeded edit; `false` when the town has no place for it.
fn edit(town: &mut Town, e: Edit, s: &mut Stream, key: &mut u32) -> bool {
    let i = s.below(town.streets.len());
    let n = town.streets[i].steps.len();
    let inner = 1 + s.below(n.max(3) - 2);
    match e {
        Edit::Move => move_step(&mut town.streets[i], s.below(n), [s.range(-2.5, 2.5), s.range(-2.5, 2.5)]),
        Edit::Insert => {
            let (a, b) = (town.streets[i].steps[inner - 1].at, town.streets[i].steps[inner].at);
            *key += 1;
            let at = GridPoint::new((a.x + b.x) / 2 + s.range(-500.0, 500.0) as i64, (a.y + b.y) / 2 + s.range(-500.0, 500.0) as i64);
            town.streets[i].steps.insert(inner, Step { key: StepKey(*key), at });
            redraw(&mut town.streets[i]);
        }
        Edit::Delete if n > 3 => {
            town.streets[i].steps.remove(inner);
            redraw(&mut town.streets[i]);
        }
        Edit::Cut if n > 4 => {
            let steps = town.streets[i].steps.split_off(inner);
            town.streets[i].steps.push(steps[0]);
            if steps.len() < 2 {
                return true;
            }
            *key += 1;
            let new = Street { id: id(u64::from(*key) + 500), steps, ..town.streets[i].clone() };
            town.streets.push(new);
            redraw(&mut town.streets[i]);
            let last = town.streets.len() - 1;
            redraw(&mut town.streets[last]);
        }
        Edit::Join => {
            let ends = |t: &Town| {
                (0..t.streets.len()).find_map(|a| {
                    t.streets
                        .iter()
                        .position(|b| t.streets[a].steps.last().map(|s| s.key) == b.steps.first().map(|s| s.key))
                        .filter(|&b| b != a)
                        .map(|b| (a, b))
                })
            };
            let Some((a, b)) = ends(town) else { return false };
            let tail = town.streets[b].steps[1..].to_vec();
            town.streets[a].steps.extend(tail);
            town.streets.remove(b);
            let a = if b < a { a - 1 } else { a };
            redraw(&mut town.streets[a]);
        }
        Edit::Turn => {
            // An end shared with the street this one was cut from gets a key of its own.
            for end in [0, n - 1] {
                let k = town.streets[i].steps[end].key;
                if town.streets.iter().flat_map(|s| &s.steps).filter(|s| s.key == k).count() > 1 {
                    *key += 1;
                    town.streets[i].steps[end].key = StepKey(*key);
                }
            }
            town.streets[i].steps.reverse();
            redraw(&mut town.streets[i]);
        }
        Edit::Remove => {
            town.streets.remove(i);
        }
        Edit::Add => {
            let (x, y) = (s.range(20.0, 100.0), s.range(20.0, 60.0));
            let steps: Vec<Step> = [(0.0, 0.0), (9.0, 8.0), (20.0, 14.0)]
                .iter()
                .map(|d| {
                    *key += 1;
                    Step { key: StepKey(*key), at: grid(x + d.0, y + d.1) }
                })
                .collect();
            town.streets.push(Street { id: id(u64::from(*key) + 500), line: smooth(&steps), steps, width: Mu(1.5) });
        }
        _ => return false,
    }
    town.rows = both_sides(&town.streets, 0);
    true
}

#[test]
fn what_the_user_did_by_hand_survives_thirty_edits() {
    let mut town = town(true);
    let (mut next, mut key, mut s) = (1000, 10_000, Stream(31));
    let mut houses = settled(&town, &mut next);
    shuffle(&mut s, &mut houses);
    let o = PlacementOverrides::default();
    let church = kind(77, 1.6, 2.4, 1);
    for (i, h) in houses.iter_mut().take(130).enumerate() {
        match i {
            0..50 => h.by_hand = PlacementOverrides { pinned: true, ..o },
            50..100 => h.by_hand = PlacementOverrides { tombstone: true, ..o },
            // A kind the rows do not build.
            100..120 => (h.kind, h.footprint, h.by_hand) = (church.id, church.footprint, PlacementOverrides { variant: true, ..o }),
            _ => {
                h.xform.x += 700;
                h.by_hand = PlacementOverrides { moved: true, ..o };
            }
        }
    }
    let hand: Vec<Standing> = houses[..130].to_vec();
    houses = apply(&town, &houses, &again(&town, &houses), &mut next);
    nothing_collides(&town, &houses);
    use Edit::{Add, Cut, Delete, Insert, Join, Move, Remove, Turn};
    let order = [Move, Move, Insert, Move, Cut, Move, Delete, Turn, Join, Move, Add, Insert, Move, Cut, Remove];
    let (mut done, mut adopted, mut orphans) = (0, 0, BTreeSet::new());
    for e in order.iter().chain(&order).chain(&[Move; 6]) {
        if done == 30 || !edit(&mut town, *e, &mut s, &mut key) {
            continue;
        }
        done += 1;
        let plan = again(&town, &houses);
        detach(&mut town, &houses, &plan);
        houses = apply(&town, &houses, &plan, &mut next);
        adopted += plan.adopted.iter().filter(|a| hand.iter().any(|h| h.id == **a)).count();
        orphans.extend(plan.orphaned.iter().copied());
        assert!(orphans.iter().all(|o| hand.iter().any(|h| h.id == *o)), "{e:?}: an orphan nobody changed");
        let now: BTreeMap<ObjectId, &Standing> = houses.iter().map(|h| (h.id, h)).collect();
        let mut keys = BTreeSet::new();
        assert!(houses.iter().all(|h| keys.insert(h.key)), "{e:?}: two houses with one key");
        for h in hand.iter().filter(|h| !orphans.contains(&h.id)) {
            let at = now.get(&h.id).unwrap_or_else(|| panic!("{e:?} lost {}", h.id));
            assert_eq!((at.by_hand, at.kind, at.footprint), (h.by_hand, h.kind, h.footprint), "{e:?}");
            let o = h.by_hand;
            assert!(o.variant || o.tombstone || at.xform == h.xform, "{e:?} moved a house kept by hand");
            let (street, i) = stretch(&town, at.key).unwrap_or_else(|| panic!("{e:?}: {} lost its lot in silence", h.id));
            if (o.variant || o.tombstone) && !plan.held.contains(&h.id) {
                let line = pieces(&spans(street)[i]);
                // Behind its yard, if it has one.
                let far = street.width.0 / 2.0 + town.styles[0].yards.depth[1].0 + 1.0;
                assert!(corners(at)[..2].iter().any(|&c| near(c, &line, far * 1024.0)), "{e:?}: {} left its street", h.id);
            }
        }
        nothing_collides(&town, &houses);
        let rest = again(&town, &houses);
        assert!(settles(&rest), "{e:?} was not settled: {rest:?}");
        // However the houses are listed.
        let mut shuffled = houses.clone();
        shuffle(&mut s, &mut shuffled);
        assert_eq!(again(&town, &shuffled), rest);
    }
    println!(
        "{done} edits: of {} houses changed by hand, {} took over another lot at times, {} left their rows as orphans, 0 lost",
        hand.len(),
        adopted,
        orphans.len()
    );
    assert!(done == 30 && orphans.len() * 2 < hand.len());
}

/// Whether a plan has nothing left to do.
pub fn settles(plan: &Rederived) -> bool {
    plan.update.is_empty() && plan.create.is_empty() && plan.remove.is_empty() && plan.orphaned.is_empty()
}

#[test]
fn cutting_a_street_and_joining_it_again_changes_no_house() {
    // Straight, so the cut does not change the line either.
    let whole = town(false);
    let houses = settled(&whole, &mut 1000);
    let mut cut = whole.clone();
    let tail = cut.streets[2].steps.split_off(6);
    cut.streets[2].steps.push(tail[0]);
    cut.streets.push(Street { id: id(999), steps: tail, width: whole.streets[2].width, line: Line::Straight });
    cut.rows = both_sides(&cut.streets, 0);
    assert_eq!(again(&cut, &houses).keep.len(), houses.len());
    assert_eq!(build(&cut), build(&whole));
}

#[test]
fn a_step_put_into_a_straight_street_or_its_turning_round_loses_nothing_done_by_hand() {
    let before = town(false);
    let mut next = 1000;
    let mut houses = settled(&before, &mut next);
    let street = before.streets[3].id;
    let on = |h: &Standing| stretch(&before, h.key).is_some_and(|(s, i)| s.id == street && i == 4);
    // One of every four, and on the stretch to be split some that stand about its middle.
    for h in houses.iter_mut().filter(|h| h.key.ordinal % 4 == 1 || on(h) && h.key.ordinal == 3) {
        h.by_hand.variant = true;
    }
    houses = apply(&before, &houses, &again(&before, &houses), &mut next);
    let mut split = before.clone();
    let (a, b) = (split.streets[3].steps[4].at, split.streets[3].steps[5].at);
    split.streets[3].steps.insert(5, Step { key: StepKey(9999), at: GridPoint::new((a.x + b.x) / 2, (a.y + b.y) / 2) });
    let plan = again(&split, &houses);
    assert!(plan.orphaned.is_empty() && plan.adopted.iter().any(|i| houses.iter().any(|h| h.id == *i && h.by_hand.variant)));
    // Only that stretch, and corners beside it, changed.
    let same = houses.iter().filter(|h| !on(h) && !plan.keep.contains(&h.id)).count();
    assert!(same * 100 < houses.len(), "{same} houses on other stretches changed");
    let mut turned = before.clone();
    turned.streets[3].steps.reverse();
    for r in &mut turned.rows {
        if r.street == street {
            r.side = if r.side == Side::Left { Side::Right } else { Side::Left };
        }
    }
    let plan = again(&turned, &houses);
    assert!(plan.orphaned.is_empty() && !plan.adopted.is_empty());
    // Each is still on its side of the street, near where it was.
    for h in apply(&turned, &houses, &plan, &mut next).iter().filter(|h| h.by_hand.variant) {
        let was = houses.iter().find(|w| w.id == h.id).expect("an old house");
        assert!(gap(corners(h)[0], corners(was)[0], corners(was)[1]) < 4.0 * 1024.0, "{:?} went from {:?} to {:?}", h.id, was.key, h.key);
    }
    // Those resized by hand, or turned to look away from the street, hold no lot on the other side of it.
    for half_turn in [0, 1 << 15] {
        for h in houses.iter_mut().filter(|h| h.by_hand != PlacementOverrides::default()) {
            h.by_hand = PlacementOverrides { scaled: true, ..PlacementOverrides::default() };
            h.xform.scale = h.xform.scale / 10 * 9;
            h.xform.rotation = h.xform.rotation.wrapping_add(half_turn);
        }
        assert!(again(&before, &houses).orphaned.is_empty(), "to resize or turn a house is not to take it off its lot");
        let after = apply(&turned, &houses, &again(&turned, &houses), &mut next);
        let side = |h: &Standing| {
            let (s, i) = stretch(&turned, h.key).expect("its street");
            let (a, b, p) = (f(s.steps[i].at), f(s.steps[i + 1].at), corners(h));
            let mid = [(p[0][0] + p[2][0]) / 2.0, (p[0][1] + p[2][1]) / 2.0];
            (s.id == street).then(|| if (b[0] - a[0]) * (mid[1] - a[1]) - (b[1] - a[1]) * (mid[0] - a[0]) < 0.0 { Side::Left } else { Side::Right })
        };
        let resized: Vec<_> = after.iter().filter(|h| h.by_hand.scaled).filter_map(|h| Some((h.key.side, side(h)?))).collect();
        assert!(resized.len() > 10 && resized.iter().all(|(k, s)| k == s), "{resized:?}");
    }
}

#[test]
fn a_deleted_house_takes_no_lot_that_a_house_which_goes_stood_closer_to() {
    let street = |split: Option<f64>| {
        let steps = [Some((1, 0.0)), split.map(|x| (3, x)), Some((2, 60.0))];
        let steps = steps.into_iter().flatten().map(|(k, x)| Step { key: StepKey(k), at: grid(x, 0.0) }).collect();
        let streets = vec![Street { id: id(1), steps, width: Mu(1.5), line: Line::Straight }];
        let style = RowStyle { yards: Yards::NONE, ..crate::support::style(1.0, 4) };
        Town { rows: both_sides(&streets, 0), streets, styles: vec![style], obstacles: Vec::new() }
    };
    let houses = settled(&street(None), &mut 1000);
    let at = |c: [[f64; 2]; 4]| (c[0][0] + c[1][0]) / 2.0;
    let (mut taken, mut went) = (0, 0);
    for town in [15.0, 22.0, 29.0, 36.0, 43.0].map(|x| street(Some(x))) {
        let lots: BTreeMap<HouseKey, f64> = apply(&town, &[], &again(&town, &[]), &mut 1).iter().map(|h| (h.key, at(corners(h)))).collect();
        for one in 0..houses.len() {
            let mut now = houses.clone();
            now[one].by_hand.tombstone = true;
            let plan = again(&town, &now);
            let Some(&lot) = plan.update.iter().find(|u| u.0 == now[one].id).and_then(|u| lots.get(&u.1.key)) else { continue };
            let off = |h: &Standing| (at(corners(h)) - lot).abs();
            taken += 1;
            for h in now.iter().filter(|h| h.key.side == now[one].key.side && plan.remove.contains(&h.id)) {
                went += 1;
                assert!(off(h) >= off(&now[one]) - 2.0, "{:?} went, {:?} took the lot by it", h.key, now[one].key);
            }
        }
    }
    assert!(taken > 50 && went > 50, "{taken} took a lot, {went} went");
}

#[test]
fn a_house_moved_by_hand_has_a_yard_only_as_deep_as_its_style_makes_them() {
    let town = yards_along(0.5, &[(0.0, &[(1, 0.0), (2, 40.0)])]);
    let mut houses = settled(&town, &mut 1000);
    let i = houses.iter().position(|h| h.key.side == Side::Left && h.key.ordinal == 3).expect("a house");
    let y = houses[i].xform.y;
    for (back, yard) in [(1.2, true), (300.0, false)] {
        houses[i].by_hand.moved = true;
        houses[i].xform.y = y - (back * 1024.0) as i64;
        let plan = again(&town, &houses);
        assert!(plan.keep.contains(&houses[i].id));
        assert_eq!(plan.yards.iter().any(|g| g.0 == houses[i].key), yard, "moved back by {back}");
    }
}

#[test]
fn near_the_end_of_the_map_yards_are_smaller_and_the_houses_the_same() {
    let town = |y: f64| yards_along(1.0, &[(y, &[(1, 0.0), (2, 60.0)])]);
    let limits = Limits::default().with_max_extent_mu(100).expect("an extent");
    let depth = |y: f64| {
        let now = fantasymapcraft_city::rows(&town(y), &limits, &CityBudget::default()).expect("rows");
        let up = |p: &&(HouseKey, Ring)| p.0.side == Side::Left;
        let deep = now.yards.iter().filter(up).map(|(_, r)| r.bounds().max().y - r.bounds().min().y).sum::<i64>();
        (now.houses.iter().map(|h| (h.key, h.kind)).collect::<Vec<_>>(), deep)
    };
    // The deepest house is 2 map units, the deepest yard 1.45.
    let ((far, all), (near, less)) = (depth(0.0), depth(-96.8));
    assert_eq!(far, near);
    assert!(0 < less && less < all, "{less} and {all}");
}

#[test]
fn a_deleted_house_stays_deleted_when_its_street_moves_far_and_then_gets_a_step() {
    let street = |y: f64, split: bool| {
        let at = [grid(0.0, y), grid(28.0, y), grid(60.0, y)];
        let steps = [(1, at[0]), (3, at[1]), (2, at[2])].into_iter().filter(|s| split || s.0 != 3).map(|(k, at)| Step { key: StepKey(k), at }).collect();
        let streets = vec![Street { id: id(1), steps, width: Mu(1.5), line: Line::Straight }];
        Town { rows: both_sides(&streets, 0), streets, styles: vec![crate::support::style(1.0, 4)], obstacles: Vec::new() }
    };
    let mut next = 1000;
    let mut houses = settled(&street(0.0, false), &mut next);
    let gone: BTreeSet<ObjectId> = houses.iter().filter(|h| h.key.ordinal % 4 == 3).map(|h| h.id).collect();
    houses.iter_mut().filter(|h| gone.contains(&h.id)).for_each(|h| h.by_hand.tombstone = true);
    let still = again(&street(0.0, false), &houses);
    assert!(still.update.is_empty() && still.remove.is_empty(), "to delete a house is to change no other");
    for town in [street(40.0, false), street(40.0, true)] {
        let plan = again(&town, &houses);
        assert!(plan.orphaned.is_empty(), "{:?}", plan.orphaned);
        houses = apply(&town, &houses, &plan, &mut next);
    }
    assert!(gone.len() > 4 && gone.iter().all(|g| houses.iter().any(|h| h.id == *g && h.by_hand.tombstone)));
}

/// The steps of a street, by key and `x`.
type Along<'a> = &'a [(u32, f64)];

/// Straight streets, each at a `y`, with a yard wanted before a share of the houses.
fn yards_along(share: f64, streets: &[(f64, Along<'_>)]) -> Town {
    let street = |n: u64, y: f64, steps: Along<'_>| Street {
        id: id(n),
        steps: steps.iter().map(|&(k, x)| Step { key: StepKey(k), at: grid(x, y) }).collect(),
        width: Mu(1.5),
        line: Line::Straight,
    };
    let streets: Vec<Street> = (1..).zip(streets).map(|(n, (y, steps))| street(n, *y, steps)).collect();
    let mut style = crate::support::style(1.0, 4);
    style.yards.share = share;
    Town { rows: both_sides(&streets, 0), streets, styles: vec![style], obstacles: Vec::new() }
}

#[test]
fn houses_with_yards_keep_their_ids_when_their_street_gets_a_step() {
    let [without, with] = [0.0, 1.0].map(|share| {
        let houses = settled(&yards_along(share, &[(0.0, &[(1, 0.0), (2, 90.0)])]), &mut 1000);
        let plan = again(&yards_along(share, &[(0.0, &[(1, 0.0), (3, 40.0), (2, 90.0)])]), &houses);
        assert!(plan.adopted.len() > 20);
        plan.remove.len()
    });
    println!("a new step: {without} houses lost without yards, {with} with them");
    assert!(with <= without);
}

#[test]
fn a_house_given_a_deeper_kind_by_hand_does_not_push_its_yard_into_the_houses_behind() {
    let town = yards_along(1.0, &[(0.0, &[(1, 0.0), (2, 40.0)]), (7.4, &[(3, 0.0), (4, 40.0)])]);
    let mut houses = settled(&town, &mut 1000);
    let deep = kind(77, 1.0, 2.6, 1);
    let between = |h: &Standing| (0..7578).contains(&h.xform.y);
    for i in (0..houses.len()).filter(|&i| houses[i].key.step.0 < 3 && between(&houses[i])).collect::<Vec<_>>() {
        let was = houses[i];
        let by_hand = PlacementOverrides { variant: true, ..PlacementOverrides::default() };
        houses[i] = Standing { kind: deep.id, footprint: deep.footprint, by_hand, ..was };
        let plan = again(&town, &houses);
        let behind = |id: &ObjectId| houses.iter().any(|h| h.id == *id && h.key.step.0 >= 3);
        assert!(!plan.remove.iter().any(behind), "the house of {:?} pushed one out", was.key);
        for (id, h) in plan.update.iter().filter(|u| behind(&u.0)) {
            assert!(houses.iter().any(|s| s.id == *id && s.kind == h.kind), "the house of {:?} made one smaller", was.key);
        }
        houses[i] = was;
    }
}
