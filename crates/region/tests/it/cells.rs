//! The stack rule in the cells a body touches (plan P1b-O4b): E2 (a cell-restricted edit equals
//! the whole-ring edit bit for bit, owners included, at every grid offset of §3.3's gate), E3 (a
//! hundred edits of one stroke equal one edit outside its body), and the work of an edit against
//! the coast's size (§5 "Locality of work", E14's relational check).

use fantasymapcraft_base::{Limits, Mu, ObjectId};
use fantasymapcraft_brush::{BodyBudget, ribbon_body};
use fantasymapcraft_brush_model::outline::OutlineCells;
use fantasymapcraft_brush_model::{Device, Mode, Outline};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, CellIndex, GridPoint, GridRect, MultiPolygon, boolean};
use fantasymapcraft_region::{Applied, CellWork, RegionBudget, region_cells, stack_apply, stack_apply_in};

use crate::ownership::corner_cases;
use crate::ownership::oracle::Kind;
use crate::{Q, knots, land_rough, ribbon};

fn id(n: u64) -> ObjectId {
    ObjectId::from_raw(n).unwrap()
}

/// The side of a region index's cell, in quanta.
const CELL: i64 = 1 << fantasymapcraft_region::CELL_LOG2;

fn poly(points: &[(i64, i64)]) -> MultiPolygon {
    let ring: Vec<GridPoint> = points.iter().map(|&(x, y)| GridPoint::new(x, y)).collect();
    MultiPolygon::from_loops(&[ring], &Limits::default(), &BooleanBudget::default()).unwrap()
}

fn rect(x0: i64, y0: i64, x1: i64, y1: i64) -> MultiPolygon {
    poly(&[(x0, y0), (x1, y0), (x1, y1), (x0, y1)])
}

/// The body of a Land-rough stroke through `points` (quanta).
fn stroke(points: &[(i64, i64)], pressure: u16) -> MultiPolygon {
    let recipe = land_rough();
    ribbon_body(&ribbon(knots(points, |_| pressure), 1.0, Device::Pen), &recipe, Mu(0.0), None, &Limits::default(), &BodyBudget::of(&recipe.budget)).unwrap()
}

/// `m` moved by `(dx, dy)` quanta.
pub(crate) fn shifted(m: &MultiPolygon, dx: i64, dy: i64) -> MultiPolygon {
    let loops: Vec<Vec<GridPoint>> = m.rings().map(|r| r.points().iter().map(|p| GridPoint::new(p.x + dx, p.y + dy)).collect()).collect();
    MultiPolygon::from_loops(&loops, &Limits::default(), &BooleanBudget::default()).unwrap()
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let z = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn range(&mut self, lo: i64, hi: i64) -> i64 {
        lo + (self.next() % (hi - lo) as u64) as i64
    }
}

/// A seeded stack across a few cells: rectangles (some on a shared grid, so boundaries coincide),
/// triangles and land strokes, adding and removing; lakes, islands and channels come of them.
fn random_stack(seed: u64, entries: usize, span: i64) -> Vec<(MultiPolygon, Mode)> {
    let mut rng = Rng(seed);
    let mut out = Vec::new();
    for _ in 0..entries {
        let snap = rng.next().is_multiple_of(2);
        let point = |rng: &mut Rng| {
            let (x, y) = (rng.range(-span, span), rng.range(-span, span));
            if snap { (x / (16 * Q) * 16 * Q, y / (16 * Q) * 16 * Q) } else { (x, y) }
        };
        let body = match rng.next() % 4 {
            0 => {
                let (x, y) = point(&mut rng);
                rect(x, y, x + 16 * Q * rng.range(1, 6), y + 16 * Q * rng.range(1, 6))
            }
            1 => poly(&[point(&mut rng), point(&mut rng), point(&mut rng)]),
            _ => stroke(&[point(&mut rng), point(&mut rng), point(&mut rng)], [20_000, 50_000, 65_000][(rng.next() % 3) as usize]),
        };
        out.push((body, if rng.next().is_multiple_of(3) { Mode::Remove } else { Mode::Add }));
    }
    out
}

/// What the comparison found, over every edit.
#[derive(Default, Debug)]
struct Tally {
    edits: usize,
    whole: usize,
    refused: usize,
    why: std::collections::BTreeMap<fantasymapcraft_region::Whole, usize>,
}

/// Applies `entries` one by one to an outline by the whole-ring path and to one held with its
/// carried index by the cell path, from `start`; every result must be equal bit for bit (the
/// outline, its serialized form, what changed and where), and the index equal to a fresh one.
fn compare(name: &str, start: &Outline, entries: &[(MultiPolygon, Mode)], tally: &mut Tally) -> (Outline, OutlineCells) {
    let limits = Limits::default();
    let budget = RegionBudget::default();
    let mut outline = start.clone();
    let mut cells = region_cells(&outline, &limits).unwrap();
    for (k, (body, mode)) in entries.iter().enumerate() {
        let owner = id(k as u64 + 100);
        let whole = stack_apply(&outline, body, *mode, owner, &limits, &budget);
        let cell = stack_apply_in(&mut cells, body, *mode, owner, &limits, &budget);
        tally.edits += 1;
        match (whole, cell) {
            (Ok(w), Ok((c, work))) => {
                tally.whole += work.whole as usize;
                if work.whole > 0 {
                    *tally.why.entry(work.why.unwrap()).or_default() += 1;
                }
                assert_applied_equal(&format!("{name}, entry {k}"), &w, &c);
                outline = w.outline;
            }
            (Err(a), Err(b)) => {
                tally.refused += 1;
                assert_eq!(a, b, "{name}, entry {k}: refused otherwise");
            }
            (w, c) => panic!("{name}, entry {k}: the whole-ring path gave {:?}, the cell path {:?}", w.map(|_| ()), c.map(|_| ())),
        }
        assert!(cells.outline() == &outline, "{name}, entry {k}: the index's outline");
    }
    let fresh = CellIndex::build(&outline.to_region(), cells.index().size(), &limits).unwrap();
    assert!(cells.index().contents() == fresh.contents(), "{name}: the carried index differs from a fresh one");
    (outline, cells)
}

/// Where two outlines first differ, in a few words.
fn difference(a: &Outline, b: &Outline) -> String {
    let (ra, rb) = (a.to_region(), b.to_region());
    if ra.polygons().len() != rb.polygons().len() || a.ring_count() != b.ring_count() {
        return format!("{} polygons and {} rings against {} and {}", ra.polygons().len(), a.ring_count(), rb.polygons().len(), b.ring_count());
    }
    for (k, (x, y)) in ra.rings().zip(rb.rings()).enumerate() {
        if x != y {
            return format!("ring {k}: {} vertices from {:?} against {} from {:?}", x.points().len(), x.points().first(), y.points().len(), y.points().first());
        }
    }
    for (k, (x, y)) in a.spans().zip(b.spans()).enumerate() {
        let (x, y): (Vec<_>, Vec<_>) = (x.collect(), y.collect());
        if x != y {
            let at = x.iter().zip(&y).position(|(p, q)| p != q).unwrap_or(x.len().min(y.len()));
            return format!("ring {k}: spans differ at {at}: {:?} against {:?}", x.get(at), y.get(at));
        }
    }
    "the same rings and spans; the polygons group them otherwise".to_owned()
}

fn assert_applied_equal(what: &str, whole: &Applied, cell: &Applied) {
    assert!(whole.outline == cell.outline, "{what}: the outlines differ: {}", difference(&whole.outline, &cell.outline));
    assert_eq!(serde_json::to_string(&whole.outline).unwrap(), serde_json::to_string(&cell.outline).unwrap(), "{what}: serialized form");
    assert_eq!(
        (whole.geometry_changed, whole.owners_changed, whole.dirty, whole.changed),
        (cell.geometry_changed, cell.owners_changed, cell.dirty, cell.changed),
        "{what}: what changed"
    );
}

/// The offsets of §3.3's gate for the index's cells: 0, ⅓, ½ and ⅔ of a cell.
fn offsets() -> [i64; 4] {
    [0, CELL / 3, CELL / 2, 2 * CELL / 3]
}

/// E2: on H4's corner cases and on seeded random stacks across a few cells (lakes, islands and
/// channels come of them), each at grid offsets 0, ⅓, ½ and ⅔ of a cell in x and y, every
/// edit by the cell path equals the whole-ring edit bit for bit, owners included, and the carried
/// index equals a fresh one; nearly every edit stays in its cells.
#[test]
fn a_cell_restricted_edit_equals_the_whole_ring_edit() {
    let mut tally = Tally::default();
    for (ox, &dx) in offsets().iter().enumerate() {
        for (oy, &dy) in offsets().iter().enumerate() {
            for (name, entries) in corner_cases() {
                let bodies: Vec<(MultiPolygon, Mode)> = entries
                    .iter()
                    .map(|e| match &e.kind {
                        Kind::Body { body, mode } => (shifted(body, dx, dy), *mode),
                    })
                    .collect();
                compare(&format!("{name} at ({ox}, {oy})"), &Outline::empty(), &bodies, &mut tally);
            }
            for seed in 0..6u64 {
                let stack = random_stack(seed + 17 * (ox * 4 + oy) as u64, 24, 3 * CELL);
                let bodies: Vec<(MultiPolygon, Mode)> = stack.iter().map(|(b, m)| (shifted(b, dx, dy), *m)).collect();
                compare(&format!("random {seed} at ({ox}, {oy})"), &Outline::empty(), &bodies, &mut tally);
            }
        }
    }
    println!("{tally:?}");
    assert!(tally.edits > 1500, "{tally:?}");
    assert!(tally.whole * 10 < tally.edits, "most edits stay in their cells: {tally:?}");
}

/// A seeded stack that puts a vertex less than a quantum beside a long edge, inside the land, and
/// cuts the edge far from it (#243): a land triangle with a long side, a lake whose tip is the
/// vertex, then a small body across that side, added or taken away, two cells or more along it.
pub(crate) fn beside_a_long_edge(seed: u64) -> Vec<(MultiPolygon, Mode)> {
    let mut rng = Rng(seed);
    loop {
        // The long side a → b, its slope off the grid, and the land on its left.
        let a = (rng.range(-300 * MU, -200 * MU), rng.range(-300 * MU, -200 * MU));
        let (dx, dy) = (rng.range(300 * MU, 500 * MU), rng.range(150 * MU, 450 * MU));
        let b = (a.0 + dx, a.1 + dy);
        let c = (a.0 + dx / 2 - dy, a.1 + dy / 2 + dx);
        let across = |p: (i64, i64)| i128::from(dx) * i128::from(p.1 - a.1) - i128::from(dy) * i128::from(p.0 - a.0);
        let length = (((dx * dx + dy * dy) as f64).sqrt()) as i128;
        // The vertex: the grid point nearest the side on the land's side, near a point from a fifth
        // to a half of its length (less than a quantum from it).
        let s = rng.range(200, 500);
        let (px, py) = (a.0 + dx * s / 1000, a.1 + dy * s / 1000);
        let near = (-2..=2).flat_map(|i| (-2..=2).map(move |j| (px + i, py + j))).filter(|&p| across(p) > 0 && across(p) < length);
        let Some(v) = near.min_by_key(|&p| across(p)) else { continue };
        // The lake opens into the land from the vertex: along the inward normal, a little to each side.
        let (nx, ny) = (-dy * 30 * MU / length as i64, dx * 30 * MU / length as i64);
        let (tx, ty) = (dx * 10 * MU / length as i64, dy * 10 * MU / length as i64);
        let lake = poly(&[v, (v.0 + nx + tx, v.1 + ny + ty), (v.0 + nx - tx, v.1 + ny - ty)]);
        // The body across the side, far along it from the vertex.
        let t = rng.range(750, 900);
        let (qx, qy) = (a.0 + dx * t / 1000, a.1 + dy * t / 1000);
        let (w, h) = (rng.range(4 * MU, 20 * MU), rng.range(4 * MU, 20 * MU));
        let body = rect(qx - w, qy - h, qx + w, qy + h);
        let mode = if rng.next().is_multiple_of(2) { Mode::Add } else { Mode::Remove };
        return vec![(poly(&[a, b, c]), Mode::Add), (lake, Mode::Remove), (body, mode)];
    }
}

/// E2 hunting #243: on seeded stacks that put a vertex less than a quantum beside a long edge and
/// cut the edge far from it ([`beside_a_long_edge`]), at every grid offset, the cell path equals
/// the whole-ring path bit for bit. Where the cut turns the kept piece of the edge past the vertex,
/// outside the cells the restricted boolean takes, the whole-ring boolean changes the boundary
/// there and the cell path goes through the whole outline ([`Whole::Refused`]); the sweep finds such
/// edits, and most edits stay in their cells.
///
/// [`Whole::Refused`]: fantasymapcraft_region::Whole::Refused
#[test]
fn a_kept_piece_turned_past_a_far_vertex_gives_the_whole_ring_edit() {
    let mut tally = Tally::default();
    for seed in 0..64u64 {
        let stack = beside_a_long_edge(0x243_0000 + seed);
        for (ox, &dx) in offsets().iter().enumerate() {
            for (oy, &dy) in offsets().iter().enumerate() {
                let bodies: Vec<(MultiPolygon, Mode)> = stack.iter().map(|(b, m)| (shifted(b, dx, dy), *m)).collect();
                compare(&format!("seed {seed} at ({ox}, {oy})"), &Outline::empty(), &bodies, &mut tally);
            }
        }
    }
    println!("{tally:?}");
    let refused = tally.why.get(&fantasymapcraft_region::Whole::Refused).copied().unwrap_or(0);
    assert!(refused >= 64, "the sweep found too few kept pieces turned past a vertex: {tally:?}");
    assert!(tally.whole * 4 < tally.edits, "most edits stay in their cells: {tally:?}");
}

/// Review of #167, P2-1: land whose ring passes its smallest point twice (a pinch at its lowest-left
/// vertex, from the review's probe), and a body that takes nothing from it: the cell path says
/// "no change" as the whole-ring path does (the same flags and the old outline), not a change that
/// gives back an equal outline. Points in quanta, each `y` less 65,536 (a cell corner).
#[test]
fn an_edit_that_changes_nothing_at_a_pinched_least_point_says_so() {
    let limits = Limits::default();
    let shift = |v: &[(i64, i64)]| v.iter().map(|&(x, y)| (x, y - 65_536)).collect::<Vec<_>>();
    let land = poly(&shift(&[
        (-8, -7),
        (-8, 5),
        (-7, 5),
        (-8, 6),
        (-6, 5),
        (-6, 0),
        (-5, 0),
        (-3, 7),
        (-2, 6),
        (-1, 7),
        (-1, 5),
        (-2, 5),
        (1, 2),
        (1, 5),
        (3, 5),
        (3, 9),
        (10, 9),
        (10, 1),
        (7, 1),
        (7, -1),
        (6, -7),
        (5, -5),
        (0, -1),
        (-1, -1),
        (-4, -3),
        (-4, -4),
        (-8, -7),
        (-7, -4),
        (-7, -3),
    ]));
    // Owned edge by edge, as the review's probe gave it (the stack would own it the same way).
    let mut segment = 0u32;
    let spans: Vec<Vec<fantasymapcraft_brush_model::OwnerSpan>> = land
        .rings()
        .map(|r| {
            r.points()
                .iter()
                .map(|&from| {
                    segment += 1;
                    let owner = fantasymapcraft_brush_model::Owner::Entry(id(1));
                    fantasymapcraft_brush_model::OwnerSpan {
                        from,
                        interval: fantasymapcraft_brush_model::OwnerInterval { owner, segment: segment - 1, t: [0.0, 1.0] },
                    }
                })
                .collect()
        })
        .collect();
    let outline = Outline::new(land, spans).unwrap();
    let body = poly(&shift(&[(7, -3), (13, -3), (13, -1), (7, -1)]));
    let whole = stack_apply(&outline, &body, Mode::Remove, id(2), &limits, &RegionBudget::default()).unwrap();
    assert!(!whole.is_change(), "the body takes nothing away");
    let mut cells = region_cells(&outline, &limits).unwrap();
    let (cell, work) = stack_apply_in(&mut cells, &body, Mode::Remove, id(2), &limits, &RegionBudget::default()).unwrap();
    assert_eq!(work.whole, 0, "{:?}", work.why);
    assert_applied_equal("a pinch at the least point", &whole, &cell);
}

/// A map unit, in quanta.
const MU: i64 = 1024;
/// The teeth of §5's fixed-footprint comb (`geom`'s locality workload): 4096 map units long, 128
/// thick, one every 256, a vertex every 8.
const PITCH: i64 = 256 * MU;
const STEPS: i64 = 512;
const STEP: i64 = 8 * MU;

fn jitter(tooth: i64, i: i64, salt: u64, amplitude: i64) -> i64 {
    let mut rng = Rng((tooth as u64) << 40 ^ (i as u64) << 8 ^ salt);
    rng.range(-amplitude, amplitude + 1)
}

/// A seeded comb coast of about `vertices` vertices whose teeth have jagged edges, with `lakes`
/// small square lakes along teeth 3 to 10, far from the work tests' windows. A vertex depends only
/// on its tooth and its place, so the first teeth (the windows and the lakes) are the same at every
/// size.
pub(crate) fn comb(vertices: i64, lakes: i64) -> MultiPolygon {
    let teeth = vertices / (2 * STEPS + 2);
    let mut points = Vec::new();
    for t in 0..teeth {
        for i in 0..=STEPS {
            points.push((i * STEP + jitter(t, i, 1, 2 * MU), t * PITCH + jitter(t, i, 2, 16 * MU)));
        }
        for i in (0..=STEPS).rev() {
            points.push((i * STEP + jitter(t, i, 3, 2 * MU), t * PITCH + PITCH / 2 + jitter(t, i, 4, 16 * MU)));
        }
    }
    points.extend([(-128 * MU, teeth * PITCH), (-128 * MU, -64 * MU)]);
    let land = poly(&points);
    let lakes: Vec<Vec<GridPoint>> = (0..lakes)
        .map(|k| {
            let (x, y) = (400 * MU + (k / 8) * 24 * MU, (3 + k % 8) * PITCH + 50 * MU);
            [(x, y), (x + 4 * MU, y), (x + 4 * MU, y + 4 * MU), (x, y + 4 * MU)].iter().map(|&(x, y)| GridPoint::new(x, y)).collect()
        })
        .collect();
    let lakes = MultiPolygon::from_loops(&lakes, &Limits::default(), &BooleanBudget::default()).unwrap();
    boolean(&land, &lakes, BoolOp::Difference, &Limits::default(), &BooleanBudget::default()).unwrap()
}

/// The body of a stroke of radius 24 map units through `path`: a Land-rough stroke's body.
fn window_stroke(path: &[(i64, i64)]) -> MultiPolygon {
    stroke(path, 50_000)
}

/// A seeded twelve-pointed star of radius up to `r` about `(cx, cy)`.
fn star(rng: &mut Rng, cx: i64, cy: i64, r: i64) -> MultiPolygon {
    const DIRS: [(i64, i64); 12] =
        [(1000, 0), (866, 500), (500, 866), (0, 1000), (-500, 866), (-866, 500), (-1000, 0), (-866, -500), (-500, -866), (0, -1000), (500, -866), (866, -500)];
    let points: Vec<(i64, i64)> = DIRS
        .iter()
        .map(|&(dx, dy)| {
            let k = rng.range(r / 4, r);
            (cx + dx * k / 1000, cy + dy * k / 1000)
        })
        .collect();
    poly(&points)
}

/// §5's fifty edits in an 8 × 8-cell window whose first cell is `window`, the same at every size:
/// forty land strokes (adds and removes), five larger polygons, and five that take back the edit
/// before them (the same body, the other mode).
pub(crate) fn window_edits(window: (i64, i64)) -> Vec<(MultiPolygon, Mode)> {
    let mut rng = Rng(0x51DE);
    let (x0, y0) = (window.0 * CELL, window.1 * CELL);
    let inside = |rng: &mut Rng, margin: i64| (rng.range(x0 + margin, x0 + 8 * CELL - margin), rng.range(y0 + margin, y0 + 8 * CELL - margin));
    let mut out: Vec<(MultiPolygon, Mode)> = Vec::new();
    for n in 0..50 {
        let mode = if rng.next().is_multiple_of(2) { Mode::Add } else { Mode::Remove };
        match n % 10 {
            8 => {
                let (cx, cy) = inside(&mut rng, 160 * MU);
                out.push((star(&mut rng, cx, cy, 150 * MU), mode));
            }
            9 => {
                let (body, was) = out[n - 2].clone();
                out.push((body, if was == Mode::Add { Mode::Remove } else { Mode::Add }));
            }
            _ => {
                let mut path = vec![inside(&mut rng, 100 * MU)];
                for _ in 0..rng.range(1, 4) {
                    let (x, y) = path[path.len() - 1];
                    let clamp = |v: i64, lo: i64| v.clamp(lo + 90 * MU, lo + 8 * CELL - 90 * MU);
                    path.push((clamp(x + rng.range(-150 * MU, 150 * MU), x0), clamp(y + rng.range(-150 * MU, 150 * MU), y0)));
                }
                out.push((window_stroke(&path), mode));
            }
        }
    }
    out
}

/// The work of each of the window's edits on a comb of about `vertices` vertices with `lakes`
/// lakes, applied one after another in the cells (each checked against the whole-ring path every
/// tenth edit), and the outline's trees' heights before them (its tree over rings, and the
/// tallest over a ring's chunks).
fn window_work(vertices: i64, lakes: i64, window: (i64, i64)) -> (Vec<CellWork>, (usize, usize)) {
    // With the outline's size: its vertices and rings.
    let limits = Limits::default();
    let land = comb(vertices, lakes);
    let mut outline = stack_apply(&Outline::empty(), &land, Mode::Add, id(1), &limits, &RegionBudget::default()).unwrap().outline;
    let mut cells = region_cells(&outline, &limits).unwrap();
    let size = (outline.vertex_count(), outline.ring_count());
    let mut out = Vec::new();
    for (n, (body, mode)) in window_edits(window).into_iter().enumerate() {
        let owner = id(n as u64 + 2);
        let (applied, work) = stack_apply_in(&mut cells, &body, mode, owner, &limits, &RegionBudget::default()).unwrap();
        if n % 10 == 0 {
            let whole = stack_apply(&outline, &body, mode, owner, &limits, &RegionBudget::default()).unwrap();
            assert_applied_equal(&format!("{vertices} vertices, edit {n}"), &whole, &applied);
        }
        outline = applied.outline;
        out.push(work);
    }
    (out, size)
}

pub(crate) fn median(mut values: Vec<u64>) -> u64 {
    values.sort_unstable();
    values[values.len() / 2]
}

/// What a counter that reads down the outline's trees may grow by per level more of them (D106):
/// a descent reads up to [`MAX_FANOUT`](fantasymapcraft_brush_model::outline::MAX_FANOUT) (12)
/// nodes of a level, and an edit descends at a few places (its old stretches, the seams of its
/// splice, both ends of a ring), so per doubling of the outline: the splice's tree reads 48, nodes
/// made 12, finding stretches 16, placing rings 16 (where the rings grew, times their levels again:
/// a binary search with a descent per probe, `O(log² R)`).
pub(crate) const PER_LEVEL: [(&str, u64); 4] = [("splice tree reads", 48), ("splice tree nodes made", 12), ("find nodes", 16), ("splice ring steps", 16)];

/// `⌈log₂ n⌉`, the levels a tree over `n` items has at most per halving.
pub(crate) fn levels(n: usize) -> u64 {
    u64::from(usize::BITS - n.saturating_sub(1).leading_zeros())
}

/// §5's *flat* for the counters of two runs of the same edits, `small` and `large` (with the
/// outlines' vertices and rings): per counter, the median of `large` at most 1.10 times that of
/// `small`, and every edit at most 1.25 times its value in `small` plus 64; and no edit through the
/// whole outline. D106: the counters that read down the outline's trees (O3/O4a, `O(log n)` deep)
/// are held to the same rules plus `c · (⌈log₂ n_large⌉ − ⌈log₂ n_small⌉)`, `c` from [`PER_LEVEL`]
/// and `n` the outline's vertices or rings, whichever grew by more levels (placing a ring, where the
/// rings grew, times the levels of the larger outline's rings: `O(log² R)`).
fn assert_flat(what: &str, (small, ns): &(Vec<CellWork>, (usize, usize)), (large, nl): &(Vec<CellWork>, (usize, usize))) {
    for (n, (s, l)) in small.iter().zip(large).enumerate() {
        assert_eq!((s.whole, l.whole), (0, 0), "{what}, edit {n}: through the whole outline ({:?}, {:?})", s.why, l.why);
    }
    let more = (levels(nl.0).saturating_sub(levels(ns.0))).max(levels(nl.1).saturating_sub(levels(ns.1)));
    for k in 0..CellWork::default().counters().len() {
        let (label, _) = CellWork::default().counters()[k];
        let (a, b): (Vec<u64>, Vec<u64>) = small.iter().zip(large).map(|(s, l)| (s.counters()[k].1, l.counters()[k].1)).unzip();
        let (ma, mb) = (median(a.clone()), median(b.clone()));
        let per_level = PER_LEVEL.iter().find(|(name, _)| *name == label).map_or(0, |(_, c)| *c);
        // Only on the lakes axis: where only the vertices grew, placing a ring has no more rings
        // to search (review of #167, N3).
        let ring_levels = if label == "splice ring steps" && nl.1 > ns.1 { levels(nl.1).max(1) } else { 1 };
        let allowance = per_level * more * ring_levels;
        if std::env::var_os("FMC_P1B_O4B_REPORT").is_some() {
            let needed = a.iter().zip(&b).map(|(&x, &y)| y.saturating_sub(x + x / 4 + 64)).max().unwrap_or(0).max(mb.saturating_sub(ma + ma / 10));
            println!(
                "{what}, {label}: median {ma} against {mb}; largest {} against {}; {more} levels more, allowed {allowance}, needed {needed}",
                a.iter().max().unwrap_or(&0),
                b.iter().max().unwrap_or(&0)
            );
        }
        assert!(mb * 100 <= ma * 110 + allowance * 100, "{what}, {label}: the median grew from {ma} to {mb} ({more} levels more)");
        for (n, (&x, &y)) in a.iter().zip(&b).enumerate() {
            assert!(y <= x + x / 4 + 64 + allowance, "{what}, {label}, edit {n}: {x} against {y} ({more} levels more)");
        }
    }
}

/// E14 and §5 "Locality of work", for the stack in the cells: the fifty edits of the fixed-footprint
/// workload, in a window on the comb's teeth and one across its spine, cost about the same on
/// coasts of about 15k, 60k and 250k vertices with 64 lakes in their polygon (§5's *flat*, counter
/// by counter, what is read down the trees as they grow higher); and on the 15k coast with 4, 64
/// and 1,024 lakes, each against the count 16 times smaller, the same (work that read the lakes
/// would grow sixteen times, #160's P2-1). None goes through the whole outline. No timings.
#[test]
fn work_per_edit_does_not_grow_with_coast_size() {
    for (name, window) in [("teeth", (60, -2)), ("spine", (-6, 1))] {
        let small = window_work(15_000, 64, window);
        for vertices in [60_000, 250_000] {
            assert_flat(&format!("{name}, {vertices} against 15k vertices"), &small, &window_work(vertices, 64, window));
        }
        let few = window_work(15_000, 4, window);
        assert_flat(&format!("{name}, 64 against 4 lakes"), &few, &small);
        assert_flat(&format!("{name}, 1,024 against 64 lakes"), &small, &window_work(15_000, 1024, window));
    }
}

/// A capsule body of radius `r` quanta along `path`: discs at its points and a band between each
/// two (no taper, so the bodies of a path's prefixes are nested).
fn capsules(path: &[(i64, i64)], r: i64) -> MultiPolygon {
    let limits = Limits::default();
    let mut loops: Vec<Vec<GridPoint>> = path
        .iter()
        .map(|&(x, y)| fantasymapcraft_geom::disc(GridPoint::new(x, y), Mu(r as f64 / Q as f64), Mu(0.25), 256, &limits).unwrap().points().to_vec())
        .collect();
    for w in path.windows(2) {
        let ((x0, y0), (x1, y1)) = (w[0], w[1]);
        let (dx, dy) = (x1 - x0, y1 - y0);
        let length = ((dx * dx + dy * dy) as f64).sqrt().max(1.0);
        let (nx, ny) = ((-(dy * r) as f64 / length) as i64, ((dx * r) as f64 / length) as i64);
        let mut band = vec![(x0 + nx, y0 + ny), (x0 - nx, y0 - ny), (x1 - nx, y1 - ny), (x1 + nx, y1 + ny)];
        let turn: i128 = band.iter().zip(band.iter().cycle().skip(1)).map(|(p, q)| i128::from(q.0) * i128::from(p.1) - i128::from(p.0) * i128::from(q.1)).sum();
        if turn < 0 {
            band.reverse();
        }
        loops.push(band.into_iter().map(|(x, y)| GridPoint::new(x, y)).collect());
    }
    MultiPolygon::from_loops(&loops, &limits, &BooleanBudget::default()).unwrap()
}

/// Every edge with its spans, as text, of those whose bounds do not meet `rect`.
fn outside(o: &Outline, rect: GridRect) -> Vec<String> {
    let mut out: Vec<String> = o
        .rings()
        .flat_map(|r| r.edge_spans().collect::<Vec<_>>())
        .filter(|(a, b, _)| !GridRect::new(*a, *b).intersects(&rect))
        .map(|e| format!("{e:?}"))
        .collect();
    out.sort();
    out
}

/// E3 (HP-01 rule 4): a stroke applied a hundred times as it grows (the body of each prefix of its
/// path, in the cells, each on the result of the one before) leaves the outline outside its final
/// body as one application of the whole stroke does, edge for edge and owners included, and no
/// more than 5 % more vertices; adding and taking away, across the comb's teeth and its spine.
#[test]
fn a_hundred_edits_of_one_stroke_equal_one_edit_outside_its_body() {
    let limits = Limits::default();
    let budget = RegionBudget::default();
    for (name, from, step) in [("teeth", (3800 * MU, -100 * MU), (3 * MU, 7 * MU)), ("spine", (-300 * MU, 100 * MU), (5 * MU, 2 * MU))] {
        let path: Vec<(i64, i64)> = (0..=100).map(|k| (from.0 + k * step.0, from.1 + k * step.1)).collect();
        for mode in [Mode::Add, Mode::Remove] {
            let land = comb(15_000, 8);
            let start = stack_apply(&Outline::empty(), &land, Mode::Add, id(1), &limits, &budget).unwrap().outline;
            let owner = id(2);
            let whole = capsules(&path, 24 * MU);
            let once = stack_apply(&start, &whole, mode, owner, &limits, &budget).unwrap().outline;
            let mut cells = region_cells(&start, &limits).unwrap();
            let mut many = start.clone();
            for k in 1..=100 {
                let (applied, work) = stack_apply_in(&mut cells, &capsules(&path[..=k], 24 * MU), mode, owner, &limits, &budget).unwrap();
                assert_eq!(work.whole, 0, "{name}, {mode:?}, edit {k}: through the whole outline ({:?})", work.why);
                many = applied.outline;
            }
            let bound =
                whole.bounds().map(|b| GridRect::new(GridPoint::new(b.min().x - 8, b.min().y - 8), GridPoint::new(b.max().x + 8, b.max().y + 8))).unwrap();
            let (a, b) = (outside(&many, bound), outside(&once, bound));
            assert!(a.len() > 100 && a == b, "{name}, {mode:?}: outside the body the hundred edits differ from one ({} edges against {})", a.len(), b.len());
            assert!(
                many.vertex_count() * 100 <= once.vertex_count() * 105,
                "{name}, {mode:?}: {} vertices after a hundred edits, {} after one",
                many.vertex_count(),
                once.vertex_count()
            );
        }
    }
}

/// E2 for the speculative frame: each frame of an open stroke across a coast, computed in the
/// cells of the committed outline (its index built once, every edit taken back after its frame),
/// is the whole-ring application of the frame's body to the committed outline, bit for bit; and a
/// stroke handed the index of an earlier version carries it instead of building it.
#[test]
fn a_speculative_frame_in_the_cells_equals_the_whole_ring_one() {
    use fantasymapcraft_brush::{Evaluator, IncrementalChain, Spine};
    use fantasymapcraft_brush_model::Overrides;
    use fantasymapcraft_region::Speculative;
    let (recipe, limits) = (land_rough(), Limits::default());
    let budget = BodyBudget::of(&recipe.budget);
    let evaluator = Evaluator::new(&recipe, 1.0, &Overrides::default(), Mu(0.0)).unwrap();
    let before = stack_apply(&Outline::empty(), &comb(15_000, 8), Mode::Add, id(1), &limits, &RegionBudget::default()).unwrap().outline;
    let committed =
        stack_apply(&before, &capsules(&[(3900 * MU, 100 * MU), (4000 * MU, 150 * MU)], 30 * MU), Mode::Remove, id(2), &limits, &RegionBudget::default())
            .unwrap()
            .outline;
    let earlier = region_cells(&before, &limits).unwrap();
    for handed in [false, true] {
        let mut speculative = Speculative::new(committed.clone(), id(9), Mode::Add, &recipe, &evaluator, &limits, budget).unwrap();
        if handed {
            speculative = speculative.with_cells(earlier.clone());
        }
        let spine = Spine::new(evaluator.tolerance(), budget.max_chain_vertices, &limits).unwrap();
        let mut chain = IncrementalChain::new(evaluator.clone(), spine);
        let points: Vec<(i64, i64)> = (0..40).map(|k| (3850 * MU + k * 8 * MU, 60 * MU + k * 5 * MU)).collect();
        let all = knots(&points, |_| 50_000);
        for (n, k) in all.chunks(2).enumerate() {
            chain.push(k, None).unwrap();
            let next: Vec<_> = all.get((n + 1) * 2).copied().into_iter().collect();
            let frame = speculative.frame(chain.stable_vertices(), &chain.tail(&next, None).unwrap()).unwrap();
            let whole = stack_apply(&committed, &frame.body, Mode::Add, id(9), &limits, &RegionBudget { boolean: budget.boolean }).unwrap();
            assert_applied_equal(&format!("handed {handed}, frame {n}"), &whole, &frame.applied);
            let work = speculative.last_work();
            assert_eq!((work.whole, work.carry.rebuilt), (0, 0), "handed {handed}, frame {n}: {:?}", work.why);
        }
    }
}

/// Review of #167, P3-1: rings nested around an edit (every one's box holds it) are each read when
/// the edit's stretches are found. That read is capped ([`fantasymapcraft_region::FIND_PER_EDGE`]
/// per stretch): a small bite out of the innermost of 16 to 1,024 nested square rings, 200 map
/// units apart, reads at most the cap, and past it goes through the whole outline (said so), with
/// the same result either way.
#[test]
fn finding_an_edit_inside_many_nested_rings_reads_at_most_its_cap() {
    use fantasymapcraft_region::{FIND_PER_EDGE, Whole};
    let limits = Limits::default();
    let mut crowded = 0;
    for rings in [16i64, 64, 256, 1024] {
        // Land, water, land, … from the outside in, as one region.
        let mut land = MultiPolygon::empty();
        for k in 0..rings {
            let h = (rings - k) * 200 * MU;
            let square = rect(-h, -h, h, h);
            let op = if k % 2 == 0 { BoolOp::Union } else { BoolOp::Difference };
            land = boolean(&land, &square, op, &limits, &BooleanBudget::default()).unwrap();
        }
        let outline = stack_apply(&Outline::empty(), &land, Mode::Add, id(1), &limits, &RegionBudget::default()).unwrap().outline;
        // A bite across the innermost ring's right side (x = 200 MU).
        let bite = rect(197 * MU, -2 * MU, 203 * MU, 3 * MU);
        let whole = stack_apply(&outline, &bite, Mode::Remove, id(2), &limits, &RegionBudget::default()).unwrap();
        let mut cells = region_cells(&outline, &limits).unwrap();
        let (cell, work) = stack_apply_in(&mut cells, &bite, Mode::Remove, id(2), &limits, &RegionBudget::default()).unwrap();
        assert_applied_equal(&format!("{rings} nested rings"), &whole, &cell);
        // One stretch changes (the bite across one side): its cap is twice the per-stretch one, and
        // the descent stops within a node of it (the run read after a local find is a few vertices).
        assert!(work.find.total() <= 2 * FIND_PER_EDGE + 64, "{rings} nested rings: {:?} read finding the stretch", work.find);
        if work.whole > 0 {
            assert_eq!(work.why, Some(Whole::Crowded), "{rings} nested rings");
            crowded += 1;
        } else {
            assert!(rings < 1024, "1,024 nested rings were all read");
        }
    }
    assert!(crowded > 0 && crowded < 4, "only the most nested go through the whole outline ({crowded} of 4)");
}

/// An outline as loaded: land with two holes that touch at a point, stored as two (the pairing
/// rule joins them), every edge owned by entry 1. In quanta, near the origin.
pub(crate) fn touching_holes() -> Outline {
    use fantasymapcraft_brush_model::{Owner, OwnerInterval, OwnerSpan};
    use fantasymapcraft_geom::{Polygon, Ring};
    let limits = Limits::default();
    let ring = |v: &[(i64, i64)]| Ring::new(v.iter().map(|&(x, y)| GridPoint::new(x, y)), &limits).unwrap();
    let outer = ring(&[(-5000, -5000), (15_000, -5000), (15_000, 5000), (-5000, 5000)]);
    let holes = [ring(&[(0, 0), (-3000, 0), (-3000, -1000)]), ring(&[(0, 0), (3000, -1000), (3000, 0)])];
    let region = MultiPolygon::new([Polygon::new(outer, holes)]);
    let mut segment = 0;
    let spans: Vec<Vec<OwnerSpan>> = region
        .rings()
        .map(|r| {
            r.edges()
                .map(|(a, _)| {
                    segment += 1;
                    OwnerSpan { from: a, interval: OwnerInterval { owner: Owner::Entry(id(1)), segment, t: [0.0, 1.0] } }
                })
                .collect()
        })
        .collect();
    Outline::new(region, spans).unwrap()
}

/// Codex's second review of #167, P2: an outline stored with two holes that touch at a point and
/// that `geom`'s pairing rule (O1b) would join (stored before it, or built so), and an edit far
/// from them. The whole-ring path re-pairs every ring and joins the holes; the cell path gives the
/// same, owners and flags included, and its carried index equals a fresh one of the result.
#[test]
fn an_outline_awaiting_the_pairing_rule_gives_what_the_whole_path_gives() {
    let limits = Limits::default();
    let stored = touching_holes();
    let far = rect(0, 200_000, 1000, 201_000);
    let budget = RegionBudget::default();
    let whole = stack_apply(&stored, &far, Mode::Add, id(2), &limits, &budget).unwrap();
    assert!(whole.outline.ring_count() < stored.ring_count() + 1, "the whole path joins the touching holes (and adds the far ring)");
    let mut cells = region_cells(&stored, &limits).unwrap();
    assert!(cells.awaits_pairing(), "the stored outline is not as the rule leaves it");
    let (cell, work) = stack_apply_in(&mut cells, &far, Mode::Add, id(2), &limits, &budget).unwrap();
    assert_eq!((work.whole, work.why), (1, Some(fantasymapcraft_region::Whole::Unpaired)), "through the whole outline, said so");
    assert_applied_equal("holes awaiting the pairing rule", &whole, &cell);
    assert!(cells.outline() == &whole.outline, "the index's outline");
    let fresh = CellIndex::build(&whole.outline.to_region(), cells.index().size(), &limits).unwrap();
    assert!(cells.index().contents() == fresh.contents(), "the carried index differs from a fresh one");
    // Paired by that edit: the next stays in its cells, with the same result as the whole path.
    assert!(!cells.awaits_pairing(), "the result is as the rule leaves it");
    let near = rect(5000, 3000, 7000, 7000);
    let whole_next = stack_apply(&whole.outline, &near, Mode::Remove, id(3), &limits, &budget).unwrap();
    let (cell_next, work) = stack_apply_in(&mut cells, &near, Mode::Remove, id(3), &limits, &budget).unwrap();
    assert_eq!(work.whole, 0, "{:?}", work.why);
    assert_applied_equal("the next edit", &whole_next, &cell_next);
}

/// Codex's verify of #167: an index carried back to an outline awaiting the pairing rule (an undo
/// to the loaded version, after an edit that paired it) awaits it again, so a far edit then gives
/// what the whole path gives: through the index kept for the object, and through one handed to a
/// speculative preview over the loaded version.
#[test]
fn an_index_carried_back_to_an_outline_awaiting_the_pairing_rule_awaits_it_again() {
    use fantasymapcraft_brush::{Evaluator, IncrementalChain, Spine};
    use fantasymapcraft_brush_model::Overrides;
    use fantasymapcraft_region::Speculative;
    let limits = Limits::default();
    let budget = RegionBudget::default();
    let loaded = touching_holes();
    // An edit pairs it; the index then describes the paired version.
    let paired_index = || {
        let mut cells = region_cells(&loaded, &limits).unwrap();
        stack_apply_in(&mut cells, &rect(0, 200_000, 1000, 201_000), Mode::Add, id(2), &limits, &budget).unwrap();
        assert!(!cells.awaits_pairing(), "paired by the edit");
        cells
    };
    // Undone: the kept index carried back to the loaded version, and a far edit.
    let mut cells = paired_index();
    cells.carry(&loaded).unwrap();
    assert!(cells.awaits_pairing(), "carried back to the loaded version");
    let other = rect(0, 300_000, 1000, 301_000);
    let whole = stack_apply(&loaded, &other, Mode::Add, id(3), &limits, &budget).unwrap();
    let (cell, _) = stack_apply_in(&mut cells, &other, Mode::Add, id(3), &limits, &budget).unwrap();
    assert_applied_equal("after the undo", &whole, &cell);
    // Handed to a preview over the loaded version: a stroke far from the holes.
    let recipe = land_rough();
    let body_budget = BodyBudget::of(&recipe.budget);
    let evaluator = Evaluator::new(&recipe, 1.0, &Overrides::default(), Mu(0.0)).unwrap();
    let mut speculative = Speculative::new(loaded.clone(), id(9), Mode::Add, &recipe, &evaluator, &limits, body_budget).unwrap().with_cells(paired_index());
    let spine = Spine::new(evaluator.tolerance(), body_budget.max_chain_vertices, &limits).unwrap();
    let mut chain = IncrementalChain::new(evaluator.clone(), spine);
    let points: Vec<(i64, i64)> = (0..12).map(|k| (400 * MU + k * 8 * MU, 400 * MU + k * 5 * MU)).collect();
    chain.push(&knots(&points, |_| 50_000), None).unwrap();
    let frame = speculative.frame(chain.stable_vertices(), &chain.tail(&[], None).unwrap()).unwrap();
    let whole = stack_apply(&loaded, &frame.body, Mode::Add, id(9), &limits, &RegionBudget { boolean: body_budget.boolean }).unwrap();
    assert_applied_equal("a preview with the index handed over", &whole, &frame.applied);
}

/// #402, F1 of #420: a capped commit whose splice is refused for what the step has left goes
/// through the whole outline, as before the splice was charged, with the result the whole ring
/// gives; only a replay's step refuses (`engine/memory`'s splice test). A square across a corner
/// of a [`staircase`] coast with four owner spans an edge, committed under rising caps: each is
/// refused for its memory, its need past the cap, or gives the whole ring's result, and some go
/// through the whole outline after the restricted boolean fit (the splice did not), before the
/// cap at which the step stays in the cells.
#[test]
fn a_capped_commit_whose_splice_does_not_fit_goes_through_the_whole_outline() {
    let steps = 1_000;
    let outline = staircase(steps, 4);
    let limits = Limits::default();
    let corner = (steps / 2) * STAIR * MU;
    let body = rect(corner - 4 * MU, corner - 20 * MU, corner + 20 * MU, corner + 4 * MU);
    let expected = stack_apply(&outline, &body, Mode::Add, id(2), &limits, &RegionBudget::default()).unwrap();
    let commit = |cap: u64| {
        let mut budget = RegionBudget::default();
        budget.boolean.max_bytes = cap;
        let mut cells = region_cells(&outline, &limits).unwrap();
        stack_apply_in(&mut cells, &body, Mode::Add, id(2), &limits, &budget)
    };
    let (applied, work) = commit(u64::MAX).unwrap();
    assert_eq!(work.whole, 0, "with no cap, the step stays in the cells: {:?}", work.why);
    assert_applied_equal("no cap", &expected, &applied);
    let (mut cap, mut fell_back, mut in_cells) = (1u64 << 16, 0, false);
    while cap < 1 << 32 {
        match commit(cap) {
            Ok((applied, work)) => {
                assert_applied_equal(&format!("capped at {cap}"), &expected, &applied);
                if work.whole == 0 {
                    in_cells = true;
                    break;
                }
                if work.why == Some(fantasymapcraft_region::Whole::Refused) {
                    fell_back += 1;
                }
            }
            Err(e) => assert!(
                matches!(e, fantasymapcraft_brush::BrushError::Geom(fantasymapcraft_geom::GeomError::TooMuchMemory { needed, .. }) if needed > cap),
                "at {cap}: {e:?}"
            ),
        }
        cap += cap / 16;
    }
    assert!(in_cells, "no cap kept the step in the cells");
    assert!(fell_back > 0, "no cap below the cells' took the commit through the whole outline");
}

/// The side of a [`staircase`]'s steps, in map units.
const STAIR: i64 = 16;

/// A coast whose ring climbs `steps` steps of [`STAIR`] map units and closes by two long edges,
/// `spans` owner spans on every edge.
fn staircase(steps: i64, spans: i64) -> Outline {
    use fantasymapcraft_brush_model::{Owner, OwnerInterval, OwnerSpan};
    let side = STAIR * MU;
    let mut ring = vec![GridPoint::new(0, 0)];
    for i in 0..steps {
        ring.extend([GridPoint::new((i + 1) * side, i * side), GridPoint::new((i + 1) * side, (i + 1) * side)]);
    }
    ring.extend([GridPoint::new(-64 * MU, steps * side), GridPoint::new(-64 * MU, -64 * MU)]);
    let region = MultiPolygon::from_loops(&[ring], &Limits::default(), &BooleanBudget::default()).unwrap();
    let lists = region
        .rings()
        .map(|r| {
            let points = r.points();
            let mut out = Vec::new();
            for (segment, (&a, &b)) in points.iter().zip(points.iter().cycle().skip(1)).enumerate() {
                for j in 0..spans {
                    let from = GridPoint::new(a.x + (b.x - a.x) * j / spans, a.y + (b.y - a.y) * j / spans);
                    let t = [j as f64 / spans as f64, (j + 1) as f64 / spans as f64];
                    out.push(OwnerSpan { from, interval: OwnerInterval { owner: Owner::Entry(id(1)), segment: u32::try_from(segment).unwrap(), t } });
                }
            }
            out
        })
        .collect();
    Outline::new(region, lists).unwrap()
}
