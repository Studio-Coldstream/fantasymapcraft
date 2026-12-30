//! Grain (recipe 6; D239): each tile repeats without a seam, more grain only strengthens the same
//! specks, both tiles are made within their bounds from the smallest sheet to a long, thin one,
//! the same on every worker count, none at no grain or before recipe 6, and said when left out.

use fantasymapcraft_base::{Limits, Parallel, QUANTA_PER_MU};
use fantasymapcraft_doc::{PaperParams, PaperSheet};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GridPoint, MultiPolygon, boolean};
use fantasymapcraft_paper::grain::{MAX_GRAIN_COPY_POINTS, MAX_TILE_POINTS, TILES};
use fantasymapcraft_paper::{MIN_SIDE_MU, sheet};

use crate::{Reversed, Threads, area, make, page, paper};

fn grained(grain: f64) -> PaperParams {
    PaperParams { age: 0.5, edge_jaggedness: 0.3, grain, ..PaperParams::default() }
}

pub(crate) fn rect(x0: i64, y0: i64, x1: i64, y1: i64) -> MultiPolygon {
    let ring = vec![GridPoint::new(x0, y0), GridPoint::new(x1, y0), GridPoint::new(x1, y1), GridPoint::new(x0, y1)];
    MultiPolygon::from_loops(&[ring], &Limits::default(), &BooleanBudget::default()).unwrap()
}

pub(crate) fn cut(a: &MultiPolygon, b: &MultiPolygon) -> MultiPolygon {
    boolean(a, b, BoolOp::Intersection, &Limits::default(), &BooleanBudget::default()).unwrap()
}

/// `region` moved by `(dx, dy)`.
pub(crate) fn moved(region: &MultiPolygon, dx: i64, dy: i64) -> MultiPolygon {
    let loops: Vec<Vec<GridPoint>> = region.rings().map(|r| r.points().iter().map(|p| GridPoint::new(p.x + dx, p.y + dy)).collect()).collect();
    MultiPolygon::from_loops(&loops, &Limits::default(), &BooleanBudget::default()).unwrap()
}

#[test]
fn each_grain_tile_repeats_without_a_seam() {
    let s = make(&paper(grained(0.8), 9), page(0, 0, 1000, 700));
    assert_eq!(s.grain.len(), TILES.len());
    for tile in &s.grain {
        let n = tile.side;
        let w = 8;
        let mut crossings = 0;
        for mark in &tile.marks {
            let b = mark.region.bounds().unwrap();
            assert!(b.min().x >= 0 && b.min().y >= 0 && b.max().x <= n && b.max().y <= n, "a mark stays in its tile");
            // What touches one side of the tile goes on across the opposite one: a thin strip
            // just inside the right (bottom) side matches the strip just inside the left (top)
            // one, so the specks that cross the seam continue.
            for (near, far) in [
                (rect(0, 0, w, n), moved(&cut(&mark.region, &rect(n - w, 0, n, n)), w - n, 0)),
                (rect(0, 0, n, w), moved(&cut(&mark.region, &rect(0, n - w, n, n)), 0, w - n)),
            ] {
                let start = cut(&mark.region, &near);
                if area(&start) == 0.0 && area(&far) == 0.0 {
                    continue;
                }
                crossings += 1;
                let both = area(&cut(&start, &far));
                assert!(both >= 0.6 * area(&start).max(area(&far)), "the specks continue across the seam: {both} of {} and {}", area(&start), area(&far));
            }
        }
        assert!(crossings > 0, "some specks cross the seam");
    }
}

#[test]
fn more_grain_only_strengthens_the_same_specks_on_any_sheet() {
    for (w, h) in [(MIN_SIDE_MU as i64, MIN_SIDE_MU as i64), (1000, 700), (6000, 9000), (100_000, 1000)] {
        let pg = page(0, 0, w, h);
        let none = make(&paper(grained(0.0), 3), pg);
        assert!(none.grain.is_empty(), "no grain at 0");
        let mut last: Option<fantasymapcraft_paper::Sheet> = None;
        for k in 1..=4 {
            let s = make(&paper(grained(f64::from(k) / 4.0), 3), pg);
            assert_eq!(s.grain.len(), TILES.len(), "both tiles on {w} × {h}");
            for tile in &s.grain {
                let points: u64 = tile.marks.iter().flat_map(|m| m.region.rings()).map(|r| r.points().len() as u64).sum();
                // Within a pattern's bound, and its copies over the page within the raster's.
                let repeats = ((w * QUANTA_PER_MU) / tile.side + 2) * ((h * QUANTA_PER_MU) / tile.side + 2);
                assert!(points <= MAX_TILE_POINTS && repeats as u64 * points <= MAX_GRAIN_COPY_POINTS, "{w} × {h}: {repeats} copies of {points}");
            }
            if let Some(before) = &last {
                for (a, b) in before.grain.iter().zip(&s.grain) {
                    assert_eq!(a.side, b.side);
                    for (ma, mb) in a.marks.iter().zip(&b.marks) {
                        assert_eq!(ma.region, mb.region, "the same specks");
                        assert!(ma.colour.0[3] <= mb.colour.0[3], "no fainter");
                    }
                }
            }
            last = Some(s);
        }
    }
}

#[test]
fn grain_is_the_same_on_every_worker_count_and_none_before_recipe_six() {
    let p = paper(grained(0.7), 7);
    let pg = page(-300, 200, 1500, 1000);
    let first = make(&p, pg);
    for parallel in [&Reversed as &dyn Parallel, &Threads(1), &Threads(8)] {
        assert_eq!(sheet(&p, pg, &Limits::default(), parallel).unwrap(), first);
    }
    // Without grain, recipe 6 is recipe 5: the same sheet. Recipe 5 makes no grain, and says so.
    let plain = paper(grained(0.0), 7);
    assert_eq!(make(&plain, pg), make(&PaperSheet { recipe_version: 5, ..plain.clone() }, pg));
    let five = make(&PaperSheet { recipe_version: 5, ..p.clone() }, pg);
    assert!(five.grain.is_empty() && five.not_drawn.contains(&fantasymapcraft_paper::NotDrawn::Grain));
    assert!(!first.grain.is_empty() && !first.not_drawn.contains(&fantasymapcraft_paper::NotDrawn::Grain));
    // On a page too large for its tiles' copies, there is no grain, and the sheet says so.
    let huge = make(&p, page(0, 0, 1_000_000, 1_000_000));
    assert!(huge.grain.is_empty() && huge.not_drawn.contains(&fantasymapcraft_paper::NotDrawn::Grain), "left out and said");
}
