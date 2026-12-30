//! The edge's tone (recipe 8; D239 AP4): the vignette darkens towards the corners and its light
//! keeps the middle pale; the grime gathers along the torn edge; the rim hugs it in nested bands;
//! none at age 0 or before recipe 8; the same on every worker count; within its bound.

use fantasymapcraft_base::{Limits, Parallel, QUANTA_PER_MU};
use fantasymapcraft_doc::{PaperParams, PaperSheet};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GridPoint, MultiPolygon, boolean};
use fantasymapcraft_paper::edge::{MAX_RIM_POINTS, RIM_BANDS};
use fantasymapcraft_paper::stain::Mark;
use fantasymapcraft_paper::tone::MAX_TONE_POINTS;
use fantasymapcraft_paper::{Sheet, TONE_FROM, sheet};

use crate::{ROUNDING, Reversed, Threads, area, assert_inside, deepen, make, outside, page, paper};

fn aged(age: f64, seed: u64, recipe: u32) -> PaperSheet {
    PaperSheet { recipe_version: recipe, ..paper(PaperParams { age, ..PaperParams::default() }, seed) }
}

/// The tone's parts of a sheet by recipe 8, found around the marks recipe 7 makes of the same
/// paper (the mottle): what comes before them (the vignette and its light), what comes after but
/// for the rim (the grime), and the rim (the last bands).
struct Parts {
    vignette: Vec<Mark>,
    grime: Vec<Mark>,
    rim: Vec<Mark>,
    sheet: Sheet,
}

fn parts(age: f64, seed: u64, w: i64, h: i64) -> Parts {
    let pg = page(0, 0, w, h);
    let (seven, eight) = (make(&aged(age, seed, TONE_FROM - 1), pg), make(&aged(age, seed, TONE_FROM), pg));
    let n = seven.marks.len();
    let at = (0..=eight.marks.len() - n).find(|&k| eight.marks[k..k + n] == seven.marks[..]).expect("recipe 8 keeps recipe 7's marks");
    let (rim_from, after) = (eight.marks.len() - RIM_BANDS.len(), at + n);
    Parts { vignette: eight.marks[..at].to_vec(), grime: eight.marks[after..rim_from].to_vec(), rim: eight.marks[rim_from..].to_vec(), sheet: eight }
}

/// A square `side` quanta wide about (`x`, `y`) quanta.
fn spot(x: i64, y: i64, side: i64) -> MultiPolygon {
    let (a, b) = (side / 2, side - side / 2);
    let ring = vec![GridPoint::new(x - a, y - a), GridPoint::new(x + b, y - a), GridPoint::new(x + b, y + b), GridPoint::new(x - a, y + b)];
    MultiPolygon::from_loops(&[ring], &Limits::default(), &BooleanBudget::default()).unwrap()
}

/// How strongly `marks` ink the spot about (`x`, `y`): the opacity of the strongest there.
fn depth(marks: &[&Mark], x: i64, y: i64) -> u8 {
    let s = spot(x, y, 2 * QUANTA_PER_MU);
    let there = |m: &&&Mark| area(&boolean(&m.region, &s, BoolOp::Intersection, &Limits::default(), &BooleanBudget::default()).unwrap()) > 0.0;
    marks.iter().filter(there).map(|m| m.colour.0[3]).max().unwrap_or(0)
}

fn nested(marks: &[&Mark], name: &str) {
    for pair in marks.windows(2) {
        let (lower, higher) = (&pair[0].region, &pair[1].region);
        assert!(area(higher) < area(lower), "{name}: each level covers less than the one below it");
        assert!(outside(higher, lower) < 0.01 * area(higher), "{name}: each level lies within the one below it");
    }
}

#[test]
fn the_vignette_darkens_the_corners_and_its_light_keeps_the_middle_pale() {
    for (w, h, seed) in [(1000, 700, 3), (700, 1400, 17)] {
        let p = parts(0.7, seed, w, h);
        let name = format!("{w} × {h}");
        let paper = p.sheet.colour.0;
        let (dark, light): (Vec<&Mark>, Vec<&Mark>) = p.vignette.iter().partition(|m| m.colour.0[..3].iter().zip(&paper).all(|(a, b)| a < b));
        assert!(!dark.is_empty() && !light.is_empty(), "{name}: a vignette and its light");
        deepen(&dark, &name);
        deepen(&light, &name);
        let (wq, hq) = (w * QUANTA_PER_MU, h * QUANTA_PER_MU);
        let (corner, side, middle) = ((wq / 25, hq / 25), (wq / 2, hq / 25), (wq / 2, hq / 2));
        let shade = |at: (i64, i64)| depth(&dark, at.0, at.1);
        let lit = |at: (i64, i64)| depth(&light, at.0, at.1);
        assert!(shade(corner) > shade(side) && shade(side) > shade(middle), "{name}: darker towards the corners");
        assert_eq!(shade(middle), 0, "{name}: no vignette in the middle");
        assert!(lit(middle) > lit(side) && lit(corner) == 0, "{name}: the light is in the middle");
    }
}

#[test]
fn the_grime_gathers_along_the_torn_edge() {
    let p = parts(0.8, 5, 1000, 700);
    let bands: Vec<&Mark> = p.grime.iter().collect();
    assert!(bands.len() >= 6, "most of the nine bands are drawn: {}", bands.len());
    deepen(&bands, "grime");
    // Inside the sheet, a band along its edge holds more grime than the middle of the page.
    let (wq, hq) = (1000 * QUANTA_PER_MU, 700 * QUANTA_PER_MU);
    let edge_band =
        boolean(&p.sheet.outline, &spot(wq / 2, hq / 2, hq - 2 * 60 * QUANTA_PER_MU), BoolOp::Difference, &Limits::default(), &BooleanBudget::default())
            .unwrap();
    let middle = spot(wq / 2, hq / 2, 200 * QUANTA_PER_MU);
    let share = |within: &MultiPolygon| {
        let cut = |m: &Mark| {
            f64::from(m.colour.0[3]) * area(&boolean(&m.region, within, BoolOp::Intersection, &Limits::default(), &BooleanBudget::default()).unwrap())
        };
        bands.iter().map(|m| cut(m)).sum::<f64>() / area(within)
    };
    assert!(share(&edge_band) > 3.0 * share(&middle), "the edge {} against the middle {}", share(&edge_band), share(&middle));
    for m in &p.grime {
        assert_inside(&m.region, &p.sheet.outline, ROUNDING, "grime");
    }
}

#[test]
fn the_rim_hugs_the_edge_in_nested_bands() {
    let p = parts(1.0, 11, 1000, 700);
    let bands: Vec<&Mark> = p.rim.iter().collect();
    nested(&bands, "rim");
    let perimeter = 2.0 * (1000.0 + 700.0) * QUANTA_PER_MU as f64;
    let u = 700.0 * QUANTA_PER_MU as f64 / 1000.0;
    for (m, &(width, _)) in bands.iter().zip(RIM_BANDS.iter()) {
        assert_inside(&m.region, &p.sheet.outline, ROUNDING, "rim");
        // A ring about its width deep all round (a torn edge is longer than the page's perimeter).
        let deep = area(&m.region) / perimeter / (width * u);
        assert!((0.8..2.0).contains(&deep), "the {width}-unit band is about that deep: {deep}");
    }
    // The lip is the darkest: the narrowest band is the most opaque.
    assert!(bands.windows(2).all(|p| p[1].colour.0[3] > p[0].colour.0[3]));
}

#[test]
fn the_tone_is_the_same_on_every_worker_count_and_none_at_age_zero_or_before_recipe_eight() {
    let pg = page(-300, 200, 1500, 1000);
    let p = aged(0.6, 7, TONE_FROM);
    let first = make(&p, pg);
    for parallel in [&Reversed as &dyn Parallel, &Threads(1), &Threads(8)] {
        assert_eq!(sheet(&p, pg, &Limits::default(), parallel).unwrap(), first);
    }
    // At age 0, recipe 8 is recipe 7: the same sheet. Recipe 7 makes no tone at any age.
    let young = aged(0.0, 7, TONE_FROM);
    assert_eq!(make(&young, pg), make(&aged(0.0, 7, TONE_FROM - 1), pg));
    assert!(make(&aged(0.6, 7, TONE_FROM - 1), pg).marks.len() < first.marks.len());
}

#[test]
fn a_long_thin_sheets_tone_stays_within_its_bound() {
    for (w, h) in [(100_000, 1000), (1000, 100_000), (40, 40)] {
        let s = make(&aged(1.0, 5, TONE_FROM), page(0, 0, w, h));
        let points = |r: &MultiPolygon| r.rings().map(|r| r.points().len() as u64).sum::<u64>();
        let marks: u64 = s.marks.iter().map(|m| points(&m.region)).sum();
        // The mottle's bound too, and each mark kept to the sheet adds at most the outline's points.
        let bound = MAX_TONE_POINTS + MAX_RIM_POINTS + fantasymapcraft_paper::mottle::MAX_MOTTLE_POINTS + s.marks.len() as u64 * points(&s.outline);
        assert!(marks <= bound, "{w} × {h}: {marks} points");
    }
}
