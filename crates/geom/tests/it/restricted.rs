//! The K1 gate (plan P1b-O1): the restricted boolean against the whole-ring one, bit for bit, on
//! the plan's case list at grid offsets 0, 1/3, 1/2 and 2/3 of a cell in x and y. The verdict is
//! reported in plan/jobs/p1b-o1-gate.md; `FMC_P1B_O1_REPORT=1` prints the table behind it.

use std::collections::BTreeMap;

use fantasymapcraft_base::Limits;
use fantasymapcraft_geom::{
    BoolOp, BooleanBudget, CellId, CellIndex, CellSize, GeomError, MultiPolygon, RestrictedRefusal, Ring, Work, boolean, restricted_boolean,
};

use crate::{Rng, pt, region, ring, star};

/// The expansion the gate is judged at: one ring of cells around the edit's own.
pub const EXPANSION: u32 = 1;

/// How one restricted boolean compared with the whole-ring one.
#[derive(Debug, PartialEq)]
pub enum Outcome {
    /// The same rings and polygons as the whole-ring result, and the index one built from it gives.
    Equal,
    /// The rings, their grouping into polygons, or the index kept by the edit differ.
    Differs(&'static str),
    Refused(GeomError),
}

impl Outcome {
    /// Equal, bit for bit.
    pub fn agrees(&self) -> bool {
        matches!(self, Outcome::Equal)
    }
}

fn limits() -> Limits {
    Limits::default()
}

fn whole(a: &MultiPolygon, b: &MultiPolygon, op: BoolOp) -> MultiPolygon {
    boolean(a, b, op, &limits(), &BooleanBudget::default()).unwrap()
}

fn sorted_rings(rings: impl IntoIterator<Item = Ring>) -> Vec<Ring> {
    let mut rings: Vec<Ring> = rings.into_iter().collect();
    rings.sort();
    rings
}

/// Applies `b` to `index` by the restricted path and compares what it holds with `expected`, the
/// whole-ring result: the same canonical rings, the same polygons, and the same index as one
/// built from `expected`. Both pair the edges at a point where the boundary touches itself by one
/// local rule (P1b-O1b), so `expected` itself is what the index must hold (before that rule was in
/// `boolean`, the gate compared `expected` re-paired by the index and counted such cases apart).
pub fn apply_and_compare(index: &mut CellIndex, b: &MultiPolygon, op: BoolOp, expansion: u32, expected: &MultiPolygon) -> Outcome {
    if let Err(e) = restricted_boolean(index, b, op, expansion, &limits(), &BooleanBudget::default()) {
        return Outcome::Refused(e);
    }
    let fresh = CellIndex::build(expected, index.size(), &limits()).unwrap();
    let canonical = |index: &CellIndex| sorted_rings(index.rings().into_iter().filter_map(|r| Ring::new(r, &limits()).ok()));
    // Canonical rings, whichever way each turns: the same vertex sequences.
    let got = canonical(index);
    if got != canonical(&fresh) {
        return Outcome::Differs("rings");
    }
    let region = index.region(&limits());
    if region != fresh.region(&limits()) || region.is_err() {
        return Outcome::Differs("polygons");
    }
    if index.contents() != fresh.contents() {
        return Outcome::Differs("index");
    }
    if got == sorted_rings(expected.rings().cloned()) && region.as_ref() == Ok(expected) { Outcome::Equal } else { Outcome::Differs("the whole-ring rings") }
}

pub fn compare(a: &MultiPolygon, b: &MultiPolygon, op: BoolOp, log2: u32, expansion: u32) -> Outcome {
    let mut index = CellIndex::build(a, CellSize::new(log2).unwrap(), &limits()).unwrap();
    apply_and_compare(&mut index, b, op, expansion, &whole(a, b, op))
}

/// One case of the list: a region, an edit and the operation.
pub struct Case {
    pub group: &'static str,
    pub name: String,
    pub a: MultiPolygon,
    pub b: MultiPolygon,
    pub op: BoolOp,
    pub log2: u32,
}

const UNION: BoolOp = BoolOp::Union;
const DIFF: BoolOp = BoolOp::Difference;

/// Shapes in units of a sixteenth of a cell, moved by an offset in quanta.
struct Draw {
    unit: i64,
    dx: i64,
    dy: i64,
}

impl Draw {
    fn at(&self, x: i64, y: i64) -> (i64, i64) {
        (x * self.unit + self.dx, y * self.unit + self.dy)
    }

    fn poly(&self, points: &[(i64, i64)]) -> MultiPolygon {
        let moved: Vec<(i64, i64)> = points.iter().map(|&(x, y)| self.at(x, y)).collect();
        region(&[ring(&moved)])
    }

    /// As `poly`, with each vertex moved by its own quanta after scaling.
    fn nudged(&self, points: &[(i64, i64, i64, i64)]) -> MultiPolygon {
        let moved: Vec<(i64, i64)> = points.iter().map(|&(x, y, nx, ny)| (self.at(x, y).0 + nx, self.at(x, y).1 + ny)).collect();
        region(&[ring(&moved)])
    }

    fn rect(&self, x0: i64, y0: i64, x1: i64, y1: i64) -> MultiPolygon {
        self.poly(&[(x0, y0), (x1, y0), (x1, y1), (x0, y1)])
    }

    /// A lozenge with slanted sides, so its crossings are off the grid.
    fn lozenge(&self, cx: i64, cy: i64, r: i64) -> MultiPolygon {
        self.poly(&[(cx - r, cy + 1), (cx - 1, cy - r), (cx + r, cy - 2), (cx + 2, cy + r)])
    }
}

fn both(a: &MultiPolygon, b: &MultiPolygon) -> MultiPolygon {
    whole(a, b, UNION)
}

fn less(a: &MultiPolygon, b: &MultiPolygon) -> MultiPolygon {
    whole(a, b, DIFF)
}

/// An entry of a corpus stack: its operation and its body's rings.
type Entry = (BoolOp, Vec<Vec<(i64, i64)>>);

/// The corpus stacks of brush, from the fixture: per stack its entries (adds or removes, a body).
fn corpus() -> Vec<(String, Vec<Entry>)> {
    let mut stacks: Vec<(String, Vec<Entry>)> = Vec::new();
    for line in include_str!("../../testdata/brush_corpus_stacks.txt").lines().filter(|l| !l.starts_with('#')) {
        let (kind, rest) = line.split_once(' ').unwrap();
        match kind {
            "stack" => stacks.push((rest.to_owned(), Vec::new())),
            "entry" => stacks.last_mut().unwrap().1.push((if rest == "add" { UNION } else { DIFF }, Vec::new())),
            "ring" => {
                let points = rest.split(' ').map(|p| p.split_once(',').unwrap()).map(|(x, y)| (x.parse().unwrap(), y.parse().unwrap())).collect();
                stacks.last_mut().unwrap().1.last_mut().unwrap().1.push(points);
            }
            other => panic!("unknown line {other}"),
        }
    }
    stacks
}

/// A random region for the torture: stars and rectangles on a coarse lattice (so vertices and
/// edges coincide and touch often), united and subtracted in turn.
fn tangle(rng: &mut Rng, span: i64, step: i64) -> MultiPolygon {
    let mut out = MultiPolygon::empty();
    for i in 0..rng.int(2, 7) {
        let snap = |v: i64| v / step * step;
        let shape = if rng.int(0, 3) == 0 {
            let (cx, cy) = (rng.int(-span, span), rng.int(-span, span));
            region(&[star(rng, cx, cy, span)])
        } else {
            let (x, y) = (snap(rng.int(-span, span)), snap(rng.int(-span, span)));
            let (w, h) = (snap(rng.int(step, span)).max(step), snap(rng.int(step, span)).max(step));
            region(&[ring(&[(x, y), (x + w, y), (x + w, y + h), (x, y + h)])])
        };
        out = whole(&out, &shape, if i % 3 == 2 { DIFF } else { UNION });
    }
    out
}

/// The plan's case list for cells of `2^log2` quanta, moved by `(dx, dy)` quanta.
pub fn cases(log2: u32, dx: i64, dy: i64) -> Vec<Case> {
    let side = 1i64 << log2;
    // Sixteenths of a cell: 16 units are a cell, so a coordinate that is a multiple of 16 is on a
    // cell line at offset 0.
    let d = Draw { unit: side / 16, dx, dy };
    let c = 16;
    let mut out: Vec<Case> = Vec::new();
    let mut add = |group: &'static str, name: &str, a: &MultiPolygon, b: &MultiPolygon, ops: &[BoolOp]| {
        for &op in ops {
            out.push(Case { group, name: format!("{name}, {op:?}"), a: a.clone(), b: b.clone(), op, log2 });
        }
    };
    let ud = [UNION, DIFF];

    // Containment with no boundary nearby.
    let land = d.rect(-20 * c, -20 * c, 20 * c, 20 * c);
    let lake = less(&land, &d.rect(-10 * c, -10 * c, 10 * c, 10 * c));
    add("containment", "a body inside land", &land, &d.lozenge(3 * c + 8, 3 * c + 8, 11), &ud);
    add("containment", "a wide body inside land", &land, &d.lozenge(c, -2 * c, 5 * c), &ud);
    add("containment", "a body inside a lake that a ring encloses", &lake, &d.lozenge(c + 3, c + 5, 20), &ud);
    add("containment", "a body far from an island", &d.rect(30 * c, 30 * c, 32 * c, 32 * c), &d.lozenge(0, 0, 12), &ud);
    add("containment", "a body on empty water", &MultiPolygon::empty(), &d.lozenge(0, 0, 12), &ud);

    // Holes and nesting to depth 4 and beyond: land, lake, island, lake, island, lake.
    let mut nest = MultiPolygon::empty();
    for (i, half) in [24, 20, 16, 12, 8, 4].into_iter().enumerate() {
        let square = d.rect(-half * c, -half * c, half * c, half * c);
        nest = if i % 2 == 0 { both(&nest, &square) } else { less(&nest, &square) };
    }
    add("nesting", "a bar across every ring", &nest, &d.poly(&[(-26 * c, 3), (2 * c, 9), (2 * c + 1, 17), (-26 * c - 1, 12)]), &ud);
    for (level, x) in [22, 18, 14, 10, 6, 2].into_iter().enumerate() {
        add("nesting", &format!("a body at depth {level}"), &nest, &d.lozenge(x * c, 5, 13), &ud);
        add("nesting", &format!("a body across the ring at depth {level}"), &nest, &d.lozenge(x * c + 2 * c, -7, 14), &ud);
    }

    // Long segments crossing many cells.
    let wide = d.rect(-60 * c, -60 * c, 60 * c, 60 * c);
    add("long segments", "a body on a long edge", &wide, &d.lozenge(7 * c + 5, -60 * c, 18), &ud);
    add("long segments", "a body on a long edge's corner", &wide, &d.lozenge(60 * c - 3, -60 * c + 2, 18), &ud);
    let sliver = d.poly(&[(-50 * c, 0), (50 * c, 3 * c), (50 * c, 3 * c + 9)]);
    add("long segments", "a body across a long sliver", &sliver, &d.lozenge(13 * c, 2 * c, 2 * c), &ud);
    add("long segments", "a body at a long sliver's tip", &sliver, &d.lozenge(-50 * c + 5, 3, 25), &ud);
    let spikes: Vec<(i64, i64)> = (0..12)
        .flat_map(|i| {
            let dirs = [(16, 0), (14, 8), (8, 14), (0, 16), (-8, 14), (-14, 8), (-16, 0), (-14, -8), (-8, -14), (0, -16), (8, -14), (14, -8)];
            let ((x, y), (nx, ny)) = (dirs[i], dirs[(i + 1) % 12]);
            [(x * 45, y * 45), ((x + nx) / 2, (y + ny) / 2)]
        })
        .collect();
    let burr = d.poly(&spikes);
    add("long segments", "a body at the hub of long spikes", &burr, &d.lozenge(1, -2, 2 * c), &ud);
    add("long segments", "a body across two long spikes", &burr, &d.lozenge(3 * c, c + 4, c + 3), &ud);
    let fan = both(&d.poly(&[(-70 * c, -c), (70 * c, 5), (70 * c, 12)]), &d.poly(&[(-70 * c, c), (70 * c, 30), (70 * c, 37)]));
    add("long segments", "a body between near-parallel long slivers", &fan, &d.lozenge(0, 0, c + 5), &ud);

    // Intersections on cell edges and corners.
    let block = d.rect(0, 0, 4 * c, 4 * c);
    add("cell edges", "a rectangle with corners on cell corners", &block, &d.rect(2 * c, 2 * c, 6 * c, 6 * c), &ud);
    add("cell edges", "a diamond whose vertices touch the edges", &block, &d.poly(&[(2 * c, 4 * c), (4 * c, 2 * c), (6 * c, 4 * c), (4 * c, 6 * c)]), &ud);
    add("cell edges", "a diamond crossing at cell corners", &block, &d.poly(&[(3 * c, 2 * c), (4 * c, c), (5 * c, 2 * c), (4 * c, 3 * c)]), &ud);
    add("cell edges", "a rectangle touching at a corner", &block, &d.rect(4 * c, 4 * c, 6 * c, 6 * c), &ud);
    add("cell edges", "a rectangle sharing part of an edge", &block, &d.rect(4 * c, c, 6 * c, 3 * c), &ud);
    add("cell edges", "a rectangle sharing a whole edge", &block, &d.rect(4 * c, 0, 6 * c, 4 * c), &ud);
    add("cell edges", "a triangle through a cell corner", &block, &d.poly(&[(3 * c, 3 * c), (5 * c, 5 * c), (3 * c, 5 * c)]), &ud);
    add("cell edges", "a body with a vertex on the region's vertex", &block, &d.poly(&[(4 * c, 4 * c), (7 * c, 3 * c), (5 * c, 6 * c)]), &ud);

    // Near-coincident edges within a quantum across a cell edge.
    let q = |x: i64, y: i64, nx: i64, ny: i64| (x, y, nx, ny);
    add(
        "near-coincident",
        "an edge one quantum outside",
        &block,
        &d.nudged(&[q(4 * c, c, 1, 0), q(6 * c, c, 0, 0), q(6 * c, 3 * c, 0, 0), q(4 * c, 3 * c, 1, 0)]),
        &ud,
    );
    add(
        "near-coincident",
        "an edge one quantum inside",
        &block,
        &d.nudged(&[q(4 * c, c, -1, 0), q(6 * c, c, 0, 0), q(6 * c, 3 * c, 0, 0), q(4 * c, 3 * c, -1, 0)]),
        &ud,
    );
    add(
        "near-coincident",
        "an edge crossing within a quantum",
        &block,
        &d.nudged(&[q(4 * c, c, -1, 0), q(6 * c, c, 0, 0), q(6 * c, 3 * c, 0, 0), q(4 * c, 3 * c, 1, 0)]),
        &ud,
    );
    add(
        "near-coincident",
        "an edge crossing along a cell edge",
        &block,
        &d.nudged(&[q(c, 4 * c, 0, -1), q(3 * c, 4 * c, 0, 1), q(3 * c, 6 * c, 0, 0), q(c, 6 * c, 0, 0)]),
        &ud,
    );
    add(
        "near-coincident",
        "a long edge crossing within a quantum",
        &wide,
        &d.nudged(&[q(-9 * c, -60 * c, 0, -1), q(9 * c, -60 * c, 0, 1), q(9 * c, -58 * c, 0, 0), q(-9 * c, -58 * c, 0, 0)]),
        &ud,
    );
    let slit = both(&block, &d.nudged(&[q(4 * c, 0, 1, 0), q(8 * c, 0, 0, 0), q(8 * c, 4 * c, 0, 0), q(4 * c, 4 * c, 1, 0)]));
    add("near-coincident", "a body across a channel one quantum wide", &slit, &d.lozenge(4 * c, 2 * c, 9), &ud);
    add(
        "near-coincident",
        "a body ending in a channel one quantum wide",
        &slit,
        &d.nudged(&[q(3 * c, c, 0, 0), q(4 * c, c, 0, 3), q(4 * c, 2 * c, 1, -3), q(3 * c, 2 * c, 0, 0)]),
        &ud,
    );

    // Topology changes.
    let isles = both(&d.rect(0, 0, 3 * c, 3 * c), &d.rect(5 * c, 0, 8 * c, 3 * c));
    add("topology", "a bridge between two islands", &isles, &d.poly(&[(2 * c, c + 7), (6 * c, c + 3), (6 * c, 2 * c - 5), (2 * c, 2 * c - 2)]), &[UNION]);
    let bar = d.rect(0, 0, 8 * c, 3 * c);
    add("topology", "a cut that splits an island", &bar, &d.poly(&[(3 * c + 8, -c), (4 * c + 8, -c), (4 * c + 11, 4 * c), (3 * c + 11, 4 * c)]), &[DIFF]);
    let inlet = less(&d.rect(0, 0, 8 * c, 6 * c), &d.rect(3 * c, -1, 5 * c, 4 * c));
    add("topology", "a bar that closes an inlet", &inlet, &d.poly(&[(2 * c, 9), (6 * c, 5), (6 * c, c + 8), (2 * c, c + 3)]), &[UNION]);
    let far = both(&d.rect(20 * c, 20 * c, 30 * c, 30 * c), &d.rect(c, c, 2 * c, 2 * c));
    add("topology", "a body that removes an island", &far, &d.lozenge(c + 8, c + 8, c + 9), &[DIFF]);
    add("topology", "a body that removes part of an island", &far, &d.lozenge(2 * c, 2 * c, 13), &[DIFF]);
    let holed = less(&less(&d.rect(-40 * c, 0, 40 * c, 3 * c), &d.rect(-38 * c, c, -36 * c, 2 * c)), &d.rect(36 * c, c, 38 * c, 2 * c));
    add("topology", "a cut that splits an island with far holes", &holed, &d.poly(&[(-8, -c), (8, -c), (11, 4 * c), (-5, 4 * c)]), &[DIFF]);
    let holed_isles = both(
        &less(&d.rect(-30 * c, 0, 3 * c, 3 * c), &d.rect(-28 * c, c, -26 * c, 2 * c)),
        &less(&d.rect(5 * c, 0, 40 * c, 3 * c), &d.rect(36 * c, c, 38 * c, 2 * c)),
    );
    add(
        "topology",
        "a bridge between islands with far holes",
        &holed_isles,
        &d.poly(&[(2 * c, c + 7), (6 * c, c + 3), (6 * c, 2 * c - 5), (2 * c, 2 * c - 2)]),
        &[UNION],
    );
    add("topology", "a body that opens a lake to the sea", &lake, &d.poly(&[(9 * c, -5), (21 * c, 3), (21 * c, c), (9 * c, c - 4)]), &[DIFF]);
    add("topology", "a body that fills a lake", &less(&land, &d.rect(c, c, 2 * c, 2 * c)), &d.lozenge(c + 8, c + 8, c + 9), &[UNION]);
    add("topology", "a body that covers the whole island", &d.rect(c, c, 3 * c, 2 * c), &d.lozenge(2 * c, c + 8, 4 * c), &ud);
    drop(add);

    // The corpus outlines of brush: each entry applied to the outline of the entries before it.
    for (name, entries) in corpus() {
        let mut outline = MultiPolygon::empty();
        for (i, (op, rings)) in entries.into_iter().enumerate() {
            let rings: Vec<Ring> = rings.iter().map(|r| ring(&r.iter().map(|&(x, y)| (x + dx, y + dy)).collect::<Vec<_>>())).collect();
            let body = region(&rings);
            // The corpus is drawn in map units of 1024 quanta; its cells here are 16 map units.
            out.push(Case { group: "corpus", name: format!("{name}, entry {}", i + 1), a: outline.clone(), b: body.clone(), op, log2: 14 });
            outline = whole(&outline, &body, op);
        }
    }
    out
}

/// The seeded torture: random tangles and random edits, cells from 16 to 1024 quanta.
pub fn torture(seed: u64, dx: i64, dy: i64) -> Case {
    let mut rng = Rng::new(seed);
    // Long edges get larger cells: an index stores a winding per cell of land.
    let log2 = if seed.is_multiple_of(3) { rng.int(9, 12) } else { rng.int(4, 11) } as u32;
    let step = 1 << rng.int(2, 8);
    let mut a = tangle(&mut rng, 3000, step);
    // Every third region also has long edges: spikes and slivers that cross hundreds of cells and
    // pass over each other's ends.
    if seed.is_multiple_of(3) {
        for _ in 0..rng.int(1, 5) {
            let (x, y) = (rng.int(-3000, 3000), rng.int(-3000, 3000));
            let (fx, fy) = (rng.int(-60_000, 60_000), rng.int(-60_000, 60_000));
            let long = if rng.int(0, 2) == 0 {
                region(&[star(&mut rng, x, y, 40_000)])
            } else {
                region(&[ring(&[(x, y), (x + fx, y + fy), (x + fx + rng.int(1, 40), y + fy + rng.int(1, 40))])])
            };
            a = whole(&a, &long, if rng.int(0, 4) == 0 { DIFF } else { UNION });
        }
    }
    let (cx, cy) = (rng.int(-3000, 3000), rng.int(-3000, 3000));
    let b = match rng.int(0, 4) {
        0 => region(&[star(&mut rng, cx, cy, 1500)]),
        1 => {
            let (w, h) = (rng.int(1, 40) * step, rng.int(1, 40) * step);
            let (x, y) = (cx / step * step, cy / step * step);
            region(&[ring(&[(x, y), (x + w, y), (x + w, y + h), (x, y + h)])])
        }
        2 => region(&[ring(&[(cx, cy), (cx + rng.int(500, 4000), cy + rng.int(-9, 9)), (cx + rng.int(500, 4000), cy + rng.int(10, 30))])]),
        _ => tangle(&mut rng, 800, step),
    };
    let shift = |m: &MultiPolygon| region(&m.rings().map(|r| ring(&r.points().iter().map(|p| (p.x + dx, p.y + dy)).collect::<Vec<_>>())).collect::<Vec<_>>());
    Case { group: "torture", name: format!("seed {seed}"), a: shift(&a), b: shift(&b), op: if rng.int(0, 2) == 0 { UNION } else { DIFF }, log2 }
}

/// The offsets of the gate, in quanta, for cells of `side`: 0, 1/3, 1/2 and 2/3 of a cell.
pub fn offsets(side: i64) -> [i64; 4] {
    [0, side / 3, side / 2, 2 * side / 3]
}

/// Seeds that found a fault in a run of 20,000, kept in every run: rings paired otherwise by the
/// engine at a vertex where the boundary touches itself (6809, 9756, 10950), a run through a vertex
/// outside the window where two rings touch (15921), and two edges within a quantum of each other
/// that the edit rounds onto each other, outer parts included (19524).
const FOUND: [u64; 5] = [6809, 9756, 10950, 15921, 19524];

/// The seeds of the torture at each offset (`FMC_P1B_O1_SEEDS` runs more).
fn torture_seeds() -> u64 {
    std::env::var("FMC_P1B_O1_SEEDS").ok().and_then(|s| s.parse().ok()).unwrap_or(150)
}

/// Every case of the gate at every offset, with its outcome at `expansion`.
fn run_gate(expansion: u32) -> Vec<(&'static str, String, (usize, usize), Outcome)> {
    let mut results = Vec::new();
    for ox in 0..4 {
        for oy in 0..4 {
            // The list is drawn for cells of 256 quanta; the corpus for cells of 16384.
            for case in cases(8, offsets(256)[ox], offsets(256)[oy])
                .into_iter()
                .chain((0..torture_seeds()).chain(FOUND.into_iter().filter(|&seed| seed >= torture_seeds())).map(|seed| torture(seed, 0, 0)))
            {
                let (dx, dy) = (offsets(1 << case.log2)[ox], offsets(1 << case.log2)[oy]);
                let case = match case.group {
                    "corpus" => cases(8, dx, dy).into_iter().find(|c| c.group == "corpus" && c.name == case.name).unwrap(),
                    "torture" => torture(case.name.trim_start_matches("seed ").parse().unwrap(), dx, dy),
                    _ => case,
                };
                let outcome = compare(&case.a, &case.b, case.op, case.log2, expansion);
                results.push((case.group, case.name, (ox, oy), outcome));
            }
        }
    }
    results
}

/// The gate's first requirement, as `cells::a_cell_restricted_boolean_equals_the_whole_ring_boolean`
/// runs it: at one ring of expansion the restricted boolean agrees with the whole-ring one on every
/// case of the list at every offset: the same rings, vertex for vertex, the same polygons, and an
/// index equal to one built from the whole-ring result, bit for bit, where the boundary touches
/// itself too.
pub fn assert_gate() {
    let results = run_gate(EXPANSION);
    if std::env::var_os("FMC_P1B_O1_REPORT").is_some() {
        for expansion in 0..=2 {
            let results = run_gate(expansion);
            let mut table: BTreeMap<&str, [usize; 5]> = BTreeMap::new();
            for (group, name, offset, outcome) in &results {
                let row = table.entry(group).or_default();
                row[0] += 1;
                match outcome {
                    Outcome::Equal => row[1] += 1,
                    Outcome::Differs(what) => {
                        row[3] += 1;
                        println!("expansion {expansion}: DIFFERS ({what}) {group}: {name} at offset {offset:?}");
                    }
                    Outcome::Refused(e) => {
                        row[4] += 1;
                        println!("expansion {expansion}: REFUSED ({e:?}) {group}: {name} at offset {offset:?}");
                    }
                }
            }
            for (group, [all, equal, _, differ, refused]) in table {
                println!("expansion {expansion} | {group} | cases {all} | equal {equal} | differ {differ} | refused {refused}");
            }
        }
    }
    let count = |outcome: Outcome| results.iter().filter(|r| r.3 == outcome).count();
    println!("gate at expansion {EXPANSION}: {} cases, {} equal", results.len(), count(Outcome::Equal));
    let failed: Vec<_> =
        results.iter().filter(|r| !r.3.agrees()).map(|(group, name, offset, outcome)| format!("{group}: {name} at {offset:?}: {outcome:?}")).collect();
    assert!(failed.is_empty(), "{} of {} cases do not agree:\n{}", failed.len(), results.len(), failed.join("\n"));
    // Every group and every offset took part.
    for group in ["containment", "nesting", "long segments", "cell edges", "near-coincident", "topology", "corpus", "torture"] {
        for offset in (0..4).flat_map(|x| (0..4).map(move |y| (x, y))) {
            assert!(results.iter().any(|r| r.0 == group && r.2 == offset), "{group} did not run at {offset:?}");
        }
    }
}

/// Edits one after another on the same index: what an edit leaves is a sound index for the next.
#[test]
fn a_sequence_of_edits_keeps_the_index_equal_to_a_fresh_one() {
    for seed in 0..40 {
        let mut rng = Rng::new(1000 + seed);
        let log2 = rng.int(5, 10) as u32;
        let mut a = tangle(&mut rng, 3000, 64);
        let mut index = CellIndex::build(&a, CellSize::new(log2).unwrap(), &limits()).unwrap();
        for step in 0..12 {
            let (cx, cy) = (rng.int(-3000, 3000), rng.int(-3000, 3000));
            let b = if step % 3 == 0 { tangle(&mut rng, 600, 64) } else { region(&[star(&mut rng, cx, cy, 1200)]) };
            let op = if rng.int(0, 2) == 0 { UNION } else { DIFF };
            a = whole(&a, &b, op);
            let outcome = apply_and_compare(&mut index, &b, op, EXPANSION, &a);
            assert!(outcome.agrees(), "seed {seed}, step {step}: {outcome:?}");
        }
    }
}

/// The index of a region gives the region back, and knows which cell corners are land without
/// any edge near them.
#[test]
fn the_index_gives_the_region_back_and_knows_land_by_its_corners() {
    let mut rng = Rng::new(77);
    for _ in 0..50 {
        let a = tangle(&mut rng, 3000, 32);
        let mut index = CellIndex::build(&a, CellSize::new(7).unwrap(), &limits()).unwrap();
        // The same region (its rings paired by the local rule where they touch), and a fixed point.
        let held = index.region(&limits()).unwrap();
        assert!(whole(&held, &a, BoolOp::Xor).is_empty());
        assert_eq!(CellIndex::build(&held, CellSize::new(7).unwrap(), &limits()).unwrap().region(&limits()).unwrap(), held);
        for _ in 0..40 {
            // A corner moved by (ε, ε²) is inside the unit square to its lower right.
            let cell = CellId { x: rng.int(-40, 40), y: rng.int(-40, 40) };
            let unit = region(&[ring(&[
                (cell.x * 128, cell.y * 128),
                (cell.x * 128 + 1, cell.y * 128),
                (cell.x * 128 + 1, cell.y * 128 + 1),
                (cell.x * 128, cell.y * 128 + 1),
            ])]);
            // The triangle below the diagonal of that square holds the moved corner.
            let wedge = region(&[ring(&[(cell.x * 128, cell.y * 128), (cell.x * 128 + 2, cell.y * 128), (cell.x * 128 + 2, cell.y * 128 + 1)])]);
            let (in_unit, in_wedge) =
                (!whole(&a, &unit, BoolOp::Intersection).is_empty(), whole(&a, &wedge, BoolOp::Intersection).twice_area() == wedge.twice_area());
            let land = index.corner_winding(cell) != 0;
            assert!(!land || in_unit, "{cell:?} is land by its corner but the region is not there");
            assert!(land || !in_wedge, "{cell:?} is not land by its corner but the region covers it");
        }
    }
}

/// Containment with no boundary nearby is decided from the index: an edit deep inside a very large
/// region, or far outside it, reads no edge at all, and apart from the lookups its work is the
/// same whatever the region. The lookups follow the sizes of the blocks of grid lines the region's
/// edges cross (the logarithm of the lines its longest edge crosses), never its vertices.
#[test]
fn containment_with_no_boundary_nearby_reads_no_edge() {
    let body = region(&[ring(&[(10, 20), (700, -40), (650, 900), (-30, 600)])]);
    let work_in = |a: &MultiPolygon, op: BoolOp| {
        let mut index = CellIndex::build(a, CellSize::new(8).unwrap(), &limits()).unwrap();
        let expected = whole(a, &body, op);
        let before = index.work();
        assert_eq!(apply_and_compare(&mut index, &body, op, EXPANSION, &expected), Outcome::Equal);
        let done = restricted_boolean(
            &mut CellIndex::build(a, CellSize::new(8).unwrap(), &limits()).unwrap(),
            &body,
            op,
            EXPANSION,
            &limits(),
            &BooleanBudget::default(),
        )
        .unwrap();
        assert_eq!(done.active_edges, 0, "an edge took part");
        // The window is the body's cells and one ring.
        assert_eq!(done.window, Some(CellSize::new(8).unwrap().cells_of(body.bounds().unwrap()).grown(EXPANSION)));
        assert_eq!(done.work, index.work().since(&before));
        done.work
    };
    // Land with a coast of 4 edges, and land of the same extent with a coast of 40,000.
    let plain = region(&[ring(&[(-100_000, -100_000), (100_000, -100_000), (100_000, 100_000), (-100_000, 100_000)])]);
    let mut jagged: Vec<(i64, i64)> = Vec::new();
    for i in 0..10_000 {
        let t = -100_000 + i * 20;
        jagged.push((t, -100_000 - (i % 2) * 7));
    }
    for i in 0..10_000 {
        jagged.push((100_000 + (i % 2) * 7, -100_000 + i * 20));
    }
    for i in 0..10_000 {
        jagged.push((100_000 - i * 20, 100_000 + (i % 2) * 7));
    }
    for i in 0..10_000 {
        jagged.push((-100_000 - (i % 2) * 7, 100_000 - i * 20));
    }
    let jagged = region(&[ring(&jagged)]);
    assert!(jagged.rings().map(|r| r.points().len()).sum::<usize>() > 30_000);
    for op in [UNION, DIFF] {
        let (few, many) = (work_in(&plain, op), work_in(&jagged, op));
        assert_eq!(Work { lookups: 0, ..few }, Work { lookups: 0, ..many }, "{op:?}: the work depends on the coast");
        // The lookups follow the block sizes in use, not the 40,000 edges.
        assert!(many.lookups < 200 && few.lookups < 200, "{op:?}: {} and {} lookups", many.lookups, few.lookups);
        assert_eq!(few.clipping, 0);
    }
    // The removal made a lake by the index alone; the union changed nothing.
    assert_eq!(whole(&jagged, &body, DIFF).polygons()[0].holes().len(), 1);
    assert_eq!(whole(&jagged, &body, UNION), jagged);
}

/// What the restricted path refuses, each with the index left as it was.
#[test]
fn what_the_restricted_path_refuses() {
    let a = region(&[ring(&[(0, 0), (5000, 0), (5000, 5000), (0, 5000)])]);
    let b = region(&[ring(&[(4000, 4000), (6000, 4100), (5900, 6000)])]);
    let mut index = CellIndex::build(&a, CellSize::new(8).unwrap(), &limits()).unwrap();
    let before = index.contents();
    let budget = BooleanBudget::default();
    let refused = |index: &mut CellIndex, b: &MultiPolygon, op, expansion, budget: &BooleanBudget| {
        restricted_boolean(index, b, op, expansion, &limits(), budget).unwrap_err()
    };
    assert_eq!(refused(&mut index, &b, BoolOp::Intersection, 1, &budget), GeomError::Restricted(RestrictedRefusal::Operation));
    assert_eq!(refused(&mut index, &b, UNION, 3, &budget), GeomError::Restricted(RestrictedRefusal::Expansion { rings: 3 }));
    let small = BooleanBudget { max_vertices: 2, ..budget };
    assert_eq!(refused(&mut index, &b, UNION, 1, &small), GeomError::TooManyVertices { cap: 2 });
    // The budget counts the edges that take part, with the closing ones.
    let small = BooleanBudget { max_vertices: 5, ..budget };
    assert_eq!(refused(&mut index, &b, UNION, 1, &small), GeomError::TooManyVertices { cap: 5 });
    let small = BooleanBudget { max_segment_pairs: 3, ..budget };
    assert_eq!(refused(&mut index, &b, UNION, 1, &small), GeomError::TooComplex { cap: 3 });
    // An edit outside the map.
    let wide = Limits::default().with_max_extent_mu(fantasymapcraft_base::limits::MAX_EXTENT_MU_CEILING).unwrap();
    let m = wide.max_extent_quanta();
    let outside = MultiPolygon::from_loops(&[[pt(m - 10, 0), pt(m, 0), pt(m, 10)]], &wide, &budget).unwrap();
    assert!(matches!(refused(&mut index, &outside, UNION, 1, &budget), GeomError::OutsideExtent(_)));
    // At the widest map's edge the frame would pass the engine's range.
    let mut edge = CellIndex::build(&outside, CellSize::new(10).unwrap(), &wide).unwrap();
    assert!(matches!(restricted_boolean(&mut edge, &outside, UNION, 2, &wide, &budget), Err(GeomError::OutsideKernel { .. })));
    // Cells of one quantum under a shape millions of quanta across are indexed (a long edge is in
    // at most two blocks of grid lines of each size), but an edit over more cells than a window may
    // have is refused.
    let sliver = region(&[ring(&[(0, 0), (20_000_000, 3), (20_000_000, 9)])]);
    let mut fine = CellIndex::build(&sliver, CellSize::new(0).unwrap(), &limits()).unwrap();
    assert_eq!(refused(&mut fine, &b, UNION, 1, &budget), GeomError::TooManyCells { cap: fantasymapcraft_geom::MAX_WINDOW_CELLS as usize });
    let dot = region(&[ring(&[(9_000_000, 0), (9_000_040, 1), (9_000_020, 30)])]);
    assert_eq!(apply_and_compare(&mut fine, &dot, UNION, 1, &whole(&sliver, &dot, UNION)), Outcome::Equal);
    // A window that thousands of edges cross: closing them takes more checks than the budget has
    // pairs, and it is refused before the checks are made. Fewer strips are computed.
    let strips = |width: i64, pitch: i64| {
        region(&(0..4000).map(|i| ring(&[(i * pitch, -5000), (i * pitch + width, -5000), (i * pitch + width, 5000), (i * pitch, 5000)])).collect::<Vec<_>>())
    };
    let across = region(&[ring(&[(5700, 10), (6000, -290), (6300, -5), (6010, 300)])]);
    let dense = strips(1, 2);
    let mut crowded = CellIndex::build(&dense, CellSize::new(8).unwrap(), &limits()).unwrap();
    let held = crowded.contents();
    assert_eq!(refused(&mut crowded, &across, UNION, 1, &budget), GeomError::TooComplex { cap: budget.max_segment_pairs });
    assert_eq!(crowded.contents(), held);
    let sparse = strips(3, 16);
    assert_eq!(compare(&sparse, &across, DIFF, 8, 1), Outcome::Equal);
    assert_eq!(index.contents(), before);
    assert_eq!(index.region(&limits()).unwrap(), a);
    // An empty edit changes nothing and reads nothing.
    let done = restricted_boolean(&mut index, &MultiPolygon::empty(), UNION, 1, &limits(), &budget).unwrap();
    assert_eq!((done.window, done.work.total()), (None, 0));
}

/// Issue #243: the vertex (100, 50) map units lies less than a quantum beside the long edge from
/// (150, 150) of its own ring, and a body cuts that edge far below it. The cut's rounding turns the
/// kept piece of the edge by a hair, past the vertex, and the whole-ring boolean splits the land
/// there, far outside the cells of the edit. The restricted path does not give back the old edge
/// there: it refuses, with the index as it was. Moved half a cell up, the vertex lies outside the
/// window, in the piece's sliver. Moved a third of a cell up, it lies just outside the window and
/// its edges take part: the engine splits the piece there too, and the part from the vertex lies
/// along the cut edge from no end of it (review of #243, P3-2: the unmatched piece is refused as
/// reaching, before the splice). With no such vertex (the same cut on the land before the notch),
/// the restricted path gives the whole-ring result.
#[test]
fn a_kept_piece_turned_past_a_vertex_outside_the_cells_is_refused() {
    let unit = 1024;
    for up in [(1 << 16) / 3, 1 << 15] {
        let tri = |p: [(i64, i64); 3]| region(&[ring(&p.map(|(x, y)| (x * unit, y * unit + up)))]);
        let land = whole(&tri([(-150, 50), (0, 100), (50, -100)]), &tri([(0, -150), (0, 0), (150, 150)]), UNION);
        let notched = whole(&land, &tri([(-100, 0), (50, 50), (100, 50)]), DIFF);
        let body = region(&[ring(&[(30_000, -60_000 + up), (110_000, -60_000 + up), (110_000, -50_000 + up), (30_000, -50_000 + up)])]);
        let after = whole(&notched, &body, UNION);
        assert!(after.polygons().len() > notched.polygons().len(), "{up}: the whole-ring boolean splits the land at the far vertex");
        let mut index = CellIndex::build(&notched, CellSize::new(16).unwrap(), &limits()).unwrap();
        let held = index.contents();
        let refused = restricted_boolean(&mut index, &body, UNION, EXPANSION, &limits(), &BooleanBudget::default());
        assert_eq!(refused.map(|_| ()), Err(GeomError::Restricted(RestrictedRefusal::Reach)), "{up}");
        assert_eq!(index.contents(), held, "{up}: the index as it was");
        assert_eq!(compare(&land, &body, UNION, 16, EXPANSION), Outcome::Equal, "{up}");
    }
}

/// Review of #243, P2-1 and P3-1: the rows of cells a turned kept piece's sliver spans are counted
/// before any is made or read, and the slivers of one edit share one cap. In cells of one quantum,
/// a small edit near the end of an edge 900 million quanta long turns its kept piece, whose sliver
/// spans hundreds of millions of rows: refused at once ([`GeomError::TooManyCells`]), with the
/// index as it was. And an edit that cuts the tip off a spike turns two pieces, each spanning fewer
/// rows than the cap but more than it together: refused too, before either sliver is read, where
/// with the cap per piece it was read through.
#[test]
fn the_rows_of_turned_pieces_are_capped_before_they_are_read() {
    let budget = BooleanBudget::default();
    let too_many = GeomError::TooManyCells { cap: fantasymapcraft_geom::MAX_WINDOW_CELLS as usize };
    let long = region(&[ring(&[(-900_000_000, -900_000_007), (1000, 3), (1000, 5000)])]);
    let mut index = CellIndex::build(&long, CellSize::new(0).unwrap(), &limits()).unwrap();
    let held = index.contents();
    let bite = region(&[ring(&[(400, -600), (464, -600), (464, -536), (400, -536)])]);
    assert_eq!(restricted_boolean(&mut index, &bite, DIFF, EXPANSION, &limits(), &budget).map(|_| ()), Err(too_many));
    assert_eq!(index.contents(), held, "the index as it was");
    let spike = region(&[ring(&[(-150_000, -150_031), (1000, 1000), (-150_013, -149_000)])]);
    let tip = region(&[ring(&[(900, 900), (1100, 900), (1100, 1100), (900, 1100)])]);
    let mut index = CellIndex::build(&spike, CellSize::new(0).unwrap(), &limits()).unwrap();
    let before = index.work();
    assert_eq!(restricted_boolean(&mut index, &tip, DIFF, EXPANSION, &limits(), &budget).map(|_| ()), Err(too_many));
    // Counted together before any sliver's row is read: the lookups are the window's (a few
    // hundred rows of cells), not a sliver's 150,000 (verify of #243).
    let read = index.work().since(&before).lookups;
    assert!(read < 10_000, "{read} lookups before the refusal");
    // In larger cells the same edits are computed, and agree with the whole-ring boolean.
    assert_eq!(compare(&spike, &tip, DIFF, 8, EXPANSION), Outcome::Equal);
    assert_eq!(compare(&long, &bite, DIFF, 16, EXPANSION), Outcome::Equal);
}

/// The gate's finding, fixed by P1b-O1b. Where a region's boundary touches itself, the boolean
/// engine pairs the edges by the contour it traces first (an outer ring keeps the land on each side
/// together, a hole keeps the water together), which depends on the whole region: here a channel
/// opened into one of two lakes that touch made the whole-ring path pass the touching vertex
/// otherwise, 28 cells from the edit. With one local pairing rule in `boolean` and the index, the
/// vertex is passed the same way before and after the edit by both paths, and the restricted
/// result is the whole-ring one bit for bit.
#[test]
fn an_edit_never_re_pairs_a_far_touching_vertex() {
    let d = Draw { unit: 16, dx: 0, dy: 0 };
    let c = 16;
    let (west, east) = (d.poly(&[(10 * c, 40 * c), (40 * c, 50 * c), (10 * c, 60 * c)]), d.poly(&[(70 * c, 40 * c), (70 * c, 60 * c), (40 * c, 50 * c)]));
    let a = less(&less(&d.rect(0, 0, 100 * c, 100 * c), &west), &east);
    let channel = d.poly(&[(-5 * c, 48 * c), (12 * c, 49 * c), (12 * c, 52 * c), (-5 * c, 51 * c)]);
    let touch = pt(40 * c * 16, 50 * c * 16);
    // The vertices before and after each pass of the touching vertex.
    let passes = |rings: Vec<Vec<fantasymapcraft_geom::GridPoint>>| {
        let mut found = Vec::new();
        for r in rings {
            for i in (0..r.len()).filter(|&i| r[i] == touch) {
                found.push((r[(i + r.len() - 1) % r.len()], r[(i + 1) % r.len()]));
            }
        }
        found.sort();
        found
    };
    let of = |m: &MultiPolygon| passes(m.rings().map(|r| r.points().to_vec()).collect());
    let after = whole(&a, &channel, DIFF);
    assert!(touch.x - channel.bounds().unwrap().max().x >= 28 * 256);
    // The lakes touch: one ring passes the vertex twice, before the edit and after it, when the
    // channel has made that ring part of the coast.
    assert_eq!(of(&a).len(), 2);
    assert_eq!(of(&a), of(&after));
    assert!(after.rings().count() < a.rings().count());
    // The index pairs by the same rule, the edit does not read the vertex, and the result is the
    // whole-ring one.
    let mut index = CellIndex::build(&a, CellSize::new(8).unwrap(), &limits()).unwrap();
    assert_eq!(passes(index.rings()), of(&a));
    assert_eq!(apply_and_compare(&mut index, &channel, DIFF, EXPANSION, &after), Outcome::Equal);
    assert_eq!(passes(index.rings()), of(&after));
}

/// An edit that crosses a long edge moves the edge along its whole length (its new end is a
/// rounded crossing), so a cell corner far from the edit can change sides of it. The index once
/// kept the old winding there. Here a sliver 100 cells long is crossed 63 cells from its tip.
#[test]
fn a_long_edge_moved_by_an_edit_keeps_far_corner_windings_right() {
    for (dx, dy) in [(0, 128), (85, 128), (128, 170), (170, 0)] {
        let case = cases(8, dx, dy).into_iter().find(|c| c.name == "a body across a long sliver, Union").unwrap();
        let expected = whole(&case.a, &case.b, case.op);
        let mut index = CellIndex::build(&case.a, CellSize::new(8).unwrap(), &limits()).unwrap();
        assert_eq!(apply_and_compare(&mut index, &case.b, case.op, EXPANSION, &expected), Outcome::Equal, "offset ({dx}, {dy})");
        // Every cell corner along the sliver is land or not as the result says, far ones too.
        let (lo, hi) = (expected.bounds().unwrap().min(), expected.bounds().unwrap().max());
        for x in (lo.x >> 8) - 1..=(hi.x >> 8) + 1 {
            for y in (lo.y >> 8) - 1..=(hi.y >> 8) + 1 {
                let wedge = region(&[ring(&[(x * 256, y * 256), (x * 256 + 2, y * 256), (x * 256 + 2, y * 256 + 1)])]);
                let unit = region(&[ring(&[(x * 256, y * 256), (x * 256 + 1, y * 256), (x * 256 + 1, y * 256 + 1), (x * 256, y * 256 + 1)])]);
                let land = index.corner_winding(CellId { x, y }) != 0;
                assert!(!land || !whole(&expected, &unit, BoolOp::Intersection).is_empty(), "({x}, {y}) is land by its corner only");
                assert!(
                    land || whole(&expected, &wedge, BoolOp::Intersection).twice_area() != wedge.twice_area(),
                    "({x}, {y}) is covered but not land by its corner"
                );
            }
        }
    }
}

/// A corner far outside the region is not land, and asking for it does not overflow: cells of
/// `2^62` quanta and a corner at `y = (2^63 − 1) · 2^62` once overflowed the edge tests' `i128`
/// arithmetic (Codex's verify of fix round 2). The other public lookups take no coordinates.
#[test]
fn a_corner_far_outside_the_region_is_not_land() {
    let square = region(&[ring(&[(-100, -100), (100, -100), (100, 100), (-100, 100)])]);
    let mut index = CellIndex::build(&square, CellSize::new(62).unwrap(), &limits()).unwrap();
    for cell in [CellId { x: 0, y: i64::MAX }, CellId { x: 0, y: i64::MIN }, CellId { x: i64::MAX, y: 0 }, CellId { x: i64::MIN, y: i64::MIN }] {
        assert_eq!(index.corner_winding(cell), 0, "{cell:?}");
    }
    // The corner at the origin is inside: the same index answers it.
    assert_ne!(index.corner_winding(CellId { x: 0, y: 0 }), 0);
}
