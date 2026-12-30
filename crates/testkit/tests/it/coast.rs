//! Coast treatments (HP-02, R5 CO1b) on what the other crates make of them: the shallows drawn by
//! the CPU reference meet without a seam, and ripples keep their distance on generated coasts
//! under the torture subset's strokes.

use std::sync::Arc;

use fantasymapcraft_base::{Limits, Mu, Seed};
use fantasymapcraft_derive::pack::Colour;
use fantasymapcraft_derive::{Backend, CancelToken, CoastPaints, DisplayList, Item, Lod, NoProgress, Output, Paint, PathStyle, Target, ViewId, coast_items};
use fantasymapcraft_doc::Bookkeeping;
use fantasymapcraft_geom::{BooleanBudget, GridPoint, GridRect, MultiPolygon, Ring};
use fantasymapcraft_region::edge::Lod as EdgeLod;
use fantasymapcraft_region::{CoastTreatment, Pen, Ripples, Shallows, TreatmentBudget, treat};
use fantasymapcraft_render::CpuBackend;
use fantasymapcraft_testkit::conformance::corpus::{Gesture, HandKnobs};
use fantasymapcraft_testkit::conformance::stack::{Env, Stack, append};
use fantasymapcraft_testkit::land::{self, Fixture, Kind, LARGE, LandParams, Place};

const Q: i64 = 1024;

fn loops(points: &[(f64, f64)]) -> Vec<GridPoint> {
    points.iter().map(|&(x, y)| GridPoint::new((x * Q as f64).round() as i64, (y * Q as f64).round() as i64)).collect()
}

/// A wobbly disc of `n` vertices, in map units.
fn disc(cx: f64, cy: f64, r: f64, n: usize) -> Vec<(f64, f64)> {
    (0..n)
        .map(|i| {
            let (s, c) = fantasymapcraft_base::canon::canon_sin_cos(i as f64 / n as f64);
            let rr = r * (1.0 + 0.12 * ((i * 7 % 5) as f64 / 5.0 - 0.4));
            (cx + rr * c, cy + rr * s)
        })
        .collect()
}

/// How many of `areas` hold each pixel centre of a `w`×`h` raster of `view` (row-major), by
/// even–odd scanlines.
fn coverage(areas: &[&MultiPolygon], view: GridRect, w: u32, h: u32) -> Vec<usize> {
    let (sx, sy) = ((view.max().x - view.min().x) as f64 / f64::from(w), (view.max().y - view.min().y) as f64 / f64::from(h));
    let mut out = vec![0; (w * h) as usize];
    for area in areas {
        let edges: Vec<(GridPoint, GridPoint)> = area.rings().flat_map(Ring::edges).collect();
        for row in 0..h {
            let y = view.min().y as f64 + (f64::from(row) + 0.5) * sy;
            let mut xs: Vec<f64> = edges
                .iter()
                .filter(|(a, b)| (a.y as f64 <= y) != (b.y as f64 <= y))
                .map(|(a, b)| a.x as f64 + (y - a.y as f64) / (b.y - a.y) as f64 * (b.x - a.x) as f64)
                .collect();
            xs.sort_by(f64::total_cmp);
            for pair in xs.as_chunks::<2>().0 {
                for col in 0..w {
                    let x = view.min().x as f64 + (f64::from(col) + 0.5) * sx;
                    if pair[0] <= x && x < pair[1] {
                        out[(row * w + col) as usize] += 1;
                    }
                }
            }
        }
    }
    out
}

/// HP-02 test 4: the shallows drawn by the CPU reference, at four times the scale they are drawn
/// at on a map, show each band at its own darkness and no line where two meet: a pixel inside a
/// band reads as its band, and a pixel on a boundary reads between the two bands it lies across,
/// never lighter than both (a gap) or darker than both (an overlap). Two islands close enough for
/// their bands to merge, with a bay.
#[test]
fn the_shallow_bands_meet_without_a_seam() {
    let limits = Limits::default();
    let mut a = disc(20.0, 20.0, 11.0, 40);
    a.truncate(36);
    let land = MultiPolygon::from_loops(&[loops(&a), loops(&disc(43.0, 22.0, 8.0, 32))], &limits, &BooleanBudget::default()).unwrap();
    let t = CoastTreatment::new(Mu(0.4), None, Some(Shallows::new(Mu(8.0), 4, 0.8).unwrap()), None, Seed(3)).unwrap();
    let (w, h) = (512u32, 336u32);
    let view = GridRect::new(GridPoint::new(-2 * Q, -2 * Q), GridPoint::new(62 * Q, 40 * Q));
    let px = (view.max().x - view.min().x) as f64 / Q as f64 / f64::from(w);
    let treated = treat(&land, &t, EdgeLod { mu_per_px: px * 4.0 }, &limits, &TreatmentBudget::default()).unwrap();
    assert_eq!(treated.shallows.len(), 4);
    let black = Colour([0, 0, 0, 255]);
    let white = Colour([255, 255, 255, 255]);
    let paper = MultiPolygon::from_loops(
        &[vec![GridPoint::new(view.min().x, view.min().y), GridPoint::new(view.min().x, view.max().y), view.max(), GridPoint::new(view.max().x, view.min().y)]],
        &limits,
        &BooleanBudget::default(),
    )
    .unwrap();
    let mut items = vec![Item::Path { geom: Arc::new(paper), style: PathStyle::Fill, paint: Paint::Solid(white) }];
    items.extend(coast_items(&treated, &CoastPaints { ink: black, shallows: black }));
    let list = DisplayList::new(items, Default::default(), ViewId(1), Lod::FULL).unwrap();
    let Output::Pixels(p) = CpuBackend.render(&list, Target::raster(view, w, h).unwrap(), &CancelToken::new(), &NoProgress).unwrap() else {
        panic!("not pixels")
    };
    // What c covering areas (the c outermost) read as, from the alphas actually painted.
    let mut expected = vec![0.0];
    let mut left = 1.0;
    for band in &treated.shallows {
        left *= 1.0 - (band.alpha * 255.0).round() / 255.0;
        expected.push(1.0 - left);
    }
    let areas: Vec<&MultiPolygon> = treated.shallows.iter().map(|b| &*b.area).collect();
    let cover = coverage(&areas, view, w, h);
    let slack = 3.0 / 255.0;
    let (mut inside, mut across) = (0, 0);
    for row in 1..h - 1 {
        for col in 1..w - 1 {
            let dark = 1.0 - f64::from(p.rgba()[((row * w + col) * 4) as usize]) / 255.0;
            let around: Vec<usize> = (row - 1..=row + 1).flat_map(|r| (col - 1..=col + 1).map(move |c| (r * w + c) as usize)).map(|i| cover[i]).collect();
            let (lo, hi) = (around.iter().min().copied().unwrap_or(0), around.iter().max().copied().unwrap_or(0));
            let (want_lo, want_hi) = (expected[lo], expected[hi]);
            assert!(
                dark >= want_lo - slack && dark <= want_hi + slack,
                "pixel ({col}, {row}) reads {dark:.3}, outside the bands it lies across ({want_lo:.3} to {want_hi:.3})"
            );
            if lo == hi { inside += 1 } else { across += 1 }
        }
    }
    // Every band shows, and its boundaries were crossed.
    for c in 0..=4 {
        assert!(cover.iter().filter(|&&k| k == c).count() > 200, "band {c} barely shows");
    }
    assert!(inside > 0 && across > 2000, "{inside} pixels inside bands, {across} across their boundaries");
}

/// The distance from `p` to the nearest edge of `edges`, in quanta.
fn distance(edges: &[(GridPoint, GridPoint)], p: GridPoint) -> f64 {
    edges
        .iter()
        .map(|(a, b)| {
            let (ex, ey, px, py) = ((b.x - a.x) as f64, (b.y - a.y) as f64, (p.x - a.x) as f64, (p.y - a.y) as f64);
            let len = ex * ex + ey * ey;
            let t = if len > 0.0 { ((px * ex + py * ey) / len).clamp(0.0, 1.0) } else { 0.0 };
            let (dx, dy) = (px - t * ex, py - t * ey);
            (dx * dx + dy * dy).sqrt()
        })
        .fold(f64::INFINITY, f64::min)
}

/// Whether `p` lies inside the rings `edges` bound (even–odd).
fn inside(edges: &[(GridPoint, GridPoint)], p: GridPoint) -> bool {
    let (x, y) = (p.x as f64, p.y as f64);
    edges.iter().filter(|(a, b)| (a.y as f64 <= y) != (b.y as f64 <= y) && x < a.x as f64 + (y - a.y as f64) / (b.y - a.y) as f64 * (b.x - a.x) as f64).count()
        % 2
        == 1
}

/// HP-02 test 1 on generated land: the large World fixture's first tile (coarse, so it runs in
/// debug) under the torture subset's strokes. After each stroke, every ripple's line lies at its
/// distance from the coast within the smoothing and tolerance, and no ripple's ink enters land.
/// It found `geom::grow`'s notches at nearly straight concave corners (#481, closed in `geom` since).
#[test]
fn ripples_keep_their_distance_on_a_generated_coast_under_the_torture_strokes() {
    let limits = Limits::default();
    let fixture = Fixture { tile: LandParams { detail: 3, ..LARGE.tile }, ..LARGE };
    let world = fixture.world(1, &limits).unwrap();
    let painted = world.painted(&mut Bookkeeping::default(), &limits, Mu(0.5)).unwrap();
    let mut stack = Stack { base: None, entries: painted.entries, outline: painted.outline, styles: Default::default() };
    let pack = fantasymapcraft_testkit::determinism::pack().unwrap();
    let recipe = pack.brush("land-rough").unwrap().clone();
    let hand = HandKnobs::defaults(&recipe);
    let mut env = Env { recipe: &recipe, zoom: 1.0, hand: &hand, limits, next: 0 };
    let corpus: Vec<Gesture> = land::corpus_gestures(&fantasymapcraft_testkit::conformance::recipes(&pack).unwrap()).unwrap();
    let strokes = land::torture(&world, Place::Window, &corpus, 40, 0xC01B);
    let pen = Pen::new(Mu(0.4), 0.45, Mu(0.35), 0.2).unwrap();
    let t = CoastTreatment::new(Mu(0.8), Some(Ripples::new(3, Mu(2.6), Mu(2.6), 1.3, 0.5, pen).unwrap()), None, None, Seed(11)).unwrap();
    let mut checked = 0;
    for s in strokes.iter().filter(|s| !matches!(s.kind, Kind::Repeat | Kind::Contained)).take(12) {
        append(&mut stack, std::slice::from_ref(&s.gesture), &mut env).unwrap();
        let land = stack.outline.to_region();
        let coast: Vec<(GridPoint, GridPoint)> = land.rings().flat_map(Ring::edges).collect();
        let out = treat(&land, &t, EdgeLod::FULL, &limits, &TreatmentBudget::default()).unwrap();
        assert_eq!(out.ripples.len(), 3);
        for line in &out.ripples {
            let slack = t.smoothing() + fantasymapcraft_region::treatment::LINE_TOLERANCE_MU * Q as f64 + 8.0;
            for p in line.spine.rings().flat_map(|r| r.points()).step_by(5) {
                let d = distance(&coast, *p);
                assert!(
                    (line.distance - slack..=line.distance + slack).contains(&d),
                    "a {:?} stroke: the line at {} has a vertex, {p:?}, {d} from the coast",
                    s.kind,
                    line.distance
                );
                checked += 1;
            }
            for p in line.ink.rings().flat_map(|r| r.points()).step_by(7) {
                assert!(!inside(&coast, *p), "a {:?} stroke: the ink of the line at {} enters land at {p:?}", s.kind, line.distance);
            }
        }
    }
    assert!(checked > 1000, "only {checked} vertices checked");
}

/// D189 (N129): an ordinary generated World map's coast under World Parchment's coast treatment
/// draws at full detail with no coarsening (`coarsened == 0`) and no coarsening notice when built
/// into an export display list.
#[test]
fn an_ordinary_generated_world_draws_world_parchment_ripples_without_coarsening() {
    use fantasymapcraft_base::MapId;
    use fantasymapcraft_brush_model::{BrushId, BrushRef, Entry, Mode, Outline, Painted, PolygonEntry};
    use fantasymapcraft_derive::pack::{PackLimits, read_look};
    use fantasymapcraft_derive::{Budget, Fonts, InOrder, Notice, Partition, View, Work, build_display_list, coast_treatment};
    use fantasymapcraft_doc::{CoreKind, Map, MapKind, MapMeta, ObjectContent, PaintedKind, Payload};
    use fantasymapcraft_worldgen::generate_land;

    let limits = Limits::default();
    let look = read_look(include_bytes!("../../../../packs/world-parchment/looks/parchment.toml"), &PackLimits::default()).unwrap();
    let style = look.styles.values().find_map(|s| s.coast).expect("World Parchment coast table");
    let treatment = coast_treatment(&style, Seed(7)).unwrap();
    let params = LandParams::default();

    for seed in 1..=5u64 {
        let land = generate_land(&params, Seed(seed), &limits, &InOrder).unwrap().land;
        let out = treat(&land, &treatment, EdgeLod::FULL, &limits, &TreatmentBudget::default()).unwrap();
        assert_eq!(out.ripples.len(), 3, "seed {seed}: three World Parchment ripples");
        assert_eq!(out.coarsened, 0, "seed {seed}: ordinary generated World coast was coarsened ({})", out.coarsened);
    }

    // Export display list of a default generated World under World Parchment: no coarsening notice.
    let land = generate_land(&params, Seed(1), &limits, &InOrder).unwrap().land;
    let mut bk = Bookkeeping::default();
    let extent = GridRect::new(GridPoint::new(0, 0), GridPoint::new(1000 * Q, 700 * Q));
    let meta = MapMeta {
        id: MapId::from_bytes([0x29; 16]),
        kind: MapKind::World,
        title: "World".into(),
        extent,
        seed: Seed(7),
        grid: None,
        min_feature_mu: 0.5,
        limits,
    };
    let map = Map::new(meta, &mut bk).unwrap();
    let id = bk.ids.allocate().unwrap();
    let brush = BrushRef { id: BrushId::new("land.fill").unwrap(), version: 1 };
    let entry = Entry::polygon(PolygonEntry { id, brush, seed: Seed(1), mode: Mode::Add, body: land.clone(), tips: None }).unwrap();
    let outline = fantasymapcraft_region::stack_apply(&Outline::empty(), &land, Mode::Add, id, &limits, &fantasymapcraft_region::RegionBudget::default())
        .unwrap()
        .outline;
    let painted = Painted { base: None, entries: vec![entry], outline };
    let content = ObjectContent::new("Land", Payload::Painted { kind: PaintedKind::Region, painted });
    let (map, _) = map.with_new_object(CoreKind::WorldLand, None, content, &mut bk).unwrap();
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let view = View { id: ViewId(1), map: &map, packs: &[], fonts: Fonts::none(), workers: &InOrder };
    let built = build_display_list(view, &look, Lod::FULL, extent, &Partition::none(), &mut work).unwrap();
    assert!(
        !built.notices.iter().any(|n| matches!(n, Notice::Simplified { reason, .. } if reason.contains("coarser"))),
        "unexpected coarsening notice on ordinary World map: {:?}",
        built.notices
    );
}
