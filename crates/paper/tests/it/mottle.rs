//! The mottle (recipe 7; D239 AP4): bands between the cuts of its fields, over about their
//! share of the sheet and kept to it; older paper only deepens the same shapes; none at age 0 or before recipe 7;
//! the same on every worker count; within its bound from an ordinary sheet to a long, thin one.

use fantasymapcraft_base::{Limits, Parallel};
use fantasymapcraft_doc::{PaperParams, PaperSheet};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, MultiPolygon, boolean};
use fantasymapcraft_paper::mottle::MAX_MOTTLE_POINTS;
use fantasymapcraft_paper::stain::Mark;
use fantasymapcraft_paper::{MOTTLE_FROM, Sheet, sheet};

use crate::{ROUNDING, Reversed, Threads, area, assert_inside, deepen, make, outside, page, paper};

/// A sheet of `age` and nothing else set, by the mottle's recipe (the edge's tone, recipe 8,
/// follows the age too: `tone.rs`).
fn aged(age: f64, seed: u64) -> PaperSheet {
    PaperSheet { recipe_version: MOTTLE_FROM, ..paper(PaperParams { age, ..PaperParams::default() }, seed) }
}

/// The broad field's bands: the marks drawn first, up to the light field's.
fn broad(s: &Sheet) -> Vec<&Mark> {
    let ink = |m: &Mark| [m.colour.0[0], m.colour.0[1], m.colour.0[2]];
    let first = ink(s.marks.first().expect("a mottled sheet has marks"));
    s.marks.iter().take_while(|m| ink(m) == first).collect()
}

fn points_of(region: &MultiPolygon) -> u64 {
    region.rings().map(|r| r.points().len() as u64).sum()
}

/// Whether the sheet's mottle is within its bound: built from at most `MAX_MOTTLE_POINTS`, and
/// each mark kept to the sheet adds at most the outline's points.
fn within_bound(s: &Sheet) -> bool {
    let marks: u64 = s.marks.iter().map(|m| points_of(&m.region)).sum();
    marks <= MAX_MOTTLE_POINTS + s.marks.len() as u64 * points_of(&s.outline)
}

#[test]
fn the_mottle_is_bands_that_deepen_inwards_over_about_their_share_of_the_sheet() {
    for (w, h, seed) in [(1000, 700, 3), (700, 1400, 17), (1600, 1100, 40)] {
        let s = make(&aged(0.6, seed), page(0, 0, w, h));
        let name = format!("{w} × {h}, seed {seed}");
        let bands = broad(&s);
        let (ink, paper) = (bands[0].colour.0, s.colour.0);
        assert!(
            (0..3).all(|k| ink[k] < paper[k]) && ink[0] - ink[2] > paper[0] - paper[2],
            "{name}: the broad clouds come first, a darker, warmer shade of the paper: {ink:?} on {paper:?}"
        );
        assert!(bands.len() >= 8, "{name}: most of the broad field's ten bands are drawn: {}", bands.len());
        let sheet = area(&s.outline);
        // The lowest cut is at 42 % of the field, so the bands cover about the rest of the sheet.
        let share = bands.iter().map(|m| area(&m.region)).sum::<f64>() / sheet;
        assert!((0.4..0.75).contains(&share), "{name}: the bands cover {share} of the sheet");
        deepen(&bands, &name);
        for m in &s.marks {
            assert_inside(&m.region, &s.outline, ROUNDING, &name);
        }
        assert!(within_bound(&s), "{name}: within the bound");
    }
}

#[test]
fn older_paper_only_deepens_the_same_mottle() {
    let pg = page(0, 0, 1000, 700);
    let (young, old) = (make(&aged(0.3, 8), pg), make(&aged(0.9, 8), pg));
    // Age wears the edge too, so the marks are compared where both sheets are.
    let cut = |a: &MultiPolygon, b: &MultiPolygon| boolean(a, b, BoolOp::Intersection, &Limits::default(), &BooleanBudget::default()).unwrap();
    let both = cut(&young.outline, &old.outline);
    assert_eq!(young.marks.len(), old.marks.len());
    for (y, o) in young.marks.iter().zip(&old.marks) {
        let (ys, os) = (cut(&y.region, &both), cut(&o.region, &both));
        let apart = outside(&ys, &os) + outside(&os, &ys);
        assert!(apart <= 1e-4 * area(&ys), "the same shapes at any age: {apart} of {} apart", area(&ys));
        assert!(o.colour.0[3] > y.colour.0[3], "older paper inks them more strongly");
    }
}

#[test]
fn the_mottle_is_the_same_on_every_worker_count_and_none_at_age_zero_or_before_recipe_seven() {
    let pg = page(-300, 200, 1500, 1000);
    let p = aged(0.6, 7);
    let first = make(&p, pg);
    assert!(!first.marks.is_empty());
    for parallel in [&Reversed as &dyn Parallel, &Threads(1), &Threads(8)] {
        assert_eq!(sheet(&p, pg, &Limits::default(), parallel).unwrap(), first);
    }
    // At age 0, recipe 7 is recipe 6: the same sheet. Recipe 6 makes no mottle at any age.
    let young = aged(0.0, 7);
    assert_eq!(make(&young, pg), make(&PaperSheet { recipe_version: MOTTLE_FROM - 1, ..young.clone() }, pg));
    assert!(make(&PaperSheet { recipe_version: MOTTLE_FROM - 1, ..p.clone() }, pg).marks.is_empty());
}

#[test]
fn a_long_thin_sheets_mottle_stays_within_its_bound() {
    for (w, h) in [(100_000, 1000), (1000, 100_000), (40, 40)] {
        let s = make(&aged(1.0, 5), page(0, 0, w, h));
        assert!(within_bound(&s), "{w} × {h}: {} marks", s.marks.len());
    }
}
