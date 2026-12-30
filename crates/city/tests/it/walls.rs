//! A town wall, checked with geometry of the tests' own: what its gates and towers are like, and what edits of the
//! wall and of streets do to them and to the houses.

use std::collections::{BTreeMap, BTreeSet};

use craft_testkit::hostile::{HammerConfig, hammer};
use fantasymapcraft_base::{Limits, Mu, ObjectId};
use fantasymapcraft_city::{
    CityBudget, CityError, GateStyle, House, Line, PartKey, Rewalled, Standing, Step, StepKey, Street, TowerStyle, Town, Wall, reach, rewall,
};
use fantasymapcraft_doc::{PlacementOverrides, SlotKey, Xform};
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon, Polygon, Ring};

use crate::edits::settles;
use crate::support::{Stream, blocks, grid, id, kind, redraw, shape, smooth};
use crate::{ROUNDING, again, apply, carry_out, corners, detach, f, gap, nothing_collides, overlap, spans};

const Q: f64 = 1024.0;
const TOWER: u32 = 1;
const GATE: u32 = 2;
const SPACING: f64 = 7.0;

type Part = Standing<PartKey>;
type Ground = [[f64; 2]; 4];

fn wall(first: u32, closed: bool, points: &[[f64; 2]]) -> Wall {
    Wall {
        steps: points.iter().zip(first..).map(|(p, key)| Step { key: StepKey(key), at: grid(p[0], p[1]) }).collect(),
        closed,
        width: Mu(0.7),
        towers: TowerStyle { kind: TOWER, footprint: kind(TOWER, 1.5, 1.4, 1).footprint, spacing: Mu(SPACING) },
        gates: GateStyle { kind: GATE, footprint: kind(GATE, 2.6, 1.7, 1).footprint, opening: Mu(1.5) },
    }
}

fn straight(n: u64, first: u32, width: f64, points: &[[f64; 2]]) -> Street {
    let steps = points.iter().zip(first..).map(|(p, key)| Step { key: StepKey(key), at: grid(p[0], p[1]) }).collect();
    Street { id: id(n), steps, width: Mu(width), line: Line::Straight }
}

fn plan(wall: &Wall, streets: &[Street], water: &[MultiPolygon], standing: &[Part]) -> Rewalled {
    rewall(wall, streets, water, standing, &Limits::default(), &CityBudget::default()).expect("a wall")
}

fn made(wall: &Wall) -> impl Fn(&House<PartKey>) -> GridRect + '_ {
    |h| if matches!(h.key, PartKey::Gate { .. }) { wall.gates.footprint } else { wall.towers.footprint }
}

fn first(wall: &Wall, streets: &[Street], water: &[MultiPolygon], next: &mut u64) -> (Rewalled, Vec<Part>) {
    let p = plan(wall, streets, water, &[]);
    let parts = carry_out(&[], &p.parts, &made(wall), next);
    (p, parts)
}

fn is_gate(s: &Part) -> bool {
    matches!(s.key, PartKey::Gate { .. })
}

fn middle(g: &Ground) -> [f64; 2] {
    [(g[0][0] + g[2][0]) / 2.0, (g[0][1] + g[2][1]) / 2.0]
}

fn inside(p: [f64; 2], ring: &[[f64; 2]]) -> bool {
    let hit = |(a, b): ([f64; 2], [f64; 2])| (a[1] <= p[1]) != (b[1] <= p[1]) && p[0] < a[0] + (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]);
    (0..ring.len()).filter(|&i| hit((ring[i], ring[(i + 1) % ring.len()]))).count() % 2 == 1
}

fn sides(ring: &Ring) -> Vec<[[f64; 2]; 2]> {
    let p = ring.points();
    (0..p.len()).map(|i| [f(p[i]), f(p[(i + 1) % p.len()])]).collect()
}

/// Points all along a ring, a quarter of a map unit apart.
fn edge(p: &[[f64; 2]]) -> Vec<[f64; 2]> {
    let side = |i: usize| {
        let (a, b) = (p[i], p[(i + 1) % p.len()]);
        let n = (gap(a, b, b) / 256.0).ceil().max(1.0);
        (0..n as usize).map(move |k| [0, 1].map(|j| a[j] + (b[j] - a[j]) * k as f64 / n))
    };
    (0..p.len()).flat_map(side).collect()
}

fn wet(p: [f64; 2], water: &[MultiPolygon]) -> bool {
    water.iter().flat_map(MultiPolygon::rings).any(|r| inside(p, &r.points().iter().copied().map(f).collect::<Vec<_>>()))
}

/// The wall's stretches.
fn lines(wall: &Wall) -> Vec<[[f64; 2]; 2]> {
    let at: Vec<[f64; 2]> = wall.steps.iter().map(|s| f(s.at)).collect();
    let n = if wall.closed { at.len() } else { at.len() - 1 };
    (0..n).map(|i| [at[i], at[(i + 1) % at.len()]]).filter(|w| w[0] != w[1]).collect()
}

/// Where the wall's line meets the water's edge.
fn banks(wall: &Wall, water: &[MultiPolygon]) -> Vec<[f64; 2]> {
    let mut out = Vec::new();
    for [a, b] in lines(wall) {
        let at = |t: f64| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
        let n = (gap(a, b, b) / 64.0).ceil();
        let side: Vec<bool> = (0..=n as usize).map(|i| wet(at(i as f64 / n), water)).collect();
        out.extend(side.windows(2).enumerate().filter(|(_, w)| w[0] != w[1]).map(|(i, _)| at((i as f64 + 0.5) / n)));
    }
    out
}

fn pieces(street: &Street) -> Vec<[[f64; 2]; 2]> {
    spans(street).iter().flat_map(|l| l.windows(2).map(|w| [f(w[0]), f(w[1])]).collect::<Vec<_>>()).collect()
}

/// Where a street crosses the wall; with `ends`, also where the end of a piece of one only lies on the other.
fn crossings(street: &Street, wall: &Wall, ends: bool) -> Vec<[f64; 2]> {
    let mut out = Vec::new();
    for [p, q] in pieces(street) {
        for [a, b] in lines(wall) {
            let (d, e) = ([q[0] - p[0], q[1] - p[1]], [b[0] - a[0], b[1] - a[1]]);
            let k = d[0] * e[1] - d[1] * e[0];
            let r = [a[0] - p[0], a[1] - p[1]];
            let (t, u) = ((r[0] * e[1] - r[1] * e[0]) / k, (r[0] * d[1] - r[1] * d[0]) / k);
            let on = |v: f64| if ends { (0.0..=1.0).contains(&v) } else { v > 0.0 && v < 1.0 };
            if on(t) && on(u) {
                out.push([p[0] + d[0] * t, p[1] + d[1] * t]);
            }
        }
    }
    out
}

/// What holds of every wall with its plan carried out.
fn sound(wall: &Wall, streets: &[Street], water: &[MultiPolygon], now: &Rewalled, parts: &[Part]) {
    let plain = |s: &&Part| s.by_hand == PlacementOverrides::default();
    let standing: Vec<(&Part, Ground)> = parts.iter().filter(|s| !s.by_hand.tombstone).map(|s| (s, corners(s))).collect();
    let gates: Vec<&(&Part, Ground)> = standing.iter().filter(|s| is_gate(s.0)).collect();
    let mut keys = BTreeSet::new();
    assert!(parts.iter().all(|s| keys.insert(s.key)), "two parts with one key");

    // Every crossing on land has a gate, or is reported; the gate lets the whole street through.
    let mut crossed = 0;
    for street in streets {
        let hits = crossings(street, wall, false);
        crossed += crossings(street, wall, true).len();
        // (The gate that serves it may have been deleted, or be kept by hand and reported as too small.)
        let deleted = parts.iter().filter(|s| is_gate(s) && s.by_hand.tombstone).map(corners);
        let small = gates.iter().filter(|g| now.parts.in_the_way.contains(&g.0.id)).map(|g| g.1.map(|c| [0, 1].map(|k| 2.0 * c[k] - middle(&g.1)[k])));
        let served: Vec<Ground> = gates.iter().map(|g| g.1).chain(deleted).chain(small).collect();
        let missing = hits.iter().filter(|h| !wet(**h, water) && !served.iter().any(|g| inside(**h, g))).count();
        let reported = now.shut.iter().filter(|k| matches!(k, PartKey::Gate { street: s, .. } if *s == street.id)).count();
        assert!(missing <= reported, "street {} crosses {missing} times without a gate, {reported} are reported", street.id);
        let tower = standing.iter().find(|(s, g)| !is_gate(s) && plain(s) && hits.iter().any(|h| inside(*h, g)));
        assert!(reported > 0 || tower.is_none(), "{:?} stands where street {} crosses", tower.map(|t| t.0.key), street.id);
        for (s, g) in gates.iter().filter(|g| reported == 0 && plain(&g.0) && !now.narrow.contains(&g.0.key)) {
            let Some(at) = hits.iter().find(|h| inside(**h, g)) else { continue };
            // As far about the crossing as the gate reaches, if it is this street's own and not one it shares.
            let own = matches!(s.key, PartKey::Gate { street: k, .. } if k == street.id);
            let far = if own { gap(g[0], g[2], g[2]) } else { gap(g[0], g[1], g[1]) };
            for (_, ring) in &now.body {
                for c in edge(&ring.points().iter().copied().map(f).collect::<Vec<_>>()).into_iter().filter(|&c| gap(c, *at, *at) < far) {
                    let d = pieces(street).iter().map(|w| gap(c, w[0], w[1])).fold(f64::INFINITY, f64::min);
                    assert!(d >= street.width.0 * Q / 2.0 - 40.0, "{:?}: the wall stands {} into street {}", s.key, street.width.0 / 2.0 - d / Q, street.id);
                }
            }
        }
    }
    assert!(gates.iter().filter(|g| plain(&g.0)).count() <= crossed, "a gate where no street crosses");

    // Where the wall meets water there is a tower (or a gate, or another tower that had the better claim), save by a bridge.
    if parts.iter().all(|s| plain(&s)) {
        for bank in banks(wall, water) {
            let by =
                standing.iter().map(|(_, g)| if inside(bank, g) { 0.0 } else { (0..4).map(|i| gap(bank, g[i], g[(i + 1) % 4])).fold(f64::INFINITY, f64::min) });
            let tower = by.fold(f64::INFINITY, f64::min) < 1.5 * Q;
            let bridge = streets.iter().any(|s| pieces(s).iter().any(|w| gap(bank, w[0], w[1]) < (s.width.0 / 2.0 + 2.1) * Q));
            assert!(tower || bridge, "no tower at the water at {:?}", bank.map(|v| v / Q));
        }
    }

    // Wherever else the wall or a tower stands in a street, that is reported, and nothing else is.
    let mut over = BTreeSet::new();
    let towers = standing.iter().filter_map(|(s, g)| match s.key {
        PartKey::Corner(step) | PartKey::Bank { step, .. } | PartKey::Between { step, .. } => Some((step, edge(g))),
        PartKey::Gate { .. } => None,
    });
    for (step, points) in now.body.iter().map(|(step, r)| (*step, edge(&r.points().iter().copied().map(f).collect::<Vec<_>>()))).chain(towers) {
        let reach = points.iter().map(|&c| gap(c, points[0], points[0])).fold(0.0, f64::max);
        for street in streets {
            let way: Vec<_> = pieces(street).into_iter().filter(|w| gap(points[0], w[0], w[1]) < reach + street.width.0 * Q).collect();
            let d = points.iter().map(|&c| way.iter().map(|w| gap(c, w[0], w[1])).fold(f64::INFINITY, f64::min)).fold(f64::INFINITY, f64::min);
            let into = street.width.0 * Q / 2.0 - d;
            let told = now.over.contains(&(street.id, step));
            assert!(told || into < 40.0, "the wall from {step:?} stands {} into street {} in silence", into / Q, street.id);
            over.extend((into > 0.0).then_some((street.id, step)));
        }
    }
    assert!(now.over.iter().all(|o| over.contains(o)), "{:?} are said to stand in a street", now.over);

    for (i, (s, g)) in standing.iter().enumerate().filter(|(_, g)| plain(&g.0)) {
        // On the wall's line, a gate square to it, and no tower in a gate or another tower.
        let here = middle(g);
        let along = [g[1][0] - g[0][0], g[1][1] - g[0][1]];
        let on = |w: &[[f64; 2]; 2]| {
            let d = [w[1][0] - w[0][0], w[1][1] - w[0][1]];
            let sine = (along[0] * d[1] - along[1] * d[0]).abs() / (gap(along, [0.0; 2], [0.0; 2]) * gap(d, [0.0; 2], [0.0; 2]));
            gap(here, w[0], w[1]) <= 3.0 && (!is_gate(s) || sine < 0.001)
        };
        assert!(lines(wall).iter().any(on), "{:?} does not stand square on the wall", s.key);
        // (A gate at a crossing by the water's edge may reach over it.)
        assert!(is_gate(s) || !wet(here, water), "{:?} stands in water", s.key);
        for (t, h) in standing.iter().take(i).filter(|t| plain(&t.0)) {
            assert!(overlap(g, h) <= ROUNDING, "{:?} stands in {:?}", s.key, t.key);
        }
    }
    for (step, ring) in &now.body {
        let p: Vec<[f64; 2]> = ring.points().iter().copied().map(f).collect();
        assert!(!wet(middle(&[p[0], p[1], p[2], p[3 % p.len()]]), water), "the wall from {step:?} stands in water");
    }
    // No length of wall on land is bare for longer than the spacing and a tower.
    if parts.iter().all(|s| plain(&s)) {
        let mut bare = 0.0f64;
        for [a, b] in lines(wall) {
            let len = gap(a, b, b);
            let n = (len / 128.0).ceil();
            for i in 0..=n as usize {
                let t = i as f64 / n;
                let p = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
                bare = if wet(p, water) || standing.iter().any(|s| inside(p, &s.1)) { 0.0 } else { bare + len / n };
                assert!(bare <= (SPACING + 1.5 * 1.5) * Q, "{} map units of wall without a tower or gate", bare / Q);
            }
        }
    }
}

/// The fixture: 40 blocks of streets, and inside them a ring of wall that the river and most streets cross.
fn town(curved: bool) -> (Town, Wall) {
    let town = blocks(8, 5, 20.0, curved, 77);
    let ring = [
        [12.0, 14.0],
        [33.0, 9.0],
        [69.0, 11.0],
        [109.0, 8.0],
        [148.0, 13.0],
        [151.0, 49.0],
        [147.0, 88.0],
        [110.0, 92.0],
        [71.0, 89.0],
        [29.0, 93.0],
        [9.0, 87.0],
        [12.5, 50.0],
    ];
    (town, wall(0, true, &ring))
}

/// Water that the wall of [`town`] crosses with no street near, `by` farther along it.
fn pond(by: f64) -> MultiPolygon {
    shape(&[[140.0, 68.0 + by], [156.0, 68.0 + by], [156.0, 72.5 + by], [140.0, 72.5 + by]])
}

#[test]
fn every_street_gets_a_gate_it_fits_through_and_towers_stand_between() {
    for curved in [false, true] {
        let (town, wall) = town(curved);
        // The river, with streets across it, and a pond between two streets.
        let water = &[town.obstacles[0].clone(), pond(0.0)];
        let (now, parts) = first(&wall, &town.streets, water, &mut 0);
        sound(&wall, &town.streets, water, &now, &parts);
        assert!(now.shut.is_empty() && now.narrow.is_empty() && now.over.is_empty());
        let gates = parts.iter().filter(|p| is_gate(p)).count();
        assert!(gates >= 20 && parts.len() > 60, "{gates} gates, {} parts", parts.len());
        let by_pond = |p: &&Part| matches!(p.key, PartKey::Bank { step, .. } if step == StepKey(5));
        assert_eq!(parts.iter().filter(by_pond).count(), 2, "towers at the pond");
        // A wider street gets a wider gate.
        let widest = |w: f64| {
            let of = |s: &&Part| town.streets.iter().any(|t| t.width.0 == w && matches!(s.key, PartKey::Gate { street, .. } if street == t.id));
            parts.iter().filter(of).map(|s| gap(corners(s)[0], corners(s)[1], corners(s)[1])).fold(0.0, f64::max)
        };
        assert!(widest(2.6) > widest(1.4));
    }
}

#[test]
fn an_open_wall_ends_in_towers_and_stops_at_the_water() {
    let open = wall(0, false, &[[0.0, 0.0], [30.0, 0.0], [30.0, 40.0]]);
    let water = [shape(&[[25.0, 15.0], [40.0, 15.0], [40.0, 25.0], [25.0, 25.0]])];
    let (now, parts) = first(&open, &[], &water, &mut 0);
    sound(&open, &[], &water, &now, &parts);
    let at = |p: [f64; 2]| parts.iter().filter(|s| gap(middle(&corners(s)), [p[0] * Q, p[1] * Q], [p[0] * Q, p[1] * Q]) < 1.2 * Q).count();
    for place in [[0.0, 0.0], [30.0, 0.0], [30.0, 14.2], [30.0, 25.8], [30.0, 40.0]] {
        assert_eq!(at(place), 1, "at {place:?}");
    }
    assert_eq!(at([30.0, 20.0]), 0);
    // A bridge goes through without a gate; only a tower in its way makes room.
    for (y, banks) in [(20.0, 2), (15.5, 1)] {
        let bridge = [straight(1, 10, 2.0, &[[20.0, y], [45.0, y]])];
        let (now, parts) = first(&open, &bridge, &water, &mut 0);
        sound(&open, &bridge, &water, &now, &parts);
        assert!(!parts.iter().any(is_gate));
        assert_eq!(parts.iter().filter(|p| matches!(p.key, PartKey::Bank { .. })).count(), banks, "a bridge at {y}");
        // Nor does the wall itself stand on it.
        let walls = now.body.iter().flat_map(|(_, r)| r.points().iter().copied().map(f));
        assert!(walls.filter(|p| p[0] > 28.0 * Q).all(|p| (p[1] / Q - y).abs() > 1.0 - 0.01), "a bridge at {y}");
    }
}

#[test]
fn a_street_may_cross_twice_run_along_the_wall_or_meet_its_steps() {
    let w = wall(0, false, &[[0.0, 0.0], [40.0, 0.0], [80.0, 0.0], [80.0, 40.0]]);
    let gates = |streets: &[Street]| {
        let (now, parts) = first(&w, streets, &[], &mut 0);
        sound(&w, streets, &[], &now, &parts);
        (parts.iter().filter(|p| is_gate(p)).count(), now)
    };
    // Out and in again; then so close together that one gate serves both ways.
    assert_eq!(gates(&[straight(1, 0, 1.2, &[[10.0, 9.0], [14.0, -9.0], [25.0, -9.0], [30.0, 9.0]])]).0, 2);
    let (n, now) = gates(&[straight(1, 0, 1.2, &[[10.0, 9.0], [10.0, -2.0], [11.9, -2.0], [11.9, 9.0]])]);
    assert!(n == 1 && now.shut.is_empty());
    // Along the wall's own line for a while, off it on the same side, then on the other.
    assert_eq!(gates(&[straight(1, 0, 1.2, &[[10.0, 9.0], [12.0, 0.0], [30.0, 0.0], [32.0, 9.0]])]).0, 0);
    assert_eq!(gates(&[straight(1, 0, 1.2, &[[10.0, 9.0], [12.0, 0.0], [30.0, 0.0], [32.0, -9.0]])]).0, 1);
    // Through a step of the wall, by a step of its own or not; and up to it, then back.
    assert_eq!(gates(&[straight(1, 0, 1.2, &[[40.0, 9.0], [40.0, 0.0], [41.0, -9.0]])]).0, 1);
    assert_eq!(gates(&[straight(1, 0, 1.2, &[[36.0, 9.0], [44.0, -9.0]])]).0, 1);
    assert_eq!(gates(&[straight(1, 0, 1.2, &[[36.0, 9.0], [40.0, 0.0], [44.0, 9.0]])]).0, 0);
    // Out by a corner: the stretch beside the gate's own makes way too.
    assert_eq!(gates(&[straight(1, 0, 2.6, &[[76.8, 10.0], [81.3, -8.0]])]).0, 1);
    // Cut in two where it meets the wall, it still has one gate.
    let halves = [straight(1, 0, 1.2, &[[20.0, 9.0], [20.0, 0.0]]), straight(2, 1, 1.2, &[[20.0, 0.0], [21.0, -9.0]])];
    assert_eq!(gates(&halves).0, 1);
    // At a very small angle the gate is too narrow, and that is reported.
    let (n, now) = gates(&[straight(1, 0, 1.2, &[[5.0, 2.0], [35.0, -2.0]])]);
    assert!(n == 1 && now.narrow.len() == 1);
    // Two streets that cross the wall side by side share a gate, under the wider one's key.
    let (n, now) = gates(&[straight(1, 0, 1.2, &[[20.0, 9.0], [20.0, -9.0]]), straight(2, 5, 2.0, &[[21.5, 9.0], [21.5, -9.0]])]);
    assert!(n == 1 && now.parts.create.iter().any(|h| h.key == PartKey::Gate { street: id(2), ordinal: 0 }));
    // Three are too many for one gate: the crossing left without is reported.
    let side_by_side: Vec<Street> =
        (0..3).map(|i| straight(i + 1, i as u32 * 2, 1.2, &[[20.0 + i as f64 * 1.9, 9.0], [20.0 + i as f64 * 1.9, -9.0]])).collect();
    let (n, now) = gates(&side_by_side);
    assert!(n >= 1 && !now.shut.is_empty());
    // With the gate two streets share, both are shut.
    let side_by_side: Vec<Street> =
        [(20.0, 1.2), (21.9, 1.2), (24.5, 2.0)].iter().zip(0..).map(|(&(x, w), i)| straight(i + 1, i as u32 * 2, w, &[[x, 9.0], [x, -9.0]])).collect();
    let (n, now) = gates(&side_by_side);
    assert!(n == 1 && now.shut.len() == 2, "{n}, {:?}", now.shut);
}

#[test]
fn a_street_the_wall_stands_in_is_reported() {
    let w = wall(0, false, &[[0.0, 0.0], [40.0, 0.0]]);
    let over = |y: f64| {
        let streets = [straight(1, 0, 1.2, &[[9.0, y], [31.0, y]])];
        let (now, parts) = first(&w, &streets, &[], &mut 0);
        sound(&w, &streets, &[], &now, &parts);
        now.over
    };
    // Close along the wall; only under its towers; past both.
    assert!(!over(0.8).is_empty() && !over(1.2).is_empty() && over(1.6).is_empty());
    // One that ends on the wall's line has a gate from one side, and the wall stands in it from the other.
    let ends = [9.0, -9.0].map(|y| {
        let streets = [straight(1, 0, 1.2, &[[20.0, y], [20.0, 0.0]])];
        let (now, parts) = first(&w, &streets, &[], &mut 0);
        sound(&w, &streets, &[], &now, &parts);
        (parts.iter().any(is_gate), now.over.is_empty())
    });
    assert!(ends.iter().all(|(gate, clear)| gate == clear) && ends[0].0 != ends[1].0, "{ends:?}");
    // Across it, with the gate deleted by hand.
    let streets = [straight(1, 0, 1.2, &[[20.0, 9.0], [20.0, -9.0]])];
    let (now, mut parts) = first(&w, &streets, &[], &mut 0);
    assert!(now.over.is_empty());
    parts.iter_mut().filter(|p| is_gate(p)).for_each(|p| p.by_hand.tombstone = true);
    assert_eq!(plan(&w, &streets, &[], &parts).over, [(id(1), StepKey(0))]);
}

#[test]
fn a_tower_or_gate_kept_by_hand_where_water_comes_to_lie_is_reported() {
    let w = wall(0, false, &[[0.0, 0.0], [40.0, 0.0]]);
    let streets = [straight(1, 0, 1.2, &[[20.0, 9.0], [20.0, -9.0]])];
    let (_, mut parts) = first(&w, &streets, &[], &mut 0);
    parts.iter_mut().for_each(|p| p.by_hand.pinned = true);
    assert!(plan(&w, &streets, &[], &parts).parts.in_the_way.is_empty());
    let water = [shape(&[[10.0, -5.0], [25.0, -5.0], [25.0, 5.0], [10.0, 5.0]])];
    let now = plan(&w, &streets, &water, &parts);
    let drowned: BTreeSet<ObjectId> = parts.iter().filter(|p| wet(middle(&corners(p)), &water)).map(|p| p.id).collect();
    assert!(drowned.len() > 1 && parts.iter().any(|p| is_gate(p) && drowned.contains(&p.id)));
    assert_eq!(now.parts.in_the_way.iter().copied().collect::<BTreeSet<_>>(), drowned);
}

#[test]
fn a_street_through_a_step_of_the_wall_gets_one_gate_if_it_comes_out_on_the_other_side() {
    let way = [[1.0, 0.0], [1.0, 1.0], [0.0, 1.0], [-1.0, 1.0], [-1.0, 0.0], [-1.0, -1.0], [0.0, -1.0], [1.0, -1.0]].map(|d| d.map(|v| 50.0 + 20.0 * v));
    for (a, b, p, q) in (0..8usize.pow(4)).map(|n| (n % 8, n / 8 % 8, n / 64 % 8, n / 512)) {
        if BTreeSet::from([a, b, p, q]).len() < 4 {
            continue;
        }
        let w = wall(0, false, &[way[a], [50.0, 50.0], way[b]]);
        let street = straight(1, 0, 1.2, &[way[p], [50.0, 50.0], way[q]]);
        let now = plan(&w, &[street], &[], &[]);
        let between = |x: usize| (x + 8 - a) % 8 < (b + 8 - a) % 8;
        let gates = now.parts.create.iter().filter(|h| matches!(h.key, PartKey::Gate { .. })).count();
        assert_eq!(gates, usize::from(between(p) != between(q)), "a wall from {a} to {b}, a street from {p} to {q}");
    }
}

fn far(g: &Ground, from: &[[[f64; 2]; 2]], r: f64) -> bool {
    !g.iter().chain(&[middle(g)]).any(|&c| from.iter().any(|w| gap(c, w[0], w[1]) <= r))
}

/// Everything farther from the changed ground than the largest gate and the largest tower together keeps its id and place bit
/// for bit; returns the share that does.
fn local(before: &[Part], after: &[Part], changed: &[[[f64; 2]; 2]]) -> f64 {
    let now: BTreeMap<ObjectId, &Part> = after.iter().map(|s| (s.id, s)).collect();
    let same = |s: &Part| now.get(&s.id).is_some_and(|n| (n.kind, n.xform, n.by_hand) == (s.kind, s.xform, s.by_hand));
    let most = |gate: bool| before.iter().chain(after).filter(|s| is_gate(s) == gate).map(corners).map(|g| gap(g[0], g[2], g[2])).fold(0.0, f64::max);
    let reach = most(true) + most(false);
    for s in before.iter().filter(|s| far(&corners(s), changed, reach)) {
        assert!(same(s), "{:?} changed, far from the edit", s.key);
    }
    before.iter().filter(|s| same(s)).count() as f64 / before.len() as f64
}

#[test]
fn moving_a_step_of_the_wall_or_a_street_changes_only_what_stands_by_it() {
    for curved in [false, true] {
        let (town, w) = town(curved);
        let water = &town.obstacles[..1];
        let mut next = 0;
        let (_, parts) = first(&w, &town.streets, water, &mut next);
        let mut s = Stream(9);
        let mut least = [1.0f64; 2];
        for i in 0..w.steps.len() {
            let mut moved = w.clone();
            let at = &mut moved.steps[i].at;
            *at = GridPoint::new(at.x + s.range(-4096.0, 4096.0) as i64, at.y + s.range(-4096.0, 4096.0) as i64);
            let now = plan(&moved, &town.streets, water, &parts);
            let after = carry_out(&parts, &now.parts, &made(&moved), &mut next);
            sound(&moved, &town.streets, water, &now, &after);
            let (old, new) = (lines(&w), lines(&moved));
            let changed: Vec<_> = old.iter().filter(|l| !new.contains(l)).chain(new.iter().filter(|l| !old.contains(l))).copied().collect();
            least[0] = least[0].min(local(&parts, &after, &changed));
            // Towers on other stretches, whatever their distance, are as they were.
            let touched = [w.steps[i].key, w.steps[(i + w.steps.len() - 1) % w.steps.len()].key];
            let on = |k: PartKey| matches!(k, PartKey::Between { step, .. } | PartKey::Bank { step, .. } if !touched.contains(&step));
            assert!(parts.iter().filter(|p| on(p.key)).all(|p| now.parts.keep.contains(&p.id)));
        }
        for i in 0..town.streets.len() {
            // The whole street moved by up to three map units: along the wall wherever it crosses it.
            let mut streets = town.streets.clone();
            let by = [s.range(-3072.0, 3072.0) as i64, s.range(-3072.0, 3072.0) as i64];
            streets[i].steps.iter_mut().for_each(|t| t.at = GridPoint::new(t.at.x + by[0], t.at.y + by[1]));
            redraw(&mut streets[i]);
            let now = plan(&w, &streets, water, &parts);
            let after = carry_out(&parts, &now.parts, &made(&w), &mut next);
            sound(&w, &streets, water, &now, &after);
            let spots: Vec<_> = [&town.streets[i], &streets[i]].iter().flat_map(|t| crossings(t, &w, true)).map(|h| [h, h]).collect();
            least[1] = least[1].min(local(&parts, &after, &spots));
            // Its gates are the gates it had.
            let of = |v: &[Part]| {
                v.iter().filter(|p| matches!(p.key, PartKey::Gate { street, .. } if street == streets[i].id)).map(|p| p.id).collect::<BTreeSet<_>>()
            };
            assert!(of(&after).len() != of(&parts).len() || of(&after) == of(&parts), "street {i}'s gates were made anew");
        }
        // Water put there, moved, and taken away again.
        let ponds = [None, Some(0.0), Some(-1.5), Some(2.0), None].map(|by| [water, &by.map(pond).into_iter().collect::<Vec<_>>()].concat());
        let mut stand = parts.clone();
        for w2 in ponds.windows(2) {
            let now = plan(&w, &town.streets, &w2[1], &stand);
            let after = carry_out(&stand, &now.parts, &made(&w), &mut next);
            sound(&w, &town.streets, &w2[1], &now, &after);
            let shores: Vec<_> = w2.iter().flat_map(|v| &v[1..]).flat_map(MultiPolygon::rings).flat_map(sides).collect();
            local(&stand, &after, &shores);
            stand = after;
        }
        // One tower or gate after another moved, given a larger kind, and deleted by hand.
        for i in (0..parts.len()).step_by(3) {
            for n in 0..3 {
                let mut stand = parts.clone();
                let p = &mut stand[i];
                match n {
                    0 => (p.xform.x, p.by_hand.moved) = (p.xform.x + 700, true),
                    1 => (p.kind, p.footprint, p.by_hand.variant) = (9, kind(9, 3.2, 2.4, 1).footprint, true),
                    _ => p.by_hand.tombstone = true,
                }
                let now = plan(&w, &town.streets, water, &stand);
                let after = carry_out(&stand, &now.parts, &made(&w), &mut next);
                sound(&w, &town.streets, water, &now, &after);
                let ground = [corners(&parts[i]), after.iter().find(|p| p.id == parts[i].id).map(corners).expect("what was changed by hand")];
                let changed: Vec<_> = ground.iter().flat_map(|g| (0..4).map(|k| [g[k], g[(k + 1) % 4]])).collect();
                local(&stand, &after, &changed);
            }
        }
        println!(
            "curved {curved}, {} towers and gates: a step of the wall moved leaves at least {:.1} % bit for bit, a street {:.1} %",
            parts.len(),
            least[0] * 100.0,
            least[1] * 100.0
        );
        assert!(least[0] > 0.7 && least[1] > 0.7);
    }
}

/// One seeded edit of the wall or the streets; `false` when there is no place for it.
fn edit(n: usize, w: &mut Wall, streets: &mut Vec<Street>, s: &mut Stream, key: &mut u32) -> bool {
    let (i, k) = (s.below(w.steps.len()), s.below(streets.len()));
    *key += 10;
    match n % 9 {
        0 | 3 => {
            let at = &mut w.steps[i].at;
            *at = GridPoint::new(at.x + s.range(-5000.0, 5000.0) as i64, at.y + s.range(-5000.0, 5000.0) as i64);
        }
        1 => {
            let (a, b) = (w.steps[i].at, w.steps[(i + 1) % w.steps.len()].at);
            let at = GridPoint::new((a.x + b.x) / 2 + s.range(-900.0, 900.0) as i64, (a.y + b.y) / 2 + s.range(-900.0, 900.0) as i64);
            w.steps.insert(i + 1, Step { key: StepKey(*key), at });
        }
        2 if w.steps.len() > 8 => {
            w.steps.remove(i);
        }
        4 | 5 => {
            let by = [s.range(-4096.0, 4096.0) as i64, s.range(-4096.0, 4096.0) as i64];
            streets[k].steps.iter_mut().for_each(|t| t.at = GridPoint::new(t.at.x + by[0], t.at.y + by[1]));
            redraw(&mut streets[k]);
        }
        6 => {
            streets.remove(k);
        }
        // A new street out through the wall, along it, and in again.
        7 => {
            let x = s.range(40.0, 120.0);
            let steps: Vec<Step> = [[x, 24.0], [x + 1.0, 4.0], [x + 14.0, 3.0], [x + 15.0, 22.0]]
                .iter()
                .zip(*key..)
                .map(|(p, k)| Step { key: StepKey(k), at: grid(p[0], p[1]) })
                .collect();
            streets.push(Street { id: id(u64::from(*key) + 500), line: smooth(&steps), steps, width: Mu(1.5) });
        }
        8 => {
            // Cut in two: one half gets an id of its own.
            let mid = streets[k].steps.len() / 2;
            if mid == 0 || streets[k].steps.len() < 3 {
                return false;
            }
            let steps = streets[k].steps.split_off(mid);
            streets[k].steps.push(steps[0]);
            let new = Street { id: id(u64::from(*key) + 500), steps, ..streets[k].clone() };
            streets.push(new);
            redraw(&mut streets[k]);
            if let Some(last) = streets.last_mut() {
                redraw(last);
            }
        }
        _ => return false,
    }
    true
}

#[test]
fn what_the_user_did_to_towers_and_gates_survives_edits_of_wall_and_streets() {
    let (mut held, mut orphans, mut edits) = (0, 0, 0);
    // In the last two, a street meets the wall so near a step that its gate would stand past the stretch, and one
    // runs on along the stretch before the gate's.
    for seed in (0..40).chain([1184, 8742]) {
        let mut s = Stream(seed * 977 + 5);
        let (town, mut w) = town(seed % 2 == 0);
        let water = &town.obstacles[..1];
        let (mut streets, mut key, mut next) = (town.streets.clone(), 10_000, 0);
        let (_, mut parts) = first(&w, &streets, water, &mut next);
        let keep = kind(7, 2.2, 2.0, 1);
        for p in &mut parts {
            match s.below(8) {
                0 => p.by_hand.pinned = true,
                1 => p.by_hand.tombstone = true,
                2 if !is_gate(p) => {
                    p.by_hand.moved = true;
                    p.xform.x += s.range(-900.0, 900.0) as i64;
                }
                3 => (p.kind, p.footprint, p.by_hand.variant) = (keep.id, keep.footprint, true),
                _ => {}
            }
        }
        parts = carry_out(&parts, &plan(&w, &streets, water, &parts).parts, &made(&w), &mut next);
        let o = PlacementOverrides::default();
        for n in 0..18 {
            if !edit(n, &mut w, &mut streets, &mut s, &mut key) {
                continue;
            }
            edits += 1;
            let now = plan(&w, &streets, water, &parts);
            let after = carry_out(&parts, &now.parts, &made(&w), &mut next);
            sound(&w, &streets, water, &now, &after);
            let by: BTreeMap<ObjectId, &Part> = after.iter().map(|p| (p.id, p)).collect();
            for p in parts.iter().filter(|p| p.by_hand != o) {
                let Some(q) = by.get(&p.id) else {
                    assert!(now.parts.orphaned.contains(&p.id), "seed {seed}, edit {n}: {:?} is lost", p.key);
                    orphans += 1;
                    continue;
                };
                held += 1;
                let free = p.by_hand.variant || p.by_hand.tombstone;
                assert!(q.by_hand == p.by_hand && q.kind == p.kind && (free || q.xform == p.xform), "seed {seed}, edit {n}: {:?} was changed", p.key);
                // One whose gate was deleted stays so: nothing else is built at the crossing.
                if p.by_hand.tombstone && is_gate(p) {
                    let street = streets.iter().find(|t| matches!(q.key, PartKey::Gate { street, .. } if street == t.id)).expect("its street");
                    assert!(crossings(street, &w, true).iter().any(|h| inside(*h, &corners(q))), "seed {seed}, edit {n}: a deleted gate left its crossing");
                }
            }
            assert!(now.parts.orphaned.iter().all(|i| parts.iter().any(|p| p.id == *i && p.by_hand != o)));
            let rest = plan(&w, &streets, water, &after);
            let p = &rest.parts;
            assert!(
                p.update.is_empty() && p.create.is_empty() && p.remove.is_empty() && p.orphaned.is_empty(),
                "seed {seed}, edit {n} was not settled: {:?} {:?} {:?}",
                p.update,
                p.create,
                p.remove
            );
            assert_eq!((&rest.body, &rest.ground), (&now.body, &now.ground), "seed {seed}, edit {n}");
            parts = after;
        }
    }
    println!("{edits} edits: what was done by hand was kept {held} times and reported as an orphan {orphans} times");
    assert!(held > 20 * orphans);
}

#[test]
fn a_deleted_gate_stays_deleted_while_its_street_moves_and_crosses_more_often() {
    let w = wall(0, false, &[[0.0, 0.0], [90.0, 0.0]]);
    let street = |x: f64, again: bool| {
        let mut p = vec![[x, 9.0], [x, -9.0]];
        if again {
            // It now comes from across the wall, so the crossing it had is its third.
            p = vec![[x - 30.0, 9.0], [x - 30.0, -9.0], [x - 12.0, -9.0], [x - 12.0, 9.0], [x, 9.0], [x, -9.0]];
        }
        [straight(1, 0, 1.4, &p)]
    };
    let mut next = 0;
    let (_, mut parts) = first(&w, &street(45.0, false), &[], &mut next);
    let gate = parts.iter().position(is_gate).expect("a gate");
    let gone = parts[gate].id;
    parts[gate].by_hand.tombstone = true;
    for (streets, others) in [(street(75.0, false), 0), (street(75.0, true), 2), (street(74.0, true), 2), (street(74.0, false), 0)] {
        let now = plan(&w, &streets, &[], &parts);
        parts = carry_out(&parts, &now.parts, &made(&w), &mut next);
        sound(&w, &streets, &[], &now, &parts);
        let p = parts.iter().find(|p| p.id == gone).expect("the deleted gate");
        let x = middle(&corners(p))[0] / Q;
        assert!((x - streets[0].steps.last().expect("a step").at.x as f64 / Q).abs() < 1.5, "the deleted gate is at {x}");
        assert_eq!(parts.iter().filter(|p| is_gate(p) && p.id != gone).count(), others);
        // The wall runs on through it.
        assert!(now.body.iter().any(|(_, r)| inside([x * Q, 5.0], &r.points().iter().copied().map(f).collect::<Vec<_>>())));
    }
}

#[test]
fn houses_keep_clear_of_the_wall_and_only_those_near_an_edit_of_it_change() {
    let (bare, mut w) = town(true);
    let water = bare.obstacles[..1].to_vec();
    let (mut next, mut s) = (0, Stream(3));
    let with = |now: &Rewalled| {
        let mut t = bare.clone();
        t.obstacles.extend(now.ground.iter().cloned());
        t
    };
    let (mut now, mut parts) = first(&w, &bare.streets, &water, &mut next);
    let mut walled = with(&now);
    let mut houses = apply(&walled, &[], &again(&walled, &[]), &mut next);
    nothing_collides(&walled, &houses);
    let r = reach(&bare, &Limits::default(), &CityBudget::default()).expect("a reach").0 * Q;
    let mut least = 1.0f64;
    for i in 0..6 {
        let at = &mut w.steps[i * 2].at;
        *at = GridPoint::new(at.x + s.range(-3000.0, 3000.0) as i64, at.y + s.range(-3000.0, 3000.0) as i64);
        let before = now.ground.clone();
        now = plan(&w, &bare.streets, &water, &parts);
        parts = carry_out(&parts, &now.parts, &made(&w), &mut next);
        walled = with(&now);
        let todo = again(&walled, &houses);
        let changed: Vec<[[f64; 2]; 2]> = before
            .iter()
            .filter(|g| !now.ground.contains(g))
            .chain(now.ground.iter().filter(|g| !before.contains(g)))
            .flat_map(MultiPolygon::rings)
            .flat_map(|r| r.edges().map(|(a, b)| [f(a), f(b)]).collect::<Vec<_>>())
            .collect();
        for h in houses.iter().filter(|h| far(&corners(h), &changed, r)) {
            assert!(todo.keep.contains(&h.id), "{:?} changed, far from the edit", h.key);
        }
        least = least.min(todo.keep.len() as f64 / houses.len() as f64);
        detach(&mut walled, &houses, &todo);
        houses = apply(&walled, &houses, &todo, &mut next);
        nothing_collides(&walled, &houses);
        assert!(settles(&again(&walled, &houses)));
    }
    println!("{} houses: a step of the wall moved leaves at least {:.1} % bit for bit", houses.len(), least * 100.0);
    assert!(least > 0.9);
}

/// One of a wall's lengths.
type Setting = fn(&mut Wall) -> &mut Mu;

#[test]
fn walls_that_make_no_sense_are_refused_by_name() {
    let w = wall(0, false, &[[0.0, 0.0], [30.0, 0.0]]);
    let streets = [straight(1, 0, 1.4, &[[10.0, 9.0], [10.0, -9.0]])];
    let refused = |change: &dyn Fn(&mut Wall), budget: CityBudget| {
        let mut w = w.clone();
        change(&mut w);
        rewall(&w, &streets, &[], &[], &Limits::default(), &budget).expect_err("a refusal")
    };
    let full = CityBudget::default();
    let settings: [(&str, Setting); 3] =
        [("wall thickness", |w| &mut w.width), ("tower spacing", |w| &mut w.towers.spacing), ("gate opening", |w| &mut w.gates.opening)];
    for v in [f64::NAN, f64::INFINITY, -1.0, 0.0, 1e9] {
        for (setting, of) in settings {
            assert!(matches!(refused(&|w| *of(w) = Mu(v), full), CityError::Parameter { name, .. } if name == setting), "{setting} {v}");
        }
    }
    // Closer together than two towers; a way through wider than the gate.
    assert!(matches!(refused(&|w| w.towers.spacing = Mu(2.0), full), CityError::Parameter { name: "tower spacing", .. }));
    assert!(matches!(refused(&|w| w.gates.opening = Mu(3.0), full), CityError::Parameter { name: "gate opening", .. }));
    assert_eq!(refused(&|w| w.steps.truncate(1), full), CityError::WallSteps);
    assert_eq!(refused(&|w| w.steps[1].at = w.steps[0].at, full), CityError::WallSteps);
    assert_eq!(refused(&|w| w.steps[1].key = w.steps[0].key, full), CityError::WallStepTwice { step: StepKey(0) });
    assert!(matches!(refused(&|_| (), CityBudget { max_lots: 3, ..full }), CityError::TooMany { what: "towers", .. }));
    assert!(matches!(refused(&|_| (), CityBudget { max_checks: 5, ..full }), CityError::TooMuchWork { max: 5 }));
}

#[test]
fn work_for_water_with_very_many_edges_is_counted() {
    // A long wall over a comb of water, and streets between its teeth.
    let (teeth, ways) = (200, 2000);
    let len = f64::from(ways) * 6.0;
    let tooth = len / f64::from(teeth);
    let tooth_at = |x: f64| [[x, -8.0], [x + tooth / 4.0, -8.0], [x + tooth / 4.0, 8.0], [x + tooth / 2.0, 8.0]];
    let comb: Vec<[f64; 2]> = (0..teeth).flat_map(|i| tooth_at(f64::from(i) * tooth)).chain([[len, 8.0], [len, 12.0], [0.0, 12.0]]).collect();
    let water = [shape(&comb)];
    let w = wall(0, false, &[[-9.0, 0.0], [len + 9.0, 0.0]]);
    let way = |i: i32| straight(i as u64 + 1, i as u32 * 2, 0.6, &[[f64::from(i) * 6.0 + 1.0, 3.0], [f64::from(i) * 6.0 + 1.0, -3.0]]);
    let streets: Vec<Street> = (0..ways).map(way).collect();
    let run = |streets: &[Street], budget| rewall(&w, streets, &water, &[], &Limits::default(), &budget);
    let full = CityBudget::default();
    // The towers at the water count as well as those between, and every way through against every piece of land.
    let spaced = (len / SPACING) as u64;
    assert!(matches!(run(&[], CityBudget { max_lots: spaced + 100, ..full }), Err(CityError::TooMany { what: "towers", .. })));
    let pairs = (teeth * ways) as u64;
    assert!(run(&streets, full).is_ok());
    assert!(matches!(run(&streets, CityBudget { max_checks: 13 * pairs / 2, ..full }), Err(CityError::TooMuchWork { .. })));
}

#[test]
fn a_tower_or_gate_key_is_stored_as_a_slot_and_read_back() {
    let step = StepKey(u32::MAX - 3);
    let keys = [
        PartKey::Gate { street: ObjectId::from_raw(u64::MAX - 5).expect("an id"), ordinal: 4 },
        PartKey::Corner(step),
        PartKey::Bank { step, ordinal: 3 },
        PartKey::Between { step, ordinal: 9 },
    ];
    for key in keys {
        assert_eq!(PartKey::from_slot(key.slot()), Some(key));
    }
    assert_eq!(PartKey::from_slot(SlotKey { cell: [1, 3], ordinal: 0 }), None);
}

#[test]
fn walls_streets_and_water_from_hostile_numbers() {
    let mut words = Stream(21);
    let seed: Vec<u8> = (0..48).flat_map(|_| words.word().to_le_bytes()).collect();
    hammer(&HammerConfig::new("town walls", 1500), &seed, |bytes| {
        let mut at = 0usize;
        let mut byte = || {
            at += 1;
            bytes.get(at - 1).copied().unwrap_or(0)
        };
        let mut n = |bits: u32| {
            let v = (0..4).fold(0i64, |v, _| v << 8 | i64::from(byte()));
            (v % (1i64 << bits)) - (1i64 << (bits - 1))
        };
        // Coarse grids make steps and lines meet exactly.
        let (spread, grain) = ([9, 14, 18, 31][(n(8) & 3) as usize], [1, 256][(n(8) & 1) as usize]);
        let mut steps = |first: u32, count: u32| -> Vec<Step> {
            let mut at = || n(spread).div_euclid(grain) * grain;
            (0..count).map(|k| Step { key: StepKey(first + k), at: GridPoint::new(at(), at()) }).collect()
        };
        let (wall_steps, a, b) = (steps(0, 6), steps(0, 4), steps(4, 4));
        let river = steps(9, 4).iter().map(|s| s.at).collect::<Vec<_>>();
        let street = |i: u64, steps, width: i64| Street { id: id(i), steps, width: Mu(width as f64 / 1024.0), line: Line::Straight };
        let streets = [street(1, a, n(13)), street(2, b, n(12) + 2048)];
        let size = |n: &mut dyn FnMut(u32) -> i64| GridRect::new(GridPoint::new(n(12) - 2080, n(12) - 2080), GridPoint::new(n(12), n(12)));
        let w = Wall {
            steps: wall_steps,
            closed: n(4) > 0,
            width: Mu((n(12) + 2100) as f64 / 1024.0),
            towers: TowerStyle { kind: 1, footprint: size(&mut n), spacing: Mu((n(14) + 16_000) as f64 / 1024.0) },
            gates: GateStyle { kind: 2, footprint: size(&mut n), opening: Mu((n(10) + 600) as f64 / 1024.0) },
        };
        let limits = Limits::default();
        let water: Vec<MultiPolygon> = Ring::new(river, &limits).ok().map(|r| MultiPolygon::new([Polygon::new(r, [])])).into_iter().collect();
        let budget = CityBudget { max_lots: 2000, max_checks: 1 << 20, ..CityBudget::default() };
        let key = [
            PartKey::Gate { street: id(1), ordinal: n(3).unsigned_abs() as u32 },
            PartKey::Corner(StepKey(2)),
            PartKey::Between { step: StepKey(1), ordinal: 1 },
        ];
        let part = Standing {
            id: id(7),
            key: key[(n(8) & 3).min(2) as usize],
            kind: 1,
            footprint: GridRect::new(GridPoint::new(n(12), n(12)), GridPoint::new(n(12), n(31))),
            xform: Xform { x: n(40), y: n(31), rotation: n(16) as u16, scale: n(31) as u32, flip: n(4) > 0 },
            by_hand: PlacementOverrides { variant: n(4) > 0, pinned: n(4) > 0, tombstone: n(4) > 0, ..PlacementOverrides::default() },
        };
        let _ = rewall(&w, &streets, &water, &[part], &limits, &budget);
        // What it gives to a wall with nothing yet standing, it keeps.
        if let Ok(now) = rewall(&w, &streets, &water, &[], &limits, &budget) {
            let parts = carry_out(&[], &now.parts, &made(&w), &mut 0);
            let rest = rewall(&w, &streets, &water, &parts, &limits, &budget).expect("the same wall again");
            assert_eq!((rest.parts.keep.len(), &rest.body, &rest.ground), (parts.len(), &now.body, &now.ground));
        }
    });
}
