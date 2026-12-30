//! Exact-area fills (P1-C1): the GPU's coverage against the exact area of the rings in each pixel,
//! a lattice stroke's dried tiles drawn from their contours for any order and batching, re-wetting,
//! a view change against a fresh draw, and the refusals.

use fantasymapcraft_base::{Explain as _, Limits, ObjectId};
use fantasymapcraft_geom::{GridPoint, MultiPolygon};
use fantasymapcraft_gpu::area::{self, MAX_ROW_EDGES};
use fantasymapcraft_gpu::{AreaFill, AreaLevel, FillRule, Gpu, GpuError, LatticeLook, LatticeUpdate, WetOverlay, WetView};
use fantasymapcraft_marks::{DryBudget, Look, TileKey as MapTile, ink_shapes, tiles_reading};

use crate::gpu;
use crate::lattice::{BUDGET, dry, sampler, solid_rough, wave, wave_view};

const Q: f64 = 1024.0;

fn ring(points: &[(f64, f64)]) -> Vec<GridPoint> {
    points.iter().map(|&(x, y)| GridPoint::new((x * Q).round() as i64, (y * Q).round() as i64)).collect()
}

/// The signed area of `poly` clipped to the unit square at `p` (Sutherland–Hodgman against each
/// side, then the shoelace formula): exact for any ring, convex or not, since clipping against a
/// convex window keeps the signed area of the part inside.
fn clipped_area(poly: &[[f64; 2]], p: [f64; 2]) -> f64 {
    let mut pts: Vec<[f64; 2]> = poly.to_vec();
    let sides: [(usize, f64, bool); 4] = [(0, p[0], true), (0, p[0] + 1.0, false), (1, p[1], true), (1, p[1] + 1.0, false)];
    for (axis, at, keep_above) in sides {
        let inside = |v: &[f64; 2]| if keep_above { v[axis] >= at } else { v[axis] <= at };
        let mut out = Vec::new();
        for i in 0..pts.len() {
            let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
            if inside(&a) {
                out.push(a);
            }
            if inside(&a) != inside(&b) {
                let t = (at - a[axis]) / (b[axis] - a[axis]);
                out.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
            }
        }
        pts = out;
        if pts.is_empty() {
            return 0.0;
        }
    }
    (0..pts.len()).map(|i| pts[i][0] * pts[(i + 1) % pts.len()][1] - pts[(i + 1) % pts.len()][0] * pts[i][1]).sum::<f64>() / 2.0
}

/// The exact composed opacity of every pixel of `fill` (canonical rings: winding 0 or ±1), rounded.
fn exact(fill: &AreaFill, view: &WetView, w: u32, h: u32) -> Vec<u8> {
    let o = view.origin();
    let s = view.quanta_per_px();
    let levels: Vec<(Vec<Vec<[f64; 2]>>, f64)> = fill
        .levels()
        .iter()
        .map(|l| (l.rings().iter().map(|r| r.iter().map(|p| [(p.x as f64 - o[0]) / s, (p.y as f64 - o[1]) / s]).collect()).collect(), l.opacity()))
        .collect();
    let mut out = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            let p = [f64::from(x), f64::from(y)];
            let clear: f64 = levels.iter().map(|(rings, op)| 1.0 - op * rings.iter().map(|r| clipped_area(r, p)).sum::<f64>().abs().min(1.0)).product();
            out.push(((1.0 - clear) * 255.0).round() as u8);
        }
    }
    out
}

fn worst(a: &[u8], b: &[u8]) -> u8 {
    a.iter().zip(b).map(|(x, y)| x.abs_diff(*y)).max().unwrap_or(0)
}

/// A square with a square hole, a thin sliver, a needle and an octagon: canonical rings (outer
/// counter-clockwise, holes clockwise, as `geom` keeps them), at positions off the pixel grid, in
/// two levels, the second inside the first.
pub fn shapes() -> AreaFill {
    let outer = ring(&[(4.3, 4.6), (4.3, 30.2), (40.7, 30.2), (40.7, 4.6)]);
    let hole = ring(&[(12.1, 9.9), (31.45, 9.9), (31.45, 22.3), (12.1, 22.3)]);
    let sliver = ring(&[(46.2, 3.0), (46.55, 3.0), (60.0, 33.4), (59.6, 33.4)]);
    let needle = ring(&[(5.0, 40.0), (70.0, 43.1), (5.0, 40.9)]);
    let octagon: Vec<(f64, f64)> = (0..8)
        .map(|k| fantasymapcraft_base::canon::canon_sin_cos(k as f64 * std::f64::consts::FRAC_PI_4))
        .map(|(s, c)| (55.33 + 9.7 * c, 17.71 + 9.7 * s))
        .collect();
    let deep = ring(&[(6.6, 6.2), (6.6, 28.0), (10.4, 28.0), (10.4, 6.2)]);
    AreaFill::new(
        vec![AreaLevel::new(vec![outer, hole, sliver, needle, ring(&octagon)], 0.35).unwrap(), AreaLevel::new(vec![deep], 0.7).unwrap()],
        FillRule::NonZero,
    )
    .unwrap()
}

fn overlay(gpu: &Gpu, view: WetView, w: u32, h: u32) -> WetOverlay {
    WetOverlay::new(gpu, ObjectId::from_raw(5).unwrap(), w, h, view).unwrap()
}

#[test]
fn gpu_area_fill_equals_the_exact_area() {
    let Some(gpu) = gpu("gpu_area_fill_equals_the_exact_area") else { return };
    let fill = shapes();
    // One map unit to the pixel, three pixels to it with the view off the grid, and a quarter.
    for (origin, qpp, w, h) in [([0.0, 0.0], Q, 80, 50), ([-1.7 * Q, 2.3 * Q], Q / 3.0, 240, 140), ([0.0, 0.0], 4.0 * Q, 20, 13)] {
        let view = WetView::new(origin, qpp).unwrap();
        let mut o = overlay(&gpu, view, w, h);
        o.update_area_fill(&gpu, Some(fill.clone())).unwrap();
        let got = o.read_area(&gpu).unwrap();
        let want = exact(&fill, &view, w, h);
        let partial = want.iter().filter(|v| **v > 0 && **v < 255).count();
        assert!(partial > 50, "the shapes cross many pixels");
        // The exact area rounded once, against the GPU's f32 sum rounded once: one step.
        let d = worst(&got, &want);
        assert!(d <= 1, "at {qpp} quanta a pixel: the GPU's coverage is {d}/255 from the exact area");
        assert!(worst(&got, &area::reference(&fill, &view, w, h).unwrap()) <= 1, "the CPU reference of the pass");
        // The area layer is what the overlay shows, nothing else being drawn.
        assert_eq!(o.read_coverage(&gpu).unwrap(), got);
    }
    // Two rings turning the same way: nonzero fills inside both, even-odd leaves the inner one a
    // hole.
    let square = ring(&[(2.0, 2.0), (2.0, 10.0), (10.0, 10.0), (10.0, 2.0)]);
    let inner = ring(&[(4.0, 4.0), (4.0, 8.0), (8.0, 8.0), (8.0, 4.0)]);
    let view = WetView::new([0.0, 0.0], Q).unwrap();
    for (rule, centre) in [(FillRule::NonZero, 255), (FillRule::EvenOdd, 0)] {
        let fill = AreaFill::new(vec![AreaLevel::new(vec![square.clone(), inner.clone()], 1.0).unwrap()], rule).unwrap();
        let mut o = overlay(&gpu, view, 12, 12);
        o.update_area_fill(&gpu, Some(fill)).unwrap();
        let got = o.read_area(&gpu).unwrap();
        assert_eq!((got[3 * 12 + 3], got[5 * 12 + 5]), (255, centre), "{rule:?}: between the rings and inside both");
    }
}

#[test]
fn gpu_area_fill_is_the_same_far_from_the_origin_and_for_any_ring_order() {
    let Some(gpu) = gpu("gpu_area_fill_is_the_same_far_from_the_origin_and_for_any_ring_order") else { return };
    let fill = shapes();
    let view = WetView::new([-0.5 * Q, 0.25 * Q], Q / 2.0).unwrap();
    let mut o = overlay(&gpu, view, 160, 100);
    o.update_area_fill(&gpu, Some(fill.clone())).unwrap();
    let near = o.read_area(&gpu).unwrap();
    // The same fill moved near the largest map's edge, and the view with it.
    let shift = (1i64 << 40, -(1i64 << 40) + 12_345);
    let moved: Vec<AreaLevel> = fill
        .levels()
        .iter()
        .map(|l| {
            let mut rings: Vec<Vec<GridPoint>> = l.rings().iter().map(|r| r.iter().map(|p| GridPoint::new(p.x + shift.0, p.y + shift.1)).collect()).collect();
            rings.reverse();
            AreaLevel::new(rings, l.opacity()).unwrap()
        })
        .collect();
    let far_view = WetView::new([view.origin()[0] + shift.0 as f64, view.origin()[1] + shift.1 as f64], view.quanta_per_px()).unwrap();
    let mut far = overlay(&gpu, far_view, 160, 100);
    far.update_area_fill(&gpu, Some(AreaFill::new(moved, FillRule::NonZero).unwrap())).unwrap();
    assert_eq!(far.read_area(&gpu).unwrap(), near, "far from the origin, rings reversed: the same bytes");
}

/// How far the wave is moved (quanta), so it crosses tile lines.
const SHIFT: [i64; 2] = [100 * 1024, 60 * 1024];

/// The wave's view at `zoom`, moved with it.
fn view_at(zoom: f64) -> (WetView, u32, u32) {
    let (v, w, h) = wave_view(zoom);
    (WetView::new([v.origin()[0] - SHIFT[0] as f64, v.origin()[1] - SHIFT[1] as f64], v.quanta_per_px()).unwrap(), w, h)
}

/// A finished wave stroke of `recipe` on a lattice overlay in `view`, and its tiles with ink.
fn stroke(gpu: &Gpu, recipe: &fantasymapcraft_brush_model::Recipe, view: WetView, w: u32, h: u32) -> (WetOverlay, Vec<(MapTile, Vec<MultiPolygon>)>) {
    stroke_with(gpu, recipe, view, w, h, true)
}

/// The same, finished or with its last knots provisional (in scratch pages, which also hold
/// stable ink in their cells).
fn stroke_with(
    gpu: &Gpu,
    recipe: &fantasymapcraft_brush_model::Recipe,
    view: WetView,
    w: u32,
    h: u32,
    finished: bool,
) -> (WetOverlay, Vec<(MapTile, Vec<MultiPolygon>)>) {
    let mut s = sampler(recipe);
    let look = LatticeLook::new(s.look(), BUDGET).unwrap();
    let mut o = overlay(gpu, view, w, h);
    // The wave moved across the tile lines through the map's origin.
    let all: Vec<_> = wave(48).into_iter().map(|k| fantasymapcraft_brush_model::Knot { x: k.x - SHIFT[0], y: k.y - SHIFT[1], ..k }).collect();
    let frame = if finished {
        s.push(&all, &[], None).unwrap();
        s.finish(None).unwrap()
    } else {
        s.push(&all[..40], &all[40..], None).unwrap()
    };
    let dirty = s.store_mut().drain_dirty();
    o.update_lattice(gpu, &LatticeUpdate::of_sampler(&look, &s, &frame, &dirty)).unwrap();
    let brush_look: &Look = s.look();
    let budget = DryBudget::of(&recipe.budget);
    let tiles = tiles_reading(s.store().pages().map(|(k, _)| k), brush_look.pitch())
        .into_iter()
        .map(|t| {
            let shapes = ink_shapes(s.store(), brush_look, t, &Limits::default(), &budget).unwrap();
            (t, shapes.levels.into_iter().map(|l| l.shape).collect())
        })
        .filter(|(_, l): &(MapTile, Vec<MultiPolygon>)| l.iter().any(|s| !s.is_empty()))
        .collect();
    (o, tiles)
}

fn dry_all(gpu: &Gpu, o: &mut WetOverlay, tiles: &[(MapTile, Vec<MultiPolygon>)]) {
    let refs: Vec<(MapTile, &[MultiPolygon])> = tiles.iter().map(|(t, s)| (*t, s.as_slice())).collect();
    o.update_dry_tiles(gpu, &refs, &[]).unwrap();
}

#[test]
fn gpu_dry_tiles_draw_their_contours_by_area_for_any_order_and_batching() {
    let Some(gpu) = gpu("gpu_dry_tiles_draw_their_contours_by_area_for_any_order_and_batching") else { return };
    for (name, recipe) in [("solid-rough", solid_rough()), ("dry", dry())] {
        let (view, w, h) = view_at(1.0);
        let (mut once, tiles) = stroke(&gpu, &recipe, view, w, h);
        let lattice = once.read_coverage(&gpu).unwrap();
        assert!(tiles.len() >= 2, "{name}: the wave crosses tiles");
        dry_all(&gpu, &mut once, &tiles);
        let dried = once.read_coverage(&gpu).unwrap();
        // Every tile with ink is dry, so the overlay shows the contours alone, by exact area.
        let LatticeLookLevels(opacities) = levels_of(&recipe);
        let fill = AreaFill::new(
            opacities
                .iter()
                .enumerate()
                .map(|(k, op)| AreaLevel::new(tiles.iter().flat_map(|(_, s)| s[k].rings().map(|r| r.points().to_vec())).collect(), *op).unwrap())
                .collect(),
            FillRule::NonZero,
        )
        .unwrap();
        let d = worst(&dried, &exact(&fill, &view, w, h));
        assert!(d <= 1, "{name}: the dried tiles are {d}/255 from the exact area of their contours");
        assert_ne!(dried, lattice, "{name}: the contours replace the lattice");
        // One tile at a time, in reverse order, and in two batches: the same bytes.
        let (mut one_by_one, _) = stroke(&gpu, &recipe, view, w, h);
        for t in tiles.iter().rev() {
            one_by_one.update_dry_tiles(&gpu, &[(t.0, t.1.as_slice())], &[]).unwrap();
        }
        assert_eq!(one_by_one.read_coverage(&gpu).unwrap(), dried, "{name}: one tile at a time");
        let (mut batches, _) = stroke(&gpu, &recipe, view, w, h);
        let half = tiles.len() / 2;
        dry_all(&gpu, &mut batches, &tiles[half..]);
        dry_all(&gpu, &mut batches, &tiles[..half]);
        assert_eq!(batches.read_coverage(&gpu).unwrap(), dried, "{name}: in two batches");
        // Re-wetting every tile gives the lattice back exactly; drying again, the contours.
        let keys: Vec<MapTile> = tiles.iter().map(|(t, _)| *t).collect();
        once.update_dry_tiles(&gpu, &[], &keys).unwrap();
        assert_eq!(once.read_coverage(&gpu).unwrap(), lattice, "{name}: re-wet");
        // Some tiles dry and some wet: each shows its own, and the dry ones lose their lattice.
        dry_all(&gpu, &mut once, &tiles[..1]);
        let mixed = once.read_coverage(&gpu).unwrap();
        assert!(mixed != lattice && mixed != dried, "{name}: one tile dry, the others wet");
        dry_all(&gpu, &mut once, &tiles);
        assert_eq!(once.read_coverage(&gpu).unwrap(), dried, "{name}: dried again");
        // With a provisional tail, re-wetting gives back the stable ink the tail layer holds in
        // the scratch pages' cells too.
        let (mut open, tiles) = stroke_with(&gpu, &recipe, view, w, h, false);
        let lattice = open.read_coverage(&gpu).unwrap();
        dry_all(&gpu, &mut open, &tiles);
        let keys: Vec<MapTile> = tiles.iter().map(|(t, _)| *t).collect();
        open.update_dry_tiles(&gpu, &[], &keys).unwrap();
        assert_eq!(open.read_coverage(&gpu).unwrap(), lattice, "{name}: re-wet under a tail");
    }
}

/// Each level's opacity of a recipe's look at full ink.
struct LatticeLookLevels(Vec<f64>);

fn levels_of(recipe: &fantasymapcraft_brush_model::Recipe) -> LatticeLookLevels {
    let look = LatticeLook::new(sampler(recipe).look(), BUDGET).unwrap();
    LatticeLookLevels((0..look.levels().len()).map(|k| look.level_opacity(k)).collect())
}

#[test]
fn gpu_dry_tiles_after_a_view_change_equal_those_drawn_at_that_view() {
    let Some(gpu) = gpu("gpu_dry_tiles_after_a_view_change_equal_those_drawn_at_that_view") else { return };
    for recipe in [solid_rough(), dry()] {
        let (view, w, h) = view_at(1.0);
        let (mut drawn, tiles) = stroke(&gpu, &recipe, view, w, h);
        dry_all(&gpu, &mut drawn, &tiles);
        // Four times closer, about the wave's middle, off the pixel grid.
        let zoomed = WetView::new([(70.3 - 100.0) * Q, (31.7 - 60.0) * Q], Q / 4.0).unwrap();
        drawn.set_view(&gpu, zoomed).unwrap();
        let (mut fresh, _) = stroke(&gpu, &recipe, zoomed, w, h);
        dry_all(&gpu, &mut fresh, &tiles);
        assert_eq!(drawn.read_coverage(&gpu).unwrap(), fresh.read_coverage(&gpu).unwrap(), "a view change draws what a fresh overlay draws there");
        assert!(fresh.read_coverage(&gpu).unwrap().iter().any(|v| *v > 0), "the zoomed view shows ink");
    }
}

#[test]
fn gpu_area_refusals_leave_the_overlay_usable() {
    let Some(gpu) = gpu("gpu_area_refusals_leave_the_overlay_usable") else { return };
    let explained = |e: GpuError| assert!(!e.message().english().is_empty());
    explained(AreaLevel::new(Vec::new(), 1.5).unwrap_err());
    explained(AreaLevel::new(Vec::new(), f64::NAN).unwrap_err());
    explained(AreaFill::new(vec![AreaLevel::new(Vec::new(), 1.0).unwrap(); 9], FillRule::NonZero).unwrap_err());
    // A comb with more teeth in one pixel row than a fragment may sum.
    let teeth = MAX_ROW_EDGES as usize / 2 + 8;
    let mut comb = vec![(0.0, 0.0)];
    for k in 0..teeth {
        let x = k as f64 * 0.01;
        comb.extend([(x, 4.0), (x + 0.005, 4.0), (x + 0.005, 0.5)]);
    }
    comb.push((teeth as f64 * 0.01, 0.0));
    let too_dense = AreaFill::new(vec![AreaLevel::new(vec![ring(&comb)], 1.0).unwrap()], FillRule::NonZero).unwrap();
    let view = WetView::new([0.0, 0.0], Q).unwrap();
    let mut o = overlay(&gpu, view, 80, 50);
    o.update_area_fill(&gpu, Some(shapes())).unwrap();
    let before = o.read_coverage(&gpu).unwrap();
    explained(o.update_area_fill(&gpu, Some(too_dense)).unwrap_err());
    // Dry tiles need a lattice look.
    explained(o.update_dry_tiles(&gpu, &[], &[]).unwrap_err());
    assert_eq!(o.read_coverage(&gpu).unwrap(), before, "a refused fill leaves the layer as it was");
    // A lattice stroke takes no area fill, and no tile with the wrong number of levels.
    let (wv, w, h) = view_at(1.0);
    let (mut lattice, tiles) = stroke(&gpu, &dry(), wv, w, h);
    let shown = lattice.read_coverage(&gpu).unwrap();
    explained(lattice.update_area_fill(&gpu, Some(shapes())).unwrap_err());
    let (t, levels) = &tiles[0];
    explained(lattice.update_dry_tiles(&gpu, &[(*t, &levels[..1])], &[]).unwrap_err());
    assert_eq!(lattice.read_coverage(&gpu).unwrap(), shown, "refusals leave the stroke as it was");
    dry_all(&gpu, &mut lattice, &tiles);
    assert_ne!(lattice.read_coverage(&gpu).unwrap(), shown, "and it still dries");
}

/// A lattice of `value` at every point over `[x0, x1) × [y0, y1)` map units, for `recipe`'s pitch.
fn constant_grid(recipe: &fantasymapcraft_brush_model::Recipe, value: f32, x: (f64, f64), y: (f64, f64)) -> (fantasymapcraft_marks::SampleGrid, Look) {
    let s = sampler(recipe);
    let look = s.look().clone();
    let h = f64::from(look.pitch());
    let mut grid = fantasymapcraft_marks::SampleGrid::new();
    for i in (x.0 * Q / h) as i64..=(x.1 * Q / h) as i64 {
        for j in (y.0 * Q / h) as i64..=(y.1 * Q / h) as i64 {
            assert!(grid.set(i, j, value));
        }
    }
    (grid, look)
}

/// The overlay's coverage composited by the compositor as a white target run over transparent:
/// its alpha, one byte a pixel.
fn composited(gpu: &Gpu, o: &WetOverlay) -> Vec<u8> {
    use fantasymapcraft_derive::RunKind;
    use fantasymapcraft_gpu::{Compositor, Frame, TargetRun, TileAtlas, read_back, target_texture};
    let run = TargetRun::new(RunKind::Target(o.target()), fantasymapcraft_brush_model::Mode::Add, [255; 4], false).unwrap();
    let frame = Frame::new(o.width(), o.height(), Some([0; 4]), None, vec![run.into()]).unwrap();
    let target = target_texture(gpu, o.width(), o.height(), wgpu::TextureFormat::Rgba8Unorm).unwrap();
    let atlas = TileAtlas::new(gpu, 1).unwrap();
    Compositor::new(gpu, wgpu::TextureFormat::Rgba8Unorm).unwrap().draw(gpu, &atlas, &[o], &frame, &target).unwrap();
    read_back(gpu, target.texture()).unwrap().rgba().chunks(4).map(|p| p[3]).collect()
}

#[test]
fn gpu_a_tile_line_through_a_pixel_neither_gaps_nor_darkens_constant_ink() {
    let Some(gpu) = gpu("gpu_a_tile_line_through_a_pixel_neither_gaps_nor_darkens_constant_ink") else { return };
    // Ink of one value over a square across the tile line x = 256 map units: opaque (Solid-rough,
    // one level) and two translucent levels over each other (Dry at full deposit).
    for (name, recipe) in [("solid-rough", solid_rough()), ("dry", dry())] {
        let (grid, look) = constant_grid(&recipe, 1.0, (200.0, 312.0), (10.0, 70.0));
        let wet_look = LatticeLook::new(&look, BUDGET).unwrap();
        let budget = DryBudget::of(&recipe.budget);
        let tiles: Vec<(MapTile, Vec<MultiPolygon>)> = [MapTile { x: 0, y: 0 }, MapTile { x: 1, y: 0 }]
            .into_iter()
            .map(|t| (t, ink_shapes(&grid, &look, t, &Limits::default(), &budget).unwrap().levels.into_iter().map(|l| l.shape).collect()))
            .collect();
        // Views whose pixels the tile line cuts at a fraction (and one at a whole pixel), at three
        // scales.
        for (origin_x, qpp) in [(0.37 * Q, Q), (0.81 * Q, Q / 3.0), (0.5 * Q, 2.5 * Q), (0.0, Q)] {
            let view = WetView::new([200.0 * Q + origin_x, 20.0 * Q], qpp).unwrap();
            let (w, h) = (((100.0 * Q) / qpp) as u32, ((40.0 * Q) / qpp) as u32);
            let mut o = overlay(&gpu, view, w, h);
            let update =
                LatticeUpdate { look: &wet_look, stable: &grid, dirty: &[], scratch: Vec::new(), flat: Vec::new(), tolerance: fantasymapcraft_base::Mu(0.25) };
            o.update_lattice(&gpu, &update).unwrap();
            let wet = o.read_coverage(&gpu).unwrap();
            dry_all(&gpu, &mut o, &tiles[..1]);
            let half = o.read_coverage(&gpu).unwrap();
            dry_all(&gpu, &mut o, &tiles);
            let dried = o.read_coverage(&gpu).unwrap();
            // Every pixel of the square's inside is the same ink, wet, dry or cut by the line.
            let (lo, hi) = (wet.iter().min().unwrap(), dried.iter().min().unwrap());
            for (state, cov) in [("wet", &wet), ("half dry", &half), ("dry", &dried)] {
                let (min, max) = (cov.iter().min().unwrap(), cov.iter().max().unwrap());
                assert!(max - min <= 1, "{name} at {qpp} quanta a pixel, {state}: from {min} to {max} inside the ink");
                assert!(min.abs_diff(*lo) <= 1 && min.abs_diff(*hi) <= 1, "{name}, {state}: {min} against wet {lo} and dry {hi}");
            }
            if name == "solid-rough" {
                assert_eq!(*lo, 255, "opaque ink");
            }
            // The compositor takes the layers as `combine` does.
            let shown = composited(&gpu, &o);
            dry_all(&gpu, &mut o, &[]);
            assert!(shown.iter().zip(&dried).all(|(a, b)| a.abs_diff(*b) <= 1), "{name}: the compositor against read_coverage");
            o.update_dry_tiles(&gpu, &[], &[tiles[1].0]).unwrap();
            let shown = composited(&gpu, &o);
            assert!(shown.iter().zip(&half).all(|(a, b)| a.abs_diff(*b) <= 1), "{name}: the compositor on the half-dry frame");
        }
    }
}

#[test]
fn gpu_an_area_fill_and_a_lattice_stroke_do_not_share_an_overlay() {
    let Some(gpu) = gpu("gpu_an_area_fill_and_a_lattice_stroke_do_not_share_an_overlay") else { return };
    let recipe = solid_rough();
    let s = sampler(&recipe);
    let look = LatticeLook::new(s.look(), BUDGET).unwrap();
    let (grid, _) = constant_grid(&recipe, 1.0, (20.0, 40.0), (20.0, 40.0));
    let update = LatticeUpdate { look: &look, stable: &grid, dirty: &[], scratch: Vec::new(), flat: Vec::new(), tolerance: fantasymapcraft_base::Mu(0.25) };
    let view = WetView::new([0.0, 0.0], Q).unwrap();
    // A fill first: the lattice stroke is refused, and the fill stays, also after a redraw at the
    // same view.
    let mut o = overlay(&gpu, view, 80, 50);
    o.update_area_fill(&gpu, Some(shapes())).unwrap();
    let filled = o.read_coverage(&gpu).unwrap();
    assert!(o.update_lattice(&gpu, &update).is_err(), "a lattice stroke over a fill");
    o.set_view(&gpu, view).unwrap();
    assert_eq!(o.read_coverage(&gpu).unwrap(), filled, "the fill survives a redraw");
    // After a clear the stroke is admitted, and a fill is refused over it; a redraw keeps it.
    o.clear(&gpu).unwrap();
    o.update_lattice(&gpu, &update).unwrap();
    let stroke = o.read_coverage(&gpu).unwrap();
    assert!(stroke.contains(&255) && stroke != filled);
    assert!(o.update_area_fill(&gpu, Some(shapes())).is_err(), "a fill over a lattice stroke");
    o.set_view(&gpu, view).unwrap();
    assert_eq!(o.read_coverage(&gpu).unwrap(), stroke, "the stroke survives a redraw");
}

/// A rectangle `[x0, x1] × [y0, y1]` in map units as a region.
fn rect_region(x0: f64, y0: f64, x1: f64, y1: f64) -> MultiPolygon {
    use fantasymapcraft_geom::{Polygon, Ring};
    let r = Ring::new(ring(&[(x0, y0), (x1, y0), (x1, y1), (x0, y1)]), &Limits::default()).unwrap();
    MultiPolygon::new([Polygon::new(r.with_winding(fantasymapcraft_geom::Winding::CounterClockwise), [])])
}

/// An overlay in `view` (`w × h`) holding a lattice stroke of `recipe` from `grid`, with tile
/// (0, 0) dried with `shapes` (one per level).
fn mixed(
    gpu: &Gpu,
    recipe: &fantasymapcraft_brush_model::Recipe,
    grid: &fantasymapcraft_marks::SampleGrid,
    view: WetView,
    w: u32,
    h: u32,
    shapes: Vec<MultiPolygon>,
) -> WetOverlay {
    let look = LatticeLook::new(sampler(recipe).look(), BUDGET).unwrap();
    let mut o = overlay(gpu, view, w, h);
    let update = LatticeUpdate { look: &look, stable: grid, dirty: &[], scratch: Vec::new(), flat: Vec::new(), tolerance: fantasymapcraft_base::Mu(0.25) };
    o.update_lattice(gpu, &update).unwrap();
    o.update_dry_tiles(gpu, &[(MapTile { x: 0, y: 0 }, shapes.as_slice())], &[]).unwrap();
    o
}

#[test]
fn gpu_a_tile_line_pixel_with_partial_levels_stays_within_the_stated_bound() {
    let Some(gpu) = gpu("gpu_a_tile_line_pixel_with_partial_levels_stays_within_the_stated_bound") else { return };
    // The tile line x = 256 halves pixel 55; no lattice ink. Levels cover [254.75, 255.75]: three
    // quarters of pixel 54 (wholly dried) and half of pixel 55's dried part.
    let view = WetView::new([200.5 * Q, 0.0], Q).unwrap();
    let empty = fantasymapcraft_marks::SampleGrid::new();
    let band = || rect_region(254.75, 10.0, 255.75, 30.0);
    let quantised = |v: f64| (v * 255.0).round();
    // One level (Solid-rough): exact, C10's rule and the integral alike.
    let o = mixed(&gpu, &solid_rough(), &empty, view, 100, 40, vec![band()]);
    let got = o.read_coverage(&gpu).unwrap();
    let px = |x: usize| f64::from(got[20 * 100 + x]);
    assert!((px(54) - quantised(0.75)).abs() <= 1.0 && (px(55) - quantised(0.25)).abs() <= 1.0, "one level: {} and {}", px(54), px(55));
    // Two coincident levels at 0.35 and 0.7 (Dry): a wholly dried pixel is C10's rule; the tile line
    // pixel lies within G = Σ a − (1 − Π (1 − a)) of C10's rule and of the integral of each point.
    let o = mixed(&gpu, &dry(), &empty, view, 100, 40, vec![band(), band()]);
    let got = o.read_coverage(&gpu).unwrap();
    let px = |x: usize| f64::from(got[20 * 100 + x]);
    let c10 = |c: f64| 1.0 - (1.0 - 0.35 * c) * (1.0 - 0.7 * c);
    let g = 0.35 + 0.7 - c10(1.0);
    assert!((px(54) - quantised(c10(0.75))).abs() <= 1.0, "wholly dried: {} against {}", px(54), quantised(c10(0.75)));
    let (whole, integral) = (c10(0.25), 0.25 * c10(1.0));
    for want in [whole, integral] {
        assert!((px(55) / 255.0 - want).abs() <= g + 1.0 / 255.0, "the tile line pixel {} is more than G from {want}", px(55));
    }
    // It is neither: the rule composes the dried part's own coverage (half of it, at 0.5).
    assert!((px(55) - quantised(0.5 * c10(0.5))).abs() <= 1.0, "the documented rule: {}", px(55));
}

#[test]
fn gpu_different_ink_on_the_two_sides_of_a_tile_line_including_a_sliver() {
    let Some(gpu) = gpu("gpu_different_ink_on_the_two_sides_of_a_tile_line_including_a_sliver") else { return };
    let recipe = solid_rough();
    // The dried tile (0, 0) all ink up to the line, the lattice (wet) empty near it; then the
    // dried tile empty and the lattice all ink from the line on.
    let dried_ink = || vec![rect_region(150.0, 0.0, 256.0, 60.0)];
    let (wet_far, _) = constant_grid(&recipe, 1.0, (262.0, 312.0), (0.0, 60.0));
    let (wet_near, _) = constant_grid(&recipe, 1.0, (256.0, 312.0), (0.0, 60.0));
    // Pixel 55 spans [255.04, 256.04] (every sample dried, a 0.04 sliver wet), then [255.5, 256.5].
    for (origin, fraction) in [(200.04, 0.96), (200.5, 0.5)] {
        let view = WetView::new([origin * Q, 0.0], Q).unwrap();
        let o = mixed(&gpu, &recipe, &wet_far, view, 100, 40, dried_ink());
        let got = o.read_coverage(&gpu).unwrap();
        let want = (fraction * 255.0f64).round();
        assert!((f64::from(got[20 * 100 + 55]) - want).abs() <= 1.0, "dried ink beside an empty wet part ({fraction}): {}", got[20 * 100 + 55]);
        assert!(composited(&gpu, &o).iter().zip(&got).all(|(a, b)| a.abs_diff(*b) <= 1), "the compositor, ({fraction})");
        let o = mixed(&gpu, &recipe, &wet_near, view, 100, 40, vec![MultiPolygon::empty()]);
        let got = o.read_coverage(&gpu).unwrap();
        let want = ((1.0 - fraction) * 255.0f64).round();
        assert!((f64::from(got[20 * 100 + 55]) - want).abs() <= 1.0, "an empty dried part beside wet ink ({fraction}): {}", got[20 * 100 + 55]);
        assert!(composited(&gpu, &o).iter().zip(&got).all(|(a, b)| a.abs_diff(*b) <= 1), "the compositor, ({fraction})");
    }
}

#[test]
fn gpu_a_sliver_borrows_at_most_its_bound_from_ink_beside_the_pixel() {
    let Some(gpu) = gpu("gpu_a_sliver_borrows_at_most_its_bound_from_ink_beside_the_pixel") else { return };
    let recipe = solid_rough();
    let cap = fantasymapcraft_gpu::wet::SLIVER_CAP;
    // Codex's case: pixel 55 spans [255.04, 256.04], the tile line at 256 leaves a 0.04 sliver
    // wet with no sample in it; nothing is drawn in the pixel (the dried tile empty, the lattice's
    // ink starting at 256.34, beyond it), but the right neighbour's samples are mostly inked.
    let view = WetView::new([200.04 * Q, 0.0], Q).unwrap();
    let (beyond, _) = constant_grid(&recipe, 1000.0, (256.4, 312.0), (0.0, 60.0));
    let o = mixed(&gpu, &recipe, &beyond, view, 100, 40, vec![MultiPolygon::empty()]);
    for (how, got) in [("read back", o.read_coverage(&gpu).unwrap()), ("composited", composited(&gpu, &o))] {
        let (p, right) = (f64::from(got[20 * 100 + 55]), f64::from(got[20 * 100 + 56]));
        assert!(right > 100.0, "{how}: the neighbour is inked ({right})");
        // The sliver term: at most min(1 − A, 1/16) of ink borrowed into a pixel with none.
        assert!(p > 0.0 && p <= (0.04f64.min(cap) * 255.0).ceil() + 1.0, "{how}: {p} borrowed into an empty pixel");
    }
    // A corner: tiles (1, 0), (0, 1) and (1, 1) dried and fully inked, tile (0, 0) wet and empty;
    // pixel (55, 55) spans [255.0625, 256.0625] × [255.8125, 256.8125], so its wet corner,
    // [255.0625, 256) × [255.8125, 256), is 45/256 of it and holds no sample.
    let view = WetView::new([200.0625 * Q, 200.8125 * Q], Q).unwrap();
    let look = LatticeLook::new(sampler(&recipe).look(), BUDGET).unwrap();
    let mut o = overlay(&gpu, view, 100, 100);
    let empty = fantasymapcraft_marks::SampleGrid::new();
    let update = LatticeUpdate { look: &look, stable: &empty, dirty: &[], scratch: Vec::new(), flat: Vec::new(), tolerance: fantasymapcraft_base::Mu(0.25) };
    o.update_lattice(&gpu, &update).unwrap();
    let full = |tx: f64, ty: f64| vec![rect_region(tx, ty, tx + 256.0, ty + 256.0)];
    let (a, b, c) = (full(256.0, 0.0), full(0.0, 256.0), full(256.0, 256.0));
    o.update_dry_tiles(&gpu, &[(MapTile { x: 1, y: 0 }, a.as_slice()), (MapTile { x: 0, y: 1 }, b.as_slice()), (MapTile { x: 1, y: 1 }, c.as_slice())], &[])
        .unwrap();
    let truth = 1.0 - 45.0 / 256.0;
    for (how, got) in [("read back", o.read_coverage(&gpu).unwrap()), ("composited", composited(&gpu, &o))] {
        let p = f64::from(got[55 * 100 + 55]) / 255.0;
        // An edge pixel (ink stops at the tile lines): within its remainder's area of the truth,
        // and the estimate moved from the dried part's value by at most the cap.
        assert!((p - truth).abs() <= 45.0 / 256.0 + 1.0 / 255.0 && (1.0 - p) <= cap + 1.0 / 255.0, "{how}: the corner pixel {p}");
    }
}

#[test]
fn a_sliver_on_constant_ink_moves_at_most_a_sixteenth_whatever_its_neighbour() {
    use fantasymapcraft_gpu::wet::{SLIVER_CAP, combine};
    // A pixel all ink, every sample dried, a 45/256 corner wet (side 8: up and left), beside an
    // empty neighbour: the borrowed estimate moves it by at most the cap, not by the corner's area.
    let a = (255.0f64 * (1.0 - 45.0 / 256.0)).round() as u8;
    let at = |x: i64, y: i64| match (x, y) {
        (1, 1) => Some(([255; 8], [255, a, 255, 8])),
        (0, 0) => Some(([0; 8], [0; 4])),
        _ => None,
    };
    let got = f64::from(combine(at, 1, 1));
    assert!(255.0 - got <= SLIVER_CAP * 255.0 + 1.0 && got < 255.0, "{got}");
    // With no neighbour on that side, the dried part's value.
    assert_eq!(combine(|x, y| at(x, y).filter(|_| (x, y) == (1, 1)), 1, 1), 255);
}

#[test]
fn gpu_a_sliver_between_diagonal_dried_tiles_keeps_the_cap() {
    let Some(gpu) = gpu("gpu_a_sliver_between_diagonal_dried_tiles_keeps_the_cap") else { return };
    // Tiles (1, 0) and (0, 1) dried and fully inked, (0, 0) and (1, 1) wet and empty. Pixel
    // (55, 55) has the tiles' corner at (209/256, 47/256) of it, so every sample lies in the dried
    // diagonal while the two wet corners together are 9823/32768 of the pixel (Codex's case; the
    // largest possible is just under 78/256).
    let recipe = solid_rough();
    let cap = fantasymapcraft_gpu::wet::SLIVER_CAP;
    let (x, y) = (209.0 / 256.0, 47.0 / 256.0);
    let view = WetView::new([(201.0 - x) * Q, (201.0 - y) * Q], Q).unwrap();
    let look = LatticeLook::new(sampler(&recipe).look(), BUDGET).unwrap();
    let mut o = overlay(&gpu, view, 100, 100);
    let empty = fantasymapcraft_marks::SampleGrid::new();
    let update = LatticeUpdate { look: &look, stable: &empty, dirty: &[], scratch: Vec::new(), flat: Vec::new(), tolerance: fantasymapcraft_base::Mu(0.25) };
    o.update_lattice(&gpu, &update).unwrap();
    let (a, b) = (vec![rect_region(256.0, 0.0, 512.0, 256.0)], vec![rect_region(0.0, 256.0, 256.0, 512.0)]);
    o.update_dry_tiles(&gpu, &[(MapTile { x: 1, y: 0 }, a.as_slice()), (MapTile { x: 0, y: 1 }, b.as_slice())], &[]).unwrap();
    let remainder = x * y + (1.0 - x) * (1.0 - y);
    assert!((remainder - 9823.0 / 32768.0).abs() < 1e-9);
    for (how, got) in [("read back", o.read_coverage(&gpu).unwrap()), ("composited", composited(&gpu, &o))] {
        let p = f64::from(got[55 * 100 + 55]) / 255.0;
        // The estimate moves the pixel at most the cap from the dried part's value (all ink), and
        // the pixel, an edge pixel, lies within its remainder of the truth.
        assert!(1.0 - p <= cap + 1.0 / 255.0 && 1.0 - p > 0.0, "{how}: {p}");
        assert!((p - (1.0 - remainder)).abs() <= remainder + 1.0 / 255.0, "{how}: {p}");
    }
}
