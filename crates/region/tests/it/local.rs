//! The local edge derivation (P1b-O4c-b2): a derivation that reuses the one before it reads and
//! makes only the chunks near the change, gives what a fresh derivation gives, bit for bit, after
//! strokes, undos and redos, at grid offsets, around lakes and a pinched ring; and its work does
//! not grow with the coast (§5 "Locality of work").

use std::collections::BTreeMap;

use fantasymapcraft_base::{Limits, ObjectId, Seed};
use fantasymapcraft_brush::{BodyBudget, ribbon_body};
use fantasymapcraft_brush_model::{Device, Mode, Outline, Overrides, Owner};
use fantasymapcraft_geom::{BooleanBudget, GridPoint, MultiPolygon};
use fantasymapcraft_region::{
    Calm, Detailed, EdgeBudget, EdgeStyle, EdgeWork, Lod, PointSum, RegionBudget, derive, derive_calmed, derive_in, derive_local_in, derive_whole_in,
    region_cells, stack_apply, stack_apply_in,
};

use crate::cells::{comb, levels, median, window_edits};
use crate::{knots, land_rough, ribbon};

const MU: i64 = 1024;
/// The teeth of the comb coast: one every 256 map units, 128 thick, 4096 long.
const PITCH: i64 = 256 * MU;
/// A validation cell at the Land-rough edge's amplitude, in quanta.
const VCELL: i64 = 1 << 16;

fn id(n: u64) -> ObjectId {
    ObjectId::from_raw(n).unwrap()
}

fn rough(seed: u64) -> EdgeStyle {
    EdgeStyle::of(&land_rough(), Seed(seed), 1.0, &Overrides::default()).unwrap()
}

/// Every owner the tests make: the Land-rough edge, but for `smooth` (a polygon fill's).
fn styles(smooth: Option<u64>) -> BTreeMap<Owner, EdgeStyle> {
    (1..400).map(|n| (Owner::Entry(id(n)), if Some(n) == smooth { EdgeStyle::smooth(Seed(n)) } else { rough(3) })).collect()
}

fn shifted(m: &MultiPolygon, d: i64) -> MultiPolygon {
    let loops: Vec<Vec<GridPoint>> = m.rings().map(|r| r.points().iter().map(|p| GridPoint::new(p.x + d, p.y + d)).collect()).collect();
    MultiPolygon::from_loops(&loops, &Limits::default(), &BooleanBudget::default()).unwrap()
}

fn stroke(points: &[(i64, i64)]) -> MultiPolygon {
    let recipe = land_rough();
    ribbon_body(
        &ribbon(knots(points, |_| 50_000), 1.0, Device::Pen),
        &recipe,
        fantasymapcraft_base::Mu(0.0),
        None,
        &Limits::default(),
        &BodyBudget::of(&recipe.budget),
    )
    .unwrap()
}

/// An island that passes its smallest point twice (a pinch the pairing rule keeps as one ring:
/// the loop of the cells tests' pinched least point), scaled up, its edges away from the pinch cut
/// into short jagged steps, at `(x, y)`.
fn pinched_island(x: i64, y: i64) -> MultiPolygon {
    let corners: [(i64, i64); 29] = [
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
    ];
    let s = 16 * MU;
    let mut points = Vec::new();
    for (k, &(ax, ay)) in corners.iter().enumerate() {
        let (bx, by) = corners[(k + 1) % corners.len()];
        let near = (ax, ay) == (-8, -7) || (bx, by) == (-8, -7);
        let steps = if near { 1 } else { 24 };
        for i in 0..steps {
            let jitter = if i == 0 { 0 } else { ((i * 7 + k as i64 * 3) % 5 - 2) * 64 };
            points.push(GridPoint::new(x + (ax * s * (steps - i) + bx * s * i) / steps + jitter, y + (ay * s * (steps - i) + by * s * i) / steps - jitter));
        }
    }
    MultiPolygon::from_loops(&[points], &Limits::default(), &BooleanBudget::default()).unwrap()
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

/// A seeded stroke: across a tooth's edge, through the lakes, or over the pinched island's far
/// side.
fn random_stroke(rng: &mut Rng, off: i64) -> (MultiPolygon, Mode) {
    let mode = if rng.next().is_multiple_of(3) { Mode::Remove } else { Mode::Add };
    let kind = rng.next() % 5;
    let (x, y) = match kind {
        0 => (400 * MU + rng.range(-40, 80) * MU, rng.range(3, 6) * PITCH + 50 * MU),
        // The island's far side, away from its pinch.
        1 => (6_520 * MU + rng.range(0, 60) * MU, rng.range(-80, 120) * MU),
        // The coast's first point (the spine's foot), where its stretches cross its start and a
        // stroke can move the start.
        2 => (rng.range(-180, -90) * MU, rng.range(-110, -30) * MU),
        _ => (rng.range(200, 3_800) * MU, rng.range(0, 10) * PITCH + if rng.next().is_multiple_of(2) { 0 } else { PITCH / 2 }),
    };
    let reach = if kind == 1 { 20 } else { 90 };
    let mut path = vec![(x + off, y + off)];
    for _ in 0..rng.range(1, 4) {
        let (px, py) = path[path.len() - 1];
        path.push((px + rng.range(-reach, reach) * MU, py + rng.range(-reach, reach) * MU));
    }
    (stroke(&path), mode)
}

/// Whether two derivations gave the same: rings, cache (cell factors, kept rings, every chunk's
/// displacements and points) and the counts of what was given back.
fn same(a: &Detailed, b: &Detailed) -> bool {
    a.rings().eq(b.rings()) && a.cache == b.cache && a.stats.outcome() == b.stats.outcome()
}

/// E5's O4 part, for the edge: after each seeded stroke (adds and removes, across a jagged coast
/// with lakes, over a pinched island and at the coast's first point), at the grid offsets 0, ⅓, ½
/// and ⅔ of a validation cell, the derivation that reuses the one before equals a fresh
/// derivation, bit for bit; so do one calmed near the stroke's end, an undo (the outline before,
/// derived from the newer result) and a redo after it. Most of these are
/// local (`EdgeWork::whole` none); the pinched ring is given back with its smallest point twice
/// and goes through the local path too.
#[test]
fn a_local_derivation_is_the_fresh_one_after_strokes_undos_and_redos() {
    let (limits, budget) = (Limits::default(), EdgeBudget::default());
    let styles = styles(Some(2));
    let fresh = |o: &Outline| derive(o, &styles, Lod::FULL, &limits, &budget, None).unwrap();
    let (mut local, mut reused) = (0usize, 0usize);
    let mut whole: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut pinched = 0usize;
    let mut tally = |d: &Detailed, whole: &mut BTreeMap<&'static str, usize>| {
        reused += 1;
        match d.stats.work.whole {
            None => local += 1,
            Some(why) => *whole.entry(why).or_default() += 1,
        }
    };
    for seed in 0..8u64 {
        let off = [0, VCELL / 3, VCELL / 2, 2 * VCELL / 3][(seed % 4) as usize];
        let mut rng = Rng(seed * 0x51ED);
        let land = shifted(&comb(12_000, 8), off);
        let mut outline = stack_apply(&Outline::empty(), &land, Mode::Add, id(1), &limits, &RegionBudget::default()).unwrap().outline;
        outline = stack_apply(&outline, &shifted(&pinched_island(6_000 * MU, 0), off), Mode::Add, id(2), &limits, &RegionBudget::default()).unwrap().outline;
        let mut was = fresh(&outline);
        let mut before = was.clone();
        for n in 0..6u64 {
            let (body, mode) = random_stroke(&mut rng, off);
            let applied = stack_apply(&outline, &body, mode, id(3 + seed * 10 + n), &limits, &RegionBudget::default()).unwrap();
            let Some(dirty) = applied.changed else { continue };
            let now = fresh(&applied.outline);
            let step = derive(&applied.outline, &styles, Lod::FULL, &limits, &budget, Some((&before.cache, dirty))).unwrap();
            assert!(same(&step, &now), "seed {seed}, stroke {n}: the derivation differs from a fresh one ({:?})", step.stats.work.whole);
            tally(&step, &mut whole);
            // Calmed near the stroke's end, as a tail result is, from the uncalmed derivation before:
            // the area holds where the calm is below 1.
            let end = body.rings().next().and_then(|r| r.points().first().copied()).unwrap_or_default();
            let calm = Calm::new(vec![([end.x as f64, end.y as f64], 20.0 * MU as f64)], 12.0 * MU as f64).unwrap();
            let area = calm.bounds().map_or(dirty, |b| b.union(dirty));
            let calmed = derive_calmed(&applied.outline, &styles, Lod::FULL, &limits, &budget, Some((&before.cache, area)), Some(&calm)).unwrap();
            let fresh_calmed = derive_calmed(&applied.outline, &styles, Lod::FULL, &limits, &budget, None, Some(&calm)).unwrap();
            assert!(same(&calmed, &fresh_calmed), "seed {seed}, stroke {n}: the calmed derivation differs from a fresh one");
            tally(&calmed, &mut whole);
            // Undo: the outline before, from the newer result; then redo.
            let undo = derive(&outline, &styles, Lod::FULL, &limits, &budget, Some((&step.cache, dirty))).unwrap();
            assert!(same(&undo, &was), "seed {seed}, stroke {n}: the undo differs from a fresh derivation");
            tally(&undo, &mut whole);
            let redo = derive(&applied.outline, &styles, Lod::FULL, &limits, &budget, Some((&undo.cache, dirty))).unwrap();
            assert!(same(&redo, &now), "seed {seed}, stroke {n}: the redo differs from a fresh derivation");
            tally(&redo, &mut whole);
            for r in redo.rings().filter(|r| !r.is_stored()) {
                let sum = r.chunks().fold(PointSum::default(), |s, c| PointSum::join(s, c.sum()));
                pinched += usize::from(sum.lows >= 2 && r.chunks().count() > 4);
            }
            (outline, was, before) = (applied.outline, now, redo);
        }
    }
    println!("{local} of {reused} derivations local; through the whole outline: {whole:?}; {pinched} pinched rings");
    assert!(local * 4 >= reused * 3, "{local} of {reused} local: {whole:?}");
    assert!(pinched > 0, "no pinched ring was given back with its detail");
}

/// Fix round 1: what a holder charges for a derivation (`Detailed::visit_shared`, each allocation
/// once by address) is what the cache says it holds (`EdgeCache::heap_bytes`): the edge state, the
/// cell maps, the kept rings and the owners' counts, which grow with the strokes; for a fresh
/// derivation and for local ones after strokes by many owners.
/// P1b-O5b: a change in areas far apart (a deep edit's, kept apart) derived over those areas
/// (`derive_in`) is the fresh derivation, bit for bit, and reads around each area, not the coast
/// between them that the box around both covers.
#[test]
fn a_derivation_over_areas_apart_is_the_fresh_one_and_reads_around_each() {
    let (limits, budget) = (Limits::default(), EdgeBudget::default());
    let styles = styles(None);
    let land = comb(24_000, 0);
    let outline = stack_apply(&Outline::empty(), &land, Mode::Add, id(1), &limits, &RegionBudget::default()).unwrap().outline;
    let before = derive(&outline, &styles, Lod::FULL, &limits, &budget, None).unwrap();
    // A stroke across the first tooth's edge and one across the last's, far up the comb.
    let teeth = 24_000 / (2 * 512 + 2);
    let near = stack_apply(&outline, &stroke(&[(1000 * MU, 100 * MU), (1200 * MU, 160 * MU)]), Mode::Add, id(2), &limits, &RegionBudget::default()).unwrap();
    let y = (teeth - 1) * PITCH;
    let far =
        stack_apply(&near.outline, &stroke(&[(2000 * MU, y + 100 * MU), (2200 * MU, y + 160 * MU)]), Mode::Remove, id(3), &limits, &RegionBudget::default())
            .unwrap();
    let areas = [near.changed.unwrap(), far.changed.unwrap()];
    assert!(!areas[0].intersects(&areas[1]));
    let apart = derive_in(&far.outline, &styles, Lod::FULL, &limits, &budget, Some((&before.cache, &areas))).unwrap();
    let boxed = derive(&far.outline, &styles, Lod::FULL, &limits, &budget, Some((&before.cache, areas[0].union(areas[1])))).unwrap();
    let fresh = derive(&far.outline, &styles, Lod::FULL, &limits, &budget, None).unwrap();
    assert!(same(&apart, &fresh), "over the areas apart: not the fresh derivation");
    assert!(same(&boxed, &fresh), "over their box: not the fresh derivation");
    assert_eq!(apart.stats.work.whole, None, "over the areas apart: through the whole outline");
    let (a, b) = (apart.stats.work, boxed.stats.work);
    assert!(a.samples * 4 < b.samples && a.displaced * 4 < b.displaced, "the areas apart read about each, not the coast between: {a:?} against {b:?}");
}

/// #485: over a change's areas, the local-or-nothing derivation (`derive_local_in`) is
/// `derive_in`'s, bit for bit, when it is local; asked to read fewer samples than its stretches
/// hold, it makes nothing; and the whole derivation without the local attempt
/// (`derive_whole_in`) is `derive_in`'s too, saying it went through the whole outline.
#[test]
fn a_local_or_whole_derivation_over_areas_is_the_one_derive_in_gives() {
    let (limits, budget) = (Limits::default(), EdgeBudget::default());
    let styles = styles(None);
    let outline = stack_apply(&Outline::empty(), &comb(12_000, 0), Mode::Add, id(1), &limits, &RegionBudget::default()).unwrap().outline;
    let before = derive(&outline, &styles, Lod::FULL, &limits, &budget, None).unwrap();
    let near = stack_apply(&outline, &stroke(&[(1000 * MU, 100 * MU), (1200 * MU, 160 * MU)]), Mode::Add, id(2), &limits, &RegionBudget::default()).unwrap();
    let areas = [near.changed.unwrap()];
    let previous = (&before.cache, areas.as_slice());
    let asked = derive_in(&near.outline, &styles, Lod::FULL, &limits, &budget, Some(previous)).unwrap();
    assert_eq!(asked.stats.work.whole, None, "derive_in is local here");
    let local = derive_local_in(&near.outline, &styles, Lod::FULL, &limits, &budget, previous, u64::MAX).unwrap().unwrap();
    assert!(same(&local, &asked), "the local derivation differs from derive_in's");
    // Fewer samples than any stretch holds.
    assert!(derive_local_in(&near.outline, &styles, Lod::FULL, &limits, &budget, previous, 1).unwrap().is_err(), "it read past the samples it may");
    let whole = derive_whole_in(&near.outline, &styles, Lod::FULL, &limits, &budget, previous).unwrap();
    assert!(same(&whole, &asked), "the whole derivation differs from derive_in's");
    assert!(whole.stats.work.whole.is_some(), "the whole derivation says it was not local");
    assert!(whole.stats.work.samples > local.stats.work.samples, "the whole derivation read no more than the local one");
}

#[test]
fn what_a_holder_charges_for_a_derivation_is_what_its_cache_holds() {
    let (limits, budget) = (Limits::default(), EdgeBudget::default());
    let styles = styles(None);
    let mut outline = stack_apply(&Outline::empty(), &comb(6_000, 8), Mode::Add, id(1), &limits, &RegionBudget::default()).unwrap().outline;
    outline = stack_apply(&outline, &island_at_the_edge(200), Mode::Add, id(1), &limits, &RegionBudget::default()).unwrap().outline;
    let charged = |d: &Detailed| {
        let mut seen = std::collections::BTreeSet::new();
        let mut sum = 0u64;
        d.visit_shared(&mut |addr, bytes| {
            if seen.insert(addr) {
                sum += bytes;
            }
        });
        sum
    };
    let mut d = derive(&outline, &styles, Lod::FULL, &limits, &budget, None).unwrap();
    assert!(d.stats.rings_kept > 0, "the island at the edge was not given back as stored");
    assert_eq!(charged(&d), d.cache.heap_bytes(), "a fresh derivation");
    for (n, (body, mode)) in window_edits((40, 0)).into_iter().take(30).enumerate() {
        let applied = stack_apply(&outline, &body, mode, id(n as u64 + 2), &limits, &RegionBudget::default()).unwrap();
        let Some(dirty) = applied.changed else { continue };
        outline = applied.outline;
        d = derive(&outline, &styles, Lod::FULL, &limits, &budget, Some((&d.cache, dirty))).unwrap();
        assert_eq!(charged(&d), d.cache.heap_bytes(), "after edit {n} ({:?})", d.stats.work.whole);
    }
}

/// §5's flat for the edge (E14): the fifty edits of the fixed-footprint workload in a window of
/// the comb's teeth, derived each from the one before, on coasts of about 15k, 60k and 250k
/// vertices with 64 lakes and a large island at the map's edge given back as stored (its detail
/// leaves the limits; its vertices a quarter of the coast's): counter by counter, the median at
/// most 1.10 times the 15k one and every edit at most 1.25 times plus 64; what is read down the
/// trees (finding chunks by area and place, the comparison) within `c · Δ⌈log₂ n⌉` more (D106,
/// `c` = [`PER_LEVEL`]). Every derivation is local, and equals a fresh one (every one at 15k, every
/// tenth at the larger sizes; a budget wide enough for a fresh derivation at 250k). The kept island
/// is never read again and stays the same allocation (fix round 1: the kept rings were copied
/// whole in every derivation). The list of rings is one entry per ring, the same at every size
/// here (64 lakes), and not asserted flat on the lakes. No timings.
#[test]
fn the_work_of_a_local_derivation_does_not_grow_with_the_coast() {
    let case = |vertices: i64| {
        let land = comb(vertices, 64);
        let limits = Limits::default();
        let outline = stack_apply(&Outline::empty(), &land, Mode::Add, id(1), &limits, &RegionBudget::default()).unwrap().outline;
        let outline = stack_apply(&outline, &island_at_the_edge(vertices / 4), Mode::Add, id(1), &limits, &RegionBudget::default()).unwrap().outline;
        edge_work(vertices, outline, window_edits((60, -2)))
    };
    let small = case(15_000);
    for vertices in [60_000, 250_000] {
        assert_edge_flat(vertices, &small, &case(vertices));
    }
}

/// D106 for the nesting check (fix round 1): the comb turned so that its teeth stand upright and
/// follow one another to the right, with a small island beside its first tooth; twelve strokes
/// change the island at its first point, so its nesting is asked against the comb each time. A
/// ray from it to the right would cross every tooth; the work is flat at 15k, 60k and 250k
/// vertices, the tree reads within D106's allowance, every derivation local.
#[test]
fn the_nesting_check_reads_near_its_point_on_a_turned_comb() {
    let case = |vertices: i64| {
        let limits = Limits::default();
        let land = turned(&comb(vertices, 0));
        let outline = stack_apply(&Outline::empty(), &land, Mode::Add, id(1), &limits, &RegionBudget::default()).unwrap().outline;
        let outline = stack_apply(&outline, &blob(-50 * MU, 2_000 * MU, 15 * MU), Mode::Add, id(1), &limits, &RegionBudget::default()).unwrap().outline;
        let edits: Vec<(MultiPolygon, Mode)> = (0..12)
            .map(|k| {
                let y = 1_990 * MU + k * 3 * MU;
                let mode = if k % 3 == 2 { Mode::Remove } else { Mode::Add };
                (stroke(&[(-72 * MU, y), (-62 * MU, y + 8 * MU)]), mode)
            })
            .collect();
        edge_work(vertices, outline, edits)
    };
    let small = case(15_000);
    for vertices in [60_000, 250_000] {
        assert_edge_flat(vertices, &small, &case(vertices));
    }
}

/// `m` with its axes swapped: the comb's teeth upright, one after another along `x`.
fn turned(m: &MultiPolygon) -> MultiPolygon {
    let loops: Vec<Vec<GridPoint>> = m.rings().map(|r| r.points().iter().map(|p| GridPoint::new(p.y, p.x)).collect()).collect();
    MultiPolygon::from_loops(&loops, &Limits::default(), &BooleanBudget::default()).unwrap()
}

/// A jagged round island of radius about `r` at `(x, y)`.
fn blob(x: i64, y: i64, r: i64) -> MultiPolygon {
    let points: Vec<GridPoint> = (0..24)
        .map(|k| {
            let (sin, cos) = fantasymapcraft_base::canon::canon_sin_cos(k as f64 / 24.0);
            let rr = (r + if k % 2 == 0 { r / 6 } else { 0 }) as f64;
            GridPoint::new(x + (rr * cos).round() as i64, y + (rr * sin).round() as i64)
        })
        .collect();
    MultiPolygon::from_loops(&[points], &Limits::default(), &BooleanBudget::default()).unwrap()
}

/// An island of about `n` vertices against the map's edge (its right side a map unit inside the
/// limit), whose detail leaves the limits, so it is given back as stored; its left side jagged.
fn island_at_the_edge(n: i64) -> MultiPolygon {
    let edge = (fantasymapcraft_base::limits::DEFAULT_MAX_EXTENT_MU - 1) * MU;
    let n = n.max(64);
    let mut points: Vec<GridPoint> = (0..n).map(|i| GridPoint::new(edge - 400 * MU + if i % 2 == 0 { MU } else { -MU }, i * 8 * MU)).collect();
    points.extend([GridPoint::new(edge, (n - 1) * 8 * MU), GridPoint::new(edge, 0)]);
    MultiPolygon::from_loops(&[points], &Limits::default(), &BooleanBudget::default()).unwrap()
}

/// What a counter that reads down the trees may grow by per level more of them (D106): a descent
/// reads up to `MAX_FANOUT` (12) nodes of a level, at each place the change reaches along the coast
/// (its stretches' ends, the chunks it finds by area): `nodes` (tree reads) and `compared` (the
/// comparison and the changed rings' runs).
const PER_LEVEL: [(&str, u64); 3] = [("nodes", 128), ("compared", 96), ("made", 48)];

/// A derivation's work and what its comparison read.
type Measured = (EdgeWork, u64);

/// Each edit's work (`None` for an edit that changed nothing) and the outline's vertices: the
/// `edits` applied to `outline` in the cells, each derived from the one before.
fn edge_work(vertices: i64, mut outline: Outline, edits: Vec<(MultiPolygon, Mode)>) -> (Vec<Option<Measured>>, usize) {
    // The fresh derivation of the 250k coast indexes more than the default budget allows.
    let (limits, budget) = (Limits::default(), EdgeBudget { max_index_entries: 1 << 24, ..EdgeBudget::default() });
    let styles = styles(None);
    let size = outline.vertex_count();
    let mut cells = region_cells(&outline, &limits).unwrap();
    let mut before = derive(&outline, &styles, Lod::FULL, &limits, &budget, None).unwrap();
    let mut out = Vec::new();
    for (n, (body, mode)) in edits.into_iter().enumerate() {
        let (applied, _) = stack_apply_in(&mut cells, &body, mode, id(n as u64 + 2), &limits, &RegionBudget::default()).unwrap();
        outline = applied.outline;
        let Some(dirty) = applied.changed else {
            out.push(None);
            continue;
        };
        let d = derive(&outline, &styles, Lod::FULL, &limits, &budget, Some((&before.cache, dirty))).unwrap();
        assert_eq!(d.stats.work.whole, None, "{vertices} vertices, edit {n}: through the whole outline");
        if vertices < 20_000 || n % 10 == 0 {
            let fresh = derive(&outline, &styles, Lod::FULL, &limits, &budget, None).unwrap();
            assert!(same(&d, &fresh), "{vertices} vertices, edit {n}: the local derivation differs from a fresh one");
        }
        // The rings given back as stored that nothing touched are the same allocations.
        if d.stats.rings_kept == before.stats.rings_kept && d.stats.rings_kept > 0 {
            let (was, now) = (before.factors(), d.factors());
            assert!(
                was.kept_rings().iter().zip(now.kept_rings()).all(|(a, b)| std::sync::Arc::ptr_eq(a, b)),
                "{vertices} vertices, edit {n}: a kept ring was copied"
            );
        }
        out.push(Some((d.stats.work, d.stats.compared_nodes)));
        before = d;
    }
    (out, size)
}

fn counters(w: &EdgeWork, compared: u64) -> [(&'static str, u64); 10] {
    [
        ("chunks", w.chunks),
        ("samples", w.samples),
        ("displaced", w.displaced),
        ("emitted", w.emitted),
        ("segments", w.segments),
        ("cleaned", w.cleaned),
        ("nodes", w.nodes),
        ("made", w.made),
        ("kept", w.kept),
        ("compared", compared),
    ]
}

fn assert_edge_flat(vertices: i64, (small, ns): &(Vec<Option<Measured>>, usize), (large, nl): &(Vec<Option<Measured>>, usize)) {
    let more = levels(*nl).saturating_sub(levels(*ns));
    let pairs: Vec<(usize, &Measured, &Measured)> = small.iter().zip(large).enumerate().filter_map(|(n, (a, b))| Some((n, a.as_ref()?, b.as_ref()?))).collect();
    assert!(pairs.len() * 5 >= small.len() * 4, "only {} of {} edits changed the outline at both sizes", pairs.len(), small.len());
    for k in 0..10 {
        let label = counters(&EdgeWork::default(), 0)[k].0;
        let (a, b): (Vec<u64>, Vec<u64>) = pairs.iter().map(|(_, s, l)| (counters(&s.0, s.1)[k].1, counters(&l.0, l.1)[k].1)).unzip();
        let (ma, mb) = (median(a.clone()), median(b.clone()));
        let allowance = PER_LEVEL.iter().find(|(name, _)| *name == label).map_or(0, |(_, c)| *c) * more;
        if std::env::var_os("FMC_P1B_O4C_REPORT").is_some() {
            let needed = a.iter().zip(&b).map(|(&x, &y)| y.saturating_sub(x + x / 4 + 64)).max().unwrap_or(0).max(mb.saturating_sub(ma + ma / 10));
            println!(
                "{vertices} against 15k, {label}: median {ma} against {mb}; largest {} against {}; {more} levels more, allowed {allowance}, needed {needed}",
                a.iter().max().unwrap_or(&0),
                b.iter().max().unwrap_or(&0)
            );
        }
        assert!(mb * 100 <= ma * 110 + allowance * 100, "{vertices} vertices, {label}: the median grew from {ma} to {mb} ({more} levels more)");
        for ((n, _, _), (&x, &y)) in pairs.iter().zip(a.iter().zip(&b)) {
            assert!(y <= x + x / 4 + 64 + allowance, "{vertices} vertices, {label}, edit {n}: {x} against {y} ({more} levels more)");
        }
    }
}

/// P1b-M1c (F3): strokes across the first tooth of a comb owned by a polygon fill, whose edge is
/// smooth, so its straight back edge is one stored segment along the whole comb (3,648 map units
/// at 15k vertices), and strokes that cut that edge near its end. A cut makes a new segment along
/// the rest of the edge, which the checks reach along its whole length; the local derivation
/// covers it and runs again (`EdgeWork::covered`) instead of going through the whole outline. (The
/// strokes on the tooth leave the edge as it was, its corner near them without displacement, and
/// do not reach it.) Each equals a fresh derivation, bit for bit.
#[test]
fn a_local_derivation_covers_a_long_smooth_edge_its_checks_reach() {
    let (limits, budget) = (Limits::default(), EdgeBudget::default());
    let styles = styles(Some(1));
    let mut outline = stack_apply(&Outline::empty(), &comb(15_000, 0), Mode::Add, id(1), &limits, &RegionBudget::default()).unwrap().outline;
    let mut cells = region_cells(&outline, &limits).unwrap();
    let mut before = derive(&outline, &styles, Lod::FULL, &limits, &budget, None).unwrap();
    let mut covered = 0;
    for k in 0..24i64 {
        // Zigzags along the tooth's edges, 200 to 900 map units from the spine; every third across
        // the back edge, 200 to 1,000 map units from its corner.
        let path: Vec<(i64, i64)> = if k % 3 == 2 {
            let y = 200 + (k * 37) % 800;
            (0..4).map(|j| ((-200 + 50 * j) * MU, (y + if j % 2 == 0 { -30 } else { 30 }) * MU)).collect()
        } else {
            let (x, y) = (200 + (k * 97) % 600, if k % 2 == 0 { 0 } else { 128 });
            (0..4).map(|j| ((x + 90 * j) * MU, (y + if j % 2 == 0 { -30 } else { 30 }) * MU)).collect()
        };
        let mode = if k % 4 == 3 { Mode::Remove } else { Mode::Add };
        let (applied, _) = stack_apply_in(&mut cells, &stroke(&path), mode, id(k as u64 + 2), &limits, &RegionBudget::default()).unwrap();
        outline = applied.outline;
        let Some(dirty) = applied.changed else { continue };
        let d = derive(&outline, &styles, Lod::FULL, &limits, &budget, Some((&before.cache, dirty))).unwrap();
        assert_eq!(d.stats.work.whole, None, "stroke {k}: through the whole outline");
        let fresh = derive(&outline, &styles, Lod::FULL, &limits, &budget, None).unwrap();
        assert!(same(&d, &fresh), "stroke {k}: the local derivation differs from a fresh one");
        covered += d.stats.work.covered;
        before = d;
    }
    assert!(covered > 0, "no check reached the back edge: the case does not test the cover");
}
