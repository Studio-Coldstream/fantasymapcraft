//! Fixtures and relation checks shared by the tests: the HP-10 §5 corpus (12 rooms, 40 openings, 10 styles,
//! seeded operations), and the checks each state must pass.

use std::collections::{BTreeMap, BTreeSet};

use fantasymapcraft_battle::grid::length;
use fantasymapcraft_battle::ops;
use fantasymapcraft_battle::{OpeningKind, Plan, Report, RoomId, SUB, Said, Style, Wall, WallId};
use fantasymapcraft_geom::GridPoint;

/// A point `x`, `y` cells from the origin.
pub fn cell(x: i64, y: i64) -> GridPoint {
    GridPoint::new(x * SUB, y * SUB)
}

/// A rectangle's corners, in cells.
pub fn rect(x0: i64, y0: i64, x1: i64, y1: i64) -> Vec<GridPoint> {
    vec![cell(x0, y0), cell(x1, y0), cell(x1, y1), cell(x0, y1)]
}

/// splitmix64: the corpus's own seeded numbers.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed)
    }

    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// In `lo..hi`.
    pub fn range(&mut self, lo: i64, hi: i64) -> i64 {
        lo + (self.next() % (hi - lo).max(1) as u64) as i64
    }

    pub fn pick<T: Copy>(&mut self, items: &[T]) -> Option<T> {
        if items.is_empty() { None } else { items.get((self.next() % items.len() as u64) as usize).copied() }
    }
}

/// The HP-10 §5 fixture: 12 rooms in a 4 × 3 block of 6-cell rooms (one wall between neighbours), walls in 10
/// styles, 40 openings.
pub fn fixture(seed: u64) -> Plan {
    let mut rng = Rng::new(seed ^ 0xF1C5);
    let mut plan = Plan::new();
    for j in 0..3 {
        for i in 0..4 {
            let (x, y) = (i * 6, j * 6);
            plan = ops::draw_room(&plan, &rect(x, y, x + 6, y + 6), Style(0), (i + 4 * j) as u32).expect("the fixture's rooms fit").0;
        }
    }
    let ids: Vec<WallId> = plan.walls().keys().copied().collect();
    for (n, &id) in ids.iter().enumerate() {
        plan = ops::restyle(&plan, id, Style((n % 10) as u32)).map_or(plan, |d| d.0);
    }
    let mut placed = 0;
    while placed < 40 {
        let ids: Vec<WallId> = plan.walls().iter().filter(|(_, w)| length(w.a, w.b) >= 2 * SUB).map(|(&id, _)| id).collect();
        let id = rng.pick(&ids).expect("walls");
        let w = plan.walls()[&id];
        let at = rng.range(0, length(w.a, w.b) - SUB);
        if let Ok((next, _)) = ops::place_opening(&plan, id, at, SUB, OpeningKind::Door) {
            plan = next;
            placed += 1;
        }
    }
    assert_eq!(plan.rooms().len(), 12);
    assert_eq!(plan.openings().len(), 40);
    plan
}

/// The operations of the identity corpus (HP-10 §5 test 1), with placing an opening to keep some about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Draw,
    Merge,
    Cut,
    Split,
    MoveVertex,
    Slide,
    Restyle,
    Place,
    DrawWall,
}

/// A seeded operation on `plan`: its kind and its outcome.
pub fn random_op(plan: &Plan, rng: &mut Rng) -> (Kind, Option<Style>, Result<(Plan, Report), fantasymapcraft_battle::BattleError>) {
    let roll = rng.range(0, 100);
    let rooms: Vec<RoomId> = plan.rooms().keys().copied().collect();
    let walls: Vec<WallId> = plan.walls().keys().copied().collect();
    let style = Style(rng.range(0, 10) as u32);
    let near = |rng: &mut Rng, room: RoomId| {
        let region = plan.room_region(room).ok()?;
        let b = region.bounds()?;
        Some(GridPoint::new(rng.range(b.min().x, b.max().x + 1), rng.range(b.min().y, b.max().y + 1)))
    };
    let unchanged = || Err(fantasymapcraft_battle::BattleError::Unchanged);
    match roll {
        0..10 => {
            // A room by the others, square or diamond, so its walls meet theirs on and off the grid.
            let (x, y) = (rng.range(-4, 28), rng.range(-4, 22));
            let (w, h) = (rng.range(2, 6), rng.range(2, 6));
            let pts = if rng.range(0, 3) == 0 {
                let c = GridPoint::new(x * SUB + rng.range(0, SUB), y * SUB + rng.range(0, SUB));
                let r = w * SUB;
                vec![GridPoint::new(c.x + r, c.y), GridPoint::new(c.x, c.y + r), GridPoint::new(c.x - r, c.y), GridPoint::new(c.x, c.y - r)]
            } else {
                rect(x, y, x + w, y + h)
            };
            (Kind::Draw, Some(style), ops::draw_room(plan, &pts, style, 0).map(|(p, r, _)| (p, r)))
        }
        10..22 => {
            let shared: Vec<(RoomId, RoomId)> = plan.walls().values().filter_map(|w| Some((w.left?, w.right?))).collect();
            let out = match rng.pick(&shared) {
                Some((a, b)) => ops::merge(plan, a, b, None),
                None => unchanged(),
            };
            (Kind::Merge, None, out)
        }
        22..36 => {
            let out = match rng.pick(&rooms).and_then(|r| Some((r, near(rng, r)?))) {
                Some((room, c)) => {
                    let r = rng.range(SUB / 2, 3 * SUB);
                    let pts = if rng.range(0, 2) == 0 {
                        vec![
                            GridPoint::new(c.x - r, c.y - r),
                            GridPoint::new(c.x + r, c.y - r),
                            GridPoint::new(c.x + r, c.y + r),
                            GridPoint::new(c.x - r, c.y + r),
                        ]
                    } else {
                        let s = rng.range(SUB / 2, 3 * SUB);
                        vec![GridPoint::new(c.x + r, c.y), GridPoint::new(c.x, c.y + s), GridPoint::new(c.x - r, c.y), GridPoint::new(c.x, c.y - s)]
                    };
                    ops::cut(plan, room, &pts, style)
                }
                None => unchanged(),
            };
            (Kind::Cut, Some(style), out)
        }
        36..50 => {
            let out = match rng.pick(&rooms).and_then(|r| Some((r, near(rng, r)?))) {
                Some((room, c)) => {
                    let (dx, dy) = match rng.range(0, 4) {
                        0 => (1, 0),
                        1 => (0, 1),
                        2 => (1, 1),
                        _ => (rng.range(1, 7), rng.range(-6, 7)),
                    };
                    let far = 40 * SUB;
                    ops::split(
                        plan,
                        room,
                        &[GridPoint::new(c.x - dx * far / 6, c.y - dy * far / 6), GridPoint::new(c.x + dx * far / 6, c.y + dy * far / 6)],
                        style,
                    )
                }
                None => unchanged(),
            };
            (Kind::Split, Some(style), out)
        }
        50..64 => {
            let corners: Vec<GridPoint> = plan.walls().values().filter(|w| !w.free).flat_map(|w| [w.a, w.b]).collect::<BTreeSet<_>>().into_iter().collect();
            let out = match rng.pick(&corners) {
                Some(p) => ops::move_vertex(plan, p, GridPoint::new(p.x + rng.range(-24, 25), p.y + rng.range(-24, 25))),
                None => unchanged(),
            };
            (Kind::MoveVertex, None, out)
        }
        64..78 => {
            let ids: Vec<_> = plan.openings().keys().copied().collect();
            let out = match rng.pick(&ids) {
                Some(id) => {
                    let host = plan.walls()[&plan.openings()[&id].host];
                    ops::slide_opening(plan, id, rng.range(-SUB, length(host.a, host.b) + SUB))
                }
                None => unchanged(),
            };
            (Kind::Slide, None, out)
        }
        78..90 => {
            // One wall, or all those round a room.
            let out = match if roll < 87 { rng.pick(&walls).map(Ok) } else { rng.pick(&rooms).map(Err) } {
                Some(Ok(id)) => ops::restyle(plan, id, style),
                Some(Err(room)) => ops::change_room(plan, room, None, Some(style)),
                None => unchanged(),
            };
            (Kind::Restyle, Some(style), out)
        }
        90..95 => {
            // A freestanding wall, a few strokes at any slope, through rooms and across their walls.
            let mut at = GridPoint::new(rng.range(-2 * SUB, 26 * SUB), rng.range(-2 * SUB, 20 * SUB));
            let mut pts = vec![at];
            for _ in 0..rng.range(1, 4) {
                at = GridPoint::new(at.x + rng.range(-4 * SUB, 4 * SUB), at.y + rng.range(-4 * SUB, 4 * SUB));
                pts.push(at);
            }
            (Kind::DrawWall, Some(style), ops::draw_wall(plan, &pts, style))
        }
        _ => {
            let out = match rng.pick(&walls) {
                Some(id) => {
                    let len = length(plan.walls()[&id].a, plan.walls()[&id].b);
                    ops::place_opening(plan, id, rng.range(-8, len), SUB, OpeningKind::Window)
                }
                None => unchanged(),
            };
            (Kind::Place, None, out)
        }
    }
}

/// `(b − a) × (c − a)`, the tests' own.
fn orient(a: GridPoint, b: GridPoint, c: GridPoint) -> i128 {
    (i128::from(b.x) - i128::from(a.x)) * (i128::from(c.y) - i128::from(a.y)) - (i128::from(b.y) - i128::from(a.y)) * (i128::from(c.x) - i128::from(a.x))
}

/// Whether `p` lies on segment `a`–`b` strictly between its ends.
fn inside(a: GridPoint, b: GridPoint, p: GridPoint) -> bool {
    let within = |lo: i64, hi: i64, v: i64| lo.min(hi) <= v && v <= lo.max(hi);
    p != a && p != b && orient(a, b, p) == 0 && within(a.x, b.x, p.x) && within(a.y, b.y, p.y)
}

/// Whether the point (`x`, `y`) lies inside the region bounded by `segments` (even-odd).
fn encloses(segments: &[(GridPoint, GridPoint)], x: f64, y: f64) -> bool {
    let mut odd = false;
    for &(p, q) in segments {
        let (px, py, qx, qy) = (p.x as f64, p.y as f64, q.x as f64, q.y as f64);
        if (py > y) != (qy > y) && x < px + (qx - px) * (y - py) / (qy - py) {
            odd = !odd;
        }
    }
    odd
}

/// HP-10 §5 test 3 and the plan's planarity, checked on their own terms, with nothing from the crate but the
/// plan's walls and rooms:
/// - no two walls cross, overlap, coincide, or touch but end to end (no corner inside another wall);
/// - every room's walls close up: at every corner as many of them run in as out, read with the room on their
///   left, and they enclose some ground (Green's formula);
/// - next to every wall, on each side, the ground is inside the room named there and inside no other room, so
///   no two rooms share ground and every label is true.
pub fn independent(plan: &Plan) {
    let walls: Vec<(&WallId, &Wall)> = plan.walls().iter().collect();
    for (i, (id, w)) in walls.iter().enumerate() {
        assert_ne!(w.a, w.b, "wall {id:?} has no length");
        for (other, v) in walls.iter().skip(i + 1) {
            let (d1, d2, d3, d4) = (orient(w.a, w.b, v.a), orient(w.a, w.b, v.b), orient(v.a, v.b, w.a), orient(v.a, v.b, w.b));
            assert!(!(d1.signum() * d2.signum() < 0 && d3.signum() * d4.signum() < 0), "walls {id:?} and {other:?} cross: {w:?} {v:?}");
            for (p, (a, b)) in [(v.a, (w.a, w.b)), (v.b, (w.a, w.b)), (w.a, (v.a, v.b)), (w.b, (v.a, v.b))] {
                assert!(!inside(a, b, p), "a corner of {id:?} or {other:?} lies inside the other: {w:?} {v:?}");
            }
            assert!(!((w.a == v.a && w.b == v.b) || (w.a == v.b && w.b == v.a)), "walls {id:?} and {other:?} coincide");
        }
    }
    // Each room's walls, read with the room on their left.
    let mut bounds: BTreeMap<RoomId, Vec<(GridPoint, GridPoint)>> = BTreeMap::new();
    for w in plan.walls().values() {
        if let Some(r) = w.left {
            bounds.entry(r).or_default().push((w.a, w.b));
        }
        if let Some(r) = w.right {
            bounds.entry(r).or_default().push((w.b, w.a));
        }
    }
    for (&r, segs) in &bounds {
        assert!(plan.rooms().contains_key(&r), "a wall names room {r:?}, which is not there");
        let mut turn: BTreeMap<GridPoint, i64> = BTreeMap::new();
        for &(a, b) in segs {
            *turn.entry(a).or_default() += 1;
            *turn.entry(b).or_default() -= 1;
        }
        assert!(turn.values().all(|&n| n == 0), "room {r:?}'s walls do not close up");
        let area2: i128 = segs.iter().map(|&(a, b)| i128::from(a.x) * i128::from(b.y) - i128::from(b.x) * i128::from(a.y)).sum();
        assert!(area2 > 0, "room {r:?} encloses no ground");
    }
    for r in plan.rooms().keys() {
        assert!(bounds.contains_key(r), "room {r:?} has no walls");
    }
    // Each room is one piece of ground: its walls fall into groups joined at corners, and exactly one group
    // goes round positive ground (an outline); the others, if any, go round negative ground (holes).
    for (&r, segs) in &bounds {
        let mut group: BTreeMap<GridPoint, GridPoint> = BTreeMap::new();
        fn find(group: &mut BTreeMap<GridPoint, GridPoint>, mut p: GridPoint) -> GridPoint {
            while let Some(&q) = group.get(&p) {
                if q == p {
                    break;
                }
                p = q;
            }
            p
        }
        for &(a, b) in segs {
            let (ra, rb) = (find(&mut group, a), find(&mut group, b));
            group.insert(ra.max(rb), ra.min(rb));
            group.entry(ra.min(rb)).or_insert(ra.min(rb));
        }
        let mut area2: BTreeMap<GridPoint, i128> = BTreeMap::new();
        for &(a, b) in segs {
            let g = find(&mut group, a);
            *area2.entry(g).or_default() += i128::from(a.x) * i128::from(b.y) - i128::from(b.x) * i128::from(a.y);
        }
        let outlines = area2.values().filter(|&&a| a > 0).count();
        assert_eq!(outlines, 1, "room {r:?} is {outlines} pieces of ground");
    }
    let boxes: BTreeMap<RoomId, (i64, i64, i64, i64)> = bounds
        .iter()
        .map(|(&r, segs)| {
            let xs = segs.iter().flat_map(|s| [s.0.x, s.1.x]);
            let ys = segs.iter().flat_map(|s| [s.0.y, s.1.y]);
            (r, (xs.clone().min().unwrap_or(0), xs.max().unwrap_or(0), ys.clone().min().unwrap_or(0), ys.max().unwrap_or(0)))
        })
        .collect();
    // A freestanding wall beside no room names none, whatever stands round it (decision D-f).
    for (id, w) in walls.iter().filter(|(_, w)| w.left.is_some() || w.right.is_some()) {
        let (dx, dy) = ((w.b.x - w.a.x) as f64, (w.b.y - w.a.y) as f64);
        let len = (dx * dx + dy * dy).sqrt();
        let (mx, my) = ((w.a.x + w.b.x) as f64 / 2.0, (w.a.y + w.b.y) as f64 / 2.0);
        for (side, label) in [(1.0, w.left), (-1.0, w.right)] {
            let (x, y) = (mx - side * dy / len * 1e-5, my + side * dx / len * 1e-5);
            for (&r, segs) in &bounds {
                let (x0, x1, y0, y1) = boxes[&r];
                let within = x >= x0 as f64 && x <= x1 as f64 && y >= y0 as f64 && y <= y1 as f64 && encloses(segs, x, y);
                assert_eq!(
                    within,
                    label == Some(r),
                    "beside wall {id:?} ({w:?}), on its {} side, room {r:?} is {}",
                    if side > 0.0 { "left" } else { "right" },
                    if within { "there unnamed" } else { "named but not there" }
                );
            }
        }
    }
}

/// How far `p` lies from the line through `a` and `b`, squared, in sub-cells.
fn off_line2(a: GridPoint, b: GridPoint, p: GridPoint) -> f64 {
    let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
    let c = dx * (p.y - a.y) as f64 - dy * (p.x - a.x) as f64;
    c * c / (dx * dx + dy * dy).max(1.0)
}

/// How far `p` lies from the segment `a`–`b`, squared, in sub-cells.
fn off_segment2(a: GridPoint, b: GridPoint, p: GridPoint) -> f64 {
    let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
    let t = (((p.x - a.x) as f64 * dx + (p.y - a.y) as f64 * dy) / (dx * dx + dy * dy).max(1.0)).clamp(0.0, 1.0);
    let (ex, ey) = (a.x as f64 + dx * t - p.x as f64, a.y as f64 + dy * t - p.y as f64);
    ex * ex + ey * ey
}

/// Whether `p` lies between `a` and `b` (inclusive) along the dominant axis of the line `support`: the axis its
/// pixels are met in order along. A corner of a part is the centre of a pixel the wall's course passes through
/// between its end pixels, so it never lies past either end on that axis.
fn between_on_dominant(support: (GridPoint, GridPoint), (a, b): (GridPoint, GridPoint), p: GridPoint) -> bool {
    let by_x = (support.1.x - support.0.x).abs() >= (support.1.y - support.0.y).abs();
    let d = |q: GridPoint| if by_x { q.x } else { q.y };
    (d(a).min(d(b))..=d(a).max(d(b))).contains(&d(p))
}

/// An opening's middle, in sub-cells.
fn middle(plan: &Plan, o: &fantasymapcraft_battle::Opening) -> (f64, f64) {
    let w = plan.walls()[&o.host];
    let f = (o.at as f64 + o.width as f64 / 2.0) / length(w.a, w.b) as f64;
    (w.a.x as f64 + (w.b.x - w.a.x) as f64 * f, w.a.y as f64 + (w.b.y - w.a.y) as f64 * f)
}

/// What the identity checks counted over a run.
#[derive(Default, Debug)]
pub struct Tally {
    /// Each wall's line as the test has followed it, the walls whose line came from an earlier operation, and
    /// the farthest any corner lay from its line, squared, in sub-cells.
    pub lines: BTreeMap<WallId, (GridPoint, GridPoint)>,
    pub followed: u64,
    pub worst_off2: f64,
    /// The farthest a part's corner lay from the walls it came from, squared, in sub-cells.
    pub worst_bend2: f64,
    pub openings_gone: u64,
    pub openings_clamped: u64,
}

/// HP-10 §5 test 1's relations between the plan before an operation and after it: rules 3.1 to 3.4 hold
/// (the crate's own check, and test 3's); ids change only as the id rules allow; styles stay on their walls;
/// openings stay on their hosts and in place unless the report says otherwise. `ever` holds every wall id
/// seen so far, so none is reused.
pub fn identity(before: &Plan, after: &Plan, rep: &Report, kind: Kind, style: Option<Style>, ever: &mut BTreeSet<WallId>, tally: &mut Tally) {
    after.check().expect("the plan's invariants hold");
    assert_eq!(rep.stray_crossings, 0, "{kind:?}: snap rounding left crossings: {rep:?}");
    independent(after);
    let parent: BTreeMap<WallId, WallId> = rep.split.iter().map(|&(p, c)| (c, p)).collect();
    let root = |mut id: WallId| {
        while let Some(&p) = parent.get(&id) {
            id = p;
        }
        id
    };
    let gone: BTreeSet<WallId> = rep.removed.iter().copied().chain(rep.joined.iter().map(|j| j.1)).chain(rep.absorbed.iter().map(|j| j.1)).collect();
    let touched: BTreeSet<WallId> = rep
        .split
        .iter()
        .flat_map(|&(p, c)| [p, c])
        .chain(rep.joined.iter().map(|j| j.0))
        .chain(rep.absorbed.iter().flat_map(|&(k, f)| [k, f]))
        .chain(rep.moved.iter().copied())
        .collect();
    // A join keeps the lower id.
    for &(kept, gone) in &rep.joined {
        assert!(kept < gone, "{kind:?}: a join kept {kept:?} over {gone:?}");
    }
    // Walls that went are reported.
    for id in before.walls().keys() {
        if !after.walls().contains_key(id) {
            assert!(gone.contains(id), "{kind:?}: wall {id:?} went unreported: {rep:?}");
        }
    }
    for (&id, w) in after.walls() {
        // A new id is reported as new or as a part of a wall, and was never used before.
        if !before.walls().contains_key(&id) {
            assert!(rep.added.contains(&id) || parent.contains_key(&id), "{kind:?}: wall {id:?} appeared unreported: {rep:?}");
            assert!(!ever.contains(&id), "{kind:?}: wall id {id:?} used again");
        }
        let origin = root(id);
        // Styles follow ids: a wall keeps its style, a part takes its wall's, a new wall the operation's.
        let want = if rep.restyled.contains(&id) {
            style
        } else if let Some(old) = before.walls().get(&origin) {
            Some(old.style)
        } else {
            style
        };
        assert_eq!(Some(w.style), want, "{kind:?}: wall {id:?} has the wrong style: {rep:?}");
        // Geometry: untouched walls stay exactly. A part, or a join, stays within the stretch of the walls it came
        // from: its own and those it joined or ran into, each widened by a sub-cell on each axis (a corner is
        // the centre of a pixel the wall's course passes through, and the course ends in its end pixels). How
        // far it lies from its line is checked below.
        if let Some(old) = before.walls().get(&origin)
            && !rep.moved.contains(&origin)
        {
            if touched.contains(&id) {
                let mut from = vec![((old.a, old.b), old.support)];
                let mut family = vec![id];
                while let Some(k) = family.pop() {
                    for &(kept, g) in rep.joined.iter().chain(&rep.absorbed) {
                        if kept == k && g != id {
                            family.push(g);
                            if let Some(o) = before.walls().get(&root(g)) {
                                from.push(((o.a, o.b), o.support));
                            }
                        }
                    }
                }
                // A wall that joined one moved by a corner went with it.
                let joined_moved = rep.joined.iter().chain(&rep.absorbed).any(|&(k, g)| k == id && rep.moved.contains(&root(g)));
                let within = |p: GridPoint, (a, b): (GridPoint, GridPoint)| {
                    p.x >= a.x.min(b.x) - 1 && p.x <= a.x.max(b.x) + 1 && p.y >= a.y.min(b.y) - 1 && p.y <= a.y.max(b.y) + 1
                };
                for p in [w.a, w.b].into_iter().filter(|_| !joined_moved) {
                    assert!(from.iter().any(|&(f, _)| within(p, f)), "{kind:?}: wall {id:?} reaches {p:?}, past the walls it came from {from:?}");
                    // No farther than √2 from a wall it came from (the check test 1 had first, kept beside the line
                    // ledger below, review of #881 round 3): the corner is under √½ from the line, the line's
                    // stretch between the end pixels under √½ from the old wall, on whichever side.
                    let off = from.iter().map(|&((a, b), _)| off_segment2(a, b, p)).fold(f64::INFINITY, f64::min);
                    tally.worst_bend2 = tally.worst_bend2.max(off);
                    assert!(off <= 2.0, "{kind:?}: wall {id:?} has a corner {p:?} {off} sub-cells² from the walls it came from {from:?}");
                    // And never past the ends of a wall it came from along its line's main axis: a part that
                    // lengthened a wall by a sub-cell stays within √2 but is caught here.
                    assert!(
                        from.iter().any(|&(f, support)| between_on_dominant(support, f, p)),
                        "{kind:?}: wall {id:?} has a corner {p:?} past the ends of the walls it came from {from:?}"
                    );
                }
            } else {
                assert_eq!((w.a, w.b), (old.a, old.b), "{kind:?}: wall {id:?} moved unreported: {rep:?}");
            }
        }
    }
    // Every wall's line, followed by the test from operation to operation: a wall keeps the line it had, a part
    // takes its wall's, a wall turned by a moved corner (or a part of one) its new course, and a new wall the
    // line it reports. Every corner lies within half a sub-cell, on each axis, of that line: under √½. So no
    // part drifts from the line its wall was first drawn along, however many operations bend it.
    let mut lines = BTreeMap::new();
    for (&id, w) in after.walls() {
        let origin = root(id);
        let line = if rep.moved.contains(&origin) || rep.moved.contains(&id) {
            w.support
        } else if let Some(&line) = tally.lines.get(&origin) {
            tally.followed += 1;
            line
        } else if let Some(old) = before.walls().get(&origin) {
            old.support
        } else {
            w.support
        };
        let on = |p: GridPoint| orient(line.0, line.1, p) == 0;
        assert!(on(w.support.0) && on(w.support.1), "{kind:?}: wall {id:?} reports a line {:?} that is not its own, {line:?}", w.support);
        for p in [w.a, w.b] {
            let off = off_line2(line.0, line.1, p);
            tally.worst_off2 = tally.worst_off2.max(off);
            assert!(off <= 0.5, "{kind:?}: wall {id:?} has a corner {off} sub-cells² off its line {line:?}: {w:?}");
        }
        lines.insert(id, line);
    }
    // Walls join only along one line.
    for &(kept, gone) in &rep.joined {
        if let (Some(&k), Some(&g)) = (tally.lines.get(&root(kept)), tally.lines.get(&root(gone)))
            && !rep.moved.contains(&root(kept))
            && !rep.moved.contains(&root(gone))
        {
            assert!(orient(k.0, k.1, g.0) == 0 && orient(k.0, k.1, g.1) == 0, "{kind:?}: {kept:?} and {gone:?} joined across lines {k:?} {g:?}");
        }
    }
    tally.lines = lines;
    ever.extend(after.walls().keys().copied());
    // Openings: kept (same kind and width, on a wall, in place unless clamped or their wall turned) or gone, said.
    let said_gone: BTreeSet<_> = rep.said.iter().filter_map(|s| if let Said::OpeningGone { opening, .. } = s { Some(*opening) } else { None }).collect();
    let said_clamped: BTreeSet<_> = rep.said.iter().filter_map(|s| if let Said::OpeningClamped { opening } = s { Some(*opening) } else { None }).collect();
    tally.openings_gone += said_gone.len() as u64;
    tally.openings_clamped += said_clamped.len() as u64;
    for (id, o) in before.openings() {
        let Some(n) = after.openings().get(id) else {
            assert!(said_gone.contains(id), "{kind:?}: opening {id:?} went unsaid: {rep:?}");
            continue;
        };
        assert_eq!((n.kind, n.width), (o.kind, o.width), "{kind:?}: opening {id:?} changed");
        let host_turned = rep.moved.contains(&o.host);
        if !said_clamped.contains(id) && !host_turned && kind != Kind::Slide {
            let (p, q) = (middle(before, o), middle(after, n));
            let d2 = (p.0 - q.0) * (p.0 - q.0) + (p.1 - q.1) * (p.1 - q.1);
            assert!(d2 <= 2.0, "{kind:?}: opening {id:?} moved by {d2} (squared sub-cells) unsaid: {o:?} -> {n:?}, {rep:?}");
        }
    }
    for (id, o) in after.openings() {
        let w = after.walls()[&o.host];
        assert!(o.at >= 0 && o.at + o.width <= length(w.a, w.b), "opening {id:?} sticks out of its wall");
    }
    // Rooms that came or went are reported.
    for r in before.rooms().keys().filter(|r| !after.rooms().contains_key(r)) {
        assert!(rep.rooms_gone.contains(r), "{kind:?}: room {r:?} went unreported");
    }
    for r in after.rooms().keys().filter(|r| !before.rooms().contains_key(r)) {
        assert!(rep.rooms_new.contains(r), "{kind:?}: room {r:?} came unreported");
    }
    // Every room the result names is there, with ground (review of #881, round 3: a room rounded away must refuse
    // the operation, not be reported).
    for r in &rep.rooms_new {
        assert!(after.rooms().contains_key(r), "{kind:?}: room {r:?} reported new but missing: {rep:?}");
        assert!(after.room_region(*r).unwrap().twice_area() > 0, "{kind:?}: room {r:?} has no ground");
    }
    // Only a merge, a cut or a deletion removes a room: one of the two merged, the one cut.
    let gone: Vec<_> = before.rooms().keys().filter(|r| !after.rooms().contains_key(r)).collect();
    match kind {
        Kind::Merge | Kind::Cut => assert!(gone.len() <= 1, "{kind:?}: rooms {gone:?} went"),
        _ => assert!(gone.is_empty(), "{kind:?}: rooms {gone:?} went"),
    }
}
