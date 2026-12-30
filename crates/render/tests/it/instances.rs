//! Symbol instances (R4-R1a): each part in its role's paint or not at all, pattern paints, the
//! instance's transform applied as to its symbol, placeholders drawn and reported, and patterns
//! too detailed for their area drawn in their average colour where they are finer than the
//! raster shows (reported), refused by name where they show.

use std::sync::Arc;

use fantasymapcraft_base::{Explain, Limits, Quanta};
use fantasymapcraft_derive::pack::{Geometry, ItemId, Line, Mode, PartKind, Role, SlotId, Symbol, SymbolInfo, SymbolPart, View};
use fantasymapcraft_derive::{
    Backend, CancelToken, Defs, Item, Missing, NoProgress, Output, Paint, Pattern, Placeholder, RenderError, RolePaints, SymbolRef, Target, Xform,
};
use fantasymapcraft_geom::{GridPoint, MultiPolygon, Polygon, Ring};

use super::*;

/// The side of the test symbols' box, in quanta: 64 pixels in the usual mapping.
pub const SIDE: i64 = 1024;

pub fn region(points: &[(i64, i64)]) -> MultiPolygon {
    let ring = Ring::new(points.iter().map(|&(x, y)| GridPoint::new(x, y)), &Limits::default()).unwrap();
    MultiPolygon::new([Polygon::new(ring, [])])
}

pub fn fill_part(role: Role, points: &[(i64, i64)]) -> SymbolPart {
    SymbolPart { role, kind: PartKind::Fill, geometry: Geometry::Fill(region(points)) }
}

pub fn line_part(role: Role, points: &[(i64, i64)], closed: bool) -> SymbolPart {
    let line = Line::new(points.iter().map(|&(x, y)| GridPoint::new(x, y)).collect(), closed).unwrap();
    SymbolPart { role, kind: PartKind::Ink, geometry: Geometry::Line(line) }
}

/// A World symbol of `parts` in a box [`SIDE`] quanta square.
pub fn symbol(id: &str, parts: Vec<SymbolPart>) -> Arc<Symbol> {
    sized(id, SIDE, parts)
}

/// A World symbol of `parts` in a box `side` quanta square.
pub fn sized(id: &str, side: i64, parts: Vec<SymbolPart>) -> Arc<Symbol> {
    let info = SymbolInfo {
        id: ItemId::new(id).unwrap(),
        mode: Mode::World,
        slot: SlotId::new("terrain.hill").unwrap(),
        variant_group: None,
        weight: 1,
        view: View::Oblique,
        default_size: side,
    };
    let footprint = region(&[(0, 0), (side, 0), (side, side), (0, side)]).polygons()[0].clone();
    let size = GridPoint::new(side, side);
    Arc::new(Symbol::new(info, size, GridPoint::new(side / 2, side / 2), footprint, parts).unwrap())
}

pub fn paints(roles: &[(Role, Paint)]) -> Arc<RolePaints> {
    Arc::new(RolePaints::new(Mode::World, roles.iter().copied(), Quanta(64)).unwrap())
}

pub fn instance(symbol: SymbolRef, xform: [f64; 6], paints: &Arc<RolePaints>) -> Item {
    Item::Instance { symbol, xform: Xform::new(xform).unwrap(), paints: paints.clone() }
}

/// Moved by `(x, y)` quanta.
pub fn at(x: i64, y: i64) -> [f64; 6] {
    [1.0, 0.0, 0.0, 1.0, x as f64, y as f64]
}

fn ground_and_forest() -> Arc<Symbol> {
    symbol(
        "two-parts",
        vec![
            fill_part(Role::Ground, &[(0, 0), (SIDE / 2, 0), (SIDE / 2, SIDE), (0, SIDE)]),
            fill_part(Role::Forest, &[(SIDE / 2, 0), (SIDE, 0), (SIDE, SIDE / 2), (SIDE / 2, SIDE / 2)]),
        ],
    )
}

fn transparent(p: &Pixels, x0: u32, y0: u32, x1: u32, y1: u32) -> bool {
    (y0..y1).all(|y| (x0..x1).all(|x| pixel(p, x, y)[3] == 0))
}

fn pixel(p: &Pixels, x: u32, y: u32) -> [u8; 4] {
    super::at(p, x, y)
}

#[test]
fn an_unpainted_role_draws_nothing() {
    let draw = |roles: &[(Role, Paint)]| {
        let mut defs = Defs::default();
        let s = defs.add_symbol(ground_and_forest()).unwrap();
        raster(&list(vec![instance(s, at(0, 0), &paints(roles))], defs), 64, 64)
    };
    let both = draw(&[(Role::Ground, Paint::Solid(LAND)), (Role::Forest, Paint::Solid(WATER))]);
    let ground_only = draw(&[(Role::Ground, Paint::Solid(LAND))]);
    // The forest part covers the top right quarter: drawn when painted, nothing when not.
    assert!(!transparent(&both, 34, 2, 62, 30), "the painted forest part is drawn");
    assert!(transparent(&ground_only, 32, 0, 64, 32), "the unpainted forest part draws nothing");
    // The ground part is drawn the same either way.
    for y in 0..64 {
        for x in 0..32 {
            assert_eq!(pixel(&both, x, y), pixel(&ground_only, x, y), "({x}, {y})");
        }
    }
    let none = draw(&[]);
    assert!(transparent(&none, 0, 0, 64, 64), "a symbol with no painted role draws nothing at all");
}

/// Upright stripes 8 pixels apart: a water mark half a tile wide on a paper ground.
fn stripes(defs: &mut Defs) -> Paint {
    let mark = Arc::new(region(&[(0, 0), (64, 0), (64, 128), (0, 128)]));
    let pattern = Pattern::new(GridPoint::new(128, 128), Some(PAPER), vec![(mark, WATER)]).unwrap();
    Paint::Pattern(defs.add_pattern(Arc::new(pattern)).unwrap())
}

#[test]
fn pattern_paints_render() {
    let mut defs = Defs::default();
    let s = defs.add_symbol(symbol("square", vec![fill_part(Role::Sea, &[(0, 0), (SIDE, 0), (SIDE, SIDE), (0, SIDE)])])).unwrap();
    let paint = stripes(&mut defs);
    // The square in the middle of a 96-pixel view.
    let dl = list(vec![instance(s, at(16 * Q, 16 * Q), &paints(&[(Role::Sea, paint)]))], defs);
    let p = raster(&dl, 96, 96);
    let opaque = |c: Colour| [c.0[0], c.0[1], c.0[2], 255];
    // Inside the square, the stripes alternate every 4 pixels: water, then paper.
    for y in [20, 40, 75] {
        for x in (16..80).step_by(8) {
            assert_eq!(pixel(&p, x + 1, y), opaque(WATER), "water stripe at ({}, {y})", x + 1);
            assert_eq!(pixel(&p, x + 5, y), opaque(PAPER), "paper between stripes at ({}, {y})", x + 5);
        }
    }
    // Nothing of the pattern outside the shape it paints.
    assert!(transparent(&p, 0, 0, 96, 15) && transparent(&p, 0, 81, 96, 96) && transparent(&p, 0, 0, 15, 96) && transparent(&p, 81, 0, 96, 96));
}

/// A visible pattern on a path tiles from the map origin, not from the path's edge: this
/// path's left edge (340 quanta) is no multiple of the 128-quanta tile, so tiling from the
/// edge would shift every stripe by that much and these samples would swap colours.
#[test]
fn a_visible_pattern_on_a_path_tiles_from_the_map_origin() {
    let mut defs = Defs::default();
    let paint = stripes(&mut defs);
    let dl = list(vec![Item::Path { geom: rect(340, 160, 1216, 1280), style: fantasymapcraft_derive::PathStyle::Fill, paint }], defs);
    let p = raster(&dl, 96, 96);
    let opaque = |c: Colour| [c.0[0], c.0[1], c.0[2], 255];
    // Tiles are 8 pixels: water over pixels 24..28 and 40..44, paper in the gaps, in the
    // map's tiling. The shape starts at pixel 21.25, inside a paper gap.
    for x in [22, 30, 46] {
        assert_eq!(pixel(&p, x, 40), opaque(PAPER), "paper at ({x}, 40)");
    }
    for x in [26, 34, 42] {
        assert_eq!(pixel(&p, x, 40), opaque(WATER), "water at ({x}, 40)");
    }
    assert!(transparent(&p, 0, 0, 20, 96), "nothing left of the path");
    assert!(transparent(&p, 0, 0, 96, 9), "nothing above the path");
}

/// A visible pattern on a symbol's part turns with the symbol: turned by an eighth of a
/// turn (not a quarter), its stripes run down the symbol's own axes, so a pixel's colour
/// is the stripe its centre falls in when read back in the symbol's box.
#[test]
fn a_visible_pattern_on_a_symbol_part_turns_with_its_symbol() {
    let mut defs = Defs::default();
    let s = defs.add_symbol(symbol("square", vec![fill_part(Role::Sea, &[(0, 0), (SIDE, 0), (SIDE, SIDE), (0, SIDE)])])).unwrap();
    let paint = stripes(&mut defs);
    let (sin, cos) = fantasymapcraft_base::canon::canon_sin_cos(1.0 / 8.0);
    let (mid, half) = (768.0, (SIDE / 2) as f64);
    let xform = [cos, sin, -sin, cos, mid - (cos - sin) * half, mid - (sin + cos) * half];
    let dl = list(vec![instance(s, xform, &paints(&[(Role::Sea, paint)]))], defs);
    let p = raster(&dl, 96, 96);
    let opaque = |c: Colour| [c.0[0], c.0[1], c.0[2], 255];
    let (mut water, mut paper) = (0, 0);
    for y in 0..96u32 {
        for x in 0..96u32 {
            // The pixel's centre read back in the symbol's box (the inverse turn).
            let (dx, dy) = ((f64::from(x) + 0.5) * Q as f64 - xform[4], (f64::from(y) + 0.5) * Q as f64 - xform[5]);
            let (sx, sy) = (cos * dx + sin * dy, -sin * dx + cos * dy);
            if !(128.0..896.0).contains(&sx) || !(128.0..896.0).contains(&sy) {
                continue;
            }
            let phase = sx.rem_euclid(128.0);
            let expected = if (24.0..40.0).contains(&phase) {
                water += 1;
                opaque(WATER)
            } else if (88.0..104.0).contains(&phase) {
                paper += 1;
                opaque(PAPER)
            } else {
                continue;
            };
            assert_eq!(pixel(&p, x, y), expected, "at ({x}, {y}), symbol x {sx}");
        }
    }
    assert!(water > 20 && paper > 20, "{water} water and {paper} paper samples");
}

/// The L-shaped outline the transform tests draw, as points of the symbol's box.
const L: [(i64, i64); 6] = [(0, 0), (SIDE / 2, 0), (SIDE / 2, SIDE / 2), (SIDE, SIDE / 2), (SIDE, SIDE), (0, SIDE)];

#[test]
fn instances_transform_as_their_symbol() {
    let shape = symbol("l-shape", vec![fill_part(Role::Ground, &L)]);
    let painted = paints(&[(Role::Ground, Paint::Solid(LAND))]);
    // Turned a quarter, doubled, mirrored, and all three: each an exact map of the grid.
    let xforms: [[f64; 6]; 4] = [
        [0.0, 1.0, -1.0, 0.0, 1600.0, 300.0],
        [2.0, 0.0, 0.0, 2.0, 100.0, 200.0],
        [-1.0, 0.0, 0.0, 1.0, 1500.0, 400.0],
        [0.0, -2.0, -2.0, 0.0, 2200.0, 2300.0],
    ];
    for m in xforms {
        let mut defs = Defs::default();
        let s = defs.add_symbol(shape.clone()).unwrap();
        let drawn = raster(&list(vec![instance(s, m, &painted)], defs), 160, 160);
        // The same outline moved by the transform and drawn as a path.
        // x' = a·x + c·y + e, y' = b·x + d·y + f, as SVG's matrix(a b c d e f).
        let [a, b, c, d, e, f] = m.map(|v| v as i64);
        let moved: Vec<(i64, i64)> = L.iter().map(|&(x, y)| (a * x + c * y + e, b * x + d * y + f)).collect();
        let path = raster(&list(vec![fill(Arc::new(region(&moved)), LAND)], Defs::default()), 160, 160);
        assert_eq!(drawn, path, "the instance through {m:?} draws as its symbol moved by it");
        assert!(!transparent(&drawn, 0, 0, 160, 160));
    }
}

#[test]
fn a_mirrored_instance_draws_the_mirror_image_lines_included() {
    let shape = symbol("l-with-line", vec![fill_part(Role::Ground, &L), line_part(Role::Ink, &[(100, 900), (300, 300), (900, 700)], false)]);
    let painted = paints(&[(Role::Ground, Paint::Solid(LAND)), (Role::Ink, Paint::Solid(Colour([20, 20, 20, 255])))]);
    let draw = |m: [f64; 6]| {
        let mut defs = Defs::default();
        let s = defs.add_symbol(shape.clone()).unwrap();
        raster(&list(vec![instance(s, m, &painted)], defs), 64, 64)
    };
    let upright = draw(at(0, 0));
    let mirrored = draw([-1.0, 0.0, 0.0, 1.0, SIDE as f64, 0.0]);
    let mut ink = 0;
    for y in 0..64 {
        for x in 0..64 {
            let (a, b) = (pixel(&upright, x, y), pixel(&mirrored, 63 - x, y));
            // The rasteriser sums coverage from the left, so a mirrored edge may differ by one.
            assert!(a.iter().zip(b).all(|(p, q)| p.abs_diff(q) <= 1), "({x}, {y}): {a:?} against {b:?}");
            ink += usize::from(a[0] < 40 && a[3] == 255);
        }
    }
    assert!(ink > 20, "the line is drawn ({ink} pixels of ink)");
}

#[test]
fn a_missing_symbol_draws_a_placeholder_and_is_reported() {
    let mut defs = Defs::default();
    let ghost = defs.add_placeholder(Placeholder::new(GridPoint::new(SIDE, SIDE), "world-basic/terrain.volcano", Missing::NotFound).unwrap()).unwrap();
    let real = defs.add_symbol(ground_and_forest()).unwrap();
    let painted = paints(&[(Role::Ground, Paint::Solid(LAND))]);
    let dl = list(vec![instance(ghost, at(0, 0), &painted), instance(real, at(SIDE, 0), &painted), instance(ghost, at(2 * SIDE, 0), &painted)], defs);
    // Drawn at each instance's place and size: the cross at the box's centre, the frame at its
    // edges, a pale ground between.
    let p = raster(&dl, 192, 64);
    for left in [0, 128] {
        for (x, y) in [(left + 32, 32), (left + 1, 32), (left + 62, 32), (left + 32, 1)] {
            let [r, g, b, a] = pixel(&p, x, y);
            assert!(a == 255 && r > g.saturating_add(100) && b > g.saturating_add(60), "magenta at ({x}, {y}): {:?}", [r, g, b, a]);
        }
        let [r, g, b, _] = pixel(&p, left + 16, 40);
        assert!(r > 200 && g > 200 && b > 200, "pale between the frame and the cross at ({}, 40)", left + 16);
    }
    // Reported once, with its uses and what was missing.
    let reports: Vec<_> = dl.placeholders().collect();
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].uses, 2);
    let text = reports[0].message().english();
    assert!(text.contains("terrain.volcano") && text.contains('2'), "{text}");
    // A list whose symbols are all there reports none.
    let mut defs = Defs::default();
    let s = defs.add_symbol(ground_and_forest()).unwrap();
    assert_eq!(list(vec![instance(s, at(0, 0), &painted)], defs).placeholders().count(), 0);
}

/// Quanta per pixel of the pattern tests' mapping: a map unit per pixel, so tiles of a few pixels
/// leave room for detailed marks.
const WIDE: i64 = 1024;

/// A path over the whole of a `side`-pixel raster in the [`WIDE`] mapping, painted with `pattern`.
fn patterned_page(pattern: Pattern, side: i64) -> DisplayList {
    let mut defs = Defs::default();
    let paint = Paint::Pattern(defs.add_pattern(Arc::new(pattern)).unwrap());
    let page = super::rect(0, 0, side * WIDE, side * WIDE);
    list(vec![Item::Path { geom: page, style: fantasymapcraft_derive::PathStyle::Fill, paint }], defs)
}

/// The raster of `pixels` a side over a page `side` pixels of the [`WIDE`] mapping a side,
/// prepared.
fn prepare(dl: &DisplayList, side: i64, pixels: u32) -> Result<fantasymapcraft_render::Raster, RenderError> {
    fantasymapcraft_render::Raster::prepare(dl, Target::raster(wide_area(side), pixels, pixels).unwrap(), &CancelToken::new(), &NoProgress)
}

fn wide_area(side: i64) -> fantasymapcraft_geom::GridRect {
    fantasymapcraft_geom::GridRect::new(GridPoint::new(0, 0), GridPoint::new(side * WIDE, side * WIDE))
}

/// The side of [`sea_sheet`]'s box, in quanta: 2048 tiles of the stipple, so that at an eighth of
/// a pixel to a tile it spans a 256-pixel page.
const SHEET: i64 = 2048 * 1024;

/// A symbol whose one part, a sea, fills its box: the symbol-space pattern cases paint it.
fn sea_sheet() -> Arc<Symbol> {
    sized("sea-sheet", SHEET, vec![fill_part(Role::Sea, &[(0, 0), (SHEET, 0), (SHEET, SHEET), (0, SHEET)])])
}

/// `[p cos t, p sin t, -q sin t, q cos t]`: scaled by `p` across and `q` down, then turned by
/// `turn` (`t`, in turns).
fn turned(p: f64, q: f64, turn: f64) -> [f64; 4] {
    let (sin, cos) = fantasymapcraft_base::canon::canon_sin_cos(turn);
    [p * cos, p * sin, -q * sin, q * cos]
}

/// A page `side` pixels of the [`WIDE`] mapping a side holding one [`sea_sheet`] whose sea is
/// painted with `pattern`, its transform's linear part `m` and its box's centre at the page's.
fn sheet_page(pattern: Pattern, m: [f64; 4], side: i64) -> DisplayList {
    let mut defs = Defs::default();
    let paint = Paint::Pattern(defs.add_pattern(Arc::new(pattern)).unwrap());
    let s = defs.add_symbol(sea_sheet()).unwrap();
    let [a, b, c, d] = m;
    let (mid, half) = ((side * WIDE / 2) as f64, (SHEET / 2) as f64);
    let xform = [a, b, c, d, mid - (a + c) * half, mid - (b + d) * half];
    list(vec![instance(s, xform, &paints(&[(Role::Sea, paint)]))], defs)
}

/// A comb of `teeth` (a ring of `2 * teeth + 2` points) inside a `tile`-quantum square tile.
fn comb(tile: i64, teeth: i64) -> Pattern {
    let mut ring: Vec<(i64, i64)> = (0..2 * teeth).map(|i| (i * 2, (i % 2) * 64)).collect();
    ring.extend([(4 * teeth - 2, tile / 2), (0, tile / 2)]);
    Pattern::new(GridPoint::new(tile, tile), Some(PAPER), vec![(Arc::new(region(&ring)), WATER)]).unwrap().named(ItemId::new("comb").unwrap())
}

#[test]
fn a_pattern_too_detailed_where_its_tiles_show_is_refused_by_name_before_its_copies_are_made() {
    // Tiles of 4096 quanta, 4 pixels in a 256-pixel raster of the wide mapping: they show, so no
    // flat colour may stand in for them. About 4500 tiles reach the page, each with 2048 points:
    // over 9 million in all, past the bound, however they are split.
    let tile = 4096;
    let square = |x: i64, y: i64| region(&[(x, y), (x + 64, y), (x + 64, y + 64), (x, y + 64)]);
    // One ring: a zigzag of 2046 points along the top, closed along the bottom.
    let mut zigzag: Vec<(i64, i64)> = (0..2046).map(|i| (i * 2, (i % 2) * 64)).collect();
    zigzag.extend([(4090, 4000), (0, 4000)]);
    // Many rings in one mark: 512 squares; many marks: 64 of 8 squares each.
    let squares: Vec<MultiPolygon> = (0..512).map(|i| square((i % 32) * 128, (i / 32) * 128)).collect();
    let one_mark = MultiPolygon::new(squares.iter().flat_map(|d| d.polygons().to_vec()));
    let many_marks = squares.chunks(8).map(|c| (Arc::new(MultiPolygon::new(c.iter().flat_map(|d| d.polygons().to_vec()))), WATER)).collect();
    let cases = [
        (
            Pattern::new(GridPoint::new(tile, tile), Some(PAPER), vec![(Arc::new(region(&zigzag)), WATER)]).unwrap().named(ItemId::new("zigzag").unwrap()),
            "zigzag",
        ),
        (Pattern::new(GridPoint::new(tile, tile), None, vec![(Arc::new(one_mark), WATER)]).unwrap(), "#1"),
        (Pattern::new(GridPoint::new(tile, tile), None, many_marks).unwrap().named(ItemId::new("dots").unwrap()), "dots"),
    ];
    let refused = |dl: &DisplayList, name: &str, case: &str| match prepare(dl, 256, 256) {
        Err(RenderError::Failed(m)) => assert!(m.english().contains("pattern") && m.english().contains(name), "{case}: {}", m.english()),
        other => panic!("{case}: expected a refusal naming the pattern {name}, got {:?}", other.map(|r| r.notices().to_vec())),
    };
    for (pattern, name) in cases {
        assert!(pattern.points() >= 2048, "{} points", pattern.points());
        refused(&patterned_page(pattern, 256), name, "on a path");
    }
    // On a symbol's part, in the symbol's space: the sheet the stipple case averages, eight
    // times larger, so the zigzag's tiles are 4 pixels; and turned by 45 degrees with its tiles
    // 2.5 pixels across and half a pixel down, so one side shows. (Its transform's rows, read as
    // its columns, would give both sides about 1.8 pixels: averaged.)
    let named_zigzag =
        || Pattern::new(GridPoint::new(tile, tile), Some(PAPER), vec![(Arc::new(region(&zigzag)), WATER)]).unwrap().named(ItemId::new("zigzag").unwrap());
    for (m, case) in [([1.0, 0.0, 0.0, 1.0], "a scaled sheet"), (turned(0.625, 0.125, 1.0 / 8.0), "a turned, stretched sheet")] {
        refused(&sheet_page(named_zigzag(), m, 256), "zigzag", case);
    }
    // At the boundary: a tile exactly `FINEST_TILE_PX` a side can draw as a crisp texture, so it
    // is refused, not averaged; a quantum finer, it is averaged.
    let limit = (fantasymapcraft_render::scene::FINEST_TILE_PX * WIDE as f64) as i64;
    let teeth = limit / 4 - 2;
    refused(&patterned_page(comb(limit, teeth), 256), "comb", "a tile at the finest a raster shows");
    let finer = prepare(&patterned_page(comb(limit - 1, teeth), 256), 256, 256).expect("a tile finer than the raster shows is averaged");
    assert!(matches!(finer.notices(), [fantasymapcraft_render::RenderNotice::PatternAveraged { .. }]), "{:?}", finer.notices());
}

#[test]
fn a_fine_stipple_over_a_wide_area_is_drawn_in_its_average_colour_and_reported() {
    use fantasymapcraft_render::RenderNotice;

    // A dot covering a quarter of each 1024-quantum tile, water on paper: an eighth of a pixel
    // in a 256-pixel raster of eight times the wide mapping's area, millions of tiles in view.
    let dot = region(&[(0, 0), (512, 0), (512, 512), (0, 512)]);
    let stipple =
        || Pattern::new(GridPoint::new(1024, 1024), Some(PAPER), vec![(Arc::new(dot.clone()), WATER)]).unwrap().named(ItemId::new("stipple").unwrap());
    let wide = patterned_page(stipple(), 8 * 256);
    let raster = prepare(&wide, 8 * 256, 256).expect("a pattern too fine to show does not fail the render");
    // Reported once, by name, saying how SVG differs.
    match raster.notices() {
        [notice @ RenderNotice::PatternAveraged { shapes: 1, .. }] => {
            let text = notice.message().english();
            assert!(text.contains("stipple") && text.contains("SVG"), "{text}");
        }
        other => panic!("one notice for the stipple, got {other:?}"),
    }
    let flat = raster.draw_band(0, &CancelToken::new(), &NoProgress).unwrap();
    let c = pixel(&flat, 100, 100);
    // One colour all over, between the paper and the water on every channel.
    for (x, y) in [(0, 0), (37, 201), (255, 255)] {
        assert_eq!(pixel(&flat, x, y), c, "({x}, {y})");
    }
    for i in 0..3 {
        let (lo, hi) = (PAPER.0[i].min(WATER.0[i]), PAPER.0[i].max(WATER.0[i]));
        assert!(lo < c[i] && c[i] < hi, "channel {i}: {} between {lo} and {hi}", c[i]);
    }
    // On a symbol's part, in the symbol's space, alike: the sea of a sheet scaled to an eighth
    // and turned, so its tiles are an eighth of a pixel, takes the same colour and is reported.
    let sheet = sheet_page(stipple(), turned(0.125, 0.125, 1.0 / 12.0), 256);
    let turned_raster = prepare(&sheet, 256, 256).expect("a pattern too fine to show on a symbol does not fail the render");
    match turned_raster.notices() {
        [notice @ RenderNotice::PatternAveraged { shapes: 1, .. }] => assert!(notice.message().english().contains("stipple"), "{}", notice.message().english()),
        other => panic!("one notice for the stipple on the sheet, got {other:?}"),
    }
    let on_sheet = turned_raster.draw_band(0, &CancelToken::new(), &NoProgress).unwrap();
    assert_eq!(pixel(&on_sheet, 128, 128), c, "the sheet's sea in the stipple's average colour");
    // And it is what the pattern averages to where it shows: the same stipple drawn in full with
    // tiles of 8 pixels, its whole tiles averaged, within a step per channel.
    let near = patterned_page(stipple(), 64);
    let coarse = prepare(&near, 64, 512).unwrap();
    assert!(coarse.notices().is_empty(), "drawn in full where it fits");
    let full = coarse.draw_band(0, &CancelToken::new(), &NoProgress).unwrap();
    let mut sum = [0u64; 4];
    for y in 0..512 {
        for x in 0..512 {
            for (s, v) in sum.iter_mut().zip(pixel(&full, x, y)) {
                *s += u64::from(v);
            }
        }
    }
    let mean = sum.map(|s| (s as f64 / (512.0 * 512.0)).round() as i64);
    for i in 0..4 {
        assert!((mean[i] - i64::from(c[i])).abs() <= 1, "channel {i}: averaged {} drawn in full, {} flat", mean[i], c[i]);
    }
    // SVG writes the pattern itself, whatever its scale.
    let doc = match CpuBackend.render(
        &wide,
        Target::vector(wide_area(8 * 256), fantasymapcraft_derive::TargetKind::Svg).unwrap(),
        &CancelToken::new(),
        &NoProgress,
    ) {
        Ok(Output::Document { bytes, .. }) => String::from_utf8(bytes).unwrap(),
        other => panic!("not a document: {:?}", other.map(|_| ())),
    };
    assert!(doc.contains("<pattern ") && doc.contains("fill=\"url(#pat0)\""), "the SVG keeps the pattern");
}

/// Where a pattern's marks overlap, its average is not what the pattern drawn in full
/// averages to: the later (upper) mark takes its whole area first and the lower mark is
/// counted over the overlap again, so less ground is left than drawing leaves. Black
/// marks on white make the direction plain: the flat colour is darker than the drawn mean.
#[test]
fn an_overlapping_pattern_averages_by_its_stacked_marks_not_by_its_drawn_mean() {
    use fantasymapcraft_render::RenderNotice;

    let black = Colour([0, 0, 0, 255]);
    let white = Colour([255, 255, 255, 255]);
    // The lower mark covers the tile's left half, the upper a quarter inside it.
    let overlapping = || {
        Pattern::new(
            GridPoint::new(1024, 1024),
            Some(white),
            vec![
                (Arc::new(region(&[(0, 0), (512, 0), (512, 1024), (0, 1024)])), black),
                (Arc::new(region(&[(128, 0), (384, 0), (384, 1024), (128, 1024)])), black),
            ],
        )
        .unwrap()
    };
    let pattern = overlapping();
    let averaged = fantasymapcraft_render::scene::average_colour(&pattern);
    let wide = patterned_page(pattern, 8 * 256);
    let raster = prepare(&wide, 8 * 256, 256).expect("a pattern too fine to show does not fail the render");
    assert!(matches!(raster.notices(), [RenderNotice::PatternAveraged { shapes: 1, .. }]), "{:?}", raster.notices());
    let flat = raster.draw_band(0, &CancelToken::new(), &NoProgress).unwrap();
    let c = pixel(&flat, 100, 100);
    for i in 0..4 {
        assert!((i64::from(c[i]) - i64::from(averaged[i])).abs() <= 1, "channel {i}: flat {} against the pattern's average {}", c[i], averaged[i]);
    }
    // The same pattern drawn in full, tiles of 8 pixels over whole tiles: half of every
    // tile is black (the union of the marks), half white ground.
    let near = patterned_page(overlapping(), 64);
    let coarse = prepare(&near, 64, 512).unwrap();
    assert!(coarse.notices().is_empty(), "drawn in full where it fits");
    let full = coarse.draw_band(0, &CancelToken::new(), &NoProgress).unwrap();
    let mut sum = [0u64; 4];
    for y in 0..512 {
        for x in 0..512 {
            for (s, v) in sum.iter_mut().zip(pixel(&full, x, y)) {
                *s += u64::from(v);
            }
        }
    }
    for i in 0..3 {
        let mean = sum[i] as f64 / (512.0 * 512.0);
        assert!(mean > f64::from(c[i]) + 16.0, "channel {i}: drawn-in-full mean {mean} is lighter than the flat average {}", c[i]);
    }
}

#[test]
fn many_uses_of_a_detailed_symbol_are_refused_before_drawing() {
    use fantasymapcraft_render::scene::MAX_SCENE_POINTS;

    // A zigzag of 60,000 points, placed far outside the view: drawing it would cost little, so
    // only the bound on the expanded list can refuse it.
    let n: i64 = 60_000;
    let zigzag: Vec<(i64, i64)> = (0..n).map(|i| (i, (i % 2) * 8)).collect();
    let dense = sized("dense", 65_536, vec![line_part(Role::Ink, &zigzag, false)]);
    let draw = |uses: u64| {
        let mut defs = Defs::default();
        let s = defs.add_symbol(dense.clone()).unwrap();
        let painted = paints(&[(Role::Ink, Paint::Solid(LAND))]);
        let items = (0..uses).map(|_| instance(s, at(-1 << 30, -1 << 30), &painted)).collect();
        CpuBackend.render(&list(items, defs), Target::raster(area(64, 64), 64, 64).unwrap(), &CancelToken::new(), &NoProgress)
    };
    let under = MAX_SCENE_POINTS / n as u64;
    assert!(draw(under).is_ok(), "{under} uses fit");
    match draw(under + 1) {
        Err(RenderError::Failed(m)) => assert!(m.english().contains("symbols are placed"), "{}", m.english()),
        other => panic!("expected a refusal naming the expanded size, got {:?}", other.map(|o| matches!(o, Output::Pixels(_)))),
    }
}

/// The expanded-size refusal comes before preparation, and is raster-side: with the token
/// already cancelled, a list past `MAX_SCENE_POINTS` once expanded still meets the size
/// refusal (preparation would meet the cancel first), on a preview and a PNG too, while
/// the same list writes SVG, which counts the symbol once.
#[test]
fn the_expanded_size_refusal_comes_before_preparation_when_already_cancelled() {
    use fantasymapcraft_render::scene::MAX_SCENE_POINTS;

    let n: i64 = 60_000;
    let zigzag: Vec<(i64, i64)> = (0..n).map(|i| (i, (i % 2) * 8)).collect();
    let dense = sized("dense", 65_536, vec![line_part(Role::Ink, &zigzag, false)]);
    let uses = MAX_SCENE_POINTS / n as u64 + 1;
    let make = || {
        let mut defs = Defs::default();
        let s = defs.add_symbol(dense.clone()).unwrap();
        let painted = paints(&[(Role::Ink, Paint::Solid(LAND))]);
        list((0..uses).map(|_| instance(s, at(-1 << 30, -1 << 30), &painted)).collect(), defs)
    };
    let cancelled = || {
        let token = CancelToken::new();
        token.cancel();
        token
    };
    let sized_refusal = |text: &str| assert!(text.contains("symbols are placed"), "{text}");
    match CpuBackend.render(&make(), Target::raster(area(64, 64), 64, 64).unwrap(), &cancelled(), &NoProgress) {
        Err(RenderError::Failed(m)) => sized_refusal(&m.english()),
        other => panic!("raster: expected the size refusal before the cancel, got {:?}", other.map(|_| ())),
    }
    match CpuBackend.preview(&make(), area(64, 64), 64, &cancelled(), &NoProgress) {
        Err(RenderError::Failed(m)) => sized_refusal(&m.english()),
        other => panic!("preview: expected the size refusal before the cancel, got {:?}", other.map(|_| ())),
    }
    match fantasymapcraft_render::write_png(&make(), Target::raster(area(64, 64), 64, 64).unwrap(), &mut VecSink::default(), &cancelled(), &NoProgress) {
        Err(fantasymapcraft_render::ExportError::Render(RenderError::Failed(m))) => sized_refusal(&m.english()),
        other => panic!("png: expected the size refusal before the cancel, got {other:?}"),
    }
    // SVG counts the symbol once: the same list writes, defining it once and using it per
    // instance, however far past the raster ceiling its expansion reaches.
    let doc = match CpuBackend.render(&make(), Target::vector(area(64, 64), fantasymapcraft_derive::TargetKind::Svg).unwrap(), &CancelToken::new(), &NoProgress)
    {
        Ok(Output::Document { bytes, .. }) => String::from_utf8(bytes).unwrap(),
        other => panic!("svg: expected a document, got {:?}", other.map(|_| ())),
    };
    assert_eq!(doc.matches("<symbol ").count(), 1, "one definition for the one symbol");
    assert_eq!(doc.matches("<use ").count(), usize::try_from(uses).unwrap_or(usize::MAX), "one use per instance");
}

// ---- placed symbols, through the real derive path (R5-SC3) ------------------------------------

/// A pack of three World symbols in a 4096-quanta box, anchored at the middle of the base and
/// placed two map units wide, and a palette that paints their ground and ink. Our own test shapes.
pub fn placed_pack() -> Arc<fantasymapcraft_derive::pack::Pack> {
    use fantasymapcraft_derive::pack::{Pack, PackLimits};
    let manifest = "format = 1\nid = \"test-render\"\nversion = 1\nname = \"Render test symbols\"\nlicence = \"CC0-1.0\"\nmodes = [\"world\"]\n";
    let palette = "id = \"inks\"\nname = \"Inks\"\nmode = \"world\"\n[roles]\nground = \"#3c8c3c\"\nink = \"#141414\"\n[print]\nground = { grey = 128 }\nink = { grey = 0 }\n";
    let crag = |id: &str, top: i64| {
        format!(
            "id = \"{id}\"\nmode = \"world\"\nslot = \"terrain.crag\"\nweight = 1\nview = \"oblique\"\nsize = [4096, 4096]\nanchor = [2048, 4096]\ndefault_size = 2048\n\
             footprint = {{ outer = [[0, 3072], [0, 4096], [4096, 4096], [4096, 3072]] }}\n\
             [[parts]]\nrole = \"ground\"\nkind = \"fill\"\nfill = [{{ outer = [[0, 4096], [4096, 4096], [{top}, 0]] }}]\n\
             [[parts]]\nrole = \"ink\"\nkind = \"ink\"\nline = {{ points = [[0, 4096], [{top}, 0], [4096, 4096]] }}\n"
        )
    };
    let (a, b, c) = (crag("crag-a", 512), crag("crag-b", 2048), crag("crag-c", 3584));
    let files: [(&str, &[u8]); 5] = [
        ("pack.toml", manifest.as_bytes()),
        ("palettes/inks.toml", palette.as_bytes()),
        ("symbols/crag-a.toml", a.as_bytes()),
        ("symbols/crag-b.toml", b.as_bytes()),
        ("symbols/crag-c.toml", c.as_bytes()),
    ];
    Arc::new(Pack::load(&files, &PackLimits::default()).unwrap())
}

/// `symbol` of `pack` pinned, or (`None`) a slot no pack has.
pub fn choice(pack: &fantasymapcraft_derive::pack::Pack, symbol: Option<&str>) -> fantasymapcraft_doc::SymbolChoice {
    use fantasymapcraft_doc::{PackRef, RefId, SymbolChoice};
    match symbol {
        Some(s) => {
            let m = pack.manifest();
            let pack = PackRef { id: RefId::new(m.id.as_str()).unwrap(), version: m.version, content_hash: pack.content_hash(), name: None };
            SymbolChoice::Pinned { pack, symbol: RefId::new(s).unwrap() }
        }
        None => SymbolChoice::Slot { slot: RefId::new("terrain.volcano").unwrap(), variant_seed: fantasymapcraft_base::Seed(1) },
    }
}

/// A World map holding `instances`, in the terrain layer in order.
pub fn placed_map(instances: Vec<(fantasymapcraft_doc::SymbolChoice, fantasymapcraft_doc::Xform)>) -> fantasymapcraft_doc::Map {
    use fantasymapcraft_doc::{Bookkeeping, Map, MapKind, MapMeta, ObjectContent, Payload};
    let mut bk = Bookkeeping::default();
    let meta = MapMeta {
        id: fantasymapcraft_base::MapId::from_bytes([3; 16]),
        kind: MapKind::World,
        title: "Placed".into(),
        extent: fantasymapcraft_geom::GridRect::new(GridPoint::new(0, 0), GridPoint::new(1 << 20, 1 << 20)),
        seed: fantasymapcraft_base::Seed(7),
        grid: None,
        min_feature_mu: 0.5,
        limits: Limits::default(),
    };
    let mut map = Map::new(meta, &mut bk).unwrap();
    for (choice, xform) in instances {
        let content = ObjectContent::new("Symbol", Payload::Instance { choice, xform, area: None, placement: Default::default() });
        map = map.with_new_object(CoreKind::WorldTerrain, None, content, &mut bk).unwrap().0;
    }
    map
}

/// The list of `map` as the builder makes it, with `pack` loaded.
pub fn placed_list(map: &fantasymapcraft_doc::Map, pack: &Arc<fantasymapcraft_derive::pack::Pack>, area: fantasymapcraft_geom::GridRect) -> DisplayList {
    use fantasymapcraft_derive::{Budget, Partition, View, ViewId, Work, build_display_list};
    let look =
        fantasymapcraft_derive::pack::read_look(b"id = \"plain\"\nname = \"Plain\"\nmode = \"world\"\n", &fantasymapcraft_derive::pack::PackLimits::default())
            .unwrap();
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let packs = [Arc::clone(pack)];
    build_display_list(
        View { id: ViewId(1), map, packs: &packs, fonts: fantasymapcraft_derive::Fonts::none(), workers: &fantasymapcraft_derive::InOrder },
        &look,
        fantasymapcraft_derive::Lod::FULL,
        area,
        &Partition::none(),
        &mut work,
    )
    .unwrap()
    .list
}

/// The pixels with any ink: `[x0, y0, x1, y1]`, edges included, or `None`.
fn ink_box(p: &Pixels) -> Option<[u32; 4]> {
    let mut b: Option<[u32; 4]> = None;
    for y in 0..p.height() {
        for x in 0..p.width() {
            if pixel(p, x, y)[3] > 0 {
                b = Some(b.map_or([x, y, x + 1, y + 1], |[x0, y0, x1, y1]| [x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1)]));
            }
        }
    }
    b
}

/// The numbers in `text`, in order.
fn numbers(text: &str) -> Vec<f64> {
    text.split(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-' || c == 'e')).filter_map(|s| s.parse().ok()).collect()
}

#[test]
fn png_and_svg_agree_where_a_placed_symbol_is() {
    use fantasymapcraft_doc::Xform as Placement;
    use fantasymapcraft_doc::object::SCALE_ONE;
    let pack = placed_pack();
    // Turned about a twelfth, half as large again, mirrored: nothing on a quarter turn.
    let placement = Placement { x: 4096, y: 4096, rotation: 5461, scale: SCALE_ONE * 3 / 2, flip: true };
    let map = placed_map(vec![(choice(&pack, Some("crag-a")), placement)]);
    let area = fantasymapcraft_geom::GridRect::new(GridPoint::new(0, 0), GridPoint::new(8192, 8192));
    let dl = placed_list(&map, &pack, area);
    let side = 256u32;
    let per_px = 8192.0 / f64::from(side);
    let png = ink_box(&render_in(&dl, area, side, side)).expect("the symbol is drawn");
    let doc = match CpuBackend.render(&dl, Target::vector(area, fantasymapcraft_derive::TargetKind::Svg).unwrap(), &CancelToken::new(), &NoProgress).unwrap() {
        Output::Document { bytes, .. } => String::from_utf8(bytes).unwrap(),
        other => panic!("not a document: {other:?}"),
    };
    // Where the SVG puts the symbol: its paths' points (quanta in the box) through the use's
    // matrix, in pixels.
    let symbol = &doc[doc.find("<symbol").unwrap()..doc.find("</symbol>").unwrap()];
    let use_at = doc.find("<use").unwrap();
    let m = numbers(&doc[doc[use_at..].find("matrix(").unwrap() + use_at + 7..doc[use_at..].find(")\"").unwrap() + use_at]);
    let stroke = numbers(&symbol[symbol.find("stroke-width=\"").unwrap() + 14..])[0];
    let mut points = Vec::new();
    for d in symbol.split(" d=\"").skip(1) {
        points.extend(super::svg::points(&d[..d.find('"').unwrap()]).concat().into_iter().map(|p| [p.x as f64, p.y as f64]));
    }
    let to_px = |p: [f64; 2]| [(m[0] * p[0] + m[2] * p[1] + m[4]) / per_px, (m[1] * p[0] + m[3] * p[1] + m[5]) / per_px];
    let mapped: Vec<[f64; 2]> = points.into_iter().map(to_px).collect();
    let svg = [
        mapped.iter().map(|p| p[0]).fold(f64::INFINITY, f64::min),
        mapped.iter().map(|p| p[1]).fold(f64::INFINITY, f64::min),
        mapped.iter().map(|p| p[0]).fold(f64::NEG_INFINITY, f64::max),
        mapped.iter().map(|p| p[1]).fold(f64::NEG_INFINITY, f64::max),
    ];
    // The line's half width, scaled by the instance, plus a pixel of coverage.
    let reach = stroke / 2.0 * (m[0] * m[3] - m[1] * m[2]).abs().sqrt() / per_px + 1.0;
    let png = png.map(f64::from);
    for i in 0..4 {
        assert!((png[i] - svg[i]).abs() <= reach, "edge {i}: the PNG's ink at {png:?}, the SVG's symbol at {svg:?} (within {reach})");
    }
    // Mirrored: the SVG's matrix turns the box over, as the raster does.
    assert!(m[0] * m[3] - m[1] * m[2] < 0.0);
}
