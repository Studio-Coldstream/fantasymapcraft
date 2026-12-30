//! The hostile-input and limits sweep: every parameter is bounded before work; degenerate areas,
//! zero and huge spacings and instance caps are refused by name or give valid fills; whatever
//! arrives, nothing panics or hangs.

use craft_testkit::hostile::{HammerConfig, hammer};
use fantasymapcraft_base::{Limits, Mu, ObjectId, Seed};
use fantasymapcraft_doc::object::{MAX_SCALE, MAX_SPACING_MU, SCALE_ONE};
use fantasymapcraft_doc::{FillArea, PlacementOverrides, SlotKey, Xform};
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon};
use fantasymapcraft_scatter::{
    Counters, Dirty, Existing, MAX_RECTS, Mask, ScatterBudget, ScatterError, Scattered, Settled, Shapes, Spray, Within, fill, rederive, rederive_within, spray,
};

use crate::{Q, Threads, area, blob, grid, inside, mix, rect, slot};

fn run(a: &FillArea, fp: &[Mu], mask: &Mask, budget: &ScatterBudget) -> Result<Scattered, ScatterError> {
    fill(a, fp, mask, &Limits::default(), budget, &Threads(2))
}

fn line_spray() -> Spray {
    Spray {
        mix: mix(&[1]),
        spacing: Mu(3.0),
        half_width: Mu(4.0),
        density: 1.0,
        size: [SCALE_ONE, SCALE_ONE],
        rotation: [0, 0],
        flip: false,
        edge_falloff: 0.0,
        keep_on_land: false,
        seed: Seed(1),
    }
}

fn refused_as<T: std::fmt::Debug>(result: Result<T, ScatterError>, setting: &str) {
    match result {
        Err(ScatterError::Parameter { name, .. }) => assert_eq!(name, setting),
        other => panic!("{setting}: expected a refusal naming it, got {other:?}"),
    }
}

#[test]
fn every_setting_out_of_range_is_refused_by_name() {
    let base = area(rect(0.0, 0.0, 50.0, 50.0), 3.0, 1.0, 1);
    let budget = ScatterBudget::default();
    let fp = [Mu(1.0), Mu(1.0)];
    for v in [f64::NAN, f64::INFINITY, -1.0, 1e12] {
        // `doc`'s own checks refuse a fill area's values.
        for bad in [FillArea { spacing_mu: v, ..base.clone() }, FillArea { density: v, ..base.clone() }, FillArea { edge_falloff: v, ..base.clone() }] {
            assert!(matches!(run(&bad, &fp, &Mask::default(), &budget), Err(ScatterError::Area(_))), "{v} accepted");
        }
        refused_as(run(&base, &[Mu(v), Mu(1.0)], &Mask::default(), &budget), "footprint");
        let line = [GridPoint::new(0, 0), GridPoint::new(100 * Q, 0)];
        let l = Mask::default();
        let (limits, b) = (Limits::default(), &budget);
        refused_as(spray(&line, &Spray { spacing: Mu(v), ..line_spray() }, &[Mu(1.0)], &l, &limits, b), "spacing");
        refused_as(spray(&line, &Spray { half_width: Mu(v), ..line_spray() }, &[Mu(1.0)], &l, &limits, b), "half_width");
        refused_as(spray(&line, &Spray { density: v, ..line_spray() }, &[Mu(1.0)], &l, &limits, b), "density");
        refused_as(spray(&line, &Spray { edge_falloff: v, ..line_spray() }, &[Mu(1.0)], &l, &limits, b), "edge_falloff");
        refused_as(spray(&line, &line_spray(), &[Mu(v)], &l, &limits, b), "footprint");
    }
    // A spacing under a quantum is refused, not rounded to nothing.
    refused_as(run(&FillArea { spacing_mu: 1e-9, ..base.clone() }, &fp, &Mask::default(), &budget), "spacing");
    // A footprint far wider than the spacing would read the mask far afield.
    refused_as(run(&base, &[Mu(100.0), Mu(1.0)], &Mask::default(), &budget), "footprint");
    assert!(matches!(run(&base, &[Mu(1.0)], &Mask::default(), &budget), Err(ScatterError::Footprints { got: 1, mix: 2 })));
    for recipe in [0, fantasymapcraft_scatter::RECIPE_VERSION + 1] {
        assert!(matches!(run(&FillArea { recipe_version: recipe, ..base.clone() }, &fp, &Mask::default(), &budget), Err(ScatterError::Area(_))));
    }
    assert!(matches!(run(&FillArea { keep_on_land: true, ..base.clone() }, &fp, &Mask::default(), &budget), Err(ScatterError::NoLand)));
    assert!(matches!(run(&FillArea { mix: Vec::new(), ..base.clone() }, &[], &Mask::default(), &budget), Err(ScatterError::Area(_))));
    let few = []; // A single point is now a valid disc; an empty path is still invalid.
    assert!(matches!(spray(&few, &line_spray(), &[Mu(1.0)], &Mask::default(), &Limits::default(), &budget), Err(ScatterError::Spine { .. })));
}

#[test]
fn work_past_the_budget_is_refused_before_it_is_done() {
    let fp = [Mu(0.0), Mu(0.0)];
    let budget = ScatterBudget::default();
    // A continent at a pebble's spacing spans billions of cells.
    let huge = area(rect(-500_000.0, -500_000.0, 500_000.0, 500_000.0), 1.0, 1.0, 1);
    let r = run(&huge, &fp, &Mask::default(), &budget);
    assert!(matches!(r, Err(ScatterError::TooManyCells { .. })), "{r:?}");
    // The instance cap refuses, it does not cut the fill short.
    let a = area(rect(0.0, 0.0, 100.0, 100.0), 2.0, 1.0, 1);
    let r = run(&a, &fp, &Mask::default(), &ScatterBudget { max_instances: 10, ..budget });
    assert!(matches!(r, Err(ScatterError::TooManyInstances { max: 10, .. })), "{r:?}");
    // A mask past its vertex budget.
    let land = blob(&mut crate::Stream::new(1), [50.0, 50.0], 80.0, 0.3, 600);
    let land_mask = Mask { land: Some(&land), avoid: &[], stands: &[], hulls: &[] };
    let r = run(&FillArea { keep_on_land: true, ..a.clone() }, &fp, &land_mask, &ScatterBudget { max_mask_vertices: 100, ..budget });
    assert!(matches!(r, Err(ScatterError::TooManyVertices { .. })), "{r:?}");
    // Spines past the point budget, and too long for their spacing.
    let long: Vec<GridPoint> = (0..5000).map(|i| GridPoint::new(i * Q, 0)).collect();
    let r = spray(&long, &line_spray(), &[Mu(1.0)], &Mask::default(), &Limits::default(), &budget);
    assert!(matches!(r, Err(ScatterError::Spine { .. })), "{r:?}");
    let far = [GridPoint::new(-900_000 * Q, 0), GridPoint::new(900_000 * Q, 0)];
    let r = spray(&far, &Spray { spacing: Mu(0.01), ..line_spray() }, &[Mu(0.0)], &Mask::default(), &Limits::default(), &budget);
    assert!(matches!(r, Err(ScatterError::TooManyStations { .. })), "{r:?}");
    // The ceilings hold whatever a caller sets.
    let wide = ScatterBudget {
        max_cells: u64::MAX,
        max_instances: usize::MAX,
        max_mask_vertices: usize::MAX,
        max_spine: usize::MAX,
        max_inserts: u64::MAX,
        max_existing: usize::MAX,
    };
    let r = run(&huge, &fp, &Mask::default(), &wide);
    assert!(matches!(r, Err(ScatterError::TooManyCells { .. })), "{r:?}");
}

#[test]
fn degenerate_areas_and_extreme_spacings_give_valid_fills() {
    let fp = [Mu(0.0), Mu(0.0)];
    let budget = ScatterBudget::default();
    let shapes = [
        // A sliver a quantum wide.
        crate::region([GridPoint::new(0, 0), GridPoint::new(200 * Q, 1), GridPoint::new(0, 2)]),
        // Smaller than a cell.
        rect(0.0, 0.0, 0.5, 0.5),
        // Three quanta.
        crate::region([GridPoint::new(0, 0), GridPoint::new(1, 0), GridPoint::new(0, 1)]),
        // At the map's edge.
        rect(999_000.0, 999_000.0, 999_999.0, 999_999.0),
    ];
    for shape in shapes {
        for spacing in [1.0 / 1024.0, 0.01, 3.0, 1000.0, MAX_SPACING_MU] {
            let a = area(shape.clone(), spacing, 1.0, 3);
            match run(&a, &fp, &Mask::default(), &budget) {
                Ok(f) => {
                    assert!(f.placed.iter().all(|p| inside(&shape, p.xform.point())), "an instance outside a degenerate area");
                }
                Err(ScatterError::TooManyCells { .. } | ScatterError::TooManyInstances { .. }) => {}
                Err(e) => panic!("spacing {spacing}: {e:?}"),
            }
        }
    }
    // The largest scale with a footprint at the limit is accepted.
    let a = FillArea { size: [MAX_SCALE, MAX_SCALE], ..area(rect(0.0, 0.0, 400.0, 400.0), 40.0, 1.0, 3) };
    assert!(run(&a, &[Mu(0.5), Mu(0.5)], &Mask::default(), &budget).is_ok());
}

/// Bytes as numbers of every kind: raw bit patterns (NaN, infinities and subnormals included).
fn floats(bytes: &[u8]) -> Vec<f64> {
    bytes.as_chunks::<8>().0.iter().map(|c| f64::from_bits(u64::from_le_bytes(*c))).collect()
}

#[test]
fn fills_and_sprays_from_hostile_numbers() {
    let seed: Vec<u8> = [4.0f64, 0.8, 0.5, 1.0, 0.0, 0.0, 60.0, 0.0, 60.0, 50.0, 0.0, 50.0, 10.0, 70.0].iter().flat_map(|v| v.to_le_bytes()).collect();
    let budget = ScatterBudget { max_cells: 20_000, ..ScatterBudget::default() };
    hammer(&HammerConfig::new("scatter fills and sprays", 800), &seed, move |bytes| {
        let f = floats(bytes);
        let [spacing, density, falloff, footprint, rest @ ..] = &f[..] else { return };
        let pts: Vec<GridPoint> = rest.as_chunks::<2>().0.iter().take(24).map(|c| grid([c[0] % 4096.0, c[1] % 4096.0])).collect();
        let land = blob(&mut crate::Stream::new(bytes.len() as u64), [30.0, 30.0], 40.0, 0.5, 16);
        let mask = Mask { land: Some(&land), avoid: std::slice::from_ref(&land), stands: &[], hulls: &[] };
        if let Ok(shape) = MultiPolygon::from_loops(std::slice::from_ref(&pts), &Limits::default(), &Default::default())
            && !shape.is_empty()
        {
            let a = FillArea { edge_falloff: *falloff, keep_on_land: bytes.len() % 2 == 0, ..area(shape.clone(), *spacing, *density, bytes.len() as u64) };
            if let Ok(fill) = run(&a, &[Mu(*footprint), Mu(*footprint)], &mask, &budget) {
                assert!(fill.placed.iter().all(|p| inside(&shape, p.xform.point())));
            }
        }
        let s = Spray { spacing: Mu(*spacing), density: *density, edge_falloff: *falloff, half_width: Mu(footprint.abs() * 3.0), ..line_spray() };
        let _ = spray(&pts, &s, &[Mu(*footprint)], &mask, &Limits::default(), &budget);
    });
}

#[test]
fn rederiving_is_bounded_and_refuses_a_bad_spacing() {
    let a = area(rect(0.0, 0.0, 60.0, 60.0), 3.0, 1.0, 2);
    let f = run(&a, &[Mu(0.0), Mu(0.0)], &Mask::default(), &ScatterBudget::default()).unwrap();
    let existing: Vec<Existing> = f
        .placed
        .iter()
        .enumerate()
        .map(|(i, p)| Existing {
            id: ObjectId::from_raw(i as u64 + 1).unwrap(),
            slot: p.slot,
            choice: p.choice.clone(),
            xform: p.xform,
            placement: PlacementOverrides { pinned: true, ..PlacementOverrides::default() },
        })
        .collect();
    let budget = ScatterBudget::default();
    for v in [f64::NAN, f64::INFINITY, -1.0, 0.0, 1e-9, 1e12] {
        refused_as(rederive(&f, &existing, Mu(v), &budget), "spacing");
    }
    let small = ScatterBudget { max_existing: existing.len() - 1, ..budget };
    let r = rederive(&f, &existing, Mu(3.0), &small);
    assert!(matches!(r, Err(ScatterError::TooManyExisting { .. })), "{r:?}");
    let r = rederive(&f, &[], Mu(3.0), &small);
    assert!(matches!(r, Err(ScatterError::TooManyExisting { .. })), "a fresh fill past the budget: {r:?}");
    assert!(rederive(&f, &existing, Mu(3.0), &budget).is_ok());
}

#[test]
fn a_tall_dirty_rectangle_is_clipped_to_the_fill_before_scanning() {
    // One quantum of spacing and a fill a quarter of a unit across, with mask rectangles far
    // taller than the fill, and instances in their rows above and below it: the window keeps to
    // the fill grown by a cell, so making the rectangle ten times taller, over ten times the
    // instances, scans no more, and the scans together take no more steps than the fill has rows.
    let a = area(rect(0.0, 0.0, 0.25, 0.25), 1.0 / Q as f64, 0.0, 1);
    let fp = [Mu(0.0), Mu(0.0)];
    let s = (a.spacing_mu * Q as f64).round() as i64;
    let bounds = a.shape.bounds().unwrap();
    let whole_rows = (bounds.max().y.div_euclid(s) - bounds.min().y.div_euclid(s) + 1) as u64;
    // Instances whose slots and places lie in the rectangles' rows, outside the fill.
    let existing: Vec<Existing> = (1..=200i64)
        .flat_map(|k| [k * 5_000, -k * 5_000])
        .enumerate()
        .map(|(i, y)| {
            let at = GridPoint::new(bounds.max().x / 2, y);
            Existing {
                id: ObjectId::from_raw(i as u64 + 1).unwrap(),
                slot: SlotKey { cell: [at.x.div_euclid(s) as i32, at.y.div_euclid(s) as i32], ordinal: 0 },
                choice: slot("tree.0", 0),
                xform: Xform::at(at),
                placement: PlacementOverrides::default(),
            }
        })
        .collect();
    // Keep the strip narrow enough that it remains cheaper than the whole fill.
    let run = |half: i64| -> (Counters, Vec<GridRect>) {
        let dirty = [GridRect::new(GridPoint::new(0, -half), GridPoint::new(bounds.max().x / 4, half))];
        assert!(dirty_height(&dirty[0], s) > whole_rows, "the dirty rectangle should dwarf the fill");
        let mut shapes = |_| -> Result<Shapes, ScatterError> { Ok(Shapes::default()) };
        let got = rederive_within(
            Settled { area: &a, footprints: &fp, existing: &existing },
            Dirty { mask: &dirty, near: &[] },
            &Limits::default(),
            &ScatterBudget::default(),
            &Threads(1),
            &mut shapes,
        )
        .unwrap();
        let Within::Local { counters, window, .. } = got else { panic!("the window should stop on a tiny fill: {got:?}") };
        (counters, window)
    };
    let (short, _) = run(100_000);
    let (tall, window) = run(1_000_000);
    assert!(tall.scanned > 0, "the counter should have seen the window scans");
    assert!(tall.scanned <= short.scanned, "scanning grew with the rectangle's height: {} steps at ±10^6 quanta, {} at ±10^5", tall.scanned, short.scanned);
    assert!(tall.scanned <= whole_rows + 4, "the window's scans together took {} steps, more than the fill's {whole_rows} rows", tall.scanned);
    let cell = |v: i64| v.div_euclid(s);
    for w in &window {
        let inside = cell(w.min().x) >= cell(bounds.min().x) - 1
            && cell(w.min().y) >= cell(bounds.min().y) - 1
            && cell(w.max().x) <= cell(bounds.max().x) + 1
            && cell(w.max().y) <= cell(bounds.max().y) + 1;
        assert!(inside, "the window {w:?} reaches past the fill {bounds:?} grown by a cell");
    }
}

/// Issue #584 (F1): pinned instances moved far off the fill, one column of them, each a radius of
/// growth from the next, so the window's rectangles past [`fantasymapcraft_scatter::MAX_RECTS`]
/// merge into ones far taller than the fill. The window's scans walk the instances, not those
/// rectangles' rows: moving the instances a hundred times farther apart costs no more scanning,
/// and the plan is still the whole fill's (invariant 8).
#[test]
fn far_off_pinned_instances_bound_the_window_scans_by_the_instances() {
    let a = area(rect(0.0, 0.0, 0.5, 0.5), 4.0 / Q as f64, 1.0, 1);
    let fp = [Mu(0.0), Mu(0.0)];
    let budget = ScatterBudget::default();
    let hole = rect(0.1, 0.1, 0.15, 0.15);
    let before =
        fill(&a, &fp, &Mask { land: None, avoid: std::slice::from_ref(&hole), stands: &[], hulls: &[] }, &Limits::default(), &budget, &Threads(1)).unwrap();
    let after = fill(&a, &fp, &Mask::default(), &Limits::default(), &budget, &Threads(1)).unwrap();
    // Keep the dirty region local: spanning the whole fill now falls back for cost.
    let dirty = [rect(0.0, 0.0, 0.25, 0.25).bounds().unwrap()];
    let run = |gap: i64| -> (Counters, usize) {
        let mut ex: Vec<Existing> = before
            .placed
            .iter()
            .enumerate()
            .map(|(i, p)| Existing {
                id: ObjectId::from_raw(i as u64 + 1).unwrap(),
                slot: p.slot,
                choice: p.choice.clone(),
                xform: p.xform,
                placement: PlacementOverrides::default(),
            })
            .collect();
        let mut moved = 0;
        for (k, e) in ex.iter_mut().take(70).enumerate() {
            e.placement.pinned = true;
            e.placement.moved = true;
            e.xform.x = 0;
            e.xform.y = 1_000_000 + k as i64 * gap;
            moved += 1;
        }
        assert!(moved == 70 && moved > MAX_RECTS, "gap {gap}: {moved} instances moved off, not past MAX_RECTS ({MAX_RECTS}) of them");
        let settled = rederive(&before, &ex, Mu(a.spacing_mu), &budget).unwrap();
        assert!(settled.update.is_empty() && settled.create.is_empty() && settled.remove.is_empty(), "gap {gap}: the fill should be settled");
        // The edit: the hole is filled in.
        let whole = rederive(&after, &ex, Mu(a.spacing_mu), &budget).unwrap();
        assert!(!whole.create.is_empty(), "gap {gap}: filling the hole in should create places");
        let mut shapes = |_| -> Result<Shapes, ScatterError> { Ok(Shapes::default()) };
        let got = rederive_within(
            Settled { area: &a, footprints: &fp, existing: &ex },
            Dirty { mask: &dirty, near: &[] },
            &Limits::default(),
            &budget,
            &Threads(1),
            &mut shapes,
        )
        .unwrap();
        let Within::Local { plan, counters, .. } = got else { panic!("gap {gap}: the window should stop: {got:?}") };
        assert_eq!(
            (&plan.update, &plan.remove, &plan.create),
            (&whole.update, &whole.remove, &whole.create),
            "gap {gap}: the window's plan is not the whole fill's"
        );
        (counters, ex.len())
    };
    let (near, n) = run(10_000);
    let (far, _) = run(1_000_000);
    assert!(near.growths > 0 && far.growths > 0, "the window should grow round the far instances");
    assert!(far.scanned <= near.scanned, "scanning grew with the distance: {} steps at a gap of 10^6 quanta, {} at 10^4", far.scanned, near.scanned);
    assert!(far.scanned <= 2 * n as u64, "scanning took {} steps, more than two passes over the {n} instances", far.scanned);
}

/// Issue #586: a chain of pinned, moved instances, each standing two cells on from the last and
/// slotted at the next one's standing cell, so the window adds one slot a round and rescans its
/// rectangles (up to [`fantasymapcraft_scatter::MAX_RECTS`] of them) across the instances every
/// round. The fill is wide enough that its cells stay ahead of the window's grids, so the cost
/// fallback does not fire first. Doubling the chain at most doubles the scans, or the window
/// falls back for its scans first ([`fantasymapcraft_scatter::Fallback::Scans`]).
#[test]
fn a_pinned_moved_chain_adding_a_slot_a_round_has_bounded_scans() {
    let a = area(rect(0.0, 0.0, 5000.0, 10.0), 1.0, 1.0, 1);
    let fp = [Mu(0.0), Mu(0.0)];
    let run = |n: i64| -> (Counters, Option<fantasymapcraft_scatter::Fallback>) {
        let existing: Vec<Existing> = (0..n)
            .map(|i| Existing {
                id: ObjectId::from_raw(i as u64 + 1).unwrap(),
                slot: SlotKey { cell: [(2 * i + 2) as i32, 0], ordinal: 0 },
                choice: slot("tree.0", 0),
                xform: Xform::at(GridPoint::new(2 * i * Q, 0)),
                placement: PlacementOverrides { pinned: true, moved: true, ..PlacementOverrides::default() },
            })
            .collect();
        assert!(n > MAX_RECTS as i64, "the chain should outlast the window's rectangles");
        let near = [GridRect::new(GridPoint::new(0, 0), GridPoint::new(Q - 1, Q - 1))];
        let mut shapes = |_| -> Result<Shapes, ScatterError> { Ok(Shapes::default()) };
        let got = rederive_within(
            Settled { area: &a, footprints: &fp, existing: &existing },
            Dirty { mask: &[], near: &near },
            &Limits::default(),
            &ScatterBudget::default(),
            &Threads(1),
            &mut shapes,
        )
        .unwrap();
        match got {
            Within::Local { counters, .. } => (counters, None),
            Within::Whole { counters, why } => (counters, Some(why)),
        }
    };
    let (small, _) = run(200);
    let (large, fallback) = run(400);
    assert!(small.scanned > 0 && large.scanned > 0, "the counter should have seen the window scans");
    assert!(large.scanned <= 2 * small.scanned, "scanning outgrew the chain: {} steps for twice the instances after {} steps", large.scanned, small.scanned);
    if let Some(why) = fallback {
        assert_eq!(why, fantasymapcraft_scatter::Fallback::Scans, "a window that falls back here should say it ran out of scans");
    }
}

fn dirty_height(r: &GridRect, s: i64) -> u64 {
    (r.max().y.div_euclid(s) - r.min().y.div_euclid(s) + 1) as u64
}

#[test]
fn a_fully_pinned_fill_falls_back_before_scanning_the_whole_window_again() {
    let side = 16;
    let a = area(rect(0.0, 0.0, side as f64 - 0.01, side as f64 - 0.01), 1.0, 1.0, 1);
    let fp = [Mu(0.0), Mu(0.0)];
    let fresh = crate::make(&a, 0.0);
    let existing: Vec<Existing> = fresh
        .placed
        .iter()
        .enumerate()
        .map(|(i, p)| Existing {
            id: ObjectId::from_raw(i as u64 + 1).unwrap(),
            slot: p.slot,
            choice: p.choice.clone(),
            xform: p.xform,
            placement: PlacementOverrides { pinned: true, ..Default::default() },
        })
        .collect();
    let budget = ScatterBudget::default();
    let whole = rederive(&fresh, &existing, Mu(a.spacing_mu), &budget).unwrap();
    assert!(whole.update.is_empty() && whole.create.is_empty() && whole.remove.is_empty(), "the fill must be settled");
    let at = GridPoint::new(side / 2 * Q, side / 2 * Q);
    let near = [GridRect::new(at, at)];
    let mut shapes = |_| -> Result<Shapes, ScatterError> { Ok(Shapes::default()) };
    let got = rederive_within(
        Settled { area: &a, footprints: &fp, existing: &existing },
        Dirty { mask: &[], near: &near },
        &Limits::default(),
        &budget,
        &Threads(1),
        &mut shapes,
    )
    .unwrap();
    let Within::Whole { counters, why } = got else { panic!("a window reaching the whole fill should fall back: {got:?}") };
    assert_eq!(why, fantasymapcraft_scatter::Fallback::Cost);
    assert!(counters.scanned < (side * side) as u64, "closing the window took more scans than the fill has cells: {counters:?}");
}

#[test]
fn tiny_edge_insertion_budgets_refuse_a_fill_and_a_spray_mask() {
    let a = area(rect(0.0, 0.0, 60.0, 60.0), 3.0, 1.0, 1);
    let normal = ScatterBudget::default();
    let tiny = ScatterBudget { max_inserts: 1, ..normal };
    assert!(!run(&a, &[Mu(0.0); 2], &Mask::default(), &normal).unwrap().placed.is_empty());
    let check = |r| match r {
        Err(ScatterError::ShapeTooComplex { needed, max }) => assert!(needed > max),
        other => panic!("expected an edge insertion refusal, got {other:?}"),
    };
    check(run(&a, &[Mu(0.0); 2], &Mask::default(), &tiny));
    let line = [grid([0.0, 0.0]), grid([60.0, 0.0])];
    let avoid = [rect(20.0, -10.0, 40.0, 10.0)];
    let mask = Mask { land: None, avoid: &avoid, stands: &[], hulls: &[] };
    assert!(!spray(&line, &line_spray(), &[Mu(0.0)], &mask, &Limits::default(), &normal).unwrap().placed.is_empty());
    check(spray(&line, &line_spray(), &[Mu(0.0)], &mask, &Limits::default(), &tiny));
}
