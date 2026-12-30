//! The foot of a mountain or a hill (and of whatever else stands on a patch of ground) melting into
//! the ground it stands on.
//!
//! **Why.** A symbol's `ground` parts hide what stands behind it, and end where the drawing ends: a
//! mountain's in a straight line. In one colour that line shows wherever the ground along it has
//! another: across the soft edge of a biome, or under a mountain given a colour of its own.
//!
//! **What is drawn.** Each run of parts painted as ground (and, where the whole body is ground, as its opaque
//! shaded side) is a group clipped to their outline ([`silhouette`]), and in it flat strips right across it ([`Strips`]):
//!
//! - **columns**, where the ground differs along the foot ([`super::ground::at`] at [`SAMPLES`] places of
//!   it): each in the ground's colour below it, its whole height;
//! - **rows** up a part of its height ([`RISE`]), where a mountain or hill (a slot of `terrain`) has a
//!   ground or shade of its own: from its colour at the top to, at the foot, what it would be there
//!   without one. Over columns, the rows are its own colour laid on them ever thinner ([`Grid::laid`]).
//!
//! The clip is laid on the group as one, so the outline is painted once, as the drawing's own fill would, however many
//! strips meet there, and it hides what stands behind it as that does. A strip lies over the
//! one before, so nothing shows between two, and a step is so small that none is seen. The rest of the drawing, its lines above
//! all, is drawn once, whole, in its order. A symbol on one colour with none of its own is drawn as it always was.
//!
//! **The whole symbol first.** Its items start with the whole drawing in no paint at all, which draws nothing: what reads a
//! list for where a symbol is takes that one, and passes over the other items of the object at the same place, and over the groups of strips ([`Item::clips_as_one`](crate::Item::clips_as_one)).
//!
//! **Cost.** Whether a symbol is drawn so follows from it, its colours and the ground alone, so every tile and the whole map
//! agree; a list past its caps is refused, as any other. Nothing is cut: a symbol costs the points of its
//! outline, charged before they are placed, and at most 57 items for each such run of parts. The strips are drawings of the list
//! that all symbols share.

use std::sync::Arc;

use fantasymapcraft_base::Limits;
use fantasymapcraft_base::canon::to_grid;
use fantasymapcraft_geom::{GridPoint, MultiPolygon, Polygon, Ring};
use fantasymapcraft_pack::{Colour, Geometry, ItemId, Mode, PartKind, Role, SlotId, Symbol, SymbolInfo, SymbolPart, View};

use crate::DeriveError;
use crate::list::Xform;

/// Where along the foot the ground's colour is asked for, ends included.
pub(super) const SAMPLES: usize = 17;
/// Colours no further apart than this, in any channel, are one.
const SAME: u8 = 3;
/// How much of the height of its ground a colour of its own fades over, from the foot up.
const RISE: f64 = 0.5;

/// How many columns and rows a symbol's ground is cut in; 1 and 1 is not cut.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Grid {
    pub(super) cols: u8,
    pub(super) rows: u8,
}

impl Grid {
    /// The grid for a foot on `along`, with its own colour, if it has one that melts, as the pair of what it is and
    /// what it is to be at the foot. `None` where one colour does.
    pub(super) fn of(along: &[Colour], own: &[(Colour, Colour)]) -> Option<Grid> {
        let spread = along.iter().flat_map(|a| along.iter().map(|b| apart(*a, *b))).max().unwrap_or(0);
        let fades = own.iter().any(|&(own, foot)| apart(own, foot) > SAME);
        let cols = match spread {
            0..=SAME => 1,
            _ if spread <= 24 => 16,
            _ => 32,
        };
        let rows = if fades { 24 } else { 1 };
        (cols > 1 || rows > 1).then_some(Grid { cols, rows })
    }

    /// How much of its foot's colour row `row` has, 0 to 1: all of it in the last.
    pub(super) fn melted(self, row: usize) -> f64 {
        let t = (row + 1) as f64 / f64::from(self.rows);
        t * t * (3.0 - 2.0 * t)
    }

    /// How opaque its own colour is laid over the columns down to the end of each row, so that of the columns
    /// [`Grid::melted`] shows in each: every row is under its own coat and those of the rows below it. Each takes what the
    /// ones below it came to after rounding, so no rounding adds up.
    pub(super) fn laid(self) -> Vec<u8> {
        let mut shows = 1.0;
        let mut out: Vec<u8> = (0..usize::from(self.rows))
            .rev()
            .map(|row| {
                let coat = ((1.0 - self.melted(row) / shows) * 255.0).round().clamp(0.0, 255.0);
                shows *= 1.0 - coat / 255.0;
                coat as u8
            })
            .collect();
        out.reverse();
        out
    }

    /// Column `col`'s colour of `along`, its foot's samples.
    pub(super) fn below(self, along: &[Colour], col: usize) -> Option<Colour> {
        let at = (col as f64 + 0.5) / f64::from(self.cols) * (along.len().checked_sub(1)?) as f64;
        let (a, b) = (along.get(at.floor() as usize)?, along.get(at.floor() as usize + 1).or(along.last())?);
        Some(mixed(*a, *b, at.fract()))
    }
}

/// How far apart two colours are, in the channel they differ most in.
pub(super) fn apart(a: Colour, b: Colour) -> u8 {
    a.0.iter().zip(b.0).map(|(a, b)| a.abs_diff(b)).max().unwrap_or(0)
}

/// `a` with `share` of `b`, 0 to 1.
pub(super) fn mixed(a: Colour, b: Colour, share: f64) -> Colour {
    let mut out = a.0;
    for (o, b) in out.iter_mut().zip(b.0) {
        *o = (f64::from(*o) + (f64::from(b) - f64::from(*o)) * share).round().clamp(0.0, 255.0) as u8;
    }
    Colour(out)
}

/// The ground of `symbol` in its box: its left and right ends, its top and its foot. `None` without any.
pub(super) fn stand(symbol: &Symbol) -> Option<[i64; 4]> {
    let regions = symbol.parts().iter().filter(|p| p.role == Role::Ground).filter_map(|p| match &p.geometry {
        Geometry::Fill(region) => region.bounds(),
        Geometry::Line(_) => None,
    });
    let b = regions.reduce(|a, b| a.union(b))?;
    Some([b.min().x, b.max().x, b.min().y, b.max().y])
}

/// A stretch of a symbol's parts, in order: of one role where it melts, so its shaded side shows no line of
/// the ground under it.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Stretch<T> {
    /// Drawn once, as it is.
    Whole(T),
    /// Ground, or its shaded side: these of the symbol's parts, clipped to and filled with strips.
    Melting(Role, std::ops::Range<usize>),
}

/// `symbol`'s parts in stretches, those of `roles` melting. `None` when one of those is a line: the symbol is then drawn in
/// one colour.
pub(super) fn stretches(symbol: &Symbol, roles: &[Role]) -> Option<Vec<Stretch<Arc<Symbol>>>> {
    let mut out = Vec::new();
    let mut at = 0;
    for parts in symbol.parts().chunk_by(|a, b| a.role == b.role || !roles.contains(&a.role) && !roles.contains(&b.role)) {
        let from = at;
        at += parts.len();
        out.push(match parts.first().filter(|p| roles.contains(&p.role)) {
            Some(first) if parts.iter().all(|p| matches!(p.geometry, Geometry::Fill(_))) => Stretch::Melting(first.role, from..at),
            Some(_) => return None,
            None => Stretch::Whole(boxed(symbol, parts.to_vec())?),
        });
    }
    Some(out)
}

/// `parts` in the box of `symbol`, which is all it stands on: a drawing of the list alone.
fn boxed(symbol: &Symbol, parts: Vec<SymbolPart>) -> Option<Arc<Symbol>> {
    let size = symbol.size();
    let all = Polygon::new(rectangle([0, 0, size.x, size.y])?, []);
    Symbol::new(symbol.info().clone(), size, symbol.anchor(), all, parts).ok().map(Arc::new)
}

fn rectangle([x0, y0, x1, y1]: [i64; 4]) -> Option<Ring> {
    let corners = [GridPoint::new(x0, y0), GridPoint::new(x1, y0), GridPoint::new(x1, y1), GridPoint::new(x0, y1)];
    Ring::new(corners, &Limits::default()).ok()
}

/// The outline of `parts` placed by `xform`, each ring of it. `None` when it does not lie within `limits`.
pub(super) fn silhouette(parts: &[SymbolPart], xform: &Xform, limits: &Limits) -> Option<MultiPolygon> {
    let placed = |ring: &Ring| -> Option<Option<Ring>> {
        let on = |p: &GridPoint| {
            let [x, y] = xform.apply(p.x as f64, p.y as f64);
            Some(GridPoint::new(to_grid(x)?, to_grid(y)?)).filter(|p| p.check(limits).is_ok())
        };
        let points: Vec<GridPoint> = ring.points().iter().map(on).collect::<Option<_>>()?;
        // One too small to be anything on the map is nothing.
        Some(Ring::new(points, limits).ok())
    };
    let mut out = Vec::new();
    for part in parts {
        let Geometry::Fill(region) = &part.geometry else { return None };
        for polygon in region.polygons() {
            let Some(outer) = placed(polygon.outer())? else { continue };
            let holes: Vec<Option<Ring>> = polygon.holes().iter().map(placed).collect::<Option<_>>()?;
            out.push(Polygon::new(outer, holes.into_iter().flatten()));
        }
    }
    (!out.is_empty()).then(|| MultiPolygon::new(out))
}

/// How finely a strip's edge lies in a drawing's box: on one of this many lines across it, so that all drawings share theirs.
const LINES: i64 = 256;
/// The side of a drawing's box in the space strips are drawn in, whatever the drawing's own size.
const SIDE: i64 = 1 << 20;

/// A strip a symbol's ground is painted in, in a box of its own that has the symbol's in its middle and as much again on every side:
/// its outer edges lie far past the drawing, whatever way it is turned, so only the outline is ever its edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Strip {
    /// All of it.
    All,
    /// From this line of the symbol's box to the right.
    From(i64),
    /// From the top down to this line.
    DownTo(i64),
}

impl Strip {
    /// It as a drawing of the list alone, its one part in the role ground.
    pub(super) fn drawing(self, mode: Mode) -> Option<Arc<Symbol>> {
        let (all, line) = (3 * SIDE, |k: i64| SIDE + k * (SIDE / LINES));
        let shape = match self {
            Strip::All => [0, 0, all, all],
            Strip::From(k) => [line(k), 0, all, all],
            Strip::DownTo(k) => [0, 0, all, line(k)],
        };
        let info = SymbolInfo {
            id: ItemId::new("ground.strip").ok()?,
            mode,
            slot: SlotId::new("ground.strip").ok()?,
            variant_group: None,
            weight: 1,
            view: View::Oblique,
            default_size: 1,
        };
        let region = MultiPolygon::new([Polygon::new(rectangle(shape)?, [])]);
        let part = SymbolPart { role: Role::Ground, kind: PartKind::Fill, geometry: Geometry::Fill(region) };
        let footprint = Polygon::new(rectangle([0, 0, all, all])?, []);
        Symbol::new(info, GridPoint::new(all, all), GridPoint::new(all / 2, all / 2), footprint, vec![part]).ok().map(Arc::new)
    }

    /// Where the strips of a symbol with a box `size`, placed by `xform`, are placed.
    pub(super) fn placed(xform: &Xform, size: GridPoint) -> Result<Xform, DeriveError> {
        let [a, b, c, d, e, f] = xform.get();
        let (w, h) = (size.x as f64, size.y as f64);
        let (x, y) = (w / SIDE as f64, h / SIDE as f64);
        Xform::new([a * x, b * x, c * y, d * y, e - a * w - c * h, f - b * w - d * h])
    }
}

/// Where the strips of one symbol end, for its [`Grid`]: each lies over those painted before it, so nothing shows between two.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Strips {
    /// From left to right, the first the whole.
    pub(super) cols: Vec<Strip>,
    /// From the top row to the lowest, the last the whole.
    pub(super) rows: Vec<Strip>,
    /// What lies above the rows.
    pub(super) top: Strip,
}

impl Strips {
    pub(super) fn of(symbol: &Symbol, grid: Grid) -> Option<Self> {
        let ([left, right, top, foot], size) = (stand(symbol)?, symbol.size());
        let on = |v: i64, side: i64| (v * LINES + side / 2).div_euclid(side.max(1));
        let start = foot - ((foot - top) as f64 * RISE) as i64;
        let (cols, rows) = (i64::from(grid.cols), i64::from(grid.rows));
        let col = |k: i64| if k == 0 { Strip::All } else { Strip::From(on(left + (right - left) * k / cols, size.x)) };
        let row = |k: i64| if k == rows { Strip::All } else { Strip::DownTo(on(start + (foot - start) * k / rows, size.y)) };
        Some(Strips {
            cols: if cols > 1 { (0..cols).map(col).collect() } else { Vec::new() },
            rows: if rows > 1 { (1..=rows).map(row).collect() } else { Vec::new() },
            top: row(0),
        })
    }
}
