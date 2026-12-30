//! Folds (recipe 5; D239): each fold adds a crease across the sheet near its share of the way,
//! the folds lie on the sheet, they are the same on every worker count, and none without folds or
//! before recipe 5.

use fantasymapcraft_base::{Limits, Parallel, QUANTA_PER_MU};
use fantasymapcraft_doc::{Folds, PaperParams, PaperSheet};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GridPoint, MultiPolygon, boolean};
use fantasymapcraft_paper::fold::{FOLD_DARK, FOLD_GRIME, FOLD_LIGHT};
use fantasymapcraft_paper::{Sheet, sheet};

use crate::{ROUNDING, Reversed, Threads, area, assert_inside, make, page, paper};

fn folded(cols: u8, rows: u8) -> PaperParams {
    PaperParams { age: 0.6, edge_jaggedness: 0.4, edge_wear: 0.2, folds: Folds { cols, rows }, ..PaperParams::default() }
}

/// The fold marks of a sheet (by their inks), as one region; and how many there are.
fn folds_of(s: &Sheet) -> (MultiPolygon, usize) {
    let limits = Limits::default();
    let ours = |m: &&fantasymapcraft_paper::stain::Mark| [FOLD_DARK, FOLD_LIGHT, FOLD_GRIME].contains(&[m.colour.0[0], m.colour.0[1], m.colour.0[2]]);
    let marks: Vec<_> = s.marks.iter().filter(ours).collect();
    let all = marks.iter().fold(MultiPolygon::default(), |all, m| boolean(&all, &m.region, BoolOp::Union, &limits, &BooleanBudget::default()).unwrap());
    (all, marks.len())
}

/// How many facet and crease marks cover most of a small square at `(x, y)` (quanta): the facet
/// bands stack, deepest at the crease.
fn depth_at(s: &Sheet, x: i64, y: i64) -> usize {
    let (limits, budget) = (Limits::default(), BooleanBudget::default());
    let r = QUANTA_PER_MU;
    let corners = vec![GridPoint::new(x - r, y - r), GridPoint::new(x + r, y - r), GridPoint::new(x + r, y + r), GridPoint::new(x - r, y + r)];
    let square = MultiPolygon::from_loops(&[corners], &limits, &budget).unwrap();
    let covers = |m: &MultiPolygon| area(&boolean(m, &square, BoolOp::Intersection, &limits, &budget).unwrap()) > area(&square) / 2.0;
    s.marks.iter().filter(|m| [FOLD_DARK, FOLD_LIGHT].contains(&[m.colour.0[0], m.colour.0[1], m.colour.0[2]]) && covers(&m.region)).count()
}

/// Where along `line` (quanta, from `lo` to `hi` in steps of one map unit) the shading is
/// deepest: the middle of the deepest run.
fn deepest(lo: i64, hi: i64, depth: impl Fn(i64) -> usize) -> i64 {
    let at: Vec<(i64, usize)> = (lo..=hi).step_by(QUANTA_PER_MU as usize).map(|v| (v, depth(v))).collect();
    let top = at.iter().map(|a| a.1).max().unwrap();
    let run: Vec<i64> = at.iter().filter(|a| a.1 == top).map(|a| a.0).collect();
    run[run.len() / 2]
}

/// The shading at `share`s of the sheet away from `crease`, both ways, falls off: never deeper
/// further out, and shallower at the last than at the first.
fn falls_off(crease: i64, side: i64, depth: impl Fn(i64) -> usize, name: &str) {
    for dir in [-1, 1] {
        let at: Vec<usize> = [0.06, 0.14, 0.22].iter().map(|f| depth(crease + dir * (side as f64 * f) as i64)).collect();
        assert!(at.windows(2).all(|w| w[0] >= w[1]) && at[0] > at[2], "{name}: the shading falls off from the crease ({dir}): {at:?}");
    }
}

#[test]
fn each_fold_adds_a_crease_across_the_sheet_near_its_share() {
    for (w, h, seed) in [(1200, 800, 4), (700, 1400, 23), (1000, 1000, 61), (900, 600, 99)] {
        let pg = page(0, 0, w, h);
        let (none, across, both) = (make(&paper(folded(0, 0), seed), pg), make(&paper(folded(1, 0), seed), pg), make(&paper(folded(1, 1), seed), pg));
        let name = format!("{w} × {h}, seed {seed}");
        assert_eq!(folds_of(&none).1, 0, "{name}: no folds, no fold marks");
        for s in [&across, &both] {
            let (all, n) = folds_of(s);
            assert!(n > 0 && area(&all) > 0.0, "{name}: a fold marks the sheet");
            assert_inside(&all, &s.outline, ROUNDING, &name);
        }
        let (wq, hq) = (QUANTA_PER_MU * w, QUANTA_PER_MU * h);
        // One fold across: at three heights its crease is near the middle, and the shading falls
        // off either side of it. With a fold each way, the same across and down.
        for (s, ys) in [(&across, vec![hq / 4, hq / 2, 3 * hq / 4]), (&both, vec![hq / 4])] {
            for y in ys {
                let x = deepest(wq * 2 / 5, wq * 3 / 5, |x| depth_at(s, x, y));
                assert!((x - wq / 2).abs() < wq / 20, "{name}: the crease across is near the middle at {y}: {x}");
                falls_off(x, wq, |x| depth_at(s, x, y), &name);
            }
        }
        let x = wq / 4;
        let y = deepest(hq * 2 / 5, hq * 3 / 5, |y| depth_at(&both, x, y));
        assert!((y - hq / 2).abs() < hq / 20, "{name}: the crease down is near the middle: {y}");
        falls_off(y, hq, |y| depth_at(&both, x, y), &name);
    }
}

#[test]
fn folds_are_the_same_on_every_worker_count_and_none_before_recipe_five() {
    let p = paper(folded(3, 2), 7);
    let pg = page(-300, 200, 1500, 1000);
    let first = make(&p, pg);
    for parallel in [&Reversed as &dyn Parallel, &Threads(1), &Threads(8)] {
        assert_eq!(sheet(&p, pg, &Limits::default(), parallel).unwrap(), first);
    }
    // Without folds, recipe 5 is recipe 4: the same sheet. Recipe 4 draws no folds, and says so.
    let flat = paper(folded(0, 0), 7);
    assert_eq!(make(&flat, pg), make(&PaperSheet { recipe_version: 4, ..flat.clone() }, pg));
    let four = make(&PaperSheet { recipe_version: 4, ..p.clone() }, pg);
    assert_eq!((folds_of(&four).1, four.outline), (0, first.outline));
    assert!(four.not_drawn.contains(&fantasymapcraft_paper::NotDrawn::Folds));
}
