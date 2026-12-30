//! Hostile display lists and targets: extreme coordinates, mappings and stroke widths, groups at
//! the deepest nesting, and a seeded sweep of random lists. Each is drawn or refused, never a
//! panic.

use std::sync::Arc;

use fantasymapcraft_base::{Limits, Quanta};
use fantasymapcraft_derive::list::MAX_DEPTH;
use fantasymapcraft_derive::{Backend, CancelToken, Defs, DisplayList, Item, NoProgress, Paint, PathStyle, Target, TargetKind};
use fantasymapcraft_doc::CoreKind;
use fantasymapcraft_geom::{GridPoint, GridRect};

use super::*;

/// The largest coordinate any map may store.
fn far() -> i64 {
    Limits::default().with_max_extent_mu(fantasymapcraft_base::limits::MAX_EXTENT_MU_CEILING).unwrap().max_extent_quanta()
}

fn both(dl: &DisplayList, area: GridRect, w: u32, h: u32) -> Option<Pixels> {
    let svg = CpuBackend.render(dl, Target::vector(area, TargetKind::Svg).unwrap(), &CancelToken::new(), &NoProgress);
    assert!(svg.is_ok(), "{svg:?}");
    match CpuBackend.render(dl, Target::raster(area, w, h).unwrap(), &CancelToken::new(), &NoProgress) {
        Ok(Output::Pixels(p)) => Some(p),
        other => {
            assert!(other.is_err(), "{other:?}");
            None
        }
    }
}

fn big_rect(m: i64) -> Arc<fantasymapcraft_geom::MultiPolygon> {
    let ring = Ring::new(
        [(-m, -m), (m, -m), (m, m), (-m, m)].map(|(x, y)| GridPoint::new(x, y)),
        &Limits::default().with_max_extent_mu(fantasymapcraft_base::limits::MAX_EXTENT_MU_CEILING).unwrap(),
    )
    .unwrap();
    Arc::new(fantasymapcraft_geom::MultiPolygon::new([Polygon::new(ring, [])]))
}

#[test]
fn a_huge_region_seen_up_close_covers_the_view() {
    let m = far();
    let dl = list(vec![fill(big_rect(m), LAND)], Defs::default());
    // One quantum across 64 pixels: the region's corners are 2³⁶ pixels away.
    let area = GridRect::new(GridPoint::new(0, 0), GridPoint::new(1, 1));
    let p = both(&dl, area, 64, 64).unwrap();
    assert!(p.rgba().as_chunks::<4>().0.iter().all(|px| *px == LAND.0), "every pixel is inside");
}

#[test]
fn extreme_areas_and_stroke_widths_are_drawn_without_panicking() {
    let m = far();
    let stroke = |w: i64| Item::Path { geom: big_rect(m), style: PathStyle::Stroke { width: Quanta(w) }, paint: Paint::Solid(WATER) };
    let dl = list(vec![fill(big_rect(m), LAND), stroke(1), stroke(i64::MAX), fill(px_rect(0, 0, 3, 3), PAPER)], Defs::default());
    let whole = GridRect::new(GridPoint::new(i64::MIN, i64::MIN), GridPoint::new(i64::MAX, i64::MAX));
    let thin = GridRect::new(GridPoint::new(i64::MIN, 0), GridPoint::new(i64::MAX, 1));
    for (area, w, h) in [(whole, 32, 32), (thin, 16384, 4), (GridRect::new(GridPoint::new(m, m), GridPoint::new(m + 1, m + 1)), 16, 16)] {
        both(&dl, area, w, h);
    }
}

#[test]
fn groups_nested_as_deep_as_allowed_draw() {
    let mut defs = Defs::default();
    let clip = defs.add_clip(px_rect(0, 0, 60, 60)).unwrap();
    let mut item = fill(px_rect(8, 8, 56, 56), LAND);
    for _ in 0..MAX_DEPTH {
        item = group(CoreKind::WorldLand, 0.95, Some(clip), vec![item]);
    }
    let dl = list(vec![item], defs);
    let p = both(&dl, area(64, 64), 64, 64).unwrap();
    assert!(at(&p, 30, 30)[3] > 0, "the innermost fill shows through every group");
    assert_eq!(at(&p, 62, 62), [0, 0, 0, 0], "outside the clip");
}

/// A small deterministic generator (SplitMix64).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    fn coord(&mut self, m: i64) -> i64 {
        match self.next() % 4 {
            0 => -m,
            1 => m,
            _ => (self.next() % (2 * m as u64 + 1)) as i64 - m,
        }
    }
}

#[test]
fn a_sweep_of_random_lists_draws_or_refuses() {
    let m = far();
    let limits = Limits::default().with_max_extent_mu(fantasymapcraft_base::limits::MAX_EXTENT_MU_CEILING).unwrap();
    let mut rng = Rng(7);
    for case in 0..200 {
        let mut defs = Defs::default();
        let mut items = Vec::new();
        for _ in 0..1 + rng.next() % 6 {
            let n = 3 + (rng.next() % 6) as usize;
            let points: Vec<GridPoint> = (0..n).map(|_| GridPoint::new(rng.coord(m), rng.coord(m))).collect();
            let Ok(ring) = Ring::new(points, &limits) else { continue };
            let region = Arc::new(fantasymapcraft_geom::MultiPolygon::new([Polygon::new(ring, [])]));
            let colour = Colour((rng.next() as u32).to_le_bytes());
            let item = match rng.next() % 4 {
                0 => Item::Path { geom: region, style: PathStyle::Stroke { width: Quanta(1 + (rng.next() % (1 << 40)) as i64) }, paint: Paint::Solid(colour) },
                1 => {
                    let clip = defs.add_clip(region.clone()).unwrap();
                    group(CoreKind::WorldWater, (rng.next() % 101) as f64 / 100.0, Some(clip), vec![fill(region, colour)])
                }
                _ => fill(region, colour),
            };
            items.push(item);
        }
        let dl = list(items, defs);
        let (a, b) = (GridPoint::new(rng.coord(m), rng.coord(m)), GridPoint::new(rng.coord(m), rng.coord(m)));
        let area = GridRect::new(a, b);
        if area.min().x == area.max().x || area.min().y == area.max().y {
            continue;
        }
        let (w, h) = (1 + (rng.next() % 48) as u32, 1 + (rng.next() % 48) as u32);
        let _ = case;
        both(&dl, area, w, h);
    }
}

#[test]
fn extreme_instances_are_drawn_or_refused_without_panicking() {
    use fantasymapcraft_derive::pack::Role;
    use fantasymapcraft_derive::{MAX_INSTANCE_REACH, MAX_INSTANCE_SCALE, Missing, Pattern, Placeholder};

    use super::instances::{SIDE, fill_part, instance, line_part, paints, symbol};

    let s = MAX_INSTANCE_SCALE;
    let r = MAX_INSTANCE_REACH;
    for m in [
        [0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
        [s, 0.0, 0.0, s, 0.0, 0.0],
        [s, s, -s, s, -r, r],
        [-s, 0.0, 0.0, -s, r, r],
        [1e-300, 0.0, 0.0, 1e-300, 100.0, 100.0],
        [1.0, 1.0, 1.0, 1.0, 0.0, 0.0],
    ] {
        let mut defs = Defs::default();
        let art = defs
            .add_symbol(symbol("edge", vec![fill_part(Role::Sea, &[(0, 0), (SIDE, 0), (SIDE, SIDE)]), line_part(Role::Ink, &[(0, 0), (SIDE, SIDE)], false)]))
            .unwrap();
        let ghost = defs.add_placeholder(Placeholder::new(GridPoint::new(1, 4_194_304), "far", Missing::Refused).unwrap()).unwrap();
        let dot = super::instances::region(&[(0, 0), (8, 0), (8, 8), (0, 8)]);
        let p = defs.add_pattern(Arc::new(Pattern::new(GridPoint::new(16, 16), None, vec![(Arc::new(dot), WATER)]).unwrap())).unwrap();
        let painted = paints(&[(Role::Sea, Paint::Pattern(p)), (Role::Ink, Paint::Solid(LAND))]);
        let dl = DisplayList::new(
            vec![instance(art, m, &painted), instance(ghost, m, &painted)],
            defs,
            fantasymapcraft_derive::ViewId(1),
            fantasymapcraft_derive::Lod::FULL,
        )
        .unwrap();
        both(&dl, area(64, 64), 64, 64);
    }
}
