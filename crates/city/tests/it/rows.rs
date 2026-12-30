//! What a town's rows are like, with nothing yet standing.

use std::collections::{BTreeMap, BTreeSet};

use fantasymapcraft_base::Mu;
use fantasymapcraft_city::{House, HouseKey, Line, Row, RowStyle, Side, Step, StepKey, Street, Town, Yards};

use crate::support::{Stream, blocks, both_sides, grid, id, style};
use crate::{build, corners, f, footprint, gap, nothing_collides, shuffle, spans, standing, stretch, yards_are_clear};

fn line(n: u64, first: u32, width: f64, points: &[[f64; 2]]) -> Street {
    let steps = points.iter().zip(first..).map(|(p, key)| Step { key: StepKey(key), at: grid(p[0], p[1]) }).collect();
    Street { id: id(n), steps, width: Mu(width), line: Line::Straight }
}

fn along(streets: Vec<Street>, style: RowStyle) -> Town {
    Town { rows: both_sides(&streets, 0), streets, styles: vec![style], obstacles: Vec::new() }
}

fn by_key(houses: &[House]) -> BTreeMap<HouseKey, &House> {
    houses.iter().map(|h| (h.key, h)).collect()
}

#[test]
fn houses_face_their_street_at_the_set_back() {
    for curved in [false, true] {
        let town = blocks(5, 4, 17.0, curved, 21);
        let st = &town.styles[0];
        let mut worst = 0.0f64;
        let rows = build(&town);
        let yards: BTreeMap<_, _> = rows.yards.iter().map(|y| (y.0, &y.1)).collect();
        for h in &rows.houses {
            let c = corners(&standing(footprint(&town, h.kind), id(1), h));
            let (street, i) = stretch(&town, h.key).expect("its street");
            let lines = &spans(street)[i];
            let segs: Vec<_> = lines.windows(2).map(|w| (f(w[0]), f(w[1]))).collect();
            let near = |p| segs.iter().map(|s| gap(p, s.0, s.1)).fold(f64::INFINITY, f64::min);
            // The front is the nearest side, at the set-back and at most the stagger behind it, or a yard farther.
            let yard = if yards.contains_key(&h.key) { st.yards.depth.map(|d| d.0 * 1024.0) } else { [0.0; 2] };
            let front = near(c[0]).min(near(c[1])).min(segs.iter().flat_map(|s| [s.0, s.1]).map(|p| gap(p, c[0], c[1])).fold(f64::INFINITY, f64::min));
            let edge = street.width.0 * 512.0 + st.set_back.0 * 1024.0;
            assert!(
                front >= edge + yard[0] - 1.5 && front <= edge + yard[1] + st.stagger.0 * 1024.0 + 8.0,
                "{:?}: {front} from the line, the set-back is {edge}",
                h.key
            );
            assert!(near(c[2]).min(near(c[3])) > front, "{:?} has its back to the street", h.key);
            // Its front and the line at the nearest place run the same way; which end is left tells the side.
            let mid = [(c[0][0] + c[1][0]) / 2.0, (c[0][1] + c[1][1]) / 2.0];
            let s = segs.iter().min_by(|a, b| gap(mid, a.0, a.1).total_cmp(&gap(mid, b.0, b.1))).expect("a line");
            let unit = |a: [f64; 2], b: [f64; 2]| {
                let d = [b[0] - a[0], b[1] - a[1]];
                let l = (d[0] * d[0] + d[1] * d[1]).sqrt();
                [d[0] / l, d[1] / l]
            };
            let (u, v) = (unit(s.0, s.1), unit(c[0], c[1]));
            let turn = (u[0] * v[1] - u[1] * v[0]).abs();
            assert_eq!(u[0] * v[0] + u[1] * v[1] > 0.0, h.key.side == Side::Left, "{:?} stands on the wrong side", h.key);
            worst = worst.max(turn);
        }
        println!("curved {curved}: the sine of the greatest turn between a front and its street is {worst:.4}");
        // Exactly parallel but for the grid on a straight street; within 5° on a curve.
        assert!(worst < if curved { 0.0872 } else { 0.001 });
    }
}

#[test]
fn no_house_covers_a_street_an_obstacle_or_another_house() {
    for (curved, seed) in [(false, 1), (true, 2), (true, 3)] {
        let town = blocks(5, 4, 15.0, curved, seed);
        let houses: Vec<_> = build(&town).houses.iter().map(|h| standing(footprint(&town, h.kind), id(1), h)).collect();
        nothing_collides(&town, &houses);
    }
}

#[test]
fn some_houses_have_a_yard_before_them_and_it_costs_no_other_house_its_place() {
    for (curved, seed) in [(false, 1), (true, 2), (true, 3)] {
        let town = blocks(5, 4, 11.0, curved, seed);
        let now = build(&town);
        let mut plain = town.clone();
        plain.styles[0].yards.share = 0.0;
        let without = build(&plain);
        assert!(without.yards.is_empty());
        let (yards, share) = (now.yards.len(), now.yards.len() as f64 / now.houses.len() as f64);
        println!("curved {curved}: {yards} of {} houses have a yard", now.houses.len());
        assert!(yards > 20 && share < 0.5, "{share}");
        // The same houses, all but those with a yard in the same places.
        let (a, b) = (by_key(&now.houses), by_key(&without.houses));
        let with: BTreeSet<HouseKey> = now.yards.iter().map(|y| y.0).collect();
        assert_eq!(a.keys().collect::<Vec<_>>(), b.keys().collect::<Vec<_>>());
        for (k, h) in &a {
            assert_eq!((h.kind, h.xform.scale, h.xform.rotation), (b[k].kind, b[k].xform.scale, b[k].xform.rotation), "{k:?}");
            assert_eq!(h == &b[k], !with.contains(k), "{k:?}");
        }
        let standing: Vec<_> = now.houses.iter().map(|h| standing(footprint(&town, h.kind), id(1), h)).collect();
        yards_are_clear(&town, &standing, &now.yards);
    }
}

#[test]
fn raising_the_density_only_adds_houses() {
    let mut town = blocks(5, 4, 17.0, true, 5);
    let mut fewer: Vec<House> = Vec::new();
    for density in [0.0, 0.3, 0.6, 1.0] {
        town.styles[0].density = density;
        let r = build(&town);
        let now = by_key(&r.houses);
        assert!(fewer.iter().all(|h| now.get(&h.key) == Some(&h)), "density {density} changed a house");
        assert!(density == 0.0 || now.len() > fewer.len());
        assert_eq!(r.houses.len() + r.thinned + r.blocked, r.lots);
        // The built share follows the density.
        let share = 1.0 - r.thinned as f64 / r.lots as f64;
        assert!((share - density).abs() < 0.08, "density {density} builds {share}");
        fewer = r.houses;
    }
}

#[test]
fn neighbours_stand_within_the_gap_range_and_variety_mixes_kinds() {
    let wide = RowStyle { gap: [Mu(0.3), Mu(0.8)], variety: 1.0, yards: Yards::NONE, ..style(1.0, 9) };
    let town = along(vec![line(1, 0, 2.0, &[[0.0, 0.0], [80.0, 33.0]])], wide);
    let houses = build(&town).houses;
    for w in houses.windows(2).filter(|w| w[0].key.ordinal + 1 == w[1].key.ordinal) {
        let [a, b] = [0, 1].map(|i| corners(&standing(footprint(&town, w[i].kind), id(1), &w[i])));
        let between = (0..4).flat_map(|i| [gap(a[i], b[0], b[3]), gap(a[i], b[1], b[2])]).fold(f64::INFINITY, f64::min) / 1024.0;
        assert!((0.29..0.81).contains(&between), "a gap of {between}");
    }
    let mut plain = town.clone();
    plain.styles[0].variety = 0.0;
    let kinds = |t: &Town| {
        let mut per_side: BTreeMap<Side, Vec<(u32, u32)>> = BTreeMap::new();
        // The house that closes a row may be a smaller kind.
        build(t).houses.iter().for_each(|h| per_side.entry(h.key.side).or_default().push((h.kind, h.xform.scale)));
        per_side
            .into_values()
            .map(|mut v| {
                v.sort();
                v.dedup();
                v.len()
            })
            .max()
            .expect("rows")
    };
    assert!(kinds(&plain) <= 2 && kinds(&town) > 10, "{} and {}", kinds(&plain), kinds(&town));
}

#[test]
fn the_order_of_streets_rows_and_obstacles_does_not_matter() {
    let town = blocks(5, 4, 17.0, true, 8);
    let houses = build(&town);
    let mut s = Stream(4);
    for _ in 0..3 {
        let mut other = town.clone();
        shuffle(&mut s, &mut other.streets);
        shuffle(&mut s, &mut other.rows);
        shuffle(&mut s, &mut other.obstacles);
        assert_eq!(build(&other), houses);
    }
    let mut seeded = town.clone();
    seeded.styles[0].seed.0 += 1;
    assert_ne!(build(&seeded), houses);
}

#[test]
fn the_wider_street_keeps_its_corner_and_both_rows_run_up_to_it() {
    let (high, lane) = (line(1, 50, 3.0, &[[0.0, 0.0], [20.0, 0.0], [40.0, 0.0]]), line(2, 0, 1.2, &[[20.0, -20.0], [20.0, 0.0], [20.0, 20.0]]));
    // (A yard may be smaller for the lane's lots behind it.)
    let dense = RowStyle { yards: Yards::NONE, ..style(1.0, 3) };
    let both = along(vec![high.clone(), lane.clone()], dense.clone());
    // The lane still crosses, but has no houses of its own.
    let alone = Town { rows: both.rows.iter().copied().filter(|r| r.street == high.id).collect(), ..both.clone() };
    let (all, high_only) = (build(&both).houses, build(&alone).houses);
    let of_high: Vec<House> = all.iter().filter(|h| h.key.step.0 >= 50).cloned().collect();
    assert_eq!(of_high, high_only, "the lane's houses changed the high street's");
    // At each of the four corners a house of the high street stands on the lane's set-back line.
    for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        let nearest = high_only
            .iter()
            .map(|h| corners(&standing(footprint(&both, h.kind), id(1), h)))
            .filter(|c| c.iter().all(|c| (c[0] - 20.0 * 1024.0) * x > 0.0 && c[1] * y > 0.0))
            .map(|c| c.iter().map(|c| (c[0] / 1024.0 - 20.0) * x).fold(f64::INFINITY, f64::min))
            .fold(f64::INFINITY, f64::min);
        assert!((0.69..0.75).contains(&nearest), "the corner house stands {nearest} from the lane's middle");
    }
}

#[test]
fn a_row_can_be_one_side_between_two_steps() {
    let street = line(1, 0, 2.0, &[[0.0, 0.0], [20.0, 0.0], [40.0, 4.0], [60.0, 4.0]]);
    let row = Row { street: id(1), side: Side::Right, between: Some((StepKey(2), StepKey(1))), style: 0 };
    let whole = along(vec![street.clone()], style(1.0, 3));
    let part = Town { rows: vec![row], ..whole.clone() };
    let houses = build(&part).houses;
    assert!(!houses.is_empty());
    // The same houses as the whole street has there.
    let all = build(&whole).houses;
    assert!(houses.iter().all(|h| h.key.side == Side::Right && all.contains(h) && (20 * 1024..=40 * 1024).contains(&h.xform.x)));
}

#[test]
fn a_row_on_a_closed_street_runs_ahead_from_its_first_step_past_the_start() {
    let mut street = line(1, 0, 1.0, &[[0.0, 0.0], [30.0, 0.0], [30.0, 30.0], [0.0, 30.0], [0.0, 0.0]]);
    street.steps[4].key = street.steps[0].key;
    let whole = along(vec![street.clone()], style(1.0, 3));
    let all = build(&whole).houses;
    // The stretch (its first step) each house stands on.
    let on = |between: (u32, u32)| {
        let row = Row { street: id(1), side: Side::Left, between: Some((StepKey(between.0), StepKey(between.1))), style: 0 };
        let houses = build(&Town { rows: vec![row], ..whole.clone() }).houses;
        assert!(houses.iter().all(|h| all.contains(h)));
        houses.iter().map(|h| stretch(&whole, h.key).expect("its stretch").1).collect::<BTreeSet<_>>()
    };
    assert_eq!(on((3, 0)), BTreeSet::from([3]));
    assert_eq!(on((0, 3)), BTreeSet::from([0, 1, 2]));
    assert_eq!(on((2, 1)), BTreeSet::from([0, 2, 3]));
}
