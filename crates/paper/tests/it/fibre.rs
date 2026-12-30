//! Fibres (recipe 9; D239): two more grain tiles of thin strands, each repeating without a seam,
//! thinner than the grain's specks, the grain itself unchanged, more grain only strengthening the
//! same fibres, within their bounds on any sheet, the same on every worker count, and none before
//! recipe 9 or at no grain.

use fantasymapcraft_base::{Limits, Parallel, QUANTA_PER_MU};
use fantasymapcraft_doc::{PaperParams, PaperSheet};
use fantasymapcraft_paper::fibre::FIBRE_TILES;
use fantasymapcraft_paper::grain::{GrainTile, MAX_GRAIN_COPY_POINTS, MAX_TILE_POINTS, TILES};
use fantasymapcraft_paper::{FIBRES_FROM, MIN_SIDE_MU, NotDrawn, sheet};

use crate::grain::{cut, moved, rect};
use crate::{Reversed, Threads, area, make, page, paper};

fn fibred(grain: f64, seed: u64) -> PaperSheet {
    PaperSheet { recipe_version: FIBRES_FROM, ..paper(PaperParams { age: 0.5, edge_jaggedness: 0.3, grain, ..PaperParams::default() }, seed) }
}

/// The fibre tiles of a sheet: those after the grain's.
fn fibre_tiles(tiles: &[GrainTile]) -> &[GrainTile] {
    tiles.get(TILES.len()..).unwrap_or(&[])
}

/// How thin a tile's shapes are: the median over its rings of perimeter² ÷ area (a circle's is
/// about 12.6, a long, thin strand's far more).
fn thinness(tile: &GrainTile) -> f64 {
    let mut ratios: Vec<f64> = tile
        .marks
        .iter()
        .flat_map(|m| m.region.rings())
        .filter_map(|r| {
            let p = r.points();
            let n = p.len();
            let (mut perimeter, mut twice) = (0.0_f64, 0.0_f64);
            for k in 0..n {
                let (a, b) = (p[k], p[(k + 1) % n]);
                let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
                perimeter += (dx * dx + dy * dy).sqrt();
                twice += (a.x as f64) * (b.y as f64) - (b.x as f64) * (a.y as f64);
            }
            (twice.abs() > 0.0).then(|| perimeter * perimeter / (twice.abs() / 2.0))
        })
        .collect();
    ratios.sort_by(f64::total_cmp);
    ratios.get(ratios.len() / 2).copied().unwrap_or(0.0)
}

#[test]
fn each_fibre_tile_repeats_without_a_seam_and_its_strands_are_thinner_than_the_specks() {
    let pg = page(0, 0, 1000, 700);
    let s = make(&fibred(0.8, 9), pg);
    assert_eq!(s.grain.len(), TILES.len() + FIBRE_TILES.len(), "the grain's tiles and the fibres'");
    // The grain itself is as before the fibres.
    let before = make(&PaperSheet { recipe_version: FIBRES_FROM - 1, ..fibred(0.8, 9) }, pg);
    assert_eq!(s.grain.get(..TILES.len()), Some(&before.grain[..]), "the grain unchanged");
    let speck = s.grain.iter().take(TILES.len()).map(thinness).fold(0.0, f64::max);
    for tile in fibre_tiles(&s.grain) {
        assert!(thinness(tile) > 2.0 * speck, "strands, not specks: {} against {speck}", thinness(tile));
        let n = tile.side;
        let w = 8;
        let mut crossings = 0;
        for mark in &tile.marks {
            let b = mark.region.bounds().unwrap();
            assert!(b.min().x >= 0 && b.min().y >= 0 && b.max().x <= n && b.max().y <= n, "a mark stays in its tile");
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
                assert!(both >= 0.6 * area(&start).max(area(&far)), "the strands continue across the seam: {both} of {} and {}", area(&start), area(&far));
            }
        }
        assert!(crossings > 0, "some strands cross the seam");
    }
}

#[test]
fn more_grain_only_strengthens_the_same_fibres_within_their_bounds_on_any_sheet() {
    for (w, h) in [(MIN_SIDE_MU as i64, MIN_SIDE_MU as i64), (1000, 700), (6000, 9000), (100_000, 1000)] {
        let pg = page(0, 0, w, h);
        assert!(make(&fibred(0.0, 3), pg).grain.is_empty(), "no fibres at no grain");
        let mut last: Option<fantasymapcraft_paper::Sheet> = None;
        for k in 1..=4 {
            let s = make(&fibred(f64::from(k) / 4.0, 3), pg);
            assert_eq!(fibre_tiles(&s.grain).len(), FIBRE_TILES.len(), "both fibre tiles on {w} × {h}");
            for tile in fibre_tiles(&s.grain) {
                let points: u64 = tile.marks.iter().flat_map(|m| m.region.rings()).map(|r| r.points().len() as u64).sum();
                let repeats = ((w * QUANTA_PER_MU) / tile.side + 2) * ((h * QUANTA_PER_MU) / tile.side + 2);
                assert!(points <= MAX_TILE_POINTS && repeats as u64 * points <= MAX_GRAIN_COPY_POINTS, "{w} × {h}: {repeats} copies of {points}");
            }
            if let Some(before) = &last {
                for (a, b) in fibre_tiles(&before.grain).iter().zip(fibre_tiles(&s.grain)) {
                    assert_eq!(a.side, b.side);
                    for (ma, mb) in a.marks.iter().zip(&b.marks) {
                        assert_eq!(ma.region, mb.region, "the same fibres");
                        assert!(ma.colour.0[3] <= mb.colour.0[3], "no fainter");
                    }
                }
            }
            last = Some(s);
        }
    }
}

#[test]
fn the_fibres_are_the_same_on_every_worker_count_and_none_before_recipe_nine() {
    let p = fibred(0.7, 7);
    let pg = page(-300, 200, 1500, 1000);
    let first = make(&p, pg);
    assert_eq!(fibre_tiles(&first.grain).len(), FIBRE_TILES.len());
    for parallel in [&Reversed as &dyn Parallel, &Threads(1), &Threads(8)] {
        assert_eq!(sheet(&p, pg, &Limits::default(), parallel).unwrap(), first);
    }
    let eight = make(&PaperSheet { recipe_version: FIBRES_FROM - 1, ..p.clone() }, pg);
    assert!(fibre_tiles(&eight.grain).is_empty(), "no fibres before recipe 9");
    // On a page too large for the tiles' copies, neither grain nor fibres, and the sheet says so.
    let huge = make(&p, page(0, 0, 1_000_000, 1_000_000));
    assert!(huge.grain.is_empty() && huge.not_drawn.contains(&NotDrawn::Grain), "left out and said");
}
