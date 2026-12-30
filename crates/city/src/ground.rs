//! What stands in a house's way, by place: the streets' lines, the obstacles' edges, and (in
//! `fit`) lots and houses kept by hand. An index is a sorted list of (square cell, item), its
//! size charged before it is built.

use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon};

use crate::plane::{P, Quad, of, to_segment};
use crate::{CityBudget, CityError, MAX_CELLS, MAX_POINTS, Meter, at_most};

/// Items by the cells their bounds touch.
pub(crate) struct Near {
    side: i64,
    entries: Vec<((i64, i64), u32)>,
}

/// Counts index entries over a whole call.
pub(crate) struct Cells {
    used: u64,
    max: u64,
}

impl Cells {
    pub(crate) fn new(budget: &CityBudget) -> Self {
        Self { used: 0, max: budget.max_cells }
    }

    fn charge(&mut self, n: u64) -> Result<(), CityError> {
        self.used = self.used.saturating_add(n);
        at_most("cells", self.used, self.max, MAX_CELLS)
    }
}

pub(crate) fn grown(r: GridRect, by: f64) -> GridRect {
    let k = by.ceil() as i64;
    GridRect::new(
        GridPoint::new(r.min().x.saturating_sub(k), r.min().y.saturating_sub(k)),
        GridPoint::new(r.max().x.saturating_add(k), r.max().y.saturating_add(k)),
    )
}

/// The columns and rows `r` touches, for cells of `side`.
fn span(r: GridRect, side: i64) -> [i64; 4] {
    let (lo, hi) = (r.min(), r.max());
    [lo.x.div_euclid(side), lo.y.div_euclid(side), hi.x.div_euclid(side), hi.y.div_euclid(side)]
}

impl Near {
    pub(crate) fn new(side: i64) -> Self {
        Self { side, entries: Vec::new() }
    }

    fn add(&mut self, item: u32, r: GridRect, cells: &mut Cells) -> Result<(), CityError> {
        let [x0, y0, x1, y1] = span(r, self.side);
        cells.charge(((x1 - x0 + 1) as u64).saturating_mul((y1 - y0 + 1) as u64))?;
        for y in y0..=y1 {
            self.entries.extend((x0..=x1).map(|x| ((x, y), item)));
        }
        Ok(())
    }

    /// Adds a segment, `clear` around it, piece by piece so a long slanting one touches few cells.
    fn add_segment(&mut self, item: u32, a: GridPoint, b: GridPoint, clear: f64, cells: &mut Cells) -> Result<(), CityError> {
        let reach = (b.x - a.x).abs().max((b.y - a.y).abs());
        let n = reach / self.side + 1;
        cells.charge(n as u64)?;
        let at = |i: i64| {
            let along = |p: i64, q: i64| p + (i128::from(q - p) * i128::from(i) / i128::from(n)) as i64;
            GridPoint::new(along(a.x, b.x), along(a.y, b.y))
        };
        // One quantum more for the pieces' rounded ends.
        (0..n).try_for_each(|i| self.add(item, grown(GridRect::new(at(i), at(i + 1)), clear + 1.0), cells))
    }

    pub(crate) fn sealed(mut self) -> Self {
        self.entries.sort_unstable();
        self.entries.dedup();
        self
    }

    pub(crate) fn add_quad(&mut self, item: u32, q: &Quad, clear: f64, cells: &mut Cells) -> Result<(), CityError> {
        self.add(item, grown(q.bounds(), clear), cells)
    }

    /// The items near `r` grown by `by`, in order, each once.
    pub(crate) fn near(&self, r: GridRect, by: f64, meter: &mut Meter) -> Result<Vec<u32>, CityError> {
        let mut out = Vec::new();
        if self.entries.is_empty() {
            return Ok(out);
        }
        let [x0, y0, x1, y1] = span(grown(r, by), self.side);
        meter.charge(((x1 - x0 + 1).saturating_mul(y1 - y0 + 1)).unsigned_abs() as usize)?;
        for x in x0..=x1 {
            for y in y0..=y1 {
                let i = self.entries.partition_point(|e| e.0 < (x, y));
                let cell = self.entries.get(i..).unwrap_or_default();
                let n = cell.partition_point(|e| e.0 == (x, y));
                meter.charge(n)?;
                out.extend(cell.iter().take(n).map(|e| e.1));
            }
        }
        out.sort_unstable();
        out.dedup();
        Ok(out)
    }
}

/// A piece of a street's line.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Segment {
    pub(crate) a: GridPoint,
    pub(crate) b: GridPoint,
    /// Half the street's width, in quanta.
    pub(crate) half: f64,
    /// The stretch it belongs to.
    pub(crate) stretch: u32,
}

/// Every street's line.
pub(crate) struct Roads {
    pub(crate) segments: Vec<Segment>,
    near: Near,
}

impl Roads {
    pub(crate) fn new(segments: Vec<Segment>, side: i64, cells: &mut Cells) -> Result<Self, CityError> {
        let mut near = Near::new(side);
        for (i, s) in segments.iter().enumerate() {
            near.add_segment(i as u32, s.a, s.b, s.half, cells)?;
        }
        Ok(Self { segments, near: near.sealed() })
    }

    /// The segments whose streets come within `by` of `r`, and perhaps a few more.
    pub(crate) fn near(&self, r: GridRect, by: f64, meter: &mut Meter) -> Result<Vec<Segment>, CityError> {
        Ok(self.near.near(r, by, meter)?.into_iter().filter_map(|i| self.segments.get(i as usize).copied()).collect())
    }

    /// The segments near `p` and their distances from it.
    pub(crate) fn around(&self, p: GridPoint, by: f64, meter: &mut Meter) -> Result<Vec<(Segment, f64)>, CityError> {
        let here: P = of(p);
        Ok(self.near(GridRect::new(p, p), by, meter)?.into_iter().map(|s| (s, to_segment(here, of(s.a), of(s.b)))).collect())
    }
}

/// The obstacles: their edges by place, and by row for telling inside from outside.
pub(crate) struct Obstacles {
    /// Each with the region it bounds.
    edges: Vec<([GridPoint; 2], u32)>,
    near: Near,
    side: i64,
    rows: Vec<(i64, u32)>,
}

impl Obstacles {
    pub(crate) fn new(regions: &[MultiPolygon], side: i64, budget: &CityBudget, cells: &mut Cells) -> Result<Self, CityError> {
        let total = regions.iter().flat_map(MultiPolygon::rings).map(|r| r.points().len() as u64).sum();
        at_most("obstacle vertices", total, budget.max_vertices, MAX_POINTS)?;
        let of = |(m, i): (&MultiPolygon, u32)| m.rings().flat_map(move |r| r.edges().map(move |(a, b)| ([a, b], i))).collect::<Vec<_>>();
        let mut edges: Vec<([GridPoint; 2], u32)> = regions.iter().zip(0..).flat_map(of).collect();
        // So the order the obstacles come in does not matter, not even to the work charged.
        edges.sort_unstable();
        let (mut near, mut rows) = (Near::new(side), Vec::new());
        for (i, &([a, b], _)) in edges.iter().enumerate() {
            near.add_segment(i as u32, a, b, 0.0, cells)?;
            let (lo, hi) = (a.y.min(b.y).div_euclid(side), a.y.max(b.y).div_euclid(side));
            cells.charge((hi - lo + 1) as u64)?;
            rows.extend((lo..=hi).map(|y| (y, i as u32)));
        }
        rows.sort_unstable();
        Ok(Self { edges, near: near.sealed(), side, rows })
    }

    /// The edges near `r`.
    pub(crate) fn near(&self, r: GridRect, meter: &mut Meter) -> Result<Vec<[GridPoint; 2]>, CityError> {
        Ok(self.near.near(r, 0.0, meter)?.into_iter().filter_map(|i| self.edges.get(i as usize)).map(|e| e.0).collect())
    }

    /// Whether `p` lies in an obstacle, by the winding of the edges right of it. Exact.
    pub(crate) fn holds(&self, p: GridPoint, meter: &mut Meter) -> Result<bool, CityError> {
        Ok(self.right_of(p, meter)?.map(|r| r.1).sum::<i64>() != 0)
    }

    /// The first of the regions that `p` lies in, as [`Self::holds`] decides it.
    pub(crate) fn which(&self, p: GridPoint, meter: &mut Meter) -> Result<Option<u32>, CityError> {
        let mut windings: Vec<(u32, i64)> = self.right_of(p, meter)?.collect();
        windings.sort_unstable();
        Ok(windings.chunk_by(|a, b| a.0 == b.0).find(|w| w.iter().map(|w| w.1).sum::<i64>() != 0).and_then(|w| w.first()).map(|w| w.0))
    }

    /// The edges that cross the level of `p` right of it: the region each bounds, and 1 going down or -1 going up.
    fn right_of(&self, p: GridPoint, meter: &mut Meter) -> Result<impl Iterator<Item = (u32, i64)>, CityError> {
        let y = p.y.div_euclid(self.side);
        let row = self.rows.get(self.rows.partition_point(|r| r.0 < y)..).unwrap_or_default();
        let n = row.partition_point(|r| r.0 == y);
        meter.charge(n)?;
        Ok(row.iter().take(n).filter_map(|r| self.edges.get(r.1 as usize)).filter_map(move |&([a, b], region)| {
            if (a.y <= p.y) == (b.y <= p.y) {
                return None;
            }
            // Right of `p` when the turn and the rise agree.
            let turn = (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x);
            let down = b.y > a.y;
            (turn == 0 || (turn > 0) == down).then_some((region, if down { 1 } else { -1 }))
        }))
    }
}
