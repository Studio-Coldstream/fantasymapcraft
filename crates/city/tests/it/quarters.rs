//! Blocks, and quarters that fill themselves: what is enclosed, where houses and back buildings stand, and what edits
//! leave of them, on seeded towns tidy and not.

use std::collections::{BTreeMap, BTreeSet};

use craft_testkit::hostile::{HammerConfig, hammer};
use fantasymapcraft_base::{Limits, Mu, Seed};
use fantasymapcraft_city::{
    BackKey, BackStyle, Block, CityBudget, CityError, Filled, House, HouseKey, HouseKind, Line, Quarter, Rederived, Row, RowStyle, SIZE_VARY, Side, Standing,
    Step, StepKey, Street, Town, TreeKey, TreeStyle, Way, Yards, blocks, fill, reach,
};
use fantasymapcraft_doc::{PlacementOverrides, SlotKey, Xform};
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon, Ring, disc};

use crate::support::{Stream, blocks as town_of, grid, id, kind, move_step, quarter, redraw, shape, sheds, smooth, style};
use crate::{ROUNDING, again, carry_out, corners, f, gap, off_streets_and_obstacles, overlap, shuffle, spans, stretch};

pub(crate) const EVERYWHERE: [f64; 4] = [-60.0, -60.0, 120.0, 120.0];

fn filled(town: &Town, quarters: &[Quarter], houses: &[Standing], backs: &[Standing<BackKey>]) -> Filled {
    fill(town, quarters, houses, backs, &[], &Limits::default(), &CityBudget::default()).expect("a plan")
}

fn found(town: &Town) -> Vec<Block> {
    blocks(town, &Limits::default(), &CityBudget::default()).expect("blocks")
}

/// What stands in a filled town.
#[derive(Clone, Default)]
pub(crate) struct Stands {
    pub(crate) houses: Vec<Standing>,
    pub(crate) backs: Vec<Standing<BackKey>>,
    pub(crate) next: u64,
}

impl Stands {
    /// A plan worked out and carried out.
    fn after(&self, town: &Town, quarters: &[Quarter]) -> (Filled, Stands) {
        let plan = filled(town, quarters, &self.houses, &self.backs);
        let mut next = self.next.max(1000);
        let kinds: Vec<HouseKind> = town.styles.iter().flat_map(|s| s.kinds.clone()).chain(quarters.iter().flat_map(|q| q.backs.kinds.clone())).collect();
        let drawing = |kind: u32| kinds.iter().find(|k| k.id == kind).expect("a known kind").footprint;
        let houses = carry_out(&self.houses, &plan.houses, &|h| drawing(h.kind), &mut next);
        let backs = carry_out(&self.backs, &plan.backs, &|h| drawing(h.kind), &mut next);
        (plan, Stands { houses, backs, next })
    }

    pub(crate) fn new(town: &Town, quarters: &[Quarter]) -> Stands {
        Stands::default().after(town, quarters).1
    }

    /// The ground of everything that stands, and whether it was kept by hand.
    fn grounds(&self) -> Vec<(String, [[f64; 2]; 4], bool)> {
        fn of<K: std::fmt::Debug>(s: &Standing<K>) -> (String, [[f64; 2]; 4], bool) {
            (format!("{:?}", s.key), corners(s), s.by_hand != PlacementOverrides::default())
        }
        let houses = self.houses.iter().filter(|s| !s.by_hand.tombstone).map(of);
        houses.chain(self.backs.iter().filter(|s| !s.by_hand.tombstone).map(of)).collect()
    }
}

fn middle(q: &[[f64; 2]; 4]) -> [f64; 2] {
    [(q[0][0] + q[2][0]) / 2.0, (q[0][1] + q[2][1]) / 2.0]
}

fn inside(p: [f64; 2], ring: &Ring) -> bool {
    let right = ring.edges().filter(|&(a, b)| {
        let (a, b) = (f(a), f(b));
        (a[1] <= p[1]) != (b[1] <= p[1]) && p[0] < a[0] + (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1])
    });
    right.count() % 2 == 1
}

fn enclosed(p: [f64; 2], blocks: &[Block]) -> bool {
    blocks.iter().any(|b| inside(p, &b.ground))
}

/// That nothing generated covers a street, an obstacle or anything else that stands.
fn nothing_collides(town: &Town, stands: &Stands) {
    let all = stands.grounds();
    for (i, (what, a, hand)) in all.iter().enumerate() {
        for (other, b, by_hand) in &all[i + 1..] {
            let far = (a[0][0] - b[0][0]).abs() > 8192.0 || (a[0][1] - b[0][1]).abs() > 8192.0;
            assert!(far || *hand && *by_hand || overlap(a, b) <= ROUNDING, "{what} and {other} overlap by {}", overlap(a, b));
        }
        if !hand {
            off_streets_and_obstacles(town, a, what);
        }
    }
}

/// Streets through random points of a square `wide` across, straight or smooth, some of them closed, and two ponds.
pub(crate) fn tangle(s: &mut Stream, curved: bool, wide: f64) -> Town {
    let mut key = 0;
    let streets = (0..4 + s.below(4))
        .map(|i| {
            let mut steps: Vec<Step> = (0..2 + s.below(4))
                .map(|_| {
                    key += 1;
                    Step { key: StepKey(key), at: grid(s.range(0.0, wide), s.range(0.0, wide)) }
                })
                .collect();
            if steps.len() > 2 && s.below(3) == 0 {
                steps.push(steps[0]);
            }
            let line = if curved { smooth(&steps) } else { Line::Straight };
            Street { id: id(i as u64 + 1), steps, width: Mu([0.8, 1.2, 2.0][s.below(3)]), line }
        })
        .collect();
    let pond = |s: &mut Stream| {
        let (x, y, r) = (s.range(0.0, wide), s.range(0.0, wide), s.range(2.0, 6.0));
        shape(&[[x - r, y], [x, y + r], [x + r, y], [x, y - r]])
    };
    let obstacles = vec![pond(s), pond(s)];
    Town { streets, rows: Vec::new(), styles: vec![style(0.95, s.word()), style(0.8, s.word())], obstacles }
}

/// Cells of a grid over the tangle and a margin.
const CELL: f64 = 0.2 * 1024.0;
const CELLS: i64 = 260;

/// The cells that a flood from outside reaches, where those for which `shut` says so are closed; also from corner to corner if
/// `slips`.
fn flood(shut: &dyn Fn([f64; 2]) -> bool, slips: bool) -> BTreeSet<(i64, i64)> {
    let at = |c: (i64, i64)| [(c.0 - 30) as f64 * CELL, (c.1 - 30) as f64 * CELL];
    let mut seen = BTreeSet::from([(0, 0)]);
    let mut left = vec![(0, 0)];
    while let Some((x, y)) = left.pop() {
        for (dx, dy) in [(1, 0), (0, 1), (-1, 0), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)].into_iter().take(if slips { 8 } else { 4 }) {
            let c = (x + dx, y + dy);
            if (0..CELLS).contains(&c.0) && (0..CELLS).contains(&c.1) && !seen.contains(&c) && !shut(at(c)) {
                seen.insert(c);
                left.push(c);
            }
        }
    }
    seen
}

#[test]
fn blocks_are_the_ground_a_flood_from_outside_does_not_reach() {
    let (mut held, mut open) = (0, 0);
    for seed in 0..24 {
        let mut s = Stream(seed * 31 + 7);
        let town = tangle(&mut s, seed % 2 == 1, 40.0);
        let blocks = found(&town);
        let lines: Vec<_> = town.streets.iter().flat_map(|s| spans(s).into_iter().map(|l| (l, s.width.0 * 512.0))).collect();
        // How far outside the ground of streets and ponds a point lies, or inside it, less than 0.
        let off = |p: [f64; 2]| {
            let street = lines.iter().flat_map(|(l, half)| l.windows(2).map(move |w| gap(p, f(w[0]), f(w[1])) - half)).fold(f64::INFINITY, f64::min);
            let pond = town.obstacles.iter().flat_map(MultiPolygon::rings).map(|r| {
                let edge = r.edges().map(|(a, b)| gap(p, f(a), f(b))).fold(f64::INFINITY, f64::min);
                if inside(p, r) { -edge } else { edge }
            });
            pond.fold(street, f64::min)
        };
        // What a wide path surely reaches, and what not even a narrow one may.
        let surely = flood(&|p| off(p) < 0.4 * 1024.0, false);
        let maybe = flood(&|p| off(p) < -0.71 * CELL, true);
        for x in (0..CELLS).step_by(3) {
            for y in (0..CELLS).step_by(3) {
                let p = [(x - 30) as f64 * CELL + 0.5, (y - 30) as f64 * CELL + 0.5];
                if surely.contains(&(x, y)) {
                    open += 1;
                    assert!(!enclosed(p, &blocks), "seed {seed}: {p:?} is open ground and in a block");
                } else if !maybe.contains(&(x, y)) && off(p) > CELL {
                    held += 1;
                    // (Ground that only a pond goes round has no street, and these have no islands.)
                    assert!(enclosed(p, &blocks), "seed {seed}: {p:?} is enclosed and in no block");
                }
            }
        }
    }
    assert!(held > 1000 && open > 1000, "{held} enclosed points and {open} open ones say little");
}

#[test]
fn a_block_is_known_by_the_sides_of_streets_round_it() {
    // Two blocks beside each other, and a lane's end between them.
    let steps = |first: u32, p: &[[f64; 2]]| p.iter().zip(first..).map(|(p, k)| Step { key: StepKey(k), at: grid(p[0], p[1]) }).collect::<Vec<_>>();
    let street = |n: u64, first: u32, p: &[[f64; 2]]| Street { id: id(n), steps: steps(first, p), width: Mu(1.0), line: Line::Straight };
    let ring = street(1, 0, &[[0.0, 0.0], [10.0, 0.0], [20.0, 0.0], [20.0, 10.0], [10.0, 10.0], [0.0, 10.0], [0.0, 0.0]]);
    let ring = Street { steps: ring.steps.iter().enumerate().map(|(i, s)| if i == 6 { Step { key: StepKey(0), ..*s } } else { *s }).collect(), ..ring };
    let lane = street(2, 10, &[[10.0, 0.0], [10.0, 5.0], [10.0, 10.0]]);
    let town = |streets: Vec<Street>| Town { streets, ..Town::default() };
    let sides = |t: &Town| found(t).into_iter().map(|b| b.sides.into_iter().collect::<BTreeSet<_>>()).collect::<Vec<_>>();
    let one = sides(&town(vec![ring.clone()]));
    let two = sides(&town(vec![ring.clone(), lane.clone()]));
    assert_eq!((one.len(), two.len()), (1, 2));
    let of_lane = |s: &(StepKey, Side)| s.0.0 >= 10;
    // Split, the parts have the old sides between them, and one side of the lane each.
    assert_eq!(two.iter().flatten().filter(|s| !of_lane(s)).copied().collect::<BTreeSet<_>>(), one[0]);
    assert!(two.iter().all(|b| b.iter().filter(|s| of_lane(s)).map(|s| s.1).collect::<BTreeSet<_>>().len() == 1), "{two:?}");
    // A step moved, they have the same.
    let mut moved = town(vec![ring.clone(), lane.clone()]);
    move_step(&mut moved.streets[1], 1, [1.5, 0.5]);
    assert_eq!(sides(&moved), two);
    // The streets as they are drawn close a block: a lane whose round end reaches the ring's edge does, and one that stops short does not.
    for (end, parts) in [(9.1, 2), (8.8, 1)] {
        let mut near = town(vec![ring.clone(), lane.clone()]);
        near.streets[1].steps[2].at = grid(10.0, end);
        assert_eq!(sides(&near).len(), parts, "a lane to {end}");
    }
    // A lane that ends inside is no side's end: the block stays one, with both its sides. Nothing is enclosed once the ring is cut.
    let short = Street { steps: lane.steps[..2].to_vec(), ..lane };
    let blind = sides(&town(vec![ring.clone(), short]));
    assert!(blind.len() == 1 && blind[0].iter().filter(|s| of_lane(s)).count() == 2, "{blind:?}");
    assert!(sides(&town(vec![Street { steps: ring.steps[..6].to_vec(), ..ring }])).is_empty());
}

#[test]
fn a_filled_quarter_has_houses_along_its_blocks_and_yards_behind_them() {
    for (curved, full) in [(false, 1.0), (true, 1.0), (true, 0.4)] {
        let town = Town { rows: Vec::new(), ..town_of(3, 2, 20.0, curved, 31) };
        let quarters = [quarter(900, EVERYWHERE, full)];
        let stands = Stands::new(&town, &quarters);
        let blocks = found(&town);
        assert!(stands.backs.len() > 20, "{} back buildings", stands.backs.len());
        nothing_collides(&town, &stands);
        let all = stands.grounds();
        assert!(all.iter().all(|(_, q, _)| enclosed(middle(q), &blocks)), "a building stands on open ground");
        // Every longer side of a block has houses.
        let sides: BTreeSet<(StepKey, Side)> = stands
            .houses
            .iter()
            .map(|h| {
                let (street, i) = stretch(&town, h.key).expect("its stretch");
                (street.steps[i].key, h.key.side)
            })
            .collect();
        for side in blocks.iter().flat_map(|b| &b.sides) {
            let (street, i) = stretch(&town, HouseKey { step: side.0, way: Way::Ahead, side: side.1, ordinal: 0 }).expect("a stretch");
            let long = gap(f(street.steps[i].at), f(street.steps[i + 1].at), f(street.steps[i + 1].at)) > 8.0 * 1024.0;
            let wet = town
                .obstacles
                .iter()
                .flat_map(MultiPolygon::rings)
                .any(|r| spans(street)[i].iter().any(|&p| r.edges().any(|(a, b)| gap(f(p), f(a), f(b)) < 5000.0)));
            assert!(!long || wet || sides.contains(side), "{side:?} has no houses");
        }
        // Nothing stands in the yard before a back building, nor in the deeper one behind it; and it looks the way its house does.
        let yard = quarters[0].backs.yard.map(|y| y.0 * 1024.0);
        for b in &stands.backs {
            let q = corners(b);
            let back = [q[3][0] - q[0][0], q[3][1] - q[0][1]];
            let l = (back[0] * back[0] + back[1] * back[1]).sqrt();
            let push = |p: [f64; 2], by: f64| [p[0] + back[0] / l * by, p[1] + back[1] / l * by];
            let strips = [[push(q[0], -yard[0]), push(q[1], -yard[0]), q[1], q[0]], [q[3], q[2], push(q[2], yard[1]), push(q[3], yard[1])]];
            // (Its lot's second one may, as far off as that one's own yard.)
            let next = format!("{:?}", BackKey { rank: b.key.rank + 1, ..b.key });
            for strip in &strips {
                off_streets_and_obstacles(&town, strip, &format!("a yard of {:?}", b.key));
                for (what, other, _) in all.iter().filter(|o| *o.0 != format!("{:?}", b.key) && *o.0 != next) {
                    assert!(overlap(strip, other) <= 4.0 + ROUNDING, "{what} stands in a yard of {:?}", b.key);
                }
            }
        }
    }
}

#[test]
fn filling_more_only_adds_back_buildings_and_leaves_the_houses_as_they_are() {
    let town = Town { rows: Vec::new(), ..town_of(3, 2, 20.0, true, 8) };
    let at = |full: f64| filled(&town, &[quarter(900, EVERYWHERE, full)], &[], &[]);
    let mut before = at(0.0);
    assert!(before.backs.create.is_empty() && !before.houses.create.is_empty());
    for full in [0.2, 0.5, 0.8, 1.0] {
        let now = at(full);
        assert_eq!(now.houses, before.houses);
        assert!(now.backs.create.len() > before.backs.create.len() && before.backs.create.iter().all(|b| now.backs.create.contains(b)), "{full}");
        before = now;
    }
    // Some lots have two, and a wide middle of every large block stays open.
    assert!(before.backs.create.iter().any(|b| b.key.rank == 1));
    let grounds: Vec<_> =
        before.backs.create.iter().map(|b| b.footprint.points().to_vec()).chain(before.houses.create.iter().map(|b| b.footprint.points().to_vec())).collect();
    for b in found(&town).iter().filter(|b| b.ground.twice_area() > 200 << 20) {
        let r = b.ground.bounds();
        let open = (0..=40).flat_map(|i| (0..=40).map(move |j| (i, j))).any(|(i, j)| {
            let p = [
                r.min().x as f64 + (r.max().x - r.min().x) as f64 * f64::from(i) / 40.0,
                r.min().y as f64 + (r.max().y - r.min().y) as f64 * f64::from(j) / 40.0,
            ];
            let clear = |q: &[GridPoint]| (0..q.len()).all(|k| gap(p, f(q[k]), f(q[(k + 1) % q.len()])) > 1.2 * 1024.0);
            inside(p, &b.ground) && clear(b.ground.points()) && grounds.iter().all(|q| clear(q))
        });
        assert!(open, "a block has no open middle");
    }
}

#[test]
fn a_quarter_ends_where_it_is_drawn_and_leaves_rows_of_the_towns_own_alone() {
    let mut town = Town { rows: Vec::new(), ..town_of(3, 2, 20.0, false, 5) };
    let whole = filled(&town, &[quarter(900, EVERYWHERE, 0.7)], &[], &[]);
    // Its edge runs across the blocks and along a street a part of its way.
    let part = quarter(900, [-60.0, -60.0, 27.0, 33.0], 0.7);
    let some = filled(&town, std::slice::from_ref(&part), &[], &[]);
    let area = part.area.rings().next().expect("a ring");
    fn stays<K: PartialEq>(some: &[House<K>], whole: &[House<K>], within: &dyn Fn(&House<K>) -> bool) -> bool {
        let of: Vec<&House<K>> = whole.iter().filter(|h| within(h)).collect();
        !some.is_empty() && some.len() < whole.len() && some.iter().eq(of)
    }
    let mid = |r: &Ring| middle(&[0, 1, 2, 3].map(|i| f(r.points()[i])));
    // The houses in it are those of the larger quarter.
    assert!(stays(&some.houses.create, &whole.houses.create, &|h| inside(mid(&h.footprint), area)));
    assert!(some.backs.create.iter().all(|h| whole.backs.create.contains(h) && inside(mid(&h.footprint), area)));
    assert_eq!(some.sizes, [(id(900), some.houses.create.len())]);

    // Two quarters side by side share the ground, each with its own houses; where both lie, the lower id's.
    let other = Quarter { style: 1, ..quarter(901, EVERYWHERE, 0.7) };
    town.styles.push(RowStyle { kinds: vec![kind(60, 1.0, 1.2, 1)], ..town.styles[0].clone() });
    let both = filled(&town, &[other.clone(), part.clone()], &[], &[]);
    assert_eq!(both.sizes.iter().map(|s| s.1).sum::<usize>(), both.houses.create.len());
    let far = |p: [f64; 2]| !inside(p, area) && area.edges().all(|(a, b)| gap(p, f(a), f(b)) > 22.0 * 1024.0);
    assert!(both.houses.create.iter().all(|h| (h.kind == 60) || !far(mid(&h.footprint))));
    assert!(both.houses.create.iter().any(|h| h.kind == 60) && both.houses.create.iter().any(|h| h.kind != 60));
    assert_eq!(both, filled(&town, &[part.clone(), other], &[], &[]), "the order of quarters matters");

    // A row of the town's own stays what it is, and with no quarter the plan is `rederive`'s.
    let own = town.streets[1].id;
    town.rows = vec![Row { street: own, side: Side::Left, between: None, style: 1 }];
    let alone = again(&town, &[]);
    assert_eq!(filled(&town, &[], &[], &[]).houses, alone);
    let along = filled(&town, &[quarter(900, EVERYWHERE, 0.7)], &[], &[]);
    let on = |h: &House| h.key.side == Side::Left && town.streets[1].steps.iter().any(|s| s.key == h.key.step);
    assert!(along.houses.create.iter().filter(|h| on(h)).all(|h| h.kind == 60) && along.houses.create.iter().any(on));
}

#[test]
fn a_quarter_drawn_short_of_its_streets_is_filled_as_far_as_houses_stand_on_it() {
    let steps = [[0.0, 0.0], [20.0, 0.0], [20.0, 20.0], [0.0, 20.0], [0.0, 0.0]];
    let steps = steps.iter().zip([1, 2, 3, 4, 1]).map(|(p, k)| Step { key: StepKey(k), at: grid(p[0], p[1]) }).collect();
    let square = Street { id: id(1), steps, width: Mu(1.0), line: Line::Straight };
    let town = Town { streets: vec![square], styles: vec![style(1.0, 5)], ..Town::default() };
    let within = |inset: f64| filled(&town, &[quarter(9, [inset, inset, 20.0 - inset, 20.0 - inset], 0.5)], &[], &[]).houses.create;
    // All the houses whose middle the quarter holds, whether its edge runs in the street, before their fronts or through them.
    let all = within(0.0);
    let mut left = all.len();
    for step in 1..16 {
        let inset = f64::from(step) * 0.15;
        let held =
            |h: &&House| middle(&[0, 1, 2, 3].map(|i| f(h.footprint.points()[i]))).iter().all(|&c| (inset * 1024.0..(20.0 - inset) * 1024.0).contains(&c));
        let houses = within(inset);
        assert!(houses.iter().eq(all.iter().filter(held)), "an edge {inset} from the middle of the street");
        left = houses.len();
    }
    assert!(0 < left && left < all.len() / 2, "{left} of {} houses are behind the last edge", all.len());
}

#[test]
fn a_quarter_elsewhere_changes_nothing_here() {
    let town = Town { rows: Vec::new(), ..town_of(3, 2, 20.0, false, 5) };
    let narrow = RowStyle { kinds: vec![kind(1, 0.15, 0.6, 1)], ..town.styles[0].clone() };
    let town = Town { styles: vec![town.styles[0].clone(), narrow], ..town };
    let far = Quarter { style: 1, ..quarter(901, [300.0, 300.0, 310.0, 310.0], 0.6) };
    let mut s = Stream(77);
    // A band so narrow that its edges run along streets.
    for (a, wide) in [(8.02, 1.3), (17.94, 0.4), (26.93, 2.0)].into_iter().chain((0..12).map(|_| (s.range(-1.0, 58.0), s.range(0.2, 2.5)))) {
        let band = quarter(900, [a, -60.0, a + wide, 120.0], 0.6);
        let (one, two) = (filled(&town, std::slice::from_ref(&band), &[], &[]), filled(&town, &[band.clone(), far.clone()], &[], &[]));
        assert!(one.houses == two.houses && one.backs == two.backs, "a band {wide} wide at {a}");
    }
}

#[test]
fn rows_of_the_towns_own_are_the_same_whatever_quarters_lie_round_them() {
    let (mut met, mut yards) = (0, 0);
    for seed in 0..24 {
        let mut s = Stream(seed * 271 + 3);
        let mut town = tangle(&mut s, seed % 2 == 1, 50.0);
        let sides = town.streets.iter().flat_map(|t| [Side::Left, Side::Right].map(|side| Row { street: t.id, side, between: None, style: 0 }));
        town.rows = sides.filter(|_| s.below(2) == 0).collect();
        let alone = again(&town, &[]);
        let plan = filled(&town, &[Quarter { style: 1, ..quarter(900, EVERYWHERE, 0.7) }], &[], &[]);
        let own: BTreeSet<HouseKey> = alone.create.iter().map(|h| h.key).collect();
        let given = |k: &HouseKey| stretch(&town, *k).is_none_or(|(t, _)| !town.rows.iter().any(|r| (r.street, r.side) == (t.id, k.side)));
        assert!(plan.houses.create.iter().filter(|h| !given(&h.key)).eq(&alone.create), "seed {seed}: houses");
        assert!(plan.houses.yards.iter().filter(|y| !given(&y.0)).eq(&alone.yards), "seed {seed}: yards");
        met += plan.houses.create.len() - own.len();
        yards += alone.yards.len();
    }
    assert!(met > 500 && yards > 100, "{met} houses of quarters and {yards} yards say little");
}

/// Every stretch by its two step keys: its line and its street's width.
pub(crate) fn pieces(town: &Town) -> BTreeMap<(StepKey, StepKey), (Vec<GridPoint>, u64)> {
    let of = |s: &Street| s.steps.windows(2).zip(spans(s)).map(|(w, l)| ((w[0].key, w[1].key), (l, s.width.0.to_bits()))).collect::<Vec<_>>();
    town.streets.iter().flat_map(of).collect()
}

/// One seeded edit of streets, ponds or quarters, and the ground of ponds and quarters that it changes.
pub(crate) fn change(town: &mut Town, quarters: &mut Vec<Quarter>, s: &mut Stream) -> Vec<MultiPolygon> {
    let i = s.below(town.streets.len());
    match s.below(11) {
        0 => town.streets[i].width = Mu([0.8, 1.2, 2.0][s.below(3)]),
        1 if town.streets.len() > 3 => {
            town.streets.remove(i);
        }
        2 => {
            let was = town.obstacles.remove(0);
            let by = [s.range(-3000.0, 3000.0) as i64, s.range(-3000.0, 3000.0) as i64];
            let now = was.clone().moved(GridPoint::new(by[0], by[1]), &Limits::default()).expect("on the map");
            town.obstacles.push(now.clone());
            return vec![was, now];
        }
        3 => {
            // A corner of the quarter: the ground between the old edge and the new one changes hands.
            let p: Vec<GridPoint> = quarters[0].area.rings().next().expect("a ring").points().to_vec();
            let k = s.below(p.len());
            let to = GridPoint::new(p[k].x + s.range(-4096.0, 4096.0) as i64, p[k].y + s.range(-4096.0, 4096.0) as i64);
            // (Three corners in a line have no ground between them.)
            let ring = |q: Vec<GridPoint>| {
                Ring::new(q, &Limits::default()).map_or(MultiPolygon::empty(), |r| MultiPolygon::new([fantasymapcraft_geom::Polygon::new(r, [])]))
            };
            let mut now = p.clone();
            now[k] = to;
            quarters[0].area = ring(now);
            let (a, b) = (p[(k + p.len() - 1) % p.len()], p[(k + 1) % p.len()]);
            return vec![ring(vec![a, p[k], to]), ring(vec![p[k], b, to])];
        }
        4 => {
            // One more, under the others or over them.
            let n = [1, 900][s.below(2)] + s.below(3) as u64;
            let ([x, y], [w, h]) = ([s.range(0.0, 60.0), s.range(0.0, 60.0)], [s.range(1.0, 25.0), s.range(1.0, 25.0)]);
            if quarters.iter().all(|q| q.id != id(n)) {
                quarters.push(Quarter { style: s.below(2), ..quarter(n, [x, y, x + w, y + h], 0.8) });
                return vec![quarters.last().expect("just put there").area.clone()];
            }
        }
        5 if quarters.len() > 1 => return vec![quarters.remove(0).area],
        6 => {
            quarters[0].style = 1 - quarters[0].style;
            return vec![quarters[0].area.clone()];
        }
        _ => {
            let key = town.streets[i].steps[s.below(town.streets[i].steps.len())].key;
            let by = [s.range(-4096.0, 4096.0) as i64, s.range(-4096.0, 4096.0) as i64];
            town.streets[i].steps.iter_mut().filter(|t| t.key == key).for_each(|t| t.at = GridPoint::new(t.at.x + by[0], t.at.y + by[1]));
            redraw(&mut town.streets[i]);
        }
    }
    Vec::new()
}

/// Two streets `apart` from each other, the lower one turning away past its second lot of 20, and, last, a lane in that one: with it
/// the first lot there goes and the second begins at the lane's edge.
fn lane_and_wide_lots(apart: f64) -> Town {
    let street = |n: u64, first: u32, p: &[[f64; 2]]| {
        let steps = p.iter().zip(first..).map(|(p, k)| Step { key: StepKey(k), at: grid(p[0], p[1]) }).collect();
        Street { id: id(n), steps, width: Mu(1.0), line: Line::Straight }
    };
    let turns = Line::Curved(vec![vec![grid(-20.1, 0.0), grid(0.0, 0.0)], vec![grid(0.0, 0.0), grid(41.0, 0.0), grid(41.0, -49.0)]]);
    let streets = vec![
        Street { line: turns, ..street(1, 1, &[[-20.1, 0.0], [0.0, 0.0], [41.0, -49.0]]) },
        street(2, 5, &[[-20.1, apart], [180.0, apart]]),
        street(3, 10, &[[-20.1, 0.0], [-20.1, apart]]),
        street(4, 15, &[[41.0, -49.0], [180.0, -49.0], [180.0, apart]]),
        street(5, 20, &[[0.0, -30.0], [0.0, 0.3]]),
    ];
    let none = Mu(0.0);
    let wide = RowStyle {
        kinds: vec![kind(1, 20.0, 0.3, 1)],
        set_back: none,
        stagger: none,
        yards: Yards::NONE,
        gap: [none; 2],
        density: 1.0,
        variety: 0.0,
        seed: Seed(0),
    };
    Town { streets, styles: vec![wide], ..Town::default() }
}

/// How far from `street` the farthest stands that is only in one of the two.
fn farthest<K: PartialEq>(street: &Street, with: &[House<K>], without: &[House<K>]) -> f64 {
    let off =
        |h: &House<K>| h.footprint.points().iter().map(|&c| gap(f(c), f(street.steps[0].at), f(street.steps[1].at))).fold(f64::INFINITY, f64::min) / 1024.0;
    with.iter().filter(|h| !without.contains(h)).chain(without.iter().filter(|h| !with.contains(h))).map(off).fold(0.0, f64::max)
}

#[test]
fn the_reach_covers_a_lane_whose_neighbour_takes_ground_from_a_wide_lot_behind() {
    // The upper row's house is a narrow one at the far end of its lot: the lot beside the lane has the near end, a pond the middle.
    let mut town = lane_and_wide_lots(1.55);
    let narrow = RowStyle { kinds: vec![kind(1, 20.0, 0.3, 1 << 20), kind(2, 1.0, 0.3, 1)], ..town.styles[0].clone() };
    town.styles.push(narrow);
    town.obstacles.push(shape(&[[41.2, 0.6], [57.0, 0.6], [57.0, 1.0], [41.2, 1.0]]));
    town.rows = [(1, Side::Right, 0), (2, Side::Left, 1)].map(|(n, side, style)| Row { street: id(n), side, between: None, style }).to_vec();
    let with = again(&town, &[]).create;
    let r = reach(&town, &Limits::default(), &CityBudget::default()).expect("a reach").0;
    let lane = town.streets.pop().expect("the lane");
    let far = farthest(&lane, &with, &again(&town, &[]).create);
    assert!((50.0..=r).contains(&far), "a house {far} away changed, with a reach of {r}");

    // Or a back building at the far end of its lot, the near end of whose yards that lot has.
    let mut far = 0.0f64;
    for seed in 0..8 {
        let mut town = lane_and_wide_lots(1.75);
        town.styles[0].seed = Seed(seed);
        let backs = BackStyle { kinds: vec![kind(50, 0.5, 0.2, 1)], yard: [Mu(0.0); 2], full: 1.0 };
        let quarters = [Quarter { backs, ..quarter(9, [-100.0, -100.0, 300.0, 100.0], 1.0) }];
        let with = filled(&town, &quarters, &[], &[]);
        let lane = town.streets.pop().expect("the lane");
        let now = farthest(&lane, &with.backs.create, &filled(&town, &quarters, &[], &[]).backs.create);
        assert!(now <= with.reach.0, "a back building {now} away changed, with a reach of {}", with.reach.0);
        far = far.max(now);
    }
    assert!(far > 55.0, "nothing changed farther than {far} away");
}

/// Farther from a street's line than the middle of any of these houses.
const LOOKS: f64 = 3.9 * 1024.0;

#[test]
fn an_edit_changes_only_what_stands_near_it_and_in_blocks_it_opens_or_closes() {
    let (mut kept, mut promised, mut all, mut opened) = (0, 0, 0, 0);
    for seed in 0..80 {
        let mut s = Stream(seed * 6151 + 11);
        let mut town = tangle(&mut s, seed % 2 == 1, 110.0);
        if seed % 4 > 1 {
            // Houses far wider than deep, so that what one lot does reaches far along the next street.
            town.styles[0] =
                RowStyle { kinds: vec![kind(20, 7.0, 0.4, 3), kind(21, 3.0, 0.5, 1)], yards: Yards::NONE, gap: [Mu(0.02), Mu(0.1)], ..style(1.0, s.word()) };
        }
        let mut quarters = vec![Quarter { style: 1, ..quarter(5, [13.0, 14.0, 66.0, 71.0], 0.9) }, quarter(6, EVERYWHERE, 0.8)];
        if seed % 4 > 1 {
            let backs = BackStyle { kinds: vec![kind(55, 2.5, 0.3, 1), kind(56, 6.0, 0.3, 1)], yard: [Mu(0.0), Mu(0.1)], full: 1.0 };
            quarters.iter_mut().for_each(|q| q.backs = backs.clone());
        }
        if seed % 3 == 0 {
            quarters.pop();
        }
        let stands = Stands::new(&town, &quarters);
        nothing_collides(&town, &stands);
        let (blocks, was) = (found(&town), filled(&town, &quarters, &stands.houses, &stands.backs));
        for _ in 0..3 {
            let (mut after, mut now) = (town.clone(), quarters.clone());
            let ground = change(&mut after, &mut now, &mut s);
            let plan = filled(&after, &now, &stands.houses, &stands.backs);
            let (old, new, held) = (pieces(&town), pieces(&after), found(&after));
            // A stretch that looks onto ground that changed hands may have another row.
            let hands: Vec<_> = if now == quarters { Vec::new() } else { ground.iter().flat_map(MultiPolygon::rings).collect() };
            let onto = |l: &[GridPoint]| {
                let touched = |p: [f64; 2]| hands.iter().any(|r| inside(p, r) || r.edges().any(|(a, b)| gap(p, f(a), f(b)) < LOOKS));
                l.windows(2).any(|w| (0..=64).any(|k| touched([0, 1].map(|i| f(w[0])[i] + (f(w[1])[i] - f(w[0])[i]) * f64::from(k) / 64.0))))
                    || hands.iter().any(|r| r.points().iter().any(|&p| l.windows(2).any(|w| gap(f(p), f(w[0]), f(w[1])) < LOOKS)))
            };
            let changed: BTreeSet<(StepKey, StepKey)> =
                old.keys().chain(new.keys()).filter(|k| old.get(k) != new.get(k) || old.get(k).is_some_and(|l| onto(&l.0))).copied().collect();
            let mut edges: Vec<([f64; 2], [f64; 2])> = changed
                .iter()
                .flat_map(|k| [old.get(k), new.get(k)])
                .flatten()
                .flat_map(|l| l.0.windows(2).map(|w| (f(w[0]), f(w[1]))).collect::<Vec<_>>())
                .collect();
            edges.extend(ground.iter().flat_map(MultiPolygon::rings).flat_map(|r| r.edges().map(|(a, b)| (f(a), f(b))).collect::<Vec<_>>()));
            let r = was.reach.0.max(plan.reach.0) * 1024.0;
            let own = |k: HouseKey| stretch(&town, k).map(|(s, i)| (s.steps[i].key, s.steps[i + 1].key)).expect("its stretch");
            let safe = |k: HouseKey, q: [[f64; 2]; 4]| {
                let near = changed.contains(&own(k))
                    || q.iter().any(|&c| edges.iter().any(|e| gap(c, e.0, e.1) <= r))
                    || ground.iter().flat_map(MultiPolygon::rings).any(|g| inside(q[0], g));
                let other = enclosed(middle(&q), &blocks) != enclosed(middle(&q), &held);
                (!near && !other, !near && other)
            };
            for (k, id, q) in stands.houses.iter().map(|h| (h.key, h.id, corners(h))) {
                let (safe, other) = safe(k, q);
                assert!(!safe || plan.houses.keep.contains(&id), "seed {seed}: {k:?} changed, beyond the edit's reach");
                opened += usize::from(other);
                (promised, kept, all) = (promised + usize::from(safe), kept + usize::from(plan.houses.keep.contains(&id)), all + 1);
            }
            for (k, id, q) in stands.backs.iter().map(|h| (h.key, h.id, corners(h))) {
                let (safe, _) = safe(k.lot, q);
                assert!(!safe || plan.backs.keep.contains(&id), "seed {seed}: {k:?} changed, beyond the edit's reach");
                (promised, kept, all) = (promised + usize::from(safe), kept + usize::from(plan.backs.keep.contains(&id)), all + 1);
            }
        }
    }
    println!("{all} buildings: {kept} stay, {promised} are promised, {opened} are far off in a block that was opened or closed");
    assert!(promised * 4 > all && opened > 0, "the guarantee promises next to nothing");
}

#[test]
fn what_was_done_by_hand_in_a_quarter_survives_edits_and_a_second_look_changes_nothing() {
    let (mut edits, mut orphans, mut pinned) = (0, 0, 0);
    // (In the last, a back building of a kind chosen by hand loses its place.)
    for seed in (0..60).chain([1221]) {
        let mut s = Stream(seed * 977 + 5);
        let mut town = tangle(&mut s, seed % 2 == 1, 40.0);
        let mut quarters = vec![quarter(5, [-10.0, -10.0, 30.0, 35.0], 0.9)];
        let mut stands = Stands::new(&town, &quarters);
        for h in &mut stands.houses {
            match s.below(12) {
                0 => h.by_hand.tombstone = true,
                1 => h.by_hand.pinned = true,
                _ => {}
            }
        }
        for b in &mut stands.backs {
            match s.below(6) {
                0 => b.by_hand.tombstone = true,
                1 => b.by_hand.pinned = true,
                2 => {
                    b.by_hand.moved = true;
                    b.xform.x += s.range(-1200.0, 1200.0) as i64;
                }
                3 => (b.kind, b.footprint, b.by_hand.variant) = (77, kind(77, 0.6, 0.8, 1).footprint, true),
                _ => {}
            }
        }
        for _ in 0..4 {
            let _ = change(&mut town, &mut quarters, &mut s);
            let (plan, now) = stands.after(&town, &quarters);
            edits += 1;
            let hand: Vec<&Standing<BackKey>> = stands.backs.iter().filter(|b| b.by_hand != PlacementOverrides::default()).collect();
            for b in &hand {
                if plan.backs.orphaned.contains(&b.id) {
                    orphans += 1;
                    continue;
                }
                let after = now.backs.iter().find(|n| n.id == b.id).expect("it is neither kept nor reported");
                assert_eq!((after.by_hand, after.kind), (b.by_hand, b.kind));
                if b.by_hand.pinned || b.by_hand.moved {
                    assert_eq!(after.xform, b.xform, "seed {seed}: {:?} was moved", b.key);
                    pinned += 1;
                }
            }
            crate::detach(&mut town, &stands.backs, &plan.backs);
            crate::detach(&mut town, &stands.houses, &plan.houses);
            stands = now;
            nothing_collides(&town, &stands);
            let keys: BTreeSet<SlotKey> = stands.houses.iter().map(|h| h.key.slot()).chain(stands.backs.iter().map(|b| b.key.slot())).collect();
            assert_eq!(keys.len(), stands.houses.len() + stands.backs.len(), "seed {seed}: two buildings with one key");
            let rest = filled(&town, &quarters, &stands.houses, &stands.backs);
            let settled = rest.houses.keep.len() == stands.houses.len()
                && rest.backs.keep.len() == stands.backs.len()
                && rest.houses.create.is_empty()
                && rest.backs.create.is_empty();
            assert!(settled, "seed {seed} was not settled: {:?} {:?}", rest.houses, rest.backs);
        }
    }
    println!("{edits} edits, {orphans} orphans, {pinned} pinned");
    assert!(orphans > 0 && pinned > 100);
}

/// Quarters with trees, at this share of their places.
pub(crate) fn wooded(quarters: &[Quarter], share: f64) -> Vec<Quarter> {
    let trees = TreeStyle { kinds: vec![kind(90, 0.9, 0.9, 2), kind(91, 0.6, 0.7, 1)], share };
    quarters.iter().map(|q| Quarter { trees: trees.clone(), ..q.clone() }).collect()
}

fn with_trees(town: &Town, quarters: &[Quarter], stands: &Stands, trees: &[Standing<TreeKey>]) -> Filled {
    fill(town, quarters, &stands.houses, &stands.backs, trees, &Limits::default(), &CityBudget::default()).expect("a plan")
}

pub(crate) fn planted(quarters: &[Quarter], before: &[Standing<TreeKey>], plan: &Rederived<TreeKey>, next: &mut u64) -> Vec<Standing<TreeKey>> {
    let drawing = |h: &House<TreeKey>| quarters[0].trees.kinds.iter().find(|k| k.id == h.kind).expect("a known kind").footprint;
    carry_out(before, plan, &drawing, next)
}

#[test]
fn trees_stand_in_what_is_left_of_a_quarters_blocks_and_a_greater_share_only_adds() {
    for curved in [false, true] {
        let town = Town { rows: Vec::new(), ..town_of(3, 2, 20.0, curved, 14) };
        let quarters = [quarter(900, [4.0, 4.0, 50.0, 38.0], 0.5)];
        let (stands, blocks) = (Stands::new(&town, &quarters), found(&town));
        let mut before: Vec<House<TreeKey>> = Vec::new();
        for share in [0.0, 0.2, 0.6, 1.0] {
            let wooded = wooded(&quarters, share);
            let plan = with_trees(&town, &wooded, &stands, &[]);
            assert!(plan.houses.create.is_empty() && plan.backs.update.is_empty(), "trees move no building");
            let trees = plan.trees.create;
            assert!(trees.len() > before.len() || share == 0.0, "{share}: {} trees", trees.len());
            assert!(before.iter().all(|t| trees.contains(t)), "{share}: a tree went");
            let next = &mut 5000;
            for t in &planted(&wooded, &[], &Rederived { create: trees.clone(), ..Rederived::default() }, next) {
                let q = corners(t);
                let m = middle(&q);
                assert!(enclosed(m, &blocks) && inside(m, quarters[0].area.rings().next().expect("a ring")), "{:?} on open ground", t.key);
                off_streets_and_obstacles(&town, &q, "a tree");
                assert!(stands.grounds().iter().all(|(_, b, _)| overlap(&q, b) <= ROUNDING), "{:?} stands in a building", t.key);
            }
            before = trees;
        }
        assert!(before.len() > 100, "{} trees", before.len());
    }
}

/// However large a quarter is drawn, only its blocks are looked at for trees: drawn over the whole map, it has the trees it has drawn
/// round the town, and is planned within the budget.
#[test]
fn a_quarter_drawn_far_past_its_town_has_the_trees_of_its_blocks() {
    let town = Town { rows: Vec::new(), ..town_of(3, 2, 20.0, false, 14) };
    let near = wooded(&[quarter(900, [-30.0, -30.0, 100.0, 100.0], 0.5)], 0.6);
    let far = wooded(&[quarter(900, [-80_000.0, -80_000.0, 80_000.0, 80_000.0], 0.5)], 0.6);
    let stands = Stands::new(&town, &near);
    let trees = |q: &[Quarter]| with_trees(&town, q, &stands, &[]).trees.create;
    let small = trees(&near);
    assert!(small.len() > 20 && trees(&far) == small, "{} trees", small.len());
}

#[test]
fn a_tree_keeps_its_place_through_edits_and_so_does_what_was_done_to_it_by_hand() {
    let (mut kept, mut all, mut by_hand) = (0, 0, 0);
    for seed in 0..24 {
        let mut s = Stream(seed * 389 + 7);
        let mut town = tangle(&mut s, seed % 2 == 1, 40.0);
        let mut quarters = wooded(&[quarter(5, [-10.0, -10.0, 30.0, 35.0], 0.5)], 0.5);
        let mut stands = Stands::new(&town, &quarters);
        let mut next = 1 << 20;
        let mut trees = planted(&quarters, &[], &with_trees(&town, &quarters, &stands, &[]).trees, &mut next);
        for t in &mut trees {
            match s.below(12) {
                0 => t.by_hand.tombstone = true,
                1 => t.by_hand.pinned = true,
                2 => {
                    t.by_hand.moved = true;
                    t.xform.x += s.range(-3000.0, 3000.0) as i64;
                }
                3 => (t.kind, t.footprint, t.by_hand.variant) = (92, kind(92, 0.5, 0.5, 1).footprint, true),
                _ => {}
            }
        }
        for _ in 0..4 {
            let _ = change(&mut town, &mut quarters, &mut s);
            quarters = wooded(&quarters, 0.5);
            let plan = with_trees(&town, &quarters, &stands, &trees);
            let now = planted(&quarters, &trees, &plan.trees, &mut next);
            let drawing = |k: u32| {
                let kinds = town.styles.iter().flat_map(|s| &s.kinds).chain(quarters.iter().flat_map(|q| &q.backs.kinds));
                kinds.clone().find(|d| d.id == k).expect("a known kind").footprint
            };
            let after = Stands {
                houses: carry_out(&stands.houses, &plan.houses, &|h| drawing(h.kind), &mut next),
                backs: carry_out(&stands.backs, &plan.backs, &|h| drawing(h.kind), &mut next),
                next,
            };
            for t in &trees {
                if t.by_hand == PlacementOverrides::default() {
                    all += 1;
                    kept += usize::from(plan.trees.keep.contains(&t.id));
                } else if !plan.trees.orphaned.contains(&t.id) {
                    let found = now.iter().find(|n| n.id == t.id).expect("it is neither kept nor reported");
                    assert_eq!((found.by_hand, found.kind), (t.by_hand, t.kind));
                    assert!(t.by_hand.variant || found.xform == t.xform, "seed {seed}: {:?} was moved", t.key);
                    by_hand += 1;
                }
            }
            let grounds = after.grounds();
            for t in now.iter().filter(|t| !t.by_hand.tombstone && !plan.trees.held.contains(&t.id)) {
                assert!(grounds.iter().all(|(_, b, _)| overlap(&corners(t), b) <= ROUNDING), "seed {seed}: {:?} stands in a building", t.key);
            }
            // One that stays stands where it would were there only those kept by hand.
            let hand: Vec<_> = now.iter().filter(|t| t.by_hand != PlacementOverrides::default()).copied().collect();
            let fresh = with_trees(&town, &quarters, &after, &hand).trees.create;
            for t in now.iter().filter(|t| t.by_hand == PlacementOverrides::default()) {
                assert!(fresh.iter().any(|f| (f.key, f.xform) == (t.key, t.xform)), "seed {seed}: {:?}", t.key);
            }
            crate::detach(&mut town, &trees, &plan.trees);
            (stands, trees) = (after, now);
            let rest = with_trees(&town, &quarters, &stands, &trees);
            let settled = rest.trees.keep.len() == trees.len() && rest.trees.create.is_empty() && rest.houses.keep.len() == stands.houses.len();
            assert!(settled, "seed {seed} was not settled: {:?}", rest.trees);
        }
    }
    println!("{kept} of {all} stay, {by_hand} were kept by hand");
    assert!(kept * 10 > all * 8 && by_hand > 300);
}

#[test]
fn a_landmark_is_offered_places_and_the_rows_close_up_round_it() {
    let mut town = Town { rows: Vec::new(), ..town_of(3, 2, 20.0, true, 3) };
    let quarters = [quarter(900, EVERYWHERE, 0.6)];
    let before = filled(&town, &quarters, &[], &[]);
    // Where a church of 4 by 6 fits: what a row of nothing else would build.
    let church = RowStyle { kinds: vec![kind(80, 4.0, 6.0, 1)], yards: Yards::NONE, stagger: Mu(0.0), density: 1.0, variety: 0.0, ..town.styles[0].clone() };
    let asked = Town { styles: vec![church], ..town.clone() };
    let places = filled(&asked, &quarters, &[], &[]).houses.create;
    assert!(places.len() > 6, "{} places", places.len());
    let widest = 2.6 * (1.0 + SIZE_VARY) + 0.9;
    for (n, place) in places.iter().enumerate() {
        let c = place.footprint.points().iter().copied().map(f).collect::<Vec<_>>();
        // As it is, or round and as wide.
        let mid = middle(&[c[0], c[1], c[2], c[3]]);
        let round = disc(GridPoint::new(mid[0] as i64, mid[1] as i64), Mu(2.0), Mu(0.02), 64, &Limits::default()).expect("a disc");
        let ground = if n % 2 == 0 { place.footprint.clone() } else { round };
        town.obstacles.push(MultiPolygon::new([fantasymapcraft_geom::Polygon::new(ground, [])]));
        let stands = Stands::new(&town, &quarters);
        nothing_collides(&town, &stands);
        // Only houses whose place it takes make way: every other stands as it did.
        let landmark = town.obstacles.pop().expect("the landmark");
        let edges: Vec<_> = landmark.rings().flat_map(|r| r.edges().map(|(a, b)| (f(a), f(b))).collect::<Vec<_>>()).collect();
        let ring = landmark.rings().next().expect("a ring");
        let off = |q: &[[f64; 2]; 4]| {
            let d = edges
                .iter()
                .flat_map(|e| q.iter().map(|&c| gap(c, e.0, e.1)).chain((0..4).map(|i| gap(e.0, q[i], q[(i + 1) % 4]))))
                .fold(f64::INFINITY, f64::min);
            if q.iter().any(|&c| inside(c, ring)) { 0.0 } else { d }
        };
        let after: BTreeMap<HouseKey, [[f64; 2]; 4]> = stands.houses.iter().map(|h| (h.key, corners(h))).collect();
        for h in &before.houses.create {
            let q = [0, 1, 2, 3].map(|i| f(h.footprint.points()[i]));
            assert!(
                off(&q) < 1.0 || after.get(&h.key).is_some_and(|now| gap(middle(now), middle(&q), middle(&q)) < 2048.0),
                "{:?} made way for nothing",
                h.key
            );
        }
        // Where its row goes on past it, a house stands within a house's width and an alley of it.
        let row: Vec<&HouseKey> = after
            .keys()
            .filter(|k| k.side == place.key.side && stretch(&town, **k).map(|s| (s.0.id, s.1)) == stretch(&town, place.key).map(|s| (s.0.id, s.1)))
            .collect();
        if row.len() > 3 {
            let nearest = row.iter().map(|k| off(&after[k])).fold(f64::INFINITY, f64::min);
            assert!(nearest < widest * 1024.0, "the row leaves {} free beside the landmark", nearest / 1024.0);
        }
    }
}

#[test]
fn a_back_buildings_and_a_trees_key_are_stored_as_slots_no_house_has() {
    for (way, side, rank) in [(Way::Ahead, Side::Left, 0), (Way::Back, Side::Right, 0), (Way::Ahead, Side::Right, 1), (Way::Back, Side::Left, 1)] {
        let key = BackKey { lot: HouseKey { step: StepKey(u32::MAX - 3), way, side, ordinal: 9 }, rank };
        assert_eq!(BackKey::from_slot(key.slot()), Some(key));
        assert_eq!((HouseKey::from_slot(key.slot()), BackKey::from_slot(key.lot.slot())), (None, None));
    }
    let tree = TreeKey { quarter: id(9), cell: [-4, 1] };
    assert_eq!(TreeKey::from_slot(id(9), tree.slot()), Some(tree));
    assert_eq!(TreeKey::from_slot(id(9), SlotKey { ordinal: 7, ..tree.slot() }), None);
    for run in [-1, i32::MIN, 12, i32::MAX] {
        assert_eq!(BackKey::from_slot(SlotKey { cell: [1, run], ordinal: 0 }), None);
    }
}

#[test]
fn quarters_that_make_no_sense_are_refused_and_order_does_not_matter() {
    let town = Town { rows: Vec::new(), ..town_of(1, 1, 20.0, true, 1) };
    let run = |q: &[Quarter], budget: CityBudget| fill(&town, q, &[], &[], &[], &Limits::default(), &budget);
    let bad = |change: &dyn Fn(&mut Quarter)| {
        let mut q = quarter(9, EVERYWHERE, 0.5);
        change(&mut q);
        run(&[q], CityBudget::default()).expect_err("a refusal")
    };
    assert!(matches!(bad(&|q| q.style = 1), CityError::Quarter { .. }));
    for v in [f64::NAN, f64::INFINITY, -1.0, 1e9] {
        assert!(matches!(bad(&|q| q.backs.full = v), CityError::Parameter { name: "fullness", .. }));
        assert!(matches!(bad(&|q| q.backs.yard[0] = Mu(v)), CityError::Parameter { name: "least back yard", .. }));
        assert!(matches!(bad(&|q| q.backs.yard[1] = Mu(v)), CityError::Parameter { name: "greatest back yard", .. }));
    }
    assert!(matches!(bad(&|q| q.trees.share = 1.5), CityError::Parameter { name: "share of trees", .. }));
    assert!(matches!(bad(&|q| q.trees.kinds = vec![kind(1, 1.0, 1.0, 1); 65]), CityError::Kinds { .. }));
    assert!(matches!(bad(&|q| q.backs.kinds = vec![kind(1, 1.0, 1.0, 1); 65]), CityError::Kinds { .. }));
    let q = quarter(9, EVERYWHERE, 0.5);
    assert!(matches!(run(&[q.clone(), q.clone()], CityBudget::default()), Err(CityError::Quarter { .. })));
    assert!(run(std::slice::from_ref(&q), CityBudget { max_checks: 3000, ..CityBudget::default() }).is_err());

    let mut town = Town { rows: Vec::new(), ..town_of(2, 2, 20.0, true, 4) };
    let quarters = [quarter(3, [0.0, 0.0, 25.0, 25.0], 0.8), q];
    let (plan, blocks) = (filled(&town, &quarters, &[], &[]), found(&town));
    let mut s = Stream(9);
    shuffle(&mut s, &mut town.streets);
    town.obstacles.reverse();
    assert_eq!((filled(&town, &quarters, &[], &[]), found(&town)), (plan, blocks));
}

#[test]
fn quarters_and_blocks_from_hostile_numbers() {
    let mut words = Stream(21);
    let seed: Vec<u8> = (0..40).flat_map(|_| words.word().to_le_bytes()).collect();
    hammer(&HammerConfig::new("quarters", 1200), &seed, |bytes| {
        let mut at = 0usize;
        let mut byte = || {
            at += 1;
            bytes.get(at - 1).copied().unwrap_or(0)
        };
        let mut n = |bits: u32| {
            let v = (0..4).fold(0i64, |v, _| v << 8 | i64::from(byte()));
            (v % (1i64 << bits)) - (1i64 << (bits - 1))
        };
        let spread = [9, 13, 16, 31][(n(8) & 3) as usize];
        let most = Limits::default().max_extent_quanta();
        let streets: Vec<Street> = (0..3u32)
            .map(|i| Street {
                id: id(u64::from(i) + 1),
                steps: (0..4)
                    .map(|k| Step { key: StepKey(i * 4 + k % 3), at: GridPoint::new(n(spread).clamp(-most, most), n(spread).clamp(-most, most)) })
                    .collect(),
                width: Mu((n(13) as f64 / 1024.0).max(0.0)),
                line: Line::Straight,
            })
            .map(|mut s| {
                // Closed: the last step is the first.
                s.steps[3] = s.steps[0];
                s
            })
            .collect();
        let town = Town { streets, rows: Vec::new(), styles: vec![style(1.0, 3)], obstacles: vec![shape(&[[0.0, 0.0], [3.0, 1.0], [2.0, 4.0]])] };
        let backs = BackStyle { kinds: sheds(), yard: [Mu(0.0), Mu(n(12) as f64 / 1024.0)], full: n(8) as f64 / 64.0 };
        let box_ = GridRect::new(GridPoint::new(n(spread).clamp(-most, most), n(spread).clamp(-most, most)), GridPoint::new(9000, 9000));
        let area = [[box_.min().x, box_.min().y], [box_.max().x, box_.min().y], [box_.max().x, box_.max().y]].map(|p| GridPoint::new(p[0], p[1]));
        let area = Ring::new(area, &Limits::default()).map(|r| MultiPolygon::new([fantasymapcraft_geom::Polygon::new(r, [])])).unwrap_or(MultiPolygon::empty());
        let budget = CityBudget { max_lots: 2000, max_cells: 1 << 16, max_checks: 1 << 20, ..CityBudget::default() };
        let key = BackKey { lot: HouseKey { step: StepKey(n(5) as u32), way: Way::Back, side: Side::Left, ordinal: n(4) as u32 }, rank: n(3) as u32 };
        let _ = key.slot();
        let shed = Standing {
            id: id(7),
            key,
            kind: 1,
            footprint: GridRect::new(GridPoint::new(n(31), n(12)), GridPoint::new(n(12), n(31))),
            xform: Xform { x: n(40), y: n(31), rotation: n(16) as u16, scale: n(31) as u32, flip: n(4) > 0 },
            by_hand: PlacementOverrides { variant: n(4) > 0, pinned: n(4) > 0, ..PlacementOverrides::default() },
        };
        let limits = Limits::default();
        let tree = Standing {
            id: id(8),
            key: TreeKey { quarter: id(3), cell: [n(32) as i32, n(6) as i32] },
            kind: 90,
            footprint: shed.footprint,
            xform: shed.xform,
            by_hand: shed.by_hand,
        };
        let trees = TreeStyle { kinds: vec![kind(90, n(14).max(60) as f64 / 1024.0, 1.0, 1)], share: n(8) as f64 / 64.0 };
        let q = [Quarter { id: id(3), area, style: 0, backs, trees }];
        let _ = fill(&town, &q, &[], &[], &[], &limits, &budget);
        let _ = fill(&town, &q, &[], &[shed], &[tree], &limits, &budget);
        let _ = blocks(&town, &limits, &budget);
    });
}
