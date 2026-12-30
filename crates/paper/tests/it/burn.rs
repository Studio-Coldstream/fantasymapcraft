//! Burn (recipe 4; D239): more burn only moves the edge inward and only adds char, the char lies
//! on the sheet along its edge, and none without burn or before recipe 4.

use fantasymapcraft_base::{Limits, Parallel};
use fantasymapcraft_doc::{PaperParams, PaperSheet};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, MultiPolygon, boolean};
use fantasymapcraft_paper::{edge::CHAR_BANDS, sheet};

use crate::{ROUNDING, Reversed, Threads, area, assert_edges_within_margin, assert_inside, make, outside, page, paper};

fn burnt(burn: f64) -> PaperParams {
    PaperParams { age: 0.4, edge_jaggedness: 0.6, edge_wear: 0.3, burn, ..PaperParams::default() }
}

/// Every char mark of a sheet, as one region.
fn char_of(s: &fantasymapcraft_paper::Sheet) -> MultiPolygon {
    let limits = Limits::default();
    let inks: Vec<[u8; 3]> = CHAR_BANDS.iter().map(|b| b.1).collect();
    s.marks
        .iter()
        .filter(|m| inks.contains(&[m.colour.0[0], m.colour.0[1], m.colour.0[2]]))
        .fold(MultiPolygon::default(), |all, m| boolean(&all, &m.region, BoolOp::Union, &limits, &BooleanBudget::default()).unwrap())
}

#[test]
fn more_burn_moves_the_edge_inward_and_only_adds_char() {
    for (w, h, seed) in [(1200, 800, 4), (700, 1400, 23), (2400, 400, 61)] {
        let pg = page(0, 0, w, h);
        let mut last: Option<fantasymapcraft_paper::Sheet> = None;
        for k in 0..=4 {
            let s = make(&paper(burnt(f64::from(k) / 4.0), seed), pg);
            let name = format!("burn {k} on {w} × {h}, seed {seed}");
            assert_edges_within_margin(&s, pg, &name);
            // The char lies on the sheet.
            assert_inside(&char_of(&s), &s.outline, ROUNDING, &name);
            if let Some(before) = &last {
                // Each higher burn's outline lies inside the lower one's, but for rounding.
                assert_inside(&s.outline, &before.outline, ROUNDING, &name);
                // What was charred and is still on the sheet stays charred.
                let kept = boolean(&char_of(before), &s.outline, BoolOp::Intersection, &Limits::default(), &BooleanBudget::default()).unwrap();
                assert!(outside(&kept, &char_of(&s)) <= area(&kept) * 0.01 + 1.0, "{name}: char went");
            }
            last = Some(s);
        }
        let (none, full) = (make(&paper(burnt(0.0), seed), pg), make(&paper(burnt(1.0), seed), pg));
        assert!(area(&char_of(&none)) == 0.0 && area(&char_of(&full)) > 0.0, "on {w} × {h}, seed {seed}: full burn chars the edge");
        assert!(area(&full.outline) < area(&none.outline), "on {w} × {h}, seed {seed}: full burn eats into the sheet");
    }
}

#[test]
fn burn_is_the_same_on_every_worker_count_and_none_before_recipe_four() {
    let p = paper(burnt(0.8), 7);
    let pg = page(-300, 200, 1500, 1000);
    let first = make(&p, pg);
    for parallel in [&Reversed as &dyn Parallel, &Threads(1), &Threads(8)] {
        assert_eq!(sheet(&p, pg, &Limits::default(), parallel).unwrap(), first);
    }
    // At no burn, recipe 4 is recipe 3: the same sheet. Recipe 3 draws no burn whatever the share.
    let cold = paper(burnt(0.0), 7);
    assert_eq!(make(&cold, pg), make(&PaperSheet { recipe_version: 3, ..cold.clone() }, pg));
    let (three, three_cold) = (make(&PaperSheet { recipe_version: 3, ..p.clone() }, pg), make(&PaperSheet { recipe_version: 3, ..cold }, pg));
    assert_eq!((three.outline, three.marks), (three_cold.outline, three_cold.marks));
    assert!(three.not_drawn.contains(&fantasymapcraft_paper::NotDrawn::Burn), "recipe 3 says the burn is not drawn");
}
