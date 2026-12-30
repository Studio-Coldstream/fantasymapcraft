//! `geom`'s booleans stay within the working-memory bound they report before they run (#271,
//! `geom::boolean_bound`): every allocation is counted by a counting global allocator, and each
//! case runs in a process of its own (`run_test_alone`), so no other case's peak can hide its own.
//! In the child, the inputs are made first (without a boolean where the input is a region, so
//! their peak stays below the operation's), then the operation runs once under a hard limit of
//! exactly its bound above what was allocated before it: an allocation past it fails, and the
//! process aborts.
//!
//! The cases: coasts (m0's comb of jagged teeth below and above the engine's 32,000-segment column
//! threshold, the kill workload's crenellated lake coast), brush bodies (the union of a land-rough
//! stroke's hulls along a zigzag), long edges either side of the threshold (where the column
//! layout's fragments grow as n·√n), crossing edges in each split solver (random triangles,
//! crossing bars, hostile seeds), marks repeated in the columns a pair shares (#277's steep
//! serpentines and staggered rectangles) and segments the engine joins through straight-through
//! vertices (#277's figure eights), and near misses (#276: random triangles, hostile seeds and
//! near-collinear stacks of slivers, uncapped, where the bound's near-miss term is measured, not
//! proven). All ordinary bounds must be finite; the larger sliver stacks (16–22) also exceed the other terms.
//! Only the separate 200-sliver refusal tests saturation. On coasts and bodies the bound is
//! also within 4× of the peak, so it cannot have gone vacuous.
//!
//! A binary of its own, not a module of `tests/it` (AGENTS.md rule 30): a global allocator counts
//! every allocation of its process, so it must not run beside other tests.

use std::cell::RefCell;

use cap::Cap;
use fantasymapcraft_base::canon::canon_sin_cos;
use fantasymapcraft_base::{Limits, Mu, ObjectId, Seed};
use fantasymapcraft_brush::{BodyBudget, Evaluator, Spine};
use fantasymapcraft_brush_model::recipe::{
    Body, Budget, Compose, Curve, EdgeTerm, EndTaper, Hand, Input, Kind, Length, Map, MouseHand, Nib, Output, RoughStyle, Stabiliser,
};
use fantasymapcraft_brush_model::{BrushId, BrushRef, Device, Knot, Mode, Overrides, Part, RECIPE_FORMAT, Recipe, Ribbon};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GeomError, GridPoint, MultiPolygon, Polygon, Ring, boolean, boolean_bound, grow, grow_bound, loops_bound};
use serde_json::{Value, json};

#[global_allocator]
static ALLOC: Cap<std::alloc::System> = Cap::new(std::alloc::System, usize::MAX);

/// Quanta per map unit.
const MU: i64 = 1024;
/// Set in the child process that runs a case.
const CHILD: &str = "FMC_GEOM_MEMORY_CHILD";
/// The line the child reports its figures on.
const REPORT: &str = "geom-memory:";

/// One operation: a boolean of two regions, the union of loops, or a region grown (by a distance,
/// within a tolerance, in map units).
enum Work {
    Bool(MultiPolygon, MultiPolygon),
    Loops(Vec<Vec<GridPoint>>),
    /// Made in strips, on so many threads; the loops are lent to it, so not copied under a limit.
    Strips(RefCell<Vec<Vec<GridPoint>>>, usize),
    Grow(MultiPolygon, f64, f64),
}

/// Five lines of ink round a coast, crossing each other, every side of each a ring of 20,000 short edges.
fn ink() -> Vec<Vec<GridPoint>> {
    let n = 20_000i64;
    let side = |line: i64, out: i64| -> Vec<GridPoint> {
        let mut rng = Rng(line as u64 * 7 + 1);
        (0..n)
            .map(|k| {
                let (sin, cos) = canon_sin_cos(k as f64 / n as f64);
                let sway = canon_sin_cos((k * (31 + line) % n) as f64 / n as f64).0 * (20 * MU) as f64;
                let r = ((400 + 3 * line) * MU + out * 200 + rng.int(-60, 60)) as f64 + sway;
                GridPoint::new((r * cos).round() as i64, (r * sin).round() as i64)
            })
            .collect()
    };
    (0..5).flat_map(|line| [side(line, 1), side(line, -1).into_iter().rev().collect()]).collect()
}

fn region(points: Vec<GridPoint>) -> MultiPolygon {
    MultiPolygon::new([Polygon::new(Ring::new(points, &Limits::default()).unwrap(), [])])
}

/// SplitMix64, so every run makes the same shapes.
struct Rng(u64);

impl Rng {
    fn int(&mut self, lo: i64, hi: i64) -> i64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        lo + ((z ^ (z >> 31)) % (hi - lo) as u64) as i64
    }
}

/// m0's comb coast (`engine/tests/memory/m0.rs`): teeth 4,096 map units long, 128 thick, a jagged
/// vertex every 8 map units, one tooth every 256; about `vertices` vertices.
fn comb(vertices: i64) -> Vec<GridPoint> {
    let teeth = (vertices / 1026).max(1);
    let jitter = |t: i64, i: i64, salt: u64, a: i64| Rng((t as u64) << 40 ^ (i as u64) << 8 ^ salt).int(-a, a + 1);
    let mut points = Vec::new();
    for t in 0..teeth {
        points.extend((0..=512).map(|i| GridPoint::new(i * 8 * MU + jitter(t, i, 1, 2 * MU), t * 256 * MU + jitter(t, i, 2, 16 * MU))));
        points.extend((0..=512).rev().map(|i| GridPoint::new(i * 8 * MU + jitter(t, i, 3, 2 * MU), (t * 256 + 128) * MU + jitter(t, i, 4, 16 * MU))));
    }
    points.extend([GridPoint::new(-128 * MU, teeth * 256 * MU), GridPoint::new(-128 * MU, -64 * MU)]);
    points
}

/// The kill workload's lake coast (`engine/tests/it/durability/outline.rs`): a crenellated coast
/// of `vertices` vertices, one every 4 quanta, land below it, with a lake in it and an island off it.
fn lake(vertices: i64) -> MultiPolygon {
    let limits = Limits::default();
    let square = |x: i64, y: i64, s: i64| Ring::new([(x, y), (x + s, y), (x + s, y + s), (x, y + s)].map(|(x, y)| GridPoint::new(x, y)), &limits).unwrap();
    let mut points = vec![GridPoint::new(-8, -400_000), GridPoint::new(4 * vertices, -400_000)];
    points.extend((0..vertices).rev().map(|i| GridPoint::new(4 * i, (i % 2) * 32)));
    MultiPolygon::new([
        Polygon::new(Ring::new(points, &limits).unwrap(), [square(4_000, -300_000, 4_000)]),
        Polygon::new(square(-1_000_000, -300_000, 8_000), []),
    ])
}

/// A serpentine of `edges` edges whose rows run 4,096 map units across: half its edges as long as
/// it is wide.
fn serpentine(edges: i64) -> Vec<GridPoint> {
    let rows = (edges - 2) / 2;
    let mut points: Vec<GridPoint> = (0..rows)
        .flat_map(|r| {
            let (l, r_) = (GridPoint::new(0, r * 4 * MU), GridPoint::new(4096 * MU, r * 4 * MU));
            if r % 2 == 0 { [l, r_] } else { [r_, l] }
        })
        .collect();
    points.extend([GridPoint::new(-2 * MU, rows * 4 * MU), GridPoint::new(-2 * MU, -2 * MU)]);
    points
}

fn curve(points: &[[f64; 2]]) -> Curve {
    Curve { points: points.to_vec() }
}

/// The P1 land-rough brush (`brush/tests/it/main.rs`).
fn land_rough() -> Recipe {
    Recipe {
        format: RECIPE_FORMAT,
        id: BrushId::new("p1.land-rough").unwrap(),
        version: 1,
        name: "Land rough".into(),
        kind: Kind::Region,
        hand: Hand {
            dejitter: Some(0.2),
            stabiliser: Some(Stabiliser::None),
            prediction_ms: Some(8),
            mouse: MouseHand { speed_to_pressure: curve(&[[0.0, 0.2], [1.0, 1.0]]), taper_in: Length::Px(4.0), taper_out: Length::Px(8.0) },
        },
        dynamics: vec![Map { input: Input::Pressure, output: Output::Size, curve: curve(&[[0.0, 0.4], [1.0, 1.0]]) }],
        body: Body { nib: Nib::Round, size: Length::Px(40.0), min_size_ratio: 0.25, end_taper: EndTaper { length: Length::Px(30.0) } },
        edge: vec![EdgeTerm::Rough { amp: Length::Px(4.0), scale: Length::Px(28.0), octaves: 4, style: RoughStyle::Rocky }],
        lattice: None,
        deposit: None,
        compose: Compose::Unite,
        budget: Budget { max_vertices_per_mu: 65536, max_cells: 1 << 22, max_instances: 0 },
    }
}

/// The hulls whose union is the body of a land-rough stroke at 1.2 map units a pixel along a
/// zigzag of `legs` legs, each `along` map units on and `across` either side (#271's redraw is
/// 1,500 legs of 30 by 13).
fn hulls(legs: i64, along: i64, across: i64) -> Vec<Vec<GridPoint>> {
    let recipe = land_rough();
    let mut u = 0.0f64;
    let points: Vec<(i64, i64)> = (0..=legs).map(|i| (600 * MU + along * MU * i, if i % 2 == 0 { -across * MU } else { across * MU })).collect();
    let knots = points
        .iter()
        .enumerate()
        .map(|(i, &(x, y))| {
            if let Some(&(px, py)) = i.checked_sub(1).and_then(|j| points.get(j)) {
                u += (((x - px) * (x - px) + (y - py) * (y - py)) as f64).sqrt();
            }
            Knot { x, y, u: u.round() as i64, dt_ms: 8, pressure: 50_000, tilt_x: 0, tilt_y: 0, twist: 0, speed: 400_000 }
        })
        .collect();
    let ribbon = Ribbon {
        id: ObjectId::from_raw(1).unwrap(),
        brush: BrushRef { id: BrushId::new("p1.any").unwrap(), version: 1 },
        seed: Seed(7),
        hand_version: 1,
        mode: Mode::Add,
        draw_scale: 1.2,
        lattice_pitch: 0,
        device: Device::Pen,
        parts: vec![Part { knots }],
        overrides: Overrides::default(),
    };
    let (limits, budget) = (Limits::default(), BodyBudget::of(&recipe.budget));
    let evaluator = Evaluator::new(&recipe, ribbon.draw_scale, &ribbon.overrides, Mu(0.0)).unwrap();
    let spine = Spine::of_ribbon(&ribbon, evaluator.tolerance(), budget.max_chain_vertices, &limits).unwrap();
    let chain = evaluator.chain(&spine, None).unwrap();
    fantasymapcraft_brush::body::hull_loops(&chain.vertices, evaluator.tolerance().0 * MU as f64, &limits, &budget).unwrap().0
}

/// A square `side` quanta wide at (`x`, `y`).
fn square(x: i64, y: i64, side: i64) -> MultiPolygon {
    region(vec![GridPoint::new(x, y), GridPoint::new(x + side, y), GridPoint::new(x + side, y + side), GridPoint::new(x, y + side)])
}

/// A sawtooth of `teeth` teeth across `0..width` far below the other shapes (y about −300M quanta):
/// short edges that take an operation past the engine's 32,000-segment column threshold.
fn sawtooth(teeth: i64, width: i64) -> Vec<GridPoint> {
    let y = -300_000_000;
    let mut points: Vec<GridPoint> = (0..=teeth).map(|k| GridPoint::new(k * width / teeth, y + (k % 2) * 64)).collect();
    points.extend([GridPoint::new(width, y - 1000), GridPoint::new(0, y - 1000)]);
    points
}

/// #277's steep serpentines: `k` parallel long edges of slope `slope` (dy/dx), `80` quanta apart,
/// `width` wide, from `x0` along y = 0, joined top and bottom and closed below; two of them with
/// slopes 64 and 65 cross in every pair of long edges, at lattice points (one exact round).
fn steep(k: i64, slope: i64, x0: i64, width: i64) -> Vec<GridPoint> {
    let step = 80;
    let mut points = Vec::new();
    for i in 0..k {
        let (bottom, top) = (GridPoint::new(x0 + i * step, 0), GridPoint::new(x0 + i * step + width, slope * width));
        if i % 2 == 0 { points.extend([bottom, top]) } else { points.extend([top, bottom]) }
    }
    let last = points.last().copied().unwrap();
    points.extend([GridPoint::new(last.x.max(x0 + (k - 1) * step + width), -1000), GridPoint::new(x0, -1000)]);
    points
}

/// The steep serpentines of `k` long edges each, A with a sawtooth past the column threshold.
fn steep_pair(k: i64) -> Work {
    let d = (k - 1) * 80;
    let width = 65 * 2 * (k - 1) * 80;
    let limits = Limits::default();
    let ring = |points| Ring::new(points, &limits).unwrap();
    let a = MultiPolygon::new([Polygon::new(ring(steep(k, 64, 0, width)), []), Polygon::new(ring(sawtooth(32_771, d + 2 * width)), [])]);
    Work::Bool(a, region(steep(k, 65, d, width)))
}

/// #277's staggered collinear rectangles, `[i, 2²⁰ + i] × [0, 1 + i]`, all their bottoms on y = 0,
/// with a sawtooth loop past the column threshold: united as loops.
fn staggered(k: i64) -> Work {
    let mut loops: Vec<Vec<GridPoint>> =
        (0..k).map(|i| vec![GridPoint::new(i, 0), GridPoint::new((1 << 20) + i, 0), GridPoint::new((1 << 20) + i, 1 + i), GridPoint::new(i, 1 + i)]).collect();
    loops.push(sawtooth(32_771, (1 << 20) + k));
    Work::Loops(loops)
}

/// #277's figure eights through one point: `l` loops `[b, p, q, b, −q, −p]`, b the origin, p and q
/// a thin wedge at turns k/(2l) and k/(2l) + 1/(4l), radius 10⁶ quanta. Each passes straight
/// through b twice, so the engine joins its edges there into segments through b, which cross
/// every other loop's (a pair of their edges only shares the end b).
fn eights(l: i64) -> Work {
    let at = |turn: f64| {
        let (sin, cos) = fantasymapcraft_base::canon::canon_sin_cos(turn);
        GridPoint::new((1e6 * cos).round() as i64, (1e6 * sin).round() as i64)
    };
    let o = GridPoint::new(0, 0);
    let neg = |p: GridPoint| GridPoint::new(-p.x, -p.y);
    Work::Loops(
        (0..l)
            .map(|k| {
                let (p, q) = (at(k as f64 / (2 * l) as f64), at((2 * k + 1) as f64 / (4 * l) as f64));
                vec![o, p, q, o, neg(q), neg(p)]
            })
            .collect(),
    )
}

/// `loops` seeded random loops of `points` points each in a square `side` quanta wide: hostile,
/// self-crossing everywhere.
fn hostile(seed: u64, loops: usize, points: usize, side: i64) -> Work {
    let mut rng = Rng(seed);
    Work::Loops((0..loops).map(|_| (0..points).map(|_| GridPoint::new(rng.int(0, side), rng.int(0, side))).collect()).collect())
}

/// `k` slivers along one line, staggered 7 quanta apart (#276): each a triangle 100,000 quanta long
/// and one to `h` quanta high, so every pair's long sides run within `h` quanta of each other and
/// cross at a slant of a few in 50,000, off the lattice. The engine's rounding rounds cut their
/// pieces again and again along the whole stretch (a near-collinear stack).
fn slivers(k: i64, h: i64) -> Work {
    Work::Loops((0..k).map(|i| vec![GridPoint::new(i * 7, 0), GridPoint::new(i * 7 + 100_000, 0), GridPoint::new(i * 7 + 50_000, 1 + i % h)]).collect())
}

/// The inputs of `case`.
fn work(case: &str) -> Work {
    // `slivers-K` (heights one to three) or `slivers-K-H`.
    if let Some(spec) = case.strip_prefix("slivers-") {
        let (k, h) = spec.split_once('-').unwrap_or((spec, "3"));
        return slivers(k.parse().unwrap(), h.parse().unwrap());
    }
    match case {
        // The comb under a land stroke along its first tooth (the body is a union of its own, far
        // smaller than the coast's).
        "comb-32k" | "comb-64k" => {
            let vertices = if case == "comb-32k" { 31_000 } else { 64_000 };
            let body = MultiPolygon::from_loops(&hulls(6, 66, 30), &Limits::default(), &BooleanBudget::default()).unwrap();
            Work::Bool(region(comb(vertices)), body)
        }
        "lake-64k" => Work::Bool(lake(64_000), square(100_000, -40_000, 80_000)),
        "zigzag-150" => Work::Loops(hulls(150, 30, 13)),
        "zigzag-500" => Work::Loops(hulls(500, 30, 13)),
        "long-31k" => Work::Bool(region(serpentine(31_000)), square(1000 * MU, -10 * MU, 100 * MU)),
        "long-33k" => Work::Bool(region(serpentine(33_000)), square(1000 * MU, -10 * MU, 100 * MU)),
        "long-64k" => Work::Bool(region(serpentine(64_000)), square(1000 * MU, -10 * MU, 100 * MU)),
        "triangles-300" | "triangles-1000" => {
            let n = if case == "triangles-300" { 300 } else { 1000 };
            let mut rng = Rng(42);
            Work::Loops((0..n).map(|_| (0..3).map(|_| GridPoint::new(rng.int(0, 16 * MU), rng.int(0, 16 * MU))).collect()).collect())
        }
        "hostile-1" => hostile(1, 15, 100, 1 << 16),
        "hostile-2" => hostile(2, 30, 50, 1 << 20),
        "steep-100" => steep_pair(100),
        "steep-200" => steep_pair(200),
        "staggered-100" => staggered(100),
        "staggered-200" => staggered(200),
        "eights-500" => eights(500),
        // #277's halos: 20 letter-sized 64-gons, 5 map units across and 5.5 apart, grown by half a
        // unit (their halos meet); m0's comb at 64k grown by 2 units.
        "halos-20" => {
            let gon = |cx: i64| {
                let points: Vec<GridPoint> = (0..64)
                    .map(|k| {
                        let (sin, cos) = fantasymapcraft_base::canon::canon_sin_cos(k as f64 / 64.0);
                        GridPoint::new(cx + (2.5 * MU as f64 * cos).round() as i64, (2.5 * MU as f64 * sin).round() as i64)
                    })
                    .collect();
                Polygon::new(Ring::new(points, &Limits::default()).unwrap(), [])
            };
            Work::Grow(MultiPolygon::new((0..20).map(|i| gon(i * 11 * MU / 2))), 0.5, 0.05)
        }
        "comb-64k-grown" => Work::Grow(region(comb(64_000)), 2.0, 0.05),
        "saw-1" => {
            // Teeth as high as the whole shape, 2 quanta apart, over many strips, and a lake in the land below them.
            let n = 80_000;
            let mut saw: Vec<GridPoint> = (0..n).map(|i| GridPoint::new(2 * i, if i % 2 == 0 { 0 } else { 900 })).collect();
            saw.extend((0..=n / 400).rev().map(|i| GridPoint::new(800 * i, -900)));
            let lake = (0..n / 400).map(|i| GridPoint::new(800 * i + 400, -600)).chain((0..n / 400).rev().map(|i| GridPoint::new(800 * i + 400, -300)));
            Work::Strips(RefCell::new(vec![saw, lake.collect()]), 1)
        }
        "ink-1" => Work::Strips(RefCell::new(ink()), 1),
        "ink-4" => Work::Strips(RefCell::new(ink()), 4),
        "bars-100" => Work::Loops(
            (0..100)
                .flat_map(|i| {
                    let o = i * 1000;
                    let across = vec![GridPoint::new(0, o), GridPoint::new(1_000_000, o), GridPoint::new(1_000_000, o + 300), GridPoint::new(0, o + 300)];
                    let down = vec![GridPoint::new(o, 0), GridPoint::new(o + 300, 0), GridPoint::new(o + 300, 1_000_000), GridPoint::new(o, 1_000_000)];
                    [across, down]
                })
                .collect(),
        ),
        other => panic!("no case {other}"),
    }
}

/// The bound of `work` and its terms.
fn bound_of(work: &Work, budget: &BooleanBudget) -> Result<(u64, Value), GeomError> {
    let terms = |b: fantasymapcraft_geom::BooleanBound| {
        (b.bytes(), json!({ "edges": b.edges, "pairs": b.pairs, "marks": b.marks, "repeats": b.repeats, "fragments": b.fragments, "sites": b.sites }))
    };
    match work {
        Work::Bool(a, b) => boolean_bound(a, b, budget).map(terms),
        Work::Loops(loops) => loops_bound(loops, budget).map(terms),
        Work::Strips(loops, _) => loops_bound(&loops.borrow(), budget).map(terms),
        Work::Grow(region, by, tolerance) => grow_bound(region, Mu(*by), Mu(*tolerance), budget).map(|b| (b, json!({}))),
    }
}

fn run(work: &Work, budget: &BooleanBudget) -> Result<MultiPolygon, GeomError> {
    match work {
        Work::Bool(a, b) => boolean(a, b, BoolOp::Union, &Limits::default(), budget),
        Work::Loops(loops) => MultiPolygon::from_loops(loops, &Limits::default(), budget),
        Work::Strips(loops, _) => MultiPolygon::from_loops(&loops.borrow(), &Limits::default(), budget),
        Work::Grow(region, by, tolerance) => grow(region, Mu(*by), Mu(*tolerance), &Limits::default(), budget),
    }
}

/// Whether `out` is what `case` ends in when it runs: a result, except for the 1,000 random
/// triangles and the second hostile seed, which the pairing rule's regrouping refuses after the
/// engine (`RegroupOverBudget`), so their engine's peak is still real.
fn expected(case: &str, out: &Result<MultiPolygon, GeomError>) -> bool {
    match case {
        "triangles-1000" | "hostile-2" => matches!(out, Err(GeomError::RegroupOverBudget { .. })),
        c if c.starts_with("slivers-") => out.is_ok() || matches!(out, Err(GeomError::RegroupOverBudget { .. })),
        _ => out.is_ok(),
    }
}

/// The byte cap a child runs its operation with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Limit {
    /// The bound itself: the operation counts the bound too, as a capped caller's does.
    At,
    /// One byte under the bound: refused.
    Under,
    /// The bound without its near-miss term ([`fantasymapcraft_geom::BYTES_PER_SITE`] a near
    /// miss, #276): what the first round alone needs, refused where the input has near misses.
    Tight,
    /// No cap (the default): nothing is counted.
    Off,
    /// A pair budget far under the case's overlapping pairs: refused before the sweep.
    Pairs,
}

/// The variable that tells the child the bound its parent counted.
const BOUND: &str = "FMC_GEOM_MEMORY_BOUND";

/// The child: makes `case`'s inputs, then runs the operation once with `cap` under a hard limit of
/// the bound its parent counted, above what was allocated before it, and prints `{peak, total}`:
/// what it allocated at most and in all (a refused call's, for [`Limit::Under`]). The bound is
/// counted in the parent, so that its counting does not raise the high-water mark the child
/// measures from.
fn child(case: &str, cap: Limit) {
    let bound: u64 = std::env::var(BOUND).ok().and_then(|v| v.parse().ok()).expect("the parent's bound");
    let work = work(case);
    let max_bytes = match cap {
        Limit::At | Limit::Tight => bound,
        Limit::Under => bound - 1,
        Limit::Off | Limit::Pairs => u64::MAX,
    };
    let budget = if cap == Limit::Pairs {
        BooleanBudget { max_segment_pairs: 1000, ..BooleanBudget::default() }
    } else if matches!(work, Work::Grow(..)) {
        BooleanBudget { max_outline_bytes: max_bytes, ..BooleanBudget::default() }
    } else {
        BooleanBudget { max_bytes, ..BooleanBudget::default() }
    };
    let (before, high_before, total_before) = (ALLOC.allocated(), ALLOC.max_allocated(), ALLOC.total_allocated());
    ALLOC.set_limit(before.saturating_add(usize::try_from(bound).unwrap())).unwrap();
    let out = run(&work, &budget);
    ALLOC.set_limit(usize::MAX).unwrap();
    let (high, total) = (ALLOC.max_allocated(), ALLOC.total_allocated() - total_before);
    let peak = (high > high_before).then(|| high - before);
    if cap == Limit::Pairs {
        assert!(matches!(out, Err(GeomError::TooComplex { cap: 1000 })), "{case}: {:?}", out.err());
    } else if cap == Limit::Under {
        assert!(matches!(out, Err(GeomError::TooMuchMemory { needed, .. }) if needed == bound), "{case}: {:?}", out.err());
    } else if cap == Limit::Tight {
        assert!(matches!(out, Err(GeomError::TooMuchMemory { needed, cap }) if cap == bound && needed > bound && needed < u64::MAX), "{case}: {:?}", out.err());
    } else {
        assert!(expected(case, &out), "{case}: {:?}", out.err());
    }
    drop(out);
    println!("{REPORT} {}", json!({ "peak": peak, "total": total }));
}

/// The variable that tells a child process to run `case` with `cap`.
fn marker(case: &str, cap: Limit) -> String {
    format!("{CHILD}_{}_{cap:?}", case.replace('-', "_")).to_uppercase()
}

/// Runs `case` in a child process (the test `test`, alone, with `case`'s marker set) and returns its
/// peak and report: the child must exit cleanly (an allocation past the bound aborts it), its peak
/// must be known and within the bound. In a child, runs the case whose marker is set, and gives
/// `None` for every other.
fn case(test: &str, case: &str, cap: Limit) -> Option<(u64, Value)> {
    if std::env::var_os(marker(case, cap)).is_some() {
        child(case, cap);
        return None;
    }
    if std::env::vars_os().any(|(k, _)| k.to_string_lossy().starts_with(CHILD)) {
        return None;
    }
    let (bound, terms) = bound_of(&work(case), &BooleanBudget::default()).unwrap();
    assert!(bound < u64::MAX, "{case}: the bound saturated instead of guarding memory");
    let name = marker(case, cap);
    // The child's cap and hard limit: the bound, or under Tight the bound less its near-miss term.
    let given = if cap == Limit::Tight { bound - fantasymapcraft_geom::BYTES_PER_SITE * terms["sites"].as_u64().unwrap() } else { bound };
    let env = [(name.as_str(), "1".to_owned()), (BOUND, given.to_string())];
    let (code, stdout, stderr) = fantasymapcraft_testkit::kill::process::run_test_alone_with(test, &env).unwrap();
    assert_eq!(code, Some(0), "{case}: the child failed (an allocation past the bound aborts it)\n{stderr}");
    let child: Value = stdout.lines().find_map(|l| l.split_once(REPORT)).and_then(|(_, r)| serde_json::from_str(r.trim()).ok()).unwrap_or(Value::Null);
    let peak = child["peak"].as_u64().unwrap_or_else(|| panic!("{case}: no peak measured (below an earlier high-water mark)\n{stdout}"));
    let mut report = json!({ "bound": bound, "peak": peak, "total": child["total"] });
    if let (Some(r), Some(t)) = (report.as_object_mut(), terms.as_object()) {
        r.extend(t.clone());
    }
    eprintln!("{case}: peak {peak} B, bound {bound} B, bound / peak = {:.2}, {report}", bound as f64 / peak as f64);
    if !matches!(cap, Limit::Under | Limit::Tight) {
        assert!(peak <= bound, "{case}: the peak passed the bound");
    }
    Some((peak, report))
}

/// `case`, with its bound within 4× of its peak (so it cannot have gone vacuous).
fn tight(test: &str, c: &str) -> Option<Value> {
    let (peak, report) = case(test, c, Limit::At)?;
    assert!(report["bound"].as_u64().unwrap() <= 4 * peak, "{c}: the bound is past 4× the peak");
    Some(report)
}

/// Coasts: m0's comb at 31k vertices and at 64k (past the engine's 32,000-segment column threshold,
/// on short edges), and the lake coast at 64k: within the bound, the bound within 4× of the peak.
#[test]
fn coasts_stay_within_their_bound() {
    let test = "coasts_stay_within_their_bound";
    tight(test, "comb-32k");
    if let Some(report) = tight(test, "comb-64k") {
        assert!(report["fragments"].as_u64().unwrap() > 0, "the column layout was not counted");
    }
    tight(test, "lake-64k");
}

/// Brush bodies: the union of a land-rough stroke's hulls along a zigzag of 150 and of 500 legs
/// (about 30k and 100k hull edges, overlapping in four or five pairs an edge and crossing in about
/// two): within the bound, the bound within 4× of the peak.
#[test]
fn zigzag_bodies_stay_within_their_bound() {
    let test = "zigzag_bodies_stay_within_their_bound";
    if let Some(report) = tight(test, "zigzag-150") {
        assert!(report["marks"].as_u64().unwrap() > 0, "no crossings counted");
        // Its hulls meet in narrow wedges at the stroke's ends (#276): a few near misses, charged
        // and admitted at the bound.
        assert!(report["sites"].as_u64().unwrap() > 0, "no near misses counted");
    }
    tight(test, "zigzag-500");
}

/// Long edges either side of the engine's 32,000-segment threshold, and at 64k: past it, the column
/// layout holds a fragment per edge per column, about n·√n; the bound counts them and stays above
/// the peak, which grows more than tenfold for 6 % more edges.
#[test]
fn long_edges_past_the_column_threshold_stay_within_their_bound() {
    let test = "long_edges_past_the_column_threshold_stay_within_their_bound";
    let below = case(test, "long-31k", Limit::At);
    let above = tight(test, "long-33k");
    if let (Some((below, low)), Some(high)) = (below, above) {
        assert_eq!(low["fragments"], 0);
        assert!(high["fragments"].as_u64().unwrap() > 0);
        assert!(high["bound"].as_u64().unwrap() > 10 * below, "no blow-up past the threshold");
    }
    tight(test, "long-64k");
}

/// Crossing edges in each of the engine's split solvers: random triangles (about one mark a pair of
/// overlapping bounds; 900 edges, the list solver, and 3,000 near the pair cap, the tree solver),
/// crossing bars (two marks a pair) and two hostile seeds of random self-crossing loops: within the
/// bound, and within it without its near-miss term (#276), which these do not use: their later
/// rounds fit in the margins of the mark term.
#[test]
fn crossing_edges_stay_within_their_bound() {
    let test = "crossing_edges_stay_within_their_bound";
    for c in ["triangles-300", "triangles-1000", "bars-100", "hostile-1", "hostile-2"] {
        if let Some((peak, report)) = case(test, c, Limit::At) {
            assert!(report["sites"].as_u64().unwrap() < u64::MAX, "{c}: the near-miss count saturated");
            let rest = report["bound"].as_u64().unwrap() - fantasymapcraft_geom::BYTES_PER_SITE.saturating_mul(report["sites"].as_u64().unwrap());
            assert!(peak <= rest, "{c}: the peak passed the bound without its near-miss term");
        }
    }
}

/// #277 P1a: in the column layout, the engine tests a pair in every column both segments reach and
/// pushes its marks each time before it removes the repeats. Steep serpentines crossing in every
/// pair of long edges (100 and 200 of them, a sawtooth past the threshold) and staggered collinear
/// rectangles (100 and 200, through `from_loops`) push far more marks than they keep: within the
/// finite bound, which counts the repeats (including staggered-200).
#[test]
fn marks_repeated_in_shared_columns_stay_within_their_bound() {
    let test = "marks_repeated_in_shared_columns_stay_within_their_bound";
    for c in ["steep-100", "steep-200", "staggered-100", "staggered-200"] {
        if let Some((_, report)) = case(test, c, Limit::At) {
            assert!(report["repeats"].as_u64().unwrap() > report["marks"].as_u64().unwrap(), "{c}: the repeats are not counted");
        }
    }
}

/// #276: near misses, where the engine's later rounding rounds cut pieces again, uncapped (as stroke
/// commits, loads and recovery run them, with the pair cap only): random triangles in each split
/// solver, the hostile seeds, and near-collinear stacks of 10, 16 and 22 slivers of heights
/// one to three, and 20 of heights one to six. Every bound must be finite. Real peak memory stays within it; the larger sliver
/// stacks (16, 20 and 22) must exceed the bound without its near-miss term, so that term is actually tested.
#[test]
fn near_misses_stay_within_their_bound() {
    let test = "near_misses_stay_within_their_bound";
    for c in ["triangles-300", "triangles-1000", "hostile-1", "hostile-2", "slivers-10", "slivers-16", "slivers-20-6", "slivers-22"] {
        if let Some((peak, report)) = case(test, c, Limit::Off)
            && c.starts_with("slivers-")
        {
            let sites = report["sites"].as_u64().unwrap();
            assert!(sites > 0 && sites < u64::MAX, "{c}: no finite near misses counted");
            let rest = report["bound"].as_u64().unwrap() - fantasymapcraft_geom::BYTES_PER_SITE * sites;
            if c != "slivers-10" {
                assert!(peak > rest, "{c}: the near-miss term did not guard the peak");
            }
        }
    }
}

/// #276: under a cap of the bound without its near-miss term (what #277 counted), a counted stack of 22
/// slivers is refused by a finite needed value before the engine allocates; a stack of
/// 200, whose near misses are too many to count, is refused under any cap, even the 2 GB of a whole
/// edit's budget.
#[test]
fn a_near_miss_stack_past_its_cap_is_refused_before_the_engine_allocates() {
    case("a_near_miss_stack_past_its_cap_is_refused_before_the_engine_allocates", "slivers-22", Limit::Tight);
    if std::env::vars_os().any(|(k, _)| k.to_string_lossy().starts_with(CHILD)) {
        return;
    }
    let Work::Loops(loops) = work("slivers-200") else { panic!("slivers are loops") };
    let budget = BooleanBudget { max_bytes: 2 << 30, ..BooleanBudget::default() };
    assert_eq!(loops_bound(&loops, &BooleanBudget::default()).unwrap().sites, u64::MAX);
    assert!(matches!(MultiPolygon::from_loops(&loops, &Limits::default(), &budget), Err(GeomError::TooMuchMemory { .. })));
}

/// #277 P1b: `from_loops`' engine joins edges through straight-through vertices, and the joined
/// segments cross where the edges only share an end. 500 figure eights through one point: within
/// the bound, which counts the joined segments' marks.
#[test]
fn joined_segments_stay_within_their_bound() {
    if let Some((_, report)) = case("joined_segments_stay_within_their_bound", "eights-500", Limit::At) {
        assert!(report["marks"].as_u64().unwrap() > 0, "the joined segments' crossings are not counted");
    }
}

/// One byte under the bound, the operation is refused before the sweep: what it allocated at most
/// is the counting before it, a small part of the bound.
#[test]
fn an_operation_past_its_byte_cap_is_refused_before_the_engine_allocates() {
    if let Some((peak, report)) = case("an_operation_past_its_byte_cap_is_refused_before_the_engine_allocates", "long-33k", Limit::Under) {
        assert!(peak * 10 < report["bound"].as_u64().unwrap(), "the refused call allocated {peak} B");
    }
}

/// Past the pair budget, the operation is refused before the sweep (geom card invariant 3):
/// what the refused call allocated at most is the counting before it, far below what the same
/// call allocates when it runs under no pair budget.
#[test]
fn work_past_the_pair_budget_is_refused_before_the_engine_allocates() {
    let test = "work_past_the_pair_budget_is_refused_before_the_engine_allocates";
    let refused = case(test, "bars-100", Limit::Pairs);
    let runs = case(test, "bars-100", Limit::At);
    if let (Some((refused, _)), Some((runs, _))) = (refused, runs) {
        assert!(refused * 4 < runs, "refused {refused} B, runs {runs} B");
    }
}

/// Without a byte cap (the default), the bound is not counted: the operation allocates what it
/// did before #271, less in all than the same operation under a cap by at least the counting.
#[test]
fn an_operation_without_a_cap_counts_nothing() {
    let test = "an_operation_without_a_cap_counts_nothing";
    if let (Some((_, capped)), Some((_, off))) = (case(test, "comb-64k", Limit::At), case(test, "comb-64k", Limit::Off)) {
        let (capped, off, edges) = (capped["total"].as_u64().unwrap(), off["total"].as_u64().unwrap(), capped["edges"].as_u64().unwrap());
        assert!(off + 64 * edges <= capped, "uncapped {off} B, capped {capped} B");
    }
}

/// `grow`'s outline (#277 P2b): 20 letter-sized halos that meet, and m0's 64k comb grown by two
/// units, capped at their outline bound (`max_outline_bytes`) under a hard limit of it. That bound
/// is far looser than a boolean's (it bounds segments the engine makes itself); the report states
/// it against the peak.
#[test]
fn grown_regions_stay_within_their_bound() {
    let test = "grown_regions_stay_within_their_bound";
    case(test, "halos-20", Limit::At);
    case(test, "comb-64k-grown", Limit::At);
}

// A run's account (#673) ---------------------------------------------------------------------------

/// Set in the child that runs a case under an account: the case, and `at` (its cap is the account's
/// own peak) or `under` (one byte less).
const ACCOUNT_CHILD: &str = "FMC_GEOM_MEMORY_ACCOUNT_CHILD";
/// The account's peak the parent counted, which the child's cap and hard limit follow.
const ACCOUNT_PEAK: &str = "FMC_GEOM_MEMORY_ACCOUNT_PEAK";
/// The line an account case's child reports on.
const ACCOUNT_REPORT: &str = "geom-memory-account:";

/// `work` counted in `account` (`geom::boolean_counted`, `from_loops_counted`, `grow_counted`).
fn run_counted(work: &Work, account: &mut fantasymapcraft_geom::Account) -> Result<MultiPolygon, GeomError> {
    let (limits, budget) = (Limits::default(), BooleanBudget::default());
    match work {
        Work::Bool(a, b) => fantasymapcraft_geom::boolean_counted(a, b, BoolOp::Union, &limits, &budget, account),
        Work::Loops(loops) => MultiPolygon::from_loops_counted(loops, &limits, &budget, account),
        Work::Strips(loops, workers) => MultiPolygon::from_loops_beside(&mut loops.borrow_mut(), &limits, &budget, account, *workers, |_| Ok(())),
        Work::Grow(region, by, tolerance) => fantasymapcraft_geom::grow_counted(region, Mu(*by), Mu(*tolerance), &limits, &budget, account),
    }
}

/// A treatment's meter that keeps a run's account and never stops it otherwise.
struct Counted(fantasymapcraft_geom::Account);

impl fantasymapcraft_region::Meter for Counted {
    fn spend(&mut self, _steps: u64) -> bool {
        true
    }

    fn refund(&mut self, _steps: u64) {}

    fn account(&mut self) -> Option<&mut fantasymapcraft_geom::Account> {
        Some(&mut self.0)
    }
}

/// The coast table of World Parchment's look (`engine/tests/memory`'s `COAST_TABLE`): three ripples,
/// four bands of shallows and a hatched shore.
fn parchment() -> fantasymapcraft_region::CoastTreatment {
    use fantasymapcraft_region::{CoastTreatment, Hatching, Pen, Ripples, Shallows};
    let pen = |width: f64, swell: f64, wobble: f64| Pen::new(Mu(width), swell, Mu(wobble), 0.0).unwrap();
    let ripples = Ripples::new(3, Mu(3.0), Mu(3.0), 1.2, 0.5, pen(0.3, 0.4, 0.3)).unwrap();
    let shallows = Shallows::new(Mu(8.0), 4, 0.6).unwrap();
    let hatching = Hatching::new(Mu(2.0), Mu(6.0), Mu(1.0), 0.5, pen(0.25, 0.3, 0.1)).unwrap();
    CoastTreatment::new(Mu(0.5), Some(ripples), Some(shallows), Some(hatching), Seed(3)).unwrap()
}

/// An island of `n` vertices round a circle of `radius` map units, each vertex moved in or out by
/// up to two map units (a coast as rough as a generated land's at full detail).
fn island(n: i64, radius: f64) -> MultiPolygon {
    let mut rng = Rng(7);
    let points = (0..n)
        .map(|k| {
            let (sin, cos) = fantasymapcraft_base::canon::canon_sin_cos(k as f64 / n as f64);
            let r = radius * MU as f64 + rng.int(-2 * MU, 2 * MU + 1) as f64;
            GridPoint::new((r * cos).round() as i64, (r * sin).round() as i64)
        })
        .collect();
    region(points)
}

/// What an account case runs: one operation, or a coast treatment of a land (`treat-<vertices>`:
/// an [`island`] of that many vertices, an eighth of a map unit apart, under [`parchment`]'s table).
enum Run {
    Op(Work),
    Treat(MultiPolygon),
}

fn run_of(case: &str) -> Run {
    match case.strip_prefix("treat-").and_then(|n| n.parse::<i64>().ok()) {
        Some(n) => Run::Treat(island(n, n as f64 / 8.0)),
        None => Run::Op(work(case)),
    }
}

/// The treatment of `land` (full detail, the default budget), metered by `meter`.
fn treat_land(
    land: &MultiPolygon,
    meter: &mut dyn fantasymapcraft_region::Meter,
) -> Result<fantasymapcraft_region::Treated, fantasymapcraft_brush::BrushError> {
    let budget = fantasymapcraft_region::TreatmentBudget::default();
    fantasymapcraft_region::treat_metered(land, &parchment(), fantasymapcraft_region::Lod::FULL, &Limits::default(), &budget, meter)
}

/// The heap bytes of the regions a treatment keeps.
fn treated_bytes(t: &fantasymapcraft_region::Treated) -> u64 {
    let lines = t.hatching.iter().chain(&t.ripples).flat_map(|l| [&l.spine, &l.ink]);
    t.shallows.iter().map(|b| &b.area).chain(lines).map(|a| a.heap_bytes().unwrap()).sum()
}

/// What `case`'s run ends in counted in `account`: the bytes its result keeps, or whether the
/// account refused it (an operation's other refusals are checked by [`expected`]).
fn counted_outcome(case: &str, run: &Run, account: &mut fantasymapcraft_geom::Account) -> Result<u64, bool> {
    match run {
        Run::Treat(land) => {
            let mut meter = Counted(*account);
            let out = treat_land(land, &mut meter);
            *account = meter.0;
            match out {
                Ok(t) => Ok(treated_bytes(&t)),
                Err(fantasymapcraft_brush::BrushError::Geom(GeomError::TooMuchMemory { .. })) => Err(true),
                Err(e) => panic!("{case}: {e:?}"),
            }
        }
        Run::Op(work) => match run_counted(work, account) {
            Ok(region) => Ok(region.heap_bytes().unwrap()),
            Err(GeomError::TooMuchMemory { .. }) => Err(true),
            other => {
                assert!(expected(case, &other), "{case}: {:?}", other.err());
                Err(false)
            }
        },
    }
}

/// The child of an account case: `case`'s inputs made, the allocator's high-water mark brought up
/// to what it holds (so the run's own peak is measured from there), then the run counted in an
/// account capped at `cap` under a hard limit of `cap` above what was allocated: an allocation past
/// what the account let it hold aborts the process. Reports what it allocated at most, whether it
/// was refused, and what the account held after it, besides its result.
fn account_child(case: &str, cap: u64) {
    let run = run_of(case);
    let pad: Vec<u8> = Vec::with_capacity(ALLOC.max_allocated().saturating_sub(ALLOC.allocated()));
    let (before, high_before) = (ALLOC.allocated(), ALLOC.max_allocated());
    let mut account = fantasymapcraft_geom::Account::new(cap);
    ALLOC.set_limit(before.saturating_add(usize::try_from(cap).unwrap())).unwrap();
    let out = counted_outcome(case, &run, &mut account);
    ALLOC.set_limit(usize::MAX).unwrap();
    let peak = ALLOC.max_allocated().saturating_sub(high_before);
    drop(pad);
    let refused = out == Err(true);
    let left = account.held() - out.unwrap_or(0);
    println!("{ACCOUNT_REPORT} {}", json!({ "peak": peak, "refused": refused, "left": left }));
}

/// Runs `case` counted in an account, each run in a child process of its own under a hard limit of
/// its cap: capped at the account's own peak (counted here first, uncapped), it must give what it
/// gives uncounted, its allocations never past what the account held; one byte under, and at a
/// sixteenth, a quarter and a half of the peak and at each of `caps` under it, it must be refused,
/// allocating nothing past the cap and leaving nothing counted; strips may be made another way
/// instead, within the same cap. Gives the account's peak and the
/// allocator's (`None` in a child).
fn account_case(test: &str, case: &str, caps: &[u64]) -> Option<(u64, u64)> {
    let marker = |how: &str| format!("{case}:{how}");
    if let Ok(spec) = std::env::var(ACCOUNT_CHILD) {
        let peak: u64 = std::env::var(ACCOUNT_PEAK).ok().and_then(|v| v.parse().ok()).expect("the parent's peak");
        if spec == marker("at") {
            account_child(case, peak);
        } else if spec == marker("under") {
            account_child(case, peak - 1);
        } else if let Some(cap) = spec.strip_prefix(&marker("cap-")).and_then(|c| c.parse().ok()) {
            account_child(case, cap);
        }
        return None;
    }
    if std::env::vars_os().any(|(k, _)| k.to_string_lossy().starts_with(CHILD)) {
        return None;
    }
    let mut account = fantasymapcraft_geom::Account::new(u64::MAX);
    match run_of(case) {
        Run::Op(work) => {
            let counted = run_counted(&work, &mut account);
            assert!(expected(case, &counted), "{case}: {:?}", counted.as_ref().err());
            assert_eq!(counted.ok(), run(&work, &BooleanBudget::default()).ok(), "{case}: counting changed the result");
        }
        Run::Treat(land) => {
            let mut meter = Counted(account);
            let counted = treat_land(&land, &mut meter).unwrap();
            account = meter.0;
            assert_eq!(counted, treat_land(&land, &mut fantasymapcraft_region::Unmetered).unwrap(), "{case}: counting changed the treatment");
        }
    }
    // Strips short of room side by side are made one after another, and short of that the whole at once: refused only where
    // no way finds room.
    let another_way = matches!(run_of(case), Run::Op(Work::Strips(..)));
    let counted = account.peak();
    assert!(counted < u64::MAX, "{case}: the account saturated");
    let child = |how: &str| {
        let env = [(ACCOUNT_CHILD, marker(how)), (ACCOUNT_PEAK, counted.to_string())];
        let (code, stdout, stderr) = fantasymapcraft_testkit::kill::process::run_test_alone_with(test, &env).unwrap();
        assert_eq!(code, Some(0), "{case} {how}: the child failed (an allocation past the account's cap aborts it)\n{stderr}");
        stdout.lines().find_map(|l| l.split_once(ACCOUNT_REPORT)).and_then(|(_, r)| serde_json::from_str::<Value>(r.trim()).ok()).unwrap_or(Value::Null)
    };
    let at = child("at");
    let under = child("under");
    assert_eq!(at["refused"], false, "{case}: refused at the account's own peak");
    assert!(under["refused"] == true || another_way, "{case}: not refused one byte under the account's peak");
    assert_eq!(under["left"], 0, "{case}: a refused operation left something counted");
    // Far under the peak too (Codex's review of #684): a refusal anywhere in the run, before each
    // buffer it was for, never an allocation past the cap.
    for cap in [counted / 16, counted / 4, counted / 2].into_iter().chain(caps.iter().copied().filter(|&c| c < counted)) {
        let short = child(&format!("cap-{cap}"));
        assert!(short["refused"] == true || another_way, "{case}: not refused at {cap} B, under the account's peak {counted} B");
        assert_eq!(short["left"], 0, "{case}: refused at {cap} B, it left something counted");
    }
    let peak = at["peak"].as_u64().unwrap();
    eprintln!("{case}: allocated at most {peak} B, the account {counted} B: account / peak = {:.2}", counted as f64 / peak as f64);
    Some((counted, peak))
}

/// #673: on the cases above (coasts, brush bodies, long edges, crossing edges, repeated marks,
/// joined segments, grown regions), each counted in a run's account capped at the account's own
/// peak under a hard limit of it, every allocation stays within what the account held at that
/// moment; one byte under, and far under (a sixteenth, a quarter and a half of the peak, and
/// `treat-8000` at 400,000 B), the run is refused before it allocates past the cap, never aborted
/// by the hard limit, with nothing left counted. The account's peak is at most four times the allocator's on coasts, bodies and
/// grown regions (as the boolean bound is held on coasts and bodies), and six times elsewhere (the
/// figure eights' boolean bound is five times their peak). Grown regions included: their outline
/// is counted on its own segments, where `grow_bound` is hundreds of times the peak.
#[test]
fn a_runs_account_holds_what_it_allocates_and_refuses_cleanly_past_its_cap() {
    let test = "a_runs_account_holds_what_it_allocates_and_refuses_cleanly_past_its_cap";
    let cases = [
        ("comb-32k", 4),
        ("comb-64k", 4),
        ("lake-64k", 4),
        ("zigzag-150", 4),
        ("zigzag-500", 4),
        ("halos-20", 4),
        ("comb-64k-grown", 4),
        ("saw-1", 4),
        ("ink-1", 4),
        ("ink-4", 8),
        ("treat-2000", 4),
        ("treat-8000", 4),
        ("long-31k", 6),
        ("long-33k", 6),
        ("triangles-300", 6),
        ("bars-100", 6),
        ("hostile-1", 6),
        ("steep-100", 6),
        ("staggered-100", 6),
        ("eights-500", 6),
    ];
    for (c, times) in cases {
        // Codex's case in its review of #684: smoothing allocated past this cap before it refused.
        let caps: &[u64] = if c == "treat-8000" { &[400_000] } else { &[] };
        if let Some((counted, peak)) = account_case(test, c, caps) {
            assert!(counted <= times * peak, "{c}: the account's peak {counted} is past {times} times the allocator's {peak}");
        }
    }
}

// The region index under a byte cap (D146, deep edits PR 1) --------------------------------------

/// Set in the child process that runs an index case: `build:<cap>` or `insert:<allowance>`.
const INDEX_CHILD: &str = "FMC_GEOM_MEMORY_INDEX_CHILD";
/// The line an index case's child reports on.
const INDEX_REPORT: &str = "geom-memory-index:";
/// What an index operation's own working buffers may take beside the cap under the hard limit: the
/// paths it walks and the cells and blocks of one edge, and a small change's maps (geom card
/// invariant 9: they are not under the cap). Not the index's arenas, which the cap holds.
const INDEX_SLACK: u64 = 64 << 10;

/// A ring of exactly 2¹⁵ vertices (a crenellated coast closed below), so that its index's slot
/// arenas are full: one more vertex doubles them, a megabyte at once.
fn full_ring() -> MultiPolygon {
    let n = (1i64 << 15) - 2;
    let mut points = vec![GridPoint::new(-8, -400_000), GridPoint::new(4 * n, -400_000)];
    points.extend((0..n).rev().map(|i| GridPoint::new(4 * i, (i % 2) * 32)));
    region(points)
}

fn index_size() -> fantasymapcraft_geom::CellSize {
    fantasymapcraft_geom::CellSize::new(16).unwrap()
}

/// The child of an index case: under a hard limit of the cap (for a build) or of the allowance
/// beyond the index's bytes (for an insert of a small ring far away), plus [`INDEX_SLACK`], above
/// what was allocated before it; reports whether it was refused, with its need, and its peak.
fn index_child(spec: &str) {
    use fantasymapcraft_geom::{CellIndex, Stretch};
    let limits = Limits::default();
    let (what, bytes) = spec.split_once(':').unwrap();
    let bytes: u64 = bytes.parse().unwrap();
    if what == "sequence" {
        return index_sequence(bytes);
    }
    let ring = full_ring();
    let square = square(0, 1_000_000, 4_096);
    let mut index = (what == "insert").then(|| CellIndex::build_telling(&ring, index_size(), &limits).unwrap().0);
    if let Some(index) = &mut index {
        index.set_cap(Some(index.heap_bytes() + bytes));
    }
    let (before, high_before) = (ALLOC.allocated(), ALLOC.max_allocated());
    ALLOC.set_limit(before + usize::try_from(bytes + INDEX_SLACK).unwrap()).unwrap();
    let out = match &mut index {
        None => CellIndex::build_capped(&ring, index_size(), &limits, Some(bytes)).map(|(built, _)| built.heap_bytes()),
        Some(index) => {
            let points = square.rings().next().unwrap().points().to_vec();
            index.replace(&[], &[Stretch::Closed(points)], &limits).map(|_| index.heap_bytes())
        }
    };
    ALLOC.set_limit(usize::MAX).unwrap();
    let high = ALLOC.max_allocated();
    let peak = (high > high_before).then(|| high - before);
    let (ok, needed, cap) = match out {
        Ok(_) => (true, 0, 0),
        Err(GeomError::TooMuchMemory { needed, cap }) => (false, needed, cap),
        Err(e) => panic!("{spec}: {e:?}"),
    };
    let spoiled = index.as_ref().is_some_and(CellIndex::is_spoiled);
    println!("{INDEX_REPORT} {}", json!({ "ok": ok, "needed": needed, "cap": cap, "peak": peak, "spoiled": spoiled }));
}

/// Runs the index case `spec` in a child process of `test`; its report. The child must exit
/// cleanly: an allocation past its hard limit aborts it.
fn index_case(test: &str, spec: &str) -> Option<Value> {
    if let Ok(spec) = std::env::var(INDEX_CHILD) {
        index_child(&spec);
        return None;
    }
    let (code, stdout, stderr) = fantasymapcraft_testkit::kill::process::run_test_alone_with(test, &[(INDEX_CHILD, spec.to_owned())]).unwrap();
    assert_eq!(code, Some(0), "{spec}: the child failed (an allocation past its cap aborts it)\n{stderr}");
    let report: Value = stdout.lines().find_map(|l| l.split_once(INDEX_REPORT)).and_then(|(_, r)| serde_json::from_str(r.trim()).ok()).unwrap_or(Value::Null);
    eprintln!("{spec}: {report}");
    Some(report)
}

/// D146 (deep edits PR 1): a region index built under a byte cap grows its arenas only after
/// checking the cap with the new buffer beside the old one. Under a hard limit of the cap (and
/// [`INDEX_SLACK`] for its working buffers), the build at the least cap it passes succeeds, holding
/// at most that cap; one byte under it, it is refused at the growth that would pass the cap
/// (`TooMuchMemory` with that growth's need, the least cap) and allocates nothing past the limit.
#[test]
fn a_capped_index_build_refuses_at_its_first_growth_past_the_cap_and_allocates_nothing_past_it() {
    use fantasymapcraft_geom::CellIndex;
    let test = "a_capped_index_build_refuses_at_its_first_growth_past_the_cap_and_allocates_nothing_past_it";
    if std::env::var_os(INDEX_CHILD).is_some() {
        index_case(test, "");
        return;
    }
    let (ring, limits) = (full_ring(), Limits::default());
    let passes = |cap: u64| CellIndex::build_capped(&ring, index_size(), &limits, Some(cap)).is_ok();
    let (mut lo, mut hi) = (0u64, 1u64 << 32);
    assert!(passes(hi) && !passes(lo));
    while hi - lo > 1 {
        let mid = lo + (hi - lo) / 2;
        if passes(mid) { hi = mid } else { lo = mid }
    }
    let uncapped = CellIndex::build_telling(&ring, index_size(), &limits).unwrap().0.heap_bytes();
    assert!(hi >= uncapped, "the least cap {hi} is below what the index holds ({uncapped})");
    let at = index_case(test, &format!("build:{hi}")).unwrap();
    assert_eq!(at["ok"], true, "built at the least cap: {at}");
    let under = index_case(test, &format!("build:{lo}")).unwrap();
    assert_eq!((under["ok"].as_bool(), under["cap"].as_u64(), under["needed"].as_u64()), (Some(false), Some(lo), Some(hi)), "refused one byte under: {under}");
}

/// D146 (deep edits PR 1): an insert into a capped index (a small ring added to the index of a ring
/// whose slot arenas are full, so that it must double them) grows only within the cap. Allowed
/// nothing beyond what the index holds, it is refused with `TooMuchMemory` past the cap, leaves the
/// index spoiled, and allocates nothing past the hard limit (the doubling, a megabyte, is not
/// made); allowed four megabytes, it is made.
#[test]
fn a_capped_index_insert_refuses_at_its_first_growth_past_the_cap_and_allocates_nothing_past_it() {
    let test = "a_capped_index_insert_refuses_at_its_first_growth_past_the_cap_and_allocates_nothing_past_it";
    let Some(under) = index_case(test, "insert:0") else { return };
    assert!(under["ok"] == false && under["needed"].as_u64() > under["cap"].as_u64() && under["spoiled"] == true, "refused: {under}");
    let at = index_case(test, &format!("insert:{}", 4u64 << 20)).unwrap();
    assert_eq!(at["ok"], true, "made within four megabytes: {at}");
}

/// What one insert of [`index_sequence`] may take beside the index's cap: the change's own maps
/// and lists for a ring of 500 vertices, which follow the change, not the index, and are not under
/// its cap (geom card invariant 9: about 196 bytes per changed vertex, so about 98 KB here;
/// the slack is that need with a third to spare, not a multiple of it).
const CHANGE_SLACK: u64 = 128 << 10;

/// The child of the sequence case: the index of [`full_ring`] built under a cap far above it (so
/// its arenas grow through the capped path), its real bytes read from the allocator, then capped
/// at those bytes and `allowance` more and given rings of 500 vertices far apart, one after
/// another, until one is refused, under a hard limit of that cap (and [`CHANGE_SLACK`]) above what
/// was allocated before the build. Reports the rings made and whether one was refused.
fn index_sequence(allowance: u64) {
    use fantasymapcraft_geom::{CellIndex, Stretch};
    let limits = Limits::default();
    let ring = full_ring();
    let zigzag = |k: i64| -> Vec<GridPoint> {
        let (x, y) = (-500_000_000 + k * 5_000_000, 10_000_000);
        let mut points: Vec<GridPoint> = (0..498).map(|i| GridPoint::new(x + 4 * i, y + (i % 2) * 32)).collect();
        points.extend([GridPoint::new(x + 4 * 497, y + 400_000), GridPoint::new(x, y + 400_000)]);
        region(points).rings().next().unwrap().points().to_vec()
    };
    let rings: Vec<Vec<GridPoint>> = (1..200).map(zigzag).collect();
    let before = ALLOC.allocated();
    let (mut index, _) = CellIndex::build_capped(&ring, index_size(), &limits, Some(u64::MAX / 2)).unwrap();
    let real = u64::try_from(ALLOC.allocated() - before).unwrap();
    let kept = index.heap_bytes();
    index.set_cap(Some(real + allowance));
    ALLOC.set_limit(before + usize::try_from(real + allowance + CHANGE_SLACK).unwrap()).unwrap();
    let (mut made, mut refused) = (0, false);
    for (k, points) in rings.into_iter().enumerate() {
        match index.replace(&[], &[Stretch::Closed(points)], &limits) {
            Ok(_) => made += 1,
            Err(GeomError::TooMuchMemory { .. }) => {
                refused = true;
                break;
            }
            Err(e) => panic!("ring {k}: {e:?}"),
        }
    }
    ALLOC.set_limit(usize::MAX).unwrap();
    println!("{INDEX_REPORT} {}", json!({ "made": made, "refused": refused, "real": real, "kept": kept }));
}

/// Codex's review of deep edits PR 1, P1: an index built under a cap and then grown, ring after
/// ring, within a cap of its real bytes (read from the allocator) and four megabytes more, under a
/// hard allocator limit of that cap: it makes rings until one would pass the cap, which is refused,
/// and never allocates past the limit (a kept count that missed the capped path's growth would let
/// it). The kept count after the build is its real bytes.
#[test]
fn a_capped_index_grown_after_its_build_stays_within_its_cap() {
    let test = "a_capped_index_grown_after_its_build_stays_within_its_cap";
    let Some(report) = index_case(test, &format!("sequence:{}", 4u64 << 20)) else { return };
    assert!(report["refused"] == true && report["made"].as_u64() > Some(0), "rings made, then one refused: {report}");
    assert_eq!(report["kept"], report["real"], "the kept count after the build is its real bytes: {report}");
}
