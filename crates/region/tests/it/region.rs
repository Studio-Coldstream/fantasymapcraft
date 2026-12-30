//! The land region (P1 PR 5): the append-only stack and its owners against B.4's rules evaluated
//! directly, locality, the speculative outline, and the rough edge's topology, level of detail and
//! incremental derivation.

use std::collections::{BTreeMap, BTreeSet};

use craft_testkit::hostile::{HammerConfig, hammer};
use fantasymapcraft_base::{Explain, Limits, Mu, ObjectId, Seed, blake3};
use fantasymapcraft_brush::{BodyBudget, BrushError, Evaluator, IncrementalChain, Spine, ribbon_body};
use fantasymapcraft_brush_model::recipe::{EdgeTerm, Length, RoughStyle};
use fantasymapcraft_brush_model::{BrushId, BrushRef, Device, Mode, Outline, Overrides, Owner, OwnerInterval, PolygonEntry};
use fantasymapcraft_geom::{BooleanBudget, GeomError, GridPoint, GridRect, MultiPolygon, Ring};
use fantasymapcraft_marks::Look;
use fantasymapcraft_region::edge::amp_max;
use fantasymapcraft_region::{
    Applied, Detailed, EdgeBudget, EdgeChange, EdgeStyle, Lod, RegionBudget, Speculative, SpeculativeFrame, apply_polygon, apply_ribbon, boundary_samples,
    derive, edge_influence, stack_apply,
};

use crate::{Q, inside, knots, land_rough, ribbon, solid_rough, spiral};

const VECTORS: &str = include_str!("../../testdata/region_edge_vectors.json");

fn id(n: usize) -> ObjectId {
    ObjectId::from_raw(n as u64).unwrap()
}

fn poly(points: &[(i64, i64)]) -> MultiPolygon {
    let ring: Vec<GridPoint> = points.iter().map(|&(x, y)| GridPoint::new(x, y)).collect();
    MultiPolygon::from_loops(&[ring], &Limits::default(), &BooleanBudget::default()).unwrap()
}

fn rect(x0: i64, y0: i64, x1: i64, y1: i64) -> MultiPolygon {
    poly(&[(x0, y0), (x1, y0), (x1, y1), (x0, y1)])
}

/// The body of a Land-rough stroke through `points` (quanta).
fn stroke(points: &[(i64, i64)]) -> MultiPolygon {
    let recipe = land_rough();
    ribbon_body(&ribbon(knots(points, |_| 50_000), 1.0, Device::Pen), &recipe, Mu(0.0), None, &Limits::default(), &BodyBudget::of(&recipe.budget)).unwrap()
}

/// A stack built entry by entry: entry `i` is owned by object `i + 1`.
#[derive(Clone, Default)]
struct Stack {
    outline: Outline,
    entries: Vec<(MultiPolygon, Mode)>,
}

impl Stack {
    fn push(&mut self, body: MultiPolygon, mode: Mode) -> Applied {
        let applied = stack_apply(&self.outline, &body, mode, id(self.entries.len() + 1), &Limits::default(), &RegionBudget::default()).unwrap();
        applied.outline.validate(&Limits::default()).unwrap();
        self.outline = applied.outline.clone();
        self.entries.push((body, mode));
        applied
    }

    fn of(entries: Vec<(MultiPolygon, Mode)>) -> Self {
        let mut stack = Self::default();
        entries.into_iter().for_each(|(body, mode)| drop(stack.push(body, mode)));
        stack
    }

    /// B.4's `top`: the topmost entry covering `p`, from 1; 0 for none.
    fn top(&self, p: GridPoint) -> usize {
        self.entries.iter().rposition(|(body, _)| inside(body, p)).map_or(0, |i| i + 1)
    }

    /// Whether `p` is farther than `d` quanta from every edge of every body.
    fn clear_of_sources(&self, p: GridPoint, d: f64) -> bool {
        self.entries.iter().all(|(body, _)| clear_of(body, p, d))
    }
}

fn norm(x: f64, y: f64) -> f64 {
    (x * x + y * y).sqrt()
}

fn clear_of(region: &MultiPolygon, p: GridPoint, d: f64) -> bool {
    region.rings().flat_map(Ring::edges).all(|(a, b)| {
        let (ex, ey, px, py) = ((b.x - a.x) as f64, (b.y - a.y) as f64, (p.x - a.x) as f64, (p.y - a.y) as f64);
        let t = ((px * ex + py * ey) / (ex * ex + ey * ey)).clamp(0.0, 1.0);
        norm(px - t * ex, py - t * ey) > d
    })
}

/// Every span as the piece of boundary it owns: from its start to the next span's.
fn pieces(outline: &Outline) -> Vec<(GridPoint, GridPoint, OwnerInterval)> {
    let ring = |spans: &Vec<_>| -> Vec<_> {
        spans.iter().zip(spans.iter().cycle().skip(1)).map(|(s, n): (&fantasymapcraft_brush_model::OwnerSpan, _)| (s.from, n.from, s.interval)).collect()
    };
    outline.to_spans().iter().flat_map(ring).collect()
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

/// A seeded stack of polygon fills and land strokes, adding and removing, some on a shared grid
/// so that boundaries coincide.
fn random_stack(seed: u64, entries: usize) -> Stack {
    let mut rng = Rng(seed);
    let mut stack = Stack::default();
    for _ in 0..entries {
        let snap = rng.next().is_multiple_of(2);
        let point = |rng: &mut Rng| {
            let (x, y) = (rng.range(-200 * Q, 200 * Q), rng.range(-200 * Q, 200 * Q));
            if snap { (x / (50 * Q) * 50 * Q, y / (50 * Q) * 50 * Q) } else { (x, y) }
        };
        let body = match rng.next() % 3 {
            0 => {
                let (x, y) = point(&mut rng);
                rect(x, y, x + 50 * Q * rng.range(1, 4), y + 50 * Q * rng.range(1, 4))
            }
            1 => poly(&[point(&mut rng), point(&mut rng), point(&mut rng)]),
            _ => stroke(&[point(&mut rng), point(&mut rng), point(&mut rng)]),
        };
        let mode = if rng.next().is_multiple_of(3) { Mode::Remove } else { Mode::Add };
        stack.push(body, mode);
    }
    stack
}

/// The stack rule and the edge-owner rule of B.4, evaluated directly on the bodies at points away
/// from every source edge, agree with the stored outline and its spans; and every span names the
/// body edge it lies on.
#[test]
fn the_outline_and_its_owners_follow_the_stack_rules() {
    let (mut members, mut owners) = (0, 0);
    // Seeded stacks, and the corpus whose outlines are recorded as hashes.
    let seeded = (0..10).map(|seed| (format!("seed {seed}"), random_stack(seed, 9)));
    for (seed, stack) in seeded.chain(corpus().into_iter().map(|(name, stack)| (name.to_owned(), stack))) {
        let region = stack.outline.to_region();
        for i in 0..40 {
            for j in 0..40 {
                let p = GridPoint::new(-260 * Q + i * 13 * Q + 7, -260 * Q + j * 13 * Q + 3);
                if stack.clear_of_sources(p, 2.0) {
                    let top = stack.top(p);
                    assert_eq!(inside(&region, p), top > 0 && stack.entries[top - 1].1 == Mode::Add, "seed {seed}: membership at {p:?}");
                    members += 1;
                }
            }
        }
        for (a, b, interval) in pieces(&stack.outline) {
            let Owner::Entry(owner) = interval.owner else { panic!("no base here") };
            let index = (1..=stack.entries.len()).find(|&n| id(n) == owner).expect("an entry of the stack") - 1;
            // The span lies on the body edge it names, from t[0] to t[1].
            let (s0, s1) = stack.entries[index].0.rings().flat_map(Ring::edges).nth(interval.segment as usize).expect("a segment of the owner's body");
            for (p, t) in [(a, interval.t[0]), (b, interval.t[1])] {
                let (x, y) = (s0.x as f64 + t * (s1.x - s0.x) as f64, s0.y as f64 + t * (s1.y - s0.y) as f64);
                assert!(
                    norm(x - p.x as f64, y - p.y as f64) <= 8.0,
                    "seed {seed}: span end {p:?} is not at t = {t} of segment {} of entry {index}",
                    interval.segment
                );
            }
            // The owner is the higher of the two point owners beside the span's middle.
            let (ex, ey) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
            let len = norm(ex, ey);
            let side =
                |s: f64| GridPoint::new(((a.x + b.x) as f64 / 2.0 - s * ey / len).round() as i64, ((a.y + b.y) as f64 / 2.0 + s * ex / len).round() as i64);
            let (left, right) = (side(4.0), side(-4.0));
            if len > 12.0 && stack.clear_of_sources(left, 2.0) && stack.clear_of_sources(right, 2.0) && inside(&region, left) != inside(&region, right) {
                assert_eq!(index + 1, stack.top(left).max(stack.top(right)), "seed {seed}: owner of the span {a:?} to {b:?}");
                owners += 1;
            }
        }
    }
    assert!(members > 5000 && owners > 300, "the oracle checked {members} points and {owners} spans");
}

/// Coincident boundaries go to the later entry, a stroke changes nothing outside its dirty area,
/// and an entry that changes nothing says so.
#[test]
fn locality_stack_order_and_no_change() {
    let mut stack = Stack::of(vec![
        (rect(-300 * Q, -300 * Q, -100 * Q, -100 * Q), Mode::Add),
        (rect(100 * Q, 100 * Q, 300 * Q, 300 * Q), Mode::Add),
        (stroke(&[(150 * Q, 90 * Q), (220 * Q, 60 * Q), (330 * Q, 150 * Q)]), Mode::Add),
    ]);
    let before = stack.outline.clone();

    // Land on land: nothing changes, and the outline is the old one.
    let inner = stack.push(rect(-250 * Q, -250 * Q, -150 * Q, -150 * Q), Mode::Add);
    assert!(!inner.is_change() && inner.changed.is_none() && inner.outline == before);
    // Water on open water, too.
    assert!(!stack.push(rect(-50 * Q, -50 * Q, 50 * Q, 50 * Q), Mode::Remove).is_change());

    // A stroke at one island leaves every span outside its dirty area as it was.
    let applied = stack.push(stroke(&[(-320 * Q, -200 * Q), (-280 * Q, -330 * Q), (-200 * Q, -310 * Q)]), Mode::Add);
    let dirty = applied.dirty.unwrap();
    assert!(applied.geometry_changed);
    let outside = |o: &Outline| -> BTreeSet<String> {
        pieces(o).iter().filter(|(a, b, _)| !GridRect::new(*a, *b).intersects(&dirty)).map(|p| format!("{p:?}")).collect()
    };
    assert!(outside(&before).len() > 20 && outside(&before) == outside(&applied.outline), "spans outside the dirty area changed");

    // The same fill again: no vertex moves, and its edges change owner to the later entry.
    let again = stack.push(rect(100 * Q, 100 * Q, 300 * Q, 300 * Q), Mode::Add);
    assert!(!again.geometry_changed && again.owners_changed);
    let latest = Owner::Entry(id(stack.entries.len()));
    let on_fill = |p: GridPoint| [p.x, p.y].iter().any(|&c| c == 100 * Q || c == 300 * Q);
    for (a, b, interval) in pieces(&again.outline) {
        if on_fill(a) && on_fill(b) && a.x >= 100 * Q && a.y >= 100 * Q && (a.x == b.x || a.y == b.y) {
            assert_eq!(interval.owner, latest, "the coincident edge {a:?} to {b:?} belongs to the later entry");
        }
    }
    assert!(again.outline.owners().any(|o| o == latest));
}

fn sealed_and_frames(all: &[fantasymapcraft_brush_model::Knot], chunk: usize, committed: &Outline) -> (BTreeMap<usize, SpeculativeFrame>, SpeculativeFrame) {
    let (recipe, limits) = (land_rough(), Limits::default());
    let budget = BodyBudget::of(&recipe.budget);
    let evaluator = Evaluator::new(&recipe, 1.0, &Overrides::default(), Mu(0.0)).unwrap();
    let spine = Spine::new(evaluator.tolerance(), budget.max_chain_vertices, &limits).unwrap();
    let mut chain = IncrementalChain::new(evaluator.clone(), spine);
    let mut speculative = Speculative::new(committed.clone(), id(9), Mode::Add, &recipe, &evaluator, &limits, budget).unwrap();
    let (mut frames, mut fed) = (BTreeMap::new(), 0);
    for knots in all.chunks(chunk) {
        chain.push(knots, None).unwrap();
        fed += knots.len();
        let tail = chain.tail(&[], None).unwrap();
        frames.insert(fed, speculative.frame(chain.stable_vertices(), &tail).unwrap());
    }
    chain.finish(None).unwrap();
    (frames, speculative.frame(chain.stable_vertices(), &[]).unwrap())
}

/// The largest distance, in quanta, from a vertex of either region's boundary to the other
/// region's boundary: what is measured between a speculative outline and the committed one.
fn boundary_gap(a: &MultiPolygon, b: &MultiPolygon) -> f64 {
    let one_way = |from: &MultiPolygon, to: &MultiPolygon| {
        let edges: Vec<(GridPoint, GridPoint)> = to.rings().flat_map(Ring::edges).collect();
        let to_boundary = |p: GridPoint| {
            edges.iter().fold(f64::INFINITY, |least, &(a, b)| {
                let (ex, ey, px, py) = ((b.x - a.x) as f64, (b.y - a.y) as f64, (p.x - a.x) as f64, (p.y - a.y) as f64);
                let t = ((px * ex + py * ey) / (ex * ex + ey * ey)).clamp(0.0, 1.0);
                least.min(norm(px - t * ex, py - t * ey))
            })
        };
        from.rings().flat_map(|r| r.points()).map(|&p| to_boundary(p)).fold(0.0, f64::max)
    };
    one_way(a, b).max(one_way(b, a))
}

/// The speculative outline is the same however the knots are batched. At seal it is a preview of
/// the committed outline, not the committed outline: the distance between their boundaries is
/// measured, for a loop and for a stroke that passes over itself in every block, and stays within
/// a quantum for each snapped union the frame reports (review of #59, finding 4: the bound is
/// not a constant, and a frame says how many unions it has been through).
#[test]
fn the_speculative_outline_does_not_depend_on_batching_and_ends_near_the_committed_one() {
    let committed = Stack::of(vec![(rect(-100 * Q, -100 * Q, 100 * Q, 100 * Q), Mode::Add)]).outline;
    let turn = spiral(60, 1.3, 150.0 * Q as f64);
    let (single, sealed) = sealed_and_frames(&turn, 1, &committed);
    for chunk in [4, 7, 60] {
        let (frames, end) = sealed_and_frames(&turn, chunk, &committed);
        for (fed, frame) in &frames {
            assert!(frame == &single[fed], "in batches of {chunk}, the frame after {fed} knots differs");
        }
        assert!(end == sealed);
    }
    assert!(single.values().all(|f| f.applied.geometry_changed) && single[&20].body != single[&40].body);

    // Back and forth over the same ground, each pass half a stroke's width from the last.
    let scribble: Vec<(i64, i64)> = (0..90).map(|i| (if i % 2 == 0 { -120 * Q } else { 120 * Q }, (i - 45) * 3 * Q)).collect();
    let scribble = knots(&scribble, |_| 50_000);
    let (recipe, limits) = (land_rough(), Limits::default());
    let mut unions = Vec::new();
    for (name, all) in [("a loop", turn), ("a scribble", scribble)] {
        let (frames, sealed) = sealed_and_frames(&all, 5, &committed);
        let mut whole = ribbon(all, 1.0, Device::Pen);
        whole.id = id(9);
        let commit = apply_ribbon(&committed, &whole, &recipe, Mu(0.0), None, &limits, &BodyBudget::of(&recipe.budget)).unwrap();
        let gap = boundary_gap(&sealed.applied.outline.to_region(), &commit.outline.to_region());
        println!("{name}: {} unions, the boundaries {gap} quanta apart", sealed.unions);
        assert!(gap <= f64::from(sealed.unions), "{name}: the sealed preview is {gap} quanta from the committed outline after {} unions", sealed.unions);
        assert!(frames.values().zip(frames.values().skip(1)).all(|(a, b)| a.unions <= b.unions) && sealed.unions > 2, "{name}");
        let owner = |o: &Outline| o.owners().filter(|&o| o == Owner::Entry(id(9))).count();
        assert!(owner(&commit.outline) > 0 && owner(&sealed.applied.outline) > 0);
        unions.push(sealed.unions);
    }
    assert!(unions[1] > unions[0], "the longer stroke has been through more unions");
}

/// Review of #59, finding 1: the work of the validation is budgeted, not only the samples. A comb
/// crowded into one validation cell is within the sample budget and is refused for its pairings;
/// long smooth edges beside a faint rough one have few samples and are refused for the cells they
/// would fill. Each is refused with its reason, and derived under a budget that fits.
#[test]
fn the_validation_work_is_budgeted() {
    let limits = Limits::default();
    let said = |e: &BrushError| assert!(!e.message().english().is_empty());

    // 149 teeth a fifth of a map unit wide and 20 mu long, on a strip 60 mu long.
    let mut comb = vec![(0, -10 * Q), (60 * Q, -10 * Q), (60 * Q, 0)];
    for x in (0..149).rev().map(|i| i * 410) {
        comb.extend([(x + 205, 0), (x + 205, 20 * Q), (x, 20 * Q), (x, 0)]);
    }
    let comb = Stack::of(vec![(poly(&comb), Mode::Add)]).outline;
    let whole = derive(&comb, &styles(&comb), Lod::FULL, &limits, &EdgeBudget::default(), None).unwrap();
    let tight = EdgeBudget { max_samples: whole.stats.samples, max_pairs: 100_000, ..EdgeBudget::default() };
    let pairs = derive(&comb, &styles(&comb), Lod::FULL, &limits, &tight, None).unwrap_err();
    assert_eq!(pairs, BrushError::TooManyEdgePairs { cap: 100_000 });
    assert_eq!(boundary_samples(&comb, &styles(&comb), Lod::FULL, &tight).unwrap_err(), pairs);

    // A smooth fill 100,000 mu across, and an island whose faint edge makes the cells one mu wide.
    let wide = Stack::of(vec![(rect(0, 0, 100_000 * Q, 100_000 * Q), Mode::Add), (rect(-10 * Q, 0, -8 * Q, 2 * Q), Mode::Add)]).outline;
    let faint: BTreeMap<Owner, EdgeStyle> =
        [(Owner::Entry(id(1)), EdgeStyle::smooth(Seed(1))), (Owner::Entry(id(2)), EdgeStyle { amp: 8.0, scale: 64.0, ..rough(2) })].into();
    let whole = derive(&wide, &faint, Lod::FULL, &limits, &EdgeBudget::default(), None).unwrap();
    let small = EdgeBudget { max_samples: whole.stats.samples, max_index_entries: 10_000, ..EdgeBudget::default() };
    let cells = derive(&wide, &faint, Lod::FULL, &limits, &small, None).unwrap_err();
    assert_eq!(cells, BrushError::TooManyEdgeCells { cap: 10_000 });
    assert!(whole.stats.samples < 10_000 && !whole.stats.stored_fallback);
    [pairs, cells].iter().for_each(said);
}

/// Verification of #59: the cap on the pairings of a check of the displaced outline, on its own.
/// A square inside one validation cell has four pieces and many samples, so its segments pair
/// with each other far more often than its samples pair with pieces: under the smallest budget
/// the sampling pass fits in, the check of the displaced outline is refused for its pairings.
#[test]
fn the_segment_pairs_of_a_check_are_budgeted_after_sampling() {
    let limits = Limits::default();
    let island = Stack::of(vec![(rect(2 * Q, 2 * Q, 60 * Q, 60 * Q), Mode::Add)]).outline;
    let styles = styles(&island);
    let with = |max_pairs: u64| EdgeBudget { max_pairs, ..EdgeBudget::default() };
    let sampled = |max_pairs: u64| boundary_samples(&island, &styles, Lod::FULL, &with(max_pairs));
    // The smallest budget of pairings the sampling pass succeeds under.
    let (mut refused, mut enough) = (0u64, 1u64 << 24);
    assert!(sampled(refused).is_err() && sampled(enough).is_ok());
    while enough - refused > 1 {
        let mid = refused + (enough - refused) / 2;
        if sampled(mid).is_ok() {
            enough = mid;
        } else {
            refused = mid;
        }
    }
    assert!(!sampled(enough).unwrap().is_empty());
    let checked = derive(&island, &styles, Lod::FULL, &limits, &with(enough), None);
    assert_eq!(checked.unwrap_err(), BrushError::TooManyEdgePairs { cap: enough }, "the check ran over a budget its pairings do not fit");
    assert!(derive(&island, &styles, Lod::FULL, &limits, &EdgeBudget::default(), None).is_ok());
}

/// Verification of #59, finding 1, through `derive`: a ring given back as stored loses its detail
/// along its whole length, far outside `edge_influence` of the change that caused it, and gets it
/// back as far away when the cause is gone. `changed_from` asks for the whole object both ways.
#[test]
fn a_ring_given_back_as_stored_invalidates_the_whole_object() {
    // The map ends 1,000 mu out; the land is well inside it.
    let limits = Limits::default().with_max_extent_mu(1000).unwrap();
    let mut stack = Stack::of(vec![(rect(-900 * Q, -900 * Q, 900 * Q, 900 * Q), Mode::Add)]);
    let style = |o: &Outline| -> BTreeMap<Owner, EdgeStyle> { o.owners().map(|owner| (owner, rough(3))).collect() };
    let derived = |o: &Outline| derive(o, &style(o), Lod::FULL, &limits, &EdgeBudget::default(), None).unwrap();
    let inland = derived(&stack.outline);
    assert!(inland.stats.rings_kept == 0 && !inland.stats.stored_fallback);

    // A cape to the very end of the map: its rough edge leaves the map, so the ring stays stored.
    let cape = stack.push(rect(880 * Q, -20 * Q, 1000 * Q, 20 * Q), Mode::Add).changed.unwrap();
    let kept = derived(&stack.outline);
    assert!(kept.stats.rings_kept == 1 && !kept.stats.stored_fallback, "{:?}", kept.stats);
    let influence = edge_influence(cape, amp_max(&stack.outline, &style(&stack.outline))).unwrap();
    let outside = |d: &Detailed| -> BTreeSet<GridPoint> { d.rings().flat_map(|r| r.points()).filter(|p| !influence.contains(*p)).collect() };
    assert!(outside(&inland).len() > 1000 && outside(&inland) != outside(&kept), "the far coast kept its detail");
    assert_eq!(kept.changed_from(&inland, cape).unwrap(), EdgeChange::Whole, "into the substitution");

    // The cape cut back from the end of the map: the detail returns, far from the cut too.
    let cut = stack.push(rect(940 * Q, -40 * Q, 1010 * Q, 40 * Q), Mode::Remove).changed.unwrap();
    let back = derived(&stack.outline);
    assert!(back.stats.rings_kept == 0 && !back.stats.stored_fallback, "{:?}", back.stats);
    assert!(outside(&kept) != outside(&back));
    assert_eq!(back.changed_from(&kept, cut).unwrap(), EdgeChange::Whole, "out of the substitution");
    // A coarser level of detail is another field: the whole object again.
    let coarse = derive(&stack.outline, &style(&stack.outline), Lod { mu_per_px: 3.0 }, &limits, &EdgeBudget::default(), None).unwrap();
    assert_eq!(coarse.changed_from(&back, cut).unwrap(), EdgeChange::Whole);
}

fn rough(seed: u64) -> EdgeStyle {
    EdgeStyle::of(&land_rough(), Seed(seed), 1.0, &Overrides::default()).unwrap()
}

/// Every owner of `outline` with the Land-rough edge, seeded by its place in the outline.
fn styles(outline: &Outline) -> BTreeMap<Owner, EdgeStyle> {
    let owners: BTreeSet<Owner> = outline.owners().collect();
    owners.into_iter().zip(1..).map(|(o, n)| (o, rough(n))).collect()
}

fn detail(outline: &Outline, lod: Lod) -> Detailed {
    derive(outline, &styles(outline), lod, &Limits::default(), &EdgeBudget::default(), None).unwrap()
}

/// Outlines with what detail must not break: strokes across a fill with junctions between owners,
/// a narrow channel, near-touching sharp islands, and a star of tight bends with a lake.
fn corpus() -> Vec<(&'static str, Stack)> {
    let star: Vec<(i64, i64)> = (0..10)
        .map(|i| {
            let (sin, cos) = fantasymapcraft_base::canon::canon_sin_cos(i as f64 / 10.0);
            let r = if i % 2 == 0 { 160.0 } else { 45.0 } * Q as f64;
            ((r * cos).round() as i64, (r * sin).round() as i64)
        })
        .collect();
    vec![
        (
            "strokes over a fill",
            Stack::of(vec![
                (rect(-120 * Q, -120 * Q, 120 * Q, 120 * Q), Mode::Add),
                (stroke(&[(-200 * Q, -40 * Q), (-60 * Q, 30 * Q), (60 * Q, -50 * Q), (210 * Q, 40 * Q)]), Mode::Add),
                (stroke(&[(0, -200 * Q), (20 * Q, -100 * Q), (-10 * Q, 20 * Q)]), Mode::Remove),
            ]),
        ),
        ("a narrow channel", Stack::of(vec![(rect(-200 * Q, -100 * Q, -2 * Q, 100 * Q), Mode::Add), (rect(2 * Q, -100 * Q, 200 * Q, 100 * Q), Mode::Add)])),
        (
            "near-touching sharp islands",
            Stack::of(vec![
                (poly(&[(-150 * Q, -90 * Q), (-Q, 0), (-150 * Q, 90 * Q)]), Mode::Add),
                (poly(&[(150 * Q, -90 * Q), (150 * Q, 90 * Q), (Q, 0)]), Mode::Add),
            ]),
        ),
        ("a star with a lake", Stack::of(vec![(poly(&star), Mode::Add), (rect(-12 * Q, -12 * Q, 12 * Q, 12 * Q), Mode::Remove)])),
    ]
}

/// Whether two segments cross or overlap along a length (sharing one point is not a crossing).
fn crossing(a: (GridPoint, GridPoint), b: (GridPoint, GridPoint)) -> bool {
    let cross =
        |o: GridPoint, p: GridPoint, q: GridPoint| (i128::from(p.x - o.x) * i128::from(q.y - o.y) - i128::from(p.y - o.y) * i128::from(q.x - o.x)).signum();
    let (o1, o2, o3, o4) = (cross(a.0, a.1, b.0), cross(a.0, a.1, b.1), cross(b.0, b.1, a.0), cross(b.0, b.1, a.1));
    if o1 == 0 && o2 == 0 && o3 == 0 && o4 == 0 {
        let (ra, rb) = (GridRect::new(a.0, a.1), GridRect::new(b.0, b.1));
        let shared = [a.0, a.1].iter().filter(|p| **p == b.0 || **p == b.1).count();
        return ra.intersects(&rb) && shared == 0 || (shared == 1 && [b.0, b.1].iter().any(|p| *p != a.0 && *p != a.1 && ra.contains(*p)));
    }
    o1 * o2 < 0 && o3 * o4 < 0
}

/// The detailed outline has the stored outline's rings, turned the same way and nested the same,
/// and no ring crosses itself or another, at every level of detail.
#[test]
fn detail_never_changes_topology() {
    for (name, stack) in corpus() {
        let whole = stack.outline.to_region();
        let stored: Vec<&Ring> = whole.rings().collect();
        let full = detail(&stack.outline, Lod::FULL);
        assert!(full.rings().zip(&stored).any(|(d, s)| d.to_ring().as_ref() != Some(*s)), "{name}: the edge was not roughened at all");
        for lod in [Lod::FULL, Lod { mu_per_px: 5.0 }, Lod { mu_per_px: 12.0 }] {
            let d = detail(&stack.outline, lod);
            assert_eq!(d.stats.unresolved_cells, 0, "{name}");
            assert_eq!(d.rings().len(), stored.len(), "{name}");
            let places: Vec<(usize, usize)> =
                whole.polygons().iter().enumerate().flat_map(|(p, shape)| (0..shape.rings().count()).map(move |r| (p, r))).collect();
            assert_eq!(d.rings().map(|r| (r.polygon, r.ring)).collect::<Vec<_>>(), places, "{name}: ring ids");
            for (ring, stored) in d.rings().zip(&stored) {
                assert_eq!(ring.winding(), stored.winding(), "{name}");
            }
            let region = d.region_in(None);
            assert_eq!(region.polygons().iter().map(|p| p.holes().len()).sum::<usize>(), whole.polygons().iter().map(|p| p.holes().len()).sum::<usize>());
            for shape in region.polygons() {
                assert!(
                    shape.holes().iter().all(|h| inside(&MultiPolygon::new([fantasymapcraft_geom::Polygon::new(shape.outer().clone(), [])]), h.points()[0])),
                    "{name}: a lake left its land"
                );
            }
            let edges: Vec<(usize, usize, usize, (GridPoint, GridPoint))> =
                d.rings().enumerate().flat_map(|(r, ring)| ring.edges().enumerate().map(move |(i, e)| (r, i, ring.len(), e))).collect();
            for (n, &(r, i, count, e)) in edges.iter().enumerate() {
                for &(s, j, _, f) in &edges[n + 1..] {
                    let neighbours = r == s && (j == i + 1 || (i == 0 && j == count - 1));
                    if !neighbours && GridRect::new(e.0, e.1).intersects(&GridRect::new(f.0, f.1)) {
                        assert!(!crossing(e, f), "{name}: edges {e:?} and {f:?} cross");
                    }
                }
            }
        }
    }
}

/// A coarser level keeps fewer octaves and fewer points, and the same rings; a level too coarse
/// for any octave gives the stored outline.
#[test]
fn level_of_detail_drops_octaves_and_keeps_rings() {
    let (_, stack) = corpus().remove(0);
    let (full, coarse, none) =
        (detail(&stack.outline, Lod::FULL), detail(&stack.outline, Lod { mu_per_px: 8.0 }), detail(&stack.outline, Lod { mu_per_px: 4000.0 }));
    assert!(full.stats.octaves == 4 && coarse.stats.octaves < full.stats.octaves && coarse.stats.octaves > 0 && none.stats.octaves == 0);
    assert!(coarse.stats.samples < full.stats.samples);
    let places = |d: &Detailed| d.rings().map(|r| (r.polygon, r.ring)).collect::<Vec<_>>();
    assert!(places(&full) == places(&coarse) && places(&full) == places(&none));
    assert!(none.rings().map(|r| r.to_ring()).eq(stack.outline.to_region().rings().map(|r| Some(r.clone()))));
    assert!(full.region_in(Some(GridRect::new(GridPoint::new(900 * Q, 900 * Q), GridPoint::new(901 * Q, 901 * Q)))).is_empty());
}

/// After a stroke, a derivation that reuses the earlier cell factors outside the influence area is
/// the fresh derivation, bit for bit, and outside that area the detailed outline did not move.
#[test]
fn incremental_derivation_equals_fresh() {
    let mut stack = Stack::of(vec![
        (rect(-900 * Q, -900 * Q, 900 * Q, 900 * Q), Mode::Add),
        (rect(-898 * Q, -40 * Q, -500 * Q, -37 * Q), Mode::Remove),
        (stroke(&[(-700 * Q, 880 * Q), (-600 * Q, 930 * Q), (-500 * Q, 890 * Q)]), Mode::Add),
    ]);
    // One style for every owner, whoever it is, so the largest amplitude does not change.
    let style = |o: &Outline| -> BTreeMap<Owner, EdgeStyle> { o.owners().map(|owner| (owner, rough(3))).collect() };
    let limits = Limits::default();
    let before = derive(&stack.outline, &style(&stack.outline), Lod::FULL, &limits, &EdgeBudget::default(), None).unwrap();
    assert!(
        before.stats.reduced_cells + before.stats.zeroed_cells + before.stats.verify_zeroed_cells > 0,
        "the thin inlet needs no reduction: {:?}",
        before.stats
    );

    let applied = stack.push(stroke(&[(700 * Q, 850 * Q), (800 * Q, 940 * Q), (880 * Q, 800 * Q), (940 * Q, 700 * Q)]), Mode::Add);
    // The edges the stroke cut changed along their whole length, beyond its dirty area.
    let (dirty, styles) = (applied.changed.unwrap(), style(&stack.outline));
    assert!(dirty.contains(applied.dirty.unwrap().min()) || dirty.intersects(&applied.dirty.unwrap()));
    let fresh = derive(&stack.outline, &styles, Lod::FULL, &limits, &EdgeBudget::default(), None).unwrap();
    let reused = derive(&stack.outline, &styles, Lod::FULL, &limits, &EdgeBudget::default(), Some((&before.cache, dirty))).unwrap();
    assert!(fresh.stats.fresh && !reused.stats.fresh);
    assert!(reused.rings().eq(fresh.rings()) && reused.cache == fresh.cache, "the incremental derivation differs from the fresh one");
    assert_eq!(before.uncanonical_rings() + reused.uncanonical_rings() + fresh.uncanonical_rings(), 0, "a ring region_in would leave out");

    let influence = edge_influence(dirty, amp_max(&stack.outline, &styles)).unwrap();
    let outside = |d: &Detailed| -> BTreeSet<GridPoint> { d.rings().flat_map(|r| r.points()).filter(|p| !influence.contains(*p)).collect() };
    assert!(outside(&before).len() > 1000 && outside(&before) == outside(&fresh), "detail moved outside the influence area");
    assert!(!before.rings().eq(fresh.rings()));
    // Both kept their detail, so the influence area is all there is to redraw.
    assert!(before.stats.rings_kept + fresh.stats.rings_kept == 0 && !before.stats.stored_fallback && !fresh.stats.stored_fallback);
    assert_eq!(fresh.changed_from(&before, dirty).unwrap(), EdgeChange::Within(influence));
    // A cache from another level of detail is not used.
    let other = derive(&stack.outline, &styles, Lod { mu_per_px: 3.0 }, &limits, &EdgeBudget::default(), Some((&before.cache, dirty))).unwrap();
    assert!(other.stats.fresh);
}

/// A detailed ring (P1b-O4c-b1) reads as the canonical ring it holds: points, edges, count,
/// bounds, and the area and winding folded from its chunks' sums and the seams between them. It
/// holds one derived chunk per stored chunk, in the stored ring's order; after a stroke, the
/// derivation that reuses the one before keeps, as the same allocations, every derived chunk and
/// tree node whose stored chunk or node the two outlines share and that came out the same (most of
/// a long coast), and equals a fresh derivation, rings and cache.
#[test]
fn a_detailed_ring_reads_as_its_ring_and_shares_what_a_change_left_alone() {
    use std::sync::Arc;
    // A long coast of short edges (a stroke changes only the edges it cuts), most of it far from
    // the stroke.
    let side = |x0: i64, x1: i64, y: i64| (0..=(x1 - x0) / 50).map(move |k| (x0 + k * 50, y + (k % 2) * 3));
    let mut coast: Vec<(i64, i64)> = side(-900, 6000, -900).collect();
    coast.extend(side(-900, 6000, 900).collect::<Vec<_>>().into_iter().rev());
    let coast: Vec<(i64, i64)> = coast.into_iter().map(|(x, y)| (x * Q, y * Q)).collect();
    let mut stack = Stack::of(vec![(poly(&coast), Mode::Add)]);
    let style = |o: &Outline| -> BTreeMap<Owner, EdgeStyle> { o.owners().map(|owner| (owner, rough(3))).collect() };
    let limits = Limits::default();
    let before = derive(&stack.outline, &style(&stack.outline), Lod::FULL, &limits, &EdgeBudget::default(), None).unwrap();
    let applied = stack.push(stroke(&[(700 * Q, 850 * Q), (800 * Q, 940 * Q), (880 * Q, 800 * Q), (940 * Q, 700 * Q)]), Mode::Add);
    let (styles, dirty) = (style(&stack.outline), applied.changed.unwrap());
    let after = derive(&stack.outline, &styles, Lod::FULL, &limits, &EdgeBudget::default(), Some((&before.cache, dirty))).unwrap();
    let fresh = derive(&stack.outline, &styles, Lod::FULL, &limits, &EdgeBudget::default(), None).unwrap();
    assert!(!after.stats.fresh && after.rings().eq(fresh.rings()) && after.cache == fresh.cache);
    // The same outline made apart, sharing nothing with the one before: still the fresh result.
    let apart = Outline::new(stack.outline.to_region(), stack.outline.to_spans()).unwrap();
    let unshared = derive(&apart, &styles, Lod::FULL, &limits, &EdgeBudget::default(), Some((&before.cache, dirty))).unwrap();
    assert!(!unshared.stats.fresh && unshared.rings().eq(fresh.rings()) && unshared.cache == fresh.cache);

    for d in [&before, &after] {
        assert_eq!(d.uncanonical_rings(), 0);
        for (r, stored) in d.rings().zip(d.outline().ring_tree().items()) {
            let ring = r.to_ring().unwrap();
            assert!(r.points().eq(ring.points().iter().copied()) && r.edges().eq(ring.edges()));
            assert!(r.len() == ring.points().len() && r.first() == ring.points().first().copied() && r.bounds() == ring.bounds());
            assert!(r.twice_area() == ring.twice_area() && r.winding() == ring.winding());
            // One derived chunk per stored chunk, in order, whose points are the ring's.
            assert!(r.chunks().map(|c| Arc::as_ptr(c.stored())).eq(stored.chunk_tree().items().map(Arc::as_ptr)));
            assert!(r.chunks().all(|c| c.sum().points == c.points().len()) && r.chunks().map(|c| c.points().len()).sum::<usize>() == r.len());
        }
    }

    // What the stroke left alone is the same allocation, chunks and nodes.
    let olds: BTreeMap<*const fantasymapcraft_brush_model::outline::OutlineChunk, &Arc<fantasymapcraft_region::DetailedChunk>> =
        before.rings().flat_map(|r| r.chunks()).map(|c| (Arc::as_ptr(c.stored()), c)).collect();
    let (mut shared, mut total) = (0, 0);
    for c in after.rings().flat_map(|r| r.chunks()) {
        total += 1;
        if let Some(old) = olds.get(&Arc::as_ptr(c.stored())) {
            let same = old.points() == c.points();
            assert_eq!(Arc::ptr_eq(old, c), same, "a chunk that came out the same was not kept, or one that changed was");
            shared += usize::from(same);
        }
    }
    let addrs = |d: &Detailed| {
        let mut out = BTreeSet::new();
        d.visit_shared(&mut |a, _| {
            out.insert(a);
        });
        out
    };
    let (was, now) = (addrs(&before), addrs(&after));
    assert!(shared * 4 > total * 3 && now.intersection(&was).count() * 4 > now.len() * 3, "{shared} of {total} chunks kept");
    assert!(shared < total, "the stroke changed no derived chunk");
    // What finding the reused state read is counted, and follows what the outlines share: less
    // than for an outline that shares nothing, none with nothing to reuse.
    let read = |d: &Detailed| d.stats.compared_nodes;
    assert!(read(&fresh) == 0 && read(&after) > 0 && read(&after) < read(&unshared), "{} {} {}", read(&fresh), read(&after), read(&unshared));
}

/// The local derivation (P1 land edge v2) reuses displacements and checks only what may have
/// changed, also around rings given back as stored: a sliver lake whose detail would turn it over
/// stays stored through a change far from it, and goes when a stroke covers it. Each step equals a
/// fresh derivation, rings, counts and cache.
#[test]
fn incremental_derivation_equals_fresh_around_rings_given_back_as_stored() {
    let mut stack = Stack::of(vec![
        (rect(-900 * Q, -900 * Q, 900 * Q, 900 * Q), Mode::Add),
        (rect(100 * Q, 100 * Q, 105 * Q, 101 * Q), Mode::Remove),
        (rect(455 * Q, 100 * Q, 460 * Q, 101 * Q), Mode::Remove),
    ]);
    let style = |o: &Outline| -> BTreeMap<Owner, EdgeStyle> { o.owners().map(|owner| (owner, rough(3))).collect() };
    let limits = Limits::default();
    let mut before = derive(&stack.outline, &style(&stack.outline), Lod::FULL, &limits, &EdgeBudget::default(), None).unwrap();
    assert!(before.stats.rings_kept == 2 && !before.stats.stored_fallback, "no sliver lake was given back as stored: {:?}", before.stats);
    let strokes = [
        // Far from both lakes.
        (stroke(&[(850 * Q, -700 * Q), (950 * Q, -650 * Q), (850 * Q, -600 * Q)]), Mode::Add),
        // Over the first lake: it goes.
        (stroke(&[(80 * Q, 100 * Q), (102 * Q, 101 * Q), (125 * Q, 102 * Q)]), Mode::Add),
        // A bay cut near the second lake.
        (stroke(&[(420 * Q, 160 * Q), (440 * Q, 140 * Q), (450 * Q, 125 * Q)]), Mode::Remove),
    ];
    let mut kept = Vec::new();
    for (body, mode) in strokes {
        let dirty = stack.push(body, mode).changed.unwrap();
        let styles = style(&stack.outline);
        let fresh = derive(&stack.outline, &styles, Lod::FULL, &limits, &EdgeBudget::default(), None).unwrap();
        let reused = derive(&stack.outline, &styles, Lod::FULL, &limits, &EdgeBudget::default(), Some((&before.cache, dirty))).unwrap();
        assert!(!reused.stats.fresh);
        // The counts of what was given back, not of how this derivation went (fresh or reused, what
        // finding the reused state read).
        assert_eq!(reused.stats.outcome(), fresh.stats.outcome(), "the counts differ");
        assert!(reused.rings().eq(fresh.rings()) && reused.cache == fresh.cache, "the incremental derivation differs from the fresh one");
        assert_eq!(reused.uncanonical_rings() + fresh.uncanonical_rings(), 0, "a ring region_in would leave out");
        kept.push(fresh.stats.rings_kept);
        before = reused;
    }
    assert_eq!(kept.first(), Some(&2), "the far stroke changed which rings are stored");
    assert!(kept.get(1).is_some_and(|&k| k < 2), "the covered lake is still given back as stored");
}

/// Land edge v2: a derivation's factors (`Detailed::factors`) on the displacement before
/// validation (`boundary_samples`) give back its detailed outline, point for point, also where the
/// checks reduced or zeroed cells: what a host's displaced edge near the pen carries is the
/// validation the derivation made.
#[test]
fn a_derivations_factors_on_the_displacement_give_its_detailed_outline() {
    let stack = Stack::of(vec![
        (rect(-900 * Q, -900 * Q, 900 * Q, 900 * Q), Mode::Add),
        (rect(-898 * Q, -40 * Q, -500 * Q, -37 * Q), Mode::Remove),
        (stroke(&[(-700 * Q, 880 * Q), (-600 * Q, 930 * Q), (-500 * Q, 890 * Q)]), Mode::Add),
    ]);
    let styles: BTreeMap<Owner, EdgeStyle> = stack.outline.owners().map(|owner| (owner, rough(3))).collect();
    let detailed = derive(&stack.outline, &styles, Lod::FULL, &Limits::default(), &EdgeBudget::default(), None).unwrap();
    assert!(detailed.stats.reduced_cells + detailed.stats.zeroed_cells + detailed.stats.verify_zeroed_cells > 0 && detailed.stats.rings_kept == 0);
    let factors = detailed.factors();
    assert!(!factors.is_empty() && !factors.all_zero());
    let samples = boundary_samples(&stack.outline, &styles, Lod::FULL, &EdgeBudget::default()).unwrap();
    let rebuilt: BTreeSet<GridPoint> = samples
        .iter()
        .map(|s| {
            let f = factors.at(s.pos);
            let p = [s.pos[0] + f * s.displacement[0], s.pos[1] + f * s.displacement[1]];
            GridPoint::new(fantasymapcraft_base::canon::to_grid(p[0]).unwrap(), fantasymapcraft_base::canon::to_grid(p[1]).unwrap())
        })
        .chain(stack.outline.rings().flat_map(|r| r.points()))
        .collect();
    let given: Vec<GridPoint> = detailed.rings().flat_map(|r| r.points()).collect();
    assert!(given.len() > 1000 && given.iter().all(|p| rebuilt.contains(p)), "a detailed point the factors do not give back");
    let reduced = samples.iter().filter(|s| factors.at(s.pos) < 1.0 && s.displacement != [0.0; 2]).count();
    assert!(reduced > 10, "too few reduced samples ({reduced})");
}

/// Review of #73, finding 1: a ring the derivation gives back as stored (a sliver lake whose
/// detail would turn it over) is in its factors: every piece on it takes the factor 0, so where a
/// zone's rim crosses the lake the displaced edge (inside) meets the validated edge (outside),
/// which is the stored lake; and the factors give back the derivation's outline, lake and all.
#[test]
fn a_ring_given_back_as_stored_is_undisplaced_across_a_zone_rim() {
    use fantasymapcraft_region::tail::rim_jumps;
    let stack = Stack::of(vec![(rect(-900 * Q, -900 * Q, 900 * Q, 900 * Q), Mode::Add), (rect(100 * Q, 100 * Q, 105 * Q, 101 * Q), Mode::Remove)]);
    let styles: BTreeMap<Owner, EdgeStyle> = stack.outline.owners().map(|owner| (owner, rough(3))).collect();
    let detailed = derive(&stack.outline, &styles, Lod::FULL, &Limits::default(), &EdgeBudget::default(), None).unwrap();
    assert!(detailed.stats.rings_kept == 1 && !detailed.stats.stored_fallback, "{:?}", detailed.stats);
    let factors = detailed.factors();
    assert_eq!(factors.kept_rings().len(), 1);
    let samples = boundary_samples(&stack.outline, &styles, Lod::FULL, &EdgeBudget::default()).unwrap();
    let on_lake = samples.iter().filter(|s| factors.on_kept_ring(s.piece[0], s.piece[1])).count();
    assert!(on_lake > 4 && samples.iter().filter(|s| factors.on_kept_ring(s.piece[0], s.piece[1])).any(|s| s.displacement != [0.0; 2]));
    let mut rings: BTreeMap<(usize, usize), Vec<[f64; 2]>> = BTreeMap::new();
    for s in &samples {
        let f = factors.piece_factor(s.piece[0], s.piece[1], s.pos);
        rings.entry((s.polygon, s.ring)).or_default().push([s.pos[0] + f * s.displacement[0], s.pos[1] + f * s.displacement[1]]);
    }
    let displaced: Vec<Vec<[f64; 2]>> = rings.into_values().collect();
    // The factors give back the derivation's points, the lake's among them.
    let rebuilt: BTreeSet<GridPoint> = displaced.iter().flatten().map(|p| GridPoint::new(p[0].round() as i64, p[1].round() as i64)).collect();
    let given: Vec<GridPoint> = detailed.rings().flat_map(|r| r.points()).collect();
    let stored: BTreeSet<GridPoint> = stack.outline.rings().flat_map(|r| r.points()).collect();
    let missing = given.iter().filter(|p| !rebuilt.contains(*p) && !stored.contains(*p)).count();
    assert_eq!(missing, 0, "detailed points the factors do not give back");
    // A zone whose rim crosses the lake across its length.
    let zone = rect(90 * Q, 80 * Q, 102 * Q + Q / 2, 120 * Q);
    let jumps = rim_jumps(&zone, &displaced, &detailed.region_in(None), 64.0 * Q as f64);
    let worst = jumps.iter().copied().fold(0.0, f64::max);
    assert!(jumps.len() >= 2 && worst <= 2.0, "{} crossings, the coastline steps {worst} quanta at the rim", jumps.len());
}

#[test]
fn what_the_region_path_refuses() {
    let limits = Limits::default();
    let knots = knots(&[(0, 0), (50 * Q, 10 * Q), (90 * Q, 60 * Q)], |_| 40_000);
    let stroke = ribbon(knots, 1.0, Device::Pen);
    let said = |e: &BrushError| assert!(!e.message().english().is_empty());

    // A mark brush has no region stack and no region edge; a region has no lattice look.
    let mark = apply_ribbon(&Outline::empty(), &stroke, &solid_rough(), Mu(0.0), None, &limits, &BodyBudget::of(&solid_rough().budget)).unwrap_err();
    assert_eq!(mark, BrushError::NotARegion);
    assert_eq!(EdgeStyle::of(&solid_rough(), Seed(1), 1.0, &Overrides::default()).unwrap_err(), BrushError::NotARegion);
    assert_eq!(Look::new(&land_rough(), &stroke, Seed(1)).unwrap_err(), BrushError::NotALatticeLook);
    let mut feathered = land_rough();
    feathered.edge.push(EdgeTerm::Feather { width: Length::Px(6.0), bands: 3, falloff: 1.0 });
    let feather = EdgeStyle::of(&feathered, Seed(1), 1.0, &Overrides::default()).unwrap_err();
    assert!(matches!(feather, BrushError::UnsupportedTerm(_)));
    assert!(matches!(
        apply_ribbon(&Outline::empty(), &stroke, &feathered, Mu(0.0), None, &limits, &BodyBudget::of(&feathered.budget)),
        Err(BrushError::UnsupportedTerm(_))
    ));

    // Budgets, before the work.
    let fill = PolygonEntry {
        id: id(1),
        brush: BrushRef { id: BrushId::new("land.fill").unwrap(), version: 1 },
        seed: Seed(5),
        mode: Mode::Add,
        body: rect(0, 0, 90 * Q, 90 * Q),
        tips: None,
    };
    let land = apply_polygon(&Outline::empty(), &fill, &limits, &RegionBudget::default()).unwrap();
    let tight = RegionBudget { boolean: BooleanBudget { max_vertices: 6, max_segment_pairs: 1 << 20, ..BooleanBudget::default() } };
    let boolean = stack_apply(&land.outline, &rect(40 * Q, 40 * Q, 200 * Q, 200 * Q), Mode::Add, id(2), &limits, &tight).unwrap_err();
    assert_eq!(boolean, BrushError::Geom(GeomError::TooManyVertices { cap: 6 }));
    let samples =
        derive(&land.outline, &styles(&land.outline), Lod::FULL, &limits, &EdgeBudget { max_samples: 50, ..EdgeBudget::default() }, None).unwrap_err();
    assert_eq!(samples, BrushError::TooManyEdgeSamples { cap: 50 });
    let unstyled = derive(&land.outline, &BTreeMap::new(), Lod::FULL, &limits, &EdgeBudget::default(), None).unwrap_err();
    [mark, feather, boolean, samples, unstyled].iter().for_each(said);

    // A polygon fill's outline is numbered as `land.fill_polygon` numbers it.
    for (n, (a, b, interval)) in pieces(&land.outline).into_iter().enumerate() {
        assert_eq!((interval.segment as usize, interval.t, interval.owner), (n, [0.0, 1.0], Owner::Entry(id(1))), "{a:?} to {b:?}");
    }
}

/// Whatever shapes, modes and edge numbers arrive, nothing panics or hangs, and what is accepted
/// is a valid outline.
#[test]
fn stack_and_edge_from_hostile_input() {
    let limits = Limits::default();
    let seed: Vec<u8> = (0u16..120).flat_map(|i| (i.wrapping_mul(7919) ^ 0x5a5a).to_le_bytes()).collect();
    hammer(&HammerConfig::new("brush region stack and edge", 400), &seed, move |bytes| {
        let numbers: Vec<i64> = bytes.as_chunks::<2>().0.iter().map(|c| i64::from(i16::from_le_bytes(*c)) * 37).collect();
        let mut outline = Outline::empty();
        // The same stack in the cells too (P1b-O4b): the same result or the same refusal.
        let mut cells = fantasymapcraft_region::region_cells(&outline, &limits).expect("an empty outline's index");
        for (n, c) in numbers.as_chunks::<7>().0.iter().take(6).enumerate() {
            let ring = vec![GridPoint::new(c[0], c[1]), GridPoint::new(c[2], c[3]), GridPoint::new(c[4], c[5])];
            let Ok(body) = MultiPolygon::from_loops(&[ring], &limits, &BooleanBudget::default()) else { continue };
            let mode = if c[6] % 2 == 0 { Mode::Add } else { Mode::Remove };
            let whole = stack_apply(&outline, &body, mode, id(n + 1), &limits, &RegionBudget::default());
            let in_cells = fantasymapcraft_region::stack_apply_in(&mut cells, &body, mode, id(n + 1), &limits, &RegionBudget::default());
            assert_eq!(whole.as_ref().err(), in_cells.as_ref().err(), "refused otherwise in the cells");
            if let (Ok(applied), Ok((c, _))) = (whole, in_cells) {
                applied.outline.validate(&limits).expect("a valid outline");
                assert!(c == applied, "the cells' result differs");
                outline = applied.outline;
            }
        }
        let float = |i: usize| bytes.as_chunks::<8>().0.get(i).map_or(1.0, |c| f64::from_bits(u64::from_le_bytes(*c)));
        let styles: BTreeMap<Owner, EdgeStyle> = outline
            .owners()
            .zip(0..)
            .map(|(o, i)| {
                (
                    o,
                    EdgeStyle {
                        steepest: float(i + 2),
                        moved: [0; 2],
                        amp: float(i),
                        scale: float(i + 1),
                        octaves: bytes.first().copied().unwrap_or(1),
                        style: RoughStyle::Rocky,
                        seed: Seed(i as u64),
                    },
                )
            })
            .collect();
        // Runs per owner (shore tips, R5 CO2a) from the bytes, in any order, from any segment: the
        // edge takes what it is given, and refuses or derives without a panic.
        let mut tipped = fantasymapcraft_region::EdgeStyles::from(styles.clone());
        for (o, i) in outline.owners().zip(0..) {
            let runs = (0..3)
                .map(|k| (u32::from(bytes.get(i + k).copied().unwrap_or(0)) % 5, EdgeStyle { amp: float(i + k).abs() % 3000.0, ..rough(k as u64) }))
                .collect();
            tipped.insert_runs(o, runs);
        }
        let mut plain = fantasymapcraft_region::EdgeStyles::new();
        outline.owners().for_each(|o| plain.insert(o, EdgeStyle { amp: float(0).abs() % 3000.0, ..rough(2) }));
        for styles in [fantasymapcraft_region::EdgeStyles::from(styles), plain, tipped] {
            if let Ok(d) = derive(&outline, &styles, Lod { mu_per_px: float(2) }, &limits, &EdgeBudget { max_samples: 20_000, ..EdgeBudget::default() }, None) {
                assert_eq!(d.rings().len(), outline.ring_count());
            }
        }
    });
}

fn hex(h: &blake3::Hasher) -> String {
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// The stored outlines (with their spans) and the detailed outlines at two levels of detail hash
/// to the recorded bytes on every target.
#[test]
fn the_corpus_hashes_to_the_recorded_outlines() {
    let mut found = Vec::new();
    for (name, stack) in corpus() {
        let mut h = blake3::Hasher::new();
        h.update(serde_json::to_string(&stack.outline).unwrap().as_bytes());
        found.push((name, "stored", hex(&h)));
        for (level, lod) in [("full", Lod::FULL), ("5 mu per pixel", Lod { mu_per_px: 5.0 })] {
            let mut h = blake3::Hasher::new();
            let detailed = detail(&stack.outline, lod);
            for ring in detailed.rings() {
                h.update(&(ring.len() as u64).to_le_bytes());
                for p in ring.points() {
                    h.update(&p.x.to_le_bytes()).update(&p.y.to_le_bytes());
                }
            }
            found.push((name, level, hex(&h)));
        }
    }
    // Recorded once (Linux x86_64).
    let recorded = [
        "6cf6b3313efbc5cb4d258e6c49ea23c076b8121a59691b3f492cd43fdf3015fa",
        "8dfe29b5c60204547bafcba33f883cbe3fad7acdc7c09689ee1516af254517cc",
        "61b007467713dc107ab80be0fc3edd9635c5a8b526f88363e8ff0e8c79a8d7c0",
        "c24a08b11105a3b5e81356d2bf5f65848db10d9f2ce4edce6dd3d1dea4668d88",
        "c1af1a0cf09a2d818f29aacca8c792d8fd5f9e235ebac37fda38caaed1f88edf",
        "c9aaba94fc1155ab8236f668c3993eb4704fe49d80433e9eb67778035c1c7e94",
        "76219ec78d9cb77fa74833fafc3d26389019df7bbd4bfab50a777d345a7fc34e",
        "f618eed6f1a63e1dba2c0e416aa3032a6bac31dfa6639486f1e611aebf9993a1",
        "02ca5047e2548463bc9455b6f59343e70a45bdcfad926fd9a0195a1524c670cf",
        "d938ccba0772a4fe0f848d47ed119a3739598848600626217723c494d7e0db3b",
        "f99e809bbcc6d2adee8920ca901e4a7b7edb0c40454a5a116fd5503e2f659bae",
        "ffa5f20ac3c4ad709f803c9482805c21e02d2b5211c4e2f601076c94ecaf7254",
    ];
    let now: Vec<&str> = found.iter().map(|f| f.2.as_str()).collect();
    assert!(now.iter().collect::<BTreeSet<_>>().len() == now.len(), "the corpus outlines differ from each other");
    for ((name, what, got), want) in found.iter().zip(recorded) {
        assert_eq!(got, want, "{name}, {what}; all hashes now: {now:#?}");
    }
}

/// `testdata/region_edge_vectors.json` is exactly what this table and `EdgeStyle` give: the noise
/// and the displacement before validation that the wet edge imitates (H2).
#[test]
fn the_region_edge_vectors_are_what_the_cpu_computes() {
    let terms = [
        (4.0, 28.0, 4u8, RoughStyle::Rocky, "rocky"),
        (0.8, 6.0, 3, RoughStyle::Ragged, "ragged"),
        (0.5, 4.0, 2, RoughStyle::Smooth, "smooth"),
        (6.0, 5.0, 4, RoughStyle::Rocky, "rocky"),
    ];
    let points = [[0.0, 0.0], [1234.5, -987.25], [-51234.75, 80000.125], [1_048_575_000.0, -1_048_575_000.0], [28672.0, 14336.0]];
    let normals = [[1.0, 0.0], [0.6, 0.8], [0.0, -1.0]];
    let mut lines = Vec::new();
    for n in 0..12usize {
        let (amp, scale, octaves, style, style_name) = terms[n % terms.len()];
        let (seed, draw_scale, pos, normal) =
            ([7u64, 99, 123_456_789][n % 3], [1.0, 0.25][(n / 4) % 2], points[n % points.len()], normals[(n / 2) % normals.len()]);
        let mut recipe = land_rough();
        recipe.edge = vec![EdgeTerm::Rough { amp: Length::Px(amp), scale: Length::Px(scale), octaves, style }];
        let edge = EdgeStyle::of(&recipe, Seed(seed), draw_scale, &Overrides::default()).unwrap();
        let (noise, d) = (edge.noise(Lod::FULL, pos[0], pos[1]), edge.displacement(Lod::FULL, pos, normal));
        assert!(noise.abs() <= 1.0 && norm(d[0], d[1]) <= edge.limited_amp() + 1e-9 && edge.limited_amp() <= edge.amp);
        lines.push(format!(
            "  {{\"seed\": {seed}, \"amp_px\": {amp:?}, \"scale_px\": {scale:?}, \"octaves\": {octaves}, \"style\": \"{style_name}\", \"draw_scale\": {draw_scale:?}, \
             \"pos\": [{:?}, {:?}], \"normal\": [{:?}, {:?}], \"noise\": {noise:?}, \"noise_bits\": \"{:016x}\", \"amp_quanta\": {:?}, \"scale_quanta\": {:?}, \
             \"displacement\": [{:?}, {:?}], \"displacement_bits\": [\"{:016x}\", \"{:016x}\"]}}",
            pos[0],
            pos[1],
            normal[0],
            normal[1],
            noise.to_bits(),
            edge.limited_amp(),
            edge.scale,
            d[0],
            d[1],
            d[0].to_bits(),
            d[1].to_bits()
        ));
    }
    let file = format!("[\n{}\n]\n", lines.join(",\n"));
    assert!(serde_json::from_str::<Vec<serde_json::Value>>(&file).unwrap().len() == 12);
    let shown: String = file.lines().map(|l| format!("VEC|{l}\n")).collect();
    assert!(VECTORS.replace("\r\n", "\n") == file, "the vector file is out of date; it should be:\n{shown}");
}

const BOUNDARY_VECTORS: &str = include_str!("../../testdata/region_boundary_vectors.json");

/// `testdata/region_boundary_vectors.json` is exactly what `boundary_samples` gives for these
/// stacks (review of #59, finding 5): the wet edge's contract at the level of the boundary, with
/// the source geometry, the owners, the level of detail, the normals and the displaced samples.
/// The samples are the ones `derive` displaces: where validation reduced nothing, every displaced
/// sample is a point of the detailed outline.
#[test]
fn the_region_boundary_vectors_are_what_the_cpu_computes() {
    use fantasymapcraft_region::edge::{
        ADJACENT_RHO, CLEARANCE_FRACTION, CURVATURE_FRACTION, JUNCTION_AMPS, LAMBDA_AMPS, LOD_PITCH_PX, RHO_C_AMPS, SLOPE_MAX, STEP_MAX_AMPS,
    };
    use serde_json::json;
    // A rough term: amplitude and scale in pixels, octaves, style, seed.
    type Term = (f64, f64, u8, RoughStyle, &'static str, u64);
    let (land, reed): (Term, Term) = ((4.0, 28.0, 4, RoughStyle::Rocky, "rocky", 11), (2.0, 12.0, 3, RoughStyle::Ragged, "ragged", 23));
    let two = vec![(rect(0, 0, 24 * Q, 24 * Q), land), (rect(12 * Q, 8 * Q, 40 * Q, 20 * Q), reed)];
    // A case: its name, the stack's entries and the level of detail (map units per pixel).
    type Case = (&'static str, Vec<(MultiPolygon, Term)>, f64);
    let cases: Vec<Case> = vec![
        ("a square of one owner: corners", vec![(rect(0, 0, 24 * Q, 24 * Q), land)], 0.0),
        ("two owners: junctions and their cross-fade", two.clone(), 0.0),
        ("the two owners at 8 mu per pixel: octaves dropped", two, 8.0),
        ("a channel 3 mu wide: the clearance limit", vec![(rect(0, 0, 20 * Q, 12 * Q), land), (rect(0, 15 * Q, 20 * Q, 27 * Q), land)], 0.0),
    ];
    let point = |p: GridPoint| json!([p.x, p.y]);
    let (mut blocks, mut counts, mut on_outline, mut faded, mut limited) = (Vec::new(), Vec::new(), 0, 0, 0);
    for (name, entries, mu_per_px) in &cases {
        let stack = Stack::of(entries.iter().map(|(body, _)| (body.clone(), Mode::Add)).collect());
        let lod = Lod { mu_per_px: *mu_per_px };
        let number = |o: Owner| (1..=entries.len()).find(|&n| Owner::Entry(id(n)) == o).unwrap();
        let mut styles = BTreeMap::new();
        let mut owners = Vec::new();
        for (n, (body, term)) in (1..).zip(entries) {
            let mut recipe = land_rough();
            recipe.edge = vec![EdgeTerm::Rough { amp: Length::Px(term.0), scale: Length::Px(term.1), octaves: term.2, style: term.3 }];
            let style = EdgeStyle::of(&recipe, Seed(term.5), 1.0, &Overrides::default()).unwrap();
            styles.insert(Owner::Entry(id(n)), style);
            let polygon: Vec<_> = body.rings().flat_map(|r| r.points()).map(|&p| point(p)).collect();
            owners.push(json!({"owner": n, "mode": "add", "polygon": polygon, "seed": term.5, "amp_px": term.0, "scale_px": term.1, "octaves": term.2,
                "style": term.4, "draw_scale": 1.0, "amp_quanta": style.limited_amp(), "scale_quanta": style.scale}));
        }
        let (whole, all) = (stack.outline.to_region(), stack.outline.to_spans());
        let mut spans = all.iter();
        let mut outline = Vec::new();
        for (p, shape) in whole.polygons().iter().enumerate() {
            for (r, ring) in shape.rings().enumerate() {
                let owned: Vec<_> = spans
                    .next()
                    .unwrap()
                    .iter()
                    .map(|s| json!({"from": point(s.from), "owner": number(s.interval.owner), "segment": s.interval.segment, "t": s.interval.t}))
                    .collect();
                outline.push(json!({"polygon": p, "ring": r, "points": ring.points().iter().map(|&q| point(q)).collect::<Vec<_>>(), "spans": owned}));
            }
        }
        let samples = boundary_samples(&stack.outline, &styles, lod, &EdgeBudget::default()).unwrap();
        let detailed = derive(&stack.outline, &styles, lod, &Limits::default(), &EdgeBudget::default(), None).unwrap();
        let untouched = detailed.stats.reduced_cells + detailed.stats.zeroed_cells + detailed.stats.verify_zeroed_cells == 0 && !detailed.stats.stored_fallback;
        // On an edge of the detailed outline: a ring drops the points inside a straight run.
        let edges: Vec<(GridPoint, GridPoint)> = detailed.rings().flat_map(|r| r.edges()).collect();
        let drawn = |p: GridPoint| {
            let on = |a: GridPoint, b: GridPoint| i128::from(b.x - a.x) * i128::from(p.y - a.y) == i128::from(b.y - a.y) * i128::from(p.x - a.x);
            edges.iter().any(|&(a, b)| GridRect::new(a, b).contains(p) && on(a, b))
        };
        assert_eq!(samples.len() as u64, detailed.stats.samples, "{name}");
        let mut lines = Vec::new();
        for s in &samples {
            let d = s.displacement;
            let displaced = [s.pos[0] + d[0], s.pos[1] + d[1]];
            let blend: Vec<_> = s.blend.iter().filter(|b| b.1 > 0.0).map(|b| json!([number(b.0), b.1])).collect();
            assert!((s.blend.iter().map(|b| b.1).sum::<f64>() - 1.0).abs() < 1e-12 && norm(d[0], d[1]) <= s.raw.abs().min(s.limit) + 1e-9, "{name}: {s:?}");
            if let Some(n) = s.normal {
                assert!((norm(n[0], n[1]) - 1.0).abs() < 1e-12 && (d[0] * n[1] - d[1] * n[0]).abs() < 1e-6, "{name}: {s:?}");
            }
            if untouched && d != [0.0; 2] {
                let (x, y) = (fantasymapcraft_base::canon::to_grid(displaced[0]).unwrap(), fantasymapcraft_base::canon::to_grid(displaced[1]).unwrap());
                assert!(drawn(GridPoint::new(x, y)), "{name}: the sample {s:?} is not on the detailed outline");
                on_outline += 1;
            }
            faded += usize::from(blend.len() > 1);
            limited += usize::from(s.limit < s.raw.abs());
            let normal = s.normal.map_or(serde_json::Value::Null, |n| json!(n));
            lines.push(format!(
                "  {}",
                json!({"polygon": s.polygon, "ring": s.ring, "owner": number(s.owner), "pos": s.pos, "blend": blend, "normal": normal, "raw": s.raw,
                    "limit": s.limit, "displacement": d, "displaced": displaced})
            ));
        }
        counts.push((samples.len(), detailed.stats.octaves));
        let quanta_per_px = if *mu_per_px > 0.0 { mu_per_px * Q as f64 } else { Q as f64 };
        blocks.push(format!(
            "{{\"name\": {}, \"mu_per_px\": {mu_per_px:?}, \"quanta_per_px\": {quanta_per_px:?}, \"entries\": {}, \"outline\": {}, \"samples\": [\n{}\n]}}",
            json!(name),
            json!(owners),
            json!(outline),
            lines.join(",\n")
        ));
    }
    // The vectors hold what they are for: the detailed outline itself, junctions, limits, and a
    // coarser level with fewer samples and octaves.
    assert!(on_outline > 20 && faded > 4 && limited > 4, "{on_outline} on the outline, {faded} cross-faded, {limited} limited");
    assert!(counts[2].0 < counts[1].0 && counts[2].1 < counts[1].1, "{counts:?}");
    let about = "Boundary-level test vectors for the wet edge of a region (H2); our own work, written by the test that checks them. Lengths are quanta, \
                 1024 to a map unit, y down. A case has the entries of an append-only stack in order (each a polygon and its owner's rough term at its draw \
                 scale), the stored outline that results with its owner spans (segment and t as in brush::region), the level of detail (mu_per_px, 0 for \
                 every octave) and every sample of the boundary in ring order: its owner, the owners' fields blended there with their weights (own, next, \
                 previous; only those above 0), the smoothed outward unit normal (null where nothing is displaced), raw (the blended fields along the \
                 normal before the limit), limit (the clearance and curvature limit; null for none), and the displacement and the displaced point before \
                 validation. Numbers are the shortest decimals that read back as the same f64. gpu_tolerance: a wet edge agrees with a case when every \
                 displaced point is within displaced_px device pixels of the vector's (quanta_per_px quanta to the pixel) and every component of every \
                 normal within normal.";
    let constants = json!({"rho_c_amps": RHO_C_AMPS, "clearance_fraction": CLEARANCE_FRACTION, "curvature_fraction": CURVATURE_FRACTION,
        "junction_amps": JUNCTION_AMPS, "lambda_amps": LAMBDA_AMPS, "adjacent_rho": ADJACENT_RHO, "step_max_amps": STEP_MAX_AMPS, "slope_max": SLOPE_MAX,
        "lod_pitch_px": LOD_PITCH_PX});
    let file = format!(
        "{{\n\"about\": {},\n\"gpu_tolerance\": {},\n\"constants\": {constants},\n\"cases\": [\n{}\n]\n}}\n",
        json!(about),
        json!({"displaced_px": 0.125, "normal": 0.01}),
        blocks.join(",\n")
    );
    assert!(serde_json::from_str::<serde_json::Value>(&file).unwrap()["cases"].as_array().unwrap().len() == cases.len());
    let shown: String = file.lines().map(|l| format!("VEC2|{l}\n")).collect();
    assert!(BOUNDARY_VECTORS.replace("\r\n", "\n") == file, "the boundary vector file is out of date; it should be:\n{shown}");
}

/// E4, the stack's part (P1b-O4b; D124's wording): for every append that changes geometry (land
/// and water strokes, polygon fills, on seeded stacks across a few hundred map units and at grid
/// offsets of the cells), nothing of the stored outline or its owners outside the influence bound
/// changes: every edge whose bounds do not meet the body's bounds grown by the widest snap
/// tolerance (computed here from the body, not from what the edit reports; the plan's bound, grown
/// further by the edge program's reach, holds it) is in both outlines with the same spans, but for
/// the kept pieces of the edges the append cut (D124's exception: computed here as the old edges
/// whose bounds meet the bound and that are gone, a new edge outside it being such a piece when
/// both its ends lie within a quantum of one). Each append in the cells, as the stack applies it;
/// and, on the whole-ring path, the stack whose cut edge's kept piece is split beyond the bound
/// (#245's case), which needs the exception.
#[test]
fn nothing_outside_the_influence_bound_changes_for_any_edit() {
    let limits = Limits::default();
    let widest = fantasymapcraft_region::SNAP_TOLERANCES.iter().copied().max().unwrap();
    let edges = |o: &Outline| -> Vec<(GridPoint, GridPoint, Vec<fantasymapcraft_brush_model::OwnerSpan>)> {
        o.rings().flat_map(|r| r.edge_spans().map(|(a, b, s)| (a, b, s.to_vec())).collect::<Vec<_>>()).collect()
    };
    // The edges outside `rect` that are not kept pieces of edges cut in going from `before` to `after`.
    let outside = |before: &Outline, after: &Outline, rect: GridRect| -> (Vec<String>, Vec<String>) {
        let near = |p: GridPoint, (a, b): (GridPoint, GridPoint)| {
            let (ex, ey, px, py) = ((b.x - a.x) as f64, (b.y - a.y) as f64, (p.x - a.x) as f64, (p.y - a.y) as f64);
            let t = ((px * ex + py * ey) / (ex * ex + ey * ey)).clamp(0.0, 1.0);
            norm(px - t * ex, py - t * ey) <= 1.0
        };
        let (old, new) = (edges(before), edges(after));
        let cut: Vec<(GridPoint, GridPoint)> = old
            .iter()
            .filter(|(a, b, _)| GridRect::new(*a, *b).intersects(&rect) && !new.iter().any(|(c, d, _)| (c, d) == (a, b)))
            .map(|(a, b, _)| (*a, *b))
            .collect();
        let keep = |list: &[(GridPoint, GridPoint, Vec<_>)], excuse: bool| -> Vec<String> {
            let mut out: Vec<String> = list
                .iter()
                .filter(|(a, b, _)| !GridRect::new(*a, *b).intersects(&rect))
                .filter(|(a, b, _)| !(excuse && cut.iter().any(|&c| near(*a, c) && near(*b, c))))
                .map(|e| format!("{e:?}"))
                .collect();
            out.sort();
            out
        };
        (keep(&old, false), keep(&new, true))
    };
    let bound_of = |body: &MultiPolygon| {
        let b = body.bounds().unwrap();
        GridRect::new(GridPoint::new(b.min().x - widest, b.min().y - widest), GridPoint::new(b.max().x + widest, b.max().y + widest))
    };
    let mut checked = 0;
    for seed in 0..12u64 {
        let stack = random_stack(seed, 18);
        let shift = (seed as i64 % 4) * (1 << fantasymapcraft_region::CELL_LOG2) / 3;
        let mut outline = Outline::empty();
        let mut cells = fantasymapcraft_region::region_cells(&outline, &limits).unwrap();
        for (k, (body, mode)) in stack.entries.iter().enumerate() {
            let body = MultiPolygon::from_loops(
                &body.rings().map(|r| r.points().iter().map(|p| GridPoint::new(p.x + shift, p.y)).collect::<Vec<_>>()).collect::<Vec<_>>(),
                &limits,
                &BooleanBudget::default(),
            )
            .unwrap();
            let (applied, _) = fantasymapcraft_region::stack_apply_in(&mut cells, &body, *mode, id(k + 1), &limits, &RegionBudget::default()).unwrap();
            if applied.geometry_changed {
                let (before, after) = outside(&outline, &applied.outline, bound_of(&body));
                assert_eq!(before, after, "seed {seed}, entry {k}: an edge outside the bound changed");
                checked += 1;
            }
            outline = applied.outline;
        }
    }
    assert!(checked > 150, "{checked} edits checked");
    // #245's stack: the rectangle cuts a long edge whose kept piece, split at a vertex less than a
    // quantum from it, lies beyond the bound.
    let q = |v: &[(i64, i64)]| poly(&v.iter().map(|&(x, y)| (x * Q, y * Q)).collect::<Vec<_>>());
    let bodies = [
        (q(&[(-150, 50), (0, 100), (50, -100)]), Mode::Add),
        (q(&[(0, -150), (0, 0), (150, 150)]), Mode::Add),
        (q(&[(-100, 0), (50, 50), (100, 50)]), Mode::Remove),
        (poly(&[(30_000, -60_000), (110_000, -60_000), (110_000, -50_000), (30_000, -50_000)]), Mode::Add),
    ];
    let mut outline = Outline::empty();
    for (k, (body, mode)) in bodies.iter().enumerate() {
        let applied = stack_apply(&outline, body, *mode, id(k + 1), &limits, &RegionBudget::default()).unwrap();
        let (before, after) = outside(&outline, &applied.outline, bound_of(body));
        assert_eq!(before, after, "#245's stack, entry {k}: an edge outside the bound changed that is no kept piece of a cut edge");
        outline = applied.outline;
    }
}
