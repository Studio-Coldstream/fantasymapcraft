//! The CPU reference: coverage, order, groups, strokes, bands against tiles, cancellation.

use std::sync::atomic::{AtomicU64, Ordering};

use fantasymapcraft_base::Quanta;
use fantasymapcraft_derive::{Backend, CancelToken, Defs, Item, NoProgress, Paint, PathStyle, Progress, RenderError, Target};
use fantasymapcraft_doc::CoreKind;
use fantasymapcraft_render::{BAND_ROWS, CpuBackend, MAX_PREVIEW_SIDE, PixelRect, Raster, TILE};

use super::*;

const CLEAR: [u8; 4] = [0, 0, 0, 0];

#[test]
fn a_fill_covers_its_inside_and_not_its_outside() {
    let dl = list(vec![fill(px_rect(16, 16, 48, 40), LAND)], Defs::default());
    let p = raster(&dl, 64, 64);
    for (x, y) in [(17, 17), (32, 28), (47, 39)] {
        assert_eq!(at(&p, x, y), LAND.0, "inside at ({x}, {y})");
    }
    for (x, y) in [(15, 20), (48, 20), (30, 15), (30, 40), (0, 0), (63, 63)] {
        assert_eq!(at(&p, x, y), CLEAR, "outside at ({x}, {y})");
    }
}

#[test]
fn paper_shows_under_land_and_layer_order_decides_overlaps() {
    let sheet = || group(CoreKind::WorldPaper, 1.0, None, vec![fill(px_rect(0, 0, 64, 64), PAPER)]);
    let land = || group(CoreKind::WorldLand, 1.0, None, vec![fill(px_rect(8, 8, 40, 40), LAND)]);
    let water = || group(CoreKind::WorldWater, 1.0, None, vec![fill(px_rect(24, 24, 56, 56), WATER)]);

    let p = raster(&list(vec![sheet(), land(), water()], Defs::default()), 64, 64);
    assert_eq!(at(&p, 2, 2), PAPER.0, "paper where nothing is painted");
    assert_eq!(at(&p, 12, 12), LAND.0, "land over paper");
    assert_eq!(at(&p, 30, 30), WATER.0, "the later layer wins the overlap");

    let p = raster(&list(vec![sheet(), water(), land()], Defs::default()), 64, 64);
    assert_eq!(at(&p, 30, 30), LAND.0, "reordered, the overlap follows");
    assert_eq!(at(&p, 50, 50), WATER.0);
}

#[test]
fn group_opacity_lightens_and_a_clip_bounds_its_group() {
    let mut defs = Defs::default();
    let clip = defs.add_clip(px_rect(0, 0, 32, 64)).unwrap();
    let dl = list(
        vec![
            group(CoreKind::WorldLand, 0.5, None, vec![fill(px_rect(0, 0, 16, 64), LAND)]),
            group(CoreKind::WorldWater, 1.0, Some(clip), vec![fill(px_rect(16, 0, 64, 64), WATER)]),
        ],
        defs,
    );
    let p = raster(&dl, 64, 64);
    let half = at(&p, 8, 8);
    assert!(half[3] > 0 && half[3] < 255, "half opacity is partly transparent: {half:?}");
    assert_eq!(at(&p, 24, 8), WATER.0, "inside the clip");
    assert_eq!(at(&p, 40, 8), CLEAR, "outside the clip");
}

#[test]
fn a_stroke_draws_along_the_ring_not_inside_it() {
    let dl = list(
        vec![Item::Path { geom: px_rect(16, 16, 48, 48), style: PathStyle::Stroke { width: Quanta(4 * Q) }, paint: Paint::Solid(WATER) }],
        Defs::default(),
    );
    let p = raster(&dl, 64, 64);
    assert_eq!(at(&p, 16, 32), WATER.0, "on the left edge");
    assert_eq!(at(&p, 32, 47), WATER.0, "on the bottom edge");
    assert_eq!(at(&p, 47, 17), WATER.0, "at a corner");
    assert_eq!(at(&p, 32, 32), CLEAR, "the inside stays empty");
    assert_eq!(at(&p, 4, 4), CLEAR, "the outside stays empty");
}

/// A scene with slanted edges crossing band and tile borders.
fn slanted() -> fantasymapcraft_derive::DisplayList {
    let ring = fantasymapcraft_geom::Ring::new(
        [(3, 5), (290, 61), (250, 1190), (7, 700)].map(|(x, y)| fantasymapcraft_geom::GridPoint::new(x * Q + 5, y * Q + 3)),
        &fantasymapcraft_base::Limits::default(),
    )
    .unwrap();
    let region = std::sync::Arc::new(fantasymapcraft_geom::MultiPolygon::new([fantasymapcraft_geom::Polygon::new(ring, [])]));
    let mut defs = Defs::default();
    let clip = defs.add_clip(px_rect(0, 100, 300, 1100)).unwrap();
    list(
        vec![
            fill(px_rect(0, 0, 300, 1200), PAPER),
            group(CoreKind::WorldLand, 0.7, Some(clip), vec![fill(region.clone(), LAND)]),
            Item::Path {
                geom: region,
                style: PathStyle::Stroke { width: Quanta(3 * Q + 7) },
                paint: Paint::Solid(fantasymapcraft_pack::Colour([20, 20, 20, 200])),
            },
        ],
        defs,
    )
}

/// Tiles are the banded image moved by whole pixels. Moving down is exact; moving right changes
/// vello_cpu's sums along a row, so a tile off the first column may differ by 1 in a channel.
#[test]
fn tiles_match_the_same_part_of_the_banded_image() {
    let (w, h) = (300, 1200);
    assert!(h > 2 * BAND_ROWS, "the image spans several bands");
    let dl = slanted();
    let full = raster(&dl, w, h);
    let r = Raster::prepare(&dl, Target::raster(area(w, h), w, h).unwrap(), &CancelToken::new(), &NoProgress).unwrap();
    for row in 0..h.div_ceil(TILE) {
        for col in 0..w.div_ceil(TILE) {
            let rect = r.tile_rect(col, row).unwrap();
            let tile = r.draw(rect, &CancelToken::new()).unwrap();
            let tolerance = if col == 0 { 0 } else { 1 };
            for y in 0..rect.height {
                for x in 0..rect.width {
                    let (a, b) = (at(&tile, x, y), at(&full, rect.x + x, rect.y + y));
                    let worst = a.iter().zip(b).map(|(&p, q)| p.abs_diff(q)).max().unwrap();
                    assert!(worst <= tolerance, "tile ({col}, {row}) at ({x}, {y}): {a:?} against {b:?}");
                }
            }
        }
    }
}

/// The rounding of a tile off the first column is each layer's own: translucent layers that share an edge, as a fold in the paper has,
/// add theirs up, by at most one a layer. So a picture made of tiles is held to tiles, not to the image drawn at once.
#[test]
fn layers_that_share_an_edge_add_up_their_rounding() {
    let (w, h) = (2 * TILE, TILE);
    // A comb of long teeth across both tiles, each a little aslant, from a back that lies in the first.
    let comb = {
        let at = |x: i64, y: i64| fantasymapcraft_geom::GridPoint::new(x * Q / 16, y * Q / 16);
        let teeth = (0..60).flat_map(|i| [at(160, 64 * i + 7), at(9000, 64 * i + 7 + i % 13), at(9000, 64 * i + 40), at(160 + i, 64 * i + 40 - i % 11)]);
        let ring = fantasymapcraft_geom::Ring::new(teeth.chain([at(-900, 64 * 60), at(-900, 0)]), &fantasymapcraft_base::Limits::default()).unwrap();
        std::sync::Arc::new(fantasymapcraft_geom::MultiPolygon::new([fantasymapcraft_geom::Polygon::new(ring, [])]))
    };
    let worst = |layers: usize| {
        let one = |i: usize| fill(comb.clone(), fantasymapcraft_pack::Colour([120, 72, 30, 40 + i as u8]));
        let dl = list(std::iter::once(fill(px_rect(0, 0, 600, 300), PAPER)).chain((0..layers).map(one)).collect(), Defs::default());
        let full = raster(&dl, w, h);
        let r = Raster::prepare(&dl, Target::raster(area(w, h), w, h).unwrap(), &CancelToken::new(), &NoProgress).unwrap();
        let rect = r.tile_rect(1, 0).unwrap();
        let tile = r.draw(rect, &CancelToken::new()).unwrap();
        let off = |x: u32, y: u32| at(&tile, x, y).iter().zip(at(&full, rect.x + x, y)).map(|(&p, q)| p.abs_diff(q)).max().unwrap();
        (0..rect.height).flat_map(|y| (0..rect.width).map(move |x| (x, y))).map(|(x, y)| usize::from(off(x, y))).max().unwrap()
    };
    let [one, four, eight] = [1, 4, 8].map(worst);
    assert!(one <= 1 && four <= 4 && eight <= 8, "more than one a layer: {one}, {four}, {eight}");
    assert!(one < eight, "the case tells nothing: {one}, {eight}");
}

#[test]
fn rendering_twice_gives_the_same_pixels() {
    let dl = slanted();
    assert_eq!(raster(&dl, 300, 1200), raster(&dl, 300, 1200));
}

/// Progress that cancels the token at its first report.
struct CancelAtFirst<'a> {
    token: &'a CancelToken,
    reports: AtomicU64,
    done: AtomicU64,
    total: AtomicU64,
}

impl Progress for CancelAtFirst<'_> {
    fn report(&self, done: u64, total: u64) {
        self.reports.fetch_add(1, Ordering::Relaxed);
        self.done.store(done, Ordering::Relaxed);
        self.total.store(total, Ordering::Relaxed);
        self.token.cancel();
    }
}

#[test]
fn cancel_stops_within_one_band() {
    let token = CancelToken::new();
    let progress = CancelAtFirst { token: &token, reports: AtomicU64::new(0), done: AtomicU64::new(0), total: AtomicU64::new(0) };
    let target = Target::raster(area(300, 1200), 300, 1200).unwrap();
    assert_eq!(CpuBackend.render(&slanted(), target, &token, &progress), Err(RenderError::Cancelled));
    assert_eq!(progress.reports.load(Ordering::Relaxed), 1, "no band after the one that saw the cancel");
    assert!(progress.done.load(Ordering::Relaxed) < progress.total.load(Ordering::Relaxed), "stopped before the last band");
}

#[test]
fn a_cancelled_token_draws_nothing() {
    let token = CancelToken::new();
    token.cancel();
    let target = Target::raster(area(64, 64), 64, 64).unwrap();
    assert_eq!(CpuBackend.render(&slanted(), target, &token, &NoProgress), Err(RenderError::Cancelled));
}

#[test]
fn a_preview_keeps_the_aspect_and_the_content() {
    let dl = list(vec![fill(px_rect(0, 0, 400, 200), PAPER), fill(px_rect(200, 0, 400, 200), WATER)], Defs::default());
    let p = CpuBackend.preview(&dl, area(400, 200), 100, &CancelToken::new(), &NoProgress).unwrap();
    assert_eq!((p.width(), p.height()), (100, 50));
    assert_eq!(at(&p, 10, 25), PAPER.0);
    assert_eq!(at(&p, 90, 25), WATER.0);
    assert!(CpuBackend.preview(&dl, area(400, 200), MAX_PREVIEW_SIDE + 1, &CancelToken::new(), &NoProgress).is_err());
}

#[test]
fn a_raster_past_the_ceiling_cannot_be_asked_for() {
    let side = fantasymapcraft_derive::MAX_RASTER_SIDE;
    assert!(matches!(Target::raster(area(64, 64), side + 1, 64), Err(RenderError::TooLarge { .. })));
    // A part of a raster that is not one of its bands or tiles is refused, not drawn.
    let r = Raster::prepare(&slanted(), Target::raster(area(64, 64), 64, 64).unwrap(), &CancelToken::new(), &NoProgress).unwrap();
    let odd = fantasymapcraft_render::PixelRect { x: 2, y: 0, width: 8, height: 8 };
    assert!(r.draw(odd, &CancelToken::new()).is_err());
    let past = fantasymapcraft_render::PixelRect { x: 0, y: 60, width: 8, height: 8 };
    assert!(r.draw(past, &CancelToken::new()).is_err());
}

/// One fill and one stroke of a single ring with many vertices.
fn one_long_ring() -> fantasymapcraft_derive::DisplayList {
    let points = (0..60_000)
        .map(|k| fantasymapcraft_geom::GridPoint::new(k, (k % 2) * 9 + 100))
        .chain([fantasymapcraft_geom::GridPoint::new(60_000, 0), fantasymapcraft_geom::GridPoint::new(0, 0)]);
    let ring = fantasymapcraft_geom::Ring::new(points, &fantasymapcraft_base::Limits::default()).unwrap();
    let region = std::sync::Arc::new(fantasymapcraft_geom::MultiPolygon::new([fantasymapcraft_geom::Polygon::new(ring, [])]));
    list(
        vec![fill(region.clone(), LAND), Item::Path { geom: region, style: PathStyle::Stroke { width: Quanta(5) }, paint: Paint::Solid(WATER) }],
        Defs::default(),
    )
}

#[test]
fn cancel_is_seen_inside_one_long_ring() {
    let area = fantasymapcraft_geom::GridRect::new(fantasymapcraft_geom::GridPoint::new(0, 0), fantasymapcraft_geom::GridPoint::new(60_000, 60_000));
    let targets = [Target::raster(area, 64, 64).unwrap(), Target::vector(area, fantasymapcraft_derive::TargetKind::Svg).unwrap()];
    for target in targets {
        let token = CancelToken::new();
        let progress = CancelAtFirst { token: &token, reports: AtomicU64::new(0), done: AtomicU64::new(0), total: AtomicU64::new(0) };
        assert_eq!(CpuBackend.render(&one_long_ring(), target, &token, &progress), Err(RenderError::Cancelled), "{target:?}");
        assert_eq!(progress.reports.load(Ordering::Relaxed), 1, "{target:?}: the cancel was seen at the next check, inside the ring");
        assert!(progress.done.load(Ordering::Relaxed) < 60_000, "{target:?}: the first report came before the ring's end");
    }
}

#[test]
fn a_part_taller_than_a_band_is_refused() {
    let r = Raster::prepare(&slanted(), Target::raster(area(300, 1200), 300, 1200).unwrap(), &CancelToken::new(), &NoProgress).unwrap();
    let tall = fantasymapcraft_render::PixelRect { x: 0, y: 0, width: 300, height: BAND_ROWS + 4 };
    assert!(r.draw(tall, &CancelToken::new()).is_err());
    let band = fantasymapcraft_render::PixelRect { x: 0, y: 0, width: 300, height: BAND_ROWS };
    assert!(r.draw(band, &CancelToken::new()).is_ok());
}

#[test]
fn a_shape_too_large_to_draw_in_one_call_is_refused_not_drawn() {
    // A stroke expands each vertex into about ten points: 450 000 vertices are past the cap.
    let points = (0..450_000)
        .map(|k| fantasymapcraft_geom::GridPoint::new(k, (k % 2) * 9 + 100))
        .chain([fantasymapcraft_geom::GridPoint::new(450_000, 0), fantasymapcraft_geom::GridPoint::new(0, 0)]);
    let ring = fantasymapcraft_geom::Ring::new(points, &fantasymapcraft_base::Limits::default()).unwrap();
    let region = std::sync::Arc::new(fantasymapcraft_geom::MultiPolygon::new([fantasymapcraft_geom::Polygon::new(ring, [])]));
    let area = fantasymapcraft_geom::GridRect::new(fantasymapcraft_geom::GridPoint::new(0, 0), fantasymapcraft_geom::GridPoint::new(450_000, 450_000));
    let target = Target::raster(area, 64, 64).unwrap();
    let stroke = list(vec![Item::Path { geom: region.clone(), style: PathStyle::Stroke { width: Quanta(5) }, paint: Paint::Solid(WATER) }], Defs::default());
    assert!(matches!(CpuBackend.render(&stroke, target, &CancelToken::new(), &NoProgress), Err(RenderError::Failed(_))));
    let fill = list(vec![super::fill(region, LAND)], Defs::default());
    assert!(CpuBackend.render(&fill, target, &CancelToken::new(), &NoProgress).is_ok(), "the same region filled is within the cap");
}

/// The drawing-memory bound counts the part it measures: a group's clip as a fill (the
/// wider the clip, the more), a group whose clip misses the part not at all — though its
/// child crosses the part — and a tile or a thin strip for less than the band they come from.
#[test]
fn the_memory_bound_counts_clips_tiles_and_thin_parts() {
    let (w, h) = (1024, 512);
    let prepared = |clip: Option<std::sync::Arc<MultiPolygon>>, child: std::sync::Arc<MultiPolygon>| {
        let mut defs = Defs::default();
        let item = match clip {
            Some(region) => {
                let clip = defs.add_clip(region).unwrap();
                group(CoreKind::WorldLand, 1.0, Some(clip), vec![fill(child, LAND)])
            }
            None => fill(child, LAND),
        };
        Raster::prepare(&list(vec![item], defs), Target::raster(area(w, h), w, h).unwrap(), &CancelToken::new(), &NoProgress).unwrap()
    };
    let band = PixelRect { x: 0, y: 0, width: w, height: h };
    let at_left = px_rect(8, 8, 120, 120);
    let whole = prepared(Some(px_rect(0, 0, i64::from(w), i64::from(h))), at_left.clone());
    let big = whole.part_bytes(band);
    let small = prepared(Some(px_rect(0, 0, 128, 128)), at_left).part_bytes(band);
    assert!(big > small, "a clip covering the band counts more than one covering only the fill: {big} against {small}");
    // The right-hand tile: a left-half clip misses it whole, so the group behind it counts
    // nothing there — the same bound as an empty scene — although its child crosses the
    // tile and so counts for it unclipped.
    let right = PixelRect { x: 768, y: 0, width: 256, height: 256 };
    let crossing = px_rect(700, 8, 900, 120);
    let empty = Raster::prepare(&list(vec![], Defs::default()), Target::raster(area(w, h), w, h).unwrap(), &CancelToken::new(), &NoProgress).unwrap();
    assert_eq!(
        prepared(Some(px_rect(0, 0, 512, 512)), crossing.clone()).part_bytes(right),
        empty.part_bytes(right),
        "a clip missing the part counts nothing for it, though its child crosses the part"
    );
    assert!(prepared(None, crossing).part_bytes(right) > empty.part_bytes(right), "the same child unclipped counts for the part");
    let tile = whole.part_bytes(PixelRect { x: 256, y: 0, width: TILE, height: TILE });
    assert!(tile < big, "a tile counts less than the band: {tile} against {big}");
    let thin = whole.part_bytes(PixelRect { x: 0, y: 0, width: w, height: 4 });
    assert!(thin > 0 && thin < big, "four rows count less than the band: {thin} against {big}");
}

/// A part is drawn from the outlines that reach its rows alone: thin parts of a long, wandering
/// line and of scattered land give the rows the whole image has there, wherever they are cut, and
/// a part's memory bound does not count the line's length elsewhere.
#[test]
fn a_thin_part_draws_its_rows_of_the_image_and_pays_only_for_them() {
    let (w, h) = (96u32, 500u32);
    // A loop down the image and back, zigzagging, stroked: hundreds of pieces, most far from any
    // one part; and small squares at every height, each a ring of one fill.
    let (px, down) = (|p: i64| p * Q, 0..240i64);
    let left = down.clone().map(|i| GridPoint::new(px(20) + (i % 2) * 5 * Q + i % 7, px(2 * i + 5) + i % 5));
    let right = down.rev().map(|i| GridPoint::new(px(70) - (i % 3) * 4 * Q, px(2 * i + 5) + i % 3));
    let line = Arc::new(MultiPolygon::new([Polygon::new(Ring::new(left.chain(right), &Limits::default()).unwrap(), [])]));
    let squares = Arc::new(MultiPolygon::new((0..160i64).map(|i| {
        let (x, y) = (px(i % 9 * 10) + i, px(i * 3) + i % 11);
        rect(x, y, x + 3 * Q, y + 2 * Q).polygons()[0].clone()
    })));
    let stroke = Item::Path { geom: line, style: PathStyle::Stroke { width: Quanta(3 * Q) }, paint: Paint::Solid(Colour([1, 2, 3, 128])) };
    let dl = list(vec![fill(squares, LAND), stroke], Defs::default());
    let target = Target::raster(area(w, h), w, h).unwrap();
    let prepared = Raster::prepare(&dl, target, &CancelToken::new(), &NoProgress).unwrap();
    let whole = raster(&dl, w, h);
    let row = 4 * w as usize;
    for height in [4, 12, 64, 90] {
        for y in (0..h).step_by(52) {
            let part = PixelRect { x: 0, y, width: w, height: height.min(h - y) };
            let drawn = prepared.draw(part, &CancelToken::new()).unwrap();
            let (from, to) = (y as usize * row, (y + part.height) as usize * row);
            assert!(drawn.rgba() == &whole.rgba()[from..to], "{part:?}");
        }
    }
    let bound = |height| prepared.part_bytes(PixelRect { x: 0, y: 200, width: w, height });
    assert!(bound(4) * 8 < bound(300), "four rows need {}, three hundred {}", bound(4), bound(300));
}
