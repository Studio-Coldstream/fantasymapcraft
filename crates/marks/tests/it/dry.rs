//! Dry marks: contours, fitting, per-tile ink, composition and the swap predicate (P1 PR 4).

use std::collections::{BTreeMap, BTreeSet};

use fantasymapcraft_base::{Explain, Limits, Mu, ObjectId};
use fantasymapcraft_brush::BrushError;
use fantasymapcraft_brush_model::recipe::Compose;
use fantasymapcraft_brush_model::{BrushId, BrushModelError, BrushRef, Knot, Recipe};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GridPoint, GridRect, MultiPolygon, Polygon, Ring, boolean};
use fantasymapcraft_marks::contour::rings;
use fantasymapcraft_marks::{
    DryBudget, DryTile, InkPath, InkShapes, Level, LevelShape, Look, MarkEntry, PageKey, SampleGrid, Sampler, Samples, SwapView, TILE_SIDE, TileKey, TileRange,
    TipZone, bilinear, compose_tile, composition_in, delete_entry, ink_shapes, ink_shapes_in, pages_read, ready, saddle_joins, tiles_reading,
};

use crate::lattice::{ROOMY, all_at_once, sampler};
use crate::{Q, dry, line, solid_rough, spiral, zigzag};

/// Dry with a weaker tooth and no run-dry, so both its levels show. Dry as tabled cannot reach its
/// 0.55 level at ten cells across: the bristles' factor is 0.625 where the band limit removes them
/// and the tooth (strength 0.6) is nearly 0.5, so even at full load the deposit is at most about
/// 0.625 − 0.6 × 0.5 × 0.375 = 0.5125. A mismatch of look and recipe for the look check to tune,
/// not a fault of contouring.
pub fn inky() -> Recipe {
    use fantasymapcraft_brush_model::recipe::{DepositTerm, Length};
    let mut r = dry();
    let d = r.deposit.as_mut().unwrap();
    d.terms = vec![DepositTerm::Tooth { strength: 0.2, scale: Length::Px(3.0) }, DepositTerm::Bristles { count: 12, wander: 0.3 }];
    d.levels = vec![
        fantasymapcraft_brush_model::recipe::Level { threshold: 0.25, tone: 0.35 },
        fantasymapcraft_brush_model::recipe::Level { threshold: 0.45, tone: 0.7 },
    ];
    r
}

fn budget(recipe: &Recipe) -> DryBudget {
    DryBudget::of(&recipe.budget)
}

fn limits() -> Limits {
    Limits::default()
}

fn all_tiles(s: &Sampler) -> BTreeSet<TileKey> {
    tiles_reading(s.store().pages().map(|(k, _)| k), s.look().pitch())
}

/// The shapes without their statistics.
fn geometry(ink: &InkShapes) -> (MultiPolygon, Vec<MultiPolygon>) {
    (ink.silhouette.clone(), ink.levels.iter().map(|l| l.shape.clone()).collect())
}

fn union_all<'a>(parts: impl IntoIterator<Item = &'a MultiPolygon>) -> MultiPolygon {
    parts.into_iter().fold(MultiPolygon::empty(), |acc, p| boolean(&acc, p, BoolOp::Union, &limits(), &BooleanBudget::default()).unwrap())
}

fn difference(a: &MultiPolygon, b: &MultiPolygon) -> MultiPolygon {
    boolean(a, b, BoolOp::Difference, &limits(), &BooleanBudget::default()).unwrap()
}

/// Sizes of consecutive pushes adding up to `n`, from a seeded generator.
fn splits(n: usize, seed: u64) -> Vec<usize> {
    let (mut state, mut left, mut out) = (seed, n, Vec::new());
    while left > 0 {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let take = (((state >> 33) % 4) as usize + 1).min(left);
        out.push(take);
        left -= take;
    }
    out
}

/// Recomputes the tiles that read a dirty page into `tiles`.
fn dry_dirty(s: &mut Sampler, tiles: &mut BTreeMap<TileKey, InkShapes>, recipe: &Recipe) {
    let dirty = s.store_mut().drain_dirty();
    for tile in tiles_reading(dirty, s.look().pitch()) {
        tiles.insert(tile, ink_shapes(s.store(), s.look(), tile, &limits(), &budget(recipe)).unwrap());
    }
}

fn fresh(s: &Sampler, recipe: &Recipe) -> BTreeMap<TileKey, InkShapes> {
    all_tiles(s).into_iter().map(|t| (t, ink_shapes(s.store(), s.look(), t, &limits(), &budget(recipe)).unwrap())).collect()
}

fn same(a: &BTreeMap<TileKey, InkShapes>, b: &BTreeMap<TileKey, InkShapes>) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|((ka, va), (kb, vb))| ka == kb && geometry(va) == geometry(vb))
}

#[test]
fn tiles_recomputed_for_dirty_pages_equal_tiles_computed_afresh() {
    for recipe in [solid_rough(), dry(), inky()] {
        let knots = zigzag(12);
        let whole = all_at_once(&recipe, 1.0, &knots, None).1;
        for seed in 1..3 {
            let mut s = sampler(&recipe, 1.0, ROOMY);
            let mut tiles = BTreeMap::new();
            let mut fed = 0;
            for n in splits(knots.len(), seed) {
                let later = &knots[fed + n..];
                s.push(&knots[fed..fed + n], &later[..later.len().min(2)], None).unwrap();
                fed += n;
                dry_dirty(&mut s, &mut tiles, &recipe);
                assert!(same(&tiles, &fresh(&s, &recipe)), "{}: after {fed} knots, seed {seed}", recipe.name);
            }
            s.finish(None).unwrap();
            dry_dirty(&mut s, &mut tiles, &recipe);
            assert!(same(&tiles, &fresh(&whole, &recipe)), "{}: at the end, seed {seed}", recipe.name);
        }
    }
}

#[test]
fn tile_shapes_join_into_the_one_rectangle_result() {
    for (recipe, knots) in [(solid_rough(), zigzag(40)), (inky(), zigzag(40)), (inky(), spiral(40, 2.2, 150.0 * Q as f64))] {
        let s = all_at_once(&recipe, 1.0, &knots, None).1;
        let tiles = fresh(&s, &recipe);
        assert!(tiles.len() >= 4, "the stroke should cross tile lines");
        let range = TileRange::around(tiles.keys().copied()).unwrap();
        let one = ink_shapes_in(s.store(), s.look(), range, &limits(), &budget(&recipe)).unwrap();
        assert_eq!(union_all(tiles.values().map(|t| &t.silhouette)), one.silhouette, "{}: silhouette", recipe.name);
        for (i, level) in one.levels.iter().enumerate() {
            assert!(!level.shape.is_empty());
            assert_eq!(union_all(tiles.values().map(|t| &t.levels[i].shape)), level.shape, "{}: level {i}", recipe.name);
        }
        // Each tile's shapes lie in the tile.
        for (key, t) in &tiles {
            let rect = key.rect().unwrap();
            for ring in t.levels.iter().flat_map(|l| l.shape.rings()).chain(t.silhouette.rings()) {
                assert!(ring.points().iter().all(|p| rect.contains(*p)));
            }
        }
    }
}

/// `tiles_reading` and `pages_read` are two directions of one relation, at every pitch: a tile
/// reads exactly the pages in its `pages_read` rectangle, so a page is read by a tile exactly when
/// the tile is among the page's `tiles_reading` — and, over a range of tiles, every page in the
/// range's rectangle is read by some tile of the range, no page just outside it is, and every
/// tile of the range reads only pages inside it. (Recomputing dirty tiles by `tiles_reading`
/// alone would agree with a fresh drying by every tile either way if a tile were missed here.)
#[test]
fn tiles_reading_and_pages_read_are_inverses_over_varied_pitches() {
    let pitches = [1_u32, 2, 3, 7, 64, 100, 999, 4096, 65_536, 262_144, 300_000, 1 << 20];
    let around = |lo: i32, hi: i32| -> Vec<i32> {
        let mid = lo + (hi - lo) / 2;
        vec![lo - 2, lo - 1, lo, lo + 1, mid - 1, mid, mid + 1, hi - 1, hi, hi + 1, hi + 2]
    };
    let in_rect = |p: PageKey, lo: PageKey, hi: PageKey| lo.x <= p.x && p.x <= hi.x && lo.y <= p.y && p.y <= hi.y;
    let in_range = |t: TileKey, range: TileRange| range.min.x <= t.x && t.x <= range.max.x && range.min.y <= t.y && t.y <= range.max.y;
    let tiles: Vec<TileKey> = (-3..=3).flat_map(|y| (-3..=3).map(move |x| TileKey { y, x })).collect();
    for pitch in pitches {
        // Group the same assertions by page; retain only one large tile set at a time.
        let mut tile_checks = BTreeMap::<PageKey, Vec<_>>::new();
        let mut range_checks = BTreeMap::<PageKey, Vec<_>>::new();
        for &tile in &tiles {
            let (lo, hi) = pages_read(TileRange::one(tile), pitch).unwrap_or_else(|| panic!("pitch {pitch}, tile {tile:?}: no page rectangle"));
            assert!(lo.x <= hi.x && lo.y <= hi.y, "pitch {pitch}, tile {tile:?}: pages {lo:?}..{hi:?} are crossed");
            for &py in &around(lo.y, hi.y) {
                for &px in &around(lo.x, hi.x) {
                    let page = PageKey { y: py, x: px };
                    tile_checks.entry(page).or_default().push((tile, lo, hi));
                }
            }
        }
        for range in [
            TileRange { min: TileKey { y: 0, x: 0 }, max: TileKey { y: 0, x: 0 } },
            TileRange { min: TileKey { y: -2, x: -1 }, max: TileKey { y: 1, x: 2 } },
            TileRange { min: TileKey { y: 3, x: -3 }, max: TileKey { y: 3, x: 2 } },
        ] {
            let (lo, hi) = pages_read(range, pitch).unwrap_or_else(|| panic!("pitch {pitch}, range {range:?}: no page rectangle"));
            // Each tile of the range reads only pages inside this rectangle.
            for tile in range.tiles() {
                let (one_lo, one_hi) = pages_read(TileRange::one(tile), pitch).unwrap();
                assert!(
                    in_rect(one_lo, lo, hi) && in_rect(one_hi, lo, hi),
                    "pitch {pitch}: tile {tile:?} reads {one_lo:?}..{one_hi:?}, outside {lo:?}..{hi:?}"
                );
            }
            // Pages sampled inside the rectangle (corners, edge midpoints, centre) are read by
            // some tile of the range; pages one step outside an edge (or a corner) by none of it.
            let inside: Vec<PageKey> = [
                (lo.x, lo.y),
                (hi.x, lo.y),
                (lo.x, hi.y),
                (hi.x, hi.y),
                ((lo.x + hi.x) / 2, lo.y),
                ((lo.x + hi.x) / 2, hi.y),
                (lo.x, (lo.y + hi.y) / 2),
                (hi.x, (lo.y + hi.y) / 2),
                ((lo.x + hi.x) / 2, (lo.y + hi.y) / 2),
            ]
            .into_iter()
            .map(|(x, y)| PageKey { y, x })
            .collect();
            for page in inside {
                range_checks.entry(page).or_default().push((range, lo, hi, true));
            }
            let midx = (lo.x + hi.x) / 2;
            let midy = (lo.y + hi.y) / 2;
            for page in [
                PageKey { y: lo.y, x: lo.x - 1 },
                PageKey { y: midy, x: lo.x - 1 },
                PageKey { y: hi.y, x: hi.x + 1 },
                PageKey { y: lo.y - 1, x: midx },
                PageKey { y: hi.y + 1, x: midx },
                PageKey { y: lo.y - 1, x: lo.x - 1 },
                PageKey { y: hi.y + 1, x: hi.x + 1 },
            ] {
                range_checks.entry(page).or_default().push((range, lo, hi, false));
            }
        }
        let pages: BTreeSet<_> = tile_checks.keys().chain(range_checks.keys()).copied().collect();
        for page in pages {
            let reading = tiles_reading([page], pitch);
            for &(tile, lo, hi) in tile_checks.get(&page).into_iter().flatten() {
                assert_eq!(reading.contains(&tile), in_rect(page, lo, hi), "pitch {pitch}: tile {tile:?} and page {page:?} (its pages {lo:?}..{hi:?})");
            }
            for &(range, lo, hi, inside) in range_checks.get(&page).into_iter().flatten() {
                assert_eq!(
                    reading.iter().any(|t| in_range(*t, range)),
                    inside,
                    "pitch {pitch}: page {page:?}, rectangle {lo:?}..{hi:?}, range {range:?}, inside {inside}"
                );
            }
        }
    }
}

/// A grid with the cell `(0, 0)` given and every other point empty.
fn one_cell(tl: f32, tr: f32, bl: f32, br: f32) -> SampleGrid {
    let mut g = SampleGrid::new();
    for (i, j, v) in [(0, 0, tl), (1, 0, tr), (0, 1, bl), (1, 1, br)] {
        g.set(i, j, v);
    }
    g
}

const ORIGIN: TileRange = TileRange { min: TileKey { y: 0, x: 0 }, max: TileKey { y: 0, x: 0 } };

#[test]
fn saddles_follow_the_sign_at_the_saddle_point() {
    let h = 1000u32;
    // (top-left, top-right, bottom-left, bottom-right, level, joined): above, below and at the
    // saddle value, on both diagonals, strict and not.
    let cases = [
        (1.0, 0.2, 0.2, 1.0, Level::at_least(0.5), true),
        (0.8, 0.0, 0.0, 0.8, Level::at_least(0.5), false),
        (1.0, 0.0, 0.0, 1.0, Level::at_least(0.5), true),
        (1.0, 0.0, 0.0, 1.0, Level { value: 0.5, strict: true }, false),
        (0.2, 1.0, 1.0, 0.2, Level::at_least(0.5), true),
        (0.0, 0.8, 0.8, 0.0, Level::at_least(0.5), false),
        (0.0, 1.0, 1.0, 0.0, Level::at_least(0.5), true),
    ];
    for (tl, tr, bl, br, level, joined) in cases {
        let at_saddle = {
            let (a, b, c, d) = (f64::from(tl), f64::from(tr), f64::from(bl), f64::from(br));
            let (fx, fy) = ((a - c) / (a - b - c + d), (a - b) / (a - b - c + d));
            bilinear(tl, tr, bl, br, fx, fy)
        };
        assert_eq!(saddle_joins(tl, tr, bl, br, level), joined, "{tl} {tr} {bl} {br}: saddle value {at_saddle}");
        assert_eq!(level.inside(at_saddle as f32), joined, "the rule is the level's test of the saddle value");
        // The cell's corners are the only samples, so a joined saddle is one ring and a separated
        // one two.
        let found = rings(&one_cell(tl, tr, bl, br), h, ORIGIN, level, u64::MAX).unwrap();
        assert_eq!(found.len(), if joined { 1 } else { 2 }, "{tl} {tr} {bl} {br}");
    }
}

#[test]
fn contour_vertices_lie_on_the_bilinear_surface_at_their_level() {
    for (recipe, knots) in [(solid_rough(), zigzag(10)), (inky(), spiral(30, 2.2, 40.0 * Q as f64))] {
        let s = all_at_once(&recipe, 1.0, &knots, None).1;
        let h = f64::from(s.look().pitch());
        let range = TileRange::around(all_tiles(&s)).unwrap();
        let levels = [Level::SILHOUETTE].into_iter().chain(s.look().levels().into_iter().filter(|_| s.look().has_deposit()).map(|(t, _)| Level::at_least(t)));
        let mut checked = 0;
        for level in levels {
            for ring in rings(s.store(), s.look().pitch(), range, level, u64::MAX).unwrap() {
                for p in ring {
                    let (fx, fy) = (p[0] / h, p[1] / h);
                    let (i, j) = (fx.floor() as i64, fy.floor() as i64);
                    let (on_x, on_y) = (fx == fx.floor(), fy == fy.floor());
                    // A crossing lies on one cell edge; along it the surface is linear.
                    let f = match (on_x, on_y) {
                        (true, false) => {
                            let (a, b) = (s.store().get(i, j), s.store().get(i, j + 1));
                            bilinear(a, a, b, b, 0.0, fy - j as f64)
                        }
                        (false, true) => {
                            let (a, b) = (s.store().get(i, j), s.store().get(i + 1, j));
                            bilinear(a, b, a, b, fx - i as f64, 0.0)
                        }
                        _ => continue,
                    };
                    assert!((f - f64::from(level.value)).abs() < 1e-6, "{}: f = {f} at a vertex of level {}", recipe.name, level.value);
                    checked += 1;
                }
            }
        }
        assert!(checked > 100);
    }
}

fn seg_dist(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len2 = dx * dx + dy * dy;
    let t = if len2 > 0.0 { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / len2).clamp(0.0, 1.0) } else { 0.0 };
    let (ex, ey) = (p[0] - a[0] - t * dx, p[1] - a[1] - t * dy);
    (ex * ex + ey * ey).sqrt()
}

fn edges_f64(rings: impl IntoIterator<Item = Vec<[f64; 2]>>) -> Vec<([f64; 2], [f64; 2])> {
    rings.into_iter().flat_map(|r| (0..r.len()).map(move |k| (r[k], r[(k + 1) % r.len()])).collect::<Vec<_>>()).collect()
}

fn nearest(p: [f64; 2], edges: &[([f64; 2], [f64; 2])]) -> f64 {
    edges.iter().map(|(a, b)| seg_dist(p, *a, *b)).fold(f64::INFINITY, f64::min)
}

#[test]
fn fitted_rings_stay_within_a_quarter_cell_and_keep_their_arrangement() {
    for (recipe, knots) in [(solid_rough(), zigzag(6)), (inky(), zigzag(5)), (inky(), spiral(24, 2.2, 30.0 * Q as f64))] {
        let s = all_at_once(&recipe, 1.0, &knots, None).1;
        let h = f64::from(s.look().pitch());
        let range = TileRange::around(all_tiles(&s)).unwrap();
        let ink = ink_shapes_in(s.store(), s.look(), range, &limits(), &budget(&recipe)).unwrap();
        assert!(ink.stats.fit.vertices_out < ink.stats.fit.vertices_in, "fitting should drop vertices");
        let mut shapes = vec![(Level::SILHOUETTE, ink.silhouette.clone())];
        if s.look().has_deposit() {
            shapes.extend(ink.levels.iter().map(|l| (l.level, l.shape.clone())));
        }
        for (level, shape) in shapes {
            let raw = rings(s.store(), s.look().pitch(), range, level, u64::MAX).unwrap();
            // The arrangement: as many outer rings and holes as the contour has.
            let sign = |r: &Vec<[f64; 2]>| (0..r.len()).map(|k| r[(k + 1) % r.len()][0] * r[k][1] - r[k][0] * r[(k + 1) % r.len()][1]).sum::<f64>() > 0.0;
            let (outer, holes) = (raw.iter().filter(|r| sign(r)).count(), raw.iter().filter(|r| !sign(r)).count());
            assert_eq!(shape.polygons().len(), outer, "{}: outer rings", recipe.name);
            assert_eq!(shape.polygons().iter().map(|p| p.holes().len()).sum::<usize>(), holes, "{}: holes", recipe.name);
            // Hausdorff, sampled both ways, within h/4 plus the rounding and the tile cuts.
            let bound = h / 4.0 + 2.0;
            let fitted = edges_f64(shape.rings().map(|r| r.points().iter().map(|p| [p.x as f64, p.y as f64]).collect()));
            let contour = edges_f64(raw);
            for (a, b) in &contour {
                for f in [0.0, 0.5] {
                    let p = [a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f];
                    assert!(nearest(p, &fitted) <= bound, "{}: a contour point is {} from the fit", recipe.name, nearest(p, &fitted));
                }
            }
            for (a, b) in &fitted {
                for f in [0.0, 0.25, 0.5, 0.75] {
                    let p = [a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f];
                    assert!(nearest(p, &contour) <= bound, "{}: a fitted point is {} from the contour", recipe.name, nearest(p, &contour));
                }
            }
            for ring in shape.rings() {
                assert_eq!(Ring::new(ring.points().iter().copied(), &limits()).as_ref().map(|r| r.points()), Ok(ring.points()), "not canonical");
            }
        }
    }
}

#[test]
fn a_ring_fitting_would_close_comes_out_as_its_polyline() {
    // One inside point: at level 0.9 a diamond a fifth of a cell across, which the bound of a
    // quarter cell would flatten to a line.
    let mut g = SampleGrid::new();
    g.set(5, 5, 1.0);
    for (i, j) in [(4, 5), (6, 5), (5, 4), (5, 6)] {
        g.set(i, j, 0.0);
    }
    let mut recipe = dry();
    recipe.deposit.as_mut().unwrap().levels = vec![fantasymapcraft_brush_model::recipe::Level { threshold: 0.9, tone: 0.5 }];
    let look = fantasymapcraft_marks::Look::new(&recipe, &crate::lattice::blank(&recipe, 1.0), fantasymapcraft_base::Seed(1)).unwrap();
    let found = rings(&g, look.pitch(), ORIGIN, Level::at_least(0.9), u64::MAX).unwrap();
    assert_eq!((found.len(), found[0].len()), (1, 4));
    let ink = ink_shapes(&g, &look, TileKey { x: 0, y: 0 }, &limits(), &budget(&recipe)).unwrap();
    assert_eq!(ink.stats.fit.polylines, 1);
    let shape = &ink.levels[0].shape;
    assert_eq!((shape.polygons().len(), shape.rings().next().unwrap().points().len()), (1, 4), "kept whole");
    // The silhouette (f > 0) is a diamond a cell across, which the bound keeps as it is.
    assert_eq!(ink.silhouette.rings().next().unwrap().points().len(), 4);
}

#[test]
fn deposit_levels_nest_inside_each_other_and_the_silhouette() {
    for knots in [zigzag(14), spiral(40, 2.2, 40.0 * Q as f64), line(20, 4 * Q, |i| (i * 3000) as u16)] {
        let recipe = inky();
        let s = all_at_once(&recipe, 1.0, &knots, None).1;
        for tile in all_tiles(&s) {
            let ink = ink_shapes(s.store(), s.look(), tile, &limits(), &budget(&recipe)).unwrap();
            let mut below = &ink.silhouette;
            for level in &ink.levels {
                assert!(difference(&level.shape, below).is_empty(), "level {} pokes out of the one below in {tile:?}", level.level.value);
                below = &level.shape;
            }
        }
    }
}

fn rect(x0: i64, y0: i64, x1: i64, y1: i64) -> MultiPolygon {
    let r = Ring::new([GridPoint::new(x0, y0), GridPoint::new(x0, y1), GridPoint::new(x1, y1), GridPoint::new(x1, y0)], &limits()).unwrap();
    MultiPolygon::new([Polygon::new(r, [])])
}

fn brush(name: &str) -> BrushRef {
    BrushRef { id: BrushId::new(name).unwrap(), version: 1 }
}

/// The ink of a straight stroke along y = `y` mu in tile (0, 0).
fn stroke_ink(recipe: &Recipe, y: i64) -> InkShapes {
    let knots: Vec<Knot> = line(12, 10 * Q, |_| 50_000).into_iter().map(|k| Knot { x: k.x + 20 * Q, y: y * Q, ..k }).collect();
    let s = all_at_once(recipe, 1.0, &knots, None).1;
    ink_shapes(s.store(), s.look(), TileKey { x: 0, y: 0 }, &limits(), &budget(recipe)).unwrap()
}

fn compose(entries: &[MarkEntry<'_, u8>]) -> Vec<InkPath<u8>> {
    compose_tile(entries, TileKey { x: 0, y: 0 }, &limits(), &BooleanBudget::default()).unwrap()
}

#[test]
fn erasers_take_away_only_earlier_ink() {
    let recipe = inky();
    let (a, b) = (stroke_ink(&recipe, 40), stroke_ink(&recipe, 44));
    let eraser = rect(60 * Q, 30 * Q, 80 * Q, 60 * Q);
    let (bd, layer) = (brush("p1.dry"), Compose::Layer);
    let paths = compose(&[
        MarkEntry::Ink { shapes: &a, compose: layer, brush: &bd, role: 0 },
        MarkEntry::Erase { body: &eraser },
        MarkEntry::Ink { shapes: &b, compose: layer, brush: &bd, role: 0 },
    ]);
    assert_eq!(paths.len(), 2 * a.levels.len());
    for p in &paths {
        let (from, want) = if p.entries == (0..1) { (&a, difference(&a.levels[p.level].shape, &eraser)) } else { (&b, b.levels[p.level].shape.clone()) };
        assert_eq!(p.shape, want, "entries {:?}, level {}", p.entries, p.level);
        assert_eq!(p.tone, from.levels[p.level].tone);
    }
    assert!(paths.iter().any(|p| p.entries == (0..1) && p.shape != a.levels[p.level].shape), "the eraser took nothing from A");
    // An eraser below everything takes nothing.
    let first = compose(&[MarkEntry::Erase { body: &eraser }, MarkEntry::Ink { shapes: &a, compose: layer, brush: &bd, role: 0 }]);
    assert!(first.iter().all(|p| p.shape == a.levels[p.level].shape));
}

#[test]
fn unite_runs_merge_alike_neighbours_only() {
    let recipe = Recipe { compose: Compose::Unite, ..inky() };
    let (a, b) = (stroke_ink(&recipe, 40), stroke_ink(&recipe, 46));
    let (bd, other) = (brush("p1.dry"), brush("p1.other"));
    let ink = |s, c, br, role| MarkEntry::Ink { shapes: s, compose: c, brush: br, role };
    let run = compose(&[ink(&a, Compose::Unite, &bd, 0), ink(&b, Compose::Unite, &bd, 0)]);
    assert_eq!(run.len(), a.levels.len());
    for p in &run {
        assert_eq!(p.entries, 0..2);
        assert_eq!(p.shape, union_all([&a.levels[p.level].shape, &b.levels[p.level].shape]));
    }
    // A different brush between, a different role, or a Layer entry each end the run.
    for between in [ink(&b, Compose::Unite, &other, 0), ink(&b, Compose::Unite, &bd, 1), ink(&b, Compose::Layer, &bd, 0)] {
        let paths = compose(&[ink(&a, Compose::Unite, &bd, 0), between, ink(&a, Compose::Unite, &bd, 0)]);
        assert_eq!(paths.len(), 3 * a.levels.len());
        assert!(paths.iter().all(|p| p.entries.len() == 1));
    }
    // An identical repeated stroke changes no shape.
    let twice = compose(&[ink(&a, Compose::Unite, &bd, 0), ink(&a, Compose::Unite, &bd, 0)]);
    assert!(twice.iter().all(|p| p.shape == a.levels[p.level].shape));
}

/// A `Unite` run also ends at a different level ladder (same brush, role and compose) and at an
/// eraser between two alike entries: uniting never reorders the stack, so neither break joins.
#[test]
fn unite_runs_end_at_a_different_ladder_and_at_an_eraser_between() {
    let bd = brush("p1.dry");
    let (a, b) = (flat(rect(20 * Q, 20 * Q, 60 * Q, 40 * Q)), flat(rect(30 * Q, 30 * Q, 70 * Q, 50 * Q)));
    let ink = |s, c| MarkEntry::Ink { shapes: s, compose: c, brush: &bd, role: 0u8 };
    // Alike neighbours unite (the control the breaks below are measured against).
    let merged = compose(&[ink(&a, Compose::Unite), ink(&b, Compose::Unite)]);
    assert_eq!(merged.len(), 1);
    assert_eq!(merged[0].entries, 0..2);
    assert_eq!(merged[0].shape, union_all([&a.silhouette, &b.silhouette]));
    // Same brush, role and one level, but a different ladder (threshold, strictness and tone): no run joins.
    let other_ladder = InkShapes {
        silhouette: b.silhouette.clone(),
        levels: vec![LevelShape { level: Level::at_least(0.5), tone: 0.5, shape: b.silhouette.clone() }],
        stats: Default::default(),
    };
    let split = compose(&[ink(&a, Compose::Unite), ink(&other_ladder, Compose::Unite), ink(&a, Compose::Unite)]);
    assert_eq!(split.len(), 3, "a different ladder joined two Unite entries");
    assert!(split.iter().all(|p| p.entries.len() == 1));
    assert_eq!(split[1].shape, other_ladder.levels[0].shape);
    // Each ladder property alone must end the run; the combined case above cannot
    // detect a comparison accidentally dropping just one of these properties.
    for (name, level, tone) in [
        ("threshold only", Level { value: 0.5, ..Level::SILHOUETTE }, 1.0),
        ("strictness only", Level { strict: false, ..Level::SILHOUETTE }, 1.0),
        ("tone only", Level::SILHOUETTE, 0.5),
    ] {
        let changed = InkShapes { levels: vec![LevelShape { level, tone, shape: b.silhouette.clone() }], ..b.clone() };
        let ink = |s, c| MarkEntry::Ink { shapes: s, compose: c, brush: &bd, role: 0u8 };
        let split = compose(&[ink(&a, Compose::Unite), ink(&changed, Compose::Unite), ink(&a, Compose::Unite)]);
        assert_eq!(split.len(), 3, "{name} joined Unite entries");
        for (index, path) in split.iter().enumerate() {
            assert_eq!(path.entries, index..index + 1, "{name}");
            assert_eq!(path.shape, if index == 1 { &changed.levels[0].shape } else { &a.levels[0].shape }.clone(), "{name}");
            assert_eq!(path.tone, if index == 1 { tone } else { 1.0 }, "{name}");
        }
    }
    // An eraser between two alike Unite entries ends the run, and takes only the ink below it.
    let eraser = rect(40 * Q, 10 * Q, 50 * Q, 60 * Q);
    let paths = compose(&[ink(&a, Compose::Unite), MarkEntry::Erase { body: &eraser }, ink(&b, Compose::Unite)]);
    assert_eq!(paths.len(), 2, "an eraser between Unite entries joined their runs");
    assert_eq!(paths[0].entries, 0..1);
    assert_eq!(paths[1].entries, 2..3);
    assert_eq!(paths[0].shape, difference(&a.silhouette, &eraser));
    assert_eq!(paths[1].shape, b.silhouette);
}

#[test]
fn the_swap_predicate_waits_for_every_reaching_segment_and_the_seal() {
    let recipe = solid_rough();
    let knots = line(60, 10 * Q, |_| 50_000);
    let mut s = sampler(&recipe, 1.0, ROOMY);
    s.push(&knots[..40], &[], None).unwrap();
    let ribbon = ObjectId::from_raw(1).unwrap();
    let tile = TileKey { x: 0, y: 0 };
    let shapes = ink_shapes(s.store(), s.look(), tile, &limits(), &budget(&recipe)).unwrap();
    let done = s.waiting().start;
    let dry_tile = DryTile { tile, ribbon, segments: done, base: 3, shapes };
    let tip = |s: &Sampler| {
        let v = s.chain().stable_vertices().last().unwrap();
        TipZone { at: [v.pos.x as f64, v.pos.y as f64], reach: 12.0 * Q as f64 }
    };
    // Without a tip zone the stroke is sealed, and has no provisional ink.
    fn view(s: &Sampler, tip: Option<TipZone>) -> SwapView<'_> {
        let provisional = if tip.is_some() { s.tail() } else { &[] };
        SwapView { ribbon: ObjectId::from_raw(1).unwrap(), base: 3, segments: s.segments(), provisional, halo: s.look().halo(), tip }
    }
    // The stroke's end is far right of tile 0 (it runs to x = 390 mu): ready.
    assert!(s.segments()[done - 1].capsule.b[0] > TILE_SIDE as f64);
    assert!(ready(&dry_tile, &view(&s, Some(tip(&s)))));
    // Another base view or ribbon: not ready.
    assert!(!ready(&DryTile { base: 4, ..dry_tile.clone() }, &view(&s, None)));
    // Final segments that are missing but end before reaching the tile do not hold it back.
    let beyond = s.segments().iter().position(|seg| seg.capsule.a[0] > 300.0 * Q as f64).unwrap();
    assert!(ready(&DryTile { segments: beyond, ..dry_tile.clone() }, &view(&s, None)));
    // A later final segment that comes back into the tile and is not included: not ready.
    let mut back = sampler(&recipe, 1.0, ROOMY);
    let there: Vec<(i64, i64)> = (0..40).map(|i| (i * 10 * Q, 0)).chain((0..40).rev().map(|i| (i * 10 * Q + 5 * Q, 3 * Q))).collect();
    back.push(&crate::knots(&there, |_| 50_000), &[], None).unwrap();
    let out = DryTile { segments: 36, ..dry_tile.clone() };
    assert!(back.segments()[36..].iter().any(|seg| seg.capsule.b[0] < 100.0 * Q as f64));
    assert!(!ready(&out, &view(&back, None)), "the segments coming back into the tile are missing");
    assert!(ready(&DryTile { segments: back.waiting().start, ..out }, &view(&back, None)));
    // Within the end taper of the current end, before seal: never ready.
    let near = TipZone { at: [TILE_SIDE as f64 + 5.0 * Q as f64, 0.0], reach: 12.0 * Q as f64 };
    assert!(!ready(&dry_tile, &view(&s, Some(near))));
    assert!(ready(&dry_tile, &view(&s, None)), "after seal the tip zone no longer holds it");
}

#[test]
fn a_provisional_tail_turning_back_holds_the_tiles_it_reaches() {
    // Final knots to x = 400 mu; the provisional tail turns back through x = 100 mu, then ends at
    // x = 400 mu. Tile 0 (to x = 256 mu) is far outside a tip zone around either end, but the tail
    // crosses it.
    let recipe = solid_rough();
    let mut s = sampler(&recipe, 1.0, ROOMY);
    let path: Vec<(i64, i64)> = (0..=40).map(|i| (i * 10 * Q, 0)).chain([(100 * Q, 2 * Q), (400 * Q, 4 * Q)]).collect();
    let all = crate::knots(&path, |_| 50_000);
    s.push(&all[..41], &all[41..], None).unwrap();
    let tile = TileKey { x: 0, y: 0 };
    let shapes = ink_shapes(s.store(), s.look(), tile, &limits(), &budget(&recipe)).unwrap();
    let dry_tile = DryTile { tile, ribbon: ObjectId::from_raw(1).unwrap(), segments: s.segments().len(), base: 3, shapes };
    let end = s.chain().stable_vertices().last().unwrap().pos;
    assert!(end.x >= 300 * Q, "the stable ink ends past 300 mu");
    let tip = TipZone { at: [end.x as f64, end.y as f64], reach: 20.0 * Q as f64 };
    assert!(s.tail().iter().any(|seg| seg.capsule.b[0] < 120.0 * Q as f64), "the tail turns back into tile 0");
    let view = |provisional| SwapView { ribbon: dry_tile.ribbon, base: 3, segments: s.segments(), provisional, halo: s.look().halo(), tip: Some(tip) };
    assert!(!ready(&dry_tile, &view(s.tail())), "the provisional tail crosses the tile");
    // The same view without the tail: only the tip zone would hold it, and it does not.
    assert!(ready(&dry_tile, &view(&[])));
    // A tile the tail does not reach stays ready.
    let below = TileKey { x: 0, y: 1 };
    let shapes = ink_shapes(s.store(), s.look(), below, &limits(), &budget(&recipe)).unwrap();
    assert!(ready(&DryTile { tile: below, shapes, ..dry_tile.clone() }, &view(s.tail())));
}

#[test]
fn over_budget_tiles_are_refused_before_the_work() {
    let recipe = dry();
    let s = all_at_once(&recipe, 1.0, &zigzag(6), None).1;
    let tile = *all_tiles(&s).iter().next().unwrap();
    let base = budget(&recipe);
    for (b, cap) in [
        (DryBudget { max_cells: 4095, ..base }, BrushError::TooManyTileCells { cap: 4095 }),
        (DryBudget { max_contour_vertices: 10, ..base }, BrushError::TooManyContourVertices { cap: 10 }),
        (DryBudget { max_rings: 0, ..base }, BrushError::TooManyRings { cap: 0 }),
    ] {
        let err = ink_shapes(s.store(), s.look(), tile, &limits(), &b).unwrap_err();
        assert_eq!(err, cap);
        assert!(!err.message().english().is_empty());
    }
    let tight = DryBudget { max_vertices_per_mu: 0, ..base };
    assert!(matches!(ink_shapes(s.store(), s.look(), tile, &limits(), &tight), Err(BrushError::OverVertexBudget { .. })));
    // A level every empty point would be inside is refused.
    assert_eq!(rings(&SampleGrid::new(), 100, ORIGIN, Level::at_least(-2.0), u64::MAX).unwrap_err(), BrushError::BadLevel);
}

/// A look with one deposit level at `threshold`.
fn one_level_look(threshold: f64) -> (Recipe, Look) {
    let mut recipe = dry();
    recipe.deposit.as_mut().unwrap().levels = vec![fantasymapcraft_brush_model::recipe::Level { threshold, tone: 0.5 }];
    let look = Look::new(&recipe, &crate::lattice::blank(&recipe, 1.0), fantasymapcraft_base::Seed(1)).unwrap();
    (recipe, look)
}

#[test]
fn a_thin_ring_through_a_block_line_is_kept() {
    // Lattice point (64, 5) lies on a block line, at the level exactly; its neighbour (65, 5) just
    // above. The level's ring is a sliver a few quanta wide with one fixed vertex, which the bound
    // of a quarter cell would close to a line.
    let (recipe, look) = one_level_look(0.99);
    let mut g = SampleGrid::new();
    g.set(64, 5, 0.99);
    g.set(65, 5, 1.0);
    let found = rings(&g, look.pitch(), ORIGIN, Level::at_least(0.99), u64::MAX).unwrap();
    assert_eq!(found.len(), 1);
    let ink = ink_shapes(&g, &look, TileKey { x: 0, y: 0 }, &limits(), &budget(&recipe)).unwrap();
    let shape = &ink.levels[0].shape;
    assert_eq!(shape.polygons().len(), 1, "the ring was lost");
    assert!(shape.twice_area() > 0);
    assert_eq!(ink.stats.fit.polylines, 1);
}

#[test]
fn a_ring_the_grid_cannot_hold_is_refused_not_dropped() {
    // One point just above the level among empty ones: its ring is far less than a quantum across,
    // so rounding makes it a point.
    let (recipe, look) = one_level_look(0.5);
    let mut g = SampleGrid::new();
    g.set(5, 5, 0.500_01);
    let found = rings(&g, look.pitch(), ORIGIN, Level::at_least(0.5), u64::MAX).unwrap();
    assert_eq!(found.len(), 1, "the contour has the ring");
    let err = ink_shapes(&g, &look, TileKey { x: 0, y: 0 }, &limits(), &budget(&recipe)).unwrap_err();
    assert_eq!(err, BrushError::RoundingChangedTopology);
    assert!(!err.message().english().is_empty());
}

#[test]
fn rings_rounded_onto_a_shared_edge_are_refused() {
    // Two columns of points above the level with a column just below it between them: two rings
    // a small fraction of a quantum apart along the whole column. Rounding puts both edges on the
    // same line, so the two rings would become one region with the same total area.
    let (recipe, look) = one_level_look(0.5);
    let mut g = SampleGrid::new();
    for j in 4..=8 {
        g.set(4, j, 1.0);
        g.set(5, j, 0.4999);
        g.set(6, j, 1.0);
    }
    let found = rings(&g, look.pitch(), ORIGIN, Level::at_least(0.5), u64::MAX).unwrap();
    assert_eq!(found.len(), 2, "the contour has two rings");
    let err = ink_shapes(&g, &look, TileKey { x: 0, y: 0 }, &limits(), &budget(&recipe)).unwrap_err();
    assert_eq!(err, BrushError::RoundingChangedTopology);
    // A gap the grid can hold keeps both rings.
    for j in 4..=8 {
        g.set(5, j, 0.2);
    }
    let ink = ink_shapes(&g, &look, TileKey { x: 0, y: 0 }, &limits(), &budget(&recipe)).unwrap();
    assert_eq!(ink.levels[0].shape.polygons().len(), 2);
}

#[test]
fn a_level_met_only_along_a_lattice_line_has_no_ink() {
    // Two neighbours exactly at the level, every other point empty: `{f ≥ level}` is the segment
    // between them, which encloses nothing. It is left out, and counted, without a refusal.
    let (recipe, look) = one_level_look(0.5);
    let mut g = SampleGrid::new();
    g.set(5, 5, 0.5);
    g.set(6, 5, 0.5);
    assert!(rings(&g, look.pitch(), ORIGIN, Level::at_least(0.5), u64::MAX).unwrap().is_empty());
    let ink = ink_shapes(&g, &look, TileKey { x: 0, y: 0 }, &limits(), &budget(&recipe)).unwrap();
    assert!(ink.levels[0].shape.is_empty() && !ink.silhouette.is_empty());
    assert_eq!(ink.stats.contour.empty, 1);
}

#[test]
fn erasing_does_not_depend_on_the_tile_window() {
    // An eraser edge crossing the tile line: clipping the eraser to the tile first would round its
    // crossing and move the edge inside the tile.
    let ink = rect(10, 80, 20, 140);
    let ring = Ring::new([GridPoint::new(-10, 100), GridPoint::new(990, 549), GridPoint::new(990, 20)], &limits()).unwrap();
    let eraser = MultiPolygon::new([Polygon::new(ring, [])]);
    let shapes =
        InkShapes { silhouette: ink.clone(), levels: vec![LevelShape { level: Level::SILHOUETTE, tone: 1.0, shape: ink.clone() }], stats: Default::default() };
    let bd = brush("p1.solid");
    let paths = compose(&[MarkEntry::Ink { shapes: &shapes, compose: Compose::Layer, brush: &bd, role: 0 }, MarkEntry::Erase { body: &eraser }]);
    assert_eq!(paths.len(), 1);
    assert_eq!(paths[0].shape, difference(&ink, &eraser));
    // Two erasers are one union, taken away in one operation.
    let second = rect(-50, 130, 15, 200);
    let paths = compose(&[
        MarkEntry::Ink { shapes: &shapes, compose: Compose::Layer, brush: &bd, role: 0 },
        MarkEntry::Erase { body: &eraser },
        MarkEntry::Erase { body: &second },
    ]);
    let both = MultiPolygon::new(eraser.polygons().iter().chain(second.polygons()).cloned());
    assert_eq!(paths[0].shape, difference(&ink, &both));
}

#[test]
fn an_eraser_away_from_the_tile_costs_nothing_in_it() {
    // A nearby eraser reaches the tile; a large one far away does not, and must not be swept with
    // it or counted against the budget.
    let ink = rect(10, 80, 20, 140);
    let near = rect(15, 60, 30, 100);
    let x0 = 20 * TILE_SIDE;
    let comb: Vec<GridPoint> = (0..1000).map(|i| GridPoint::new(x0 + i, 50 + i % 2)).chain([GridPoint::new(x0 + 1000, 200), GridPoint::new(x0, 200)]).collect();
    let far = MultiPolygon::new([Polygon::new(Ring::new(comb, &limits()).unwrap(), [])]);
    let shapes =
        InkShapes { silhouette: ink.clone(), levels: vec![LevelShape { level: Level::SILHOUETTE, tone: 1.0, shape: ink.clone() }], stats: Default::default() };
    let bd = brush("p1.solid");
    let tight = BooleanBudget { max_vertices: 64, ..BooleanBudget::default() };
    let entries =
        [MarkEntry::Ink { shapes: &shapes, compose: Compose::Layer, brush: &bd, role: 0u8 }, MarkEntry::Erase { body: &near }, MarkEntry::Erase { body: &far }];
    let paths = compose_tile(&entries, TileKey { x: 0, y: 0 }, &limits(), &tight).unwrap();
    assert_eq!(paths.len(), 1);
    assert_eq!(paths[0].shape, difference(&ink, &near));
    // In the tile it reaches, the same eraser is counted, and refused under the same budget.
    assert!(compose_tile(&entries, TileKey { x: 20, y: 0 }, &limits(), &tight).is_err());
}

/// Samples that count the pages asked for and the page keys listed.
struct Counting<'a> {
    grid: &'a SampleGrid,
    asked: std::cell::Cell<u64>,
    listed: std::cell::Cell<u64>,
}

impl<'a> Counting<'a> {
    fn new(grid: &'a SampleGrid) -> Self {
        Self { grid, asked: std::cell::Cell::new(0), listed: std::cell::Cell::new(0) }
    }
}

impl Samples for Counting<'_> {
    fn page(&self, key: PageKey) -> Option<&[f32]> {
        self.asked.set(self.asked.get() + 1);
        Samples::page(self.grid, key)
    }

    fn page_count(&self) -> usize {
        self.grid.page_count()
    }

    fn page_keys(&self) -> impl Iterator<Item = PageKey> + '_ {
        self.grid.page_keys().inspect(|_| self.listed.set(self.listed.get() + 1))
    }
}

#[test]
fn a_small_cell_cap_stops_listing_pages_early() {
    // Many pages held across a huge rectangle: the blocks are found from the pages, and a cap the
    // first of them exceeds is refused before the rest are listed.
    let mut g = SampleGrid::new();
    for k in 0..200 {
        g.set(k * 64 * 3, 5, 1.0);
    }
    let far = Limits::default().max_extent_quanta() / TILE_SIDE + 1;
    let map = TileRange { min: TileKey { x: -far, y: -far }, max: TileKey { x: far, y: far } };
    let counting = Counting::new(&g);
    assert_eq!(rings(&counting, 1, map, Level::SILHOUETTE, 0).unwrap_err(), BrushError::TooManyTileCells { cap: 0 });
    assert!(counting.listed.get() <= 1, "{} page keys listed", counting.listed.get());
    // Enough room for every block: all 200 pages are listed and their rings found.
    let counting = Counting::new(&g);
    assert_eq!(rings(&counting, 1, map, Level::SILHOUETTE, u64::MAX).unwrap().len(), 200);
    assert_eq!(counting.listed.get(), 200);
}

#[test]
fn empty_blocks_cost_nothing_to_skip() {
    // At a pitch of one quantum a tile holds 4096² blocks; only those with samples may be read.
    let mut g = SampleGrid::new();
    for (i, j) in [(70, 70), (71, 70), (70, 71), (71, 71)] {
        g.set(i, j, 1.0);
    }
    let counting = Counting::new(&g);
    assert_eq!(rings(&counting, 1, ORIGIN, Level::SILHOUETTE, 0).unwrap_err(), BrushError::TooManyTileCells { cap: 0 });
    let found = rings(&counting, 1, ORIGIN, Level::SILHOUETTE, u64::MAX).unwrap();
    assert_eq!(found.len(), 1);
    assert!(counting.asked.get() < 1000, "{} pages asked for", counting.asked.get());
    // The whole default map at that pitch: about 10¹⁵ blocks, none of them probed.
    let far = Limits::default().max_extent_quanta() / TILE_SIDE + 1;
    let map = TileRange { min: TileKey { x: -far, y: -far }, max: TileKey { x: far, y: far } };
    assert!(rings(&SampleGrid::new(), 1, map, Level::SILHOUETTE, 0).unwrap().is_empty());
    assert_eq!(rings(&g, 1, map, Level::SILHOUETTE, u64::MAX).unwrap().len(), 1);
}

#[test]
fn ink_reaching_past_the_map_is_clipped_to_it() {
    // A map 100 mu wide on each side of the origin; a blob of samples across its right edge.
    let small = Limits::default().with_max_extent_mu(100).unwrap();
    let edge = small.max_extent_quanta();
    let (recipe, look) = one_level_look(0.5);
    let centre = edge / i64::from(look.pitch());
    let mut g = SampleGrid::new();
    for i in centre - 3..=centre + 3 {
        for j in 2..=8 {
            g.set(i, j, 1.0);
        }
    }
    let ink = ink_shapes(&g, &look, TileKey { x: 0, y: 0 }, &small, &budget(&recipe)).unwrap();
    assert!(!ink.silhouette.is_empty() && !ink.levels[0].shape.is_empty());
    for ring in ink.levels.iter().flat_map(|l| l.shape.rings()).chain(ink.silhouette.rings()) {
        assert!(ring.points().iter().all(|p| p.x <= edge), "ink off the map");
    }
    // The part on the map is the whole map's ink clipped to it.
    let whole = ink_shapes(&g, &look, TileKey { x: 0, y: 0 }, &limits(), &budget(&recipe)).unwrap();
    let map = rect(-edge, -edge, edge, edge);
    assert_eq!(ink.silhouette, boolean(&whole.silhouette, &map, BoolOp::Intersection, &limits(), &BooleanBudget::default()).unwrap());
}

/// What a sealed mark is drawn from ([`fantasymapcraft_marks::ribbon_ink`], the whole stored
/// ribbon at once) equals what drying it tile by tile while it was painted gave: the union of every
/// tile's last result, level by level (the final equality of P1 PR 6 for marks).
#[test]
fn a_stored_ribbon_dries_to_what_its_tiles_dried_to_while_painted() {
    use fantasymapcraft_marks::{RibbonBudget, ribbon_ink};
    let limits = limits();
    for recipe in [solid_rough(), inky()] {
        let all = spiral(60, 1.4, 90.0 * Q as f64);
        let mut stored = crate::lattice::blank(&recipe, 1.0);
        stored.parts[0].knots = all.clone();
        let whole = ribbon_ink(&stored, &recipe, crate::lattice::PAPER, Mu(0.0), &limits, &RibbonBudget::of(&recipe)).unwrap();
        assert!(!whole.is_empty());

        let mut s = sampler(&recipe, 1.0, ROOMY);
        let mut tiles: BTreeMap<TileKey, InkShapes> = BTreeMap::new();
        let dry_dirty = |s: &mut Sampler, tiles: &mut BTreeMap<TileKey, InkShapes>| {
            let dirty = s.store_mut().drain_dirty();
            for tile in tiles_reading(dirty, s.look().pitch()) {
                tiles.insert(tile, ink_shapes(s.store(), s.look(), tile, &limits, &budget(&recipe)).unwrap());
            }
        };
        for chunk in all.chunks(7) {
            s.push(chunk, &[], None).unwrap();
            dry_dirty(&mut s, &mut tiles);
        }
        s.finish(None).unwrap();
        dry_dirty(&mut s, &mut tiles);
        assert!(tiles.len() > 1, "the stroke spans one tile only");
        let union = |pick: &dyn Fn(&InkShapes) -> &MultiPolygon| {
            tiles.values().fold(MultiPolygon::empty(), |acc, t| boolean(&acc, pick(t), BoolOp::Union, &limits, &BooleanBudget::default()).unwrap())
        };
        assert_eq!(union(&|t| &t.silhouette), whole.silhouette, "{}", recipe.name);
        for (i, level) in whole.levels.iter().enumerate() {
            assert_eq!(union(&|t| &t.levels[i].shape), level.shape, "{}, level {i}", recipe.name);
        }
    }
}

fn op(a: &MultiPolygon, b: &MultiPolygon, op: BoolOp) -> MultiPolygon {
    boolean(a, b, op, &limits(), &BooleanBudget::default()).unwrap()
}

/// One level of plain ink, the silhouette at full tone.
fn flat(shape: MultiPolygon) -> InkShapes {
    InkShapes { silhouette: shape.clone(), levels: vec![LevelShape { level: Level::SILHOUETTE, tone: 1.0, shape }], stats: Default::default() }
}

fn tile_rect() -> GridRect {
    TileKey { x: 0, y: 0 }.rect().unwrap()
}

/// The paths drawn from the one entry `entry`, lowest level first.
fn paths_of(paths: &[InkPath<u8>], entry: usize) -> Vec<MultiPolygon> {
    paths.iter().filter(|p| p.entries == (entry..entry + 1)).map(|p| p.shape.clone()).collect()
}

/// Whether `before` and `after` differ only inside `body`, but for the grid's rounding where its
/// edges cross theirs (geom's boolean rounds a crossing to the grid, moving the edge it splits by
/// less than a quantum): every piece of the change outside `body` touches its bounds and is no
/// more than about a quantum wide (its area at most half its perimeter, measured along the axes,
/// in quanta).
fn changed_only_inside(before: &MultiPolygon, after: &MultiPolygon, body: &MultiPolygon) -> bool {
    let outside = op(&op(before, after, BoolOp::Xor), body, BoolOp::Difference);
    let near = body.bounds().unwrap();
    outside.rings().all(|r| {
        let p = r.points();
        let (mut twice_area, mut perimeter) = (0.0_f64, 0.0_f64);
        for (a, b) in p.iter().zip(p.iter().cycle().skip(1)) {
            twice_area += (a.x as f64) * (b.y as f64) - (b.x as f64) * (a.y as f64);
            perimeter += ((b.x - a.x).abs() + (b.y - a.y).abs()) as f64;
        }
        r.bounds().intersects(&near) && twice_area.abs() <= perimeter
    })
}

/// E7 (D66: marks erase and delete): in `Add A, Remove E, Add B`, E takes only A's ink; deleting
/// E gives A's ink back, changed only inside E's body; deleting A leaves E and B as they were; B
/// never changes. Each result is the stack rebuilt without the entry.
#[test]
fn an_eraser_between_two_marks_takes_only_the_first_and_deleting_it_restores_it() {
    let recipe = inky();
    let (a, b) = (stroke_ink(&recipe, 40), stroke_ink(&recipe, 44));
    let eraser = rect(60 * Q, 30 * Q, 80 * Q, 60 * Q);
    let bd = brush("p1.dry");
    let ink = |s| MarkEntry::Ink { shapes: s, compose: Compose::Layer, brush: &bd, role: 0u8 };
    let erase = MarkEntry::Erase { body: &eraser };
    let (lim, budget) = (limits(), BooleanBudget::default());
    let compose = |entries: &[MarkEntry<'_, u8>]| composition_in(entries, tile_rect(), &lim, &budget).unwrap();
    let ink_of = |s: &InkShapes| s.levels.iter().map(|l| l.shape.clone()).collect::<Vec<_>>();
    let stack = [ink(&a), erase, ink(&b)];
    let whole = compose(&stack);

    // E's body reaches B's ink too, and takes only A's.
    assert!(!op(&b.silhouette, &eraser, BoolOp::Intersection).is_empty());
    assert_eq!(paths_of(&whole.paths, 2), ink_of(&b));
    let erased = paths_of(&whole.paths, 0);
    assert_eq!(erased.len(), a.levels.len());
    for (kept, level) in erased.iter().zip(&a.levels) {
        assert!(op(kept, &eraser, BoolOp::Intersection).is_empty() && op(kept, &level.shape, BoolOp::Difference).is_empty());
    }
    assert_ne!(erased, ink_of(&a), "E took nothing from A");

    // Deleting E: A's ink back, changed only inside E's body; only A composed again.
    let (without_e, done) = delete_entry(&whole, &stack, 1, tile_rect(), &lim, &budget).unwrap();
    assert_eq!(paths_of(&without_e.paths, 0), ink_of(&a));
    for (before, after) in erased.iter().zip(paths_of(&without_e.paths, 0)) {
        assert!(changed_only_inside(before, &after, &eraser), "A changed outside E's body");
    }
    assert_eq!(done.entries, [0]);
    assert_eq!(paths_of(&without_e.paths, 1), paths_of(&whole.paths, 2));
    assert_eq!(without_e, compose(&[ink(&a), ink(&b)]));

    // Deleting A: E, now below everything, takes nothing, and B is as it was.
    let (without_a, done) = delete_entry(&whole, &stack, 0, tile_rect(), &lim, &budget).unwrap();
    assert!(done.entries.is_empty());
    assert_eq!(paths_of(&without_a.paths, 1), paths_of(&whole.paths, 2));
    assert_eq!(without_a, compose(&[erase, ink(&b)]));
}

/// D66: deleting any entry of a mark group, a mark or an eraser, under later ones or on top, gives
/// what composing the stack rebuilt without it gives (kept shapes and paths, `Unite` runs it
/// stood between joined), and computes again only the ink below a deleted eraser that its body
/// reaches.
#[test]
fn deleting_any_entry_equals_composing_the_stack_rebuilt_without_it() {
    let recipe = inky();
    let strokes = [stroke_ink(&recipe, 40), stroke_ink(&recipe, 46)];
    let (one, other) = (brush("p1.dry"), brush("p1.other"));
    let (lim, budget) = (limits(), BooleanBudget::default());
    let mut state = 0x07_u64;
    let mut next = |m: i64| {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((state >> 33) as i64).rem_euclid(m)
    };
    let mut joined = 0;
    for _ in 0..48 {
        // Shapes in a 160-unit square, so most overlap: plain inks, erasers with slanted edges.
        let mut inks = Vec::new();
        let mut bodies = Vec::new();
        let kinds: Vec<i64> = (0..3 + next(6)).map(|_| next(10)).collect();
        for &kind in &kinds {
            let (x, y) = (20 * Q + next(120) * Q, 20 * Q + next(120) * Q);
            let (w, h) = (Q + next(40) * Q, Q + next(40) * Q);
            if kind < 6 {
                inks.push(flat(rect(x, y, x + w, y + h)));
            } else {
                let ring = Ring::new([GridPoint::new(x, y), GridPoint::new(x + w, y + h / 3), GridPoint::new(x + w / 2, y + h)], &limits()).unwrap();
                bodies.push(MultiPolygon::new([Polygon::new(ring, [])]));
            }
        }
        let (mut i, mut e) = (inks.iter(), bodies.iter());
        let stack: Vec<MarkEntry<'_, u8>> = kinds
            .iter()
            .map(|&kind| match kind {
                0..6 => {
                    let compose = if next(3) == 0 { Compose::Layer } else { Compose::Unite };
                    let shapes = if next(5) == 0 { &strokes[next(2) as usize] } else { i.next().unwrap() };
                    MarkEntry::Ink { shapes, compose, brush: if next(4) == 0 { &other } else { &one }, role: 0 }
                }
                _ => MarkEntry::Erase { body: e.next().unwrap() },
            })
            .collect();
        let whole = composition_in(&stack, tile_rect(), &lim, &budget).unwrap();
        for index in 0..stack.len() {
            let mut rebuilt = stack.clone();
            rebuilt.remove(index);
            let (got, done) = delete_entry(&whole, &stack, index, tile_rect(), &lim, &budget).unwrap();
            assert_eq!(got, composition_in(&rebuilt, tile_rect(), &lim, &budget).unwrap(), "deleting entry {index} of {stack:?}");
            let reached: Vec<usize> = match stack[index] {
                MarkEntry::Erase { body } => (0..index)
                    .filter(|&n| match stack[n] {
                        MarkEntry::Ink { shapes, .. } => shapes.silhouette.bounds().unwrap().intersects(&body.bounds().unwrap()),
                        MarkEntry::Erase { .. } => false,
                    })
                    .collect(),
                MarkEntry::Ink { .. } => Vec::new(),
            };
            assert_eq!(done.entries, reached, "deleting entry {index} of {stack:?}");
            let unite = |n: usize| match stack.get(n) {
                Some(MarkEntry::Ink { shapes, compose: Compose::Unite, brush, .. }) => Some((shapes.levels.len(), *brush)),
                _ => None,
            };
            if index > 0 && unite(index - 1).is_some() && unite(index - 1) == unite(index + 1) && unite(index) != unite(index - 1) {
                joined += 1;
            }
        }
    }
    assert!(joined > 0, "no deletion joined two runs");
}

/// Locality (D66): deleting an eraser leaves every path but those of the ink its body reaches
/// as it was, and an eraser whose bounds miss an ink is not in that ink's boolean, so erasers
/// elsewhere, however many edges they have, cost nothing there.
#[test]
fn deleting_an_eraser_composes_again_only_the_ink_its_body_reaches() {
    let (lim, bd) = (limits(), brush("p1.solid"));
    let (c, a, b) = (flat(rect(150 * Q, 10 * Q, 160 * Q, 20 * Q)), flat(rect(10 * Q, 10 * Q, 40 * Q, 40 * Q)), flat(rect(30 * Q, 5 * Q, 50 * Q, 45 * Q)));
    let eraser = rect(30 * Q, 20 * Q, 60 * Q, 30 * Q);
    // Two combs crossing each other far from every ink: thousands of overlapping edge pairs.
    let comb = |x0: i64, y0: i64, flip: bool| {
        let teeth = (0..200).flat_map(|i| [GridPoint::new(x0 + 2 * i * Q / 10, y0), GridPoint::new(x0 + (2 * i + 1) * Q / 10, y0 + 20 * Q)]);
        let pts: Vec<GridPoint> = teeth.chain([GridPoint::new(x0 + 40 * Q, y0 + 30 * Q), GridPoint::new(x0, y0 + 30 * Q)]).collect();
        let pts = if flip { pts.into_iter().map(|p| GridPoint::new(p.x, 2 * y0 + 30 * Q - p.y)).collect() } else { pts };
        MultiPolygon::new([Polygon::new(Ring::new(pts, &limits()).unwrap(), [])])
    };
    let (f, g) = (comb(80 * Q, 150 * Q, false), comb(80 * Q, 150 * Q, true));
    let tight = BooleanBudget { max_segment_pairs: 256, ..BooleanBudget::default() };
    let ink = |s| MarkEntry::Ink { shapes: s, compose: Compose::Layer, brush: &bd, role: 0u8 };
    let stack = [ink(&c), ink(&a), MarkEntry::Erase { body: &eraser }, ink(&b), MarkEntry::Erase { body: &f }, MarkEntry::Erase { body: &g }];
    let whole = composition_in(&stack, tile_rect(), &lim, &tight).unwrap();
    let (without, done) = delete_entry(&whole, &stack, 2, tile_rect(), &lim, &tight).unwrap();
    assert_eq!(done.entries, [1]);
    assert_eq!(done.runs, vec![1..2]);
    assert_eq!(paths_of(&without.paths, 0), paths_of(&whole.paths, 0));
    assert_eq!(paths_of(&without.paths, 2), paths_of(&whole.paths, 3));
    assert_eq!(paths_of(&without.paths, 1), std::slice::from_ref(&a.silhouette));
    for (before, after) in paths_of(&whole.paths, 1).iter().zip(paths_of(&without.paths, 1)) {
        assert!(changed_only_inside(before, &after, &eraser), "A changed outside the eraser's body");
    }
}

/// `delete_entry` refuses an index that is not an entry, and a composition that does not hold
/// one kept entry per entry of the stack it is deleted from (either way round).
#[test]
fn deleting_past_the_stack_or_with_a_mismatched_composition_is_refused() {
    let (lim, budget) = (limits(), BooleanBudget::default());
    let bd = brush("p1.dry");
    let (a, b) = (flat(rect(10 * Q, 10 * Q, 40 * Q, 40 * Q)), flat(rect(30 * Q, 20 * Q, 60 * Q, 50 * Q)));
    let eraser = rect(25 * Q, 15 * Q, 45 * Q, 45 * Q);
    let ink = |s| MarkEntry::Ink { shapes: s, compose: Compose::Layer, brush: &bd, role: 0u8 };
    let stack = [ink(&a), MarkEntry::Erase { body: &eraser }, ink(&b)];
    let whole = composition_in(&stack, tile_rect(), &lim, &budget).unwrap();
    for index in [stack.len(), usize::MAX] {
        assert_eq!(
            delete_entry(&whole, &stack, index, tile_rect(), &lim, &budget),
            Err(BrushError::Model(BrushModelError::OutOfRange { field: "index" })),
            "index {index}"
        );
    }
    let short = composition_in(&stack[..1], tile_rect(), &lim, &budget).unwrap();
    assert_eq!(
        delete_entry(&short, &stack, 0, tile_rect(), &lim, &budget),
        Err(BrushError::Model(BrushModelError::OutOfRange { field: "entries" })),
        "a composition of fewer entries than the stack"
    );
    let two = [ink(&a), ink(&b)];
    let long = composition_in(&two, tile_rect(), &lim, &budget).unwrap();
    assert_eq!(
        delete_entry(&long, &stack[..1], 0, tile_rect(), &lim, &budget),
        Err(BrushError::Model(BrushModelError::OutOfRange { field: "entries" })),
        "a composition of more entries than the stack"
    );
}
