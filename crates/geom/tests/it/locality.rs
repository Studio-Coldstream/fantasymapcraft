//! Locality of work (plan P1b §5, "Locality of work"): the fixed-footprint workload. Coasts of
//! about 15k, 60k and 250k vertices are built around the same 8 × 8-cell window of identical
//! seeded geometry; fifty identical edits fall inside the window; the restricted path's visits
//! are counted per edit and must be *flat*. `FMC_P1B_O1_REPORT=1` prints the table that
//! plan/jobs/p1b-o1-gate.md reports.

use fantasymapcraft_base::{Limits, Mu};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, CellIndex, CellSize, MultiPolygon, Ring, Winding, Work, boolean, disc};

use crate::restricted::{EXPANSION, apply_and_compare};
use crate::{Rng, pt, region, star};

/// A map unit, in quanta.
const MU: i64 = 1024;
/// Cells of 64 map units.
const CELL_LOG2: u32 = 16;
const CELL: i64 = 1 << CELL_LOG2;
/// The teeth of the comb: 4096 map units long, 128 thick, one every 256, a vertex every 8.
const PITCH: i64 = 256 * MU;
const STEPS: i64 = 512;
const STEP: i64 = 8 * MU;
/// The window on the teeth, by its first cell: 8 × 8 cells holding the first tooth, the gap after
/// it and the second tooth.
const TEETH: (i64, i64) = (24, -2);
/// The window on the spine: 8 × 8 cells across the spine just below its fixed end, with the first
/// teeth's roots. The spine is one edge through the window, and grows with the coast.
const SPINE: (i64, i64) = (-6, 1);

fn jitter(tooth: i64, i: i64, salt: u64, amplitude: i64) -> i64 {
    Rng::new((tooth as u64) << 40 ^ (i as u64) << 8 ^ salt).int(-amplitude, amplitude + 1)
}

/// A seeded coast of about `vertices` vertices: a comb of land whose teeth have jagged edges. A
/// vertex depends only on its tooth and its place along it, so the first teeth, and with them the
/// window, are the same at every size; only how many teeth follow differs.
fn coast(vertices: i64) -> MultiPolygon {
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
    // The spine, one long edge from the last tooth back to the first.
    points.extend([(-128 * MU, teeth * PITCH), (-128 * MU, -64 * MU)]);
    region(&[crate::ring(&points)])
}

/// The body of a stroke of radius 24 map units through `path`: discs at its points and a band
/// between each two.
fn stroke(path: &[(i64, i64)]) -> MultiPolygon {
    let limits = Limits::default();
    let radius = 24 * MU;
    let mut parts: Vec<Ring> = path.iter().map(|&(x, y)| disc(pt(x, y), Mu(24.0), Mu(0.25), 256, &limits).unwrap()).collect();
    for w in path.windows(2) {
        let ((x0, y0), (x1, y1)) = (w[0], w[1]);
        let (dx, dy) = (x1 - x0, y1 - y0);
        let length = ((dx * dx + dy * dy) as f64).sqrt().max(1.0);
        let (nx, ny) = ((-(dy * radius) as f64 / length) as i64, ((dx * radius) as f64 / length) as i64);
        let band = [pt(x0 + nx, y0 + ny), pt(x1 + nx, y1 + ny), pt(x1 - nx, y1 - ny), pt(x0 - nx, y0 - ny)];
        parts.extend(Ring::new(band, &limits).ok().map(|r| r.with_winding(Winding::CounterClockwise)));
    }
    region(&parts)
}

/// The fifty edits, the same at every size: forty strokes of radius 24 map units and 100 to 300
/// long (adds and removes), five larger polygons (standing in for deep edits, which at this layer
/// are booleans on a larger body), and five edits that take back the stroke before them (standing
/// in for undos: the same body with the opposite operation).
fn edits(window: (i64, i64)) -> Vec<(BoolOp, MultiPolygon)> {
    let mut rng = Rng::new(0x51DE);
    let (x0, y0) = (window.0 * CELL, window.1 * CELL);
    // Bodies stay inside the window: a stroke's points keep its radius, and a cell, from the edge.
    let inside = |rng: &mut Rng, margin: i64| (rng.int(x0 + margin, x0 + 8 * CELL - margin), rng.int(y0 + margin, y0 + 8 * CELL - margin));
    let mut out: Vec<(BoolOp, MultiPolygon)> = Vec::new();
    for n in 0..50 {
        let op = if rng.int(0, 2) == 0 { BoolOp::Union } else { BoolOp::Difference };
        match n % 10 {
            8 => {
                let (cx, cy) = inside(&mut rng, 160 * MU);
                out.push((op, region(&[star(&mut rng, cx, cy, 150 * MU)])));
            }
            9 => {
                let (was, body) = out[n - 2].clone();
                out.push((if was == BoolOp::Union { BoolOp::Difference } else { BoolOp::Union }, body));
            }
            _ => {
                let mut path = vec![inside(&mut rng, 100 * MU)];
                for _ in 0..rng.int(1, 4) {
                    let (x, y) = path[path.len() - 1];
                    let clamp = |v: i64, lo: i64| v.clamp(lo + 90 * MU, lo + 8 * CELL - 90 * MU);
                    path.push((clamp(x + rng.int(-150 * MU, 150 * MU), x0), clamp(y + rng.int(-150 * MU, 150 * MU), y0)));
                }
                out.push((op, stroke(&path)));
            }
        }
    }
    out
}

/// Strokes anywhere on a small coast, one after another on the same index, with cells from 4 to
/// 128 map units and at every offset of the gate: each equals the whole-ring result. Strokes leave
/// long edges that lean over each other's ends where they leave the cells, which is where closing
/// the active edges is hardest (`FMC_P1B_O1_SEEDS` runs more seeds).
#[test]
fn strokes_anywhere_on_a_coast_equal_the_whole_ring_ones() {
    let seeds = std::env::var("FMC_P1B_O1_SEEDS").ok().and_then(|s| s.parse().ok()).unwrap_or(32u64);
    (0..seeds).for_each(stroke_sequence);
}

/// Stroke sequence 51 once failed at its eleventh stroke: two pairs of edges that leave the frame
/// and come straight back, one pair inside the other, with land between them. Their closing edges
/// are each other's reverse and cancel.
#[test]
fn edge_pairs_that_leave_and_come_back_nested_are_closed() {
    stroke_sequence(51);
}

fn stroke_sequence(seed: u64) {
    let limits = Limits::default();
    let shore = coast(3 * (2 * STEPS + 2));
    let mut rng = Rng::new(0xC0A57 + seed);
    let log2 = rng.int(12, 18) as u32;
    let cell = 1i64 << log2;
    // The coast moved by one of the gate's offsets in each axis.
    let (dx, dy) = (crate::restricted::offsets(cell)[(seed % 4) as usize], crate::restricted::offsets(cell)[(seed / 4 % 4) as usize]);
    let mut a = region(&shore.rings().map(|r| crate::ring(&r.points().iter().map(|p| (p.x + dx, p.y + dy)).collect::<Vec<_>>())).collect::<Vec<_>>());
    let mut index = CellIndex::build(&a, CellSize::new(log2).unwrap(), &limits).unwrap();
    // Strokes cluster, so later ones cross what earlier ones left.
    let (hx, hy) = (rng.int(200 * MU, 3800 * MU), rng.int(-100 * MU, 700 * MU));
    for n in 0..16 {
        let mut path = vec![(hx + rng.int(-250 * MU, 250 * MU), hy + rng.int(-250 * MU, 250 * MU))];
        for _ in 0..rng.int(1, 4) {
            let (x, y) = path[path.len() - 1];
            path.push((x + rng.int(-200 * MU, 200 * MU), y + rng.int(-200 * MU, 200 * MU)));
        }
        let op = if rng.int(0, 2) == 0 { BoolOp::Union } else { BoolOp::Difference };
        let body = stroke(&path);
        a = boolean(&a, &body, op, &limits, &BooleanBudget::default()).unwrap();
        let outcome = apply_and_compare(&mut index, &body, op, EXPANSION, &a);
        assert!(outcome.agrees(), "seed {seed}, stroke {n}, cells of 2^{log2}: {outcome:?}");
    }
}

/// What one edit cost: the restricted path's counters, and the whole-ring path's visits.
struct Edit {
    restricted: Work,
    /// The whole-ring path reads every edge of both operands and writes every vertex of the result.
    /// The engine's own visits are not counted, so this is the least it can have done.
    whole: u64,
}

fn run(vertices: i64, window: (i64, i64)) -> Vec<Edit> {
    let a = coast(vertices);
    let count = |m: &MultiPolygon| m.rings().map(|r| r.points().len() as u64).sum::<u64>();
    assert!((count(&a) as i64 - vertices).abs() < vertices / 10, "the coast has {} vertices, not about {vertices}", count(&a));
    let edits = edits(window);
    for (n, (_, body)) in edits.iter().enumerate() {
        let cells = CellSize::new(CELL_LOG2).unwrap().cells_of(body.bounds().unwrap());
        assert!(
            cells.min.x >= window.0 && cells.max.x < window.0 + 8 && cells.min.y >= window.1 && cells.max.y < window.1 + 8,
            "edit {n} leaves the window: {cells:?}"
        );
    }
    measure(a, CELL_LOG2, edits)
}

/// Applies `edits` one after another to `a` by both paths, over cells of `2^log2` quanta: each
/// restricted result agrees with the whole-ring one, and each edit's work is returned.
fn measure(mut a: MultiPolygon, log2: u32, edits: Vec<(BoolOp, MultiPolygon)>) -> Vec<Edit> {
    let limits = Limits::default();
    let count = |m: &MultiPolygon| m.rings().map(|r| r.points().len() as u64).sum::<u64>();
    let mut index = CellIndex::build(&a, CellSize::new(log2).unwrap(), &limits).unwrap();
    let mut out = Vec::new();
    for (n, (op, body)) in edits.into_iter().enumerate() {
        let result = boolean(&a, &body, op, &limits, &BooleanBudget::default()).unwrap();
        let before = index.work();
        let outcome = apply_and_compare(&mut index, &body, op, EXPANSION, &result);
        assert!(outcome.agrees(), "edit {n} on {} vertices: {outcome:?}", count(&a));
        out.push(Edit { restricted: index.work().since(&before), whole: count(&a) + count(&body) + count(&result) });
        a = result;
    }
    out
}

fn median(mut values: Vec<u64>) -> u64 {
    values.sort_unstable();
    values[values.len() / 2]
}

/// §5's *flat*: the median over the edits at the largest size is at most 1.10 times the median
/// at the smallest, and every edit's value at the largest is at most 1.25 times its value at the
/// smallest plus `c`.
fn assert_flat(what: &str, small: &[u64], large: &[u64], c: u64) {
    let (m_small, m_large) = (median(small.to_vec()), median(large.to_vec()));
    assert!(m_large * 100 <= m_small * 110, "{what}: the median grew from {m_small} to {m_large}");
    for (n, (&s, &l)) in small.iter().zip(large).enumerate() {
        assert!(l * 100 <= s * 125 + c * 100, "{what}: edit {n} grew from {s} to {l}");
    }
}

/// A counter of [`Work`] by its name.
type Counter = (&'static str, fn(&Work) -> u64);

/// Runs a workload at each size (the first the smallest) and checks §5's *flat* for every counter
/// against the smallest; returns the runs. `FMC_P1B_O1_REPORT` prints the table.
fn flat_work(name: &str, sizes: &[i64], run: impl Fn(i64) -> Vec<Edit>) -> Vec<Vec<Edit>> {
    let runs: Vec<Vec<Edit>> = sizes.iter().map(|&n| run(n)).collect();
    let counters: [Counter; 9] = [
        ("visits", Work::total),
        ("lookups", |w| w.lookups),
        ("clipping", |w| w.clipping),
        ("budget", |w| w.budget),
        ("splicing", |w| w.splicing),
        ("maintenance", |w| w.maintenance),
        ("engine given", |w| w.engine_given),
        ("engine returned", |w| w.engine_returned),
        ("depth", |w| w.depth),
    ];
    let of = |r: &[Edit], f: fn(&Work) -> u64| r.iter().map(|e| f(&e.restricted)).collect::<Vec<_>>();
    let wholes = |r: &[Edit]| r.iter().map(|e| e.whole).collect::<Vec<_>>();
    let (first, last) = (&runs[0], &runs[runs.len() - 1]);
    if std::env::var_os("FMC_P1B_O1_REPORT").is_some() {
        for (n, r) in sizes.iter().zip(&runs) {
            let parts: Vec<String> =
                counters.iter().map(|&(what, f)| format!("{what} {} / {}", median(of(r, f)), of(r, f).into_iter().max().unwrap())).collect();
            println!(
                "work | {name} | {n} | {} | emitted {} / {} | whole-ring {} / {}",
                parts.join(" | "),
                median(of(r, |w| w.emitted)),
                of(r, |w| w.emitted).into_iter().max().unwrap(),
                median(wholes(r)),
                wholes(r).into_iter().max().unwrap()
            );
        }
        for &(what, f) in &counters {
            let worst = first.iter().zip(last).map(|(s, l)| f(&l.restricted) as i64 - f(&s.restricted) as i64).max().unwrap();
            println!("work | {name} | the largest growth of one edit's {what} from {} to {}: {worst}", sizes[0], sizes[sizes.len() - 1]);
        }
    }
    for larger in &runs[1..] {
        for &(what, f) in &counters {
            assert_flat(&format!("{name}: {what}"), &of(first, f), &of(larger, f), 64);
        }
        assert_flat(&format!("{name}: vertices emitted"), &of(first, |w| w.emitted), &of(larger, |w| w.emitted), 64);
    }
    runs
}

/// The whole-ring path is what the restricted one is measured against: it reads everything, so
/// it grows from the first size to the last, and at the last it does more than ten times the
/// restricted path's visits.
fn assert_whole_ring_grows(runs: &[Vec<Edit>]) {
    let (first, last) = (&runs[0], &runs[runs.len() - 1]);
    let wholes = |r: &[Edit]| median(r.iter().map(|e| e.whole).collect());
    assert!(wholes(last) > 10 * wholes(first));
    assert!(median(last.iter().map(|e| e.restricted.total()).collect()) * 10 < wholes(last), "the restricted path did not do less than the whole-ring one");
}

/// The coasts of the comb workloads, by their vertices.
const COASTS: [i64; 3] = [15_000, 60_000, 250_000];

/// The work of the restricted path does not grow with the coast: every counter (index lookups,
/// clipping, the checks before the engine, splicing, index maintenance; the sizes of what the
/// engine is given and returns; vertices emitted) is flat from 15k to 250k vertices, and at 60k,
/// while the whole-ring path's visits grow with the coast. Every edit at every size also agrees
/// with the whole-ring result, rings, polygons and index.
#[test]
fn the_work_of_an_edit_does_not_grow_with_the_coast() {
    let runs = flat_work("teeth", &COASTS, |n| run(n, TEETH));
    assert_whole_ring_grows(&runs);
    // The edits are not trivial: most cross the coast.
    assert!(runs[0].iter().filter(|e| e.restricted.emitted > 0).count() >= 35);
}

/// The same where the edits cross one long edge that grows with the coast (the comb's spine, 15
/// to 244 teeth long): the edge takes part whole and is replaced whole, and taking it out of the
/// index and putting it back costs a lookup per block of grid lines it crosses, at most two of
/// each size: the logarithm of its length, not its length.
#[test]
fn the_work_of_an_edit_does_not_grow_with_a_long_edge_it_crosses() {
    let runs = flat_work("spine", &COASTS, |n| run(n, SPINE));
    assert_whole_ring_grows(&runs);
    assert!(runs[0].iter().filter(|e| e.restricted.emitted > 0).count() >= 35);
    // The spine is cut or moved by most edits: it is not a bystander.
    let spine_x = -128 * MU;
    let touched = edits(SPINE).iter().filter(|(_, body)| body.bounds().is_some_and(|b| b.min().x < spine_x && spine_x < b.max().x)).count();
    assert!(touched >= 10, "only {touched} edits reach the spine");
    assert_eq!(runs.len(), 3);
}

/// Cells of one quantum, a strip of land `[4, 196608] × [8, 14]` whose long edges the edits near
/// `(10, 10)` cross, and `n` remote thin shapes far above it whose long edges share the strip's
/// span (Codex's verify of fix round 1): rectangles `[0, 196608] × [1000 + 4i, 1001 + 4i]`, or
/// parallelograms that climb 60,000 quanta along the same span.
fn crowd(n: i64, slanted: bool) -> MultiPolygon {
    let mut rings = vec![crate::ring(&[(4, 8), (196_608, 8), (196_608, 14), (4, 14)])];
    for i in 0..n {
        let (y, rise) = (1000 + 4 * i, if slanted { 60_000 } else { 0 });
        rings.push(crate::ring(&[(0, y), (196_608, y + rise), (196_608, y + rise + 1), (0, y + 1)]));
    }
    region(&rings)
}

/// Twenty small edits near `(10, 10)`, the same at every `n`: quadrilaterals and triangles added and
/// removed, most across the strip's long edges.
fn crowd_edits() -> Vec<(BoolOp, MultiPolygon)> {
    let mut rng = Rng::new(0xC40D);
    (0..20)
        .map(|_| {
            let op = if rng.int(0, 2) == 0 { BoolOp::Union } else { BoolOp::Difference };
            let corners = rng.int(3, 5);
            let (cx, cy) = (rng.int(8, 13), rng.int(7, 15));
            let points: Vec<(i64, i64)> = [(-1, -1), (1, -1), (1, 1), (-1, 1)]
                .iter()
                .take(corners as usize)
                .map(|&(sx, sy)| (cx + sx * rng.int(1, 5), cy + sy * rng.int(1, 5)))
                .collect();
            (op, region(&[crate::ring(&points)]))
        })
        .collect()
}

/// An edit's work does not grow with remote edges that share the coarse cells, or the blocks of
/// grid lines, of the long edges the edit crosses: 10, 100 and 1000 remote thin shapes far above
/// the edits, flat and slanted, and every counter is flat (§5's definition, as the coast tables).
#[test]
fn the_work_of_an_edit_does_not_grow_with_remote_edges_beside_the_long_ones() {
    for slanted in [false, true] {
        let name = if slanted { "crowd, slanted" } else { "crowd" };
        let runs = flat_work(name, &[10, 100, 1000], |n| measure(crowd(n, slanted), 0, crowd_edits()));
        // The whole-ring path grows with the crowd. The "a tenth of the whole-ring visits" check runs
        // on the coasts only (owner decision D71): with the tries' depth counted, cells of one quantum
        // make every lookup 32 or 64 levels deep, and the timing in plan/jobs/p1b-o1-gate.md stands in
        // for it (the restricted edit is 82 times faster than the whole-ring one at 1,000).
        let wholes = |r: &[Edit]| median(r.iter().map(|e| e.whole).collect());
        assert!(wholes(&runs[2]) > 10 * wholes(&runs[0]));
        assert!(runs[0].iter().filter(|e| e.restricted.emitted > 0).count() >= 10, "{name}: the edits do not change the region");
    }
}

/// Cells of one quantum, ten remote unit squares `[1048576, 1048577] × [1000 + 4i, 1001 + 4i]`
/// and, in the larger case, the first of them stretched right to `1048576 + 536870911`, so that
/// the lines its long edges cross are cut into blocks of every size from `2^0` to `2^28`, none of
/// them near the edits (Codex's verify of fix round 2). The edits, near `(10, 10)`, start with the
/// union of `[8, 12]²`.
fn far_sizes(stretched: bool) -> MultiPolygon {
    let rings: Vec<Ring> = (0..10)
        .map(|i| {
            let right = if stretched && i == 0 { 1_048_576 + 536_870_911 } else { 1_048_577 };
            crate::ring(&[(1_048_576, 1000 + 4 * i), (right, 1000 + 4 * i), (right, 1001 + 4 * i), (1_048_576, 1001 + 4 * i)])
        })
        .collect();
    region(&rings)
}

/// An edit's work does not grow with the sizes of blocks that remote edges bring into use when
/// none of those blocks holds a line the edit reads: every counter is flat (§5's definition) from
/// ten remote squares to the same squares with one stretched across 2^29 lines.
#[test]
fn the_work_of_an_edit_does_not_grow_with_block_sizes_used_far_away() {
    let edits = || {
        let mut edits = vec![(BoolOp::Union, region(&[crate::ring(&[(8, 8), (12, 8), (12, 12), (8, 12)])]))];
        edits.extend(crowd_edits());
        edits
    };
    let runs = flat_work("far sizes", &[0, 1], |stretched| measure(far_sizes(stretched == 1), 0, edits()));
    // The first edit is Codex's: its counters are the same with and without the stretched square.
    assert_eq!(runs[0][0].restricted, runs[1][0].restricted);
}
