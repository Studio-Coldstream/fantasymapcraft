//! The travel grid of a World map (N-W-16): hexes or squares of one size over the whole page, to
//! count a journey by, with a number in each if the map wants them
//! ([`fantasymapcraft_doc::TravelGrid`]).
//!
//! **Where.** The first cell stands in the page's upper left corner, its outer edges on the page's, or as far from there to the
//! right and down as the grid is moved (D333), and the cells go on every way until the page is covered; what of them is off the page is clipped away. The
//! Finish layer shows and hides the grid, but it is drawn beneath the Names layer, so no name is
//! crossed out by it.
//!
//! **Numbers.** A cell's column, then its row, each from 1 at the upper left with two digits
//! ([`fantasymapcraft_doc::MAX_GRID_CELLS`] is 99): `0304` is the fourth cell of the third column.
//! With hexes that stand on a point a row is straight and a column winds; with hexes that lie on a
//! side a column is straight and a row winds. A cell has one where it is whole on the page, or within a frame that
//! ends the map ([`numbered`]).
//! A cell without a number is not counted: each row, and of hexes on a side each column, is counted from its first cell with one, so
//! the numbers begin at `0101` whatever the frame and however the grid is moved. The ten
//! digits are laid out once and set side by side, each as wide as the widest, so a number costs no
//! layout and all numbers are as wide.
//!
//! **Lines.** Each edge between two cells is one of theirs (a square's right and lower, a hex's three
//! to the right and below), so it is drawn once: a thin rectangle, a little longer than the edge to
//! close its corners, cut off just past the page. A cell as large as the page still shows what
//! edges it has there. All of them are one path, so where they meet is not darker.
//!
//! **Cost.** A list holds only what the cells that reach the area it is built for draw, each whole, so
//! two areas' lists hold the same cell alike. [`fantasymapcraft_doc::MAX_GRID_CELLS`] bounds the cells
//! each way and [`MOST_DIGIT_POINTS`] a digit, and so what an export must have room for
//! ([`most_points`]).

use std::sync::Arc;

use fantasymapcraft_base::{QUANTA_PER_MU, blake3, canon};
use fantasymapcraft_doc::{CoreKind, GridShape, MAX_GRID_CELLS, MapKind, PayloadKind, TravelGrid};
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon, Polygon, Ring};

use fantasymapcraft_pack::{Colour, Role as PaintRole};

use super::labels;
use super::plumbing::{Cx, Notes, rect_region, steps, toned, vertices};
use crate::list::{ClipRef, GlyphRun, Item, Opacity, Paint, PathStyle};
use crate::{DeriveError, Work};

/// The text style whose faces numbers are set in: the look's quietest names. Their colour, and the
/// lines', is the look's ink.
const STYLE: &str = "names.small";
/// How wide a line is, in a cell's size, so a grid of large cells is not a fine web nor one of small
/// cells a dark one.
const LINE: f64 = 0.012;
/// How tall a number's text is and how far above the cell's middle it stands, in a cell's size.
const NUMBER: f64 = 0.2;
const RAISED: f64 = 0.31;
/// How much more opaque than the lines the numbers are: they are read, the lines only followed.
const NUMBER_OPACITY: f64 = 1.6;
/// The space between two digits, in the widest one.
const DIGIT_GAP: f64 = 0.12;
/// How many columns and rows before its first cell a grid that is moved needs: one the page's edge cuts, and one whose edges are that
/// one's too, of hexes that reach into each other's columns and rows.
const MOVED_BEFORE: i64 = 3;
/// Cells made between checks for a cancel.
const CHECK_EVERY: usize = 256;
/// Where the cells of a grid are, in quanta.
struct Cells {
    shape: GridShape,
    /// The middle of the first cell.
    first: (f64, f64),
    /// Between two columns and two rows.
    apart: (f64, f64),
    /// Half a cell's bounds.
    half: (f64, f64),
    /// How far the hexes of every other row, or column, are moved along it.
    shift: f64,
    /// The cells that stand on the page, across and down, when they are not too many.
    count: (i64, i64),
    /// How many columns and rows before the first reach the page, and after the last.
    before: i64,
}

impl Cells {
    fn of(grid: &TravelGrid, page: GridRect) -> Option<Cells> {
        let (count, half, lo) = (grid.cells_on(page)?, grid.half(), page.min());
        Some(Cells {
            shape: grid.shape,
            first: (lo.x as f64 + half.0 + grid.offset().0, lo.y as f64 + half.1 + grid.offset().1),
            apart: grid.apart(),
            half,
            shift: grid.cell_mu * QUANTA_PER_MU as f64 / 2.0,
            count: (count.0.into(), count.1.into()),
            before: if grid.offset_mu.is_some() { MOVED_BEFORE } else { 1 },
        })
    }

    /// The first column in `row`, and the first row in `column`, of the cells whose middles are past `area`'s left and upper edge:
    /// those a number counts from.
    fn counted_from(&self, area: GridRect, (column, row): (i64, i64)) -> (i64, i64) {
        let past = |at: f64, edge: i64| canon::to_grid(at).is_some_and(|at| at > edge);
        let from = -self.before;
        let x = (from..=column).find(|&c| past(self.middle(c, row).0, area.min().x)).unwrap_or(column);
        let y = (from..=row).find(|&r| past(self.middle(column, r).1, area.min().y)).unwrap_or(row);
        (x, y)
    }

    fn middle(&self, column: i64, row: i64) -> (f64, f64) {
        let odd = |n: i64| if n.rem_euclid(2) == 1 { self.shift } else { 0.0 };
        let (x, y) = match self.shape {
            GridShape::HexFlat => (0.0, odd(column)),
            GridShape::HexPointed => (odd(row), 0.0),
            GridShape::Square => (0.0, 0.0),
        };
        (self.first.0 + column as f64 * self.apart.0 + x, self.first.1 + row as f64 * self.apart.1 + y)
    }

    /// The edges that are this cell's to draw, from corner to corner (see the [module](self) docs).
    fn edges(&self, (x, y): (f64, f64)) -> impl Iterator<Item = [(f64, f64); 2]> {
        let (w, h) = self.half;
        let at: &[(f64, f64)] = match self.shape {
            GridShape::Square => &[(w, -h), (w, h), (-w, h)],
            GridShape::HexPointed => &[(w, -h / 2.0), (w, h / 2.0), (0.0, h), (-w, h / 2.0)],
            GridShape::HexFlat => &[(w, 0.0), (w / 2.0, h), (-w / 2.0, h), (-w, 0.0)],
        };
        let corners: Vec<(f64, f64)> = at.iter().map(|(dx, dy)| (x + dx, y + dy)).collect();
        (1..corners.len()).filter_map(move |i| Some([*corners.get(i - 1)?, *corners.get(i)?]))
    }

    /// The columns or rows, from `before` the page's first, that reach from `from` to `to`.
    fn reach(before: i64, first: f64, apart: f64, half: f64, count: i64, from: i64, to: i64) -> std::ops::RangeInclusive<i64> {
        let (a, b) = (((from as f64 - first - 2.0 * half) / apart).floor(), ((to as f64 - first + 2.0 * half) / apart).ceil());
        // Within the page's own, so a cast cannot go wrong.
        let (lo, hi) = (-before as f64, count as f64);
        (a.clamp(lo, hi) as i64)..=(b.clamp(lo, hi) as i64)
    }
}

/// Draws the map's travel grid as a group of the Finish layer, when it has one and that layer is
/// shown (see the [module](self) docs); `clip` is the map's clip to its paper.
pub(super) fn draw(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, work: &mut Work<'_>, clip: Option<ClipRef>) -> Result<Option<Item>, DeriveError> {
    let layer = CoreKind::WorldFinish;
    let Some(grid) = cx.map.settings().travel_grid else { return Ok(None) };
    let shown = cx.map.layers().iter().any(|c| c.kind == layer && c.visible);
    // No object's, so nothing to pick: left out with the paper's marks.
    if cx.map.kind() != MapKind::World || !shown || cx.leave.paper_marks {
        return Ok(None);
    }
    let page = cx.map.meta().extent;
    if !page.intersects(&cx.region) {
        return Ok(None);
    }
    let Some(cells) = Cells::of(&grid, page) else {
        notes.lines.undrawable(layer, PayloadKind::Decoration, || format!("the travel grid has more than {MAX_GRID_CELLS} cells across or down the page"));
        return Ok(None);
    };
    let ink = labels::role_colour(PaintRole::Ink, cx.palette).unwrap_or(Colour([0, 0, 0, 255]));
    let digits = if grid.numbers { Digits::of(cx, notes, work, grid.cell_mu)? } else { None };
    let (lo, hi) = (cx.region.min(), cx.region.max());
    let columns = Cells::reach(cells.before, cells.first.0, cells.apart.0, cells.half.0, cells.count.0, lo.x, hi.x);
    let rows = Cells::reach(cells.before, cells.first.1, cells.apart.1, cells.half.1, cells.count.1, lo.y, hi.y);
    let area = numbered(cx.map, &grid, page);
    let (mut outlines, mut numbers) = (Vec::new(), Vec::new());
    let half_width = (LINE * grid.cell_mu * QUANTA_PER_MU as f64 / 2.0).max(0.5);
    let mut made = 0_usize;
    for row in rows {
        for column in columns.clone() {
            if made.is_multiple_of(CHECK_EVERY) {
                work.check()?;
            }
            made += 1;
            work.spend(16)?;
            let middle = cells.middle(column, row);
            for edge in cells.edges(middle) {
                outlines.extend(line(cx, page, edge, half_width).map(|ring| Polygon::new(ring, [])));
            }
            if let Some(digits) = &digits
                && let (Some(x), Some(y)) = (canon::to_grid(middle.0), canon::to_grid(middle.1))
                && area.min().x < x
                && area.min().y < y
                && x < area.max().x
                && y < area.max().y
                && let Some(y) = canon::to_grid(middle.1 - RAISED * grid.cell_mu * QUANTA_PER_MU as f64)
            {
                let first = cells.counted_from(area, (column, row));
                digits.write(cx, work, (column - first.0, row - first.1), GridPoint::new(x, y), &mut numbers)?;
            }
        }
    }
    let mut items = Vec::new();
    if !outlines.is_empty() {
        let paint = Paint::Solid(toned(ink, f64::from(grid.opacity) / 100.0));
        items.push(Item::Path { geom: Arc::new(MultiPolygon::new(outlines)), style: PathStyle::Fill, paint });
    }
    if !numbers.is_empty() {
        let colour = toned(ink, f64::from(grid.opacity) / 100.0 * NUMBER_OPACITY);
        items.push(Item::Glyphs { run: GlyphRun::new(Arc::new(MultiPolygon::new(numbers)), colour)? });
    }
    if items.is_empty() {
        return Ok(None);
    }
    notes.count_items(2 + steps(items.len()), work)?;
    // A core group's own clip is the map's clip to its paper and nothing else, so the page's is inside.
    let own = notes.defs.add_clip(Arc::new(rect_region(cx.map, page)?))?;
    let inner = Item::Group { layer, object: None, consequence: false, opacity: Opacity::OPAQUE, clip: Some(own), items };
    Ok(Some(Item::Group { layer, object: None, consequence: false, opacity: Opacity::OPAQUE, clip, items: vec![inner] }))
}

/// Within what a cell's middle lies when it has a number: `page`, or what a frame that ends the map leaves of it, less a quarter of a cell at the left and right and half a cell above, which its number takes.
fn numbered(map: &fantasymapcraft_doc::Map, grid: &TravelGrid, page: GridRect) -> GridRect {
    let end = super::map_end(map).unwrap_or(page);
    let cell = grid.cell_mu * QUANTA_PER_MU as f64;
    let part = |share: f64| canon::to_grid(cell * share).unwrap_or(0);
    // A grid step more: a middle just so far from the edge has its number, whatever its last bits.
    let min = GridPoint::new(end.min().x.saturating_add(part(0.25) - 1), end.min().y.saturating_add(part(0.5) - 1));
    let max = GridPoint::new(end.max().x.saturating_sub(part(0.25) - 1), end.max().y);
    // Crossed, on a page narrower than half a cell: nothing is within.
    GridRect::new(min, GridPoint::new(max.x.max(min.x), max.y.max(min.y)))
}

/// The edge `[a, b]` as a rectangle `2 * half_width` wide, what of it is on `page` or just past it.
fn line(cx: &Cx<'_, '_>, page: GridRect, [a, b]: [(f64, f64); 2], half_width: f64) -> Option<Ring> {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let length = (dx * dx + dy * dy).sqrt();
    if length <= 0.0 {
        return None;
    }
    let (ux, uy) = (dx / length, dy / length);
    // From half its width before `a` to as much after `b`, cut where it leaves the page's box, a width past the page.
    let (mut from, mut to) = (-half_width, length + half_width);
    let past = 2.0 * half_width;
    for (at, along, lo, hi) in [(a.0, ux, page.min().x, page.max().x), (a.1, uy, page.min().y, page.max().y)] {
        let (lo, hi) = (lo as f64 - past, hi as f64 + past);
        if along == 0.0 {
            if at < lo || at > hi {
                return None;
            }
        } else {
            let (one, other) = ((lo - at) / along, (hi - at) / along);
            from = from.max(one.min(other));
            to = to.min(one.max(other));
        }
    }
    if from >= to {
        return None;
    }
    // Held to what a map can hold: past it only on a page as large as that.
    let most = cx.limits.max_extent_quanta() as f64;
    let corner = |t: f64, side: f64| {
        let (x, y) = (a.0 + ux * t - uy * side, a.1 + uy * t + ux * side);
        Some(GridPoint::new(canon::to_grid(x.clamp(-most, most))?, canon::to_grid(y.clamp(-most, most))?))
    };
    let corners = [corner(from, -half_width)?, corner(to, -half_width)?, corner(to, half_width)?, corner(from, half_width)?];
    Ring::new(corners, &cx.limits).ok()
}

/// The most points a digit's outline may have; one with more is not drawn, and said.
const MOST_DIGIT_POINTS: u64 = 48;

/// The most points a list of a map with `grid` over `page` holds for it: what an export is given
/// room for before it is made. 0 for a grid that is not drawn.
pub fn most_points(grid: &TravelGrid, page: GridRect) -> u64 {
    let Some((columns, rows)) = grid.cells_on(page) else { return 0 };
    // What reaches the page before the first cell and after the last, three edges of four corners each, four digits.
    let more = if grid.offset_mu.is_some() { MOVED_BEFORE as u64 + 1 } else { 2 };
    let cells = (u64::from(columns) + more) * (u64::from(rows) + more);
    cells * (3 * 4 + if grid.numbers { 4 * MOST_DIGIT_POINTS } else { 0 })
}

/// The ten digits, each laid out about (0, 0).
struct Digits {
    shapes: [MultiPolygon; 10],
    /// From one digit to the next.
    pitch: i64,
}

impl Digits {
    /// The digits for cells of `cell_mu`; none, said, when the text style's faces are not there.
    fn of(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, work: &mut Work<'_>, cell_mu: f64) -> Result<Option<Digits>, DeriveError> {
        let mut shapes: [MultiPolygon; 10] = std::array::from_fn(|_| MultiPolygon::empty());
        let mut widest = 0;
        for (digit, shape) in ('0'..='9').zip(&mut shapes) {
            work.check()?;
            let laid = labels::ink_of(cx, &mut notes.labels, STYLE, digit, cell_mu * NUMBER);
            let moved = laid.and_then(|ink| {
                let Some(b) = ink.bounds() else { return Err("a digit has nothing to draw".to_owned()) };
                if vertices(&ink) > MOST_DIGIT_POINTS {
                    return Err("the font's digits are too detailed to repeat in every cell".to_owned());
                }
                widest = widest.max(b.max().x.saturating_sub(b.min().x));
                // Its middle on the line numbers are centred on, whatever room its face gives it.
                let by = GridPoint::new(-(b.min().x.saturating_add(b.max().x) / 2), 0);
                ink.moved(by, &cx.limits).map_err(|e| e.to_string())
            });
            match moved {
                Ok(ink) => *shape = ink,
                Err(why) => {
                    notes.lines.undrawable(CoreKind::WorldFinish, PayloadKind::Decoration, || format!("the travel grid's numbers: {why}"));
                    return Ok(None);
                }
            }
        }
        let pitch = canon::to_grid(widest as f64 * (1.0 + DIGIT_GAP)).unwrap_or(widest).max(1);
        Ok(Some(Digits { shapes, pitch }))
    }

    /// Adds the number of the cell `(column, row)`, each counted from 0, its middle at `at`.
    fn write(&self, cx: &Cx<'_, '_>, work: &mut Work<'_>, (column, row): (i64, i64), at: GridPoint, out: &mut Vec<Polygon>) -> Result<(), DeriveError> {
        let digits = [column + 1, row + 1].into_iter().flat_map(|n| [n / 10 % 10, n % 10]);
        // Three steps from the first digit's middle to the last's.
        let mut x = at.x.saturating_sub(self.pitch.saturating_mul(3) / 2);
        for digit in digits {
            if let Some(shape) = usize::try_from(digit).ok().and_then(|d| self.shapes.get(d)) {
                work.spend(vertices(shape))?;
                // A number that would leave what a map can hold is off its page.
                if let Ok(moved) = shape.clone().moved(GridPoint::new(x, at.y), &cx.limits) {
                    out.extend(moved.polygons().iter().cloned());
                }
            }
            x = x.saturating_add(self.pitch);
        }
        Ok(())
    }
}

/// A digest of the map's travel grid: the display list's cache key (`build/derivation.rs`).
pub(super) fn digest(grid: Option<&TravelGrid>) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    if let Some(TravelGrid { shape, cell_mu, numbers, opacity, offset_mu }) = grid {
        let shape = match shape {
            GridShape::Square => 1,
            GridShape::HexPointed => 2,
            GridShape::HexFlat => 3,
        };
        hasher.update(&[shape, u8::from(*numbers), *opacity]);
        hasher.update(&cell_mu.to_bits().to_le_bytes());
        for by in offset_mu.iter().flatten() {
            hasher.update(&by.to_bits().to_le_bytes());
        }
    }
    hasher.finalize()
}
