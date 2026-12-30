//! The hostile-input sweep: whatever arrives, nothing panics or hangs, and what is accepted is
//! canonical.

use craft_testkit::hostile::{HammerConfig, hammer};
use fantasymapcraft_base::{Limits, Mu};
use fantasymapcraft_geom::{BooleanBudget, GridPoint, Ring};

/// Bytes as numbers of every kind: raw bit patterns (NaN, infinities and subnormals included).
fn floats(bytes: &[u8]) -> Vec<f64> {
    bytes.as_chunks::<8>().0.iter().map(|c| f64::from_bits(u64::from_le_bytes(*c))).collect()
}

fn canonical(region: &fantasymapcraft_geom::MultiPolygon) {
    let limits = Limits::default();
    region.rings().for_each(|r| assert_eq!(Ring::new(r.points().iter().copied(), &limits).as_ref(), Ok(r), "body ring not canonical"));
}

/// The water line from hostile land and numbers: refused or built, never a panic, and what is
/// built is canonical.
#[test]
fn water_line_from_hostile_land() {
    use fantasymapcraft_region::{WaterBudget, WaterLine, water_line};
    let seed: Vec<u8> = [1.5f64, 0.15, 0.0, 0.0, 20_000.0, 0.0, 20_000.0, 9_000.0, -300.0, 4_000.0].iter().flat_map(|v| v.to_le_bytes()).collect();
    let budget = WaterBudget {
        max_vertices: 64,
        max_disc_vertices: 64,
        boolean: BooleanBudget { max_vertices: 20_000, max_segment_pairs: 200_000, ..BooleanBudget::default() },
    };
    hammer(&HammerConfig::new("brush water line", 2000), &seed, move |bytes| {
        let f = floats(bytes);
        let [d, w, rest @ ..] = &f[..] else { return };
        let Ok(line) = WaterLine::new(Mu(*d), Mu(*w)) else { return };
        let grid = |v: f64| (v % 1e7) as i64;
        let points: Vec<GridPoint> = rest.as_chunks::<2>().0.iter().take(30).map(|c| GridPoint::new(grid(c[0]), grid(c[1]))).collect();
        let Ok(land) = fantasymapcraft_geom::MultiPolygon::from_loops(&[points], &Limits::default(), &BooleanBudget::default()) else { return };
        if let Ok(out) = water_line(&land, &line, &Limits::default(), &budget) {
            canonical(&out);
        }
    });
}

/// #419's crashing input also goes through the hostile-input sweep: a 4,003-vertex
/// staircase, four owner spans per edge, with a far fill deleted below a corner fill.
#[test]
fn a_large_span_heavy_replay_from_hostile_caps_is_refused_or_valid() {
    use fantasymapcraft_brush_model::{Mode, Outline, Owner, OwnerInterval, OwnerSpan};
    use fantasymapcraft_region::{Checkpoints, DeepEdit, Flow, RegionBudget, StackOp, StackOps, deep_edit, stack_apply};
    let limits = Limits::default();
    let q = 1024;
    let side = 16 * q;
    let mut points = vec![GridPoint::new(0, 0)];
    for i in 0..2_000 {
        points.extend([GridPoint::new((i + 1) * side, i * side), GridPoint::new((i + 1) * side, (i + 1) * side)]);
    }
    points.extend([GridPoint::new(-64 * q, 2_000 * side), GridPoint::new(-64 * q, -64 * q)]);
    let region = fantasymapcraft_geom::MultiPolygon::from_loops(&[points], &limits, &BooleanBudget::default()).unwrap();
    let id = |n| fantasymapcraft_base::ObjectId::from_raw(n).unwrap();
    let owner = Owner::Entry(id(1));
    let spans = region
        .rings()
        .map(|r| {
            r.edges()
                .enumerate()
                .flat_map(|(segment, (a, b))| {
                    (0..4).map(move |j| OwnerSpan {
                        from: GridPoint::new(a.x + (b.x - a.x) * j / 4, a.y + (b.y - a.y) * j / 4),
                        interval: OwnerInterval { owner, segment: u32::try_from(segment).unwrap(), t: [j as f64 / 4.0, (j + 1) as f64 / 4.0] },
                    })
                })
                .collect()
        })
        .collect();
    let base = Outline::new(region, spans).unwrap();
    let rect = |x0, y0, x1, y1| {
        fantasymapcraft_geom::MultiPolygon::new([fantasymapcraft_geom::Polygon::new(
            Ring::new(
                [GridPoint::new(x0 * q, y0 * q), GridPoint::new(x1 * q, y0 * q), GridPoint::new(x1 * q, y1 * q), GridPoint::new(x0 * q, y1 * q)],
                &limits,
            )
            .unwrap(),
            [],
        )])
    };
    let far = rect(-6_000, -40, -5_960, -20);
    let corner = 16_000;
    let near = rect(corner - 4, corner - 20, corner + 20, corner + 4);
    let first = stack_apply(&base, &far, Mode::Add, id(2), &limits, &RegionBudget::default()).unwrap().outline;
    let before = stack_apply(&first, &near, Mode::Add, id(3), &limits, &RegionBudget::default()).unwrap().outline;
    let expected = stack_apply(&base, &near, Mode::Add, id(3), &limits, &RegionBudget::default()).unwrap().outline;
    hammer(&HammerConfig::new("large span-heavy replay caps", 40), &5_400_000u64.to_le_bytes(), move |bytes| {
        let Some(cap) = bytes.first_chunk::<8>().map(|b| u64::from_le_bytes(*b) % 16_000_000) else { return };
        let budget = RegionBudget { boolean: BooleanBudget { max_bytes: cap, ..BooleanBudget::default() } };
        let ops = [StackOp::Body { body: &far, mode: Mode::Add, owner: id(2), budget }, StackOp::Body { body: &near, mode: Mode::Add, owner: id(3), budget }];
        let mut checkpoints = Checkpoints::new(&base);
        let original = format!("{checkpoints:?}");
        match deep_edit(StackOps { base: &base, ops: &ops }, 0, DeepEdit::Delete, &before, &mut checkpoints, &limits, &mut |_| Flow::Continue) {
            Ok(done) => {
                done.outline.validate(&limits).unwrap();
                assert!(done.outline == expected);
            }
            Err(_) => assert_eq!(format!("{checkpoints:?}"), original, "a refusal changed checkpoints"),
        }
    });
}

/// Coast treatments from hostile land and numbers, whole and in a window: refused or drawn, never
/// a panic, and every area drawn is canonical. Two seeds: a small coast at ordinary distances, and
/// a square thousands of map units across (sparse long edges) with a hair-thin pen and the least
/// distances it accepts, which reaches the counts made before stations, anchors and the
/// hatching's index are built.
#[test]
fn treatments_from_hostile_land() {
    use fantasymapcraft_base::Seed;
    use fantasymapcraft_region::{CoastTreatment, Hatching, Lod, Pen, Ripples, Shallows, TreatmentBudget, Unmetered, treat, treat_in};
    let bytes = |v: &[f64]| -> Vec<u8> { v.iter().flat_map(|v| v.to_le_bytes()).collect() };
    let seeds = [
        bytes(&[0.3, 0.4, 0.2, 0.3, 3.0, 2.0, 1.3, 0.5, 6.0, 0.0, 0.2, 0.0, 0.0, 20_000.0, 0.0, 20_000.0, 9_000.0, -300.0, 4_000.0]),
        bytes(&[0.002, 0.0, 0.0, 0.0, 0.3, 0.5, 1.0, 0.0, 0.3, 0.0, 0.0, 0.0, 0.0, 9.0e6, 0.0, 9.0e6, 9.0e6, 0.0, 9.0e6]),
    ];
    let budget = TreatmentBudget {
        max_vertices: 64,
        per_level: 4,
        boolean: BooleanBudget { max_vertices: 40_000, max_segment_pairs: 400_000, ..BooleanBudget::default() },
        max_points: 200_000,
        max_work: 2_000_000,
        cell_floor: 32,
    };
    for seed in &seeds {
        hammer(&HammerConfig::new("coast treatment", 400), seed, move |bytes| {
            let f = floats(bytes);
            let [w, swell, wobble, breaks, first, spacing, growth, jitter, depth, lod, smoothing, rest @ ..] = &f[..] else { return };
            let Ok(pen) = Pen::new(Mu(*w), *swell, Mu(*wobble), *breaks) else { return };
            let ripples = Ripples::new(3, Mu(*first), Mu(*spacing), *growth, 0.5, pen).ok();
            let shallows = Shallows::new(Mu(*depth), 3, 0.5).ok();
            let hatching = Hatching::new(Mu(*first), Mu(*first + *depth), Mu(*spacing), *jitter, pen).ok();
            let Ok(t) = CoastTreatment::new(Mu(*smoothing), ripples, shallows, hatching, Seed(3)) else { return };
            let grid = |v: f64| (v % 1e7) as i64;
            let points: Vec<GridPoint> = rest.as_chunks::<2>().0.iter().take(30).map(|c| GridPoint::new(grid(c[0]), grid(c[1]))).collect();
            let Ok(land) = fantasymapcraft_geom::MultiPolygon::from_loops(&[&points], &Limits::default(), &BooleanBudget::default()) else { return };
            if let Ok(out) = treat(&land, &t, Lod { mu_per_px: *lod }, &Limits::default(), &budget) {
                out.areas().for_each(|a| canonical(a));
            }
            // In a window from two of its points (the treatment's own window code: the cut, its
            // check, the map's edge), the same.
            if let (Some(a), Some(b)) = (points.first(), points.get(points.len() / 2)) {
                let window = fantasymapcraft_geom::GridRect::new(*a, *b);
                if let Ok(out) = treat_in(&land, window, &t, Lod { mu_per_px: *lod }, &Limits::default(), &budget, &mut Unmetered) {
                    out.areas().for_each(|a| canonical(a));
                }
            }
        });
    }
}
