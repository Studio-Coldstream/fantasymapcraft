//! Hairlines (`PathStyle::Hairline`, the Battle grid's lines): each ring a quantum across is one line at any
//! zoom, and tiles draw it as the whole picture does (review of #886).

use fantasymapcraft_derive::{Defs, Item, Paint, PathStyle};
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon};

use super::{LAND, at, list, rect, render_in};

fn hairlines(rings: &[(i64, i64, i64, i64)]) -> fantasymapcraft_derive::DisplayList {
    let polygons: Vec<_> = rings.iter().flat_map(|&(x0, y0, x1, y1)| rect(x0, y0, x1, y1).polygons().to_vec()).collect();
    let geom = std::sync::Arc::new(MultiPolygon::new(polygons));
    list(vec![Item::Path { geom, style: PathStyle::Hairline, paint: Paint::Solid(LAND) }], Defs::default())
}

/// The runs of touched pixels along row `y` (or column `x` when `down`): their starts and lengths.
fn runs(p: &fantasymapcraft_derive::Pixels, along: u32, n: u32, down: bool) -> Vec<(u32, u32)> {
    let mut out: Vec<(u32, u32)> = Vec::new();
    for i in 0..n {
        let touched = if down { at(p, along, i) } else { at(p, i, along) }[3] > 0;
        match out.last_mut() {
            Some((start, len)) if touched && *start + *len == i => *len += 1,
            _ if touched => out.push((i, 1)),
            _ => {}
        }
    }
    out
}

/// A line a quantum across, at zooms from 128 quanta a pixel to 64 pixels a quantum and at fractional phases,
/// is one run of at most two pixels across, never two lines its sides apart.
#[test]
fn more_zoom_never_splits_a_hairline_in_two() {
    // (quanta across the picture, its pixels): pixels a quantum from 1/128 to over 60, at uneven phases.
    for (span, px) in [(40 * 128, 40), (999, 37), (64, 41), (7, 97), (3, 160), (3, 193), (5, 301)] {
        let (x0, w, h) = (-(span / 2), px, 9);
        let line = 0;
        // Down, then across (the same picture turned).
        for down in [true, false] {
            let ring = if down { (line, -1_000_000, line + 1, 1_000_000) } else { (-1_000_000, line, 1_000_000, line + 1) };
            let area = if down {
                GridRect::new(GridPoint::new(x0, -4), GridPoint::new(x0 + span, 5))
            } else {
                GridRect::new(GridPoint::new(-4, x0), GridPoint::new(5, x0 + span))
            };
            let (pw, ph) = if down { (w, h) } else { (h, w) };
            let p = render_in(&hairlines(&[ring]), area, pw, ph);
            let found = if down { runs(&p, 4, pw, false) } else { runs(&p, 4, ph, true) };
            assert!(found.len() == 1 && found[0].1 <= 2, "{span} quanta over {px} px, down {down}: {found:?}");
        }
    }
}

/// At 128 quanta a pixel, lines half a snapping step off a tile's edge (where `round` would take one tile's point
/// and the whole picture's apart, ties going away from zero) are drawn by each tile as by the whole, pixel for
/// pixel; the picture starts at −32,767 quanta.
#[test]
fn tiles_draw_hairlines_as_the_whole_picture_does_at_every_phase() {
    const QPX: i64 = 128;
    let (min, w, h) = (-32_767, 64u32, 16u32);
    let seam = 32;
    // Odd quanta either side of the seam, each half a 64th of a pixel off a step, lines pixels apart: the one a
    // quantum left of the seam lies below zero in the right tile, above it in the whole picture.
    let lines: Vec<(i64, i64, i64, i64)> = [-1, 1 + 4 * QPX, -1 - 4 * QPX, -1 + 9 * QPX]
        .into_iter()
        .map(|d| min + seam * QPX + d)
        .map(|x| (x, min - 1000, x + 1, min + i64::from(h) * QPX + 1000))
        .chain([(min - 1000, min + 5 * QPX - 1, min + i64::from(w) * QPX + 1000, min + 5 * QPX)])
        .collect();
    let dl = hairlines(&lines);
    let area = |x: i64, cols: u32| GridRect::new(GridPoint::new(x, min), GridPoint::new(x + i64::from(cols) * QPX, min + i64::from(h) * QPX));
    let whole = render_in(&dl, area(min, w), w, h);
    let left = render_in(&dl, area(min, seam as u32), seam as u32, h);
    let right = render_in(&dl, area(min + seam * QPX, w - seam as u32), w - seam as u32, h);
    let mut drawn = 0;
    for y in 0..h {
        for x in 0..w {
            let tile = if i64::from(x) < seam { at(&left, x, y) } else { at(&right, x - seam as u32, y) };
            assert_eq!(tile, at(&whole, x, y), "({x}, {y})");
            drawn += usize::from(tile[3] > 0);
        }
    }
    assert!(drawn > 0);
}

/// In an SVG and a PDF each hairline ring is one open line on its leading side (the left of a line down, the top
/// of a line across), not the outline of the ring, whose two long sides would be drawn apart when zoomed in.
#[test]
fn svg_and_pdf_draw_each_hairline_ring_as_one_line() {
    let rings = [(160, -800, 161, 800), (-900, 320, 900, 321)];
    let want = [[GridPoint::new(160, -800), GridPoint::new(160, 800)], [GridPoint::new(-900, 320), GridPoint::new(900, 320)]];
    let dl = hairlines(&rings);
    let area = GridRect::new(GridPoint::new(-1024, -1024), GridPoint::new(1024, 1024));
    let target = fantasymapcraft_derive::Target::vector(area, fantasymapcraft_derive::TargetKind::Svg).unwrap();
    let svg = match fantasymapcraft_derive::Backend::render(
        &fantasymapcraft_render::CpuBackend,
        &dl,
        target,
        &fantasymapcraft_derive::CancelToken::new(),
        &fantasymapcraft_derive::NoProgress,
    )
    .unwrap()
    {
        fantasymapcraft_derive::Output::Document { bytes, .. } => String::from_utf8(bytes).unwrap(),
        other => panic!("not a document: {other:?}"),
    };
    let path = svg.lines().find(|l| l.contains("non-scaling-stroke")).unwrap();
    let d = path.split("d=\"").nth(1).unwrap().split('"').next().unwrap();
    assert!(!d.contains('Z'), "open lines: {d}");
    let mut lines = super::svg::points(d);
    lines.sort();
    let mut expected: Vec<Vec<GridPoint>> = want.iter().map(|l| l.to_vec()).collect();
    expected.sort();
    assert_eq!(lines, expected);

    let pdf = super::pdf::bytes(&dl, area);
    let read = craft_pdf::paths::import(&pdf, Default::default()).unwrap();
    let mut found = Vec::new();
    for path in &read.pages[0].paths {
        let mut line = Vec::new();
        for el in path.elements() {
            match el {
                vello_cpu::kurbo::PathEl::MoveTo(p) | vello_cpu::kurbo::PathEl::LineTo(p) => line.push(*p),
                vello_cpu::kurbo::PathEl::ClosePath => panic!("a hairline is an open line"),
                other => panic!("unexpected curve {other:?}"),
            }
        }
        found.push(line.len());
    }
    assert_eq!(found.iter().sum::<usize>(), 2 * rings.len(), "two points a line: {found:?}");
}
