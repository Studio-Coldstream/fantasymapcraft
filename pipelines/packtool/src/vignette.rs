//! The vignette on a Battle theme's sheet (R4 B2): a small room built from the theme's room
//! presets, its openings set in its walls and a few props on its floor, so a reviewer sees them
//! in use (see `generators::prop::room` for the data).
//!
//! Drawn at 4× map size (a cell is 4,096 quanta of the sheet, as it is of a symbol's box, so a
//! symbol is placed one to one), in a band of its own across the sheet: the `surround`; the
//! floor with its flagstones' joints ([`Joint`]) and the quiet grid; the walls' soft shadow
//! inside ([`WallShadow`], one band over another); the props; the walls, centred on the room's
//! edge and cut where an opening stands (across its footprint), with their light top edge
//! ([`WallCap`]); then the openings, which draw their own jambs. Each symbol is turned by its
//! quarter turns about its anchor.

use std::sync::Arc;

use fantasymapcraft_base::{Limits, QUANTA_PER_MU, Seed};
use fantasymapcraft_derive::{Item, Paint, PathStyle};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GridPoint, GridRect, MultiPolygon, boolean};
use fantasymapcraft_pack::{Colour, Geometry, Role, Symbol};

use crate::Error;
use crate::generators::prop::room::{Joint, Presets, Vignette, WallCap, WallShadow};
use crate::generators::{self, Theme};
use crate::rng::Stream;

/// A cell on the sheet, at 4× map size.
const CELL: i64 = 4 * QUANTA_PER_MU;
/// The surround round the room's walls.
const MARGIN: i64 = 2 * CELL;
/// A grid line's width, at 4× (as the bands' at map size).
const GRID: i64 = 128;

/// The vignette drawn: its items in order and its band.
pub(crate) struct Drawn {
    pub items: Vec<Item>,
    pub band: GridRect,
}

fn draw_err(e: impl std::fmt::Display) -> Error {
    Error::Draw(e.to_string())
}

fn region(loops: &[Vec<GridPoint>]) -> Result<MultiPolygon, Error> {
    MultiPolygon::from_loops(loops, &Limits::default(), &BooleanBudget::default()).map_err(draw_err)
}

fn op(a: &MultiPolygon, b: &MultiPolygon, how: BoolOp) -> Result<MultiPolygon, Error> {
    if a.is_empty() || b.is_empty() {
        return Ok(match how {
            BoolOp::Union if a.is_empty() => b.clone(),
            BoolOp::Intersection => MultiPolygon::empty(),
            _ => a.clone(),
        });
    }
    boolean(a, b, how, &Limits::default(), &BooleanBudget::default()).map_err(draw_err)
}

fn rect_loop(lo: GridPoint, hi: GridPoint) -> Vec<GridPoint> {
    vec![lo, GridPoint::new(lo.x, hi.y), hi, GridPoint::new(hi.x, lo.y)]
}

fn rect(lo: GridPoint, hi: GridPoint) -> Result<MultiPolygon, Error> {
    region(&[rect_loop(lo, hi)])
}

/// `r` grown by `d` on every side (shrunk when `d` is negative).
fn grow(r: GridRect, d: i64) -> (GridPoint, GridPoint) {
    (GridPoint::new(r.min().x - d, r.min().y - d), GridPoint::new(r.max().x + d, r.max().y + d))
}

fn fill(region: MultiPolygon, colour: Colour) -> Item {
    Item::Path { geom: Arc::new(region), style: PathStyle::Fill, paint: Paint::Solid(colour) }
}

/// A symbol and where it stands: its anchor on the sheet and its quarter turns.
struct Placed {
    symbol: Symbol,
    at: GridPoint,
    turn: u8,
    opening: bool,
}

impl Placed {
    /// A point of the symbol's box on the sheet.
    fn map(&self, p: GridPoint) -> GridPoint {
        let a = self.symbol.anchor();
        let (mut x, mut y) = (p.x - a.x, p.y - a.y);
        for _ in 0..self.turn {
            (x, y) = (-y, x);
        }
        GridPoint::new(self.at.x + x, self.at.y + y)
    }

    /// Its footprint's bounds on the sheet.
    fn footprint(&self) -> Option<GridRect> {
        GridRect::bounding(self.symbol.footprint().outer().points().iter().map(|&p| self.map(p)))
    }

    fn draw(&self, paint: &dyn Fn(Role) -> Colour, items: &mut Vec<Item>) -> Result<(), Error> {
        for part in self.symbol.parts() {
            if let Geometry::Fill(r) = &part.geometry {
                let loops: Vec<Vec<GridPoint>> = r.rings().map(|ring| ring.points().iter().map(|&p| self.map(p)).collect()).collect();
                let shape = region(&loops)?;
                if !shape.is_empty() {
                    items.push(fill(shape, paint(part.role)));
                }
            }
        }
        Ok(())
    }
}

/// The vignette of `theme` (see the [module](self) docs), `width` across from `top` down.
pub(crate) fn draw(theme: &Theme, v: &Vignette, presets: &Presets, paint: &dyn Fn(Role) -> Colour, width: i64, top: i64) -> Result<Drawn, Error> {
    let (rw, rh) = (i64::from(v.room[0]) * CELL, i64::from(v.room[1]) * CELL);
    let t = (v.wall * CELL as f64) as i64;
    let x0 = ((width - rw) / 2).max(MARGIN);
    let room = GridRect::new(GridPoint::new(x0, top + MARGIN), GridPoint::new(x0 + rw, top + MARGIN + rh));
    let band = GridRect::new(GridPoint::new(0, top), GridPoint::new(width.max(x0 + rw + MARGIN), room.max().y + MARGIN));
    let mut placed = Vec::with_capacity(v.place.len());
    for p in &v.place {
        let slot = theme.slot(&p.slot)?;
        let symbol = generators::generate(theme, Some(&p.slot), &[Seed(p.seed)])?.remove(0).symbol;
        let at = GridPoint::new(room.min().x + (p.at[0] * CELL as f64) as i64, room.min().y + (p.at[1] * CELL as f64) as i64);
        placed.push(Placed { symbol, at, turn: p.turn, opening: slot.generator.id.starts_with("opening.") });
    }
    let light = light(theme)?;

    let mut items = vec![fill(rect(band.min(), band.max())?, paint(Role::Surround))];
    let (lo, hi) = grow(room, t / 2);
    items.push(fill(rect(lo, hi)?, paint(Role::Floor)));
    let (flo, fhi) = grow(room, -t / 2);
    let floor = rect(flo, fhi)?;
    items.push(fill(op(&joints(&presets.joint, room, v.room)?, &floor, BoolOp::Intersection)?, paint(Role::Joint)));
    items.push(fill(op(&grid(room)?, &floor, BoolOp::Intersection)?, paint(Role::Grid)));
    for s in shadow(&presets.shadow, GridRect::new(flo, fhi), light)? {
        items.push(fill(s, paint(Role::Shadow)));
    }
    for p in placed.iter().filter(|p| !p.opening) {
        p.draw(paint, &mut items)?;
    }
    // The walls, cut where each opening stands, and their light top edge.
    let mut cuts = MultiPolygon::empty();
    for p in placed.iter().filter(|p| p.opening) {
        if let Some(f) = p.footprint() {
            cuts = op(&cuts, &rect(f.min(), f.max())?, BoolOp::Union)?;
        }
    }
    let walls = op(&op(&rect(lo, hi)?, &floor, BoolOp::Difference)?, &cuts, BoolOp::Difference)?;
    items.push(fill(walls, paint(Role::Wall)));
    items.push(fill(op(&cap(&presets.wall_cap, room, t)?, &cuts, BoolOp::Difference)?, paint(Role::WallCap)));
    for p in placed.iter().filter(|p| p.opening) {
        p.draw(paint, &mut items)?;
    }
    Ok(Drawn { items, band })
}

/// The theme's light (towards it), from its hand: every slot is given the same.
fn light(theme: &Theme) -> Result<[f64; 2], Error> {
    let slot = theme.slots.first().ok_or_else(|| Error::Sheet("a vignette of a theme with no slot".into()))?;
    let params = slot.params()?;
    let hand: crate::hand::Hand = params
        .get("hand")
        .cloned()
        .ok_or_else(|| Error::Sheet("a vignette of a theme with no hand".into()))?
        .try_into()
        .map_err(|e: toml::de::Error| Error::Sheet(e.message().to_owned()))?;
    hand.light().map_err(|e| Error::Sheet(e.to_string()))
}

/// The flagstones' joints over `room` (`cells` across and down): each cell's own lines, then in
/// each cell a seeded number of rows of flags, each row its own seeded number of flags, its
/// inner joints a little out of line.
fn joints(j: &Joint, room: GridRect, cells: [u32; 2]) -> Result<MultiPolygon, Error> {
    let w = ((j.width * CELL as f64) as i64).max(1);
    let mut rng = Stream::new("vignette.joint", Seed(1));
    let mut pick = |r: [u32; 2]| r[0] + (rng.next_u64() % u64::from(r[1] - r[0] + 1)) as u32;
    let mut loops = Vec::new();
    let line = |a: GridPoint, b: GridPoint| {
        rect_loop(GridPoint::new(a.x.min(b.x) - w / 2, a.y.min(b.y) - w / 2), GridPoint::new(a.x.max(b.x) + w / 2, a.y.max(b.y) + w / 2))
    };
    let (o, end) = (room.min(), room.max());
    for i in 0..=i64::from(cells[0]) {
        loops.push(line(GridPoint::new(o.x + i * CELL, o.y), GridPoint::new(o.x + i * CELL, end.y)));
    }
    for k in 0..=i64::from(cells[1]) {
        loops.push(line(GridPoint::new(o.x, o.y + k * CELL), GridPoint::new(end.x, o.y + k * CELL)));
    }
    let mut stray = Stream::new("vignette.joint.stray", Seed(1));
    for cx in 0..i64::from(cells[0]) {
        for cy in 0..i64::from(cells[1]) {
            let (x, y) = (o.x + cx * CELL, o.y + cy * CELL);
            let rows = i64::from(pick(j.flags));
            let mut row_top = y;
            for r in 0..rows {
                let row_bottom =
                    if r + 1 == rows { y + CELL } else { y + (r + 1) * CELL / rows + (stray.range(-j.jitter, j.jitter) * CELL as f64 / rows as f64) as i64 };
                if r + 1 < rows {
                    loops.push(line(GridPoint::new(x, row_bottom), GridPoint::new(x + CELL, row_bottom)));
                }
                let flags = i64::from(pick(j.flags));
                for f in 1..flags {
                    let fx = x + f * CELL / flags + (stray.range(-j.jitter, j.jitter) * CELL as f64 / flags as f64) as i64;
                    loops.push(line(GridPoint::new(fx, row_top), GridPoint::new(fx, row_bottom)));
                }
                row_top = row_bottom;
            }
        }
    }
    region(&loops)
}

/// The grid over `room`: a line every cell.
fn grid(room: GridRect) -> Result<MultiPolygon, Error> {
    let (o, end) = (room.min(), room.max());
    let mut loops = Vec::new();
    let mut x = o.x;
    while x <= end.x {
        loops.push(rect_loop(GridPoint::new(x - GRID / 2, o.y), GridPoint::new(x + GRID / 2, end.y)));
        x += CELL;
    }
    let mut y = o.y;
    while y <= end.y {
        loops.push(rect_loop(GridPoint::new(o.x, y - GRID / 2), GridPoint::new(end.x, y + GRID / 2)));
        y += CELL;
    }
    region(&loops)
}

/// The soft shadow inside the walls, along the room's faces `floor`: its bands, each laid over
/// the one before, the widest first; a wall whose face the light falls on gets `lit` of the width.
fn shadow(s: &WallShadow, floor: GridRect, light: [f64; 2]) -> Result<Vec<MultiPolygon>, Error> {
    let (o, end) = (floor.min(), floor.max());
    // Each side: its inward normal.
    let sides: [[f64; 2]; 4] = [[0.0, 1.0], [1.0, 0.0], [0.0, -1.0], [-1.0, 0.0]];
    let mut out = Vec::with_capacity(s.bands as usize);
    for k in (1..=s.bands).rev() {
        let mut loops = Vec::new();
        for n in sides {
            let lit = n[0] * light[0] + n[1] * light[1] > 0.0;
            let d = ((if lit { s.lit } else { 1.0 }) * s.width * CELL as f64 * f64::from(k) / f64::from(s.bands)) as i64;
            if d <= 0 {
                continue;
            }
            let (a, b) = match n {
                [_, y] if y > 0.0 => (o, GridPoint::new(end.x, o.y + d)),
                [x, _] if x > 0.0 => (o, GridPoint::new(o.x + d, end.y)),
                [_, y] if y < 0.0 => (GridPoint::new(o.x, end.y - d), end),
                _ => (GridPoint::new(end.x - d, o.y), end),
            };
            loops.push(rect_loop(a, b));
        }
        out.push(region(&loops)?);
    }
    Ok(out)
}

/// The walls' light top edge: a band round the room, `inset` of the wall's thickness `t` out from
/// its face and `width` of it wide.
fn cap(c: &WallCap, room: GridRect, t: i64) -> Result<MultiPolygon, Error> {
    let tf = t as f64;
    let inner = -t / 2 + (c.inset * tf) as i64;
    let outer = -t / 2 + ((c.inset + c.width) * tf) as i64;
    let (a, b) = grow(room, outer);
    let (p, q) = grow(room, inner);
    op(&rect(a, b)?, &rect(p, q)?, BoolOp::Difference)
}
