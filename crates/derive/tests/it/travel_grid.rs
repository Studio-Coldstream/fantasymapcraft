//! The travel grid of a World map (N-W-16): its cells over the page, their numbers, and where among
//! the layers it is drawn. The pack and the faces are `labels`' test ones.

use std::sync::Arc;

use fantasymapcraft_derive::{Built, Item};
use fantasymapcraft_doc::{Bookkeeping, CoreKind, Frame, FrameOutside, FrameStyle, GridShape, LayerTarget, Map, MapSettings, TravelGrid};
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon};

use super::labels::{bounds, build_in, build_with, fonts, p, pack_of, theme};
use super::{extent, new_map};

fn with(grid: TravelGrid) -> Map {
    let map = new_map(&mut Bookkeeping::default());
    map.with_settings(MapSettings { travel_grid: Some(grid), ..map.settings().clone() }).unwrap()
}

/// A World map of `page` with `grid`.
fn on(page: GridRect, grid: TravelGrid) -> Map {
    let map = with(grid);
    let meta = fantasymapcraft_doc::MapMeta { extent: page, ..map.meta().clone() };
    let settings = map.settings().clone();
    Map::new(meta, &mut Bookkeeping::default()).unwrap().with_settings(settings).unwrap()
}

/// A grid of `cells` across the page.
fn of(shape: GridShape, cells: f64) -> TravelGrid {
    let page = extent();
    let across = (page.max().x - page.min().x) as f64 / 1024.0;
    TravelGrid { shape, cell_mu: across / cells, numbers: true, opacity: 50, offset_mu: None }
}

/// The outlines and the numbers drawn, from the Finish layer's group inside its clip.
fn drawn(built: &Built) -> (Vec<Arc<MultiPolygon>>, Vec<Arc<MultiPolygon>>) {
    let (mut lines, mut numbers) = (Vec::new(), Vec::new());
    fn walk(items: &[Item], lines: &mut Vec<Arc<MultiPolygon>>, numbers: &mut Vec<Arc<MultiPolygon>>) {
        for item in items {
            match item {
                Item::Group { items, .. } => walk(items, lines, numbers),
                Item::Path { geom, .. } => lines.push(Arc::clone(geom)),
                Item::Glyphs { run } => numbers.push(Arc::clone(run.ink())),
                Item::Instance { .. } => {}
            }
        }
    }
    let finish: Vec<Item> = built.list.items().iter().filter(|i| matches!(i, Item::Group { layer: CoreKind::WorldFinish, .. })).cloned().collect();
    walk(&finish, &mut lines, &mut numbers);
    (lines, numbers)
}

/// The furthest apart two lines crossed are, going along any of many straight ways over `page`, or
/// from its edge to the first one, in map units; and whether every line lies on it but for its width.
fn widest_gap(lines: &MultiPolygon, page: GridRect) -> f64 {
    let edges: Vec<(GridPoint, GridPoint)> = lines.rings().flat_map(|r| r.edges().collect::<Vec<_>>()).collect();
    let axes: [fn(GridPoint) -> (f64, f64); 2] = [|q| (q.x as f64, q.y as f64), |q| (q.y as f64, q.x as f64)];
    let mut widest = 0.0_f64;
    for of in axes {
        let ((lo, from), (hi, to)) = (of(page.min()), of(page.max()));
        for k in 1..23 {
            let way = from + (to - from) * (f64::from(k) / 23.0) + 0.37;
            let crossing = |(a, b): &(GridPoint, GridPoint)| {
                let ((x0, y0), (x1, y1)) = (of(*a), of(*b));
                ((y0 - way) * (y1 - way) < 0.0).then(|| x0 + (x1 - x0) * (way - y0) / (y1 - y0))
            };
            let mut crossed: Vec<f64> = edges.iter().filter_map(crossing).chain([lo, hi]).collect();
            crossed.sort_by(f64::total_cmp);
            widest = crossed.windows(2).map(|w| w[1] - w[0]).fold(widest, f64::max);
        }
    }
    widest / 1024.0
}

/// Every edge of every cell over the page is drawn, whichever cell it is drawn with: no way over the
/// page goes further than a cell is wide without crossing a line. So it is on a page that reaches as
/// far as a map can, where cells at its edge do not fit.
#[test]
fn the_cells_cover_the_page_whatever_their_shape() {
    let most = fantasymapcraft_base::Limits::default().max_extent_quanta();
    let largest = GridRect::new(GridPoint::new(-most, -most), GridPoint::new(most, most));
    for page in [extent(), largest] {
        for shape in GridShape::ALL {
            let across = (page.max().x - page.min().x) as f64 / 1024.0;
            let grid = TravelGrid { shape, cell_mu: across / 9.5, numbers: false, opacity: 50, offset_mu: None };
            let map = on(page, grid);
            let built = build_with(&map, fonts(), page);
            assert!(built.notices.is_empty(), "{:?}", built.notices);
            let (lines, _) = drawn(&built);
            // Corner to corner is the most a hex is wide, along either direction.
            let widest = grid.cell_mu * 2.0 / 3.0_f64.sqrt() * 1.01;
            assert!(widest_gap(&lines[0], page) <= widest, "{shape:?} on {page:?}");
        }
    }
}

/// A grid that is moved covers the page all the same, wherever its first cell stands.
#[test]
fn a_moved_grid_covers_the_page_whatever_its_shape() {
    for shape in GridShape::ALL {
        let grid = TravelGrid { numbers: false, ..of(shape, 9.5) };
        let cell = grid.cell_mu;
        for by in [[0.01, 0.0], [cell / 3.0, cell / 3.0], [cell * 0.6, 0.0], [cell * 0.99, cell * 0.86], [cell * 0.86, cell * 0.99]] {
            let built = build_with(&with(grid.moved(by)), fonts(), extent());
            let widest = grid.cell_mu * 2.0 / 3.0_f64.sqrt() * 1.01;
            assert!(widest_gap(&drawn(&built).0[0], extent()) <= widest, "{shape:?} by {by:?}");
        }
    }
}

/// Cells as large as the page, the largest the command lays, still show edges on it.
#[test]
fn a_cell_as_large_as_the_page_shows_its_edges() {
    let across = (extent().max().x - extent().min().x) as f64 / 1024.0;
    for shape in GridShape::ALL {
        for cell_mu in [across * 0.7, across] {
            let built = build_with(&with(TravelGrid { shape, cell_mu, numbers: true, opacity: 50, offset_mu: None }), fonts(), extent());
            let (lines, _) = drawn(&built);
            assert!(
                !lines.is_empty() && lines[0].bounds().unwrap().intersects(&extent()) && built.notices.is_empty(),
                "{shape:?} {cell_mu}: {:?}",
                built.notices
            );
        }
    }
}

/// The most cells there may be, of the smallest size and numbered, are drawn within what an export
/// makes room for.
#[test]
fn the_largest_grid_is_within_what_an_export_makes_room_for() {
    let side = (0.25 * 98.5 * 512.0) as i64;
    let page = GridRect::new(GridPoint::new(-side, -side), GridPoint::new(side, side));
    let grid = TravelGrid { shape: GridShape::Square, cell_mu: fantasymapcraft_doc::MIN_GRID_CELL_MU, numbers: true, opacity: 50, offset_mu: None };
    assert_eq!(grid.cells_on(page), Some((99, 99)));
    let built = build_with(&on(page, grid), fonts(), page);
    for grid in [grid, grid.moved([0.2, 0.2])] {
        let built = build_with(&on(page, grid), fonts(), page);
        assert!(built.notices.is_empty(), "{:?}", built.notices);
        let (lines, numbers) = drawn(&built);
        let points: usize = lines.iter().chain(&numbers).flat_map(|g| g.rings()).map(|r| r.points().len()).sum();
        let room = fantasymapcraft_derive::travel_grid_points(&grid, page);
        assert!((points as u64) <= room && (points as u64) > room / 4, "{points} of {room}");
    }
    let (_, numbers) = drawn(&built);
    // As large in its cell as in a large one.
    let digit = numbers[0].polygons()[0].outer().bounds();
    assert!(((digit.max().y - digit.min().y) as f64) < 256.0 * 0.25);
}

/// The numbers are quiet marks: a look whose small names are heavy draws them as one whose are not, within the
/// same room.
#[test]
fn a_heavy_text_style_leaves_the_numbers_plain() {
    let heavy = pack_of(&theme().replacen("halo_width = 0.4\n", "halo_width = 0.4\nweight = 0.08\n", 1));
    for cells in [2.0, 8.0, 24.0] {
        let map = with(of(GridShape::Square, cells));
        let built = build_in(heavy.clone(), &map, fonts(), extent());
        assert!(built.notices.is_empty(), "{cells}: {:?}", built.notices);
        assert_eq!(drawn(&built).1, drawn(&build_with(&map, fonts(), extent())).1, "{cells}");
    }
}

/// A number as drawn: its bounds, and its digits' outlines wherever they are.
type Number = ([f64; 4], Vec<Vec<[i64; 2]>>);

/// The numbers of `ink`, drawn in cells of `cell_mu`.
fn read(ink: &MultiPolygon, cell_mu: f64) -> Vec<Number> {
    // The digits of one number stand closer than those of two: gather them by where they are.
    let mut found: Vec<Number> = Vec::new();
    for polygon in ink.polygons() {
        let one = MultiPolygon::new([polygon.clone()]);
        let b = bounds(&one);
        let at = polygon.outer().bounds().min();
        let shape: Vec<[i64; 2]> = polygon.outer().points().iter().map(|q| [q.x - at.x, q.y - at.y]).collect();
        match found.iter_mut().find(|(of, _)| b[0] - of[2] < cell_mu * 0.15 && b[0] >= of[0] - 0.01 && b[1] < of[3] && b[3] > of[1]) {
            Some((of, digits)) => {
                *of = [of[0], of[1].min(b[1]), of[2].max(b[2]), of[3].max(b[3])];
                digits.push(shape);
            }
            None => found.push((b, vec![shape])),
        }
    }
    found
}

/// Wherever a grid stands, and where a frame ends the map, each number shown is whole; each row begins with the first column's, of hexes on a
/// side each column with the first row's, and the rows and columns with the first: the cells that show none are not counted. No two are the
/// same.
#[test]
fn a_grids_numbers_are_whole_and_begin_at_one() {
    let page = extent();
    let side = (page.max().x - page.min().x) as f64 / 1024.0;
    let framed = |inset: f64| {
        let frame = FrameStyle::Double.reference().unwrap();
        super::finish::framed_as(Frame { frame, inset_mu: inset * side, thickness: None, corners: None, outside: Some(FrameOutside::Paper) })
    };
    for shape in GridShape::ALL {
        let grid = of(shape, 8.0);
        let on = |map: &Map, grid: TravelGrid| {
            let map = map.with_settings(MapSettings { travel_grid: Some(grid), ..map.settings().clone() }).unwrap();
            read(&drawn(&build_with(&map, fonts(), page)).1[0], grid.cell_mu)
        };
        let top_left = |all: &[Number]| all.iter().min_by(|a, b| (a.0[0] + a.0[1]).total_cmp(&(b.0[0] + b.0[1]))).unwrap().1.clone();
        let bare = with(grid);
        // 0101, by its digits' outlines.
        let first = top_left(&on(&bare, grid));
        let one = first[..2].to_vec();
        for (map, n) in [(&bare, 0), (&framed(0.05), 1), (&framed(0.12), 2)] {
            let end = fantasymapcraft_derive::map_end(map).unwrap_or(page);
            assert_eq!(end != page, n > 0, "the frame ends the map");
            for by in [[0.0, 0.0], [0.2, 0.0], [0.3, 0.3], [0.6, 0.1], [0.45, 0.8], [0.8, 0.5]] {
                let grid = grid.moved(by.map(|n| n * grid.cell_mu));
                let all = on(map, grid);
                assert!(all.iter().any(|(_, digits)| *digits == first), "{shape:?} {by:?} frame {n}: there is a first");
                let mut texts: Vec<_> = all.iter().map(|(_, digits)| digits.clone()).collect();
                texts.sort();
                texts.dedup();
                assert_eq!(texts.len(), all.len(), "{shape:?} {by:?} frame {n}: no two alike");
                let [x0, y0, x1, y1] = [end.min().x, end.min().y, end.max().x, end.max().y].map(|v| v as f64 / 1024.0);
                let whole = |b: &[f64; 4]| b[0] > x0 && b[1] > y0 && b[2] < x1 && b[3] < y1;
                assert!(all.iter().all(|(b, digits)| whole(b) && digits.len() == 4), "{shape:?} {by:?} frame {n}: each is whole");
                // Along each row, or down each column, the nearest to the edge.
                let (along, across, digits) = if shape == GridShape::HexFlat { (1, 0, 2..4) } else { (0, 1, 0..2) };
                for (at, _) in &all {
                    // Beside it by less than two hexes' rows stand apart, as digits are not all as tall or as wide.
                    let row = all.iter().filter(|(b, _)| (b[across] + b[across + 2] - at[across] - at[across + 2]).abs() < 0.6 * grid.cell_mu);
                    let nearest = row.min_by(|a, b| a.0[along].total_cmp(&b.0[along])).unwrap();
                    assert_eq!(nearest.1[digits.clone()], one[..], "{shape:?} {by:?} frame {n}: {at:?}");
                }
            }
        }
    }
}

/// Each cell has a number inside it, but for the ones the page's edge cuts, no two the same.
#[test]
fn each_cell_on_the_page_has_a_number_of_its_own() {
    for shape in GridShape::ALL {
        let grid = of(shape, 8.0);
        let (columns, rows) = grid.cells_on(extent()).unwrap();
        let (_, numbers) = drawn(&build_with(&with(grid), fonts(), extent()));
        let quiet = drawn(&build_with(&with(TravelGrid { numbers: false, ..grid }), fonts(), extent()));
        assert!(quiet.1.is_empty() && quiet.0.len() == 1);
        let found = read(&numbers[0], grid.cell_mu);
        // The whole last row or column may stand off the page, and the last cell of every other one.
        let all = usize::from(columns) * usize::from(rows);
        assert!(found.len() <= all && found.len() >= all - usize::from(columns + rows), "{shape:?}: {} of {all}", found.len());
        for (of, digits) in &found {
            assert!(digits.len() == 4 && of[2] - of[0] < grid.cell_mu * 0.6, "{shape:?}: {of:?}");
        }
        let mut texts: Vec<_> = found.into_iter().map(|(_, digits)| digits).collect();
        let n = texts.len();
        texts.sort();
        texts.dedup();
        assert_eq!(texts.len(), n, "{shape:?}: no two the same");
    }
}

/// It is the Finish layer's, hidden with it, but stands beneath the names; a tile draws the cells
/// that reach it as the whole map does; and one too fine for the page is said, not drawn.
#[test]
fn a_travel_grid_stands_beneath_the_names_and_goes_with_the_finish_layer() {
    let grid = of(GridShape::HexPointed, 12.0);
    let mut bk = Bookkeeping::default();
    let label = super::labels::at("Marches", 0.0, 0.0, fantasymapcraft_doc::Align::Centre);
    let map = new_map(&mut bk).with_new_object(CoreKind::WorldNames, None, label, &mut bk).unwrap().0;
    let map = map.with_settings(MapSettings { travel_grid: Some(grid), ..map.settings().clone() }).unwrap();
    let built = build_with(&map, fonts(), extent());
    let at = |kind| built.list.items().iter().position(|i| matches!(i, Item::Group { layer, .. } if *layer == kind)).unwrap();
    assert!(at(CoreKind::WorldFinish) < at(CoreKind::WorldNames));
    let hidden = map.with_visible(LayerTarget::Core(CoreKind::WorldFinish), false).unwrap();
    assert!(drawn(&build_with(&hidden, fonts(), extent())).0.is_empty());

    let whole = drawn(&built).0;
    let tile = GridRect::new(p(1.0, 1.0), p(3.0, 3.0));
    let part = drawn(&build_with(&map, fonts(), tile)).0;
    let few = part[0].polygons();
    assert!(few.len() < whole[0].polygons().len() && few.iter().all(|c| whole[0].polygons().contains(c)));

    // Without faces its lines are still there, and that its numbers are not is said.
    let faceless = build_with(&with(grid), &fantasymapcraft_derive::Fonts::new(), extent());
    assert!(drawn(&faceless).0.len() == 1 && drawn(&faceless).1.is_empty() && faceless.notices.len() == 1, "{:?}", faceless.notices);

    let fine = build_with(&with(of(GridShape::Square, 120.0)), fonts(), extent());
    assert!(drawn(&fine).0.is_empty() && fine.notices.len() == 1, "{:?}", fine.notices);
}
