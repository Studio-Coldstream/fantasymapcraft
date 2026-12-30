//! The hatched shore: short pen marks across a band on the water side, following the coast.
//!
//! **Stations.** Marks stand at the lattice points ([`Lattice`]) of the band's inner edge (the
//! smoothed coast grown by the band's near distance), `spacing` apart along each edge and phased
//! from the map's origin along the edge's line, not from its ends: an edit elsewhere, even one that
//! lengthens a long edge at its far end, leaves every station here where it was (requirement 6).
//! Which stations are drawn, and in how many steps, is the caller's plan (level of detail and the
//! budget, decided per grid cell; `super::hatching`).
//!
//! **Marks.** From its station a mark runs along the outward normal for the band's depth,
//! shortened by up to `jitter` of it (seeded at its station). It is clipped at the first edge of
//! the band it meets, found from the station itself (beyond its own edge) against each edge's
//! line in lowest terms (the same bits whatever the edge's ends), so a mark never jumps
//! across a slit of water narrower than a pen; with less room than four pen widths it is left out.
//! It is drawn from a pen's width out from the station to a pen's width short of what it met.
//! A mark that crosses another of higher rank (a hash of its station, rounded to the grid) stops where it meets it, both
//! found before either is cut, so the result does not depend on their order. What is drawn is
//! then clipped to the water outside the inner edge (`super::hatching`): no ink in land.
//!
//! **Bounds.** The edge index's cell is the band's depth twice (or its spacing, if wider), from its
//! parameters alone; each piece is listed with a quantum's margin, so a query finds every edge it
//! meets whatever the cell. Its entries are counted before it is built against `max_points`, and
//! every edge a query tests is charged to `max_work`: past either, the hatching is refused.

use std::collections::BTreeMap;

use fantasymapcraft_geom::{GeomError, GridPoint, MultiPolygon};

use fantasymapcraft_brush::BrushError;

use super::Meter;
use super::pen::{Ink, Lattice, Line, draw_mark};

/// What a query may cost: edges tested so far, and the most; each test charged to the caller's
/// meter too.
struct Work<'m> {
    done: u64,
    cap: u64,
    meter: &'m mut dyn Meter,
}

impl Work<'_> {
    fn charge(&mut self, n: u64) -> Result<(), BrushError> {
        self.done = self.done.saturating_add(n);
        if self.done > self.cap {
            let cap = usize::try_from(self.cap).unwrap_or(usize::MAX);
            return Err(GeomError::TooComplex { cap }.into());
        }
        super::pay(self.meter, n)
    }
}

/// A segment to clip against: its ends, and for an edge of the band its line in lowest terms and
/// integer ends, so where a mark meets it is computed from the line, not from where the edge
/// happens to end (requirement 6).
#[derive(Clone, Copy)]
struct Segment {
    a: [f64; 2],
    b: [f64; 2],
    edge: Option<(Line, GridPoint, GridPoint)>,
}

/// Bucketed segments, for clipping marks.
struct Edges {
    cell: f64,
    edges: Vec<Segment>,
    cells: BTreeMap<(i64, i64), Vec<usize>>,
}

/// How many pieces no longer than `cell` the segment `a`–`b` is cut into for the index.
fn parts(a: [f64; 2], b: [f64; 2], cell: f64) -> u64 {
    let len = ((b[0] - a[0]) * (b[0] - a[0]) + (b[1] - a[1]) * (b[1] - a[1])).sqrt();
    (len / cell).ceil().clamp(1.0, 1.0e12) as u64
}

/// How far the index widens each piece's box, in quanta: more than the rounding of the pieces'
/// ends, so a segment is listed in every cell it passes through and the index never decides
/// what a query finds.
const MARGIN: f64 = 1.0;

/// `Q·x − P·y − C` for the line `(P, Q, C)` at the point `p`: its integer parts exactly (in
/// i128), then the fractions, so it is a function of the line and the point alone.
fn side_of(line: Line, p: [f64; 2]) -> f64 {
    let (ix, iy) = (p[0].floor(), p[1].floor());
    // Points lie within the map's extent: their whole parts fit an i64.
    let whole = i128::from(line.q) * i128::from(ix as i64) - i128::from(line.p) * i128::from(iy as i64) - line.c;
    whole as f64 + (line.q as f64 * (p[0] - ix) - line.p as f64 * (p[1] - iy))
}

/// The cells `[x0, x1] × [y0, y1]` of size `cell` that the box of `a`–`b`, widened by `margin`,
/// covers.
fn span(a: [f64; 2], b: [f64; 2], margin: f64, cell: f64) -> (i64, i64, i64, i64) {
    let c = |v: f64| (v / cell).floor() as i64;
    (c(a[0].min(b[0]) - margin), c(a[0].max(b[0]) + margin), c(a[1].min(b[1]) - margin), c(a[1].max(b[1]) + margin))
}

/// The widened box of each of the segment `a`–`b`'s pieces in the index.
fn piece_spans(a: [f64; 2], b: [f64; 2], cell: f64) -> impl Iterator<Item = (i64, i64, i64, i64)> {
    let n = parts(a, b, cell);
    (0..n).map(move |k| {
        let (t0, t1) = (k as f64 / n as f64, (k + 1) as f64 / n as f64);
        let lerp = |t: f64| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
        span(lerp(t0), lerp(t1), MARGIN, cell)
    })
}

/// How many cells a span covers.
fn size((x0, x1, y0, y1): (i64, i64, i64, i64)) -> u64 {
    let side = |lo: i64, hi: i64| u64::try_from(i128::from(hi) - i128::from(lo) + 1).unwrap_or(0);
    side(x0, x1).saturating_mul(side(y0, y1))
}

impl Edges {
    /// The index of `segments` in cells of `cell`, refused when it would hold more than `cap`
    /// entries: every cell of every piece's widened box is counted (stopping once past `cap`)
    /// before anything is allocated, so the index holds at most that many, and they are charged to
    /// `meter` then, before it is built.
    fn new(segments: Vec<Segment>, cell: f64, cap: u64, meter: &mut dyn Meter) -> Result<Self, BrushError> {
        let mut entries: u64 = 0;
        for s in &segments {
            for sp in piece_spans(s.a, s.b, cell) {
                entries = entries.saturating_add(size(sp));
                if entries > cap {
                    return Err(BrushError::OverVertexBudget { vertices: entries, allowed: cap });
                }
            }
        }
        super::pay(meter, entries)?;
        // Its bytes (#673), before it is built: each entry's index (its cell's list up to twice as
        // long as it holds), and at most one cell an entry, its key and list in a tree's node at
        // least half full.
        let cell_entry = size_of::<((i64, i64), Vec<usize>)>() as u64;
        super::hold(meter, entries.saturating_mul(2 * size_of::<usize>() as u64 + 2 * cell_entry))?;
        let mut out = Edges { cell, edges: Vec::new(), cells: BTreeMap::new() };
        for (i, s) in segments.iter().enumerate() {
            let mut cells: Vec<(i64, i64)> =
                piece_spans(s.a, s.b, cell).flat_map(|(x0, x1, y0, y1)| (x0..=x1).flat_map(move |x| (y0..=y1).map(move |y| (x, y)))).collect();
            cells.sort_unstable();
            cells.dedup();
            for c in cells {
                out.cells.entry(c).or_default().push(i);
            }
        }
        out.edges = segments;
        Ok(out)
    }

    fn cells_of(&self, a: [f64; 2], b: [f64; 2], margin: f64) -> Vec<(i64, i64)> {
        let (x0, x1, y0, y1) = span(a, b, margin, self.cell);
        // Queried with a mark no longer than half a cell: at most four cells.
        (x0..=x1).flat_map(|x| (y0..=y1).map(move |y| (x, y))).collect()
    }

    /// Where `a → b` meets segment `s`, as a parameter along `a → b`. For an edge of the band:
    /// from its line in lowest terms ([`side_of`]), and inside it when the hit's coordinate along
    /// the edge's dominant axis lies between its integer ends, so the hit is the same bits on
    /// every edge along that line. For a mark (itself computed from its station alone): from its
    /// ends.
    fn hit(s: &Segment, a: [f64; 2], b: [f64; 2]) -> Option<f64> {
        if let Some((line, ea, eb)) = s.edge {
            let (fa, fb) = (side_of(line, a), side_of(line, b));
            let den = fa - fb;
            // Not crossing the line, or along it.
            if den == 0.0 || (fa > 0.0 && fb > 0.0) || (fa < 0.0 && fb < 0.0) {
                return None;
            }
            let t = fa / den;
            let steep = line.q.unsigned_abs() > line.p.unsigned_abs();
            let (k, lo, hi) = if steep { (1, ea.y.min(eb.y), ea.y.max(eb.y)) } else { (0, ea.x.min(eb.x), ea.x.max(eb.x)) };
            let at = a.get(k).copied().unwrap_or(0.0) + (b.get(k).copied().unwrap_or(0.0) - a.get(k).copied().unwrap_or(0.0)) * t;
            return (lo as f64 <= at && at <= hi as f64).then_some(t);
        }
        let (rx, ry) = (b[0] - a[0], b[1] - a[1]);
        let (p, q) = (s.a, s.b);
        let (sx, sy) = (q[0] - p[0], q[1] - p[1]);
        let den = rx * sy - ry * sx;
        if den == 0.0 {
            return None;
        }
        let (wx, wy) = (p[0] - a[0], p[1] - a[1]);
        let u = (wx * ry - wy * rx) / den;
        (0.0..=1.0).contains(&u).then_some((wx * sy - wy * sx) / den)
    }

    /// The first parameter in `(0, 1]` beyond `skip` (a fraction of `a → b`) at which `a → b`
    /// meets a segment `which` accepts, if any.
    fn first_hit(&self, a: [f64; 2], b: [f64; 2], skip: f64, which: impl Fn(usize) -> bool, work: &mut Work) -> Result<Option<f64>, BrushError> {
        let mut best: Option<f64> = None;
        for c in self.cells_of(a, b, 0.0) {
            let list = self.cells.get(&c).map(Vec::as_slice).unwrap_or_default();
            work.charge(list.len() as u64)?;
            for &i in list {
                if !which(i) {
                    continue;
                }
                let Some(s) = self.edges.get(i) else { continue };
                if let Some(t) = Self::hit(s, a, b).filter(|&t| t > skip && t <= 1.0)
                    && best.is_none_or(|b| t < b)
                {
                    best = Some(t);
                }
            }
        }
        Ok(best)
    }
}

/// What the hatching is drawn from: the band's edges, its depth and the marks' spacing, all in
/// quanta, and the plan: whether the station at lattice index `j` and point `p` is drawn, and in
/// how many steps.
pub(crate) struct Band<'a> {
    pub inner: &'a MultiPolygon,
    pub outer: &'a MultiPolygon,
    pub depth: f64,
    pub spacing: f64,
    pub jitter: f64,
    pub plan: &'a dyn Fn(i64, [f64; 2]) -> Option<u32>,
    /// The most entries an edge index may hold.
    pub max_points: u64,
    /// The most edge tests.
    pub max_work: u64,
}

/// A mark before it is drawn: where it starts and ends, its rank among marks that cross and its
/// steps.
struct Mark {
    from: [f64; 2],
    to: [f64; 2],
    rank: u64,
    steps: u32,
}

/// A rank from a mark's station alone, on the grid (`p` rounded to whole quanta), so which of two
/// crossing marks gives way does not depend on the order they were found in.
fn rank(p: [f64; 2]) -> u64 {
    // Stations lie within the map's extent: the rounded coordinates fit an i64.
    let (x, y) = (p[0].round() as i64 as u64, p[1].round() as i64 as u64);
    let mut z = x.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ y.rotate_left(29);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z ^ (z >> 31)
}

fn pt(p: GridPoint) -> [f64; 2] {
    [p.x as f64, p.y as f64]
}

/// The stations of the band's inner edge: each edge's lattice at `spacing` (counted by the caller
/// before this runs, [`super::pen::resample_count`]).
pub(crate) fn stations(inner: &MultiPolygon, spacing: f64) -> impl Iterator<Item = (i64, [f64; 2], [f64; 2])> + '_ {
    inner
        .rings()
        .flat_map(|r| r.edges())
        .filter_map(move |(a, b)| Some((Lattice::new(a, b, spacing)?, Line::of(a, b)?.normal())))
        .flat_map(|(l, n)| l.points().map(move |(j, p)| (j, p, n)))
}

/// The loops of the hatch marks across `band`, drawn with `ink` (see the [module](self) docs), and
/// how many marks.
pub(crate) fn hatch(band: &Band<'_>, ink: &Ink, width: f64, meter: &mut dyn Meter) -> Result<(Vec<Vec<GridPoint>>, usize), BrushError> {
    // The band's edges: as many as its rings' vertices, which the grows' budget bounds; copied
    // once paid for.
    let vertices = |r: &MultiPolygon| r.rings().map(|r| u64::try_from(r.points().len()).unwrap_or(u64::MAX)).fold(0, u64::saturating_add);
    super::pay(meter, vertices(band.inner).saturating_add(vertices(band.outer)))?;
    // What it holds until it ends is charged to the run's byte account before it is made (#673):
    // the band's edges, the indexes (`Edges::new`), the marks (one a station at most) and their
    // loops; once it ends, all of it goes but the loops, charged as they are.
    let before = meter.account().map(|a| a.held());
    let most = band.inner.rings().map(|r| super::pen::resample_count(r.points(), band.spacing)).fold(0, u64::saturating_add);
    let edges_held = vertices(band.inner).saturating_add(vertices(band.outer)).saturating_mul(2 * size_of::<Segment>() as u64);
    let marks_held = most.saturating_mul(2 * size_of::<Mark>() as u64 + size_of::<Segment>() as u64);
    super::hold(meter, edges_held.saturating_add(marks_held))?;
    let segments: Vec<Segment> = band
        .inner
        .rings()
        .chain(band.outer.rings())
        .flat_map(|r| r.edges())
        .map(|(a, b)| Segment { a: pt(a), b: pt(b), edge: Line::of(a, b).map(|l| (l, a, b)) })
        .collect();
    // The index's cell from the band's parameters alone (what a query finds does not depend on it).
    let cell = (band.depth * 2.0).max(band.spacing).max(1.0);
    let edges = Edges::new(segments, cell, band.max_points, meter)?;
    let mut work = Work { done: 0, cap: band.max_work, meter };
    let mut marks: Vec<Mark> = Vec::new();
    for (j, p, n) in stations(band.inner, band.spacing) {
        let Some(steps) = (band.plan)(j, p) else { continue };
        let length = band.depth * (1.0 - band.jitter * (0.5 + 0.5 * ink.jitter(0, p[0], p[1])));
        let end = [p[0] + n[0] * length, p[1] + n[1] * length];
        // From the station itself, past its own edge (a quantum), to the first edge it meets.
        let skip = 1.0 / length.max(1.0);
        let room = match edges.first_hit(p, end, skip, |_| true, &mut work)? {
            Some(t) => t * length,
            None => length,
        };
        if room < 4.0 * width {
            continue;
        }
        let from = [p[0] + n[0] * width, p[1] + n[1] * width];
        let to = [p[0] + n[0] * room, p[1] + n[1] * room];
        marks.push(Mark { from, to, rank: rank(p), steps });
    }
    // Marks against each other, as found.
    // The marks were paid for as the stations they stand on (`may_make`); their copies here too.
    super::pay(work.meter, u64::try_from(marks.len()).unwrap_or(u64::MAX))?;
    let index = Edges::new(marks.iter().map(|m| Segment { a: m.from, b: m.to, edge: None }).collect(), cell, band.max_points, work.meter)?;
    // Each mark's loop: its two sides of `steps + 1` points, each side's list up to twice as long.
    let points = marks.iter().map(|m| 4 * (u64::from(m.steps.max(1)) + 1)).fold(0, u64::saturating_add);
    super::hold(work.meter, super::loop_bytes(points, u64::try_from(marks.len()).unwrap_or(u64::MAX)))?;
    let mut loops = Vec::new();
    for (i, m) in marks.iter().enumerate() {
        let to = match index.first_hit(m.from, m.to, 0.0, |j| j != i && marks.get(j).is_some_and(|o| o.rank > m.rank), &mut work)? {
            Some(t) => [m.from[0] + (m.to[0] - m.from[0]) * t, m.from[1] + (m.to[1] - m.from[1]) * t],
            None => m.to,
        };
        // The end pulled back from what it met by the mark's width; too short a mark is left out.
        let (mx, my) = (to[0] - m.from[0], to[1] - m.from[1]);
        let ml = (mx * mx + my * my).sqrt();
        if ml < width * 3.0 {
            continue;
        }
        let back = (ml - width) / ml;
        let end = [m.from[0] + mx * back, m.from[1] + my * back];
        if let Some(l) = draw_mark(m.from, end, ink, m.steps)? {
            loops.push(l);
        }
    }
    let count = loops.len();
    drop((edges, index, marks));
    if let (Some(before), Some(account)) = (before, work.meter.account()) {
        account.release(account.held().saturating_sub(before));
        account.charge(super::loops_held(&loops))?;
    }
    Ok((loops, count))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The review's probe: a mark from `(8923330, 12447469.184760375)` 60000 quanta down the map (`+y`)
    /// meets an edge of the band along the line from `(0, 100000)` towards `(27376, 37973)·k`;
    /// lengthening that edge along its line (`k` 559 to 693) leaves where they meet the same bits.
    #[test]
    fn where_a_mark_meets_an_edge_is_the_same_bits_however_far_the_edge_runs() {
        let a = [8_923_330.0, 12_447_469.184_760_375];
        let b = [a[0], a[1] + 60_000.0];
        let hit = |k: i64| {
            let (e0, e1) = (GridPoint::new(0, 100_000), GridPoint::new(27_376 * k, 100_000 + 37_973 * k));
            let segment = Segment { a: pt(e0), b: pt(e1), edge: Line::of(e0, e1).map(|l| (l, e0, e1)) };
            let edges = Edges::new(vec![segment], 1_000_000.0, u64::MAX, &mut super::super::Unmetered).unwrap();
            let mut work = Work { done: 0, cap: u64::MAX, meter: &mut super::super::Unmetered };
            edges.first_hit(a, b, 0.0, |_| true, &mut work).unwrap().unwrap()
        };
        assert_eq!(hit(559).to_bits(), hit(693).to_bits());
    }

    /// The review's case: a segment one cell long, widened by the margin, lies in six cells (three
    /// columns, two rows); the index counts all six before it is built.
    #[test]
    fn the_index_counts_every_cell_of_a_widened_piece_before_it_is_built() {
        let s = Segment { a: [0.0, 0.0], b: [4096.0, 0.0], edge: None };
        assert!(Edges::new(vec![s], 4096.0, 5, &mut super::super::Unmetered).is_err());
        let edges = Edges::new(vec![s], 4096.0, 6, &mut super::super::Unmetered).unwrap();
        assert_eq!(edges.cells.values().map(Vec::len).sum::<usize>(), 6);
    }

    /// What a meter is asked for, saying yes only to at most `left`.
    struct Asked {
        left: u64,
        asked: Vec<u64>,
    }

    impl super::Meter for Asked {
        fn spend(&mut self, steps: u64) -> bool {
            self.asked.push(steps);
            steps <= self.left
        }

        fn refund(&mut self, _steps: u64) {}
    }

    /// Codex's review of #499: the index charges the entries it counted to the treatment's meter
    /// before it is built, so a meter short of them refuses it unbuilt (its cap allows it).
    #[test]
    fn the_index_pays_its_entries_before_it_is_built() {
        let s = Segment { a: [0.0, 0.0], b: [4096.0, 0.0], edge: None };
        let mut short = Asked { left: 5, asked: Vec::new() };
        assert!(Edges::new(vec![s], 4096.0, u64::MAX, &mut short).is_err(), "refused by the meter");
        assert_eq!(short.asked, vec![6], "asked once, for its six entries");
        let mut enough = Asked { left: 6, asked: Vec::new() };
        assert!(Edges::new(vec![s], 4096.0, u64::MAX, &mut enough).is_ok());
    }
}
