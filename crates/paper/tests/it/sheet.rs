//! E1.8's `paper` tests: the same parameters give the same sheet; raising age or raggedness moves
//! the edge inward within its margin; wear and age tint (and a look's paper colour aged, D105);
//! parameters not drawn yet are reported.

use std::sync::atomic::{AtomicUsize, Ordering};

use fantasymapcraft_base::{Limits, ObjectId, Parallel, Seed};
use fantasymapcraft_doc::{Folds, PackItemRef, PaperParams, PaperSheet, RefId, RollEdges, RollSurface};
use fantasymapcraft_geom::{BooleanBudget, GeomError, GridPoint, MultiPolygon};
use fantasymapcraft_pack::Colour;
use fantasymapcraft_paper::{MAX_SAMPLES, PaperError, RECIPE, STRAIGHT_FROM};
use fantasymapcraft_paper::{NotDrawn, aged_colour, sheet, sheet_points};

use crate::{InOrder, ROUNDING, Reversed, Threads, area, assert_edges_within_margin, assert_inside, digest, make, outside, page, paper};

/// A well-travelled sheet.
fn travelled() -> PaperParams {
    PaperParams { age: 0.5, edge_jaggedness: 0.4, edge_wear: 0.4, tint: 0.3, ..PaperParams::default() }
}

#[test]
fn the_same_parameters_give_the_same_sheet() {
    let p = paper(travelled(), 7);
    let pg = page(100, -50, 1400, 1000);
    let first = make(&p, pg);
    for parallel in [&Reversed as &dyn Parallel, &Threads(1), &Threads(8)] {
        assert_eq!(sheet(&p, pg, &Limits::default(), parallel).unwrap(), first, "the worker count changes nothing");
    }
    // Where the page is changes nothing but where the sheet is.
    let moved = make(&p, page(0, 0, 1400, 1000));
    assert_eq!(area(&moved.outline), area(&first.outline));
    assert_ne!(make(&paper(travelled(), 8), pg).outline, first.outline, "another seed tears another edge");
    // The recipe's output for these inputs on every target the gate runs (E1.8, E7.1): a change of
    // output needs a new recipe version. An exact value, a departure from rule 28: the digest is
    // the compatibility contract that the same sheet comes out everywhere.
    assert_eq!(digest(&first), "b6026e59bf309708b1bfabae77ceabaceab770a041d9a5f1441ed53f3b922467");
}

#[test]
fn more_raggedness_moves_the_edge_inward_within_its_margin() {
    // Several seeds and aspect ratios: wide, tall and long and thin.
    for (w, h, seed) in [(1200, 800, 3), (700, 1400, 17), (2400, 400, 91)] {
        let pg = page(0, 0, w, h);
        let unit = w.min(h) as f64 * 1024.0 / 1000.0;
        let perimeter = 2.0 * (w + h) as f64 * 1024.0;
        // Visibly: a tenth of a unit deep along the whole edge (500 square units on 1200 × 800).
        let floor = perimeter * unit * 0.1;
        let check = |name: &str, sweep: &dyn Fn(f64) -> PaperParams| {
            let mut last = None;
            for k in 0..=4 {
                let s = make(&paper(sweep(f64::from(k) / 4.0), seed), pg);
                let name = format!("{name} {k} on {w} × {h}, seed {seed}");
                assert_edges_within_margin(&s, pg, &name);
                if let Some(before) = last.replace(s.outline.clone()) {
                    // Each higher setting's outline lies inside the lower one's, but for rounding.
                    assert_inside(&s.outline, &before, ROUNDING, &name);
                    let lost = outside(&before, &s.outline);
                    // Wear bites the edge a fixed number of times on any page, so on the long, thin
                    // page its bites are sparse along an edge whose units (from the short side) are
                    // small: there, and only there, a floor that does not grow with the aspect
                    // ratio, 400 square units.
                    let visible = if name.starts_with("wear") && w > 4 * h { floor.min(unit * unit * 400.0) } else { floor };
                    assert!(lost > visible, "{name}: the edge moves visibly ({lost} lost)");
                }
            }
        };
        check("jaggedness", &|v| PaperParams { edge_jaggedness: v, ..PaperParams::default() });
        check("wear", &|v| PaperParams { edge_jaggedness: 0.3, edge_wear: v, ..PaperParams::default() });
        check("age", &|v| PaperParams { age: v, edge_jaggedness: 0.2, edge_wear: 0.1, ..PaperParams::default() });
        // A fresh sheet with no jaggedness or wear is the page, but for its slightly rounded corners.
        let plain = make(&paper(PaperParams::default(), seed), pg);
        assert!(area(&plain.outline) > (w * h) as f64 * 1024.0 * 1024.0 * 0.9999);
    }
}

#[test]
fn a_long_thin_page_keeps_its_corners_and_whole_edges_within_the_margin() {
    // Pages so long and thin that the walk's samples are capped: the corners and the short sides
    // must still be walked, not cut across.
    let pages = [page(-1_000_000, 0, 2_000_000, 16), page(0, -1_000_000, 16, 2_000_000), page(0, 0, 400_000, 40), page(0, 0, 30, 90_000)];
    for (k, pg) in pages.into_iter().enumerate() {
        for (name, params) in [("plain", PaperParams::default()), ("travelled", travelled()), ("ancient", PaperParams { age: 1.0, ..PaperParams::default() })] {
            let s = make(&paper(params, k as u64), pg);
            assert_edges_within_margin(&s, pg, &format!("{name} on page {k}"));
        }
    }
}

#[test]
fn a_rougher_edge_is_longer() {
    let pg = page(0, 0, 1000, 1000);
    let length = |j: f64| {
        let s = make(&paper(PaperParams { edge_jaggedness: j, ..PaperParams::default() }, 11), pg);
        s.outline
            .rings()
            .map(|r| {
                r.edges()
                    .map(|(a, b)| {
                        let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
                        (dx * dx + dy * dy).sqrt()
                    })
                    .sum::<f64>()
            })
            .sum::<f64>()
    };
    let (smooth, rough) = (length(0.1), length(0.9));
    assert!(rough > smooth * 1.04, "{rough} vs {smooth}: the ragged edge is visibly longer");
}

#[test]
fn age_and_tint_darken_the_sheet() {
    let luma = |p: PaperParams| {
        let c = make(&paper(p, 1), page(0, 0, 400, 300)).colour.0;
        0.2126 * f64::from(c[0]) + 0.7152 * f64::from(c[1]) + 0.0722 * f64::from(c[2])
    };
    for (lighter, darker) in [
        (PaperParams::default(), PaperParams { tint: 0.5, ..PaperParams::default() }),
        (PaperParams { tint: 0.5, ..PaperParams::default() }, PaperParams { tint: 1.0, ..PaperParams::default() }),
        (PaperParams { tint: 0.2, ..PaperParams::default() }, PaperParams { age: 0.6, tint: 0.2, ..PaperParams::default() }),
    ] {
        assert!(luma(darker.clone()) < luma(lighter.clone()), "{darker:?} is darker than {lighter:?}");
    }
}

/// D105: a look's paper colour is the base, aged along the ramp: unchanged when fresh, never lighter
/// in any channel as the tint rises, and darker at full tint.
#[test]
fn the_age_tint_darkens_a_looks_paper_colour_monotonically() {
    for base in [Colour([0xf0, 0xe6, 0xd0, 0xff]), Colour([0xef, 0xe8, 0xda, 0xff]), Colour([0x40, 0x48, 0x60, 0xff]), Colour([0xff, 0xff, 0xff, 0x80])] {
        assert_eq!(aged_colour(base, 0.0), base, "a fresh sheet keeps the look's colour");
        let mut last = base;
        for k in 1..=40 {
            let now = aged_colour(base, f64::from(k) / 40.0);
            assert!((0..3).all(|i| now.0[i] <= last.0[i]), "{now:?} is lighter than {last:?} somewhere");
            assert_eq!(now.0[3], base.0[3], "the alpha is kept");
            last = now;
        }
        assert!((0..3).all(|i| last.0[i] < base.0[i] || base.0[i] == 0), "full tint darkens {base:?}: {last:?}");
    }
}

#[test]
fn parameters_not_drawn_yet_are_reported() {
    let pg = page(0, 0, 800, 600);
    let drawn = make(&paper(travelled(), 4), pg);
    assert!(drawn.not_drawn.is_empty(), "nothing set that is not drawn");
    let mut p = paper(PaperParams { stains: 0.3, foxing: 0.2, folds: Folds { cols: 2, rows: 0 }, burn: 0.1, grain: 0.5, ..travelled() }, 4);
    p.surface = Some(RollSurface {
        turns: 1.0,
        looseness: 0.5,
        taper: 0.0,
        skew: 0.0,
        waviness: 0.0,
        edges: RollEdges { top: true, ..RollEdges::default() },
        corner_curl: 0.0,
        end_flare: [0.0, 0.0],
        seed: Seed(1),
        whole_map: false,
    });
    let s = make(&p, pg);
    // Recipe 6 draws the stains (`stain`), the foxing (`fox`), the burn (`edge`), the folds
    // (`fold`) and the grain (`grain`); the roll is reported.
    assert_eq!(s.not_drawn, [NotDrawn::Roll]);
    let five = make(&fantasymapcraft_doc::PaperSheet { recipe_version: 5, ..p.clone() }, pg);
    assert_eq!(five.not_drawn, [NotDrawn::Grain, NotDrawn::Roll]);
    let four = make(&fantasymapcraft_doc::PaperSheet { recipe_version: 4, ..p.clone() }, pg);
    assert_eq!(four.not_drawn, [NotDrawn::Folds, NotDrawn::Grain, NotDrawn::Roll]);
    assert!(four.marks.len() < s.marks.len(), "recipe 4 has no folds");
    // Recipe 2 draws the stains and reports the foxing; recipe 1 draws neither, and says so.
    let two = make(&fantasymapcraft_doc::PaperSheet { recipe_version: 2, ..p.clone() }, pg);
    assert!(!two.marks.is_empty() && two.marks.len() < s.marks.len());
    assert_eq!(two.not_drawn.first(), Some(&NotDrawn::Foxing));
    let three = make(&fantasymapcraft_doc::PaperSheet { recipe_version: 3, ..p.clone() }, pg);
    assert!(three.not_drawn.contains(&NotDrawn::Burn) && !three.not_drawn.contains(&NotDrawn::Foxing));
    let old = make(&fantasymapcraft_doc::PaperSheet { recipe_version: 1, ..p.clone() }, pg);
    assert!(old.marks.is_empty());
    assert_eq!(old.not_drawn.get(..2), Some(&[NotDrawn::Stains, NotDrawn::Foxing][..]));
    // They are reported, not half drawn: the sheet itself is the same (recipe 3, whose edge has no
    // burn in it; recipe 4's burn moves the edge).
    assert_eq!((three.outline, three.colour), (drawn.outline, drawn.colour));
}

#[test]
fn unknown_recipes_and_invalid_parameters_are_refused() {
    let pg = page(0, 0, 800, 600);
    let mut p = paper(travelled(), 1);
    p.recipe_version = RECIPE.version + 1;
    assert!(sheet(&p, pg, &Limits::default(), &InOrder).is_err(), "a recipe this version does not make");
    for bad in [PaperParams { age: f64::NAN, ..travelled() }, PaperParams { edge_jaggedness: 1.5, ..travelled() }, PaperParams { tint: -0.1, ..travelled() }] {
        assert!(sheet(&paper(bad, 1), pg, &Limits::default(), &InOrder).is_err());
    }
    assert!(sheet(&paper(travelled(), 1), page(0, 0, 800, 15), &Limits::default(), &InOrder).is_err(), "a page too small");
}

#[test]
fn a_capped_long_thin_page_has_no_more_vertices_than_max_samples() {
    // A page so long and thin that the walk's samples are capped: the outline it makes
    // has no more vertices than the cap, however many the uncapped step would take.
    let s = make(&paper(travelled(), 5), page(0, 0, 400_000, 40));
    let vertices: usize = s.outline.rings().map(|r| r.points().len()).sum();
    assert!(!s.outline.is_empty());
    assert!(vertices <= MAX_SAMPLES, "{vertices} vertices past the cap {MAX_SAMPLES}");
}

#[test]
fn the_outline_is_one_polygon_with_one_ring() {
    // However the sheet is drawn, its outline is one polygon with one ring and no holes.
    for s in [
        make(&paper(PaperParams::default(), 1), page(0, 0, 800, 600)),
        make(&paper(travelled(), 2), page(0, 0, 800, 600)),
        make(&paper(travelled(), 3), page(0, 0, 400_000, 40)),
        make(&paper(PaperParams::default(), 4), page(0, 0, 16, 16)),
    ] {
        assert_eq!(s.outline.polygons().len(), 1, "one polygon");
        assert!(s.outline.polygons().iter().all(|p| p.holes().is_empty()), "no holes");
        assert_eq!(s.outline.rings().count(), 1, "one ring");
    }
}

#[test]
fn the_margin_is_a_share_of_the_shorter_side() {
    let margin = |w: i64, h: i64| make(&paper(PaperParams::default(), 1), page(0, 0, w, h)).margin.0;
    let square = margin(300, 300);
    assert!(square > 0, "a valid page has a margin");
    assert_eq!(margin(900, 300), square, "the longer side does not move the margin");
    assert_eq!(margin(300, 900), square, "the longer side does not move the margin");
    assert!(margin(600, 600) > square, "a larger shorter side widens the margin");
    assert!(margin(150, 900) < square, "a smaller shorter side narrows the margin");
    for (w, h) in [(300, 300), (301, 907), (907, 301), (150, 900)] {
        let extra = margin(2 * w, 2 * h) - 2 * margin(w, h);
        assert!((0..=1).contains(&extra), "doubling both sides doubles the margin within one quantum of flooring: {extra}");
    }
}

#[test]
fn drawn_at_age_zero_is_the_parameters_and_never_falls_as_age_rises() {
    let pg = page(0, 0, 400, 300);
    let base = PaperParams { age: 0.0, edge_jaggedness: 0.2, edge_wear: 0.3, tint: 0.4, ..PaperParams::default() };
    let fresh = make(&paper(base.clone(), 1), pg);
    // Age 0 draws the parameters themselves (`1 − (1 − value)` is the identity up to rounding).
    assert!((fresh.drawn.jaggedness - base.edge_jaggedness).abs() < 1e-9, "age 0 draws the parameters");
    assert!((fresh.drawn.wear - base.edge_wear).abs() < 1e-9, "age 0 draws the parameters");
    assert!((fresh.drawn.tint - base.tint).abs() < 1e-9, "age 0 draws the parameters");
    let mut last = fresh.drawn;
    for age in [0.25, 0.5, 0.75, 1.0] {
        let now = make(&paper(PaperParams { age, ..base.clone() }, 1), pg).drawn;
        assert!(now.jaggedness >= last.jaggedness && now.wear >= last.wear && now.tint >= last.tint, "age {age} lowers a drawn parameter");
        assert!((0.0..=1.0).contains(&now.jaggedness) && (0.0..=1.0).contains(&now.wear) && (0.0..=1.0).contains(&now.tint), "drawn stays within 0 to 1");
        last = now;
    }
    assert!(last.jaggedness > fresh.drawn.jaggedness && last.wear > fresh.drawn.wear && last.tint > fresh.drawn.tint, "full age raises every drawn parameter");
    // Raising a parameter itself at the same age never lowers what is drawn either.
    let aged = make(&paper(PaperParams { age: 0.5, ..base.clone() }, 1), pg).drawn;
    let raised = make(&paper(PaperParams { age: 0.5, edge_jaggedness: 0.6, edge_wear: 0.7, tint: 0.9, ..base.clone() }, 1), pg).drawn;
    assert!(raised.jaggedness > aged.jaggedness && raised.wear > aged.wear && raised.tint > aged.tint, "a raised parameter draws higher");
}

#[test]
fn a_page_outside_the_limits_is_refused() {
    // One map unit past the default extent at the far corner, with a shorter side of
    // 100 mu: refused for the limits, not for its size.
    struct CountJobs(AtomicUsize);
    impl Parallel for CountJobs {
        fn for_each_index(&self, n: usize, job: &(dyn Fn(usize) + Sync)) {
            for i in 0..n {
                self.0.fetch_add(1, Ordering::Relaxed);
                job(i);
            }
        }
    }
    let parallel = CountJobs(AtomicUsize::new(0));
    let result = sheet(&paper(travelled(), 1), page(0, 0, 1_000_001, 100), &Limits::default(), &parallel);
    assert!(result.is_err());
    assert!(matches!(result, Err(PaperError::Geom(GeomError::OutsideExtent(_)))), "{result:?}");
    assert_eq!(parallel.0.load(Ordering::Relaxed), 0, "an invalid page must be refused before edge jobs run");
}

#[test]
fn an_invalid_surface_is_refused() {
    let mut p = paper(travelled(), 1);
    p.surface = Some(RollSurface {
        turns: 2.0,
        looseness: 0.5,
        taper: 0.0,
        skew: 0.0,
        waviness: 0.0,
        edges: RollEdges { top: true, ..RollEdges::default() },
        corner_curl: 0.0,
        end_flare: [0.0, 0.0],
        seed: Seed(1),
        whole_map: false,
    });
    assert!(sheet(&p, page(0, 0, 800, 600), &Limits::default(), &InOrder).is_err(), "a roll past its turns is refused");
}

#[test]
fn the_same_aspect_at_another_size_scales_with_the_page() {
    // One unit is a thousandth of the shorter side, so doubling the page at the same
    // aspect doubles the sheet: the larger outline is the smaller one at twice the
    // size, up to grid rounding (3 quanta: the small outline's rounding doubled, plus
    // the large one's).
    let small = make(&paper(travelled(), 5), page(0, 0, 500, 400));
    let big = make(&paper(travelled(), 5), page(0, 0, 1000, 800));
    assert_eq!(big.colour, small.colour, "the tint does not depend on the size");
    assert_eq!(big.drawn, small.drawn, "the drawn parameters do not depend on the size");
    let ratio = area(&big.outline) / area(&small.outline);
    assert!(ratio > 3.9 && ratio < 4.1, "the area scales with the page: {ratio}");
    let (s_bounds, b_bounds) = (small.outline.bounds().unwrap(), big.outline.bounds().unwrap());
    let (sw, sh) = (s_bounds.max().x - s_bounds.min().x, s_bounds.max().y - s_bounds.min().y);
    let (bw, bh) = (b_bounds.max().x - b_bounds.min().x, b_bounds.max().y - b_bounds.min().y);
    assert!((bw - 2 * sw).abs() <= 4 && (bh - 2 * sh).abs() <= 4, "the bounds scale with the page");
    let scaled: Vec<GridPoint> = small.outline.rings().next().unwrap().points().iter().map(|p| GridPoint::new(p.x * 2, p.y * 2)).collect();
    let scaled = MultiPolygon::from_loops(&[scaled], &Limits::default(), &BooleanBudget::default()).unwrap();
    assert_inside(&scaled, &big.outline, 3.0, "the smaller sheet scaled up");
    assert_inside(&big.outline, &scaled, 3.0, "the larger sheet scaled down");
}

#[test]
fn changing_preset_or_id_changes_nothing() {
    // The sheet's preset and id are not read: varying either gives an equal sheet.
    let pg = page(0, 0, 800, 600);
    let expected = make(&paper(travelled(), 7), pg);
    let mut other_preset = paper(travelled(), 7);
    other_preset.preset = PackItemRef { pack: RefId::new("other").unwrap(), id: RefId::new("other-sheet").unwrap() };
    let mut renamed = paper(travelled(), 7);
    renamed.id = ObjectId::from_raw(99).unwrap();
    for variant in [&other_preset, &renamed] {
        assert_eq!(make(variant, pg), expected, "an unread field changes nothing");
    }
}

/// A caller admits a sheet's memory by `sheet_points` before it is made (#780): no part of a sheet
/// comes to more, on a page of any shape, and a paper that asks for less is admitted for less.
#[test]
fn a_sheet_has_no_more_points_than_its_paper_asks_for() {
    let full = PaperParams {
        age: 1.0,
        edge_jaggedness: 1.0,
        edge_wear: 1.0,
        tint: 0.5,
        stains: 1.0,
        foxing: 1.0,
        burn: 1.0,
        folds: Folds { cols: 16, rows: 16 },
        grain: 1.0,
    };
    let bare = PaperParams {
        age: 0.0,
        edge_jaggedness: 0.0,
        edge_wear: 0.0,
        tint: 0.0,
        stains: 0.0,
        foxing: 0.0,
        burn: 0.0,
        folds: Folds { cols: 0, rows: 0 },
        grain: 0.0,
    };
    let none = bare.clone();
    let papers = [
        ("bare", bare.clone()),
        ("aged", PaperParams { age: 1.0, ..none.clone() }),
        ("torn", PaperParams { edge_jaggedness: 1.0, edge_wear: 1.0, ..none.clone() }),
        ("stained", PaperParams { stains: 1.0, ..none.clone() }),
        ("foxed", PaperParams { foxing: 1.0, ..none.clone() }),
        ("burnt", PaperParams { burn: 1.0, ..none.clone() }),
        ("folded", PaperParams { folds: Folds { cols: 2, rows: 1 }, ..none.clone() }),
        ("grained", PaperParams { grain: 1.0, ..none }),
        ("full", full.clone()),
    ];
    let points = |region: &MultiPolygon| region.rings().map(|r| r.points().len() as u64).sum::<u64>();
    for (w, h) in [(1000, 1000), (4096, 512)] {
        for (name, params) in &papers {
            // Today's recipe, with every mark (`paper` makes one before the mottle).
            let today = |params: &PaperParams| PaperSheet { recipe_version: RECIPE.version, ..paper(params.clone(), 11) };
            let (p, pg) = (today(params), page(0, 0, w, h));
            let made = make(&p, pg);
            let marks = made.marks.iter().chain(made.grain.iter().flat_map(|t| &t.marks));
            let real = points(&made.outline) + marks.map(|m| points(&m.region)).sum::<u64>();
            assert!(real <= sheet_points(&p, pg), "{name}, {w} by {h}: {real} points, more than {}", sheet_points(&p, pg));
            let most = sheet_points(&today(&full), pg);
            assert!(*name == "full" || 2 * sheet_points(&p, pg) < most, "{name} is admitted for less than everything");
        }
    }
}

/// Recipe 10: age darkens a sheet and tears no edge of its own; before it, it tore every edge.
#[test]
fn an_old_sheet_whose_edge_is_not_torn_is_the_whole_page() {
    for (pg, seed) in [(page(-300, 20, 1600, 900), 3), (page(0, 0, 400, 1100), 12)] {
        let whole = MultiPolygon::from_loops(
            &[[pg.min(), GridPoint::new(pg.max().x, pg.min().y), pg.max(), GridPoint::new(pg.min().x, pg.max().y)]],
            &Limits::default(),
            &BooleanBudget::default(),
        )
        .unwrap();
        let sheet = |recipe: u32, params: PaperParams| make(&PaperSheet { recipe_version: recipe, ..paper(params, seed) }, pg);
        let old = |age: f64| PaperParams { age, tint: 0.4, ..PaperParams::default() };
        for age in [0.0, 0.3, 1.0] {
            let made = sheet(STRAIGHT_FROM, old(age));
            assert_eq!(made.outline, whole, "age {age}");
            assert_eq!(made.colour, sheet(STRAIGHT_FROM - 1, old(age)).colour, "it is as dark as before");
            // Its darkened border reaches every corner of the page.
            for corner in whole.rings().flat_map(|r| r.points()) {
                let nearest = |r: &MultiPolygon| r.rings().flat_map(|r| r.points()).map(|p| (p.x - corner.x).abs() + (p.y - corner.y).abs()).min();
                assert!(age == 0.0 || made.marks.iter().filter(|m| nearest(&m.region) == Some(0)).count() >= 3, "age {age} at {corner:?}");
            }
        }
        let torn = sheet(STRAIGHT_FROM - 1, old(1.0)).outline;
        assert!(outside(&whole, &torn) > 0.01 * area(&whole), "an older recipe's keeps its torn edge");
        for (name, given) in
            [("jaggedness", PaperParams { edge_jaggedness: 0.3, ..PaperParams::default() }), ("wear", PaperParams { edge_wear: 0.3, ..PaperParams::default() })]
        {
            let lost = |age: f64| outside(&whole, &sheet(STRAIGHT_FROM, PaperParams { age, ..given.clone() }).outline);
            assert!(lost(0.0) > 0.0 && lost(1.0) > 1.5 * lost(0.0), "age tears an edge further that {name} has torn");
        }
        // No jump from a straight edge to a hardly torn one, and a torn one is as it was.
        let hardly = PaperParams { edge_jaggedness: 0.01, ..old(1.0) };
        assert!(outside(&whole, &sheet(STRAIGHT_FROM, hardly).outline) < 0.2 * outside(&whole, &torn));
        assert_eq!(sheet(STRAIGHT_FROM, travelled()).outline, sheet(STRAIGHT_FROM - 1, travelled()).outline);
    }
}
