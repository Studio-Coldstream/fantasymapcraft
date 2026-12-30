//! Behaviour tests of rows of houses, on seeded towns made for them (`support`).
mod edits;
mod hostile;
mod near;
mod quarters;
mod random;
mod rows;
mod support;
mod walls;

use fantasymapcraft_base::canon::canon_sin_cos;
use fantasymapcraft_base::{Limits, ObjectId};
use fantasymapcraft_city::{CityBudget, House, HouseKey, Line, Rederived, Rows, Standing, Street, Town, Way, rederive, rows};
use fantasymapcraft_doc::PlacementOverrides;
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon, Polygon, Ring};

pub fn shuffle<T>(s: &mut support::Stream, v: &mut [T]) {
    for i in (1..v.len()).rev() {
        v.swap(i, s.below(i + 1));
    }
}

pub fn build(town: &Town) -> Rows {
    rows(town, &Limits::default(), &CityBudget::default()).expect("rows")
}

pub fn again(town: &Town, standing: &[Standing]) -> Rederived {
    rederive(town, standing, &Limits::default(), &CityBudget::default()).expect("a plan")
}

/// The drawing's footprint of a kind any style of the town builds.
pub fn footprint(town: &Town, kind: u32) -> GridRect {
    town.styles.iter().flat_map(|s| &s.kinds).find(|k| k.id == kind).expect("a known kind").footprint
}

pub fn standing<K: Copy>(footprint: GridRect, id: ObjectId, h: &House<K>) -> Standing<K> {
    Standing { id, key: h.key, kind: h.kind, footprint, xform: h.xform, by_hand: PlacementOverrides::default() }
}

/// The plan carried out, as a command would: new houses get ids from `next` on, orphans leave their rows
/// ([`detach`]).
pub fn apply(town: &Town, before: &[Standing], plan: &Rederived, next: &mut u64) -> Vec<Standing> {
    carry_out(before, plan, &|h| footprint(town, h.kind), next)
}

/// [`apply`] for houses, or the towers and gates of a wall, by the footprint of what the plan makes.
pub fn carry_out<K: Copy + PartialEq>(
    before: &[Standing<K>],
    plan: &Rederived<K>,
    footprint: &dyn Fn(&House<K>) -> GridRect,
    next: &mut u64,
) -> Vec<Standing<K>> {
    let mut out = Vec::new();
    for s in before {
        if plan.keep.contains(&s.id) {
            out.push(*s);
        } else if let Some((_, h)) = plan.update.iter().find(|u| u.0 == s.id) {
            let footprint = if h.kind == s.kind { s.footprint } else { footprint(h) };
            out.push(Standing { key: h.key, kind: h.kind, xform: h.xform, footprint, ..*s });
        } else {
            assert!(plan.remove.contains(&s.id) || plan.orphaned.contains(&s.id), "{} is in no list", s.id);
        }
    }
    for h in &plan.create {
        *next += 1;
        out.push(standing(footprint(h), support::id(*next), h));
    }
    out
}

/// Makes the orphans of a plan ordinary buildings of the town, those deleted by hand aside.
pub fn detach<K>(town: &mut Town, before: &[Standing<K>], plan: &Rederived<K>) {
    for s in before.iter().filter(|s| plan.orphaned.contains(&s.id) && !s.by_hand.tombstone) {
        let ring = Ring::new(corners(s).map(|c| GridPoint::new(c[0].round() as i64, c[1].round() as i64)), &Limits::default()).expect("a ring");
        town.obstacles.push(MultiPolygon::new([Polygon::new(ring, [])]));
    }
}

/// The corners a standing house covers, worked out here: front left, front right, back right, back left.
pub fn corners<K>(s: &Standing<K>) -> [[f64; 2]; 4] {
    let (sin, cos) = canon_sin_cos(f64::from(s.xform.rotation) / 65536.0);
    let k = f64::from(s.xform.scale) / 65536.0;
    let (lo, hi) = (s.footprint.min(), s.footprint.max());
    [(lo.x, hi.y), (hi.x, hi.y), (hi.x, lo.y), (lo.x, lo.y)].map(|(x, y)| {
        let (x, y) = (x as f64 * k, y as f64 * k);
        [s.xform.x as f64 + x * cos - y * sin, s.xform.y as f64 + x * sin + y * cos]
    })
}

pub fn f(p: GridPoint) -> [f64; 2] {
    [p.x as f64, p.y as f64]
}

pub fn gap(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let (ab, ap) = ([b[0] - a[0], b[1] - a[1]], [p[0] - a[0], p[1] - a[1]]);
    let l2 = ab[0] * ab[0] + ab[1] * ab[1];
    let t = if l2 > 0.0 { ((ap[0] * ab[0] + ap[1] * ab[1]) / l2).clamp(0.0, 1.0) } else { 0.0 };
    let d = [ap[0] - ab[0] * t, ap[1] - ab[1] * t];
    (d[0] * d[0] + d[1] * d[1]).sqrt()
}

pub fn spans(s: &Street) -> Vec<Vec<GridPoint>> {
    match &s.line {
        Line::Straight => s.steps.windows(2).map(|w| vec![w[0].at, w[1].at]).collect(),
        Line::Curved(spans) => spans.clone(),
    }
}

/// How much two convex shapes overlap along the axis that parts them best; at most 0 when they do not.
pub fn overlap(a: &[[f64; 2]], b: &[[f64; 2]]) -> f64 {
    let axes = |s: &[[f64; 2]]| {
        (0..s.len())
            .filter_map(|i| {
                let (p, q) = (s[i], s[(i + 1) % s.len()]);
                let l = gap(p, q, q);
                (l > 0.0).then(|| [(q[1] - p[1]) / l, (p[0] - q[0]) / l])
            })
            .collect::<Vec<_>>()
    };
    let reach = |s: &[[f64; 2]], n: [f64; 2]| {
        s.iter().map(|p| p[0] * n[0] + p[1] * n[1]).fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| (lo.min(v), hi.max(v)))
    };
    axes(a)
        .into_iter()
        .chain(axes(b))
        .map(|n| {
            let ((a0, a1), (b0, b1)) = (reach(a, n), reach(b, n));
            a1.min(b1) - a0.max(b0)
        })
        .fold(f64::INFINITY, f64::min)
}

/// The street stretch a key counts along: the street and the stretch's place in it.
pub fn stretch(town: &Town, key: HouseKey) -> Option<(&Street, usize)> {
    town.streets.iter().find_map(|s| (0..s.steps.len() - 1).find(|&i| s.steps[if key.way == Way::Ahead { i } else { i + 1 }].key == key.step).map(|i| (s, i)))
}

/// Rounding to the grid: an anchor's and a corner's, each at most half a quantum on both axes.
pub const ROUNDING: f64 = 1.5;

/// That no generated house covers a street, an obstacle, or any other house. Houses kept by hand may
/// stand where a street or another of them has come.
pub fn nothing_collides(town: &Town, houses: &[Standing]) {
    let hand = |s: &Standing| s.by_hand != PlacementOverrides::default();
    let here: Vec<(&Standing, [[f64; 2]; 4])> = houses.iter().filter(|s| !s.by_hand.tombstone).map(|s| (s, corners(s))).collect();
    let far = |a: &[[f64; 2]; 4], b: &[[f64; 2]; 4]| (a[0][0] - b[0][0]).abs() > 8192.0 || (a[0][1] - b[0][1]).abs() > 8192.0;
    for (i, (s, a)) in here.iter().enumerate() {
        for (t, b) in here.iter().skip(i + 1) {
            assert!(far(a, b) || hand(s) && hand(t) || overlap(a, b) <= ROUNDING, "{:?} and {:?} overlap by {}", s.key, t.key, overlap(a, b));
        }
        if hand(s) {
            continue;
        }
        off_streets_and_obstacles(town, a, &format!("{:?}", s.key));
    }
}

pub fn off_streets_and_obstacles(town: &Town, a: &[[f64; 2]; 4], what: &str) {
    for street in &town.streets {
        let pieces = spans(street).iter().flat_map(|l| l.windows(2).map(|w| [f(w[0]), f(w[1])]).collect::<Vec<_>>()).collect::<Vec<_>>();
        for w in pieces.into_iter().filter(|w| gap(a[0], w[0], w[1]) < 16384.0) {
            let near = a.iter().map(|&c| gap(c, w[0], w[1])).chain((0..4).map(|k| gap(w[0], a[k], a[(k + 1) % 4]))).fold(f64::INFINITY, f64::min);
            assert!(near >= street.width.0 * 512.0 - ROUNDING && overlap(a, &w) <= ROUNDING, "{what} stands in street {}", street.id);
        }
    }
    for o in &town.obstacles {
        for r in o.rings() {
            let ring: Vec<[f64; 2]> = r.points().iter().copied().map(f).collect();
            let p = [(a[0][0] + a[2][0]) / 2.0, (a[0][1] + a[2][1]) / 2.0];
            let right = (0..ring.len()).filter(|&k| {
                let (u, v) = (ring[k], ring[(k + 1) % ring.len()]);
                (u[1] <= p[1]) != (v[1] <= p[1]) && p[0] < u[0] + (v[0] - u[0]) * (p[1] - u[1]) / (v[1] - u[1])
            });
            assert!(right.count() % 2 == 0, "{what} stands in an obstacle");
            assert!((0..ring.len()).all(|k| overlap(a, &[ring[k], ring[(k + 1) % ring.len()]]) <= ROUNDING), "{what} crosses an obstacle's edge");
        }
    }
}

/// That every yard lies before its own house's place, off streets and obstacles, and nothing stands in it.
pub fn yards_are_clear(town: &Town, houses: &[Standing], yards: &[(HouseKey, Ring)]) {
    let here: Vec<_> = houses.iter().filter(|s| !s.by_hand.tombstone).map(|s| (s.key, corners(s))).collect();
    for (k, ring) in yards {
        let yard = [0, 1, 2, 3].map(|i| f(ring.points()[i]));
        off_streets_and_obstacles(town, &yard, &format!("the yard of {k:?}"));
        for (h, at) in &here {
            assert!(overlap(&yard, at) <= ROUNDING, "{h:?} stands in the yard of {k:?}");
        }
        assert!(here.iter().any(|(h, at)| h == k && gap(yard[0], at[0], at[1]) < 8192.0), "{k:?} has a yard and no house");
    }
}

#[test]
fn the_published_city_keys_decode_and_encode_without_losing_identity() {
    use fantasymapcraft_city::{BackKey, PartKey, Side, StepKey, TreeKey};
    use fantasymapcraft_doc::SlotKey;
    let spec = include_str!("../../../../docs/map-format.md");
    let examples = spec.split("<!-- city-key-examples -->\n```text\n").nth(1).expect("published city key examples").split("\n```").next().unwrap();
    let examples: Vec<SlotKey> = examples
        .lines()
        .map(|line| {
            let fields: Vec<_> = line.split_whitespace().collect();
            SlotKey { cell: [fields[1].parse().unwrap(), fields[2].parse().unwrap()], ordinal: fields[3].parse().unwrap() }
        })
        .collect();
    let lot = HouseKey { step: StepKey(0x80000007), way: Way::Back, side: Side::Right, ordinal: 5 };
    let keys = [
        lot.slot(),
        BackKey { lot, rank: 1 }.slot(),
        TreeKey { quarter: support::id(99), cell: [-3, 4] }.slot(),
        PartKey::Corner(StepKey(7)).slot(),
        PartKey::Bank { step: StepKey(7), ordinal: 2 }.slot(),
        PartKey::Between { step: StepKey(7), ordinal: 3 }.slot(),
        PartKey::Gate { street: support::id(0x180000002), ordinal: 4 }.slot(),
    ];
    assert_eq!(keys.as_slice(), examples, "the published examples keep their identities");
    assert_eq!(HouseKey::from_slot(keys[0]), Some(lot));
    assert_eq!(BackKey::from_slot(keys[1]), Some(BackKey { lot, rank: 1 }));
    assert_eq!(TreeKey::from_slot(support::id(99), keys[2]).unwrap().cell, [-3, 4]);
    for slot in &keys[3..] {
        assert_eq!(PartKey::from_slot(*slot).unwrap().slot(), *slot);
    }
}
