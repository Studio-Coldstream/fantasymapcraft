//! The hostile-input sweep of `geom`'s public constructors: whatever arrives, nothing panics or
//! hangs, and what is accepted is canonical.

use craft_testkit::hostile::{HammerConfig, hammer};
use fantasymapcraft_base::{Limits, Mu};
use fantasymapcraft_geom::{
    Account, BoolOp, BooleanBudget, CellId, CellIndex, CellSize, GeomError, GridPoint, GridRect, MultiPolygon, Refit, Ring, StrokeCap, StrokeJoin, StrokeStyle,
    boolean, boolean_counted, disc, flatten_cubic, flatten_quadratic, grow, grow_counted, loops_from_bezpath, refit, restricted_boolean, stroke_outline,
};
use kurbo::BezPath;

/// Bytes as points: each 8 bytes are two `i32` coordinates, scaled up by the first byte's low bits
/// so that some land past the map's edge.
fn points(bytes: &[u8]) -> Vec<GridPoint> {
    let shift = bytes.first().map_or(0, |b| u32::from(b & 7));
    bytes
        .as_chunks::<8>()
        .0
        .iter()
        .map(|c| {
            let [x0, x1, x2, x3, y0, y1, y2, y3] = *c;
            let (x, y) = (i32::from_le_bytes([x0, x1, x2, x3]), i32::from_le_bytes([y0, y1, y2, y3]));
            GridPoint::new(i64::from(x) << shift, i64::from(y) << shift)
        })
        .collect()
}

#[test]
fn rings_booleans_and_curves_from_hostile_points() {
    let square: Vec<u8> = [(0i32, 0i32), (1000, 0), (1000, 1000), (0, 1000), (500, 500), (-200, 700)]
        .iter()
        .flat_map(|&(x, y)| [x.to_le_bytes(), y.to_le_bytes()].concat())
        .collect();
    hammer(&HammerConfig::new("geom rings", 3000), &square, |bytes| {
        let limits = Limits::default();
        let pts = points(bytes);
        if let Ok(ring) = Ring::new(pts.iter().copied(), &limits) {
            assert_eq!(Ring::new(ring.points().iter().copied(), &limits).as_ref(), Ok(&ring), "not canonical");
        }
        if let Ok(region) = MultiPolygon::from_loops(std::slice::from_ref(&pts), &limits, &BooleanBudget::default()) {
            let area = region.bounds().unwrap_or(GridRect::new(GridPoint::new(0, 0), GridPoint::new(1, 1)));
            for (tolerance, most) in [(0.0, 1e12), (f64::NAN, f64::INFINITY), (1.0, 1000.0)] {
                refit(&region, &Refit { area, tolerance, most }, &limits, &mut |_| true);
            }
        }
        // Raw loops go through the booleans whether or not they make a canonical ring: crossing,
        // zero-area, repeated and off-map points included.
        let small = BooleanBudget { max_vertices: 4096, max_segment_pairs: 10_000, ..BooleanBudget::default() };
        if let Ok(m) = MultiPolygon::from_loops(&[&pts[..]], &limits, &small) {
            m.rings().for_each(|r| assert_eq!(Ring::new(r.points().iter().copied(), &limits).as_ref(), Ok(r), "boolean output not canonical"));
            let other = MultiPolygon::from_loops(&[[GridPoint::new(0, 0), GridPoint::new(700, 0), GridPoint::new(0, 700)]], &limits, &small).unwrap();
            for op in [BoolOp::Union, BoolOp::Intersection, BoolOp::Difference, BoolOp::Xor] {
                let _ = boolean(&m, &other, op, &limits, &small);
            }
        }
        if let [a, b, c, d, ..] = pts[..] {
            let n_max = u32::try_from(b.y.unsigned_abs() % (1 << 21)).unwrap_or(0);
            let _ = flatten_cubic([a, b, c, d], Mu(0.25), n_max, &limits);
            let _ = flatten_quadratic([a, b, c], Mu(0.25), n_max, &limits);
            let _ = disc(a, Mu((b.x as f64).abs() / 1024.0), Mu(0.25), n_max.min(4096), &limits);
        }
    });
}

#[test]
fn regions_from_hostile_path_text() {
    let seed = b"M0,0 C10,20 30,-5 40,40 Q60,10 80,0 L1e3,1e3 Z M5,5 L6,5 L6,6 Z";
    hammer(&HammerConfig::new("geom paths", 3000), seed, |bytes| {
        let Ok(text) = std::str::from_utf8(bytes) else { return };
        let Ok(path) = BezPath::from_svg(text) else { return };
        let limits = Limits::default();
        if let Ok(rings) = loops_from_bezpath(&path, Mu(0.05), 4096, &limits, 100_000) {
            let _ = MultiPolygon::from_loops(&rings, &limits, &BooleanBudget { max_vertices: 100_000, max_segment_pairs: 100_000, ..BooleanBudget::default() });
        }
    });
}

/// The cell index and the restricted boolean on regions made of hostile points, with cells from
/// one quantum to far larger than the map: built or refused, computed or refused, never a panic
/// or a hang; and whatever the restricted path computes is what the whole-ring path computes.
#[test]
fn cell_indexes_and_restricted_booleans_from_hostile_points() {
    let seed: Vec<u8> = [(0i32, 0i32), (900, 40), (1000, 1000), (-30, 800), (500, 300), (1500, 350), (1400, 700), (450, 650), (128, 6)]
        .iter()
        .flat_map(|&(x, y)| [x.to_le_bytes(), y.to_le_bytes()].concat())
        .collect();
    let computed = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counter = computed.clone();
    hammer(&HammerConfig::new("geom restricted", 1500), &seed, move |bytes| {
        let limits = Limits::default();
        let pts = points(bytes);
        let Some((&knobs, pts)) = pts.split_last() else { return };
        let (first, second) = pts.split_at(pts.len() / 2);
        let small = BooleanBudget { max_vertices: 4096, max_segment_pairs: 10_000, ..BooleanBudget::default() };
        let (Ok(a), Ok(b)) = (MultiPolygon::from_loops(&[first], &limits, &small), MultiPolygon::from_loops(&[second], &limits, &small)) else { return };
        let Ok(size) = CellSize::new((knobs.x.unsigned_abs() % 64) as u32) else { return };
        let Ok(mut index) = CellIndex::build(&a, size, &limits) else { return };
        // The index holds the region with its rings paired by its local rule where they touch.
        let held = index.region(&limits).expect("the index does not give a region back");
        // Corners anywhere, as far as a `CellId` reaches: never a panic, and outside the region's
        // bounds not land.
        let reach = |v: i64| v.wrapping_shl(32);
        for cell in [
            CellId { x: 0, y: i64::MAX },
            CellId { x: i64::MIN, y: 0 },
            CellId { x: i64::MAX, y: i64::MIN },
            CellId { x: reach(knobs.x), y: reach(knobs.y) },
            CellId { x: knobs.y, y: knobs.x },
        ] {
            let land = index.corner_winding(cell) != 0;
            let corner = (i128::from(cell.x) << size.log2(), i128::from(cell.y) << size.log2());
            let inside = held.bounds().is_some_and(|b| {
                (i128::from(b.min().x)..=i128::from(b.max().x)).contains(&corner.0) && (i128::from(b.min().y)..=i128::from(b.max().y)).contains(&corner.1)
            });
            assert!(inside || !land, "{cell:?} at cells of 2^{} is land outside the region", size.log2());
        }
        let op = [BoolOp::Union, BoolOp::Difference, BoolOp::Xor, BoolOp::Intersection][(knobs.y.unsigned_abs() % 4) as usize];
        let expansion = (knobs.y.unsigned_abs() / 4 % 4) as u32;
        if restricted_boolean(&mut index, &b, op, expansion, &limits, &small).is_ok() {
            // The whole-ring path counts the whole region against the budget, so it may refuse.
            let Ok(whole) = boolean(&a, &b, op, &limits, &BooleanBudget::default()) else { return };
            let paired = CellIndex::build(&whole, size, &limits).unwrap();
            assert_eq!(index.region(&limits), paired.region(&limits), "{op:?} at expansion {expansion}, cells of 2^{}", size.log2());
            assert_eq!(index.contents(), paired.contents());
            counter.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        } else {
            assert_eq!(index.region(&limits).as_ref(), Ok(&held), "a refusal changed the index");
        }
    });
    // The sweep is not all refusals.
    let computed = computed.load(std::sync::atomic::Ordering::Relaxed);
    assert!(computed > 100, "only {computed} hostile inputs were computed");
}

/// `grow` on regions made of hostile points, seeded with #481's nearly straight corner of a coast
/// (where the engine's outline left a notch that `grow` now closes), and with that corner closed
/// the other way, convex, grown by two map units (where the engine's round join goes the long way
/// round it, which `grow` counts before the engine runs, #488; checked by
/// `geom/lib::grow::tests::the_rounds_counted_are_at_least_the_engines`): grown or refused, never
/// a panic or a hang, and what is grown is canonical and holds the region.
#[test]
fn grown_regions_from_hostile_points() {
    let seed = |far: (i32, i32), by: &[u8]| -> Vec<u8> {
        [far, (425_984, 187_086), (422_175, 196_608), (415_356, 213_656)]
            .iter()
            .flat_map(|&(x, y)| [x.to_le_bytes(), y.to_le_bytes()].concat())
            .chain(by.iter().copied())
            .collect()
    };
    for (label, seed) in [("geom grow", seed((300_000, 150_000), &[])), ("geom grow convex", seed((540_000, 250_000), &[16]))] {
        hammer(&HammerConfig::new(label, 1500), &seed, |bytes| {
            let limits = Limits::default();
            let small = BooleanBudget { max_vertices: 4096, max_segment_pairs: 10_000, ..BooleanBudget::default() };
            let pts = points(bytes);
            let Ok(region) = MultiPolygon::from_loops(&[&pts[..]], &limits, &small) else { return };
            let by = Mu(f64::from(bytes.last().copied().unwrap_or(0)) / 8.0);
            if let Ok(grown) = grow(&region, by, Mu(0.25), &limits, &small) {
                grown.rings().for_each(|r| assert_eq!(Ring::new(r.points().iter().copied(), &limits).as_ref(), Ok(r), "grown region not canonical"));
                if let Ok(left) = boolean(&region, &grown, BoolOp::Difference, &limits, &small) {
                    assert!(left.is_empty(), "the grown region holds the region");
                }
            }
        });
    }
}

/// `stroke_outline` of paths of hostile points, open and closed, of every cap and join, of widths from two steps to far past any map and
/// miter limits up to far past any miter, seeded with a path that crosses itself, turns back and doubles a point, and with one that turns
/// back by all but a hair: outlined or refused within a small budget, never a panic or a hang, and what is outlined is canonical and holds
/// the path's bevelled stroke with butt ends, a part of every other.
#[test]
fn stroke_outlines_from_hostile_points() {
    static DONE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    static REFUSED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let seed = |points: &[(i32, i32)], wide: u8, how: u8| -> Vec<u8> {
        points.iter().flat_map(|&(x, y)| [x.to_le_bytes(), y.to_le_bytes()].concat()).chain([wide, how]).collect()
    };
    let tangled = [(0, 0), (20_000, 15_000), (20_000, 0), (20_000, 0), (0, 15_000), (20_000, 0), (9, 9)];
    let hair = [(-100_000_000, 0), (0, 0), (-100_000_000, 1)];
    // The last with a miter as long as it takes; the second as wide as numbers go beside a map, with square ends.
    let seeds = [("tangled", seed(&tangled, 44, 7)), ("far too wide", seed(&tangled, 63 * 4 + 2, 1)), ("near reversal", seed(&hair, 4, 9 * 3 + 3))];
    for (label, seed) in seeds {
        hammer(&HammerConfig::new(&format!("geom stroke outline {label}"), 2000), &seed, |bytes| {
            let (limits, path) = (Limits::default(), points(bytes));
            let small = BooleanBudget { max_vertices: 4096, max_segment_pairs: 10_000, ..BooleanBudget::default() };
            let [.., wide, how] = bytes else { return };
            let cap = [StrokeCap::Butt, StrokeCap::Square, StrokeCap::Round][usize::from(how % 3)];
            let limit = [1.0, 1.5, 4.0, 3e8, f64::MAX][usize::from(how / 9 % 5)];
            let join = [StrokeJoin::Bevel, StrokeJoin::Miter { limit }, StrokeJoin::Round][usize::from(how / 3 % 3)];
            // In steps, 2⁰ to 2⁶³ times 1 to 1¾.
            let width = Mu((1u64 << (wide / 4)) as f64 * (1.0 + f64::from(wide % 4) / 4.0) / 1024.0);
            let tolerance = Mu((width.0 / 1000.0).clamp(0.05, 1e6));
            let outline = |cap, join| stroke_outline(&path, how & 128 != 0, &StrokeStyle { width, cap, join }, tolerance, &limits, &small);
            let Ok(all) = outline(cap, join) else {
                REFUSED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                return;
            };
            all.rings().for_each(|r| assert_eq!(Ring::new(r.points().iter().copied(), &limits).as_ref(), Ok(r), "outline not canonical"));
            if let Ok(least) = outline(StrokeCap::Butt, StrokeJoin::Bevel)
                && let Ok(left) = boolean(&least, &all, BoolOp::Difference, &limits, &small)
            {
                assert!(left.rings().all(crate::outline::thin), "the plain stroke lies in the other: {left:?}");
                DONE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
        });
    }
    let [done, refused] = [&DONE, &REFUSED].map(|n| n.load(std::sync::atomic::Ordering::Relaxed));
    assert!(done > 500 && refused > 500, "{done} hostile paths were outlined and {refused} refused");
}

/// #673: the counted operations (a grow, a boolean and a region of loops) on hostile points, in a
/// run's account capped at up to 64 KiB (from the input, so a refusal comes at every stage of
/// them) and in one not capped: never a panic or a hang; what they give is what the same
/// operations give uncounted; they are refused for want of memory only, or as those are; and after
/// each the account holds what its result keeps, or nothing once refused.
#[test]
fn counted_operations_from_hostile_points() {
    let seed: Vec<u8> = [(540_000i32, 250_000i32), (425_984, 187_086), (422_175, 196_608), (415_356, 213_656)]
        .iter()
        .flat_map(|&(x, y)| [x.to_le_bytes(), y.to_le_bytes()].concat())
        .chain([16])
        .collect();
    hammer(&HammerConfig::new("geom counted", 1000), &seed, |bytes| {
        let limits = Limits::default();
        let small = BooleanBudget { max_vertices: 4096, max_segment_pairs: 10_000, ..BooleanBudget::default() };
        let pts = points(bytes);
        let by = Mu(f64::from(bytes.last().copied().unwrap_or(0)) / 8.0);
        let other = MultiPolygon::from_loops(&[[GridPoint::new(0, 0), GridPoint::new(700_000, 0), GridPoint::new(0, 700_000)]], &limits, &small).unwrap();
        let region = MultiPolygon::from_loops(&[&pts[..]], &limits, &small);
        let tight = 256 * u64::from(bytes.get(1).copied().unwrap_or(0));
        for cap in [tight, u64::MAX] {
            let mut account = Account::new(cap);
            let check = |account: &mut Account, counted: Result<MultiPolygon, GeomError>, plain: Result<MultiPolygon, GeomError>| match counted {
                Ok(m) => {
                    assert_eq!(plain.as_ref(), Ok(&m), "counting changed the result");
                    assert_eq!(Some(account.held()), m.heap_bytes(), "the account holds the result");
                    account.release(account.held());
                }
                Err(GeomError::TooMuchMemory { .. }) => assert_eq!(account.held(), 0, "a refusal leaves nothing counted"),
                Err(e) => assert_eq!(plain, Err(e), "refused as uncounted"),
            };
            let counted = MultiPolygon::from_loops_counted(&[&pts[..]], &limits, &small, &mut account);
            check(&mut account, counted, region.clone());
            let Ok(region) = &region else { continue };
            let counted = grow_counted(region, by, Mu(0.25), &limits, &small, &mut account);
            check(&mut account, counted, grow(region, by, Mu(0.25), &limits, &small));
            let counted = boolean_counted(region, &other, BoolOp::Union, &limits, &small, &mut account);
            check(&mut account, counted, boolean(region, &other, BoolOp::Union, &limits, &small));
        }
    });
}
