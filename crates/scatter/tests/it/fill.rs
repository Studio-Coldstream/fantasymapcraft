//! Fills: inside and apart, kept on land and off what to avoid, density, mix, ranges and falloff,
//! the same on every worker count.

use fantasymapcraft_base::{Limits, Mu, Seed};
use fantasymapcraft_doc::object::SCALE_ONE;
use fantasymapcraft_doc::{FillArea, Xform};
use fantasymapcraft_geom::{GridPoint, MultiPolygon};
use fantasymapcraft_scatter::{FALLOFF_SPACINGS, Mask, ScatterBudget, Scattered, Stand, Told, fill, fill_told};

use crate::{Q, Stream, Threads, area, blob, closest_pair, inside, make, mix, rect, to_boundary};

/// Seeded areas: blobs of every wobble at spacings from a pebble to a mountain, every density.
fn cases() -> Vec<FillArea> {
    let mut s = Stream::new(51);
    (0..24)
        .map(|i| {
            let r = s.range(40.0, 160.0);
            let (centre, wobble) = ([s.range(-300.0, 300.0), s.range(-300.0, 300.0)], s.range(0.0, 0.8));
            let shape = blob(&mut s, centre, r, wobble, 8 + (i % 5) * 7);
            FillArea { edge_falloff: s.range(0.0, 1.0), ..area(shape, s.range(2.5, 14.0), s.range(0.2, 1.0), s.word()) }
        })
        .collect()
}

fn points(f: &Scattered) -> Vec<GridPoint> {
    f.placed.iter().map(|p| p.xform.point()).collect()
}

#[test]
fn instances_lie_inside_and_apart() {
    for a in cases() {
        let f = make(&a, 0.0);
        assert!(!f.placed.is_empty(), "an area of spacing {} placed nothing", a.spacing_mu);
        for p in &f.placed {
            assert!(inside(&a.shape, p.xform.point()), "an instance at {:?} is outside its area", p.xform.point());
        }
        let spacing = a.spacing_mu * Q as f64;
        let closest = closest_pair(&points(&f));
        assert!(closest >= spacing - 1.0, "two instances are {closest} quanta apart, under the spacing {spacing}");
        let r = f.report;
        assert_eq!(r.outside + r.masked + r.crowded + r.thinned + r.placed, r.candidates, "the report loses candidates: {r:?}");
    }
}

#[test]
fn the_same_area_gives_the_same_fill_on_any_worker_count_and_a_new_seed_another() {
    let (limits, budget) = (Limits::default(), ScatterBudget::default());
    for a in cases().into_iter().take(8) {
        let fp = [Mu(1.0), Mu(1.0)];
        let one = fill(&a, &fp, &Mask::default(), &limits, &budget, &Threads(1)).unwrap();
        for workers in [2, 7] {
            let many = fill(&a, &fp, &Mask::default(), &limits, &budget, &Threads(workers)).unwrap();
            assert!(one == many, "{workers} workers gave another fill than one");
        }
        let other = fill(&FillArea { seed: Seed(a.seed.0 ^ 1), ..a.clone() }, &fp, &Mask::default(), &limits, &budget, &Threads(1)).unwrap();
        assert!(other.placed != one.placed, "a new seed gave the same fill");
    }
}

#[test]
fn kept_on_land_places_none_in_water() {
    let mut s = Stream::new(7);
    for i in 0..12 {
        let land = blob(&mut s, [0.0, 0.0], 120.0, 0.6, 48);
        // The area reaches well out to sea on one side.
        let centre = [s.range(60.0, 110.0), s.range(-40.0, 40.0)];
        let shape = blob(&mut s, centre, 90.0, 0.3, 24);
        let a = FillArea { keep_on_land: true, edge_falloff: (i % 3) as f64 * 0.5, ..area(shape, s.range(4.0, 9.0), 1.0, s.word()) };
        let fp = [Mu(s.range(0.5, 3.0)), Mu(s.range(0.5, 3.0))];
        let mask = Mask { land: Some(&land), avoid: &[], stands: &[], hulls: &[] };
        let f = fill(&a, &fp, &mask, &Limits::default(), &ScatterBudget::default(), &Threads(3)).unwrap();
        assert!(!f.placed.is_empty() && f.report.masked > 0, "case {i}: the area should reach both land and sea: {:?}", f.report);
        for p in &f.placed {
            let at = p.xform.point();
            let r = fp[p.mix].0 * Q as f64 * f64::from(p.xform.scale) / f64::from(SCALE_ONE);
            assert!(inside(&land, at), "case {i}: an instance stands in the water at {at:?}");
            assert!(to_boundary(&land, at) >= r - 1.0, "case {i}: a footprint of radius {r} reaches the water at {at:?}");
        }
        let unmasked = make(&FillArea { keep_on_land: false, ..a.clone() }, 1.0);
        assert!(unmasked.placed.iter().any(|p| !inside(&land, p.xform.point())), "case {i}: without the mask some stood in the water");
    }
}

#[test]
fn a_hole_to_avoid_is_kept_clear() {
    let shape = rect(0.0, 0.0, 200.0, 200.0);
    let hole = blob(&mut Stream::new(3), [100.0, 100.0], 40.0, 0.4, 20);
    let a = area(shape, 6.0, 1.0, 9);
    let fp = [Mu(2.0), Mu(2.0)];
    let avoid = [hole.clone()];
    let f = fill(&a, &fp, &Mask { land: None, avoid: &avoid, stands: &[], hulls: &[] }, &Limits::default(), &ScatterBudget::default(), &Threads(2)).unwrap();
    assert!(f.report.masked > 0 && !f.placed.is_empty());
    for p in &f.placed {
        let at = p.xform.point();
        let r = 2.0 * Q as f64 * f64::from(p.xform.scale) / f64::from(SCALE_ONE);
        assert!(!inside(&hole, at) && to_boundary(&hole, at) >= r - 1.0, "a footprint at {at:?} touches the hole");
    }
}

/// What keeps symbols from their places is counted as they are placed, each place once for the set of all that do: by any one of them as many
/// as it keeps them from by itself, and the same symbols are placed as when nobody counts. So it is known of a fill with nothing in it too, in
/// which each thing alone would leave more symbols than one may hold.
#[test]
fn what_keeps_symbols_off_is_counted_while_they_are_placed() {
    let limits = Limits::default();
    let whole = rect(0.0, 0.0, 400.0, 300.0);
    let (left, right) = (rect(-10.0, -10.0, 260.0, 310.0), rect(180.0, -10.0, 410.0, 310.0));
    let hull: Vec<GridPoint> = rect(150.0, 100.0, 300.0, 200.0).rings().next().unwrap().points().to_vec();
    let stands = [
        Stand::Ground(rect(20.0, 20.0, 90.0, 60.0).rings().next().unwrap().points().to_vec()),
        Stand::Among { at: GridPoint::new(60 * Q, 250 * Q), by: 40 * Q },
    ];
    let land = rect(0.0, 0.0, 400.0, 220.0);
    let a = FillArea { keep_on_land: true, ..area(whole.clone(), 7.0, 1.0, 5) };
    let fp = [Mu(2.0), Mu(3.0)];
    let (avoid, hulls) = ([rect(300.0, 0.0, 380.0, 150.0), rect(330.0, 90.0, 400.0, 300.0)], [hull]);
    let mask = Mask { land: Some(&land), avoid: &avoid, stands: &stands, hulls: &hulls };
    let told = Told { land: 1, avoid: &[2 | 64, 2 | 128], stands: &[4, 8], hulls: &[16] };
    let budget = ScatterBudget::default();
    let f = fill_told(&a, &fp, (&mask, Some(told)), &limits, &budget, &Threads(3)).unwrap();
    let plain = fill(&a, &fp, &mask, &limits, &budget, &Threads(1)).unwrap();
    assert_eq!((&f.placed, f.report), (&plain.placed, plain.report));
    assert!(plain.kept.is_empty() && !f.kept.contains_key(&0));
    assert_eq!(f.kept.values().sum::<u64>(), f.report.masked, "each place once");
    let by = |mark: u64| f.kept.iter().filter(|(marks, _)| *marks & mark != 0).map(|(_, n)| n).sum::<u64>();
    let open = FillArea { keep_on_land: false, ..a.clone() };
    let alone = |a: &FillArea, mask: Mask| fill(a, &fp, &mask, &limits, &budget, &Threads(1)).unwrap().report.masked;
    let none = Mask::default();
    assert_eq!(by(1), alone(&a, Mask { land: Some(&land), ..none }));
    assert_eq!(by(2), alone(&open, Mask { avoid: &avoid, ..none }));
    assert_eq!(by(64), alone(&open, Mask { avoid: &avoid[..1], ..none }));
    assert_eq!(by(4), alone(&open, Mask { stands: &stands[..1], ..none }));
    assert_eq!(by(16), alone(&open, Mask { hulls: &hulls, ..none }));
    assert!(by(8) > 0 && by(2) < by(64) + by(128), "a place that both keep is counted for each");

    let few = ScatterBudget { max_instances: 20, ..budget };
    let covered = [left, right];
    let told = Told { land: 0, avoid: &[1, 2], stands: &[], hulls: &[] };
    let all = |avoid: &[MultiPolygon]| fill_told(&area(whole.clone(), 7.0, 1.0, 5), &fp, (&Mask { avoid, ..none }, Some(told)), &limits, &few, &Threads(1));
    let f = all(&covered).unwrap();
    assert!(f.placed.is_empty() && f.kept.keys().copied().collect::<Vec<_>>() == [1, 2, 3], "{:?}", f.kept);
    assert!(all(&covered[..1]).is_err() && all(&covered[1..]).is_err());
}

#[test]
fn a_symbol_among_the_instances_takes_those_near_it_and_moves_no_other() {
    let mut s = Stream::new(8);
    let (mut lost, mut among) = (0, 0);
    for a in cases() {
        let open = make(&a, 1.0);
        let b = a.shape.bounds().unwrap();
        let within = |s: &mut Stream, lo: i64, hi: i64| lo + (s.range(0.0, 1.0) * (hi - lo) as f64) as i64;
        let near: Vec<(GridPoint, i64)> = (0..5)
            .map(|_| {
                let at = GridPoint::new(within(&mut s, b.min().x, b.max().x), within(&mut s, b.min().y, b.max().y));
                (at, (a.spacing_mu * Q as f64 * s.range(0.1, 3.0)) as i64)
            })
            .collect();
        let stands: Vec<Stand> = near.iter().map(|&(at, by)| Stand::Among { at, by }).collect();
        let mask = Mask { stands: &stands, ..Mask::default() };
        let f = fill(&a, &[Mu(1.0), Mu(1.0)], &mask, &Limits::default(), &ScatterBudget::default(), &Threads(3)).unwrap();
        let clear = |p: GridPoint| near.iter().all(|(at, by)| (p.x - at.x).pow(2) + (p.y - at.y).pow(2) >= by.pow(2));
        let rest: Vec<_> = open.placed.iter().filter(|p| clear(p.xform.point())).cloned().collect();
        assert_eq!(f.placed, rest, "spacing {}", a.spacing_mu);
        let r = f.report;
        assert_eq!(r.outside + r.masked + r.crowded + r.thinned + r.placed, r.candidates, "the report loses candidates: {r:?}");
        lost += open.placed.len() - rest.len();
        among += rest.len();
    }
    assert!(lost > 0 && among > 0);
}

#[test]
fn raising_the_density_only_adds_instances() {
    for a in cases().into_iter().take(10) {
        let mut previous: Option<Scattered> = None;
        for density in [0.1, 0.3, 0.6, 1.0] {
            let f = make(&FillArea { density, ..a.clone() }, 0.0);
            if let Some(prev) = &previous {
                assert!(prev.placed.iter().all(|p| f.placed.contains(p)), "raising the density to {density} moved or dropped an instance");
                assert!(f.placed.len() >= prev.placed.len());
            }
            previous = Some(f);
        }
    }
}

#[test]
fn heavier_mix_items_appear_more_often() {
    let a = FillArea { mix: mix(&[1, 4, 16]), ..area(rect(0.0, 0.0, 400.0, 400.0), 5.0, 1.0, 4) };
    let f = make(&a, 0.0);
    let counts: Vec<usize> = (0..3).map(|m| f.placed.iter().filter(|p| p.mix == m).count()).collect();
    assert!(counts[0] > 0 && counts[0] < counts[1] && counts[1] < counts[2], "weights 1:4:16 gave {counts:?}");
    // The resolved symbol is the item's slot with a variant seed of the instance's own.
    let seeds: std::collections::BTreeSet<_> = f.placed.iter().map(|p| format!("{:?}", p.choice)).collect();
    assert!(seeds.len() > f.placed.len() / 2, "instances share their variant seeds");
}

#[test]
fn sizes_and_rotations_stay_in_their_ranges() {
    let mut s = Stream::new(12);
    for _ in 0..12 {
        let least = (s.range(0.2, 1.5) * SCALE_ONE as f64) as u32;
        let most = least + (s.range(0.0, 1.0) * SCALE_ONE as f64) as u32;
        let (from, to) = (s.word() as u16, s.word() as u16);
        let a = FillArea { size: [least, most], rotation: [from, to], flip: false, ..area(rect(0.0, 0.0, 120.0, 120.0), 4.0, 1.0, s.word()) };
        let f = make(&a, 0.0);
        for p in &f.placed {
            let Xform { scale, rotation, flip, .. } = p.xform;
            assert!((least..=most).contains(&scale), "scale {scale} outside {least}..={most}");
            assert!(rotation.wrapping_sub(from) <= to.wrapping_sub(from), "rotation {rotation} outside {from} clockwise to {to}");
            assert!(!flip, "mirrored although mirroring is off");
        }
        assert!(f.placed.iter().any(|p| p.xform.scale != f.placed[0].xform.scale) || least == most, "every instance has one size");
    }
}

#[test]
fn falloff_thins_and_shrinks_toward_the_edge() {
    let shape = rect(0.0, 0.0, 300.0, 300.0);
    let spacing = 5.0;
    let band = FALLOFF_SPACINGS * spacing * Q as f64;
    let split = |f: &Scattered| {
        let (edge, inner): (Vec<_>, Vec<_>) = f.placed.iter().partition(|p| to_boundary(&shape, p.xform.point()) < band);
        let mean = |v: &[&fantasymapcraft_scatter::Placed]| v.iter().map(|p| f64::from(p.xform.scale)).sum::<f64>() / v.len().max(1) as f64;
        (edge.len(), inner.len(), mean(&edge), mean(&inner))
    };
    let plain = make(&area(shape.clone(), spacing, 1.0, 3), 0.0);
    let fall = make(&FillArea { edge_falloff: 1.0, ..area(shape.clone(), spacing, 1.0, 3) }, 0.0);
    let (pe, pi, ..) = split(&plain);
    let (fe, fi, fe_size, fi_size) = split(&fall);
    assert_eq!(pi, fi, "falloff changed the interior");
    assert!(fe * 2 < pe, "falloff kept {fe} of {pe} in the edge band");
    assert!(fe_size < fi_size, "edge instances ({fe_size}) are not smaller than interior ones ({fi_size})");
}
