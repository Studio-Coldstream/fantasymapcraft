//! Foxing (recipe 3; D239): drawn from the foxing share alone, where it was as it rises, most of
//! it near the sheet's edges, and none at 0.

use fantasymapcraft_base::{Limits, Parallel};
use fantasymapcraft_doc::{PaperParams, PaperSheet};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GridPoint, GridRect, MultiPolygon, boolean};
use fantasymapcraft_paper::sheet;

use crate::{Reversed, Threads, area, make, outside, page, paper};

/// Every spot of `foxing` on `pg`, as one region.
fn foxed(foxing: f64, seed: u64, pg: GridRect) -> MultiPolygon {
    let s = make(&paper(PaperParams { age: 0.3, foxing, ..PaperParams::default() }, seed), pg);
    let limits = Limits::default();
    s.marks.iter().fold(MultiPolygon::default(), |all, m| boolean(&all, &m.region, BoolOp::Union, &limits, &BooleanBudget::default()).unwrap())
}

#[test]
fn more_foxing_only_adds_spots_where_they_were() {
    let pg = page(0, 0, 1400, 1000);
    for seed in [3, 21, 58] {
        let mut last: Option<MultiPolygon> = None;
        for k in 1..=4 {
            let now = foxed(f64::from(k) / 4.0, seed, pg);
            if let Some(before) = &last {
                // Rounding aside, what was foxed stays foxed: no spot moves or goes.
                assert!(outside(before, &now) <= area(before) * 1e-6, "seed {seed}, step {k}: a spot moved");
                assert!(area(&now) >= area(before), "seed {seed}, step {k}");
            }
            last = Some(now);
        }
        assert!(area(last.as_ref().unwrap()) > 0.0, "seed {seed}: full foxing spots the sheet");
    }
}

#[test]
fn foxing_gathers_near_the_edges() {
    // Over several seeds, the band within a tenth of the shorter side of the edge holds more
    // foxing for its area than the middle does.
    let pg = page(0, 0, 1400, 1000);
    let (min, max) = (pg.min(), pg.max());
    let band = (max.y - min.y) / 10;
    let middle = MultiPolygon::from_loops(
        &[vec![
            GridPoint::new(min.x + band, min.y + band),
            GridPoint::new(max.x - band, min.y + band),
            GridPoint::new(max.x - band, max.y - band),
            GridPoint::new(min.x + band, max.y - band),
        ]],
        &Limits::default(),
        &BooleanBudget::default(),
    )
    .unwrap();
    let whole = (max.x - min.x) as f64 * (max.y - min.y) as f64;
    let (mut near, mut inside) = (0.0, 0.0);
    for seed in 1..=6 {
        let all = foxed(1.0, seed, pg);
        let mid = boolean(&all, &middle, BoolOp::Intersection, &Limits::default(), &BooleanBudget::default()).unwrap();
        inside += area(&mid);
        near += area(&all) - area(&mid);
    }
    let (near_density, inside_density) = (near / (whole - area(&middle)), inside / area(&middle));
    assert!(near_density > inside_density, "near the edge {near_density}, in the middle {inside_density}");
}

#[test]
fn foxing_is_the_same_on_every_worker_count_and_none_at_zero() {
    let p = paper(PaperParams { age: 0.6, stains: 0.5, foxing: 0.8, ..PaperParams::default() }, 5);
    let pg = page(-200, 100, 1600, 900);
    let first = make(&p, pg);
    for parallel in [&Reversed as &dyn Parallel, &Threads(1), &Threads(8)] {
        assert_eq!(sheet(&p, pg, &Limits::default(), parallel).unwrap().marks, first.marks);
    }
    // At no foxing, recipe 3 is recipe 2: the same sheet, stains and all.
    let unfoxed = PaperSheet { params: PaperParams { foxing: 0.0, ..p.params }, ..p.clone() };
    assert_eq!(make(&unfoxed, pg), make(&PaperSheet { recipe_version: 2, ..unfoxed.clone() }, pg));
    // Recipe 2 draws the stains alone whatever the foxing: fewer marks than recipe 3.
    assert!(make(&PaperSheet { recipe_version: 2, ..p }, pg).marks.len() < first.marks.len());
}
