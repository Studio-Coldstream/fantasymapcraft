//! Sprays: in the band and apart, kept on land, and a longer stroke keeps what it placed.

use fantasymapcraft_base::{Limits, Mu, Seed};
use fantasymapcraft_doc::object::SCALE_ONE;
use fantasymapcraft_geom::GridPoint;
use fantasymapcraft_scatter::{Aside, Mask, ScatterBudget, Scattered, Spray, spray, spray_aside};

use crate::{Q, Stream, blob, closest_pair, grid, inside, mix, to_boundary};

fn params(spacing: f64, half_width: f64, seed: u64) -> Spray {
    Spray {
        mix: mix(&[2, 1]),
        spacing: Mu(spacing),
        half_width: Mu(half_width),
        density: 0.9,
        size: [SCALE_ONE / 2, SCALE_ONE],
        rotation: [0, u16::MAX],
        flip: true,
        edge_falloff: 0.5,
        keep_on_land: false,
        seed: Seed(seed),
    }
}

/// A wandering stroke of `n` samples, 2 to 6 map units apart.
fn stroke(s: &mut Stream, n: usize) -> Vec<GridPoint> {
    let mut p = [s.range(-100.0, 100.0), s.range(-100.0, 100.0)];
    let mut heading = s.range(0.0, 1.0);
    (0..n)
        .map(|_| {
            let g = grid(p);
            heading += s.range(-0.04, 0.04);
            let (sin, cos) = fantasymapcraft_base::canon::canon_sin_cos(heading);
            let step = s.range(2.0, 6.0);
            p = [p[0] + step * cos, p[1] + step * sin];
            g
        })
        .collect()
}

fn to_spine(p: GridPoint, spine: &[GridPoint]) -> f64 {
    spine
        .windows(2)
        .map(|w| {
            let (a, b) = ([w[0].x as f64, w[0].y as f64], [w[1].x as f64, w[1].y as f64]);
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let l2 = dx * dx + dy * dy;
            let t = if l2 > 0.0 { (((p.x as f64 - a[0]) * dx + (p.y as f64 - a[1]) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
            let (qx, qy) = (a[0] + dx * t - p.x as f64, a[1] + dy * t - p.y as f64);
            (qx * qx + qy * qy).sqrt()
        })
        .fold(f64::INFINITY, f64::min)
}

fn run(spine: &[GridPoint], p: &Spray, mask: &Mask) -> Scattered {
    spray(spine, p, &[Mu(1.0), Mu(1.0)], mask, &Limits::default(), &ScatterBudget::default()).unwrap()
}

#[test]
fn a_spray_stays_in_its_band_and_apart() {
    let mut s = Stream::new(5);
    for _ in 0..16 {
        let n = 20 + (s.word() % 60) as usize;
        let spine = stroke(&mut s, n);
        let p = params(s.range(2.0, 6.0), s.range(0.0, 15.0), s.word());
        let f = run(&spine, &p, &Mask::default());
        assert!(!f.placed.is_empty(), "a spray placed nothing");
        for i in &f.placed {
            let d = to_spine(i.xform.point(), &spine);
            assert!(d <= p.half_width.0 * Q as f64 + 2.0, "an instance stands {d} quanta from the spine, past the band");
        }
        let closest = closest_pair(&f.placed.iter().map(|i| i.xform.point()).collect::<Vec<_>>());
        assert!(closest >= p.spacing.0 * Q as f64 - 1.0, "two sprayed instances are {closest} quanta apart");
    }
}

#[test]
fn a_spray_kept_on_land_places_none_in_water() {
    let mut s = Stream::new(6);
    let land = blob(&mut s, [0.0, 0.0], 60.0, 0.5, 40);
    let spine: Vec<GridPoint> = (0..40).map(|i| grid([-100.0 + 5.0 * i as f64, 7.0])).collect();
    let p = Spray { keep_on_land: true, ..params(3.0, 10.0, 4) };
    let f = run(&spine, &p, &Mask { land: Some(&land), avoid: &[], stands: &[], hulls: &[] });
    assert!(!f.placed.is_empty() && f.report.masked > 0);
    for i in &f.placed {
        let at = i.xform.point();
        let r = Q as f64 * f64::from(i.xform.scale) / f64::from(SCALE_ONE);
        assert!(inside(&land, at) && to_boundary(&land, at) >= r - 1.0, "a sprayed footprint at {at:?} reaches the water");
    }
    let r = spray(&spine, &p, &[Mu(1.0), Mu(1.0)], &Mask::default(), &Limits::default(), &ScatterBudget::default());
    assert!(r.is_err(), "kept on land without land was not refused");
}

#[test]
fn extending_a_spray_keeps_what_it_placed() {
    let mut s = Stream::new(8);
    for _ in 0..10 {
        let long = stroke(&mut s, 60);
        let p = params(s.range(2.0, 5.0), s.range(2.0, 10.0), s.word());
        let short = &long[..40];
        let before = run(short, &p, &Mask::default());
        let after = run(&long, &p, &Mask::default());
        // Stations wholly before the short stroke's last segment see the same frames.
        let settled: f64 = short
            .windows(2)
            .take(short.len() - 2)
            .map(|w| {
                let (dx, dy) = ((w[1].x - w[0].x) as f64, (w[1].y - w[0].y) as f64);
                (dx * dx + dy * dy).sqrt()
            })
            .sum();
        let step = p.spacing.0 * Q as f64;
        let early: Vec<_> = before.placed.iter().filter(|i| (i.slot.cell[0] as f64 + 1.0) * step <= settled).collect();
        assert!(!early.is_empty());
        for i in early {
            assert!(after.placed.contains(i), "extending the stroke moved an earlier instance: {i:?}");
        }
    }
}

#[test]
fn a_spray_keeps_footprints_clear_of_an_avoid_hole() {
    let spine = [grid([-80.0, 0.0]), grid([80.0, 0.0])];
    let p = Spray { edge_falloff: 0.0, density: 1.0, ..params(3.0, 12.0, 4) };
    let hole = crate::rect(-20.0, -6.0, 20.0, 6.0);
    let plain = run(&spine, &p, &Mask::default());
    assert!(plain.placed.iter().any(|i| inside(&hole, i.xform.point())));
    let f = run(&spine, &p, &Mask { land: None, avoid: std::slice::from_ref(&hole), stands: &[], hulls: &[] });
    assert!(!f.placed.is_empty() && f.report.masked > 0);
    for i in &f.placed {
        let at = i.xform.point();
        let r = Q as f64 * f64::from(i.xform.scale) / f64::from(SCALE_ONE);
        assert!(!inside(&hole, at) && to_boundary(&hole, at) >= r - 1.0, "a sprayed footprint reaches the hole");
    }
}

/// #653: a lengthless path fills a disc, including negative offsets, without bypassing masks.
#[test]
fn a_stationary_path_sprays_its_disc_and_respects_spacing_and_masks() {
    let centre = grid([20.0, -30.0]);
    let p = params(3.0, 15.0, 7);
    let f = run(&[centre], &p, &Mask::default());
    assert!(!f.placed.is_empty());
    assert_eq!(f, run(&[centre; 3], &p, &Mask::default()));
    for i in &f.placed {
        let at = i.xform.point();
        let dx = (at.x - centre.x) as f64;
        let dy = (at.y - centre.y) as f64;
        let radius = p.half_width.0 * Q as f64;
        assert!(dx * dx + dy * dy <= radius * radius);
    }
    assert!(f.placed.iter().any(|i| i.xform.x < centre.x));
    assert!(f.placed.iter().any(|i| i.xform.y < centre.y));
    assert!(closest_pair(&f.placed.iter().map(|i| i.xform.point()).collect::<Vec<_>>()) >= p.spacing.0 * Q as f64 - 1.0);
    let small = Spray { spacing: Mu(100.0), half_width: Mu(0.0), ..p.clone() };
    assert_eq!(run(&[centre], &small, &Mask::default()).placed[0].xform.point(), centre);
    let zero = Spray { density: 0.0, ..small };
    assert!(run(&[centre], &zero, &Mask::default()).placed.is_empty());
    let mut random = Stream::new(1);
    let land = blob(&mut random, [200.0, 200.0], 10.0, 0.1, 20);
    let kept = Spray { keep_on_land: true, ..p };
    let masked = run(&[centre], &kept, &Mask { land: Some(&land), avoid: &[], stands: &[], hulls: &[] });
    assert!(masked.placed.is_empty() && masked.report.masked > 0);
}

/// Symbols that fall on a river, or too near it, stand beside it: no farther off than they may, on the stroke's side of it, apart from one
/// another, and those a longer stroke had placed stay. Where nothing is kept off, the spray is as it is without.
#[test]
fn what_falls_on_water_stands_beside_it_on_the_strokes_side() {
    let q = Q;
    let strip =
        |half: i64| vec![[-400, -half], [400, -half], [400, half], [-400, half]].into_iter().map(|[x, y]| GridPoint::new(x * q, y * q)).collect::<Vec<_>>();
    let (river, kept_off) = (strip(4), strip(12));
    let region = fantasymapcraft_geom::MultiPolygon::from_loops(&[kept_off], &Limits::default(), &fantasymapcraft_geom::BooleanBudget::default()).unwrap();
    let avoid = [region];
    let mask = Mask { avoid: &avoid, ..Mask::default() };
    let across = [river];
    let aside = |by: f64, spine: &[GridPoint], mask: &Mask| {
        let p = Spray { density: 1.0, edge_falloff: 0.0, ..params(5.0, 6.0, 11) };
        let aside = Some(Aside { by: Mu(by), outlines: &across, hulls: &[] });
        spray_aside(spine, &p, &[Mu(0.0), Mu(0.0)], mask, aside, &Limits::default(), &ScatterBudget::default()).unwrap()
    };
    let along = |y: i64, to: i64| (0..=to).map(|i| GridPoint::new((i * 5 - 100) * q, y * q)).collect::<Vec<_>>();
    for side in [-1, 1] {
        let spine = along(7 * side, 40);
        let left_out = aside(0.0, &spine, &mask);
        let f = aside(20.0, &spine, &mask);
        assert!(f.placed.len() > left_out.placed.len(), "{} beside {}", f.placed.len(), left_out.placed.len());
        assert!(f.placed.iter().all(|i| i.xform.y * side >= 12 * q), "one stands over the river or across it");
        assert!(f.placed.iter().all(|i| to_spine(i.xform.point(), &spine) <= 26.0 * q as f64 + 2.0));
        assert!(closest_pair(&f.placed.iter().map(|i| i.xform.point()).collect::<Vec<_>>()) >= 5.0 * q as f64 - 1.0);
        let longer = aside(20.0, &along(7 * side, 50), &mask);
        assert!(f.placed.iter().filter(|i| i.xform.x < 90 * q).all(|i| longer.placed.contains(i)), "a longer stroke moved one");
    }
    // From the middle of it, either bank does; a click on it stands beside it too.
    let on = aside(20.0, &along(0, 40), &mask);
    assert!(on.placed.iter().any(|i| i.xform.y > 0) && on.placed.iter().any(|i| i.xform.y < 0));
    assert!(!aside(20.0, &[GridPoint::new(0, 5 * q)], &mask).placed.is_empty());
    let free = along(200, 40);
    assert_eq!(aside(20.0, &free, &mask), aside(0.0, &free, &Mask::default()));
}
