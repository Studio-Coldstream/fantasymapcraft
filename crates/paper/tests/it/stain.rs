//! Stains (recipe 2; D239): drawn from the stains share alone, where they were as it rises, the
//! same on every worker count, none at 0, and none from recipe 1.

use fantasymapcraft_base::{Limits, Parallel};
use fantasymapcraft_doc::{PaperParams, PaperSheet};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, MultiPolygon, boolean};
use fantasymapcraft_paper::sheet;

use crate::{Reversed, Threads, area, make, outside, page, paper};

/// Every stain of `stains` on a 1400 × 1000 page, seed 12, as one region.
fn stained(stains: f64, seed: u64) -> MultiPolygon {
    let s = make(&paper(PaperParams { age: 0.3, stains, ..PaperParams::default() }, seed), page(0, 0, 1400, 1000));
    let limits = Limits::default();
    s.marks.iter().fold(MultiPolygon::default(), |all, m| boolean(&all, &m.region, BoolOp::Union, &limits, &BooleanBudget::default()).unwrap())
}

#[test]
fn more_stains_only_add_stains_where_they_were() {
    for seed in [12, 40, 77] {
        let mut last: Option<MultiPolygon> = None;
        for k in 1..=4 {
            let now = stained(f64::from(k) / 4.0, seed);
            if let Some(before) = &last {
                // Rounding aside, what was stained stays stained: no stain moves or goes.
                assert!(outside(before, &now) <= area(before) * 1e-6, "seed {seed}, step {k}: a stain moved");
                assert!(area(&now) >= area(before), "seed {seed}, step {k}");
            }
            last = Some(now);
        }
        assert!(area(last.as_ref().unwrap()) > 0.0, "seed {seed}: full stains stain the sheet");
    }
}

#[test]
fn stains_are_the_same_on_every_worker_count_and_none_at_zero() {
    let p = paper(PaperParams { age: 0.6, stains: 0.8, ..PaperParams::default() }, 5);
    let pg = page(-200, 100, 1600, 900);
    let first = make(&p, pg);
    assert!(!first.marks.is_empty());
    for parallel in [&Reversed as &dyn Parallel, &Threads(1), &Threads(8)] {
        assert_eq!(sheet(&p, pg, &Limits::default(), parallel).unwrap().marks, first.marks);
    }
    assert_ne!(make(&paper(PaperParams { age: 0.6, stains: 0.8, ..PaperParams::default() }, 6), pg).marks, first.marks, "another seed stains elsewhere");
    // At no stains, recipe 2 is recipe 1: the same sheet.
    let clean = paper(PaperParams { age: 0.6, ..PaperParams::default() }, 5);
    let v1 = PaperSheet { recipe_version: 1, ..clean.clone() };
    assert_eq!(make(&clean, pg), make(&v1, pg));
    // Recipe 1 draws no stains whatever the share.
    assert!(make(&PaperSheet { recipe_version: 1, ..p }, pg).marks.is_empty());
}

#[test]
fn stains_are_translucent_and_stronger_with_more_stains() {
    let pg = page(0, 0, 1200, 900);
    let marks = |stains| make(&paper(PaperParams { stains, ..PaperParams::default() }, 9), pg).marks;
    let (light, heavy) = (marks(0.4), marks(1.0));
    assert!(light.iter().chain(&heavy).all(|m| m.colour.0[3] > 0 && m.colour.0[3] < 128), "every mark is translucent");
    let strongest = |ms: &[fantasymapcraft_paper::stain::Mark]| ms.iter().map(|m| m.colour.0[3]).max().unwrap_or(0);
    assert!(strongest(&heavy) > strongest(&light), "more stains are darker");
}
